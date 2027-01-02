//! THE BORDERS A MESH SHOWS, read from the mesh alone, before any painting (experimental: no flow uses it).
//!
//! A CAD mesh is cut face by face, so the line where two faces meet is a run of mesh edges, each going on where the one
//! before ends: a chain. Not every chain is a border (the rows of a plane cut in a grid, the rulings of a cylinder cut in
//! chords are chains too), but nearly every border is one. Each chain is cut where its edges cross the crease limit (the
//! walk's `BEND_MAX`): a run of edges all bending past it is a crease, whatever its length. No local reading tells a
//! crease better than its bend: on the STEP faces of the census meshes, by edge length, the edges bending past 30
//! degrees are 96.9% of the border length and 96.2% of them lie on borders; the sag a smooth face through the two facets
//! would show, or a chain's median bend, does no better.
//!
//! A run under the limit is read whole, by three bends:
//!
//! - the bend ACROSS it: how far the facets either side of it turn from each other (signed: + where the surface is
//!   convex, - concave), the median of its edges' by length;
//! - the bend each SIDE shows: how far the surface turns at the next line of vertices beyond the facet beside the chain,
//!   as a turn per length, put on the chain's own step (the reach of the facets beside it) so the three compare in
//!   degrees (`side` says how it is read, and why).
//!
//! Inside a face the three agree: a cylinder's ruling bends as the rulings beside it, a line inside a plane bends by
//! nothing, as its neighbours. At a tangent join the sides differ (flat on one, curved on the other) and the chain bends
//! between them. Two bends agree when they differ by no more than the mesh's rounding may turn the facets they are read
//! on, the chain's own scatter (how far its edges' differences stray from the chain's) and the side's (how far its two
//! turns beyond the chain differ). A side read no closer than the bend across tells nothing of it and is unknown; an
//! unknown side is never evidence. A run of fewer than [`LEAST_EDGES`] shows no scatter and is never a tangent join
//! (`classed`).
//!
//! Where it cannot tell: a face cut in one or two chords across its turn (a fillet in one or two chords) shows no line of
//! vertices inside it, so its chords bend as its borders do; a plane whose facets span it from border to border shows
//! none either, and its side is read at its far border. A join beside such a face reads inside or undecided, not
//! tangent. A face cut in a few chords, each turning past the limit, has its rulings read as creases.

use super::geom::{V3, add, cmp_f64, cross, dot, norm, scale, sub};
use super::hashing::{HashMap, HashSet};
use super::measurements::PREFLIGHT_DEV;
use super::mesh::Mesh;
use super::painting::BEND_MAX;
use super::union_find::{find as root, join};
use super::watch::{Error, Watch, map_bytes, vec_bytes};
use std::collections::hash_map::Entry;

/// The most two edges at a vertex may turn and still continue each other (degrees), each the other's straightest way on.
/// In chords: a curve cut in chords turning by no more than this, a circle in 11 or more (360 / 35 = 10.3), is one chain
/// along its length; a coarser one breaks at every vertex. A face's far line runs ALONG a chain within the same turn
/// (`side`).
pub const TURN_MOST: f64 = 35.0;

/// The fewest edges a run under the crease limit must hold to be read as a tangent join: its edges' scatter about their
/// median is what tells how far its bends may differ and still agree, and fewer than three show no scatter (one shows
/// none, two straddle their median evenly). A shorter run is read inside where a side agrees, else undecided. A crease
/// needs no scatter: its bend alone tells it.
pub const LEAST_EDGES: usize = 3;

/// How many turns beyond the chain a side is read over. The first may be another border (the far rim of a wall one row
/// deep); a face's own turning shows again at the next, a border's does not, so of the two the side takes the smaller.
pub const SIDE_STEPS: usize = 2;

/// No edge or vertex.
const NONE: u32 = u32::MAX;

/// What a chain is, read from its three bends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Class {
    /// Inside a face: under the crease limit, and it bends as a side that tells does (with none telling, by nothing).
    Inside,
    /// Where two faces meet at an angle: every edge of it bends past the crease limit.
    Crease,
    /// Where two faces meet tangent: under the limit, both sides tell and differ from it, and it bends between them.
    Tangent,
    /// None of these: under the limit, it bends past both sides or short of both, or no side tells and it bends.
    Undecided,
}

impl Class {
    pub const ALL: [Class; 4] = [Class::Inside, Class::Crease, Class::Tangent, Class::Undecided];

    pub fn name(self) -> &'static str {
        match self {
            Class::Inside => "inside",
            Class::Crease => "crease",
            Class::Tangent => "tangent",
            Class::Undecided => "undecided",
        }
    }

    /// Whether it says a border is there.
    pub fn border(self) -> bool {
        matches!(self, Class::Crease | Class::Tangent)
    }
}

/// An edge of the mesh between two facets, as its chain runs it.
#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    /// Its ends, in the chain's direction.
    pub ends: [V3; 2],
    /// The facets beside it: `[0]` on the chain's left (the one whose corners run it from `ends[0]` to `ends[1]`), `[1]` on its right.
    pub facets: [usize; 2],
    /// Which side of each facet it is (from corner k to k + 1).
    pub sides: [u8; 2],
    pub length: f64,
    /// How far its two facets turn from each other (degrees): + convex, - concave.
    pub bend: f64,
    /// How far the mesh's rounding of their corners may turn its two facets (degrees).
    pub rounding: f64,
    /// How far each facet beside it reaches from it: its far corner's distance from the edge's line.
    pub reach: [f64; 2],
    /// The bend each side shows, put on this edge's step (degrees; signed as `bend`): None where no line runs along it.
    pub side: [Option<f64>; 2],
    /// How far the mesh's rounding may turn the facets each side's bend is read on, on the same step (degrees).
    pub side_rounding: [f64; 2],
    /// Each side's turns at its lines beyond the edge, nearest first, each put on the edge's step as `side` is (degrees), and
    /// how far the mesh's rounding may turn each.
    pub turns: [[Option<f64>; SIDE_STEPS]; 2],
    pub turn_rounding: [[f64; SIDE_STEPS]; 2],
    /// Its chain.
    pub chain: usize,
}

/// A run of edges, each continuing the one before: maximal, with every edge bending past the crease limit or every one
/// within it.
#[derive(Clone, Debug, PartialEq)]
pub struct Chain {
    /// Its edges, in order.
    pub edges: Vec<usize>,
    pub length: f64,
    /// Whether it closes on itself (its last edge continued by its first).
    pub closed: bool,
    /// Its three bends (degrees): across it, and on its left and right (None where no edge shows one), each the median
    /// of its edges' by length.
    pub across: f64,
    pub sides: [Option<f64>; 2],
    /// Whether each side tells of the bend across: false where it is read no closer than that bend (its allowance as large).
    pub told: [bool; 2],
    /// How far the bend across may differ from each side's and still agree (degrees): the rounding of the facets they are
    /// read on, the chain's own scatter and the side's.
    pub allowance: [f64; 2],
    pub class: Class,
}

/// The chains of a mesh, and the edges left out of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Borders {
    pub edges: Vec<Edge>,
    pub chains: Vec<Chain>,
    /// Edges of one facet: the mesh's open rim, where no two faces meet.
    pub open: usize,
    /// Edges of more than two facets (bodies touching, or a fault): no bend across them is one surface's. A wall two bodies
    /// own, whose facets the mesh has once for each, has none: it is read once for each, on that body's own facets.
    pub shared: usize,
    /// Facets with no area (or whose corners weld together): they make no edges, and the edges beside them are open.
    pub degenerate: usize,
}

/// Gives each body whose facets repeat another's ([`Mesh::copies`]) corners of its own where it has them: new numbers in
/// `idx`, each facet's three, of new points in `verts`. What tells a mesh's edges by their ends then reads every body's
/// skin there as that of a body alone, each edge between two facets of it. A body is what the facets' neighbours join; a
/// facet of no area has none and keeps its corners. Stopped by `watch`, it may leave some: the caller checks the watch.
pub(super) fn part_bodies(mesh: &Mesh, idx: &mut [[u32; 3]], verts: &mut Vec<V3>, watch: &Watch) {
    if mesh.copies.is_empty() {
        return;
    }
    let mut held = watch.charge("the bodies that own a wall");
    let mut up: Vec<u32> = (0..mesh.count as u32).collect();
    held.set(vec_bytes(&up));
    for (t, edges) in watch.watched(mesh.adjacency.iter().enumerate()) {
        for e in edges {
            join(&mut up, t as u32, e.neighbor as u32);
        }
    }
    let (mut bodies, mut shared): (HashSet<u32>, HashSet<u32>) = (HashSet::default(), HashSet::default());
    for &t in watch.watched(&mesh.copies).filter(|&&t| !mesh.edges(t).is_empty()) {
        bodies.insert(root(&mut up, t as u32));
        shared.extend(idx[t]);
    }
    let mut own: HashMap<(u32, u32), u32> = HashMap::default();
    for (t, corners) in watch.watched(idx.iter_mut().enumerate()) {
        held.at(t, || vec_bytes(&up) + (bodies.capacity() + shared.capacity()) * size_of::<u32>() + map_bytes(&own));
        let body = root(&mut up, t as u32);
        if !bodies.contains(&body) {
            continue;
        }
        for c in corners.iter_mut().filter(|c| shared.contains(c)) {
            *c = *own.entry((body, *c)).or_insert_with(|| {
                verts.push(verts[*c as usize]);
                (verts.len() - 1) as u32
            });
        }
    }
}

/// The mesh's chains, each with its three bends and its class. Empty once `watch` stops (with its error).
///
/// # Errors
/// [`Error::Cancelled`] or [`Error::OverQuota`] when the watch says to stop.
pub fn find(mesh: &Mesh, watch: &Watch) -> Result<Borders, Error> {
    let (mut idx, mut verts, _welded) = super::mesh::welded_held(mesh, watch);
    part_bodies(mesh, idx.as_chunks_mut::<3>().0, &mut verts, watch);
    watch.check()?;
    let n = mesh.count.min(idx.len() / 3);
    let mut charge = watch.charge("the borders");
    // the bytes the arrays named hold
    macro_rules! held {
        ($($v:expr),*) => { 0 $(+ vec_bytes($v))* };
    }

    // every edge once: its two ends (the lower first), the facet sides on it (3 x facet + side), how many
    let mut key_of: HashMap<(u32, u32), u32> = HashMap::default();
    let mut table: Vec<([u32; 2], [u32; 2], u32)> = Vec::new();
    let mut degenerate = 0;
    for t in watch.indices(n) {
        charge.at(t, || map_bytes(&key_of) + vec_bytes(&table));
        let c = [idx[3 * t], idx[3 * t + 1], idx[3 * t + 2]];
        if mesh.degenerate[t] || c[0] == c[1] || c[1] == c[2] || c[0] == c[2] {
            degenerate += 1;
            continue;
        }
        for k in 0..3 {
            let (u, w) = (c[k], c[(k + 1) % 3]);
            let key = if u < w { (u, w) } else { (w, u) };
            let side = (3 * t + k) as u32;
            match key_of.entry(key) {
                Entry::Occupied(o) => {
                    let row = &mut table[*o.get() as usize];
                    if row.2 == 1 {
                        row.1[1] = side;
                    }
                    row.2 += 1;
                }
                Entry::Vacant(v) => {
                    v.insert(table.len() as u32);
                    table.push(([key.0, key.1], [side, NONE], 1));
                }
            }
        }
    }
    watch.check()?;
    drop(key_of);
    let (mut open, mut shared) = (0, 0);
    // the edges of two facets: their ends, facet sides, lengths, directions (ends[0] to ends[1]), bends and roundings
    let mut ends: Vec<[u32; 2]> = Vec::new();
    let mut sides: Vec<[u32; 2]> = Vec::new();
    for (i, row) in watch.watched(table.iter()).enumerate() {
        charge.at(i, || vec_bytes(&table) + 2 * vec_bytes(&ends));
        match row.2 {
            1 => open += 1,
            2 if row.1[0] / 3 != row.1[1] / 3 => {
                ends.push(row.0);
                sides.push(row.1);
            }
            _ => shared += 1,
        }
    }
    watch.check()?;
    drop(table);
    let m = ends.len();
    let corner = |s: u32, k: u32| idx[(3 * (s / 3) + (s % 3 + k) % 3) as usize];
    let mut length = vec![0.0; m];
    let mut dir = vec![[0.0; 3]; m];
    let mut bend = vec![0.0; m];
    let mut rounding = vec![0.0; m];
    let edge_bytes = held!(&ends, &sides, &length, &dir, &bend, &rounding);
    charge.set(edge_bytes);
    for span in watch.spans(m) {
        for e in span {
            let [a, b] = ends[e].map(|v| verts[v as usize]);
            let d = sub(b, a);
            length[e] = norm(d);
            dir[e] = if length[e] > 0.0 { scale(d, 1.0 / length[e]) } else { [0.0; 3] };
            let [s, r] = sides[e];
            let (f, g) = ((s / 3) as usize, (r / 3) as usize);
            // the turn from f's normal to g's about the edge as f runs it: + where the surface is convex
            let run = if corner(s, 0) == ends[e][0] { dir[e] } else { scale(dir[e], -1.0) };
            let (nf, ng) = (mesh.normals[f], mesh.normals[g]);
            bend[e] = dot(cross(nf, ng), run).atan2(dot(nf, ng)).to_degrees();
            rounding[e] = turned_by_rounding(f, mesh) + turned_by_rounding(g, mesh);
        }
    }
    watch.check()?;

    // each vertex's edges
    let nv = verts.len();
    let mut start = vec![0u32; nv + 1];
    for e in watch.indices(m) {
        for v in ends[e] {
            start[v as usize + 1] += 1;
        }
    }
    for v in watch.indices(nv) {
        start[v + 1] += start[v];
    }
    let mut at = vec![NONE; 2 * m];
    let mut fill = start.clone();
    for e in watch.indices(m) {
        for v in ends[e] {
            at[fill[v as usize] as usize] = e as u32;
            fill[v as usize] += 1;
        }
    }
    charge.set(edge_bytes + held!(&start, &at, &fill));
    drop(fill);
    watch.check()?;
    let around = |v: u32| &at[start[v as usize] as usize..start[v as usize + 1] as usize];

    // each edge's continuation at each end (next[2e]: at ends[0], next[2e + 1]: at ends[1]): the edge there it turns
    // into least, when that one turns least into it too, by no more than TURN_MOST
    let most = TURN_MOST.to_radians().cos();
    let mut next = vec![NONE; 2 * m];
    let walk_bytes = edge_bytes + held!(&start, &at, &next);
    charge.set(walk_bytes);
    let mut best: Vec<(u32, f64)> = Vec::new();
    for v in watch.indices(nv) {
        let es = around(v as u32);
        if es.len() < 2 {
            continue;
        }
        if watch.ticks(es.len() * es.len()) {
            break;
        }
        // the way from v along each edge
        let out = |e: u32| if ends[e as usize][0] == v as u32 { dir[e as usize] } else { scale(dir[e as usize], -1.0) };
        best.clear();
        for &e in es {
            let (de, mut pick) = (out(e), (NONE, -2.0));
            for &o in es {
                // the cosine of the turn from e (coming in to v) into o (going out)
                let c = -dot(de, out(o));
                if o != e && c > pick.1 {
                    pick = (o, c);
                }
            }
            best.push(pick);
        }
        for (i, &e) in es.iter().enumerate() {
            let (o, c) = best[i];
            let Some(j) = es.iter().position(|&x| x == o) else { continue };
            if best[j].0 == e && c >= most {
                let end = usize::from(ends[e as usize][0] != v as u32);
                next[2 * e as usize + end] = o;
            }
        }
    }
    watch.check()?;

    // the chains: from each edge no chain has, walked back from ends[0], then on from ends[1]
    let mut chain_of = vec![NONE; m];
    let mut chains: Vec<(Vec<u32>, bool)> = Vec::new();
    let mut back = Vec::new();
    // the bytes the chains' lists hold
    let mut lists = 0;
    for first in watch.indices(m) {
        charge.at(first, || walk_bytes + held!(&chain_of, &chains, &back) + lists);
        if chain_of[first] != NONE {
            continue;
        }
        let id = chains.len() as u32;
        chain_of[first] = id;
        // walks from edge e through its end v: the edges after it, whether it came round to `first`
        let mut walk = |e: usize, v: u32, list: &mut Vec<u32>| -> bool {
            let (mut e, mut v) = (e, v);
            loop {
                if watch.ticks(1) {
                    return false;
                }
                let end = usize::from(ends[e][0] != v);
                let o = next[2 * e + end];
                if o == NONE {
                    return false;
                }
                if o as usize == first {
                    return true;
                }
                if chain_of[o as usize] != NONE {
                    return false;
                }
                chain_of[o as usize] = id;
                list.push(o);
                e = o as usize;
                v = if ends[e][0] == v { ends[e][1] } else { ends[e][0] };
            }
        };
        back.clear();
        let closed = walk(first, ends[first][0], &mut back);
        let mut list: Vec<u32> = back.iter().rev().copied().collect();
        list.push(first as u32);
        if !closed {
            let mut on = Vec::new();
            walk(first, ends[first][1], &mut on);
            list.extend(on);
        }
        lists += vec_bytes(&list);
        chains.push((list, closed));
    }
    watch.check()?;
    drop(back);
    let chain_bytes = walk_bytes + held!(&chain_of, &chains) + lists;
    charge.set(chain_bytes);

    // each edge as its chain runs it: whether forwards (ends[0] to ends[1]), and its left facet side first
    let mut forward = vec![true; m];
    for (list, closed) in watch.watched(&chains) {
        let Some(&e0) = list.first() else { continue };
        // the first edge's start: the end it does not share with the second (a closed chain's: the one it shares with its last)
        let e0 = e0 as usize;
        let shared_end = |a: usize, b: usize| ends[a].into_iter().find(|v| ends[b].contains(v));
        let mut from = match (list.get(1), *closed) {
            (Some(&e1), false) => shared_end(e0, e1 as usize).map_or(ends[e0][0], |v| if v == ends[e0][0] { ends[e0][1] } else { ends[e0][0] }),
            (Some(_), true) => list.last().and_then(|&l| shared_end(e0, l as usize)).unwrap_or(ends[e0][0]),
            (None, _) => ends[e0][0],
        };
        for &e in list {
            let e = e as usize;
            forward[e] = ends[e][0] == from;
            from = if forward[e] { ends[e][1] } else { ends[e][0] };
        }
    }
    watch.check()?;

    let geometry = Geometry {
        mesh,
        ends: &ends,
        sides: &sides,
        dir: &dir,
        length: &length,
        bend: &bend,
        rounding: &rounding,
        chain_of: &chain_of,
        idx: &idx,
        verts: &verts,
        start: &start,
        at: &at,
        watch,
    };
    let mut edges: Vec<Edge> = Vec::with_capacity(m);
    charge.set(chain_bytes + held!(&forward, &edges));
    for span in watch.spans(m) {
        for e in span {
            let [a, b] = ends[e].map(|v| verts[v as usize]);
            // the left facet runs the edge in the chain's direction
            let s0_from = corner(sides[e][0], 0);
            let first_left = (s0_from == ends[e][0]) == forward[e];
            let [l, r] = if first_left { sides[e] } else { [sides[e][1], sides[e][0]] };
            let read = [l, r].map(|s| side(e, s, &geometry));
            let reach = read.map(|x| x.reach);
            let step = 0.5 * (reach[0] + reach[1]);
            let on_step = |x: &SideRead| x.rate.map(|rate| rate * step);
            edges.push(Edge {
                ends: if forward[e] { [a, b] } else { [b, a] },
                facets: [(l / 3) as usize, (r / 3) as usize],
                sides: [(l % 3) as u8, (r % 3) as u8],
                length: length[e],
                bend: bend[e],
                rounding: rounding[e],
                reach,
                side: [on_step(&read[0]), on_step(&read[1])],
                side_rounding: read.map(|x| x.rounding * step),
                turns: read.map(|x| x.rates.map(|r| r.map(|r| r * step))),
                turn_rounding: read.map(|x| x.roundings.map(|r| r * step)),
                chain: chain_of[e] as usize,
            });
        }
    }
    watch.check()?;

    // the runs: each chain cut where its edges cross the crease limit (a closed chain crossing it opens at a crossing)
    let over = |e: u32| bend[e as usize].abs() > BEND_MAX;
    let mut runs: Vec<(Vec<u32>, bool)> = Vec::with_capacity(chains.len());
    let mut run_lists = 0;
    for (list, closed) in watch.watched(chains) {
        charge.at(runs.len(), || chain_bytes + held!(&forward, &edges, &runs) + run_lists);
        if watch.ticks(list.len()) {
            break;
        }
        let cut = |i: usize| i > 0 && over(list[i]) != over(list[i - 1]);
        let crossing = (1..list.len()).find(|&i| cut(i));
        let Some(first) = crossing else {
            run_lists += vec_bytes(&list);
            runs.push((list, closed));
            continue;
        };
        // where the runs start, from the first crossing round: a closed chain's run across its end is one run
        let start = if closed { first } else { 0 };
        let mut run: Vec<u32> = Vec::new();
        for k in 0..list.len() {
            let i = (start + k) % list.len();
            if !run.is_empty() && over(list[i]) != over(run[run.len() - 1]) {
                run_lists += vec_bytes(&run);
                runs.push((std::mem::take(&mut run), false));
            }
            run.push(list[i]);
        }
        run_lists += vec_bytes(&run);
        runs.push((run, false));
    }
    watch.check()?;
    for (r, (list, _)) in watch.watched(runs.iter().enumerate()) {
        if watch.ticks(list.len()) {
            break;
        }
        for &e in list {
            if let Some(edge) = edges.get_mut(e as usize) {
                edge.chain = r;
            }
        }
    }
    watch.check()?;

    let mut out: Vec<Chain> = Vec::with_capacity(runs.len());
    let mut out_lists = 0;
    for (i, (list, closed)) in watch.watched(runs.iter().enumerate()) {
        charge.at(i, || chain_bytes + held!(&forward, &edges, &runs, &out) + run_lists + out_lists);
        let chain = classed(list, *closed, &edges, watch);
        out_lists += vec_bytes(&chain.edges);
        out.push(chain);
    }
    watch.check()?;
    Ok(Borders { edges, chains: out, open, shared, degenerate })
}

/// The mesh's edges as [`find`] reads them.
struct Geometry<'g> {
    mesh: &'g Mesh,
    ends: &'g [[u32; 2]],
    sides: &'g [[u32; 2]],
    dir: &'g [V3],
    length: &'g [f64],
    bend: &'g [f64],
    rounding: &'g [f64],
    chain_of: &'g [u32],
    idx: &'g [u32],
    verts: &'g [V3],
    /// Each vertex's edges: those of vertex v at[start[v]..start[v + 1]].
    start: &'g [u32],
    at: &'g [u32],
    watch: &'g Watch<'g>,
}

impl Geometry<'_> {
    /// The corner of facet side `s` (3 x facet + side) `k` on from its start (0: its start, 1: its end, 2: the far one).
    fn corner(&self, s: u32, k: u32) -> u32 {
        self.idx[(3 * (s / 3) + (s % 3 + k) % 3) as usize]
    }

    /// The edges at vertex `v`.
    fn around(&self, v: u32) -> &[u32] {
        let (a, b) = (self.start.get(v as usize), self.start.get(v as usize + 1));
        match (a, b) {
            (Some(&a), Some(&b)) => self.at.get(a as usize..b as usize).unwrap_or(&[]),
            _ => &[],
        }
    }

    /// How far vertex `v` lies from edge `e`'s line.
    fn off_line(&self, e: usize, v: u32) -> f64 {
        let a = self.verts[self.ends[e][0] as usize];
        norm(cross(sub(self.verts[v as usize], a), self.dir[e]))
    }

    /// The edge at vertex `v` that runs along edge `from` (within TURN_MOST either way) with the most of its length beside
    /// `from`'s (not beyond its ends), the one most nearly along it of those as long beside; not of `chain`, nor of facet `t`
    /// (the one between them):
    /// with the facet side of it beyond (the one whose far corner lies farther from `from`'s line).
    fn far_line(&self, v: u32, chain: u32, t: u32, from: usize) -> Option<(usize, u32)> {
        let least = TURN_MOST.to_radians().cos();
        let (a, along, long) = (self.verts[self.ends[from][0] as usize], self.dir[from], self.length[from]);
        let mut best: Option<(usize, f64, f64)> = None;
        let around = self.around(v);
        // a vertex of many edges (a fan's apex) is scanned once for each edge read beside it
        if self.watch.ticks(around.len()) {
            return None;
        }
        for &x in around {
            let x = x as usize;
            if self.chain_of[x] == chain || self.sides[x].iter().any(|&s| s / 3 == t) {
                continue;
            }
            let c = dot(self.dir[x], along).abs();
            // where its ends lie along `from`, from its start
            let [p, q] = self.ends[x].map(|w| dot(sub(self.verts[w as usize], a), along));
            let beside = p.max(q).min(long) - p.min(q).max(0.0);
            if c >= least && beside > 0.0 && best.is_none_or(|(_, b, bc)| beside > b || (beside == b && c > bc)) {
                best = Some((x, beside, c));
            }
        }
        let (x, ..) = best?;
        let [p, q] = self.sides[x];
        let beyond = if self.off_line(from, self.corner(p, 2)) >= self.off_line(from, self.corner(q, 2)) { p } else { q };
        Some((x, beyond))
    }

    /// The point of edge `x`'s line nearest `p`.
    fn foot(&self, x: usize, p: V3) -> V3 {
        let a = self.verts[self.ends[x][0] as usize];
        add(a, scale(self.dir[x], dot(sub(p, a), self.dir[x])))
    }
}

/// What one side of an edge shows.
#[derive(Clone, Copy)]
struct SideRead {
    /// How far the side's first line of vertices lies from the edge (where there is none, the facet beside it reaches).
    reach: f64,
    /// The surface's turn beyond it, per length (degrees per model unit; signed as the bends): None where no line runs along
    /// the edge there.
    rate: Option<f64>,
    /// How far the mesh's rounding may turn the facets that turn is read on, per length.
    rounding: f64,
    /// The turn at each line, per length, and its rounding.
    rates: [Option<f64>; SIDE_STEPS],
    roundings: [f64; SIDE_STEPS],
}

/// The bend the surface shows on one side of edge `e`, beside facet side `s` (the edge's own side of its facet).
///
/// The facet beside a chain is usually half of a flat quad: the next bend lies at the next line of vertices, the one
/// through the facet's far corner. So the side is read there: the line through that corner that runs along the edge
/// (within TURN_MOST, and beside it, not beyond its ends), the bend across it, as a turn per length over the spaces either
/// side of it (from the edge to it, and from it to the next line beyond, found the same way); then once more at that
/// next line (SIDE_STEPS), the smaller turn of the two taken. Each space is measured from the middle of the line before
/// it: lines that close in on each other (a cone's rulings) are spaced half way along, and slanting chords one turned from
/// the next (a cylinder in uneven triangles) are spaced alike. Put on the edge's own step (the mean of its two sides' spaces) it is the bend the side would show there:
/// inside a face cut in chords, even or not, a chord's turn over the chords either side of it is the same per length (the
/// curve's), so the three agree; inside a plane the line through the far corner is one of its own rows, bending by
/// nothing. A far corner on the mesh's open rim with no line along leaves the side unknown: the mesh shows nothing beyond.
///
/// Why the facet's far corner and not the flat piece's far edge: a flat piece of a plane cut in a grid is the whole face,
/// and its far edge is the face's far border, the bend of another chain; the vertices inside it are the mesh's own
/// samples of its flatness. A quad's two halves share their far line, so on a chord the two readings are one.
///
/// Where it fails: a face cut in one or two chords across, or a plane whose facets span it from border to border, has no
/// line of vertices inside it, and its side is read at its far border; a corner where no edge runs along leaves the side
/// unknown.
fn side(e: usize, s: u32, g: &Geometry) -> SideRead {
    let t = s / 3;
    let height = 2.0 * g.mesh.areas[t as usize] / g.length[e];
    let mut read = SideRead { reach: 0.0, rate: None, rounding: 0.0, rates: [None; SIDE_STEPS], roundings: [0.0; SIDE_STEPS] };
    if !(height.is_finite() && height > 0.0) {
        return read;
    }
    let chain = g.chain_of[e];
    // the lines beyond, each with the facet side beyond it
    let mut lines = [(0usize, 0u32); SIDE_STEPS + 1];
    let mut found = 0;
    let (mut from, mut corner, mut facet) = (e, g.corner(s, 2), t);
    while found < lines.len() {
        let Some((x, beyond)) = g.far_line(corner, chain, facet, from) else { break };
        lines[found] = (x, beyond);
        found += 1;
        (from, corner, facet) = (x, g.corner(beyond, 2), beyond / 3);
    }
    if found == 0 {
        read.reach = height;
        return read;
    }
    // the spaces: from the edge to the first line, from each line to the next (past the last, its facet's reach), each from
    // the middle of the one before
    let mut space = [0.0; SIDE_STEPS + 2];
    let mut from = e;
    for (k, &(x, _)) in lines[..found].iter().enumerate() {
        let [a, b] = g.ends[from].map(|v| g.verts[v as usize]);
        let middle = scale(add(a, b), 0.5);
        space[k] = norm(sub(g.foot(x, middle), middle));
        from = x;
    }
    let (x, beyond) = lines[found - 1];
    space[found] = 2.0 * g.mesh.areas[(beyond / 3) as usize] / g.length[x];
    read.reach = space[0];
    for k in 0..found.min(SIDE_STEPS) {
        let span = 0.5 * (space[k] + space[k + 1]);
        if !(span.is_finite() && span > 0.0) {
            break;
        }
        let x = lines[k].0;
        let rate = g.bend[x] / span;
        read.rates[k] = Some(rate);
        read.roundings[k] = g.rounding[x] / span;
        if read.rate.is_none_or(|r| rate.abs() < r.abs()) {
            read.rate = Some(rate);
            read.rounding = g.rounding[x] / span;
        }
    }
    if !(read.reach.is_finite() && read.reach > 0.0) {
        read.reach = height;
    }
    read
}

/// How far facet `t` turns when a corner of it moves by the mesh's rounding (degrees): as the NG walk reads it
/// (painting/bend_ng.rs).
fn turned_by_rounding(t: usize, mesh: &Mesh) -> f64 {
    let side = |k: usize| norm(sub(mesh.corner(t, (k + 1) % 3), mesh.corner(t, k)));
    let longest = side(0).max(side(1)).max(side(2));
    // its least height
    let height = 2.0 * mesh.areas[t] / longest;
    (PREFLIGHT_DEV * mesh.diagonal).atan2(height).to_degrees()
}

/// The median of `v` (value, weight) by weight; 0 for none (reorders `v`).
fn weighted_median(v: &mut [(f64, f64)]) -> f64 {
    v.sort_by(|a, b| cmp_f64(a.0, b.0));
    let total: f64 = v.iter().map(|x| x.1).sum();
    let mut sum = 0.0;
    for &(x, w) in v.iter() {
        sum += w;
        if sum >= 0.5 * total {
            return x;
        }
    }
    v.last().map_or(0.0, |x| x.0)
}

/// A run of `list` (edge numbers, in order), its three bends and its class, from its edges' (each weighed by its length).
///
/// A run whose edges all bend past the crease limit is a crease. Under it, each side is compared with the bend across by
/// their difference on each edge: the run's is the median, and it agrees when it is no more than the allowance: the
/// median of how far the mesh's rounding may turn the facets the two are read on, of how far the edges' differences stray
/// from the run's (its own scatter), and of how far each edge's side reading stands from the mean of its two turns (the
/// side's own scatter: a face's turning shows the same at both, a border beyond it does not). A side whose allowance is as
/// large as the bend across tells nothing of it, and is unknown. A tangent join needs both sides to tell, and the bend
/// across between them; one side agreeing reads inside, whatever the other.
fn classed(list: &[u32], closed: bool, edges: &[Edge], watch: &Watch) -> Chain {
    let of = |e: &u32| edges.get(*e as usize);
    let length: f64 = list.iter().filter_map(of).map(|e| e.length).sum();
    let _ = watch.ticks(list.len());
    let mut buf: Vec<(f64, f64)> = Vec::with_capacity(list.len());
    let mut median = |f: &dyn Fn(&Edge) -> Option<f64>| -> Option<f64> {
        buf.clear();
        buf.extend(list.iter().filter_map(of).filter_map(|e| f(e).map(|x| (x, e.length))));
        (!buf.is_empty()).then(|| weighted_median(&mut buf))
    };
    let across = median(&|e| Some(e.bend)).unwrap_or(0.0);
    let sides = [0, 1].map(|k| median(&|e| e.side[k]));
    let own = {
        let spread = median(&|e| Some((e.bend - across).abs())).unwrap_or(0.0);
        spread + median(&|e| Some(e.rounding)).unwrap_or(0.0)
    };
    // each side's difference from the bend across (the run's: the median of its edges'), and its allowance
    let mut differ = |k: usize| -> Option<(f64, f64)> {
        let d = median(&|e| e.side[k].map(|s| e.bend - s))?;
        let spread = median(&|e| e.side[k].map(|s| (e.bend - s - d).abs())).unwrap_or(0.0);
        let rounding = median(&|e| e.side[k].map(|_| e.rounding + e.side_rounding[k])).unwrap_or(0.0);
        let scatter = median(&|e| e.side[k].map(|_| side_scatter(&e.turns[k]))).unwrap_or(0.0);
        Some((d, spread + rounding + scatter))
    };
    let read = [differ(0), differ(1)];
    let allowance = read.map(|x| x.map_or(own, |(_, a)| a));
    // a side tells of the bend across only where it is read closer than that bend
    let d = read.map(|x| x.filter(|&(_, a)| a < across.abs()));
    let told = d.map(|x| x.is_some());
    let agrees = d.map(|x| x.is_some_and(|(d, a)| d.abs() <= a));
    let crease = !list.is_empty() && list.iter().filter_map(of).all(|e| e.bend.abs() > BEND_MAX);
    let class = match d {
        _ if crease => Class::Crease,
        _ if agrees[0] || agrees[1] => Class::Inside,
        // no side tells: a run bending by nothing is inside a flat face; else nothing tells
        [None, None] if across.abs() <= own => Class::Inside,
        [Some((dl, _)), Some((dr, _))] if list.len() >= LEAST_EDGES && dl * dr < 0.0 => Class::Tangent,
        _ => Class::Undecided,
    };
    Chain { edges: list.iter().map(|&e| e as usize).collect(), length, closed, across, sides, told, allowance, class }
}

/// How far a side's reading (the smaller of its turns) stands from the mean of its turns: half their difference; none with
/// one turn read.
fn side_scatter(turns: &[Option<f64>; SIDE_STEPS]) -> f64 {
    match turns {
        [Some(a), Some(b)] => 0.5 * (a - b).abs(),
        _ => 0.0,
    }
}
