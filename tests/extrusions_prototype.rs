//! PROTOTYPE for issue #76, not for master as it is: extrusions read from the facets themselves. Their corners lie on
//! the true face but for the file's rounding, so a wall's facets are square to one direction, and the points of its
//! profile tell the lines and arcs from the rest. It prints what it finds on the parts in `tests/extrusions` (made from
//! formulas, each with the true face of every facet beside it), or in the folder `EXT_DIR` names:
//! `cargo test --release --test extrusions_prototype -- --ignored --nocapture`
use std::collections::{BTreeMap, HashMap};
use untessellator::{
    geom::*,
    mesh::{Mesh, exact_key},
    painting, patch, stl,
    watch::Watch,
};

struct Truth {
    types: Vec<String>,
    seg: Vec<usize>,
}
fn truth(path: &std::path::Path) -> Option<Truth> {
    let text = std::fs::read_to_string(path).ok()?;
    let cut = text.find("\"segOf\"")?;
    let types = text[..cut].match_indices("\"type\"").map(|(i, _)| text[i + 6..].split('"').nth(1).unwrap().to_string()).collect();
    let seg = text[cut..].split(['[', ']']).nth(1)?.split(',').map(|s| s.trim().parse().unwrap()).collect();
    Some(Truth { types, seg })
}
fn height(m: &Mesh, t: usize) -> f64 {
    let p = [m.corner(t, 0), m.corner(t, 1), m.corner(t, 2)];
    let long = (0..3).map(|k| norm(sub(p[(k + 1) % 3], p[k]))).fold(0.0, f64::max);
    2.0 * m.areas[t] / long.max(1e-300)
}
fn root(p: &mut [usize], mut i: usize) -> usize {
    while p[i] != i {
        p[i] = p[p[i]];
        i = p[i];
    }
    i
}

/// how many roundings off a corner may tell a facet to be
fn few() -> f64 {
    2.0
}

#[derive(Clone, Copy)]
struct Link {
    a: usize,
    b: usize,
    at: V3,
    dir: V3,
    len: f64,
}
#[derive(Clone)]
struct Wall {
    panels: Vec<usize>,
    dir: V3,
    points: Vec<[f64; 2]>,
    frame: [V3; 2],
    closed: bool,
    runs: Vec<(char, usize, usize)>,
}

/// circle through three points: centre, radius
fn circle(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> Option<([f64; 2], f64)> {
    let (bx, by, cx, cy) = (b[0] - a[0], b[1] - a[1], c[0] - a[0], c[1] - a[1]);
    let d = 2.0 * (bx * cy - by * cx);
    if d.abs() < 1e-12 * (bx.hypot(by) * cx.hypot(cy)) {
        return None;
    }
    let (b2, c2) = (bx * bx + by * by, cx * cx + cy * cy);
    let (ux, uy) = ((cy * b2 - by * c2) / d, (bx * c2 - cx * b2) / d);
    Some(([a[0] + ux, a[1] + uy], ux.hypot(uy)))
}
fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn walls(m: &Mesh, noise: f64) -> (Vec<Wall>, Vec<usize>) {
    let slack = |t: usize| few() * noise / height(m, t).max(1e-300);
    // facets of one plane, joined: panels
    let mut up: Vec<usize> = (0..m.count).collect();
    for t in 0..m.count {
        for e in m.edges(t) {
            let n = e.neighbor;
            if n < m.count && n > t && !m.degenerate[t] && !m.degenerate[n] && e.angle.to_radians() <= slack(t) + slack(n) + 5e-8 {
                let (a, b) = (root(&mut up, t), root(&mut up, n));
                up[a.max(b)] = a.min(b);
            }
        }
    }
    let panel: Vec<usize> = (0..m.count).map(|t| root(&mut up, t)).collect();
    // each panel's best told normal and how well it is told
    let mut normal: HashMap<usize, (V3, f64)> = HashMap::new();
    for t in 0..m.count {
        if !m.degenerate[t] {
            let s = slack(t);
            let e = normal.entry(panel[t]).or_insert((m.normals[t], s));
            if s < e.1 {
                *e = (m.normals[t], s);
            }
        }
    }
    // smooth bends between panels, each with its edge's line
    let mut links: Vec<Link> = Vec::new();
    for t in 0..m.count {
        for e in m.edges(t) {
            let n = e.neighbor;
            if n >= m.count || n <= t || panel[n] == panel[t] || e.angle > painting::BEND_MAX || m.degenerate[t] || m.degenerate[n] {
                continue;
            }
            let keys = [0, 1, 2].map(|k| exact_key(m.corner(n, k)));
            let both: Vec<V3> = (0..3).map(|k| m.corner(t, k)).filter(|p| keys.contains(&exact_key(*p))).collect();
            if both.len() != 2 {
                continue;
            }
            let d = sub(both[1], both[0]);
            links.push(Link { a: panel[t], b: panel[n], at: both[0], dir: normalize(d), len: norm(d) });
        }
    }
    links.sort_by(|a, b| b.len.total_cmp(&a.len).then(a.a.cmp(&b.a)).then(a.b.cmp(&b.b)));
    let mut by: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, l) in links.iter().enumerate() {
        by.entry(l.a).or_default().push(i);
        by.entry(l.b).or_default().push(i);
    }
    let mut tried = vec![false; links.len()];
    let mut taken: HashMap<usize, usize> = HashMap::new();
    let mut out: Vec<Wall> = Vec::new();
    for s in 0..links.len() {
        if tried[s] || taken.contains_key(&links[s].a) || taken.contains_key(&links[s].b) {
            continue;
        }
        let d = links[s].dir;
        let own = few() * noise / links[s].len;
        let square = |p: usize| {
            let (n, s) = normal[&p];
            dot(n, d).abs() <= s + own + 1e-9
        };
        let along = |l: &Link| norm(cross(l.dir, d)) <= few() * noise / l.len + own + 1e-9;
        if !square(links[s].a) || !square(links[s].b) {
            tried[s] = true;
            continue;
        }
        // the panels over bends along d: which joins which, over what line
        let mut next: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
        let mut line = vec![links[s].a];
        next.insert(links[s].a, Vec::new());
        let mut k = 0;
        while k < line.len() {
            let p = line[k];
            k += 1;
            for &i in &by[&p] {
                let l = links[i];
                let q = if l.a == p { l.b } else { l.a };
                if !along(&l) || taken.contains_key(&q) || !square(q) {
                    continue;
                }
                tried[i] = true;
                next.entry(q).or_insert_with(|| {
                    line.push(q);
                    Vec::new()
                });
                let at = next.get_mut(&p).unwrap();
                if !at.iter().any(|x| x.0 == q) {
                    at.push((q, i));
                }
            }
        }
        if line.len() < 4 || next.values().any(|v| v.len() > 2) {
            continue;
        }
        // in order along the profile
        let first = line.iter().copied().filter(|p| next[p].len() == 1).min();
        let closed = first.is_none();
        let mut at = first.unwrap_or(line[0]);
        let (mut order, mut over) = (vec![at], Vec::new());
        let mut from = usize::MAX;
        while let Some(&(q, i)) = next[&at].iter().find(|x| x.1 != from) {
            over.push(i);
            if q == order[0] {
                break;
            }
            order.push(q);
            (at, from) = (q, i);
            if order.len() > line.len() {
                break;
            }
        }
        let u = normalize(cross(d, if d[0].abs() < 0.6 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] }));
        let v = cross(d, u);
        let flat = |p: V3| [dot(p, u), dot(p, v)];
        let mut points: Vec<[f64; 2]> = over.iter().map(|&i| flat(links[i].at)).collect();
        for &p in &order {
            taken.insert(p, out.len());
        }
        out.push(Wall { panels: order, dir: d, points: std::mem::take(&mut points), frame: [u, v], closed, runs: Vec::new() });
    }
    // the ends of an open profile: the farthest corner of its first and last panel
    let mut member: HashMap<usize, Vec<usize>> = HashMap::new();
    for (t, &p) in panel.iter().enumerate() {
        if taken.contains_key(&p) {
            member.entry(p).or_default().push(t);
        }
    }
    for w in &mut out {
        if w.closed {
            continue;
        }
        let far = |p: usize, from: [f64; 2]| {
            member[&p]
                .iter()
                .flat_map(|&t| (0..3).map(move |k| (t, k)))
                .map(|(t, k)| m.corner(t, k))
                .map(|c| [dot(c, w.frame[0]), dot(c, w.frame[1])])
                .max_by(|a, b| dist(*a, from).total_cmp(&dist(*b, from)))
                .unwrap()
        };
        let (a, b) = (far(w.panels[0], w.points[0]), far(*w.panels.last().unwrap(), *w.points.last().unwrap()));
        w.points.insert(0, a);
        w.points.push(b);
    }
    (out, panel)
}

/// the profile's panels as runs: 'a' an arc, 'l' a line, 'x' neither. Panel i lies between points i and i + 1.
fn runs(w: &mut Wall, noise: f64) {
    let n = w.panels.len();
    // (a closed one: point i - 1 to i; taken as open from its first)
    let pts: Vec<[f64; 2]> = if w.closed {
        let mut p = vec![*w.points.last().unwrap()];
        p.extend(&w.points);
        p
    } else {
        w.points.clone()
    };
    let len: Vec<f64> = (0..n).map(|i| dist(pts[i], pts[i + 1])).collect();
    let mut kind = vec!['x'; n];
    let mut i = 0;
    while i + 3 <= n {
        // the longest arc from here
        let mut best = 0;
        let mut j = i + 3;
        while j <= n {
            let Some((c, r)) = circle(pts[i], pts[(i + j) / 2], pts[j]) else { break };
            let span = dist(pts[i], pts[j]).min(2.0 * r);
            // (three points a rounding off put the others off by about as much, times the arc's share of its circle)
            let off = 6.0 * noise * (1.0 + 0.0 * span);
            if (i..=j).any(|k| (dist(pts[k], c) - r).abs() > off) {
                break;
            }
            best = j;
            j += 1;
        }
        let even = best > 0 && (i..best).all(|k| (len[k] - len[i]).abs() < 8.0 * noise);
        if best >= i + 4 || even {
            for k in kind.iter_mut().take(best).skip(i) {
                *k = 'a';
            }
            i = best;
        } else {
            i += 1;
        }
    }
    // at an end of what is neither: a plane, not a chord, where the profile turns into it by far less than its length asks
    let turn = |k: usize| {
        let (a, b, c) = (pts[k - 1], pts[k], pts[k + 1]);
        let (u, v) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
        (u[0] * v[1] - u[1] * v[0]).atan2(u[0] * v[0] + u[1] * v[1])
    };
    let mut i = 0;
    while i < n {
        if kind[i] != 'x' {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < n && kind[j] == 'x' {
            j += 1;
        }
        if j - i >= 5 {
            // panel e at an end, a and b the next two, over joints p and q
            for (e, a, b, p, q) in [(i, i + 1, i + 2, i + 1, i + 2), (j - 1, j - 2, j - 3, j - 1, j - 2)] {
                let (here, next) = (turn(p) / (0.5 * (len[e] + len[a])), turn(q) / (0.5 * (len[a] + len[b])));
                if len[e] > 1.5 * len[a] && here / next < 0.5 && here / next > -0.1 {
                    kind[e] = 'l';
                }
            }
        }
        i = j;
    }
    let mut i = 0;
    while i < n {
        let mut j = i;
        while j < n && kind[j] == kind[i] {
            j += 1;
        }
        w.runs.push((kind[i], i, j));
        i = j;
    }
}

#[test]
#[ignore = "a prototype: it prints, it asserts nothing"]
fn probe() {
    let dir = std::env::var("EXT_DIR").unwrap_or_else(|_| "tests/extrusions".into());
    let mut files: Vec<_> =
        std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "stl")).collect();
    files.sort();
    let watch = Watch::none();
    for f in files {
        let name = f.file_stem().unwrap().to_string_lossy().to_string();
        let t = truth(&f.with_extension("truth.json"));
        let mut m = Mesh::new(stl::load(&f).unwrap()).unwrap();
        let t0 = std::time::Instant::now();
        let (mut ws, panel) = walls(&m, m.rounding);
        for w in &mut ws {
            runs(w, m.rounding);
        }
        let secs = t0.elapsed().as_secs_f64();
        let mut member: HashMap<usize, Vec<usize>> = HashMap::new();
        for (t, &p) in panel.iter().enumerate() {
            member.entry(p).or_default().push(t);
        }
        // each run that is neither, a face to be; and which wall each facet is in
        let mut wall_of = vec![usize::MAX; m.count];
        for (k, w) in ws.iter().enumerate() {
            for p in &w.panels {
                for &t in &member[p] {
                    wall_of[t] = k;
                }
            }
        }
        let mut faces: Vec<(usize, Vec<usize>, usize)> = Vec::new();
        for (k, w) in ws.iter().enumerate() {
            for &(kind, i, j) in &w.runs {
                if kind == 'x' && j - i >= 4 {
                    faces.push((k, w.panels[i..j].iter().flat_map(|p| member[p].clone()).collect(), j - i));
                }
            }
        }
        println!(
            "\n#### {name}: {} facets, rounding {:.1e}, {} walls, {} runs that are neither line nor arc, {secs:.4} s",
            m.count,
            m.rounding,
            ws.len(),
            faces.len()
        );
        let show: Vec<String> =
            ws.iter().take(4).map(|w| w.runs.iter().map(|r| format!("{}{}", r.0, r.2 - r.1)).collect::<Vec<_>>().join(" ")).collect();
        println!("  first walls: {}", show.join(" | ").chars().take(300).collect::<String>());
        // the share of its ends that goes on smoothly into another wall
        let goes_on = |k: usize, facets: &[usize]| {
            let d = ws[k].dir;
            let (mut on, mut all) = (0.0, 0.0);
            for &t in facets {
                for e in m.edges(t) {
                    if e.neighbor < m.count && wall_of[e.neighbor] == k {
                        continue;
                    }
                    let l = if e.neighbor < m.count {
                        let keys = [0, 1, 2].map(|c| exact_key(m.corner(e.neighbor, c)));
                        let b: Vec<V3> = (0..3).map(|c| m.corner(t, c)).filter(|p| keys.contains(&exact_key(*p))).collect();
                        if b.len() == 2 { sub(b[1], b[0]) } else { [0.0; 3] }
                    } else {
                        [0.0; 3]
                    };
                    let across = norm(cross(l, d));
                    all += across;
                    if e.neighbor < m.count && e.angle <= painting::BEND_MAX && wall_of[e.neighbor] != usize::MAX {
                        on += across;
                    }
                }
            }
            if all > 0.0 { on / all } else { 0.0 }
        };
        let kept: Vec<_> = faces.iter().filter(|x| goes_on(x.0, &x.1) < 0.2).collect();
        if std::env::var("SHOW").is_ok_and(|x| name.contains(&x)) {
            for (k, w) in ws.iter().enumerate().take(12) {
                println!("   wall {k} dir {:.4?} closed {} runs {:?} holds {:?}", w.dir, w.closed, w.runs, {
                    let mut c: BTreeMap<String, usize> = BTreeMap::new();
                    for p in &w.panels {
                        for &f in &member[p] {
                            *c.entry(t.as_ref().map_or("-".into(), |t| format!("{}{}", t.types[t.seg[f]], t.seg[f]))).or_default() += 1;
                        }
                    }
                    c
                });
            }
            for x in &kept {
                let w = &ws[x.0];
                println!(
                    "   kept wall {} goes on {:.2} dir {:.4?} points {:.4?}",
                    x.0,
                    goes_on(x.0, &x.1),
                    w.dir,
                    w.points.iter().take(14).collect::<Vec<_>>()
                );
            }
        }
        for rel in [2e-4, 1e-3] {
            m.set_tolerance(rel * m.diagonal).unwrap();
            let tol = m.exact();
            let t1 = std::time::Instant::now();
            // the facets beside it whose corners lie on the profile, so round a hole through the wall
            let mut done = Vec::new();
            for x in &kept {
                let w = &ws[x.0];
                let mut inside = vec![false; m.count];
                let mut line = x.1.clone();
                for &t in &line {
                    inside[t] = true;
                }
                let flat = |p: V3| [dot(p, w.frame[0]), dot(p, w.frame[1])];
                let mut ends: Vec<[[f64; 2]; 2]> = Vec::new();
                {
                    let mut seen = std::collections::BTreeSet::new();
                    for &t in &x.1 {
                        if !seen.insert(panel[t]) {
                            continue;
                        }
                        let c: Vec<[f64; 2]> =
                            member[&panel[t]].iter().flat_map(|&t| (0..3).map(move |k| (t, k))).map(|(t, k)| flat(m.corner(t, k))).collect();
                        let a = c.iter().copied().max_by(|p, q| dist(*p, c[0]).total_cmp(&dist(*q, c[0]))).unwrap();
                        let b = c.iter().copied().max_by(|p, q| dist(*p, a).total_cmp(&dist(*q, a))).unwrap();
                        ends.push([a, b]);
                    }
                }
                let near = |p: [f64; 2]| {
                    ends.iter()
                        .map(|[a, b]| {
                            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                            let s = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / (dx * dx + dy * dy).max(1e-300)).clamp(0.0, 1.0);
                            dist(p, [a[0] + s * dx, a[1] + s * dy])
                        })
                        .fold(f64::MAX, f64::min)
                };
                let mut k = 0;
                while k < line.len() {
                    let t = line[k];
                    k += 1;
                    for e in m.edges(t) {
                        let n = e.neighbor;
                        if n < m.count
                            && !inside[n]
                            && e.angle <= painting::BEND_MAX
                            && wall_of[n] != x.0
                            && (0..3).all(|c| near(flat(m.corner(n, c))) <= tol)
                            && dot(m.normals[n], w.dir).abs() < 0.1
                        {
                            inside[n] = true;
                            line.push(n);
                        }
                    }
                }
                let fit = patch::fit_extruded(&m, &line, tol, &watch);
                done.push((line, fit));
            }
            let ok: Vec<_> = done.iter().filter(|x| x.1.is_ok()).collect();
            let area = |v: &[usize]| v.iter().map(|&f| m.areas[f]).sum::<f64>();
            let is = |f: usize| t.as_ref().is_some_and(|t| t.types[t.seg[f]].starts_with("extr"));
            let right = |v: &[usize]| v.iter().filter(|&&f| is(f)).map(|&f| m.areas[f]).sum::<f64>();
            let all = right(&(0..m.count).collect::<Vec<_>>());
            let (got, good) = (ok.iter().map(|x| area(&x.0)).sum::<f64>(), ok.iter().map(|x| right(&x.0)).sum::<f64>());
            let points: usize = ok.iter().map(|x| x.1.as_ref().unwrap().surface.count()[0]).sum();
            println!(
                "SUM2 {name} rel {rel} | runs {} kept {} fitted {} | right {:.0} % held {:.0} % | {points} control points | fits {:.3} s",
                faces.len(),
                kept.len(),
                ok.len(),
                if got > 0.0 { 100.0 * good / got } else { f64::NAN },
                if all > 0.0 { 100.0 * good / all } else { f64::NAN },
                t1.elapsed().as_secs_f64()
            );
            for x in done.iter().filter(|x| x.1.is_err()).take(2) {
                println!("     refused {} facets {}", x.0.len(), format!("{:?}", x.1.as_ref().err()).chars().take(120).collect::<String>());
            }
        }
    }
}
