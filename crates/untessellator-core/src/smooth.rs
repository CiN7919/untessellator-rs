//! How smooth the groups' outlines are (not in the studio).
//!
//! A group's outline should be as smooth as its tolerance allows: a face's true edge is a smooth curve, and a
//! jagged outline (a staircase of facets along a tangent edge) is a worse face for an export than one a little
//! further from its surface. The measure is the boundary's turning: every mesh edge between two groups is boundary,
//! and at each vertex where a boundary curve just continues (two boundary edges meet) it turns by the angle between
//! them. Vertices where three or more boundary edges meet are corners, where faces meet, and do not count. The
//! total, in turns (2 pi), is 1 for a circular edge and grows with every zig-zag; lower is better. The outline's
//! length, the perimeter (each edge between two groups once: half the sum of the groups' perimeters), is the other
//! measure: shorter is better.

use super::geom::*;
use super::mesh::{Mesh, exact_key};
use super::watch::{Holder, Watch, map_bytes, vec_bytes};
use std::collections::HashMap;

/// The boundary between the groups `owner` paints (facets < 0 belong to none, and border nothing): its vertices'
/// positions and, for each vertex, the vertices it is joined to by boundary edges.
fn boundary(mesh: &Mesh, owner: &[i64], watch: &Watch) -> (Vec<V3>, Vec<Vec<usize>>) {
    let mut id: HashMap<[u64; 3], usize> = HashMap::new();
    let mut pos: Vec<V3> = Vec::new();
    let mut links: Vec<Vec<usize>> = Vec::new();
    let mut vertex = |q: V3, pos: &mut Vec<V3>, links: &mut Vec<Vec<usize>>| -> usize {
        *id.entry(exact_key(q)).or_insert_with(|| {
            pos.push(q);
            links.push(Vec::new());
            pos.len() - 1
        })
    };
    for t in watch.indices(mesh.count) {
        for e in &mesh.adjacency[t] {
            let n = e.neighbor;
            if n <= t || owner[t] < 0 || owner[n] < 0 || owner[t] == owner[n] {
                continue;
            }
            let theirs: [[u64; 3]; 3] = std::array::from_fn(|k| exact_key(mesh.corner(n, k)));
            let mut shared = [[0.0; 3]; 3];
            let mut count = 0;
            for k in 0..3 {
                let q = mesh.corner(t, k);
                if theirs.contains(&exact_key(q)) {
                    shared[count] = q;
                    count += 1;
                }
            }
            if count != 2 {
                continue;
            }
            let a = vertex(shared[0], &mut pos, &mut links);
            let b = vertex(shared[1], &mut pos, &mut links);
            if a != b && !links[a].contains(&b) {
                links[a].push(b);
                links[b].push(a);
            }
        }
    }
    (pos, links)
}

/// The turning (radians) at a boundary vertex `v` joined to `a` and `b`: pi less the angle between the two edges.
pub fn turning_at(v: V3, a: V3, b: V3) -> f64 {
    let (x, y) = (sub(a, v), sub(b, v));
    let (nx, ny) = (norm(x), norm(y));
    if !(nx > 0.0 && ny > 0.0) {
        return 0.0;
    }
    std::f64::consts::PI - (dot(x, y) / (nx * ny)).clamp(-1.0, 1.0).acos()
}

/// The groups' outlines: their total turning (in turns) and length.
#[derive(Clone, Copy, Debug)]
pub struct Outline {
    pub turns: f64,
    pub length: f64,
}

/// The total turning and length of the boundary between the groups `owner` paints.
/// Stopped by `watch`, it measures what it reached.
pub fn outline(mesh: &Mesh, owner: &[i64], watch: &Watch) -> Outline {
    let (pos, links) = boundary(mesh, owner, watch);
    let mut turning = 0.0;
    let mut length = 0.0;
    for (v, l) in watch.watched(links.iter().enumerate()) {
        for &w in l {
            if w > v {
                length += norm(sub(pos[w], pos[v]));
            }
        }
        if l.len() == 2 {
            turning += turning_at(pos[v], pos[l[0]], pos[l[1]]);
        }
    }
    Outline { turns: turning / std::f64::consts::TAU, length }
}

/// What a junction (three or more boundary edges at a vertex) or a loose end costs in the smoothing pass's score, in
/// radians: half a turn, so a move cannot buy smoothness by making corners.
const CORNER: f64 = std::f64::consts::PI;
/// A group stays connected when a facet leaves it: its facets next to the facet must reach each other within this
/// many steps through the group.
const REACH: usize = 64;
/// The most passes over the boundary.
const PASSES: usize = 20;

/// The mesh's vertices (by position) and edges, for local outline scores.
struct Topo {
    /// Vertex of each corner (t * 3 + k).
    vid: Vec<usize>,
    pos: Vec<V3>,
    /// Facets around each vertex.
    fan: Vec<Vec<usize>>,
    /// The facet across each edge (t * 3 + k: corners k, k + 1), if one.
    across: Vec<Option<usize>>,
    /// The most bytes it held while it was built (watch.rs, the ledger), its maps of vertices and edges included.
    bytes: usize,
}

impl Topo {
    /// Stopped by `watch`, its tables may be short: the caller checks the watch before using them.
    fn new(mesh: &Mesh, watch: &Watch) -> Topo {
        let mut id: HashMap<[u64; 3], usize> = HashMap::new();
        let mut pos = Vec::new();
        let mut vid = Vec::with_capacity(mesh.count * 3);
        // charged as they fill (the caller holds what they come to: bytes)
        let mut held = watch.charge("the outlines' tables");
        for t in watch.indices(mesh.count) {
            held.at(t, || map_bytes(&id) + vec_bytes(&pos) + vec_bytes(&vid));
            for k in 0..3 {
                let q = mesh.corner(t, k);
                let v = *id.entry(exact_key(q)).or_insert_with(|| {
                    pos.push(q);
                    pos.len() - 1
                });
                vid.push(v);
            }
        }
        let mut fan = vec![Vec::new(); pos.len()];
        let mut edges: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
        let w = size_of::<usize>();
        let first = map_bytes(&id) + vec_bytes(&pos) + vec_bytes(&vid) + vec_bytes(&fan);
        for t in watch.indices(mesh.count) {
            // stopped: vid may be short
            if watch.stopped() {
                break;
            }
            // each facet in three fans, and in three edges' lists of two or so
            held.at(t, || first + 3 * t * w + map_bytes(&edges) + 2 * edges.len() * w);
            for k in 0..3 {
                fan[vid[t * 3 + k]].push(t);
                let (a, b) = (vid[t * 3 + k], vid[t * 3 + (k + 1) % 3]);
                edges.entry((a.min(b), a.max(b))).or_default().push(t);
            }
        }
        let mut across = vec![None; mesh.count * 3];
        let fans: usize = watch.watched(&fan).map(|f| size_of::<Vec<usize>>() + f.capacity() * w).sum();
        let lists: usize = watch.watched(edges.values()).map(|v| v.capacity() * w).sum();
        let bytes = id.capacity() * (size_of::<([u64; 3], usize)>() + 1)
            + edges.capacity() * (size_of::<((usize, usize), Vec<usize>)>() + 1)
            + lists
            + vid.capacity() * w
            + pos.capacity() * size_of::<V3>()
            + fans
            + across.capacity() * size_of::<Option<usize>>();
        for t in watch.indices(mesh.count) {
            // stopped: vid and edges may be short
            if watch.stopped() {
                break;
            }
            for k in 0..3 {
                let (a, b) = (vid[t * 3 + k], vid[t * 3 + (k + 1) % 3]);
                let Some(on) = edges.get(&(a.min(b), a.max(b))) else { continue };
                // a manifold edge: the one other facet
                if on.len() == 2 {
                    across[t * 3 + k] = on.iter().copied().find(|&o| o != t);
                }
            }
        }
        Topo { vid, pos, fan, across, bytes }
    }

    /// The outline's score at vertex v: its turning if two boundary edges meet there, CORNER if one or three or
    /// more do, 0 off the boundary.
    fn score_at(&self, v: usize, owner: &[i64], watch: &Watch) -> f64 {
        // the distinct far ends of the boundary edges at v: a third makes v a corner
        let mut ends = [0usize; 2];
        let mut count = 0;
        for &t in watch.watched(&self.fan[v]) {
            for k in 0..3 {
                let (a, b) = (self.vid[t * 3 + k], self.vid[t * 3 + (k + 1) % 3]);
                if a != v && b != v {
                    continue;
                }
                let Some(n) = self.across[t * 3 + k] else {
                    continue;
                };
                if owner[t] < 0 || owner[n] < 0 || owner[t] == owner[n] {
                    continue;
                }
                let w = if a == v { b } else { a };
                if !ends[..count].contains(&w) {
                    if count == 2 {
                        return CORNER;
                    }
                    ends[count] = w;
                    count += 1;
                }
            }
        }
        match count {
            0 => 0.0,
            2 => turning_at(self.pos[v], self.pos[ends[0]], self.pos[ends[1]]),
            _ => CORNER,
        }
    }

    fn score(&self, t: usize, owner: &[i64], watch: &Watch) -> f64 {
        (0..3).map(|k| self.score_at(self.vid[t * 3 + k], owner, watch)).sum()
    }

    /// The length of t's edges that are boundary.
    fn edge_length(&self, t: usize, owner: &[i64]) -> f64 {
        (0..3)
            .filter(|&k| self.across[t * 3 + k].is_some_and(|n| owner[n] >= 0 && owner[t] >= 0 && owner[n] != owner[t]))
            .map(|k| {
                let (a, b) = (self.vid[t * 3 + k], self.vid[t * 3 + (k + 1) % 3]);
                norm(sub(self.pos[a], self.pos[b]))
            })
            .sum()
    }

    /// Group g's facets next to t still reach each other through g without t.
    fn stays_connected(&self, t: usize, g: i64, owner: &[i64]) -> bool {
        let mine: Vec<usize> = (0..3).filter_map(|k| self.across[t * 3 + k]).filter(|&n| owner[n] == g).collect();
        if mine.len() < 2 {
            return true;
        }
        // from the first, reach the others
        let mut seen = vec![mine[0]];
        let mut queue = std::collections::VecDeque::from([mine[0]]);
        while let Some(f) = queue.pop_front() {
            if seen.len() > REACH {
                return false;
            }
            for k in 0..3 {
                let Some(n) = self.across[f * 3 + k] else {
                    continue;
                };
                if n != t && owner[n] == g && !seen.contains(&n) {
                    seen.push(n);
                    queue.push_back(n);
                }
            }
            if mine.iter().all(|m| seen.contains(m)) {
                return true;
            }
        }
        mine.iter().all(|m| seen.contains(m))
    }
}

/// Smooths the groups' outlines: a boundary facet moves to the neighbouring group across one of its edges when that
/// group's surface holds it (every vertex within the exact bar, or that group's own deviation; from a curved group to
/// a plane, within EXACT_SHARE of the exact bar; facing along it), the
/// outline gets smoother or shorter there and neither rougher nor longer (the score at its corners, the length of its
/// boundary edges), and the group it leaves stays connected and not empty. Repeats until no
/// move helps. The groups' deviations are refitted on their own surfaces; returns how many facets moved.
pub fn smooth_outlines(mesh: &Mesh, groups: &mut [super::paint::Group], owner: &mut [i64], watch: &Watch) -> usize {
    use super::on_surface::{fit_on, holds};
    let topo = Topo::new(mesh, watch);
    // over the quota, or stopped: nothing moves (the watch stops the work)
    if watch.hold(Holder::Outlines, topo.bytes).is_err() || watch.stopped() {
        return 0;
    }
    let exact = mesh.exact();
    let mut size: Vec<usize> = watch.watched(groups.iter()).map(|g| g.tris.len()).collect();
    let mut moved = 0;
    let mut changed = vec![false; groups.len()];
    for _ in 0..PASSES {
        let mut any = false;
        for t in watch.indices(mesh.count) {
            let a = owner[t];
            if a < 0 || size[a as usize] <= 1 {
                continue;
            }
            // neighbouring groups across t's edges, in edge order
            let mut cands = [0usize; 3];
            let mut count = 0;
            for k in 0..3 {
                if let Some(n) = topo.across[t * 3 + k] {
                    let b = owner[n];
                    if b >= 0 && b != a && !cands[..count].contains(&(b as usize)) {
                        cands[count] = b as usize;
                        count += 1;
                    }
                }
            }
            if count == 0 {
                continue;
            }
            let before = topo.score(t, owner, watch);
            let long = topo.edge_length(t, owner);
            let mut best: Option<(f64, usize)> = None;
            for &b in &cands[..count] {
                let g = &groups[b];
                let Some(fit) = g.fit else { continue };
                // from a curved group to a plane, only on the plane to the mesher's precision: a seam facet a curved
                // surface holds and a plane holds only within its tolerance stays on the curved surface
                let to_plane = groups[a as usize].kind.is_some_and(|k| k.curved()) && g.kind == Some(super::surface::Kind::Plane);
                let near = if to_plane { super::vote::EXACT_SHARE * exact } else { exact.max(g.max_deviation) };
                if !holds(&[t], mesh, &fit.surface, near, watch) {
                    continue;
                }
                owner[t] = b as i64;
                let after = topo.score(t, owner, watch);
                let longer = topo.edge_length(t, owner);
                owner[t] = a;
                // better in turning or length, and worse in neither
                let eps = 1e-9 * (1.0 + long);
                let better = (after < before - 1e-9 && longer <= long + eps) || (longer < long - eps && after <= before + 1e-9);
                if better && best.is_none_or(|(s, _)| after < s) {
                    best = Some((after, b));
                }
            }
            let Some((_, b)) = best else { continue };
            if !topo.stays_connected(t, a, owner) {
                continue;
            }
            owner[t] = b as i64;
            size[a as usize] -= 1;
            size[b] += 1;
            changed[a as usize] = true;
            changed[b] = true;
            moved += 1;
            any = true;
        }
        if !any || watch.stopped() {
            break;
        }
    }
    // stopped: the groups are left as they were, the facets moved in owner only (the painting is not used)
    if moved == 0 || watch.stopped() {
        return moved;
    }
    for g in watch.watched(groups.iter_mut()) {
        g.tris.clear();
    }
    for t in watch.indices(mesh.count) {
        if owner[t] >= 0 {
            groups[owner[t] as usize].tris.push(t);
        }
    }
    for (g, &c) in watch.watched(groups.iter_mut().zip(&changed)) {
        if !c {
            continue;
        }
        if let Some(f) = g.fit {
            let (fit, max_deviation) = fit_on(&g.tris, mesh, &f.surface, watch);
            g.fit = Some(fit);
            g.max_deviation = max_deviation;
        }
    }
    moved
}
