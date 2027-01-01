//! Facets, adjacency and curvature of a triangle soup (js/meshCore.js, js/bodies.js pairEdges, js/curvature.js).

use super::geom::*;
use super::hashing::{Fixed, HashMap};
use super::watch::{Error, Holder, Watch, map_bytes, vec_bytes};
use std::collections::hash_map::Entry;
use std::hash::BuildHasher;

/// One edge to a neighbouring facet and the dihedral angle across it, in degrees.
#[derive(Clone, Copy, Debug)]
pub struct Edge {
    pub neighbor: usize,
    pub angle: f64,
}

pub struct Curvature {
    pub k1: Vec<f64>,
    pub valid: Vec<bool>,
}

/// Per-facet geometry of flat positions (9 per triangle), each facet once ([`once`]).
pub struct Mesh {
    pub count: usize,
    pub positions: Vec<f64>,
    pub centroids: Vec<V3>,
    pub normals: Vec<V3>,
    pub areas: Vec<f64>,
    pub degenerate: Vec<bool>,
    pub adjacency: Vec<Vec<Edge>>,
    pub curvature: Curvature,
    /// Bounding-box diagonal.
    pub diagonal: f64,
    /// How closely a corner is known (model units), stored to single precision as an STL file stores it: f32::EPSILON of
    /// its coordinates, so of the largest of any corner's, however far from the origin the part lies (its size, the
    /// diagonal, bounds it only for a part at the origin). No distance measured from the corners is known closer.
    pub rounding: f64,
    /// Median of sqrt(area): the growth's distance scale.
    pub median_size: f64,
    /// Median dihedral of the mesh's bending edges (1-60 degrees): a coarse mesh has a large one.
    pub step_angle: f64,
    /// The fits made on it so far (fit.rs).
    pub fits: super::fit::Cache,
    /// The tolerance, x the diagonal: a group is exact, and on its surface, when every vertex is within it
    /// (default PREFLIGHT_DEV, 1e-5; set_tolerance raises it for a part whose maker allows more).
    pub on_rel: f64,
    /// Whether more than two of its facets meet at some edge: bodies touch there, or a sheet stands on one, and
    /// `adjacency` pairs them by their order round it.
    pub(super) crowded: bool,
    /// How many of the facets given repeated another and were left out ([`once`]).
    pub repeated: usize,
    /// Each facet's number among those given, ascending; empty where none was left out ([`Mesh::given`]).
    given: Vec<usize>,
    /// The facet each one left out repeated ([`Once::twice`]).
    pub(super) twice: Vec<usize>,
    /// The bytes its own tables hold (bytes, without the fits), counted once as it is built.
    tables: usize,
}

impl Mesh {
    /// The bytes it holds (see watch.rs, the ledger): its facets' corners, centroids, normals, areas, curvature and
    /// neighbours, and the fits made on it so far.
    pub fn bytes(&self) -> usize {
        self.tables + self.fits.bytes()
    }

    /// The mesh of `positions`, nine coordinates per facet (three corners); an error when they are not whole facets.
    /// A facet that repeats another is left out, counted in `repeated`, and those after it move up: [`Mesh::given`] is
    /// a facet's number in `positions`.
    pub fn new(positions: Vec<f64>) -> Result<Mesh, String> {
        Mesh::new_watched(positions, &Watch::none()).map_err(|e| e.to_string())
    }

    /// [`Mesh::new`], watched: it stops when `watch` says to, and `watch` is told a note where facets were left out.
    ///
    /// # Errors
    /// [`Error::Cancelled`] when the watch said to stop; [`Error::Refused`] for coordinates that are not whole facets.
    pub fn new_watched(positions: Vec<f64>, watch: &Watch) -> Result<Mesh, Error> {
        let all = positions.len() / 9;
        let once = once(positions, watch)?;
        if once.repeated > 0 {
            watch.note(|| {
                format!("warning: {} of the {all} facets repeat another (the same three corners, the same way round): left out", once.repeated)
            });
        }
        Mesh::of(once, watch)
    }

    /// The mesh of some facets of another, `positions` their corners: that one has each facet once, and so has this.
    pub(super) fn part(positions: Vec<f64>, watch: &Watch) -> Result<Mesh, Error> {
        Mesh::of(Once { positions, given: Vec::new(), twice: Vec::new(), repeated: 0 }, watch)
    }

    /// The mesh of facets that are each there once.
    fn of(once: Once, watch: &Watch) -> Result<Mesh, Error> {
        let Once { positions, given, twice, repeated } = once;
        let count = positions.len() / 9;
        let per_facet = 9 * size_of::<f64>() + 2 * size_of::<V3>() + 2 * size_of::<f64>() + 2 * size_of::<bool>() + size_of::<Vec<Edge>>();
        // its tables, in the ledger before they are made (the neighbours' lists are charged as they fill)
        let mut held = watch.charge("the mesh");
        if held.set(count.saturating_mul(per_facet) + vec_bytes(&given)) {
            watch.check()?;
        }
        let mut centroids = vec![[0.0; 3]; count];
        let mut normals = vec![[0.0; 3]; count];
        let mut areas = vec![0.0; count];
        let mut degenerate = vec![false; count];
        for t in watch.indices(count) {
            let p = &positions[t * 9..t * 9 + 9];
            let u = [p[3] - p[0], p[4] - p[1], p[5] - p[2]];
            let v = [p[6] - p[0], p[7] - p[1], p[8] - p[2]];
            let n = cross(u, v);
            let len = norm(n);
            areas[t] = 0.5 * len;
            if !(len > 1e-20) {
                degenerate[t] = true;
            } else {
                normals[t] = scale(n, 1.0 / len);
            }
            centroids[t] = [(p[0] + p[3] + p[6]) / 3.0, (p[1] + p[4] + p[7]) / 3.0, (p[2] + p[5] + p[8]) / 3.0];
        }
        let (lo, hi) = bounds(&positions, watch);
        let diagonal = hypot3(hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]);
        // no corner (no facet): its bounds infinite, nothing to round
        let largest = lo.iter().chain(&hi).fold(0.0, |m: f64, c| m.max(c.abs()));
        let rounding = if largest.is_finite() { f64::from(f32::EPSILON) * largest } else { 0.0 };
        let mut sizes: Vec<f64> = watch.watched(&areas).map(|a| a.max(0.0).sqrt()).collect();
        watch.check()?;
        // the median: the middle element as a sort would place it (a ±0 tie is rejected either way)
        let mid = count / 2;
        let median = if mid < sizes.len() { *sizes.select_nth_unstable_by(mid, |a, b| cmp_f64(*a, *b)).1 } else { 0.0 };
        let median_size = if median > 0.0 { median } else { 1.0 };
        let mut mesh = Mesh {
            count,
            positions,
            centroids,
            normals,
            areas,
            degenerate,
            adjacency: Vec::new(),
            curvature: Curvature { k1: vec![], valid: vec![] },
            diagonal,
            rounding,
            median_size,
            step_angle: 0.0,
            fits: Default::default(),
            on_rel: super::measurements::PREFLIGHT_DEV,
            crowded: false,
            repeated,
            twice,
            given,
            tables: 0,
        };
        (mesh.adjacency, mesh.crowded) = build_adjacency(&mesh, watch);
        watch.check()?;
        mesh.step_angle = step_angle(&mesh.adjacency, watch);
        mesh.curvature = facet_curvature(&mesh, watch);
        watch.check()?;
        let edges: usize = watch.watched(&mesh.adjacency).map(|a| a.capacity() * size_of::<Edge>()).sum();
        mesh.tables = count * per_facet + edges + vec_bytes(&mesh.given) + vec_bytes(&mesh.twice);
        // held from here as the mesh, which painting holds again with its fits
        drop(held);
        watch.hold(Holder::Mesh, mesh.bytes())?;
        watch.check()?;
        Ok(mesh)
    }

    /// Facet `t`'s number among the facets the mesh was made of, those left out counted ([`once`]).
    #[inline]
    pub fn given(&self, t: usize) -> usize {
        self.given.get(t).copied().unwrap_or(t)
    }

    /// The tolerance in model units: on_rel x the diagonal.
    pub fn exact(&self) -> f64 {
        self.on_rel * self.diagonal
    }

    /// Sets the tolerance to `mm` (model units), before painting: at least the default, PREFLIGHT_DEV x the
    /// diagonal, and at most MAX_TOL (1e-2) x the diagonal (a scanned or coarse mesh may need more than DOUBT_DEV).
    pub fn set_tolerance(&mut self, mm: f64) -> Result<(), String> {
        // past DOUBT_DEV the likely-wrong bar rises with it (measurements::doubt_rel)
        use super::measurements::{MAX_TOL, PREFLIGHT_DEV};
        let rel = mm / self.diagonal;
        if !(rel.is_finite() && rel > 0.0) {
            return Err(format!("tolerance {mm} is not a positive length"));
        }
        if rel > MAX_TOL {
            return Err(format!(
                "tolerance {mm} is past {:.3e} ({MAX_TOL:.0e} x the diagonal), where a surface holds what it should not",
                MAX_TOL * self.diagonal
            ));
        }
        // below the default the fitters' own precision decides; the default stays the floor
        self.on_rel = rel.max(PREFLIGHT_DEV);
        Ok(())
    }

    /// The connected parts of a set of facets, each sorted (its loops counted to `watch`: stopped, those found so far).
    pub fn parts(&self, tris: &[usize], watch: &Watch) -> Vec<Vec<usize>> {
        let set: super::hashing::HashSet<usize> = watch.watched(tris).copied().collect();
        let mut seen = super::hashing::HashSet::default();
        let mut parts = Vec::new();
        for &s in watch.watched(tris) {
            if !seen.insert(s) {
                continue;
            }
            let mut part = vec![s];
            let mut i = 0;
            while i < part.len() && !watch.ticks(1) {
                for e in self.edges(part[i]) {
                    if set.contains(&e.neighbor) && seen.insert(e.neighbor) {
                        part.push(e.neighbor);
                    }
                }
                i += 1;
            }
            part.sort_unstable();
            parts.push(part);
        }
        parts
    }

    /// Whether at least `need` vertices of `tris` are each a corner of 3 or more of them (a vertex inside the patch, the
    /// facets round it), counted until `need` are found (its loop counted to `watch`).
    pub fn shared_corners(&self, tris: &[usize], need: usize, watch: &Watch) -> bool {
        if need == 0 {
            return true;
        }
        let mut seen: HashMap<[u64; 3], u8> = HashMap::default();
        let mut found = 0;
        for &t in watch.watched(tris) {
            // a facet the mesh has none of has no corner to share
            if t >= self.count {
                continue;
            }
            for k in 0..3 {
                let n = seen.entry(exact_key(self.corner(t, k))).or_insert(0);
                *n = n.saturating_add(1);
                if *n == 3 {
                    found += 1;
                    if found >= need {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Corner `k` (0 to 2) of facet `t`. A facet or a corner the mesh has none of: no point (NaN), which lies at no
    /// distance from anything and equals no other.
    #[inline]
    pub fn corner(&self, t: usize, k: usize) -> V3 {
        match (self.positions.as_chunks::<9>().0.get(t), k) {
            (Some(f), 0) => [f[0], f[1], f[2]],
            (Some(f), 1) => [f[3], f[4], f[5]],
            (Some(f), 2) => [f[6], f[7], f[8]],
            _ => [f64::NAN; 3],
        }
    }

    /// Facet `t`'s neighbours across its sides; none for a facet the mesh has none of.
    #[inline]
    pub fn edges(&self, t: usize) -> &[Edge] {
        self.adjacency.get(t).map_or(&[], Vec::as_slice)
    }
}

/// Facets each there once ([`once`]).
pub struct Once {
    /// Nine coordinates a facet, in the order given.
    pub positions: Vec<f64>,
    /// Each facet's number among those given, ascending; empty where none was left out (the numbers are the same).
    pub given: Vec<usize>,
    /// Those of `positions` that one left out repeats, ascending, each as often as it was left out.
    pub twice: Vec<usize>,
    /// How many were left out.
    pub repeated: usize,
}

/// The facets of `positions` (nine coordinates each) without those that repeat an earlier one: the same three corners in
/// the same turn, whichever they start at. A facet twice on one place bounds nothing the first does not, but every side
/// of it then has three facets or more, of which no two are told to lie next to each other for certain. The same corners
/// the other way round are another facet, the back of a sheet with no thickness: it stays.
///
/// # Errors
/// [`Error::Cancelled`] when the watch said to stop; [`Error::Refused`] for coordinates that are not whole facets.
pub fn once(positions: Vec<f64>, watch: &Watch) -> Result<Once, Error> {
    let (facets, rest) = positions.as_chunks::<9>();
    if !rest.is_empty() {
        return Err(format!("{} coordinates are not whole facets (nine each)", positions.len()).into());
    }
    let mut held = watch.charge("the facets told apart");
    // the first facet of each turn of corners, by its hash (the next free number where another's is the same)
    let mut first: HashMap<u64, usize> = HashMap::with_capacity_and_hasher(facets.len(), Fixed::default());
    if held.set(map_bytes(&first)) {
        watch.check()?;
    }
    let (mut again, mut twice): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
    for (t, f) in watch.watched(facets.iter().enumerate()) {
        let corners = turn(f);
        let mut at = Fixed::default().hash_one(corners);
        loop {
            match first.entry(at) {
                Entry::Vacant(free) => {
                    free.insert(t);
                    break;
                }
                Entry::Occupied(there) if facets.get(*there.get()).is_some_and(|o| turn(o) == corners) => {
                    again.push(t);
                    twice.push(*there.get());
                    held.at(again.len(), || map_bytes(&first) + vec_bytes(&again) + vec_bytes(&twice));
                    break;
                }
                Entry::Occupied(_) => at = at.wrapping_add(1),
            }
            if watch.ticks(1) {
                break;
            }
        }
    }
    watch.check()?;
    let repeated = again.len();
    if repeated == 0 {
        return Ok(Once { positions, given: Vec::new(), twice, repeated });
    }
    drop(first);
    let left = facets.len() - repeated;
    if held.set(vec_bytes(&again) + vec_bytes(&twice) + left.saturating_mul(size_of::<[f64; 9]>() + size_of::<usize>())) {
        watch.check()?;
    }
    let mut kept = Vec::with_capacity(9 * left);
    let mut given = Vec::with_capacity(left);
    let mut next = again.iter().copied().peekable();
    for (t, f) in watch.watched(facets.iter().enumerate()) {
        if next.next_if_eq(&t).is_none() {
            kept.extend_from_slice(f);
            given.push(t);
        }
    }
    twice.sort_unstable();
    // by their numbers among those kept: each was the first of its like, so it is there
    let twice = watch.watched(&twice).filter_map(|t| given.binary_search(t).ok()).collect();
    watch.check()?;
    Ok(Once { positions: kept, given, twice, repeated })
}

/// Facet `f`'s three corners by their bits (-0 as 0), from the least on in its own turn: the same for two facets of the
/// same corners in the same turn, and for no others.
fn turn(f: &[f64; 9]) -> [[u64; 3]; 3] {
    let at = |k: usize| [f[k], f[k + 1], f[k + 2]].map(|x| (x + 0.0).to_bits());
    let (a, b, c) = (at(0), at(3), at(6));
    [a, b, c].min([b, c, a]).min([c, a, b])
}

fn bounds(p: &[f64], watch: &Watch) -> (V3, V3) {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for i in watch.watched((0..p.len()).step_by(3)) {
        for a in 0..3 {
            lo[a] = lo[a].min(p[i + a]);
            hi[a] = hi[a].max(p[i + a]);
        }
    }
    (lo, hi)
}

/// Exact key of a corner (its bits), for welding identical positions.
pub fn exact_key(p: V3) -> [u64; 3] {
    [p[0].to_bits(), p[1].to_bits(), p[2].to_bits()]
}

/// The corners welded (to 1e-6 of the diagonal; a degenerate facet's three to one), each facet's three vertex numbers and the
/// vertices, with the ledger's charge for them, held while the caller keeps it.
pub(super) fn welded_held<'w, 'a>(mesh: &Mesh, watch: &'w Watch<'a>) -> (Vec<u32>, Vec<V3>, super::watch::Charge<'w, 'a>) {
    let n = mesh.count;
    let quant = if mesh.diagonal > 0.0 && mesh.diagonal.is_finite() { 1e6 / mesh.diagonal } else { 1e4 };
    let mut ids: HashMap<[i64; 3], u32> = HashMap::default();
    let mut verts: Vec<V3> = Vec::new();
    let mut idx = vec![0u32; n * 3];
    let mut held = watch.charge("the mesh's vertices");
    for t in watch.indices(n) {
        held.at(t, || vec_bytes(&idx) + map_bytes(&ids) + vec_bytes(&verts));
        for k in 0..3 {
            let p = mesh.corner(t, k);
            // Math.round: halves round up
            let key = [(p[0] * quant + 0.5).floor() as i64, (p[1] * quant + 0.5).floor() as i64, (p[2] * quant + 0.5).floor() as i64];
            let id = *ids.entry(key).or_insert_with(|| {
                verts.push(p);
                (verts.len() - 1) as u32
            });
            idx[t * 3 + k] = id;
        }
        if mesh.degenerate[t] {
            idx[t * 3 + 1] = idx[t * 3];
            idx[t * 3 + 2] = idx[t * 3];
        }
    }
    (idx, verts, held)
}

/// Facets across each edge, with the dihedral angle: corners welded to 1e-6 of the diagonal, and edges with more than
/// two facets paired by their angular order round the edge (each facet to its neighbour in the same solid); and whether
/// there are any such ([`Mesh::crowded`]).
/// Stopped by `watch`, its lists may be short: the caller checks the watch.
fn build_adjacency(mesh: &Mesh, watch: &Watch) -> (Vec<Vec<Edge>>, bool) {
    let n = mesh.count;
    // the vertices' charge held while their edges are paired
    let (idx, verts, _held) = welded_held(mesh, watch);
    let (across, crowded) = paired(&idx, &verts, watch);
    let mut adjacency = vec![Vec::new(); n];
    // stopped: across may be short
    if watch.stopped() {
        return (adjacency, crowded);
    }
    let mut lists = watch.charge("the mesh's neighbours");
    for a in watch.indices(n) {
        // each facet's list two edges at most, as a rule: charged as made
        lists.at(a, || a.saturating_mul(2 * size_of::<Edge>() + size_of::<Vec<Edge>>()));
        for k in 0..3 {
            let b = across[a * 3 + k];
            if b < 0 || (b as usize) <= a {
                continue;
            }
            let b = b as usize;
            let d = dot(mesh.normals[a], mesh.normals[b]).clamp(-1.0, 1.0);
            let angle = d.acos().to_degrees();
            adjacency[a].push(Edge { neighbor: b, angle });
            adjacency[b].push(Edge { neighbor: a, angle });
        }
    }
    (adjacency, crowded)
}

/// The triangle across edge k (corner k to k + 1) of each triangle; -1 if none (bodies.pairEdges).
/// Stopped by `watch`, it pairs what it reached.
pub fn pair_edges(idx: &[u32], v: &[V3], watch: &Watch) -> Vec<i64> {
    paired(idx, v, watch).0
}

/// [`pair_edges`], and whether an edge has more than two triangles.
fn paired(idx: &[u32], v: &[V3], watch: &Watch) -> (Vec<i64>, bool) {
    let mut crowded = false;
    let nt = idx.len() / 3;
    let mut across = vec![-1i64; nt * 3];
    let mut edges: HashMap<(u32, u32), Vec<usize>> = HashMap::default();
    let mut order: Vec<(u32, u32)> = Vec::new();
    let mut held = watch.charge("the mesh's edges");
    for t in watch.indices(nt) {
        // each edge's list of one or two corners as well
        held.at(t, || vec_bytes(&across) + map_bytes(&edges) + vec_bytes(&order) + edges.len() * 2 * size_of::<usize>());
        let (a, b, c) = (idx[t * 3], idx[t * 3 + 1], idx[t * 3 + 2]);
        if a == b || b == c || a == c {
            continue;
        }
        for k in 0..3 {
            let (u, w) = (idx[t * 3 + k], idx[t * 3 + (k + 1) % 3]);
            let key = if u < w { (u, w) } else { (w, u) };
            edges
                .entry(key)
                .or_insert_with(|| {
                    order.push(key);
                    Vec::new()
                })
                .push(t * 3 + k);
        }
    }
    for key in watch.watched(order) {
        let Some(list) = edges.get(&key) else { continue };
        if list.len() < 2 {
            continue;
        }
        if list.len() == 2 {
            across[list[0]] = (list[1] / 3) as i64;
            across[list[1]] = (list[0] / 3) as i64;
            continue;
        }
        crowded = true;
        // more than two facets on the edge: sort them by angle round it, and pair each facet running the edge
        // backwards with the next one running it forwards
        let (ea, eb) = (key.0 as usize, key.1 as usize);
        let e = normalize(sub(v[eb], v[ea]));
        let reference = if e[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        let b1 = normalize(cross(e, reference));
        let b2 = cross(e, b1);
        let mut items: Vec<(f64, i32, usize, usize)> = watch
            .watched(list)
            .map(|&corner| {
                let (t, k) = (corner / 3, corner % 3);
                let u = idx[t * 3 + k] as usize;
                let w = idx[t * 3 + (k + 2) % 3] as usize;
                let r = sub(v[w], v[ea]);
                let angle = dot(r, b2).atan2(dot(r, b1));
                let forward = if u == ea { 1 } else { -1 };
                (angle, forward, t, corner)
            })
            .collect();
        items.sort_by(|x, y| cmp_f64(x.0, y.0).then(((x.1 != 1) as i32).cmp(&((y.1 != 1) as i32))).then(x.2.cmp(&y.2)));
        let n = items.len();
        for i in watch.indices(n) {
            if items[i].1 != -1 {
                continue;
            }
            let next = items[(i + 1) % n];
            if next.1 == 1 {
                across[items[i].3] = next.2 as i64;
                across[next.3] = items[i].2 as i64;
            }
        }
    }
    (across, crowded)
}

/// Median dihedral of the edges bending 1-60 degrees (regionGrow.meshStepAngle).
fn step_angle(adjacency: &[Vec<Edge>], watch: &Watch) -> f64 {
    let mut angles: Vec<f64> = Vec::new();
    for (a, edges) in watch.watched(adjacency.iter().enumerate()) {
        for e in edges {
            if e.neighbor > a && e.angle >= 1.0 && e.angle < 60.0 {
                angles.push(e.angle);
            }
        }
    }
    let mid = angles.len() / 2;
    if angles.is_empty() { 0.0 } else { *angles.select_nth_unstable_by(mid, |p, q| cmp_f64(*p, *q)).1 }
}

/// Principal curvatures per facet from the change of area-weighted vertex normals across it (curvature.js).
/// Stopped by `watch`, its tables may be incomplete: the caller checks the watch.
fn facet_curvature(mesh: &Mesh, watch: &Watch) -> Curvature {
    let n = mesh.count;
    // vertex normals keyed by exact position
    let mut acc: HashMap<[u64; 3], usize> = HashMap::default();
    let mut list: Vec<V3> = Vec::new();
    let mut ids = vec![usize::MAX; n * 3];
    let mut held = watch.charge("the mesh's curvature");
    for t in watch.indices(n) {
        held.at(t, || vec_bytes(&ids) + map_bytes(&acc) + vec_bytes(&list));
        if mesh.degenerate[t] {
            continue;
        }
        let w = mesh.areas[t];
        for k in 0..3 {
            let key = exact_key(mesh.corner(t, k));
            let e = *acc.entry(key).or_insert_with(|| {
                list.push([0.0; 3]);
                list.len() - 1
            });
            list[e] = add(list[e], scale(mesh.normals[t], w));
            ids[t * 3 + k] = e;
        }
    }
    let vn: Vec<V3> = watch
        .watched(&list)
        .map(|v| {
            let l = norm(*v);
            if l > 1e-20 { scale(*v, 1.0 / l) } else { [0.0; 3] }
        })
        .collect();

    let mut k1 = vec![0.0; n];
    let mut valid = vec![false; n];
    // stopped: vn may be short
    if watch.stopped() {
        return Curvature { k1, valid };
    }
    for t in watch.indices(n) {
        if mesh.degenerate[t] {
            continue;
        }
        let p = [mesh.corner(t, 0), mesh.corner(t, 1), mesh.corner(t, 2)];
        let nrm = mesh.normals[t];
        let u0 = sub(p[1], p[0]);
        let ul = norm(u0);
        if !(ul > 1e-20) {
            continue;
        }
        let u = scale(u0, 1.0 / ul);
        let v = cross(nrm, u);
        let vn_of = |i: usize| {
            let id = ids[t * 3 + i];
            if id == usize::MAX { nrm } else { vn[id] }
        };
        let (n0, n1, n2) = (vn_of(0), vn_of(1), vn_of(2));
        let edges = [(sub(p[2], p[1]), sub(n2, n1)), (sub(p[0], p[2]), sub(n0, n2)), (sub(p[1], p[0]), sub(n1, n0))];
        let mut a = [[0.0; 3]; 3];
        let mut rhs = [0.0; 3];
        let mut addrow = |row: V3, r: f64| {
            for i in 0..3 {
                rhs[i] += row[i] * r;
                for j in 0..3 {
                    a[i][j] += row[i] * row[j];
                }
            }
        };
        for (e, dn) in edges {
            let (eu, ev) = (dot(e, u), dot(e, v));
            let (du, dv) = (dot(dn, u), dot(dn, v));
            addrow([eu, ev, 0.0], du);
            addrow([0.0, eu, ev], dv);
        }
        let Some([sa, sb, sc]) = solve_scaled::<3>(a, rhs) else {
            continue;
        };
        let tr = sa + sc;
        let det = sa * sc - sb * sb;
        let rt = (tr * tr / 4.0 - det).max(0.0).sqrt();
        let (e1, e2) = (tr / 2.0 + rt, tr / 2.0 - rt);
        if !e1.is_finite() || !e2.is_finite() {
            continue;
        }
        // the principal curvature of the larger magnitude
        k1[t] = if e1.abs() >= e2.abs() { e1 } else { e2 };
        valid[t] = true;
    }
    Curvature { k1, valid }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    const A: V3 = [0.0, 0.0, 0.0];
    const B: V3 = [1.0, 0.0, 0.0];
    const C: V3 = [0.0, 1.0, 0.0];
    const D: V3 = [1.0, 1.0, 0.5];

    /// A facet given again is left out, whichever corner it starts at and with -0 for 0; the same corners the other way
    /// round are another facet. Those left keep their order, and their numbers among all.
    #[test]
    fn a_facet_given_again_is_left_out_and_its_back_stays() {
        let minus = [-0.0, 0.0, -0.0];
        let given = [[A, B, C], [B, C, A], [B, D, C], [C, minus, B], [A, C, B], [C, B, D], [B, A, C]];
        let once = once(given.concat().concat(), &Watch::none()).unwrap();
        assert_eq!((once.given, once.repeated), (vec![0, 2, 4], 4));
        assert_eq!(once.positions, [[A, B, C], [B, D, C], [A, C, B]].concat().concat());
        // the mesh is of those, says what it left out and tells its caller
        let notes = Mutex::new(Vec::new());
        let tell = |p: super::super::watch::Progress| {
            if let super::super::watch::Progress::Note(n) = p {
                notes.lock().unwrap().push(n.to_string());
            }
        };
        let mesh = Mesh::new_watched(given.concat().concat(), &Watch::new(&|| false, &tell)).unwrap();
        assert_eq!((mesh.count, mesh.repeated, [0, 1, 2, 3].map(|t| mesh.given(t))), (3, 4, [0, 2, 4, 3]));
        let notes = notes.into_inner().unwrap();
        assert!(matches!(&notes[..], [n] if n.starts_with("warning: 4 of the 7 facets repeat another")), "{notes:?}");
    }

    /// Facets none of which repeats another are the very ones given: no copy made, no number changed, nothing told.
    #[test]
    fn facets_given_once_are_as_given() {
        let given = [[A, B, C], [B, D, C], [A, C, B], [A, A, B], [A, B, B]].concat().concat();
        let at = given.as_ptr();
        let once = once(given.clone(), &Watch::none()).unwrap();
        assert_eq!((&once.positions, once.given.len(), once.repeated), (&given, 0, 0));
        let told = |p: super::super::watch::Progress| assert!(!matches!(p, super::super::watch::Progress::Note(_)), "{p:?}");
        let mesh = Mesh::new_watched(given, &Watch::new(&|| false, &told)).unwrap();
        assert_eq!((mesh.positions.as_ptr(), mesh.repeated, mesh.given(4)), (at, 0, 4));
        assert!(super::once(vec![0.0; 10], &Watch::none()).is_err() && Mesh::new(vec![0.0; 8]).is_err());
    }
}
