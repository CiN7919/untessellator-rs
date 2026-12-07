//! Helper surfaces read straight from the facets, with nothing painted (experimental), played as the game
//! ([`Game`]): each facet that no vote holds yet, the largest first, seeds a vote by exploring (the region round it
//! grown best-joined first, each kind fitted as it doubles, the simplest kind alive at the last size any was); the
//! votes fill from their seeds, fitted again as they double; then each vote overfills, its neighbours merged whole
//! where one fit holds both, facets claimed past it where they fit it better or make the two more compact.
//!
//! The evidence for a surface is the corners it passes through beyond its degrees of freedom, each worth more the
//! wider it is against the tolerance: (distinct corners - dof) x ln(extent / tol) / ln(1e5).
//!
//! Then the votes compete for the facets: each facet stays with the surface holding it that has the most evidence
//! (two triangles of a quad on a cylinder are a plane too, but the cylinder through many quads has more), and each
//! surface's evidence is counted again on the facets it kept; again, by that evidence, until nothing moves.

use super::deviation::{corner_dist, faces_along, holds_all, holds_facet, worst_distance};
use super::fit::{Fit, fit_region_as};
use super::geom::*;
use super::mesh::{Mesh, exact_key};
use super::paint::{Group, Painted};
use super::scaffold::{Claim, Claimed, Contender, Contest, Hold, Outcome, Step, Trace, built, surface_plausible};
use super::sketch::{Axis, Face, about, axes_near, axis_described};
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
/// See [`compete`]: a facet is on a vote's surface, to the mesher's precision, with every corner within this share of
/// the mesh's tolerance.
pub const EXACT_SHARE: f64 = 0.01;
/// The most rounds of the competition for the facets (it ends sooner when nothing moves).
const COMPETE_ROUNDS: usize = 8;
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

/// The surfaces the facets vote for, after they compete for the facets, the most evidence first. Each vote holds its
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
        if let Some(mut c) = aside.take_contest() {
            for v in watch.watched(c.votes.iter_mut()) {
                for t in watch.watched(v.claimed.iter_mut()) {
                    *t = whole(*t);
                }
            }
            for f in watch.watched(c.facets.iter_mut()) {
                f.facet = whole(f.facet);
            }
            for r in watch.watched(c.rounds.iter_mut()) {
                let mut all = vec![u32::MAX; mesh.count];
                for (i, &o) in watch.watched(r.iter().enumerate()) {
                    if let Some(x) = rest.get(i).and_then(|&t| all.get_mut(t)) {
                        *x = o;
                    }
                }
                *r = all;
            }
            trace.record_contest(|| c);
        }
    }
    watch.check()?;
    votes.sort_by(by_evidence);
    // the work per facet of the whole mesh
    Ok((votes, work * rest.len() as f64 / mesh.count.max(1) as f64))
}

/// The votes on `mesh` (see [`surfaces_within`]), `sketched` its sketch, with nothing set aside: each facet seeds a patch, the votes grown,
/// widened and competing, and the passes after the competition. Returns the votes and the work done, per facet.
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
    let axes = std::mem::take(&mut game.axes);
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
    let votes = after_fill(votes, mesh, &axes, &sketched.face_planes, bar, cos_tol, trace, watch)?;
    Ok((votes, work as f64 / mesh.count.max(1) as f64))
}

/// After the fill: each vote's evidence on what it filled, the second fill past the walls, the competition and the
/// passes after it.
fn after_fill(
    votes: Vec<Vote>,
    mesh: &Mesh,
    axes: &[Axis],
    face_planes: &[Face],
    bar: &Barriers,
    cos_tol: f64,
    trace: &Trace,
    watch: &Watch,
) -> Result<Vec<Vote>, Error> {
    let tol = mesh.exact();
    let mut votes = votes;
    for v in watch.watched(votes.iter_mut()) {
        v.evidence = evidence_given(&v.support, mesh, &v.surface, tol, axes, watch);
    }
    watch.check()?;
    watch.hold(Holder::Votes, watch.watched(&votes).map(vote_bytes).sum())?;
    // the second fill: each vote not kept as read goes OVERFILL_RINGS rings of facets past the walls it stopped at,
    // over the facets its surface holds; the competition decides who keeps them
    if !bar.is_empty() {
        for v in watch.watched(votes.iter_mut()).filter(|v| !v.kept) {
            let more = overfill(&v.support, mesh, &v.surface, v.tol, cos_tol, watch);
            if more.len() == v.support.len() {
                continue;
            }
            trace.record(|| {
                let what = format!(
                    "{} of {} facets, filled over the walls: {} facets more",
                    v.surface.kind().name(),
                    v.support.len(),
                    more.len() - v.support.len()
                );
                built(Step::Overfill, v.surface, &more, what, Outcome::Taken)
            });
            v.evidence = evidence_given(&more, mesh, &v.surface, tol, axes, watch);
            v.support = more;
        }
        watch.check()?;
        watch.hold(Holder::Votes, watch.watched(&votes).map(vote_bytes).sum())?;
    }
    // the steps after the seeding, each one of FITTING_STEPS, the votes and the mesh in the ledger after each, and the
    // passes' tables over the facets (a few per facet) while they run
    let step = |k: usize, votes: &[Vote]| -> Result<(), Error> {
        watch.check()?;
        watch.hold(Holder::Votes, watch.watched(votes).map(vote_bytes).sum())?;
        watch.check()?;
        watch.hold(Holder::Mesh, mesh.bytes())?;
        watch.hold(Holder::Competition, if k < FITTING_STEPS { PASS_TABLES * mesh.count * std::mem::size_of::<usize>() } else { 0 })?;
        watch.progress(Stage::Fitting, k, FITTING_STEPS);
        Ok(())
    };
    step(0, &votes)?;
    let votes = compete(votes, mesh, axes, face_planes, cos_tol, trace, watch)?;
    step(1, &votes)?;
    let votes = undetermined_pieces(votes, mesh, axes, watch);
    step(2, &votes)?;
    let votes = shorten_joints(votes, mesh, axes, tol, cos_tol, trace, watch);
    step(3, &votes)?;
    let votes = pieces_refitted(votes, mesh, axes, tol, cos_tol, trace, watch);
    step(4, &votes)?;
    let votes = islands_joined(votes, mesh, axes, watch);
    step(5, &votes)?;
    let votes = simplest_kinds(votes, mesh, axes, tol, cos_tol, trace, watch);
    step(FITTING_STEPS, &votes)?;
    Ok(votes)
}

/// Each facet's vote (usize::MAX: none), the later vote where two hold it.
fn owners(votes: &[Vote], mesh: &Mesh, watch: &Watch) -> Vec<usize> {
    let mut owner = vec![usize::MAX; mesh.count];
    for (i, v) in watch.watched(votes.iter().enumerate()) {
        for &t in watch.watched(&v.support) {
            if let Some(o) = owner.get_mut(t) {
                *o = i;
            }
        }
    }
    owner
}

/// The most evidence first; ties by the first facet.
fn by_evidence(a: &Vote, b: &Vote) -> std::cmp::Ordering {
    b.evidence.total_cmp(&a.evidence).then(a.support.first().cmp(&b.support.first()))
}

/// The votes left with facets, the most evidence first. Each vote a tick (retain runs the loop): stopped, every vote
/// goes (the caller checks the watch).
fn settled(mut votes: Vec<Vote>, watch: &Watch) -> Vec<Vote> {
    votes.retain(|v| !watch.ticks(1) && !v.support.is_empty());
    votes.sort_by(by_evidence);
    votes
}

/// A vote's bytes (see watch.rs, the ledger): the vote and its facets.
fn vote_bytes(v: &Vote) -> usize {
    std::mem::size_of::<Vote>() + v.support.len() * std::mem::size_of::<usize>()
}

/// The tables over the facets the competition and the passes after it keep while they run (each facet's owner, the
/// round's next owner, flags), each a word per facet.
const PASS_TABLES: usize = 4;

/// The steps of [`Stage::Fitting`] after the seeding (Stage::Painting): the competition and the five passes after it.
const FITTING_STEPS: usize = 6;

/// ISLANDS. A few facets inside one vote, its corners on the vote's surface all round, with only vertices inside them
/// off it: a vertex the mesher put a little off the surface (on a chord), or a feature too small to tell from one.
/// Each such island (connected votes of at most CURVED_SEED facets each, ISLAND_FACETS in all, every facet beside them
/// the one vote's) joins the vote round it when every vertex it shares with that vote lies on its surface (within the
/// vote's tolerance) and those inside within the bar past which a surface is likely wrong (deviation::doubt_rel): its
/// whole outline is gone. Its deviation stays the group's, to be seen. Returns the votes, the most evidence first.
fn islands_joined(mut votes: Vec<Vote>, mesh: &Mesh, axes: &[Axis], watch: &Watch) -> Vec<Vote> {
    let tol = mesh.exact();
    let doubt = super::deviation::doubt_rel(mesh.on_rel) * mesh.diagonal;
    let mut owner = owners(&votes, mesh, watch);
    let small = |votes: &[Vote], o: usize| o != usize::MAX && !votes[o].kept && votes[o].support.len() <= CURVED_SEED && !votes[o].support.is_empty();
    let mut seen = vec![false; mesh.count];
    for start in watch.indices(mesh.count) {
        if seen[start] || !small(&votes, owner[start]) {
            continue;
        }
        // the island: facets of small votes joined to it, up to ISLAND_FACETS; and the votes round it
        let mut island = vec![start];
        seen[start] = true;
        let mut round: Vec<usize> = Vec::new();
        let mut open_edge = false;
        let mut i = 0;
        while i < island.len() && island.len() <= ISLAND_FACETS {
            let t = island[i];
            if mesh.adjacency[t].len() < 3 {
                open_edge = true;
            }
            for e in &mesh.adjacency[t] {
                let u = e.neighbor;
                let o = owner[u];
                if small(&votes, o) {
                    if !seen[u] {
                        seen[u] = true;
                        island.push(u);
                    }
                } else if round.len() < 2 && !round.contains(&o) {
                    // two are enough to tell it is not one vote's
                    round.push(o);
                }
            }
            i += 1;
        }
        let [n] = round[..] else { continue };
        if open_edge || island.len() > ISLAND_FACETS || n == usize::MAX {
            continue;
        }
        let s = votes[n].surface;
        let own = votes[n].tol.max(tol);
        // its vertices shared with the vote round it on that surface, the rest within the doubt bar
        let rim: HashSet<_> = island
            .iter()
            .flat_map(|&t| mesh.adjacency[t].iter().filter(|e| owner[e.neighbor] == n).map(move |e| e.neighbor))
            .flat_map(|u| (0..3).map(move |k| exact_key(mesh.corner(u, k))))
            .collect();
        let fits = island.iter().flat_map(|&t| (0..3).map(move |k| mesh.corner(t, k))).all(|q| {
            let d = s.distance(q).abs();
            if rim.contains(&exact_key(q)) { d <= own } else { d <= doubt }
        });
        if !fits {
            continue;
        }
        let mut gone: Vec<usize> = island.iter().map(|&t| owner[t]).collect();
        gone.sort_unstable();
        gone.dedup();
        for &t in &island {
            owner[t] = n;
        }
        for g in gone {
            votes[g].support.clear();
        }
        let mut all = votes[n].support.clone();
        all.extend(&island);
        all.sort_unstable();
        votes[n].evidence = evidence_given(&all, mesh, &s, tol, axes, watch);
        votes[n].support = all;
    }
    settled(votes, watch)
}

/// THE SIMPLEST KIND, ONCE GROWN. A vote's kind is read from its seed's patch, where a more general kind may hold
/// what the simpler cannot (a patch reaching into the face beside it); once the competition has settled what it
/// holds, a simpler kind (earlier in KINDS) may hold all of it as well, with more evidence: a torus of a large ring
/// that is a cylinder. Each curved vote is fitted again as each simpler kind and takes the one with the most evidence
/// that holds every facet of it within the mesh's tolerance, if any has as much as its own or more; each fitted freely and
/// about each axis near the vote (sketch.rs). Returns the votes, the most evidence first.
fn simplest_kinds(mut votes: Vec<Vote>, mesh: &Mesh, axes: &[Axis], tol: f64, cos_tol: f64, trace: &Trace, watch: &Watch) -> Vec<Vote> {
    for v in watch.watched(votes.iter_mut()) {
        if v.kept {
            continue;
        }
        let own = v.surface.kind();
        let Some(at) = KINDS.iter().position(|&k| k == own) else { continue };
        let around = axes_near(&v.support, mesh, axes, watch);
        // at the mesh's tolerance: a vote's own, widened, would let a cylinder stand in for a slightly drafted cone
        let tried: Vec<(Surface, bool)> = KINDS[..at]
            .iter()
            .flat_map(|&k| candidates(k, &v.support, mesh, axes, &around, watch))
            .map(|(f, _)| (f, holds_all(&f, &v.support, mesh, tol, cos_tol, watch)))
            .collect();
        let best = tried
            .iter()
            .filter(|(_, ok)| *ok)
            .map(|(f, _)| (*f, evidence_given(&v.support, mesh, f, tol, axes, watch)))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        // a simpler kind wins a tie: on a single facet every kind has no evidence, and the simplest says least that
        // the facets do not show
        let taken = best.filter(|(_, e)| *e >= v.evidence);
        for (f, ok) in &tried {
            trace.record(|| {
                let what = format!("{}, simpler than its {}, fitted on the vote's {} facets", f.kind().name(), own.name(), v.support.len());
                built(Step::SimplestKinds, *f, &v.support, what, outcome(taken.is_some_and(|(b, _)| b == *f), *ok))
            });
        }
        if let Some((f, e)) = taken {
            v.surface = f;
            v.evidence = e;
        }
    }
    votes.sort_by(by_evidence);
    votes
}

/// See [`islands_joined`]: an island is at most this many facets.
const ISLAND_FACETS: usize = 24;

/// A CURVED PIECE AND THE SMALL VOTES ROUND IT, ONE FACE. Over a few rows a simpler kind holds a piece of a face as
/// well as its own kind does (a sphere a piece of a torus; a sphere, through the two circles of a one-row chamfer, a
/// piece of a cone), and the votes keep the simpler; the rest of the face is left to votes too small to be curved
/// (CURVED_SEED facets or fewer, single facets mostly), each making a joint with it. For each curved vote, the small
/// votes beside it, and beside those through small votes, are gathered, and each curved kind is fitted to their facets
/// and the vote's within JOINT_RINGS rings of them: of those holding every one, the one with the most evidence takes them, and the joints are
/// gone. While none holds them, the small votes off the closest fit (a corner past the tolerance) are dropped, all in
/// one round, or, when none is off it, the one farthest from it. Returns the votes, the most evidence first.
fn pieces_refitted(mut votes: Vec<Vote>, mesh: &Mesh, axes: &[Axis], tol: f64, cos_tol: f64, trace: &Trace, watch: &Watch) -> Vec<Vote> {
    let mut owner = owners(&votes, mesh, watch);
    for s in watch.indices(votes.len()) {
        if !votes[s].surface.kind().curved() || votes[s].support.is_empty() || votes[s].kept {
            continue;
        }
        // the small votes beside it, and beside those (the rest of a face round the sphere's piece)
        let is_small =
            |n: usize| n != usize::MAX && n != s && !votes[n].kept && !votes[n].support.is_empty() && votes[n].support.len() <= CURVED_SEED;
        let mut small: Vec<usize> = Vec::new();
        let mut seen: HashSet<usize> = HashSet::new();
        let mut frontier: Vec<usize> = votes[s].support.clone();
        while !frontier.is_empty() {
            let mut next = Vec::new();
            for &t in watch.watched(&frontier) {
                for e in &mesh.adjacency[t] {
                    let n = owner[e.neighbor];
                    if is_small(n) && seen.insert(n) {
                        small.push(n);
                        next.extend(&votes[n].support);
                    }
                }
            }
            frontier = next;
        }
        small.sort_unstable();
        let mut first = true;
        while !small.is_empty() && !watch.stopped() {
            let mut all = votes[s].support.clone();
            for &n in watch.watched(&small) {
                all.extend(&votes[n].support);
            }
            all.sort_unstable();
            // fitted near the small votes (theirs and the vote's facets within JOINT_RINGS rings of them), then held
            // to all of them
            let inside: HashSet<usize> = watch.watched(&all).copied().collect();
            let near = rings(watch.watched(small.iter().flat_map(|&n| votes[n].support.iter().copied())).collect(), &inside, mesh, watch);
            let worst = |f: &Surface| watch.watched(&all).map(|&t| corner_dist(t, mesh, f)).fold(0.0, f64::max);
            let fits: Vec<(Surface, f64)> = KINDS
                .iter()
                .filter(|k| k.curved())
                .filter_map(|&k| fit_region_as(k, if first { &all } else { &near }, mesh, watch).map(|f| f.surface))
                .filter(|f| surface_plausible(f, mesh))
                .map(|f| (f, worst(&f)))
                .collect();
            first = false;
            let Some(&(closest, _)) = fits.iter().min_by(|a, b| a.1.total_cmp(&b.1)) else { break };
            let held: Vec<bool> = fits.iter().map(|(f, _)| watch.watched(&all).all(|&t| holds_facet(t, mesh, f, tol, cos_tol))).collect();
            // stopped: a fit may have been cut short, and the facets not all looked at
            if watch.stopped() {
                break;
            }
            let best = fits
                .iter()
                .zip(&held)
                .filter(|(_, h)| **h)
                .map(|((f, _), _)| (*f, evidence_given(&all, mesh, f, tol, axes, watch)))
                .max_by(|a, b| a.1.total_cmp(&b.1));
            for ((f, _), &h) in fits.iter().zip(&held) {
                trace.record(|| {
                    let what = format!(
                        "{} fitted on a curved vote of {} facets and the {} small votes round it",
                        f.kind().name(),
                        votes[s].support.len(),
                        small.len()
                    );
                    built(Step::PiecesRefitted, *f, &all, what, outcome(best.is_some_and(|(b, _)| b == *f), h))
                });
            }
            if let Some((f, e)) = best {
                for &n in watch.watched(&small) {
                    for &t in watch.watched(&votes[n].support) {
                        owner[t] = s;
                    }
                    votes[n].support.clear();
                }
                votes[s] = Vote { surface: f, evidence: e, support: all, tol, kept: false };
                break;
            }
            // each measured once: every one off the closest fit (past the tolerance) goes in one round, so a face
            // left to thousands of small votes takes a few rounds, not one a vote; when none is off it (only facing
            // across it), the farthest, of equals the last (as max_by keeps)
            let far: Vec<f64> = watch.map(&small, |&n| watch.watched(&votes[n].support).map(|&t| corner_dist(t, mesh, &closest)).fold(0.0, f64::max));
            if watch.stopped() {
                break;
            }
            if far.iter().any(|&d| d > tol) {
                if watch.ticks(small.len()) {
                    break;
                }
                let mut k = 0;
                small.retain(|_| {
                    k += 1;
                    far[k - 1] <= tol
                });
                continue;
            }
            let mut farthest: Option<(usize, f64)> = None;
            for (k, &d) in far.iter().enumerate() {
                if farthest.is_none_or(|(_, b)| d.total_cmp(&b).is_ge()) {
                    farthest = Some((k, d));
                }
            }
            let Some((k, _)) = farthest else { break };
            small.remove(k);
        }
    }
    settled(votes, watch)
}

/// See [`shorten_joints`]: a new fit for a plane and the curved vote beside it is fitted to the facets of both within
/// this many rings of their joint.
const JOINT_RINGS: usize = 4;

/// PIECES TOO SMALL FOR THEIR SURFACE. The competition can leave a vote a few facets, or cut what it keeps into
/// pieces; a piece whose corners are no more than its surface's parameters (evidence 0: three corners do not fix a
/// plane, let alone a sphere) is no evidence for it. Each such piece gives its facets away, one at a time, each to the
/// vote beside it whose surface holds its corners (within that vote's tolerance) and faces most along it: the facing
/// test is left out, as a chord of a coarse band (a one-row chamfer between two circles) may tilt far from its
/// surface with every corner on it, and of two surfaces holding the corners the one it faces along takes it. Facets
/// given away may let those beside them go; a facet no vote beside it takes stays in its own. Returns the
/// votes, the most evidence first.
fn undetermined_pieces(mut votes: Vec<Vote>, mesh: &Mesh, axes: &[Axis], watch: &Watch) -> Vec<Vote> {
    let tol = mesh.exact();
    // each loose facet with the vote it came from
    let mut loose: Vec<(usize, usize)> = Vec::new();
    for (i, v) in watch.watched(votes.iter_mut().enumerate()) {
        if v.kept {
            continue;
        }
        let parts = mesh.parts(&v.support, watch);
        let (kept, gone): (Vec<Vec<usize>>, Vec<Vec<usize>>) =
            parts.into_iter().partition(|p| evidence_given(p, mesh, &v.surface, tol, axes, watch) > 0.0);
        if gone.is_empty() {
            continue;
        }
        loose.extend(watch.watched(gone.into_iter().flatten()).map(|t| (t, i)));
        v.support = watch.watched(kept.into_iter().flatten()).collect();
        v.support.sort_unstable();
    }
    if loose.is_empty() {
        return votes;
    }
    let mut owner = owners(&votes, mesh, watch);
    loose.sort_unstable();
    loop {
        let before = loose.len();
        // each facet a tick (retain runs the loop): stopped, every facet stays, and the loop ends
        loose.retain(|&(t, _)| {
            if watch.ticks(1) {
                return true;
            }
            let to = mesh.adjacency[t]
                .iter()
                .map(|e| owner[e.neighbor])
                .filter(|&o| o != usize::MAX)
                .filter(|&o| (0..3).all(|k| votes[o].surface.distance(mesh.corner(t, k)).abs() <= votes[o].tol.max(tol)))
                .map(|o| (o, dot(mesh.normals[t], votes[o].surface.normal(mesh.centroids[t])).abs()))
                .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)));
            let Some((o, _)) = to else { return true };
            votes[o].support.push(t);
            owner[t] = o;
            false
        });
        if loose.len() == before {
            break;
        }
    }
    for (t, i) in watch.watched(loose) {
        votes[i].support.push(t);
    }
    for v in watch.watched(votes.iter_mut()) {
        v.support.sort_unstable();
        v.evidence = evidence_given(&v.support, mesh, &v.surface, tol, axes, watch);
    }
    settled(votes, watch)
}

/// `near` and the facets of `inside` within JOINT_RINGS rings of it, sorted.
fn rings(mut near: Vec<usize>, inside: &HashSet<usize>, mesh: &Mesh, watch: &Watch) -> Vec<usize> {
    let mut taken: HashSet<usize> = watch.watched(&near).copied().collect();
    let mut from = 0;
    for _ in 0..JOINT_RINGS {
        let till = near.len();
        for i in watch.watched(from..till) {
            for e in &mesh.adjacency[near[i]] {
                if inside.contains(&e.neighbor) && taken.insert(e.neighbor) {
                    near.push(e.neighbor);
                }
            }
        }
        from = till;
    }
    near.sort_unstable();
    near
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

/// JOINTS KEPT SHORT. A plane vote beside a torus or sphere vote makes a joint, the edges between them, that one face
/// would not have: a fillet's chord strip the plane took because it was the simplest kind holding those few facets.
/// For each such pair, longest joint first, the plane's facets with the curved vote's are tried on the curved vote's
/// own surface, then (a plane smaller than the curved vote: a strip of it) on each kind after the plane (in KINDS order)
/// fitted near the joint (JOINT_RINGS): the first that holds every
/// facet of both (within the curved vote's tolerance on its own surface, the mesh's on a new fit) takes them, and the
/// joint is gone; the outline is shorter by it and no longer anywhere else (the plane's other edges become the curved
/// vote's). Tolerance decides what may join; the joint, which. Until none joins. Returns the votes, the most evidence
/// first.
fn shorten_joints(mut votes: Vec<Vote>, mesh: &Mesh, axes: &[Axis], tol: f64, cos_tol: f64, trace: &Trace, watch: &Watch) -> Vec<Vote> {
    // pairs that did not join, until either changes (by their facets' count: a vote only grows or goes)
    let mut failed: HashSet<(usize, usize, usize, usize)> = HashSet::new();
    while !watch.stopped() {
        let owner = owners(&votes, mesh, watch);
        // the joints between a plane vote and a torus or sphere vote, longest first
        let mut joints: std::collections::BTreeMap<(usize, usize), f64> = std::collections::BTreeMap::new();
        for (p, v) in watch.watched(votes.iter().enumerate()) {
            if v.surface.kind() != Kind::Plane {
                continue;
            }
            for &t in watch.watched(&v.support) {
                for e in &mesh.adjacency[t] {
                    let n = owner[e.neighbor];
                    if n != usize::MAX && matches!(votes[n].surface.kind(), Kind::Torus | Kind::Sphere) {
                        *joints.entry((p, n)).or_default() += shared_edge(mesh, t, e.neighbor);
                    }
                }
            }
        }
        let mut order: Vec<((usize, usize), f64)> = watch.watched(joints).filter(|(_, l)| *l > 0.0).collect();
        order.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let mut joined = None;
        for ((p, n), _) in watch.watched(order) {
            let key = (p, votes[p].support.len(), n, votes[n].support.len());
            if failed.contains(&key) {
                continue;
            }
            // the plane's facets first: where they are off, that is soon seen
            let mut all = votes[p].support.clone();
            all.extend(&votes[n].support);
            let own = votes[n].surface;
            let (np, nn) = (votes[p].support.len(), votes[n].support.len());
            let own_holds = watch.watched(&all).all(|&f| holds_facet(f, mesh, &own, votes[n].tol, cos_tol));
            trace.record(|| {
                let what = format!("the {} of {nn} facets, tried on the {np} of the plane beside it too", own.kind().name());
                built(Step::JointsShortened, own, &all, what, outcome(own_holds, own_holds))
            });
            let surface = if own_holds {
                Some((own, votes[n].tol))
            } else if votes[p].support.len() >= votes[n].support.len() {
                // a plane larger than the curved vote beside it is no strip of it
                None
            } else {
                // fitted near the joint (the facets of both within JOINT_RINGS rings of it), then held to all of both
                let inside: HashSet<usize> = watch.watched(votes[n].support.iter().chain(&votes[p].support)).copied().collect();
                let joint = watch.watched(&votes[p].support).copied().filter(|&t| mesh.adjacency[t].iter().any(|e| owner[e.neighbor] == n)).collect();
                let near = rings(joint, &inside, mesh, watch);
                KINDS.iter().filter(|&&k| k != Kind::Plane).find_map(|&k| {
                    let f = fit_region_as(k, &near, mesh, watch)?.surface;
                    let ok = holds_all(&f, &all, mesh, tol, cos_tol, watch);
                    trace.record(|| {
                        let what = format!(
                            "{} fitted on the {} facets by the joint of a plane of {np} and a {} of {nn}",
                            k.name(),
                            near.len(),
                            own.kind().name()
                        );
                        built(Step::JointsShortened, f, &all, what, outcome(ok, ok))
                    });
                    ok.then_some((f, tol))
                })
            };
            if let Some((s, t)) = surface {
                joined = Some((p, n, s, t, all));
                break;
            }
            // stopped: what failed may not have been looked at whole
            if watch.stopped() {
                break;
            }
            failed.insert(key);
        }
        let Some((p, n, s, t, mut all)) = joined else { break };
        all.sort_unstable();
        votes[n] = Vote { surface: s, evidence: evidence_given(&all, mesh, &s, tol, axes, watch), support: all, tol: t, kept: false };
        // left empty, not removed: the indices in `failed` stay
        votes[p].support.clear();
    }
    settled(votes, watch)
}

/// Each facet kept by the vote with the most evidence that holds it (ties: fewer degrees of freedom, then the one
/// read first); each vote's evidence counted again on what it kept; the votes left with no facet dropped. A facet
/// inside the outline of a plane the sketch took as a face (`faces`) goes to a vote for that plane when one claims it:
/// no other vote claims it then, however much evidence it has, unless that vote holds the whole face (the face may be
/// a chord of its surface, meshed flat, its surface going on past the outline). When `trace`
/// is on, the competition is recorded in it (scaffold::Contest), and each vote as construction geometry over what it
/// kept.
fn compete(votes: Vec<Vote>, mesh: &Mesh, axes: &[Axis], faces: &[Face], cos_tol: f64, trace: &Trace, watch: &Watch) -> Result<Vec<Vote>, Error> {
    let tol = mesh.exact();
    // each facet's sketched face, and whether a vote is that face's plane on it: a plane facing as the face does,
    // holding the facet within the mesh's tolerance
    let mut face_of = vec![usize::MAX; mesh.count];
    for (f, face) in watch.watched(faces.iter().enumerate()) {
        for &t in watch.watched(&face.tris) {
            if let Some(o) = face_of.get_mut(t) {
                *o = f;
            }
        }
    }
    let of_face = |v: &Vote, t: usize| -> bool {
        let Some(face) = face_of.get(t).and_then(|&f| faces.get(f)) else { return false };
        let (Surface::Plane { normal: a, .. }, Surface::Plane { normal: b, .. }) = (v.surface, face.surface) else { return false };
        dot(a, b).abs() >= cos_tol && (0..3).all(|k| v.surface.distance(mesh.corner(t, k)).abs() <= tol)
    };
    // each round, the facets go to the votes by the evidence of what they kept the round before (a vote that wins a
    // facet but loses the rest of its own to stronger ones has little left to win it with), until nothing moves
    let mut evidence_now: Vec<f64> = watch.watched(&votes).map(|v| v.evidence).collect();
    // a facet a vote holds only past the mesh's tolerance (its own widened): none of those goes to it while another
    // vote, more than a seed's patch (CURVED_SEED facets: three corners are always on some plane), has it on its
    // surface, every corner within EXACT_SHARE of the tolerance (a seam facet a widened plane reaches, on the
    // cylinder beside it to the mesher's precision)
    let exact = EXACT_SHARE * tol;
    let on_it = |v: &Vote, t: usize| (0..3).all(|k| v.surface.distance(mesh.corner(t, k)).abs() <= exact);
    let within = |v: &Vote, t: usize| (0..3).all(|k| v.surface.distance(mesh.corner(t, k)).abs() <= tol);
    let mut held_exactly = vec![false; mesh.count];
    let mut widened_only: HashSet<(usize, usize)> = HashSet::new();
    // the facets a vote for their sketched face claims, and those claims; how many of each face's facets each vote
    // claims (a vote claiming all of them is not overruled)
    let mut face_claimed = vec![false; mesh.count];
    let mut for_face: HashSet<(usize, usize)> = HashSet::new();
    let mut in_face: HashMap<(usize, usize), usize> = HashMap::new();
    for (i, v) in watch.watched(votes.iter().enumerate()) {
        for &t in watch.watched(&v.support) {
            if let Some(&f) = face_of.get(t)
                && f != usize::MAX
            {
                *in_face.entry((i, f)).or_default() += 1;
            }
            if of_face(v, t) {
                for_face.insert((i, t));
                if let Some(c) = face_claimed.get_mut(t) {
                    *c = true;
                }
            }
            if v.support.len() > CURVED_SEED
                && on_it(v, t)
                && let Some(h) = held_exactly.get_mut(t)
            {
                *h = true;
            }
            if !within(v, t) {
                widened_only.insert((i, t));
            }
        }
    }
    let whole: HashSet<(usize, usize)> =
        watch.watched(&in_face).filter(|&(&(_, f), &n)| faces.get(f).is_some_and(|face| face.tris.len() == n)).map(|(&k, _)| k).collect();
    // overruled by its sketched face: the facet's face is claimed by a vote for it, not this one, which holds part of it
    let outlined = |i: usize, t: usize| {
        face_claimed.get(t) == Some(&true) && !for_face.contains(&(i, t)) && !face_of.get(t).is_some_and(|&f| whole.contains(&(i, f)))
    };
    // its tables, beyond the passes' (PASS_TABLES): the facets held past the mesh's tolerance
    watch.hold(
        Holder::Competition,
        PASS_TABLES * mesh.count * std::mem::size_of::<usize>()
            + (widened_only.len() + for_face.len() + in_face.len() + whole.len()) * 2 * std::mem::size_of::<(usize, usize)>(),
    )?;
    watch.check()?;
    let mut owner = vec![usize::MAX; mesh.count];
    // each round's owners, for the viewer (only when traced)
    let mut rounds: Vec<Vec<u32>> = Vec::new();
    for _ in 0..COMPETE_ROUNDS {
        let mut order: Vec<usize> = watch.indices(votes.len()).collect();
        order.sort_by(|&a, &b| {
            evidence_now[b].total_cmp(&evidence_now[a]).then(votes[a].surface.kind().dof().cmp(&votes[b].surface.kind().dof())).then(a.cmp(&b))
        });
        let mut next = vec![usize::MAX; mesh.count];
        for &i in watch.watched(&order) {
            for &t in watch.watched(&votes[i].support) {
                if held_exactly.get(t) == Some(&true) && widened_only.contains(&(i, t)) {
                    continue;
                }
                if outlined(i, t) {
                    continue;
                }
                if let Some(o) = next.get_mut(t)
                    && *o == usize::MAX
                {
                    *o = i;
                }
            }
        }
        // stopped: this round's owners are not all set
        watch.check()?;
        if next == owner {
            break;
        }
        if trace.is_on() {
            rounds.push(watch.watched(&next).map(|&o| u32::try_from(o).unwrap_or(u32::MAX)).collect());
        }
        owner = next;
        for (i, v) in watch.watched(votes.iter().enumerate()) {
            let kept: Vec<usize> = watch.watched(&v.support).copied().filter(|&t| owner.get(t) == Some(&i)).collect();
            evidence_now[i] = evidence_given(&kept, mesh, &v.surface, tol, axes, watch);
        }
        watch.check()?;
    }
    trace.record_contest(|| {
        let held = Held { held_exactly: &held_exactly, widened_only: &widened_only, outlined: &outlined, exact, tol };
        contest_of(&votes, &owner, &evidence_now, rounds, &held, mesh, watch)
    });
    if trace.is_on() {
        for (i, v) in watch.watched(votes.iter().enumerate()) {
            let kept: Vec<usize> = watch.watched(&v.support).copied().filter(|&t| owner.get(t) == Some(&i)).collect();
            let e = evidence_now.get(i).copied().unwrap_or(0.0);
            trace.record(|| {
                let what = format!(
                    "vote {i}: {}, claimed {} facets, kept {}; evidence {:.2} -> {e:.2}",
                    v.surface.kind().name(),
                    v.support.len(),
                    kept.len(),
                    v.evidence
                );
                let over = if kept.is_empty() { &v.support } else { &kept };
                built(Step::Competition, v.surface, over, what, outcome(!kept.is_empty(), true))
            });
        }
    }
    let mut out = Vec::new();
    for (i, mut v) in watch.watched(votes.into_iter().enumerate()) {
        // each facet a tick (retain runs the loop): stopped, every facet goes
        v.support.retain(|&t| !watch.ticks(1) && owner.get(t) == Some(&i));
        if v.support.is_empty() {
            continue;
        }
        // counted on what it kept in the last round that moved a facet: these facets, in this order
        v.evidence = evidence_now.get(i).copied().unwrap_or(0.0);
        out.push(v);
    }
    watch.check()?;
    out.sort_by(by_evidence);
    Ok(out)
}

/// How the competition holds the facets (see [`compete`]): those a vote of more than a seed's patch has exactly,
/// the (vote, facet) pairs held only past the mesh's tolerance, and the two bars.
struct Held<'a> {
    held_exactly: &'a [bool],
    widened_only: &'a HashSet<(usize, usize)>,
    outlined: &'a dyn Fn(usize, usize) -> bool,
    exact: f64,
    tol: f64,
}

/// The competition as the viewer shows it (scaffold::Contest): the votes, each round's owners, and each facet two
/// votes or more claimed with every claim (its distance, how it holds the facet, the vote's evidence in the last
/// round), the vote that won it and the round after which it stayed with it.
fn contest_of(votes: &[Vote], owner: &[usize], evidence: &[f64], rounds: Vec<Vec<u32>>, held: &Held, mesh: &Mesh, watch: &Watch) -> Contest {
    let mut claims: Vec<Vec<usize>> = vec![Vec::new(); mesh.count];
    for (i, v) in watch.watched(votes.iter().enumerate()) {
        for &t in watch.watched(&v.support) {
            if let Some(c) = claims.get_mut(t) {
                c.push(i);
            }
        }
    }
    let contenders = watch.map_indices(votes.len(), |i| {
        let v = votes.get(i);
        let claimed = v.map_or_else(Vec::new, |v| v.support.clone());
        Contender {
            surface: v.map_or(Surface::Plane { origin: [0.0; 3], normal: [0.0, 0.0, 1.0] }, |v| v.surface),
            tol: v.map_or(0.0, |v| v.tol),
            kept: claimed.iter().filter(|&&t| owner.get(t) == Some(&i)).count(),
            claimed,
            evidence: v.map_or(0.0, |v| v.evidence),
            kept_evidence: evidence.get(i).copied().unwrap_or(0.0),
        }
    });
    let round_of = |t: usize| -> usize {
        let at = |r: usize| rounds.get(r).and_then(|o| o.get(t)).copied();
        (1..rounds.len()).rev().find(|&r| at(r) != at(r - 1)).unwrap_or(0)
    };
    let facets = watch
        .indices(mesh.count)
        .filter(|&t| claims.get(t).is_some_and(|c| c.len() >= 2))
        .map(|t| {
            let claims = claims.get(t).map_or(&[][..], |c| &c[..]);
            let claims = claims
                .iter()
                .filter_map(|&i| {
                    let v = votes.get(i)?;
                    let distance = corner_dist(t, mesh, &v.surface);
                    let hold = if (held.outlined)(i, t) {
                        Hold::Outlined
                    } else if held.held_exactly.get(t) == Some(&true) && held.widened_only.contains(&(i, t)) {
                        Hold::Barred
                    } else if distance <= held.exact {
                        Hold::Exact
                    } else if distance <= held.tol {
                        Hold::Within
                    } else {
                        Hold::Widened
                    };
                    Some(Claim { vote: i, distance, hold, evidence: evidence.get(i).copied().unwrap_or(0.0) })
                })
                .collect();
            let winner = owner.get(t).copied().filter(|&o| o != usize::MAX);
            Claimed { facet: t, claims, winner, settled: round_of(t) }
        })
        .collect();
    Contest { votes: contenders, rounds, facets }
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

    fn is_empty(&self) -> bool {
        self.closed.iter().all(|&c| c == 0)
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

/// `support` and up to OVERFILL_RINGS rings of facets round it, each joined to it across any edge (walls or not) and
/// held by `s` at `tol`; a curved `s` across no size crease. Sorted.
fn overfill(support: &[usize], mesh: &Mesh, s: &Surface, tol: f64, cos_tol: f64, watch: &Watch) -> Vec<usize> {
    let mut out: Vec<usize> = support.to_vec();
    out.extend(overfill_rings(support, mesh, s, tol, cos_tol, watch));
    out.sort_unstable();
    out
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
}

impl Score {
    fn say(&self, mesh: &Mesh) -> String {
        let tol = mesh.exact().max(f64::MIN_POSITIVE);
        format!("perimeter {:.6}, rms {:.3}x the tolerance, worst {:.2}x", self.perimeter, self.rms / tol, self.worst / tol)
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
    /// facets claimed past it) and the fill goes on, while a pass makes the outlines shorter or the deviation lower
    /// (Game::score; each pass told to the watch's debug). Returns the facets explored.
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
        // vote in turn overfilling, then the fill), while one makes the outlines shorter or the deviation lower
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
            let better = now.perimeter < was.perimeter || now.rms < was.rms;
            watch.note(|| {
                format!(
                    "votes pass {pass} (reclaiming): {} votes, {} merged, {} facets to claim, {} for compactness, {} refits, {} facets more filled; {} (perimeter {:+.2}%, rms {:+.2}%){}",
                    self.fill.count.iter().filter(|&&c| c > 0).count(),
                    self.merged - merged,
                    moved,
                    self.compacted - compacted,
                    self.fill.refitted - refitted,
                    self.fill.count.iter().sum::<usize>().saturating_sub(taken),
                    now.say(mesh),
                    change(now.perimeter, was.perimeter),
                    change(now.rms, was.rms),
                    if better { "" } else { ": neither lower, the last pass" }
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
    /// none has, once) and the facets' deviation from their votes' surfaces (each facet's farthest corner: the RMS,
    /// by area, and the worst).
    fn score(&self, mesh: &Mesh, watch: &Watch) -> Score {
        let (mut perimeter, mut sq, mut area, mut worst) = (0.0, 0.0, 0.0, 0.0f64);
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
            }
        }
        Score { perimeter, rms: if area > 0.0 { (sq / area).sqrt() } else { 0.0 }, worst }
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
    /// the worst corner of each one's facets after it) and makes the two more compact (the sum of their perimeters
    /// over their areas goes down).
    fn transfer_compacts(&self, u: usize, i: usize, j: usize, mesh: &Mesh, watch: &Watch) -> bool {
        let limit = mesh.exact();
        let (Some(a), Some(b)) = (self.fill.votes.get(i), self.fill.votes.get(j)) else { return false };
        let worst =
            |k: usize, s: &Surface| self.fill.facets(k, watch).into_iter().filter(|&t| t != u).map(|t| corner_dist(t, mesh, s)).fold(0.0, f64::max);
        if corner_dist(u, mesh, &a.surface) > limit || worst(i, &a.surface) > limit || worst(j, &b.surface) > limit {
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

/// The rings of facets the second fill goes past the first's walls (see [`overfill`]).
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
