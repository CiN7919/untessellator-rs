//! THE REGIONS BETWEEN A MESH'S BORDERS, read by merging groups of facets (experimental: no flow uses it).
//!
//! borders.rs reads each chain of edges alone; this reads the groups of facets either side of a junction. It starts
//! from atoms and merges groups, the surest first, while the junction between two reads as the inside of both.
//!
//! The ATOMS: facets joined across edges bending no more than the mesh's rounding may turn their two facets (a plane's
//! facets, however cut). A facet of no area (no taller than a corner is known) turns any way and joins nothing through
//! its own sides; coplanar facets of area meeting through such facets join, and so do coplanar facets paired at a side
//! shared by more than two (corners welded together, two sheets on one plane): paired as the solid pairs them, by their
//! angular order round the side. A facet of no area joins the facets along its longest side when they are one atom.
//!
//! A JUNCTION between two groups is the edges between them. Its edges bending past BEND_MAX are creases whatever
//! happens; its edges at or under it, joined where they meet, are runs, each read apart. A run is read by:
//!
//! - its TURNING: a group with steps enough at the vertices inside it (more than a shape operator's nine unknowns) has
//!   its shape operator fitted, the map from a step across it to the turn of its normal there. At the junction it
//!   predicts how the group's facet beside each edge turns into the facet across; inside a face the facets across turn
//!   as predicted. The prediction may miss by the mesh's rounding, the run's own scatter of bends, the fit's scatter (to
//!   the reach of the largest of as many deviates) and the share of a turn the fit cannot tell there (its leverage at
//!   the step, as h / (1 + h) of BEND_MAX). Past that the run is a border;
//! - its PATTERN: inside a face cut in rows, the facets facing each other across a run are as alike as those along
//!   it, on either side (similarity::score). Where they are less alike than the rows along it by more than the groups'
//!   own scatter of likeness (and the share the rounding makes of a likeness on facets so narrow), the facets change
//!   shape at the run: a border. Where a side's facets along it are all alike (a band of rows) the pattern tells
//!   nothing: a band runs on either side of a border as inside a face;
//! - WHERE NOTHING READS (neither side has steps enough to fit a turning, nor rows along the run to show a pattern):
//!   the facets across it must be alike (similarity::score, by length, at or above LIKE_LEAST, as the likeness groups
//!   join them). A face's facets side by side are cut alike; two faces' seldom are. Between two flat pieces (atoms with
//!   no vertex inside them) the pieces are compared as wholes too: as many facets each, matched one to one by shape
//!   (each piece's facets in the order of their sides and areas), alike where every pair is. A curve cut in strips of
//!   one quad each repeats strip by strip though a strip's two halves differ.
//!
//! A SIDE WITH TOO FEW STEPS for a fit of its own shows nothing of its own: a step lies on an inside edge, so a side
//! with no more inside edges than the shape operator's nine unknowns could not be fitted were every vertex inside it
//! (a facet or two, a fan of a few). Where its neighbour shows its turning, the neighbour alone judges it: the groups
//! merge where the neighbour turns into it as its shape predicts, within its allowance, whatever the pattern or the
//! likeness says; else the junction is a border. A side that could be fitted but shows no turning (a flat piece of
//! many facets with no vertex inside it) keeps the rule above.
//!
//! Where both sides show their turning and it holds on both, the facets' shape changing across is no border: a face
//! cut in rows of another width beyond a line is still one face. Elsewhere the turning and the pattern each can tell a
//! border. Beside a crease the bar is higher: a run on a junction that also holds a crease merges the groups only where
//! both sides are fitted and their turning holds across every run; where nothing reads, the crease beside it is the
//! evidence and the junction stays a border. A crease left inside a region so is a border of its own there, and its
//! ends are no vertex inside the region (it bends as no step of the region's turning does).
//!
//! The merging: every junction that reads inside is a candidate, keyed by how sure (its reading) and how far it bends
//! (of two read alike, the one bending less first); each round merges the junctions keyed no worse than every other
//! junction of both their groups, then reads again the junctions of the groups that changed. It ends when no junction
//! reads inside. The same regions come whatever order the facets come in, and however the part is turned.
//!
//! Where it fails: a face cut so coarsely that it shows no vertex inside it and no row along its borders is read by its
//! facets' likeness alone, and a face cut in uneven triangles is cut where its facets differ; a face whose fit scatters
//! widely (coarse chords) reads inside against a neighbour that turns no more than its scatter. A piece that could be
//! fitted but shows nothing (more inside edges than the fit's unknowns, no vertex inside it) beside a face that shows
//! its turning stays apart where its pattern differs; flat pieces of different counts are not compared as wholes.

use super::borders::{self, LEAST_EDGES};
use super::geom::{V3, cmp_f64, cross, dot, norm, normalize, scale, sub};
use super::hashing::{HashMap, HashSet};
use super::measurements::PREFLIGHT_DEV;
use super::mesh::Mesh;
use super::painting::{BEND_MAX, LIKE_LEAST};
use super::similarity::{self, UNLIKE};
use super::watch::{Charge, Error, Watch, map_bytes, vec_bytes};
use std::cmp::Ordering;

/// No edge, vertex or group.
const NONE: u32 = u32::MAX;
/// Readings equal to one part in this many of their size are equal: two junctions read alike (a run of rows either side
/// of a line of symmetry, the same figures summed in another order) key alike, so the merge order does not hinge on the
/// last bits of a sum.
const SAME: f64 = 1e9;
/// A shape operator has nine unknowns (a 3 x 3 map from a step to the turn of the normal): a group with no more steps
/// than that has no turning read.
const UNKNOWNS: f64 = 9.0;
/// Corners within this share of the mesh's diagonal are one vertex, as borders::find welds them.
const WELD: f64 = 1e-6;
/// A mesh with no extent welds its corners to this many a unit, as borders::find does.
const WELD_UNSCALED: f64 = 1e4;

/// What decided a junction left between two regions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decided {
    /// Every edge bends past BEND_MAX.
    Crease,
    /// A run at or under BEND_MAX beside a crease, where the turning of both sides did not hold across every run.
    BesideCrease,
    /// The turning of a side with too few steps for a fit of its own (see the module), its neighbour's alone: the neighbour's facets do not turn into the small side's as the neighbour's shape predicts.
    Neighbour,
    /// The turning: a side's facets do not turn into the facets across as its shape predicts.
    Turning,
    /// The pattern: the facets across are less alike than those along it.
    Pattern,
    /// Nothing read, and the facets across are unlike (similarity::score under LIKE_LEAST).
    Unlike,
}

impl Decided {
    pub const ALL: [Decided; 6] = [Decided::Crease, Decided::BesideCrease, Decided::Neighbour, Decided::Turning, Decided::Pattern, Decided::Unlike];

    pub fn name(self) -> &'static str {
        match self {
            Decided::Crease => "crease",
            Decided::BesideCrease => "beside a crease",
            Decided::Neighbour => "the neighbour's turning",
            Decided::Turning => "turning",
            Decided::Pattern => "pattern",
            Decided::Unlike => "unlike facets",
        }
    }
}

/// A mesh edge between two facets, as borders::find reads it.
#[derive(Clone, Copy, Debug)]
pub struct EdgeRead {
    pub facets: [usize; 2],
    pub ends: [V3; 2],
    pub length: f64,
    /// Degrees, + where the surface is convex.
    pub bend: f64,
    /// A crease (bending past BEND_MAX) left inside a region: a border of its own there.
    pub crease_inside: bool,
}

/// A junction left between two regions: its edges and what it read (its run read worst).
#[derive(Clone, Debug)]
pub struct Junction {
    /// The two regions (each numbered by its least facet), the lower first.
    pub regions: [u32; 2],
    /// Its edges (into [`Regions::edges`]).
    pub edges: Vec<u32>,
    pub length: f64,
    /// Of its edges at or under BEND_MAX, the length; and the crease length beside them.
    pub under: f64,
    pub crease: f64,
    /// Its worst run: the median bend (degrees, by length), how far the turning missed against its allowance (None
    /// where neither side shows its turning), the pattern's reading against its allowance (None where it tells
    /// nothing), the likeness of the facets across (similarity::score, by length).
    pub bend: f64,
    pub turning: Option<f64>,
    pub pattern: Option<f64>,
    pub likeness: f64,
    /// Which side shows its turning, and how many facets each holds.
    pub shaped: [bool; 2],
    pub facets: [f64; 2],
    pub decided: Decided,
}

/// The regions of a mesh.
#[derive(Clone, Debug, Default)]
pub struct Regions {
    /// Each facet's region, numbered by its least facet.
    pub region: Vec<u32>,
    pub count: usize,
    pub edges: Vec<EdgeRead>,
    pub junctions: Vec<Junction>,
    /// The atoms it began from, the merging's rounds and merges.
    pub atoms: usize,
    pub rounds: usize,
    pub merges: usize,
}

/// A mesh edge as the merging reads it.
#[derive(Clone, Copy, Debug)]
struct Ed {
    f: usize,
    g: usize,
    a: u32,
    b: u32,
    len: f64,
    bend: f64,
    /// How far the mesh's rounding may turn its two facets (degrees).
    rounding: f64,
    /// Each facet's height over it.
    hf: f64,
    hg: f64,
    /// similarity::score of its two facets.
    score: f64,
}

/// The mesh's vertices, edges and what lies round each vertex.
struct Topo<'m> {
    mesh: &'m Mesh,
    n: usize,
    verts: Vec<V3>,
    vid: Vec<[u32; 3]>,
    edges: Vec<Ed>,
    /// Each vertex's edges and facets: at[start[v]..start[v + 1]].
    edge_start: Vec<u32>,
    edge_at: Vec<u32>,
    facet_start: Vec<u32>,
    facet_at: Vec<u32>,
    /// How closely a corner is known (Mesh::rounding, model units).
    corner: f64,
    /// Per edge between two flat pieces (atoms with no vertex inside them): the pieces' likeness as wholes
    /// ([`pieces_score`]); 0 elsewhere.
    pieces: Vec<f64>,
}

impl Topo<'_> {
    fn vedges(&self, v: u32) -> &[u32] {
        let v = v as usize;
        match (self.edge_start.get(v), self.edge_start.get(v + 1)) {
            (Some(&a), Some(&b)) => self.edge_at.get(a as usize..b as usize).unwrap_or(&[]),
            _ => &[],
        }
    }
    fn vfacets(&self, v: u32) -> &[u32] {
        let v = v as usize;
        match (self.facet_start.get(v), self.facet_start.get(v + 1)) {
            (Some(&a), Some(&b)) => self.facet_at.get(a as usize..b as usize).unwrap_or(&[]),
            _ => &[],
        }
    }
    fn bytes(&self) -> usize {
        vec_bytes(&self.verts)
            + vec_bytes(&self.vid)
            + vec_bytes(&self.edges)
            + vec_bytes(&self.edge_start)
            + vec_bytes(&self.edge_at)
            + vec_bytes(&self.facet_start)
            + vec_bytes(&self.facet_at)
            + vec_bytes(&self.pieces)
    }
}

/// The bytes borders::find's answer holds.
fn borders_bytes(b: &borders::Borders) -> usize {
    vec_bytes(&b.edges) + vec_bytes(&b.chains) + b.chains.iter().map(|c| vec_bytes(&c.edges)).sum::<usize>()
}

/// Each vertex's items (edges or facets): the starts and the list, items in the order given.
fn lists(nv: usize, items: &[(u32, u32)], watch: &Watch) -> (Vec<u32>, Vec<u32>) {
    let mut start = vec![0u32; nv + 1];
    for &(v, _) in watch.watched(items) {
        if let Some(s) = start.get_mut(v as usize + 1) {
            *s += 1;
        }
    }
    for v in watch.indices(nv) {
        start[v + 1] += start[v];
    }
    let mut at = vec![NONE; items.len()];
    let mut fill = start.clone();
    for &(v, x) in watch.watched(items) {
        if let Some(f) = fill.get_mut(v as usize)
            && let Some(slot) = at.get_mut(*f as usize)
        {
            *slot = x;
            *f += 1;
        }
    }
    (start, at)
}

fn topo<'m>(mesh: &'m Mesh, watch: &Watch, charge: &mut Charge) -> Result<Topo<'m>, Error> {
    let found = borders::find(mesh, watch)?;
    let n = mesh.count;
    let quant = if mesh.diagonal > 0.0 && mesh.diagonal.is_finite() { 1.0 / (WELD * mesh.diagonal) } else { WELD_UNSCALED };
    let mut ids: HashMap<[i64; 3], u32> = HashMap::default();
    let mut verts: Vec<V3> = Vec::new();
    let id = |p: V3, verts: &mut Vec<V3>, ids: &mut HashMap<[i64; 3], u32>| -> u32 {
        // halves round up, as the mesh's welding
        let key = [(p[0] * quant + 0.5).floor() as i64, (p[1] * quant + 0.5).floor() as i64, (p[2] * quant + 0.5).floor() as i64];
        *ids.entry(key).or_insert_with(|| {
            verts.push(p);
            (verts.len() - 1) as u32
        })
    };
    let mut vid = vec![[0u32; 3]; n];
    let base = borders_bytes(&found);
    for t in watch.indices(n) {
        charge.at(t, || base + vec_bytes(&vid) + map_bytes(&ids) + vec_bytes(&verts));
        for (k, slot) in vid[t].iter_mut().enumerate() {
            *slot = id(mesh.corner(t, k), &mut verts, &mut ids);
        }
    }
    watch.check()?;
    let mut edges: Vec<Ed> = Vec::with_capacity(found.edges.len());
    for (i, e) in watch.watched(found.edges.iter()).enumerate() {
        charge.at(i, || base + vec_bytes(&vid) + map_bytes(&ids) + vec_bytes(&verts) + vec_bytes(&edges));
        let (f, g) = (e.facets[0], e.facets[1]);
        let (af, ag) = (mesh.areas.get(f).copied().unwrap_or(0.0), mesh.areas.get(g).copied().unwrap_or(0.0));
        edges.push(Ed {
            f,
            g,
            a: id(e.ends[0], &mut verts, &mut ids),
            b: id(e.ends[1], &mut verts, &mut ids),
            len: e.length,
            bend: e.bend,
            rounding: e.rounding,
            hf: 2.0 * af / e.length,
            hg: 2.0 * ag / e.length,
            score: similarity::score(mesh, f, g),
        });
    }
    watch.check()?;
    drop(ids);
    drop(found);
    let nv = verts.len();
    let mut pairs: Vec<(u32, u32)> = Vec::with_capacity(2 * edges.len());
    for (i, e) in watch.watched(edges.iter()).enumerate() {
        pairs.push((e.a, i as u32));
        pairs.push((e.b, i as u32));
    }
    watch.check()?;
    charge.set(vec_bytes(&vid) + vec_bytes(&verts) + vec_bytes(&edges) + 3 * vec_bytes(&pairs));
    let (edge_start, edge_at) = lists(nv, &pairs, watch);
    watch.check()?;
    pairs.clear();
    for (f, v) in watch.watched(vid.iter()).enumerate() {
        for &x in v {
            pairs.push((x, f as u32));
        }
    }
    watch.check()?;
    let (facet_start, facet_at) = lists(nv, &pairs, watch);
    watch.check()?;
    drop(pairs);
    let t = Topo { mesh, n, verts, vid, edges, edge_start, edge_at, facet_start, facet_at, corner: mesh.rounding, pieces: Vec::new() };
    charge.set(t.bytes());
    Ok(t)
}

/// The root of `x` in the union-find `p`, its path pointed at the root.
pub(super) fn find(p: &mut [u32], x: u32) -> u32 {
    let mut r = x;
    while let Some(&up) = p.get(r as usize)
        && up != r
    {
        r = up;
    }
    let mut y = x;
    while let Some(&up) = p.get(y as usize)
        && up != r
    {
        p[y as usize] = r;
        y = up;
    }
    r
}

/// `f` and `g` in one set, numbered by the lower root.
pub(super) fn join(p: &mut [u32], f: u32, g: u32) {
    let (x, y) = (find(p, f), find(p, g));
    if x != y
        && let Some(slot) = p.get_mut(x.max(y) as usize)
    {
        *slot = x.min(y);
    }
}

/// The angle between two directions (degrees).
fn angle(a: V3, b: V3) -> f64 {
    norm(cross(a, b)).atan2(dot(a, b)).to_degrees()
}

/// The median of `v` (value, weight) by weight, its values not finite or of no weight left out (reorders `v`); NaN
/// for none.
fn wmedian(v: &mut Vec<(f64, f64)>) -> f64 {
    v.retain(|x| x.0.is_finite() && x.1 > 0.0);
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    let half = v.iter().map(|x| x.1).sum::<f64>() / 2.0;
    let mut acc = 0.0;
    for x in v.iter() {
        acc += x.1;
        if acc >= half {
            return x.0;
        }
    }
    v.last().map_or(f64::NAN, |x| x.0)
}

/// The median absolute deviation of `v` from `m`, by weight.
fn wmad(v: &[(f64, f64)], m: f64) -> f64 {
    let mut d: Vec<(f64, f64)> = v.iter().map(|x| ((x.0 - m).abs(), x.1)).collect();
    wmedian(&mut d)
}

/// The median of `v`, its values not finite left out; NaN for none. Of an even count, the upper of the middle two.
fn median(mut v: Vec<f64>) -> f64 {
    v.retain(|x| x.is_finite());
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

fn inverse3(m: &[f64; 9]) -> Option<[f64; 9]> {
    let det = m[0] * (m[4] * m[8] - m[5] * m[7]) - m[1] * (m[3] * m[8] - m[5] * m[6]) + m[2] * (m[3] * m[7] - m[4] * m[6]);
    if !det.is_finite() || det == 0.0 {
        return None;
    }
    let i = 1.0 / det;
    Some([
        (m[4] * m[8] - m[5] * m[7]) * i,
        (m[2] * m[7] - m[1] * m[8]) * i,
        (m[1] * m[5] - m[2] * m[4]) * i,
        (m[5] * m[6] - m[3] * m[8]) * i,
        (m[0] * m[8] - m[2] * m[6]) * i,
        (m[2] * m[3] - m[0] * m[5]) * i,
        (m[3] * m[7] - m[4] * m[6]) * i,
        (m[1] * m[6] - m[0] * m[7]) * i,
        (m[0] * m[4] - m[1] * m[3]) * i,
    ])
}

fn mul3(a: &[f64; 9], b: &[f64; 9]) -> [f64; 9] {
    let mut o = [0.0; 9];
    for i in 0..3 {
        for j in 0..3 {
            o[3 * i + j] = (0..3).map(|k| a[3 * i + k] * b[3 * k + j]).sum();
        }
    }
    o
}

fn apply3(k: &[f64; 9], v: V3) -> V3 {
    [k[0] * v[0] + k[1] * v[1] + k[2] * v[2], k[3] * v[0] + k[4] * v[1] + k[5] * v[2], k[6] * v[0] + k[7] * v[1] + k[8] * v[2]]
}

fn quad(m: &[f64; 9], v: V3) -> f64 {
    dot(v, apply3(m, v))
}

/// Readings equal to SAME parts of their size, equal.
fn quant(x: f64) -> f64 {
    if x.is_finite() { (x * SAME).round() / SAME } else { x }
}

fn is_crease(e: &Ed) -> bool {
    e.bend.abs() > BEND_MAX
}

/// Two points in lexicographic order (as coordinates compare).
fn lex(a: &[f64], b: &[f64]) -> Ordering {
    a.iter().zip(b).map(|(x, y)| cmp_f64(*x, *y)).find(|o| o.is_ne()).unwrap_or(Ordering::Equal)
}

/// A group's figures: sums over its facets, its inside edges and its steps, so two groups' merged are their sums.
#[derive(Clone, Copy, Debug, Default)]
struct Fig {
    facets: f64,
    /// Over its inside edges: length, length x score, length x score^2 (similarity::score of the two facets).
    sc: [f64; 3],
    /// Its steps (from a facet to the next across an edge at a vertex inside it): sums of dc dc^T, dn dc^T, |dn|^2,
    /// and how many.
    cc: [f64; 9],
    nc: [f64; 9],
    nn: f64,
    count: f64,
    /// Its vertices inside it.
    inner: f64,
    /// Its inside edges (a crease left inside excepted): the most steps it could hold, were every vertex inside it.
    edges: f64,
}

impl Fig {
    fn add(&mut self, o: &Fig) {
        self.facets += o.facets;
        for k in 0..3 {
            self.sc[k] += o.sc[k];
        }
        for k in 0..9 {
            self.cc[k] += o.cc[k];
            self.nc[k] += o.nc[k];
        }
        self.nn += o.nn;
        self.count += o.count;
        self.inner += o.inner;
        self.edges += o.edges;
    }
    fn step(&mut self, dc: V3, dn: V3) {
        for i in 0..3 {
            for j in 0..3 {
                self.cc[3 * i + j] += dc[i] * dc[j];
                self.nc[3 * i + j] += dn[i] * dc[j];
            }
        }
        self.nn += dot(dn, dn);
        self.count += 1.0;
    }
    fn edge(&mut self, e: &Ed) {
        self.edges += 1.0;
        self.sc[0] += e.len;
        self.sc[1] += e.len * e.score;
        self.sc[2] += e.len * e.score * e.score;
    }
    /// The scatter of its inside edges' likeness, by length (NaN with none).
    fn score_sd(&self) -> f64 {
        if self.sc[0] <= 0.0 {
            return f64::NAN;
        }
        let m = self.sc[1] / self.sc[0];
        (self.sc[2] / self.sc[0] - m * m).max(0.0).sqrt()
    }
    /// Its shape operator fitted to its steps (least squares, the steps' spread inverted, a share of its trace added so
    /// a flat spread inverts), that inverse, and the fit's scatter per step; None with no more steps than unknowns.
    fn shape(&self) -> Option<([f64; 9], [f64; 9], f64)> {
        if self.count <= UNKNOWNS {
            return None;
        }
        let trace = self.cc[0] + self.cc[4] + self.cc[8];
        let mut c = self.cc;
        for k in [0, 4, 8] {
            c[k] += 1e-9 * trace.max(f64::MIN_POSITIVE);
        }
        let inv = inverse3(&c)?;
        let k = mul3(&self.nc, &inv);
        let mut tr = 0.0;
        for i in 0..9 {
            tr += k[i] * self.nc[i];
        }
        let left = (self.nn - tr).max(0.0);
        Some((k, inv, (left / (self.count - UNKNOWNS)).sqrt()))
    }
}

/// A run's readings.
#[derive(Clone, Copy, Debug, Default)]
struct Rd {
    edges: usize,
    len: f64,
    bend: f64,
    bend_mad: f64,
    bend_max: f64,
    rounding: f64,
    res: [f64; 2],
    sd: [f64; 2],
    unk: [f64; 2],
    shaped: [bool; 2],
    count: [f64; 2],
    /// Each side's inside edges (Fig::edges).
    sides_edges: [f64; 2],
    cross: f64,
    along: [f64; 2],
    insd: [f64; 2],
    facets: [f64; 2],
    h: [f64; 2],
    like: f64,
    /// The whole junction's: its runs, and its length over BEND_MAX.
    runs: usize,
    crease_len: f64,
}

/// The pattern at the run's vertices: (cross, along). Cross: at each vertex, each facet there of either side against
/// its likest facet there of the other (similarity::score), the median; along: each side's facets at a vertex against
/// their likest at the run's next vertex on the same side (a facet at both is at neither), the median.
fn matching(t: &Topo, group: &[u32], ga: u32, gb: u32, edges: &[u32], watch: &Watch) -> (f64, [f64; 2]) {
    let mut nb: HashMap<u32, Vec<u32>> = HashMap::default();
    for &e in edges {
        let Some(x) = t.edges.get(e as usize) else { continue };
        nb.entry(x.a).or_default().push(x.b);
        nb.entry(x.b).or_default().push(x.a);
    }
    let side = |v: u32, g: u32| -> Vec<u32> { t.vfacets(v).iter().copied().filter(|&f| group.get(f as usize) == Some(&g)).collect() };
    let likest = |from: &[u32], to: &[u32]| -> Vec<f64> {
        from.iter().map(|&f| to.iter().map(|&h| similarity::score(t.mesh, f as usize, h as usize)).fold(f64::NAN, f64::max)).collect()
    };
    let mut cross = Vec::new();
    let mut along = [Vec::new(), Vec::new()];
    let mut vs: Vec<u32> = nb.keys().copied().collect();
    vs.sort_unstable();
    for v in watch.watched(vs) {
        let (a, b) = (side(v, ga), side(v, gb));
        if watch.ticks(a.len() * b.len()) {
            break;
        }
        let mut c = likest(&a, &b);
        c.extend(likest(&b, &a));
        cross.push(median(c));
        let ws = nb.get(&v).map_or(&[][..], |w| &w[..]);
        for (k, g) in [ga, gb].into_iter().enumerate() {
            let here = side(v, g);
            let mut best = Vec::new();
            for &w in ws {
                let there = side(w, g);
                if watch.ticks(here.len() * there.len()) {
                    break;
                }
                let only_here: Vec<u32> = here.iter().copied().filter(|f| !there.contains(f)).collect();
                let only_there: Vec<u32> = there.iter().copied().filter(|f| !here.contains(f)).collect();
                if !only_there.is_empty() {
                    best.extend(likest(&only_here, &only_there));
                }
            }
            along[k].push(median(best));
        }
    }
    let [a0, a1] = along;
    (median(cross), [median(a0), median(a1)])
}

/// The groups' state: each facet's group (numbered by its least facet), their members and figures, the vertices
/// inside a group, the edges inside one, those whose steps are counted, the creases left inside a region and the
/// vertices they hold back, and the junctions between groups (their edges).
struct State {
    parent: Vec<u32>,
    group: Vec<u32>,
    members: Vec<Vec<u32>>,
    figs: HashMap<u32, Fig>,
    interior: Vec<bool>,
    inside: Vec<bool>,
    counted: Vec<bool>,
    crease_in: Vec<bool>,
    held: Vec<bool>,
    junc: HashMap<(u32, u32), Vec<u32>>,
    /// Each group's neighbours (the other group of each of its junctions), ascending.
    adj: HashMap<u32, Vec<u32>>,
    /// Per vertex: the last round in which facets of two merging groups met at it (0: none yet). A run's pattern read
    /// in an earlier round is read again (see [`Patterns`]).
    stamp: Vec<u32>,
    /// The bytes of the members' and the junctions' lists, kept as they change.
    lists: usize,
}

impl State {
    fn new(t: &Topo, start: &[u32], rimmed: &[bool], watch: &Watch) -> Result<State, Error> {
        let group = start.to_vec();
        let mut members: Vec<Vec<u32>> = vec![Vec::new(); t.n];
        let mut figs: HashMap<u32, Fig> = HashMap::default();
        for f in watch.indices(t.n) {
            members[group[f] as usize].push(f as u32);
            figs.entry(group[f]).or_default().facets += 1.0;
        }
        watch.check()?;
        let nv = t.verts.len();
        let mut interior = vec![false; nv];
        for v in watch.indices(nv) {
            let fs = t.vfacets(v as u32);
            interior[v] = !rimmed[v] && fs.first().is_some_and(|&f0| fs.iter().all(|&f| group[f as usize] == group[f0 as usize]));
            if interior[v]
                && let Some(&f0) = fs.first()
            {
                figs.entry(group[f0 as usize]).or_default().inner += 1.0;
            }
        }
        watch.check()?;
        let m = t.edges.len();
        let inside: Vec<bool> = watch.map(&t.edges, |e| group[e.f] == group[e.g]);
        let mut counted = vec![false; m];
        let mut junc: HashMap<(u32, u32), Vec<u32>> = HashMap::default();
        for (i, e) in watch.watched(t.edges.iter()).enumerate() {
            if inside[i] {
                let x = figs.entry(group[e.f]).or_default();
                x.edge(e);
                if interior[e.a as usize] || interior[e.b as usize] {
                    counted[i] = true;
                    x.step(sub(t.mesh.centroids[e.g], t.mesh.centroids[e.f]), sub(t.mesh.normals[e.g], t.mesh.normals[e.f]));
                }
            } else {
                let (p, q) = (group[e.f], group[e.g]);
                junc.entry((p.min(q), p.max(q))).or_default().push(i as u32);
            }
        }
        watch.check()?;
        let mut adj: HashMap<u32, Vec<u32>> = HashMap::default();
        for &(a, b) in watch.watched(junc.keys()) {
            adj.entry(a).or_default().push(b);
            adj.entry(b).or_default().push(a);
        }
        watch.check()?;
        for v in watch.watched(adj.values_mut()) {
            v.sort_unstable();
        }
        watch.check()?;
        let lists = members.iter().map(vec_bytes).sum::<usize>() + junc.values().map(vec_bytes).sum::<usize>();
        Ok(State {
            parent: group.clone(),
            group,
            members,
            figs,
            interior,
            inside,
            counted,
            crease_in: vec![false; m],
            held: vec![false; nv],
            junc,
            adj,
            stamp: vec![0; nv],
            lists,
        })
    }

    /// The neighbours of group `g`.
    fn neighbours(&self, g: u32) -> &[u32] {
        self.adj.get(&g).map_or(&[][..], |v| &v[..])
    }

    fn bytes(&self) -> usize {
        vec_bytes(&self.parent)
            + vec_bytes(&self.group)
            + vec_bytes(&self.members)
            + self.lists
            + map_bytes(&self.figs)
            + vec_bytes(&self.interior)
            + vec_bytes(&self.inside)
            + vec_bytes(&self.counted)
            + vec_bytes(&self.crease_in)
            + vec_bytes(&self.held)
            + map_bytes(&self.junc)
            + map_bytes(&self.adj)
            + self.adj.values().map(vec_bytes).sum::<usize>()
            + vec_bytes(&self.stamp)
    }

    /// The groups of `pairs` merged: their figures summed, their junctions joined, the edges now inside a group counted
    /// (a crease among them a border of its own, no part of the figures) and the vertices now inside one with their
    /// steps. The vertices where facets of two of the groups merged meet are stamped with `round`. The groups that
    /// changed.
    fn merge(&mut self, t: &Topo, pairs: &[(u32, u32)], rimmed: &[bool], round: u32, watch: &Watch) -> Result<HashSet<u32>, Error> {
        let mut olds: Vec<u32> = pairs.iter().flat_map(|&(a, b)| [a, b]).collect();
        olds.sort_unstable();
        olds.dedup();
        for &(a, b) in watch.watched(pairs) {
            join(&mut self.parent, a, b);
        }
        let mut roots: HashMap<u32, Vec<u32>> = HashMap::default();
        for &o in watch.watched(&olds) {
            let r = find(&mut self.parent, o);
            roots.entry(r).or_default().push(o);
        }
        watch.check()?;
        let mut changed = HashSet::default();
        let mut keys: Vec<u32> = roots.keys().copied().collect();
        keys.sort_unstable();
        for r in watch.watched(keys) {
            let Some(list) = roots.get(&r) else { continue };
            let mut fig = Fig::default();
            for &o in list {
                if let Some(f) = self.figs.remove(&o) {
                    fig.add(&f);
                }
            }
            // the largest group's list kept, the others' appended to it; only the facets not yet in group `r` change
            // group, and every vertex of the appended facets is stamped (any vertex where facets of two of them meet
            // has a facet of a group other than the largest)
            let size = |o: u32| self.members.get(o as usize).map_or(0, Vec::len);
            let big = list.iter().copied().fold(r, |b, o| if size(o) > size(b) { o } else { b });
            let mut mem = self.members.get_mut(big as usize).map(std::mem::take).unwrap_or_default();
            self.lists = self.lists.saturating_sub(vec_bytes(&mem));
            let kept = mem.len();
            for &o in list {
                if o == big {
                    continue;
                }
                let Some(m) = self.members.get_mut(o as usize).map(std::mem::take) else { continue };
                self.lists = self.lists.saturating_sub(vec_bytes(&m));
                if watch.ticks(m.len()) {
                    break;
                }
                for &f in &m {
                    for &v in t.vid.get(f as usize).map_or(&[][..], |c| &c[..]) {
                        if let Some(x) = self.stamp.get_mut(v as usize) {
                            *x = round;
                        }
                    }
                }
                mem.extend(m);
            }
            let from = if big == r { kept } else { 0 };
            if watch.ticks(mem.len() - from) {
                break;
            }
            for &f in &mem[from..] {
                self.group[f as usize] = r;
            }
            self.figs.insert(r, fig);
            self.lists += vec_bytes(&mem);
            if let Some(m) = self.members.get_mut(r as usize) {
                *m = mem;
            }
            changed.insert(r);
        }
        watch.check()?;
        // the junctions of the groups merged, found by their neighbours
        let mut keys: Vec<(u32, u32)> = Vec::new();
        for &o in watch.watched(&olds) {
            keys.extend(self.neighbours(o).iter().map(|&n| (o.min(n), o.max(n))));
        }
        watch.check()?;
        keys.sort_unstable();
        keys.dedup();
        let mut rekeyed: Vec<(u32, u32)> = Vec::new();
        let mut now_inside = Vec::new();
        for &k in watch.watched(&keys) {
            let Some(es) = self.junc.remove(&k) else { continue };
            self.lists = self.lists.saturating_sub(vec_bytes(&es));
            if watch.ticks(es.len()) {
                break;
            }
            let (ra, rb) = (self.group[k.0 as usize], self.group[k.1 as usize]);
            if ra == rb {
                for &e in &es {
                    self.inside[e as usize] = true;
                    let y = &t.edges[e as usize];
                    if is_crease(y) {
                        // a crease left inside the region: a border of its own, no part of its figures
                        self.crease_in[e as usize] = true;
                        self.held[y.a as usize] = true;
                        self.held[y.b as usize] = true;
                        continue;
                    }
                    if let Some(f) = self.figs.get_mut(&ra) {
                        f.edge(y);
                    }
                }
                now_inside.extend(es);
            } else {
                let key = (ra.min(rb), ra.max(rb));
                let list = self.junc.entry(key).or_default();
                self.lists = self.lists.saturating_sub(vec_bytes(list));
                list.extend(es);
                self.lists += vec_bytes(list);
                rekeyed.push(key);
            }
        }
        watch.check()?;
        // the neighbours: the groups merged lose theirs, their neighbours lose them, the junctions re-keyed are added
        let mut outer: Vec<u32> = keys.iter().flat_map(|&(a, b)| [a, b]).filter(|x| olds.binary_search(x).is_err()).collect();
        outer.sort_unstable();
        outer.dedup();
        for o in &olds {
            self.adj.remove(o);
        }
        for &n in watch.watched(&outer) {
            if let Some(v) = self.adj.get_mut(&n) {
                v.retain(|x| olds.binary_search(x).is_err());
            }
        }
        watch.check()?;
        rekeyed.sort_unstable();
        rekeyed.dedup();
        let mut grown: Vec<u32> = Vec::new();
        for &(a, b) in watch.watched(&rekeyed) {
            self.adj.entry(a).or_default().push(b);
            self.adj.entry(b).or_default().push(a);
            grown.extend([a, b]);
        }
        watch.check()?;
        grown.sort_unstable();
        grown.dedup();
        for &g in watch.watched(&grown) {
            if let Some(v) = self.adj.get_mut(&g) {
                v.sort_unstable();
                v.dedup();
            }
        }
        watch.check()?;
        now_inside.sort_unstable();
        for &e in watch.watched(&now_inside) {
            let x = &t.edges[e as usize];
            for v in [x.a, x.b] {
                let vi = v as usize;
                let fs = t.vfacets(v);
                if self.interior[vi] || rimmed[vi] || self.held[vi] || fs.is_empty() {
                    continue;
                }
                if watch.ticks(fs.len() + t.vedges(v).len()) {
                    break;
                }
                let g = self.group[fs[0] as usize];
                if !fs.iter().all(|&f| self.group[f as usize] == g) {
                    continue;
                }
                self.interior[vi] = true;
                if let Some(f) = self.figs.get_mut(&g) {
                    f.inner += 1.0;
                }
                for &q in t.vedges(v) {
                    let qi = q as usize;
                    if self.inside[qi] && !self.counted[qi] && !self.crease_in[qi] {
                        self.counted[qi] = true;
                        let y = &t.edges[qi];
                        if let Some(f) = self.figs.get_mut(&g) {
                            f.step(sub(t.mesh.centroids[y.g], t.mesh.centroids[y.f]), sub(t.mesh.normals[y.g], t.mesh.normals[y.f]));
                        }
                    }
                }
            }
        }
        watch.check()?;
        Ok(changed)
    }
}

/// The pattern read on each run (as [`matching`] reads it: the likeness across, and along on each side, the side of the
/// run's first edge's facet `f` first) and the round it was read in. A run's pattern hangs only on its edges and on
/// which facets lie on each side at their vertices: it is kept while no vertex of the run has had facets of two merging
/// groups meet at it since (State::stamp), however the groups' figures change.
#[derive(Default)]
struct Patterns {
    at: HashMap<Vec<u32>, (u32, f64, [f64; 2])>,
    round: u32,
    bytes: usize,
}

impl Patterns {
    /// The bytes held.
    fn bytes(&self) -> usize {
        map_bytes(&self.at) + self.bytes
    }

    /// Only the readings still kept, of runs whose edges all lie between two groups, once they hold more than `room`.
    fn prune(&mut self, s: &State, t: &Topo, room: usize, watch: &Watch) {
        if self.bytes() <= room {
            return;
        }
        let round = self.round;
        self.at.retain(|run, x| {
            !watch.ticks(run.len())
                && run.iter().all(|&e| {
                    let y = &t.edges[e as usize];
                    !s.inside[e as usize] && s.stamp[y.a as usize] < x.0 && s.stamp[y.b as usize] < x.0
                })
                && x.0 <= round
        });
        self.bytes = self.at.keys().map(vec_bytes).sum();
    }
}

/// A run read: its readings on each side (`ga`, `gb`) by the groups' figures.
fn read(t: &Topo, s: &State, ga: u32, gb: u32, edges: &[u32], pat: &mut Patterns, watch: &Watch) -> Rd {
    let empty = Fig::default();
    let fs = [s.figs.get(&ga).unwrap_or(&empty), s.figs.get(&gb).unwrap_or(&empty)];
    let shapes = [fs[0].shape(), fs[1].shape()];
    let mut r = Rd { edges: edges.len(), ..Default::default() };
    let mut bends = Vec::new();
    let mut rounds = Vec::new();
    let mut hs = [Vec::new(), Vec::new()];
    let mut res = [Vec::new(), Vec::new()];
    let mut sds = [Vec::new(), Vec::new()];
    let mut unk = [Vec::new(), Vec::new()];
    let mut like = 0.0;
    let mesh = t.mesh;
    for &ei in edges {
        let e = &t.edges[ei as usize];
        r.len += e.len;
        like += e.len * e.score.max(t.pieces.get(ei as usize).copied().unwrap_or(0.0));
        bends.push((e.bend, e.len));
        rounds.push((e.rounding, e.len));
        r.bend_max = r.bend_max.max(e.bend.abs());
        for (k, g) in [ga, gb].into_iter().enumerate() {
            let (own, other, h) = if s.group[e.f] == g { (e.f, e.g, e.hf) } else { (e.g, e.f, e.hg) };
            if h > 0.0 {
                hs[k].push((h.ln(), e.len));
            }
            let Some((kk, inv, sd)) = shapes[k] else { continue };
            let dc = sub(mesh.centroids[other], mesh.centroids[own]);
            let dn = sub(mesh.normals[other], mesh.normals[own]);
            let pred = apply3(&kk, dc);
            res[k].push((norm(sub(dn, pred)).to_degrees(), e.len));
            sds[k].push((sd.to_degrees(), e.len));
            // the step's leverage on the fit, along the facet (the turn it cannot tell there: h / (1 + h))
            let n = mesh.normals[own];
            let dt = sub(dc, scale(n, dot(dc, n)));
            let lev = quad(&inv, dt);
            let share = if lev.is_finite() { lev.max(0.0) / (1.0 + lev.max(0.0)) } else { 1.0 };
            unk[k].push((share, e.len));
        }
    }
    r.like = if r.len > 0.0 { like / r.len } else { 0.0 };
    r.bend = wmedian(&mut bends);
    r.bend_mad = wmad(&bends, r.bend);
    r.rounding = wmedian(&mut rounds);
    for k in 0..2 {
        r.h[k] = wmedian(&mut hs[k]);
        r.shaped[k] = shapes[k].is_some();
        r.count[k] = fs[k].count;
        r.sides_edges[k] = fs[k].edges;
        r.facets[k] = fs[k].facets;
        r.insd[k] = fs[k].score_sd();
        r.unk[k] = if unk[k].is_empty() { 0.0 } else { wmedian(&mut unk[k]) };
        if r.shaped[k] {
            r.res[k] = wmedian(&mut res[k]);
            r.sd[k] = wmedian(&mut sds[k]);
        } else {
            r.res[k] = f64::NAN;
            r.sd[k] = f64::NAN;
        }
    }
    // the pattern: read again only where a vertex of the run has had facets of two merging groups meet at it since
    let a_first = edges.first().is_none_or(|&e| s.group.get(t.edges[e as usize].f) == Some(&ga));
    let kept = |round: u32| {
        edges.iter().all(|&e| {
            let y = &t.edges[e as usize];
            s.stamp[y.a as usize] < round && s.stamp[y.b as usize] < round
        })
    };
    let (cross, along) = match pat.at.get(edges).filter(|x| kept(x.0)) {
        Some(&(_, c, [x, y])) => (c, if a_first { [x, y] } else { [y, x] }),
        None => {
            let (c, al) = matching(t, &s.group, ga, gb, edges, watch);
            let by_first = if a_first { al } else { [al[1], al[0]] };
            if pat.at.insert(edges.to_vec(), (pat.round, c, by_first)).is_none() {
                pat.bytes += std::mem::size_of_val(edges);
            }
            (c, al)
        }
    };
    r.cross = cross;
    r.along = along;
    r
}

/// How far a likeness may move when each corner of facets this narrow moves by the rounding: two corners' share of
/// the height, against UNLIKE.
fn score_rounding(corner: f64, height: f64) -> f64 {
    2.0 * corner / height.max(f64::MIN_POSITIVE) / UNLIKE
}

/// A verdict: d (0 surest; past 1 not inside), the turning's and the pattern's parts, whether each told, and whether
/// nothing read and the facets across were unlike.
#[derive(Clone, Copy, Debug, Default)]
struct Verdict {
    d: f64,
    parts: [f64; 2],
    told: [bool; 2],
    unlike: bool,
    /// Decided by a small side's neighbour's turning alone.
    small: bool,
}

fn verdict(r: &Rd, corner: f64) -> Verdict {
    let mut v = Verdict::default();
    if r.bend_max > BEND_MAX || r.edges == 0 {
        v.d = f64::INFINITY;
        v.parts = [f64::INFINITY; 2];
        return v;
    }
    // the turning, on each side that shows it: its miss against the rounding, the run's scatter, the fit's scatter to
    // the reach of the largest of its steps' deviates (of n deviates scattered by s, the largest is about s sqrt(2 ln n))
    // and the share of the turn the fit cannot tell there
    for k in 0..2 {
        if r.shaped[k] {
            v.told[0] = true;
            let reach = (2.0 * r.count[k].max(1.0).ln()).sqrt().max(1.0);
            let allow = r.rounding + r.bend_mad + r.sd[k] * reach + r.unk[k] * BEND_MAX;
            v.parts[0] = v.parts[0].max(r.res[k].abs() / allow.max(f64::MIN_POSITIVE));
        }
    }
    // the pattern: the facets across less alike than those along, against the groups' scatter of likeness and the
    // rounding's share on facets as narrow as the narrower side's; nothing where a side's rows along are all alike
    let narrow = r.h[0].min(r.h[1]).exp();
    let floor = score_rounding(corner, narrow);
    let along = r.along[0].min(r.along[1]);
    if along.is_finite() {
        let band = along >= 1.0 - floor && r.edges >= LEAST_EDGES;
        if r.cross.is_finite() && !band {
            v.told[1] = true;
            let allow = r.insd.iter().copied().filter(|x| x.is_finite()).fold(0.0, f64::max);
            v.parts[1] = (along - r.cross).max(0.0) / (allow + floor);
        }
    }
    let [turn, pattern] = v.parts;
    // a side with too few steps for a fit of its own (no more inside edges than the fit's unknowns: it could not be
    // fitted were every vertex inside it) shows nothing of its own: beside a side that shows its turning, that turning
    // decides, whatever the pattern or the facets' likeness says
    if (0..2).any(|k| !r.shaped[k] && r.sides_edges[k] <= UNKNOWNS && r.shaped[1 - k]) {
        v.d = quant(turn);
        v.small = true;
        return v;
    }
    // where both sides show their turning and it holds, the facets' shape changing across is no border
    v.d = quant(if r.shaped[0] && r.shaped[1] && turn <= 1.0 { turn } else { turn.max(pattern) });
    // where nothing reads, the facets across must be alike
    if !v.told[0] && !v.told[1] && !(r.like >= LIKE_LEAST) {
        v.d = f64::INFINITY;
        v.unlike = true;
    }
    v
}

/// The junction's edges at or under BEND_MAX in runs (joined where they meet at a vertex; in the edges' order by their
/// ends' coordinates, each run's too), and its length over BEND_MAX.
fn runs_of(t: &Topo, es: &[u32]) -> (Vec<Vec<u32>>, f64) {
    let key = |e: u32| {
        let x = &t.edges[e as usize];
        let (p, q) = (t.verts[x.a as usize], t.verts[x.b as usize]);
        let (lo, hi) = if lex(&p, &q).is_lt() { (p, q) } else { (q, p) };
        [lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]]
    };
    let mut es = es.to_vec();
    es.sort_by(|&x, &y| lex(&key(x), &key(y)));
    let mut over = 0.0;
    let under: Vec<u32> = es
        .iter()
        .copied()
        .filter(|&e| {
            let c = is_crease(&t.edges[e as usize]);
            if c {
                over += t.edges[e as usize].len;
            }
            !c
        })
        .collect();
    let mut p: Vec<u32> = (0..under.len() as u32).collect();
    let mut at: HashMap<u32, u32> = HashMap::default();
    for (i, &e) in under.iter().enumerate() {
        let x = &t.edges[e as usize];
        for v in [x.a, x.b] {
            if let Some(&j) = at.get(&v) {
                join(&mut p, i as u32, j);
            } else {
                at.insert(v, i as u32);
            }
        }
    }
    let mut runs: Vec<Vec<u32>> = Vec::new();
    let mut idx: HashMap<u32, usize> = HashMap::default();
    for (i, &e) in under.iter().enumerate() {
        let r = find(&mut p, i as u32);
        let k = *idx.entry(r).or_insert_with(|| {
            runs.push(Vec::new());
            runs.len() - 1
        });
        runs[k].push(e);
    }
    (runs, over)
}

/// A junction read and judged: each run apart, the worst run's reading kept (the merge's key takes the most any run
/// bends); beside a crease, every run must read inside by the turning of both sides.
fn judge(t: &Topo, s: &State, a: u32, b: u32, es: &[u32], pat: &mut Patterns, watch: &Watch) -> (Rd, Verdict, bool) {
    if watch.ticks(es.len()) {
        return (Rd::default(), Verdict { d: f64::INFINITY, ..Default::default() }, false);
    }
    let (runs, over) = runs_of(t, es);
    let mut worst: Option<(Rd, Verdict)> = None;
    let mut most = 0.0f64;
    let mut all_turn = true;
    for run in &runs {
        let r = read(t, s, a, b, run, pat, watch);
        let v = verdict(&r, t.corner);
        most = most.max(r.bend_max);
        all_turn &= r.shaped[0] && r.shaped[1] && v.told[0] && v.parts[0] <= 1.0;
        let worse = match &worst {
            None => true,
            Some((w, x)) => v.d > x.d || (v.d == x.d && r.bend_max > w.bend_max),
        };
        if worse {
            worst = Some((r, v));
        }
    }
    let (mut r, mut v) = worst.unwrap_or((Rd::default(), Verdict { d: f64::INFINITY, parts: [f64::INFINITY; 2], ..Default::default() }));
    r.runs = runs.len();
    r.crease_len = over;
    r.bend_max = r.bend_max.max(most);
    let guarded = over > 0.0 && !all_turn && !runs.is_empty();
    if guarded {
        v.d = f64::INFINITY;
    }
    (r, v, guarded)
}

/// Two flat pieces' likeness as wholes: as many facets each, matched one to one by shape (each piece's facets in the
/// order of their sides sorted by length, then their areas, as similarity::score compares them), the least likeness of
/// a pair (similarity::score); 0 for pieces of different counts. A row of a faceted curve cut in strips of a quad each
/// repeats strip by strip though a strip's two halves differ: its strips are alike as wholes, not facet by facet.
fn pieces_score(mesh: &Mesh, a: &[u32], b: &[u32]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let key = |f: u32| {
        let s = similarity::sides(mesh, f as usize);
        [s[0], s[1], s[2], mesh.areas.get(f as usize).copied().unwrap_or(0.0)]
    };
    let order = |p: &[u32]| {
        let mut v: Vec<([f64; 4], u32)> = p.iter().map(|&f| (key(f), f)).collect();
        v.sort_by(|x, y| lex(&x.0, &y.0).then(x.1.cmp(&y.1)));
        v
    };
    let (x, y) = (order(a), order(b));
    x.iter().zip(&y).map(|(f, g)| similarity::score(mesh, f.1 as usize, g.1 as usize)).fold(f64::INFINITY, f64::min)
}

/// Per edge between two atoms both flat pieces with no vertex inside them, the pieces' likeness as wholes. `base`: the
/// bytes held already.
fn pieces_of(t: &Topo, s: &State, watch: &Watch, charge: &mut Charge, base: usize) -> Result<Vec<f64>, Error> {
    let mut score = vec![0.0f64; t.edges.len()];
    let mut memo: HashMap<(u32, u32), f64> = HashMap::default();
    charge.set(base + vec_bytes(&score));
    watch.check()?;
    let flat = |g: u32| s.figs.get(&g).is_some_and(|f| f.inner == 0.0);
    for (i, e) in watch.watched(t.edges.iter()).enumerate() {
        let (x, y) = (s.group[e.f], s.group[e.g]);
        if x == y || !flat(x) || !flat(y) {
            continue;
        }
        let (a, b) = (s.members.get(x as usize).map_or(&[][..], |m| &m[..]), s.members.get(y as usize).map_or(&[][..], |m| &m[..]));
        // the two pieces' facets in order, while they are compared
        let sorting = (a.len() + b.len()) * std::mem::size_of::<([f64; 4], u32)>();
        if watch.ticks(a.len() + b.len()) || charge.set(base + vec_bytes(&score) + map_bytes(&memo) + sorting) {
            break;
        }
        score[i] = *memo.entry((x.min(y), x.max(y))).or_insert_with(|| pieces_score(t.mesh, a, b));
    }
    watch.check()?;
    Ok(score)
}

/// The atoms (see the module), each facet's numbered by its least facet; and the facets of no area.
fn atoms(t: &Topo, watch: &Watch, charge: &mut Charge, base: usize) -> Result<(Vec<u32>, Vec<bool>), Error> {
    let n = t.n;
    let mesh = t.mesh;
    let side_len = |f: usize, k: usize| norm(sub(t.verts[t.vid[f][(k + 1) % 3] as usize], t.verts[t.vid[f][k] as usize]));
    let longest: Vec<f64> = watch.map_indices(n, |f| side_len(f, 0).max(side_len(f, 1)).max(side_len(f, 2)));
    let none: Vec<bool> = watch.map_indices(n, |f| {
        let area = mesh.areas.get(f).copied().unwrap_or(0.0);
        2.0 * area / longest.get(f).copied().unwrap_or(0.0).max(f64::MIN_POSITIVE) <= t.corner || area <= 0.0
    });
    watch.check()?;
    // how far the rounding may turn a facet (degrees), as borders::find reads it
    let turned = |f: usize| {
        let height = 2.0 * mesh.areas[f] / longest[f].max(f64::MIN_POSITIVE);
        (PREFLIGHT_DEV * mesh.diagonal).atan2(height).to_degrees()
    };
    let coplanar = |f: usize, g: usize| angle(mesh.normals[f], mesh.normals[g]) <= turned(f) + turned(g);
    let mut p: Vec<u32> = (0..n as u32).collect();
    for e in watch.watched(&t.edges) {
        if none[e.f] || none[e.g] {
            continue;
        }
        if e.bend.abs() <= e.rounding {
            join(&mut p, e.f as u32, e.g as u32);
        }
    }
    watch.check()?;
    // the facets' sides: (low vertex, high vertex), the facet, whether it runs low to high; by side, then facet
    let mut sides: Vec<((u32, u32), u32, bool)> = Vec::with_capacity(3 * n);
    for f in watch.indices(n) {
        for k in 0..3 {
            let (a, b) = (t.vid[f][k], t.vid[f][(k + 1) % 3]);
            if a != b {
                sides.push(((a.min(b), a.max(b)), f as u32, a < b));
            }
        }
    }
    watch.check()?;
    sides.sort_by_key(|x| x.0);
    let bytes = base + vec_bytes(&longest) + vec_bytes(&none) + vec_bytes(&p) + 2 * vec_bytes(&sides);
    charge.set(bytes);
    watch.check()?;
    // each side's span of `sides`
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < sides.len() {
        if watch.ticks(1) {
            break;
        }
        let mut j = i + 1;
        while j < sides.len() && sides[j].0 == sides[i].0 {
            j += 1;
        }
        spans.push((i, j));
        i = j;
    }
    watch.check()?;
    charge.set(bytes + vec_bytes(&spans));
    // the facets of no area joined through their sides into clusters
    let mut zp: Vec<u32> = (0..n as u32).collect();
    for &(i, j) in watch.watched(&spans) {
        let zs: Vec<u32> = sides[i..j].iter().filter(|x| none[x.1 as usize]).map(|x| x.1).collect();
        for w in zs.windows(2) {
            join(&mut zp, w[0], w[1]);
        }
    }
    watch.check()?;
    let mut around: HashMap<u32, Vec<u32>> = HashMap::default();
    for &(i, j) in watch.watched(&spans) {
        let fs = &sides[i..j];
        let real: Vec<(u32, bool)> = fs.iter().filter(|x| !none[x.1 as usize]).map(|x| (x.1, x.2)).collect();
        if watch.ticks(real.len() * real.len()) {
            break;
        }
        if fs.len() != 2 {
            // the facets of area paired as the solid pairs them: by their angular order round the side, each running
            // it backwards with the next running it forwards (its neighbour in the same solid); two left, they pair if
            // they run it in opposite directions. A pair coplanar is one sheet
            let mut pairs: Vec<(usize, usize)> = Vec::new();
            if real.len() == 2 {
                if real[0].1 != real[1].1 {
                    pairs.push((real[0].0 as usize, real[1].0 as usize));
                }
            } else if real.len() > 2 {
                let (lo, hi) = fs[0].0;
                let (ea, eb) = (lo as usize, hi as usize);
                let ax = normalize(sub(t.verts[eb], t.verts[ea]));
                let reference = if ax[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
                let b1 = normalize(cross(ax, reference));
                let b2 = cross(ax, b1);
                let mut items: Vec<(f64, bool, u32)> = real
                    .iter()
                    .map(|&(f, fwd)| {
                        let w = t.vid[f as usize].iter().copied().find(|&x| x != lo && x != hi).unwrap_or(lo);
                        let r = sub(t.verts[w as usize], t.verts[ea]);
                        (dot(r, b2).atan2(dot(r, b1)), fwd, f)
                    })
                    .collect();
                items.sort_by(|x, y| x.0.total_cmp(&y.0).then((!x.1).cmp(&!y.1)).then(x.2.cmp(&y.2)));
                let m = items.len();
                for i in 0..m {
                    if items[i].1 {
                        continue;
                    }
                    let next = items[(i + 1) % m];
                    if next.1 {
                        pairs.push((items[i].2 as usize, next.2 as usize));
                    }
                }
            }
            for (f, g) in pairs {
                if coplanar(f, g) {
                    join(&mut p, f as u32, g as u32);
                }
            }
        }
        for z in fs.iter().filter(|x| none[x.1 as usize]) {
            let c = find(&mut zp, z.1);
            around.entry(c).or_default().extend(real.iter().map(|x| x.0));
        }
    }
    watch.check()?;
    charge.set(bytes + vec_bytes(&spans) + vec_bytes(&zp) + map_bytes(&around) + around.values().map(vec_bytes).sum::<usize>());
    watch.check()?;
    // the facets of area round each cluster of no area: coplanar, one sheet through it
    let mut cs: Vec<u32> = around.keys().copied().collect();
    cs.sort_unstable();
    for c in watch.watched(cs) {
        let Some(list) = around.get(&c) else { continue };
        let mut list = list.clone();
        list.sort_unstable();
        list.dedup();
        if watch.ticks(list.len() * list.len()) {
            break;
        }
        for i in 0..list.len() {
            for j in i + 1..list.len() {
                let (f, g) = (list[i] as usize, list[j] as usize);
                if coplanar(f, g) {
                    join(&mut p, f as u32, g as u32);
                }
            }
        }
    }
    watch.check()?;
    drop(around);
    // a facet of no area joins the facets of area along its longest side (the segment it is), when they are one atom
    let mut joins = Vec::new();
    for z in watch.indices(n) {
        if !none[z] {
            continue;
        }
        let mut best = (0.0, (0u32, 0u32));
        for k in 0..3 {
            let (a, b) = (t.vid[z][k], t.vid[z][(k + 1) % 3]);
            let l = side_len(z, k);
            if a != b && l > best.0 {
                best = (l, (a.min(b), a.max(b)));
            }
        }
        if best.0 <= 0.0 {
            continue;
        }
        let at = sides.partition_point(|x| x.0 < best.1);
        let real: Vec<u32> = sides[at..].iter().take_while(|x| x.0 == best.1).filter(|x| !none[x.1 as usize]).map(|x| x.1).collect();
        let Some(&first) = real.first() else { continue };
        let root = find(&mut p, first);
        if real.iter().all(|&f| find(&mut p, f) == root) {
            joins.push((z as u32, first));
        }
    }
    watch.check()?;
    for (z, f) in joins {
        join(&mut p, z, f);
    }
    let atom: Vec<u32> = watch.map_indices(n, |f| find(&mut p, f as u32));
    watch.check()?;
    Ok((atom, none))
}

/// The regions of `mesh` (see the module). Empty once `watch` stops (with its error).
///
/// # Errors
/// [`Error::Cancelled`] or [`Error::OverQuota`] when the watch says to stop.
pub fn regions(mesh: &Mesh, watch: &Watch) -> Result<Regions, Error> {
    let mut charge = watch.charge("the merged regions");
    let t = topo(mesh, watch, &mut charge)?;
    let base = t.bytes();
    let (atom, _none) = atoms(&t, watch, &mut charge, base)?;
    let nv = t.verts.len();
    let rimmed: Vec<bool> = watch.map_indices(nv, |v| t.vedges(v as u32).len() != t.vfacets(v as u32).len());
    watch.check()?;
    let mut s = State::new(&t, &atom, &rimmed, watch)?;
    let n_atoms = s.figs.len();
    let mut t = t;
    let held = t.bytes() + vec_bytes(&rimmed) + s.bytes();
    t.pieces = pieces_of(&t, &s, watch, &mut charge, held)?;
    drop(atom);
    let fixed = t.bytes() + vec_bytes(&rimmed);
    charge.set(fixed + s.bytes());
    watch.check()?;
    // the readings of every junction now, each group's surest key (of its junctions that read inside), the patterns
    let mut reads: HashMap<(u32, u32), (Rd, Verdict, bool)> = HashMap::default();
    let mut best: HashMap<u32, f64> = HashMap::default();
    let mut pat = Patterns::default();
    let key_of = |r: &Rd, v: &Verdict| (v.d <= 1.0).then(|| quant(v.d.max(r.bend_max / BEND_MAX)));
    let mut changed: Option<HashSet<u32>> = None;
    let mut rounds = 0;
    let mut merges = 0;
    loop {
        watch.check()?;
        rounds += 1;
        pat.round = u32::try_from(rounds).unwrap_or(u32::MAX);
        // the junctions read again: every one at first, then those of the groups that changed; the groups whose surest
        // key may have moved: those and their neighbours. Any other junction reads as it did, and any other group keeps
        // its key: no junction of theirs changed, and none of theirs was at the best of both its groups last round, or
        // it would have merged.
        let (fresh, touched): (Vec<(u32, u32)>, Vec<u32>) = match &changed {
            None => {
                let mut k: Vec<(u32, u32)> = s.junc.keys().copied().collect();
                k.sort_unstable();
                let mut g: Vec<u32> = s.adj.keys().copied().collect();
                g.sort_unstable();
                (k, g)
            }
            Some(c) => {
                let mut cs: Vec<u32> = c.iter().copied().collect();
                cs.sort_unstable();
                let (mut k, mut g) = (Vec::new(), Vec::new());
                for &x in watch.watched(&cs) {
                    g.push(x);
                    for &n in s.neighbours(x) {
                        k.push((x.min(n), x.max(n)));
                        g.push(n);
                    }
                }
                k.sort_unstable();
                k.dedup();
                g.sort_unstable();
                g.dedup();
                (k, g)
            }
        };
        watch.check()?;
        charge.set(fixed + s.bytes() + map_bytes(&reads) + map_bytes(&best) + pat.bytes() + vec_bytes(&fresh) + vec_bytes(&touched));
        for &(a, b) in watch.watched(&fresh) {
            let Some(es) = s.junc.get(&(a, b)) else { continue };
            let x = judge(&t, &s, a, b, es, &mut pat, watch);
            reads.insert((a, b), x);
        }
        watch.check()?;
        for &x in watch.watched(&touched) {
            let mut m = f64::INFINITY;
            for &n in s.neighbours(x) {
                if let Some((r, v, _)) = reads.get(&(x.min(n), x.max(n)))
                    && let Some(k) = key_of(r, v)
                {
                    m = m.min(k);
                }
            }
            best.insert(x, m);
        }
        watch.check()?;
        // the junctions keyed no worse than every other junction of both their groups: the surer first, and of two
        // read alike, the one bending less
        let at_best = |x: u32, k: f64| best.get(&x).is_some_and(|&b| k <= b);
        let mut pairs: Vec<(u32, u32)> = Vec::new();
        for &x in watch.watched(&touched) {
            for &n in s.neighbours(x) {
                let key = (x.min(n), x.max(n));
                if let Some((r, v, _)) = reads.get(&key)
                    && let Some(k) = key_of(r, v)
                    && at_best(x, k)
                    && at_best(n, k)
                {
                    pairs.push(key);
                }
            }
        }
        watch.check()?;
        pairs.sort_unstable();
        pairs.dedup();
        charge.set(fixed + s.bytes() + map_bytes(&reads) + map_bytes(&best) + pat.bytes() + vec_bytes(&pairs));
        watch.check()?;
        if pairs.is_empty() {
            break;
        }
        merges += pairs.len();
        // the junctions of the groups merging are read again next round, under their new keys
        for &(a, b) in watch.watched(&pairs) {
            for x in [a, b] {
                for &n in s.neighbours(x) {
                    reads.remove(&(x.min(n), x.max(n)));
                }
                best.remove(&x);
            }
        }
        watch.check()?;
        changed = Some(s.merge(&t, &pairs, &rimmed, pat.round, watch)?);
        pat.prune(&s, &t, 2 * s.lists + 4096, watch);
        watch.check()?;
    }
    drop(best);
    drop(pat);
    let last: Vec<((u32, u32), Rd, Verdict, bool)> = reads.into_iter().map(|(k, (r, v, g))| (k, r, v, g)).collect();
    // the regions, numbered by their least facets (a group's number is its least facet)
    let region = s.group.clone();
    let count = s.figs.len();
    let edges: Vec<EdgeRead> = watch.map(&t.edges, |e| EdgeRead {
        facets: [e.f, e.g],
        ends: [t.verts[e.a as usize], t.verts[e.b as usize]],
        length: e.len,
        bend: e.bend,
        crease_inside: false,
    });
    watch.check()?;
    let mut edges = edges;
    for (i, e) in watch.watched(edges.iter_mut()).enumerate() {
        e.crease_inside = s.crease_in[i];
    }
    watch.check()?;
    let mut open = last;
    open.sort_by_key(|x| x.0);
    let mut junctions = Vec::with_capacity(open.len());
    for ((a, b), r, v, guarded) in watch.watched(open) {
        let Some(es) = s.junc.get(&(a, b)) else { continue };
        let length: f64 = es.iter().map(|&e| t.edges[e as usize].len).sum();
        let decided = if r.runs == 0 {
            Decided::Crease
        } else if guarded {
            Decided::BesideCrease
        } else if v.small {
            Decided::Neighbour
        } else if v.unlike {
            Decided::Unlike
        } else if v.parts[0].is_finite() && v.parts[0] > 1.0 && v.told[0] {
            Decided::Turning
        } else {
            Decided::Pattern
        };
        junctions.push(Junction {
            regions: [a, b],
            edges: es.clone(),
            length,
            under: length - r.crease_len,
            crease: r.crease_len,
            bend: r.bend,
            turning: v.told[0].then_some(v.parts[0]),
            pattern: v.told[1].then_some(v.parts[1]),
            likeness: r.like,
            shaped: r.shaped,
            facets: r.facets,
            decided,
        });
    }
    watch.check()?;
    Ok(Regions { region, count, edges, junctions, atoms: n_atoms, rounds, merges })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A run between a side that shows its turning (100 steps, its facets turning across within a twentieth of a degree
    /// of its shape) and a side that shows none, with `edges` inside edges; the facets along the run far likelier than
    /// across (a pattern that tells a border on its own).
    fn beside_a_fitted_side(edges: f64, miss: f64) -> Rd {
        Rd {
            edges: 3,
            len: 3.0,
            bend: 5.0,
            bend_mad: 0.1,
            bend_max: 5.0,
            rounding: 0.01,
            res: [miss, f64::NAN],
            sd: [0.1, f64::NAN],
            unk: [0.0, 0.0],
            shaped: [true, false],
            count: [100.0, 0.0],
            sides_edges: [300.0, edges],
            cross: 0.2,
            along: [0.95, 0.95],
            insd: [0.01, 0.01],
            facets: [150.0, edges + 1.0],
            h: [0.0, 0.0],
            like: 0.2,
            runs: 1,
            crease_len: 0.0,
        }
    }

    #[test]
    fn a_side_with_too_few_steps_for_a_fit_is_judged_by_its_neighbours_turning() {
        // a fan of four (four inside edges): the neighbour's turning holds, the groups merge whatever the pattern says
        let v = verdict(&beside_a_fitted_side(4.0, 0.05), 1e-6);
        assert!(v.small && v.d <= 1.0, "{v:?}");
        // as many inside edges as the fit's unknowns: still too few
        let v = verdict(&beside_a_fitted_side(UNKNOWNS, 0.05), 1e-6);
        assert!(v.small && v.d <= 1.0, "{v:?}");
        // the neighbour does not turn into it as its shape predicts: a border
        let v = verdict(&beside_a_fitted_side(4.0, 5.0), 1e-6);
        assert!(v.small && v.d > 1.0, "{v:?}");
    }

    #[test]
    fn a_side_that_could_be_fitted_but_shows_nothing_keeps_the_rule() {
        // ten inside edges: steps enough, were its vertices inside it; the pattern tells the border
        let v = verdict(&beside_a_fitted_side(UNKNOWNS + 1.0, 0.05), 1e-6);
        assert!(!v.small && v.d > 1.0, "{v:?}");
    }

    #[test]
    fn the_median_by_weight_takes_the_middle_weight() {
        let mut v = vec![(3.0, 1.0), (1.0, 1.0), (2.0, 5.0), (f64::NAN, 9.0)];
        assert_eq!(wmedian(&mut v), 2.0);
        assert!(wmedian(&mut Vec::new()).is_nan());
    }

    #[test]
    fn an_empty_mesh_has_no_regions() {
        let Ok(mesh) = Mesh::new(Vec::new()) else { return };
        let r = regions(&mesh, &Watch::none()).unwrap();
        assert_eq!(r.count, 0);
    }
}
