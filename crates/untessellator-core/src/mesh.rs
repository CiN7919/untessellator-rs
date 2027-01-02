//! Facets, adjacency and curvature of a triangle soup (js/meshCore.js, js/bodies.js pairEdges, js/curvature.js).

use super::brep::NONE;
use super::brep::twins::{Left, Side, pair_left, wedges};
use super::geom::*;
use super::hashing::{Fixed, HashMap};
use super::watch::{Error, Holder, Watch, map_bytes, vec_bytes};
use std::cmp::Reverse;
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
    /// How many of the facets given repeated another and were left out ([`once`]).
    pub repeated: usize,
    /// The facets that repeat one before them and stayed, as another body owns each (see [`Once::copies`]); of a part of
    /// another mesh, none.
    pub copies: Vec<usize>,
    /// Each facet's number among those given, ascending; empty where none was left out ([`Mesh::given`]).
    given: Vec<usize>,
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

    /// The mesh of some facets of another, `positions` their corners: none is left out, as that one has none to leave out.
    pub(super) fn part(positions: Vec<f64>, watch: &Watch) -> Result<Mesh, Error> {
        Mesh::of(Once { positions, given: Vec::new(), repeated: 0, copies: Vec::new() }, watch)
    }

    /// The mesh of facets none of which is to be left out.
    fn of(once: Once, watch: &Watch) -> Result<Mesh, Error> {
        let Once { positions, given, repeated, copies } = once;
        let count = positions.len() / 9;
        let per_facet = 9 * size_of::<f64>() + 2 * size_of::<V3>() + 2 * size_of::<f64>() + 2 * size_of::<bool>() + size_of::<Vec<Edge>>();
        // its tables, in the ledger before they are made (the neighbours' lists are charged as they fill)
        let mut held = watch.charge("the mesh");
        if held.set(count.saturating_mul(per_facet) + vec_bytes(&given) + vec_bytes(&copies)) {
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
            repeated,
            copies,
            given,
            tables: 0,
        };
        mesh.adjacency = build_adjacency(&mesh, watch);
        watch.check()?;
        mesh.step_angle = step_angle(&mesh.adjacency, watch);
        mesh.curvature = facet_curvature(&mesh, watch);
        watch.check()?;
        let edges: usize = watch.watched(&mesh.adjacency).map(|a| a.capacity() * size_of::<Edge>()).sum();
        mesh.tables = count * per_facet + edges + vec_bytes(&mesh.given) + vec_bytes(&mesh.copies);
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

/// Facets each there once, or once for each body that owns it ([`once`]).
pub struct Once {
    /// Nine coordinates a facet, in the order given.
    pub positions: Vec<f64>,
    /// Each facet's number among those given, ascending; empty where none was left out (the numbers are the same).
    pub given: Vec<usize>,
    /// How many were left out.
    pub repeated: usize,
    /// The facets here that repeat one before them, each of them another body's ([`owned`]), ascending.
    pub copies: Vec<usize>,
}

/// The facets of `positions` (nine coordinates each) without those that repeat an earlier one: the same three corners in
/// the same turn, whichever they start at. A facet twice on one place bounds nothing the first does not, but every side
/// of it then has three facets or more, of which no two are told to lie next to each other for certain. The same corners
/// the other way round are another facet, the back of a sheet with no thickness: it stays. So does a repeat that two
/// bodies own, one each ([`owned`]): left out, it would leave a hole in one of them.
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
    // each repeat: the facet it repeats and its own number
    let mut again: Vec<[usize; 2]> = Vec::new();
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
                    again.push([*there.get(), t]);
                    held.at(again.len(), || map_bytes(&first) + vec_bytes(&again));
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
    drop(first);
    let stays = if again.is_empty() { Vec::new() } else { owned(facets, &again, watch)? };
    // those left out, and the numbers of those that stay among the facets then left
    let (mut out, mut copies): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
    for (&[_, t], stays) in watch.watched(again.iter().zip(stays)) {
        if stays { copies.push(t - out.len()) } else { out.push(t) }
    }
    drop(again);
    let repeated = out.len();
    if repeated == 0 {
        return Ok(Once { positions, given: Vec::new(), repeated, copies });
    }
    let left = facets.len() - repeated;
    if held.set(vec_bytes(&out) + vec_bytes(&copies) + left.saturating_mul(size_of::<[f64; 9]>() + size_of::<usize>())) {
        watch.check()?;
    }
    let mut kept = Vec::with_capacity(9 * left);
    let mut given = Vec::with_capacity(left);
    let mut next = out.iter().copied().peekable();
    for (t, f) in watch.watched(facets.iter().enumerate()) {
        if next.next_if_eq(&t).is_none() {
            kept.extend_from_slice(f);
            given.push(t);
        }
    }
    watch.check()?;
    Ok(Once { positions: kept, given, repeated, copies })
}

/// Of each repeat in `again` (the facet it repeats and its own number), whether it stays. Two bodies that overlap with a
/// wall in common, or stand in one another, may own the same facets, each the whole of its own skin: without a second
/// copy one of the two has a hole. So how often each facet stays is told by its sides: as many of those that stay run a
/// side ahead as run it back. Each facet stays once at least and as often as it is there at most, and where the others on
/// one of its sides leave it less room than that, it is held to what they leave; until no side tells more. What is still
/// open then stays as seldom as it may: nothing needs a body given twice, also where it touches such a wall.
///
/// What goes is told before what stays, so that a wall whose rim is not closed by it goes whole.
fn owned(facets: &[[f64; 9]], again: &[[usize; 2]], watch: &Watch) -> Result<Vec<bool>, Error> {
    let mut held = watch.charge("the facets two bodies own");
    // a facet's sides, each from its lower end, and which way the facet runs it (0: from there)
    let sides = |t: usize| {
        let c = facets.get(t).map_or([[0; 3]; 3], turn);
        [(c[0], c[1]), (c[1], c[2]), (c[2], c[0])].map(|(a, b)| ([a.min(b), a.max(b)], usize::from(a >= b)))
    };
    // the facets there more than once, each told by its first: its sides by number, how often it stays at least and at
    // most; and which of them each repeat is of
    let (mut firsts, mut number): (HashMap<usize, usize>, HashMap<[[u64; 3]; 2], usize>) = (HashMap::default(), HashMap::default());
    let mut of: Vec<[(usize, usize); 3]> = Vec::new();
    let mut stays: Vec<[i64; 2]> = Vec::new();
    let mut repeats: Vec<usize> = Vec::with_capacity(again.len());
    for (i, &[first, _]) in watch.watched(again.iter().enumerate()) {
        let g = *firsts.entry(first).or_insert(of.len());
        if g == of.len() {
            of.push(sides(first).map(|(side, way)| {
                let next = number.len();
                (*number.entry(side).or_insert(next), way)
            }));
            stays.push([1, 1]);
        }
        stays[g][1] += 1;
        repeats.push(g);
        held.at(i, || map_bytes(&firsts) + map_bytes(&number) + vec_bytes(&of) + vec_bytes(&stays) + vec_bytes(&repeats));
    }
    drop(firsts);
    // how many facets run each of those sides either way, at least and at most
    let mut run = vec![[[0i64; 2]; 2]; number.len()];
    let mut next = again.iter().map(|r| r[1]).peekable();
    for t in watch.indices(facets.len()) {
        let least = i64::from(next.next_if_eq(&t).is_none());
        for (side, way) in sides(t) {
            if let Some(&s) = number.get(&side) {
                run[s][0][way] += least;
                run[s][1][way] += 1;
            }
        }
    }
    drop(number);
    // the facets on each side, those there most often first, and where a side's begin
    let mut on: Vec<(usize, Reverse<i64>, usize, usize)> = Vec::with_capacity(3 * of.len());
    for (g, sides) in watch.watched(of.iter().enumerate()) {
        on.extend(sides.map(|(s, way)| (s, Reverse(stays[g][1]), g, way)));
    }
    on.sort_unstable();
    let mut begin = vec![0; run.len()];
    for (i, o) in watch.watched(on.iter().enumerate().rev()) {
        begin[o.0] = i;
    }
    // the sides to ask, for what goes, and when nothing more does, for what stays; and the room each had when last asked.
    // A facet is looked at again on a side only where that has come below what it was there for, so once for each time
    // it is there at most
    let mut ask: Vec<usize> = (0..run.len()).rev().collect();
    let mut sure = ask.clone();
    let mut asked = vec![[[i64::MAX; 2]; 2]; run.len()];
    held.set(
        vec_bytes(&of)
            + vec_bytes(&stays)
            + vec_bytes(&repeats)
            + vec_bytes(&run)
            + vec_bytes(&on)
            + vec_bytes(&begin)
            + vec_bytes(&asked)
            + 2 * (ask.len() + 3 * again.len()) * size_of::<usize>(),
    );
    while let Some((s, stay)) = ask.pop().map(|s| (s, false)).or_else(|| sure.pop().map(|s| (s, true))) {
        if watch.ticks(1) {
            break;
        }
        for way in [0, 1] {
            // between the least that run it this way and the most that run it back: no facet of either may vary by more
            let room = (run[s][1][1 - way] - run[s][0][way]).max(0);
            if room >= asked[s][usize::from(stay)][way] {
                continue;
            }
            asked[s][usize::from(stay)][way] = room;
            for &(_, _, g, w) in watch.watched(on[begin[s]..].iter().take_while(|o| o.0 == s && o.1.0 - 1 > room)) {
                let past = stays[g][1] - stays[g][0] - room;
                if past <= 0 || (w == way) == stay {
                    continue;
                }
                // those that run it this way stay no oftener, those that run it back no seldomer
                let (bound, by) = if stay { (0, past) } else { (1, -past) };
                stays[g][bound] += by;
                for (q, v) in of[g] {
                    run[q][bound][v] += by;
                    ask.push(q);
                    sure.push(q);
                }
            }
        }
    }
    watch.check()?;
    // the first of a facet's copies stay
    let mut nth = vec![0; of.len()];
    Ok(repeats
        .into_iter()
        .map(|g| {
            nth[g] += 1;
            nth[g] < stays[g][0]
        })
        .collect())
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
/// two facets paired by their angular order round the edge (each facet to its neighbour in the same solid).
/// Stopped by `watch`, its lists may be short: the caller checks the watch.
fn build_adjacency(mesh: &Mesh, watch: &Watch) -> Vec<Vec<Edge>> {
    let n = mesh.count;
    // the vertices' charge held while their edges are paired
    let (idx, verts, _held) = welded_held(mesh, watch);
    let across = pair_edges(&idx, &verts, mesh.exact(), watch);
    let mut adjacency = vec![Vec::new(); n];
    // stopped: across may be short
    if watch.stopped() {
        return adjacency;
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
    adjacency
}

/// The triangle across edge k (corner k to k + 1) of each triangle; -1 if none (bodies.pairEdges). Of more than two
/// facets on an edge, those that bound one wedge of material pair ([`wedges`]). Where as many begin material as end it
/// and the wedges do not tell which belong together (two bodies own the facets on either side of it, say), the shells
/// do, as for the solid and by its tolerance ([`pair_left`]; `tol`: what a wedge is no thinner than), so that what is two
/// bodies there is not painted as one. Left unpaired, such a wall would be painted facet by facet.
pub fn pair_edges(idx: &[u32], v: &[V3], tol: f64, watch: &Watch) -> Vec<i64> {
    let tv = idx.as_chunks::<3>().0;
    let mut twin = vec![NONE; tv.len() * 3];
    let mut edges: HashMap<(u32, u32), Vec<usize>> = HashMap::default();
    let mut order: Vec<(u32, u32)> = Vec::new();
    let mut held = watch.charge("the mesh's edges");
    for (t, &[a, b, c]) in watch.watched(tv.iter().enumerate()) {
        // each edge's list of one or two corners as well
        held.at(t, || vec_bytes(&twin) + map_bytes(&edges) + vec_bytes(&order) + edges.len() * 2 * size_of::<usize>());
        if a == b || b == c || a == c {
            continue;
        }
        for (k, (u, w)) in [(a, b), (b, c), (c, a)].into_iter().enumerate() {
            let key = (u.min(w), u.max(w));
            edges
                .entry(key)
                .or_insert_with(|| {
                    order.push(key);
                    Vec::new()
                })
                .push(t * 3 + k);
        }
    }
    let round = |edge: [u32; 2], hs: &[usize]| wedges(v, tv, edge, hs, tol);
    let (mut left, mut sides): (Vec<Left>, usize) = (Vec::new(), 0);
    let paired = vec_bytes(&twin) + map_bytes(&edges) + edges.len() * 2 * size_of::<usize>();
    for key in watch.watched(order) {
        let Some(list) = edges.get(&key) else { continue };
        match list[..] {
            [] | [_] => {}
            [h, g] => (twin[h], twin[g]) = (g, h),
            _ => {
                if watch.ticks(list.len()) {
                    break;
                }
                let edge = [key.0, key.1];
                let (round, clear) = round(edge, list);
                if !clear && 2 * round.iter().filter(|s| s.begins).count() == round.len() {
                    sides += round.capacity();
                    left.push((edge, round));
                    held.at(left.len(), || paired + vec_bytes(&left) + sides * size_of::<Side>());
                    continue;
                }
                // each facet that begins material with the next round the edge, where that one ends it
                for (p, q) in round.iter().zip(round.iter().cycle().skip(1)) {
                    if p.begins && !q.begins {
                        (twin[p.half], twin[q.half]) = (q.half, p.half);
                    }
                }
            }
        }
    }
    drop((edges, held));
    pair_left(&mut twin, left, round, watch);
    watch.map(&twin, |&g| if g == NONE { -1 } else { (g / 3) as i64 })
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
    use super::super::union_find::{find, join};
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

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

    /// The facets of a tetrahedron, outward.
    fn tetrahedron([o, x, y, z]: [V3; 4]) -> [[V3; 3]; 4] {
        [[o, y, x], [o, x, z], [o, z, y], [x, y, z]]
    }

    /// A facet that is the skin of two bodies stays, one each, and so does one of three; a body given twice, or a
    /// patch of its skin laid on it, does not: a tetrahedron, and others on one of its facets that reach further.
    #[test]
    fn a_facet_two_bodies_own_stays() {
        let on = |h: f64| tetrahedron([A, B, C, [0.0, 0.0, h]]);
        let count = |bodies: &[&[[V3; 3]]]| {
            let once = once(bodies.concat().concat().concat(), &Watch::none()).unwrap();
            (once.positions.len() / 9, once.repeated)
        };
        // the facet on A, B, C the same in each
        assert_eq!(count(&[&on(1.0), &on(2.0)]), (8, 0));
        assert_eq!(count(&[&on(1.0), &on(2.0), &on(3.0)]), (12, 0));
        // one of the two given twice, whole, and a facet of it alone
        assert_eq!(count(&[&on(1.0), &on(2.0), &on(2.0)]), (8, 4));
        assert_eq!(count(&[&on(1.0), &on(1.0)]), (4, 4));
        assert_eq!(count(&[&on(1.0), &on(1.0)[..1]]), (4, 1));
        assert_eq!(count(&[&on(1.0), &on(1.0)[..3]]), (4, 3));
    }

    /// What touches a wall two bodies own is told by itself, not with the wall, though the repeats of both lie next to
    /// each other: a body given twice that touches the wall's rim along one side goes once, and so does a facet beside
    /// the wall given again; the wall stays with both.
    #[test]
    fn what_touches_a_wall_two_bodies_own_is_told_apart_from_it() {
        let on = |h: f64| tetrahedron([A, B, C, [0.0, 0.0, h]]);
        let count = |bodies: &[&[[V3; 3]]]| {
            let once = once(bodies.concat().concat().concat(), &Watch::none()).unwrap();
            (once.positions.len() / 9, once.repeated, once.copies)
        };
        let (short, tall) = (on(1.0), on(2.0));
        assert_eq!(count(&[&short, &tall]), (8, 0, vec![4]));
        // beside the wall A, B, C, along its side A-B
        let beside = tetrahedron([B, A, [0.5, -1.0, 0.0], [0.5, -0.5, 1.0]]);
        assert_eq!(count(&[&short, &tall, &beside, &beside]), (12, 4, vec![4]));
        assert_eq!(count(&[&beside, &short, &beside, &tall]), (12, 4, vec![8]));
        for t in 1..4 {
            assert_eq!(count(&[&short, &short[t..=t], &tall]), (8, 1, vec![4]), "side {t} again");
        }
        // both bodies given twice
        assert_eq!(count(&[&short, &tall, &short, &tall]), (8, 8, vec![4]));
    }

    /// Two layers of a wall, each facet given as often as there are bodies on it, take work in the facets there are: with
    /// 20,000 on one side the watch is asked no more a facet than with 2,000.
    #[test]
    fn facets_given_again_cost_what_they_are() {
        let asked = |n: usize| {
            let bodies: Vec<[V3; 3]> = (0..n).flat_map(|k| tetrahedron([A, B, C, [0.0, 0.0, 1.0 + k as f64]])).collect();
            let asks = AtomicUsize::new(0);
            let count = || {
                asks.fetch_add(1, Ordering::Relaxed);
                false
            };
            let all = once(bodies.concat().concat(), &Watch::new(&count, &|_| {})).unwrap();
            assert_eq!((all.repeated, all.copies.len()), (0, n - 1));
            asks.into_inner()
        };
        let (few, many) = (asked(2_000), asked(20_000));
        assert!(many <= 12 * few + 100, "{few} asks with 2,000, {many} with 20,000");
    }

    /// Two bodies on one wall of several facets, a pyramid in a taller one: round each side inside the wall lie two
    /// facets of either, the same two. Each body keeps its own copy of the wall in one piece: every facet has its three
    /// neighbours, and those reached from one are one body, closed. (Paired by their angles alone, a facet of each copy
    /// is left without a neighbour at every such side, and the wall is painted in as many pieces as it has facets.)
    #[test]
    fn a_wall_two_bodies_own_is_one_piece_in_each() {
        let mid = |p: V3, q: V3| scale(add(p, q), 0.5);
        let (ab, bc, ca) = (mid(A, B), mid(B, C), mid(C, A));
        let wall = [[A, ca, ab], [B, ab, bc], [C, bc, ca], [ab, ca, bc]];
        let on = |h: f64| {
            let top = [0.0, 0.0, h];
            let sides = [[A, ab], [ab, B], [B, bc], [bc, C], [C, ca], [ca, A]].map(|[p, q]| [p, q, top]);
            [&wall[..], &sides].concat()
        };
        // the facets of the two bodies in turn, so that no order tells them apart
        let both: Vec<[V3; 3]> = on(1.0).into_iter().zip(on(2.0)).flat_map(|(a, b)| [a, b]).collect();
        let mesh = Mesh::new(both.concat().concat()).unwrap();
        assert_eq!((mesh.count, mesh.repeated), (20, 0));
        assert!(mesh.adjacency.iter().all(|e| e.len() == 3), "{:?}", mesh.adjacency);
        let mut up: Vec<u32> = (0..20).collect();
        for (t, edges) in mesh.adjacency.iter().enumerate() {
            edges.iter().for_each(|e| join(&mut up, t as u32, e.neighbor as u32));
        }
        let body: Vec<u32> = (0..20).map(|t| find(&mut up, t)).collect();
        // the sides of the two bodies follow their walls, each body's in every second place
        assert_ne!(body[8], body[9]);
        for (t, of) in body.iter().enumerate().skip(8) {
            assert_eq!(*of, body[8 + t % 2], "side {t}");
        }
        assert_eq!(body.iter().filter(|b| **b == body[8]).count(), 10);
    }

    /// A wall with a sheet of no thickness standing on a side of it, the sheet's back split along its other diagonal:
    /// round that side a facet of the front and one of the back lie at one angle but for rounding. The wall goes on in
    /// the same of the two however they are turned, and the other is nobody's neighbour there.
    #[test]
    fn a_wall_goes_on_in_one_side_of_a_sheet() {
        for k in 0..60 {
            let (u, w) = (f64::from(k) * 0.37, f64::from(k) * 0.53);
            let x = [u.cos() * w.cos(), u.sin() * w.cos(), w.sin()];
            let y = [-u.sin(), u.cos(), 0.0];
            let z = cross(x, y);
            let at = |i: f64, j: f64, h: f64| add(add(scale(x, i), scale(y, j)), scale(z, h));
            let (p, q) = (at(0.0, 0.0, 0.0), at(0.0, 3.1, 0.0));
            let (r, s) = (at(7.3, 3.1, 0.0), at(7.3, 0.0, 0.0));
            let facets = [[p, r, q], [p, s, r], [p, q, s], [q, r, s], [p, q, at(0.0, 1.0, 5.7)]];
            let mesh = Mesh::new(facets.concat().concat()).unwrap();
            let beside: Vec<usize> = mesh.adjacency[4].iter().map(|e| e.neighbor).collect();
            assert_eq!(beside, [0], "turned {k}");
        }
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
