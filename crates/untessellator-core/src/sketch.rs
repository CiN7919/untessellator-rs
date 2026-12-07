//! The first pass, before the votes. The planes: from the largest facet down, each facet no plane holds yet grows
//! over the facets joined to it that its own plane holds, and the plane fitted on them grows again. Then each plane's
//! outline: its boundary edges followed into loops, and each loop read as lines, arcs and circles through its
//! vertices, which lie on the part's edges. Then the axes: each circle or arc turns round the line through its centre
//! along its plane's normal, and the curves round one line (a hole's two rims, a boss's rounded corners) share it.
//! The votes fit the surfaces of revolution about these axes too (vote.rs, explore; [`about`]).

use super::fit::fit_region_as;
use super::geom::*;
use super::measurements::holds_facet;
use super::mesh::{Mesh, exact_key};
use super::scaffold::{Built, Figure, Outcome, Step, Trace, drawn, surface_plausible};
use super::surface::{Kind, Surface};
use super::watch::{Error, Watch};
use std::collections::{HashMap, HashSet};

/// The planes' own tolerance, x the diagonal, whatever the votes' (`Mesh::exact`, `--tol`): a plane is grown over the
/// facets within it, strictly, so no chord of a curved face joins a face. Its outline is read as lines, arcs and
/// circles at the votes' tolerance, and the axes are found at it too. Fixed for now.
const SKETCH_TOL: f64 = 1e-5;
/// A plane through more than this many distinct points is a face whatever is beside it: the big planes, taken the
/// most points first, their outlines followed.
const BIG_PLANE_POINTS: usize = 20;
/// A plane through at least this many points, and BIG_PLANE_POINTS at most, is a face only grown from a facet across
/// a line of a face's outline meeting it at more than SHARP_ANGLE (a chamfer, a step's riser, a small flat): beside a
/// face, not among the chords of a curved one; and only with a circle or an arc of SMALL_PLANE_TURN or more in its own
/// outline, or two facets or more flat within TINY_PLANE. Fewer (a lone facet) is no face.
const SMALL_PLANE_POINTS: usize = 4;
/// A small plane of two facets or more is a face whatever its outline when every corner lies on it within this many
/// times the diagonal: flat to the mesher's precision.
const TINY_PLANE: f64 = 1e-7;
/// Degrees.
const SHARP_ANGLE: f64 = 30.0;
/// The least a small plane's arc turns to count (degrees): a shorter one is as often a chance bend of a chord's edges.
const SMALL_PLANE_TURN: f64 = 10.0;
/// The most an arc turns at one vertex (degrees): a sharper turn is a corner.
const ARC_TURN: f64 = 46.0;
/// The most an outline's point may be off the line, arc or circle it is read as, as a share of that piece's size (a
/// line's length, an arc's radius), as well as within the tolerance: a tolerance as large as a small plane would let any
/// line cross it and any arc bulge past its border.
const PIECE_SHARE: f64 = 0.01;
/// The longest edge of an arc or a circle, as a multiple of its median edge: a curve is meshed in small, even steps,
/// and a long edge reaches a point far away that the circle only happens to pass near.
const ARC_STEP_SPREAD: f64 = 2.5;
/// A facet is of a surface turning round an axis when its normal is this far from the axis's plane through it at most
/// (the sine of the angle): a coarse mesh's facets tilt round it by half a step.
const PROFILE_FACING: f64 = 0.35;
/// A ring of a profile holds at least this many vertices: a vertex or two at one height and radius is no ring (a mesh
/// of a surface of revolution in no rows has its vertices at heights of their own).
const PROFILE_RING_POINTS: usize = 3;
/// A profile's path stops rather than turn back by more than this (degrees): a profile does not fold on itself.
const PROFILE_FOLD: f64 = 45.0;
/// How many vertices each way a boundary between two pieces of an outline is moved to where they fit best.
const BOUNDARY_REACH: usize = 8;
/// An arc runs through at least this many vertices: three fix any circle, so a fourth is the first evidence.
const ARC_POINTS: usize = 4;
/// Gauss-Newton steps refining an algebraic circle fit (circle_fit).
const CIRCLE_STEPS: usize = 5;
/// The most edges of a short tangent arc, read before the rest of an outline (pieces).
const SHORT_TANGENT: usize = 3;
/// A coarse tangent arc's turns may be off its step, and its ends off half a step, by this share of the step.
const TANGENT_SLACK: f64 = 0.1;
/// See bridged_arc: at most one in this many of a piece's bridging vertices is left out as misplaced, and at most
/// OFF_ROUNDS of them.
const OFF_SHARE: usize = 4;
const OFF_ROUNDS: usize = 8;
/// One arc turning at least this far (degrees) is an axis of its own, as a rounded corner's is; a shorter one alone is
/// not (a smooth curve reads as short arcs piece by piece).
const AXIS_ARC_TURN: f64 = 45.0;
/// Two curves turn round one axis when their lines are within this many tolerances of each other across the part.
const AXIS_SLACK: f64 = 10.0;
/// A seed is near an axis within this many times the largest radius round it (a fillet round a hole reaches past
/// the hole's radius).
const AXIS_REACH: f64 = 2.0;

/// An axis the outlines' circles and arcs turn round: the line through `point` along `direction` (unit), the
/// heights along it (from `point`) between which its curves' centres lie, the largest radius round it, how many
/// curves, and the planes' facets along them.
#[derive(Clone, Debug)]
pub struct Axis {
    pub point: V3,
    pub direction: V3,
    pub from: f64,
    pub to: f64,
    pub radius: f64,
    pub curves: usize,
    pub facets: Vec<usize>,
}

impl Axis {
    /// Whether a point is near enough to the axis for a surface round it to reach: within AXIS_REACH times its
    /// largest radius of it, and along it within as much past its curves.
    fn near(&self, q: V3) -> bool {
        let reach = AXIS_REACH * self.radius;
        let (h, across) = axial(q, self.point, self.direction);
        across <= reach && h >= self.from - reach && h <= self.to + reach
    }

    /// Whether the line through `p` along `dir` (unit) lies on the axis: parallel within `angle` (the sine) and `p`
    /// within `slack` of it across (axis_slack).
    fn holds_line(&self, p: V3, dir: V3, slack: f64, angle: f64) -> bool {
        norm(cross(dir, self.direction)) <= angle && axial(p, self.point, self.direction).1 <= slack
    }
}

/// How far a line may be from an axis and still turn round it: AXIS_SLACK tolerances across, and as many across the
/// part in angle (the sine).
fn axis_slack(mesh: &Mesh) -> (f64, f64) {
    let slack = AXIS_SLACK * mesh.exact();
    (slack, slack / mesh.diagonal.max(1e-300))
}

/// A circle or an arc an outline was read as: its centre, its plane's normal, its radius, whether it closes (a
/// circle), and the facets along it.
#[derive(Clone)]
struct Curve {
    center: V3,
    normal: V3,
    radius: f64,
    whole: bool,
    /// How far it turns (radians; a circle's 2 pi).
    sweep: f64,
    facets: Vec<usize>,
}

/// The scaffold face planes, their outlines and the axes they turn round, then the scaffold loop planes, each recorded
/// in `trace`. Returns the axes, their profiles, the fillet strips and the scaffold face planes.
///
/// The big scaffold face planes first (BIG_PLANE_POINTS), the most points first: each one's outline followed piece by piece, the
/// facets across a curved piece (an arc's or a circle's edges: a fillet's or a bore's flat facets) marked as no plane's
/// own unless a later plane takes them (no plane is closed to them: a facet is in one plane at most, nothing more);
/// the facets across a line meeting it at more than SHARP_ANGLE
/// marked. Then from each marked facet in turn, a small scaffold face plane (SMALL_PLANE_POINTS to BIG_PLANE_POINTS points), its
/// outline followed the same way.
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn sketch(mesh: &Mesh, watch: &Watch, trace: &Trace) -> Result<Sketch, Error> {
    let strict = sketch_tol(mesh);
    let tol = mesh.exact();
    let cos_tol = super::grow::tolerances(mesh).1;
    let cos_sharp = SHARP_ANGLE.to_radians().cos();
    let mut order: Vec<usize> = watch.indices(mesh.count).filter(|&t| !mesh.degenerate[t]).collect();
    order.sort_by(|&a, &b| mesh.areas[b].total_cmp(&mesh.areas[a]).then(a.cmp(&b)));
    // the big planes: each grown from the largest facet not yet in one
    let mut taken = vec![false; mesh.count];
    let mut big: Vec<(Surface, Vec<usize>, usize)> = Vec::new();
    watch.check()?;
    for &t in watch.watched(&order) {
        if taken[t] {
            continue;
        }
        let (plane, region, n) = plane_from(t, mesh, &taken, strict, cos_tol, watch);
        taken[t] = true;
        for &u in watch.watched(&region) {
            taken[u] = true;
        }
        if n > BIG_PLANE_POINTS {
            big.push((plane, region, n));
        }
    }
    watch.check()?;
    big.sort_by_key(|p| std::cmp::Reverse(p.2));
    // facets in a face (used) or across a curved outline (off), both closed to the planes after
    let mut closed = vec![false; mesh.count];
    let mut off = vec![false; mesh.count];
    let mut marked: Vec<usize> = Vec::new();
    let mut is_marked = vec![false; mesh.count];
    let mut faces = 0;
    let mut lines = Vec::new();
    // each facet's scaffold face plane, by number, and the scaffold face planes
    let mut owner: Vec<Option<usize>> = vec![None; mesh.count];
    let mut face_planes: Vec<Face> = Vec::new();
    // a face taken: recorded, its outline followed (or read already, `read`, with no number yet), the facets across it
    // put off or marked
    let mut take =
        |plane: Surface, region: &[usize], closed: &mut Vec<bool>, off: &mut Vec<bool>, marked: &mut Vec<usize>, read: Option<Outlines>| {
            let id = faces;
            faces += 1;
            trace.record(|| {
                drawn(
                    Step::ScaffoldFacePlanes,
                    Figure::Surface(plane),
                    region,
                    format!("scaffold face plane {id}, of {} facets", region.len()),
                    Outcome::Taken,
                )
            });
            for &u in watch.watched(region) {
                closed[u] = true;
                off[u] = false;
                if let Some(o) = owner.get_mut(u) {
                    *o = Some(id);
                }
            }
            face_planes.push(Face { surface: plane, tris: region.to_vec() });
            let normal = facing(&plane, region, mesh);
            // read again when recording, for the outline's records
            let (found, on_curves, on_lines, straight) = match read {
                Some(mut read) if !trace.is_on() => {
                    for e in watch.watched(read.3.iter_mut()) {
                        e.plane = id;
                    }
                    read
                }
                _ => outlines(mesh, region, id, normal, tol, watch),
            };
            lines.extend(straight);
            // across a curved piece: marked (no plane's own facet), never closed to the planes after
            for u in watch.watched(on_curves) {
                if !closed[u] {
                    off[u] = true;
                }
            }
            for u in watch.watched(on_lines) {
                if !closed[u] && !is_marked[u] && dot(normal, mesh.normals[u]) < cos_sharp {
                    is_marked[u] = true;
                    marked.push(u);
                }
            }
            found
        };
    // the axes, each read with its profiles as soon as a plane gives it: their facets no later search takes
    let mut turning = Turning::new(mesh);
    let in_plane_now = |closed: &[bool], off: &[bool]| -> Vec<bool> { watch.watched(closed.iter().zip(off)).map(|(&c, &o)| c && !o).collect() };
    for (plane, region, _) in watch.watched(&big) {
        // a band of a curved face is no face, and its outline is not drawn: its circles and arcs still go to the
        // axes, as the curved face's own edges
        if band(plane, region, mesh, tol, cos_tol, watch) {
            trace.record(|| {
                let what = format!("a plane of {} facets, removed: a band of a curved face", region.len());
                drawn(Step::ScaffoldFacePlanes, Figure::Surface(*plane), region, what, Outcome::Missed)
            });
            let read = outlines(mesh, region, 0, facing(plane, region, mesh), tol, watch);
            for c in read.0 {
                turning.add(c, mesh, None, watch);
            }
            continue;
        }
        for c in take(*plane, region, &mut closed, &mut off, &mut marked, None) {
            turning.add(c, mesh, None, watch);
        }
    }
    watch.check()?;
    turning.flush(mesh, &in_plane_now(&closed, &off), tol, cos_tol, trace, watch);
    // the small planes, from the marked facets (a small face's own outline marking more)
    watch.check()?;
    let mut i = 0;
    while i < marked.len() && !watch.ticks(1) {
        let t = marked[i];
        i += 1;
        if closed[t] || turning.covered[t] {
            continue;
        }
        let (plane, region, n) = plane_from(t, mesh, &closed, strict, cos_tol, watch);
        if !(SMALL_PLANE_POINTS..=BIG_PLANE_POINTS).contains(&n) || band(&plane, &region, mesh, tol, cos_tol, watch) {
            continue;
        }
        // a small face's outline has an arc or a circle (a boss's flat, a slot's floor): one of lines only is as
        // often the first chord of a curved face leaving a face sharply
        let read = outlines(mesh, &region, 0, facing(&plane, &region, mesh), tol, watch);
        // or two facets or more all on it within TINY_PLANE: flat to the mesher's precision, whatever its outline
        let tiny = TINY_PLANE * mesh.diagonal;
        let flat = region.len() >= 2 && watch.watched(&region).all(|&u| (0..3).all(|k| plane.distance(mesh.corner(u, k)).abs() <= tiny));
        if flat || read.0.iter().any(|c| c.sweep >= SMALL_PLANE_TURN.to_radians()) {
            let found = take(plane, &region, &mut closed, &mut off, &mut marked, Some(read));
            let in_plane = in_plane_now(&closed, &off);
            let mut stale = false;
            for c in found {
                stale |= turning.add(c, mesh, Some(&in_plane), watch);
            }
            if stale {
                turning.flush(mesh, &in_plane, tol, cos_tol, trace, watch);
            }
        }
    }
    watch.check()?;
    let in_plane = in_plane_now(&closed, &off);
    turning.flush(mesh, &in_plane, tol, cos_tol, trace, watch);
    // the scaffold loop planes: loops of the mesh's edges off the scaffold face planes and off the profiles' surfaces, each one's axes and
    // their profiles read before the next loop is looked for
    let (loop_levels, loop_planes) = loop_planes(mesh, &in_plane, strict, tol, cos_tol, &mut turning, trace, watch);
    watch.check()?;
    let (axes, found, chains) = turning.finish(trace, watch);
    watch.check()?;
    // the narrow planes between two others that are a fillet or a chamfer meshed in one chord
    let fillets = strips(mesh, &lines, &owner, tol, cos_tol, trace, watch);
    // the scaffold planes, of both kinds, as trees read from the sections: drawn for the viewer only
    if trace.is_on() {
        let mut levels: Vec<Level> =
            watch.watched(face_planes.iter().enumerate()).filter_map(|(id, face)| face_level(mesh, id, face, watch)).collect();
        let counts = (face_planes.len(), loop_levels.len());
        levels.extend(loop_levels);
        trees(mesh, levels, counts, chains, &lines, &in_plane, (tol, cos_tol), trace, watch);
    }
    watch.check()?;
    Ok(Sketch { axes, profiles: found, fillets, face_planes, loop_planes })
}

/// A closed loop of the mesh's edges is a scaffold loop plane's when it runs through at least this many edges on one plane:
/// three edges close a triangle on any plane.
const LOOP_PLANE_EDGES: usize = 10;

/// The plane through `points` (least squares): a point on it and its unit normal. None while they lie on a line
/// (spread across it no more than `strict`).
fn plane_through(points: &[V3], strict: f64, watch: &Watch) -> Option<(V3, V3)> {
    let w = vec![1.0; points.len()];
    let n = points.len() as f64;
    let mean = wmean(watch, points, &w, n);
    let (values, vectors) = eigen3(wcov(watch, points, &w, n, mean));
    (values[1].max(0.0).sqrt() > strict).then_some((mean, normalize(vectors[0])))
}

/// THE SCAFFOLD LOOP PLANES. A part with few scaffold face planes or none (a surface of revolution meshed in rings) leaves the outlines
/// nothing to read; the mesh's own edges still run in loops on planes: a ring round an axis, a chain along a face's
/// edge. From each edge no plane holds (neither of its facets in one: `in_plane`) and no loop has taken yet, a chain
/// is followed both ways, at each vertex along the edge that turns least of those whose far end stays on the plane
/// its vertices so far lie on (`strict`, fitted again as the chain doubles), until it closes or no edge goes on. A
/// closed loop of LOOP_PLANE_EDGES edges or more (a ring round an axis) is read as an outline is (lines, arcs and
/// circles, at `tol`), its edges taken, and is a scaffold loop plane's when its own circles and arcs give an axis with a
/// profile round it (else it is dropped: a loop round no surface of revolution says nothing). An open chain is none: across a surface of
/// revolution (a meridian of a torus, a sphere, a fillet) it lies on a plane too, and its arcs would turn round lines
/// no surface turns round.
///
/// No edge of a profile's surface is followed (`found`, a facet of the edge in one): the rings across a surface already
/// read are more of what its profile says. So each loop's circles and arcs go to the axes (`turning`) and their
/// profiles are read at once, before the next loop is looked for: one ring of a part turned round one axis reads all
/// of it.
#[allow(clippy::too_many_arguments)] // the planes' facets, the tolerances, the axes it adds to, the trace
fn loop_planes(
    mesh: &Mesh,
    in_plane: &[bool],
    strict: f64,
    tol: f64,
    cos_tol: f64,
    turning: &mut Turning,
    trace: &Trace,
    watch: &Watch,
) -> (Vec<Level>, Vec<LoopPlane>) {
    // the scaffold loop planes found, when recording (trees), and every one found: its plane and its edges' facets
    let mut levels = Vec::new();
    let mut found = Vec::new();
    let quant = weld_quant(mesh);
    // the welded vertices, the edges between them (each with its facets), and each vertex's edges
    let mut id_of: HashMap<[i64; 3], usize> = HashMap::new();
    let mut at: Vec<V3> = Vec::new();
    let mut edge_of: HashMap<(usize, usize), usize> = HashMap::new();
    let mut ends: Vec<(usize, usize)> = Vec::new();
    let mut facets: Vec<Vec<usize>> = Vec::new();
    let mut blocked: Vec<bool> = Vec::new();
    for t in watch.indices(mesh.count) {
        if mesh.degenerate[t] {
            continue;
        }
        let mut v = [0usize; 3];
        for (k, slot) in v.iter_mut().enumerate() {
            let p = mesh.corner(t, k);
            *slot = *id_of.entry(weld_key(p, quant)).or_insert_with(|| {
                at.push(p);
                at.len() - 1
            });
        }
        for k in 0..3 {
            let (a, b) = (v[k], v[(k + 1) % 3]);
            if a == b {
                continue;
            }
            let key = (a.min(b), a.max(b));
            let e = *edge_of.entry(key).or_insert_with(|| {
                ends.push(key);
                facets.push(Vec::new());
                blocked.push(false);
                ends.len() - 1
            });
            facets[e].push(t);
            blocked[e] |= in_plane.get(t).copied().unwrap_or(false);
        }
    }
    drop(id_of);
    drop(edge_of);
    let mut leaving: Vec<Vec<usize>> = vec![Vec::new(); at.len()];
    for (e, &(a, b)) in watch.watched(ends.iter().enumerate()) {
        leaving[a].push(e);
        leaving[b].push(e);
    }
    // stopped: the tables may be short
    if watch.stopped() {
        return (levels, found);
    }
    let other = |e: usize, v: usize| if ends[e].0 == v { ends[e].1 } else { ends[e].0 };
    let off = |e: usize, covered: &[bool]| blocked[e] || facets[e].iter().any(|&t| covered.get(t).copied().unwrap_or(false));
    let mut taken = vec![false; ends.len()];
    let mut loops = 0usize;
    for seed in watch.indices(ends.len()) {
        if taken[seed] || off(seed, &turning.covered) {
            continue;
        }
        // the chain: its vertices in order, its edges between them, and the plane they lie on once they leave a line
        let mut path = vec![ends[seed].0, ends[seed].1];
        let mut chain = vec![seed];
        let mut on: HashSet<usize> = path.iter().copied().collect();
        let mut plane: Option<(V3, V3)> = None;
        let mut fitted_at = 0usize;
        let mut closed = false;
        for side in 0..2 {
            loop {
                if watch.ticks(1) {
                    break;
                }
                let (Some(&v), Some(&u), Some(&last)) = (path.last(), path.get(path.len().wrapping_sub(2)), chain.last()) else { break };
                let d_in = normalize(sub(at[v], at[u]));
                let first = path[0];
                let next = leaving[v]
                    .iter()
                    .copied()
                    .filter(|&e| e != last && !taken[e] && !off(e, &turning.covered))
                    .filter(|&e| {
                        let w = other(e, v);
                        (!on.contains(&w) || (w == first && side == 0 && chain.len() >= 2))
                            && plane.is_none_or(|(p, n)| dot(sub(at[w], p), n).abs() <= strict)
                    })
                    .map(|e| (e, dot(d_in, normalize(sub(at[other(e, v)], at[v])))))
                    .filter(|&(_, c)| c > 0.0)
                    .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)));
                let Some((e, _)) = next else { break };
                let w = other(e, v);
                chain.push(e);
                if w == first {
                    closed = true;
                    break;
                }
                path.push(w);
                on.insert(w);
                // the plane fitted again each time the chain doubles
                if path.len() >= 3 && path.len() >= 2 * fitted_at {
                    let points: Vec<V3> = watch.watched(&path).map(|&i| at[i]).collect();
                    if let Some(p) = plane_through(&points, strict, watch) {
                        plane = Some(p);
                        fitted_at = path.len();
                    }
                }
            }
            if closed {
                break;
            }
            // the other way: from the seed's first vertex
            if side == 0 {
                path.reverse();
                chain.reverse();
            }
        }
        if !closed || chain.len() < LOOP_PLANE_EDGES || watch.stopped() {
            continue;
        }
        // all of it on one plane, fitted on all its vertices
        let points: Vec<V3> = watch.watched(&path).map(|&i| at[i]).collect();
        let Some((p, n)) = plane_through(&points, strict, watch) else { continue };
        if watch.watched(&points).any(|&q| dot(sub(q, p), n).abs() > strict) {
            continue;
        }
        // tried: no other seed along it follows it again
        for &e in watch.watched(&chain) {
            taken[e] = true;
        }
        // each edge's facet, for the axes and the drawing (the first of its facets); a closed loop's edges start at
        // its first vertex
        let along: Vec<usize> = watch.watched(&chain).filter_map(|&e| facets[e].first().copied()).collect();
        // its plane by its edges' own tolerance: the facets along the edges kept
        let ((p, n), kept) = edges_mapped(&points, (p, n), LOOP_FLOOR * tol, watch);
        let mut on_plane: Vec<usize> = watch.watched(along.iter().zip(&kept)).filter(|x| *x.1).map(|x| *x.0).collect();
        on_plane.sort_unstable();
        on_plane.dedup();
        let read_as: Vec<(Figure, Vec<usize>)> = watch.map(&pieces(&points, closed, n, tol, (None, None), watch), |(figure, edges_of)| {
            (figure.clone(), watch.watched(edges_of).filter_map(|&k| along.get(k).copied()).collect())
        });
        let mut read = Vec::new();
        for (figure, on) in watch.watched(&read_as) {
            if let Figure::Arc { center, normal, radius, .. } | Figure::Circle { center, normal, radius } = *figure {
                let sweep = if let Figure::Arc { sweep, .. } = figure { sweep.abs() } else { std::f64::consts::TAU };
                read.push(Curve { center, normal, radius, whole: matches!(figure, Figure::Circle { .. }), sweep, facets: on.clone() });
            }
        }
        // a scaffold loop plane only when its own curves give an axis with a profile round it: else it is dropped
        if !turning.projects(&read, mesh, in_plane, tol, cos_tol, watch) || watch.stopped() {
            continue;
        }
        let id = loops;
        loops += 1;
        // its edges as the facets either side of each (the votes' first fill stops there)
        let edges: Vec<(usize, usize)> = watch.watched(&chain).filter_map(|&e| Some((*facets[e].first()?, *facets[e].get(1)?))).collect();
        found.push(LoopPlane { surface: Surface::Plane { origin: p, normal: n }, edges });
        if trace.is_on() {
            levels.push(loop_level(id, &points, p, n, &on_plane, watch));
        }
        trace.record(|| {
            let what = format!("scaffold loop plane {id}: {} edges of the mesh on one plane, closed", chain.len());
            drawn(Step::ScaffoldLoopPlanes, Figure::Polyline { points: points.clone(), closed }, &along, what, Outcome::Taken)
        });
        // its plane, bounded round the facets along its loop as a face plane is round its own
        trace.record(|| {
            let what = format!(
                "scaffold loop plane {id}: its plane, round the facets along {} of its {} edges (by their own tolerance)",
                kept.iter().filter(|&&k| k).count(),
                kept.len()
            );
            drawn(Step::ScaffoldLoopPlanes, Figure::Surface(Surface::Plane { origin: p, normal: n }), &on_plane, what, Outcome::Taken)
        });
        for (figure, on) in watch.watched(&read_as) {
            trace.record(|| {
                let what = match figure {
                    Figure::Arc { radius, sweep, .. } => {
                        format!(
                            "scaffold loop plane {id}: an arc of radius {radius:.4} through {:.1} degrees, {} edges",
                            sweep.to_degrees(),
                            on.len()
                        )
                    }
                    Figure::Circle { radius, .. } => format!("scaffold loop plane {id}: a circle of radius {radius:.4}, {} edges", on.len()),
                    _ => format!("scaffold loop plane {id}: {} edges", on.len()),
                };
                drawn(Step::ScaffoldLoopPlanes, figure.clone(), on, what, Outcome::Taken)
            });
        }
        // its axes and their profiles, whose facets no later loop crosses
        let mut stale = false;
        for c in read {
            stale |= turning.add(c, mesh, Some(in_plane), watch);
        }
        if stale {
            turning.flush(mesh, in_plane, tol, cos_tol, trace, watch);
        }
        if watch.stopped() {
            return (levels, found);
        }
    }
    (levels, found)
}

/// The circle through `points` (height, radius) as (centre height, centre radius, radius): least squares, algebraic,
/// then CIRCLE_STEPS Gauss-Newton steps on the distances (the algebraic fit is biased on a short arc). None for a
/// degenerate fit.
fn circle_fit(points: &[(f64, f64)], watch: &Watch) -> Option<[f64; 3]> {
    let (x, radius2) = algebraic_circle(points, watch)?;
    if radius2 <= 0.0 || watch.stopped() {
        return None;
    }
    let mut x = [x[0], x[1], radius2.sqrt()];
    for _ in 0..CIRCLE_STEPS {
        // each distance's error d - R, its gradient in (hc, rc, R)
        let (mut m, mut v) = ([[0.0; 3]; 3], [0.0; 3]);
        for &(h, r) in watch.watched(points) {
            let d = (h - x[0]).hypot(r - x[1]).max(1e-300);
            let row = [-(h - x[0]) / d, -(r - x[1]) / d, -1.0];
            let e = d - x[2];
            for i in 0..3 {
                v[i] -= row[i] * e;
                for j in 0..3 {
                    m[i][j] += row[i] * row[j];
                }
            }
        }
        let Some(dx) = solve3(m, v) else { break };
        x = [x[0] + dx[0], x[1] + dx[1], x[2] + dx[2]];
    }
    (x[2] > 0.0 && x.iter().all(|c| c.is_finite()) && !watch.stopped()).then_some(x)
}

/// The circle through `points` (height, radius) by algebraic least squares, h^2 + r^2 = 2 hc h + 2 rc r + c: the
/// solution (hc, rc, c), and the square of its radius (c + hc^2 + rc^2). None for a singular system.
fn algebraic_circle(points: &[(f64, f64)], watch: &Watch) -> Option<([f64; 3], f64)> {
    let (mut m, mut v) = ([[0.0; 3]; 3], [0.0; 3]);
    for &(h, r) in watch.watched(points) {
        let row = [2.0 * h, 2.0 * r, 1.0];
        let y = h * h + r * r;
        for i in 0..3 {
            v[i] += row[i] * y;
            for j in 0..3 {
                m[i][j] += row[i] * row[j];
            }
        }
    }
    let x = solve3(m, v)?;
    Some((x, x[2] + x[0] * x[0] + x[1] * x[1]))
}

/// A profile's piece read as a line again as an arc through its rings and the vertices bridging them (`bridged`, by
/// edge: a surface meshed in no rows has its curve there, its rings only at its ends), when those vertices stray off
/// the line by more than `tol` and an arc holds them: the circle through them all (circle_fit), holding the rings
/// within `tol` and the bridging vertices within the votes' widest tolerance (vote.rs, SHORT_REACH times `tol`: a
/// mesher leaves vertices a little off a face), with the tolerance it holds them within (WIDEN_MARGIN above the
/// farthest, `tol` at least, as a vote widens its own). The vertices must show an arc, as any three points lie on a
/// circle: spread along it (three heights and three radii at least: an extrusion's vertices lie at its two ends'
/// heights only), or, too few for that, the arc tangent to the way the profile goes before and after it (`ends`, in
/// height and radius), as a chamfer's chord is not. A vertex far off an arc the others agree on (a mesher's misplaced
/// vertex) is left out, up to a quarter of them (OFF_SHARE). Else the piece as read, at `tol`.
#[allow(clippy::too_many_arguments)] // the piece, its path's rings, bridges and ends, the half-plane, the tolerance
fn bridged_arc(
    figure: Figure,
    edges_of: &[usize],
    rings: &[(f64, f64)],
    bridged: &[Vec<(f64, f64)>],
    ends: (Option<(f64, f64)>, Option<(f64, f64)>),
    at: &dyn Fn((f64, f64)) -> V3,
    tol: f64,
    watch: &Watch,
) -> (Figure, f64) {
    let (Some(&first), Some(&last)) = (edges_of.first(), edges_of.last()) else { return (figure, tol) };
    let (Some(&a), Some(&b)) = (rings.get(first), rings.get((last + 1) % rings.len().max(1))) else { return (figure, tol) };
    if !matches!(figure, Figure::Line { .. }) {
        return (figure, tol);
    }
    let (dh, dr) = (b.0 - a.0, b.1 - a.1);
    let l = dh.hypot(dr);
    if l <= tol {
        return (figure, tol);
    }
    let (uh, ur) = (dh / l, dr / l);
    let along = |p: (f64, f64)| (p.0 - a.0) * uh + (p.1 - a.1) * ur;
    let off_line = |p: (f64, f64)| ((p.0 - a.0) * ur - (p.1 - a.1) * uh).abs();
    let mut bridge: Vec<(f64, f64)> = watch.watched(edges_of).filter_map(|&e| bridged.get(e)).flatten().copied().collect();
    if !watch.watched(&bridge).any(|&p| off_line(p) > tol) {
        return (figure, tol);
    }
    let spread = |q: &[(f64, f64)]| {
        let distinct = |of: &dyn Fn(&(f64, f64)) -> f64| {
            let mut v: Vec<f64> = watch.watched(q).map(of).collect();
            v.sort_by(f64::total_cmp);
            v.dedup_by(|x, y| (*x - *y).abs() <= tol);
            v.len()
        };
        distinct(&|p| p.0) >= 3 && distinct(&|p| p.1) >= 3
    };
    // the way the profile goes before the piece and after it
    let before = if first > 0 { rings.get(first - 1).map(|p| (a.0 - p.0, a.1 - p.1)) } else { ends.0 };
    let after = if last + 2 < rings.len() { rings.get(last + 2).map(|p| (p.0 - b.0, p.1 - b.1)) } else { ends.1 };
    let spread_out = spread(&bridge);
    if !spread_out && (before.is_none() || after.is_none()) {
        return (figure, tol);
    }
    let widest = super::vote::SHORT_REACH * tol;
    let mut rings_of: Vec<(f64, f64)> = watch.watched(edges_of).filter_map(|&e| rings.get(e)).copied().collect();
    rings_of.push(b);
    let fit = |bridge: &[(f64, f64)]| {
        let mut q: Vec<(f64, f64)> = bridge.iter().chain(&rings_of).copied().collect();
        q.sort_by(|x, y| along(*x).total_cmp(&along(*y)));
        q.dedup_by(|x, y| (x.0 - y.0).hypot(x.1 - y.1) <= tol);
        circle_fit(&q, watch).map(|x| (x, q))
    };
    let Some(mut fitted) = fit(&bridge) else { return (figure, tol) };
    // the misplaced vertices left out, the farthest first, while the rest still show the arc
    let allowed = bridge.len() / OFF_SHARE;
    for _ in 0..allowed.min(OFF_ROUNDS) {
        let x = fitted.0;
        let off = |p: &(f64, f64)| ((p.0 - x[0]).hypot(p.1 - x[1]) - x[2]).abs();
        let Some((k, d)) = watch.watched(bridge.iter().enumerate()).map(|(k, p)| (k, off(p))).max_by(|p, q| p.1.total_cmp(&q.1)) else { break };
        if d <= widest {
            break;
        }
        bridge.remove(k);
        if spread_out && !spread(&bridge) {
            return (figure, tol);
        }
        let Some(f) = fit(&bridge) else { return (figure, tol) };
        fitted = f;
    }
    let (x, q) = fitted;
    let radius = x[2];
    let off = |p: (f64, f64)| ((p.0 - x[0]).hypot(p.1 - x[1]) - radius).abs();
    let ring_tol = tol.min(PIECE_SHARE * radius);
    if watch.watched(&rings_of).any(|&p| off(p) > ring_tol) {
        return (figure, tol);
    }
    // too few to show the arc on their own: it must leave the way before it and meet the way after it at half its
    // turn each, as a tangent arc does
    if !spread_out {
        let (Some(bf), Some(af)) = (before, after) else { return (figure, tol) };
        let angle = |u: (f64, f64), v: (f64, f64)| (u.0 * v.1 - u.1 * v.0).atan2(u.0 * v.0 + u.1 * v.1);
        let (t1, t2) = (angle(bf, (dh, dr)), angle((dh, dr), af));
        let half = (l / (2.0 * radius)).min(1.0).asin();
        // and its vertices between the rings along the chord, each a step of the arc's no sharper than an arc turns at one
        // (an extrusion's lie at its ends)
        let inside = watch.watched(&bridge).filter(|&&p| along(p) > tol && along(p) < l - tol).count();
        if inside == 0 || 2.0 * half > (inside + 1) as f64 * ARC_TURN.to_radians() {
            return (figure, tol);
        }
        let near = |t: f64| (t.abs() - half).abs() <= TANGENT_SLACK * half;
        if t1 * t2 <= 0.0 || !near(t1) || !near(t2) {
            return (figure, tol);
        }
    }
    // the first, middle and last points on the circle: arc_on's circle through them is the one fitted
    let onto = |p: (f64, f64)| {
        let (eh, er) = (p.0 - x[0], p.1 - x[1]);
        let d = eh.hypot(er).max(1e-300);
        (x[0] + eh / d * radius, x[1] + er / d * radius)
    };
    let n = q.len();
    let mut pts: Vec<V3> = watch.watched(&q).map(|&p| at(p)).collect();
    for k in [0, n / 2, n.saturating_sub(1)] {
        if let (Some(p), Some(&o)) = (pts.get_mut(k), q.get(k)) {
            *p = at(onto(o));
        }
    }
    arc_on(&pts, widest, watch).map_or((figure, tol), |(f, worst)| (f, (super::vote::WIDEN_MARGIN * worst).clamp(tol, widest)))
}

/// The turns round an axis through `center` of `points` (from `u` toward `n`, both across it), sorted (the same
/// within 1e-9 one, when `distinct`): the first turn, and the gaps between them, each as its width and the turn it ends
/// at, those between neighbours in order and the one across the full turn's start (from the last back to the first).
fn gaps_round(points: impl Iterator<Item = V3>, center: V3, u: V3, n: V3, distinct: bool, watch: &Watch) -> (f64, Vec<(f64, f64)>, (f64, f64)) {
    let mut turns: Vec<f64> = watch
        .watched(points)
        .map(|p| {
            let d = sub(p, center);
            dot(d, n).atan2(dot(d, u))
        })
        .collect();
    turns.sort_by(f64::total_cmp);
    if distinct {
        turns.dedup_by(|x, y| (*x - *y).abs() <= 1e-9);
    }
    let (first, last) = (turns.first().copied().unwrap_or(0.0), turns.last().copied().unwrap_or(0.0));
    let between = watch.watched(turns.windows(2)).map(|w| (w[1] - w[0], w[1])).collect();
    (first, between, (std::f64::consts::TAU - (last - first), first))
}

/// What the first pass found: the axes, and the surfaces the profiles round them read.
#[derive(Clone, Debug, Default)]
pub struct Sketch {
    pub axes: Vec<Axis>,
    pub profiles: Vec<Profile>,
    pub fillets: Vec<Fillet>,
    /// The scaffold face planes: the planes taken as faces, each with the facets inside its outline.
    pub face_planes: Vec<Face>,
    /// The scaffold loop planes: each its plane and its loop's edges.
    pub loop_planes: Vec<LoopPlane>,
}

/// A scaffold loop plane: its plane, and its loop's edges, each as the two facets either side of it.
#[derive(Clone, Debug)]
pub struct LoopPlane {
    pub surface: Surface,
    pub edges: Vec<(usize, usize)>,
}

impl Sketch {
    /// The bytes it holds (see watch.rs, the ledger): its axes', profiles' and fillets' facets.
    pub fn bytes(&self, watch: &Watch) -> usize {
        let w = size_of::<usize>();
        watch.watched(&self.axes).map(|a| size_of::<Axis>() + a.facets.len() * w).sum::<usize>()
            + watch.watched(&self.profiles).map(|p| size_of::<Profile>() + p.tris.len() * w).sum::<usize>()
            + watch.watched(&self.fillets).map(|f| size_of::<Fillet>() + f.tris.len() * w).sum::<usize>()
            + watch.watched(&self.face_planes).map(|f| size_of::<Face>() + f.tris.len() * w).sum::<usize>()
            + watch.watched(&self.loop_planes).map(|l| size_of::<LoopPlane>() + l.edges.len() * 2 * w).sum::<usize>()
    }
}

/// A plane the sketch took as a face: its plane, and the facets inside its outline (the region it was grown over,
/// sorted).
#[derive(Clone, Debug)]
pub struct Face {
    pub surface: Surface,
    pub tris: Vec<usize>,
}

/// A fillet meshed in one chord (strips): its cylinder, and the facets of the chord's strip it holds (sorted).
pub type Fillet = Face;

/// A piece of a profile round an axis (`axis`, its index) as a surface, and the profile's facets it holds (sorted)
/// within `tol` (the mesh's, or wider for an arc read through the vertices between its rings: see bridged_arc).
#[derive(Clone, Debug)]
pub struct Profile {
    pub surface: Surface,
    pub tris: Vec<usize>,
    pub axis: usize,
    pub tol: f64,
}

/// The surface of revolution a profile's piece sweeps round axis `a`, `hr` a point's height along it and radius round
/// it: a line a cylinder (one radius), a plane (one height) or a cone; an arc a sphere (centred on the axis) or a torus.
fn swept(figure: &Figure, a: &Axis, hr: &dyn Fn(V3) -> (f64, f64), tol: f64) -> Option<Surface> {
    let dir = a.direction;
    let on_axis = |h: f64| add(a.point, scale(dir, h));
    match *figure {
        Figure::Line { from, to } => {
            let ((h1, r1), (h2, r2)) = (hr(from), hr(to));
            if (r1 - r2).abs() <= tol {
                Some(Surface::Cylinder { axis: dir, point: a.point, radius: (r1 + r2) / 2.0 })
            } else if (h1 - h2).abs() <= tol {
                Some(Surface::Plane { origin: on_axis((h1 + h2) / 2.0), normal: dir })
            } else {
                // the apex where the radius reaches 0; the axis from it toward the wider end
                let slope = (r2 - r1) / (h2 - h1);
                let apex = on_axis(h1 - r1 / slope);
                let axis = if slope > 0.0 { dir } else { neg(dir) };
                Some(Surface::Cone { axis, apex, half_angle: slope.abs().atan() })
            }
        }
        Figure::Arc { center, radius, .. } | Figure::Circle { center, radius, .. } => {
            let (h, r) = hr(center);
            if r <= tol {
                Some(Surface::Sphere { center: on_axis(h), radius })
            } else {
                Some(Surface::Torus { axis: dir, center: on_axis(h), major: r, minor: radius })
            }
        }
        _ => None,
    }
}

/// A path of rings (ring_paths): each ring's place in the cross-section, in order along it; the facets with every corner
/// on its rings or the bridges between them; and whether it closes.
struct RingPath {
    rings: Vec<(f64, f64)>,
    /// Between each two rings in order, the places (height, radius) of the vertices bridging them (none when a facet's
    /// edge joins them): a surface meshed in no rows has its curve between two rings there.
    bridged: Vec<Vec<(f64, f64)>>,
    tris: Vec<usize>,
    closed: bool,
}

/// The paths of rings through `tris`, a cross-section's `cs` giving each corner its place in it (height and radius
/// round an axis, or across and up beside an edge): the corners gathered into rings (one place within `tol`, at least
/// `min_vertices` distinct vertices joined along them by the facets' edges), the rings joined by edges and through
/// vertices that are no ring, and walked into paths from their ends, along the neighbour that turns least, never
/// folding back (PROFILE_FOLD).
fn ring_paths(mesh: &Mesh, tris: &[usize], cs: &dyn Fn(V3) -> (f64, f64), tol: f64, min_vertices: usize, watch: &Watch) -> Vec<RingPath> {
    let mut out = Vec::new();
    // the rings: each corner to the first ring within tol of its height and radius
    let mut rings: Vec<(f64, f64, usize)> = Vec::new();
    // each ring in the cells of a grid of `tol` in height and radius, looked up in its cell and the 8 round it
    let mut cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    let cell = |x: f64| (x / tol.max(1e-300)).floor() as i64;
    let mut ring_of = |p: V3| -> usize {
        let (h, r) = cs(p);
        let (ch, cr) = (cell(h), cell(r));
        let found = (-1..=1)
            .flat_map(|dh| (-1..=1).map(move |dr| (ch + dh, cr + dr)))
            .filter_map(|c| cells.get(&c))
            .flatten()
            .copied()
            .filter(|&i| rings.get(i).is_some_and(|&(h2, r2, _)| (h - h2).abs() <= tol && (r - r2).abs() <= tol))
            .min();
        if let Some(i) = found {
            if let Some(x) = rings.get_mut(i) {
                x.2 += 1;
            }
            i
        } else {
            rings.push((h, r, 1));
            cells.entry((ch, cr)).or_default().push(rings.len() - 1);
            rings.len() - 1
        }
    };
    let corners: Vec<[usize; 3]> = watch.watched(tris).map(|&t| [0, 1, 2].map(|k| ring_of(mesh.corner(t, k)))).collect();
    // stopped: the corners may be short
    if watch.stopped() {
        return out;
    }
    // a ring holds `min_vertices` distinct vertices, joined round it by the facets' edges (each vertex but one
    // starts one): vertices at one height and radius by chance, in a mesh in no rows, are no ring
    let mut vertices: Vec<HashSet<[u64; 3]>> = vec![HashSet::new(); rings.len()];
    let mut along: Vec<HashSet<([u64; 3], [u64; 3])>> = vec![HashSet::new(); rings.len()];
    for (c, &t) in watch.watched(corners.iter().zip(tris)) {
        for k in 0..3 {
            let (p, q) = (exact_key(mesh.corner(t, k)), exact_key(mesh.corner(t, (k + 1) % 3)));
            if let Some(v) = vertices.get_mut(c[k]) {
                v.insert(p);
            }
            if c[k] == c[(k + 1) % 3]
                && p != q
                && let Some(e) = along.get_mut(c[k])
            {
                e.insert(if p < q { (p, q) } else { (q, p) });
            }
        }
    }
    let keep: Vec<bool> = watch.watched(vertices.iter().zip(&along)).map(|(v, e)| v.len() >= min_vertices && e.len() + 1 >= v.len()).collect();
    // neighbouring rings: joined by a facet's edge, or through vertices between them that are no ring (a surface
    // meshed in no rows between two rings): the rings that are not kept, joined by edges, each a bridge between the
    // kept rings next to it
    let mut bridge: Vec<usize> = watch.indices(rings.len()).collect();
    if watch.stopped() {
        return out;
    }
    let mut edges: Vec<(usize, usize)> = Vec::new();
    for c in watch.watched(&corners) {
        for k in 0..3 {
            let (i, j) = (c[k], c[(k + 1) % 3]);
            if i != j {
                edges.push((i.min(j), i.max(j)));
            }
        }
    }
    edges.sort_unstable();
    edges.dedup();
    for &(i, j) in watch.watched(&edges) {
        if !keep[i] && !keep[j] {
            let (ri, rj) = (find(&mut bridge, i, watch), find(&mut bridge, j, watch));
            if let Some(x) = bridge.get_mut(ri) {
                *x = rj;
            }
        }
    }
    let mut beside: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut next: Vec<Vec<usize>> = vec![Vec::new(); rings.len()];
    let join = |next: &mut Vec<Vec<usize>>, i: usize, j: usize| {
        if i != j && !next[i].contains(&j) {
            next[i].push(j);
            next[j].push(i);
        }
    };
    for &(i, j) in watch.watched(&edges) {
        match (keep[i], keep[j]) {
            (true, true) => join(&mut next, i, j),
            (true, false) => beside.entry(find(&mut bridge, j, watch)).or_default().push(i),
            (false, true) => beside.entry(find(&mut bridge, i, watch)).or_default().push(j),
            _ => {}
        }
    }
    let mut bridges: Vec<(usize, Vec<usize>)> = watch.watched(beside).collect();
    bridges.sort_unstable();
    // each bridge's two kept rings
    let mut between: HashMap<usize, (usize, usize)> = HashMap::new();
    for (b, mut by) in watch.watched(bridges) {
        by.sort_unstable();
        by.dedup();
        // a bridge between two kept rings only: one touching more is a patch of no rows, not a band between rings
        if let [i, j] = by[..] {
            join(&mut next, i, j);
            between.insert(b, (i, j));
        }
    }
    let bridge_of: Vec<usize> = watch.indices(rings.len()).map(|i| find(&mut bridge, i, watch)).collect();
    // each bridge's places (height, radius), and each pair of kept rings' bridge
    let mut places: HashMap<usize, Vec<(f64, f64)>> = HashMap::new();
    for (r, &b) in watch.watched(bridge_of.iter().enumerate()) {
        if !keep[r]
            && between.contains_key(&b)
            && let Some(&(h, x, _)) = rings.get(r)
        {
            places.entry(b).or_default().push((h, x));
        }
    }
    let bridge_between: HashMap<(usize, usize), usize> = watch.watched(&between).map(|(&b, &pair)| (pair, b)).collect();
    if watch.stopped() {
        return out;
    }
    // the step from ring i to ring j, in height and radius, as a unit
    let step = |i: usize, j: usize| match (rings.get(i), rings.get(j)) {
        (Some(&(h1, r1, _)), Some(&(h2, r2, _))) => {
            let l = (h2 - h1).hypot(r2 - r1).max(1e-300);
            ((h2 - h1) / l, (r2 - r1) / l)
        }
        _ => (0.0, 0.0),
    };
    let mut seen = vec![false; rings.len()];
    let mut order: Vec<usize> = watch.indices(rings.len()).filter(|&i| keep[i]).collect();
    order.sort_by_key(|&i| (next[i].len() != 1, i));
    for start in watch.watched(order) {
        if seen[start] || next[start].is_empty() {
            continue;
        }
        let mut path = vec![start];
        seen[start] = true;
        let mut at_ring = start;
        // on along the neighbour that turns least, never folding back (PROFILE_FOLD)
        while !watch.ticks(1) {
            let came = path.len().checked_sub(2).and_then(|k| path.get(k)).map(|&p| step(p, at_ring));
            let turn = |n: usize| {
                came.map_or(1.0, |c| {
                    let d = step(at_ring, n);
                    c.0 * d.0 + c.1 * d.1
                })
            };
            let Some(n) = next[at_ring].iter().copied().filter(|&n| !seen[n]).max_by(|&x, &y| turn(x).total_cmp(&turn(y)).then(y.cmp(&x))) else {
                break;
            };
            if turn(n) < -PROFILE_FOLD.to_radians().cos() {
                break;
            }
            seen[n] = true;
            path.push(n);
            at_ring = n;
        }
        if path.len() < 2 {
            continue;
        }
        // its facets: those with every corner on one of its rings, or on a bridge between two of them
        let on_path: HashSet<usize> = watch.watched(&path).copied().collect();
        let on = |r: usize| {
            on_path.contains(&r)
                || (!keep[r] && bridge_of.get(r).and_then(|b| between.get(b)).is_some_and(|(i, j)| on_path.contains(i) && on_path.contains(j)))
        };
        // (sorted, as `tris` is)
        let path_tris: Vec<usize> = watch.watched(tris.iter().zip(&corners)).filter(|(_, c)| c.iter().all(|&r| on(r))).map(|(&t, _)| t).collect();
        let closed = path.len() > 2 && path.last().is_some_and(|&l| next[l].contains(&start));
        let bridged: Vec<Vec<(f64, f64)>> = watch
            .watched(path.windows(2))
            .map(|w| {
                let (i, j) = (w[0].min(w[1]), w[0].max(w[1]));
                bridge_between.get(&(i, j)).and_then(|b| places.get(b)).cloned().unwrap_or_default()
            })
            .collect();
        out.push(RingPath {
            rings: watch.watched(&path).filter_map(|&i| rings.get(i).map(|&(h, r, _)| (h, r))).collect(),
            bridged,
            tris: path_tris,
            closed,
        });
    }
    out
}

/// What a section is read across: round axis `id` (`axis`), each point at its height along it and its radius round
/// it; or beside a straight piece of scaffold face plane `plane`'s outline (from `from` along `dir` for `len`), each
/// point at its height along the plane's normal `up` and its distance `out` from the piece, away from the plane.
enum Cross<'a> {
    Round { id: usize, axis: &'a Axis },
    Beside { plane: usize, from: V3, dir: V3, up: V3, out: V3, len: f64 },
}

impl Cross<'_> {
    /// Its name in the records.
    fn name(&self) -> String {
        match self {
            Cross::Round { id, .. } => format!("axis {id}"),
            Cross::Beside { plane, .. } => format!("scaffold face plane {plane}, beside a straight piece"),
        }
    }

    /// The way its heights run: the axis, or the plane's normal.
    fn up(&self) -> V3 {
        match self {
            Cross::Round { axis, .. } => axis.direction,
            Cross::Beside { up, .. } => *up,
        }
    }

    /// A point's place in it: its height, and its radius round the axis or its distance out from the piece.
    fn place(&self, p: V3) -> (f64, f64) {
        match self {
            Cross::Round { axis, .. } => axial(p, axis.point, axis.direction),
            Cross::Beside { from, up, out, .. } => {
                let d = sub(p, *from);
                (dot(d, *up), dot(d, *out))
            }
        }
    }
}

/// A ring beside a straight piece holds at least this many vertices: a wall beside it may be meshed in two facets,
/// its rings the piece's two ends.
const BESIDE_RING_POINTS: usize = 2;

/// An edge of the mesh along a ring of a section: its key and ends (welded), the section's facet along it, and the
/// facet across it.
type RingEdge = (EdgeKey, V3, V3, usize, usize);

/// A ring of a section's path where its pieces meet, or where the path ends (`end`): the mesh's edges along it.
struct Joint {
    edges: Vec<RingEdge>,
    end: bool,
}

/// A section's path as the scaffold planes read it: the way its heights run, and its joints in order along it.
struct Chain {
    up: V3,
    joints: Vec<Joint>,
}

/// THE SECTIONS: the profile of the surfaces across `cut`, read in one pass with two outputs. The facets reached from
/// `seeds` (across their edges, then facet to facet) that it takes, their corners gathered into rings (one place in it
/// within `tol`; PROFILE_RING_POINTS corners at least round an axis, BESIDE_RING_POINTS beside a piece), the rings
/// chained along the facets' edges into paths, and each path read as lines and arcs (pieces) in a half-plane through
/// the axis, or square to the piece. Round an axis, each piece is the surface it sweeps (a line a cylinder, a cone or a
/// flat ring, an arc a torus or a sphere): the votes' (Profile). When recording, each path's rings where its pieces
/// meet and its ends are its joints (Chain): the scaffold planes are read from them (trees). Each path, piece and ring
/// between pieces recorded.
///
/// Round an axis, a facet is taken off the planes (`in_plane`) near it that faces across it (its normal in a plane
/// through it, within PROFILE_FACING); beside a piece, one not parallel to its plane (PARALLEL), along the piece
/// (within its length) and facing across it (within PROFILE_FACING of square to it): a wall, a chamfer or a fillet,
/// whatever plane holds it. `cos_tol` is growth's (grow::tolerances).
#[allow(clippy::too_many_arguments)] // the cross-section, its seeds, the planes' facets, the tolerances and the trace
fn section(
    mesh: &Mesh,
    cut: &Cross,
    seeds: &[usize],
    in_plane: &[bool],
    tol: f64,
    cos_tol: f64,
    trace: &Trace,
    watch: &Watch,
) -> (Vec<Profile>, Vec<Chain>) {
    let (mut out, mut chains) = (Vec::new(), Vec::new());
    let dir = cut.up();
    let hr = |p: V3| cut.place(p);
    let round = matches!(cut, Cross::Round { .. });
    let cos_par = PARALLEL.to_radians().cos();
    let takes = |t: usize| {
        if mesh.degenerate[t] {
            return false;
        }
        match cut {
            Cross::Round { axis: a, .. } => {
                if in_plane[t] || !(0..3).all(|k| a.near(mesh.corner(t, k))) {
                    return false;
                }
                let radial = sub(mesh.centroids[t], add(a.point, scale(dir, dot(sub(mesh.centroids[t], a.point), dir))));
                norm(radial) > tol && dot(mesh.normals[t], normalize(cross(dir, radial))).abs() <= PROFILE_FACING
            }
            Cross::Beside { from, dir: along, len, .. } => {
                dot(mesh.normals[t], dir).abs() < cos_par
                    && dot(mesh.normals[t], *along).abs() <= PROFILE_FACING
                    && (0..3).all(|k| (-tol..=len + tol).contains(&dot(sub(mesh.corner(t, k), *from), *along)))
            }
        }
    };
    let tris = reach(mesh, seeds, takes, watch);
    // each path drawn in a half-plane: round an axis, through the middle of the turn its own facets cover (the widest
    // gap between their corners round it left out: two features round one axis may lie at different turns); beside a
    // piece, square to it
    let (u0, n0) = (perp(dir), normalize(cross(perp(dir), dir)));
    let frame = |of: &[usize]| match cut {
        Cross::Round { axis: a, .. } => {
            let points = of.iter().flat_map(|&t| (0..3).map(move |k| mesh.corner(t, k)));
            let (_, between, wrap) = gaps_round(points, a.point, u0, n0, false, watch);
            // the widest gap, the one across the turn's start on a tie
            let gap = watch.watched(between).fold(wrap, |g, x| if x.0 > g.0 { x } else { g });
            let mid = gap.1 + (std::f64::consts::TAU - gap.0) / 2.0;
            (a.point, add(scale(u0, mid.cos()), scale(n0, mid.sin())))
        }
        Cross::Beside { from, out, .. } => (*from, *out),
    };
    let name = cut.name();
    let quant = weld_quant(mesh);
    let min_ring = if round { PROFILE_RING_POINTS } else { BESIDE_RING_POINTS };
    for (pid, path) in watch.watched(ring_paths(mesh, &tris, &hr, tol, min_ring, watch).into_iter().enumerate()) {
        let (path_tris, closed) = (path.tris, path.closed);
        let (o, u) = frame(&path_tris);
        let normal = normalize(cross(u, dir));
        let at = |(h, r): (f64, f64)| add(o, add(scale(dir, h), scale(u, r)));
        let points: Vec<V3> = watch.watched(&path.rings).map(|&x| at(x)).collect();
        // stopped: the points may be short
        if watch.stopped() {
            break;
        }
        trace.record(|| {
            let what = format!("{name}'s profile {pid}: {} rings{}", path.rings.len(), if closed { ", closed" } else { "" });
            drawn(Step::Profiles, Figure::Polyline { points: points.clone(), closed }, &path_tris, what, Outcome::Taken)
        });
        // an open profile's ends: the way the plane beyond each goes, from its first and last ring to the farthest point of
        // a plane facet beside it
        let beyond = |ring: Option<&(f64, f64)>| -> Option<V3> {
            let &(h0, r0) = ring?;
            let on = |(h, r): (f64, f64)| (h - h0).abs() <= tol && (r - r0).abs() <= tol;
            let mut best: Option<(f64, (f64, f64))> = None;
            for &t in watch.watched(&path_tris) {
                for e in &mesh.adjacency[t] {
                    let u = e.neighbor;
                    // a sketched plane's facet (round an axis), or a flat one square to the heights (a floor too small
                    // to sketch)
                    let flat = (round && in_plane.get(u).copied().unwrap_or(false))
                        || (path_tris.binary_search(&u).is_err() && mesh.normals.get(u).is_some_and(|&n| dot(n, dir).abs() >= cos_tol));
                    if !flat || !(0..3).any(|k| on(hr(mesh.corner(u, k)))) {
                        continue;
                    }
                    // its corners, and its centre: a plane all of whose vertices lie on the ring (a disc, turned about the
                    // axis) goes off it only inside them
                    let c = [mesh.corner(u, 0), mesh.corner(u, 1), mesh.corner(u, 2)];
                    let centre = scale(add(add(c[0], c[1]), c[2]), 1.0 / 3.0);
                    for p in [c[0], c[1], c[2], centre] {
                        let (h, r) = hr(p);
                        let d = (h - h0).hypot(r - r0);
                        if !on((h, r)) && best.is_none_or(|b| d > b.0) {
                            best = Some((d, (h, r)));
                        }
                    }
                }
            }
            let (_, far) = best?;
            Some(normalize(sub(at(far), at((h0, r0)))))
        };
        let ends_dir = if closed { (None, None) } else { (beyond(path.rings.first()).map(neg), beyond(path.rings.last())) };
        // the same in height and radius, for the arcs read through the vertices between rings
        let in_hr = |v: V3| (dot(v, dir), dot(v, u));
        let ends_hr = (ends_dir.0.map(in_hr), ends_dir.1.map(in_hr));
        let mut ends: Vec<V3> = Vec::new();
        let mut joints_at: Vec<usize> = Vec::new();
        for (figure, edges_of) in watch.watched(pieces(&points, closed, normal, tol, ends_dir, watch)) {
            // a line whose vertices between its rings lie on an arc is that arc, at the tolerance it holds them within
            let read = figure.clone();
            let (figure, own) = bridged_arc(figure, &edges_of, &path.rings, &path.bridged, ends_hr, &at, tol, watch);
            let through_bridge = figure != read;
            if let Cross::Round { id, axis } = cut
                && let Some(surface) = swept(&figure, axis, &hr, own).filter(|s| surface_plausible(s, mesh))
            {
                let held: Vec<usize> = watch.watched(&path_tris).copied().filter(|&t| holds_facet(t, mesh, &surface, own, cos_tol)).collect();
                if !held.is_empty() {
                    out.push(Profile { surface, tris: held, axis: *id, tol: own });
                }
            }
            if !trace.is_on() {
                continue;
            }
            let what = match &figure {
                Figure::Line { from, to } => {
                    let ((h1, r1), (h2, r2)) = (hr(*from), hr(*to));
                    let kind = if (r1 - r2).abs() <= tol {
                        if round { format!("a cylinder of radius {:.4}", (r1 + r2) / 2.0) } else { "a wall".to_string() }
                    } else if (h1 - h2).abs() <= tol {
                        if round { format!("a flat ring from radius {:.4} to {:.4}", r1.min(r2), r1.max(r2)) } else { "a flat".to_string() }
                    } else {
                        let angle = (r2 - r1).abs().atan2((h2 - h1).abs()).to_degrees();
                        if round { format!("a cone, half angle {angle:.2} degrees") } else { format!("a chamfer, {angle:.2} degrees off the wall") }
                    };
                    format!("{name}, profile {pid}: {kind}, {:.4} long, {} steps", norm(sub(*to, *from)), edges_of.len())
                }
                Figure::Arc { center, radius, sweep, .. } => {
                    let kind = if !round {
                        "a fillet"
                    } else if hr(*center).1 <= tol {
                        "a sphere"
                    } else {
                        "a torus"
                    };
                    format!(
                        "{name}, profile {pid}: {kind}, profile radius {radius:.4} through {:.1} degrees, {} steps{}",
                        sweep.to_degrees(),
                        edges_of.len(),
                        if through_bridge { format!(", through the vertices between its rings, within {own:.3e}") } else { String::new() }
                    )
                }
                Figure::Circle { radius, .. } => format!("{name}, profile {pid}: a whole torus, profile radius {radius:.4}"),
                _ => format!("{name}, profile {pid}"),
            };
            if let Some(&e) = edges_of.first() {
                ends.push(points[e % points.len()]);
                joints_at.push(e % points.len());
            }
            if let Some(&e) = edges_of.last() {
                ends.push(points[(e + 1) % points.len()]);
                joints_at.push((e + 1) % points.len());
            }
            trace.record(|| drawn(Step::Profiles, figure, &path_tris, what, Outcome::Taken));
        }
        if !trace.is_on() {
            continue;
        }
        // its joints in order along it: the mesh's edges along each ring where its pieces meet or it ends
        joints_at.sort_unstable();
        joints_at.dedup();
        let last = path.rings.len().saturating_sub(1);
        let joints: Vec<Joint> = watch
            .watched(&joints_at)
            .filter_map(|&k| {
                let &(h0, r0) = path.rings.get(k)?;
                let on = |p: V3| {
                    let (h, r) = hr(p);
                    (h - h0).abs() <= tol && (r - r0).abs() <= tol
                };
                Some(Joint { edges: ring_edges(mesh, &path_tris, on, quant, watch), end: !closed && (k == 0 || k == last) })
            })
            .collect();
        chains.push(Chain { up: dir, joints });
        // the rings where its pieces meet and end: round an axis, each over the turn its own corners cover (the widest gap
        // between them round the axis left out; all the way round when that gap is a step as even as the rest,
        // ARC_STEP_SPREAD); beside a piece, along it
        let corners_all: Vec<V3> = watch.watched(&path_tris).flat_map(|&t| (0..3).map(move |k| mesh.corner(t, k))).collect();
        let turn_of = |h: f64, r: f64| {
            let on_ring = watch.watched(&corners_all).copied().filter(|&p| {
                let (h2, r2) = hr(p);
                (h - h2).abs() <= tol && (r - r2).abs() <= tol
            });
            let (first, mut gaps, wrap) = gaps_round(on_ring, o, u, normal, true, watch);
            gaps.push(wrap);
            // the widest gap, the first of them on a tie
            let gap = watch.watched(&gaps).copied().fold((0.0, first), |g, x| if x.0 > g.0 { x } else { g });
            (gaps.len() > 2 && even_steps(gaps.iter().map(|g| g.0), watch), std::f64::consts::TAU - gap.0, gap.1)
        };
        ends.sort_by(|p, q| hr(*p).0.total_cmp(&hr(*q).0).then(hr(*p).1.total_cmp(&hr(*q).1)));
        ends.dedup_by(|p, q| norm(sub(*p, *q)) <= tol);
        for p in watch.watched(ends) {
            let (h, r) = hr(p);
            trace.record(|| {
                let figure = match cut {
                    Cross::Round { .. } => {
                        let (whole, sweep, from_turn) = turn_of(h, r);
                        let center = add(o, scale(dir, h));
                        if whole {
                            Figure::Circle { center, normal: dir, radius: r }
                        } else {
                            let from = add(center, scale(add(scale(u, from_turn.cos()), scale(normal, from_turn.sin())), r));
                            Figure::Arc { center, normal: cross(u, normal), radius: r, from, sweep }
                        }
                    }
                    Cross::Beside { dir: along, len, .. } => Figure::Line { from: at((h, r)), to: add(at((h, r)), scale(*along, *len)) },
                };
                let what = if round {
                    format!("{name}, profile {pid}: a ring of radius {r:.4} at {h:.4} along the axis")
                } else {
                    format!("{name}, profile {pid}: a ring {h:.4} up and {r:.4} out")
                };
                drawn(Step::Profiles, figure, &[], what, Outcome::Taken)
            });
        }
    }
    (out, chains)
}

/// The edges of `tris` whose both ends are `on` a ring, each with the facet across it (none for an edge of the mesh's
/// boundary).
fn ring_edges(mesh: &Mesh, tris: &[usize], on: impl Fn(V3) -> bool, quant: f64, watch: &Watch) -> Vec<RingEdge> {
    let mut out = Vec::new();
    for &t in watch.watched(tris) {
        for k in 0..3 {
            let (a, b) = (mesh.corner(t, k), mesh.corner(t, (k + 1) % 3));
            let (ka, kb) = (weld_key(a, quant), weld_key(b, quant));
            if ka == kb || !on(a) || !on(b) {
                continue;
            }
            let key = if ka < kb { (ka, kb) } else { (kb, ka) };
            let across = mesh.adjacency[t].iter().map(|x| x.neighbor).find(|&u| shared_edge(mesh, t, u, quant).is_some_and(|e| e.0 == key));
            if let Some(u) = across {
                out.push((key, a, b, t, u));
            }
        }
    }
    out
}

/// The facets reached from `from`'s neighbours, facet to facet, each one `ok` passes (sorted).
fn reach(mesh: &Mesh, from: &[usize], ok: impl Fn(usize) -> bool, watch: &Watch) -> Vec<usize> {
    let mut reached = HashSet::new();
    let mut stack: Vec<usize> = watch.watched(from).flat_map(|&f| mesh.adjacency[f].iter().map(|e| e.neighbor)).filter(|&t| ok(t)).collect();
    while let Some(t) = stack.pop() {
        if watch.ticks(1) {
            break;
        }
        if reached.insert(t) {
            stack.extend(mesh.adjacency[t].iter().map(|e| e.neighbor).filter(|&u| !reached.contains(&u) && ok(u)));
        }
    }
    let mut tris: Vec<usize> = watch.watched(reached).collect();
    tris.sort_unstable();
    tris
}

/// `plane`'s normal, turned the way `region`'s facets face.
fn facing(plane: &Surface, region: &[usize], mesh: &Mesh) -> V3 {
    region.first().map_or([0.0, 0.0, 1.0], |&t| {
        let n = plane.normal(mesh.centroids[t]);
        if dot(n, mesh.normals[t]) < 0.0 { neg(n) } else { n }
    })
}

/// The plane grown from facet `t` over the facets not `closed` it holds: its own plane, fitted again once it holds
/// enough to fit, then its tolerance mapped (tolerance_mapped). With how many distinct points (`points`) the facets
/// have.
fn plane_from(t: usize, mesh: &Mesh, closed: &[bool], tol: f64, cos_tol: f64, watch: &Watch) -> (Surface, Vec<usize>, usize) {
    let own = Surface::Plane { origin: mesh.centroids[t], normal: mesh.normals[t] };
    let region = grown(&[t], mesh, &own, closed, tol, cos_tol, watch);
    let n = points(&region, mesh, watch);
    let (plane, region) = if n >= SMALL_PLANE_POINTS
        && let Some(f) = fit_region_as(Kind::Plane, &region, mesh, watch)
        && watch.watched(&region).all(|&u| holds_facet(u, mesh, &f.surface, tol, cos_tol))
    {
        (f.surface, grown(&region, mesh, &f.surface, closed, tol, cos_tol, watch))
    } else {
        (own, region)
    };
    let n = points(&region, mesh, watch);
    if n < SMALL_PLANE_POINTS {
        return (plane, region, n);
    }
    let (plane, region) = tolerance_mapped(plane, region, mesh, watch);
    let n = points(&region, mesh, watch);
    (plane, region, n)
}

/// The share of a plane's facets (by their perimeters) or of its loop's edges (by their lengths), the nearest to it,
/// its own tolerance is read from (tolerance_mapped, edges_mapped).
const MAPPED_SHARE: f64 = 0.5;
/// The least a loop plane's own tolerance is: this share of the mesh's (`Mesh::exact`). A mesher leaves a loop's
/// vertices a micrometre or so off its plane; a face plane's floor stays MAPPED_FLOOR.
const LOOP_FLOOR: f64 = 0.5;
/// The fewest of a face plane's facets, and of a loop plane's edges, that share is.
const MAPPED_FACETS: usize = 2;
const MAPPED_EDGES: usize = 3;
/// The plane's own tolerance: this many times the farthest of those nearest facets.
const MAPPED_MARGIN: f64 = 1.2;
/// The least a plane's own tolerance is, x the diagonal: a plane its facets lie on exactly still holds them through
/// the floats' rounding.
const MAPPED_FLOOR: f64 = 1e-9;

/// How many of `by` (each its distance from a plane and its weight, the nearest first) are the nearest share: the
/// fewest whose weights reach MAPPED_SHARE of all of them, `least` at least (all, when there are fewer).
fn nearest_share(by: &[(f64, f64)], least: usize, watch: &Watch) -> usize {
    let total: f64 = watch.watched(by).map(|x| x.1).sum();
    let (mut sum, mut keep) = (0.0, 0);
    for x in watch.watched(by) {
        if keep >= least && sum >= MAPPED_SHARE * total {
            break;
        }
        sum += x.1;
        keep += 1;
    }
    keep.min(by.len())
}

/// A plane's facets (`region`, on `plane`) by their own tolerance: each one's farthest corner from the plane; the
/// nearest half (MAPPED_SHARE of their perimeters, MAPPED_FACETS at least) kept and the plane fitted again on them; the farthest of those from it, x MAPPED_MARGIN,
/// the plane's tolerance; the facets of the other half within it taken back, the rest no part of the plane. Returns
/// the plane and its facets (sorted).
fn tolerance_mapped(plane: Surface, region: Vec<usize>, mesh: &Mesh, watch: &Watch) -> (Surface, Vec<usize>) {
    let off = |s: &Surface, u: usize| (0..3).map(|k| s.distance(mesh.corner(u, k)).abs()).fold(0.0, f64::max);
    let mut by: Vec<(f64, usize)> = watch.watched(&region).map(|&u| (off(&plane, u), u)).collect();
    by.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let perimeter = |u: usize| (0..3).map(|k| norm(sub(mesh.corner(u, (k + 1) % 3), mesh.corner(u, k)))).sum::<f64>();
    let weighed: Vec<(f64, f64)> = watch.watched(&by).map(|x| (x.0, perimeter(x.1))).collect();
    let keep = nearest_share(&weighed, MAPPED_FACETS, watch);
    let near: Vec<usize> = watch.watched(by.iter().take(keep)).map(|x| x.1).collect();
    // stopped: the facets may be short
    if watch.stopped() || near.is_empty() {
        return (plane, region);
    }
    let mut sorted = near.clone();
    sorted.sort_unstable();
    let plane = fit_region_as(Kind::Plane, &sorted, mesh, watch).map_or(plane, |f| f.surface);
    let own = watch.watched(&near).map(|&u| off(&plane, u)).fold(0.0, f64::max) * MAPPED_MARGIN;
    let own = own.max(MAPPED_FLOOR * mesh.diagonal);
    let rest = watch.watched(by.iter().skip(keep)).map(|x| x.1).filter(|&u| off(&plane, u) <= own);
    let mut out: Vec<usize> = near.iter().copied().chain(rest).collect();
    out.sort_unstable();
    (plane, out)
}

/// A loop plane's edges by their own tolerance, as a face plane's facets are (tolerance_mapped): each edge (from a
/// point of `points` to the next, round the loop) by its farther end from the plane through `origin` square to `normal`;
/// the nearest half (MAPPED_SHARE of their lengths, MAPPED_EDGES at least) kept and the plane fitted again through
/// their ends; the farthest of those from it, x MAPPED_MARGIN, the plane's tolerance; the edges of the other half
/// within it taken back, the rest no part of the plane. Returns the plane and whether each edge is part of it.
fn edges_mapped(points: &[V3], (origin, normal): (V3, V3), floor: f64, watch: &Watch) -> ((V3, V3), Vec<bool>) {
    let n = points.len();
    let ends = |k: usize| (points[k], points[(k + 1) % n]);
    let off = |(o, m): (V3, V3), k: usize| {
        let (a, b) = ends(k);
        dot(sub(a, o), m).abs().max(dot(sub(b, o), m).abs())
    };
    let mut by: Vec<(f64, usize)> = watch.indices(n).map(|k| (off((origin, normal), k), k)).collect();
    by.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let weighed: Vec<(f64, f64)> = watch.watched(&by).map(|x| (x.0, norm(sub(ends(x.1).1, ends(x.1).0)))).collect();
    let keep = nearest_share(&weighed, MAPPED_EDGES, watch);
    // stopped: the edges may be short
    if watch.stopped() || keep == 0 {
        return ((origin, normal), vec![true; n]);
    }
    let near: Vec<usize> = watch.watched(by.iter().take(keep)).map(|x| x.1).collect();
    let through: Vec<V3> = watch.watched(&near).flat_map(|&k| [ends(k).0, ends(k).1]).collect();
    let plane = plane_through(&through, 0.0, watch).map_or((origin, normal), |(o, m)| (o, if dot(m, normal) < 0.0 { neg(m) } else { m }));
    let own = (watch.watched(&near).map(|&k| off(plane, k)).fold(0.0, f64::max) * MAPPED_MARGIN).max(floor);
    let kept = watch.indices(n).map(|k| off(plane, k) <= own).collect();
    (plane, kept)
}

/// A plane no wider across than this many of the chords the curved surface beyond it is meshed in is a band of it.
const BAND_CHORDS: f64 = 4.0;

/// Whether plane `plane`'s `region` is a band of a curved face (a chord of a fillet, a patch of a sphere meshed flat):
/// its outline turns smoothly (SHARP_ANGLE or less) into the facets beyond all round, and either it is no wider across
/// than BAND_CHORDS chords of the surface beyond (a chord as wide as the turn at its edge over that surface's
/// curvature), or one curved surface holds it and those facets beyond it (within `tol`, facing as they do). A face
/// meeting tangent fillets all round is no band: it is many of their chords wide, and a curved surface through it and
/// their first chords bends too little over it to turn into them.
fn band(plane: &Surface, region: &[usize], mesh: &Mesh, tol: f64, cos_tol: f64, watch: &Watch) -> bool {
    let mut inside: Vec<usize> = watch.watched(region).copied().collect();
    inside.sort_unstable();
    let mut beyond: Vec<usize> = Vec::new();
    let mut turn: f64 = 0.0;
    for &t in watch.watched(&inside) {
        for e in &mesh.adjacency[t] {
            if inside.binary_search(&e.neighbor).is_ok() {
                continue;
            }
            if e.angle > SHARP_ANGLE {
                return false;
            }
            turn = turn.max(e.angle);
            beyond.push(e.neighbor);
        }
    }
    if beyond.is_empty() || watch.stopped() {
        return false;
    }
    // its width across (the least spread of its corners in the plane) against the chord of the surface beyond: the
    // turn at its edge over that surface's curvature (the median of the facets beyond, the larger principal one)
    let curvature = &mesh.curvature;
    let mut bends: Vec<f64> = watch
        .watched(&beyond)
        .filter(|&&u| curvature.valid.get(u).copied().unwrap_or(false))
        .filter_map(|&u| Some(curvature.k1.get(u)?.abs().max(curvature.k2.get(u)?.abs())))
        .collect();
    bends.sort_by(|a, b| a.total_cmp(b));
    if let Some(&bend) = bends.get(bends.len() / 2)
        && bend > 0.0
        && let Surface::Plane { origin, normal } = *plane
    {
        let chord = turn.to_radians() / bend;
        let width = width_across(&inside, mesh, origin, normal, watch);
        if width <= BAND_CHORDS * chord {
            return true;
        }
    }
    inside.extend(beyond);
    inside.sort_unstable();
    inside.dedup();
    [Kind::Cylinder, Kind::Sphere, Kind::Torus, Kind::Cone].into_iter().any(|kind| {
        fit_region_as(kind, &inside, mesh, watch)
            .is_some_and(|f| surface_plausible(&f.surface, mesh) && watch.watched(&inside).all(|&u| holds_facet(u, mesh, &f.surface, tol, cos_tol)))
    })
}

/// How wide `region` is across, on the plane through `origin` with `normal`: the spread of its corners along the
/// plane's direction they spread least in (the second principal axis of their spread in it).
fn width_across(region: &[usize], mesh: &Mesh, origin: V3, normal: V3, watch: &Watch) -> f64 {
    let u = perp(normal);
    let v = cross(normal, u);
    let corners: Vec<(f64, f64)> = watch
        .watched(region)
        .flat_map(|&t| (0..3).map(move |k| mesh.corner(t, k)))
        .map(|p| {
            let d = sub(p, origin);
            (dot(d, u), dot(d, v))
        })
        .collect();
    let n = corners.len().max(1) as f64;
    let (mx, my) = corners.iter().fold((0.0, 0.0), |m, &(x, y)| (m.0 + x / n, m.1 + y / n));
    let (mut sxx, mut syy, mut sxy) = (0.0, 0.0, 0.0);
    for &(x, y) in watch.watched(&corners) {
        sxx += (x - mx) * (x - mx);
        syy += (y - my) * (y - my);
        sxy += (x - mx) * (y - my);
    }
    // the direction of most spread, and across it
    let angle = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    let (cx, cy) = (-angle.sin(), angle.cos());
    let (lo, hi) = watch.watched(&corners).fold((f64::MAX, f64::MIN), |(lo, hi), &(x, y)| {
        let d = x * cx + y * cy;
        (lo.min(d), hi.max(d))
    });
    if hi >= lo { hi - lo } else { 0.0 }
}

/// The axes the curves turn round, found as the curves are: each curve's line (through its centre along its normal)
/// joins the first axis it lies on (parallel, and within AXIS_SLACK tolerances of it across the part), else starts
/// one. An axis is kept with two curves round it at least (a hole's two rims, a boss's corners at both ends), one whole
/// circle (a blind hole's rim) or one arc of AXIS_ARC_TURN or more (a rounded corner): a shorter arc alone is too
/// little, as any smooth curve reads as arcs piece by piece. A kept axis's profiles are read (`flush`) as soon as it is
/// kept, and again when a curve takes it further (along it, or wider) or starts beside facets no profile or plane holds
/// yet; `covered`: the facets its profiles hold, which the searches after leave alone.
struct Turning {
    axes: Vec<Axis>,
    whole: Vec<bool>,
    stale: Vec<bool>,
    /// Each axis's profiles as last read, and what reading them recorded.
    read: Vec<(Vec<Profile>, Vec<Built>, Vec<Chain>)>,
    covered: Vec<bool>,
    slack: f64,
    angle: f64,
}

impl Turning {
    fn new(mesh: &Mesh) -> Self {
        let (slack, angle) = axis_slack(mesh);
        Turning { axes: Vec::new(), whole: Vec::new(), stale: Vec::new(), read: Vec::new(), covered: vec![false; mesh.count], slack, angle }
    }

    fn kept(&self, i: usize) -> bool {
        self.axes.get(i).is_some_and(|a| a.curves >= 2) || self.whole.get(i).copied().unwrap_or(false)
    }

    /// Curve `c` added to its axis. True when a kept axis is to be read again. `in_plane`: the planes' facets so far,
    /// to tell which facets beside the curve a profile could start from (None: before any axis is read).
    fn add(&mut self, c: Curve, mesh: &Mesh, in_plane: Option<&[bool]>, watch: &Watch) -> bool {
        // one sense for each direction: its largest component positive
        let big = (0..3).max_by(|&a, &b| c.normal[a].abs().total_cmp(&c.normal[b].abs())).unwrap_or(2);
        let dir = if c.normal[big] < 0.0 { neg(c.normal) } else { c.normal };
        let wide = c.whole || c.sweep >= AXIS_ARC_TURN.to_radians();
        let on = watch.watched(&self.axes).position(|a| a.holds_line(c.center, dir, self.slack, self.angle));
        let i = match on {
            Some(i) => {
                let covered = &self.covered;
                let Some(a) = self.axes.get_mut(i) else { return false };
                let h = dot(sub(c.center, a.point), a.direction);
                let further = h < a.from || h > a.to || c.radius > a.radius;
                a.from = a.from.min(h);
                a.to = a.to.max(h);
                a.radius = a.radius.max(c.radius);
                a.curves += 1;
                // beside a facet no plane and no profile holds: a profile may start there
                let free = |u: usize| !covered.get(u).copied().unwrap_or(true);
                let fresh = in_plane.is_none_or(|planar| {
                    watch
                        .watched(&c.facets)
                        .any(|&f| mesh.adjacency[f].iter().any(|e| !planar.get(e.neighbor).copied().unwrap_or(true) && free(e.neighbor)))
                });
                a.facets.extend(&c.facets);
                self.whole[i] |= wide;
                self.stale[i] |= further || fresh;
                i
            }
            None => {
                self.axes.push(Axis { point: c.center, direction: dir, from: 0.0, to: 0.0, radius: c.radius, curves: 1, facets: c.facets });
                self.whole.push(wide);
                self.stale.push(true);
                self.read.push((Vec::new(), Vec::new(), Vec::new()));
                self.axes.len() - 1
            }
        };
        self.kept(i) && self.stale[i]
    }

    /// The kept axes changed since they were last read read again (their profiles, `in_plane` the planes' facets so
    /// far), and the facets their profiles hold covered.
    fn flush(&mut self, mesh: &Mesh, in_plane: &[bool], tol: f64, cos_tol: f64, trace: &Trace, watch: &Watch) {
        let mut changed = false;
        // each recorded under the number it will have: the kept axes before it
        let mut id = 0;
        for i in watch.indices(self.axes.len()) {
            if !self.kept(i) {
                continue;
            }
            if self.stale[i] {
                let aside = trace.aside();
                let a = &self.axes[i];
                let (found, chains) = section(mesh, &Cross::Round { id, axis: a }, &a.facets, in_plane, tol, cos_tol, &aside, watch);
                self.read[i] = (found, aside.into_built(), chains);
                self.stale[i] = false;
                changed = true;
            }
            id += 1;
        }
        if !changed || watch.stopped() {
            return;
        }
        for c in watch.watched(self.covered.iter_mut()) {
            *c = false;
        }
        for (found, _, _) in watch.watched(&self.read) {
            for p in watch.watched(found) {
                for &t in watch.watched(&p.tris) {
                    if let Some(c) = self.covered.get_mut(t) {
                        *c = true;
                    }
                }
            }
        }
    }

    /// Whether `curves` alone give an axis (kept as `add` keeps one) with a profile round it holding facets: the
    /// profiles read without recording, `in_plane` the planes' facets.
    fn projects(&self, curves: &[Curve], mesh: &Mesh, in_plane: &[bool], tol: f64, cos_tol: f64, watch: &Watch) -> bool {
        let mut trial = Turning {
            axes: Vec::new(),
            whole: Vec::new(),
            stale: Vec::new(),
            read: Vec::new(),
            covered: Vec::new(),
            slack: self.slack,
            angle: self.angle,
        };
        for c in watch.watched(curves) {
            trial.add(c.clone(), mesh, None, watch);
        }
        watch.indices(trial.axes.len()).any(|i| {
            let a = &trial.axes[i];
            trial.kept(i)
                && section(mesh, &Cross::Round { id: 0, axis: a }, &a.facets, in_plane, tol, cos_tol, &Trace::off(), watch)
                    .0
                    .iter()
                    .any(|p| !p.tris.is_empty())
        })
    }

    /// The kept axes, numbered in order, each recorded with the facets along its curves, their profiles, and their
    /// sections' paths (when recording).
    fn finish(self, trace: &Trace, watch: &Watch) -> (Vec<Axis>, Vec<Profile>, Vec<Chain>) {
        let kept: Vec<bool> = watch.map_indices(self.axes.len(), |i| self.kept(i));
        let mut axes = Vec::new();
        let mut found = Vec::new();
        let mut records = Vec::new();
        let mut chains = Vec::new();
        for ((a, keep), (read, built, paths)) in watch.watched(self.axes.into_iter().zip(kept).zip(self.read)) {
            if !keep {
                continue;
            }
            let id = axes.len();
            trace.record(|| {
                let what = format!("axis {id}: round {} curve{}, radius up to {:.4}", a.curves, if a.curves == 1 { "" } else { "s" }, a.radius);
                let pad = a.radius;
                let figure = Figure::Axis { point: a.point, direction: a.direction, from: a.from - pad, to: a.to + pad };
                drawn(Step::Axes, figure, &a.facets, what, Outcome::Taken)
            });
            records.extend(built);
            chains.extend(paths);
            found.extend(read.into_iter().map(|p| Profile { axis: id, ..p }));
            axes.push(a);
        }
        trace.extend(records);
        (axes, found, chains)
    }
}

/// How many of `s`'s parameters a known axis describes: a cylinder's, cone's or torus's own axis on one (its
/// direction and its place across it: 4), a sphere's centre on one (its place across it: 2); else none. On one: parallel
/// and within AXIS_SLACK tolerances of it across the part, as the curves round one axis are.
pub(crate) fn axis_described(s: &Surface, mesh: &Mesh, axes: &[Axis], watch: &Watch) -> usize {
    if axes.is_empty() {
        return 0;
    }
    let (slack, angle) = axis_slack(mesh);
    match *s {
        Surface::Cylinder { axis, point, .. } | Surface::Cone { axis, apex: point, .. } | Surface::Torus { axis, center: point, .. } => {
            if watch.watched(axes).any(|a| a.holds_line(point, axis, slack, angle)) { 4 } else { 0 }
        }
        Surface::Sphere { center, .. } => {
            if watch.watched(axes).any(|a| axial(center, a.point, a.direction).1 <= slack) {
                2
            } else {
                0
            }
        }
        Surface::Plane { .. } => 0,
    }
}

/// The axes near any of `seed`'s facets (AXIS_REACH), as indices into `axes`.
pub(crate) fn axes_near(seed: &[usize], mesh: &Mesh, axes: &[Axis], watch: &Watch) -> Vec<usize> {
    watch.indices(axes.len()).filter(|&a| watch.watched(seed).any(|&t| axes[a].near(mesh.centroids[t]))).collect()
}

/// The planes' tolerance in model units (SKETCH_TOL x the diagonal).
fn sketch_tol(mesh: &Mesh) -> f64 {
    SKETCH_TOL * mesh.diagonal
}

/// The distinct corners of `tris`.
fn points(tris: &[usize], mesh: &Mesh, watch: &Watch) -> usize {
    let quant = weld_quant(mesh);
    watch.watched(tris).flat_map(|&t| (0..3).map(move |k| weld_key(mesh.corner(t, k), quant))).collect::<HashSet<_>>().len()
}

/// A surface of revolution of `kind` about `axis`, fitted on the distinct corners of `tris` in (height, radius)
/// about it: a cylinder their mean radius, a cone the line through them, a sphere the circle centred on the axis, a
/// torus any circle (least squares, algebraic). None for a plane, too few corners or a degenerate fit.
pub(crate) fn about(kind: Kind, tris: &[usize], mesh: &Mesh, axis: &Axis, watch: &Watch) -> Option<Surface> {
    let mut seen = HashSet::new();
    let mut hr: Vec<(f64, f64)> = Vec::new();
    for &t in watch.watched(tris) {
        for k in 0..3 {
            let q = mesh.corner(t, k);
            if seen.insert(exact_key(q)) {
                hr.push(axial(q, axis.point, axis.direction));
            }
        }
    }
    if hr.len() < 4 {
        return None;
    }
    let n = hr.len() as f64;
    let (o, a) = (axis.point, axis.direction);
    let at = |h: f64| add(o, scale(a, h));
    let s = match kind {
        Kind::Plane => return None,
        Kind::Cylinder => Surface::Cylinder { axis: a, point: o, radius: watch.watched(&hr).map(|p| p.1).sum::<f64>() / n },
        Kind::Cone => {
            // r = c + m h
            let (sh, sr) = watch.watched(&hr).fold((0.0, 0.0), |s, p| (s.0 + p.0, s.1 + p.1));
            let (mh, mr) = (sh / n, sr / n);
            let (shh, shr) = watch.watched(&hr).fold((0.0, 0.0), |s, p| (s.0 + (p.0 - mh) * (p.0 - mh), s.1 + (p.0 - mh) * (p.1 - mr)));
            if !(shh > 0.0) {
                return None;
            }
            let m = shr / shh;
            if !(m.abs() > 1e-9) {
                return None;
            }
            let apex = at(mh - mr / m);
            Surface::Cone { axis: if m > 0.0 { a } else { neg(a) }, apex, half_angle: m.abs().atan() }
        }
        Kind::Sphere => {
            // h^2 + r^2 = 2 h0 h + c
            let (mut m, mut b) = ([[0.0; 2]; 2], [0.0; 2]);
            for &(h, r) in watch.watched(&hr) {
                let row = [2.0 * h, 1.0];
                let y = h * h + r * r;
                for i in 0..2 {
                    b[i] += row[i] * y;
                    for j in 0..2 {
                        m[i][j] += row[i] * row[j];
                    }
                }
            }
            let det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
            if !(det.abs() > 0.0) {
                return None;
            }
            let h0 = (b[0] * m[1][1] - m[0][1] * b[1]) / det;
            let c = (m[0][0] * b[1] - m[1][0] * b[0]) / det;
            let r2 = c + h0 * h0;
            if !(r2 > 0.0) {
                return None;
            }
            Surface::Sphere { center: at(h0), radius: r2.sqrt() }
        }
        Kind::Torus => {
            let (x, minor2) = algebraic_circle(&hr, watch)?;
            if !(minor2 > 0.0 && x[1] > 0.0) {
                return None;
            }
            Surface::Torus { axis: a, center: at(x[0]), major: x[1], minor: minor2.sqrt() }
        }
    };
    (!watch.stopped()).then_some(s)
}

/// The facets joined to `seeds` (through each other), none `taken`, that plane `s` holds.
#[allow(clippy::too_many_arguments)] // the plane, what is taken and the tolerances, as plane_from has them
fn grown(seeds: &[usize], mesh: &Mesh, s: &Surface, taken: &[bool], tol: f64, cos_tol: f64, watch: &Watch) -> Vec<usize> {
    let mut seen: HashSet<usize> = HashSet::new();
    let mut stack: Vec<usize> =
        watch.watched(seeds).copied().filter(|&t| !taken[t] && holds_facet(t, mesh, s, tol, cos_tol) && seen.insert(t)).collect();
    let mut out = Vec::new();
    while let Some(t) = stack.pop() {
        if watch.ticks(1) {
            break;
        }
        out.push(t);
        for e in &mesh.adjacency[t] {
            let u = e.neighbor;
            if !taken[u] && !mesh.degenerate[u] && !seen.contains(&u) && holds_facet(u, mesh, s, tol, cos_tol) {
                seen.insert(u);
                stack.push(u);
            }
        }
    }
    out.sort_unstable();
    out
}

/// A corner's place welded as the mesh's neighbours are (mesh.rs, build_adjacency): to 1e-6 of the diagonal (`quant`,
/// weld_quant), so a seam whose two sides differ in their last bits is no outline.
fn weld_key(p: V3, quant: f64) -> [i64; 3] {
    p.map(|x| (x * quant + 0.5).floor() as i64)
}

/// The steps per unit length weld_key welds to.
fn weld_quant(mesh: &Mesh) -> f64 {
    if mesh.diagonal > 0.0 && mesh.diagonal.is_finite() { 1e6 / mesh.diagonal } else { 1e4 }
}

/// A straight piece of a plane's outline: its ends, the plane's normal, and the plane's facets along it.
struct Edge {
    from: V3,
    to: V3,
    up: V3,
    /// The plane's number (sketch's order).
    plane: usize,
    facets: Vec<usize>,
}

/// A facet or a scaffold plane this nearly parallel (degrees) to a scaffold plane, or to the way a section's heights
/// run, is parallel to it.
const PARALLEL: f64 = 1.0;
/// A scaffold face plane across a section's path's end is the plane it reaches when it is this nearly square (degrees)
/// to the way the section's heights run: an axis read from an outline's circles and arcs may lean a degree or two.
const END_SQUARE: f64 = 5.0;

/// A scaffold plane as the trees read it, of either kind: a scaffold face plane (facets lie on it) or a scaffold loop
/// plane (only a closed loop of the mesh's edges does). Its name in the records ("scaffold face plane 3"), the step that
/// recorded it and its number there, a point on it and its unit normal, its area (its facets', or inside its loop) and
/// centre, the facets it is drawn over (its own, or along its loop), a loop plane's loop (none for a face plane), and
/// whether the trees found it (no earlier stage took it).
struct Level {
    name: String,
    step: Step,
    id: usize,
    origin: V3,
    normal: V3,
    area: f64,
    centre: V3,
    tris: Vec<usize>,
    points: Vec<V3>,
    found: bool,
}

/// Scaffold face plane `id` (`face`) as the trees read it; None for a face on no plane.
fn face_level(mesh: &Mesh, id: usize, face: &Face, watch: &Watch) -> Option<Level> {
    let Surface::Plane { origin, normal } = face.surface else { return None };
    let (mut area, mut sum) = (0.0, [0.0; 3]);
    for &t in watch.watched(&face.tris) {
        let (Some(&a), Some(&c)) = (mesh.areas.get(t), mesh.centroids.get(t)) else { continue };
        area += a;
        sum = add(sum, scale(c, a));
    }
    let centre = if area > 0.0 { scale(sum, 1.0 / area) } else { origin };
    let (name, tris) = (format!("scaffold face plane {id}"), face.tris.clone());
    Some(Level { name, step: Step::ScaffoldFacePlanes, id, origin, normal: normalize(normal), area, centre, tris, points: Vec::new(), found: false })
}

/// Scaffold loop plane `id`, its loop through `points` on the plane through `origin` square to `normal` (unit), along
/// facets `tris`, as the trees read it: its area the loop's, its centre its points' mean.
fn loop_level(id: usize, points: &[V3], origin: V3, normal: V3, tris: &[usize], watch: &Watch) -> Level {
    let first = points.first().copied().unwrap_or(origin);
    let (mut twice, mut sum) = (0.0, [0.0; 3]);
    for (k, &q) in watch.watched(points.iter().enumerate()) {
        let next = points.get(k + 1).copied().unwrap_or(first);
        twice += dot(cross(sub(q, first), sub(next, first)), normal);
        sum = add(sum, q);
    }
    let centre = if points.is_empty() { origin } else { scale(sum, 1.0 / points.len() as f64) };
    let name = format!("scaffold loop plane {id}");
    let (tris, points) = (tris.to_vec(), points.to_vec());
    Level { name, step: Step::ScaffoldLoopPlanes, id, origin, normal, area: twice.abs() / 2.0, centre, tris, points, found: false }
}

/// A mesh edge by its welded ends, the lesser first.
type EdgeKey = ([i64; 3], [i64; 3]);

/// The edge facets `t` and `u` share: its key and its ends (as `t` has them); None when they share no two corners.
fn shared_edge(mesh: &Mesh, t: usize, u: usize, quant: f64) -> Option<(EdgeKey, V3, V3)> {
    let ku = [0, 1, 2].map(|k| weld_key(mesh.corner(u, k), quant));
    let mut ends = (0..3).map(|k| mesh.corner(t, k)).filter(|&c| ku.contains(&weld_key(c, quant)));
    let (a, b) = (ends.next()?, ends.next()?);
    let (ka, kb) = (weld_key(a, quant), weld_key(b, quant));
    Some((if ka < kb { (ka, kb) } else { (kb, ka) }, a, b))
}

/// Ring edges joined end to end into closed loops of three edges or more, each its edges in order (each edge once: a
/// ring met from both its sides has its edges twice).
fn edge_loops(edges: &[RingEdge], watch: &Watch) -> Vec<Vec<usize>> {
    let mut first: HashMap<EdgeKey, usize> = HashMap::new();
    for (i, c) in watch.watched(edges.iter().enumerate()) {
        first.entry(c.0).or_insert(i);
    }
    let mut at: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
    let mut ids: Vec<usize> = watch.watched(first.values()).copied().collect();
    ids.sort_unstable();
    for &i in watch.watched(&ids) {
        let Some(c) = edges.get(i) else { continue };
        at.entry(c.0.0).or_default().push(i);
        at.entry(c.0.1).or_default().push(i);
    }
    let mut used: HashSet<usize> = HashSet::new();
    let mut out = Vec::new();
    for &start in watch.watched(&ids) {
        if used.contains(&start) {
            continue;
        }
        let Some(c) = edges.get(start) else { continue };
        used.insert(start);
        let (home, mut end) = (c.0.0, c.0.1);
        let mut ring = vec![start];
        while end != home && !watch.ticks(1) {
            let Some(&next) = at.get(&end).and_then(|v| v.iter().find(|i| !used.contains(i))) else { break };
            let Some(e) = edges.get(next) else { break };
            used.insert(next);
            ring.push(next);
            end = if e.0.0 == end { e.0.1 } else { e.0.0 };
        }
        if end == home && ring.len() >= 3 {
            out.push(ring);
        }
    }
    out
}

/// The scaffold planes as trees, read from the sections (nothing paints with them yet). Each straight piece of a
/// scaffold face plane's outline has its section read (beside it), as each axis has (round it): their paths run from
/// plane to plane through the rings where they turn. Those rings (and the paths' ends no scaffold face plane lies
/// across), joined where they meet into closed loops on one plane, across pieces and axes, are scaffold loop planes:
/// loop_planes' own, or new ones. Across a path's end a scaffold face plane parallel to the way its heights run lies,
/// or facets parallel to it that no plane holds: a new scaffold face plane grown over them, taken as the sketch takes a
/// face (a big plane, or a small one with an arc or a circle in its outline, no band). Along each path its scaffold
/// planes in order are neighbours; from a root (the largest scaffold face plane in no tree yet, then loop plane), breadth first, a plane's
/// neighbours in no tree yet are its children. Each child's records are marked so (Outcome::Child) with its parent
/// and root, and an arrow recorded from it to its parent. `faces`, `loops`: the scaffold face and loop planes taken,
/// numbering any found after them; `chains`: the paths round the axes; `lines`: the outlines' straight pieces.
#[allow(clippy::too_many_arguments)] // the scaffold planes, their count, the sections, the tolerances and the trace
fn trees(
    mesh: &Mesh,
    mut levels: Vec<Level>,
    (faces, loops): (usize, usize),
    mut chains: Vec<Chain>,
    lines: &[Edge],
    in_plane: &[bool],
    (tol, cos_tol): (f64, f64),
    trace: &Trace,
    watch: &Watch,
) {
    if !trace.is_on() {
        return;
    }
    let quant = weld_quant(mesh);
    // the sections beside the straight pieces
    for e in watch.watched(lines) {
        let len = norm(sub(e.to, e.from));
        if len <= tol {
            continue;
        }
        let dir = scale(sub(e.to, e.from), 1.0 / len);
        let cut = Cross::Beside { plane: e.plane, from: e.from, dir, up: e.up, out: normalize(cross(dir, e.up)), len };
        chains.extend(section(mesh, &cut, &e.facets, in_plane, tol, cos_tol, trace, watch).1);
    }
    // each facet's scaffold face plane, and each loop plane's edges, by index into levels
    let mut owner: Vec<Option<usize>> = vec![None; mesh.count];
    let mut loop_edge: HashMap<EdgeKey, usize> = HashMap::new();
    for (i, l) in watch.watched(levels.iter().enumerate()) {
        for &t in watch.watched(if l.step == Step::ScaffoldFacePlanes { &l.tris[..] } else { &[] }) {
            if let Some(o) = owner.get_mut(t) {
                *o = Some(i);
            }
        }
        for (k, &a) in watch.watched(l.points.iter().enumerate()) {
            let Some(&b) = l.points.get(k + 1).or(l.points.first()) else { continue };
            let (ka, kb) = (weld_key(a, quant), weld_key(b, quant));
            loop_edge.insert(if ka < kb { (ka, kb) } else { (kb, ka) }, i);
        }
    }
    let mut found_faces = faces;
    // each vertex's facets
    let mut facets_at: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
    for t in watch.indices(mesh.count) {
        for k in 0..3 {
            facets_at.entry(weld_key(mesh.corner(t, k), quant)).or_default().push(t);
        }
    }
    // each path's ends: the scaffold face plane its ring lies on, square to the way its heights run (END_SQUARE): one
    // holding a facet at its edges' ends, through both (most of its edges'), grown first where no plane holds the facet
    // across it
    let cos_end = END_SQUARE.to_radians().cos();
    let square = |t: usize, n: V3| !mesh.degenerate[t] && dot(mesh.normals[t], n).abs() >= cos_end;
    let mut ends: HashMap<(usize, usize), usize> = HashMap::new();
    for (c, chain) in watch.watched(chains.iter().enumerate()) {
        for (j, joint) in watch.watched(chain.joints.iter().enumerate()) {
            if !joint.end {
                continue;
            }
            let mut count: HashMap<usize, usize> = HashMap::new();
            for x in watch.watched(&joint.edges) {
                let through = |q: usize| {
                    levels.get(q).is_some_and(|l| {
                        dot(l.normal, chain.up).abs() >= cos_end && [x.1, x.2].iter().all(|&p| dot(sub(p, l.origin), l.normal).abs() <= tol)
                    })
                };
                let at_ends = [x.0.0, x.0.1].into_iter().flat_map(|k| facets_at.get(&k).map(Vec::as_slice).unwrap_or_default());
                let held = watch.watched(at_ends).filter_map(|&t| owner.get(t).copied().flatten()).find(|&q| through(q));
                let u = x.4;
                if held.is_none() && !square(u, chain.up) {
                    continue;
                }
                let q = match held {
                    Some(q) => q,
                    None if owner.get(u).copied().flatten().is_some() => continue,
                    None => {
                        let Some(q) = grown_face(mesh, u, mesh.normals[u], &owner, found_faces, (tol, cos_tol), watch) else { continue };
                        let at = levels.len();
                        for &t in watch.watched(&q.tris) {
                            if let Some(o) = owner.get_mut(t) {
                                *o = Some(at);
                            }
                        }
                        levels.push(q);
                        found_faces += 1;
                        at
                    }
                };
                *count.entry(q).or_default() += 1;
            }
            if let Some((q, _)) = count.into_iter().max_by_key(|&(q, n)| (n, std::cmp::Reverse(q))) {
                ends.insert((c, j), q);
            }
        }
    }
    if watch.stopped() {
        return;
    }
    // the rings where the paths turn and their ends no plane lies across, joined into closed loops on one plane
    let (mut pool, mut ups): (Vec<RingEdge>, Vec<V3>) = (Vec::new(), Vec::new());
    for (c, chain) in watch.watched(chains.iter().enumerate()) {
        for (j, joint) in watch.watched(chain.joints.iter().enumerate()) {
            if !ends.contains_key(&(c, j)) {
                pool.extend(watch.watched(&joint.edges).copied());
                ups.extend(joint.edges.iter().map(|_| chain.up));
            }
        }
    }
    bridge(mesh, &mut pool, &ups, &facets_at, tol, watch);
    let mut found_loop_planes = loops;
    for ring in watch.watched(edge_loops(&pool, watch)) {
        let keys: Vec<EdgeKey> = watch.watched(&ring).filter_map(|&i| pool.get(i).map(|x| x.0)).collect();
        if keys.iter().all(|k| loop_edge.contains_key(k)) {
            continue;
        }
        // its vertices in walking order: each edge from the end the one before it reached (an edge keeps its ends
        // either way round), the first from the end its key starts with, as edge_loops walks it
        let mut at = ring.first().and_then(|&i| pool.get(i)).map(|x| x.0.0);
        let points: Vec<V3> = watch
            .watched(&ring)
            .filter_map(|&i| {
                let x = pool.get(i)?;
                let here = at?;
                let (p, next) = if weld_key(x.1, quant) == here { (x.1, weld_key(x.2, quant)) } else { (x.2, weld_key(x.1, quant)) };
                at = Some(next);
                Some(p)
            })
            .collect();
        let Some((origin, n)) = plane_through(&points, tol, watch) else { continue };
        if watch.watched(&points).any(|&q| dot(sub(q, origin), n).abs() > tol) {
            continue;
        }
        // on a scaffold face plane's plane (square to it, END_SQUARE): its outline, or where it meets a fillet, not a
        // loop plane of its own
        let on_face = watch
            .watched(levels.iter())
            .any(|l| l.step == Step::ScaffoldFacePlanes && dot(l.normal, n).abs() >= cos_end && dot(sub(origin, l.origin), l.normal).abs() <= tol);
        if on_face {
            continue;
        }
        let tris: Vec<usize> = watch.watched(&ring).filter_map(|&i| pool.get(i).map(|x| x.3)).collect();
        let mut level = loop_level(found_loop_planes, &points, origin, n, &tris, watch);
        found_loop_planes += 1;
        level.found = true;
        for k in keys {
            loop_edge.insert(k, levels.len());
        }
        levels.push(level);
    }
    // neighbours: the scaffold planes along each path, in order
    let mut next: Vec<Vec<usize>> = vec![Vec::new(); levels.len()];
    for (c, chain) in watch.watched(chains.iter().enumerate()) {
        let mut before: Option<usize> = None;
        for (j, joint) in watch.watched(chain.joints.iter().enumerate()) {
            let Some(q) = ends.get(&(c, j)).copied().or_else(|| joint.edges.iter().find_map(|x| loop_edge.get(&x.0).copied())) else { continue };
            if let Some(p) = before.filter(|&p| p != q) {
                next[p].push(q);
                next[q].push(p);
            }
            before = Some(q);
        }
    }
    // the trees, breadth first from each root
    let mut parent: Vec<Option<usize>> = vec![None; levels.len()];
    let mut in_tree: Vec<bool> = vec![false; levels.len()];
    let mut root_of: Vec<usize> = (0..levels.len()).collect();
    let mut depth: Vec<usize> = vec![0; levels.len()];
    let mut order: Vec<usize> = watch.indices(levels.len()).collect();
    // the face planes first: a loop's area holds the holes inside it
    let loop_plane = |i: usize| levels[i].step == Step::ScaffoldLoopPlanes;
    order.sort_by(|&a, &b| loop_plane(a).cmp(&loop_plane(b)).then(levels[b].area.total_cmp(&levels[a].area)).then(a.cmp(&b)));
    for &r in watch.watched(&order) {
        if in_tree[r] {
            continue;
        }
        in_tree[r] = true;
        let mut queue = std::collections::VecDeque::from([r]);
        while let Some(p) = queue.pop_front() {
            if watch.ticks(1) {
                return;
            }
            let mut near = std::mem::take(&mut next[p]);
            near.sort_unstable();
            near.dedup();
            for q in near {
                if !in_tree[q] {
                    in_tree[q] = true;
                    parent[q] = Some(p);
                    root_of[q] = root_of[p];
                    depth[q] = depth[p] + 1;
                    queue.push_back(q);
                }
            }
        }
    }
    let name = |i: usize| levels.get(i).map_or("", |l| l.name.as_str());
    let tie = |i: usize| parent[i].map_or(String::new(), |q| format!("child of {} (root {}, depth {})", name(q), name(root_of[i]), depth[i]));
    // the children's records marked so: each record of its step that names it
    let of: HashMap<(Step, usize), usize> =
        watch.indices(levels.len()).filter(|&i| parent[i].is_some() && !levels[i].found).map(|i| ((levels[i].step, levels[i].id), i)).collect();
    trace.amend(|built| {
        for b in watch.watched(built.iter_mut()) {
            let prefix = match b.step {
                Step::ScaffoldFacePlanes => "scaffold face plane ",
                Step::ScaffoldLoopPlanes => "scaffold loop plane ",
                _ => continue,
            };
            let Some(rest) = b.what.strip_prefix(prefix).filter(|_| b.outcome == Outcome::Taken) else { continue };
            let digits = rest.chars().take_while(char::is_ascii_digit).count();
            let Some(id) = rest.get(..digits).and_then(|n| n.parse::<usize>().ok()) else { continue };
            if let Some(&i) = of.get(&(b.step, id)) {
                b.outcome = Outcome::Child;
                b.what = format!("{}; {}", b.what, tie(i));
            }
        }
    });
    for (d, ld) in watch.watched(levels.iter().enumerate()) {
        let outcome = if parent[d].is_some() { Outcome::Child } else { Outcome::Taken };
        if ld.found {
            trace.record(|| {
                let (figure, what) = if ld.step == Step::ScaffoldLoopPlanes {
                    let what = format!("{}: {} edges where the profiles turn, closed on one plane", ld.name, ld.points.len());
                    (Figure::Polyline { points: ld.points.clone(), closed: true }, what)
                } else {
                    let what = format!("{}, of {} facets, across a profile's end", ld.name, ld.tris.len());
                    (Figure::Surface(Surface::Plane { origin: ld.origin, normal: ld.normal }), what)
                };
                drawn(ld.step, figure, &ld.tris, if parent[d].is_some() { format!("{what}; {}", tie(d)) } else { what }, outcome)
            });
        }
        // an arrow from its centre to its parent's plane: square from the centre, or to the parent's centre on one plane
        let Some(lq) = parent[d].and_then(|q| levels.get(q)) else { continue };
        let apart = dot(sub(ld.centre, lq.origin), lq.normal);
        let to = if apart.abs() > tol { sub(ld.centre, scale(lq.normal, apart)) } else { lq.centre };
        trace.record(|| {
            let what = format!("{}: {}, {:.4} apart", ld.name, tie(d), apart.abs());
            drawn(ld.step, Figure::Arrow { from: ld.centre, to }, &ld.tris, what, Outcome::Child)
        });
    }
}

/// The most mesh edges a gap between two rings is bridged across (bridge).
const BRIDGE_EDGES: usize = 64;

/// The gaps the sections leave in their rings (a blend where fillets meet, round no axis) bridged: from each end of a
/// ring in `pool` (a vertex one of its edges meets), along the mesh's edges level with it (`facets_at`: each vertex's facets; (both ends within `tol` of its
/// height along its ring's way up, `ups`; none of the pool's), the fewest of them (BRIDGE_EDGES at most) to another
/// such end, added to the pool.
fn bridge(mesh: &Mesh, pool: &mut Vec<RingEdge>, ups: &[V3], facets_at: &HashMap<[i64; 3], Vec<usize>>, tol: f64, watch: &Watch) {
    let quant = weld_quant(mesh);
    let known: HashSet<EdgeKey> = watch.watched(pool.iter()).map(|x| x.0).collect();
    let mut degree: HashMap<[i64; 3], (usize, V3, V3)> = HashMap::new();
    let mut counted: HashSet<EdgeKey> = HashSet::new();
    for (x, &up) in watch.watched(pool.iter().zip(ups)) {
        if counted.insert(x.0) {
            degree.entry(x.0.0).or_insert((0, x.1, up)).0 += 1;
            degree.entry(x.0.1).or_insert((0, x.2, up)).0 += 1;
        }
    }
    let mut open: Vec<([i64; 3], V3, V3)> = watch.watched(&degree).filter(|(_, v)| v.0 == 1).map(|(&k, v)| (k, v.1, v.2)).collect();
    open.sort_by_key(|o| o.0);
    if open.is_empty() {
        return;
    }
    let mut ended: HashSet<[i64; 3]> = HashSet::new();
    for (start, at, up) in watch.watched(open.iter().copied()) {
        if ended.contains(&start) {
            continue;
        }
        let h = dot(at, up);
        // breadth first over the level edges, to the nearest other open end
        let mut came: HashMap<[i64; 3], ([i64; 3], V3, V3, usize)> = HashMap::new();
        let mut layer = vec![(start, at)];
        let mut reached = None;
        for _ in 0..BRIDGE_EDGES {
            let mut next = Vec::new();
            for &(v, p) in watch.watched(&layer) {
                for &t in facets_at.get(&v).map(Vec::as_slice).unwrap_or_default() {
                    for k in 0..3 {
                        let q = mesh.corner(t, k);
                        let kq = weld_key(q, quant);
                        let key = if v < kq { (v, kq) } else { (kq, v) };
                        if kq == v || kq == start || came.contains_key(&kq) || known.contains(&key) || (dot(q, up) - h).abs() > tol {
                            continue;
                        }
                        came.insert(kq, (v, p, q, t));
                        next.push((kq, q));
                    }
                }
            }
            reached = next.iter().find(|n| degree.get(&n.0).is_some_and(|d| d.0 == 1) && !ended.contains(&n.0)).map(|n| n.0);
            if reached.is_some() || next.is_empty() || watch.stopped() {
                break;
            }
            next.sort_by_key(|n| n.0);
            layer = next;
        }
        let Some(mut v) = reached else { continue };
        ended.insert(start);
        ended.insert(v);
        while let Some(&(w, p, q, t)) = came.get(&v) {
            if watch.ticks(1) {
                return;
            }
            let key = if w < v { (w, v) } else { (v, w) };
            pool.push((key, p, q, t, t));
            if w == start {
                break;
            }
            v = w;
        }
    }
}

/// A new scaffold face plane grown from facet `seed` over the facets joined to it on its plane (square to `n`, its
/// corners within `tol` of its height) that no scaffold face plane holds (`owner`), numbered `id`, when it is taken as
/// the sketch takes a face: a big plane, or a small one with an arc or a circle in its outline, no band.
fn grown_face(mesh: &Mesh, seed: usize, n: V3, owner: &[Option<usize>], id: usize, (tol, cos_tol): (f64, f64), watch: &Watch) -> Option<Level> {
    let cos_par = PARALLEL.to_radians().cos();
    let h = dot(mesh.centroids[seed], n);
    let on =
        |t: usize| !mesh.degenerate[t] && dot(mesh.normals[t], n).abs() >= cos_par && (0..3).all(|k| (dot(mesh.corner(t, k), n) - h).abs() <= tol);
    let mut region = vec![seed];
    let mut seen: HashSet<usize> = HashSet::from([seed]);
    let mut k = 0;
    while k < region.len() && !watch.ticks(1) {
        let t = region[k];
        k += 1;
        for x in &mesh.adjacency[t] {
            let v = x.neighbor;
            if owner.get(v).copied().flatten().is_none() && on(v) && seen.insert(v) {
                region.push(v);
            }
        }
    }
    // stopped: the region is short
    let corners = points(&region, mesh, watch);
    if watch.stopped() || corners < SMALL_PLANE_POINTS {
        return None;
    }
    region.sort_unstable();
    let plane = Surface::Plane { origin: mesh.centroids[seed], normal: n };
    let curves = outlines(mesh, &region, id, facing(&plane, &region, mesh), tol, watch).0;
    let turns = curves.iter().any(|c| c.sweep >= SMALL_PLANE_TURN.to_radians());
    if (corners <= BIG_PLANE_POINTS && !turns) || band(&plane, &region, mesh, tol, cos_tol, watch) {
        return None;
    }
    let mut level = face_level(mesh, id, &Face { surface: plane, tris: region }, watch)?;
    level.found = true;
    Some(level)
}

/// The narrowest a strip is against its edges' length, at most (strips).
const STRIP_NARROW: f64 = 0.25;
/// How far (degrees) a strip may be off the bisector of the planes beside it, and its corner off square, and still
/// be read as a fillet's chord, or a chamfer's square end.
const STRIP_SLACK: f64 = 5.0;

/// The narrow planes between two others, each one chord across a fillet or a chamfer along its long edges (`lines`,
/// each facet's plane in `owner`): a plane whose outline has two long straight edges facing each other, a plane across
/// each, the strip turning from one to the other under a right angle each way. Meshed in one chord, the two look the
/// same: a strip that bisects the planes beside it is read as a fillet's chord (the arc tangent to both planes at its
/// edges, of radius w / (2 sin(theta / 2)) for its width w and the turn theta between the planes) only where the mesh
/// shows the curve: facets beside the strip that the arc holds, with a corner off the strip's plane (a fan where two
/// fillets meet). Otherwise a chamfer, whatever its ends (a chamfer is mitred where two meet, or cut by a slanted
/// face). Each recorded in `trace`; returns the fillets, each with the strip's facets its cylinder holds.
/// `cos_tol` is growth's (grow::tolerances).
#[allow(clippy::too_many_arguments)] // the lines, the planes' facets, the tolerances and the trace
fn strips(mesh: &Mesh, lines: &[Edge], owner: &[Option<usize>], tol: f64, cos_tol: f64, trace: &Trace, watch: &Watch) -> Vec<Fillet> {
    let mut out = Vec::new();
    let mut regions: HashMap<usize, Vec<usize>> = HashMap::new();
    for (t, o) in watch.watched(owner.iter().enumerate()) {
        if let Some(o) = o {
            regions.entry(*o).or_default().push(t);
        }
    }
    let mut by_plane: HashMap<usize, Vec<&Edge>> = HashMap::new();
    for e in watch.watched(lines) {
        by_plane.entry(e.plane).or_default().push(e);
    }
    let normal_of: HashMap<usize, V3> = watch.watched(lines).map(|e| (e.plane, e.up)).collect();
    // the plane across an edge: the one holding most of the facets beside its own
    let across = |e: &Edge| {
        let mut count: HashMap<usize, usize> = HashMap::new();
        for &f in watch.watched(&e.facets) {
            for x in &mesh.adjacency[f] {
                if let Some(Some(o)) = owner.get(x.neighbor)
                    && *o != e.plane
                {
                    *count.entry(*o).or_default() += 1;
                }
            }
        }
        count.into_iter().max_by_key(|&(o, c)| (c, std::cmp::Reverse(o))).map(|(o, _)| o)
    };
    let slack = STRIP_SLACK.to_radians();
    let facing = -(slack.cos());
    let mut ids: Vec<usize> = watch.watched(by_plane.keys()).copied().collect();
    ids.sort_unstable();
    for q in watch.watched(ids) {
        let Some(edges) = by_plane.get(&q) else { continue };
        let len = |e: &Edge| norm(sub(e.to, e.from));
        // its two longest straight edges, facing each other (antiparallel round the loop), and the gap between them
        let mut best: Option<(f64, usize, usize)> = None;
        for i in watch.indices(edges.len()) {
            for j in watch.watched(i + 1..edges.len()) {
                let (a, b) = (edges[i], edges[j]);
                let (da, db) = (normalize(sub(a.to, a.from)), normalize(sub(b.to, b.from)));
                if dot(da, db) > facing {
                    continue;
                }
                let shorter = len(a).min(len(b));
                if best.is_none_or(|x| shorter > x.0) {
                    best = Some((shorter, i, j));
                }
            }
        }
        let Some((shorter, i, j)) = best else { continue };
        let (a, b) = (edges[i], edges[j]);
        let dir = normalize(sub(a.to, a.from));
        let gap = sub(b.from, a.from);
        let width = norm(sub(gap, scale(dir, dot(gap, dir))));
        if width <= tol || width > STRIP_NARROW * shorter {
            continue;
        }
        let (Some(pa), Some(pb)) = (across(a), across(b)) else { continue };
        let (Some(&na), Some(&nb), Some(&nq)) = (normal_of.get(&pa), normal_of.get(&pb), normal_of.get(&q)) else { continue };
        if pa == pb {
            continue;
        }
        let theta = dot(na, nb).clamp(-1.0, 1.0).acos();
        let (to_a, to_b) = (dot(nq, na).clamp(-1.0, 1.0).acos(), dot(nq, nb).clamp(-1.0, 1.0).acos());
        // between two planes that meet: turning from one to the other through it, each turn under a right angle (a
        // wall between two parallel planes is a step)
        let between = theta > slack
            && theta < std::f64::consts::PI - slack
            && (to_a + to_b - theta).abs() <= slack
            && to_a.max(to_b) < std::f64::consts::FRAC_PI_2;
        if !between {
            continue;
        }
        let bisects = (to_a - to_b).abs() <= slack;
        // for the records: the corners of its long edges, the angle at each end to the outline's piece leaving the
        // same point
        let corner_list = || {
            let at_end = |p: V3, away: V3| {
                watch
                    .watched(edges.iter())
                    .filter_map(|c| {
                        let other = if norm(sub(c.from, p)) <= tol {
                            c.to
                        } else if norm(sub(c.to, p)) <= tol {
                            c.from
                        } else {
                            return None;
                        };
                        let d = normalize(sub(other, p));
                        (dot(d, away) < 1.0 - 1e-9).then(|| dot(d, away).clamp(-1.0, 1.0).acos())
                    })
                    .reduce(f64::min)
            };
            [(a.from, a.to), (a.to, a.from), (b.from, b.to), (b.to, b.from)]
                .iter()
                .filter_map(|&(p, o)| at_end(p, normalize(sub(o, p))))
                .map(|c| format!("{:.0}", c.to_degrees()))
                .collect::<Vec<_>>()
                .join(", ")
        };
        // drawn across the strip at the middle of its long edge
        let mid = add(a.from, scale(sub(a.to, a.from), 0.5));
        let other = add(mid, sub(gap, scale(dir, dot(gap, dir))));
        // a fillet's chord: tangent to both planes at its edges, the arc r = w / (2 sin(theta / 2)) through them
        let fillet = bisects.then(|| {
            let r = width / (2.0 * (theta / 2.0).sin());
            // the centre r from both tangent points, on the normal of a's plane at mid: inward or outward, whichever
            // is r from the other side too
            let center = [sub(mid, scale(na, r)), add(mid, scale(na, r))]
                .into_iter()
                .min_by(|c1, c2| (norm(sub(*c1, other)) - r).abs().total_cmp(&(norm(sub(*c2, other)) - r).abs()))?;
            let surface = Surface::Cylinder { axis: dir, point: center, radius: r };
            surface_plausible(&surface, mesh).then_some((r, center, surface))
        });
        let fillet = fillet.flatten();
        // what the mesh shows of the curve: facets beside the strip the arc holds, with a corner off the strip's plane
        // (a fan where two fillets meet); a chamfer's are flat, wherever it ends
        let region = regions.get(&q).map(Vec::as_slice).unwrap_or_default();
        let curved = fillet.map_or(0, |(_, _, surface)| {
            let in_strip: HashSet<usize> = watch.watched(region).copied().collect();
            let off = |t: usize| (0..3).any(|k| dot(sub(mesh.corner(t, k), a.from), nq).abs() > tol);
            let mut seen: HashSet<usize> = HashSet::new();
            let mut stack: Vec<usize> = region.to_vec();
            let mut count = 0;
            while let Some(t) = stack.pop() {
                if watch.ticks(1) {
                    break;
                }
                for x in &mesh.adjacency[t] {
                    let u = x.neighbor;
                    if in_strip.contains(&u) || mesh.degenerate[u] || !holds_facet(u, mesh, &surface, tol, cos_tol) || !seen.insert(u) {
                        continue;
                    }
                    if off(u) {
                        count += 1;
                    }
                    stack.push(u);
                }
            }
            count
        });
        match fillet {
            Some((r, center, surface)) if curved > 0 => {
                let held: Vec<usize> = watch.watched(region).copied().filter(|&t| holds_facet(t, mesh, &surface, tol, cos_tol)).collect();
                trace.record(|| {
                    let normal = normalize(cross(sub(mid, center), sub(other, center)));
                    let what = format!(
                        "scaffold face plane {q}: a fillet's chord, radius {r:.4} along {shorter:.4}, {:.1} degrees between scaffold face planes {pa} and {pb}, holds {} \
                         of the strip's facets and {curved} curving beside it (corners {})",
                        theta.to_degrees(),
                        held.len(),
                        corner_list()
                    );
                    drawn(Step::Strips, Figure::Arc { center, normal, radius: r, from: mid, sweep: theta }, &held, what, Outcome::Taken)
                });
                if !held.is_empty() {
                    out.push(Fillet { surface, tris: held });
                }
            }
            _ => {
                trace.record(|| {
                    let why = if bisects { "no facet beside it curves" } else { "not bisecting the planes beside it" };
                    let what = format!(
                        "scaffold face plane {q}: a chamfer, {width:.4} wide along {shorter:.4}, {:.1} and {:.1} degrees to scaffold face planes {pa} and {pb}: {why} \
                         (corners {})",
                        to_a.to_degrees(),
                        to_b.to_degrees(),
                        corner_list()
                    );
                    let tris: Vec<usize> = watch.watched(edges.iter().flat_map(|e| e.facets.iter().copied())).collect();
                    drawn(Step::Strips, Figure::Line { from: mid, to: other }, &tris, what, Outcome::Held)
                });
            }
        }
    }
    out
}

/// A boundary edge of a region, as its facet runs it: from `a` to `b` (welded: `from`, `to`), and the facet.
struct BoundaryEdge {
    from: [i64; 3],
    to: [i64; 3],
    a: V3,
    b: V3,
    facet: usize,
}

/// A plane's outline read (outlines): its circles and arcs, the facets across them, the facets across its lines, and
/// its lines as edges.
type Outlines = (Vec<Curve>, Vec<usize>, Vec<usize>, Vec<Edge>);

/// Plane `id`'s outline: the loops of its boundary edges (each edge of a facet of `region` that no other of its
/// facets shares), each read as lines, arcs and circles with the facets along them.
/// Returns its circles and arcs, the facets across them (beyond their edges), and the facets across its lines.
fn outlines(mesh: &Mesh, region: &[usize], id: usize, normal: V3, tol: f64, watch: &Watch) -> Outlines {
    let mut curves = Vec::new();
    let mut lines = Vec::new();
    let mut across = Vec::new();
    let mut across_lines = Vec::new();
    let mut count: HashMap<([i64; 3], [i64; 3]), usize> = HashMap::new();
    let mut edges = Vec::new();
    let quant = weld_quant(mesh);
    for &t in watch.watched(region) {
        for k in 0..3 {
            let (a, b) = (mesh.corner(t, k), mesh.corner(t, (k + 1) % 3));
            let (ka, kb) = (weld_key(a, quant), weld_key(b, quant));
            if ka == kb {
                continue;
            }
            *count.entry(if ka < kb { (ka, kb) } else { (kb, ka) }).or_default() += 1;
            edges.push(BoundaryEdge { from: ka, to: kb, a, b, facet: t });
        }
    }
    // each edge a tick (retain runs the loop)
    edges.retain(|e| !watch.ticks(1) && count.get(&if e.from < e.to { (e.from, e.to) } else { (e.to, e.from) }) == Some(&1));
    // each vertex's edges leaving it, in order
    let mut leaving: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
    for (i, e) in watch.watched(edges.iter().enumerate()) {
        leaving.entry(e.from).or_default().push(i);
    }
    let mut used = vec![false; edges.len()];
    for first in watch.indices(edges.len()) {
        if used[first] {
            continue;
        }
        used[first] = true;
        let mut chain = vec![first];
        let start = edges[first].from;
        let mut at = edges[first].to;
        while at != start && !watch.ticks(1) {
            // where outlines touch, the edge turning most to the plane's side: the plane stays on the same side
            let Some(&last) = chain.last() else { break };
            let d_in = sub(edges[last].b, edges[last].a);
            let Some(n) = leaving.get(&at).and_then(|v| {
                v.iter().copied().filter(|&i| !used[i]).max_by(|&i, &j| {
                    let t = |e: usize| turn(d_in, sub(edges[e].b, edges[e].a), normal);
                    t(i).total_cmp(&t(j)).then(j.cmp(&i))
                })
            }) else {
                break;
            };
            used[n] = true;
            chain.push(n);
            at = edges[n].to;
        }
        let closed = at == start;
        let mut points: Vec<V3> = watch.watched(&chain).map(|&i| edges[i].a).collect();
        if !closed && let Some(&last) = chain.last() {
            points.push(edges[last].b);
        }
        let facets: Vec<usize> = watch.watched(&chain).map(|&i| edges[i].facet).collect();
        for (figure, edges_of) in watch.watched(pieces(&points, closed, normal, tol, (None, None), watch)) {
            let along: Vec<usize> = watch.watched(&edges_of).filter_map(|&e| facets.get(e).copied()).collect();
            if let Figure::Arc { center, normal, radius, .. } | Figure::Circle { center, normal, radius } = figure {
                let sweep = if let Figure::Arc { sweep, .. } = figure { sweep.abs() } else { std::f64::consts::TAU };
                curves.push(Curve { center, normal, radius, whole: matches!(figure, Figure::Circle { .. }), sweep, facets: along });
                across.extend(watch.watched(&edges_of).filter_map(|&e| chain.get(e).and_then(|&c| beyond(mesh, &edges[c], tol))));
            } else if let Figure::Line { from, to } = figure {
                lines.push(Edge { from, to, up: normal, plane: id, facets: along });
                across_lines.extend(watch.watched(&edges_of).filter_map(|&e| chain.get(e).and_then(|&c| beyond(mesh, &edges[c], tol))));
            }
        }
    }
    (curves, across, across_lines, lines)
}

/// The facet across boundary edge `e`: the neighbour of its facet with both its ends among its corners.
fn beyond(mesh: &Mesh, e: &BoundaryEdge, tol: f64) -> Option<usize> {
    let has = |u: usize, p: V3| (0..3).any(|k| norm(sub(mesh.corner(u, k), p)) <= tol);
    mesh.adjacency.get(e.facet)?.iter().map(|x| x.neighbor).find(|&u| has(u, e.a) && has(u, e.b))
}

/// The signed turn (radians, right-handed round `normal`) from direction `d1` to `d2`.
fn turn(d1: V3, d2: V3, normal: V3) -> f64 {
    dot(cross(d1, d2), normal).atan2(dot(d1, d2))
}

/// The circle through three points: its centre, unit normal (turning a to b to c) and radius.
fn circle3(a: V3, b: V3, c: V3) -> Option<(V3, V3, f64)> {
    let (u, v) = (sub(b, a), sub(c, a));
    let n = cross(u, v);
    let nn = dot(n, n);
    if !(nn > 1e-24 * dot(u, u) * dot(v, v)) {
        return None;
    }
    let off = scale(add(scale(cross(n, u), dot(v, v)), scale(cross(v, n), dot(u, u))), 0.5 / nn);
    Some((add(a, off), scale(n, 1.0 / nn.sqrt()), norm(off)))
}

/// Every point of `q` within `tol` of the segment from its first to its last, in order along it, and no corner between
/// (a turn past ARC_TURN): a quad narrower than the tolerance has its far corner within it of its diagonal.
/// Returns the farthest a point is off it, when it fits.
fn line_dev(q: &[V3], normal: V3, tol: f64, watch: &Watch) -> Option<f64> {
    let (Some(&a), Some(&b)) = (q.first(), q.last()) else { return None };
    let d = sub(b, a);
    let len = norm(d);
    let limit = ARC_TURN.to_radians();
    let tol = tol.min(PIECE_SHARE * len);
    if !(len > 0.0) || watch.watched(q.windows(3)).any(|w| turn(sub(w[1], w[0]), sub(w[2], w[1]), normal).abs() > limit) {
        return None;
    }
    let mut worst: f64 = 0.0;
    for &p in watch.watched(q) {
        let along = dot(sub(p, a), d) / len;
        let off = norm(cross(sub(p, a), d)) / len;
        if off > tol || along < -tol || along > len + tol {
            return None;
        }
        worst = worst.max(off);
    }
    (!watch.stopped()).then_some(worst)
}

/// The arc through `q` (ARC_POINTS of them at least), when there is one within `tol`: every point on the circle
/// through its first, middle and last, every turn between them one way and at most ARC_TURN. With the farthest a point
/// is off it.
fn arc_through(q: &[V3], normal: V3, tol: f64, watch: &Watch) -> Option<(Figure, f64)> {
    if q.len() < ARC_POINTS || !even_steps(q.windows(2).map(|w| norm(sub(w[1], w[0]))), watch) {
        return None;
    }
    let turns: Vec<f64> = watch.watched(q.windows(3)).map(|w| turn(sub(w[1], w[0]), sub(w[2], w[1]), normal)).collect();
    let limit = ARC_TURN.to_radians();
    let one_way = watch.watched(&turns).all(|&t| t > 0.0) || watch.watched(&turns).all(|&t| t < 0.0);
    if watch.stopped() || !one_way || watch.watched(&turns).any(|t| t.abs() > limit) {
        return None;
    }
    arc_on(q, tol, watch)
}

/// The arc through `q` (3 points at least) on the circle through its first, middle and last, when every point is
/// within `tol` of it (and PIECE_SHARE of its radius). With the farthest a point is off it.
fn arc_on(q: &[V3], tol: f64, watch: &Watch) -> Option<(Figure, f64)> {
    let (c, mut n, r) = circle3(*q.first()?, *q.get(q.len() / 2)?, *q.last()?)?;
    let tol = tol.min(PIECE_SHARE * r);
    let off = |p: V3| (norm(sub(p, c)) - r).abs().max(dot(sub(p, c), n).abs());
    let worst = watch.watched(q).map(|&p| off(p)).fold(0.0, f64::max);
    if worst > tol || watch.stopped() {
        return None;
    }
    let mut sweep: f64 = watch.watched(q.windows(2)).map(|w| turn(sub(w[0], c), sub(w[1], c), n)).sum();
    if sweep < 0.0 {
        n = neg(n);
        sweep = -sweep;
    }
    Some((Figure::Arc { center: c, normal: n, radius: r, from: *q.first()?, sweep }, worst))
}

/// Whether the edges of `path` from `a` to `b` (two at least, each its own piece) are a tangent arc between the lines
/// before and after them, sampled coarsely (a fillet's few chords): the edges even, each turning the same way by
/// the same step (within TANGENT_SLACK of it, at most ARC_TURN), and the turns from the line before and onto the line
/// after half a step (an arc tangent to both turns half a step at its ends). `before` and `after` are those lines'
/// directions.
fn tangent_arc(path: &[V3], a: usize, b: usize, before: V3, after: V3, normal: V3, watch: &Watch) -> bool {
    let Some(q) = path.get(a..=b) else { return false };
    if q.len() < 3 || !even_steps(q.windows(2).map(|w| norm(sub(w[1], w[0]))), watch) {
        return false;
    }
    let edges: Vec<V3> = q.windows(2).map(|w| sub(w[1], w[0])).collect();
    let inner: Vec<f64> = edges.windows(2).map(|w| turn(w[0], w[1], normal)).collect();
    let step = inner.iter().sum::<f64>() / inner.len().max(1) as f64;
    let (Some(&first), Some(&last)) = (edges.first(), edges.last()) else { return false };
    let near = |t: f64, want: f64| (t - want).abs() <= TANGENT_SLACK * step.abs();
    step.abs() > 0.0
        && step.abs() <= ARC_TURN.to_radians()
        && inner.iter().all(|&t| near(t, step))
        && near(turn(before, first, normal), step / 2.0)
        && near(turn(last, after, normal), step / 2.0)
}

/// No step longer than ARC_STEP_SPREAD times the median step.
fn even_steps(steps: impl Iterator<Item = f64>, watch: &Watch) -> bool {
    let mut s: Vec<f64> = watch.watched(steps).collect();
    s.sort_by(f64::total_cmp);
    let (Some(&median), Some(&longest)) = (s.get(s.len() / 2), s.last()) else { return false };
    longest <= ARC_STEP_SPREAD * median
}

/// A loop of points (each edge from a point to the next, the last back to the first when `closed`) read as lines,
/// arcs and circles: the whole loop one circle when one holds it; else from its sharpest corner, each piece as long as
/// it goes, an arc where it goes further than a line. Each with its edges (indices into the loop's). An open path may
/// say which way the face before its first point and after its last one goes (`ends`): a short tangent arc at its
/// start or end is read against them.
fn pieces(points: &[V3], closed: bool, normal: V3, tol: f64, ends: (Option<V3>, Option<V3>), watch: &Watch) -> Vec<(Figure, Vec<usize>)> {
    let n = points.len();
    if n < 2 {
        return Vec::new();
    }
    // the path to read, starting at the sharpest corner of a closed loop, and each of its edges' index in the loop
    let (path, edge_of): (Vec<V3>, Vec<usize>) = if closed {
        let at = |i: usize| points[i % n];
        let turns: Vec<f64> = watch.indices(n).map(|i| turn(sub(at(i), at(i + n - 1)), sub(at(i + 1), at(i)), normal)).collect();
        // stopped: the turns may be short
        if watch.stopped() {
            return Vec::new();
        }
        let limit = ARC_TURN.to_radians();
        let one_way = watch.watched(&turns).all(|&t| t > 0.0) || watch.watched(&turns).all(|&t| t < 0.0);
        if n >= ARC_POINTS
            && even_steps((0..n).map(|i| norm(sub(at(i + 1), at(i)))), watch)
            && one_way
            && watch.watched(&turns).all(|t| t.abs() <= limit)
            && let Some((c, nrm, r)) = circle3(at(0), at(n / 3), at(2 * n / 3))
            && let near = tol.min(PIECE_SHARE * r)
            && watch.watched(points).all(|&p| (norm(sub(p, c)) - r).abs() <= near && dot(sub(p, c), nrm).abs() <= near)
        {
            return vec![(Figure::Circle { center: c, normal: nrm, radius: r }, watch.indices(n).collect())];
        }
        let start = watch.indices(n).max_by(|&a, &b| turns[a].abs().total_cmp(&turns[b].abs()).then(b.cmp(&a))).unwrap_or(0);
        (watch.watched(0..=n).map(|j| at(start + j)).collect(), watch.indices(n).map(|j| (start + j) % n).collect())
    } else {
        (points.to_vec(), watch.indices(n - 1).collect())
    };
    // stopped: the path may be short
    if watch.stopped() {
        return Vec::new();
    }
    let m = path.len();
    // each piece's first and last point on the path, and whether an arc: each as long as it goes, an arc where it goes
    // further than a line
    // first the short tangent arcs (2 to SHORT_TANGENT edges, tangent_arc against the edges before and after them):
    // too few points for an arc read on its own, a longer reading would take them into its line or arc
    let (before_path, after_path) = if closed { (None, None) } else { ends };
    let before = |s: usize| if s == 0 { before_path } else { Some(sub(path[s], path[s - 1])) };
    let after = |e: usize| if e + 1 == m { after_path } else { path.get(e + 1).map(|&q| sub(q, path[e])) };
    let mut short: Vec<(usize, usize)> = Vec::new();
    let mut s = if before_path.is_some() { 0 } else { 1 };
    while s + 2 < m && !watch.ticks(1) {
        let found = (2..=SHORT_TANGENT).find(|&len| {
            let e = s + len;
            e < m && before(s).zip(after(e)).is_some_and(|(b, a)| tangent_arc(&path, s, e, b, a, normal, watch))
        });
        match found {
            Some(len) => {
                short.push((s, s + len));
                s += len;
            }
            None => s += 1,
        }
    }
    let starts: HashMap<usize, usize> = watch.watched(&short).copied().collect();
    let mut spans: Vec<(usize, usize, bool)> = Vec::new();
    let mut i = 0;
    while i + 1 < m && !watch.ticks(1) {
        if let Some(&e) = starts.get(&i) {
            spans.push((i, e, true));
            i = e;
            continue;
        }
        // no reading runs into the next short arc
        let limit = watch.watched(&short).map(|&(a, _)| a).find(|&a| a > i).unwrap_or(m - 1);
        let mut line_end = i + 1;
        while line_end < limit && !watch.stopped() && line_dev(&path[i..=line_end + 1], normal, tol, watch).is_some() {
            line_end += 1;
        }
        let mut arc_end = None;
        let mut j = i + ARC_POINTS - 1;
        while j <= limit && arc_through(&path[i..=j], normal, tol, watch).is_some() {
            arc_end = Some(j);
            j += 1;
        }
        let span = match arc_end {
            Some(end) if end > line_end => (i, end, true),
            _ => (i, line_end, false),
        };
        spans.push(span);
        i = span.1;
    }
    // each boundary between two pieces moved, within BOUNDARY_REACH, to where the two fit best: a line runs on over an
    // arc's first chords within the tolerance, an arc over a line's first edges, but at the tangent point both hold
    // their points exactly
    let dev = |q: &[V3], arc: bool| if arc { arc_through(q, normal, tol, watch).map(|(_, d)| d) } else { line_dev(q, normal, tol, watch) };
    for k in watch.watched(1..spans.len()) {
        let ((a, b, arc_a), (_, c, arc_b)) = (spans[k - 1], spans[k]);
        // a short arc's ends are where its turns say
        if starts.contains_key(&a) || starts.contains_key(&b) {
            continue;
        }
        let score = |at: usize| Some(dev(path.get(a..=at)?, arc_a)? + dev(path.get(at..=c)?, arc_b)?);
        let Some(mut best) = score(b) else { continue };
        let mut at = b;
        for nb in b.saturating_sub(BOUNDARY_REACH).max(a + 1)..=(b + BOUNDARY_REACH).min(c.saturating_sub(1)) {
            if let Some(sc) = score(nb)
                && sc < best
            {
                best = sc;
                at = nb;
            }
        }
        spans[k - 1].1 = at;
        spans[k].0 = at;
    }
    watch
        .watched(spans)
        .map(|(a, b, arc)| {
            let q = path.get(a..=b);
            let tangent = starts.get(&a) == Some(&b);
            let figure = match arc.then(|| q.and_then(|q| if tangent { arc_on(q, tol, watch) } else { arc_through(q, normal, tol, watch) })).flatten()
            {
                Some((f, _)) => f,
                None => Figure::Line { from: path[a], to: path[b] },
            };
            (figure, edge_of.get(a..b).map(<[usize]>::to_vec).unwrap_or_default())
        })
        .collect()
}

/// Union-find root, halving the path on the way (which root a set has depends on its unions only). An index out of
/// `parent` is its own root.
pub(crate) fn find(parent: &mut [usize], mut i: usize, watch: &Watch) -> usize {
    while let Some(&p) = parent.get(i) {
        if p == i || watch.ticks(1) {
            break;
        }
        let up = parent.get(p).copied().unwrap_or(p);
        if let Some(x) = parent.get_mut(i) {
            *x = up;
        }
        i = p;
    }
    i
}
