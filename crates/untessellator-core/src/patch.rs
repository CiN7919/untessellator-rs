//! Patches: a freeform face as one B-spline surface. The space a person points at (the facets reached from one
//! without crossing a seam they drew, a crease, or an edge that is not between exactly two facets), its vertices laid
//! flat by Floater's mean-value parameterisation (M. S. Floater, "Mean value coordinates", 2003: each inner vertex a
//! weighted mean of its neighbours with positive weights, so with the border on a convex polygon the map folds
//! nowhere; a hole closed for it, by a vertex at its middle or between its own vertices (patch/fill.rs), so the hole keeps its shape in the map), and a bicubic
//! surface fitted to them by least squares with a little thin-plate fairing, its net made finer where a vertex lies
//! off it, until every vertex lies within the tolerance.

use super::geom::*;
use super::hashing::HashMap;
use super::mesh::{Mesh, welded_held};
use super::nurbs::{Nurbs, basis, ders};
use super::painting::{BEND_MAX, Barriers};
use super::watch::{ASK_EVERY, Charge, Error, Watch, map_bytes, vec_bytes};

/// The degree of a fitted patch each way: a cubic, continuous in its curvature across its knots.
const DEGREE: usize = 3;

/// The margin round the parameters' box, as a share of its width each way: the face lies inside its surface and no
/// border vertex sits on the surface's edge.
const MARGIN: f64 = 1.0 / 20.0;

/// The fairing's weight beside the data's, as a share of their traces: small enough not to pull the surface off its
/// vertices, large enough to decide what they leave free (the margin, a hole, a span with too few vertices).
const FAIR: f64 = 1e-4;

/// The most times the net is made finer: past it a surface that still misses is refused (2^16 spans each way is far
/// past any cap a mesh allows).
const MAX_HALVINGS: usize = 16;

/// The rounds of parameter correction after each fit: each vertex's parameters moved to its foot on the surface, and
/// the surface fitted again, while the worst distance falls.
const CORRECTIONS: usize = 3;

/// The same with guides (patch/guides.rs): a guide holds its vertices' parameters on its iso-parameter line, so the
/// vertices about it settle more slowly, and more rounds pay (RFC 0005 measured the corrections' slow tangential
/// convergence: thirty took a saddle from 11 x 11 to 7 x 7). Still only while the worst distance falls.
const GUIDED_CORRECTIONS: usize = 30;

/// The most steps of the parameterisation's solver (BiCGSTAB): a system of a mean-value map converges in a few
/// hundred on meshes of tens of thousands of vertices; one that has not in this many is refused.
const SOLVER_STEPS: usize = 20_000;

/// How small the parameterisation's residual must get, beside its right-hand side: far finer than any parameter the
/// fit needs, which corrects them itself.
const SOLVED: f64 = 1e-11;

/// A span is halved along a way whose bend there (see `fit`) is at least this share of the other way's: a surface
/// bending one way only is made finer that way only, one bending alike both ways (within a factor of two) both ways.
const BOTH: f64 = 0.5;

/// The most unknowns (control points) of any patch, whatever its vertices: a 64 x 64 net, whose banded system (a band
/// of 3 x 64 + 3) holds about 13 MB for its two matrices and is solved in about 1.6e8 operations. A region that needs
/// more is refused rather than solved at a cost that grows with the square of the band (a page in a browser must stay
/// answering): it is split by a seam instead.
const MAX_UNKNOWNS: usize = 4096;
/// A fit within its tolerance is tightened on its net (`tightened`) this many times at the most, and no more once a
/// time brings its farthest point nearer by less than this share of its distance.
const TIGHTENINGS: usize = 4;
const GAIN: f64 = 1.0 / 50.0;

/// A vertex number not given.
const NONE: u32 = u32::MAX;

/// A patch fitted: its surface, its normal turned the way the facets face, and how far its vertices lie from it.
#[derive(Clone, Debug, PartialEq)]
pub struct Patch {
    pub surface: Nurbs,
    /// The farthest vertex's distance from the surface, and where that vertex is.
    pub worst: f64,
    pub at: V3,
    /// The root mean square of the vertices' distances.
    pub rms: f64,
    /// The vertices fitted (the facets' corners welded).
    pub vertices: usize,
}

/// Why no patch was fitted.
#[derive(Clone, Debug, PartialEq)]
pub enum Refused {
    /// No facets (or none with an area).
    Empty,
    /// The facets are not in one piece.
    Apart,
    /// The facets close all round: no border.
    Closed,
    /// The facets go all round, as a tube's do: a hole of theirs that does not turn round within the surface.
    Round,
    /// The facets meet themselves: an edge of more than two of them, a corner where their border touches itself,
    /// two of them turned against each other, or a handle.
    Tangled,
    /// The parameterisation did not converge, or the fit's system was not positive definite.
    Unsolved,
    /// No surface within the tolerance under the cap: the worst distance at the end, its vertex, and the net reached.
    /// `whole`: the cap was the most any patch may have (MAX_UNKNOWNS), not the most these facets allow.
    Loose { worst: f64, at: V3, net: [usize; 2], whole: bool },
    /// The facets lie on one plane, which is an extrusion along every direction in it ([`fit_extruded`] only).
    Flat,
    /// The tolerance is not a positive length.
    NoTolerance,
    /// The watch stopped the work (cancelled, or over its memory quota).
    Stopped(Error),
}

impl Refused {
    /// The sentence the page says.
    pub fn why(&self) -> String {
        match self {
            Refused::Empty => String::from("There are no facets here to make a patch of."),
            Refused::Apart => String::from("These facets are not in one piece: a patch is one connected face."),
            Refused::Closed => String::from("This space is closed all round, with no border: cut it open with a seam (a barrier) first."),
            Refused::Round => {
                String::from("This space goes all round, like a tube: cut it along its length with a seam (a barrier) so it opens flat.")
            }
            Refused::Tangled => String::from(
                "These facets meet themselves (an edge of three or more, a border touching itself at a corner, or a \
                 handle): draw seams so the space is one simple face.",
            ),
            Refused::Unsolved => String::from("No surface could be solved for these facets: draw seams to make the space simpler."),
            Refused::Loose { worst, at, net, whole } => format!(
                "No surface holds every vertex within the tolerance: the farthest lies {worst:.3e} from it, at ({:.4}, \
                 {:.4}, {:.4}), with a net of {} x {} control points, {}. Draw seams to split the space, or raise the \
                 tolerance.",
                at[0],
                at[1],
                at[2],
                net[0],
                net[1],
                if *whole { "the most a patch may have" } else { "the most these facets allow" }
            ),
            Refused::Flat => String::from("These facets are flat: a plane, not an extrusion along one direction."),
            Refused::NoTolerance => String::from("The tolerance must be a positive length."),
            Refused::Stopped(e) => format!("Stopped: {e}."),
        }
    }
}

impl From<Error> for Refused {
    fn from(e: Error) -> Self {
        Refused::Stopped(e)
    }
}

/// Why the watch stopped the work (cancelled, unless over its quota).
fn stopped(watch: &Watch) -> Refused {
    Refused::Stopped(watch.check().err().unwrap_or(Error::Cancelled))
}

/// The two welded vertices, lower first: an edge's key.
fn key(a: u32, b: u32) -> (u32, u32) {
    if a < b { (a, b) } else { (b, a) }
}

/// The space round facet `seed`: the facets reached from it across the mesh's edges, never across one `barriers`
/// shuts, one folded by the crease angle (`painting::BEND_MAX`) or more, or one that does not lie between exactly
/// two facets (the corners welded as the mesh welds them). With `owner` (each facet's region, any number standing for
/// none), never across an edge between facets of two owners either: what is painted bounds the space. Sorted. Empty for
/// a seed past the mesh.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota.
pub fn space(mesh: &Mesh, seed: usize, barriers: Option<&Barriers>, owner: Option<&[usize]>, watch: &Watch) -> Result<Vec<usize>, Error> {
    let n = mesh.count;
    if seed >= n || mesh.adjacency.len() != n {
        return Ok(Vec::new());
    }
    let (idx, _verts, _welded) = welded_held(mesh, watch);
    watch.check()?;
    // the facets on each edge
    let mut on: HashMap<(u32, u32), u32> = HashMap::default();
    let mut held = watch.charge("a patch's edges");
    for t in watch.indices(n) {
        if held.at(t, || map_bytes(&on)) {
            break;
        }
        for k in 0..3 {
            let (a, b) = (idx[t * 3 + k], idx[t * 3 + (k + 1) % 3]);
            if a != b {
                let c = on.entry(key(a, b)).or_insert(0);
                *c = c.saturating_add(1);
            }
        }
    }
    watch.check()?;
    let shared = |t: usize, u: usize| -> Option<(u32, u32)> {
        let (a, b) = (idx.get(t * 3..t * 3 + 3)?, idx.get(u * 3..u * 3 + 3)?);
        let mut common = a.iter().copied().filter(|v| b.contains(v));
        let (x, y) = (common.next()?, common.next()?);
        (x != y && common.next().is_none()).then(|| key(x, y))
    };
    let mut inside = vec![false; n];
    let mut out = Vec::new();
    let mut stack = vec![seed];
    let mut flood = watch.charge("a patch's space");
    inside[seed] = true;
    while let Some(t) = stack.pop() {
        if watch.ticks(1) || flood.at(out.len(), || vec_bytes(&inside) + vec_bytes(&out) + vec_bytes(&stack)) {
            break;
        }
        out.push(t);
        for (k, e) in mesh.adjacency[t].iter().enumerate() {
            let u = e.neighbor;
            let parted = owner.is_some_and(|o| o.get(t) != o.get(u));
            if u >= n || inside[u] || parted || !(e.angle < BEND_MAX) || barriers.is_some_and(|b| b.shut(t, k)) {
                continue;
            }
            if shared(t, u).and_then(|e| on.get(&e)) != Some(&2) {
                continue;
            }
            inside[u] = true;
            stack.push(u);
        }
    }
    watch.check()?;
    out.sort_unstable();
    Ok(out)
}

/// The region's facets as a surface of their own: its corners welded (as the mesh welds them), and each facet's
/// three vertices.
#[derive(Clone)]
struct Region {
    points: Vec<V3>,
    tris: Vec<[u32; 3]>,
}

/// The facets `facets` of `mesh`, each once, those of no area or past the mesh left out, their corners welded to
/// 1e-6 of the diagonal (the mesh's own rule), in the facets' order.
fn region(mesh: &Mesh, facets: &[usize], watch: &Watch) -> Result<Region, Refused> {
    let mut list: Vec<usize> = watch.watched(facets).copied().filter(|&t| t < mesh.count && !mesh.degenerate[t]).collect();
    list.sort_unstable();
    list.dedup();
    let quant = if mesh.diagonal > 0.0 && mesh.diagonal.is_finite() { 1e6 / mesh.diagonal } else { 1e4 };
    let mut ids: HashMap<[i64; 3], u32> = HashMap::default();
    let mut points: Vec<V3> = Vec::new();
    let mut tris: Vec<[u32; 3]> = Vec::new();
    let mut held = watch.charge("a patch's vertices");
    for (i, &t) in watch.watched(list.iter().enumerate()) {
        if held.at(i, || vec_bytes(&list) + map_bytes(&ids) + vec_bytes(&points) + vec_bytes(&tris)) {
            break;
        }
        let corners = [0, 1, 2].map(|k| mesh.corner(t, k));
        let keys = corners.map(|p| [(p[0] * quant + 0.5).floor() as i64, (p[1] * quant + 0.5).floor() as i64, (p[2] * quant + 0.5).floor() as i64]);
        // a facet whose corners weld together has no area: left out, its corners with it
        if keys[0] == keys[1] || keys[1] == keys[2] || keys[0] == keys[2] {
            continue;
        }
        let mut tri = [0u32; 3];
        for k in 0..3 {
            tri[k] = *ids.entry(keys[k]).or_insert_with(|| {
                points.push(corners[k]);
                (points.len() - 1) as u32
            });
        }
        tris.push(tri);
    }
    watch.check()?;
    if tris.is_empty() {
        return Err(Refused::Empty);
    }
    Ok(Region { points, tris })
}

/// The region's shape: its border loops (each as walked along the facets' turn, the outer one first: the longest),
/// and each vertex's angle sum (of its facets' corners there).
struct Shape {
    loops: Vec<Vec<u32>>,
    angles: Vec<f64>,
    /// Each vertex's neighbours with the weights of the mean-value map, as (vertex, neighbour, weight), sorted. A
    /// hole is closed for the map: a vertex at its middle (numbered after the region's own, `fills` of them, with no
    /// point and no parameters of its own) and a facet from each edge of its loop to it, so a vertex on the hole's
    /// border has neighbours all round as an inner one has, and lies where they put it. A hole its middle does not see
    /// all of the outline of is closed by triangles between its own vertices instead (patch/fill.rs), no unknown added.
    weights: Vec<(u32, u32, f64)>,
    fills: usize,
}

/// The facets' corner angle at corner k of `tri`.
fn corner_angle(points: &[V3], tri: [u32; 3], k: usize) -> (f64, f64) {
    corner_of(tri.map(|v| points.get(v as usize).copied().unwrap_or_default()), k)
}

/// The angle at corner k of the triangle `p`, and what the mean-value weight takes of it.
fn corner_of(p: [V3; 3], k: usize) -> (f64, f64) {
    let p = |i: usize| p[i % 3];
    let (a, b) = (sub(p(k + 1), p(k)), sub(p(k + 2), p(k)));
    let c = norm(cross(a, b));
    let d = dot(a, b);
    // the angle, and tan of its half: sin / (1 + cos), times |a| |b|
    (c.atan2(d), c / (norm(a) * norm(b) + d))
}

/// The points a surface is fitted to: the region's vertices, and with a guide drawn over the facets (cut.rs) its
/// `tail`, points on the facets that say where its line runs along the surface and nothing of where the surface lies:
/// each is taken where it falls on the surface fitted last, and only how far that is from its line is measured.
#[derive(Clone, Copy)]
struct Points<'a> {
    own: &'a [V3],
    tail: &'a [V3],
}

impl<'a> Points<'a> {
    fn of(own: &'a [V3]) -> Points<'a> {
        Points { own, tail: &[] }
    }
    fn len(&self) -> usize {
        self.own.len() + self.tail.len()
    }
    fn get(&self, k: usize) -> Option<V3> {
        self.own.get(k).or_else(|| self.tail.get(k - self.own.len())).copied()
    }
}

/// Its edges checked (two facets at most, turned alike), in one piece, its border loops and their turn.
fn shape(r: &Region, watch: &Watch) -> Result<Shape, Refused> {
    let nv = r.points.len();
    let nt = r.tris.len();
    // each edge: how many facets, the first one's way along it (a < b), and its first and second facets
    let mut edges: HashMap<(u32, u32), (u32, bool, u32, u32)> = HashMap::default();
    let mut held = watch.charge("a patch's region edges");
    for (t, tri) in watch.watched(r.tris.iter().enumerate()) {
        if held.at(t, || map_bytes(&edges)) {
            break;
        }
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            let e = edges.entry(key(a, b)).or_insert((0, a < b, t as u32, NONE));
            e.0 += 1;
            if e.0 > 2 || (e.0 == 2 && e.1 == (a < b)) {
                return Err(Refused::Tangled);
            }
            if e.0 == 2 {
                e.3 = t as u32;
            }
        }
    }
    watch.check()?;
    // in one piece: a walk across the inner edges, each to its other facet, reaches every facet
    held.set(map_bytes(&edges) + nt);
    let mut seen = vec![false; nt];
    let mut stack = vec![0usize];
    seen[0] = true;
    let mut reached = 0;
    while let Some(t) = stack.pop() {
        if watch.ticks(1) {
            break;
        }
        reached += 1;
        let tri = r.tris[t];
        for k in 0..3 {
            let Some(&(_, _, f0, f1)) = edges.get(&key(tri[k], tri[(k + 1) % 3])) else { continue };
            let u = if f0 as usize == t { f1 } else { f0 };
            if u != NONE && !seen[u as usize] {
                seen[u as usize] = true;
                stack.push(u as usize);
            }
        }
    }
    watch.check()?;
    if reached < nt {
        return Err(Refused::Apart);
    }
    // the border: each edge of one facet, along the facet's turn; a vertex with two going out touches itself
    let mut next = vec![NONE; nv];
    let mut border = 0usize;
    let mut first = NONE;
    for tri in watch.watched(&r.tris) {
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            if edges.get(&key(a, b)).is_some_and(|e| e.0 == 1) {
                if next[a as usize] != NONE {
                    return Err(Refused::Tangled);
                }
                next[a as usize] = b;
                border += 1;
                if first == NONE {
                    first = a;
                }
            }
        }
    }
    watch.check()?;
    if border == 0 {
        return Err(Refused::Closed);
    }
    // the loops, each from the first of its vertices met in the facets' order
    let mut loops: Vec<Vec<u32>> = Vec::new();
    let mut walked = vec![false; nv];
    let mut walked_edges = 0usize;
    for tri in watch.watched(&r.tris) {
        for &start in tri {
            if next[start as usize] == NONE || walked[start as usize] {
                continue;
            }
            let mut lp = Vec::new();
            let mut v = start;
            loop {
                if watch.ticks(1) {
                    return Err(stopped(watch));
                }
                if walked[v as usize] {
                    // back to its start, or into another loop's vertex: a border touching itself
                    if v != start {
                        return Err(Refused::Tangled);
                    }
                    break;
                }
                walked[v as usize] = true;
                lp.push(v);
                walked_edges += 1;
                let w = next[v as usize];
                if w == NONE {
                    return Err(Refused::Tangled);
                }
                v = w;
            }
            loops.push(lp);
        }
    }
    watch.check()?;
    if walked_edges != border {
        return Err(Refused::Tangled);
    }
    // a disc with holes: V - E + F = 2 - loops, else it has a handle
    let euler = nv as i64 - edges.len() as i64 + nt as i64;
    if euler != 2 - loops.len() as i64 {
        return Err(Refused::Tangled);
    }
    // the outer loop: the longest (the first of equal ones)
    let length = |lp: &Vec<u32>| -> f64 {
        let m = lp.len();
        watch.indices(m).map(|i| norm(sub(r.points[lp[(i + 1) % m] as usize], r.points[lp[i] as usize]))).sum()
    };
    let lengths: Vec<f64> = watch.watched(&loops).map(length).collect();
    watch.check()?;
    let outer = watch.indices(lengths.len()).fold(0, |best, i| if lengths[i] > lengths[best] { i } else { best });
    loops.swap(0, outer);
    // the angle sums, and the mean-value weights: each corner's tan(a / 2) given to both its edges, over the edge's
    // length
    let mut angles = vec![0.0; nv];
    let mut weights: Vec<(u32, u32, f64)> = Vec::new();
    for (t, &tri) in watch.watched(r.tris.iter().enumerate()) {
        if held.at(t, || map_bytes(&edges) + vec_bytes(&weights) + vec_bytes(&angles)) {
            break;
        }
        for k in 0..3 {
            let (angle, half) = corner_angle(&r.points, tri, k);
            let i = tri[k];
            angles[i as usize] += angle;
            for j in [tri[(k + 1) % 3], tri[(k + 2) % 3]] {
                let len = norm(sub(r.points[j as usize], r.points[i as usize]));
                weights.push((i, j, half / len.max(f64::MIN_POSITIVE)));
            }
        }
    }
    watch.check()?;
    // a hole whose loop does not turn round within the surface (pi less the angle sum at each of its vertices, summed:
    // -2 pi round a hole in a plane, 0 round a tube's end) has the surface going round it: under half a turn, refused
    for lp in watch.watched(loops.iter().skip(1)) {
        let turn: f64 = watch.watched(lp).map(|&v| std::f64::consts::PI - angles[v as usize]).sum();
        if turn > -std::f64::consts::PI {
            return Err(Refused::Round);
        }
    }
    watch.check()?;
    // each hole closed for the map (see `Shape::weights`): without it a vertex on a hole's border is the mean of the
    // neighbours on one side of it only, the hole is laid out of shape, and the surface has to undo that (a flat face
    // with holes would be no plane in its parameters). A hole whose middle makes a facet of no area is left open
    let mut fills = 0usize;
    for lp in watch.watched(loops.iter().skip(1)) {
        let m = lp.len();
        let Ok(centre) = u32::try_from(nv + fills) else { break };
        let mut middle = [0.0; 3];
        for &v in watch.watched(lp) {
            middle = add(middle, r.points[v as usize]);
        }
        let middle = scale(middle, 1.0 / m.max(1) as f64);
        let before = weights.len();
        // one the middle does not see all of is closed between its own vertices (patch/fill.rs)
        let outline: Vec<V3> = watch.map(lp, |&v| r.points[v as usize]);
        if held.set(map_bytes(&edges) + vec_bytes(&weights) + vec_bytes(&angles) + 2 * vec_bytes(&outline)) {
            break;
        }
        if let Some(tris) = fill::filled(&outline, middle, watch) {
            let mut sound = true;
            for t in watch.watched(&tris) {
                let p = t.map(|i| outline[i as usize]);
                for k in 0..3 {
                    let half = corner_of(p, k).1;
                    for j in [(k + 1) % 3, (k + 2) % 3] {
                        let w = half / norm(sub(p[j], p[k])).max(f64::MIN_POSITIVE);
                        sound &= w > 0.0 && w.is_finite();
                        weights.push((lp[t[k] as usize], lp[t[j] as usize], w));
                    }
                }
            }
            if sound {
                continue;
            }
            weights.truncate(before);
        }
        let mut sound = m >= 3;
        for i in watch.indices(m) {
            let ends = [lp[i], lp[(i + 1) % m]];
            let tri = [ends[0], ends[1], centre];
            let p = [r.points[ends[0] as usize], r.points[ends[1] as usize], middle];
            for k in 0..3 {
                let half = corner_of(p, k).1;
                for j in [(k + 1) % 3, (k + 2) % 3] {
                    let w = half / norm(sub(p[j], p[k])).max(f64::MIN_POSITIVE);
                    sound &= w > 0.0 && w.is_finite();
                    weights.push((tri[k], tri[j], w));
                }
            }
        }
        if held.set(map_bytes(&edges) + vec_bytes(&weights) + vec_bytes(&angles)) {
            break;
        }
        if sound {
            fills += 1;
        } else {
            weights.truncate(before);
        }
    }
    watch.check()?;
    weights.sort_by_key(|e| (e.0, e.1));
    Ok(Shape { loops, angles, weights, fills })
}

/// The natural map, before its turn: each vertex's parameters, the turn that lays the polygon's longest side along u
/// (0 with no polygon), the outer border's length up to each of its vertices (its last the whole), and its corners
/// (their places along it).
struct Natural {
    uv: Vec<[f64; 2]>,
    turn: f64,
    along: Vec<f64>,
    corners: Vec<usize>,
}

/// The vertices' parameters: the outer border on a convex polygon (its corners, where it turns by the crease angle or
/// more within the surface, on the unit circle at their share of its length; with fewer than three, the circle
/// itself), the others by the mean-value map; turned so the polygon's longest side lies along u.
fn parameters(r: &Region, s: &Shape, steps: usize, watch: &Watch) -> Result<Vec<[f64; 2]>, Refused> {
    let n = natural(r, s, true, steps, watch)?;
    turned(&n.uv, n.turn, watch)
}

/// `uv` turned by `turn` (radians, about the origin). Refused (Unsolved) where a number is not finite.
fn turned(uv: &[[f64; 2]], turn: f64, watch: &Watch) -> Result<Vec<[f64; 2]>, Refused> {
    let (sin, cos) = turn.sin_cos();
    let turned: Vec<[f64; 2]> = watch.map(uv, |p| [p[0] * cos - p[1] * sin, p[0] * sin + p[1] * cos]);
    watch.check()?;
    if !watch.watched(&turned).all(|p| p[0].is_finite() && p[1].is_finite()) || watch.stopped() {
        return Err(Refused::Unsolved);
    }
    Ok(turned)
}

/// The natural map ([`parameters`] before its turn). `found` false: the border's corners are not looked for, so it lies
/// on the circle by its length alone, whatever its shape, and is not turned.
fn natural(r: &Region, s: &Shape, found: bool, steps: usize, watch: &Watch) -> Result<Natural, Refused> {
    use std::f64::consts::{PI, TAU};
    let nv = r.points.len();
    let Some(outer) = s.loops.first() else { return Err(Refused::Closed) };
    let m = outer.len();
    let crease = BEND_MAX.to_radians();
    // the border's length up to each of its vertices
    let mut along = vec![0.0; m + 1];
    for i in watch.indices(m) {
        along[i + 1] = along[i] + norm(sub(r.points[outer[(i + 1) % m] as usize], r.points[outer[i] as usize]));
    }
    let total = along[m];
    watch.check()?;
    if !(total > 0.0 && total.is_finite()) {
        return Err(Refused::Tangled);
    }
    let corners: Vec<usize> = watch.indices(m).filter(|&i| found && PI - s.angles[outer[i] as usize] >= crease).collect();
    let mut uv = vec![[f64::NAN; 2]; nv];
    let on_circle = |a: f64| [(TAU * a).cos(), (TAU * a).sin()];
    let mut turn = 0.0;
    if corners.len() >= 3 {
        let c = corners.len();
        let mut longest = (f64::NEG_INFINITY, 0.0);
        for k in watch.indices(c) {
            let (i0, i1) = (corners[k], corners[(k + 1) % c]);
            let (s0, s1) = (along[i0], if i1 > i0 { along[i1] } else { along[i1] + total });
            let (p0, p1) = (on_circle(s0 / total), on_circle(s1 / total));
            let side = [p1[0] - p0[0], p1[1] - p0[1]];
            let len = side[0].hypot(side[1]);
            if len > longest.0 {
                longest = (len, side[1].atan2(side[0]));
            }
            // the side's vertices by their share of its length
            let count = (i1 + m - i0) % m;
            let count = if count == 0 { m } else { count };
            for j in watch.indices(count) {
                let i = (i0 + j) % m;
                let si = if i >= i0 { along[i] } else { along[i] + total };
                let f = if s1 > s0 { (si - s0) / (s1 - s0) } else { 0.0 };
                uv[outer[i] as usize] = [p0[0] + f * side[0], p0[1] + f * side[1]];
            }
        }
        turn = -longest.1;
    } else {
        for i in watch.indices(m) {
            uv[outer[i] as usize] = on_circle(along[i] / total);
        }
    }
    watch.check()?;
    // the unknowns: every vertex off the outer border, and the middles of the holes
    let mut unknown = vec![NONE; nv + s.fills];
    let mut free: Vec<u32> = Vec::new();
    for v in watch.indices(nv + s.fills) {
        if uv.get(v).is_none_or(|p| p[0].is_nan()) {
            unknown[v] = free.len() as u32;
            free.push(v as u32);
        }
    }
    watch.check()?;
    if !free.is_empty() {
        let solved = solve_mean_value(s, &uv, &unknown, free.len(), steps, watch)?;
        for (k, &v) in watch.watched(free.iter().enumerate()) {
            if let Some(p) = uv.get_mut(v as usize) {
                *p = solved[k];
            }
        }
        watch.check()?;
    }
    Ok(Natural { uv, turn, along, corners })
}

/// The rows of the mean-value system over the unknowns: x_i less the weighted mean of its unknown neighbours, on
/// the left; the weighted mean of its known ones, on the right (both ways).
struct Rows {
    start: Vec<usize>,
    col: Vec<u32>,
    val: Vec<f64>,
    rhs: [Vec<f64>; 2],
}

impl Rows {
    /// out = A x (each row: x_i less its weights times its neighbours').
    fn times(&self, x: &[f64], out: &mut [f64], watch: &Watch) {
        for span in watch.spans(x.len()) {
            for i in span {
                let mut s = x[i];
                let (from, to) = (self.start[i], self.start[i + 1]);
                // a vertex of many neighbours (an apex) counts them
                if to - from > ASK_EVERY && watch.ticks(to - from) {
                    return;
                }
                for k in from..to {
                    s -= self.val[k] * x[self.col[k] as usize];
                }
                out[i] = s;
            }
        }
    }
}

fn dot_n(a: &[f64], b: &[f64], watch: &Watch) -> f64 {
    let mut s = 0.0;
    for span in watch.spans(a.len()) {
        for i in span {
            s += a[i] * b[i];
        }
    }
    s
}

/// The mean-value map's unknowns solved, each way, by BiCGSTAB (the system is not symmetric: a vertex's weight for
/// its neighbour is not the neighbour's for it), from the mean of the border.
fn solve_mean_value(s: &Shape, uv: &[[f64; 2]], unknown: &[u32], n: usize, steps: usize, watch: &Watch) -> Result<Vec<[f64; 2]>, Refused> {
    let mut held = watch.charge("a patch's parameterisation");
    // the rows: each vertex's weights summed per neighbour (sorted, so each neighbour's run together), normalised
    let mut rows = Rows { start: vec![0; n + 1], col: Vec::new(), val: Vec::new(), rhs: [vec![0.0; n], vec![0.0; n]] };
    let w = &s.weights;
    let mut at = 0usize;
    for span in watch.spans(w.len()) {
        if held.set(vec_bytes(&rows.col) + vec_bytes(&rows.val) + 4 * n * 8) {
            break;
        }
        // a span's start may fall inside a vertex's run: the runs are read whole from `at`
        while at < span.end {
            let i = w[at].0;
            let end = at + w[at..].partition_point(|e| e.0 == i);
            let sum: f64 = w[at..end].iter().map(|e| e.2).sum();
            let row = unknown.get(i as usize).copied().unwrap_or(NONE);
            if row != NONE && sum > 0.0 && sum.is_finite() {
                let r = row as usize;
                let mut k = at;
                while k < end {
                    let j = w[k].1;
                    let kend = k + w[k..end].partition_point(|e| e.1 == j);
                    let wj: f64 = w[k..kend].iter().map(|e| e.2).sum::<f64>() / sum;
                    match unknown.get(j as usize).copied().unwrap_or(NONE) {
                        NONE => {
                            let p = uv.get(j as usize).copied().unwrap_or([0.0; 2]);
                            rows.rhs[0][r] += wj * p[0];
                            rows.rhs[1][r] += wj * p[1];
                        }
                        c => {
                            rows.col.push(c);
                            rows.val.push(wj);
                        }
                    }
                    k = kend;
                }
                rows.start[r + 1] = rows.col.len();
            } else if row != NONE {
                return Err(Refused::Unsolved);
            }
            at = end;
        }
    }
    watch.check()?;
    // the rows' starts: a row with no unknown neighbours keeps the one before's end
    for r in watch.indices(n) {
        rows.start[r + 1] = rows.start[r + 1].max(rows.start[r]);
    }
    watch.check()?;
    let mut out = vec![[0.0; 2]; n];
    held.set(vec_bytes(&rows.col) + vec_bytes(&rows.val) + (4 + 8 * 2) * n * 8);
    watch.check()?;
    for way in 0..2 {
        let b = &rows.rhs[way];
        let x = bicgstab(&rows, b, steps, watch)?;
        for (k, o) in watch.watched(out.iter_mut().enumerate()) {
            o[way] = x[k];
        }
    }
    watch.check()?;
    Ok(out)
}

/// x with A x = b by BiCGSTAB (H. A. van der Vorst, 1992), from b (each row's known part: near the answer for a
/// vertex by the border), restarted where it breaks down; within `steps` steps, else Unsolved.
fn bicgstab(a: &Rows, b: &[f64], steps: usize, watch: &Watch) -> Result<Vec<f64>, Refused> {
    let n = b.len();
    let norm_b = dot_n(b, b, watch).sqrt();
    let goal = SOLVED * norm_b.max(f64::MIN_POSITIVE);
    let mut x = b.to_vec();
    let mut r = vec![0.0; n];
    let (mut p, mut v, mut sv, mut t) = (vec![0.0; n], vec![0.0; n], vec![0.0; n], vec![0.0; n]);
    let residual = |x: &[f64], r: &mut Vec<f64>| {
        a.times(x, r, watch);
        for span in watch.spans(n) {
            for i in span {
                r[i] = b[i] - r[i];
            }
        }
    };
    residual(&x, &mut r);
    let mut r0 = r.clone();
    let (mut rho, mut alpha, mut omega): (f64, f64, f64) = (1.0, 1.0, 1.0);
    for _ in 0..steps {
        if watch.stopped() {
            break;
        }
        if dot_n(&r, &r, watch).sqrt() <= goal {
            return Ok(x);
        }
        let rho_next = dot_n(&r0, &r, watch);
        if !(rho_next.abs() > 1e-300) || !(omega.abs() > 1e-300) || !(rho.abs() > 1e-300) {
            // broken down: begin again from here
            residual(&x, &mut r);
            r0.clone_from(&r);
            p.fill(0.0);
            v.fill(0.0);
            (rho, alpha, omega) = (1.0, 1.0, 1.0);
            if !(dot_n(&r0, &r, watch) > 0.0) {
                break;
            }
            continue;
        }
        let beta = (rho_next / rho) * (alpha / omega);
        rho = rho_next;
        for span in watch.spans(n) {
            for i in span {
                p[i] = r[i] + beta * (p[i] - omega * v[i]);
            }
        }
        a.times(&p, &mut v, watch);
        let r0v = dot_n(&r0, &v, watch);
        if !(r0v.abs() > 1e-300) {
            // broken down: the next step begins again
            rho = 0.0;
            continue;
        }
        alpha = rho / r0v;
        for span in watch.spans(n) {
            for i in span {
                sv[i] = r[i] - alpha * v[i];
            }
        }
        a.times(&sv, &mut t, watch);
        let tt = dot_n(&t, &t, watch);
        omega = if tt > 0.0 { dot_n(&t, &sv, watch) / tt } else { 0.0 };
        for span in watch.spans(n) {
            for i in span {
                x[i] += alpha * p[i] + omega * sv[i];
                r[i] = sv[i] - omega * t[i];
            }
        }
        if !omega.is_finite() || !alpha.is_finite() {
            return Err(Refused::Unsolved);
        }
    }
    watch.check()?;
    // the steps run out: one last look
    if dot_n(&r, &r, watch).sqrt() <= goal { Ok(x) } else { Err(Refused::Unsolved) }
}

/// Clamped knots of degree DEGREE from `lo` to `hi` with `inner` between.
fn clamped(lo: f64, hi: f64, inner: &[f64]) -> Vec<f64> {
    let mut k = vec![lo; DEGREE + 1];
    k.extend_from_slice(inner);
    k.extend(std::iter::repeat_n(hi, DEGREE + 1));
    k
}

/// The 4-point Gauss-Legendre rule on [-1, 1]: exact for the fairing's integrands (degree 6 at most each way).
const GAUSS: [(f64, f64); 4] = [
    (-0.861_136_311_594_052_6, 0.347_854_845_137_453_9),
    (-0.339_981_043_584_856_3, 0.652_145_154_862_546_1),
    (0.339_981_043_584_856_3, 0.652_145_154_862_546_1),
    (0.861_136_311_594_052_6, 0.347_854_845_137_453_9),
];

/// A symmetric banded matrix, its lower band stored row by row (`band` + 1 entries a row: column r - band to r).
struct Banded {
    n: usize,
    band: usize,
    a: Vec<f64>,
}

impl Banded {
    fn add(&mut self, r: usize, c: usize, v: f64) {
        let (r, c) = if r >= c { (r, c) } else { (c, r) };
        if r - c <= self.band
            && let Some(e) = self.a.get_mut(r * (self.band + 1) + self.band + c - r)
        {
            *e += v;
        }
    }

    fn get(&self, r: usize, c: usize) -> f64 {
        self.a.get(r * (self.band + 1) + self.band + c - r).copied().unwrap_or(0.0)
    }

    fn diagonal_sum(&self, watch: &Watch) -> f64 {
        watch.indices(self.n).map(|i| self.get(i, i)).sum()
    }

    /// Cholesky's factor in place (L, lower). False for a pivot not positive beside the diagonal it came from (the
    /// matrix not positive definite, as far as its numbers tell), or once the watch stopped.
    fn factor(&mut self, watch: &Watch) -> bool {
        let (n, bw) = (self.n, self.band);
        for j in 0..n {
            if watch.ticks((bw + 1) * (bw + 1)) {
                return false;
            }
            let from = j.saturating_sub(bw);
            let given = self.get(j, j);
            let mut d = given;
            for k in from..j {
                let l = self.get(j, k);
                d -= l * l;
            }
            if !(d > 1e-13 * given.abs() && d.is_finite()) {
                return false;
            }
            let d = d.sqrt();
            self.a[j * (bw + 1) + bw] = d;
            for i in j + 1..n.min(j + bw + 1) {
                let mut s = self.get(i, j);
                for k in i.saturating_sub(bw)..j {
                    s -= self.get(i, k) * self.get(j, k);
                }
                self.a[i * (bw + 1) + bw + j - i] = s / d;
            }
        }
        true
    }

    /// x with L L^T x = b, the factor made.
    #[allow(clippy::needless_range_loop)] // the factor's rows and the vector, indexed together
    fn solve(&self, b: &mut [f64], watch: &Watch) -> bool {
        let (n, bw) = (self.n, self.band);
        for i in 0..n {
            if watch.ticks(bw + 1) {
                return false;
            }
            let mut s = b[i];
            for k in i.saturating_sub(bw)..i {
                s -= self.get(i, k) * b[k];
            }
            b[i] = s / self.get(i, i);
        }
        for i in (0..n).rev() {
            if watch.ticks(bw + 1) {
                return false;
            }
            let mut s = b[i];
            for k in i + 1..n.min(i + bw + 1) {
                s -= self.get(k, i) * b[k];
            }
            b[i] = s / self.get(i, i);
        }
        true
    }
}

/// The net fitted to the points `x` at parameters `uv` on these knots: least squares, and `fairing` ([`FAIR`]) of
/// thin-plate fairing, its matrix `fair` made on the same knots ([`fairing_of`]). None for a system not positive definite
/// (Unsolved), or once stopped.
#[allow(clippy::needless_range_loop)] // the two ways' basis rows and the net's numbers, indexed together
fn fit_net(knots: &[Vec<f64>; 2], uv: &[[f64; 2]], x: Points, fair: &Banded, fairing: f64, watch: &Watch) -> Result<Vec<V3>, Refused> {
    let count = [knots[0].len() - DEGREE - 1, knots[1].len() - DEGREE - 1];
    // the unknowns numbered along the way with fewer first, so the band is narrowest
    let inner_v = count[1] <= count[0];
    let number = |i: usize, j: usize| if inner_v { i * count[1] + j } else { j * count[0] + i };
    let n = count[0] * count[1];
    let band = DEGREE * count[if inner_v { 1 } else { 0 }] + DEGREE;
    let mut held = watch.charge("a patch's system");
    let mut data = Banded { n, band, a: Vec::new() };
    if held.set(n.saturating_mul(band + 1).saturating_mul(8) + n * 3 * 8) {
        watch.check()?;
    }
    data.a = vec![0.0; n * (band + 1)];
    let mut rhs = vec![[0.0; 3]; n];
    for (k, p) in watch.watched(uv.iter().enumerate()) {
        let (fu, nu) = basis(&knots[0], DEGREE, count[0], p[0]);
        let (fv, nv) = basis(&knots[1], DEGREE, count[1], p[1]);
        let Some(q) = x.get(k) else { continue };
        let mut at = [(0usize, 0.0); 16];
        for a in 0..=DEGREE {
            for b in 0..=DEGREE {
                at[a * 4 + b] = (number(fu + a, fv + b), nu[a] * nv[b]);
            }
        }
        for (r, wr) in at {
            for (c, wc) in at {
                if c <= r {
                    data.add(r, c, wr * wc);
                }
            }
            rhs[r] = add(rhs[r], scale(q, wr));
        }
    }
    watch.check()?;
    let (td, tf) = (data.diagonal_sum(watch), fair.diagonal_sum(watch));
    let lambda = if tf > 0.0 && td > 0.0 { fairing * td / tf } else { 0.0 };
    for span in watch.spans(data.a.len()) {
        for i in span {
            data.a[i] += lambda * fair.a[i];
        }
    }
    watch.check()?;
    if !data.factor(watch) {
        watch.check()?;
        return Err(Refused::Unsolved);
    }
    let mut control = vec![[0.0; 3]; n];
    let mut b = vec![0.0; n];
    for d in 0..3 {
        for i in watch.indices(n) {
            b[i] = rhs[i][d];
        }
        if !data.solve(&mut b, watch) {
            watch.check()?;
            return Err(Refused::Unsolved);
        }
        for k in watch.indices(n) {
            control[k][d] = b[number(k / count[1], k % count[1])];
        }
    }
    watch.check()?;
    if !watch.watched(&control).all(|&p| finite3(p)) {
        return Err(Refused::Unsolved);
    }
    Ok(control)
}

/// The thin plate's matrix on these knots ([`fit_net`]'s `fair`), counted while it is kept. The knots alone make it, not
/// the points, so the fits of one net's corrections share it. Its unknowns are numbered as [`fit_net`]'s. One way left
/// free by the data (`free`: fewer rows of facets across it than a cubic has control points), it keeps the bend along
/// that way and the twist and leaves out the bend along the other, so between the rows the surface runs straight along
/// the free way, as the facets do, and the curve the rows draw along the other way is the data's (the thin plate would
/// flatten it, the rows being far apart).
#[allow(clippy::needless_range_loop)] // the two ways' basis rows and the net's numbers, indexed together
fn fairing_of<'w, 'a>(knots: &[Vec<f64>; 2], free: [bool; 2], watch: &'w Watch<'a>) -> Result<(Banded, Charge<'w, 'a>), Refused> {
    let count = [knots[0].len() - DEGREE - 1, knots[1].len() - DEGREE - 1];
    let inner_v = count[1] <= count[0];
    let number = |i: usize, j: usize| if inner_v { i * count[1] + j } else { j * count[0] + i };
    let n = count[0] * count[1];
    let band = DEGREE * count[if inner_v { 1 } else { 0 }] + DEGREE;
    let mut held = watch.charge("a patch's fairing");
    if held.set(n.saturating_mul(band + 1).saturating_mul(8)) {
        watch.check()?;
    }
    let mut fair = Banded { n, band, a: vec![0.0; n * (band + 1)] };
    // the fairing: the integral of |Suu|^2 + 2 |Suv|^2 + |Svv|^2 over the domain, span by span (with one way free, not
    // the other way's bend)
    let spans = [count[0] - DEGREE, count[1] - DEGREE];
    let terms = match free {
        [true, false] => [1.0, 2.0, 0.0],
        [false, true] => [0.0, 2.0, 1.0],
        _ => [1.0, 2.0, 1.0],
    };
    for s in watch.indices(spans[0] * spans[1]) {
        let (su, sv) = (s / spans[1] + DEGREE, s % spans[1] + DEGREE);
        let ([u0, u1], [v0, v1]) = ([knots[0][su], knots[0][su + 1]], [knots[1][sv], knots[1][sv + 1]]);
        if !(u1 > u0 && v1 > v0) {
            continue;
        }
        for (gu, wu) in GAUSS {
            let u = 0.5 * (u0 + u1) + 0.5 * (u1 - u0) * gu;
            let (fu, du) = ders(&knots[0], DEGREE, count[0], u);
            for (gv, wv) in GAUSS {
                let v = 0.5 * (v0 + v1) + 0.5 * (v1 - v0) * gv;
                let (fv, dv) = ders(&knots[1], DEGREE, count[1], v);
                let w = wu * wv * 0.25 * (u1 - u0) * (v1 - v0);
                let mut at = [(0usize, [0.0; 3]); 16];
                for a in 0..=DEGREE {
                    for b in 0..=DEGREE {
                        at[a * 4 + b] = (number(fu + a, fv + b), [du[2][a] * dv[0][b], du[1][a] * dv[1][b], du[0][a] * dv[2][b]]);
                    }
                }
                for (r, er) in at {
                    for (c, ec) in at {
                        if c <= r {
                            fair.add(r, c, w * (terms[0] * er[0] * ec[0] + terms[1] * er[1] * ec[1] + terms[2] * er[2] * ec[2]));
                        }
                    }
                }
            }
        }
    }
    watch.check()?;
    Ok((fair, held))
}

/// Each vertex's foot on the surface from its parameters: the distances and the feet's parameters (held within the
/// domain; along a way `held`, where the net has as many control points as the facets have rows across it, each
/// vertex's own parameter kept: the surface along it is the fit's choice there, not the data's, and its feet would
/// move the vertices by the fit's error, not toward where they belong). With guides (`lines`; none: none), each
/// guide's level is then set ([`guides::held_on`]) and its vertices' feet are on its iso-parameter line at that
/// level: the levels too, and where the points' tail falls on the surface ([`Points`]).
fn measure(s: &Nurbs, x: Points, uv: &[[f64; 2]], held: [bool; 2], lines: &[guides::Line], watch: &Watch) -> Result<Measured, Refused> {
    let dom = s.domain();
    let mut d = Vec::with_capacity(x.len());
    let mut feet = Vec::with_capacity(x.len());
    let mut tail = Vec::with_capacity(x.tail.len());
    for (k, &q) in watch.watched(x.own.iter().chain(x.tail).enumerate()) {
        let here = uv.get(k).copied().unwrap_or([0.0; 2]);
        let f = s.nearest(q, Some(here));
        let (dist, at) = f.map_or((f64::INFINITY, here), |f| (f.distance.abs(), f.uv));
        d.push(dist);
        let at = [0, 1].map(|w| if held[w] { here[w] } else { at[w] });
        feet.push([at[0].clamp(dom[0][0], dom[0][1]), at[1].clamp(dom[1][0], dom[1][1])]);
        if k >= x.own.len() {
            tail.push(if dist.is_finite() { s.point(f.map_or(here, |f| f.uv)) } else { q });
        }
    }
    watch.check()?;
    if lines.is_empty() {
        return Ok((d, feet, Vec::new(), tail));
    }
    let levels = guides::held_on(s, Points { own: x.own, tail: &tail }, lines, &mut d, &mut feet, watch)?;
    Ok((d, feet, levels, tail))
}

/// What [`measure`] gives: the distances, the feet's parameters, the guides' levels, the points' tail on the surface.
type Measured = (Vec<f64>, Vec<[f64; 2]>, Vec<f64>, Vec<V3>);

fn worst_of(d: &[f64], watch: &Watch) -> (f64, usize) {
    watch.watched(d.iter()).enumerate().fold((0.0, 0), |(w, i), (k, &v)| if v > w || v.is_nan() { (v, k) } else { (w, i) })
}

/// The surface on `knots` fitted to the points at `uv`, then its parameters corrected (each moved to its foot and
/// fitted again, the guides `lines` held as [`measure`] holds them) while the worst distance falls and is past `tol`:
/// the surface, the distances, the parameters and the guides' levels. Under `fairing` ([`FAIR`]).
#[allow(clippy::too_many_arguments, reason = "the fit's arguments and its fairing")]
fn fit_corrected(
    knots: &[Vec<f64>; 2],
    x: Points,
    rows: [f64; 2],
    uv: &[[f64; 2]],
    lines: &[guides::Line],
    tol: f64,
    fairing: f64,
    watch: &Watch,
) -> Result<Corrected, Refused> {
    let count = [knots[0].len() - DEGREE - 1, knots[1].len() - DEGREE - 1];
    let free = rows.map(|r| r < (DEGREE + 1) as f64);
    let held = [0, 1].map(|k| count[k] as f64 >= rows[k]);
    let (fair, _fair_held) = fairing_of(knots, free, watch)?;
    let make = |uv: &[[f64; 2]], x: Points| -> Result<Nurbs, Refused> {
        let control = fit_net(knots, uv, x, &fair, fairing, watch)?;
        Nurbs::new([DEGREE; 2], count, control, knots.clone(), watch).ok_or_else(|| match watch.check() {
            Err(e) => Refused::Stopped(e),
            Ok(()) => Refused::Unsolved,
        })
    };
    let mut s = make(uv, x)?;
    let (mut d, mut feet, mut levels, mut tail) = measure(&s, x, uv, held, lines, watch)?;
    // with no tolerance to come within (a fit tightened), the few corrections of a fit without guides
    for _ in 0..if lines.is_empty() || !(tol > 0.0) { CORRECTIONS } else { GUIDED_CORRECTIONS } {
        let worst = worst_of(&d, watch).0;
        if worst.is_nan() {
            return Err(Refused::Unsolved);
        }
        if worst <= tol {
            break;
        }
        let s2 = make(&feet, Points { own: x.own, tail: &tail })?;
        let (d2, feet2, levels2, tail2) = measure(&s2, x, &feet, held, lines, watch)?;
        if !(worst_of(&d2, watch).0 < worst) {
            break;
        }
        (s, d, feet, levels, tail) = (s2, d2, feet2, levels2, tail2);
    }
    Ok((s, d, feet, levels))
}

/// A surface corrected: it, each vertex's distance and parameters, and each guide's level.
type Corrected = (Nurbs, Vec<f64>, Vec<[f64; 2]>, Vec<f64>);

/// One surface fitted to the facets `facets` of `mesh` (section 5 of RFC 0005): their corners welded, laid flat by
/// the mean-value map, and the coarsest bicubic net found that holds every vertex within `tol` (from one span each
/// way, the spans holding a vertex farther out halved each time), then made as tight as that net holds the vertices
/// (`tightened`) and its net evened (patch/even.rs), its normal turned the way the facets face.
///
/// # Errors
/// What [`Refused`] says, with `Refused::Stopped` once the watch stopped.
pub fn fit(mesh: &Mesh, facets: &[usize], tol: f64, watch: &Watch) -> Result<Patch, Refused> {
    fit_stepped(mesh, facets, tol, false, true, SOLVER_STEPS, MAX_UNKNOWNS, watch)
}

/// [`fit`] without the last of it, the net tightened and evened: whether one surface holds the facets, for a caller that
/// asks it of many sets of them and fits the one it keeps again. On a net of `most` control points at the most.
pub(super) fn held(mesh: &Mesh, facets: &[usize], tol: f64, most: usize, watch: &Watch) -> Result<Patch, Refused> {
    fit_stepped(mesh, facets, tol, false, false, SOLVER_STEPS, most.min(MAX_UNKNOWNS), watch)
}

/// [`fit`] on a net of `most` control points at the most, refused where that many do not hold the facets.
pub(super) fn fit_within(mesh: &Mesh, facets: &[usize], tol: f64, most: usize, watch: &Watch) -> Result<Patch, Refused> {
    fit_stepped(mesh, facets, tol, false, true, SOLVER_STEPS, most.min(MAX_UNKNOWNS), watch)
}

/// The most unknowns a fit of `vertices` may take, and whether that is `most` (rather than half the vertices, and at
/// least one span each way).
fn cap(vertices: usize, most: usize) -> (usize, bool) {
    let own = (vertices / 2).max((DEGREE + 1) * (DEGREE + 1));
    if own > most { (most, true) } else { (own, false) }
}

/// The region and its shape counted while they are fitted, with the parameters, their feet and the distances (two of
/// each kept at once while corrected).
fn region_held<'w, 'a>(r: &Region, s: &Shape, watch: &'w Watch<'a>) -> Result<Charge<'w, 'a>, Refused> {
    let mut kept = watch.charge("a patch's region");
    let loops: usize = watch.watched(&s.loops).map(vec_bytes).sum();
    let per_vertex = 2 * (2 * size_of::<[f64; 2]>() + size_of::<f64>());
    if kept.set(vec_bytes(&r.points) + vec_bytes(&r.tris) + loops + vec_bytes(&s.angles) + vec_bytes(&s.weights) + per_vertex * r.points.len()) {
        watch.check()?;
    }
    Ok(kept)
}

/// [`fit`], made as tight as its net holds the vertices or not (`tight`), its solver's steps and its cap given; with
/// `near`, the finest net reached where none holds the vertices within `tol` ([`halved`]).
#[allow(clippy::too_many_arguments, reason = "the fit's arguments and the solver's bounds, for the tests to set")]
pub(super) fn fit_stepped(
    mesh: &Mesh,
    facets: &[usize],
    tol: f64,
    near: bool,
    tight: bool,
    steps: usize,
    most: usize,
    watch: &Watch,
) -> Result<Patch, Refused> {
    if !(tol > 0.0 && tol.is_finite()) {
        return Err(Refused::NoTolerance);
    }
    let r = region(mesh, facets, watch)?;
    let s = shape(&r, watch)?;
    let _kept = region_held(&r, &s, watch)?;
    let uv = parameters(&r, &s, steps, watch)?;
    let (cap, whole) = cap(r.points.len(), most);
    let f = halved(Points::of(&r.points), &r.tris, uv, &[], tol, near, cap, whole, watch)?;
    let f = if tight {
        tightened(Points::of(&r.points), &r.tris, &[], f, watch).and_then(|f| even::evened(Points::of(&r.points), &[], f, tol, watch))?
    } else {
        f
    };
    finished(f.surface, &r, &f.d, &f.uv, f.worst, f.at, watch).map(|(p, _)| p)
}

/// What the fit's halvings end with: the surface, each vertex's distance and parameters, the worst and its vertex, the
/// guides' levels.
struct Fitted {
    surface: Nurbs,
    d: Vec<f64>,
    uv: Vec<[f64; 2]>,
    worst: f64,
    at: usize,
    /// Each guide's level (none without guides).
    levels: Vec<f64>,
    /// The net's knots, and the rows of facets across each way ([`rows_of`]): what the fit is tightened with.
    knots: [Vec<f64>; 2],
    rows: [f64; 2],
}

/// The domain: the parameters' box and a margin each way. Refused (Unsolved) for a box of no width.
fn domain_of(uv: &[[f64; 2]], watch: &Watch) -> Result<([f64; 2], [f64; 2]), Refused> {
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for p in watch.watched(uv) {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    watch.check()?;
    for k in 0..2 {
        let m = MARGIN * (hi[k] - lo[k]);
        if !(m > 0.0 && m.is_finite()) {
            return Err(Refused::Unsolved);
        }
        lo[k] -= m;
        hi[k] += m;
    }
    Ok((lo, hi))
}

/// How many rows of facets' corners lie across each way of the map `uv`: one more than the facets `tris` crossing it,
/// the parameters' extent along it over the facets' (the median of each facet's extent along it). A cubic along a way
/// has as many control points as it needs rows of data to set them (Schoenberg and Whitney): with no more rows than
/// control points the data do not decide the surface along that way.
fn rows_of(uv: &[[f64; 2]], tris: &[[u32; 3]], watch: &Watch) -> Result<[f64; 2], Refused> {
    let mut held = watch.charge("a patch's rows");
    let mut out = [f64::INFINITY; 2];
    for (k, o) in out.iter_mut().enumerate() {
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for p in watch.watched(uv) {
            lo = lo.min(p[k]);
            hi = hi.max(p[k]);
        }
        let mut extent: Vec<f64> = watch.map(tris, |t| {
            let c = t.map(|v| uv.get(v as usize).map_or(0.0, |p| p[k]));
            c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
        });
        if held.set(vec_bytes(&extent)) {
            break;
        }
        extent.sort_unstable_by(|a, b| cmp_f64(*a, *b));
        let h = extent.get(extent.len() / 2).copied().unwrap_or(0.0);
        if h > 0.0 && hi > lo {
            *o = 1.0 + (hi - lo) / h;
        }
    }
    watch.check()?;
    Ok(out)
}

/// How far the surface `s` lies from the surface `base` of the same knots between the facets' corners, at the most:
/// the two surfaces' points at the same parameters, under each facet of `tris`' middle (the mean of its corners'
/// parameters `uv`), the farthest apart. No point is looked for: a point of `base` is no farther from `s` than from
/// `s`'s point at its own parameters.
fn moved(base: &Nurbs, s: &Nurbs, tris: &[[u32; 3]], uv: &[[f64; 2]], watch: &Watch) -> f64 {
    let mut worst = 0.0_f64;
    for t in watch.watched(tris) {
        let c = t.map(|v| uv.get(v as usize).copied().unwrap_or([0.0; 2]));
        let at = [0, 1].map(|k| (c[0][k] + c[1][k] + c[2][k]) / 3.0);
        worst = worst.max(norm(sub(s.point(at), base.point(at))));
    }
    worst
}

/// The fit `f` of the points `x` made as tight as its net holds them: its parameters corrected on (each moved to its
/// foot and fitted again, [`fit_corrected`] with no tolerance to stop at) while the worst distance falls by more than
/// [`GAIN`] of itself, [`TIGHTENINGS`] times at the most. The net is the same. Between the vertices the surface may
/// move no farther from the fit given than that fit's vertices lay from it ([`moved`], at the middles of the facets
/// `tris`): nearer the vertices by waving between them is no gain. A correction that fails, brings no point nearer or
/// moves the surface farther than that leaves the fit as it was before it.
fn tightened(x: Points, tris: &[[u32; 3]], lines: &[guides::Line], mut f: Fitted, watch: &Watch) -> Result<Fitted, Refused> {
    let first = f.worst;
    let mut base: Option<Nurbs> = None;
    for _ in 0..TIGHTENINGS {
        let (surface, d, uv, levels) = match fit_corrected(&f.knots, x, f.rows, &f.uv, lines, 0.0, FAIR, watch) {
            Ok(c) => c,
            Err(Refused::Stopped(e)) => return Err(Refused::Stopped(e)),
            Err(_) => break,
        };
        let (worst, at) = worst_of(&d, watch);
        watch.check()?;
        if !(worst < f.worst) {
            break;
        }
        let from = base.get_or_insert_with(|| f.surface.clone());
        let far = moved(from, &surface, tris, &uv, watch);
        watch.check()?;
        if !(far <= first) {
            break;
        }
        let enough = worst > (1.0 - GAIN) * f.worst;
        f = Fitted { surface, d, uv, worst, at, levels, knots: f.knots, rows: f.rows };
        if enough {
            break;
        }
    }
    Ok(f)
}

/// The coarsest net that holds the points `x` within `tol` at parameters `uv` (corrected as it goes, the guides
/// `lines` held: none, none), from one span each way (each curvature break's level a double knot from the start), the
/// spans holding a point farther out halved each time, under the cap, and along each way under the rows of the
/// facets `tris` across it ([`rows_of`]): a span is halved along a way only while the net keeps fewer control points
/// along it than there are rows (the spans whose vertices lie farthest out first). Where no finer net is allowed and
/// the points are not held, refused as loose, or (`near`) the finest net reached is the answer, its worst past `tol`.
fn halved(
    x: Points,
    tris: &[[u32; 3]],
    mut uv: Vec<[f64; 2]>,
    lines: &[guides::Line],
    tol: f64,
    near: bool,
    cap: usize,
    whole: bool,
    watch: &Watch,
) -> Result<Fitted, Refused> {
    let (lo, hi) = domain_of(&uv, watch)?;
    let rows = rows_of(&uv, tris, watch)?;
    // a cubic's inner knot may repeat up to three times; twice is C1, the curvature free to jump (breaks at one
    // level, as the two pieces of a line, make one double knot)
    let mut levels: [Vec<f64>; 2] = [Vec::new(), Vec::new()];
    for (k, level) in lines.iter().filter_map(|l| l.start()) {
        if level > lo[k] && level < hi[k] {
            levels[k].push(level);
        }
    }
    let mut inner = levels.map(|mut l| {
        l.sort_unstable_by(|a, b| cmp_f64(*a, *b));
        l.dedup();
        l.iter().flat_map(|&v| [v, v]).collect::<Vec<f64>>()
    });
    for _ in 0..=MAX_HALVINGS {
        let knots = [clamped(lo[0], hi[0], &inner[0]), clamped(lo[1], hi[1], &inner[1])];
        let net = [inner[0].len() + DEGREE + 1, inner[1].len() + DEGREE + 1];
        let (surface, d, feet, levels) = fit_corrected(&knots, x, rows, &uv, lines, tol, FAIR, watch)?;
        uv = feet;
        let (worst, at) = worst_of(&d, watch);
        if worst <= tol {
            return Ok(Fitted { surface, d, uv, worst, at, levels, knots, rows });
        }
        // the spans holding a vertex farther than the tolerance, halved along the way the surface bends most there
        // (its second derivative along each way times the span's width squared: how far a span's chord leaves it);
        // along both where they bend alike
        let breaks = [surface.breaks(0, watch), surface.breaks(1, watch)];
        let spans = [breaks[0].len().saturating_sub(1), breaks[1].len().saturating_sub(1)];
        // each span's farthest vertex past the tolerance (0: none)
        let mut marked = [vec![0.0; spans[0]], vec![0.0; spans[1]]];
        for (i, &di) in watch.watched(d.iter().enumerate()) {
            if !(di <= tol) {
                let p = uv[i];
                let span = [0, 1].map(|k| breaks[k].partition_point(|&b| b <= p[k]).saturating_sub(1).min(spans[k].saturating_sub(1)));
                let width = [0, 1].map(|k| breaks[k].get(span[k] + 1).zip(breaks[k].get(span[k])).map_or(0.0, |(b, a)| b - a));
                let dv = surface.derivs(p);
                let bend = [norm(dv.duu) * width[0] * width[0], norm(dv.dvv) * width[1] * width[1]];
                let most = bend[0].max(bend[1]);
                for k in 0..2 {
                    if !(bend[k] < BOTH * most)
                        && let Some(m) = marked[k].get_mut(span[k])
                    {
                        *m = f64::max(*m, di - tol);
                    }
                }
            }
        }
        for k in 0..2 {
            // the most control points the rows across this way leave room for: one fewer than the rows
            let room = (rows[k] - 1.0 - net[k] as f64).floor().max(0.0);
            let mut farthest: Vec<f64> = watch.watched(&marked[k]).copied().filter(|&m| m > 0.0).collect();
            if farthest.len() as f64 > room {
                farthest.sort_unstable_by(|a, b| cmp_f64(*b, *a));
                let least = if room >= 1.0 { farthest.get(room as usize - 1).copied().unwrap_or(f64::INFINITY) } else { f64::INFINITY };
                let mut kept = 0.0;
                for m in watch.watched(marked[k].iter_mut()) {
                    if *m >= least && kept < room {
                        kept += 1.0;
                    } else {
                        *m = 0.0;
                    }
                }
            }
        }
        let mut halved = [inner[0].clone(), inner[1].clone()];
        for k in 0..2 {
            for (s, _) in watch.watched(marked[k].iter().enumerate()).filter(|(_, m)| **m > 0.0) {
                halved[k].push(0.5 * (breaks[k][s] + breaks[k][s + 1]));
            }
            halved[k].sort_unstable_by(|a, b| cmp_f64(*a, *b));
        }
        watch.check()?;
        let next = [halved[0].len() + DEGREE + 1, halved[1].len() + DEGREE + 1];
        if next[0].saturating_mul(next[1]) > cap || next == net {
            if near {
                return Ok(Fitted { surface, d, uv, worst, at, levels, knots, rows });
            }
            return Err(Refused::Loose { worst, at: x.get(at).unwrap_or_default(), net, whole });
        }
        inner = halved;
    }
    Err(Refused::Unsolved)
}

/// The surface turned the way the facets face (their normals at their corners against its normal at those corners'
/// feet, summed), and its numbers; and whether it was turned over (its v run backwards: `Nurbs::flipped`).
fn finished(surface: Nurbs, r: &Region, d: &[f64], uv: &[[f64; 2]], worst: f64, at: usize, watch: &Watch) -> Result<(Patch, bool), Refused> {
    let mut facing = 0.0;
    for tri in watch.watched(&r.tris) {
        let p = tri.map(|v| r.points.get(v as usize).copied().unwrap_or_default());
        let n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
        for &v in tri {
            if let Some(m) = uv.get(v as usize).and_then(|&q| surface.normal_at(q)) {
                facing += dot(n, m);
            }
        }
    }
    watch.check()?;
    let flip = facing < 0.0;
    let surface = if flip { surface.flipped(watch).ok_or_else(|| stopped(watch))? } else { surface };
    let rms = (watch.watched(d).map(|v| v * v).sum::<f64>() / d.len().max(1) as f64).sqrt();
    watch.check()?;
    Ok((Patch { surface, worst, at: r.points.get(at).copied().unwrap_or_default(), rms, vertices: r.points.len() }, flip))
}

mod cut;
mod even;
mod extruded;
mod fill;
mod found;
mod guides;
mod pinch;
mod seen;
mod unsure;
mod walls;
pub use cut::Crossing;
pub use extruded::{fit_extruded, fit_extruded_along, fit_extruded_along_near, fit_extruded_near};
pub use found::{fit_found, fit_found_near, guides_found};
pub use guides::{Guide, Guided, Use, Way, fit_drawn, fit_drawn_near, fit_guided, fit_guided_near};
pub use pinch::unpinched;
pub use unsure::{UNSURE, between};

#[cfg(test)]
mod tests;
