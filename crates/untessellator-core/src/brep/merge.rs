//! Facet vertices closer than the solid's tolerance merged ([`merge_close`]). Where facets stay facet faces (no
//! trusted surface, or a face given up), each of their mesh vertices is a vertex of the solid; a fine mesh has edges
//! shorter than the solid's tolerance, and two vertices that close are one vertex to any reader of the solid. Each
//! such pair is merged where it can be without changing the shape beyond the tolerance or its topology. The vertices
//! that stay are chosen first (the centres: no two that may go within the tolerance of each other, every other
//! within the tolerance of one), and each other vertex goes into its own centre, the two facets between them going
//! with it, the rest of its facets turned to the centre. A vertex on the border of a face on a surface goes along
//! that border, the face keeping its surface and its place. Asked to, two corners of faces on surfaces that an edge
//! shorter than the tolerance joins become one as well ([`join_corners`]), on all their surfaces. Only the builder's
//! welded copy of the facets changes.

use super::super::geom::{V3, add, cross, dot, norm, scale, sub};
use super::super::hashing::HashMap;
use super::super::watch::{Error, Watch, map_bytes, vec_bytes};
use super::{Around, Candidate, Layout, NONE, On, Shell, snap};

/// The welded facets the solid is built from, as the builder reshapes them: each facet's vertices, its mesh facet,
/// its body and shell, and each half-edge's twin (half-edge t * 3 + k runs from corner k to k + 1).
#[derive(Clone)]
pub(super) struct Facets {
    pub(super) tv: Vec<[u32; 3]>,
    pub(super) src: Vec<usize>,
    pub(super) body: Vec<usize>,
    pub(super) shell: Vec<usize>,
    pub(super) twin: Vec<usize>,
}

impl Facets {
    /// The bytes its arrays take.
    pub(super) fn bytes(&self) -> usize {
        vec_bytes(&self.tv) + vec_bytes(&self.src) + vec_bytes(&self.body) + vec_bytes(&self.shell) + vec_bytes(&self.twin)
    }
}

/// What merging keeps from round to round: each vertex's part in the merges so far ([`STAYS`], [`GONE`], or 0),
/// and each mesh facet all of whose facets went, the mesh facet beside it whose face it takes (NONE: none went).
/// Empty until a round finds a pair to merge.
#[derive(Clone, Default)]
pub(super) struct Merges {
    state: Vec<u8>,
    pub(super) heir: Vec<usize>,
}

impl Merges {
    pub(super) fn bytes(&self) -> usize {
        self.state.capacity() + self.heir.capacity() * size_of::<usize>()
    }
}

/// A vertex another went into (a centre): it never goes itself, so no corner ends farther than the tolerance from
/// where the layout put it.
const STAYS: u8 = 1;
/// A vertex that went into another: it has no facets left.
const GONE: u8 = 2;

/// Whether two corners as laid out lie within the solid's tolerance `tol` as a reader of its STEP file judges them,
/// from the numbers written: each coordinate is written to 16 significant digits (half a unit of the 16th, 5e-16 of
/// it) and read back to the nearest double (1.1e-16 of it), so it lands within 1e-15 of its magnitude of where it
/// was, and the distance read back within sqrt(3) times that for each of the two points; the tolerance itself is
/// written the same way, within 1e-15 of it. A pair the file's check would find within its tolerance is never
/// missed by more than its numbers' last digits allow.
pub(super) fn within(p: V3, q: V3, tol: f64) -> bool {
    let digits = |x: V3| 1e-15 * x.iter().fold(0.0f64, |m, c| m.max(c.abs()));
    norm(sub(p, q)) <= tol * (1.0 + 1e-15) + 3f64.sqrt() * (digits(p) + digits(q))
}

/// A vertex to go (`b`) and the one it goes into (`a`), `far` from each other where the layout put them. `corners`: both
/// corners of faces on surfaces, which become one where all those faces meet ([`join_corners`]).
#[derive(Clone, Copy)]
struct Pair {
    far: f64,
    a: u32,
    b: u32,
    corners: bool,
}

/// The vertices whose facets a merge changed, each to be moved by the next layout (None), or where it is now: a corner
/// two became, on all its faces' surfaces already.
pub(super) type Moved = Vec<(usize, Option<V3>)>;

/// Called before each merge with the facets, the candidates and what merging keeps, as they are: keeps what it wants of
/// them, and says how many bytes more that takes.
pub(super) type Keep<'k> = &'k mut dyn FnMut(&Facets, &[Candidate], &Merges) -> usize;

/// One merge as planned: the two facets between the vertices that go, the vertex's other facets (turned to the one
/// that stays), the twins glued across the two that go, and where the one that stays is then, if it moves.
struct Plan {
    removed: [usize; 2],
    changed: Vec<usize>,
    glue: [(usize, usize); 2],
    /// Each removed facet's facets beside it across its other two sides (their twins before the merge).
    beside: [[usize; 2]; 2],
    at: Option<V3>,
}

/// Vertices of facet faces within the tolerance of each other, where the layout `l` put them, merged, each into the
/// vertex chosen to stay for it (its centre). The centres come first: every vertex that may not go (faces on more
/// than one surface round it, or another went into it in a round before), then the vertices on the border of one
/// face on a surface, then the free ones, each by number, each a centre unless a centre lies within the tolerance of
/// it among the vertices it reaches through vertices within the tolerance of it: along its border for a border's
/// vertex (it may go only there), else through the pairs a merge joins (an edge's ends, the apexes either side of an
/// edge). A set of vertices more than the tolerance apart, every vertex left out within the tolerance of one in it:
/// each other vertex goes into the nearest centre so reached (ties by number), and nothing else, so it ends within the
/// tolerance of where it was laid out, and no centre moves or goes. Nearest first (ties by the vertices' numbers), in
/// passes until one merges none, a vertex gone bringing those beyond it next to their centre: a merge is made when
/// the two are then a pair, two ends of one edge or the two apexes of the facets either side of one edge, both those
/// facets facet faces; or the two ends of an edge on the border of a face on a surface, a facet face on its other
/// side. The two facets go, and the vertex (`b`) goes into its centre (`a`), which stays where it is. A vertex whose
/// merge the rules below refuse stays where it is, and so do vertices that may not go within the tolerance of each
/// other. Each merge is judged on the facets as the merges before it left them:
/// - `b` is free: it has not had another merged into it, every facet round it is a facet face, they make one fan,
///   and every edge at it has two facets (they come round it in one cycle, each neighbour once); `a` may be any
///   vertex (a corner of a face on a surface keeps its place on its curves).
/// - Or `b` is on the border of one face on a surface, the rest of its facets facet faces in one fan as above: the
///   pair is an edge's two ends, that face's facet on one side, a facet face on the other, and those two go (the
///   face keeping a facet at least). `b` leaves no surface it was on, and `a`, on that face too, stays where the
///   layout put it. Round `a` the face meets other faces across as many edges as before, so its facets there stay
///   one run: the face is neither pinched to a point nor split there, and its loop does not come to touch itself.
/// - The link condition, so the facets stay a closed, consistently oriented 2-manifold: the vertices joined to
///   both are exactly the two that close the facets between them (the apexes of an edge's two facets; the ends of
///   the edge between two apexes, which are not joined), and no facet of `b`'s with `a` for `b` has the same three
///   vertices as one of `a`'s (two facets either side of an edge, as on a tetrahedron, would fold onto each other).
///   Across an edge the merge is that edge turned to join the apexes and then collapsed: the apexes not joined,
///   that edge's link is the old edge's two ends, and both keep facets enough (none would be left with two).
/// - No facet left turns over or loses its area: each of `b`'s facets that stays, with `a` for `b`, runs the same
///   way round seen along its normal as laid out before the round (its area along that normal positive).
///
/// Returns the vertices whose facets changed (empty: none merged); the facets and candidates' facets are then
/// renumbered without those that went, and `merges` says which went into which mesh facet's face. The first merge
/// of a build keeps a copy of the facets as they were in `original`. Refused when a shell the merges touched would
/// no longer enclose a volume (the caller builds from the facets as they were).
#[allow(clippy::too_many_arguments)] // the layout, the facets and what depends on them, the tolerance and the watch
pub(super) fn merge_close(
    l: &Layout,
    f: &mut Facets,
    around: &Around,
    of: (&mut [Candidate], &[Vec<usize>], &[Shell]),
    merges: &mut Merges,
    original: &mut Option<Facets>,
    tol: f64,
    watch: &Watch,
) -> Result<Moved, Error> {
    let todo = close_vertices(l, f, around, merges, tol, watch)?;
    let mut keep = |f: &Facets, _: &[Candidate], _: &Merges| {
        if original.is_some() {
            return 0;
        }
        original.insert(f.clone()).bytes()
    };
    merge(todo, l, f, around, of, merges, &mut keep, tol, watch)
}

/// Each two corners of faces on surfaces made one that an edge of the solid shorter than the tolerance `tol` joins, where
/// all the surfaces round the two meet within twice the tolerance of their middle, or pass it within the tolerance: what
/// the faces' surfaces, each fitted on its own, made two corners of may be one in the part, and is one to any reader of
/// the solid. The edge lies within the tolerance of its end all along (one that leaves it and comes back is no short one).
///
/// As [`merge_close`] merges, by its rules, but for these: the two are the ends of that edge, and the facets either side
/// of it go, which are two faces' and may be a face's last; every face round the two is in one run round the one that
/// stays; and that one moves to the point they share, where no facet round either turns over ([`one_corner`]). The layout
/// has it there already ([`Moved`]), as it was asked: from elsewhere it could find another point, where surfaces nearly
/// touch. Nearest pairs first, each both ways round, as the rules may allow only one; a corner is joined once, and may be
/// again after the next layout.
#[allow(clippy::too_many_arguments)] // the layout, the facets and what depends on them, the tolerance and the watch
pub(super) fn join_corners(
    l: &Layout,
    f: &mut Facets,
    around: &Around,
    of: (&mut [Candidate], &[Vec<usize>], &[Shell]),
    merges: &mut Merges,
    keep: Keep,
    tol: f64,
    watch: &Watch,
) -> Result<Moved, Error> {
    merge(close_corners(l, tol, watch), l, f, around, of, merges, keep, tol, watch)
}

/// The pairs [`merge_close`] merges, as the layout `l` put the vertices, in no order.
fn close_vertices(l: &Layout, f: &Facets, around: &Around, merges: &Merges, tol: f64, watch: &Watch) -> Result<Vec<Pair>, Error> {
    let nt = f.tv.len();
    let flat = |t: usize| l.tri_face.get(t).and_then(|&g| l.surfaces.get(g)).is_some_and(Option::is_none);
    let face = |t: usize| l.tri_face.get(t).copied().unwrap_or(NONE);
    let pos = |v: u32| l.pos.get(v as usize).copied().unwrap_or_default();
    let mut held = watch.charge("the solid's merges");
    let nv = l.pos.len();
    let state = |v: usize| merges.state.get(v).copied().unwrap_or(0);
    // each vertex of a facet face, and the face on a surface round it (NONE: none; MANY: more than one)
    const MANY: usize = NONE - 1;
    let mut of_flat = vec![false; nv];
    for t in watch.indices(nt).filter(|&t| flat(t)) {
        for c in f.tv[t] {
            if let Some(x) = of_flat.get_mut(c as usize) {
                *x = state(c as usize) != GONE;
            }
        }
    }
    let mut surf = vec![NONE; nv];
    if held.set(vec_bytes(&of_flat) + vec_bytes(&surf)) {
        watch.check()?;
    }
    for t in watch.indices(nt).filter(|&t| !flat(t)) {
        let s = face(t);
        for c in f.tv[t].map(|c| c as usize).into_iter().filter(|&c| of_flat.get(c) == Some(&true)) {
            surf[c] = match surf[c] {
                NONE => s,
                x if x == s => s,
                _ => MANY,
            };
        }
    }
    watch.check()?;
    // each such vertex's neighbours: the other ends of its edges and the apexes across the sides facing it (the
    // pairs a merge joins); and, on the border of one face on a surface, the vertices beside it along that border
    let (mut start, mut nbr) = (vec![0usize; nv + 1], Vec::<u32>::new());
    let (mut bstart, mut bnbr) = (vec![0usize; nv + 1], Vec::<u32>::new());
    let graph = |nbr: &Vec<u32>, bnbr: &Vec<u32>, start: &Vec<usize>| {
        vec_bytes(&of_flat) + vec_bytes(&surf) + 2 * vec_bytes(start) + vec_bytes(nbr) + vec_bytes(bnbr)
    };
    let mut mine: Vec<u32> = Vec::new();
    for v in watch.indices(nv) {
        start[v] = nbr.len();
        bstart[v] = bnbr.len();
        if !of_flat[v] {
            continue;
        }
        mine.clear();
        let border = surf[v] != NONE && surf[v] != MANY;
        for &t in around.of_vertex(v) {
            let Some(k) = f.tv.get(t).and_then(|c| c.iter().position(|&c| c as usize == v)) else { continue };
            let c = f.tv[t];
            let (n1, n2) = (c[(k + 1) % 3], c[(k + 2) % 3]);
            mine.extend([n1, n2]);
            let g = f.twin.get(3 * t + (k + 1) % 3).copied().unwrap_or(NONE);
            if g / 3 < nt {
                mine.push(f.tv[g / 3][(g % 3 + 2) % 3]);
            }
            for (h, w) in [(3 * t + k, n1), (3 * t + (k + 2) % 3, n2)].into_iter().filter(|_| border) {
                let g = f.twin.get(h).copied().unwrap_or(NONE);
                if g / 3 < nt && flat(t) != flat(g / 3) && face(if flat(t) { g / 3 } else { t }) == surf[v] {
                    bnbr.push(w);
                }
            }
        }
        mine.sort_unstable();
        mine.dedup();
        nbr.extend(mine.iter().copied().filter(|&w| w as usize != v && of_flat.get(w as usize) == Some(&true)));
        if held.at(v, || graph(&nbr, &bnbr, &start)) {
            watch.check()?;
        }
    }
    start[nv] = nbr.len();
    bstart[nv] = bnbr.len();
    watch.check()?;
    let near = |v: usize| nbr.get(start[v]..start[v + 1]).unwrap_or_default();
    let beside = |v: usize| bnbr.get(bstart[v]..bstart[v + 1]).unwrap_or_default();
    // the vertices that stay (the centres): first every one that may not go (it has faces on surfaces round it but
    // is no border's, or another went into it in a round before), then the rest by number, each a centre unless a
    // centre lies within the tolerance of it where it may go (beside it along its border; else among the vertices
    // reached from it through vertices within the tolerance of it). So no two centres free to go lie within the
    // tolerance of each other so reached, and every vertex that is no centre has one within the tolerance
    let fixed = |v: usize| state(v) == STAYS || surf[v] == MANY;
    let border = |v: usize| surf[v] != NONE && surf[v] != MANY;
    let mut centre = vec![false; nv];
    let mut mark = vec![u32::MAX; nv];
    let mut ball: Vec<u32> = Vec::new();
    if held.set(graph(&nbr, &bnbr, &start) + vec_bytes(&centre) + vec_bytes(&mark)) {
        watch.check()?;
    }
    // the centre each other vertex goes into: the nearest within the tolerance, ties by number
    let mut todo: Vec<Pair> = Vec::new();
    for v in watch.indices(nv).filter(|&v| of_flat[v] && fixed(v)) {
        centre[v] = true;
    }
    // the border's vertices before the free ones: they may go only along their border, the free ones into them too
    let rest = watch
        .indices(nv)
        .filter(|&v| of_flat[v] && !fixed(v) && border(v))
        .chain(watch.indices(nv).filter(|&v| of_flat[v] && !fixed(v) && !border(v)));
    for v in rest {
        // where it may go: what is reached from it through vertices within the tolerance of it, along its border
        // (beside it, and on) where it is on one, else through the pairs a merge joins
        let step = |u: usize| if border(v) { beside(u) } else { near(u) };
        ball.clear();
        mark[v] = v as u32;
        let mut i = 0;
        ball.push(v as u32);
        while i < ball.len() {
            let u = ball[i] as usize;
            i += 1;
            for &w in step(u) {
                if mark[w as usize] != v as u32 && within(pos(v as u32), pos(w), tol) {
                    mark[w as usize] = v as u32;
                    ball.push(w);
                }
            }
            if watch.ticks(step(u).len()) {
                break;
            }
        }
        ball.swap_remove(0);
        let best = ball
            .iter()
            .copied()
            .filter(|&w| centre[w as usize])
            .map(|w| (norm(sub(pos(v as u32), pos(w))), w))
            .min_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
        match best {
            Some((far, a)) => todo.push(Pair { far, a, b: v as u32, corners: false }),
            None => centre[v] = true,
        }
        if held.at(v, || graph(&nbr, &bnbr, &start) + vec_bytes(&centre) + vec_bytes(&mark) + vec_bytes(&ball) + vec_bytes(&todo)) {
            watch.check()?;
        }
    }
    watch.check()?;
    Ok(todo)
}

/// The one corner two at `p` and `q` become: where the surfaces `on` of the faces round them meet near their middle, if it
/// `fits` there. Else the place of one of the two, if it lies on them all within `tol` and fits: a sliver beside the one may
/// turn over halfway to the other.
fn one_corner(p: V3, q: V3, on: &[On], tol: f64, fits: &dyn Fn(V3) -> bool) -> Option<V3> {
    let holds = |x: V3| !on.is_empty() && on.iter().all(|f| f.distance(x).abs() <= tol);
    snap(scale(add(p, q), 0.5), on, tol, 2.0 * tol)
        .filter(|&x| !on.is_empty() && fits(x))
        .or_else(|| [p, q].into_iter().find(|&x| holds(x) && fits(x)))
}

/// The pairs of corners [`join_corners`] joins where its rules allow, both ways round, in no order.
fn close_corners(l: &Layout, tol: f64, watch: &Watch) -> Vec<Pair> {
    let mut out: Vec<Pair> = Vec::new();
    let mut held = watch.charge("the solid's corners to join");
    for (&(v, w), points) in watch.watched(l.ends.iter().zip(&l.edges)) {
        let (Some(&p), Some(&q)) = (l.pos.get(v), l.pos.get(w)) else { continue };
        if v == w || !within(p, q, tol) || watch.watched(points).any(|&x| !within(p, x, tol)) {
            continue;
        }
        let (far, a, b) = (norm(sub(p, q)), v as u32, w as u32);
        out.extend([Pair { far, a, b, corners: true }, Pair { far, a: b, b: a, corners: true }]);
        if held.set(vec_bytes(&out)) {
            break;
        }
    }
    out
}

/// The pairs `todo` merged, each where the rules of [`merge_close`] or [`join_corners`] allow it, `keep` called before.
#[allow(clippy::too_many_arguments)] // the pairs, the layout, the facets and what depends on them, the tolerance and the watch
fn merge(
    mut todo: Vec<Pair>,
    l: &Layout,
    f: &mut Facets,
    around: &Around,
    (cands, at, shells): (&mut [Candidate], &[Vec<usize>], &[Shell]),
    merges: &mut Merges,
    keep: Keep,
    tol: f64,
    watch: &Watch,
) -> Result<Moved, Error> {
    watch.check()?;
    if todo.is_empty() {
        return Ok(Vec::new());
    }
    let nt = f.tv.len();
    let flat = |t: usize| l.tri_face.get(t).and_then(|&g| l.surfaces.get(g)).is_some_and(Option::is_none);
    let face = |t: usize| l.tri_face.get(t).copied().unwrap_or(NONE);
    let mut held = watch.charge("the solid's merges");
    // where the layout put each vertex
    let pos = |v: u32| l.pos.get(v as usize).copied().unwrap_or_default();
    // the one corner two become, of the `faces` round them
    let one = |p: V3, q: V3, faces: &[usize], fits: &dyn Fn(V3) -> bool| {
        let on: Vec<On> = faces.iter().filter_map(|&g| l.surfaces.get(g).copied().flatten()).collect();
        one_corner(p, q, &on, tol, fits)
    };
    // nearest first, ties by the vertices' numbers
    todo.sort_by(|x, y| x.far.total_cmp(&y.far).then(x.b.cmp(&y.b)).then(x.a.cmp(&y.a)));

    // what the caller holds already of the merges, not counted again here
    let theirs = merges.bytes();
    let nv = l.pos.len();
    merges.state.resize(nv, 0);
    merges.heir.resize(at.len(), NONE);
    // each facet's candidate (NONE: none), for the face a mesh facet whose facets all went takes
    let mut whose = vec![NONE; nt];
    for (c, cand) in watch.watched(cands.iter().enumerate()) {
        for &t in watch.watched(&cand.tris) {
            if let Some(w) = whose.get_mut(t) {
                *w = c;
            }
        }
    }
    let mut alive = vec![true; nt];
    // each candidate's facets gone this round
    let mut lost: HashMap<usize, usize> = HashMap::default();
    // each vertex others went into this round, those vertices; each facet changed, its corners before
    let mut absorbed: HashMap<u32, Vec<u32>> = HashMap::default();
    let mut before: HashMap<usize, [u32; 3]> = HashMap::default();
    // the corners joined this round, each where it is now
    let mut joined: HashMap<u32, V3> = HashMap::default();
    let mut touched: Vec<usize> = Vec::new();
    let mut touched_shells: Vec<usize> = Vec::new();
    let charged = |todo: &Vec<Pair>, absorbed: &HashMap<u32, Vec<u32>>, before: &HashMap<usize, [u32; 3]>, touched: &Vec<usize>| {
        vec_bytes(todo)
            + vec_bytes(&whose)
            + nt
            + map_bytes(absorbed)
            // a vertex or two gone into it, and where it is now if they were corners
            + absorbed.len() * (2 * size_of::<u32>() + size_of::<(u32, V3)>())
            + map_bytes(before)
            + vec_bytes(touched)
    };
    let mut kept = merges.bytes().saturating_sub(theirs);
    if held.set(charged(&todo, &absorbed, &before, &touched) + kept) {
        watch.check()?;
    }
    let mut merged = 0usize;
    // passes over the vertices to go, each into its centre, until one merges none: a vertex merged brings the ones
    // beyond it next to the centre
    let mut over = false;
    let mut done = vec![false; todo.len()];
    while !over && !watch.stopped() {
        let mut this_pass = 0usize;
        for (i, &pair) in watch.watched(todo.iter().enumerate()) {
            if done[i] {
                continue;
            }
            let Pair { a, b, .. } = pair;
            if pair.corners && joined.contains_key(&a) {
                continue;
            }
            // a face on a surface keeps a facet at least
            let keeps = |t: usize| {
                let c = whose.get(t).copied().unwrap_or(NONE);
                cands.get(c).is_some_and(|cand| cand.tris.len() > lost.get(&c).copied().unwrap_or(0) + 1)
            };
            let faces: (&dyn Fn(usize) -> bool, &dyn Fn(usize) -> usize, &dyn Fn(usize) -> bool) = (&flat, &face, &keeps);
            let now = |v: u32| joined.get(&v).copied().unwrap_or_else(|| pos(v));
            let places: (&dyn Fn(u32) -> V3, &dyn Fn(u32) -> V3, &One) = (&pos, &now, &one);
            let Some(plan) = plan(pair, &f.tv, &f.twin, around, (&alive, &absorbed, &before, &merges.state), faces, places, watch) else { continue };
            kept += keep(f, cands, merges);
            // the twins glued across the facets that go
            for &(x, y) in &plan.glue {
                f.twin[x] = y;
                f.twin[y] = x;
            }
            // the vertices whose faces changed, to be moved again; not a, whose faces' surfaces are the same (b's were
            // facet faces or a face a is on), so it stays where the layout put it, or is where the plan puts it
            let mut mine: Vec<usize> = Vec::new();
            for &t in &plan.changed {
                before.entry(t).or_insert(f.tv[t]);
                for c in f.tv[t].iter_mut().filter(|c| **c == b) {
                    *c = a;
                }
                mine.extend(f.tv[t].map(|c| c as usize));
            }
            for (k, &t) in plan.removed.iter().enumerate() {
                alive[t] = false;
                if whose[t] != NONE {
                    *lost.entry(whose[t]).or_insert(0) += 1;
                }
                mine.extend(f.tv[t].map(|c| c as usize));
                touched_shells.push(f.shell[t]);
                // a mesh facet all of whose facets went: the face of a facet beside it, of its own candidate where one is
                // (a facet of the face on a surface going from its border keeps that face, through any facet it keeps)
                let m = f.src[t];
                if at.get(m).is_some_and(|ts| ts.iter().all(|&u| !alive.get(u).copied().unwrap_or(false))) {
                    let side = plan.beside[k];
                    let own = || watch.watched(&cands.get(whose[t])?.tris).copied().find(|&u| alive.get(u).copied().unwrap_or(false));
                    let heir = side.iter().copied().find(|&u| whose[u] == whose[t]).or_else(own).unwrap_or(side[0]);
                    if let Some(h) = merges.heir.get_mut(m) {
                        *h = f.src[heir];
                    }
                }
            }
            touched.extend(mine.into_iter().filter(|&v| v != a as usize));
            touched.push(b as usize);
            if let Some(at) = plan.at {
                joined.insert(a, at);
            }
            merges.state[b as usize] = GONE;
            merges.state[a as usize] = STAYS;
            absorbed.entry(a).or_default().push(b);
            merged += 1;
            this_pass += 1;
            done[i] = true;
            if held.at(i, || charged(&todo, &absorbed, &before, &touched) + kept + vec_bytes(&done)) {
                over = true;
                break;
            }
        }
        if this_pass == 0 {
            break;
        }
    }
    watch.check()?;
    if merged == 0 {
        return Ok(Vec::new());
    }
    drop(before);
    drop(absorbed);

    // the facets that went dropped, the rest renumbered in their order
    let mut index = vec![NONE; nt];
    let mut n = 0;
    for t in watch.indices(nt).filter(|&t| alive[t]) {
        index[t] = n;
        n += 1;
    }
    let renumbered = |h: usize| index.get(h / 3).filter(|&&t| t != NONE).map_or(NONE, |&t| 3 * t + h % 3);
    let mut twin = Vec::with_capacity(3 * n);
    for t in watch.indices(nt).filter(|&t| alive[t]) {
        for k in 0..3 {
            twin.push(renumbered(f.twin[3 * t + k]));
        }
    }
    if held.set(charged(&todo, &HashMap::default(), &HashMap::default(), &touched) + kept + vec_bytes(&index) + vec_bytes(&twin)) {
        watch.check()?;
    }
    watch.check()?;
    let alone = |v: &mut Vec<_>| {
        let mut i = 0;
        v.retain(|_| (alive[i], i += 1).0);
    };
    alone(&mut f.src);
    alone(&mut f.body);
    alone(&mut f.shell);
    let mut i = 0;
    f.tv.retain(|_| (alive[i], i += 1).0);
    f.twin = twin;
    for cand in watch.watched(cands.iter_mut()) {
        cand.tris = watch.watched(&cand.tris).filter_map(|&t| index.get(t).copied().filter(|&u| u != NONE)).collect();
    }
    watch.check()?;

    // each shell the merges touched still encloses a volume, as the welded mesh's had to (a body's outer one outward,
    // a void inward)
    touched_shells.sort_unstable();
    touched_shells.dedup();
    // by touched shell: its facets, area and six times its volume about its first facet's first corner (for precision)
    let mut sums: Vec<(usize, Option<V3>, f64, f64)> = vec![(0, None, 0.0, 0.0); touched_shells.len()];
    for t in watch.indices(f.tv.len()) {
        let Ok(k) = touched_shells.binary_search(&f.shell[t]) else { continue };
        let [a, b, c] = f.tv[t].map(|v| joined.get(&v).copied().unwrap_or_else(|| pos(v)));
        let sum = &mut sums[k];
        let o = *sum.1.get_or_insert(a);
        sum.0 += 1;
        sum.2 += 0.5 * norm(cross(sub(b, a), sub(c, a)));
        sum.3 += dot(sub(a, o), cross(sub(b, o), sub(c, o)));
    }
    watch.check()?;
    for (&s, &(count, _, area, six)) in touched_shells.iter().zip(&sums) {
        let enclosed = six / 6.0 * if shells.get(s).is_some_and(|sh| sh.void) { -1.0 } else { 1.0 };
        if !(count >= 4 && enclosed > 1e-9 * area.powf(1.5)) {
            return Err(String::from("a shell its merged vertices flattened").into());
        }
    }
    touched.extend(joined.keys().map(|&v| v as usize));
    touched.sort_unstable();
    touched.dedup();
    Ok(touched.into_iter().map(|v| (v, joined.get(&(v as u32)).copied())).collect())
}

/// Vertex `v`'s facets still there: its own and those of the vertices merged into it this round.
fn facets_of(v: u32, tv: &[[u32; 3]], around: &Around, alive: &[bool], absorbed: &HashMap<u32, Vec<u32>>) -> Vec<usize> {
    let mut out: Vec<usize> = around
        .of_vertex(v as usize)
        .iter()
        .copied()
        .chain(absorbed.get(&v).into_iter().flatten().flat_map(|&b| around.of_vertex(b as usize).iter().copied()))
        .filter(|&t| alive.get(t).copied().unwrap_or(false) && tv.get(t).is_some_and(|c| c.contains(&v)))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The one corner two vertices at these places become, of the faces round them, where it fits ([`one_corner`]).
type One<'a> = dyn Fn(V3, V3, &[usize], &dyn Fn(V3) -> bool) -> Option<V3> + 'a;

/// The merge of `b` into `a` as the facets now are, where the rules of [`merge_close`] allow it, or of [`join_corners`] for
/// two corners.
#[allow(clippy::too_many_arguments)] // the facets, what this round changed, the faces and the vertices' places
fn plan(
    Pair { a, b, corners, .. }: Pair,
    tv: &[[u32; 3]],
    twin: &[usize],
    around: &Around,
    (alive, absorbed, before, state): (&[bool], &HashMap<u32, Vec<u32>>, &HashMap<usize, [u32; 3]>, &[u8]),
    (flat, face, keeps): (&dyn Fn(usize) -> bool, &dyn Fn(usize) -> usize, &dyn Fn(usize) -> bool),
    (pos, now, one): (&dyn Fn(u32) -> V3, &dyn Fn(u32) -> V3, &One),
    watch: &Watch,
) -> Option<Plan> {
    if state.get(b as usize) != Some(&0) || state.get(a as usize).is_none_or(|&s| s == GONE) {
        return None;
    }
    let nt = tv.len();
    let live = |t: usize| t < nt && alive.get(t).copied().unwrap_or(false);
    let from = |h: usize| tv[h / 3][h % 3];
    let to = |h: usize| tv[h / 3][(h % 3 + 1) % 3];
    let apex = |h: usize| tv[h / 3][(h % 3 + 2) % 3];
    let fb = facets_of(b, tv, around, alive, absorbed);
    let fa = facets_of(a, tv, around, alive, absorbed);
    if watch.ticks(fa.len() + fb.len()) || fb.is_empty() || fa.is_empty() {
        return None;
    }
    // the faces on surfaces round b: none (b is free), or one, whose border b is on (so b leaves no surface it was on);
    // any number of two corners joined, which are then on them all
    let mut on: Vec<usize> = fb.iter().filter(|&&t| !flat(t)).map(|&t| face(t)).collect();
    on.sort_unstable();
    on.dedup();
    let border = match on[..] {
        _ if corners => None,
        [] => None,
        [s] => Some(s),
        _ => return None,
    };
    // b's facets in one cycle round it, each neighbour once: one fan, every edge at it of two facets
    let k = tv[fb[0]].iter().position(|&c| c == b)?;
    let h0 = 3 * fb[0] + k;
    let mut ring = Vec::with_capacity(fb.len());
    let mut g = h0;
    loop {
        ring.push(g);
        if ring.len() > fb.len() {
            return None;
        }
        // the twin of the side arriving at b: its next facet's side leaving b
        g = *twin.get(g / 3 * 3 + (g % 3 + 2) % 3)?;
        if !live(g / 3) || from(g) != b {
            return None;
        }
        if g == h0 {
            break;
        }
    }
    let mut nb: Vec<u32> = ring.iter().map(|&h| to(h)).collect();
    nb.sort_unstable();
    nb.dedup();
    if ring.len() != fb.len() || nb.len() != ring.len() {
        return None;
    }
    let mut na: Vec<u32> = fa.iter().flat_map(|&t| tv[t]).filter(|&c| c != a).collect();
    na.sort_unstable();
    na.dedup();
    // the two facets between them, and the two vertices that close them
    let (removed, link) = if nb.binary_search(&a).is_ok() {
        // the ends of one edge: its two facets, closed by their apexes
        let both: Vec<usize> = fb.iter().copied().filter(|&t| tv[t].contains(&a)).collect();
        let [t1, t2] = both[..] else { return None };
        let third = |t: usize| tv[t].into_iter().find(|&c| c != a && c != b);
        ([t1, t2], [third(t1)?, third(t2)?])
    } else if border.is_none() && !corners {
        // the apexes of the two facets either side of one edge, closed by its ends
        let (t1, t2, ends) = fa.iter().find_map(|&t| {
            let k = tv[t].iter().position(|&c| c == a)?;
            let h = 3 * t + (k + 1) % 3;
            let g = *twin.get(h)?;
            (live(g / 3) && apex(g) == b).then(|| (t, g / 3, [from(h), to(h)]))
        })?;
        ([t1, t2], ends)
    } else {
        // on a face's border, and of two corners, only an edge's two ends
        return None;
    };
    if removed[0] == removed[1] || link[0] == link[1] {
        return None;
    }
    // the two that go: facet faces; on a face's border, one of its facets (which keeps facets after) and a facet face,
    // so the edge is the border's and a lies on the face too; between two corners, two faces' facets, whatever they are,
    // so the edge is one of the solid's
    let goes = match border {
        None if corners => face(removed[0]) != face(removed[1]),
        None => removed.iter().all(|&t| flat(t)),
        Some(s) => removed.iter().filter(|&&t| flat(t)).count() == 1 && removed.iter().any(|&t| !flat(t) && face(t) == s && keeps(t)),
    };
    if !goes {
        return None;
    }
    // the link condition: joined to both are exactly the two that close them
    let (mut i, mut j, mut common) = (0, 0, Vec::new());
    while i < na.len() && j < nb.len() {
        match na[i].cmp(&nb[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                common.push(na[i]);
                i += 1;
                j += 1;
            }
        }
    }
    let mut want = link;
    want.sort_unstable();
    if common != want {
        return None;
    }
    // b's facets that stay, with a for b: none with the three vertices of one of a's, none turned over or flat
    let changed: Vec<usize> = fb.iter().copied().filter(|t| !removed.contains(t)).collect();
    let mut sets: Vec<[u32; 3]> = fa
        .iter()
        .filter(|t| !removed.contains(t))
        .map(|&t| {
            let mut s = tv[t];
            s.sort_unstable();
            s
        })
        .collect();
    sets.sort_unstable();
    for &t in &changed {
        let mut s = tv[t].map(|c| if c == b { a } else { c });
        s.sort_unstable();
        if sets.binary_search(&s).is_ok() {
            return None;
        }
    }
    // the facets round the two that stay: of a's, those only where a moves
    let stay: Vec<usize> = fa.iter().copied().filter(|t| corners && !removed.contains(t)).chain(changed.iter().copied()).collect();
    let normal = |[p, q, r]: [V3; 3]| cross(sub(q, p), sub(r, p));
    let fits = |at: V3| {
        stay.iter().all(|&t| {
            let was = before.get(&t).copied().unwrap_or(tv[t]).map(pos);
            let new = tv[t].map(|c| if c == a || c == b { at } else { now(c) });
            dot(normal(was), normal(new)) > 0.0
        })
    };
    let at = if corners {
        // (the face of a facet that goes too: it was there, and may be all that tells where between the two)
        let mut faces: Vec<usize> = fa.iter().chain(&fb).map(|&t| face(t)).collect();
        faces.sort_unstable();
        faces.dedup();
        Some(one(now(a), now(b), &faces, &fits)?)
    } else if fits(now(a)) {
        None
    } else {
        return None;
    };
    // the twins across the facets that go: their sides but the one they share, paired by their ends after
    let mut sides: Vec<(usize, u32, u32, usize)> = Vec::with_capacity(4);
    for (k, &t) in removed.iter().enumerate() {
        for e in 0..3 {
            let h = 3 * t + e;
            let out = *twin.get(h)?;
            if out / 3 == removed[1 - k] {
                continue;
            }
            if !live(out / 3) || removed.contains(&(out / 3)) {
                return None;
            }
            let swap = |c: u32| if c == b { a } else { c };
            sides.push((k, swap(from(h)), swap(to(h)), out));
        }
    }
    let [s0, s1, s2, s3] = sides[..] else { return None };
    let partner = |s: (usize, u32, u32, usize), others: [(usize, u32, u32, usize); 3]| others.into_iter().find(|o| o.1 == s.2 && o.2 == s.1);
    let p0 = partner(s0, [s1, s2, s3])?;
    // the other two pair as well
    let rest: Vec<_> = [s1, s2, s3].into_iter().filter(|s| *s != p0).collect();
    let [r0, r1] = rest[..] else { return None };
    if !(r0.1 == r1.2 && r0.2 == r1.1) {
        return None;
    }
    // on a face's border, the face is neither pinched nor split at a: round a it still meets other faces across as
    // many edges as before (one run of its facets in the fan stays one), so its loop does not come to touch itself; of
    // two corners, that holds for each face round either: one run round a at most
    let mut round_a: Vec<usize> = match border {
        Some(s) => vec![s],
        None if corners => fa.iter().chain(&fb).filter(|&&t| !flat(t)).map(|&t| face(t)).collect(),
        None => Vec::new(),
    };
    round_a.sort_unstable();
    round_a.dedup();
    for s in round_a {
        let mine = |t: usize| !flat(t) && face(t) == s;
        let glued = |h: usize| {
            [(s0.3, p0.3), (r0.3, r1.3)].iter().find_map(|&(x, y)| {
                if h == x {
                    Some(y)
                } else if h == y {
                    Some(x)
                } else {
                    None
                }
            })
        };
        let across = |facets: &mut dyn Iterator<Item = usize>, after: bool| -> usize {
            let mut n = 0;
            for t in facets {
                for (k, &c) in tv[t].iter().enumerate() {
                    if c == a || (after && c == b) {
                        let h = 3 * t + k;
                        let g = if after { glued(h).unwrap_or(twin[h]) } else { twin[h] };
                        n += usize::from(mine(t) != mine(g / 3));
                    }
                }
            }
            n
        };
        let before_n = across(&mut fa.iter().copied(), false);
        let after_n = across(&mut fa.iter().copied().filter(|t| !removed.contains(t)).chain(changed.iter().copied()), true);
        let one_run = if corners { after_n <= 2 } else { after_n == before_n };
        if !one_run {
            return None;
        }
    }
    let beside = |k: usize| -> [usize; 2] {
        let mine: Vec<usize> = sides.iter().filter(|s| s.0 == k).map(|s| s.3 / 3).collect();
        [mine.first().copied().unwrap_or(NONE), mine.get(1).copied().unwrap_or(NONE)]
    };
    let beside = [beside(0), beside(1)];
    if beside.iter().flatten().any(|&u| u == NONE) {
        return None;
    }
    Some(Plan { removed, changed, glue: [(s0.3, p0.3), (r0.3, r1.3)], beside, at })
}

#[cfg(test)]
mod tests {
    use super::super::twins;
    use super::*;

    /// `tv` over `verts`, every facet a facet face, nothing merged yet: the merge of `b` into `a`, as planned.
    fn planned(verts: &[V3], tv: &[[u32; 3]], a: u32, b: u32) -> Option<Plan> {
        let twin = twins(verts, tv, &[], 1e-9, &Watch::none()).expect("closed");
        let around = Around::of(tv, verts.len(), &Watch::none());
        let alive = vec![true; tv.len()];
        let state = vec![0u8; verts.len()];
        let (absorbed, before) = (HashMap::default(), HashMap::default());
        let pos = |v: u32| verts[v as usize];
        let faces: (&dyn Fn(usize) -> bool, &dyn Fn(usize) -> usize, &dyn Fn(usize) -> bool) = (&|_| true, &|t| t, &|_| true);
        let pair = Pair { far: 0.0, a, b, corners: false };
        plan(pair, tv, &twin, &around, (&alive, &absorbed, &before, &state), faces, (&pos, &pos, &|p, _, _, _| Some(p)), &Watch::none())
    }

    /// A tetrahedron's edge: the link condition's vertices hold (joined to both are only the edge's two apexes), but
    /// the facets left would lie on each other (the other two facets have the same three vertices once one end goes):
    /// no merge, either way.
    #[test]
    fn a_tetrahedron_edge_is_not_merged() {
        let verts = [[0.0, 0.0, 0.0], [1e-3, 0.0, 0.0], [5.0, 10.0, 0.0], [5.0, 5.0, 10.0]];
        let tv = [[0, 2, 1], [0, 1, 3], [1, 2, 3], [0, 3, 2]];
        assert!(planned(&verts, &tv, 0, 1).is_none() && planned(&verts, &tv, 1, 0).is_none());
    }

    /// A double pyramid's waist edge: its ends both joined to the waist's third vertex, which neither of its facets
    /// has: merging would pinch the waist to two facets on each other. Its edge from the waist to an apex, whose ends
    /// are joined to only the edge's two apexes, merges where none of the apex's facets left turns over.
    #[test]
    fn a_double_pyramid_waist_edge_is_not_merged() {
        let verts = [[0.0, 0.0, 0.0], [1e-3, 0.0, 0.0], [3.0, 9.0, 0.0], [3.0, 3.0, 10.0], [3.0, 3.0, -10.0]];
        let mut tv = Vec::new();
        for k in 0..3u32 {
            let (p, q) = (k, (k + 1) % 3);
            tv.push([p, q, 3]);
            tv.push([q, p, 4]);
        }
        assert!(planned(&verts, &tv, 0, 1).is_none() && planned(&verts, &tv, 1, 0).is_none());
        let p = planned(&verts, &tv, 2, 3).expect("the apex into the waist's far vertex");
        assert_eq!((p.removed, p.changed), ([2, 4], vec![0]));
        // into the waist's first vertex, the apex's facet over the short edge would turn over (it faces down)
        assert!(planned(&verts, &tv, 0, 3).is_none());
    }

    /// An octahedron's edge: joined to both are exactly the edge's two apexes; merging leaves a closed solid (the
    /// two facets between go, three of the vertex's others turned to the one that stays, none turned over). Two
    /// opposite vertices are not paired (they share no edge and no facets either side of one).
    #[test]
    fn an_octahedron_edge_is_merged() {
        let verts = [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]];
        let tv = [[0, 2, 4], [2, 1, 4], [1, 3, 4], [3, 0, 4], [2, 0, 5], [1, 2, 5], [3, 1, 5], [0, 3, 5]];
        let p = planned(&verts, &tv, 4, 0).expect("the link holds");
        let mut removed = p.removed;
        removed.sort_unstable();
        assert_eq!(removed, [0, 3]);
        assert_eq!(p.changed, vec![4, 7]);
        assert!(planned(&verts, &tv, 4, 5).is_none());
    }

    /// Two apexes either side of an edge, on a flat fan closed by a cone below: the edge turned and collapsed, its two
    /// facets going; their twins glued across them by their ends.
    #[test]
    fn apexes_either_side_of_an_edge_are_planned() {
        // a square's corners, x and y on its middle line, c and d either side of x y; and a point below
        let (x, y, c, d) = (4u32, 5, 6, 7);
        let mut verts = vec![[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 10.0, 0.0], [0.0, 10.0, 0.0]];
        verts.extend([[3.0, 5.0, 0.0], [7.0, 5.0, 0.0], [5.0, 5.001, 0.0], [5.0, 4.999, 0.0], [5.0, 5.0, -10.0]]);
        let mut tv = vec![[x, y, c], [y, x, d], [0, 1, d], [1, y, d], [1, 2, y], [2, c, y], [2, 3, c], [3, x, c], [3, 0, x], [0, d, x]];
        for k in 0..4u32 {
            tv.push([(k + 1) % 4, k, 8]);
        }
        let p = planned(&verts, &tv, c, d).expect("the apexes merge");
        assert_eq!(p.removed, [0, 1]);
        let mut changed = p.changed.clone();
        changed.sort_unstable();
        assert_eq!(changed, vec![2, 3, 9]);
        // the sides y c and c x of the first glued to those d y and x d of the second became
        let twin = twins(&verts, &tv, &[], 1e-9, &Watch::none()).unwrap();
        let mut glued: Vec<[usize; 2]> = p.glue.iter().map(|&(u, v)| [u.min(v), u.max(v)]).collect();
        glued.sort_unstable();
        let mut want = vec![[twin[1], twin[5]], [twin[2], twin[4]]];
        for w in &mut want {
            w.sort_unstable();
        }
        want.sort_unstable();
        assert_eq!(glued, want);
        // the fan's middle vertex is no apex of either: x into y is no pair (an edge, but its link has c and d and
        // more)
        assert!(planned(&verts, &tv, x, y).is_none());
    }

    /// The written digits' margin: a pair at the tolerance is within it, one a hair past (more than its last digits
    /// allow) is not, and far from the origin the margin grows with the coordinates.
    #[test]
    fn within_the_tolerance_as_written() {
        let tol = 1e-4;
        assert!(within([0.0; 3], [tol, 0.0, 0.0], tol));
        assert!(!within([0.0; 3], [tol * (1.0 + 1e-12), 0.0, 0.0], tol));
        let far = 1e6;
        assert!(within([far, 0.0, 0.0], [far + tol + 1e-10, 0.0, 0.0], tol));
        assert!(!within([far, 0.0, 0.0], [far + tol + 1e-8, 0.0, 0.0], tol));
    }
}

#[cfg(test)]
mod border {
    use super::super::super::surface::Surface;
    use super::super::twins;
    use super::*;

    /// A hexagon fan round `a` (0) closed by an apex below, its first rim vertex `b` (1) close to `a`; the facets on
    /// the face on a surface given (face 1), every other facet a facet face of its own. The merge of b into a.
    fn planned(on_surface: &[usize]) -> Option<Plan> {
        planned_on(&|t| on_surface.contains(&t).then_some(0), None)
    }

    /// The same, each facet on the face on a surface `on` gives (None: a facet face), the two joined at `corner` where they
    /// are corners.
    fn planned_on(on: &dyn Fn(usize) -> Option<usize>, corner: Option<V3>) -> Option<Plan> {
        let mut verts = vec![[0.0, 0.0, 0.0]];
        for k in 0..6 {
            let r = if k == 0 { 1.0 } else { 10.0 };
            let t = std::f64::consts::TAU * k as f64 / 6.0;
            verts.push([r * t.cos(), r * t.sin(), 0.0]);
        }
        verts.push([0.0, 0.0, -10.0]);
        let ring = |k: u32| 1 + k % 6;
        // top: 0..6 (a, r_k, r_k+1); bottom: 6..12 (r_k+1, r_k, apex)
        let mut tv: Vec<[u32; 3]> = (0..6).map(|k| [0, ring(k), ring(k + 1)]).collect();
        tv.extend((0..6).map(|k| [ring(k + 1), ring(k), 7]));
        let twin = twins(&verts, &tv, &[], 1e-9, &Watch::none()).expect("closed");
        let around = Around::of(&tv, verts.len(), &Watch::none());
        let alive = vec![true; tv.len()];
        let state = vec![0u8; verts.len()];
        let (absorbed, before) = (HashMap::default(), HashMap::default());
        let pos = |v: u32| verts[v as usize];
        let flat = |t: usize| on(t).is_none();
        let face = |t: usize| on(t).map_or(t, |s| 1000 + s);
        let faces: (&dyn Fn(usize) -> bool, &dyn Fn(usize) -> usize, &dyn Fn(usize) -> bool) = (&flat, &face, &|_| true);
        let pair = Pair { far: 0.0, a: 0, b: 1, corners: corner.is_some() };
        plan(
            pair,
            &tv,
            &twin,
            &around,
            (&alive, &absorbed, &before, &state),
            faces,
            (&pos, &pos, &|_, _, _, fits| corner.filter(|&x| fits(x))),
            &Watch::none(),
        )
    }

    /// b on the border between one face on a surface (the top's first three facets, a run round a) and facet faces:
    /// the edge a b, that face's facet on one side and a facet face on the other, merges, those two going.
    #[test]
    fn a_border_pair_merges() {
        let p = planned(&[0, 1, 2]).expect("the border pair merges");
        let mut removed = p.removed;
        removed.sort_unstable();
        assert_eq!(removed, [0, 5]);
    }

    /// The same, but b's facet below on the face too: once b went into a, the face would reach a in two runs (its
    /// own facets round a and b's below), pinched there; and b on two faces on surfaces, or the edge with the face on
    /// neither side, does not merge on the border.
    #[test]
    fn a_border_pair_that_would_pinch_the_face_does_not_merge() {
        // b's facets below: (r1, r0, apex) is 6, (r0, r5, apex) is 11
        assert!(planned(&[0, 1, 2, 11]).is_none());
        // the face on neither side of a b, b on it below only: a would not lie on it
        assert!(planned(&[11]).is_none());
    }

    /// The edge a b between two faces on surfaces, the top's halves (its first three facets and its last three), and
    /// the facets below a third: two corners, which merge only as such. So they do where the facet on one side is its
    /// face's only one, which goes with it. Where the face below is round a too, it would reach it in two runs: no merge.
    #[test]
    fn two_corners_merge_only_as_such_and_pinch_no_face() {
        let halves = |t: usize| Some(t / 3).map(|half| half.min(2));
        assert!(planned_on(&halves, None).is_none());
        let removed = |on: &dyn Fn(usize) -> Option<usize>| {
            planned_on(on, Some([0.0; 3])).map(|p| {
                let mut r = p.removed;
                r.sort_unstable();
                r
            })
        };
        assert_eq!(removed(&halves), Some([0, 5]));
        assert_eq!(removed(&|t| if t == 0 { Some(3) } else { halves(t) }), Some([0, 5]));
        assert_eq!(removed(&|t| if t == 2 { Some(2) } else { halves(t) }), None);
        // an edge within one face is none of the solid's
        assert_eq!(removed(&|t| Some(usize::from(t > 5))), None);
    }

    /// The corner two become lies where neither was: no facet round either turns over there. In the hexagon it may be
    /// anywhere between them. Past the rim's far side it would turn over a facet of a's alone, and far out past b one of b's.
    #[test]
    fn a_corner_two_become_turns_over_no_facet_round_either() {
        let halves = |t: usize| Some(t / 3).map(|half| half.min(2));
        for x in [0.0, 0.5, 1.0] {
            assert_eq!(planned_on(&halves, Some([x, 0.0, 0.0])).and_then(|p| p.at), Some([x, 0.0, 0.0]));
        }
        assert!(planned_on(&halves, Some([-9.0, 3.0, 0.0])).is_none() && planned_on(&halves, Some([30.0, 5.0, 0.0])).is_none());
    }

    /// Two corners of a roof's four planes become the one in their middle. Where that does not fit, as a sliver beside one
    /// of them would turn over, they become that one; neither's place is taken where one of the surfaces misses it, and
    /// none where no surface is round them.
    #[test]
    fn two_corners_become_one_of_the_two_where_their_middle_does_not_fit() {
        let (tol, half) = (1e-3, 3e-4);
        let plane = |normal: V3| On::Fitted(Surface::Plane { origin: [0.0; 3], normal: scale(normal, 1.0 / norm(normal)) });
        let (p, q) = ([-half, 0.0, 0.0], [half, 0.0, 0.0]);
        // two slopes along the ridge, and a hip at either end, each through its own corner
        let hip = |x: f64| On::Fitted(Surface::Plane { origin: [x, 0.0, 0.0], normal: [x.signum() * 0.6, 0.0, 0.8] });
        let roof = [plane([0.0, 1.0, 1.0]), plane([0.0, -1.0, 1.0]), hip(-half), hip(half)];
        let corner = |on: &[On], from: f64| one_corner(p, q, on, tol, &|x| x[0] >= from);
        assert!(corner(&roof, -1.0).is_some_and(|x| x[0].abs() < 1e-9 && norm(x) < half));
        assert_eq!(corner(&roof, 1e-4), Some(q));
        assert_eq!(corner(&roof, 1.0), None);
        // a wall across the ridge at `p`, its like at `q` further off than the tolerance
        let far = 1.1 * tol;
        let walls = [-half, far].map(|x| On::Fitted(Surface::Plane { origin: [x, 0.0, 0.0], normal: [1.0, 0.0, 0.0] }));
        let between = |from: f64| one_corner([-half, 0.0, 0.0], [far, 0.0, 0.0], &walls, tol, &|x| x[0] >= from);
        assert!(between(-1.0).is_some_and(|x| (x[0] - 0.5 * (far - half)).abs() < 1e-9));
        assert_eq!(between(far), None);
        assert_eq!(one_corner(p, q, &[], tol, &|_| true), None);
    }

    /// Three corners in a row, each within the tolerance of the next one: every two are asked, both ways round, so that a
    /// pair the rules refuse keeps no neighbour of it from being joined. An edge that leaves its ends by more than the
    /// tolerance, or has one vertex for both, is none of them.
    #[test]
    fn corners_in_a_row_are_all_asked() {
        let tol = 1e-3;
        let pos: Vec<V3> = [0.0, 0.3, 0.8, 9.0].map(|x| [x * tol, 0.0, 0.0]).to_vec();
        let ends = vec![(0, 1), (1, 2), (2, 3), (0, 1), (0, 0)];
        let mut edges: Vec<Vec<V3>> = ends.iter().map(|&(v, w)| vec![pos[v], pos[w]]).collect();
        edges[3].insert(1, [0.0, 2.0 * tol, 0.0]);
        let (surfaces, geo, tri_face, known, on, same) = Default::default();
        let l = Layout { surfaces, geo, tri_face, pos, edges, known, on, same, ends, fan_ends: Vec::new(), loops: Vec::new() };
        let asked: Vec<(u32, u32)> = close_corners(&l, tol, &Watch::none()).iter().map(|p| (p.a, p.b)).collect();
        assert_eq!(asked, [(0, 1), (1, 0), (1, 2), (2, 1)]);
    }
}
