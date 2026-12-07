//! Helper geometry the viewer draws over the part (scaffold_viewer.rs): the votes (vote.rs) as surfaces, each with
//! its evidence and certainty; the construction geometry every stage fits on the way to them ([`Trace`]); and the
//! tests a surface holding a facet passes.

use super::fit::Fit;
use super::geom::*;
use super::mesh::Mesh;
use super::surface::Surface;
use super::watch::Watch;
use std::sync::{Mutex, PoisonError};

/// The certainty (1 - e^-evidence) a helper needs to be shown as one that painted.
pub const THRESHOLD: f64 = 0.5;
/// The most a facet may tilt from a curved surface it lies on (degrees).
const MAX_CHORD_TILT: f64 = 45.0;

/// The coarse paint: groups of facets, each with the surface it was flooded with (None: a facet no ring fitted).
#[derive(Clone, Debug, Default)]
pub struct Coarse {
    pub groups: Vec<CoarseGroup>,
    /// Each facet's coarse group (-1: degenerate).
    pub owner: Vec<i64>,
}

#[derive(Clone, Debug)]
pub struct CoarseGroup {
    pub tris: Vec<usize>,
    pub fit: Option<Fit>,
}

/// A helper's geometry.
#[derive(Clone, Debug)]
pub enum Shape {
    /// A surface facets can be painted on.
    Surface(Surface),
    /// An axis rotational surfaces share, drawn from `from` to `to` along `direction` from `point`.
    Axis { point: V3, direction: V3, from: f64, to: f64 },
    /// A circle two surfaces meet in round an axis.
    Circle { center: V3, normal: V3, radius: f64 },
    /// The plane two curved surfaces meet in, as a disk round their shared points.
    Joint { center: V3, normal: V3, radius: f64 },
    /// A run of rounds' spine (guide.rs).
    Spine { points: Vec<V3>, closed: bool, radius: f64 },
}

impl Shape {
    pub fn name(&self) -> &'static str {
        match self {
            Shape::Surface(_) => "surface",
            Shape::Axis { .. } => "axis",
            Shape::Circle { .. } => "circle",
            Shape::Joint { .. } => "joint",
            Shape::Spine { .. } => "spine",
        }
    }
}

/// A piece of helper geometry and how certain it is.
#[derive(Clone, Debug)]
pub struct Helper {
    pub id: usize,
    pub shape: Shape,
    /// The evidence for it, which only grows, and its certainty, 1 - e^-evidence.
    pub evidence: f64,
    pub certainty: f64,
    /// Each piece of evidence: what it was and how much.
    pub log: Vec<(String, f64)>,
    /// The coarse groups it was read from.
    pub groups: Vec<usize>,
    /// A surface's facets it holds exactly (sorted), and their area.
    pub support: Vec<usize>,
    pub area: f64,
    /// The helpers it was read with: an axis's, rim's, joint's or spine's surfaces; a surface's axis, rims, joints and
    /// spines.
    pub links: Vec<usize>,
    /// The final groups a surface painted in the clean pass.
    pub painted: Vec<usize>,
}

impl Helper {
    pub fn surface(&self) -> Option<&Surface> {
        match &self.shape {
            Shape::Surface(s) => Some(s),
            _ => None,
        }
    }
}

/// What the viewer draws over the part: helpers (the votes, vote.rs) and a coarse paint (none for the votes).
#[derive(Clone, Debug, Default)]
pub struct Scaffold {
    pub coarse: Coarse,
    pub helpers: Vec<Helper>,
    /// The certainty a helper needs to be shown as one that painted (THRESHOLD).
    pub threshold: f64,
    /// The construction geometry of every stage, in the order it was fitted (none unless traced).
    pub construction: Vec<Built>,
    /// The competition for the facets (none unless traced).
    pub contest: Option<Contest>,
}

/// The competition for the facets (vote.rs, compete), as the viewer shows it: the votes that competed, each facet's
/// owner after each round that moved one, and every facet two votes or more claimed, with its claims.
#[derive(Clone, Debug, Default)]
pub struct Contest {
    /// In the competition's own order (its numbering below).
    pub votes: Vec<Contender>,
    /// After each round that moved a facet, each facet's vote (u32::MAX: none).
    pub rounds: Vec<Vec<u32>>,
    /// The facets claimed by two votes or more, by facet.
    pub facets: Vec<Claimed>,
}

/// A vote in the competition: its surface and tolerance, the facets it claimed (sorted), the evidence it came with,
/// and how many facets it kept with the evidence they give.
#[derive(Clone, Debug)]
pub struct Contender {
    pub surface: Surface,
    pub tol: f64,
    pub claimed: Vec<usize>,
    pub evidence: f64,
    pub kept: usize,
    pub kept_evidence: f64,
}

/// A facet two votes or more claimed: each claim, the vote that won it (None: none), and the round (from 0) after
/// which it stayed with that vote.
#[derive(Clone, Debug)]
pub struct Claimed {
    pub facet: usize,
    pub claims: Vec<Claim>,
    pub winner: Option<usize>,
    pub settled: usize,
}

/// A vote's claim on a facet: the vote, its farthest corner's distance from the vote's surface, how it holds the
/// facet, and the vote's evidence in the last round (what it competed with).
#[derive(Clone, Debug)]
pub struct Claim {
    pub vote: usize,
    pub distance: f64,
    pub hold: Hold,
    pub evidence: f64,
}

/// How a vote holds a facet it claims.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// Every corner on its surface to the mesher's precision (vote.rs, EXACT_SHARE of the tolerance).
    Exact,
    /// Within the mesh's tolerance.
    Within,
    /// Only within the vote's own, widened tolerance.
    Widened,
    /// Only widened while another vote has it exactly: no claim in the competition.
    Barred,
    /// Inside a sketched plane's outline that a vote for that plane claims, and not that plane: no claim.
    Outlined,
}

impl Hold {
    pub fn name(self) -> &'static str {
        match self {
            Hold::Exact => "exact",
            Hold::Within => "within",
            Hold::Widened => "widened",
            Hold::Barred => "barred",
            Hold::Outlined => "outlined",
        }
    }
}

/// The stage that fitted a piece of construction geometry, in the order they run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Step {
    /// A scaffold face plane: a plane grown from a facet over the facets it holds, and fitted again; facets lie on it
    /// (sketch.rs).
    ScaffoldFacePlanes,
    /// A scaffold loop plane: a closed loop of the mesh's own edges on one plane, off the scaffold face planes, with no
    /// facet on it; its lines, arcs and circles (sketch.rs, loop_planes).
    ScaffoldLoopPlanes,
    /// An axis the outlines' circles and arcs turn round (sketch.rs).
    Axes,
    /// The profile of the surfaces round an axis: its rings, read as lines and arcs (sketch.rs).
    Profiles,
    /// A narrow plane between two others read as a fillet's chord or a chamfer (sketch.rs, strips).
    Strips,
    /// A seed: the sketch's fillets and profiles, or a facet no vote holds explored (vote.rs, explore).
    Seeding,
    /// A vote fitted again at its own, wider tolerance (vote.rs, widen).
    Widening,
    /// The votes filling from their seeds, the best-joined facet first (vote.rs, Game::play).
    Fill,
    /// A vote filled a few rings past the walls its first fill stopped at (vote.rs, overfill).
    Overfill,
    /// A vote in the competition for the facets, over the facets it kept (vote.rs, compete).
    Competition,
    /// A plane strip and the torus or sphere beside it, fitted as one (vote.rs, shorten_joints).
    JointsShortened,
    /// A curved vote and the small votes round it, fitted as one (vote.rs, pieces_refitted).
    PiecesRefitted,
    /// A curved vote fitted again as each simpler kind (vote.rs, simplest_kinds).
    SimplestKinds,
    /// A surface neighbouring groups might share: copies round an axis, a sliver with its neighbour, and each join
    /// made (join.rs).
    Joining,
}

impl Step {
    pub const ALL: [Step; 14] = [
        Step::ScaffoldFacePlanes,
        Step::ScaffoldLoopPlanes,
        Step::Axes,
        Step::Profiles,
        Step::Strips,
        Step::Seeding,
        Step::Widening,
        Step::Fill,
        Step::Overfill,
        Step::Competition,
        Step::JointsShortened,
        Step::PiecesRefitted,
        Step::SimplestKinds,
        Step::Joining,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Step::ScaffoldFacePlanes => "scaffold face planes",
            Step::ScaffoldLoopPlanes => "scaffold loop planes",
            Step::Axes => "axes",
            Step::Profiles => "profiles",
            Step::Strips => "strips",
            Step::Seeding => "seeding",
            Step::Widening => "widening",
            Step::Fill => "fill",
            Step::Overfill => "overfill",
            Step::Competition => "competition",
            Step::JointsShortened => "joints shortened",
            Step::PiecesRefitted => "pieces refitted",
            Step::SimplestKinds => "simplest kinds",
            Step::Joining => "joining",
        }
    }
}

/// What became of a piece of construction geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Outcome {
    /// It did not hold the facets it was tried on.
    Missed,
    /// It held them, and another was taken.
    Held,
    /// It was taken: the stage went on with it.
    Taken,
    /// A scaffold plane taken as a child in a tree (reached along a profile from its parent), or its arrow to its
    /// parent (sketch.rs, trees).
    Child,
}

impl Outcome {
    pub fn name(self) -> &'static str {
        match self {
            Outcome::Missed => "missed",
            Outcome::Held => "held",
            Outcome::Taken => "taken",
            Outcome::Child => "child",
        }
    }
}

/// A piece of construction geometry: a surface, or a curve on one.
#[derive(Clone, Debug, PartialEq)]
pub enum Figure {
    Surface(Surface),
    /// A path through points, closing back to the first or not.
    Polyline {
        points: Vec<V3>,
        closed: bool,
    },
    Line {
        from: V3,
        to: V3,
    },
    /// From `from`, `sweep` radians round `normal` (right-handed) about `center`.
    Arc {
        center: V3,
        normal: V3,
        radius: f64,
        from: V3,
        sweep: f64,
    },
    Circle {
        center: V3,
        normal: V3,
        radius: f64,
    },
    /// An axis, drawn from `from` to `to` along `direction` from `point`.
    Axis {
        point: V3,
        direction: V3,
        from: f64,
        to: f64,
    },
    /// An arrow from `from` to `to`: from a child scaffold plane to its parent.
    Arrow {
        from: V3,
        to: V3,
    },
}

impl Figure {
    pub fn name(&self) -> &'static str {
        match self {
            Figure::Surface(s) => s.kind().name(),
            Figure::Polyline { .. } => "outline",
            Figure::Line { .. } => "line",
            Figure::Arc { .. } => "arc",
            Figure::Circle { .. } => "circle",
            Figure::Axis { .. } => "axis",
            Figure::Arrow { .. } => "arrow",
        }
    }
}

/// What a stage built on the way to the votes: the figure, the facets it was fitted on, tried on or runs along
/// (sorted), what it was for, and what became of it.
#[derive(Clone, Debug)]
pub struct Built {
    pub step: Step,
    pub figure: Figure,
    pub tris: Vec<usize>,
    pub what: String,
    pub outcome: Outcome,
}

/// Where the stages record their construction geometry, when asked to: [`Trace::off`] records nothing and costs a
/// test per surface fitted. Recorded from the stages' own order, so the same on any pool. Only with the `trace`
/// feature: without it [`Trace::on`] records nothing either, and the recording is compiled out.
pub struct Trace {
    on: bool,
    built: Mutex<Vec<Built>>,
    contest: Mutex<Option<Contest>>,
}

impl Trace {
    /// Records nothing.
    pub fn off() -> Self {
        Trace { on: false, built: Mutex::new(Vec::new()), contest: Mutex::new(None) }
    }

    /// Records every surface fitted (with the `trace` feature; without it, nothing).
    pub fn on() -> Self {
        Trace { on: true, built: Mutex::new(Vec::new()), contest: Mutex::new(None) }
    }

    /// Whether it records: asked for, and the `trace` feature built in.
    pub fn is_on(&self) -> bool {
        cfg!(feature = "trace") && self.on
    }

    /// Records what `make` builds, when on (`make` is not called when off).
    pub(crate) fn record(&self, make: impl FnOnce() -> Built) {
        if self.is_on() {
            let b = make();
            self.built.lock().unwrap_or_else(PoisonError::into_inner).push(b);
        }
    }

    /// Changes what was recorded so far, when on (`change` is not called when off).
    pub(crate) fn amend(&self, change: impl FnOnce(&mut [Built])) {
        if self.is_on() {
            change(&mut self.built.lock().unwrap_or_else(PoisonError::into_inner));
        }
    }

    /// A trace of its own for a stage that may be done again, on when this is (its records kept with `extend` once
    /// final).
    pub(crate) fn aside(&self) -> Trace {
        if self.is_on() { Trace::on() } else { Trace::off() }
    }

    /// Records what another trace recorded, when on.
    pub(crate) fn extend(&self, built: Vec<Built>) {
        if self.is_on() {
            self.built.lock().unwrap_or_else(PoisonError::into_inner).extend(built);
        }
    }

    /// Records the competition `make` describes, when on (`make` is not called when off).
    pub(crate) fn record_contest(&self, make: impl FnOnce() -> Contest) {
        if self.is_on() {
            let c = make();
            *self.contest.lock().unwrap_or_else(PoisonError::into_inner) = Some(c);
        }
    }

    /// The competition recorded, taken out (None when off, or when none ran).
    pub fn take_contest(&self) -> Option<Contest> {
        self.contest.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// Everything recorded so far, taken out, in order.
    pub(crate) fn take_built(&self) -> Vec<Built> {
        std::mem::take(&mut *self.built.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Everything recorded, in order.
    pub fn into_built(self) -> Vec<Built> {
        self.built.into_inner().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The construction geometry `step` fitted: `surface` on `tris` (sorted here), for `what`.
pub(crate) fn built(step: Step, surface: Surface, tris: &[usize], what: String, outcome: Outcome) -> Built {
    drawn(step, Figure::Surface(surface), tris, what, outcome)
}

/// The construction geometry `step` built: `figure` over `tris` (sorted here), for `what`.
pub(crate) fn drawn(step: Step, figure: Figure, tris: &[usize], what: String, outcome: Outcome) -> Built {
    let mut tris = tris.to_vec();
    tris.sort_unstable();
    tris.dedup();
    Built { step, figure, tris, what, outcome }
}

/// A facet faces along curved `s` as a chord of it may: within growth's angle, or the widest angle between the
/// surface's normals at its corners, up to MAX_CHORD_TILT.
pub(crate) fn faces_along(t: usize, mesh: &Mesh, s: &Surface, cos_tol: f64) -> bool {
    if mesh.degenerate[t] {
        return true;
    }
    let along = dot(mesh.normals[t], s.normal(mesh.centroids[t])).abs();
    if along >= cos_tol {
        return true;
    }
    if !s.kind().curved() {
        return false;
    }
    let n = [0, 1, 2].map(|k| s.normal(mesh.corner(t, k)));
    let spread = (0..3).map(|k| dot(n[k], n[(k + 1) % 3]).clamp(-1.0, 1.0).acos()).fold(0.0, f64::max);
    let tilt = cos_tol.clamp(-1.0, 1.0).acos().max(spread).min(MAX_CHORD_TILT.to_radians());
    along >= tilt.cos()
}

/// `s` holds facet `t`: its corners within `tol`, facing along it.
pub fn holds_facet(t: usize, mesh: &Mesh, s: &Surface, tol: f64, cos_tol: f64) -> bool {
    (0..3).all(|k| s.distance(mesh.corner(t, k)).abs() <= tol) && faces_along(t, mesh, s, cos_tol)
}

/// `s` is of a plausible size (surface_plausible) and holds every facet of `tris` (holds_facet).
pub(crate) fn holds_all(s: &Surface, tris: &[usize], mesh: &Mesh, tol: f64, cos_tol: f64, watch: &Watch) -> bool {
    surface_plausible(s, mesh) && watch.watched(tris).all(|&t| holds_facet(t, mesh, s, tol, cos_tol))
}

/// The distance of facet `t`'s farthest corner from `s` (corners at no number, NaN, left out).
pub(crate) fn corner_dist(t: usize, mesh: &Mesh, s: &Surface) -> f64 {
    (0..3).map(|k| s.distance(mesh.corner(t, k)).abs()).fold(0.0, f64::max)
}

/// A surface of a plausible size: no radius past a thousand diagonals, nothing that is not finite.
pub(crate) fn surface_plausible(s: &Surface, mesh: &Mesh) -> bool {
    let big = 1e3 * mesh.diagonal;
    match *s {
        Surface::Plane { origin, normal } => finite3(origin) && finite3(normal),
        Surface::Cylinder { axis, point, radius } => finite3(axis) && finite3(point) && radius.is_finite() && radius < big,
        Surface::Cone { axis, apex, half_angle } => finite3(axis) && finite3(apex) && half_angle.is_finite(),
        Surface::Sphere { center, radius } => finite3(center) && radius.is_finite() && radius < big,
        Surface::Torus { axis, center, major, minor } => {
            finite3(axis) && finite3(center) && major.is_finite() && minor.is_finite() && major < big && minor < big
        }
    }
}
