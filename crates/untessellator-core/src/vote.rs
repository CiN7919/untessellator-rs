//! Helper surfaces read straight from the facets, with nothing painted (experimental): each facet that no surface
//! read holds yet, the largest first, seeds a patch of its nearest facets; each kind fitted on the patch that holds it
//! all is grown over the facets joined to it that it holds and fitted again; the one grown furthest is a vote (then the
//! simplest kind that holds all of it). A patch no kind holds is read again smaller, down to the facet's own plane.
//!
//! The evidence for a surface is the corners it passes through beyond its degrees of freedom, each worth more the
//! wider it is against the tolerance: (distinct corners - dof) x ln(extent / tol) / ln(1e5).
//!
//! Then the votes compete for the facets: each facet stays with the surface holding it that has the most evidence
//! (two triangles of a quad on a cylinder are a plane too, but the cylinder through many quads has more), and each
//! surface's evidence is counted again on the facets it kept; again, by that evidence, until nothing moves.

use super::fit::{Fit, fit_region_as};
use super::geom::*;
use super::mesh::{Mesh, exact_key};
use super::on_surface::worst_distance;
use super::paint::{Group, Painted};
use super::scaffold::{
    Claim, Claimed, Contender, Contest, Hold, Outcome, Step, Trace, built, corner_dist, holds_all, holds_facet, surface_plausible,
};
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
/// The patch sizes read, the whole first (a small face's patch reaches into its neighbours); under CURVED_SEED
/// facets, a plane only.
const PATCH_SIZES: [usize; 4] = [24, 12, 6, 1];
const CURVED_SEED: usize = 6;
/// A patch spreads across edges bending up to this (degrees); more is a crease between two surfaces.
const BEND_MAX: f64 = 75.0;
/// An edge is a size crease when one facet beside it is more than this many times as high across it as the other (the
/// distance from the edge to the opposite corner), and its neighbourhood more than this many times as wide (see
/// local_width): a mesher keeps a curved face's facets about as large as their neighbours (within 3x on all but a few
/// in a thousand of a cylinder's or cone's edges, the gallery's STEP faces), and changes it where one face meets another
/// (half or more of the smooth edges between a plane or a cylinder and a torus or a sphere jump 10x).
const SIZE_CREASE: f64 = 10.0;
/// The kinds fitted, the simplest first.
const KINDS: [Kind; 5] = [Kind::Plane, Kind::Cylinder, Kind::Sphere, Kind::Cone, Kind::Torus];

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
    Ok(surfaces_within(mesh, watch, WORK_PER_FACET, trace)?.0)
}

/// [`surfaces`] with at most `work_per_facet` x the mesh's facets fitted in all (each fit counts its facets); past it,
/// each facet left takes its own plane, no fit tried, so a mesh that no surface holds still ends soon. Returns the
/// votes and the work done, per facet. Every surface fitted is recorded in `trace`.
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn surfaces_within(mesh: &Mesh, watch: &Watch, work_per_facet: f64, trace: &Trace) -> Result<(Vec<Vote>, f64), Error> {
    watch.hold(Holder::Mesh, mesh.bytes())?;
    // the sketch (sketch.rs): its scaffold face planes are votes of their own, the rest is voted without them
    let sketched = super::sketch::sketch(mesh, watch, trace)?;
    watch.hold(Holder::Sketch, sketched.bytes(watch))?;
    let super::sketch::Sketch { axes, profiles, fillets, face_planes: planes, loop_planes } = sketched;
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
    let (voted, work) = voted_on(&part, on_it, &bar, watch, work_per_facet, &aside)?;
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
    trace: &Trace,
) -> Result<(Vec<Vote>, f64), Error> {
    watch.hold(Holder::Mesh, mesh.bytes())?;
    watch.hold(Holder::Sketch, sketched.bytes(watch) + bar.bytes())?;
    let axes = sketched.axes;
    let budget = work_per_facet * mesh.count as f64;
    let mut work = 0usize;
    let tol = mesh.exact();
    let cos_tol = super::grow::tolerances(mesh).1;
    let mut order: Vec<usize> = watch.indices(mesh.count).filter(|&t| !mesh.degenerate[t]).collect();
    order.sort_by(|&a, &b| mesh.areas[b].total_cmp(&mesh.areas[a]).then(a.cmp(&b)));
    let mut held = vec![false; mesh.count];
    let mut votes = Vec::new();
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
        take(&mut votes, &mut held, surface, support, own, false)?;
    }
    watch.check()?;
    for (k, &t) in watch.watched(order.iter().enumerate()) {
        if k % WATCH_EVERY == 0 {
            watch.progress(Stage::Painting, k, order.len());
        }
        if held[t] {
            continue;
        }
        let patch = nearest(t, mesh, &held, bar);
        let spent = work as f64 >= budget;
        let found = PATCH_SIZES.iter().filter(|&&n| n <= patch.len() && (!spent || n == 1)).find_map(|&n| {
            let mut seed = patch[..n].to_vec();
            seed.sort_unstable();
            best_fit(&seed, mesh, &axes, tol, cos_tol, bar, &mut work, trace, watch)
        });
        held[t] = true;
        if let Some((surface, support)) = found {
            let (surface, support, own) = widen(surface, support, mesh, tol, tol, cos_tol, bar, trace, watch);
            take(&mut votes, &mut held, surface, support, own, false)?;
        }
    }
    watch.check()?;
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
            v.evidence = evidence_given(&more, mesh, &v.surface, tol, &axes, watch);
            v.support = more;
        }
        watch.check()?;
        watch.hold(Holder::Votes, watch.watched(&votes).map(vote_bytes).sum())?;
    }
    watch.progress(Stage::Painting, order.len(), order.len());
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
    let votes = compete(votes, mesh, &axes, &sketched.face_planes, trace, watch)?;
    step(1, &votes)?;
    let votes = undetermined_pieces(votes, mesh, &axes, watch);
    step(2, &votes)?;
    let votes = shorten_joints(votes, mesh, &axes, tol, cos_tol, trace, watch);
    step(3, &votes)?;
    let votes = pieces_refitted(votes, mesh, &axes, tol, cos_tol, trace, watch);
    step(4, &votes)?;
    let votes = islands_joined(votes, mesh, &axes, watch);
    step(5, &votes)?;
    let votes = simplest_kinds(votes, mesh, &axes, tol, cos_tol, trace, watch);
    step(FITTING_STEPS, &votes)?;
    Ok((votes, work as f64 / mesh.count.max(1) as f64))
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
fn compete(votes: Vec<Vote>, mesh: &Mesh, axes: &[Axis], faces: &[Face], trace: &Trace, watch: &Watch) -> Result<Vec<Vote>, Error> {
    let tol = mesh.exact();
    let cos_tol = super::grow::tolerances(mesh).1;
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
/// centroid more than the tolerance off it, on either side), along a scaffold loop plane's loop, and where the mesh
/// bends more than WALL_BEND.
pub(crate) struct Barriers {
    /// Where each facet's edges start in `closed`.
    start: Vec<usize>,
    closed: Vec<bool>,
}

impl Barriers {
    /// No walls: every edge open.
    pub(crate) fn none() -> Barriers {
        Barriers { start: Vec::new(), closed: Vec::new() }
    }

    fn is_empty(&self) -> bool {
        !self.closed.contains(&true)
    }

    /// Whether facet `t`'s `k`th edge (in its adjacency) is a wall.
    fn blocks(&self, t: usize, k: usize) -> bool {
        self.start.get(t).and_then(|&s| self.closed.get(s + k)).copied().unwrap_or(false)
    }

    fn bytes(&self) -> usize {
        self.start.len() * std::mem::size_of::<usize>() + self.closed.len()
    }
}

/// The walls of `mesh` (see [`Barriers`]): `planes` as going on without end, the edges between the facet pairs of
/// `outline`, and every edge bending more than WALL_BEND.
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
    // and every edge bending more than WALL_BEND
    let mut closed = vec![false; n];
    for span in watch.spans(mesh.count) {
        for t in span {
            for (k, e) in mesh.adjacency[t].iter().enumerate() {
                if e.angle > WALL_BEND {
                    closed[start[t] + k] = true;
                }
            }
        }
    }
    // each facet's side of the plane: -1, 0 (within the tolerance), +1
    let mut side = vec![0i8; mesh.count];
    for s in watch.watched(planes) {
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
                    if side[t] * side.get(e.neighbor).copied().unwrap_or(0) < 0 {
                        closed[start[t] + k] = true;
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
                    closed[start[t] + k] = true;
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
    let curved = s.kind().curved();
    let mut seen: HashSet<usize> = watch.watched(support).copied().collect();
    let mut ring: Vec<usize> = support.to_vec();
    let mut out: Vec<usize> = support.to_vec();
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
    out.sort_unstable();
    out
}

/// An edge bending more than this (degrees) is a wall of the first fill: a sharp edge between two faces.
const WALL_BEND: f64 = 30.0;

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

/// Up to the largest patch size of facets round `t`, nearest first, across edges bending up to BEND_MAX and no size
/// crease (a face's large facets and the thin chords of the fillet beside it are no one seed), none `held`.
fn nearest(t: usize, mesh: &Mesh, held: &[bool], bar: &Barriers) -> Vec<usize> {
    // the patch is its own seen set: a few dozen facets at most
    let mut patch = vec![t];
    let mut i = 0;
    while i < patch.len() && patch.len() < PATCH_SIZES[0] {
        let f = patch[i];
        i += 1;
        for (k, e) in mesh.adjacency[f].iter().enumerate() {
            let u = e.neighbor;
            if e.angle <= BEND_MAX && !bar.blocks(f, k) && !mesh.degenerate[u] && !held[u] && !patch.contains(&u) && !size_crease(f, u, mesh) {
                patch.push(u);
            }
        }
    }
    patch
}

/// Each kind that holds all of `seed`, grown over the facets it holds and fitted again: the one with the most
/// evidence on what it grew over (a plane at once, when one holds the seed: a nearly flat cylinder would grow past its
/// edge), then the simplest kind
/// that holds all it grew over (a torus can stand in for a shallow cone, but the cone is the surface).
#[allow(clippy::too_many_arguments)] // the seeding's state, passed down as it is
fn best_fit(
    seed: &[usize],
    mesh: &Mesh,
    axes: &[Axis],
    tol: f64,
    cos_tol: f64,
    bar: &Barriers,
    work: &mut usize,
    trace: &Trace,
    watch: &Watch,
) -> Option<(Surface, Vec<usize>)> {
    let kinds = if seed.len() >= CURVED_SEED { &KINDS[..] } else { &KINDS[..1] };
    let holds = |s: &Surface, tris: &[usize]| holds_all(s, tris, mesh, tol, cos_tol, watch);
    // every surface fitted, when traced (the one taken marked once known)
    let mut tried: Vec<super::scaffold::Built> = Vec::new();
    let mut note = |s: &Surface, tris: &[usize], what: &dyn Fn() -> String, held: bool| {
        if trace.is_on() {
            tried.push(built(Step::Seeding, *s, tris, what(), outcome(false, held)));
        }
    };
    // the kind whose surface describes the most for least (evidence: corners held, against its parameters and radii)
    let mut best: Option<(Kind, Surface, Vec<usize>, f64)> = None;
    // the axes near the seed (sketch.rs), for the curved kinds
    let near = if seed.len() >= CURVED_SEED { axes_near(seed, mesh, axes, watch) } else { Vec::new() };
    for &kind in kinds {
        // one facet: its own plane (no fitter reads one)
        let own_plane = seed.len() == 1 && kind == Kind::Plane;
        // the free fit, then the fit about each axis near (refitted about the same axis once grown)
        let starts = match seed {
            [t] if own_plane => vec![(Surface::Plane { origin: mesh.centroids[*t], normal: mesh.normals[*t] }, None)],
            _ => {
                *work += seed.len();
                candidates(kind, seed, mesh, axes, &near, watch)
            }
        };
        let mut plane_held = false;
        for (s, axis) in starts {
            let ok = holds(&s, seed);
            let what = || match axis {
                _ if own_plane => "a facet's own plane".to_string(),
                None => format!("{} fitted on a seed of {} facets", kind.name(), seed.len()),
                Some(a) => format!("{} fitted about axis {a} on a seed of {} facets", kind.name(), seed.len()),
            };
            note(&s, seed, &what, ok);
            if !ok {
                continue;
            }
            plane_held |= kind == Kind::Plane;
            let support = grow_held(seed, mesh, &s, tol, cos_tol, bar, watch);
            *work += support.len();
            let refit = match axis {
                None => fit_region_as(kind, &support, mesh, watch).map(|f| f.surface),
                Some(a) => about(kind, &support, mesh, &axes[a], watch),
            };
            let (s, support) = match refit {
                Some(s2) => {
                    let ok = holds(&s2, &support);
                    let what = || match axis {
                        None => format!("{} fitted again on the {} facets it grew over", kind.name(), support.len()),
                        Some(a) => format!("{} fitted again about axis {a} on the {} facets it grew over", kind.name(), support.len()),
                    };
                    note(&s2, &support, &what, ok);
                    if ok {
                        let grown = grow_held(&support, mesh, &s2, tol, cos_tol, bar, watch);
                        (s2, grown)
                    } else {
                        (s, support)
                    }
                }
                None => (s, support),
            };
            let e = evidence_given(&support, mesh, &s, tol, axes, watch);
            if best.as_ref().is_none_or(|b| e > b.3) {
                best = Some((kind, s, support, e));
            }
        }
        if plane_held {
            break;
        }
    }
    // stopped: what was fitted may have been cut short
    if watch.stopped() {
        return None;
    }
    let (kind, s, support, _) = best?;
    // a simpler kind, fitted freely, then about each axis near what it grew over
    let around = if kind.curved() { axes_near(&support, mesh, axes, watch) } else { Vec::new() };
    let simpler = kinds.iter().copied().take_while(|&k| k != kind).find_map(|k| {
        *work += support.len();
        candidates(k, &support, mesh, axes, &around, watch).into_iter().find_map(|(f, axis)| {
            let ok = holds(&f, &support);
            let what = || match axis {
                None => format!("{}, simpler, fitted on the {} facets the {} grew over", k.name(), support.len(), kind.name()),
                Some(a) => format!("{}, simpler, fitted about axis {a} on the {} facets the {} grew over", k.name(), support.len(), kind.name()),
            };
            note(&f, &support, &what, ok);
            ok.then(|| (f, grow_held(&support, mesh, &f, tol, cos_tol, bar, watch)))
        })
    });
    let found = simpler.unwrap_or((s, support));
    if let Some(b) = tried.iter_mut().rev().find(|b| b.figure == super::scaffold::Figure::Surface(found.0) && b.outcome == Outcome::Held) {
        b.outcome = Outcome::Taken;
    }
    for b in tried {
        trace.record(|| b);
    }
    Some(found)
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
