//! The painter: the surfaces the facets lie on, read from the facets alone, as regions ([`Region`]), and the painting
//! made of them ([`painted`]).
//!
//! The regions are read by one of two flows: the classic painter (classic.rs: [`surfaces_set`]) or the NG one (loop_ng.rs
//! and the other `*_ng.rs`: [`surfaces_ng`]). Here is what they share, and the painting: each region's connected parts a
//! group ([`Group`]) on its surface, the facets no region kept groups with none.

use super::cloud::Cloud;
use super::geom::*;
use super::hashing::{HashMap, HashSet};
use super::measurements::{FaceTol, corner_dist, face_distance, patch_worst, worst_distance};
use super::mesh::{Mesh, exact_key};
use super::nurbs::Nurbs;
use super::steps::{Event, Refused};
use super::surface::{Kind, Surface};
use super::watch::{Error, Holder, Stage, Watch};

mod classic;
pub use classic::{Classic, Fill, PLANE_TOL_TIMES, PLANES_MIN_COVER, calibrate, surfaces, surfaces_set, surfaces_within};
mod barrier_ng;
mod bend_ng;
mod claim_ng;
mod cover_ng;
mod explore_ng;
mod extruded_ng;
mod likeness_ng;
mod loop_ng;
mod outline_ng;
#[cfg(test)]
mod patch_tests;
mod patches_ng;
mod proof_ng;
mod refused_ng;
mod retake_ng;
mod spread_ng;
pub use barrier_ng::Barriers;
pub use claim_ng::{Claim, claims, told};
pub(crate) use explore_ng::HOLD_TIMES;
pub use explore_ng::{ExplorerNg, PHASES as EXPLORER_NG_PHASES};
pub use extruded_ng::extrusions;
pub use likeness_ng::{Across, LIKE_LEAST, LikeGroup, Likeness, Perimeter, ROUGH_LEAST, across, likeness};
pub use loop_ng::{region_tol, surfaces_ng, surfaces_ng_over};
pub use patches_ng::patches;

/// A painted region: its surface, the facets it holds (sorted), the tolerance (model units) it holds them within, and
/// whether it is kept as it was taken (a plane the plane detection found: no pass fits it again).
#[derive(Clone, Debug)]
pub struct Region {
    pub surface: Surface,
    pub support: Vec<usize>,
    pub tol: f64,
    pub kept: bool,
    /// Its sparse cloud (cloud.rs): a few of its facets spread evenly over it, kept as it filled (Fill); empty for a
    /// region that never filled.
    pub cloud: Vec<usize>,
}
const CURVED_SEED: usize = 6;
/// Exploring walks across edges bending up to this (degrees); more is a hard stop, a crease between two surfaces
/// (exploring never crosses it), so a walk past one begins afresh from another seed. A surface's faceting steps by less (a quarter turn in three chords or more).
pub const BEND_MAX: f64 = 30.0;
/// The kinds fitted, the simplest first: those straight along their generators (plane, cylinder, cone) before those
/// curved both ways (sphere, torus). A region whose corners lie on two circles round an axis (a band one facet high,
/// a fan to a point on it) is held by a cone and by a sphere alike, and shows nothing of a curve across it: the sphere
/// is taken only where a cone cannot hold the region, its curve seen in three circles or more.
const KINDS: [Kind; 5] = [Kind::Plane, Kind::Cylinder, Kind::Cone, Kind::Sphere, Kind::Torus];

/// Exploring: from facet `seed`, a region grown onto facets no region has (`owner[f]` usize::MAX) and the surface it
/// is read as, each facet's corners within SHORT_REACH x its kind's tolerance (a plane's `plane_tol`, any other's the
/// mesh's) and its edges' midpoints as `face_tol` allows. Picking the seed is the game's ([`Settings::explorer`]
/// picks the walk); an explorer only grows from the one given. Once `watch` has stopped, the result is to be
/// discarded. A seed the mesh has none of: no facets ([`Explored::none`]).
pub trait Explorer: Sync {
    fn explore(&self, seed: usize, mesh: &Mesh, owner: &[usize], face_tol: FaceTol, plane_tol: f64, watch: &Watch) -> Explored;
}

/// What an [`Explorer`] found: the surface, the facets it was picked on (sorted, the seed among them), and a cloud of
/// points over them a region seeded with it may start from (empty: built afresh on the facets, Fill::add_still).
pub struct Explored {
    pub surface: Surface,
    pub facets: Vec<usize>,
    pub cloud: Cloud,
}

impl Explored {
    /// What a seed the mesh has none of gives: no facets, on a plane that holds nothing.
    pub fn none() -> Explored {
        Explored { surface: Surface::Plane { origin: [0.0; 3], normal: [0.0, 0.0, 1.0] }, facets: Vec::new(), cloud: Cloud::default() }
    }
}

/// Which [`Explorer`] the game seeds its regions with ([`Settings::explorer`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Exploring {
    /// The classic walk ([`Classic`]): one result kept at a time.
    #[default]
    Classic,
}

impl Exploring {
    /// Its explorer.
    pub fn explorer(self) -> &'static dyn Explorer {
        match self {
            Exploring::Classic => &Classic,
        }
    }
}

/// How the regions are read ([`surfaces_set`]).
#[derive(Clone, Copy, Debug)]
pub struct Settings {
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
    /// Whether the regions start from the planes among the facets (by default so; [`take_planes`]: plane detection),
    /// each a plane region, before the first pass explores and fills the rest. Off: every region explored and filled.
    pub planes: bool,
    /// The explorer every region is seeded with, in the tolerance game's trials and the passes ([`Exploring`]).
    pub explorer: Exploring,
    /// Whether the NG flow's regions may overlap ([`ExplorerNg::overlap`]; by default not). The classic flow's never do.
    pub overlap: bool,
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
        Settings {
            passes: PASSES,
            face_tol: None,
            face_floor: None,
            tol_rounds: TRIAL_ROUNDS,
            planes: true,
            explorer: Exploring::Classic,
            overlap: false,
        }
    }
}

/// How curved the surface is at facet `t`, looking two facets out every way: of each facet `w` reached across two
/// edges bending at most BEND_MAX (through `u`), the angle between its normal and `t`'s over the path walked between
/// their centroids (t to u to w: the arc the turn spreads over, not the chord, short where facets fan about a vertex),
/// the largest whose angle stays under BEND_MAX (a sharp edge between them is no curvature); 0: none reached. Each
/// facet's normal is known only to its corners' rounding over its height, so as much of the angle is no curvature (a
/// sliver's normal none at all).
fn seed_curvature(t: usize, mesh: &Mesh) -> f64 {
    // the corners' rounding (single precision, as STL and OpenCTM keep them, of the part's size): not the painting's
    // tolerance, which is how far the facets may lie off their surface, not how far their normals are off
    let eps = f64::from(f32::EPSILON) * mesh.diagonal;
    // the angle a facet's normal may be off by: the rounding over its height (twice its area over its longest edge)
    let unsure = |f: usize| {
        let longest = (0..3).map(|k| norm(sub(mesh.corner(f, (k + 1) % 3), mesh.corner(f, k)))).fold(0.0, f64::max);
        let height = 2.0 * mesh.areas[f] / longest.max(f64::MIN_POSITIVE);
        (eps / height.max(f64::MIN_POSITIVE)).min(std::f64::consts::PI).to_degrees()
    };
    let (c, n, off) = (mesh.centroids[t], mesh.normals[t], unsure(t));
    let mut best = 0.0f64;
    for e in &mesh.adjacency[t] {
        let u = e.neighbor;
        if e.angle > BEND_MAX || mesh.degenerate[u] {
            continue;
        }
        let first = norm(sub(mesh.centroids[u], c));
        for f in &mesh.adjacency[u] {
            let w = f.neighbor;
            if w == t || f.angle > BEND_MAX || mesh.degenerate[w] {
                continue;
            }
            let turn = dot(n, mesh.normals[w]).clamp(-1.0, 1.0).acos().to_degrees();
            let path = first + norm(sub(mesh.centroids[w], mesh.centroids[u]));
            if turn < BEND_MAX && path > 0.0 {
                best = best.max((turn - off - unsure(w)).max(0.0) / path);
            }
        }
    }
    best
}

/// The facets to seed regions from (none degenerate), in order: the most curved first (seed_curvature), then the largest.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota.
fn seeds_curved_first(mesh: &Mesh, watch: &Watch) -> Result<Vec<usize>, Error> {
    let t0 = watch.step_clock();
    let mut order: Vec<usize> = watch.indices(mesh.count).filter(|&t| !mesh.degenerate[t]).collect();
    let bent: Vec<f64> = watch.indices(mesh.count).map(|t| seed_curvature(t, mesh)).collect();
    let mut charged = watch.charge("the seeds' curvature");
    // past the quota the watch has stopped: its check says why
    charged.set(bent.len() * std::mem::size_of::<f64>());
    watch.check()?;
    order.sort_by(|&a, &b| bent[b].total_cmp(&bent[a]).then(mesh.areas[b].total_cmp(&mesh.areas[a])).then(a.cmp(&b)));
    watch.worked("the seeds ordered, the most curved facet first", order.len(), t0);
    Ok(order)
}
/// The most rounds the tolerance game plays by default (Settings::tol_rounds, calibrate).
pub const TRIAL_ROUNDS: usize = 20;

/// The most facets first; ties by the first facet.
fn by_size(a: &Region, b: &Region) -> std::cmp::Ordering {
    b.support.len().cmp(&a.support.len()).then(a.support.first().cmp(&b.support.first()))
}

/// `kind` fitted on `tris` (fit::fit_region_as), none where the patch shows too little of it ([`enough_data`]) or its
/// profile circle is not seen in them (profile_seen).
/// A phase of a stage begun or ended, told to the recorder only (steps.rs).
/// Region `region`'s surface (None: the facets set aside last), `v`'s, told to the recorder with the distance its
/// corners are on it within (as the deviation's verdict measures: its tolerance, at least the mesh's).
fn surfaced(watch: &Watch, region: Option<usize>, v: &Region, mesh: &Mesh) {
    watch.record_step(|| Event::Surfaced { region, surface: v.surface, on: v.tol.max(mesh.exact()) });
}

fn phase(watch: &Watch, name: &'static str, begun: bool) {
    watch.record_coarse(|| Event::Phase { name, begun });
}

/// A region's own tolerance is this much past the farthest corner of the facets it was read on (see [`surfaces`]).
pub(crate) const WIDEN_MARGIN: f64 = 1.05;
/// A region's own tolerance is at most this many times the mesh's (see [`surfaces`]); the exploring holds a patch
/// within as much.
pub(crate) const SHORT_REACH: f64 = 2.5;

/// A face group of the painting: a connected piece of one region's facets on its surface, of one patch's on the
/// patch, or of the facets neither kept, with none.
pub struct Group {
    pub id: usize,
    pub tris: Vec<usize>,
    /// Its region's surface (None: its facets no region's, or a patch's).
    pub surface: Option<Surface>,
    /// Its patch (with `surface` None): a B-spline surface fitted to its facets by hand (patch.rs). What knows only
    /// the analytic kinds reads a patch's group as one with no surface.
    pub patch: Option<Nurbs>,
    /// The largest distance of its vertices from its surface or its patch (NaN: none).
    pub max_deviation: f64,
    /// Its region's tolerance (model units), which the deviation verdicts judge it against; None: the mesh's.
    pub tol: Option<f64>,
}

impl Group {
    /// Its surface's kind (None: no surface).
    pub fn kind(&self) -> Option<Kind> {
        self.surface.map(|s| s.kind())
    }
}

/// The painting: its groups, each facet's group (`owner`, -1: none), how many regions it was painted from (`fills`)
/// and how many facets no group holds (`unpainted`).
#[derive(Default)]
pub struct Painted {
    pub groups: Vec<Group>,
    pub owner: Vec<i64>,
    pub fills: usize,
    pub unpainted: usize,
}

/// A group's name as the report and the viewer show it: its kind (or Patch), numbered from 1.
pub fn group_name(g: &Group) -> String {
    // the kind's name, capitalised
    let kind = g.patch.as_ref().map_or_else(|| g.kind().map_or("freeform", Kind::name), patch_kind);
    let mut name = kind.chars();
    let t: String = name.next().map(|c| c.to_ascii_uppercase()).into_iter().chain(name).collect();
    format!("{t} {}", g.id + 1)
}

/// How many groups of each type: plane, cylinder, cone, sphere, torus, then untyped (a patch's group is none of
/// these: [`patch_count`]).
pub fn type_counts(groups: &[Group]) -> [usize; 6] {
    let mut counts = [0usize; 6];
    for g in groups.iter().filter(|g| g.patch.is_none()) {
        counts[g.kind().map_or(5, |k| k.rank())] += 1;
    }
    counts
}

/// A patch's kind by name: "extrusion" for a linear one ([`Nurbs::extrusion`]), else "patch".
pub fn patch_kind(n: &Nurbs) -> &'static str {
    if n.extrusion().is_some() { "extrusion" } else { "patch" }
}

/// How many groups are on patches, the extrusions left out ([`extrusion_count`]).
pub fn patch_count(groups: &[Group]) -> usize {
    groups.iter().filter(|g| g.patch.as_ref().is_some_and(|n| n.extrusion().is_none())).count()
}

/// How many groups are on linear extrusions.
pub fn extrusion_count(groups: &[Group]) -> usize {
    groups.iter().filter(|g| g.patch.as_ref().is_some_and(|n| n.extrusion().is_some())).count()
}

/// A patch given to the painting ([`painted_with`]): its surface, the facets it holds and its tolerance (model
/// units).
pub struct Patched {
    pub surface: Nurbs,
    pub facets: Vec<usize>,
    pub tol: f64,
}

/// A facet a patch names, not yet taken (`parts_painted`'s owners).
const PATCHED: i64 = -2;
/// A facet a patch names, taken by the patch now being laid.
const IN_HAND: i64 = -3;

/// The regions as a painting, to look at and measure as one (the partition a solid built from them would have): each
/// region's facets, in their connected parts, a group on its surface, a facet several regions hold the first one's; the facets no region kept, in their parts, groups
/// with no surface. Nothing is grown, joined or refined: the
/// regions' passes did that.
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn painted(mesh: &Mesh, regions: &[Region], watch: &Watch) -> Result<Painted, Error> {
    painted_with(mesh, regions, &[], watch)
}

/// [`painted`], with patches: each patch's facets, in their connected parts, a group on the patch (after the
/// regions' groups, before those with no surface), judged by the patch's tolerance. A facet a patch names is the
/// patch's, whatever region holds it; one two patches name, the first one's.
///
/// # Errors
/// Error::Cancelled once `watch` says so.
pub fn painted_with(mesh: &Mesh, regions: &[Region], patches: &[Patched], watch: &Watch) -> Result<Painted, Error> {
    watch.check()?;
    watch.progress(Stage::Grouping, 0, 1);
    let p = parts_painted(mesh, regions, patches, watch);
    // the groups' facets and patches, and each facet's group, in the ledger
    let painting = |p: &Painted| {
        watch
            .watched(&p.groups)
            .map(|g| std::mem::size_of_val(g) + g.tris.len() * std::mem::size_of::<usize>() + g.patch.as_ref().map_or(0, Nurbs::bytes))
            .sum::<usize>()
            + p.owner.len() * std::mem::size_of::<i64>()
    };
    watch.hold(Holder::Painting, painting(&p))?;
    watch.check()?;
    watch.progress(Stage::Grouping, 1, 1);
    Ok(p)
}

/// The regions' facets, each region's connected parts a group on its surface, the rest groups with no surface. A facet
/// several regions hold is the first one's: the largest, as the flows give them.
fn parts_painted(mesh: &Mesh, regions: &[Region], patches: &[Patched], watch: &Watch) -> Painted {
    let mut groups: Vec<Group> = Vec::new();
    let mut owner = vec![-1i64; mesh.count];
    // the facets the patches name are theirs: no region takes them
    for p in watch.watched(patches) {
        for &t in watch.watched(&p.facets) {
            if let Some(o) = owner.get_mut(t) {
                *o = PATCHED;
            }
        }
    }
    for v in watch.watched(regions) {
        let t0 = watch.step_clock();
        let free: Vec<usize> = watch.watched(&v.support).copied().filter(|&t| owner.get(t) == Some(&-1)).collect();
        for part in mesh.parts(&free, watch) {
            let max_deviation = worst_distance(&part, mesh, &v.surface, f64::INFINITY, watch);
            for &t in watch.watched(&part) {
                owner[t] = groups.len() as i64;
            }
            groups.push(Group { id: groups.len(), tris: part, surface: Some(v.surface), patch: None, max_deviation, tol: Some(v.tol) });
        }
        watch.worked("a region's connected parts made groups", v.support.len(), t0);
    }
    for p in watch.watched(patches) {
        // its facets no patch before it took, each once
        let mut free = Vec::new();
        for &t in watch.watched(&p.facets) {
            if let Some(o) = owner.get_mut(t).filter(|o| **o == PATCHED) {
                *o = IN_HAND;
                free.push(t);
            }
        }
        for part in mesh.parts(&free, watch) {
            let max_deviation = patch_worst(&part, mesh, &p.surface, watch);
            for &t in watch.watched(&part) {
                owner[t] = groups.len() as i64;
            }
            groups.push(Group { id: groups.len(), tris: part, surface: None, patch: Some(p.surface.clone()), max_deviation, tol: Some(p.tol) });
        }
    }
    let t0 = watch.step_clock();
    let left: Vec<usize> = watch.indices(mesh.count).filter(|&t| owner[t] < 0).collect();
    for part in mesh.parts(&left, watch) {
        for &t in watch.watched(&part) {
            owner[t] = groups.len() as i64;
        }
        groups.push(Group { id: groups.len(), tris: part, surface: None, patch: None, max_deviation: f64::NAN, tol: None });
    }
    // the facets in no group (those no region kept are in groups with no surface)
    let unpainted = watch.watched(&owner).filter(|&&o| o < 0).count();
    watch.worked("the facets no region kept made groups", left.len(), t0);
    Painted { groups, owner, fills: regions.len(), unpainted }
}
