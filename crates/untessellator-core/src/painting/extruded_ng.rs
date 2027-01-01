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
//!
//! The same walls and profiles tell the planes and cylinders standing in them, where the chords of an arc say that it is one
//! ([`standing`], read by the NG flow always; 9 there).

use super::super::fit_ng::fit_region_as;
use super::super::mesh::Edge;
use super::super::patch::{self, Refused as Unfit};
use super::super::watch::{Charge, map_bytes, vec_bytes};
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
/// A profile goes on otherwise past two chords where it turns by this share more or less than between them, or the next
/// segment is half this share longer or shorter.
const OTHERWISE: f64 = 0.1;
/// A bend of a profile this many times the most its file's arcs turn from chord to chord is an edge between two faces.
const SHARPER: f64 = 1.05;
/// Equal chords turning this many times as far as a smaller arc's of the file are the sides of a polygon, and a facet reaching
/// this many times as far round a cylinder as the arc it is read from turns is a flat cut into it.
const POLYGON: f64 = 3.0;
/// A segment the profile turns the same way at both ends of, by less (degrees), is a chord of a curve no circle holds, as of a gear's
/// flank, and no plane's.
const CURVING: f64 = 10.0;
/// The cosine of the angle within which two axes are one arc's: the arc's own is told by its walls' edges.
const ALONG: f64 = 0.999;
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

impl Chain {
    /// The length of segment `k` (a closed one counted on round).
    fn long(&self, k: usize) -> f64 {
        let k = k % self.segments.len();
        apart(self.points[k], self.points[k + 1])
    }

    /// How far the profile turns into segment `k` from the one before it (None: it begins or ends there).
    fn turn(&self, k: usize) -> Option<f64> {
        let n = self.segments.len();
        let k = if self.closed { k % n } else { k };
        let before = if k > 0 { k - 1 } else { n - 1 };
        ((self.closed || k > 0) && k < n).then(|| turned(self.points[before], self.points[k], self.points[k + 1]))
    }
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
    farthest(i + ARC_LEAST, last, watch, holds)
}

/// The farthest of `good` to `last` that `holds`, as `good` does and each one before it: the way there doubled while it
/// holds, then halved in on.
fn farthest(good: usize, last: usize, watch: &Watch, holds: impl Fn(usize) -> bool) -> usize {
    let (mut good, mut bad) = (good, last + 1);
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
    let (a, b) = (chain.points[first], chain.points[last + 1]);
    let long = apart(a, b);
    let line = long > tol && watch.watched(&points).all(|p| ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])).abs() <= tol * long);
    line || { nearest_circle(&points, watch).is_some_and(|(c, r)| watch.watched(&points).all(|&p| (apart(p, c) - r).abs() <= tol)) }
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

/// The panels and walls of a mesh, and the bytes they take.
struct Profiles {
    panels: Panels,
    walls: Walls,
    kept: usize,
}

impl Profiles {
    /// Steps 1 to 3 (None: no corner is off the origin, so there is nothing to round, and no face).
    fn of(mesh: &Mesh, barriers: Option<&Barriers>, held: &mut Charge, watch: &Watch) -> Result<Option<Self>, Error> {
        if !(mesh.rounding > 0.0 && mesh.rounding.is_finite()) {
            return Ok(None);
        }
        let panels = Panels::of(mesh, barriers, watch)?;
        held.set(panels.bytes());
        let creases = creases(mesh, &panels, barriers, watch)?;
        held.set(panels.bytes() + vec_bytes(&creases));
        let walls = walls(mesh, &panels, &creases, watch)?;
        let kept = panels.bytes() + vec_bytes(&creases) + walls.of.bytes();
        held.set(kept + mesh.count);
        watch.check()?;
        Ok(Some(Self { panels, walls, kept }))
    }
}

/// The faces of `mesh` that are linear extrusions of a profile that is no line or arc, read from its facets (see the module),
/// each with the facets it holds, all within the mesh's tolerance: none where there is no such face, or where the mesh's
/// vertices do not lie on it. No facet is in two. None is read across an edge of `barriers`.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota.
pub fn extrusions(mesh: &Mesh, barriers: Option<&Barriers>, watch: &Watch) -> Result<Vec<Patched>, Error> {
    let mut held = watch.charge("the extrusions");
    let Some(Profiles { panels, walls, kept }) = Profiles::of(mesh, barriers, &mut held, watch)? else { return Ok(Vec::new()) };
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

/// A stretch of a profile on one face: its segments (`from` the first, `long` of them, round past the last in a closed
/// one), and the circle they are equal chords of (None: one segment alone).
struct Stretch {
    from: usize,
    long: usize,
    circle: Option<(P2, f64)>,
    /// Its longest segment.
    widest: f64,
}

/// The stretches of `chain` that are equal chords of one circle, two or more, and the segments between them, each one
/// alone. A mesher parts an arc into chords as long as each other, and the next face's are another length, or turn by
/// another angle: that says where one arc ends and the next begins, or a plane, however slowly the circle itself is left.
/// Two stretches one circle holds are one.
fn stretches(chain: &Chain, rounding: f64, watch: &Watch) -> Vec<Stretch> {
    let n = chain.segments.len();
    // (a closed one round and round, so that a stretch may go on past its last point)
    let round = if chain.closed { 3 * n + 1 } else { n + 1 };
    let own = if chain.closed { &chain.points[..n] } else { &chain.points[..] };
    let points: Vec<P2> = watch.watched(own.iter().cycle().take(round)).copied().collect();
    let long: Vec<f64> = watch.watched(points.windows(2)).map(|w| apart(w[0], w[1])).collect();
    // (told to stop, it has not all of them)
    if long.len() + 1 < round {
        return Vec::new();
    }
    let equal = |j: usize, k: usize| (long[j] - long[k]).abs() <= KNOWN * rounding;
    // the circle the points `i` to `j` are on (all round, each point once), bowed by more than they may be off it
    let circle = |i: usize, j: usize| {
        let on = &points[i..=j.min(i + n - usize::from(chain.closed))];
        let (c, r) = nearest_circle(on, watch)?;
        let across = ((j - i) as f64 * long[i]).min(2.0 * r);
        let holds = across * across / (8.0 * r) > ROUND * rounding && watch.watched(on).all(|&p| (apart(p, c) - r).abs() <= ROUND * rounding);
        holds.then_some((c, r))
    };
    // whether `a` and `b`, which goes on from it, are on one circle: the longer one's own goes on through the other's points
    // (one nearest the points of both would share what one of them is off between them), as near as it is known there: what
    // rounding leaves open of a circle grows as the square of how far it goes on. The side of a flat cut into the circle has
    // its ends on it too, and is much longer than the chords of the arcs beside it
    let one = |a: &Stretch, b: &Stretch| {
        let (on, other) = if a.long < b.long { (b, a) } else { (a, b) };
        let other = points[other.from..].iter().take(other.long + 1);
        let [all, known] = [a.long as f64 * long[a.from] + b.long as f64 * long[b.from], on.long as f64 * long[on.from]];
        let near = ROUND * rounding * (all / known).powi(2);
        let flat = |side: &Stretch, arc: &Stretch| arc.circle.is_some() && side.widest > POLYGON * arc.widest;
        !flat(a, b) && !flat(b, a) && on.circle.is_some_and(|(c, r)| watch.watched(other).all(|&p| (apart(p, c) - r).abs() <= near))
    };
    let both = |a: &Stretch, b: &Stretch| Stretch {
        from: a.from,
        long: a.long + b.long,
        circle: circle(a.from, a.from + a.long + b.long).or(a.circle).or(b.circle),
        widest: a.widest.max(b.widest),
    };
    // a closed one from where a stretch begins
    let first = if chain.closed { (1..n).find(|&k| !equal(k - 1, k)).unwrap_or(0) } else { 0 };
    let mut out: Vec<Stretch> = Vec::new();
    let mut i = first;
    while i < first + n && !watch.ticks(1) {
        // the segments from `i` on that are its equals, as far as they are on one circle
        let end = watch.watched(i + 1..first + n).find(|&j| !equal(i, j)).unwrap_or(first + n);
        let j = farthest(i + 1, end, watch, |j| circle(i, j).is_some());
        let own = Stretch { from: i, long: j - i, circle: circle(i, j).filter(|_| j > i + 1), widest: long[i] };
        match out.last_mut() {
            Some(last) if one(last, &own) => *last = both(last, &own),
            _ => out.push(own),
        }
        i = j;
    }
    // and the last with the first, which may then go on in the one after it: an odd chord alone joins an arc, not two at once
    while chain.closed && out.len() > 1 && !watch.ticks(1) {
        let (next, last) = (&out[0], &out[out.len() - 1]);
        if one(last, next) {
            out[0] = both(last, next);
            out.pop();
        } else if one(next, &out[1]) {
            out[1] = both(next, &out[1]);
            out.remove(0);
        } else {
            break;
        }
    }
    out
}

/// How far a file's arcs turn from one chord to the next: the most any with chords as long does, the longest first, and the
/// least any as small does, the smallest first.
struct Turns {
    by_chord: Vec<(f64, f64)>,
    by_radius: Vec<(f64, f64)>,
}

impl Turns {
    /// Of arcs of more than two chords: the length of each one's chords, its radius, and its turn from one to the next.
    fn of(arcs: &[(f64, f64, f64)], watch: &Watch) -> Self {
        let mut by_radius = watch.map(arcs, |a| (a.1, a.2));
        by_radius.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut least = f64::INFINITY;
        watch.watched(&mut by_radius).for_each(|a| (least, a.1) = (least.min(a.1), least.min(a.1)));
        let mut turns = Self { by_chord: Vec::new(), by_radius };
        // (a polygon's sides say nothing of how arcs are cut)
        let mut by_chord: Vec<(f64, f64)> = watch.watched(arcs).filter(|a| !turns.polygon(a.2, a.1)).map(|a| (a.0, a.2)).collect();
        by_chord.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        let mut most = 0.0f64;
        watch.watched(&mut by_chord).for_each(|a| (most, a.1) = (most.max(a.1), most.max(a.1)));
        turns.by_chord = by_chord;
        turns
    }

    /// Whether a profile turning by `turn` between two segments, `long` the shorter, may be within one arc as the file cuts
    /// them: chords as long turn no less (and where it has no arc, nothing tells). Only the smallest arcs, whose chords a mesher
    /// cuts no shorter, turn by more.
    fn within(&self, turn: f64, long: f64) -> bool {
        let as_long = self.by_chord.partition_point(|a| a.0 >= long).max(1);
        self.by_chord.get(as_long - 1).is_none_or(|a| turn.abs() <= SHARPER * a.1)
    }

    /// Whether equal chords of a circle of `radius`, turning by `turn` from one to the next, are a polygon's sides and no
    /// arc: a mesher cuts the larger arc as finely as the smaller or finer, so that none turns much farther than a smaller.
    fn polygon(&self, turn: f64, radius: f64) -> bool {
        let as_small = self.by_radius.partition_point(|a| a.0 <= radius);
        as_small > 0 && self.by_radius.get(as_small - 1).is_some_and(|a| turn.abs() > POLYGON * a.1)
    }
}

/// One profile of a wall, told apart into its faces.
struct Told<'a> {
    mesh: &'a Mesh,
    profiles: &'a Profiles,
    turns: &'a Turns,
    /// The wall it is of, its number.
    wall: usize,
    chain: &'a Chain,
    parts: &'a [Stretch],
    watch: &'a Watch<'a>,
}

impl Told<'_> {
    /// The facets of `s` where they are the whole face (None: not): what goes on smoothly from them is the same wall, or with
    /// `beside` the same circle beside it ([`grown`] takes it in), and everywhere else along their rims the mesh bends by more
    /// than BEND_MAX.
    fn whole(&self, s: &Stretch, beside: bool) -> Option<Vec<usize>> {
        let Profiles { panels, walls, .. } = self.profiles;
        let segments = &self.chain.segments;
        let own = self.watch.watched(s.from..s.from + s.long).flat_map(|k| &segments[k % segments.len()]);
        let own: Vec<usize> = own.flat_map(|&p| panels.facets.get(p)).copied().collect();
        let wall = walls.walls.get(self.wall)?;
        let goes_on = |t: usize| {
            let on = |(c, r): (P2, f64)| (0..3).all(|k| (apart(wall.seen(self.mesh.corner(t, k)), c) - r).abs() <= 4.0 * ROUND * self.mesh.rounding);
            beside && s.circle.is_some_and(on)
        };
        let ends = |e: &Edge| e.angle > BEND_MAX || walls.of.get(panels.of[e.neighbor]).contains(&self.wall) || goes_on(e.neighbor);
        self.watch.watched(&own).all(|&t| self.mesh.edges(t).iter().all(ends)).then_some(own)
    }

    /// Whether `s` is an arc, not a polygon's sides. Two chords, unlike three, may as well be two planes of one size: they are
    /// one where they turn no more than the file's arcs of more chords do, and the profile goes on otherwise on both sides at
    /// once.
    fn arc(&self, s: &Stretch) -> bool {
        let (chain, last) = (self.chain, s.from + s.long - 1);
        let (long, turn) = (chain.long(s.from), chain.turn(s.from + 1).unwrap_or(0.0));
        // from a chord of `s` to the segment `next` beside it, turning by `into`
        let otherwise = |next: usize, into: Option<f64>| {
            into.is_none_or(|t| (t - turn).abs() > OTHERWISE * turn.abs() || (chain.long(next) - long).abs() > 0.5 * OTHERWISE * long)
        };
        s.circle.is_some_and(|(_, radius)| !self.turns.polygon(turn, radius))
            && (s.long > 2
                || self.turns.within(turn, long)
                    && otherwise(s.from + chain.segments.len() - 1, chain.turn(s.from))
                    && otherwise(last + 1, chain.turn(last + 1)))
    }

    /// The facets of stretch `k`, a segment alone, by the arc beside it they go on from, where it is the last chord of the one
    /// and the first of the other: two arcs bending against each other meet in the middle of a line. It is as long as the two
    /// chords, and the point between them is on both circles. (An arc may be in chords of several lengths: those beside it count.)
    fn parted(&self, k: usize, arcs: &[Option<Vec<usize>>]) -> Option<[Vec<usize>; 2]> {
        let (chain, n) = (self.chain, self.parts.len());
        let s = self.parts.get(k).filter(|s| s.long == 1)?;
        if !chain.closed && (k == 0 || k + 1 == n) {
            return None;
        }
        let beside = [(k + n - 1) % n, (k + 1) % n];
        let [one, other] = beside.map(|b| self.parts.get(b).filter(|_| arcs[b].is_some()));
        let (one, other) = (one?, other?);
        let (from, to) = (chain.points[s.from % chain.segments.len()], chain.points[s.from % chain.segments.len() + 1]);
        let (first, long) = (chain.long(one.from + one.long - 1), chain.long(s.from));
        let way = [(to[0] - from[0]) / long, (to[1] - from[1]) / long];
        let middle = [from[0] + first * way[0], from[1] + first * way[1]];
        let near = ROUND * self.mesh.rounding;
        let on = |s: &Stretch| s.circle.is_some_and(|(c, r)| (apart(middle, c) - r).abs() <= near);
        if (long - first - chain.long(other.from)).abs() > near || !on(one) || !on(other) {
            return None;
        }
        let wall = &self.profiles.walls.walls[self.wall];
        let mut out = [Vec::new(), Vec::new()];
        for t in self.watch.watched(self.whole(s, false)?) {
            let along = [0, 1, 2].map(|c| {
                let p = wall.seen(self.mesh.corner(t, c));
                (p[0] - from[0]) * way[0] + (p[1] - from[1]) * way[1] - first
            });
            // (one over the middle is of neither)
            let side = if along.iter().all(|&a| a <= near) {
                0
            } else if along.iter().all(|&a| a >= -near) {
                1
            } else {
                return None;
            };
            out[side].push(t);
        }
        Some(out)
    }

    /// The profile's faces, each with its facets, and whether it goes on beside them.
    fn faces(&self) -> Vec<(Surface, Vec<usize>, bool)> {
        let (watch, chain, n) = (self.watch, self.chain, self.parts.len());
        let mut arcs = watch.map(self.parts, |s| if self.arc(s) { self.whole(s, false) } else { None });
        let parted = watch.map_indices(n, |k| self.parted(k, &arcs));
        for (k, [one, other]) in watch.watched(parted.iter().enumerate()).filter_map(|(k, p)| Some((k, p.as_ref()?))) {
            for (beside, own) in [(k + n - 1, one), (k + 1, other)] {
                if let Some(arc) = &mut arcs[beside % n] {
                    arc.extend(own);
                }
            }
        }
        // the parts before and after part `k` (None: an open profile begins or ends there), and whether one is an arc
        let before = |k: usize| k.checked_sub(1).or_else(|| chain.closed.then_some(n - 1));
        let after = |k: usize| if k + 1 < n { Some(k + 1) } else { chain.closed.then_some(0) };
        let arc = |part: Option<usize>| part.is_some_and(|p| arcs[p].is_some());
        // whether the face of a segment alone ends where the profile turns into segment `into`, from or to the part `beside`: at an
        // arc, at the profile's end, or at a bend no arc of the file's has
        let ends = |into: usize, beside: Option<usize>| {
            chain.turn(into).is_none_or(|t| {
                let long = chain.long(into).min(chain.long(into + chain.segments.len() - 1));
                arc(beside) || !self.turns.within(t, long)
            })
        };
        // whether segment `m`, between the parts `beside`, is a chord of a curve that is no arc
        let curving = |m: usize, beside: [Option<usize>; 2]| {
            // (at the profile's end, by the two turns next to it)
            let turns = match [chain.turn(m), chain.turn(m + 1)] {
                [None, after] => [after, chain.turn(m + 2)],
                [before, None] => [chain.turn((m + chain.segments.len() - 1) % chain.segments.len()), before],
                both => both,
            };
            let turns = turns.map(|t| t.unwrap_or(0.0).to_degrees());
            !beside.into_iter().any(arc) && turns[0] * turns[1] > 0.0 && turns.iter().all(|t| t.abs() < CURVING)
        };
        // (strips one after the other are joined into one panel as far as each may be off its own direction, so a wall a little
        // bowed is a panel too: a plane is one only where its corners are on it)
        let near = (4.0 * ROUND * self.mesh.rounding).min(self.mesh.exact());
        let flat = |on: &Surface, own: &[usize]| watch.watched(own).all(|&t| (0..3).all(|k| on.distance(self.mesh.corner(t, k)).abs() <= near));
        let wall = &self.profiles.walls.walls[self.wall];
        let mut out = Vec::new();
        for (k, s) in watch.watched(self.parts.iter().enumerate()) {
            // (an arc of three chords or more that goes on beside the wall says nothing of the segments beside it in the wall)
            let beside = arcs[k].is_none();
            let own = arcs[k].clone().or_else(|| if s.long > 2 && self.arc(s) { self.whole(s, true) } else { None });
            if let (Some(own), Some((c, radius))) = (own, s.circle) {
                let point = add(scale(wall.frame[0], c[0]), scale(wall.frame[1], c[1]));
                out.push((Surface::Cylinder { axis: wall.dir, point, radius }, own, beside));
                continue;
            }
            // (two of one length may be no arc; three are, and only not all of its facets)
            for m in s.from..s.from + if s.long > 2 || parted[k].is_some() { 0 } else { s.long } {
                let beside = [if m == s.from { before(k) } else { Some(k) }, if m + 1 == s.from + s.long { after(k) } else { Some(k) }];
                if !curving(m, beside)
                    && ends(m, beside[0])
                    && ends(m + 1, beside[1])
                    && let Some(own) = self.whole(&Stretch { from: m, long: 1, circle: None, widest: chain.long(m) }, false)
                    // (of all its facets: a sliver's own normal may miss the faces beside it)
                    && let Some(fit) = fit_region_as(Kind::Plane, &own, self.mesh, self.mesh.exact(), watch)
                    && flat(&fit.surface, &own)
                {
                    out.push((fit.surface, own, false));
                }
            }
        }
        out
    }
}

/// The cylinders `arcs`, each with the facets it goes on in over smooth edges: those whose corners are on it to the file's
/// rounding, none of them `taken`. A mesher cuts a round face in two halves of other chords, ends it in an odd one, or cuts a
/// part of it in rows, and a profile's arc ends there, the face does not. Of another arc it takes all facets or none, and of a
/// panel too: a plane that touches the cylinder may hold a needle along their edge whose corners are on both, and the corners
/// of a flat cut into it are on it, the flat reaching much farther round ([`POLYGON`]) than a chord. One that goes on
/// within the mesh's tolerance in facets of no wall is not whole, and is left to the painter; the arcs it took are as they were.
fn grown(
    mesh: &Mesh,
    barriers: Option<&Barriers>,
    mut arcs: Vec<(Surface, Vec<usize>, bool)>,
    taken: &[bool],
    Profiles { panels, walls, .. }: &Profiles,
    watch: &Watch,
) -> Vec<(Surface, Vec<usize>, bool)> {
    const NONE: u32 = u32::MAX;
    let mut of = vec![NONE; mesh.count];
    for (i, (_, own, _)) in watch.watched(arcs.iter().enumerate()) {
        watch.watched(own).for_each(|&t| of[t] = i as u32);
    }
    for i in watch.indices(arcs.len()) {
        let (surface, mut own, beside) = std::mem::replace(&mut arcs[i], (Surface::Plane { origin: [0.0; 3], normal: [0.0; 3] }, Vec::new(), false));
        let off = |t: usize| (0..3).map(|k| surface.distance(mesh.corner(t, k)).abs()).fold(0.0, f64::max);
        let on = |off: f64| off <= 4.0 * ROUND * mesh.rounding;
        // how far round a facet reaches, the widest two corners seen from the axis
        let round = |t: usize| {
            let Surface::Cylinder { axis, point, .. } = surface else { return 0.0 };
            let out = [0, 1, 2].map(|k| {
                let from = sub(mesh.corner(t, k), point);
                sub(from, scale(axis, dot(from, axis)))
            });
            [(0, 1), (1, 2), (2, 0)].map(|(a, b)| norm(cross(out[a], out[b])).atan2(dot(out[a], out[b]))).into_iter().fold(0.0, f64::max)
        };
        let widest = POLYGON * watch.watched(&own).map(|&t| round(t)).fold(0.0, f64::max);
        // (how far the farthest facet of a panel is off)
        let mut panel_off: HashMap<usize, f64> = HashMap::default();
        // (the arcs it took, each with where its facets begin among its own)
        let mut took: Vec<(usize, Range<usize>)> = Vec::new();
        let (mut k, mut whole) = (0, true);
        while let Some(&t) = own.get(k) {
            if watch.ticks(1) {
                break;
            }
            k += 1;
            for (side, e) in mesh.edges(t).iter().enumerate() {
                let (n, it) = (e.neighbor, of[e.neighbor]);
                // (one read from a part of its wall alone must end at an edge too, not at wider chords of its own circle)
                if beside && it != i as u32 && e.angle > BEND_MAX {
                    whole &= mesh.degenerate[n] || !on(off(n)) || round(n) > widest;
                }
                if it == i as u32 || e.angle > BEND_MAX || taken[n] || barriers.is_some_and(|b| b.shut(t, side)) {
                    continue;
                }
                let p = panels.of[n];
                let far = || watch.watched(panels.facets.get(p)).map(|&t| off(t)).fold(0.0, f64::max);
                let far = *panel_off.entry(p).or_insert_with(far);
                if mesh.degenerate[n] || !on(far) || round(n) > widest {
                    // (one read from a part of its wall alone must end at all its rims, at edges or flats)
                    let other = it != NONE || !walls.of.get(p).is_empty() || far > mesh.exact();
                    whole &= round(n) > widest || !beside && other;
                    continue;
                }
                let more = match arcs.get_mut(it as usize) {
                    None => vec![n],
                    Some((_, other, _)) if watch.watched(other.iter()).all(|&t| !mesh.degenerate[t] && on(off(t))) => {
                        took.push((it as usize, own.len()..own.len() + other.len()));
                        std::mem::take(other)
                    }
                    Some(_) => {
                        whole &= !beside;
                        continue;
                    }
                };
                watch.watched(&more).for_each(|&t| of[t] = i as u32);
                own.extend(more);
            }
        }
        if whole {
            arcs[i] = (surface, own, beside);
        } else {
            // (another arc of the same circle may still take them)
            watch.watched(&own).for_each(|&t| of[t] = NONE);
            for (arc, facets) in watch.watched(took) {
                let back = own[facets].to_vec();
                watch.watched(&back).for_each(|&t| of[t] = arc as u32);
                arcs[arc].1 = back;
            }
        }
    }
    arcs.retain(|(_, own, _)| !own.is_empty());
    arcs
}

/// The faces standing in the walls of `mesh`, read from its facets as its extrusions are ([`extrusions`]): the cylinder
/// of each arc of a wall's profile, told by its chords ([`stretches`]), and the plane of each segment alone that ends on both
/// sides: at such an arc, at the profile's end, or where the profile bends by more than the file's arcs of chords as long do
/// from one to the next ([`Turns`]). Only whole faces, so that nothing is left of one to paint.
///
/// They are told by the file's rounding, not within a tolerance: a wall one facet high is held by many a cone, sphere or
/// torus, over several faces of it, and of two arcs going on into each other either may hold chords of the other.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota.
pub fn standing(mesh: &Mesh, barriers: Option<&Barriers>, watch: &Watch) -> Result<Vec<Region>, Error> {
    let mut held = watch.charge("the standing faces");
    let Some(profiles) = Profiles::of(mesh, barriers, &mut held, watch)? else { return Ok(Vec::new()) };
    let mut kept = profiles.kept + mesh.count;
    // every profile's stretches, and how far the arcs of more than two chords turn
    let mut read: Vec<(usize, &Chain, Vec<Stretch>)> = Vec::new();
    let mut turns: Vec<(f64, f64, f64)> = Vec::new();
    for (w, wall) in watch.watched(profiles.walls.walls.iter().enumerate()) {
        for chain in watch.watched(&wall.chains) {
            let parts = stretches(chain, mesh.rounding, watch);
            let arcs = watch.watched(&parts).filter(|a| a.long > 2).filter_map(|a| Some((a, a.circle?)));
            turns.extend(arcs.map(|(a, (_, radius))| (chain.long(a.from), radius, chain.turn(a.from + 1).unwrap_or(0.0).abs())));
            kept += vec_bytes(&parts) + size_of::<(usize, &Chain, Vec<Stretch>)>();
            read.push((w, chain, parts));
        }
        held.set(kept + vec_bytes(&turns));
        watch.check()?;
    }
    kept += vec_bytes(&turns);
    let turns = Turns::of(&turns, watch);
    let mut taken = vec![false; mesh.count];
    let (mut arcs, mut planes) = (Vec::new(), Vec::new());
    for (wall, chain, parts) in watch.watched(&read) {
        let told = Told { mesh, profiles: &profiles, turns: &turns, wall: *wall, chain, parts, watch };
        for face in told.faces() {
            kept += vec_bytes(&face.1) + size_of::<(Surface, Vec<usize>, bool)>();
            if matches!(face.0, Surface::Plane { .. }) { planes.push(face) } else { arcs.push(face) }
        }
        held.set(kept);
        watch.check()?;
    }
    kept += mesh.count * size_of::<u32>();
    held.set(kept);
    let arcs = grown(mesh, barriers, arcs, &taken, &profiles, watch);
    let mut out: Vec<Region> = Vec::new();
    for (surface, support, _) in watch.watched(arcs.into_iter().chain(planes)) {
        // (a plane may stand in two walls that cross, or be the last chord of an arc)
        if watch.watched(&support).any(|&t| taken[t]) {
            continue;
        }
        watch.watched(&support).for_each(|&t| taken[t] = true);
        kept += size_of::<Region>();
        // (a short arc's own circle may be a little off where the whole face, its rows and both its rims, has it)
        let off = |s: &Surface| watch.watched(&support).flat_map(|&t| [0, 1, 2].map(|k| s.distance(mesh.corner(t, k)).abs())).fold(0.0, f64::max);
        let whole = || fit_region_as(Kind::Cylinder, &support, mesh, mesh.exact(), watch).map(|f| f.surface);
        let surface = match surface {
            Surface::Cylinder { axis, .. } => {
                // (two chords of a wide arc have all their corners on a cylinder lying along the wall as well)
                let along = |w: &Surface| matches!(w, Surface::Cylinder { axis: a, .. } if dot(*a, axis).abs() > ALONG);
                let own = off(&surface);
                if own <= mesh.rounding { surface } else { whole().filter(|w| along(w) && off(w) < own).unwrap_or(surface) }
            }
            _ => surface,
        };
        out.push(Region { surface, support, tol: mesh.exact(), kept: true, cloud: Vec::new() });
    }
    held.set(kept);
    watch.check()?;
    Ok(out)
}

/// The circle nearest `points` (Kasa: |p|^2 = 2 c.p + d, least squares), about their middle (None: they are on a line).
fn nearest_circle(points: &[P2], watch: &Watch) -> Option<(P2, f64)> {
    let n = points.len() as f64;
    let mid = [0, 1].map(|k| watch.watched(points).map(|p| p[k]).sum::<f64>() / n);
    let (mut xx, mut xy, mut yy, mut xz, mut yz) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for p in watch.watched(points) {
        let (x, y) = (p[0] - mid[0], p[1] - mid[1]);
        let z = x * x + y * y;
        (xx, xy, yy, xz, yz) = (xx + x * x, xy + x * y, yy + y * y, xz + x * z, yz + y * z);
    }
    let d = 2.0 * (xx * yy - xy * xy);
    let c = [mid[0] + (xz * yy - yz * xy) / d, mid[1] + (yz * xx - xz * xy) / d];
    let r = watch.watched(points).map(|&p| apart(p, c)).sum::<f64>() / n;
    r.is_finite().then_some((c, r))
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

    /// Of two arcs on one circle, one read from a part of its wall alone and so not whole by itself, the other is the whole round
    /// face whichever comes first: what the first took before it was seen not to be whole is given back.
    #[test]
    fn an_arc_not_whole_gives_back_what_it_took() {
        let (n, r, high) = (48, 8.0, 5.0);
        let at = |i: usize, z: f64| {
            let a = std::f64::consts::TAU * (i % n) as f64 / n as f64;
            [r * a.cos(), r * a.sin(), z]
        };
        let mut facets: Vec<[V3; 3]> = Vec::new();
        for i in 0..n {
            facets.push([at(i, 0.0), at(i + 1, 0.0), at(i + 1, high)]);
            facets.push([at(i, 0.0), at(i + 1, high), at(i, high)]);
        }
        for i in 1..n - 1 {
            facets.push([at(0, high), at(i, high), at(i + 1, high)]);
            facets.push([at(0, 0.0), at(i + 1, 0.0), at(i, 0.0)]);
        }
        let mesh = Mesh::new(facets.into_iter().flatten().flatten().collect()).unwrap();
        let watch = Watch::none();
        let profiles = Profiles::of(&mesh, None, &mut watch.charge("the test's profiles"), &watch).unwrap().expect("a wall");
        let round = Surface::Cylinder { axis: [0.0, 0.0, 1.0], point: [0.0; 3], radius: r };
        let (part, rest) = ((round, (0..16).collect::<Vec<_>>(), true), (round, (16..2 * n).collect::<Vec<_>>(), false));
        for arcs in [vec![part.clone(), rest.clone()], vec![rest, part]] {
            let read = grown(&mesh, None, arcs, &vec![false; mesh.count], &profiles, &watch);
            assert_eq!(read.iter().map(|a| a.1.len()).collect::<Vec<_>>(), [2 * n]);
        }
    }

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
