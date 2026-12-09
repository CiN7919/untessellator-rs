//! Helper surfaces read straight from the facets, with nothing painted (experimental), played as the game
//! ([`Game`]): each facet that no region holds yet, the largest first, seeds a region by exploring (the region round it
//! grown best-joined first, each kind fitted as it doubles, the simplest kind alive at the last size any was); the
//! regions fill from their seeds, fitted again as they double; then each region overfills, its neighbours merged whole
//! where one fit holds both, facets claimed past it where they fit it better or make the two more compact. The regions
//! go to the painting as those passes leave them.

use super::fit::{Fit, fit_region_as as fit_freely};
use super::geom::*;
use super::measurements::{
    FaceTol, corner_dist, face_distance, grown_outline, holds_all_faces, holds_face, lies_along, outline_ratio, owners_perimeter, shared_edge,
    shrunk_outline, worst_distance,
};
use super::mesh::{Mesh, exact_key};
use super::paint::{Group, Painted};
use super::scaffold::{Outcome, Step, Trace, built};
use super::sketch::{Axis, about as about_freely, axes_near};
use super::surface::{Kind, Surface};
use super::watch::{Error, Holder, Stage, Watch};
use std::collections::{HashMap, HashSet};

/// A painted region: its surface, the facets it holds (sorted), the
/// tolerance (model units) it holds them within, and whether it is kept as the sketch read it (a fillet meshed in one
/// chord: a plane holds its corners as well, with fewer parameters, so no pass fits it again).
#[derive(Clone, Debug)]
pub struct Region {
    pub surface: Surface,
    pub support: Vec<usize>,
    pub tol: f64,
    pub kept: bool,
}

/// Facets between two progress reports.
const WATCH_EVERY: usize = 4096;
/// A facet both regions' surfaces hold moves to the one it lies closer to by its face distance by more than this
/// fraction of the mesh's tolerance, never to one it lies farther from by more (Game::step_watched): between, the
/// mesh's rounding, compactness decides.
const CLAIM_MARGIN: f64 = 0.1;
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

/// The surfaces the facets lie on, as the regions' passes leave them. Each region holds its facets within a
/// tolerance of its own, set when it is taken: WIDEN_MARGIN past the farthest corner of the facets it was read on, at
/// least the mesh's tolerance and at most SHORT_REACH times it (a profile's region: its profile's tolerance).
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn surfaces(mesh: &Mesh, watch: &Watch) -> Result<Vec<Region>, Error> {
    surfaces_traced(mesh, watch, &Trace::off())
}

/// [`surfaces`], recording every surface each stage fits in `trace` (the viewer's construction geometry).
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn surfaces_traced(mesh: &Mesh, watch: &Watch, trace: &Trace) -> Result<Vec<Region>, Error> {
    Ok(surfaces_within(mesh, watch, WORK_PER_FACET, &Settings::default(), trace)?.0)
}

/// How the regions are read ([`surfaces_set`]).
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// Whether the sketch (sketch.rs) is read at all (by default not): its scaffold planes, each face plane set aside
    /// as a region of its own and walls for the fill, every scaffold plane as if it went on without end, and its axes,
    /// profiles and fillet strips seeding regions. Without it every region is explored from the facets alone.
    pub scaffold: bool,
    /// The most regions passes ([`PASSES`]): the first fill, then reclaiming passes while one makes the outlines
    /// shorter or the deviation lower (1: the fill alone).
    pub passes: usize,
    /// The face tolerance (mm): how far a facet's edges' midpoints may lie from the surface that holds it, in the
    /// regions and every pass after them, its corners within the region's own tolerance (measurements::lies_along);
    /// a chord of a curved surface sags off it at its midpoints, by how coarsely the surface was faceted, not by how
    /// precisely its vertices were placed. None: by each chord's own sag on the surface (FaceTol::Chord).
    pub face_tol: Option<f64>,
    /// With no face_tol: the least a facet's edges' midpoints may stray, each chord otherwise by its own sag
    /// (FaceTol::ChordAtLeast; bends::auto_tolerances reads it from the mesh). None: by each chord's sag alone.
    pub face_floor: Option<f64>,
    /// The most rounds the tolerance game plays ([`TRIAL_ROUNDS`], [`calibrate`]; 0: none, the tolerances as given).
    pub tol_rounds: usize,
    /// Whether the regions start from the facets' likeness (by default so; [`similar_regions`]): the planes among the
    /// facets, and the fills of alike facets on the rest, each fitted as the simplest primitive that holds it, passed
    /// straight to the reclaiming passes (no exploring fill, no tolerance game). Off: the regions explored and filled
    /// (the first pass), after the tolerance game. On a remeshed mesh (similarity::remeshed), whose alike facets tell
    /// no surface from another, the planes alone, then the tolerance game and the first pass as without it.
    pub similarity: bool,
}

impl Settings {
    /// The face tolerance: within face_tol; else by each chord's sag, at least face_floor (each when it is a length:
    /// finite, above 0).
    pub fn face_tol(&self) -> FaceTol {
        let length = |a: &f64| a.is_finite() && *a > 0.0;
        match (self.face_tol.filter(length), self.face_floor.filter(length)) {
            (Some(f), _) => FaceTol::Within(f),
            (None, Some(f)) => FaceTol::ChordAtLeast(f),
            (None, None) => FaceTol::Chord,
        }
    }
}

/// The most regions passes, by default (Settings::passes).
pub const PASSES: usize = 8;

impl Default for Settings {
    fn default() -> Self {
        Settings { scaffold: false, passes: PASSES, face_tol: None, face_floor: None, tol_rounds: TRIAL_ROUNDS, similarity: true }
    }
}

/// [`surfaces_traced`], read as `settings` says.
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn surfaces_set(mesh: &Mesh, watch: &Watch, settings: &Settings, trace: &Trace) -> Result<Vec<Region>, Error> {
    Ok(surfaces_within(mesh, watch, WORK_PER_FACET, settings, trace)?.0)
}

/// [`surfaces`] with at most `work_per_facet` x the mesh's facets fitted in all (each fit counts its facets); past it,
/// each facet left takes its own plane, no fit tried, so a mesh that no surface holds still ends soon. Returns the
/// regions and the work done, per facet. Every surface fitted is recorded in `trace`. Read as `settings` says.
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn surfaces_within(mesh: &Mesh, watch: &Watch, work_per_facet: f64, settings: &Settings, trace: &Trace) -> Result<(Vec<Region>, f64), Error> {
    watch.hold(Holder::Mesh, mesh.bytes())?;
    // the sketch (sketch.rs), with the scaffold only: its scaffold face planes are regions of their own, the rest is
    // painted without them; without it, nothing sketched
    let sketched = if settings.scaffold {
        super::sketch::sketch(mesh, watch, trace)?
    } else {
        super::sketch::Sketch { axes: Vec::new(), profiles: Vec::new(), fillets: Vec::new(), face_planes: Vec::new(), loop_planes: Vec::new() }
    };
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
    // the face planes' regions: each its plane and its facets, kept as read
    let mut regions: Vec<Region> = watch.map(&planes, |f| {
        let mut support = f.tris.clone();
        support.sort_unstable();
        Region { surface: f.surface, support, tol, kept: true }
    });
    drop(planes);
    watch.hold(Holder::Sketch, 0)?;
    if rest.is_empty() {
        regions.sort_by(by_size);
        return Ok((regions, 0.0));
    }
    // the rest, a mesh of its own (at the whole mesh's tolerance), painted alone: no facet of a face plane is a
    // neighbour any of its regions reaches, grows over or competes with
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
    let (painted, work) = painted_on(&part, on_it, &bar, watch, work_per_facet, settings, &aside)?;
    watch.hold(Holder::Mesh, mesh.bytes() + part.bytes())?;
    // its facets by their numbers in the whole mesh (`rest` is sorted, so each region's stay sorted)
    let whole = |i: usize| rest.get(i).copied().unwrap_or(usize::MAX);
    for v in watch.watched(painted) {
        let support: Vec<usize> = watch.watched(&v.support).map(|&i| whole(i)).collect();
        regions.push(Region { support, ..v });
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
    regions.sort_by(by_size);
    // the work per facet of the whole mesh
    Ok((regions, work * rest.len() as f64 / mesh.count.max(1) as f64))
}

/// The regions on `mesh` (see [`surfaces_within`]), `sketched` its sketch, with nothing set aside: each facet seeds a patch, the regions grown,
/// filled and passed over (Game::play). Returns the regions and the work done, per facet.
fn painted_on(
    mesh: &Mesh,
    sketched: super::sketch::Sketch,
    bar: &Barriers,
    watch: &Watch,
    work_per_facet: f64,
    settings: &Settings,
    trace: &Trace,
) -> Result<(Vec<Region>, f64), Error> {
    let (passes, face_tol) = (settings.passes, settings.face_tol());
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
    let mut regions = Vec::new();
    // each region's seed, the facets its fill starts from (Game::play)
    let mut seeds: Vec<Vec<usize>> = Vec::new();
    // the regions' bytes so far, and the mesh's (its fits grow as they are made), in the ledger as each region is taken
    let mut regions_held = 0usize;
    // a region taken: its facets held, and it in the ledger
    let mut take = |regions: &mut Vec<Region>, held: &mut [bool], surface: Surface, support: Vec<usize>, own: f64, kept: bool| -> Result<(), Error> {
        for &f in watch.watched(&support) {
            held[f] = true;
        }
        let v = Region { surface, support, tol: own, kept };
        regions_held += region_bytes(&v);
        watch.hold(Holder::Regions, regions_held)?;
        watch.hold(Holder::Mesh, mesh.bytes())?;
        regions.push(v);
        Ok(())
    };
    // the fillets meshed in one chord the sketch read (a strip between two planes), each kept as read: regions before
    // any other, on the strip's facets and those beside them it holds
    for f in watch.watched(&sketched.fillets) {
        // and the facets beside it the cylinder holds too (a fan where two fillets meet)
        let grown = grow_held(&f.tris, mesh, &f.surface, tol, face_tol, bar, watch);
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
        take(&mut regions, &mut held, f.surface, support, tol, true)?;
    }
    // the surfaces the profiles round the axes read (sketch.rs), each fitted again about its axis on the facets it holds
    // and grown: regions before any patch, so a patch across a crease between two of them is not read as one surface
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
        let support = grow_held(&p.tris, mesh, &p.surface, ptol, face_tol, bar, watch);
        work += support.len();
        let refit = about(p.surface.kind(), &support, mesh, axis, watch).filter(|s| holds_all_faces(s, &support, mesh, ptol, face_tol, watch));
        let what = |s: &Surface, n: usize| format!("{} read from axis {}'s profile, on the {n} facets it holds", s.kind().name(), p.axis);
        trace.record(|| built(Step::Seeding, p.surface, &support, what(&p.surface, support.len()), outcome(refit.is_none(), true)));
        let (surface, support) = match refit {
            Some(s) => {
                let grown = grow_held(&support, mesh, &s, ptol, face_tol, bar, watch);
                trace.record(|| built(Step::Seeding, s, &grown, format!("{}, fitted again about the axis", what(&s, grown.len())), Outcome::Taken));
                (s, grown)
            }
            None => (p.surface, support),
        };
        if support.is_empty() {
            continue;
        }
        // its own tolerance: a little past the farthest corner it holds, within the profile's
        let far = watch.watched(&support).map(|&u| corner_dist(u, mesh, &surface)).fold(0.0, f64::max);
        let own = (WIDEN_MARGIN * far).clamp(tol, ptol);
        seeds.push(p.tris.clone());
        take(&mut regions, &mut held, surface, support, own, false)?;
    }
    watch.check()?;
    // the first stage, read from the facets' likeness (similar_regions): the planes, and the fills on the rest each on
    // the simplest primitive holding it, on the facets no region above has
    // (the planes alone on a remeshed mesh: its alike facets tell no surface from another, so the first pass explores)
    let remeshed = settings.similarity && super::similarity::remeshed(mesh, watch);
    if remeshed {
        watch.note(|| "remeshed (its facets near equilateral all over): the planes by likeness, then the first pass".to_string());
    }
    // the first pass (the fill, exploring), unless the first stage's regions start the passes
    let mut first_pass = !settings.similarity || remeshed;
    if settings.similarity {
        let free: Vec<usize> = watch.indices(mesh.count).filter(|&t| !held[t] && !mesh.degenerate[t]).collect();
        let (similar, fitted) = similar_regions(mesh, &free, face_tol, remeshed, trace, watch)?;
        work += fitted;
        // too little of the mesh read by likeness to start the passes from: its regions dropped, the first pass played
        let covered: usize = watch.watched(&similar).map(|(v, _)| v.support.len()).sum();
        first_pass = (covered as f64) < LIKENESS_MIN_COVER * free.len() as f64;
        if first_pass {
            watch.note(|| {
                format!(
                    "first stage (likeness) covers {covered} of {} facets, under {LIKENESS_MIN_COVER}: its regions dropped, the first pass played",
                    free.len()
                )
            });
        }
        for (v, seed) in similar.into_iter().filter(|_| !first_pass) {
            seeds.push(seed);
            let (surface, support, own, kept) = (v.surface, v.support, v.tol, v.kept);
            take(&mut regions, &mut held, surface, support, own, kept)?;
        }
    }
    watch.check()?;
    drop(held);
    // THE GAME, PLAYED (Game::play): the regions above fill first; then each facet no region has, the largest first,
    // seeds a region by exploring, and the regions fill until none can go on (with the first stage: none of that, the
    // regions straight to the passes); then each region overfills, its neighbours merged whole where one fit holds
    // both, facets claimed past it
    let mut game = Game::playing(mesh, axes, bar.clone(), face_tol);
    for (v, seed) in watch.watched(regions.into_iter().zip(&seeds)) {
        game.fill.add(v, seed, seed.len(), mesh, bar, watch);
    }
    drop(seeds);
    work += game.play(mesh, &order, budget - work as f64, passes, first_pass || remeshed, watch);
    watch.check()?;
    let regions: Vec<Region> = watch.watched(game.fill.into_regions(mesh, watch)).filter(|v| !v.support.is_empty()).collect();
    for v in watch.watched(&regions) {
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
    Ok((regions, work as f64 / mesh.count.max(1) as f64))
}

/// The most facets a fill of the first stage is fitted on (similar_regions): a larger one's surface is fitted on as
/// many spread evenly over it (even_sample), and must hold every facet of it.
pub const LIKENESS_FIT_SAMPLE: usize = 4096;

/// At most `most` of `facets` (in order), evenly through them: every facet when they are that few, else one at each
/// even step, the first and the last among them.
fn even_sample(facets: &[usize], most: usize, watch: &Watch) -> Vec<usize> {
    if facets.len() <= most || most < 2 {
        return facets.to_vec();
    }
    let step = (facets.len() - 1) as f64 / (most - 1) as f64;
    let mut out: Vec<usize> = watch.indices(most).filter_map(|i| facets.get((i as f64 * step).round() as usize).copied()).collect();
    out.dedup();
    out
}

/// The share of the facets left (no fillet's or profile's) the first stage's regions must cover for the passes to
/// start from them (painted_on); under it they are dropped and the first pass plays.
pub const LIKENESS_MIN_COVER: f64 = 0.1;

/// The most facets a fill of alike facets may have and still be left to the passes, no region (similar_regions): too
/// few to tell its surface from.
pub const LIKENESS_FILL_LEFT: usize = 10;

/// THE FIRST STAGE, from the facets' likeness (similarity): among `free` (facets of `mesh` no region has), the planes
/// (similarity::planes), each a plane region; then the fills of alike facets on the rest (similarity::pocket), each
/// fitted as the simplest kind (KINDS) that holds every facet of it (within SHORT_REACH x the mesh's tolerance, by
/// `face_tol` too), its tolerance a little over its farthest corner; a fill of LIKENESS_FILL_LEFT facets or fewer, a strip
/// (no facet inside it: a row of a faceted curve, a sliver along a crease), or one no kind holds,
/// is left to the passes (the facets no region takes are seeded at each pass's end). With `planes_only`, the planes
/// alone. Returns each region with its seed (its facets), and the facets fitted.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::Refused past its memory quota.
pub fn similar_regions(
    mesh: &Mesh,
    free: &[usize],
    face_tol: FaceTol,
    planes_only: bool,
    trace: &Trace,
    watch: &Watch,
) -> Result<(Vec<(Region, Vec<usize>)>, usize), Error> {
    use super::similarity::{Settings as Likeness, planes::planes, pocket::paint};
    let likeness = Likeness::default();
    let tol = mesh.exact();
    let reach = SHORT_REACH * tol;
    let flat = planes(mesh, free, &likeness, watch)?;
    let fills = if planes_only { Vec::new() } else { paint(mesh, free, &flat, &likeness, watch)? };
    watch.check()?;
    let own = |support: &[usize], surface: &Surface| {
        let far = watch.watched(support).map(|&u| corner_dist(u, mesh, surface)).fold(0.0, f64::max);
        (WIDEN_MARGIN * far).clamp(tol, reach)
    };
    let mut out = Vec::new();
    let mut fitted = 0usize;
    let (mut planes_taken, mut fills_taken, mut fills_left, mut singles, mut rows) = (0usize, 0usize, 0usize, 0usize, 0usize);
    // each facet's fill (usize::MAX for none), to tell a fill's outline
    let mut fill_of = vec![usize::MAX; if planes_only { 0 } else { mesh.count }];
    watch.hold(Holder::Regions, fill_of.len() * size_of::<usize>())?;
    for (i, f) in watch.watched(fills.iter().enumerate()) {
        for &t in watch.watched(&f.facets) {
            if let Some(x) = fill_of.get_mut(t) {
                *x = i;
            }
        }
    }
    for p in watch.watched(flat) {
        let mut support = p.facets;
        support.sort_unstable();
        let surface = Surface::Plane { origin: p.point, normal: p.normal };
        let v = Region { surface, tol: own(&support, &surface), support: support.clone(), kept: true };
        trace.record(|| built(Step::Seeding, surface, &support, format!("plane by likeness, on its {} facets", support.len()), Outcome::Taken));
        planes_taken += 1;
        out.push((v, support));
    }
    for (i, f) in watch.watched(fills.into_iter().enumerate()) {
        let mut support = f.facets;
        // a fill of LIKENESS_FILL_LEFT facets or fewer is no region: its facets are left to the passes, claimed by a
        // neighbour or seeded
        if support.len() <= LIKENESS_FILL_LEFT {
            singles += 1;
            continue;
        }
        // a strip (no facet inside it: each on its outline) is no region: its corners on two lines or curves, which a
        // simpler surface than its own holds (a torus's row on a cone, a sliver along a crease on a cylinder); left to
        // the passes to grow across it
        let strip =
            watch.watched(&support).all(|&t| mesh.adjacency[t].len() < 3 || mesh.adjacency[t].iter().any(|e| fill_of.get(e.neighbor) != Some(&i)));
        if strip {
            rows += 1;
            continue;
        }
        support.sort_unstable();
        // a large fill fitted on an even sample of its facets, and held whole
        let sample = even_sample(&support, LIKENESS_FIT_SAMPLE, watch);
        let held = KINDS.into_iter().find_map(|k| {
            fitted += sample.len();
            let fit = fit_freely(k, &sample, mesh, watch).filter(|f| !f.start_only)?;
            holds_all_faces(&fit.surface, &support, mesh, reach, face_tol, watch).then_some(fit.surface)
        });
        let Some(surface) = held else {
            fills_left += 1;
            continue;
        };
        let v = Region { surface, tol: own(&support, &surface), support: support.clone(), kept: false };
        trace.record(|| {
            built(
                Step::Seeding,
                surface,
                &support,
                format!("{} fitted on a fill by likeness, its {} facets", surface.kind().name(), support.len()),
                Outcome::Taken,
            )
        });
        fills_taken += 1;
        out.push((v, support));
    }
    watch.note(|| {
        format!(
            "first stage (likeness): {planes_taken} planes, {fills_taken} fills on a primitive, {fills_left} on none, {rows} strips (no facet inside) and {singles} of {LIKENESS_FILL_LEFT} facets or fewer (left to the passes)"
        )
    });
    watch.check()?;
    Ok((out, fitted))
}

/// How many of the first stage's regions, the largest, the tolerances are read from (likeness_tolerances).
pub const LIKENESS_TOL_REGIONS: usize = 10;
/// The point tolerance is set to this many times the deviation the first stage's regions needed (likeness_tolerances).
pub const LIKENESS_TOL_MARGIN: f64 = 1.5;
/// The face tolerance's floor is set to this many times the face distance they needed (likeness_tolerances).
pub const LIKENESS_FACE_MARGIN: f64 = 1.2;

/// The P95 of `values` past their outliers (those over Q3 + 1.5 x IQR, the quartiles by rank), None for none.
fn p95_iqr(values: &mut [f64]) -> Option<f64> {
    values.sort_unstable_by(f64::total_cmp);
    let at = |v: &[f64], q: f64| v.get(((v.len().saturating_sub(1)) as f64 * q).round() as usize).copied();
    let (q1, q3) = (at(values, 0.25)?, at(values, 0.75)?);
    let fence = q3 + 1.5 * (q3 - q1);
    let kept = values.partition_point(|&x| x <= fence);
    at(&values[..kept], 0.95)
}

/// THE TOLERANCES BY LIKENESS, before the painting (calibrate, with the first stage): the first stage's regions read
/// on the whole mesh (similar_regions: its planes, and its fills on a primitive), of them the LIKENESS_TOL_REGIONS
/// largest by their facets, each one's farthest corner from its
/// surface and farthest face distance (the tolerances it needed); the point tolerance (the mesh's, when `point`) set to
/// LIKENESS_TOL_MARGIN x the P95 of the first past their outliers (p95_iqr), within PREFLIGHT_DEV and MAX_TOL x the
/// diagonal, and the face tolerance's floor (Settings::face_floor, unless the caller set a face tolerance) to
/// LIKENESS_FACE_MARGIN x that of the second, at least the point tolerance. Returns 1 when either changed, 0 when no region was read.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::Refused past its memory quota.
fn likeness_tolerances(mesh: &mut Mesh, point: bool, settings: &mut Settings, watch: &Watch) -> Result<usize, Error> {
    let free: Vec<usize> = watch.indices(mesh.count).filter(|&t| !mesh.degenerate[t]).collect();
    let (all, _) = similar_regions(mesh, &free, settings.face_tol(), false, &Trace::off(), watch)?;
    // the largest by their facets (the first read among equals): the surfaces the mesh shows most surely
    let mut largest: Vec<&Region> = watch.watched(&all).map(|(v, _)| v).collect();
    largest.sort_by_key(|v| std::cmp::Reverse(v.support.len()));
    largest.truncate(LIKENESS_TOL_REGIONS);
    let (mut corners, mut faces) = (Vec::with_capacity(largest.len()), Vec::with_capacity(largest.len()));
    for v in watch.watched(&largest) {
        let support = &v.support;
        corners.push(watch.watched(support).map(|&t| corner_dist(t, mesh, &v.surface)).fold(0.0, f64::max));
        faces.push(watch.watched(support).map(|&t| face_distance(t, mesh, &v.surface)).fold(0.0, f64::max));
    }
    watch.check()?;
    let read = largest.len();
    let (Some(corner), Some(face)) = (p95_iqr(&mut corners), p95_iqr(&mut faces)) else { return Ok(0) };
    let diagonal = mesh.diagonal.max(f64::MIN_POSITIVE);
    if point {
        use super::measurements::{MAX_TOL, PREFLIGHT_DEV};
        mesh.on_rel = (LIKENESS_TOL_MARGIN * corner / diagonal).clamp(PREFLIGHT_DEV, MAX_TOL);
    }
    if settings.face_tol.is_none() {
        settings.face_floor = Some((LIKENESS_FACE_MARGIN * face).max(mesh.exact()));
    }
    watch.note(|| {
        format!(
            "first stage (likeness) needed: point {corner:.3e}, face distance {face:.3e} (P95 of its {} largest regions, past outliers by IQR); point tolerance set to {LIKENESS_TOL_MARGIN}x, face floor to {LIKENESS_FACE_MARGIN}x",
            read
        )
    });
    Ok(1)
}

/// The regions the tolerance game reads at its first round (calibrate); each round after keeps them and adds as many
/// again: seeded from facets spread over the mesh, each outside those before.
const TRIAL_SEEDS: usize = 10;
/// How much the tolerance game widens both tolerances at a round (calibrate).
const TRIAL_STEP: f64 = 1.5;
/// How much more area a trial region must hold at the wider tolerances for them to help it (calibrate).
const TRIAL_GAIN: f64 = 1.1;
/// The most rounds the tolerance game plays by default (Settings::tol_rounds, calibrate).
pub const TRIAL_ROUNDS: usize = 20;
/// The facets nearest its seed a trial region's surface is explored on (calibrate): enough to tell its kind, few
/// enough that its fits stay cheap; it grows from there by distance alone (grow_held).
const TRIAL_REACH: usize = 96;

/// THE TOLERANCE GAME, before the painting: TRIAL_SEEDS regions (kept, and as many again added, each round after the first) seeded (explored from facets spread evenly over the
/// mesh, each outside those before, and grown over every facet beside them their surface holds) at the tolerances, and again from the
/// same facets at TRIAL_STEP x both; where more than half of them hold TRIAL_GAIN x their area or more, the wider
/// tolerances help: they are kept and the game plays again, at most Settings::tol_rounds times (and up to MAX_TOL x the
/// diagonal). The point tolerance (the mesh's) widens when `point`, the face tolerance's floor (Settings::face_floor)
/// when it has one; a face tolerance the caller set stays. Returns how many times they widened.
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn calibrate(mesh: &mut Mesh, point: bool, settings: &mut Settings, watch: &Watch) -> Result<usize, Error> {
    // the regions read from the facets' likeness play no tolerance game: the tolerances they needed set them
    // (likeness_tolerances); a remeshed mesh's do, its planes alone read so
    if settings.similarity && !super::similarity::remeshed(mesh, watch) {
        return likeness_tolerances(mesh, point, settings, watch);
    }
    if !point && settings.face_floor.is_none() {
        return Ok(0);
    }
    // the facets a trial may explore: usize::MAX those free (explore's owners), set afresh for each trial
    let near = std::cell::RefCell::new(vec![0usize; mesh.count]);
    watch.hold(Holder::Regions, mesh.count * size_of::<usize>())?;
    let bar = Barriers::none();
    // a trial region from facet `t`: its surface explored on the TRIAL_REACH facets nearest it (by rings through the
    // edges), then grown over every facet joined to it that surface holds, at the mesh's tolerance and `face`
    let trial = |mesh: &Mesh, t: usize, face: FaceTol| -> Vec<usize> {
        let mut free = near.borrow_mut();
        let mut ring = vec![t];
        let mut k = 0;
        if let Some(x) = free.get_mut(t) {
            *x = usize::MAX;
        }
        while k < ring.len() && ring.len() < TRIAL_REACH {
            if watch.ticks(1) {
                break;
            }
            let f = ring[k];
            k += 1;
            for e in &mesh.adjacency[f] {
                if free.get(e.neighbor) == Some(&0) && ring.len() < TRIAL_REACH {
                    free[e.neighbor] = usize::MAX;
                    ring.push(e.neighbor);
                }
            }
        }
        let (surface, seed) = explore(t, mesh, &free, &[], &bar, face, watch);
        for &f in &ring {
            free[f] = 0;
        }
        drop(free);
        grow_held(&seed, mesh, &surface, mesh.exact(), face, &bar, watch)
    };
    let area = |mesh: &Mesh, tris: &[usize]| -> f64 { watch.watched(tris).map(|&t| mesh.areas.get(t).copied().unwrap_or(0.0)).sum() };
    // the seeds' starting places: spread evenly over the facets (each the first facet from there on outside the trial
    // regions before), so they fall where most of the facets are, not on the few largest
    let n = mesh.count;
    let mut widened = 0;
    // the trial regions, kept from round to round: each its seed facet and its area at the tolerances now; the facets
    // any of them held, at any round
    let mut seeds: Vec<(usize, f64)> = Vec::new();
    let mut taken = vec![false; n];
    for round in 1..=settings.tol_rounds {
        // as many new trial regions as there are (TRIAL_SEEDS at first), at the tolerances now, each seeded outside
        // those before, from starting places spread evenly over the facets
        let count = seeds.len().max(TRIAL_SEEDS).min(n);
        let face = settings.face_tol();
        for k in 0..count {
            let start = k * n / count;
            let Some(t) = watch.indices(n).map(|k| (start + k) % n).find(|&t| !taken[t] && !mesh.degenerate[t]) else { break };
            let tris = trial(mesh, t, face);
            for &u in watch.watched(&tris) {
                taken[u] = true;
            }
            taken[t] = true;
            seeds.push((t, area(mesh, &tris)));
        }
        watch.check()?;
        if seeds.is_empty() {
            break;
        }
        // the same seeds at TRIAL_STEP x both tolerances
        let (was_rel, was_floor) = (mesh.on_rel, settings.face_floor);
        let rel = if point { (TRIAL_STEP * was_rel).min(super::measurements::MAX_TOL) } else { was_rel };
        mesh.on_rel = rel;
        settings.face_floor = was_floor.map(|f| TRIAL_STEP * f);
        let wide = settings.face_tol();
        let mut helped = 0;
        // each region's area at the wider tolerances, its area at the tolerances now once they are kept
        let mut wider: Vec<(usize, f64)> = Vec::with_capacity(seeds.len());
        for &(t, before) in watch.watched(&seeds) {
            let tris = trial(mesh, t, wide);
            for &u in watch.watched(&tris) {
                taken[u] = true;
            }
            let after = area(mesh, &tris);
            if after >= TRIAL_GAIN * before {
                helped += 1;
            }
            wider.push((t, after));
        }
        watch.check()?;
        let n = seeds.len();
        let stop = 2 * helped <= n || (rel <= was_rel && settings.face_floor == was_floor);
        if stop {
            mesh.on_rel = was_rel;
            settings.face_floor = was_floor;
        }
        let (tol, face) = (mesh.exact(), settings.face_tol());
        let verdict = if stop { "kept" } else { "widened" };
        watch.note(|| {
            format!(
                "tolerance game round {round}: {helped} of {n} trial regions hold {TRIAL_GAIN}x their area or more at {TRIAL_STEP}x; {verdict}: point {tol:.3e}, face {}",
                face_text(face)
            )
        });
        if stop {
            break;
        }
        widened += 1;
        seeds = wider;
    }
    watch.hold(Holder::Regions, 0)?;
    Ok(widened)
}

/// A face tolerance in words (the tolerance game's notes).
fn face_text(face: FaceTol) -> String {
    match face {
        FaceTol::Within(f) => format!("{f:.3e}"),
        FaceTol::ChordAtLeast(f) => format!("each chord's own sag, at least {f:.3e}"),
        FaceTol::Chord => "each chord's own sag".to_string(),
    }
}

/// The most facets first; ties by the first facet.
fn by_size(a: &Region, b: &Region) -> std::cmp::Ordering {
    b.support.len().cmp(&a.support.len()).then(a.support.first().cmp(&b.support.first()))
}

/// A region's bytes (see watch.rs, the ledger): the region and its facets.
fn region_bytes(v: &Region) -> usize {
    std::mem::size_of::<Region>() + v.support.len() * std::mem::size_of::<usize>()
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
fn overfill_rings(support: &[usize], mesh: &Mesh, s: &Surface, tol: f64, face_tol: FaceTol, watch: &Watch) -> Vec<usize> {
    let curved = s.kind().curved();
    let mut seen: HashSet<usize> = watch.watched(support).copied().collect();
    let mut ring: Vec<usize> = support.to_vec();
    let mut out: Vec<usize> = Vec::new();
    for _ in 0..OVERFILL_RINGS {
        let mut next = Vec::new();
        for &t in watch.watched(&ring) {
            for e in &mesh.adjacency[t] {
                let u = e.neighbor;
                if !seen.contains(&u) && !mesh.degenerate[u] && holds_face(u, mesh, s, tol, face_tol) && !(curved && size_crease(t, u, mesh)) {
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

/// The fill's state (Game::play): the regions, each facet's region, and the border, the best score first.
pub struct Fill {
    regions: Vec<Region>,
    owner: Vec<usize>,
    /// (score, when it was reached, the region, the facet): the best score first, then the one reached first (a
    /// face of equal scores fills in rings round its seed)
    border: std::collections::BinaryHeap<(u64, std::cmp::Reverse<u64>, usize, usize)>,
    /// how many facets have been put on the border
    reached: u64,
    /// each region's area and perimeter, for the compactness in the score (compact_score)
    outline: Vec<(f64, f64)>,
    face_tol: FaceTol,
    /// Whether the regions are fitted again as they change (Fill::refit): each region's facets now, and how many it had
    /// when last fitted; how many fits were kept.
    refits: bool,
    count: Vec<usize>,
    fitted_at: Vec<usize>,
    refitted: usize,
    /// Each region's facets, as they were given it (some taken by another since: Fill::facets keeps those it has).
    members: Vec<Vec<usize>>,
    /// The regions that gained or lost facets to claims since they were last fitted (Fill::settle).
    unsettled: std::collections::BTreeSet<usize>,
    /// Each facet's region it was last claimed from (Game::step_watched), usize::MAX when none: it never goes back.
    left: Vec<usize>,
    /// The regions a pass has yet to visit (Game::play), by their facets now: (count, the region, the lowest first
    /// among equals), kept as the counts change (Fill::set_count), so the largest is the last; and whether each is
    /// in it.
    queue: std::collections::BTreeSet<(usize, std::cmp::Reverse<usize>)>,
    queued: Vec<bool>,
}

impl Fill {
    fn new(mesh: &Mesh, face_tol: FaceTol) -> Fill {
        Fill {
            regions: Vec::new(),
            owner: vec![usize::MAX; mesh.count],
            border: std::collections::BinaryHeap::new(),
            reached: 0,
            outline: Vec::new(),
            face_tol,
            refits: false,
            count: Vec::new(),
            fitted_at: Vec::new(),
            refitted: 0,
            members: Vec::new(),
            unsettled: Default::default(),
            left: vec![usize::MAX; mesh.count],
            queue: Default::default(),
            queued: Vec::new(),
        }
    }

    /// Region `i` has `n` facets now: its count, and its place in the queue when queued.
    fn set_count(&mut self, i: usize, n: usize) {
        let Some(c) = self.count.get_mut(i) else { return };
        let was = std::mem::replace(c, n);
        if self.queued.get(i) == Some(&true) && was != n {
            self.queue.remove(&(was, std::cmp::Reverse(i)));
            if n > 0 {
                self.queue.insert((n, std::cmp::Reverse(i)));
            }
        }
    }

    /// Every region with facets queued for a pass to visit, the largest first ([`Fill::next_largest`]).
    fn queue_all(&mut self) {
        self.queue.clear();
        self.queued = self.count.iter().map(|&c| c > 0).collect();
        for (i, &c) in self.count.iter().enumerate() {
            if c > 0 {
                self.queue.insert((c, std::cmp::Reverse(i)));
            }
        }
    }

    /// The largest region queued, by its facets now (the lowest numbered among equals), taken off the queue; None once
    /// it is empty.
    fn next_largest(&mut self) -> Option<usize> {
        let (_, std::cmp::Reverse(i)) = self.queue.pop_last()?;
        if let Some(q) = self.queued.get_mut(i) {
            *q = false;
        }
        Some(i)
    }

    /// Region `v` joins the fill from `seed`: the facets of it no region has yet are its, the facets beside them on the
    /// border. Returns its number.
    fn add(&mut self, v: Region, seed: &[usize], fitted_on: usize, mesh: &Mesh, bar: &Barriers, watch: &Watch) -> usize {
        let i = self.regions.len();
        self.regions.push(v);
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
        self.queued.push(false);
        self.fitted_at.push(fitted_on.max(mine.len()).max(1));
        for &t in watch.watched(&mine) {
            self.reach(t, mesh, bar);
        }
        i
    }

    /// Region `j`'s facets (`theirs`) all go to region `i`, on `surface` (fitted on both) or its own (None): its region
    /// the two joined, the edges between them off the perimeter; `j` left with none. Then the facets beside a facet no
    /// region has reach again: those it took, or all of its with a new surface.
    #[allow(clippy::too_many_arguments)] // reason: the fill's own state, the two regions and what moves between them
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
        let (n, at) = (self.count.get(j).copied().unwrap_or(0), self.count.get(i).copied().unwrap_or(0));
        self.set_count(i, at + n);
        self.set_count(j, 0);
        let from = match (surface, self.regions.get_mut(i)) {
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

    /// Facets `tris` of region `i` given up: no region's, the region's outline shrunk round them, its surface as it
    /// was (it holds the rest); a region left with none takes no more (Fill::step).
    fn release(&mut self, i: usize, tris: &[usize], mesh: &Mesh, watch: &Watch) {
        for &t in watch.watched(tris) {
            if self.owner.get(t) != Some(&i) {
                continue;
            }
            if let Some(&o) = self.outline.get(i) {
                self.outline[i] = shrunk_outline(o, t, mesh, |n| self.owner.get(n) == Some(&i));
            }
            self.owner[t] = usize::MAX;
            let c = self.count.get(i).copied().unwrap_or(0);
            self.set_count(i, c.saturating_sub(1));
        }
        if self.count.get(i) == Some(&0)
            && let Some(o) = self.outline.get_mut(i)
        {
            *o = (0.0, 0.0);
        }
    }

    /// Each region that gained or lost facets to claims fitted again ([`Fill::refit`]), once.
    fn settle(&mut self, mesh: &Mesh, bar: &Barriers, watch: &Watch) {
        for i in std::mem::take(&mut self.unsettled) {
            if watch.stopped() {
                return;
            }
            self.refit(i, mesh, bar, watch);
        }
    }

    /// Region `i`'s facets now, sorted.
    fn facets(&self, i: usize, watch: &Watch) -> Vec<usize> {
        let Some(m) = self.members.get(i) else { return Vec::new() };
        let mut out: Vec<usize> = watch.watched(m).copied().filter(|&t| self.owner.get(t) == Some(&i)).collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Facet `t` (no region's, or another's) is region `i`'s now.
    fn give(&mut self, t: usize, i: usize) {
        if let Some(o) = self.owner.get_mut(t) {
            *o = i;
        }
        if let Some(m) = self.members.get_mut(i) {
            m.push(t);
        }
    }

    /// FITTED AGAIN. Region `i`'s kind fitted on all its facets now, kept when it holds every one of them (at the
    /// region's tolerance, facing along); then its facets beside a facet no region has reach again, so the facets the new
    /// surface holds join the border (it only grows).
    fn refit(&mut self, i: usize, mesh: &Mesh, bar: &Barriers, watch: &Watch) {
        if let Some(c) = self.count.get(i).copied() {
            self.fitted_at[i] = c.max(1);
        }
        let support = self.facets(i, watch);
        let Some(v) = self.regions.get(i) else { return };
        if support.len() < CURVED_SEED || watch.stopped() {
            return;
        }
        let Some(fit) = fit_region_as(v.surface.kind(), &support, mesh, watch) else { return };
        if !holds_all_faces(&fit.surface, &support, mesh, v.tol, self.face_tol, watch) {
            return;
        }
        self.regions[i].surface = fit.surface;
        self.refitted += 1;
        for &t in watch.watched(&support) {
            if mesh.adjacency[t].iter().any(|e| self.owner.get(e.neighbor) == Some(&usize::MAX)) {
                self.reach(t, mesh, bar);
            }
        }
    }

    /// The facets beside facet `t` (its region's) that its region's surface holds, onto the border.
    fn reach(&mut self, t: usize, mesh: &Mesh, bar: &Barriers) {
        let Some(&i) = self.owner.get(t) else { return };
        let Some(v) = self.regions.get(i) else { return };
        let Some(&outline) = self.outline.get(i) else { return };
        let curved = v.surface.kind().curved();
        for (k, e) in mesh.adjacency[t].iter().enumerate() {
            let u = e.neighbor;
            if self.owner.get(u) == Some(&usize::MAX)
                && !bar.blocks(t, k)
                && !mesh.degenerate[u]
                && holds_face(u, mesh, &v.surface, v.tol, self.face_tol)
                && !(curved && size_crease(t, u, mesh))
            {
                let (area, perimeter) = grown_outline(outline, u, mesh, |n| self.owner.get(n) == Some(&i));
                let score = join_score(e.angle, t, u, mesh) * compact_score(area, perimeter);
                self.border.push((score.max(0.0).to_bits(), std::cmp::Reverse(self.reached), i, u));
                self.reached += 1;
            }
        }
    }

    /// Facet `u` goes to region `i` whoever has it (the overfill), and the facets beside it it holds join the border.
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
        let c = self.count.get(i).copied().unwrap_or(0);
        self.set_count(i, c + 1);
        if let Some(&c) = self.count.get(was) {
            self.set_count(was, c.saturating_sub(1));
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

    /// The best-scored facet on the border no region has yet goes to the region that reached it: (the facet, the region).
    /// None once the border is empty.
    /// With refits, the region fitted again each time its facets double.
    fn step(&mut self, mesh: &Mesh, bar: &Barriers, watch: &Watch) -> Option<(usize, usize)> {
        while let Some((_, _, i, u)) = self.border.pop() {
            // a facet taken by then, or a region merged into another (none of its own left)
            if self.owner.get(u) != Some(&usize::MAX) || (self.refits && self.count.get(i) == Some(&0)) {
                continue;
            }
            if let Some(&o) = self.outline.get(i) {
                self.outline[i] = grown_outline(o, u, mesh, |n| self.owner.get(n) == Some(&i));
            }
            self.give(u, i);
            let c = self.count.get(i).copied().unwrap_or(0);
            self.set_count(i, c + 1);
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
            + (self.owner.len() + self.left.len()) * std::mem::size_of::<usize>()
            + self.members.iter().map(|m| m.len() * std::mem::size_of::<usize>()).sum::<usize>()
            + (self.queue.len() + self.queued.len()) * 2 * std::mem::size_of::<usize>()
    }

    /// The regions, each on the facets it filled (sorted), in the order they joined.
    fn into_regions(self, mesh: &Mesh, watch: &Watch) -> Vec<Region> {
        let mut on: Vec<Vec<usize>> = vec![Vec::new(); self.regions.len()];
        for t in watch.indices(mesh.count) {
            if let Some(list) = self.owner.get(t).and_then(|&o| on.get_mut(o)) {
                list.push(t);
            }
        }
        watch.watched(self.regions.into_iter().zip(on)).map(|(v, support)| Region { support, ..v }).collect()
    }
}

/// A painting's outlines and deviation (Game::score).
struct Score {
    perimeter: f64,
    rms: f64,
    worst: f64,
    /// The facets' face distances (measurements::face_distance: the farthest of each one's corners and edge midpoints)
    /// from their regions' surfaces: the RMS, by area, and the worst.
    face_rms: f64,
    face_worst: f64,
}

impl Score {
    fn say(&self, mesh: &Mesh) -> String {
        let tol = mesh.exact().max(f64::MIN_POSITIVE);
        format!(
            "perimeter {:.6}, rms {:.3}x the tolerance, worst {:.2}x, face distance rms {:.3}x, worst {:.2}x",
            self.perimeter,
            self.rms / tol,
            self.worst / tol,
            self.face_rms / tol,
            self.face_worst / tol
        )
    }
}

/// `now` against `was`, in percent.
fn change(now: f64, was: f64) -> f64 {
    if was > 0.0 { 100.0 * (now - was) / was } else { 0.0 }
}

/// THE GAME: the regions' seeding, fill and reclaiming passes ([`Game::play`]), within the walls (every scaffold plane
/// as going on without end, the loop planes' loops): each facet no region has seeds a region by exploring
/// ([`Game::seed`]), the regions fill one facet at a time ([`Game::step_watched`]), and each region overfills in turn
/// ([`Game::overfill`]).
struct Game {
    axes: Vec<Axis>,
    bar: Barriers,
    fill: Fill,
    /// Facets an overfill claims, each for its region, the nearest ring first (taken before the fill goes on).
    claims: std::collections::VecDeque<(usize, usize)>,
    /// The claims made for compactness (Game::compacts); the facets claimed this overfill.
    compacted: usize,
    moved: HashSet<usize>,
    /// How many groups merged whole into another (Game::merge_neighbours).
    merged: usize,
    /// how many regions the passes' removal fitted as another kind (Game::better_kind)
    retyped: usize,
    /// How many facets the last seed was picked on.
    explored: usize,
    /// The regions that did not merge into a region (Game::merge_neighbours): (it, the neighbour), the neighbour's size and
    /// this region's kind then.
    unmerged: HashMap<(usize, usize), (usize, Kind)>,
    /// Each region no simpler kind held (Game::simplify_kinds), with its facet count then: tried again only once it
    /// has changed.
    unsimplified: HashMap<usize, usize>,
}

impl Game {
    /// A game on `mesh` with `axes` and its walls `bar`, facets' edges' midpoints within what `face_tol` allows of
    /// their surface (measurements::lies_along).
    fn playing(mesh: &Mesh, axes: Vec<Axis>, bar: Barriers, face_tol: FaceTol) -> Game {
        Game {
            axes,
            bar,
            fill: Fill { refits: true, ..Fill::new(mesh, face_tol) },
            claims: Default::default(),
            compacted: 0,
            moved: HashSet::new(),
            merged: 0,
            retyped: 0,
            explored: 0,
            unmerged: HashMap::new(),
            unsimplified: HashMap::new(),
        }
    }

    /// A region seeded at facet `t` (one no region has), its kind found by exploring ([`explore`]): the region grown
    /// from it, best-joined first, with no surface yet; at each size every kind fitted on it, alive while it holds all
    /// of it; at the last size any kind is alive, the simplest of those. Then (the rewind: the exploring took nothing)
    /// the region on the surface fitted on the facets it was picked on, its tolerance a little over their farthest
    /// corner (at most SHORT_REACH x the mesh's), and the fill starts again from `t` alone, knowing its surface. Returns its number, None when `t` is taken.
    fn seed(&mut self, mesh: &Mesh, t: usize, watch: &Watch) -> Option<usize> {
        if self.fill.owner.get(t) != Some(&usize::MAX) || mesh.degenerate.get(t) != Some(&false) {
            return None;
        }
        let tol = mesh.exact();
        let (surface, seed) = explore(t, mesh, &self.fill.owner, &self.axes, &self.bar, self.fill.face_tol, watch);
        self.explored = seed.len();
        let far = watch.watched(&seed).map(|&u| corner_dist(u, mesh, &surface)).fold(0.0, f64::max);
        let start = (WIDEN_MARGIN * far).clamp(tol, SHORT_REACH * tol);
        // the surface as explored, not grown nor fitted again before the fill (grown over all it held, past any
        // crease, and fitted again there, a cone would bend onto the cylinder beside it): the fill refits it on the
        // facets it takes
        let own = start;
        let v = Region { surface, support: Vec::new(), tol: own, kept: false };
        // the rewind: the fill starts again from the facet clicked alone, knowing its surface (fitted again as its
        // facets double past those it was picked on)
        Some(self.fill.add(v, &[t], seed.len(), mesh, &self.bar, watch))
    }

    /// [`Game::step`], asking `watch`.
    ///
    /// A facet both regions' surfaces hold moves to the one it lies closer to by its face distance by more than
    /// CLAIM_MARGIN of the tolerance, never to one it lies farther from by more; the reverse is then farther, so never
    /// made.
    fn step_watched(&mut self, mesh: &Mesh, watch: &Watch) -> Option<(usize, usize)> {
        while let Some((u, i)) = self.claims.pop_front() {
            if watch.ticks(1) {
                return None;
            }
            // ONE WAY. A facet no region has, this region's surface holding it; or another region's: where its own
            // surface no longer holds it and it lies closer to this one; where both hold it and it lies clearly closer
            // to this one by its face distance; or where both hold it, it lies about as close to either, this one within
            // the mesh's tolerance, and the two outlines get more compact (compacts: the outline outranks how close each surface lies, within tolerance). The reverse of a move is so
            // refused (its outlines less compact, or a facet its claimer does not hold), and a facet never goes back to
            // the region it was claimed from; each facet once an overfill, so the claims end
            let j = self.fill.owner.get(u).copied().unwrap_or(usize::MAX);
            if j == i || !self.moved.insert(u) || self.fill.left.get(u) == Some(&i) {
                continue;
            }
            let face_tol = self.fill.face_tol;
            let Some(a) = self.fill.regions.get(i) else { continue };
            if !holds_face(u, mesh, &a.surface, a.tol, face_tol) {
                continue;
            }
            if let Some(b) = self.fill.regions.get(j) {
                // its own surface no longer holding it: onto this one only if it lies closer to it
                if !holds_face(u, mesh, &b.surface, b.tol, face_tol) {
                    if corner_dist(u, mesh, &a.surface) >= corner_dist(u, mesh, &b.surface) {
                        continue;
                    }
                } else {
                    // both holding it: by its face distance (its edges' midpoints too: a facet with its corners on a
                    // rim lies off the curve between them), onto this one where it lies clearly closer to it; never
                    // where clearly farther; about as close (the mesh's rounding), for compactness alone, only onto a
                    // surface within the mesh's tolerance of it (a region's own may be wider): the outline bought with
                    // no deviation past the one asked for
                    let (fa, fb) = (face_distance(u, mesh, &a.surface), face_distance(u, mesh, &b.surface));
                    let margin = CLAIM_MARGIN * mesh.exact();
                    if fa > fb + margin {
                        continue;
                    }
                    if fa + margin >= fb {
                        if !holds_face(u, mesh, &a.surface, mesh.exact(), face_tol) || !self.compacts(u, i, j, mesh) {
                            continue;
                        }
                        self.compacted += 1;
                    }
                }
            }
            if j != usize::MAX
                && let Some(l) = self.fill.left.get_mut(u)
            {
                *l = j;
            }
            self.fill.claim(u, i, mesh, &self.bar);
            // and on: each neighbour of it another region has that this region's surface holds (decided as it comes up)
            if let Some(a) = self.fill.regions.get(i) {
                let curved = a.surface.kind().curved();
                for e in &mesh.adjacency[u] {
                    let n = e.neighbor;
                    if self.fill.owner.get(n).is_some_and(|&j| j != i && j != usize::MAX)
                        && !self.moved.contains(&n)
                        && !mesh.degenerate[n]
                        && holds_face(n, mesh, &a.surface, a.tol, self.fill.face_tol)
                        && !(curved && size_crease(u, n, mesh))
                    {
                        self.claims.push_back((n, i));
                    }
                }
            }
            return Some((u, i));
        }
        // the claims settled: the regions they moved facets between fitted again, then the fill goes on
        if !self.fill.unsettled.is_empty() {
            self.fill.settle(mesh, &self.bar, watch);
        }
        self.fill.step(mesh, &self.bar, watch)
    }

    /// The game played with no hand on it, as the painting seeds its regions ([`painted_on`]): the regions it was given
    /// fill first; then each facet of `order` no region has seeds a region ([`Game::seed`]: explored, the fill started
    /// again from it alone, knowing its kind) and the regions fill until none can go on; past `budget` facets explored
    /// in all, a facet seeds its own plane instead: the first pass. Then, up to `passes` in all, passes reclaiming:
    /// first the facets past the face tolerance given up by their regions ([`Game::remove_unheld`]), then each region in
    /// turn overfills ([`Game::overfill`]: its neighbours merged whole where one fit holds both, then facets claimed past
    /// it, another region's or none's, while its surface holds them) and the fill goes on, and last the facets left
    /// unpainted seeded and filled as in the first pass ([`Game::seed_unpainted`]); while a pass makes the outlines
    /// shorter, the deviation or the face distances lower (Game::score; each pass told to the watch's debug). Returns
    /// the facets explored.
    #[allow(clippy::too_many_arguments)] // reason: the game, the facets in order, the budget, the passes and whether the first is played
    fn play(&mut self, mesh: &Mesh, order: &[usize], budget: f64, passes: usize, first: bool, watch: &Watch) -> usize {
        let mut work = 0usize;
        let mut charge = watch.charge("the game's fill");
        // the first pass (the fill, exploring each facet left), unless the regions come from the first stage
        if first {
            self.run(mesh, &mut charge, watch);
            self.simplify_kinds(mesh, 1, watch);
            self.release_unsupported(mesh, 1, watch);
            self.seed_unpainted(mesh, order, budget, &mut work, &mut charge, true, watch);
        }
        // the passes: the first, the fill above; then, up to `passes` in all, reclaiming each region's neighbours (each
        // region in turn overfilling, then the fill), while one makes the outlines shorter, the deviation or the face
        // distances lower
        let mut was = self.score(mesh, watch);
        let pass_one = if first { "regions pass 1 (the fill)" } else { "regions from the first stage" };
        watch.note(|| format!("{pass_one}: {} regions; {}", self.fill.count.iter().filter(|&&c| c > 0).count(), was.say(mesh)));
        for pass in 2..=passes {
            let (merged, compacted, refitted) = (self.merged, self.compacted, self.fill.refitted);
            // first, the facets past the face tolerance given up by their regions, open to the claims
            let retyped = self.retyped;
            let (removed, emptied) = self.remove_unheld(mesh, pass, watch);
            let taken: usize = self.fill.count.iter().sum();
            let mut moved = 0usize;
            // the largest region first, by its facets as they are when its turn comes (merges and claims change them
            // as the pass goes): it takes in the smaller ones beside it before they claim from it
            self.fill.queue_all();
            while let Some(i) = self.fill.next_largest() {
                if watch.ticks(1) {
                    break;
                }
                let Some(&t) = self.fill.facets(i, watch).first() else { continue };
                self.overfill(mesh, t, watch);
                moved += self.claims.len();
                self.run(mesh, &mut charge, watch);
            }
            // last, the regions left too small for their kind given up, and the facets no region took seeded as in the
            // first pass, and filled
            self.simplify_kinds(mesh, pass, watch);
            self.release_unsupported(mesh, pass, watch);
            let regions_before = self.fill.regions.len();
            self.seed_unpainted(mesh, order, budget, &mut work, &mut charge, false, watch);
            if !watch.stopped() {
                for i in regions_before..self.fill.regions.len() {
                    watch.note(|| format!("pass {pass} seeded region {i}: {}", self.region_says(i, mesh, watch)));
                }
            }
            let seeded = self.fill.regions.len() - regions_before;
            if watch.stopped() {
                break;
            }
            let now = self.score(mesh, watch);
            // a pass that painted facets none had is no worse for scoring over more of the mesh: the next pass merges
            // what it seeded
            let painted_more = self.fill.count.iter().sum::<usize>() > taken;
            let better = painted_more || now.perimeter < was.perimeter || now.rms < was.rms || now.face_rms < was.face_rms;
            watch.note(|| {
                format!(
                    "regions pass {pass} (reclaiming): {} regions, {} retyped, {} facets removed ({} regions emptied), {} seeded, {} merged, {} facets to claim, {} for compactness, {} refits, {} facets more filled; {} (perimeter {:+.2}%, rms {:+.2}%, face distance rms {:+.2}%){}",
                    self.fill.count.iter().filter(|&&c| c > 0).count(),
                    self.retyped - retyped,
                    removed,
                    emptied,
                    seeded,
                    self.merged - merged,
                    moved,
                    self.compacted - compacted,
                    self.fill.refitted - refitted,
                    self.fill.count.iter().sum::<usize>().saturating_sub(taken),
                    now.say(mesh),
                    change(now.perimeter, was.perimeter),
                    change(now.rms, was.rms),
                    change(now.face_rms, was.face_rms),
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

    /// SEEDED. Each facet of `order` no region has seeds a region ([`Game::seed`]: explored, the fill started again
    /// from it alone, knowing its kind), past `budget` facets explored in all (`work`) its own plane instead, and the
    /// regions fill until none can go on: the first pass over the whole mesh, and the end of each reclaiming pass over
    /// the facets it left unpainted (`progress`: the first, told to the watch).
    #[allow(clippy::too_many_arguments)] // reason: the game, the facets in order, the budget and the work done, the fill's ledger entry
    fn seed_unpainted(
        &mut self,
        mesh: &Mesh,
        order: &[usize],
        budget: f64,
        work: &mut usize,
        charge: &mut super::watch::Charge,
        progress: bool,
        watch: &Watch,
    ) {
        for (k, &t) in watch.watched(order.iter().enumerate()) {
            if progress && k % WATCH_EVERY == 0 {
                watch.progress(Stage::Painting, k, order.len());
            }
            if self.fill.owner.get(t) != Some(&usize::MAX) || mesh.degenerate.get(t) != Some(&false) {
                continue;
            }
            if (*work as f64) < budget {
                let seeded = self.seed(mesh, t, watch);
                *work += self.explored;
                if !progress && let Some(i) = seeded {
                    let explored = self.explored;
                    watch.note(|| {
                        let Some(v) = self.fill.regions.get(i) else { return String::new() };
                        format!(
                            "  explored from facet {t}: typed {} on {explored} facets, its tolerance {:.2}x the mesh's; the fill starts again from the facet alone",
                            v.surface.kind().name(),
                            v.tol / mesh.exact().max(f64::MIN_POSITIVE)
                        )
                    });
                }
            } else {
                let tol = mesh.exact();
                let surface = Surface::Plane { origin: mesh.centroids[t], normal: mesh.normals[t] };
                let v = Region { surface, support: Vec::new(), tol, kept: false };
                self.fill.add(v, &[t], 1, mesh, &self.bar, watch);
            }
            self.run(mesh, charge, watch);
        }
    }

    /// Each region with a facet past its tolerance by face distance (its chords' sag) on a simpler kind where one holds
    /// every facet it has (within its tolerance, by face distance too) and lies closer to them by the farthest face
    /// distance: claims leave a region with fewer facets than it was read
    /// on, and those may be flat or round however the whole was. The simplest such kind (fit_region_as: none on too few
    /// inner vertices). Returns how many were retyped.
    fn simplify_kinds(&mut self, mesh: &Mesh, pass: usize, watch: &Watch) -> usize {
        let face_tol = self.fill.face_tol;
        let mut retyped = 0;
        for i in watch.indices(self.fill.regions.len()) {
            if self.fill.count.get(i).is_none_or(|&c| c == 0) {
                continue;
            }
            let Some(v) = self.fill.regions.get(i) else { continue };
            let (surface, tol) = (v.surface, v.tol);
            let kind = surface.kind();
            let count = self.fill.count.get(i).copied().unwrap_or(0);
            if kind == Kind::Plane || self.unsimplified.get(&i) == Some(&count) {
                continue;
            }
            let mine = self.fill.facets(i, watch);
            let farthest = |s: &Surface| watch.watched(&mine).map(|&t| face_distance(t, mesh, s)).fold(0.0, f64::max);
            let now = farthest(&surface);
            // within its tolerance everywhere: no simpler kind lies much closer
            if now <= tol {
                self.unsimplified.insert(i, count);
                continue;
            }
            let simpler = KINDS.into_iter().filter(|k| k.rank() < kind.rank()).find_map(|k| {
                let fit = fit_region_as(k, &mine, mesh, watch)?;
                (super::scaffold::surface_plausible(&fit.surface, mesh)
                    && holds_all_faces(&fit.surface, &mine, mesh, tol, face_tol, watch)
                    && farthest(&fit.surface) < now)
                    .then_some(fit.surface)
            });
            let Some(s) = simpler else {
                self.unsimplified.insert(i, count);
                continue;
            };
            watch.note(|| {
                format!(
                    "pass {pass} retypes region {i} from {} to {} on its {} facets: a simpler kind holds them",
                    kind.name(),
                    s.kind().name(),
                    mine.len()
                )
            });
            if let Some(r) = self.fill.regions.get_mut(i) {
                r.surface = s;
            }
            retyped += 1;
        }
        self.retyped += retyped;
        retyped
    }

    /// Each connected part of a region (each becomes a group of its own) with fewer vertices inside it (each a corner of 3
    /// or more of its facets) than its kind needs (inner_corners), or whose profile circle is not seen in them
    /// (profile_seen), given up, its facets unpainted: claims took the facets it was read on, and a surface of that kind
    /// is no longer seen in the rest.
    fn release_unsupported(&mut self, mesh: &Mesh, pass: usize, watch: &Watch) {
        for i in watch.indices(self.fill.regions.len()) {
            if self.fill.count.get(i).is_none_or(|&c| c == 0) {
                continue;
            }
            let Some(surface) = self.fill.regions.get(i).map(|v| v.surface) else { continue };
            let kind = surface.kind();
            if kind == Kind::Plane {
                continue;
            }
            // each connected part on its own: each becomes a group of its own (parts_painted)
            let mine = self.fill.facets(i, watch);
            for part in mesh.parts(&mine, watch) {
                if mesh.shared_corners(&part, inner_corners(kind), watch) && profile_seen(&surface, &part, mesh, watch) {
                    continue;
                }
                watch.note(|| {
                    format!(
                        "pass {pass} gives up {} of region {i}'s facets: a {} part too few inner vertices or profile points for it",
                        part.len(),
                        kind.name()
                    )
                });
                self.fill.release(i, &part, mesh, watch);
            }
        }
    }

    /// REMOVED. Each region's facets whose edges' midpoints lie farther from its surface than the face tolerance
    /// allows past the region's own (Settings::face_tol, measurements::lies_along; the corners not judged), as the fill's refits, merges and claims left them, given up: no region's, the region keeping the
    /// rest on its surface. The facets beside them reach their regions' borders again, so those regions take the
    /// facets their surfaces hold (within their own limits), and the claims and the seeding at the pass's end the
    /// rest. Returns the facets freed and the regions left with none.
    fn remove_unheld(&mut self, mesh: &Mesh, pass: usize, watch: &Watch) -> (usize, usize) {
        let (mut freed, mut emptied) = (Vec::new(), 0usize);
        for i in watch.indices(self.fill.regions.len()) {
            if self.fill.count.get(i).is_none_or(|&c| c == 0) {
                continue;
            }
            let Some(v) = self.fill.regions.get(i) else { continue };
            let (surface, tol) = (v.surface, v.tol);
            let mine = self.fill.facets(i, watch);
            let mut far: Vec<usize> = watch.watched(&mine).copied().filter(|&t| !lies_along(t, mesh, &surface, tol, self.fill.face_tol)).collect();
            if far.is_empty() {
                continue;
            }
            // another kind fitted on all of them that holds more (retyped): the region on it, giving up only the
            // facets it does not hold
            if let Some((s, unheld)) = self.better_kind(i, &mine, far.len(), mesh, watch) {
                watch.note(|| {
                    format!(
                        "pass {pass} retypes region {i} from {} to {}: {} facets past the face tolerance, {} not held after",
                        surface.kind().name(),
                        s.kind().name(),
                        far.len(),
                        unheld.len()
                    )
                });
                if let Some(r) = self.fill.regions.get_mut(i) {
                    r.surface = s;
                }
                self.retyped += 1;
                far = unheld;
                if far.is_empty() {
                    continue;
                }
            }
            watch.note(|| {
                format!(
                    "pass {pass} removes {} of region {i}'s facets, their edges' midpoints past the face tolerance: {}",
                    far.len(),
                    self.region_says(i, mesh, watch)
                )
            });
            self.fill.release(i, &far, mesh, watch);
            if self.fill.count.get(i) == Some(&0) {
                emptied += 1;
            }
            freed.extend(far);
        }
        for &t in watch.watched(&freed) {
            for e in &mesh.adjacency[t] {
                if self.fill.owner.get(e.neighbor).is_some_and(|&o| o != usize::MAX) {
                    self.fill.reach(e.neighbor, mesh, &self.bar);
                }
            }
        }
        (freed.len(), emptied)
    }

    /// RETYPED. Region `i` (its facets `mine`, `far` of them past the face tolerance on its surface) fitted on all of
    /// them as each other kind: the one holding the most of them (the simplest of equals), when it holds more than its
    /// surface keeps (each facet within the region's tolerance at its corners and the face tolerance at its edges'
    /// midpoints: holds_face), of a plausible size. Returns the surface and the facets it does not hold.
    fn better_kind(&self, i: usize, mine: &[usize], far: usize, mesh: &Mesh, watch: &Watch) -> Option<(Surface, Vec<usize>)> {
        let v = self.fill.regions.get(i)?;
        let face_tol = self.fill.face_tol;
        let mut best: Option<(Surface, Vec<usize>)> = None;
        for kind in KINDS {
            if kind == v.surface.kind() || watch.stopped() {
                continue;
            }
            let Some(fit) = fit_region_as(kind, mine, mesh, watch) else { continue };
            if !super::scaffold::surface_plausible(&fit.surface, mesh) {
                continue;
            }
            let unheld: Vec<usize> = watch.watched(mine).copied().filter(|&t| !holds_face(t, mesh, &fit.surface, v.tol, face_tol)).collect();
            if unheld.len() < best.as_ref().map_or(far, |b| b.1.len()) {
                best = Some((fit.surface, unheld));
            }
        }
        best
    }

    /// Region `i` told (the passes' debug): its kind, facets, own tolerance, its facets' deviation and face distance
    /// (RMS by area, worst, x its tolerance), its outline's compactness (compact_score), the area share of its facets
    /// its surface holds (holds_face), and a score: the compactness times the share held times how far the face
    /// distance's RMS stays within the tolerance (1 - rms / tol, at least 0).
    fn region_says(&self, i: usize, mesh: &Mesh, watch: &Watch) -> String {
        let Some(v) = self.fill.regions.get(i) else { return String::new() };
        let mine = self.fill.facets(i, watch);
        let tol = v.tol.max(f64::MIN_POSITIVE);
        let (mut area, mut held, mut sq, mut fsq, mut worst, mut fworst) = (0.0, 0.0, 0.0, 0.0, 0.0f64, 0.0f64);
        for &t in watch.watched(&mine) {
            let a = mesh.areas[t];
            let (c, f) = (corner_dist(t, mesh, &v.surface), face_distance(t, mesh, &v.surface));
            area += a;
            sq += a * c * c;
            fsq += a * f * f;
            worst = worst.max(c);
            fworst = fworst.max(f);
            if holds_face(t, mesh, &v.surface, v.tol, self.fill.face_tol) {
                held += a;
            }
        }
        let area = area.max(f64::MIN_POSITIVE);
        let (rms, frms, share) = ((sq / area).sqrt(), (fsq / area).sqrt(), held / area);
        let (oa, op) = self.fill.outline.get(i).copied().unwrap_or((0.0, 0.0));
        let compact = compact_score(oa, op);
        let score = compact * share * (1.0 - frms / tol).max(0.0);
        format!(
            "{} on {} facets, tolerance {:.2}x the mesh's; deviation rms {:.2}x, worst {:.2}x; face distance rms {:.2}x, worst {:.2}x; held {:.1}%; perimeter {:.3}, compactness {:.3}; score {:.3}",
            v.surface.kind().name(),
            mine.len(),
            v.tol / mesh.exact().max(f64::MIN_POSITIVE),
            rms / tol,
            worst / tol,
            frms / tol,
            fworst / tol,
            100.0 * share,
            op,
            compact,
            score
        )
    }

    /// The painting as the fill has it: the outlines' length (each edge between two regions, or a region and a facet
    /// none has, once), the facets' deviation from their regions' surfaces (each facet's farthest corner: the RMS, by
    /// area, and the worst), and their face distances from them (the RMS, by area, and the worst).
    fn score(&self, mesh: &Mesh, watch: &Watch) -> Score {
        let (mut sq, mut area, mut worst) = (0.0, 0.0, 0.0f64);
        let (mut face_sq, mut face_worst) = (0.0, 0.0f64);
        let perimeter = owners_perimeter(mesh, &self.fill.owner, watch);
        for t in watch.indices(mesh.count) {
            let o = self.fill.owner[t];
            if let Some(v) = self.fill.regions.get(o) {
                let d = corner_dist(t, mesh, &v.surface);
                sq += mesh.areas[t] * d * d;
                area += mesh.areas[t];
                worst = worst.max(d);
                let f = face_distance(t, mesh, &v.surface);
                face_sq += mesh.areas[t] * f * f;
                face_worst = face_worst.max(f);
            }
        }
        let rms = |sq: f64| if area > 0.0 { (sq / area).sqrt() } else { 0.0 };
        Score { perimeter, rms: rms(sq), worst, face_rms: rms(face_sq), face_worst }
    }

    /// The fill (and an overfill's claims) run until no region can go on, the fill's arrays in the ledger.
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

    /// MERGED WHOLE. Each group beside region `i` and no larger, near one surface with it (either's surface reaching
    /// every facet of the other, or two planes at a slight bend), fitted with it as one as every kind: of the fits that
    /// hold every facet of both within the mesh's tolerance (facing along), the simplest is kept, unless a more complex
    /// one is MERGE_DEVIATION_GAIN times closer (its worst corner; none tried past a fit within MERGE_NOISE of the
    /// tolerance), and the group joins `i` on it; if none holds, the group stays. Tried again until no neighbour
    /// merges.
    fn merge_neighbours(&mut self, i: usize, mesh: &Mesh, watch: &Watch) {
        let tol = mesh.exact();
        let face_tol = self.fill.face_tol;
        let mut mine = self.fill.facets(i, watch);
        // the facets to look round for neighbours: all of this region's at first, then those each sweep merged
        let mut fresh = mine.clone();
        while !fresh.is_empty() && !watch.stopped() {
            let mut next: Vec<usize> = watch
                .watched(&fresh)
                .flat_map(|&t| mesh.adjacency[t].iter().map(|e| e.neighbor))
                .filter_map(|n| self.fill.owner.get(n).copied().filter(|&j| j != i && j != usize::MAX))
                .collect();
            next.sort_unstable();
            next.dedup();
            // a neighbour that did not merge is tried again only once it or this region's kind has changed since: this
            // region growing on one surface does not help (no surface holds the two once none held them with less of
            // this one), a new kind may (two planes merged as a cylinder hold the next strip)
            let kind = self.fill.regions.get(i).map(|v| v.surface.kind());
            next.retain(|&j| self.unmerged.get(&(i, j)).map(|&(n, k)| (n, k)) != self.fill.count.get(j).copied().zip(kind));
            // and only a neighbour no larger than this region: a larger one takes this one in on its own turn
            fresh.clear();
            for &j in watch.watched(&next) {
                if self.fill.count.get(j) > self.fill.count.get(i) {
                    continue;
                }
                let (Some(va), Some(vb)) = (self.fill.regions.get(i), self.fill.regions.get(j)) else { continue };
                let a = va.surface.kind();
                let theirs = self.fill.facets(j, watch);
                // fitted as one only where they are already near one surface: either's surface reaching every facet of
                // the other (SHORT_REACH x the tolerance, facing along), or two planes at a slight bend (strips of one
                // curved face, finely faceted: each held by a plane, the curve showing only across both). Farther, a
                // fit of both is a flexible kind spanning two faces (a torus over a plane and the fillet beside it)
                let reaches = |s: &Surface, set: &[usize]| {
                    watch.watched(set).all(|&t| corner_dist(t, mesh, s) <= SHORT_REACH * tol && lies_along(t, mesh, s, SHORT_REACH * tol, face_tol))
                };
                let strips = matches!((va.surface, vb.surface), (Surface::Plane { normal: na, .. }, Surface::Plane { normal: nb, .. })
                    if dot(na, nb) >= STRIP_BEND_MAX.to_radians().cos());
                let near = strips || reaches(&va.surface, &theirs) || reaches(&vb.surface, &mine);
                // the two as one, fitted as every kind; of the fits holding every facet of both, the simplest, unless
                // a more complex one is at least MERGE_DEVIATION_GAIN times closer (its worst corner); none: no merge
                // this region's own surface already holding every facet of the neighbour within the mesh's tolerance
                // (facing along): it takes them on it, not fitted again (the fill refits it as it grows)
                if near && holds_all_faces(&va.surface, &theirs, mesh, tol, face_tol, watch) {
                    self.fill.merge(j, i, None, &theirs, mesh, &self.bar, watch);
                    self.merged += 1;
                    mine.extend_from_slice(&theirs);
                    fresh.extend_from_slice(&theirs);
                    if watch.stopped() {
                        return;
                    }
                    continue;
                }
                let both: Vec<usize> = if near { mine.iter().chain(&theirs).copied().collect() } else { Vec::new() };
                let surface = if near { merged_fit(&both, mesh, face_tol, watch) } else { None };
                let Some(surface) = surface else {
                    let at = self.fill.count.get(j).copied().unwrap_or(0);
                    self.unmerged.insert((i, j), (at, a));
                    continue;
                };
                self.fill.merge(j, i, Some(surface), &theirs, mesh, &self.bar, watch);
                self.merged += 1;
                mine.extend_from_slice(&theirs);
                if self.fill.regions.get(i).is_some_and(|v| v.surface.kind() != a) {
                    // a new kind: every neighbour round the whole region is tried again on it in the next sweep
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

    /// Whether facet `u` going from region `j` to region `i` makes the two more compact: the sum of their perimeters
    /// over their areas (outline_ratio) goes down.
    fn compacts(&self, u: usize, i: usize, j: usize, mesh: &Mesh) -> bool {
        let (Some(&oi), Some(&oj)) = (self.fill.outline.get(i), self.fill.outline.get(j)) else { return false };
        let ni = grown_outline(oi, u, mesh, |n| self.fill.owner.get(n) == Some(&i));
        let nj = shrunk_outline(oj, u, mesh, |n| self.fill.owner.get(n) == Some(&j));
        outline_ratio(ni) + outline_ratio(nj) < outline_ratio(oi) + outline_ratio(oj)
    }

    /// The overfill of facet `t`'s region: first each group beside it merged whole where one fit holds both within the
    /// tolerance ([`Game::merge_neighbours`]); then OVERFILL_RINGS rings of facets past where it stopped, walls or not, every
    /// one its surface holds (overfill_rings), claimed a step each ([`Game::step_watched`], one way): one no region has,
    /// or another region's its own surface no longer holds, or that makes the two outlines more compact; from each, the
    /// region fills on, and claims on into the other regions' facets beside it, until none is left (the equilibrium). Returns how many facets it will claim, None when no region has `t`.
    fn overfill(&mut self, mesh: &Mesh, t: usize, watch: &Watch) -> Option<usize> {
        let i = *self.fill.owner.get(t).filter(|&&i| i != usize::MAX)?;
        self.merge_neighbours(i, mesh, watch);
        let support = self.fill.facets(i, watch);
        let v = self.fill.regions.get(i)?;
        let more = overfill_rings(&support, mesh, &v.surface, v.tol, self.fill.face_tol, watch);
        let n = more.len();
        self.moved.clear();
        self.claims.extend(more.into_iter().map(|u| (u, i)));
        Some(n)
    }
}

/// Two regions merged are fitted as every kind: a more complex kind is taken over a simpler one that holds both only
/// when its worst corner is at least this many times closer (see `merge_neighbours`).
const MERGE_DEVIATION_GAIN: f64 = 1.2;
/// A merge's fit whose worst corner is within this fraction of the tolerance is as close as the facets show: no more
/// complex kind is tried after it.
const MERGE_NOISE: f64 = 0.3;
/// Two plane regions side by side are fitted together when their planes bend apart by no more than this (degrees): a
/// curved face faceted finely enough for a plane to hold a few strips of it (see `merge_neighbours`).
const STRIP_BEND_MAX: f64 = 20.0;

/// The most facets exploring grows over while no kind is alive yet (see [`explore`]).
const EXPLORE_BLIND: usize = 96;
/// Exploring grows on blind only while some kind's fit comes within this many times the reach (SHORT_REACH x the
/// tolerance) of every corner at the first size: farther, the facets are no one surface's however many more join
/// (several faces meeting at slight bends), and the region falls back to a plane on fewer (see [`explore`]).
const BLIND_NEAR: f64 = 4.0;
/// Exploring grows on blind only while the nearest fit comes no more than this many times farther from the farthest
/// corner than at the size before: farther, the region has grown off whatever surface it began on (see [`explore`]).
const BLIND_DRIFT: f64 = 2.0;

/// EXPLORING. From facet `t`, a region grown with no surface yet: the best-joined facet on its border first
/// ([`join_score`]), across no wall, no edge bending more than BEND_MAX and no size crease, onto facets no region has
/// (`owner`). At CURVED_SEED facets, then at each doubling, every kind is fitted on the region (freely, and a curved
/// kind about each axis near it): alive while a fit holds all of it within SHORT_REACH times the tolerance. The
/// region grows until no kind is alive after one was (none alive yet, up to EXPLORE_BLIND facets, and only while some
/// fit comes within BLIND_NEAR times that of every corner at the first size and no more than BLIND_DRIFT times
/// farther than at the size before), or it can grow no more. The pick: the simplest kind alive at the last size
/// any was (a plane while the region is flat, a cylinder once it curves one way, ...); a region of fewer than
/// CURVED_SEED facets, or none alive at the first size, a plane on fewer facets, down to the facet's own. Returns the
/// surface and the facets it was picked on.
fn explore(t: usize, mesh: &Mesh, owner: &[usize], axes: &[Axis], bar: &Barriers, face_tol: FaceTol, watch: &Watch) -> (Surface, Vec<usize>) {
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
                let away = watch.watched(tris).filter(|&&u| !lies_along(u, mesh, &s, reach, face_tol)).count();
                (s, far, away)
            })
            .min_by(|a, b| a.2.cmp(&b.2).then(a.1.total_cmp(&b.1)))
    };
    let mut last: Option<(usize, Surface)> = None;
    let mut want = CURVED_SEED;
    // the nearest any kind's fit came at the size before (BLIND_DRIFT)
    let mut before = f64::INFINITY;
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
        // the nearest any kind's fit comes to the farthest corner
        let mut nearest = f64::INFINITY;
        for kind in KINDS {
            let Some((s, far, away)) = fitted(kind, &region) else { continue };
            nearest = nearest.min(far);
            if far <= reach && away == 0 {
                // the simplest kind alive: the pick at this size (the kinds tried simplest first), the rest not tried
                alive = Some(s);
                break;
            }
        }
        match alive {
            Some(s) => last = Some((region.len(), s)),
            // dead after living: the region crossed into another surface, unless a curve holds it all but is not yet
            // seen in it (curve_unseen: two bands of one curved face, each flat or conical); grown on
            None if last.is_some() && !curve_unseen(&region, mesh, face_tol, watch) => break,
            None if last.is_some() => {}
            // none yet: a small region is read wrong as often as not (a strip along a fillet gives any axis);
            // grown further, up to EXPLORE_BLIND, while some fit comes near it (BLIND_NEAR) at the first size
            None if region.len() >= EXPLORE_BLIND => break,
            None if want == CURVED_SEED && nearest > BLIND_NEAR * reach => break,
            None if nearest > BLIND_DRIFT * before => break,
            None => {}
        }
        if ended {
            break;
        }
        before = nearest;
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

/// The rings of facets a region overfills past where it stopped (see [`Game::merge_neighbours`]).
const OVERFILL_RINGS: usize = 2;

/// The facets joined to `seed` (through each other) that `s` holds, `seed`'s held ones among them; a curved `s` across
/// no size crease (size_crease).
fn grow_held(seed: &[usize], mesh: &Mesh, s: &Surface, tol: f64, face_tol: FaceTol, bar: &Barriers, watch: &Watch) -> Vec<usize> {
    // a curved surface stops at a size crease: a large flat facet beyond a fillet's chords can lie on a sphere through
    // their corners
    let curved = s.kind().curved();
    let mut seen: HashSet<usize> = HashSet::new();
    let mut stack: Vec<usize> = watch.watched(seed).copied().filter(|&t| holds_face(t, mesh, s, tol, face_tol) && seen.insert(t)).collect();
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
                && holds_face(u, mesh, s, tol, face_tol)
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

/// The vertices a curved kind of two curvatures needs inside a patch (each a corner of 3 or more of its facets) before
/// a patch is read as it: a sphere bends every way at once, so a strip of facets one wide, each edge a chord of some
/// circle, fits one; a torus bends two ways, so needs a vertex inside its patch along each.
fn inner_corners(kind: Kind) -> usize {
    match kind {
        Kind::Sphere => 1,
        Kind::Torus => 2,
        Kind::Plane | Kind::Cylinder | Kind::Cone => 0,
    }
}

/// Regions merged as one (Game::merge_neighbours): `tris` fitted as every kind; of the fits holding every facet within
/// the tolerance (facing along), the simplest, unless a more complex one is at least MERGE_DEVIATION_GAIN times closer
/// (its worst corner); none tried past one within MERGE_NOISE of the tolerance.
fn merged_fit(tris: &[usize], mesh: &Mesh, face_tol: FaceTol, watch: &Watch) -> Option<Surface> {
    let tol = mesh.exact();
    let mut surface: Option<(Surface, f64)> = None;
    for kind in KINDS {
        let Some(fit) = fit_region_as(kind, tris, mesh, watch) else { continue };
        if !super::scaffold::surface_plausible(&fit.surface, mesh) || !holds_all_faces(&fit.surface, tris, mesh, tol, face_tol, watch) {
            continue;
        }
        let worst = watch.watched(tris).map(|&t| corner_dist(t, mesh, &fit.surface)).fold(0.0, f64::max);
        if surface.is_none_or(|(_, w)| w >= MERGE_DEVIATION_GAIN * worst) {
            surface = Some((fit.surface, worst));
        }
        // a fit this close is the mesh's rounding: a more complex kind closer still is not seen in the facets, and is
        // not fitted
        if surface.is_some_and(|(_, w)| w < MERGE_NOISE * tol) {
            break;
        }
    }
    surface.map(|(s, _)| s)
}

/// Whether a curve with a profile circle (a cylinder, a torus) holds every facet of `tris` within the tolerance but
/// passes through too few distinct points of them to be seen in them (profile_seen).
fn curve_unseen(tris: &[usize], mesh: &Mesh, face_tol: FaceTol, watch: &Watch) -> bool {
    [Kind::Cylinder, Kind::Torus].into_iter().any(|kind| {
        mesh.shared_corners(tris, inner_corners(kind), watch)
            && fit_freely(kind, tris, mesh, watch).is_some_and(|f| {
                super::scaffold::surface_plausible(&f.surface, mesh)
                    && !profile_seen(&f.surface, tris, mesh, watch)
                    && holds_all_faces(&f.surface, tris, mesh, mesh.exact(), face_tol, watch)
            })
    })
}

/// The distinct points a circle of a surface's profile needs among a patch's vertices before the patch is read as it:
/// one more than pass through it whatever it is (any 3 points lie on a circle), so the circle is seen in the facets,
/// not made up between them (two strips of flat facets read as a cylinder, a frustum's two rims as a torus).
const PROFILE_POINTS: usize = 4;

/// Whether `s`'s profile circle (a cylinder's cross-section, a torus's tube) passes through at least PROFILE_POINTS
/// distinct points of `tris`' vertices (apart by more than SHORT_REACH x the tolerance); any other kind: true.
fn profile_seen(s: &Surface, tris: &[usize], mesh: &Mesh, watch: &Watch) -> bool {
    let flat = |q: V3| -> Option<V3> {
        match *s {
            Surface::Cylinder { axis, point, .. } => {
                let d = sub(q, point);
                Some(sub(d, scale(axis, dot(d, axis))))
            }
            Surface::Torus { axis, center, .. } => {
                let d = sub(q, center);
                let z = dot(d, axis);
                Some([norm(sub(d, scale(axis, z))), z, 0.0])
            }
            Surface::Plane { .. } | Surface::Cone { .. } | Surface::Sphere { .. } => None,
        }
    };
    if flat(mesh.corner(0, 0)).is_none() || mesh.count == 0 {
        return true;
    }
    let apart = SHORT_REACH * mesh.exact();
    let mut seen: Vec<V3> = Vec::new();
    for &t in watch.watched(tris) {
        for k in 0..3 {
            let Some(p) = flat(mesh.corner(t, k)) else { return true };
            if seen.iter().all(|&o| norm(sub(o, p)) > apart) {
                seen.push(p);
                if seen.len() >= PROFILE_POINTS {
                    return true;
                }
            }
        }
    }
    false
}

/// `kind` fitted on `tris` (fit::fit_region_as), none where the patch has fewer inner vertices than the kind needs
/// (inner_corners) or its profile circle is not seen in them (profile_seen).
fn fit_region_as(kind: Kind, tris: &[usize], mesh: &Mesh, watch: &Watch) -> Option<Fit> {
    if !mesh.shared_corners(tris, inner_corners(kind), watch) {
        return None;
    }
    fit_freely(kind, tris, mesh, watch).filter(|f| profile_seen(&f.surface, tris, mesh, watch))
}

/// `kind` fitted on `tris` about `axis` (sketch::about), none where the patch has fewer inner vertices than the kind
/// needs (inner_corners).
fn about(kind: Kind, tris: &[usize], mesh: &Mesh, axis: &Axis, watch: &Watch) -> Option<Surface> {
    if !mesh.shared_corners(tris, inner_corners(kind), watch) {
        return None;
    }
    about_freely(kind, tris, mesh, axis, watch).filter(|s| profile_seen(s, tris, mesh, watch))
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

/// A region's own tolerance is this much past the farthest corner of the facets it was read on (see [`surfaces`]).
pub(crate) const WIDEN_MARGIN: f64 = 1.05;
/// A region's own tolerance is at most this many times the mesh's (see [`surfaces`]); the exploring holds a patch
/// within as much.
pub(crate) const SHORT_REACH: f64 = 2.5;

/// The facets [`surfaces`] fits in all, per facet of the mesh, before it stops fitting.
const WORK_PER_FACET: f64 = 8.0;

/// The regions as a painting, to look at and measure as one (the partition a solid built from them would have): each
/// region's facets, in their connected parts, a group on its surface; the facets no region kept, in their parts, groups
/// with no surface. Nothing is grown, joined or refined: the
/// regions' passes did that.
pub fn painted(mesh: &Mesh, regions: &[Region], watch: &Watch) -> Result<Painted, Error> {
    painted_traced(mesh, regions, watch, &Trace::off())
}

/// [`painted`], with a trace (the painting records nothing in it now: kept for the callers that pass one).
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn painted_traced(mesh: &Mesh, regions: &[Region], watch: &Watch, trace: &Trace) -> Result<Painted, Error> {
    let _ = trace;
    watch.check()?;
    watch.progress(Stage::Grouping, 0, 1);
    let p = parts_painted(mesh, regions, watch);
    // the groups' facets and each facet's group, in the ledger
    let painting = |p: &Painted| {
        watch.watched(&p.groups).map(|g| std::mem::size_of_val(g) + g.tris.len() * std::mem::size_of::<usize>()).sum::<usize>()
            + p.owner.len() * std::mem::size_of::<i64>()
    };
    watch.hold(Holder::Painting, painting(&p))?;
    watch.check()?;
    watch.progress(Stage::Grouping, 1, 1);
    Ok(p)
}

/// The regions' facets, each region's connected parts a group on its surface, the rest groups with no surface.
fn parts_painted(mesh: &Mesh, regions: &[Region], watch: &Watch) -> Painted {
    let mut groups: Vec<Group> = Vec::new();
    let mut owner = vec![-1i64; mesh.count];
    for v in watch.watched(regions) {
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
                typed_by: "painted",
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
            typed_by: "painted: none",
        });
    }
    // the facets in no group (those no region kept are in groups with no surface)
    let unpainted = watch.watched(&owner).filter(|&&o| o < 0).count();
    Painted { groups, owner, fills: regions.len(), unpainted }
}

#[cfg(test)]
mod fill_tests {
    use super::{bend_score, compact_score, p95_iqr, ratio_diff, size_score};

    #[test]
    fn p95_past_outliers() {
        // 1 to 100, and two far outliers: the fence (Q3 + 1.5 x IQR) drops them, the P95 is of the hundred
        let mut v: Vec<f64> = (1..=100).map(f64::from).chain([1e6, 2e6]).collect();
        assert_eq!(p95_iqr(&mut v), Some(95.0));
        assert_eq!(p95_iqr(&mut []), None);
        assert_eq!(p95_iqr(&mut [3.0]), Some(3.0));
    }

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
    fn a_cube_paints_as_six_planes() {
        let mesh = cube();
        let regions = surfaces(&mesh, &Watch::none()).unwrap();
        assert_eq!(regions.len(), 6);
        assert!(regions.iter().all(|v| v.surface.kind() == Kind::Plane && v.support.len() == 2));
        let p = painted(&mesh, &regions, &Watch::none()).unwrap();
        assert_eq!(p.groups.len(), 6);
        assert!(p.owner.iter().all(|&o| o >= 0));
    }
}
