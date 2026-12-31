//! LINEAR EXTRUSIONS READ FROM THE FACETS, before anything is painted (pipeline::Options::extrusions;
//! rfc/0007-linear-extrusions.md, 8): the faces swept straight from a profile that is no line or arc. No surface is
//! fitted to find one. A mesher puts its vertices on the face, so they lie there but for the rounding of the file
//! (Mesh::rounding), and that says far more than any tolerance:
//!
//! 1. Panels: the facets of one plane, joined (`Panels`).
//! 2. Creases: the line two panels meet along where the mesh bends smoothly (`creases`).
//! 3. Walls: the panels reached over creases parallel to one direction (`walls`). Seen along it each is a segment, and
//!    the segments joined end to end are the wall's profiles (`chains`).
//! 4. Runs: a stretch of a profile on one circle is a cylinder's, a long segment the profile hardly turns into is a
//!    plane's; the painter finds both. What is left between them is an extrusion's (`runs`).
//! 5. Slices left out: a face curved both ways, in rows and columns, has such a wall down each column. The column beside
//!    it goes on smoothly from it, panel by panel, or facets as high as its own do on both sides (`Walls::sliced`).
//! 6. The facets round a hole, whose vertices lie on the profile between the panels' (`Seen::with_holes`), then the surface
//!    (patch::fit_extruded).
//!
//! Where the vertices are not on the face (a scan, a mesh repaired or simplified), nothing is found.

use super::super::patch::{self, Refused as Unfit};
use super::super::watch::{map_bytes, vec_bytes};
use super::*;
use std::ops::Range;

/// How many of the mesh's roundings a length between two corners may be off.
const KNOWN: f64 = 2.0;
/// Ends of segments within this many roundings are one point of the profile.
const JOINED: f64 = 8.0;
/// Points of a profile within this many roundings of a circle are on it: one through three points each a rounding off
/// passes the others by as much, and more between them.
const ROUND: f64 = 3.0;
/// A direction told no better than this (radians) is no direction: the crease is too short.
const VAGUE: f64 = 0.01;
/// The fewest segments of a profile an extrusion is read from.
const LEAST: usize = 4;
/// The fewest segments an arc is read from.
const ARC_LEAST: usize = 3;
/// An arc ends where the curvature is off its own by this many times what a curve leaving it slowly comes to.
const AT_ONCE: f64 = 3.0;
/// A panel meeting more others than this smoothly is a plane with many faces round it: a profile ends there. It also
/// bounds the walls one panel is read for.
const CROSSED: usize = 32;
/// A segment is a plane's, no chord, where it is this many times as long as the next and the profile turns into it by less than
/// this share of what the lengths ask.
const LONG: f64 = 1.5;
const TURNS_IN: f64 = 0.5;
/// Two chords in one line about the point where a curve bends neither way are no longer than this many of the next, and
/// the curvature beside them is less than this share of the curvature a chord further.
const CHORDS: f64 = 2.5;
const FADES: f64 = 0.8;
/// A profile may turn by this many times what a panel's normal is known to and be one panel still: its facets are within two of
/// those of the one it was joined from, on either side, and a few chords turn half as far between their middles as the curve
/// does between their ends.
const UNSEEN: f64 = 8.0;
/// A profile turning by more than this at a point (radians), and by this many times what it does beside it, has a corner
/// there.
const CORNER: f64 = 0.05;
const CORNERED: f64 = 4.0;
/// A run is a slice where this share of its ends goes on smoothly into one other wall.
const SLICE: f64 = 0.2;
/// It is one too where past this share of its ends the mesh goes on smoothly into facets at least LOW as high as its own
/// panels, however short the walls they are in: a fillet along both ends is cut finer than the face between.
const ENDS: f64 = 0.75;
const LOW: f64 = 1.0 / 3.0;
/// The chord's own sag a corner between two points of the profile may be off it, times this.
const SAGS: f64 = 1.5;
/// The segments either way of a facet's own searched for the ones its neighbour's corners lie on.
const NEAR: usize = 32;
/// The shares of the tolerance the surface is fitted at in turn: a profile coarser than the facets' turning is refused, and
/// a finer one holds the vertices as well.
const TIGHTER: [f64; 3] = [1.0, 0.2, 0.04];

/// A direction no face is likely to be square to: where two choices are alike it says which, so that the facets' order does not.
const SLANTING: V3 = [0.48, 0.6, 0.64];

/// In no panel, wall or run.
const NONE: usize = usize::MAX;

type P2 = [f64; 2];

fn apart(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The two ends of facet `t`'s side `k`.
fn side(mesh: &Mesh, t: usize, k: usize) -> [V3; 2] {
    [mesh.corner(t, k), mesh.corner(t, (k + 1) % 3)]
}

/// The side of facet `t` that its neighbour `u` lies across: the one nearest a side of `u`. The mesh pairs facets whose corners
/// are one point to its welding, not to the last digit: a file may write a corner a little differently in each facet.
fn shared_side(mesh: &Mesh, t: usize, u: usize) -> usize {
    let off = |k: usize| {
        let [a, b] = side(mesh, t, k);
        let from = |[c, d]: [V3; 2]| {
            let far = |p: [V3; 2], q: [V3; 2]| norm(sub(p[0], q[0])).max(norm(sub(p[1], q[1])));
            far([a, b], [d, c]).min(far([a, b], [c, d]))
        };
        (0..3).map(|j| from(side(mesh, u, j))).fold(f64::INFINITY, f64::min)
    };
    (0..3).min_by(|&j, &k| cmp_f64(off(j), off(k))).unwrap_or(0)
}

/// The numbers of each of `count` lists, end to end: list `i` is `items[from[i]..from[i + 1]]`.
#[derive(Default)]
struct Lists {
    from: Vec<usize>,
    items: Vec<usize>,
}

impl Lists {
    /// `pairs` (list, item) sorted into their lists, each in the pairs' order.
    fn of(count: usize, pairs: &[(usize, usize)], watch: &Watch) -> Lists {
        let mut from = vec![0; count + 1];
        for &(l, _) in watch.watched(pairs) {
            if let Some(n) = from.get_mut(l + 1) {
                *n += 1;
            }
        }
        let mut sum = 0;
        for n in watch.watched(from.iter_mut()) {
            sum += *n;
            *n = sum;
        }
        let (mut at, mut items) = (from.clone(), vec![0; pairs.len()]);
        for &(l, item) in watch.watched(pairs) {
            if let Some(place) = at.get_mut(l) {
                if let Some(to) = items.get_mut(*place) {
                    *to = item;
                }
                *place += 1;
            }
        }
        Lists { from, items }
    }

    fn get(&self, i: usize) -> &[usize] {
        match (self.from.get(i), self.from.get(i + 1)) {
            (Some(&a), Some(&b)) => self.items.get(a..b).unwrap_or(&[]),
            _ => &[],
        }
    }

    fn bytes(&self) -> usize {
        vec_bytes(&self.from) + vec_bytes(&self.items)
    }
}

/// The facets of one plane joined.
struct Panels {
    /// Each facet's panel (NONE: a degenerate facet's).
    of: Vec<usize>,
    /// Each panel's facets, its best told first.
    facets: Lists,
    /// Each panel's normal, and how far off it may be (radians).
    normal: Vec<(V3, f64)>,
}

/// How far off facet `t`'s normal may be (radians), its corners a rounding off: the lower the facet, the farther.
fn slack(mesh: &Mesh, t: usize) -> f64 {
    let c = [0, 1, 2].map(|k| mesh.corner(t, k));
    let long = (0..3).map(|k| norm(sub(c[(k + 1) % 3], c[k]))).fold(0.0, f64::max);
    let height = 2.0 * mesh.areas.get(t).copied().unwrap_or(0.0) / long;
    if height > 0.0 { KNOWN * mesh.rounding / height } else { f64::INFINITY }
}

impl Panels {
    fn of(mesh: &Mesh, barriers: Option<&Barriers>, watch: &Watch) -> Result<Panels, Error> {
        let mut held = watch.charge("the extrusions' panels");
        held.set(mesh.count * (3 * size_of::<usize>() + size_of::<f64>()));
        watch.check()?;
        let slacks = watch.map_indices(mesh.count, |t| slack(mesh, t));
        watch.check()?;
        // from the best told facet on, so that no sliver says what plane a panel is
        let mut order: Vec<usize> = watch.indices(mesh.count).filter(|&t| !mesh.degenerate[t] && slacks[t].is_finite()).collect();
        order.sort_unstable_by(|&a, &b| cmp_f64(slacks[a], slacks[b]).then(a.cmp(&b)));
        let mut of = vec![NONE; mesh.count];
        let (mut pairs, mut normal) = (Vec::with_capacity(order.len()), Vec::new());
        for &seed in watch.watched(&order) {
            if of[seed] != NONE {
                continue;
            }
            let (panel, first) = (normal.len(), pairs.len());
            normal.push((mesh.normals[seed], slacks[seed]));
            of[seed] = panel;
            pairs.push((panel, seed));
            let mut k = first;
            while let Some(&(_, t)) = pairs.get(k) {
                if watch.ticks(1) {
                    break;
                }
                k += 1;
                for (i, e) in mesh.edges(t).iter().enumerate() {
                    let n = e.neighbor;
                    // (acos knows an angle near 0 no closer than 2e-8: the sine is taken instead)
                    let off = norm(cross(mesh.normals[n], mesh.normals[seed]));
                    if of[n] == NONE
                        && !mesh.degenerate[n]
                        && dot(mesh.normals[n], mesh.normals[seed]) > 0.0
                        && off <= slacks[n] + slacks[seed]
                        && !barriers.is_some_and(|b| b.shut(t, i))
                    {
                        of[n] = panel;
                        pairs.push((panel, n));
                    }
                }
            }
        }
        watch.check()?;
        let facets = Lists::of(normal.len(), &pairs, watch);
        watch.check()?;
        Ok(Panels { of, facets, normal })
    }

    fn bytes(&self) -> usize {
        vec_bytes(&self.of) + self.facets.bytes() + vec_bytes(&self.normal)
    }

    /// Whether the panel `p` is square to the direction `d`, which may itself be `off` (radians).
    fn square(&self, p: usize, d: V3, off: f64) -> bool {
        self.normal.get(p).is_some_and(|(n, s)| dot(*n, d).abs() <= s + off)
    }
}

/// The line two panels meet along where the mesh bends by no more than BEND_MAX: its farthest two points.
#[derive(Clone, Copy)]
struct Crease {
    panels: [usize; 2],
    ends: [V3; 2],
    long: f64,
}

impl Crease {
    fn direction(&self) -> V3 {
        normalize(sub(self.ends[1], self.ends[0]))
    }

    /// How far off its direction may be (radians).
    fn off(&self, mesh: &Mesh) -> f64 {
        KNOWN * mesh.rounding / self.long
    }
}

/// The creases of the mesh, the longest first, those too short to tell a direction left out.
fn creases(mesh: &Mesh, panels: &Panels, barriers: Option<&Barriers>, watch: &Watch) -> Result<Vec<Crease>, Error> {
    let mut held = watch.charge("the extrusions' creases");
    let mut at: HashMap<[usize; 2], usize> = HashMap::default();
    let mut found: Vec<Crease> = Vec::new();
    for t in watch.indices(mesh.count) {
        held.at(t, || map_bytes(&at) + vec_bytes(&found));
        for (i, e) in mesh.edges(t).iter().enumerate() {
            let (p, q) = (panels.of[t], panels.of[e.neighbor]);
            // (each edge from its lower facet)
            if e.neighbor <= t || p == q || p == NONE || q == NONE || e.angle > BEND_MAX || barriers.is_some_and(|b| b.shut(t, i)) {
                continue;
            }
            let ends = side(mesh, t, shared_side(mesh, t, e.neighbor));
            let key = [p.min(q), p.max(q)];
            let k = *at.entry(key).or_insert_with(|| {
                found.push(Crease { panels: key, ends, long: norm(sub(ends[1], ends[0])) });
                found.len() - 1
            });
            let Some(c) = found.get_mut(k) else { continue };
            for end in ends {
                let far = [norm(sub(end, c.ends[0])), norm(sub(end, c.ends[1]))];
                if far[0].max(far[1]) > c.long {
                    (c.ends, c.long) = if far[0] >= far[1] { ([c.ends[0], end], far[0]) } else { ([end, c.ends[1]], far[1]) };
                }
            }
        }
    }
    watch.check()?;
    found.retain(|c| c.off(mesh) <= VAGUE);
    let place = |c: &Crease| dot(add(c.ends[0], c.ends[1]), SLANTING);
    found.sort_unstable_by(|a, b| cmp_f64(b.long, a.long).then(cmp_f64(place(a), place(b))).then(a.panels.cmp(&b.panels)));
    Ok(found)
}

/// A stretch of a wall's profile, segment after segment: `points` one more than `segments`, each segment's panels (one
/// above the other where a hole parts them). Closed: the last point is the first.
struct Chain {
    points: Vec<P2>,
    segments: Vec<Vec<usize>>,
    closed: bool,
}

/// The panels square to one direction, reached over creases along it.
struct Wall {
    dir: V3,
    /// Two directions square to it, the plane its profiles are seen in.
    frame: [V3; 2],
    chains: Vec<Chain>,
}

impl Wall {
    fn seen(&self, p: V3) -> P2 {
        flat(self.frame, p)
    }
}

fn flat([u, v]: [V3; 2], p: V3) -> P2 {
    [dot(p, u), dot(p, v)]
}

struct Walls {
    walls: Vec<Wall>,
    /// The walls each panel is in.
    of: Lists,
}

/// The walls: from the longest crease on, the panels square to its direction reached over creases parallel to it. A
/// crease is one wall's; a panel may be in several, one for each direction it is crossed in.
fn walls(mesh: &Mesh, panels: &Panels, creases: &[Crease], watch: &Watch) -> Result<Walls, Error> {
    let pairs: Vec<(usize, usize)> = watch.watched(creases.iter().enumerate()).flat_map(|(i, c)| c.panels.map(|p| (p, i))).collect();
    let by = Lists::of(panels.normal.len(), &pairs, watch);
    drop(pairs);
    watch.check()?;
    let mut held = watch.charge("the extrusions' walls");
    let kept = by.bytes() + creases.len();
    let mut used = vec![false; creases.len()];
    let (mut walls, mut members, mut points) = (Vec::new(), Vec::new(), 0usize);
    // the panels reached, and the last wall each was reached for
    let mut line: Vec<usize> = Vec::new();
    let mut reached = vec![NONE; panels.normal.len()];
    for (seed, first) in watch.watched(creases.iter().enumerate()) {
        if used[seed] {
            continue;
        }
        let (d, off) = (first.direction(), first.off(mesh));
        let crossed = |p: usize| by.get(p).len() <= CROSSED && panels.square(p, d, off);
        line.clear();
        for p in first.panels {
            if crossed(p) {
                reached[p] = seed;
                line.push(p);
            }
        }
        // (the direction of all its creases, each by the square of its length: what a rounding turns it by falls with it)
        let mut dir = [0.0; 3];
        let mut k = 0;
        while let Some(&p) = line.get(k) {
            if watch.ticks(1) {
                break;
            }
            k += 1;
            for &i in by.get(p) {
                let c = creases[i];
                let along = c.direction();
                if used[i] || norm(cross(along, d)) > off + c.off(mesh) {
                    continue;
                }
                used[i] = true;
                dir = add(dir, scale(along, c.long * c.long * dot(along, d).signum()));
                for q in c.panels {
                    if reached[q] != seed && crossed(q) {
                        reached[q] = seed;
                        line.push(q);
                    }
                }
            }
        }
        watch.check()?;
        if line.len() < LEAST {
            continue;
        }
        // (one way of the two, so that a profile is read from the same end whatever the facets' order)
        let dir = normalize(scale(dir, if dot(dir, SLANTING) < 0.0 { -1.0 } else { 1.0 }));
        let u = perp(dir);
        let frame = [u, cross(dir, u)];
        let chains = chains(mesh, panels, &line, dir, frame, watch)?;
        if chains.is_empty() {
            continue;
        }
        members.extend(watch.watched(&line).map(|&p| (p, walls.len())));
        points += watch.watched(&chains).map(|c| c.points.len()).sum::<usize>();
        walls.push(Wall { dir, frame, chains });
        let each = size_of::<P2>() + size_of::<Vec<usize>>() + size_of::<usize>();
        if held.set(kept + vec_bytes(&reached) + vec_bytes(&walls) + vec_bytes(&members) + points * each) {
            watch.check()?;
        }
    }
    watch.check()?;
    let of = Lists::of(panels.normal.len(), &members, watch);
    watch.check()?;
    Ok(Walls { walls, of })
}

/// The profiles of the panels `line`, all along `dir`, seen in `frame`: each panel a segment from its one end to the other, the
/// facets' outside on the same side of each, the segments between the same two points one. A profile goes on
/// through a point where one segment ends and one begins.
fn chains(mesh: &Mesh, panels: &Panels, line: &[usize], dir: V3, frame: [V3; 2], watch: &Watch) -> Result<Vec<Chain>, Error> {
    // the points, by the cell each lies in
    let cell = JOINED * mesh.rounding;
    let mut points: Vec<P2> = Vec::new();
    let mut at: HashMap<[i64; 2], usize> = HashMap::default();
    let mut joint = |p: P2| {
        let [x, y] = p.map(|c| (c / cell).floor() as i64);
        for i in -1..=1 {
            for j in -1..=1 {
                if let Some(&k) = at.get(&[x.saturating_add(i), y.saturating_add(j)])
                    && points.get(k).is_some_and(|&q| apart(p, q) <= cell)
                {
                    return k;
                }
            }
        }
        points.push(p);
        *at.entry([x, y]).or_insert(points.len() - 1)
    };
    let mut segments: Vec<([usize; 2], usize)> = Vec::with_capacity(line.len());
    for &p in watch.watched(line) {
        let across = normalize(cross(panels.normal[p].0, dir));
        let mut ends: [Option<(f64, V3)>; 2] = [None; 2];
        for &t in watch.watched(panels.facets.get(p)) {
            for c in [0, 1, 2].map(|k| mesh.corner(t, k)) {
                let s = dot(c, across);
                if ends[0].is_none_or(|e| s < e.0) {
                    ends[0] = Some((s, c));
                }
                if ends[1].is_none_or(|e| s > e.0) {
                    ends[1] = Some((s, c));
                }
            }
        }
        if let [Some((_, a)), Some((_, b))] = ends {
            let ends = [joint(flat(frame, a)), joint(flat(frame, b))];
            // (a panel no wider than a point is no segment)
            if ends[0] != ends[1] {
                segments.push((ends, p));
            }
        }
    }
    watch.check()?;
    segments.sort_unstable();
    // the segments, each once with its panels, and at each point the one that begins and the one that ends there (None:
    // none; NONE: several, a profile stops there)
    let mut once: Vec<([usize; 2], Vec<usize>)> = Vec::new();
    for &(ends, p) in watch.watched(&segments) {
        match once.last_mut() {
            Some((last, held)) if *last == ends => held.push(p),
            _ => once.push((ends, vec![p])),
        }
    }
    let mut meet: Vec<[Option<usize>; 2]> = vec![[None; 2]; points.len()];
    for (s, (ends, _)) in watch.watched(once.iter().enumerate()) {
        for (side, &point) in ends.iter().enumerate() {
            let m = &mut meet[point][side];
            *m = Some(if m.is_none() { s } else { NONE });
        }
    }
    let through = |point: usize| match meet[point] {
        [Some(next), Some(before)] if next != NONE && before != NONE => Some(next),
        _ => None,
    };
    let mut taken = vec![false; once.len()];
    let mut out = Vec::new();
    // first from the points no profile goes through, then round what is left
    for closed in [false, true] {
        for s in watch.indices(once.len()) {
            if taken[s] || (!closed && through(once[s].0[0]).is_some()) {
                continue;
            }
            let mut chain = Chain { points: vec![points[once[s].0[0]]], segments: Vec::new(), closed };
            let mut next = Some(s);
            while let Some(s) = next.filter(|&s| !taken[s]) {
                if watch.ticks(1) {
                    break;
                }
                taken[s] = true;
                chain.points.push(points[once[s].0[1]]);
                chain.segments.push(std::mem::take(&mut once[s].1));
                next = through(once[s].0[1]);
            }
            if chain.segments.len() >= LEAST {
                if closed {
                    begin(&mut chain, cell, watch);
                }
                out.push(chain);
            }
        }
    }
    watch.check()?;
    Ok(out)
}

/// Turns the closed `chain` to begin where no order of the facets counts: at its point farthest from the middle of them all. Of
/// several as far to within `cell`, as in a symmetric profile, it is the one farthest along a slanting line.
fn begin(chain: &mut Chain, cell: f64, watch: &Watch) {
    let n = chain.segments.len();
    let own = chain.points.get(..n).unwrap_or(&[]);
    let mid = [0, 1].map(|k| watch.watched(own).map(|p| p[k]).sum::<f64>() / n as f64);
    let far = watch.watched(own).map(|&p| apart(p, mid)).fold(0.0, f64::max);
    let along = |&(_, p): &(usize, &P2)| p[0] * SLANTING[0] + p[1] * SLANTING[1];
    let as_far = watch.watched(own.iter().enumerate()).filter(|(_, p)| apart(**p, mid) >= far - cell);
    let first = as_far.max_by(|a, b| cmp_f64(along(a), along(b))).map_or(0, |(k, _)| k);
    chain.points.truncate(n);
    chain.points.rotate_left(first);
    chain.points.extend(chain.points.first().copied());
    chain.segments.rotate_left(first);
}

/// The circle through three points: its centre and radius (None: on a line).
fn circle(a: P2, b: P2, c: P2) -> Option<(P2, f64)> {
    let (bx, by, cx, cy) = (b[0] - a[0], b[1] - a[1], c[0] - a[0], c[1] - a[1]);
    let d = 2.0 * (bx * cy - by * cx);
    let (b2, c2) = (bx * bx + by * by, cx * cx + cy * cy);
    let to = [(cy * b2 - by * c2) / d, (bx * c2 - cx * b2) / d];
    let r = to[0].hypot(to[1]);
    r.is_finite().then_some(([a[0] + to[0], a[1] + to[1]], r))
}

/// What a segment of a profile is on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum On {
    Arc,
    Line,
    Neither,
}

/// How far the profile's points from `i` to `j` lie from the circle through the two and the one midway, at most.
fn off_circle(points: &[P2], i: usize, j: usize, watch: &Watch) -> f64 {
    circle(points[i], points[i.midpoint(j)], points[j])
        .map_or(f64::INFINITY, |(c, r)| watch.watched(&points[i..=j]).map(|&p| (apart(p, c) - r).abs()).fold(0.0, f64::max))
}

/// The longest arc the profile `points` starts at point `i` (its last point; `i`: none), its points within ROUND roundings
/// of one circle: its length doubled while it holds, then halved in on.
fn arc_from(points: &[P2], i: usize, rounding: f64, watch: &Watch) -> usize {
    let last = points.len() - 1;
    let holds = |j: usize| off_circle(points, i, j, watch) <= ROUND * rounding;
    if i + ARC_LEAST > last || !holds(i + ARC_LEAST) {
        return i;
    }
    let (mut good, mut bad) = (i + ARC_LEAST, last + 1);
    let mut step = ARC_LEAST;
    while good + 1 < bad && !watch.ticks(1) {
        let j = (good + step).min(good.midpoint(bad).max(good + 1)).min(last);
        if holds(j) {
            (good, step) = (j, 2 * step);
        } else {
            (bad, step) = (j, 1.max(step / 2));
        }
    }
    good
}

/// The signed angle between the segments a-b and b-c.
fn turned(a: P2, b: P2, c: P2) -> f64 {
    let (u, v) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
    (u[0] * v[1] - u[1] * v[0]).atan2(u[0] * v[0] + u[1] * v[1])
}

/// The stretches of `on` on neither a line nor an arc.
fn free(on: &[On], watch: &Watch) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    for (k, _) in watch.watched(on.iter().enumerate()).filter(|(_, o)| **o == On::Neither) {
        match out.last_mut() {
            Some(r) if r.end == k => r.end = k + 1,
            _ => out.push(k..k + 1),
        }
    }
    out
}

/// The curvature of the circle through three points, positive where they turn left.
fn curvature(a: P2, b: P2, c: P2) -> f64 {
    circle(a, b, c).map_or(0.0, |(_, r)| turned(a, b, c).signum() / r)
}

/// Whether the profile leaves the arc from point `i` to `j` at its end `k` (one of the two) at once: with a curvature no
/// curve still on the circle along the whole arc could have come to.
fn left_at_once(points: &[P2], [i, j]: [usize; 2], k: usize, rounding: f64, watch: &Watch) -> bool {
    if k == 0 || k + 1 == points.len() {
        return true;
    }
    let long = watch.watched(points[i..=j].windows(2)).map(|w| apart(w[0], w[1])).sum::<f64>();
    let (a, b) = (apart(points[k - 1], points[k]), apart(points[k], points[k + 1]));
    // a curvature changing evenly by s a length brings the points off the circle through the ends and the middle of a
    // length L by s L^3 / 125
    let change = 125.0 * off_circle(points, i, j, watch).max(rounding) / (long * long * long);
    let own = curvature(points[i], points[i.midpoint(j)], points[j]);
    let next = if k == j { b } else { a };
    // (and what the rounding of the three points may add)
    let vague = 3.0 * rounding * (1.0 / a + 1.0 / b) / (a + b);
    (curvature(points[k - 1], points[k], points[k + 1]) - own).abs() > AT_ONCE * change * (0.5 * long + next) + vague
}

/// The first arc of the profile `points` that starts at point `i` or after it. Some points in a row of any finely parted curve
/// lie on a circle to the rounding; but it leaves the circle slowly, a line or another arc at once.
fn next_arc(points: &[P2], i: usize, rounding: f64, watch: &Watch) -> Option<Range<usize>> {
    let arc = |i: usize| {
        let j = arc_from(points, i, rounding, watch);
        (j > i && [i, j].into_iter().all(|k| left_at_once(points, [i, j], k, rounding, watch))).then_some(i..j)
    };
    let found = (i..points.len() - 1).take_while(|_| !watch.ticks(1)).find_map(arc)?;
    // the last chord of an arc, a short line and the first chord of an arc as round are on a circle too: read from within the
    // one, they would hide where the other starts
    let longer = |k: usize| arc(k).filter(|r| r.len() > found.len());
    let next = if found.len() < 2 * ARC_LEAST { (found.start + 1..found.end).find_map(longer) } else { None };
    next.or(Some(found))
}

/// The arcs of the profile `points`, in order; of a closed one all round, an arc going on past the point it begins at one arc
/// (its end is then past the last segment, a round further).
fn arcs(points: &[P2], closed: bool, rounding: f64, watch: &Watch) -> Vec<Range<usize>> {
    let n = points.len() - 1;
    let along = |points: &[P2], from: usize| -> Vec<Range<usize>> {
        std::iter::successors(next_arc(points, from, rounding, watch), |r| next_arc(points, r.end, rounding, watch)).collect()
    };
    if !closed {
        return along(points, 0);
    }
    // three rounds, so that each point of the middle one has its neighbours; read once round from the first arc's end, where
    // another may start, to that arc's own
    let rounds: Vec<P2> = watch.watched(points[..n].iter().cycle().take(3 * n + 1)).copied().collect();
    // (stopped, there are too few of them to read)
    if watch.stopped() {
        return Vec::new();
    }
    // (one circle all round starts nowhere)
    if arc_from(&rounds, n, rounding, watch) >= 2 * n {
        return Vec::new();
    }
    let Some(first) = next_arc(&rounds, n, rounding, watch).filter(|r| r.start < 2 * n) else { return Vec::new() };
    let mut out = rounds.get(..=first.start + n).map_or_else(Vec::new, |p| along(p, first.end));
    out.push(first);
    watch.watched(&mut out).for_each(|r| *r = r.start % n..r.start % n + r.len());
    out.sort_unstable_by_key(|r| r.start);
    out
}

/// What each segment of the profile `points` is on (`closed`: its last point is its first, and it is read all round; `slack`: how
/// far off each segment's normal may be, radians).
fn kinds(points: &[P2], slack: &[f64], closed: bool, rounding: f64, watch: &Watch) -> Vec<On> {
    let n = points.len() - 1;
    let mut on = vec![On::Neither; n];
    let arcs = arcs(points, closed, rounding, watch);
    let mark = |on: &mut [On], r: &Range<usize>, as_on: On| watch.watched(r.clone()).for_each(|k| on[k % n] = as_on);
    for r in watch.watched(&arcs) {
        mark(&mut on, r, On::Arc);
    }
    // the segment `by` further on, and the one as far back (None: past an end)
    let on_by = |k: usize, by: usize| if k + by < n { Some(k + by) } else { closed.then(|| (k + by) % n) };
    let back_by = |k: usize, by: usize| if k >= by { Some(k - by) } else { closed.then(|| (k + n - by % n) % n) };
    // the few points about where a curve bends the most or the least are on a circle: a short arc within a stretch of a
    // curve is its own, on one side of it four segments at least
    let mut curve = vec![false; n];
    let mut stretches = free(&on, watch);
    // (one going on past the point a closed profile begins at is one)
    if closed
        && stretches.len() > 1
        && stretches.first().is_some_and(|r| r.start == 0)
        && let Some(last) = stretches.pop_if(|r| r.end == n)
    {
        stretches[0] = last.start..n + stretches[0].end;
    }
    for r in watch.watched(stretches).filter(|r| r.len() >= LEAST) {
        watch.watched(r).for_each(|k| curve[k % n] = true);
    }
    for r in watch.watched(&arcs).filter(|r| r.len() < 2 * ARC_LEAST) {
        let (before, after) = (back_by(r.start, 1), on_by((r.end - 1) % n, 1));
        let within = [before, after].iter().all(|k| k.is_some_and(|k| on[k] == On::Neither));
        if within && [before, after].iter().any(|k| k.is_some_and(|k| curve[k])) {
            mark(&mut on, r, On::Neither);
        }
    }
    // a plane where a stretch on no arc begins or ends, or within it: long beside the next segments, the profile turning into
    // it by far less than the lengths ask
    let long = watch.map_indices(n, |k| apart(points[k], points[k + 1]));
    if watch.stopped() {
        return on;
    }
    // how far the profile turns into segment `k` from the one before it
    let turn = |k: usize| turned(points[if k > 0 { k - 1 } else { n - 1 }], points[k], points[k + 1]);
    let free = |k: Option<usize>| k.filter(|&k| on[k] == On::Neither);
    let (forth, back): (&dyn Fn(usize, usize) -> Option<usize>, &dyn Fn(usize, usize) -> Option<usize>) = (&on_by, &back_by);
    // how the profile bends past segment `e` (`step`: on or back), over two stretches as long as `e` one after the other
    let past = |e: usize, step: &dyn Fn(usize, usize) -> Option<usize>| -> Option<[f64; 2]> {
        let mut k = free(step(e, 1))?;
        let mut bends = [0.0; 2];
        for bend in &mut bends {
            let (mut by, mut span) = (0.0, 0.0);
            while span < long[e] {
                let next = free(step(k, 1)).filter(|&next| next != e && !watch.ticks(1))?;
                by += turn(if step(k, 1) == on_by(k, 1) { next } else { k });
                span += 0.5 * (long[k] + long[next]);
                k = next;
            }
            *bend = by / span;
        }
        Some(bends)
    };
    // cut finely, a curve bends less about that point, or about its end, than the rounding shows, and many chords are one
    // panel: the curvature falls evenly towards it all the same, and its fall says how far the profile turns within
    let hidden = |e: usize| {
        let sides = [past(e, forth), past(e, back)];
        let fade = |[near, far]: [f64; 2]| near / far < FADES && near / far > 0.0;
        let (bend, reach) = match sides {
            [Some(a), Some(b)] if fade(a) && fade(b) && a[0] * b[0] < 0.0 => (a[0].abs().max(b[0].abs()), 0.5 * long[e]),
            [Some(a), None] | [None, Some(a)] if fade(a) => (a[0].abs(), long[e]),
            _ => return false,
        };
        // (the stretch `bend` is of has its middle half of `e` past its end)
        bend * reach * reach / (2.0 * reach + long[e]) < UNSEEN * slack.get(e).copied().unwrap_or(0.0)
    };
    let mut lines = Vec::new();
    for e in watch.indices(n) {
        if on[e] != On::Neither {
            continue;
        }
        // towards the segments after it, and those before it: the next one and the one past it, over two joints
        // (a joint is told by the later of its two segments)
        let after = [1, 2, 3].map(|by| free(on_by(e, by)));
        let before = [1, 2, 3].map(|by| free(back_by(e, by)));
        let flat = [(after, true), (before, false)].map(|(side, on)| match side {
            [Some(a), Some(b), _] => {
                let (joint, next) = if on { (a, b) } else { (e, a) };
                let (here, there) = (turn(joint) / (long[e] + long[a]), turn(next) / (long[a] + long[b]));
                Some(long[e] > LONG * long[a] && here / there < TURNS_IN && here / there > -0.1)
            }
            _ => None,
        });
        // where a curve goes over from one hand to the other the two chords about the point are one line, as long as both; the
        // curvature falls towards it from either side, as an arc's does not towards a plane
        let fades = [(after, true), (before, false)].map(|(side, on)| match side {
            [Some(a), Some(b), Some(c)] => {
                let bend = |s: usize, t: usize| turn(if on { t } else { s }) / (long[s] + long[t]);
                let (near, far) = (bend(a, b), bend(b, c));
                Some(long[e] < CHORDS * long[a] && near / far < FADES && near / far > 0.0)
            }
            _ => None,
        });
        let over = fades != [None, None]
            && fades.iter().all(|f| f.unwrap_or(true))
            && back_by(e, 1).is_some()
            && on_by(e, 1).is_some_and(|next| turn(e) * turn(next) < 0.0);
        // within a stretch both sides must say so
        if !over && flat != [None, None] && flat.iter().all(|f| f.unwrap_or(true)) && !hidden(e) {
            lines.push(e);
        }
    }
    for e in lines {
        on[e] = On::Line;
    }
    on
}

/// Whether the profile has a corner between its segments `s` and `t`: it turns there by more than CORNER, and many times
/// what it does at the points before and after. A coarse mesh turns as much, at every point.
fn corner(chain: &Chain, s: usize, t: usize) -> bool {
    let n = chain.segments.len();
    let points = &chain.points;
    // how far it turns between two segments, for their lengths; none between two that do not meet
    let bend = |s: Option<usize>, t: Option<usize>| match (s, t) {
        (Some(s), Some(t)) => {
            let (a, b, c) = (points[s], points[t], points[t + 1]);
            let by = turned(a, b, c).abs();
            (by, by / (apart(a, b) + apart(b, c)))
        }
        _ => (0.0, 0.0),
    };
    let before = if s > 0 { Some(s - 1) } else { chain.closed.then_some(n - 1) };
    let after = if t + 1 < n { Some(t + 1) } else { chain.closed.then_some(0) };
    let (by, here) = bend(Some(s), Some(t));
    by > CORNER && here > CORNERED * bend(before, Some(s)).1.max(bend(Some(t), after).1)
}

/// The stretches of `chain` on neither a line nor an arc, each the numbers of its segments in order, parted at its corners.
/// One all round is parted in two, as no surface closes on itself here.
fn runs(chain: &Chain, panels: &Panels, rounding: f64, watch: &Watch) -> Vec<Vec<usize>> {
    let known = |held: &Vec<usize>| held.iter().map(|&p| panels.normal[p].1).fold(0.0, f64::max);
    let slack: Vec<f64> = watch.watched(&chain.segments).map(known).collect();
    let on = kinds(&chain.points, &slack, chain.closed, rounding, watch);
    let n = on.len();
    let mut whole: Vec<Vec<usize>> = free(&on, watch).into_iter().map(|r| watch.watched(r).collect()).collect();
    let ends = (whole.first().and_then(|r| r.first()).copied(), whole.last().and_then(|r| r.last()).copied());
    let round = chain.closed && ends == (Some(0), Some(n - 1));
    if round
        && whole.len() > 1
        && let Some(mut last) = whole.pop()
    {
        last.append(&mut whole[0]);
        whole[0] = last;
    }
    let mut out: Vec<Vec<usize>> = Vec::new();
    for run in whole {
        let first = out.len();
        for &s in watch.watched(&run) {
            match out.last_mut() {
                Some(part) if s != run[0] && !part.last().is_some_and(|&l| corner(chain, l, s)) => part.push(s),
                _ => out.push(vec![s]),
            }
        }
        // (stopped, a part may be too short to halve)
        if watch.stopped() {
            return Vec::new();
        }
        // all round: the last part goes on into the first where there is no corner, and one part all round is two halves
        if round && run.len() == n {
            if out.len() > first + 1
                && !corner(chain, n - 1, 0)
                && let Some(mut last) = out.pop()
            {
                last.append(&mut out[first]);
                out[first] = last;
            }
            if out.len() == first + 1 {
                let second = out[first].split_off(n / 2);
                out.push(second);
            }
        }
    }
    watch.watched(out).filter(|r| r.len() >= LEAST).collect()
}

/// Whether the points `run` of `chain` ends in are within `tol` of one line or one circle: a plane or a cylinder holds
/// the face then, and the painter finds it.
fn painted_as_one(chain: &Chain, run: &[usize], tol: f64, watch: &Watch) -> bool {
    let (Some(&first), Some(&last)) = (run.first(), run.last()) else { return true };
    let mut points: Vec<P2> = watch.watched(run).map(|&s| chain.points[s]).collect();
    points.push(chain.points[last + 1]);
    let (a, b, n) = (chain.points[first], chain.points[last + 1], points.len());
    let long = apart(a, b);
    let line = long > tol && watch.watched(&points).all(|p| ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])).abs() <= tol * long);
    line || {
        // the circle nearest them all (Kasa: |p|^2 = 2 c.p + d, least squares), about their middle
        let mid = [0, 1].map(|k| watch.watched(&points).map(|p| p[k]).sum::<f64>() / n as f64);
        let (mut xx, mut xy, mut yy, mut xz, mut yz) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for p in watch.watched(&points) {
            let (x, y) = (p[0] - mid[0], p[1] - mid[1]);
            let z = x * x + y * y;
            (xx, xy, yy, xz, yz) = (xx + x * x, xy + x * y, yy + y * y, xz + x * z, yz + y * z);
        }
        let d = 2.0 * (xx * yy - xy * xy);
        let c = [mid[0] + (xz * yy - yz * xy) / d, mid[1] + (yz * xx - xz * xy) / d];
        let r = watch.watched(&points).map(|&p| apart(p, c)).sum::<f64>() / n as f64;
        r.is_finite() && watch.watched(&points).all(|&p| (apart(p, c) - r).abs() <= tol)
    }
}

impl Walls {
    /// Whether the panels `run` (each once) of wall `own` are a slice of a face curved both ways: at its ends it goes on
    /// smoothly, from two of its panels or more, into one other wall, or nearly all along both into facets about as high. A
    /// fillet or another face along the ends goes on from each panel into panels of its own, and low ones.
    fn sliced(&self, mesh: &Mesh, panels: &Panels, own: usize, run: &[usize], watch: &Watch) -> bool {
        let Some(wall) = self.walls.get(own) else { return true };
        // what each wall beside it goes on along, and the last of the run's panels it went on from, and whether from another
        let mut beside: HashMap<usize, (f64, usize, bool)> = HashMap::default();
        let (mut all, mut deep) = (0.0, 0.0);
        let along = |t: usize| [0, 1, 2].map(|k| dot(mesh.corner(t, k), wall.dir));
        let wide = |[a, b]: [V3; 2]| norm(cross(sub(b, a), wall.dir));
        for &p in watch.watched(run) {
            let ends = watch.watched(panels.facets.get(p)).flat_map(|&t| along(t));
            let (lo, hi) = ends.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), h| (lo.min(h), hi.max(h)));
            for &t in watch.watched(panels.facets.get(p)) {
                let mut open = [true; 3];
                for e in mesh.edges(t) {
                    let q = panels.of[e.neighbor];
                    let k = shared_side(mesh, t, e.neighbor);
                    open[k] = false;
                    if q == p || self.of.get(q).contains(&own) {
                        continue;
                    }
                    let across = wide(side(mesh, t, k));
                    all += across;
                    if e.angle > BEND_MAX {
                        continue;
                    }
                    let [x, y, z] = along(e.neighbor);
                    if x.max(y).max(z) - x.min(y).min(z) >= LOW * (hi - lo) {
                        deep += across;
                    }
                    for &w in self.of.get(q) {
                        let s = beside.entry(w).or_insert((0.0, p, false));
                        *s = (s.0 + across, p, s.2 || s.1 != p);
                    }
                }
                // an open edge of the mesh ends it too
                for k in (0..3).filter(|&k| open[k]) {
                    all += wide(side(mesh, t, k));
                }
            }
        }
        // (any of them: no order counts)
        deep > ENDS * all || watch.watched(beside.values()).any(|s| s.2 && s.0 > SLICE * all)
    }
}

/// A run of a profile as the facets beside it are held against: its points, and how far off each segment the face may
/// lie between its ends.
struct Seen<'a> {
    wall: &'a Wall,
    points: Vec<P2>,
    sag: Vec<f64>,
}

impl<'a> Seen<'a> {
    fn of(wall: &'a Wall, chain: &Chain, run: &[usize], rounding: f64, watch: &Watch) -> Seen<'a> {
        let n = chain.points.len();
        let mut points: Vec<P2> = watch.map(run, |&s| chain.points[s]);
        points.extend(run.last().map(|&s| chain.points[(s + 1) % n]));
        let heading = |k: usize| (points[k + 1][1] - points[k][1]).atan2(points[k + 1][0] - points[k][0]);
        let turn = |k: usize| {
            let by = (heading(k) - heading(k - 1)).abs();
            by.min(std::f64::consts::TAU - by)
        };
        let sag = watch.map_indices(run.len(), |k| {
            let turns = if k > 0 { turn(k) } else { 0.0f64 }.max(if k + 1 < run.len() { turn(k + 1) } else { 0.0 });
            KNOWN * rounding + SAGS * apart(points[k], points[k + 1]) * turns / 8.0
        });
        Seen { wall, points, sag }
    }

    /// The segment the corner `p` lies on, of those NEAR `from`, the nearest first.
    fn on(&self, p: V3, from: usize) -> Option<usize> {
        let p = self.wall.seen(p);
        let holds = |k: usize| {
            let (Some(&a), Some(&b), Some(&sag)) = (self.points.get(k), self.points.get(k + 1), self.sag.get(k)) else { return false };
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let s = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            apart(p, [a[0] + s * dx, a[1] + s * dy]) <= sag
        };
        (0..=NEAR).flat_map(|k| [from.checked_sub(k), Some(from + k)]).flatten().find(|&k| holds(k))
    }

    /// `facets` (each with its segment) and the facets reached from them that lie on the profile too, none `taken`: those round
    /// a hole, whose corners lie between the panels' and whose edges run askew.
    fn with_holes(&self, mesh: &Mesh, facets: &mut Vec<(usize, usize)>, taken: &mut [bool], barriers: Option<&Barriers>, watch: &Watch) {
        for &(t, _) in watch.watched(&*facets) {
            taken[t] = true;
        }
        let steep = BEND_MAX.to_radians().sin();
        let mut k = 0;
        while let Some(&(t, from)) = facets.get(k) {
            if watch.ticks(1) {
                return;
            }
            k += 1;
            for (i, e) in mesh.edges(t).iter().enumerate() {
                let n = e.neighbor;
                if taken[n] || e.angle > BEND_MAX || mesh.degenerate[n] || barriers.is_some_and(|b| b.shut(t, i)) {
                    continue;
                }
                if dot(mesh.normals[n], self.wall.dir).abs() > steep {
                    continue;
                }
                let on = [0, 1, 2].map(|c| self.on(mesh.corner(n, c), from));
                if let [Some(at), Some(_), Some(_)] = on {
                    taken[n] = true;
                    facets.push((n, at));
                }
            }
        }
    }
}

/// The faces of `mesh` that are linear extrusions of a profile that is no line or arc, read from its facets (see the module),
/// each with the facets it holds, all within the mesh's tolerance: none where there is no such face, or where the mesh's
/// vertices do not lie on it. No facet is in two. None is read across an edge of `barriers`.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota.
pub fn extrusions(mesh: &Mesh, barriers: Option<&Barriers>, watch: &Watch) -> Result<Vec<Patched>, Error> {
    // (no corner off the origin: nothing to round, no face)
    if !(mesh.rounding > 0.0 && mesh.rounding.is_finite()) {
        return Ok(Vec::new());
    }
    let mut held = watch.charge("the extrusions");
    let panels = Panels::of(mesh, barriers, watch)?;
    held.set(panels.bytes());
    let creases = creases(mesh, &panels, barriers, watch)?;
    held.set(panels.bytes() + vec_bytes(&creases));
    let walls = walls(mesh, &panels, &creases, watch)?;
    let kept = panels.bytes() + vec_bytes(&creases) + walls.of.bytes();
    held.set(kept + mesh.count);
    watch.check()?;
    let mut taken = vec![false; mesh.count];
    let mut out: Vec<Patched> = Vec::new();
    let mut found = 0;
    for (w, wall) in watch.watched(walls.walls.iter().enumerate()) {
        for chain in watch.watched(&wall.chains) {
            for run in runs(chain, &panels, mesh.rounding, watch) {
                watch.check()?;
                if painted_as_one(chain, &run, mesh.exact(), watch) {
                    continue;
                }
                let own: Vec<usize> = watch.watched(&run).flat_map(|&s| chain.segments[s].iter().copied()).collect();
                if walls.sliced(mesh, &panels, w, &own, watch) {
                    continue;
                }
                let mut facets: Vec<(usize, usize)> = Vec::new();
                for (k, &s) in watch.watched(run.iter().enumerate()) {
                    for &p in &chain.segments[s] {
                        facets.extend(watch.watched(panels.facets.get(p)).filter(|&&t| !taken[t]).map(|&t| (t, k)));
                    }
                }
                Seen::of(wall, chain, &run, mesh.rounding, watch).with_holes(mesh, &mut facets, &mut taken, barriers, watch);
                let all: Vec<usize> = watch.watched(&facets).map(|f| f.0).collect();
                watch.check()?;
                for part in mesh.parts(&all, watch) {
                    match fitted(mesh, &part, watch)? {
                        Some(surface) => {
                            found += part.len() * size_of::<usize>() + surface.bytes();
                            out.push(Patched { surface, facets: part, tol: mesh.exact() });
                        }
                        // the painter's to paint
                        None => watch.watched(&part).for_each(|&t| taken[t] = false),
                    }
                }
                held.set(kept + mesh.count + found);
                watch.check()?;
            }
        }
    }
    watch.check()?;
    Ok(out)
}

/// The extrusion that holds `facets` within the mesh's tolerance, of the fewest control points that turn as they do (None: no one
/// does). One refused as unsolved may hold them and not run as they do: a finer one can.
fn fitted(mesh: &Mesh, facets: &[usize], watch: &Watch) -> Result<Option<Nurbs>, Error> {
    if facets.len() < LEAST {
        return Ok(None);
    }
    for share in TIGHTER {
        match patch::fit_extruded(mesh, facets, share * mesh.exact(), watch) {
            Ok(p) => return Ok(Some(p.surface)),
            Err(Unfit::Stopped(e)) => return Err(e),
            Err(Unfit::Loose { .. } | Unfit::Unsolved) => {}
            Err(_) => return Ok(None),
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// The one stretch all round a closed profile is two halves. Stopped at any ask while its segments, more than the watch
    /// lets pass between two asks, are put together, half of them may not be there: nothing is halved then.
    #[test]
    fn a_long_closed_profile_stops_when_told() {
        let n = 5000;
        let at = |i: usize| std::f64::consts::TAU * (i % n) as f64 / n as f64;
        let points = (0..=n).map(at).map(|a| [30.0 * a.cos(), 18.0 * a.sin()]).collect();
        let chain = Chain { points, segments: (0..n).map(|i| vec![i]).collect(), closed: true };
        let none = Lists { from: Vec::new(), items: Vec::new() };
        let panels = Panels { of: Vec::new(), facets: none, normal: vec![([1.0, 0.0, 0.0], 0.0); n] };
        // (each time from the same count of the thread's iterations)
        let read = |cancelled: &(dyn Fn() -> bool + Sync)| {
            Watch::none().ticks(usize::MAX);
            runs(&chain, &panels, 4e-6, &Watch::new(cancelled, &|_| {}))
        };
        let asks = AtomicUsize::new(0);
        let whole = read(&|| {
            asks.fetch_add(1, Ordering::Relaxed);
            false
        });
        assert_eq!(whole.iter().map(Vec::len).collect::<Vec<_>>(), [n / 2, n / 2]);
        let total = asks.load(Ordering::Relaxed);
        for ask in total - 20..=total {
            let asked = AtomicUsize::new(0);
            let left = read(&|| asked.fetch_add(1, Ordering::Relaxed) + 1 >= ask);
            assert!(left.iter().map(Vec::len).sum::<usize>() <= n, "stopped at ask {ask} of {total}");
        }
    }
}
