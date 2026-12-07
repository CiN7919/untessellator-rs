//! Helper surfaces read straight from the facets, with nothing painted (experimental), played as the game
//! ([`Game`]): each facet that no vote holds yet, the largest first, seeds a vote by exploring (the region round it
//! grown best-joined first, each kind fitted as it doubles, the simplest kind alive at the last size any was); the
//! votes fill from their seeds, fitted again as they double; then each vote overfills, its neighbours merged whole
//! where one fit holds both, facets claimed past it where they fit it better or make the two more compact. The votes
//! go to the painting as those passes leave them.
//!
//! The evidence for a surface is the corners it passes through beyond its degrees of freedom, each worth more the
//! wider it is against the tolerance: (distinct corners - dof) x ln(extent / tol) / ln(1e5).

use super::deviation::{corner_dist, face_angle, faces_along, holds_all, holds_facet, worst_distance};
use super::fit::{Fit, fit_region_as};
use super::geom::*;
use super::mesh::{Mesh, exact_key};
use super::paint::{Group, Painted};
use super::scaffold::{Outcome, Step, Trace, built};
use super::sketch::{Axis, about, axes_near, axis_described};
use super::surface::{Kind, Surface};
use super::watch::{Error, Holder, Stage, Watch};
use std::collections::{HashMap, HashSet};

/// A surface the facets voted for: the facets it holds (sorted), the evidence for it (certainty 1 - e^-evidence), the
/// tolerance (model units) it holds them within, and whether it is kept as the sketch read it (a fillet meshed in one
/// chord: a plane holds its corners as well, with fewer parameters, so no pass fits it again).
#[derive(Clone, Debug)]
pub struct Vote {
    pub surface: Surface,
    pub support: Vec<usize>,
    pub evidence: f64,
    pub tol: f64,
    pub kept: bool,
}

impl Vote {
    pub fn certainty(&self) -> f64 {
        1.0 - (-self.evidence).exp()
    }
}

/// ln(1e5): one corner beyond a plane's three on a plane 1e5 tolerances across is evidence 1.
const LN_SCALE: f64 = 11.512925464970229;
/// A facet is on a vote's surface, to the mesher's precision, with every corner within this share of
/// the mesh's tolerance.
pub const EXACT_SHARE: f64 = 0.01;
/// Facets between two progress reports.
const WATCH_EVERY: usize = 4096;
const CURVED_SEED: usize = 6;
/// A patch spreads across edges bending up to this (degrees); more is a crease between two surfaces.
const BEND_MAX: f64 = 75.0;
/// An edge is a size crease when one facet beside it is more than this many times as high across it as the other (the
/// distance from the edge to the opposite corner), and its neighbourhood more than this many times as wide (see
/// local_width): a mesher keeps a curved face's facets about as large as their neighbours (within 3x on all but a few
/// in a thousand of a cylinder's or cone's edges, the gallery's STEP faces), and changes it where one face meets another
/// (half or more of the smooth edges between a plane or a cylinder and a torus or a sphere jump 10x).
const SIZE_CREASE: f64 = 10.0;
/// The kinds fitted, the simplest first: those straight along their generators (plane, cylinder, cone) before those
/// curved both ways (sphere, torus). A region whose corners lie on two circles round an axis (a band one facet high,
/// a fan to a point on it) is held by a cone and by a sphere alike, and shows nothing of a curve across it: the sphere
/// is taken only where a cone cannot hold the region, its curve seen in three circles or more.
const KINDS: [Kind; 5] = [Kind::Plane, Kind::Cylinder, Kind::Cone, Kind::Sphere, Kind::Torus];

/// The evidence for surface `s` through the corners of `tris`: what describing them by it saves. Each distinct corner
/// it holds is worth ln(extent / tol), the extent their bounding box's diagonal: where it lies, to the tolerance. Each
/// of its parameters costs as much, but a radius (a cylinder's, a sphere's, a torus's two, a cone apex's distance from
/// the corners) ln((radius + extent) / tol): a surface whose radius is far larger than the facets it holds says more
/// than they show, so a torus of ring radius 100 over a patch a cylinder of radius 6 holds as well loses to the
/// cylinder. Scaled by ln(1e5) (LN_SCALE); never below 0.
pub fn evidence(tris: &[usize], mesh: &Mesh, s: &Surface, tol: f64, watch: &Watch) -> f64 {
    evidence_given(tris, mesh, s, tol, &[], watch)
}

/// [`evidence`], given the axes the outlines turn round (sketch.rs): what one of them describes of the surface
/// (axis_described) is said already, and costs nothing here.
fn evidence_given(tris: &[usize], mesh: &Mesh, s: &Surface, tol: f64, axes: &[Axis], watch: &Watch) -> f64 {
    let mut seen = HashSet::new();
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    let mut sum = [0.0; 3];
    for &t in watch.watched(tris) {
        for k in 0..3 {
            let p = mesh.corner(t, k);
            if seen.insert(exact_key(p)) {
                for i in 0..3 {
                    lo[i] = lo[i].min(p[i]);
                    hi[i] = hi[i].max(p[i]);
                }
                sum = add(sum, p);
            }
        }
    }
    if seen.is_empty() || tol <= 0.0 {
        return 0.0;
    }
    let extent = norm(sub(hi, lo));
    let bits = |x: f64| (x / tol).max(std::f64::consts::E).ln();
    let per = bits(extent);
    let mid = scale(sum, 1.0 / seen.len() as f64);
    // the radii, and what they cost: each ln((radius + extent) / tol); none, -0.0 (an empty sum of f64)
    let radius = |r: f64| bits(r.abs() + extent);
    let (radii, radii_cost) = match *s {
        Surface::Plane { .. } => (0, -0.0),
        Surface::Cylinder { radius: r, .. } | Surface::Sphere { radius: r, .. } => (1, radius(r)),
        Surface::Cone { apex, .. } => (1, radius(norm(sub(apex, mid)))),
        Surface::Torus { major, minor, .. } => (2, radius(major) + radius(minor)),
    };
    let dof = s.kind().dof().saturating_sub(axis_described(s, mesh, axes, watch));
    let cost = dof.saturating_sub(radii) as f64 * per + radii_cost;
    ((seen.len() as f64 * per - cost) / LN_SCALE).max(0.0)
}

/// The surfaces the facets vote for, as the votes' passes leave them. Each vote holds its
/// facets within a tolerance of its own: grown at the mesh's, then, while facets that go on from it (facing along
/// its surface within GOES_ON) lie a little beyond (up to SHORT_REACH times the mesh's tolerance), its surface fitted on
/// part of the face falls short of the rest: WIDEN_MARGIN past the farthest of them, grown and fitted again, up to
/// ADAPT_ROUNDS times. Its evidence is counted at the mesh's tolerance.
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn surfaces(mesh: &Mesh, watch: &Watch) -> Result<Vec<Vote>, Error> {
    surfaces_traced(mesh, watch, &Trace::off())
}

/// [`surfaces`], recording every surface each stage fits in `trace` (the viewer's construction geometry).
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn surfaces_traced(mesh: &Mesh, watch: &Watch, trace: &Trace) -> Result<Vec<Vote>, Error> {
    Ok(surfaces_within(mesh, watch, WORK_PER_FACET, &Settings::default(), trace)?.0)
}

/// How the votes are read ([`surfaces_set`]).
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// Whether the sketch's scaffold planes play a part (by default not): each face plane set aside as a vote of its
    /// own, and walls for the fill, every scaffold plane as if it went on without end (without them, the sketch's
    /// axes, profiles and fillet strips still seed votes).
    pub scaffold: bool,
    /// The most votes passes ([`PASSES`]): the first fill, then reclaiming passes while one makes the outlines
    /// shorter or the deviation lower (1: the fill alone).
    pub passes: usize,
    /// The most a facet may lean from the surface that holds it (degrees, deviation::face_angle: its normal against
    /// the surface's at its centre), in the votes and every pass after them; none: [`MAX_FACE_ANGLE`]. A chord of a
    /// curved surface may lean further, as far as the surface's normals at its corners spread (deviation::faces_along).
    pub max_face_angle: Option<f64>,
}

/// The most a facet may lean from its surface, by default (Settings::max_face_angle), in degrees.
pub const MAX_FACE_ANGLE: f64 = 15.0;

impl Settings {
    /// The cosine of the most a facet may lean from its surface: max_face_angle, or MAX_FACE_ANGLE when it is none
    /// or not an angle (not finite, not above 0); at most 90 degrees.
    pub fn face_cos(&self) -> f64 {
        let deg = self.max_face_angle.filter(|a| a.is_finite() && *a > 0.0).unwrap_or(MAX_FACE_ANGLE).min(90.0);
        deg.to_radians().cos()
    }
}

/// The most votes passes, by default (Settings::passes).
pub const PASSES: usize = 8;

impl Default for Settings {
    fn default() -> Self {
        Settings { scaffold: false, passes: PASSES, max_face_angle: None }
    }
}

/// [`surfaces_traced`], read as `settings` says.
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn surfaces_set(mesh: &Mesh, watch: &Watch, settings: &Settings, trace: &Trace) -> Result<Vec<Vote>, Error> {
    Ok(surfaces_within(mesh, watch, WORK_PER_FACET, settings, trace)?.0)
}

/// [`surfaces`] with at most `work_per_facet` x the mesh's facets fitted in all (each fit counts its facets); past it,
/// each facet left takes its own plane, no fit tried, so a mesh that no surface holds still ends soon. Returns the
/// votes and the work done, per facet. Every surface fitted is recorded in `trace`. Read as `settings` says.
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn surfaces_within(mesh: &Mesh, watch: &Watch, work_per_facet: f64, settings: &Settings, trace: &Trace) -> Result<(Vec<Vote>, f64), Error> {
    watch.hold(Holder::Mesh, mesh.bytes())?;
    // the sketch (sketch.rs): its scaffold face planes are votes of their own, the rest is voted without them
    let sketched = super::sketch::sketch(mesh, watch, trace)?;
    watch.hold(Holder::Sketch, sketched.bytes(watch))?;
    let super::sketch::Sketch { axes, profiles, fillets, face_planes: planes, loop_planes } = sketched;
    // without the scaffold: no face plane set aside, no walls
    let (planes, loop_planes) = if settings.scaffold { (planes, loop_planes) } else { (Vec::new(), Vec::new()) };
    // the first fill's walls: every scaffold plane, as if it went on without end
    let walls: Vec<Surface> = watch.watched(&planes).map(|f| f.surface).chain(watch.watched(&loop_planes).map(|l| l.surface)).collect();
    let tol = mesh.exact();
    let mut on_plane = vec![false; mesh.count];
    for f in watch.watched(&planes) {
        for &t in watch.watched(&f.tris) {
            if let Some(x) = on_plane.get_mut(t) {
                *x = true;
            }
        }
    }
    let rest: Vec<usize> = watch.indices(mesh.count).filter(|&t| !on_plane[t]).collect();
    watch.check()?;
    // the face planes' votes: each its plane and its facets, kept as read
    let mut votes: Vec<Vote> = watch.map(&planes, |f| {
        let mut support = f.tris.clone();
        support.sort_unstable();
        let evidence = evidence(&support, mesh, &f.surface, tol, watch);
        Vote { surface: f.surface, support, evidence, tol, kept: true }
    });
    drop(planes);
    watch.hold(Holder::Sketch, 0)?;
    if rest.is_empty() {
        votes.sort_by(by_evidence);
        return Ok((votes, 0.0));
    }
    // the rest, a mesh of its own (at the whole mesh's tolerance), voted on alone: no facet of a face plane is a
    // neighbour any of its votes reaches, grows over or competes with
    let mut positions: Vec<f64> = Vec::with_capacity(rest.len() * 9);
    for &t in watch.watched(&rest) {
        positions.extend_from_slice(mesh.positions.get(9 * t..9 * t + 9).unwrap_or_default());
    }
    let mut part = Mesh::new_watched(positions, watch)?;
    part.set_tolerance(tol)?;
    // the sketch's axes, profiles and strips on it: their facets by its numbers, those on a face plane left out; no
    // face plane is in it
    let mut local = vec![usize::MAX; mesh.count];
    for (i, &t) in watch.watched(rest.iter().enumerate()) {
        local[t] = i;
    }
    let on_part = |tris: &[usize]| -> Vec<usize> { watch.watched(tris).map(|&t| local[t]).filter(|&i| i != usize::MAX).collect() };
    let axes = watch.map(&axes, |a| super::sketch::Axis { facets: on_part(&a.facets), ..a.clone() });
    let profiles = watch.map(&profiles, |p| super::sketch::Profile { tris: on_part(&p.tris), ..p.clone() });
    let fillets = watch.map(&fillets, |f| super::sketch::Face { surface: f.surface, tris: on_part(&f.tris) });
    let on_it = super::sketch::Sketch { axes, profiles, fillets, face_planes: Vec::new(), loop_planes: Vec::new() };
    // and the loop planes' edges, by its numbers (an edge beside a face plane is the part's border already)
    let outline: Vec<(usize, usize)> = watch
        .watched(&loop_planes)
        .flat_map(|l| l.edges.iter())
        .filter_map(|&(a, b)| Some((*local.get(a).filter(|&&i| i != usize::MAX)?, *local.get(b).filter(|&&i| i != usize::MAX)?)))
        .collect();
    drop(loop_planes);
    let bar = barriers(&part, &walls, &outline, tol, watch);
    drop((walls, outline));
    let aside = trace.aside();
    let (voted, work) = voted_on(&part, on_it, &bar, watch, work_per_facet, settings, &aside)?;
    watch.hold(Holder::Mesh, mesh.bytes() + part.bytes())?;
    // its facets by their numbers in the whole mesh (`rest` is sorted, so each vote's stay sorted)
    let whole = |i: usize| rest.get(i).copied().unwrap_or(usize::MAX);
    for v in watch.watched(voted) {
        let support: Vec<usize> = watch.watched(&v.support).map(|&i| whole(i)).collect();
        votes.push(Vote { support, ..v });
    }
    if trace.is_on() {
        let mut built = aside.take_built();
        for b in watch.watched(built.iter_mut()) {
            for t in watch.watched(b.tris.iter_mut()) {
                *t = whole(*t);
            }
        }
        trace.extend(built);
    }
    watch.check()?;
    votes.sort_by(by_evidence);
    // the work per facet of the whole mesh
    Ok((votes, work * rest.len() as f64 / mesh.count.max(1) as f64))
}

/// The votes on `mesh` (see [`surfaces_within`]), `sketched` its sketch, with nothing set aside: each facet seeds a patch, the votes grown,
/// widened, filled and passed over (Game::play). Returns the votes and the work done, per facet.
fn voted_on(
    mesh: &Mesh,
    sketched: super::sketch::Sketch,
    bar: &Barriers,
    watch: &Watch,
    work_per_facet: f64,
    settings: &Settings,
    trace: &Trace,
) -> Result<(Vec<Vote>, f64), Error> {
    let (passes, cos_tol) = (settings.passes, settings.face_cos());
    watch.hold(Holder::Mesh, mesh.bytes())?;
    watch.hold(Holder::Sketch, sketched.bytes(watch) + bar.bytes())?;
    let axes = sketched.axes;
    let budget = work_per_facet * mesh.count as f64;
    let mut work = 0usize;
    let tol = mesh.exact();
    let mut order: Vec<usize> = watch.indices(mesh.count).filter(|&t| !mesh.degenerate[t]).collect();
    // the largest facet first
    order.sort_by(|&a, &b| mesh.areas[b].total_cmp(&mesh.areas[a]).then(a.cmp(&b)));
    let mut held = vec![false; mesh.count];
    let mut votes = Vec::new();
    // each vote's seed, the facets its fill starts from (Game::play)
    let mut seeds: Vec<Vec<usize>> = Vec::new();
    // the votes' bytes so far, and the mesh's (its fits grow as they are made), in the ledger as each vote is taken
    let mut votes_held = 0usize;
    // a vote taken: its facets held, its evidence counted at the mesh's tolerance, and it in the ledger
    let mut take = |votes: &mut Vec<Vote>, held: &mut [bool], surface: Surface, support: Vec<usize>, own: f64, kept: bool| -> Result<(), Error> {
        for &f in watch.watched(&support) {
            held[f] = true;
        }
        let evidence = evidence_given(&support, mesh, &surface, tol, &axes, watch);
        let v = Vote { surface, support, evidence, tol: own, kept };
        votes_held += vote_bytes(&v);
        watch.hold(Holder::Votes, votes_held)?;
        watch.hold(Holder::Mesh, mesh.bytes())?;
        votes.push(v);
        Ok(())
    };
    // the fillets meshed in one chord the sketch read (a strip between two planes), each kept as read: votes before
    // any other, on the strip's facets and those beside them it holds
    for f in watch.watched(&sketched.fillets) {
        // and the facets beside it the cylinder holds too (a fan where two fillets meet)
        let grown = grow_held(&f.tris, mesh, &f.surface, tol, cos_tol, bar, watch);
        work += grown.len();
        let support: Vec<usize> = watch.watched(grown).filter(|&t| !held[t]).collect();
        if support.is_empty() {
            continue;
        }
        trace.record(|| {
            built(
                Step::Seeding,
                f.surface,
                &support,
                format!("cylinder read from a fillet's chord strip, on its {} facets", support.len()),
                Outcome::Taken,
            )
        });
        seeds.push(support.clone());
        take(&mut votes, &mut held, f.surface, support, tol, true)?;
    }
    // the surfaces the profiles round the axes read (sketch.rs), each fitted again about its axis on the facets it holds
    // and grown: votes before any patch, so a patch across a crease between two of them is not read as one surface
    watch.check()?;
    for p in watch.watched(&sketched.profiles) {
        // a piece holding fewer facets than a curved seed is left to the patches (a ring's sliver across a fillet,
        // or a face's last row, would take facets from the surface they belong to)
        if p.tris.len() < CURVED_SEED {
            continue;
        }
        let Some(axis) = axes.get(p.axis) else { continue };
        // at the profile's own tolerance (wider than the mesh's for an arc read through vertices a little off it)
        let ptol = p.tol.max(tol);
        let support = grow_held(&p.tris, mesh, &p.surface, ptol, cos_tol, bar, watch);
        work += support.len();
        let refit = about(p.surface.kind(), &support, mesh, axis, watch).filter(|s| holds_all(s, &support, mesh, ptol, cos_tol, watch));
        let what = |s: &Surface, n: usize| format!("{} read from axis {}'s profile, on the {n} facets it holds", s.kind().name(), p.axis);
        trace.record(|| built(Step::Seeding, p.surface, &support, what(&p.surface, support.len()), outcome(refit.is_none(), true)));
        let (surface, support) = match refit {
            Some(s) => {
                let grown = grow_held(&support, mesh, &s, ptol, cos_tol, bar, watch);
                trace.record(|| built(Step::Seeding, s, &grown, format!("{}, fitted again about the axis", what(&s, grown.len())), Outcome::Taken));
                (s, grown)
            }
            None => (p.surface, support),
        };
        if support.is_empty() {
            continue;
        }
        let (surface, support, own) = widen(surface, support, mesh, tol, ptol, cos_tol, bar, trace, watch);
        seeds.push(p.tris.clone());
        take(&mut votes, &mut held, surface, support, own, false)?;
    }
    watch.check()?;
    drop(held);
    // THE GAME, PLAYED (Game::play): the votes above fill first; then each facet no vote has, the largest first,
    // seeds a vote by exploring, and the votes fill until none can go on; then each vote overfills, its neighbours
    // merged whole where one fit holds both, facets claimed past it
    let mut game = Game::playing(mesh, axes, bar.clone(), cos_tol);
    for (v, seed) in watch.watched(votes.into_iter().zip(&seeds)) {
        game.fill.add(v, seed, seed.len(), mesh, bar, watch);
    }
    drop(seeds);
    work += game.play(mesh, &order, budget - work as f64, passes, watch);
    watch.check()?;
    let votes: Vec<Vote> = watch.watched(game.fill.into_votes(mesh, watch)).filter(|v| !v.support.is_empty()).collect();
    for v in watch.watched(&votes) {
        trace.record(|| {
            built(
                Step::Fill,
                v.surface,
                &v.support,
                format!("{} explored and filled: {} facets", v.surface.kind().name(), v.support.len()),
                Outcome::Taken,
            )
        });
    }
    watch.check()?;
    watch.progress(Stage::Painting, order.len(), order.len());
    Ok((votes, work as f64 / mesh.count.max(1) as f64))
}

/// The most evidence first; ties by the first facet.
fn by_evidence(a: &Vote, b: &Vote) -> std::cmp::Ordering {
    b.evidence.total_cmp(&a.evidence).then(a.support.first().cmp(&b.support.first()))
}

/// A vote's bytes (see watch.rs, the ledger): the vote and its facets.
fn vote_bytes(v: &Vote) -> usize {
    std::mem::size_of::<Vote>() + v.support.len() * std::mem::size_of::<usize>()
}

/// The length of the edge facets `t` and `u` share (0 if none).
fn shared_edge(mesh: &Mesh, t: usize, u: usize) -> f64 {
    let a = [0, 1, 2].map(|k| mesh.corner(t, k));
    let mut common = [[0.0; 3]; 2];
    let mut n = 0;
    for k in 0..3 {
        let v = mesh.corner(u, k);
        if a.contains(&v) {
            if let Some(c) = common.get_mut(n) {
                *c = v;
            }
            n += 1;
        }
    }
    if n == 2 { norm(sub(common[0], common[1])) } else { 0.0 }
}

/// The first fill's walls (see [`surfaces_within`]): each facet's edges, in its adjacency's order, closed or not. An
/// edge is closed where a scaffold plane, taken as going on without end, passes between its two facets (each
/// centroid more than the tolerance off it, on either side), and along a scaffold loop plane's loop.
#[derive(Clone)]
pub(crate) struct Barriers {
    /// Where each facet's edges start in `closed`.
    start: Vec<usize>,
    /// Each edge's wall: 0 open, k + 1 the kth plane, OUTLINE a loop plane's loop.
    closed: Vec<u32>,
}

/// A wall along a scaffold loop plane's loop (Barriers::closed).
const OUTLINE: u32 = u32::MAX;

impl Barriers {
    /// No walls: every edge open.
    pub(crate) fn none() -> Barriers {
        Barriers { start: Vec::new(), closed: Vec::new() }
    }

    /// Whether facet `t`'s `k`th edge (in its adjacency) is a wall.
    fn blocks(&self, t: usize, k: usize) -> bool {
        self.wall(t, k) != 0
    }

    /// Facet `t`'s `k`th edge's wall (Barriers::closed).
    fn wall(&self, t: usize, k: usize) -> u32 {
        self.start.get(t).and_then(|&s| self.closed.get(s + k)).copied().unwrap_or(0)
    }

    fn bytes(&self) -> usize {
        self.start.len() * std::mem::size_of::<usize>() + self.closed.len() * std::mem::size_of::<u32>()
    }
}

/// The walls of `mesh` (see [`Barriers`]): `planes` as going on without end, and the edges between the facet pairs
/// of `outline`. A sharp edge is no wall: the fill scores it low ([`bend_score`]).
fn barriers(mesh: &Mesh, planes: &[Surface], outline: &[(usize, usize)], tol: f64, watch: &Watch) -> Barriers {
    let mut start = Vec::with_capacity(mesh.count + 1);
    let mut n = 0usize;
    for span in watch.spans(mesh.count) {
        for t in span {
            start.push(n);
            n += mesh.adjacency[t].len();
        }
    }
    if watch.stopped() || start.len() != mesh.count {
        return Barriers::none();
    }
    let mut closed = vec![0u32; n];
    // each facet's side of the plane: -1, 0 (within the tolerance), +1
    let mut side = vec![0i8; mesh.count];
    for (p, s) in watch.watched(planes.iter().enumerate()) {
        for span in watch.spans(mesh.count) {
            for t in span {
                let d = s.distance(mesh.centroids[t]);
                side[t] = if d > tol {
                    1
                } else if d < -tol {
                    -1
                } else {
                    0
                };
            }
        }
        for span in watch.spans(mesh.count) {
            for t in span {
                for (k, e) in mesh.adjacency[t].iter().enumerate() {
                    if side[t] * side.get(e.neighbor).copied().unwrap_or(0) < 0 && closed[start[t] + k] == 0 {
                        closed[start[t] + k] = p as u32 + 1;
                    }
                }
            }
        }
    }
    for &(a, b) in watch.watched(outline) {
        for (t, u) in [(a, b), (b, a)] {
            let Some(edges) = mesh.adjacency.get(t) else { continue };
            for (k, e) in edges.iter().enumerate() {
                if e.neighbor == u {
                    closed[start[t] + k] = OUTLINE;
                }
            }
        }
    }
    if watch.stopped() {
        return Barriers::none();
    }
    Barriers { start, closed }
}

/// The facets [`overfill`] adds to `support`, ring by ring (the nearest ring first).
fn overfill_rings(support: &[usize], mesh: &Mesh, s: &Surface, tol: f64, cos_tol: f64, watch: &Watch) -> Vec<usize> {
    let curved = s.kind().curved();
    let mut seen: HashSet<usize> = watch.watched(support).copied().collect();
    let mut ring: Vec<usize> = support.to_vec();
    let mut out: Vec<usize> = Vec::new();
    for _ in 0..OVERFILL_RINGS {
        let mut next = Vec::new();
        for &t in watch.watched(&ring) {
            for e in &mesh.adjacency[t] {
                let u = e.neighbor;
                if !seen.contains(&u) && !mesh.degenerate[u] && holds_facet(u, mesh, s, tol, cos_tol) && !(curved && size_crease(t, u, mesh)) {
                    seen.insert(u);
                    next.push(u);
                }
            }
        }
        if next.is_empty() || watch.stopped() {
            break;
        }
        out.extend_from_slice(&next);
        ring = next;
    }
    out
}

/// The fill's state (Game::play): the votes, each facet's vote, and the border, the best score first.
pub struct Fill {
    votes: Vec<Vote>,
    owner: Vec<usize>,
    /// (score, when it was reached, the vote, the facet): the best score first, then the one reached first (a
    /// face of equal scores fills in rings round its seed)
    border: std::collections::BinaryHeap<(u64, std::cmp::Reverse<u64>, usize, usize)>,
    /// how many facets have been put on the border
    reached: u64,
    /// each vote's region: (its area, its perimeter), for the compactness in the score (compact_score)
    outline: Vec<(f64, f64)>,
    cos_tol: f64,
    /// Whether the votes are fitted again as they change (Fill::refit): each vote's facets now, and how many it had
    /// when last fitted; how many fits were kept.
    refits: bool,
    count: Vec<usize>,
    fitted_at: Vec<usize>,
    refitted: usize,
    /// Each vote's facets, as they were given it (some taken by another since: Fill::facets keeps those it has).
    members: Vec<Vec<usize>>,
    /// The votes that gained or lost facets to claims since they were last fitted (Fill::settle).
    unsettled: std::collections::BTreeSet<usize>,
}

impl Fill {
    fn new(mesh: &Mesh, cos_tol: f64) -> Fill {
        Fill {
            votes: Vec::new(),
            owner: vec![usize::MAX; mesh.count],
            border: std::collections::BinaryHeap::new(),
            reached: 0,
            outline: Vec::new(),
            cos_tol,
            refits: false,
            count: Vec::new(),
            fitted_at: Vec::new(),
            refitted: 0,
            members: Vec::new(),
            unsettled: Default::default(),
        }
    }

    /// Vote `v` joins the fill from `seed`: the facets of it no vote has yet are its, the facets beside them on the
    /// border. Returns its number.
    fn add(&mut self, v: Vote, seed: &[usize], fitted_on: usize, mesh: &Mesh, bar: &Barriers, watch: &Watch) -> usize {
        let i = self.votes.len();
        self.votes.push(v);
        self.outline.push((0.0, 0.0));
        let mut mine = Vec::new();
        for &t in watch.watched(seed) {
            if self.owner.get(t) == Some(&usize::MAX) {
                self.outline[i] = grown_outline(self.outline[i], t, mesh, |n| self.owner.get(n) == Some(&i));
                self.owner[t] = i;
                mine.push(t);
            }
        }
        self.members.push(mine.clone());
        self.count.push(mine.len());
        self.fitted_at.push(fitted_on.max(mine.len()).max(1));
        for &t in watch.watched(&mine) {
            self.reach(t, mesh, bar);
        }
        i
    }

    /// Vote `j`'s facets (`theirs`) all go to vote `i`, on `surface` (fitted on both) or its own (None): its region
    /// the two joined, the edges between them off the perimeter; `j` left with none. Then the facets beside a facet no
    /// vote has reach again: those it took, or all of its with a new surface.
    #[allow(clippy::too_many_arguments)] // reason: the fill's own state, the two votes and what moves between them
    fn merge(&mut self, j: usize, i: usize, surface: Option<Surface>, theirs: &[usize], mesh: &Mesh, bar: &Barriers, watch: &Watch) {
        let between: f64 = watch
            .watched(theirs)
            .map(|&t| {
                mesh.adjacency[t].iter().filter(|e| self.owner.get(e.neighbor) == Some(&i)).map(|e| shared_edge(mesh, t, e.neighbor)).sum::<f64>()
            })
            .sum();
        if let (Some(&a), Some(&b)) = (self.outline.get(i), self.outline.get(j)) {
            self.outline[i] = (a.0 + b.0, (a.1 + b.1 - 2.0 * between).max(0.0));
            self.outline[j] = (0.0, 0.0);
        }
        for &t in watch.watched(theirs) {
            self.owner[t] = i;
        }
        if let Some(m) = self.members.get_mut(i) {
            m.extend_from_slice(theirs);
        }
        if let Some(m) = self.members.get_mut(j) {
            m.clear();
        }
        let n = self.count.get(j).copied().unwrap_or(0);
        if let Some(c) = self.count.get_mut(i) {
            *c += n;
        }
        if let Some(c) = self.count.get_mut(j) {
            *c = 0;
        }
        let from = match (surface, self.votes.get_mut(i)) {
            (Some(s), Some(v)) => {
                v.surface = s;
                self.facets(i, watch)
            }
            _ => theirs.to_vec(),
        };
        for &t in watch.watched(&from) {
            if mesh.adjacency[t].iter().any(|e| self.owner.get(e.neighbor) == Some(&usize::MAX)) {
                self.reach(t, mesh, bar);
            }
        }
    }

    /// Each vote that gained or lost facets to claims fitted again ([`Fill::refit`]), once.
    fn settle(&mut self, mesh: &Mesh, bar: &Barriers, watch: &Watch) {
        for i in std::mem::take(&mut self.unsettled) {
            if watch.stopped() {
                return;
            }
            self.refit(i, mesh, bar, watch);
        }
    }

    /// Vote `i`'s facets now, sorted.
    fn facets(&self, i: usize, watch: &Watch) -> Vec<usize> {
        let Some(m) = self.members.get(i) else { return Vec::new() };
        let mut out: Vec<usize> = watch.watched(m).copied().filter(|&t| self.owner.get(t) == Some(&i)).collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Facet `t` (no vote's, or another's) is vote `i`'s now.
    fn give(&mut self, t: usize, i: usize) {
        if let Some(o) = self.owner.get_mut(t) {
            *o = i;
        }
        if let Some(m) = self.members.get_mut(i) {
            m.push(t);
        }
    }

    /// FITTED AGAIN. Vote `i`'s kind fitted on all its facets now, kept when it holds every one of them (at the
    /// vote's tolerance, facing along); then its facets beside a facet no vote has reach again, so the facets the new
    /// surface holds join the border (it only grows).
    fn refit(&mut self, i: usize, mesh: &Mesh, bar: &Barriers, watch: &Watch) {
        if let Some(c) = self.count.get(i).copied() {
            self.fitted_at[i] = c.max(1);
        }
        let support = self.facets(i, watch);
        let Some(v) = self.votes.get(i) else { return };
        if support.len() < CURVED_SEED || watch.stopped() {
            return;
        }
        let Some(fit) = fit_region_as(v.surface.kind(), &support, mesh, watch) else { return };
        if !holds_all(&fit.surface, &support, mesh, v.tol, self.cos_tol, watch) {
            return;
        }
        self.votes[i].surface = fit.surface;
        self.refitted += 1;
        for &t in watch.watched(&support) {
            if mesh.adjacency[t].iter().any(|e| self.owner.get(e.neighbor) == Some(&usize::MAX)) {
                self.reach(t, mesh, bar);
            }
        }
    }

    /// The facets beside facet `t` (its vote's) that its vote's surface holds, onto the border.
    fn reach(&mut self, t: usize, mesh: &Mesh, bar: &Barriers) {
        let Some(&i) = self.owner.get(t) else { return };
        let Some(v) = self.votes.get(i) else { return };
        let Some(&outline) = self.outline.get(i) else { return };
        let curved = v.surface.kind().curved();
        for (k, e) in mesh.adjacency[t].iter().enumerate() {
            let u = e.neighbor;
            if self.owner.get(u) == Some(&usize::MAX)
                && !bar.blocks(t, k)
                && !mesh.degenerate[u]
                && holds_facet(u, mesh, &v.surface, v.tol, self.cos_tol)
                && !(curved && size_crease(t, u, mesh))
            {
                let (area, perimeter) = grown_outline(outline, u, mesh, |n| self.owner.get(n) == Some(&i));
                let score = join_score(e.angle, t, u, mesh) * compact_score(area, perimeter);
                self.border.push((score.max(0.0).to_bits(), std::cmp::Reverse(self.reached), i, u));
                self.reached += 1;
            }
        }
    }

    /// Facet `u` goes to vote `i` whoever has it (the overfill), and the facets beside it it holds join the border.
    fn claim(&mut self, u: usize, i: usize, mesh: &Mesh, bar: &Barriers) {
        let Some(&was) = self.owner.get(u) else { return };
        if was == i {
            return;
        }
        if was != usize::MAX
            && let Some(&o) = self.outline.get(was)
        {
            self.outline[was] = shrunk_outline(o, u, mesh, |n| self.owner.get(n) == Some(&was));
        }
        if let Some(&o) = self.outline.get(i) {
            self.outline[i] = grown_outline(o, u, mesh, |n| self.owner.get(n) == Some(&i));
        }
        self.give(u, i);
        if let Some(c) = self.count.get_mut(i) {
            *c += 1;
        }
        if let Some(c) = self.count.get_mut(was) {
            *c = c.saturating_sub(1);
        }
        self.reach(u, mesh, bar);
        // both to be fitted again, the one that gains it and the one that loses it, once the claims settle
        // (Fill::settle: one fit each, however many facets moved)
        if self.refits {
            self.unsettled.insert(i);
            if was != usize::MAX {
                self.unsettled.insert(was);
            }
        }
    }

    /// The best-scored facet on the border no vote has yet goes to the vote that reached it: (the facet, the vote).
    /// None once the border is empty.
    /// With refits, the vote fitted again each time its facets double.
    fn step(&mut self, mesh: &Mesh, bar: &Barriers, watch: &Watch) -> Option<(usize, usize)> {
        while let Some((_, _, i, u)) = self.border.pop() {
            // a facet taken by then, or a vote merged into another (none of its own left)
            if self.owner.get(u) != Some(&usize::MAX) || (self.refits && self.count.get(i) == Some(&0)) {
                continue;
            }
            if let Some(&o) = self.outline.get(i) {
                self.outline[i] = grown_outline(o, u, mesh, |n| self.owner.get(n) == Some(&i));
            }
            self.give(u, i);
            if let Some(c) = self.count.get_mut(i) {
                *c += 1;
            }
            self.reach(u, mesh, bar);
            if self.refits && self.count.get(i).zip(self.fitted_at.get(i)).is_some_and(|(&c, &f)| c >= 2 * f) {
                self.refit(i, mesh, bar, watch);
            }
            return Some((u, i));
        }
        None
    }

    fn bytes(&self) -> usize {
        self.border.capacity() * std::mem::size_of::<(u64, std::cmp::Reverse<u64>, usize, usize)>()
            + self.owner.len() * std::mem::size_of::<usize>()
            + self.members.iter().map(|m| m.len() * std::mem::size_of::<usize>()).sum::<usize>()
    }

    /// The votes, each on the facets it filled (sorted), in the order they joined.
    fn into_votes(self, mesh: &Mesh, watch: &Watch) -> Vec<Vote> {
        let mut on: Vec<Vec<usize>> = vec![Vec::new(); self.votes.len()];
        for t in watch.indices(mesh.count) {
            if let Some(list) = self.owner.get(t).and_then(|&o| on.get_mut(o)) {
                list.push(t);
            }
        }
        watch.watched(self.votes.into_iter().zip(on)).map(|(v, support)| Vote { support, ..v }).collect()
    }
}

/// A painting's outlines and deviation (Game::score).
struct Score {
    perimeter: f64,
    rms: f64,
    worst: f64,
    /// The facets' face angles (deviation::face_angle, degrees) against their votes' surfaces: the RMS, by area, and
    /// the worst.
    angle_rms: f64,
    angle_worst: f64,
}

impl Score {
    fn say(&self, mesh: &Mesh) -> String {
        let tol = mesh.exact().max(f64::MIN_POSITIVE);
        format!(
            "perimeter {:.6}, rms {:.3}x the tolerance, worst {:.2}x, face angle rms {:.3} deg, worst {:.2} deg",
            self.perimeter,
            self.rms / tol,
            self.worst / tol,
            self.angle_rms,
            self.angle_worst
        )
    }
}

/// `now` against `was`, in percent.
fn change(now: f64, was: f64) -> f64 {
    if was > 0.0 { 100.0 * (now - was) / was } else { 0.0 }
}

/// THE GAME: the votes' seeding, fill and reclaiming passes ([`Game::play`]), within the walls (every scaffold plane
/// as going on without end, the loop planes' loops): each facet no vote has seeds a vote by exploring
/// ([`Game::seed`]), the votes fill one facet at a time ([`Game::step_watched`]), and each vote overfills in turn
/// ([`Game::overfill`]).
struct Game {
    axes: Vec<Axis>,
    bar: Barriers,
    fill: Fill,
    /// Facets an overfill claims, each for its vote, the nearest ring first (taken before the fill goes on).
    claims: std::collections::VecDeque<(usize, usize)>,
    /// The claims made for compactness alone (Game::transfer_compacts); the facets claimed this overfill.
    compacted: usize,
    moved: HashSet<usize>,
    /// How many groups merged whole into another (Game::merge_neighbours).
    merged: usize,
    /// How many facets the last seed was picked on.
    explored: usize,
    /// The votes that did not merge into a vote (Game::merge_neighbours): (it, the neighbour), the neighbour's size and
    /// this vote's kind then.
    unmerged: HashMap<(usize, usize), (usize, Kind)>,
}

impl Game {
    /// A game on `mesh` with `axes` and its walls `bar`, facets leaning up to `cos_tol` (cosine) from their surface.
    fn playing(mesh: &Mesh, axes: Vec<Axis>, bar: Barriers, cos_tol: f64) -> Game {
        Game {
            axes,
            bar,
            fill: Fill { refits: true, ..Fill::new(mesh, cos_tol) },
            claims: Default::default(),
            compacted: 0,
            moved: HashSet::new(),
            merged: 0,
            explored: 0,
            unmerged: HashMap::new(),
        }
    }

    /// A vote seeded at facet `t` (one no vote has), its kind found by exploring ([`explore`]): the region grown
    /// from it, best-joined first, with no surface yet; at each size every kind fitted on it, alive while it holds all
    /// of it; at the last size any kind is alive, the simplest of those. Then (the rewind: the exploring took nothing)
    /// the vote on the surface fitted on the facets it was picked on, its tolerance a little over their farthest
    /// corner (at most SHORT_REACH x the mesh's), and the fill starts again from `t` alone, knowing its surface. Returns its number, None when `t` is taken.
    fn seed(&mut self, mesh: &Mesh, t: usize, watch: &Watch) -> Option<usize> {
        if self.fill.owner.get(t) != Some(&usize::MAX) || mesh.degenerate.get(t) != Some(&false) {
            return None;
        }
        let tol = mesh.exact();
        let (surface, seed) = explore(t, mesh, &self.fill.owner, &self.axes, &self.bar, self.fill.cos_tol, watch);
        self.explored = seed.len();
        let far = watch.watched(&seed).map(|&u| corner_dist(u, mesh, &surface)).fold(0.0, f64::max);
        let start = (WIDEN_MARGIN * far).clamp(tol, SHORT_REACH * tol);
        // the surface as explored, not grown nor fitted again before the fill (grown over all it held, past any
        // crease, and fitted again there, a cone would bend onto the cylinder beside it): the fill refits it on the
        // facets it takes
        let own = start;
        let evidence = evidence_given(&seed, mesh, &surface, tol, &self.axes, watch);
        let v = Vote { surface, support: Vec::new(), evidence, tol: own, kept: false };
        // the rewind: the fill starts again from the facet clicked alone, knowing its surface (fitted again as its
        // facets double past those it was picked on)
        Some(self.fill.add(v, &[t], seed.len(), mesh, &self.bar, watch))
    }

    /// [`Game::step`], asking `watch`.
    fn step_watched(&mut self, mesh: &Mesh, watch: &Watch) -> Option<(usize, usize)> {
        while let Some((u, i)) = self.claims.pop_front() {
            if watch.ticks(1) {
                return None;
            }
            // another vote's facet where it lies closer to this vote's surface than to its own (its deviation goes
            // down, and the vote it leaves loses a facet it held worse), or where both votes stay within the mesh's
            // tolerance after it and the two outlines get more compact (transfer_compacts); each facet once an
            // overfill, so the claims end
            let j = self.fill.owner.get(u).copied().unwrap_or(usize::MAX);
            if j == i || !self.moved.insert(u) {
                continue;
            }
            if let (Some(a), Some(b)) = (self.fill.votes.get(i), self.fill.votes.get(j))
                && corner_dist(u, mesh, &a.surface) >= corner_dist(u, mesh, &b.surface)
            {
                if !self.transfer_compacts(u, i, j, mesh, watch) {
                    continue;
                }
                self.compacted += 1;
            }
            self.fill.claim(u, i, mesh, &self.bar);
            // and on: each neighbour of it another vote has that this vote's surface holds (decided as it comes up)
            if let Some(a) = self.fill.votes.get(i) {
                let curved = a.surface.kind().curved();
                for e in &mesh.adjacency[u] {
                    let n = e.neighbor;
                    if self.fill.owner.get(n).is_some_and(|&j| j != i && j != usize::MAX)
                        && !self.moved.contains(&n)
                        && !mesh.degenerate[n]
                        && holds_facet(n, mesh, &a.surface, a.tol, self.fill.cos_tol)
                        && !(curved && size_crease(u, n, mesh))
                    {
                        self.claims.push_back((n, i));
                    }
                }
            }
            return Some((u, i));
        }
        // the claims settled: the votes they moved facets between fitted again, then the fill goes on
        if !self.fill.unsettled.is_empty() {
            self.fill.settle(mesh, &self.bar, watch);
        }
        self.fill.step(mesh, &self.bar, watch)
    }

    /// The game played with no hand on it, as the painting seeds its votes ([`voted_on`]): the votes it was given
    /// fill first; then each facet of `order` no vote has seeds a vote ([`Game::seed`]: explored, the fill started
    /// again from it alone, knowing its kind) and the votes fill until none can go on; past `budget` facets explored
    /// in all, a facet seeds its own plane instead: the first pass. Then, up to `passes` in all, passes reclaiming:
    /// each vote in turn overfills ([`Game::overfill`]: its neighbours merged whole where one fit holds both, then
    /// facets claimed past it) and the fill goes on, while a pass makes the outlines shorter, the deviation or the
    /// face angles lower (Game::score; each pass told to the watch's debug). Returns the facets explored.
    fn play(&mut self, mesh: &Mesh, order: &[usize], budget: f64, passes: usize, watch: &Watch) -> usize {
        let mut work = 0usize;
        let mut charge = watch.charge("the game's fill");
        self.run(mesh, &mut charge, watch);
        for (k, &t) in watch.watched(order.iter().enumerate()) {
            if k % WATCH_EVERY == 0 {
                watch.progress(Stage::Painting, k, order.len());
            }
            if self.fill.owner.get(t) != Some(&usize::MAX) || mesh.degenerate.get(t) != Some(&false) {
                continue;
            }
            if (work as f64) < budget {
                self.seed(mesh, t, watch);
                work += self.explored;
            } else {
                let tol = mesh.exact();
                let surface = Surface::Plane { origin: mesh.centroids[t], normal: mesh.normals[t] };
                let evidence = evidence_given(&[t], mesh, &surface, tol, &self.axes, watch);
                let v = Vote { surface, support: Vec::new(), evidence, tol, kept: false };
                self.fill.add(v, &[t], 1, mesh, &self.bar, watch);
            }
            self.run(mesh, &mut charge, watch);
        }
        // the passes: the first, the fill above; then, up to `passes` in all, reclaiming each vote's neighbours (each
        // vote in turn overfilling, then the fill), while one makes the outlines shorter, the deviation or the face
        // angles lower
        let mut was = self.score(mesh, watch);
        watch.note(|| format!("votes pass 1 (the fill): {} votes; {}", self.fill.count.iter().filter(|&&c| c > 0).count(), was.say(mesh)));
        for pass in 2..=passes {
            let (merged, compacted, refitted) = (self.merged, self.compacted, self.fill.refitted);
            let taken: usize = self.fill.count.iter().sum();
            let mut moved = 0usize;
            for i in watch.indices(self.fill.votes.len()) {
                let Some(&t) = self.fill.facets(i, watch).first() else { continue };
                self.overfill(mesh, t, watch);
                moved += self.claims.len();
                self.run(mesh, &mut charge, watch);
            }
            if watch.stopped() {
                break;
            }
            let now = self.score(mesh, watch);
            let better = now.perimeter < was.perimeter || now.rms < was.rms || now.angle_rms < was.angle_rms;
            watch.note(|| {
                format!(
                    "votes pass {pass} (reclaiming): {} votes, {} merged, {} facets to claim, {} for compactness, {} refits, {} facets more filled; {} (perimeter {:+.2}%, rms {:+.2}%, face angle rms {:+.2}%){}",
                    self.fill.count.iter().filter(|&&c| c > 0).count(),
                    self.merged - merged,
                    moved,
                    self.compacted - compacted,
                    self.fill.refitted - refitted,
                    self.fill.count.iter().sum::<usize>().saturating_sub(taken),
                    now.say(mesh),
                    change(now.perimeter, was.perimeter),
                    change(now.rms, was.rms),
                    change(now.angle_rms, was.angle_rms),
                    if better { "" } else { ": none lower, the last pass" }
                )
            });
            was = now;
            if !better {
                break;
            }
        }
        work
    }

    /// The painting as the fill has it: the outlines' length (each edge between two votes, or a vote and a facet
    /// none has, once), the facets' deviation from their votes' surfaces (each facet's farthest corner: the RMS, by
    /// area, and the worst), and their face angles against them (the RMS, by area, and the worst).
    fn score(&self, mesh: &Mesh, watch: &Watch) -> Score {
        let (mut perimeter, mut sq, mut area, mut worst) = (0.0, 0.0, 0.0, 0.0f64);
        let (mut angle_sq, mut angle_worst) = (0.0, 0.0f64);
        for t in watch.indices(mesh.count) {
            let o = self.fill.owner[t];
            for e in &mesh.adjacency[t] {
                if e.neighbor > t && self.fill.owner.get(e.neighbor) != Some(&o) {
                    perimeter += shared_edge(mesh, t, e.neighbor);
                }
            }
            if let Some(v) = self.fill.votes.get(o) {
                let d = corner_dist(t, mesh, &v.surface);
                sq += mesh.areas[t] * d * d;
                area += mesh.areas[t];
                worst = worst.max(d);
                let a = face_angle(t, mesh, &v.surface);
                angle_sq += mesh.areas[t] * a * a;
                angle_worst = angle_worst.max(a);
            }
        }
        let rms = |sq: f64| if area > 0.0 { (sq / area).sqrt() } else { 0.0 };
        Score { perimeter, rms: rms(sq), worst, angle_rms: rms(angle_sq), angle_worst }
    }

    /// The fill (and an overfill's claims) run until no vote can go on, the fill's arrays in the ledger.
    fn run(&mut self, mesh: &Mesh, charge: &mut super::watch::Charge, watch: &Watch) {
        let mut taken = 0usize;
        while self.step_watched(mesh, watch).is_some() {
            if watch.ticks(1) {
                return;
            }
            taken += 1;
            if taken.is_multiple_of(super::watch::ASK_EVERY) && charge.set(self.fill.bytes()) {
                return;
            }
        }
        charge.set(self.fill.bytes());
    }

    /// MERGED WHOLE. Each group beside vote `i` and no larger, near one surface with it (either's surface reaching
    /// every facet of the other, or two planes at a slight bend), fitted with it as one as every kind: of the fits that
    /// hold every facet of both within the mesh's tolerance (facing along), the simplest is kept, unless a more complex
    /// one is MERGE_DEVIATION_GAIN times closer (its worst corner; none tried past a fit within MERGE_NOISE of the
    /// tolerance), and the group joins `i` on it; if none holds, the group stays. Tried again until no neighbour
    /// merges.
    fn merge_neighbours(&mut self, i: usize, mesh: &Mesh, watch: &Watch) {
        let tol = mesh.exact();
        let cos_tol = self.fill.cos_tol;
        let mut mine = self.fill.facets(i, watch);
        // the facets to look round for neighbours: all of this vote's at first, then those each sweep merged
        let mut fresh = mine.clone();
        while !fresh.is_empty() && !watch.stopped() {
            let mut next: Vec<usize> = watch
                .watched(&fresh)
                .flat_map(|&t| mesh.adjacency[t].iter().map(|e| e.neighbor))
                .filter_map(|n| self.fill.owner.get(n).copied().filter(|&j| j != i && j != usize::MAX))
                .collect();
            next.sort_unstable();
            next.dedup();
            // a neighbour that did not merge is tried again only once it or this vote's kind has changed since: this
            // vote growing on one surface does not help (no surface holds the two once none held them with less of
            // this one), a new kind may (two planes merged as a cylinder hold the next strip)
            let kind = self.fill.votes.get(i).map(|v| v.surface.kind());
            next.retain(|&j| self.unmerged.get(&(i, j)).map(|&(n, k)| (n, k)) != self.fill.count.get(j).copied().zip(kind));
            // and only a neighbour no larger than this vote: a larger one takes this one in on its own turn
            fresh.clear();
            for &j in watch.watched(&next) {
                if self.fill.count.get(j) > self.fill.count.get(i) {
                    continue;
                }
                let (Some(va), Some(vb)) = (self.fill.votes.get(i), self.fill.votes.get(j)) else { continue };
                let a = va.surface.kind();
                let theirs = self.fill.facets(j, watch);
                // fitted as one only where they are already near one surface: either's surface reaching every facet of
                // the other (SHORT_REACH x the tolerance, facing along), or two planes at a slight bend (strips of one
                // curved face, finely faceted: each held by a plane, the curve showing only across both). Farther, a
                // fit of both is a flexible kind spanning two faces (a torus over a plane and the fillet beside it)
                let reaches = |s: &Surface, set: &[usize]| {
                    watch.watched(set).all(|&t| corner_dist(t, mesh, s) <= SHORT_REACH * tol && faces_along(t, mesh, s, cos_tol))
                };
                let strips = matches!((va.surface, vb.surface), (Surface::Plane { normal: na, .. }, Surface::Plane { normal: nb, .. })
                    if dot(na, nb) >= STRIP_BEND_MAX.to_radians().cos());
                let near = strips || reaches(&va.surface, &theirs) || reaches(&vb.surface, &mine);
                // the two as one, fitted as every kind; of the fits holding every facet of both, the simplest, unless
                // a more complex one is at least MERGE_DEVIATION_GAIN times closer (its worst corner); none: no merge
                let both: Vec<usize> = if near { mine.iter().chain(&theirs).copied().collect() } else { Vec::new() };
                let mut surface: Option<(Surface, f64)> = None;
                for kind in KINDS.into_iter().filter(|_| near) {
                    let Some(fit) = fit_region_as(kind, &both, mesh, watch) else { continue };
                    if !super::scaffold::surface_plausible(&fit.surface, mesh) || !holds_all(&fit.surface, &both, mesh, tol, cos_tol, watch) {
                        continue;
                    }
                    let worst = watch.watched(&both).map(|&t| corner_dist(t, mesh, &fit.surface)).fold(0.0, f64::max);
                    if surface.is_none_or(|(_, w)| w >= MERGE_DEVIATION_GAIN * worst) {
                        surface = Some((fit.surface, worst));
                    }
                    // a fit this close is the mesh's rounding: a more complex kind closer still is not seen in the
                    // facets, and is not fitted
                    if surface.is_some_and(|(_, w)| w < MERGE_NOISE * tol) {
                        break;
                    }
                }
                let surface = surface.map(|(s, _)| Some(s));
                let Some(surface) = surface else {
                    let at = self.fill.count.get(j).copied().unwrap_or(0);
                    self.unmerged.insert((i, j), (at, a));
                    continue;
                };
                self.fill.merge(j, i, surface, &theirs, mesh, &self.bar, watch);
                self.merged += 1;
                mine.extend_from_slice(&theirs);
                if self.fill.votes.get(i).is_some_and(|v| v.surface.kind() != a) {
                    // a new kind: every neighbour round the whole vote is tried again on it in the next sweep
                    fresh.clone_from(&mine);
                } else {
                    fresh.extend_from_slice(&theirs);
                }
                if watch.stopped() {
                    return;
                }
            }
        }
    }

    /// Whether facet `u` going from vote `j` to vote `i` leaves both within the mesh's tolerance (the one asked for:
    /// the worst corner of each one's facets after it), `u` facing along `i`'s surface (faces_along, the votes' face
    /// angle), and makes the two more compact (the sum of their perimeters over their areas goes down).
    fn transfer_compacts(&self, u: usize, i: usize, j: usize, mesh: &Mesh, watch: &Watch) -> bool {
        let limit = mesh.exact();
        let (Some(a), Some(b)) = (self.fill.votes.get(i), self.fill.votes.get(j)) else { return false };
        let worst =
            |k: usize, s: &Surface| self.fill.facets(k, watch).into_iter().filter(|&t| t != u).map(|t| corner_dist(t, mesh, s)).fold(0.0, f64::max);
        if !holds_facet(u, mesh, &a.surface, limit, self.fill.cos_tol) || worst(i, &a.surface) > limit || worst(j, &b.surface) > limit {
            return false;
        }
        let (Some(&oi), Some(&oj)) = (self.fill.outline.get(i), self.fill.outline.get(j)) else { return false };
        let ni = grown_outline(oi, u, mesh, |n| self.fill.owner.get(n) == Some(&i));
        let nj = shrunk_outline(oj, u, mesh, |n| self.fill.owner.get(n) == Some(&j));
        outline_ratio(ni) + outline_ratio(nj) < outline_ratio(oi) + outline_ratio(oj)
    }

    /// The overfill of facet `t`'s vote: first each group beside it merged whole where one fit holds both within the
    /// tolerance ([`Game::merge_neighbours`]); then OVERFILL_RINGS rings of facets past where it stopped, walls or not, every
    /// one its surface holds (overfill_rings), claimed a step each ([`Game::step`]): one no vote has, or another
    /// vote's that lies closer to this vote's surface than to its own; from each, the vote fills on, and claims on
    /// into the other votes' facets beside it that it fits more closely, until none is left (the equilibrium). Returns how many facets it will claim, None when no vote has `t`.
    fn overfill(&mut self, mesh: &Mesh, t: usize, watch: &Watch) -> Option<usize> {
        let i = *self.fill.owner.get(t).filter(|&&i| i != usize::MAX)?;
        self.merge_neighbours(i, mesh, watch);
        let support = self.fill.facets(i, watch);
        let v = self.fill.votes.get(i)?;
        let more = overfill_rings(&support, mesh, &v.surface, v.tol, self.fill.cos_tol, watch);
        let n = more.len();
        self.moved.clear();
        self.claims.extend(more.into_iter().map(|u| (u, i)));
        Some(n)
    }
}

/// Two votes merged are fitted as every kind: a more complex kind is taken over a simpler one that holds both only
/// when its worst corner is at least this many times closer (see `merge_neighbours`).
const MERGE_DEVIATION_GAIN: f64 = 1.2;
/// A merge's fit whose worst corner is within this fraction of the tolerance is as close as the facets show: no more
/// complex kind is tried after it.
const MERGE_NOISE: f64 = 0.3;
/// Two plane votes side by side are fitted together when their planes bend apart by no more than this (degrees): a
/// curved face faceted finely enough for a plane to hold a few strips of it (see `merge_neighbours`).
const STRIP_BEND_MAX: f64 = 20.0;

/// The most facets exploring grows over while no kind is alive yet (see [`explore`]).
const EXPLORE_BLIND: usize = 96;

/// EXPLORING. From facet `t`, a region grown with no surface yet: the best-joined facet on its border first
/// ([`join_score`]), across no wall, no edge bending more than BEND_MAX and no size crease, onto facets no vote has
/// (`owner`). At CURVED_SEED facets, then at each doubling, every kind is fitted on the region (freely, and a curved
/// kind about each axis near it): alive while a fit holds all of it within SHORT_REACH times the tolerance. The
/// region grows until no kind is alive after one was (none alive yet, up to EXPLORE_BLIND facets), or it can grow
/// no more. The pick: the simplest kind alive at the last size
/// any was (a plane while the region is flat, a cylinder once it curves one way, ...); a region of fewer than
/// CURVED_SEED facets, or none alive at the first size, a plane on fewer facets, down to the facet's own. Returns the
/// surface and the facets it was picked on.
fn explore(t: usize, mesh: &Mesh, owner: &[usize], axes: &[Axis], bar: &Barriers, cos_tol: f64, watch: &Watch) -> (Surface, Vec<usize>) {
    use std::cmp::Reverse;
    let tol = mesh.exact();
    let reach = SHORT_REACH * tol;
    let mut region = vec![t];
    let mut inside: HashSet<usize> = HashSet::from([t]);
    let mut border: std::collections::BinaryHeap<(u64, Reverse<u64>, usize)> = std::collections::BinaryHeap::new();
    let mut reached = 0u64;
    let mut outline = grown_outline((0.0, 0.0), t, mesh, |_| false);
    let mut push = |f: usize, border: &mut std::collections::BinaryHeap<(u64, Reverse<u64>, usize)>, inside: &HashSet<usize>, outline: (f64, f64)| {
        for (k, e) in mesh.adjacency[f].iter().enumerate() {
            let u = e.neighbor;
            if !inside.contains(&u)
                && owner.get(u) == Some(&usize::MAX)
                && !mesh.degenerate[u]
                && e.angle <= BEND_MAX
                && !bar.blocks(f, k)
                && !size_crease(f, u, mesh)
            {
                let (area, perimeter) = grown_outline(outline, u, mesh, |n| inside.contains(&n));
                let score = join_score(e.angle, f, u, mesh) * compact_score(area, perimeter);
                border.push((score.max(0.0).to_bits(), Reverse(reached), u));
                reached += 1;
            }
        }
    };
    push(t, &mut border, &inside, outline);
    // each kind's best fit on `tris`: (the fit, its farthest corner, its facets not facing along); alive when it holds
    let fitted = |kind: Kind, tris: &[usize]| -> Option<(Surface, f64, usize)> {
        let near = if kind.curved() { axes_near(tris, mesh, axes, watch) } else { Vec::new() };
        candidates(kind, tris, mesh, axes, &near, watch)
            .into_iter()
            .filter(|(s, _)| super::scaffold::surface_plausible(s, mesh))
            .map(|(s, _)| {
                let far = watch.watched(tris).map(|&u| corner_dist(u, mesh, &s)).fold(0.0, f64::max);
                let away = watch.watched(tris).filter(|&&u| !faces_along(u, mesh, &s, cos_tol)).count();
                (s, far, away)
            })
            .min_by(|a, b| a.2.cmp(&b.2).then(a.1.total_cmp(&b.1)))
    };
    let mut last: Option<(usize, Surface)> = None;
    let mut want = CURVED_SEED;
    loop {
        while region.len() < want {
            if watch.ticks(1) {
                break;
            }
            let Some((_, _, u)) = border.pop() else { break };
            if inside.contains(&u) {
                continue;
            }
            outline = grown_outline(outline, u, mesh, |n| inside.contains(&n));
            inside.insert(u);
            region.push(u);
            push(u, &mut border, &inside, outline);
        }
        let ended = region.len() < want || watch.stopped();
        if region.len() < CURVED_SEED {
            break;
        }
        let mut alive: Option<Surface> = None;
        for kind in KINDS {
            if let Some((s, far, away)) = fitted(kind, &region)
                && far <= reach
                && away == 0
            {
                // the simplest kind alive: the pick at this size (the kinds tried simplest first), the rest not tried
                alive = Some(s);
                break;
            }
        }
        match alive {
            Some(s) => last = Some((region.len(), s)),
            // dead after living: the region crossed into another surface
            None if last.is_some() => break,
            // none yet: a small region is read wrong as often as not (a strip along a fillet gives any axis);
            // grown further, up to EXPLORE_BLIND
            None if region.len() >= EXPLORE_BLIND => break,
            None => {}
        }
        if ended {
            break;
        }
        want *= 2;
    }
    let picked = last.map(|(n, s)| (s, region[..n].to_vec()));
    let (surface, seed) = picked.unwrap_or_else(|| {
        // too few facets, or nothing alive at the first size: a plane on fewer facets, down to the facet's own
        let own = (Surface::Plane { origin: mesh.centroids[t], normal: mesh.normals[t] }, vec![t]);
        let plane = (2..CURVED_SEED.min(region.len() + 1)).rev().find_map(|n| {
            let tris = &region[..n];
            let (s, far, away) = fitted(Kind::Plane, tris)?;
            (far <= reach && away == 0).then(|| (s, tris.to_vec()))
        });
        plane.unwrap_or(own)
    });
    let mut seed = seed;
    seed.sort_unstable();
    (surface, seed)
}

/// A region's (area, perimeter) once facet `u` joins it (`inside`: whether a facet is in it): its area added, its
/// edges along the region's facets taken off the perimeter, the others added.
fn grown_outline((area, perimeter): (f64, f64), u: usize, mesh: &Mesh, inside: impl Fn(usize) -> bool) -> (f64, f64) {
    let c = [mesh.corner(u, 0), mesh.corner(u, 1), mesh.corner(u, 2)];
    let own: f64 = (0..3).map(|k| norm(sub(c[k], c[(k + 1) % 3]))).sum();
    let along: f64 = mesh.adjacency[u].iter().filter(|e| inside(e.neighbor)).map(|e| shared_edge(mesh, u, e.neighbor)).sum();
    (area + mesh.areas.get(u).copied().unwrap_or(0.0), (perimeter + own - 2.0 * along).max(0.0))
}

/// A region's (area, perimeter) once facet `u` leaves it (`inside`: whether a facet is in it): the inverse of
/// [`grown_outline`].
fn shrunk_outline((area, perimeter): (f64, f64), u: usize, mesh: &Mesh, inside: impl Fn(usize) -> bool) -> (f64, f64) {
    let c = [mesh.corner(u, 0), mesh.corner(u, 1), mesh.corner(u, 2)];
    let own: f64 = (0..3).map(|k| norm(sub(c[k], c[(k + 1) % 3]))).sum();
    let along: f64 = mesh.adjacency[u].iter().filter(|e| inside(e.neighbor)).map(|e| shared_edge(mesh, u, e.neighbor)).sum();
    ((area - mesh.areas.get(u).copied().unwrap_or(0.0)).max(0.0), (perimeter - own + 2.0 * along).max(0.0))
}

/// A region's perimeter over its area (0 for an empty one).
fn outline_ratio((area, perimeter): (f64, f64)) -> f64 {
    if area > 0.0 { perimeter / area } else { 0.0 }
}

/// A region's compactness as a score: its perimeter against a circle's of its area (`q`, 1 for a circle, more for
/// anything else): 1 for a circle, 0.98 for twice a circle's perimeter, 0.98 again for each more, never below
/// COMPACT_FLOOR.
fn compact_score(area: f64, perimeter: f64) -> f64 {
    if !(area > 0.0) {
        return 1.0;
    }
    let q = (perimeter / (2.0 * (std::f64::consts::PI * area).sqrt())).max(1.0);
    0.98f64.powf(q - 1.0).max(COMPACT_FLOOR)
}

/// The least the compactness takes off a facet's score (compact_score).
const COMPACT_FLOOR: f64 = 0.9;

/// How well facet `u` joins facet `t` across their shared edge (bending `angle` degrees), from 1 (best) down: the
/// bend's score ([`bend_score`]) times the shapes' ([`size_score`]) (the fill and exploring multiply it by the
/// region's compactness once `u` joins it, compact_score): each facet's ratio of its other two edges (the
/// longer over the shorter), the two ratios compared. Facets of one shape score alike whatever their size (the two
/// halves of a quad, a fan's facets); a sliver beside a fat facet scores low.
fn join_score(angle: f64, t: usize, u: usize, mesh: &Mesh) -> f64 {
    // each facet's shape: the ratio of its other two edges; the two facets' ratios compared
    let sizes = match (other_edges(t, u, mesh), other_edges(u, t, mesh)) {
        (Some([a0, a1]), Some([b0, b1])) => size_score(ratio_diff(ratio_diff(a0, a1) + 1.0, ratio_diff(b0, b1) + 1.0)),
        _ => 1.0,
    };
    bend_score(angle) * sizes
}

/// A bend's score: 1 flat, 0.3 at 30 degrees (linear between), then 0.1 less for every 10 degrees more.
fn bend_score(angle: f64) -> f64 {
    if angle <= 30.0 { 1.0 - 0.7 * angle / 30.0 } else { 0.3 - 0.01 * (angle - 30.0) }
}

/// How much two lengths differ: the longer over the shorter, less 1 (0 alike, 1 one twice the other); infinite where
/// one is 0.
fn ratio_diff(a: f64, b: f64) -> f64 {
    let (lo, hi) = (a.min(b), a.max(b));
    if lo > 0.0 {
        hi / lo - 1.0
    } else if hi > 0.0 {
        f64::INFINITY
    } else {
        0.0
    }
}

/// The shapes' score, for two facets' edge ratios differing by `diff` (ratio_diff): 1 alike, 0.05 less for every 0.1
/// of difference, never below 0.8.
fn size_score(diff: f64) -> f64 {
    (1.0 - 0.5 * diff).max(0.8)
}

/// The lengths of facet `t`'s two edges not shared with facet `u`, the shorter first: None when they share no edge.
fn other_edges(t: usize, u: usize, mesh: &Mesh) -> Option<[f64; 2]> {
    let c = [mesh.corner(t, 0), mesh.corner(t, 1), mesh.corner(t, 2)];
    let theirs = [exact_key(mesh.corner(u, 0)), exact_key(mesh.corner(u, 1)), exact_key(mesh.corner(u, 2))];
    let own: Vec<usize> = (0..3).filter(|&k| !theirs.contains(&exact_key(c[k]))).collect();
    let [apex] = own[..] else { return None };
    let (a, b) = (norm(sub(c[apex], c[(apex + 1) % 3])), norm(sub(c[apex], c[(apex + 2) % 3])));
    Some([a.min(b), a.max(b)])
}

/// The rings of facets a vote overfills past where it stopped (see [`Game::merge_neighbours`]).
const OVERFILL_RINGS: usize = 2;

/// The facets joined to `seed` (through each other) that `s` holds, `seed`'s held ones among them; a curved `s` across
/// no size crease (size_crease).
fn grow_held(seed: &[usize], mesh: &Mesh, s: &Surface, tol: f64, cos_tol: f64, bar: &Barriers, watch: &Watch) -> Vec<usize> {
    // a curved surface stops at a size crease: a large flat facet beyond a fillet's chords can lie on a sphere through
    // their corners
    let curved = s.kind().curved();
    let mut seen: HashSet<usize> = HashSet::new();
    let mut stack: Vec<usize> = watch.watched(seed).copied().filter(|&t| holds_facet(t, mesh, s, tol, cos_tol) && seen.insert(t)).collect();
    let mut out = Vec::new();
    while let Some(t) = stack.pop() {
        // each facet a tick: stopped, what it grew over so far
        if watch.ticks(1) {
            break;
        }
        out.push(t);
        for (k, e) in mesh.adjacency[t].iter().enumerate() {
            let u = e.neighbor;
            if !seen.contains(&u)
                && !bar.blocks(t, k)
                && !mesh.degenerate[u]
                && holds_facet(u, mesh, s, tol, cos_tol)
                && !(curved && size_crease(t, u, mesh))
            {
                seen.insert(u);
                stack.push(u);
            }
        }
    }
    out.sort_unstable();
    out
}

/// A facet's width: twice its area over its longest edge (its size across the curvature on a curved face, whatever its
/// length along a cylinder's or a cone's straight lines).
fn width(t: usize, mesh: &Mesh) -> f64 {
    let c = [mesh.corner(t, 0), mesh.corner(t, 1), mesh.corner(t, 2)];
    let longest = (0..3).map(|k| norm(sub(c[k], c[(k + 1) % 3]))).fold(0.0, f64::max);
    if longest > 0.0 { 2.0 * mesh.areas.get(t).copied().unwrap_or(0.0) / longest } else { 0.0 }
}

/// The width of the mesh round facet `t`: the median of its own width and its neighbours' (the mean of the middle two of
/// four). A needle alone between wide facets of its surface (a strip split into a triangle and a sliver) takes their
/// size; a band of thin chords (a fillet's) stays thin.
fn local_width(t: usize, mesh: &Mesh) -> f64 {
    let mut w: Vec<f64> = std::iter::once(t).chain(mesh.adjacency[t].iter().map(|e| e.neighbor)).map(|u| width(u, mesh)).collect();
    w.sort_by(|a, b| a.total_cmp(b));
    let n = w.len();
    match n {
        0 => 0.0,
        _ if n % 2 == 1 => w[n / 2],
        _ => 0.5 * (w[n / 2 - 1] + w[n / 2]),
    }
}

/// Whether the edge between facets `t` and `u` (neighbours) is a size crease: one of them more than SIZE_CREASE times as
/// high across it as the other, and the mesh round it (local_width) more than SIZE_CREASE times as wide.
fn size_crease(t: usize, u: usize, mesh: &Mesh) -> bool {
    let (Some(&at), Some(&au)) = (mesh.areas.get(t), mesh.areas.get(u)) else { return false };
    let ct = [mesh.corner(t, 0), mesh.corner(t, 1), mesh.corner(t, 2)];
    let cu = [mesh.corner(u, 0), mesh.corner(u, 1), mesh.corner(u, 2)];
    // the shared edge: the two corners of t nearest u's (the third is its opposite corner)
    let off = |p: V3| cu.iter().map(|&q| norm(sub(p, q))).fold(f64::INFINITY, f64::min);
    let far = (0..3).max_by(|&a, &b| off(ct[a]).total_cmp(&off(ct[b]))).unwrap_or(0);
    let len = norm(sub(ct[(far + 1) % 3], ct[(far + 2) % 3]));
    if !(len > 0.0) {
        return false;
    }
    let (ht, hu) = (2.0 * at / len, 2.0 * au / len);
    if ht.max(hu) <= SIZE_CREASE * ht.min(hu) {
        return false;
    }
    let (wt, wu) = (local_width(t, mesh), local_width(u, mesh));
    wt.min(wu) > 0.0 && wt.max(wu) > SIZE_CREASE * wt.min(wu)
}

/// `kind` fitted on `tris` freely, then (a curved kind) about each of the axes `near` (indices into `axes`), each with
/// the axis it was fitted about.
fn candidates(kind: Kind, tris: &[usize], mesh: &Mesh, axes: &[Axis], near: &[usize], watch: &Watch) -> Vec<(Surface, Option<usize>)> {
    let mut fits: Vec<(Surface, Option<usize>)> = fit_region_as(kind, tris, mesh, watch).map(|f| (f.surface, None)).into_iter().collect();
    if kind.curved() {
        fits.extend(near.iter().filter_map(|&a| about(kind, tris, mesh, axes.get(a)?, watch).map(|f| (f, Some(a)))));
    }
    fits
}

/// A surface's outcome: taken, else whether it held the facets it was tried on.
fn outcome(taken: bool, held: bool) -> Outcome {
    if taken {
        Outcome::Taken
    } else if held {
        Outcome::Held
    } else {
        Outcome::Missed
    }
}

/// A vote's own tolerance (see [`surfaces`]): from `start` (`tol`, or a profile's own), raised while facets going on
/// from `support` lie a little beyond it, up to SHORT_REACH times `tol`, `s` grown and fitted again at each. Returns the surface, its facets and its tolerance.
#[allow(clippy::too_many_arguments)] // the vote and the seeding's state, passed down as it is
fn widen(
    mut s: Surface,
    mut support: Vec<usize>,
    mesh: &Mesh,
    tol: f64,
    start: f64,
    cos_tol: f64,
    bar: &Barriers,
    trace: &Trace,
    watch: &Watch,
) -> (Surface, Vec<usize>, f64) {
    let mut own = start.max(tol);
    let goes_on = GOES_ON.to_radians().cos();
    for _ in 0..ADAPT_ROUNDS {
        let inside: HashSet<usize> = watch.watched(&support).copied().collect();
        let mut far = 0.0f64;
        for &f in watch.watched(&support) {
            for (k, e) in mesh.adjacency[f].iter().enumerate() {
                let u = e.neighbor;
                if bar.blocks(f, k) {
                    continue;
                }
                // going on along the surface: facing along it within GOES_ON (on a curved surface the facets' own
                // bend is its curvature)
                if inside.contains(&u) || mesh.degenerate[u] || dot(mesh.normals[u], s.normal(mesh.centroids[u])).abs() < goes_on {
                    continue;
                }
                let d = corner_dist(u, mesh, &s);
                if d > own && d <= SHORT_REACH * tol {
                    far = far.max(d);
                }
            }
        }
        if far == 0.0 {
            break;
        }
        own = (WIDEN_MARGIN * far).min(SHORT_REACH * tol);
        support = grow_held(&support, mesh, &s, own, cos_tol, bar, watch);
        if let Some(s2) = fit_region_as(s.kind(), &support, mesh, watch).map(|f| f.surface) {
            let ok = holds_all(&s2, &support, mesh, own, cos_tol, watch);
            trace.record(|| {
                let what = format!("{} fitted again on its {} facets, its tolerance widened to {own:.3e}", s2.kind().name(), support.len());
                built(Step::Widening, s2, &support, what, outcome(ok, ok))
            });
            if ok {
                s = s2;
                support = grow_held(&support, mesh, &s, own, cos_tol, bar, watch);
            }
        }
    }
    (s, support, own)
}

/// See [`widen`]: a vote's tolerance is raised to this much above the farthest facet going on from it.
pub(crate) const WIDEN_MARGIN: f64 = 1.05;
/// See [`widen`]: facets going on from a vote face along its surface within GOES_ON degrees and lie within SHORT_REACH
/// times the mesh's tolerance; at most ADAPT_ROUNDS raises.
const GOES_ON: f64 = 1.0;
pub(crate) const SHORT_REACH: f64 = 2.5;
const ADAPT_ROUNDS: usize = 2;

/// The facets [`surfaces`] fits in all, per facet of the mesh, before it stops fitting.
const WORK_PER_FACET: f64 = 8.0;

/// The votes as a painting, to look at and measure as one (the partition a solid built from them would have): each
/// vote's facets, in their connected parts, a group on its surface; the facets no vote kept, in their parts, groups
/// with no surface. Then neighbouring groups one surface holds are joined (join.rs), and the outlines smoothed, at
/// the mesh's tolerance. Nothing is grown or refined.
pub fn painted(mesh: &Mesh, votes: &[Vote], watch: &Watch) -> Result<Painted, Error> {
    painted_traced(mesh, votes, watch, &Trace::off())
}

/// [`painted`], recording the surfaces the joining fits, and each join made, in `trace`.
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn painted_traced(mesh: &Mesh, votes: &[Vote], watch: &Watch, trace: &Trace) -> Result<Painted, Error> {
    // each step one of JOINING_STEPS
    let step = |k: usize| -> Result<(), Error> {
        watch.check()?;
        watch.progress(Stage::Joining, k, JOINING_STEPS);
        Ok(())
    };
    step(0)?;
    let mut p = parts_painted(mesh, votes, watch);
    // the groups' facets and each facet's group, in the ledger
    let painting = |p: &Painted| {
        watch.watched(&p.groups).map(|g| std::mem::size_of_val(g) + g.tris.len() * std::mem::size_of::<usize>()).sum::<usize>()
            + p.owner.len() * std::mem::size_of::<i64>()
    };
    watch.hold(Holder::Painting, painting(&p))?;
    step(1)?;
    let (groups, _) = super::join::join_neighbours(mesh, p.groups, &mut p.owner, watch, trace);
    p.groups = groups;
    // join_neighbours stops early once cancelled: what it joined is not all
    step(2)?;
    super::smooth::smooth_outlines(mesh, &mut p.groups, &mut p.owner, watch);
    // smoothing's tables let go; over the quota, the step's check says so
    step(JOINING_STEPS)?;
    watch.hold(Holder::Outlines, 0)?;
    Ok(p)
}

/// The steps of [`Stage::Joining`] in [`painted`]: the groups made, neighbours on one surface joined, the outlines
/// smoothed.
const JOINING_STEPS: usize = 3;

/// The votes' facets, each vote's connected parts a group on its surface, the rest groups with no surface.
fn parts_painted(mesh: &Mesh, votes: &[Vote], watch: &Watch) -> Painted {
    let mut groups: Vec<Group> = Vec::new();
    let mut owner = vec![-1i64; mesh.count];
    for v in watch.watched(votes) {
        for part in mesh.parts(&v.support, watch) {
            let max_deviation = worst_distance(&part, mesh, &v.surface, f64::INFINITY, watch);
            let fit = Fit {
                surface: v.surface,
                residual: max_deviation,
                score: f64::INFINITY,
                axis_cost: f64::INFINITY,
                start_only: false,
                rel_residual: f64::INFINITY,
            };
            let kind = Some(v.surface.kind());
            groups.push(Group {
                tol: Some(v.tol),
                id: groups.len(),
                tris: part,
                painted: kind,
                kind,
                fit: Some(fit),
                max_deviation,
                typed_by: "vote",
            });
        }
    }
    for g in watch.watched(&groups) {
        for &t in watch.watched(&g.tris) {
            owner[t] = g.id as i64;
        }
    }
    let left: Vec<usize> = watch.indices(mesh.count).filter(|&t| owner[t] < 0).collect();
    for part in mesh.parts(&left, watch) {
        for &t in watch.watched(&part) {
            owner[t] = groups.len() as i64;
        }
        groups.push(Group {
            tol: None,
            id: groups.len(),
            tris: part,
            painted: None,
            kind: None,
            fit: None,
            max_deviation: f64::NAN,
            typed_by: "vote: none",
        });
    }
    // the facets in no group (those no vote kept are in groups with no surface)
    let unpainted = watch.watched(&owner).filter(|&&o| o < 0).count();
    Painted { groups, owner, fills: votes.len(), unpainted }
}

#[cfg(test)]
mod fill_tests {
    use super::{bend_score, compact_score, ratio_diff, size_score};

    #[test]
    fn compactness_scores_as_set() {
        let pi = std::f64::consts::PI;
        // a circle of radius 1: no penalty; twice a circle's perimeter: 0.98; three times: 0.98 squared
        assert!((compact_score(pi, 2.0 * pi) - 1.0).abs() < 1e-12);
        assert!((compact_score(pi, 4.0 * pi) - 0.98).abs() < 1e-12);
        assert!((compact_score(pi, 6.0 * pi) - 0.98 * 0.98).abs() < 1e-12);
        // a long strip: the floor
        assert_eq!(compact_score(1.0, 100.0), 0.9);
    }

    #[test]
    fn bends_score_as_set() {
        for (angle, want) in [(0.0, 1.0), (15.0, 0.65), (30.0, 0.3), (40.0, 0.2), (50.0, 0.1), (60.0, 0.0)] {
            assert!((bend_score(angle) - want).abs() < 1e-12, "{angle}: {} against {want}", bend_score(angle));
        }
    }

    #[test]
    fn ratios_differ_as_set() {
        assert!((ratio_diff(1.0, 1.1) - 0.1).abs() < 1e-12);
        assert!((ratio_diff(2.0, 1.0) - 1.0).abs() < 1e-12);
        assert_eq!(ratio_diff(0.0, 1.0), f64::INFINITY);
        assert_eq!(ratio_diff(0.0, 0.0), 0.0);
        // a sliver (other edges 0.05 and 1.95) beside a fat facet (1 and 1): the floor
        assert!((size_score(ratio_diff(ratio_diff(0.05, 1.95) + 1.0, ratio_diff(1.0, 1.0) + 1.0)) - 0.8).abs() < 1e-12);
        // one shape at two sizes (other edges 1 and 2, then 3 and 6): alike
        assert_eq!(size_score(ratio_diff(ratio_diff(1.0, 2.0) + 1.0, ratio_diff(3.0, 6.0) + 1.0)), 1.0);
    }

    #[test]
    fn sizes_score_as_set() {
        for (diff, want) in [(0.0, 1.0), (0.1, 0.95), (0.2, 0.9), (0.4, 0.8), (0.9, 0.8)] {
            assert!((size_score(diff) - want).abs() < 1e-12, "{diff}: {} against {want}", size_score(diff));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unit cube's 12 triangles.
    fn cube() -> Mesh {
        let v = |i: usize| [(i & 1) as f64, ((i >> 1) & 1) as f64, ((i >> 2) & 1) as f64];
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        let mut pos = Vec::new();
        for q in quads {
            for tri in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                for i in tri {
                    pos.extend(v(i));
                }
            }
        }
        Mesh::new(pos).unwrap()
    }

    #[test]
    fn a_cube_votes_for_six_planes() {
        let mesh = cube();
        let votes = surfaces(&mesh, &Watch::none()).unwrap();
        assert_eq!(votes.len(), 6);
        assert!(votes.iter().all(|v| v.surface.kind() == Kind::Plane && v.support.len() == 2 && v.evidence > 0.0));
        let p = painted(&mesh, &votes, &Watch::none()).unwrap();
        assert_eq!(p.groups.len(), 6);
        assert!(p.owner.iter().all(|&o| o >= 0));
    }
}
