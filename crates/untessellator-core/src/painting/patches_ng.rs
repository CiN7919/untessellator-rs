//! FREEFORM FACES READ FROM THE FACETS, before anything is painted (pipeline::Options::patches): the faces that bend both
//! ways as no elementary surface does, each one B-spline patch (patch.rs) in place of the many small pieces of tori and
//! cones that hold it within the tolerance.
//!
//! A face is told by where the surface stops going on smoothly, not by its shape:
//!
//! 1. Readings: over each edge between two facets one cubic is laid through the vertices round it. How far they lie off it,
//!    beside how far the mesh bends there, is next to nothing inside a face and jumps where one face goes over into another,
//!    also where the two are tangent and no edge shows (`readings`).
//! 2. Flat pieces are left out: a plane is the painter's (`flats`).
//! 3. A tree: the facets joined two by two, the smoothest border first, a thin strip before two wide pieces, and wide pieces
//!    over a narrow neck last (`Tree`).
//! 4. Pieces: from the tree's tops down, the largest parts one patch holds within the tolerance (`Pieces::cut`). A part that
//!    elementary surfaces hold as closely as the mesh is known is the painter's, whole.
//! 5. What is left between them, strips and slivers above all, goes to the piece beside it whose surface holds it, and two
//!    pieces one net holds become one (`Pieces::joined`).
//! 6. Each piece that is left is fitted again, closer than the tolerance asks where its net stays small (`Pieces::laid`).
//!    A facet with a corner whose nearest point on the patch is farther than the tolerance goes back to the painter.
//!
//! The corners are held as closely as any region's; the face tolerance says how far the surface may wave between them.

use super::super::patch::{self, Patch, Refused as Unfit};
use super::super::watch::{map_bytes, vec_bytes};
use super::loop_ng::tol_of;
use super::*;
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::ops::Range;

/// The cubic laid through the vertices round an edge has this many terms.
const TERMS: usize = 10;
/// The facets round one vertex a reading looks at, spread evenly where it has more: a fan's middle has them all round it, and
/// each of its edges would look at every one.
const CROWD: usize = 64;
/// A cubic through this few vertices more than it has terms says nothing of the surface: the edge is read as neither smooth
/// nor a border, by half of UNTOLD where its facets do not turn to the whole of it where they turn by a crease.
const SPARE: usize = 2;
const UNTOLD: f64 = 0.3;
/// A surface may wave within the tolerance over a length this many tolerances long, and turn by a few degrees as it does: a
/// jump read over a shorter one counts for less, and a piece narrower than this is no face.
const WAVES: f64 = 50.0;
/// The mesh is told to bend where it leaves its tangent plane by more than this share of the tolerance.
const BENDS: f64 = 0.05;
/// Facets are joined over borders read below SMOOTH, and never where the border's own reading passes BORDER.
const SMOOTH: f64 = 0.03;
const BORDER: f64 = 0.5;
/// A piece this many rows of vertices deep is a wide one. A strip's border counts for as much less as it is shallower, down
/// to a share of SLIVER.
const DEPTH: f64 = 4.0;
const SLIVER: f64 = 0.02;
/// Two pieces meet over a neck where the border between them is less than this share of the smaller one's outline.
const NECK: f64 = 0.15;
/// The fewest facets a patch is fitted to.
const LEAST: usize = 12;
/// A part of the tree is not fitted again where it is this share or more of the one just refused.
const AGAIN: f64 = 0.9;
/// A part this share of which elementary surfaces hold, each by a part of at least PART of it, is the painter's.
const ELEMENTARY: f64 = 0.5;
const PART: f64 = 0.2;
/// Corners as near an elementary surface as this many times what single precision tells apart were put on it: a freeform face
/// comes that near one only over a few facets. So MANY facets there are an elementary face or a piece of one, and FEW are where
/// they are parted from the rest by a border read above PARTED. A part with TRACE of its area in such faces is made of them,
/// however small each is.
const CERTAIN: f64 = 2.0;
const MANY: usize = 50;
const FEW: usize = 6;
const PARTED: f64 = 0.1;
const TRACE: f64 = 0.01;
/// The facets an elementary surface is read from to ask whether it holds a part.
const SAMPLE: usize = 32;
/// The most a quadric of unit coefficients changes over a unit within the unit cube: the square root of 14.
const SLOPE: f64 = 3.75;
/// The rounds of joining, and the neighbours a piece is offered to in each, the smoothest border first.
const ROUNDS: usize = 8;
const OFFERS: usize = 4;
/// A facet faces along a surface where their normals' cosine passes this.
const FACES: f64 = 0.9;
/// The shares of the tolerance a piece is fitted at in the end, and how much larger than the first net a closer one may be.
const CLOSER: [f64; 2] = [0.25, 0.5];
const LARGER: usize = 4;
/// A patch that reaches the corners of less than this share of its piece's area is none.
const REACHED: f64 = 0.9;

/// No facet, no node.
const NONE: u32 = u32::MAX;

/// An edge between two facets: they, its ends and its length.
#[derive(Clone, Copy)]
struct Side {
    facets: [u32; 2],
    ends: [u32; 2],
    long: f64,
}

/// The mesh's vertices, the facets round each, and the edges between two facets no barrier shuts.
struct Web {
    corners: Vec<[u32; 3]>,
    points: Vec<V3>,
    /// The facets round vertex `v`: `round[from[v]..from[v + 1]]`.
    from: Vec<u32>,
    round: Vec<u32>,
    sides: Vec<Side>,
}

impl Web {
    fn of(mesh: &Mesh, barriers: Option<&Barriers>, watch: &Watch) -> Result<Web, Error> {
        let mut held = watch.charge("the patches' vertices");
        let (idx, points, _welded) = super::super::mesh::welded_held(mesh, watch);
        watch.check()?;
        held.set(mesh.count * 7 * size_of::<u32>() + (points.len() + 1) * size_of::<u32>() + 3 * mesh.count / 2 * size_of::<Side>());
        watch.check()?;
        let corners: Vec<[u32; 3]> = watch.map(idx.as_chunks::<3>().0, |c| *c);
        let mut from = vec![0u32; points.len() + 1];
        let whole = |c: &[u32; 3]| c[0] != c[1] && c[1] != c[2] && c[0] != c[2];
        for c in watch.watched(&corners).filter(|c| whole(c)) {
            for &v in c {
                from[v as usize + 1] += 1;
            }
        }
        let mut sum = 0;
        for n in watch.watched(&mut from) {
            sum += *n;
            *n = sum;
        }
        watch.check()?;
        let (mut at, mut round) = (from.clone(), vec![0u32; sum as usize]);
        for (t, c) in watch.watched(corners.iter().enumerate()).filter(|(_, c)| whole(c)) {
            for &v in c {
                round[at[v as usize] as usize] = t as u32;
                at[v as usize] += 1;
            }
        }
        let mut sides = Vec::with_capacity(3 * mesh.count / 2);
        for t in watch.indices(mesh.count) {
            for (i, e) in mesh.edges(t).iter().enumerate() {
                let u = e.neighbor;
                // (each edge from its lower facet; two facets on the same three vertices share no one edge)
                if u <= t || barriers.is_some_and(|b| b.shut(t, i)) {
                    continue;
                }
                let mut both = corners[t].into_iter().filter(|v| corners[u].contains(v));
                if let (Some(a), Some(b), None) = (both.next(), both.next(), both.next()) {
                    let long = norm(sub(points[b as usize], points[a as usize]));
                    sides.push(Side { facets: [t as u32, u as u32], ends: [a, b], long });
                }
            }
        }
        watch.check()?;
        Ok(Web { corners, points, from, round, sides })
    }

    fn bytes(&self) -> usize {
        vec_bytes(&self.corners) + vec_bytes(&self.points) + vec_bytes(&self.from) + vec_bytes(&self.round) + vec_bytes(&self.sides)
    }

    fn round(&self, v: u32) -> &[u32] {
        match (self.from.get(v as usize), self.from.get(v as usize + 1)) {
            (Some(&a), Some(&b)) => self.round.get(a as usize..b as usize).unwrap_or(&[]),
            _ => &[],
        }
    }
}

/// Whether facet `t` is so low that the surface's waves within the tolerance could turn it any way: it lies where it lies,
/// but its normal says nothing.
fn low(mesh: &Mesh, t: usize, tol: f64) -> bool {
    let long = (0..3).map(|k| norm(sub(mesh.corner(t, (k + 1) % 3), mesh.corner(t, k)))).fold(0.0, f64::max);
    mesh.degenerate[t] || mesh.areas[t] <= tol * long
}

/// Whether each facet lies in a flat piece: facets of one plane, more than a quad's two, wider each way than the surface may
/// wave over, and as large as a dozen (LEAST) of the facets round it. A few no larger than those are only where a bent face
/// goes over from one hand to the other.
fn flats(mesh: &Mesh, tol: f64, barriers: Option<&Barriers>, watch: &Watch) -> Result<Vec<bool>, Error> {
    let mut held = watch.charge("the patches' flat pieces");
    held.set(mesh.count * (size_of::<f64>() + 2 * size_of::<usize>() + 2));
    watch.check()?;
    // how far off each facet's normal may be (radians), its corners a rounding off: the lower the facet, the farther
    let slack = watch.map_indices(mesh.count, |t| {
        let c = [0, 1, 2].map(|k| mesh.corner(t, k));
        let long = (0..3).map(|k| norm(sub(c[(k + 1) % 3], c[k]))).fold(0.0, f64::max);
        if mesh.degenerate[t] || !(mesh.areas[t] > 0.0) { f64::INFINITY } else { mesh.rounding * long / mesh.areas[t] }
    });
    watch.check()?;
    // from the best told facet on, each piece measured against its first; a facet told worse than this tells no plane
    let told = 1.0 / WAVES / 2.0;
    let mut order: Vec<usize> = watch.indices(mesh.count).filter(|&t| slack[t] < told).collect();
    order.sort_unstable_by(|&a, &b| cmp_f64(slack[a], slack[b]).then(a.cmp(&b)));
    let (mut flat, mut seen) = (vec![false; mesh.count], vec![false; mesh.count]);
    let mut piece: Vec<usize> = Vec::new();
    for &seed in watch.watched(&order) {
        if seen[seed] {
            continue;
        }
        let (n, at) = (mesh.normals[seed], mesh.corner(seed, 0));
        seen[seed] = true;
        piece.clear();
        piece.push(seed);
        let mut k = 0;
        // its area, and that of the facets round it with their number
        let (mut own, mut round) = (0.0, (0.0, 0usize));
        while let Some(&t) = piece.get(k) {
            if watch.ticks(1) {
                break;
            }
            k += 1;
            own += mesh.areas[t];
            for (i, e) in mesh.edges(t).iter().enumerate() {
                let u = e.neighbor;
                let one = slack[u] < told
                    && dot(mesh.normals[u], n) > 0.0
                    && norm(cross(mesh.normals[u], n)) <= slack[u] + slack[seed]
                    && (0..3).all(|c| dot(sub(mesh.corner(u, c), at), n).abs() <= mesh.exact());
                if !one {
                    round = (round.0 + mesh.areas[u], round.1 + 1);
                } else if !seen[u] && !barriers.is_some_and(|b| b.shut(t, i)) {
                    seen[u] = true;
                    piece.push(u);
                }
            }
        }
        if piece.len() < 3 || own * (round.1 as f64) < LEAST as f64 * round.0 {
            continue;
        }
        let x = normalize(sub(mesh.corner(seed, 1), at));
        let y = cross(n, x);
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for &t in watch.watched(&piece) {
            for c in 0..3 {
                let p = sub(mesh.corner(t, c), at);
                for (k, d) in [x, y].into_iter().enumerate() {
                    lo[k] = lo[k].min(dot(p, d));
                    hi[k] = hi[k].max(dot(p, d));
                }
            }
        }
        if (0..2).all(|k| hi[k] - lo[k] > WAVES * tol) {
            // a plane for sure: with it go the facets beside it whose corners lie on it, as closely as the mesh is known
            let mut k = 0;
            while let Some(&t) = piece.get(k) {
                if watch.ticks(1) {
                    break;
                }
                k += 1;
                flat[t] = true;
                for (i, e) in mesh.edges(t).iter().enumerate() {
                    let u = e.neighbor;
                    if !flat[u]
                        && dot(mesh.normals[u], n) > FACES
                        && (0..3).all(|c| dot(sub(mesh.corner(u, c), at), n).abs() <= mesh.exact())
                        && !barriers.is_some_and(|b| b.shut(t, i))
                    {
                        flat[u] = true;
                        seen[u] = true;
                        piece.push(u);
                    }
                }
            }
        }
    }
    watch.check()?;
    Ok(flat)
}

/// Each edge's reading, 0 (the surface goes on) to 1 (it does not): the vertices round the edge laid on one cubic over their
/// middle plane, their distance from it over the height they bend by. One of a `flat` facet is a border, and not read.
fn readings(mesh: &Mesh, web: &Web, flat: &[bool], tol: f64, watch: &Watch) -> Vec<f64> {
    let crease = BEND_MAX.to_radians().cos();
    // the vertices round the edge now read, and where they lie, seen along and across it
    let (mut near, mut seen): (Vec<u32>, Vec<V3>) = (Vec::new(), Vec::new());
    watch.map(&web.sides, |s| {
        if s.facets.iter().any(|&f| flat[f as usize]) {
            return 1.0;
        }
        let [t, u] = s.facets.map(|f| mesh.normals[f as usize]);
        if dot(t, u) < crease {
            return if s.facets.iter().any(|&f| low(mesh, f as usize, tol)) { UNTOLD } else { 1.0 };
        }
        let z = normalize(add(t, u));
        near.clear();
        for f in s.facets {
            near.extend(web.corners[f as usize]);
            for v in web.corners[f as usize] {
                let round = web.round(v);
                for &g in round.iter().step_by(round.len().div_ceil(CROWD).max(1)) {
                    if dot(mesh.normals[g as usize], z) >= crease {
                        near.extend(web.corners[g as usize]);
                    }
                }
            }
        }
        near.sort_unstable();
        near.dedup();
        let [a, b] = s.ends.map(|v| web.points[v as usize]);
        let (mid, x) = (scale(add(a, b), 0.5), normalize(sub(b, a)));
        let y = cross(z, x);
        let mut wide = [0.0f64; 2];
        seen.clear();
        seen.extend(near.iter().map(|&v| {
            let d = sub(web.points[v as usize], mid);
            let p = [dot(d, x), dot(d, y), dot(d, z)];
            wide = [wide[0].max(p[0].abs()), wide[1].max(p[1].abs())];
            p
        }));
        if !(wide[0] > 0.0 && wide[1] > 0.0) {
            return 1.0;
        }
        if seen.len() < TERMS + SPARE {
            // (the less its facets turn the sooner: a facet in a corner has nothing else to tell its face from the next one)
            return UNTOLD * 0.5 * (1.0 + clamped((1.0 - dot(t, u)) / (1.0 - crease), 0.0, 1.0));
        }
        let terms = |p: &V3| {
            let (x, y) = (p[0] / wide[0], p[1] / wide[1]);
            [1.0, x, y, x * x, x * y, y * y, x * x * x, x * x * y, x * y * y, y * y * y]
        };
        let (mut a, mut b) = ([[0.0; TERMS]; TERMS], [0.0; TERMS]);
        for p in &seen {
            accumulate(&mut a, &mut b, terms(p), 1.0, p[2]);
        }
        let count = seen.len() as f64;
        for (k, row) in a.iter_mut().enumerate() {
            row[k] += 1e-9 * count;
        }
        let Some(c) = solve_scaled(a, b) else { return 1.0 };
        let (mut off, mut bent) = (0.0, 0.0);
        for p in &seen {
            let m = terms(p);
            let at = |r: Range<usize>| r.map(|k| m[k] * c[k]).sum::<f64>();
            off += (at(0..TERMS) - p[2]).powi(2);
            bent += at(3..6).powi(2);
        }
        let jump = (off / (count - TERMS as f64)).sqrt() / ((bent / count).sqrt() + BENDS * tol);
        jump.min(1.0) * (wide[0].max(wide[1]) / (WAVES * tol)).min(1.0)
    })
}

/// Two pieces that meet, and how soon they are to be joined: the least first.
#[derive(Clone, Copy, PartialEq)]
struct Pair {
    key: f64,
    pieces: [u32; 2],
}

impl Eq for Pair {}

impl PartialOrd for Pair {
    fn partial_cmp(&self, o: &Pair) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

impl Ord for Pair {
    fn cmp(&self, o: &Pair) -> Ordering {
        o.key.total_cmp(&self.key).then(o.pieces.cmp(&self.pieces))
    }
}

/// The border between two pieces: its readings by their edges' lengths, its length, and its edges.
#[derive(Clone, Copy, Default)]
struct Border {
    read: f64,
    long: f64,
    edges: f64,
}

impl Border {
    fn add(&mut self, o: Border) {
        self.read += o.read;
        self.long += o.long;
        self.edges += o.edges;
    }

    fn reading(&self) -> f64 {
        if self.long > 0.0 { self.read / self.long } else { 1.0 }
    }
}

/// A piece's facets, its outline's edges and length.
#[derive(Clone, Copy, Default)]
struct Extent {
    facets: f64,
    edges: f64,
    long: f64,
}

impl Extent {
    /// The rows of vertices from its outline to its middle, about: twice the vertices inside a disc of so many facets with so
    /// many edges round it (Euler), over those edges. A closed one has no outline to be near.
    fn depth(&self) -> f64 {
        if self.edges > 0.0 { (self.facets - self.edges + 2.0).max(0.0) / self.edges } else { f64::INFINITY }
    }
}

/// What two pieces' border is worth to the joining (the least first), and its own reading.
fn worth(b: &Border, x: &Extent, y: &Extent) -> (f64, f64) {
    let read = b.reading();
    let deep = clamped(x.depth().min(y.depth()) / DEPTH, SLIVER, 1.0);
    let outline = x.long.min(y.long);
    let neck = if b.long > 0.0 { (NECK * outline / b.long).max(1.0) } else { 1.0 };
    (read * deep * neck, read)
}

/// The facets joined two by two, those of flat pieces left out. Node `i` below the facets' `count` is facet `i`; any other was
/// made of two before it. The facets of a node lie together in `order`.
struct Tree {
    count: usize,
    parts: Vec<[u32; 2]>,
    /// Each node's area.
    area: Vec<f64>,
    /// Each node's facets: `order[span]`.
    span: Vec<[u32; 2]>,
    order: Vec<u32>,
    /// The nodes joined to nothing more.
    tops: Vec<u32>,
    /// The reading of the border each node was joined to its other half over; infinite for a top.
    over: Vec<f64>,
}

impl Tree {
    fn of(mesh: &Mesh, web: &Web, read: &[f64], flat: &[bool], watch: &Watch) -> Result<Tree, Error> {
        let n = mesh.count;
        let mut held = watch.charge("the patches' tree");
        let entry = size_of::<(u32, Border)>() + 1;
        // the maps' entries (two an edge, at least four a map), the nodes, their areas and readings, and the heap
        let each = 4 * entry + 2 * size_of::<HashMap<u32, Border>>() + size_of::<Extent>() + size_of::<[u32; 8]>() + size_of::<[f64; 4]>();
        held.set(n * each + size_of::<Pair>() * web.sides.len());
        watch.check()?;
        let mut beside: Vec<HashMap<u32, Border>> = watch.map_indices(n, |_| HashMap::default());
        let mut extent = watch.map_indices(n, |_| Extent { facets: 1.0, edges: 0.0, long: 0.0 });
        let mut heap = BinaryHeap::with_capacity(web.sides.len());
        watch.check()?;
        for (s, &r) in watch.watched(web.sides.iter().zip(read)) {
            let [t, u] = s.facets;
            if flat[t as usize] || flat[u as usize] {
                continue;
            }
            for (a, b) in [(t, u), (u, t)] {
                beside[a as usize].entry(b).or_default().add(Border { read: r * s.long, long: s.long, edges: 1.0 });
            }
        }
        for t in watch.indices(n) {
            extent[t].edges = 3.0;
            extent[t].long = (0..3).map(|k| norm(sub(mesh.corner(t, (k + 1) % 3), mesh.corner(t, k)))).sum();
        }
        for a in watch.indices(n) {
            for (&b, border) in &beside[a] {
                if (a as u32) < b {
                    let (key, own) = worth(border, &extent[a], &extent[b as usize]);
                    if own <= BORDER && key <= SMOOTH {
                        heap.push(Pair { key, pieces: [a as u32, b] });
                    }
                }
            }
        }
        watch.check()?;
        let mut alive = vec![true; n];
        let mut name: Vec<u32> = watch.map_indices(n, |t| t as u32);
        let mut parts: Vec<[u32; 2]> = Vec::with_capacity(n);
        let mut area: Vec<f64> = Vec::with_capacity(2 * n);
        area.extend(watch.watched(&mesh.areas));
        let mut over: Vec<f64> = Vec::with_capacity(2 * n);
        over.resize(n, f64::INFINITY);
        while let Some(Pair { key, pieces: [a, b] }) = heap.pop() {
            if watch.ticks(1) {
                break;
            }
            let (i, j) = (a as usize, b as usize);
            if !(alive[i] && alive[j]) {
                continue;
            }
            let Some(border) = beside[i].get(&b).copied() else { continue };
            // what the border is worth by now: where the pieces have grown since, it waits its turn
            let (now, own) = worth(&border, &extent[i], &extent[j]);
            if own > BORDER || now > SMOOTH {
                continue;
            }
            if now > key * (1.0 + 1e-9) {
                heap.push(Pair { key: now, pieces: [a, b] });
                continue;
            }
            // the one with fewer neighbours goes into the other
            let (a, b) = if beside[i].len() >= beside[j].len() { (a, b) } else { (b, a) };
            let (i, j) = (a as usize, b as usize);
            alive[j] = false;
            beside[i].remove(&b);
            let e = extent[j];
            extent[i] = Extent {
                facets: extent[i].facets + e.facets,
                edges: extent[i].edges + e.edges - 2.0 * border.edges,
                long: extent[i].long + e.long - 2.0 * border.long,
            };
            for (c, border) in std::mem::take(&mut beside[j]) {
                if c == a || watch.ticks(1) {
                    continue;
                }
                let k = c as usize;
                let whole = beside[i].entry(c).or_default();
                whole.add(border);
                let whole = *whole;
                beside[k].remove(&b);
                beside[k].insert(a, whole);
                let (key, own) = worth(&whole, &extent[i], &extent[k]);
                if own <= BORDER && key <= SMOOTH {
                    heap.push(Pair { key, pieces: [a.min(c), a.max(c)] });
                }
            }
            for half in [name[i], name[j]] {
                over[half as usize] = own;
            }
            over.push(f64::INFINITY);
            parts.push([name[i], name[j]]);
            area.push(area[name[i] as usize] + area[name[j] as usize]);
            name[i] = (n + parts.len() - 1) as u32;
        }
        watch.check()?;
        let tops: Vec<u32> = watch.indices(n).filter(|&i| alive[i] && !flat[i]).map(|i| name[i]).collect();
        drop((beside, heap, extent, name, alive));
        // the facets in the order of a walk down the tree, so that every node's lie together
        let mut span = vec![[0u32; 2]; n + parts.len()];
        let mut order: Vec<u32> = Vec::with_capacity(n);
        let mut stack: Vec<(u32, bool)> = Vec::new();
        for &top in watch.watched(&tops) {
            stack.push((top, false));
            while let Some((i, done)) = stack.pop() {
                if watch.ticks(1) {
                    break;
                }
                if done {
                    span[i as usize][1] = order.len() as u32;
                    continue;
                }
                span[i as usize][0] = order.len() as u32;
                match (i as usize).checked_sub(n).and_then(|k| parts.get(k)) {
                    Some(&[a, b]) => stack.extend([(i, true), (b, false), (a, false)]),
                    None => {
                        order.push(i);
                        span[i as usize][1] = order.len() as u32;
                    }
                }
            }
        }
        watch.check()?;
        Ok(Tree { count: n, parts, area, span, order, tops, over })
    }

    fn bytes(&self) -> usize {
        vec_bytes(&self.parts)
            + vec_bytes(&self.area)
            + vec_bytes(&self.span)
            + vec_bytes(&self.order)
            + vec_bytes(&self.tops)
            + vec_bytes(&self.over)
    }

    fn count(&self, i: u32) -> usize {
        self.span.get(i as usize).map_or(0, |s| s[1].saturating_sub(s[0]) as usize)
    }

    fn area(&self, i: u32) -> f64 {
        self.area.get(i as usize).copied().unwrap_or(0.0)
    }

    /// Whether node `i` meets what it was joined to in a border of two faces, not inside one.
    fn parted(&self, i: u32) -> bool {
        self.over.get(i as usize).is_some_and(|&o| o >= PARTED)
    }

    /// The facets of node `i`, in the order they were joined.
    fn own(&self, i: u32) -> &[u32] {
        self.span.get(i as usize).and_then(|s| self.order.get(s[0] as usize..s[1] as usize)).unwrap_or(&[])
    }

    /// The facets of node `i`, ascending.
    fn facets(&self, i: u32, watch: &Watch) -> Vec<usize> {
        let mut out = watch.map(self.own(i), |&t| t as usize);
        out.sort_unstable();
        out
    }

    /// The two nodes `i` was made of; none for a facet.
    fn parts(&self, i: u32) -> Option<[u32; 2]> {
        (i as usize).checked_sub(self.count).and_then(|k| self.parts.get(k)).copied()
    }
}

/// One patch on the facets, those that make their border touch itself let go: the facets it is on, and it. None where no
/// patch holds them.
fn held(mesh: &Mesh, facets: &[usize], tol: f64, watch: &Watch) -> Result<Option<(Vec<usize>, Patch)>, Error> {
    let stopped = |r: Result<Patch, Unfit>| match r {
        Ok(p) => Ok(Some(p)),
        Err(Unfit::Stopped(e)) => Err(e),
        Err(_) => Ok(None),
    };
    match patch::held(mesh, facets, tol, usize::MAX, watch) {
        Err(Unfit::Tangled) => {
            let left = patch::unpinched(mesh, facets, watch)?;
            if left.len() == facets.len() || left.len() < LEAST {
                return Ok(None);
            }
            Ok(stopped(patch::held(mesh, &left, tol, usize::MAX, watch))?.map(|p| (left, p)))
        }
        r => Ok(stopped(r)?.map(|p| (facets.to_vec(), p))),
    }
}

/// Whether no plane, sphere, cylinder or cone comes within `tol` of all the corners of `facets`, told without fitting one: each
/// is a quadric, and there is none. In a frame scaled to the corners' extents a quadric of unit coefficients changes by no
/// more than SLOPE over a unit, so where one passes within `tol` of a corner it is as small there; the least it can be over
/// all of them is the least eigenvalue of its monomials' products.
fn off_every_quadric(mesh: &Mesh, facets: &[usize], tol: f64) -> bool {
    let points: Vec<V3> = facets.iter().flat_map(|&t| [0, 1, 2].map(|k| mesh.corner(t, k))).collect();
    let n = points.len() as f64;
    let mid = [0, 1, 2].map(|k| points.iter().map(|p| p[k]).sum::<f64>() / n);
    // (any frame will do; across the facets the extent is the least, and tells the most scaled up)
    let up = normalize(facets.iter().fold([0.0; 3], |sum, &t| add(sum, mesh.normals[t])));
    let side = perp(up);
    let frame = [side, cross(up, side), up];
    let own: Vec<V3> = points.iter().map(|&p| frame.map(|f| dot(sub(p, mid), f))).collect();
    let far = [0, 1, 2].map(|k| own.iter().map(|p| p[k].abs()).fold(0.0, f64::max));
    let off = tol * far.iter().map(|x| 1.0 / (x * x)).sum::<f64>().sqrt();
    // (as large as the rounding of the sums at the least)
    let least = (n * (SLOPE * off * (1.0 + off)).powi(2)).max(1e-12 * n);
    if !least.is_finite() {
        return false;
    }
    let mut m = [[0.0; 10]; 10];
    for p in &own {
        let [x, y, z] = [0, 1, 2].map(|k| p[k] / far[k]);
        let of = [1.0, x, y, z, x * x, y * y, z * z, x * y, x * z, y * z];
        for (row, a) in m.iter_mut().zip(of) {
            for (sum, b) in row.iter_mut().zip(of) {
                *sum += a * b;
            }
        }
    }
    // the least eigenvalue is above `least` where the products less it are positive definite: every pivot is above 0
    for (k, row) in m.iter_mut().enumerate() {
        row[k] -= least;
    }
    for k in 0..10 {
        let pivot = m[k];
        if pivot[k].is_nan() || pivot[k] <= 0.0 {
            return false;
        }
        for row in &mut m[k + 1..] {
            let share = row[k] / pivot[k];
            for (x, y) in row.iter_mut().zip(pivot) {
                *x -= share * y;
            }
        }
    }
    true
}

/// The facets at places `first`, `first + every` and so on of `all` put in ascending order, without the rest being put in it.
fn spread(all: &mut [usize], first: usize, every: usize, out: &mut Vec<usize>) {
    if first < all.len() {
        let half = (all.len() - first).div_ceil(every) / 2;
        let (below, &mut middle, above) = all.select_nth_unstable(first + half * every);
        spread(below, first, every, out);
        out.push(middle);
        spread(above, every - 1, every, out);
    }
}

/// Whether one elementary surface holds every corner of the facets within `tol`. It is read from a few of them, spread
/// evenly: were all on it, so would these be.
fn elementary(mesh: &Mesh, facets: impl ExactSizeIterator<Item = usize> + Clone, tol: f64, watch: &Watch) -> bool {
    let mut few = Vec::with_capacity(SAMPLE);
    let mut all: Vec<usize> = watch.watched(facets.clone()).collect();
    let every = all.len().div_ceil(SAMPLE).max(1);
    spread(&mut all, 0, every, &mut few);
    // (most parts of a freeform face are refused here: a fit to each costs a hundred times as much)
    let torus = off_every_quadric(mesh, &few, tol);
    KINDS.into_iter().filter(|&kind| !torus || kind == Kind::Torus).any(|kind| {
        super::super::fit::fit_region_as(kind, &few, mesh, watch)
            .is_some_and(|f| watch.watched(facets.clone()).all(|t| (0..3).all(|k| f.surface.distance(mesh.corner(t, k)).abs() <= tol)))
    })
}

/// A piece: its facets (in any order), their area, the patch that holds them (none: no piece has taken them yet), and how
/// often it has changed.
struct Piece {
    facets: Vec<usize>,
    area: f64,
    surface: Option<Nurbs>,
    version: u32,
}

/// How closely a patch holds its facets.
#[derive(Clone, Copy)]
struct Hold {
    /// How far off it a corner may be: as far as off any region's surface (region_tol).
    corner: f64,
    /// How far the surface may wave between the corners: the face tolerance.
    wave: f64,
    /// How far off it the middle of an edge may be. A chord's sag on a patch is not known here, so only a set distance is held
    /// to.
    mid: f64,
}

/// The pieces the mesh is cut into.
struct Pieces<'m> {
    mesh: &'m Mesh,
    hold: Hold,
    list: Vec<Option<Piece>>,
    /// The piece each facet is in (NONE: none, the painter's).
    of: Vec<u32>,
}

impl<'m> Pieces<'m> {
    /// The largest parts of the tree one patch holds, from its tops down; what is left in the largest parts small enough to
    /// go to a neighbour.
    fn cut(mesh: &'m Mesh, tree: &Tree, hold: Hold, watch: &Watch) -> Result<Pieces<'m>, Error> {
        let mut out = Pieces { mesh, hold, list: Vec::new(), of: vec![NONE; mesh.count] };
        let least = (WAVES * hold.wave).powi(2);
        // the nodes to look at, with the facets of the last part refused above each
        let mut stack: Vec<(u32, usize)> = watch.map(&tree.tops, |&i| (i, usize::MAX));
        while let Some((i, refused)) = stack.pop() {
            watch.check()?;
            let (count, area) = (tree.count(i), tree.area(i));
            let small = count < LEAST || area < least;
            let mut from = refused;
            // (a small one of many facets is no face, but nor is it to be left to the painter facet by facet: fitted whole)
            let fine = small && count >= LEAST;
            if fine || !small && (count as f64) <= AGAIN * refused as f64 {
                if let Some((facets, p)) = held(mesh, &tree.facets(i, watch), hold.corner, watch)? {
                    if !out.made_of_elementary(tree, i, area, watch)? {
                        out.push(facets, Some(p.surface), watch);
                    }
                    continue;
                }
                from = count;
            }
            match tree.parts(i) {
                Some(parts) if !small => stack.extend(parts.map(|p| (p, from))),
                _ => out.push(tree.facets(i, watch), None, watch),
            }
        }
        watch.check()?;
        Ok(out)
    }

    /// Whether node `top` is made of elementary faces: some lie on their surfaces as exactly as the file can say, or such
    /// surfaces hold most of it within what the mesh is known to, each by a good part.
    fn made_of_elementary(&self, tree: &Tree, top: u32, area: f64, watch: &Watch) -> Result<bool, Error> {
        if self.certain(tree, top, TRACE * area, watch)? {
            return Ok(true);
        }
        let (mut stack, mut sum) = (vec![(top, usize::MAX)], 0.0);
        while let Some((i, refused)) = stack.pop() {
            if watch.ticks(1) {
                break;
            }
            // (one of almost the same facets as the last refused is not asked)
            let count = tree.count(i);
            if count as f64 > AGAIN * refused as f64 {
                stack.extend(tree.parts(i).into_iter().flatten().map(|p| (p, refused)));
                continue;
            }
            let own = tree.area(i);
            if own < PART * area || count < LEAST {
                continue;
            }
            if elementary(self.mesh, tree.own(i).iter().map(|&t| t as usize), self.mesh.exact(), watch) {
                sum += own;
            } else {
                stack.extend(tree.parts(i).into_iter().flatten().map(|p| (p, count)));
            }
        }
        watch.check()?;
        Ok(sum >= ELEMENTARY * area)
    }

    /// Whether the faces under node `top` that were drawn as elementary ones without doubt (`CERTAIN`) have an area of `enough`.
    fn certain(&self, tree: &Tree, top: u32, enough: f64, watch: &Watch) -> Result<bool, Error> {
        let (mut stack, mut sum) = (vec![(top, usize::MAX)], 0.0);
        while sum < enough
            && let Some((i, mut refused)) = stack.pop()
        {
            if watch.ticks(1) {
                break;
            }
            let count = tree.count(i);
            if count < FEW {
                continue;
            }
            // (inside a face, one of almost the same facets as the last refused is not asked)
            if tree.parted(i) || count >= MANY && count as f64 <= AGAIN * refused as f64 {
                // (asked of thousands of nodes, most refused by the few)
                if elementary(self.mesh, tree.own(i).iter().map(|&t| t as usize), CERTAIN * self.mesh.rounding, watch) {
                    sum += tree.area(i);
                    continue;
                }
                refused = count;
            }
            stack.extend(tree.parts(i).into_iter().flatten().map(|p| (p, refused)));
        }
        watch.check()?;
        Ok(sum >= enough)
    }

    fn push(&mut self, facets: Vec<usize>, surface: Option<Nurbs>, watch: &Watch) {
        let name = self.list.len() as u32;
        let mut area = 0.0;
        for &t in watch.watched(&facets) {
            self.of[t] = name;
            area += self.mesh.areas[t];
        }
        self.list.push(Some(Piece { facets, area, surface, version: 0 }));
    }

    fn bytes(&self) -> usize {
        let own = |p: &Piece| vec_bytes(&p.facets) + p.surface.as_ref().map_or(0, Nurbs::bytes);
        vec_bytes(&self.of) + vec_bytes(&self.list) + self.list.iter().flatten().map(own).sum::<usize>()
    }

    /// Whether the surface `s` holds every corner of the facets, each facing along it.
    fn holds(&self, s: &Nurbs, facets: &[usize], watch: &Watch) -> bool {
        let mut seen: HashSet<[u64; 3]> = HashSet::default();
        watch.watched(facets).all(|&t| {
            let corners = [0, 1, 2].map(|k| self.mesh.corner(t, k));
            corners.into_iter().all(|q| !seen.insert(exact_key(q)) || s.distance(q).abs() <= self.hold.corner)
                && (low(self.mesh, t, self.hold.wave) || dot(s.normal(self.mesh.centroids[t]), self.mesh.normals[t]) > FACES)
        })
    }

    /// The facets with every corner and every edge's middle as near `s` as they are to be, and how far off it the farthest
    /// corner is; None where they are too few for a face (`REACHED`, or fewer than `net`). The fit knows where on the surface
    /// each corner lies; who asks later does not, and where the surface swings out between two far corners it may be told
    /// another place. Such a facet is left to the painter.
    fn reached(&self, s: &Nurbs, p: &Piece, net: usize, watch: &Watch) -> Option<(Vec<usize>, f64)> {
        let mut seen: HashMap<[u64; 3], f64> = HashMap::default();
        let mut off = |q: V3| *seen.entry(exact_key(q)).or_insert_with(|| s.distance(q).abs());
        let (mut worst, mut area) = (0.0f64, 0.0);
        let mut facets = Vec::with_capacity(p.facets.len());
        for &t in watch.watched(&p.facets) {
            let far = (0..3).map(|k| off(self.mesh.corner(t, k))).fold(0.0, f64::max);
            let middle = |k: usize| scale(add(self.mesh.corner(t, k), self.mesh.corner(t, (k + 1) % 3)), 0.5);
            if far <= self.hold.corner && (self.hold.mid == f64::INFINITY || (0..3).all(|k| off(middle(k)) <= self.hold.mid)) {
                worst = worst.max(far);
                area += self.mesh.areas[t];
                facets.push(t);
            }
        }
        (facets.len() >= net && area >= REACHED * p.area).then_some((facets, worst))
    }

    /// The pieces joined, the smallest first, each to the neighbour the surface goes on into most smoothly that holds it, or
    /// whose facets and its own one net no larger than both theirs holds.
    fn join(&mut self, web: &Web, read: &[f64], watch: &Watch) -> Result<(), Error> {
        let mut charge = watch.charge("the patches' pieces");
        let mut beside: Vec<HashMap<u32, Border>> = watch.map(&self.list, |_| HashMap::default());
        for (s, &r) in watch.watched(web.sides.iter().zip(read)) {
            let [a, b] = s.facets.map(|t| self.of[t as usize]);
            if a != b && a != NONE && b != NONE {
                for (a, b) in [(a, b), (b, a)] {
                    beside[a as usize].entry(b).or_default().add(Border { read: r * s.long, long: s.long, edges: 1.0 });
                }
            }
        }
        watch.check()?;
        // the pairs offered and refused, with what each was then
        let mut told: HashSet<[u32; 4]> = HashSet::default();
        let least = (WAVES * self.hold.wave).powi(2);
        for _ in 0..ROUNDS {
            // what the maps take: a piece that goes leaves its own, the one it goes to may grow, and so may any beside it,
            // though it gives one border up for one
            let mut maps = watch.watched(&beside).map(map_bytes).sum::<usize>();
            let mut order: Vec<(f64, u32)> =
                watch.watched(self.list.iter().enumerate()).filter_map(|(i, p)| p.as_ref().map(|p| (p.area, i as u32))).collect();
            order.sort_unstable_by(|a, b| cmp_f64(a.0, b.0).then(a.1.cmp(&b.1)));
            let mut joined = 0;
            for (_, i) in order {
                watch.check()?;
                charge.set(maps + told.capacity() * size_of::<[u32; 5]>());
                let Some(p) = self.list[i as usize].take() else { continue };
                match self.offered(i, &p, &beside, &mut told, least, watch)? {
                    None => self.list[i as usize] = Some(p),
                    Some((j, surface)) => {
                        joined += 1;
                        for &t in watch.watched(&p.facets) {
                            self.of[t] = j;
                        }
                        if let Some(q) = self.list[j as usize].as_mut() {
                            q.facets.extend(&p.facets);
                            q.area += p.area;
                            q.version += 1;
                            if surface.is_some() {
                                q.surface = surface;
                            }
                        }
                        let mut before = map_bytes(&beside[i as usize]) + map_bytes(&beside[j as usize]);
                        for (c, border) in std::mem::take(&mut beside[i as usize]) {
                            let own = if c == j { 0 } else { map_bytes(&beside[c as usize]) };
                            beside[c as usize].remove(&i);
                            if c != j {
                                beside[j as usize].entry(c).or_default().add(border);
                                beside[c as usize].entry(j).or_default().add(border);
                                before += own;
                                maps += map_bytes(&beside[c as usize]);
                            }
                        }
                        maps = (maps + map_bytes(&beside[j as usize])).saturating_sub(before);
                    }
                }
            }
            if joined == 0 {
                break;
            }
        }
        watch.check()
    }

    /// The neighbour piece `i`, taken out of the list, goes to, and the surface of both where it is a new one.
    #[allow(clippy::type_complexity, reason = "a neighbour and a surface, once")]
    fn offered(
        &self,
        i: u32,
        p: &Piece,
        beside: &[HashMap<u32, Border>],
        told: &mut HashSet<[u32; 4]>,
        least: f64,
        watch: &Watch,
    ) -> Result<Option<(u32, Option<Nurbs>)>, Error> {
        let Some(own) = beside.get(i as usize) else { return Ok(None) };
        let edges: f64 = watch.watched(own.values()).map(|b| b.edges).sum();
        let long: f64 = watch.watched(own.values()).map(|b| b.long).sum();
        let shallow = Extent { facets: p.facets.len() as f64, edges, long }.depth() < DEPTH / 2.0;
        // a strip or a sliver is no face of its own: it goes over any border but a true one, along a good part of its outline
        let slight = shallow || p.surface.is_none();
        let mut to: Vec<(f64, u32)> = watch
            .watched(own)
            .filter(|(_, b)| !slight || b.long >= NECK * long)
            .map(|(&j, b)| (b.reading(), j))
            .filter(|&(r, _)| r <= if slight { BORDER } else { SMOOTH })
            .collect();
        to.sort_unstable_by(|a, b| cmp_f64(a.0, b.0).then(a.1.cmp(&b.1)));
        for (_, j) in to.into_iter().take(OFFERS) {
            let Some(q) = self.list.get(j as usize).and_then(Option::as_ref) else { continue };
            if !told.insert([i, j, p.version, q.version]) {
                continue;
            }
            if q.surface.as_ref().is_some_and(|s| self.holds(s, &p.facets, watch)) {
                watch.check()?;
                return Ok(Some((j, None)));
            }
            watch.check()?;
            if p.facets.len() < LEAST || p.area < least {
                continue;
            }
            let mut both = p.facets.clone();
            both.extend(&q.facets);
            both.sort_unstable();
            let net = |s: &Option<Nurbs>| s.as_ref().map_or(16, |s| s.count()[0] * s.count()[1]);
            match patch::held(self.mesh, &both, self.hold.corner, net(&p.surface) + net(&q.surface), watch) {
                Ok(f) => return Ok(Some((j, Some(f.surface)))),
                Err(Unfit::Stopped(e)) => return Err(e),
                _ => {}
            }
        }
        Ok(None)
    }

    /// Each piece worth a patch on its own, fitted again as closely as a net not much larger allows.
    fn laid(mut self, watch: &Watch) -> Result<Vec<Patched>, Error> {
        let mut out = Vec::new();
        let least = (WAVES * self.hold.wave).powi(2);
        for mut p in std::mem::take(&mut self.list).into_iter().flatten() {
            watch.check()?;
            let Some(surface) = p.surface.take() else { continue };
            p.facets.sort_unstable();
            // (a small one is left to the painter where one of its surfaces would do)
            let tol = if p.area < least { self.hold.corner } else { self.mesh.exact() };
            // (on fewer facets than its net has control points a surface tells nothing of the face)
            let net = surface.count()[0] * surface.count()[1];
            if p.facets.len() < net || elementary(self.mesh, p.facets.iter().copied(), tol, watch) {
                continue;
            }
            // a closer one may wave more between the corners: where they are not found on it, the next, and the first last
            let mut laid = None;
            for share in CLOSER {
                match patch::fit_within(self.mesh, &p.facets, share * self.hold.corner, LARGER * net, watch) {
                    Ok(f) => laid = self.reached(&f.surface, &p, net, watch).map(|on| (f.surface, on)),
                    Err(Unfit::Stopped(e)) => return Err(e),
                    _ => {}
                }
                if laid.is_some() {
                    break;
                }
            }
            if let Some((surface, (facets, worst))) = laid.or_else(|| self.reached(&surface, &p, net, watch).map(|on| (surface, on))) {
                out.push(Patched { surface, facets, tol: tol_of(worst, self.mesh) });
            }
        }
        watch.check()?;
        Ok(out)
    }
}

/// The freeform faces of the mesh, each a patch and the facets it holds (see the module), for the painting to be laid round
/// (surfaces_ng_over, painted_with): their corners within the reach of any region's (SHORT_REACH), however much `face_tol`
/// lets the surface wave between them. Nothing is read across an edge the caller shut.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota.
pub fn patches(mesh: &Mesh, face_tol: FaceTol, barriers: Option<&Barriers>, watch: &Watch) -> Result<Vec<Patched>, Error> {
    let corner = SHORT_REACH * mesh.exact();
    let wave = match face_tol {
        FaceTol::Chord => corner,
        FaceTol::Within(d) | FaceTol::ChordAtLeast(d) => d.max(corner),
    };
    let hold = Hold { corner, wave, mid: if matches!(face_tol, FaceTol::Within(_)) { wave } else { f64::INFINITY } };
    let mut charge = watch.charge("the patches found");
    let step = watch.begin("4.0.1", "how smoothly the surface goes on over each edge");
    let web = Web::of(mesh, barriers, watch)?;
    charge.set(web.bytes());
    let flat = flats(mesh, wave, barriers, watch)?;
    let read = readings(mesh, &web, &flat, wave, watch);
    charge.set(web.bytes() + vec_bytes(&flat) + vec_bytes(&read));
    watch.check()?;
    step.done(|| format!("{} edges; {} facets in flat pieces", read.len(), flat.iter().filter(|&&f| f).count()));
    let step = watch.begin("4.0.2", "the facets joined, the smoothest border first");
    let tree = Tree::of(mesh, &web, &read, &flat, watch)?;
    drop(flat);
    let kept = web.bytes() + vec_bytes(&read);
    charge.set(kept + tree.bytes());
    watch.check()?;
    step.done(|| format!("{} pieces", tree.tops.len()));
    let step = watch.begin("4.0.3", "the largest pieces one patch holds");
    let mut pieces = Pieces::cut(mesh, &tree, hold, watch)?;
    drop(tree);
    charge.set(kept + pieces.bytes());
    watch.check()?;
    let said = |p: &Pieces| {
        let with = p.list.iter().flatten().filter(|p| p.surface.is_some()).count();
        format!("{with} patches, {} pieces with none", p.list.iter().flatten().count() - with)
    };
    step.done(|| said(&pieces));
    let step = watch.begin("4.0.4", "the pieces beside each other joined");
    pieces.join(&web, &read, watch)?;
    drop((web, read));
    charge.set(pieces.bytes());
    watch.check()?;
    step.done(|| said(&pieces));
    let step = watch.begin("4.0.5", "each patch fitted closer");
    let out = pieces.laid(watch)?;
    step.done(|| format!("{} patches", out.len()));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The mesh of `at` over the unit square in `n` by `n` cells, turned, moved off the origin and rounded to f32 as a file's.
    fn sheet(n: usize, at: impl Fn(f64, f64) -> V3) -> Mesh {
        let frame = [normalize([1.0, 2.0, -0.5]), normalize(cross([1.0, 2.0, -0.5], [0.3, -1.0, 0.8]))];
        let frame = [frame[0], frame[1], cross(frame[0], frame[1])];
        let put = |i: usize, j: usize| {
            let p = at(i as f64 / n as f64, j as f64 / n as f64);
            [0, 1, 2].map(|k| f64::from((p[0] * frame[0][k] + p[1] * frame[1][k] + p[2] * frame[2][k] + 40.0) as f32))
        };
        let mut flat = Vec::new();
        for (i, j) in (0..n).flat_map(|i| (0..n).map(move |j| (i, j))) {
            for tri in [[put(i, j), put(i + 1, j), put(i, j + 1)], [put(i + 1, j), put(i + 1, j + 1), put(i, j + 1)]] {
                flat.extend(tri.into_iter().flatten());
            }
        }
        Mesh::new(flat).unwrap()
    }

    /// The sample is the one the facets in order would give.
    #[test]
    fn a_sample_is_spread_as_in_order() {
        for (n, every) in [(0, 1), (1, 1), (31, 1), (32, 1), (33, 2), (100, 4), (1000, 32), (4097, 129)] {
            let mut mixed: Vec<usize> = (0..n).map(|k| (k * 7919 + 13) % 104_729).collect();
            let mut sorted = mixed.clone();
            sorted.sort_unstable();
            let mut few = Vec::new();
            spread(&mut mixed, 0, every, &mut few);
            assert_eq!(few, sorted.into_iter().step_by(every).collect::<Vec<_>>(), "{n} by {every}");
        }
    }

    /// A sample a plane, a sphere, a cylinder or a cone holds is never told off them all, however little of it there is, and
    /// one of a face that bends otherwise is.
    #[test]
    fn a_quadric_is_never_told_off() {
        let off = |m: &Mesh| {
            let few: Vec<usize> = (0..m.count).step_by(m.count.div_ceil(SAMPLE)).collect();
            off_every_quadric(m, &few, CERTAIN * m.rounding)
        };
        for wide in [0.01, 0.1, 0.5, 1.5, 3.0] {
            for n in [4, 12] {
                let turn = |r: f64, a: f64| [r * (wide * a).cos(), r * (wide * a).sin()];
                let on = |kind: &str, m: Mesh| assert!(!off(&m), "a {kind} {wide} rad wide, {n} cells");
                on("plane", sheet(n, |u, v| [9.0 * u, 4.0 * wide * v, 0.0]));
                on("cylinder", sheet(n, |u, v| [turn(5.0, u)[0], turn(5.0, u)[1], 7.0 * v]));
                on("cone", sheet(n, |u, v| [turn(6.0 - 4.0 * v, u)[0], turn(6.0 - 4.0 * v, u)[1], 7.0 * v]));
                on("cone's tip", sheet(n, |u, v| [turn(4.0 * v, u)[0], turn(4.0 * v, u)[1], 7.0 * v]));
                let ball = |u: f64, v: f64| (5.0 * (0.4 * wide * v).cos(), 5.0 * (0.4 * wide * v).sin(), u);
                on("sphere", sheet(n, |u, v| [turn(ball(u, v).0, u)[0], turn(ball(u, v).0, u)[1], ball(u, v).1]));
            }
        }
        let ring = |u: f64, v: f64| (9.0 + 3.0 * (2.0 * v).cos(), 3.0 * (2.0 * v).sin(), 1.5 * u);
        assert!(off(&sheet(12, |u, v| [ring(u, v).0 * ring(u, v).2.cos(), ring(u, v).0 * ring(u, v).2.sin(), ring(u, v).1])), "a torus");
        assert!(off(&sheet(12, |u, v| [40.0 * u, 30.0 * v, 5.0 * (2.0 * u).sin() * (2.1 * v + 0.2).sin()])), "a waved sheet");
    }
}
