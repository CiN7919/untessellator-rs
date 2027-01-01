//! A boundary representation of the painted part: every group on an analytic surface or a patch becomes one face
//! on that surface, its corners where its surfaces meet and its edges along their intersections (a line or a circle where
//! the edge is one, else a cubic B-spline through points on both surfaces: the boundary's vertices moved onto them,
//! and more between where a chord strays from either). Facets with no trusted surface (freeform, unpainted, likely
//! wrong) stay one planar face each, and so does a face whose corners or edges its neighbours' surfaces do not meet
//! near the mesh: the shell is closed whenever the mesh is. Vertices of facet faces closer than the solid's
//! tolerance are merged (merge.rs), as a reader would take them for one. Math only: untessellator-export writes it
//! as STEP.

use super::geom::*;
use super::hashing::{Fixed, HashMap};
use super::measurements::Verdict;
use super::mesh::Mesh;
use super::nurbs::{MAX_DEGREE, Nurbs, basis, eval};
use super::painting::Painted;
use super::solid::surfaces::segment_distance;
use super::surface::{Kind, Surface};
use super::watch::{ASK_EVERY, Charge, Error, Stage, Watch, map_bytes, vec_bytes};
use std::borrow::Cow;
use std::cell::Cell;

mod faults;
mod inside;
mod merge;
mod off_mesh;
pub mod seams;
mod split;
mod twins;
pub use faults::Fault;
pub use off_mesh::{OffMesh, Stray};
use twins::twins;

/// The solid: its bodies' faces, their edges and those edges' end vertices, every curve and surface with its
/// placement (as STEP gives them: a frame's reference direction square to its axis).
pub struct Brep {
    /// The distance within which its vertices, edges and faces meet.
    pub tolerance: f64,
    pub bodies: usize,
    /// The closed shells the faces make: each body's outer one, and its voids.
    pub shells: Vec<Shell>,
    pub vertices: Vec<V3>,
    pub edges: Vec<Edge>,
    pub faces: Vec<Face>,
    /// Faces on a surface left as facets: their neighbours' surfaces do not meet them near the mesh, or a check of
    /// the solid found a defect at them.
    pub demoted: usize,
    /// Those faces, each as the facet faces it became (`faces`' indices), with why and where.
    pub demotions: Vec<Demotion>,
    /// The volume the mesh it was built from encloses (its bodies' less their voids', the facets welded and turned
    /// outward): what the solid's own volume, measured from its faces, is to be compared with.
    pub mesh_volume: f64,
    /// Each facet of the mesh it was built from: the face it lies in (`faces`' index; a facet split in two: its first
    /// part's; a facet whose vertices merged it away: the face of a facet beside it, its own demoted face's where one
    /// is; usize::MAX: a facet that became none).
    pub facet_face: Vec<usize>,
}

/// A face on a surface left as facets: the facet faces it became, why it was given up, and where (the corner or edge
/// point where the surfaces of the faces there did not meet near the mesh, the mesh's point; or the place of the
/// defect a check found; None: not known).
#[derive(Clone, Debug, PartialEq)]
pub struct Demotion {
    pub faces: Vec<usize>,
    pub at: Option<V3>,
    pub reason: Reason,
}

/// Why a face on a surface was left as facets ([`Demotion`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    /// Its neighbours' surfaces miss its corners or edges near the mesh: no corner or edge lies on them all.
    Missed,
    /// A check of the solid, as its file would read back, found a defect at it: the defect's kind, by its name as the
    /// checks give it ("faces-cross", ...).
    Check(String),
}

impl Reason {
    /// In words, for a line about the faces left as facets.
    pub fn says(&self) -> String {
        match self {
            Reason::Missed => "their neighbours' surfaces miss their corners or edges".to_string(),
            Reason::Check(kind) => format!("the checks find {kind} at them"),
        }
    }
}

/// What a check of the solid blames for a defect it found: the defect's kind (its name as the checks give it), its
/// place, and the solid's faces on surfaces it concerns (`faces`' indices, ascending): `at`, those it lies at, and
/// `near`, where it lies at facet faces alone, the faces on surfaces beside them (sharing a vertex).
#[derive(Clone, Debug, PartialEq)]
pub struct Blame {
    pub kind: String,
    pub place: V3,
    pub at: Vec<usize>,
    pub near: Vec<usize>,
}

/// What a judge of the solid ([`Check`]) found: whether the solid is valid, the blames, and one line saying it, for
/// the log. A solid may be no valid one with nothing blamed (what the judge refuses it for names no face).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Judged {
    pub valid: bool,
    pub blames: Vec<Blame>,
    pub line: String,
}

/// The share of the mesh's area (each body's, built apart) a check may give up by default ([`Check::budget`]): the
/// faces it gives up take at most this much of the area; the give-up that would pass it is not made, and the check
/// goes back to the solid as first built. Not limited are the faces the layout has no place for but beside where their
/// surfaces meet ([`build_stepped`]): without a check it gives those up itself, whatever their area. They are told with
/// the others ([`Checked`]).
pub const CHECK_BUDGET: f64 = 0.15;

/// A check of the solid as it is built ([`build_checked`]): its judge (the core's own,
/// [`solid::judge`](super::solid::judge::judge), or one the caller gives), the share of the mesh's area the
/// faces it gives up may take at most, and the flow's step the rounds are told under (round k: "<step>.<k>").
pub struct Check<'a> {
    judge: Option<&'a dyn Fn(&Brep) -> Judged>,
    budget: f64,
    step: &'a str,
    /// The rounds told so far (bodies built apart number theirs on).
    told: Cell<usize>,
    /// Bodies are being built apart: their solids are put together at the widest of their tolerances, so none of them
    /// states a finer one ([`finer`]).
    apart: Cell<bool>,
}

impl<'a> Check<'a> {
    /// A check of the solid in memory, as its file would read back ([`solid::judge`](super::solid::judge::judge)), giving
    /// up at most `budget` of the mesh's area, its rounds told as sub-steps of `step`.
    pub fn new(budget: f64, step: &'a str) -> Self {
        Check { judge: None, budget, step, told: Cell::new(0), apart: Cell::new(false) }
    }

    /// [`Check::new`], by the caller's `judge` instead.
    pub fn by(judge: &'a dyn Fn(&Brep) -> Judged, budget: f64, step: &'a str) -> Self {
        Check { judge: Some(judge), ..Check::new(budget, step) }
    }

    /// The verdict on `brep`; its `blames` only where asked for.
    fn judge(&self, brep: &Brep, blames: bool, watch: &Watch) -> Result<Judged, Error> {
        let judged = match self.judge {
            Some(judge) => judge(brep),
            None => super::solid::judge::judged(brep, blames, watch)?,
        };
        watch.check()?;
        Ok(judged)
    }
}

/// Why the check's rounds ended ([`Checked`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Ended {
    /// No check asked for.
    NotChecked,
    /// The judge found the solid valid.
    Clean,
    /// No face it blamed had a face on a surface left to give up.
    NothingToGiveUp,
    /// A round's layout was refused.
    Refused,
    /// The next face to give up would pass the budget.
    Budget,
}

impl Ended {
    /// In words.
    pub fn says(self) -> &'static str {
        match self {
            Ended::NotChecked => "not checked",
            Ended::Clean => "the solid is valid",
            Ended::NothingToGiveUp => "no face blamed is left to give up",
            Ended::Refused => "a round was refused",
            Ended::Budget => "the next face would pass the area it may give up",
        }
    }
}

/// What a check did ([`build_checked`]): the rounds it judged, the faces it gave up and their mesh area (those its budget
/// does not limit too, [`CHECK_BUDGET`]), the mesh's area, why it ended (over bodies built apart: the sums, and the last of
/// the reasons in [`Ended`]'s order), and whether what it did is kept (the faces given up, or the finer tolerance stated,
/// [`build_checked`]): only where it ended [`Ended::Clean`]; otherwise the solid is the one first built, and `given_up` and
/// `area` say what the check gave up and went back on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Checked {
    pub rounds: usize,
    pub given_up: usize,
    pub area: f64,
    pub mesh_area: f64,
    pub ended: Ended,
    pub kept: bool,
}

impl Checked {
    /// None of it done, for a mesh of `mesh_area`.
    fn none(mesh_area: f64) -> Self {
        Checked { rounds: 0, given_up: 0, area: 0.0, mesh_area, ended: Ended::NotChecked, kept: false }
    }

    /// The share of the mesh's area given up (0 for a mesh of none).
    pub fn share(&self) -> f64 {
        if self.mesh_area > 0.0 { self.area / self.mesh_area } else { 0.0 }
    }

    /// Two bodies' checks as one.
    pub(super) fn and(self, o: Checked) -> Checked {
        Checked {
            rounds: self.rounds + o.rounds,
            given_up: self.given_up + o.given_up,
            area: self.area + o.area,
            mesh_area: self.mesh_area + o.mesh_area,
            ended: self.ended.max(o.ended),
            kept: self.kept || o.kept,
        }
    }
}

/// An edge from one vertex to another (they are the same on a closed one) along its curve.
pub struct Edge {
    pub start: usize,
    pub end: usize,
    pub curve: EdgeCurve,
}

/// An edge's curve, run from its start to its end.
pub enum EdgeCurve {
    /// From `origin` along the unit `dir`, `length` long.
    Line { origin: V3, dir: V3, length: f64 },
    /// Round `frame.axis` from `frame.ref_dir`.
    Circle { frame: Frame, radius: f64 },
    /// Clamped, non-rational; `knots` in full (each repeated as many times as it counts).
    BSpline { degree: usize, control: Vec<V3>, knots: Vec<f64> },
}

/// A face: its surface, whether its normal points out of the body's material (`same_sense`) or in, its boundary
/// loops of (edge, run forward), its body and its shell.
pub struct Face {
    pub surface: FaceSurface,
    pub same_sense: bool,
    /// Its boundary loops, each running with the face on its left seen from where its normal points. None: the face
    /// is the whole of its closed surface (a sphere or a torus, alone in its shell).
    pub loops: Vec<Vec<(usize, bool)>>,
    pub body: usize,
    pub shell: usize,
    /// The fitted (analytic) surface it lies on; None: a patch's face (`surface` a B-spline) or a planar facet of
    /// the mesh ([`Face::is_facet`] tells which).
    pub fit: Option<Surface>,
}

impl Face {
    /// Whether it lies on a surface of the painting: a fitted one or a patch.
    pub fn on_surface(&self) -> bool {
        self.fit.is_some() || matches!(self.surface, FaceSurface::BSpline { .. })
    }

    /// Whether it is a planar facet of the mesh: on no surface of the painting.
    pub fn is_facet(&self) -> bool {
        !self.on_surface()
    }
}

/// A closed shell of faces: of which body, and whether it is a void (it bounds a cavity in the body, its faces
/// facing into it) or the body's outer shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shell {
    pub body: usize,
    pub void: bool,
}

/// A face's surface placed by its frame (axis: a plane's normal, a cylinder's, cone's or torus's axis).
pub enum FaceSurface {
    Plane {
        frame: Frame,
    },
    Cylinder {
        frame: Frame,
        radius: f64,
    },
    /// Its radius where the frame's origin is, and its half angle.
    Cone {
        frame: Frame,
        radius: f64,
        half_angle: f64,
    },
    Sphere {
        frame: Frame,
        radius: f64,
    },
    Torus {
        frame: Frame,
        major: f64,
        minor: f64,
    },
    /// A patch's surface (nurbs.rs): clamped, non-rational, `count[0]` x `count[1]` control points, u outer
    /// (`control[i * count[1] + j]`), each way's knots in full. A face on it is never the whole of it.
    BSpline {
        degree: [usize; 2],
        count: [usize; 2],
        control: Vec<V3>,
        knots: [Vec<f64>; 2],
    },
}

/// A right-handed placement: its origin, unit axis, and unit reference direction square to the axis.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub origin: V3,
    pub axis: V3,
    pub ref_dir: V3,
}

impl Frame {
    /// At `origin` round `axis`, the reference direction `toward` made square to it; where `toward` has nothing
    /// square to the axis (along it, or of no length), a direction square to the axis.
    pub fn new(origin: V3, axis: V3, toward: V3) -> Frame {
        let square = sub(toward, scale(axis, dot(toward, axis)));
        let ref_dir = if norm(square) > 1e-14 { normalize(square) } else { perp(axis) };
        Frame { origin, axis, ref_dir }
    }
}

impl Brep {
    /// Faces on a surface: an analytic one or a patch ([`Face::on_surface`]).
    pub fn surface_faces(&self) -> usize {
        self.faces.iter().filter(|f| f.on_surface()).count()
    }
    /// Faces left as planar facets of the mesh.
    pub fn facet_faces(&self) -> usize {
        self.faces.len() - self.surface_faces()
    }
    /// Edges as lines, circles and B-splines.
    pub fn curve_counts(&self) -> [usize; 3] {
        let mut c = [0; 3];
        for e in &self.edges {
            c[match e.curve {
                EdgeCurve::Line { .. } => 0,
                EdgeCurve::Circle { .. } => 1,
                EdgeCurve::BSpline { .. } => 2,
            }] += 1;
        }
        c
    }
}

const NONE: usize = usize::MAX;

/// A face's surface as the layout asks it: a fitted (analytic) one, or a patch, which is asked through its nearest
/// point (nurbs.rs). A patch meets nothing in a known curve, and is the same as nothing but itself.
#[derive(Clone, Copy, Debug)]
pub enum On<'a> {
    /// A fitted surface.
    Fitted(Surface),
    /// A patch, or a linear extrusion: one straight along a direction.
    Patch(&'a Nurbs),
}

impl On<'_> {
    /// The signed distance from it.
    fn distance(&self, x: V3) -> f64 {
        match self {
            On::Fitted(s) => s.distance(x),
            On::Patch(n) => n.distance(x),
        }
    }

    /// Its unit normal at the point nearest `x`.
    fn normal(&self, x: V3) -> V3 {
        match self {
            On::Fitted(s) => s.normal(x),
            On::Patch(n) => n.normal(x),
        }
    }

    /// Its signed distance and normal at `x` together: a fitted surface's as [`On::distance`] and [`On::normal`] give
    /// them, a patch's from the one nearest point (one search where two would be two).
    fn foot(&self, x: V3) -> (f64, V3) {
        match self {
            On::Fitted(s) => (s.distance(x), s.normal(x)),
            On::Patch(n) => n.nearest(x, None).map_or((f64::NAN, [0.0, 0.0, 1.0]), |f| (f.distance, f.normal)),
        }
    }

    /// Its kind; None for a patch.
    fn kind(&self) -> Option<Kind> {
        match self {
            On::Fitted(s) => Some(s.kind()),
            On::Patch(_) => None,
        }
    }

    /// The fitted surface; None for a patch.
    fn fitted(&self) -> Option<Surface> {
        match self {
            On::Fitted(s) => Some(*s),
            On::Patch(_) => None,
        }
    }
}

/// Whether two faces' surfaces are one ([`coincide`]): two fitted ones alike, or one patch (the same patch in two
/// groups).
fn same_on(a: &On, b: &On) -> bool {
    match (a, b) {
        (On::Fitted(a), On::Fitted(b)) => coincide(a, b),
        (On::Patch(a), On::Patch(b)) => std::ptr::eq(*a, *b) || a == b,
        _ => false,
    }
}

/// The way through the points `p` in steps longer than `tol`, by their places in `p`: from its first point, each time on to
/// the first one farther than `tol` from the last one taken, and to its end, which none taken after the first lies within
/// `tol` of. Each point passed over lies within `tol` of the one taken before it or, where the way comes to its end, of that.
fn strides(p: &[V3], tol: f64, watch: &Watch) -> Vec<usize> {
    let end = match p.len() {
        0 => return Vec::new(),
        1 => return vec![0],
        n => n - 1,
    };
    let apart = |i: usize, j: usize| norm(sub(p[i], p[j])) > tol;
    let (mut at, mut from) = (vec![0], 0);
    for i in watch.watched(1..end) {
        if apart(from, i) {
            at.push(i);
            from = i;
        }
    }
    // what is taken beside the end goes, and the way from there on is taken again, by the points that are not beside it
    while at.len() > 1 && at.last().is_some_and(|&i| !apart(i, end)) && !watch.ticks(1) {
        at.pop();
    }
    from = at.last().copied().unwrap_or(0);
    for i in watch.watched(from + 1..end) {
        if apart(from, i) && apart(i, end) {
            at.push(i);
            from = i;
        }
    }
    at.push(end);
    at
}

/// Whether the points of `way`, one after another, lie within `tol` of the line through the points `on`, none before the one
/// before it.
fn runs_along(way: impl Iterator<Item = V3>, on: &[V3], tol: f64, watch: &Watch) -> bool {
    let mut from = 0;
    watch.watched(way).all(|x| {
        while let Some(&[a, b]) = on.get(from..from + 2) {
            if segment_distance(x, a, b) <= tol {
                return true;
            }
            if watch.ticks(1) {
                return false;
            }
            from += 1;
        }
        false
    })
}

/// The way `at` through the points `p` ([`strides`]) without its folds: where it turns back, and back again beside where it
/// turned before, or began, and then passes over the same ground. The vertices of the two turns would stand on each other, so
/// the way runs straight on from the first: what it leaves out lies within `tol` of it. A fold of another shape stays, its
/// vertices beside each other as the mesh has them. One at most is left out at each turn, so that no stretch is run along
/// again and again.
fn unfold(p: &[V3], at: &[usize], tol: f64, watch: &Watch) -> Vec<usize> {
    let point = |i: &usize| p[*i];
    let beside = |i: usize, j: usize| norm(sub(p[i], p[j])) <= tol;
    let mut out: Vec<usize> = Vec::with_capacity(at.len());
    // where in `out` the way begins, and each of its turns
    let mut ends: Vec<usize> = Vec::new();
    for (k, &i) in watch.watched(at.iter().enumerate()) {
        let runs_on = at.get(k + 1).zip(out.last()).is_some_and(|(&next, &last)| !back(p[last], p[i], p[next]));
        out.push(i);
        if runs_on {
            continue;
        }
        if let [.., a, b, c] = ends[..]
            && beside(out[a], out[c])
            // where the way on leaves the turn they have in common
            && let Some(next) = watch.watched(c + 1..out.len()).find(|&n| !beside(out[a], out[n]))
        {
            let on: Vec<V3> = std::iter::once(p[out[a]]).chain(watch.watched(&out[next..]).map(point)).collect();
            if runs_along(out[a..=b].iter().map(point), &on, tol, watch) && runs_along(out[b..=c].iter().rev().map(point), &on, tol, watch) {
                out.drain(a + 1..next);
                ends.truncate(ends.len() - 2);
            }
        }
        ends.push(out.len() - 1);
    }
    out
}

/// The points of the way through `p` that stay where it turns back, by their places: [`strides`], without the folds
/// ([`unfold`]), twice from either end on, as one left out may bring out another.
fn steps(p: &[V3], tol: f64, watch: &Watch) -> Vec<usize> {
    let mut at = strides(p, tol, watch);
    if watch.watched(at.windows(3)).filter(|w| back(p[w[0]], p[w[1]], p[w[2]])).nth(1).is_some() {
        for _ in 0..4 {
            at = unfold(p, &at, tol, watch);
            at.reverse();
        }
    }
    at
}

/// Whether the way through the points `p`, `at` its steps ([`steps`]), comes round to its first point with fewer than three
/// apart on it: a loop no more than some two steps across, or a needle as thin. By its steps it would run to a point and
/// back along one line, or nowhere.
fn collapses(p: &[V3], at: &[usize]) -> bool {
    p.first() == p.last() && at.len() < 4
}

/// Whether a way turns by more than a right angle at `b`, coming from `a` and going on to `c`.
fn back(a: V3, b: V3, c: V3) -> bool {
    dot(sub(b, a), sub(c, b)) < 0.0
}

/// Where the way through the points `p` turns back ([`back`]), taken in steps longer than `tol` ([`steps`]), by their
/// places in `p`: none at its ends, but where it runs `round` to its first point again, which may be one (as place 0). None
/// round a loop too small for its steps ([`collapses`]).
///
/// Where a tube touches a cylinder, the facets along the line they touch in lie on both, and the border may step from one
/// row of them back to the one beside it. One smooth curve through such a step turns back too, which a reader refuses:
/// the border has a vertex there, and an edge on either side. A step back within `tol` has none, as its vertices would
/// stand on each other: the edge runs on past it ([`steady`]), and past a longer one that ends beside another turn.
fn turns(p: &[V3], round: bool, tol: f64, watch: &Watch) -> Vec<usize> {
    let at = steps(p, tol, watch);
    let mut out = Vec::new();
    if collapses(p, &at) {
        return out;
    }
    if round
        && let [first, second, .., before, _] = at[..]
        && back(p[before], p[first], p[second])
    {
        out.push(first);
    }
    out.extend(watch.watched(at.windows(3)).filter(|w| back(p[w[0]], p[w[1]], p[w[2]])).map(|w| w[1]));
    out
}

/// The points an edge through `p` is drawn by: all of them, or where the way through them turns back those it has in
/// steps longer than `tol` ([`steps`]). A curve through the others would turn back on itself there; each of them lies
/// within `tol` of one that stays, or is left out with a fold. All of them, too, round a loop too small for its steps
/// ([`collapses`]).
fn steady<'a>(p: &'a [V3], tol: f64, watch: &Watch) -> Cow<'a, [V3]> {
    if watch.watched(p.windows(3)).any(|w| back(w[0], w[1], w[2])) {
        let at = steps(p, tol, watch);
        if !collapses(p, &at) {
            return Cow::Owned(at.into_iter().filter_map(|i| p.get(i).copied()).collect());
        }
    }
    Cow::Borrowed(p)
}

/// The curve two faces' surfaces are known to meet in ([`Curve::meeting`]): fitted ones only.
fn meeting_curve(a: &On, b: &On, p: &[V3], tol: f64, watch: &Watch) -> Option<Curve> {
    match (a, b) {
        (On::Fitted(a), On::Fitted(b)) => Curve::meeting(a, b, p, tol, watch),
        _ => None,
    }
}

/// A face on a surface it may keep: its surface, whether its fit is only doubtful, and its facets.
struct Candidate<'a> {
    surface: On<'a>,
    doubtful: bool,
    tris: Vec<usize>,
}

/// The topology and geometry of one choice of faces.
struct Layout<'a> {
    /// Each face's surface (None: a facet).
    surfaces: Vec<Option<On<'a>>>,
    /// Each face's surface for its edges: its own, or a facet's plane ([`facet_normal`]).
    geo: Vec<Option<On<'a>>>,
    tri_face: Vec<usize>,
    pos: Vec<V3>,
    /// Each edge's points, start to end, on both its faces' surfaces.
    edges: Vec<Vec<V3>>,
    /// Each edge's curve where its surfaces' intersection is a known line or circle.
    known: Vec<Option<Curve>>,
    /// Each edge's two surfaces, where both faces have one.
    on: Vec<Option<[On<'a>; 2]>>,
    /// Each edge between two faces on one surface: the polyline through its points.
    same: Vec<bool>,
    /// Each edge's end vertices in the mesh.
    ends: Vec<(usize, usize)>,
    /// Each edge's end vertices in the solid: the fans round its mesh vertices (by each fan's first half-edge).
    fan_ends: Vec<(usize, usize)>,
    /// Each face's loops of (edge, forward).
    loops: Vec<Vec<Vec<(usize, bool)>>>,
}

/// The B-rep of a closed, consistently oriented mesh; an error names what is wrong with one that is not.
pub fn build(mesh: &Mesh, painted: &Painted) -> Result<Brep, String> {
    build_watched(mesh, painted, &Watch::none()).map_err(|e| e.to_string())
}

/// The steps of [`build_watched`], each a step of [`Stage::Building`].
const BUILDING_STEPS: usize = 4;

/// [`build`], watched: it stops when `watch` says to, and tells it each step done (welded, oriented, laid out,
/// assembled).
///
/// # Errors
/// [`Error::Cancelled`] when the watch said to stop; [`Error::Refused`] for what build refuses.
pub fn build_watched(mesh: &Mesh, painted: &Painted, watch: &Watch) -> Result<Brep, Error> {
    let step = |k: usize| -> Result<(), Error> {
        watch.check()?;
        watch.progress(Stage::Building, k, BUILDING_STEPS);
        Ok(())
    };
    build_stepped(mesh, painted, None, watch, &step).map(|(b, _)| b)
}

/// [`build_watched`], checked: once built, the solid is judged by `check`'s judge, and the faces on surfaces it
/// blames are given up (left as facets) and the solid built again, round by round, until the judge finds it valid,
/// no face it blames is left to give up (nothing blamed, or no face on a surface at what it blames), or the next would pass the share of the mesh's area the check may give up
/// (that one not given up). Each round gives up, for each blame in the judge's order, the weakest face on a surface
/// among those it lies at (doubtful first, then the least mesh area), else among those beside it, a face once a
/// round; the faces' other rounds' work (the facets welded and merged, the vertices moved onto the surfaces that
/// stay) is kept. All or nothing: unless the judge ends finding it valid, the solid is the one first built, none of
/// the check's give-ups kept.
///
/// What is off the mesh ([`Brep::off_mesh`]) is blamed as well, whatever the judge says: a valid solid may not be the
/// part. It is blamed first, and alone in its round, as faces carried off the mesh are what much else the judge finds
/// comes of. Where giving up more does not bring a solid the judge finds valid onto the mesh, the first such is kept.
///
/// Before any face is given up, a solid not valid that has an edge whose ends lie within its tolerance is judged once
/// more, the same solid stating a tolerance a little under the least such distance: the tolerance is the mesh's (how
/// far its vertices may be off), and a model may have edges shorter than that, whose ends it would make one point.
/// Found valid so, that is the solid (and `Checked::kept`); otherwise its tolerance is as it was. Not of bodies built
/// apart. Each round is told as a sub-step of the check's step. With the solid, what the check
/// did.
///
/// # Errors
/// As [`build_watched`]; a round after the first that is refused leaves the solid as first built.
pub fn build_checked(mesh: &Mesh, painted: &Painted, check: &Check, watch: &Watch) -> Result<(Brep, Checked), Error> {
    let step = |k: usize| -> Result<(), Error> {
        watch.check()?;
        watch.progress(Stage::Building, k, BUILDING_STEPS);
        Ok(())
    };
    build_stepped(mesh, painted, Some(check), watch, &step)
}

/// The share of the least distance between an edge's two ends that [`finer`] states.
const UNDER_THE_SHORTEST: f64 = 0.9;

/// A tolerance under which every edge's two ends are two points, and so are a vertex of one loop of a face and one of another
/// (the two rims of a round wall, as near as it is low), where the solid's own is too wide for that: a little under the
/// least distance between them. None where its own will do, or two of them are one point.
fn finer(brep: &Brep, watch: &Watch) -> Option<f64> {
    let at = |v: usize| brep.vertices.get(v).copied();
    let apart = |e: &Edge| Some(norm(sub(at(e.start)?, at(e.end)?)));
    let mut least = watch.watched(&brep.edges).filter(|e| e.start != e.end).filter_map(apart).fold(f64::INFINITY, f64::min);
    for f in watch.watched(&brep.faces).filter(|f| f.loops.len() > 1) {
        least = loops_apart(brep, f, least.min(brep.tolerance), watch).unwrap_or(least);
    }
    (least > 0.0 && least <= brep.tolerance).then_some(UNDER_THE_SHORTEST * least)
}

/// The least distance between a vertex of one of the face's loops and a vertex of another, where that is `within` or less.
/// (One vertex in both is no distance.)
fn loops_apart(brep: &Brep, face: &Face, within: f64, watch: &Watch) -> Option<f64> {
    // the vertices of each loop, by their place along the axis they spread the most on: a sweep along it
    let mut held = watch.charge("a face's vertices by their places");
    let mut of: Vec<(V3, usize, usize)> = Vec::new();
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for (l, run) in watch.watched(face.loops.iter().enumerate()) {
        for &(e, along) in watch.watched(run) {
            let Some(v) = brep.edges.get(e).map(|e| if along { e.start } else { e.end }) else { continue };
            let Some(&p) = brep.vertices.get(v) else { continue };
            for k in 0..3 {
                (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
            }
            of.push((p, l, v));
        }
        if held.set(vec_bytes(&of)) {
            return None;
        }
    }
    let long = (0..3).max_by(|&i, &j| (hi[i] - lo[i]).total_cmp(&(hi[j] - lo[j])))?;
    of.sort_by(|a, b| a.0[long].total_cmp(&b.0[long]).then(a.2.cmp(&b.2)));
    let mut least = None;
    for (i, a) in watch.watched(of.iter().enumerate()) {
        let reach = least.unwrap_or(within);
        for b in watch.watched(&of[i + 1..]).take_while(|b| b.0[long] - a.0[long] <= reach).filter(|b| b.1 != a.1 && b.2 != a.2) {
            let d = norm(sub(a.0, b.0));
            if d <= least.unwrap_or(within) {
                least = Some(d);
            }
        }
    }
    least
}

/// The bytes a solid holds.
fn brep_bytes(b: &Brep) -> usize {
    let loops: usize = b.faces.iter().map(|f| f.loops.iter().map(|l| size_of_val(l) + l.len() * size_of::<(usize, bool)>()).sum::<usize>()).sum();
    vec_bytes(&b.shells) + vec_bytes(&b.vertices) + vec_bytes(&b.edges) + vec_bytes(&b.faces) + vec_bytes(&b.facet_face) + loops
}

/// One body of a mesh painted body by body, to be built on its own ([`build_apart`]).
pub struct Apart<'a> {
    /// The body's facets alone, a mesh of their own at the body's own tolerance.
    pub mesh: &'a Mesh,
    /// Those facets in the whole mesh, in the order the body's mesh has them.
    pub facets: &'a [usize],
    /// Its groups in the whole mesh's painting (`Painted::groups`).
    pub groups: std::ops::Range<usize>,
}

/// The solid of a mesh painted body by body (`painted`: the whole mesh's painting): each body built on its own, of
/// its own mesh ([`build_watched`]: its vertices paired by its own size, its faces and edges meeting within its own
/// tolerance, its groups judged by it), and the bodies' solids put together into one, the bodies in the order
/// given. Its tolerance is the widest of the bodies'; `Brep::facet_face` is by the whole mesh's facets.
///
/// # Errors
/// [`Error::Cancelled`] when the watch said to stop; [`Error::Refused`] ("body <n>: ..") for what build refuses of
/// a body alone (its facets are not a solid by their own size's measure): the caller may build the mesh whole.
pub fn build_apart(painted: &Painted, bodies: &[Apart], watch: &Watch) -> Result<Brep, Error> {
    built_apart(painted, bodies, None, watch).map(|(b, _)| b)
}

/// [`build_apart`], each body checked on its own ([`build_checked`]: by its own mesh's area); with what the checks
/// did, together.
///
/// # Errors
/// As [`build_apart`].
pub fn build_apart_checked(painted: &Painted, bodies: &[Apart], check: &Check, watch: &Watch) -> Result<(Brep, Checked), Error> {
    check.apart.set(true);
    let built = built_apart(painted, bodies, Some(check), watch);
    check.apart.set(false);
    built
}

/// [`build_apart_checked`], the bodies' solids left apart: one a body, in the order given, each with what its check did.
/// A body is what [`build_checked`] makes of it alone: at its own tolerance (or the finer one its check found it valid
/// at), its `facet_face` by its own mesh's facets, and repaired or not whatever comes of the others.
///
/// # Errors
/// As [`build_apart`].
pub fn build_each_checked(painted: &Painted, bodies: &[Apart], check: &Check, watch: &Watch) -> Result<Vec<(Brep, Checked)>, Error> {
    let mut made = Vec::with_capacity(bodies.len());
    let mut kept = 0;
    each_apart(painted, bodies, Some(check), 0, watch, &mut |_, one, done| {
        kept += brep_bytes(&one);
        made.push((one, done));
        kept
    })?;
    Ok(made)
}

/// [`build_apart`], each body checked by `check` where there is one.
fn built_apart(painted: &Painted, bodies: &[Apart], check: Option<&Check>, watch: &Watch) -> Result<(Brep, Checked), Error> {
    let count = painted.owner.len();
    let mut checked = Checked::none(0.0);
    let mut all = Brep {
        tolerance: 0.0,
        bodies: 0,
        shells: Vec::new(),
        vertices: Vec::new(),
        edges: Vec::new(),
        faces: Vec::new(),
        demoted: 0,
        demotions: Vec::new(),
        mesh_volume: 0.0,
        facet_face: vec![NONE; count],
    };
    let first = brep_bytes(&all);
    each_apart(painted, bodies, check, first, watch, &mut |b, one, done| {
        checked = checked.and(done);
        // its vertices, edges, faces, shells and bodies after the ones before it
        let (v0, e0, f0, s0, b0) = (all.vertices.len(), all.edges.len(), all.faces.len(), all.shells.len(), all.bodies);
        all.tolerance = all.tolerance.max(one.tolerance);
        all.bodies += one.bodies;
        all.demoted += one.demoted;
        all.mesh_volume += one.mesh_volume;
        all.vertices.extend(one.vertices);
        all.shells.extend(one.shells.into_iter().map(|s| Shell { body: b0 + s.body, void: s.void }));
        for e in watch.watched(one.edges) {
            all.edges.push(Edge { start: v0 + e.start, end: v0 + e.end, curve: e.curve });
        }
        for f in watch.watched(one.faces) {
            let loops = f.loops.into_iter().map(|l| l.into_iter().map(|(e, forward)| (e0 + e, forward)).collect()).collect();
            all.faces.push(Face { loops, body: b0 + f.body, shell: s0 + f.shell, ..f });
        }
        for d in watch.watched(one.demotions) {
            all.demotions.push(Demotion { faces: d.faces.into_iter().map(|f| f0 + f).collect(), ..d });
        }
        for (&t, &f) in watch.watched(b.facets.iter().zip(&one.facet_face)) {
            if let (Some(at), true) = (all.facet_face.get_mut(t), f != NONE) {
                *at = f0 + f;
            }
        }
        brep_bytes(&all)
    })?;
    // all or nothing: a body repaired while another is not, the bodies are built again unchecked
    if checked.kept && checked.ended != Ended::Clean {
        drop(all);
        let (all, _) = built_apart(painted, bodies, None, watch)?;
        return Ok((all, Checked { kept: false, ..checked }));
    }
    Ok((all, checked))
}

/// Each body's solid, built on its own of its own mesh ([`build_apart`]) and checked by `check` where there is one,
/// given to `take` in the order of `bodies` with what its check did. `take` returns the bytes it keeps of the bodies
/// so far; it keeps `kept` before the first.
fn each_apart(
    painted: &Painted,
    bodies: &[Apart],
    check: Option<&Check>,
    mut kept: usize,
    watch: &Watch,
    take: &mut dyn FnMut(&Apart, Brep, Checked) -> usize,
) -> Result<(), Error> {
    let mut held = watch.charge("the solid's bodies");
    // each facet of the mesh in its body's mesh
    let mut local = vec![NONE; painted.owner.len()];
    if held.set(vec_bytes(&local)) {
        watch.check()?;
    }
    for b in watch.watched(bodies) {
        for (l, &t) in watch.watched(b.facets.iter().enumerate()) {
            if let Some(at) = local.get_mut(t) {
                *at = l;
            }
        }
    }
    watch.check()?;
    for (k, b) in watch.watched(bodies.iter().enumerate()) {
        // its painting: its groups, their facets its mesh's
        let mut own = Painted { owner: vec![-1; b.mesh.count], ..Painted::default() };
        for g in watch.watched(painted.groups.get(b.groups.clone()).unwrap_or(&[])) {
            let id = own.groups.len();
            let tris: Vec<usize> = watch.watched(&g.tris).filter_map(|&t| local.get(t).copied()).filter(|&l| l < b.mesh.count).collect();
            for &l in watch.watched(&tris) {
                own.owner[l] = id as i64;
            }
            own.groups.push(super::painting::Group {
                id,
                tris,
                surface: g.surface,
                patch: g.patch.clone(),
                max_deviation: g.max_deviation,
                tol: g.tol,
            });
        }
        own.unpainted = watch.watched(&own.owner).filter(|&&o| o < 0).count();
        let painting: usize = own.groups.iter().map(|g| size_of_val(g) + g.tris.len() * size_of::<usize>()).sum();
        if held.set(vec_bytes(&local) + painting + vec_bytes(&own.owner) + kept) {
            watch.check()?;
        }
        watch.check()?;
        let step = |s: usize| -> Result<(), Error> {
            watch.check()?;
            watch.progress(Stage::Building, k * BUILDING_STEPS + s, bodies.len() * BUILDING_STEPS);
            Ok(())
        };
        kept = match build_stepped(b.mesh, &own, check, watch, &step) {
            Ok((one, done)) => take(b, one, done),
            Err(Error::Refused(why)) => return Err(Error::Refused(format!("body {}: {why}", k + 1))),
            Err(e) => return Err(e),
        };
        watch.check()?;
    }
    Ok(())
}

/// [`build_watched`], each step done told to `step` (1: welded, 2: oriented, 3: laid out, 4: assembled).
///
/// Facet vertices closer than the tolerance are merged as the faces are laid out ([`merge::merge_close`]); should
/// the facets so merged give a solid build refuses, it is built from the facets as they were welded instead.
///
/// With a check that may give faces up, a corner of surfaces all but tangent is laid beside where they meet ([`snap_beside`]) before a face is
/// given up for it. A solid that so ends valid with faces lost all the same is built a second time without, and that
/// one is taken where it is valid and leaves no more of the mesh as facets. The second is built only until it has lost
/// more than the first: what it gives up it never takes back. It is done without where the quota has no room for both.
fn build_stepped(
    mesh: &Mesh,
    painted: &Painted,
    check: Option<&Check>,
    watch: &Watch,
    step: &dyn Fn(usize) -> Result<(), Error>,
) -> Result<(Brep, Checked), Error> {
    let way = Way { beside: check.is_some_and(|c| c.budget > 0.0), ..Way::default() };
    let built = build_laid(mesh, painted, check, &way, watch, step);
    if !way.beside || !way.wanted.get() {
        return built;
    }
    let plain = Way::default();
    let (brep, done) = match built {
        Ok((brep, done)) if done.ended == Ended::Clean => (brep, Checked { kept: true, ..done }),
        // not repaired so: as if no corner had been laid beside
        Ok((brep, Checked { rounds, .. })) => {
            drop(brep);
            let (brep, done) = build_laid(mesh, painted, check, &plain, watch, &|_| watch.check())?;
            return Ok((brep, Checked { rounds: rounds + done.rounds, ..done }));
        }
        Err(Error::Refused(_)) => return build_laid(mesh, painted, check, &plain, watch, &|_| watch.check()),
        Err(e) => return Err(e),
    };
    let first = way.lost.get();
    if first == 0.0 {
        return Ok((brep, done));
    }
    let plain = Way { most: first, ..plain };
    let second = watch.if_it_fits(|within| {
        let mut held = within.charge("the solid as first built");
        held.set(brep_bytes(&brep));
        within.check()?;
        match build_laid(mesh, painted, check, &plain, within, &|_| within.check()) {
            Err(Error::Refused(_)) => Ok(None),
            built => built.map(Some),
        }
    })?;
    let Some((other, again)) = second.flatten() else { return Ok((brep, done)) };
    let rounds = done.rounds + again.rounds;
    let better = again.ended == Ended::Clean && !plain.passed.get();
    Ok(if better { (other, Checked { rounds, ..again }) } else { (brep, Checked { rounds, ..done }) })
}

/// How [`build_laid`] lays a solid's corners out, and what it tells of the solid it last set out to build ([`faces_of`]).
struct Way {
    /// Corners laid beside where their surfaces meet, where a face would be lost without ([`Beside`]).
    beside: bool,
    /// The build ends once the faces it has given up take more of the mesh's area than this, refused and `passed` set.
    most: f64,
    passed: Cell<bool>,
    /// Told that some corner was laid beside.
    wanted: Cell<bool>,
    /// The mesh area of the faces given up (those of the solid returned, where it ended clean).
    lost: Cell<f64>,
}

impl Default for Way {
    fn default() -> Self {
        Way { beside: false, most: f64::INFINITY, passed: Cell::default(), wanted: Cell::default(), lost: Cell::default() }
    }
}

impl Way {
    /// Nothing told yet: what an attempt given up before this one told says nothing of it.
    fn begin(&self) {
        self.passed.set(false);
        self.wanted.set(false);
        self.lost.set(0.0);
    }
}

/// [`build_stepped`]'s solid, its corners laid out in one `way`.
fn build_laid(
    mesh: &Mesh,
    painted: &Painted,
    check: Option<&Check>,
    way: &Way,
    watch: &Watch,
    step: &dyn Fn(usize) -> Result<(), Error>,
) -> Result<(Brep, Checked), Error> {
    // the welded facets (held by `_facets` while the solid is built), each in its body, outward
    let Topology { verts, tv, src, body, twin, bodies, shell, shells, volume: mesh_volume, tol, held: _facets } = topology(mesh, watch, step)?;
    // each step told once: built again from the facets as welded, the steps laid out and assembled are not told twice
    let told = Cell::new(2);
    let once = |k: usize| -> Result<(), Error> {
        if k > told.get() {
            told.set(k);
            step(k)
        } else {
            watch.check()
        }
    };
    let facets = merge::Facets { tv, src, body, shell, twin };
    let mut original = None;
    let whole = (bodies, shells.clone(), mesh_volume);
    match faces_of(mesh, painted, &verts, facets, whole, tol, (Some(&mut original), check, way), watch, &once) {
        Err(Error::Refused(_)) if original.is_some() && !way.passed.get() => {
            let Some(welded) = original else { return Err(Error::Cancelled) };
            let mut held = watch.charge("the solid's facets as welded");
            held.set(welded.bytes());
            watch.check()?;
            faces_of(mesh, painted, &verts, welded, (bodies, shells, mesh_volume), tol, (None, check, way), watch, &once)
        }
        built => built,
    }
}

/// The solid of the welded facets `f`: the faces that keep their surfaces chosen, laid out and assembled. With
/// `original` (Some), facet vertices closer than the tolerance are merged, and the first merge keeps the facets as
/// they were in it. With `check` (Some), the solid is judged and built again round by round ([`build_checked`]).
#[allow(clippy::too_many_arguments)] // the mesh and its painting, the welded facets and the solid's whole, the watch
fn faces_of(
    mesh: &Mesh,
    painted: &Painted,
    verts: &[V3],
    mut f: merge::Facets,
    (bodies, shells, mesh_volume): (usize, Vec<Shell>, f64),
    tol: f64,
    (mut original, check, way): (Option<&mut Option<merge::Facets>>, Option<&Check>, &Way),
    watch: &Watch,
    step: &dyn Fn(usize) -> Result<(), Error>,
) -> Result<(Brep, Checked), Error> {
    // each mesh facet's facets here (a facet a sliver was split into is two)
    let sources = |src: &[usize]| -> Vec<Vec<usize>> {
        let mut at: Vec<Vec<usize>> = vec![Vec::new(); mesh.count];
        for (t, &m) in watch.watched(src.iter().enumerate()) {
            if let Some(a) = at.get_mut(m) {
                a.push(t);
            }
        }
        at
    };
    let mut at = sources(&f.src);
    let mut held = watch.charge("the solid's facets' sources");
    held.set(vec_bytes(&at) + f.src.len() * size_of::<usize>());
    watch.check()?;

    // the faces that may keep a surface: each group on one it holds, one per connected part; a facet two groups name
    // is the first's (a painting's groups share none)
    let mut cands = Vec::new();
    let mut taken = vec![false; mesh.count];
    held.set(vec_bytes(&at) + f.src.len() * size_of::<usize>() + vec_bytes(&taken));
    for g in watch.watched(&painted.groups) {
        // its surface canonical (a cone's half angle in (0, pi/2)), or its patch; one with neither is no candidate
        let (surface, verdict) = match (g.surface, &g.patch) {
            (Some(s), _) => {
                let Some(s) = canonical(s) else { continue };
                (On::Fitted(s), Verdict::of(g.max_deviation / mesh.diagonal, mesh.on_rel))
            }
            // a patch judged by its own tolerance, as it was fitted to (never below the mesh's)
            (None, Some(n)) => {
                let own = g.tol.map_or(mesh.on_rel, |t| (t / mesh.diagonal).max(mesh.on_rel));
                (On::Patch(n), Verdict::of(g.max_deviation / mesh.diagonal, own))
            }
            (None, None) => continue,
        };
        if verdict == Verdict::Off {
            continue;
        }
        if watch.watched(&g.tris).any(|&t| t >= mesh.count) {
            return Err(String::from("a group names a facet the mesh has not").into());
        }
        for part in watch.watched(mesh.parts(&g.tris, watch)) {
            let mine = |t: &&usize| !std::mem::replace(&mut taken[**t], true);
            let tris: Vec<usize> = watch.watched(part.iter()).filter(mine).flat_map(|&t| at[t].iter().copied()).collect();
            // a face is one shell's, so one body's: bodies touching face to face (a ring on a rod) have their faces
            // on one surface, painted as one group
            let mut by_shell: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
            for &t in watch.watched(&tris) {
                by_shell.entry(f.shell.get(t).copied().unwrap_or(NONE)).or_default().push(t);
            }
            for tris in watch.watched(by_shell.into_values()) {
                // a cone turned to the nappe its facets lie on
                let surface = match surface {
                    On::Fitted(s) => {
                        On::Fitted(facing(s, watch.watched(&tris).flat_map(|&t| f.tv[t].map(|i| verts.get(i as usize).copied().unwrap_or_default()))))
                    }
                    patch => patch,
                };
                cands.push(Candidate { surface, doubtful: verdict == Verdict::Maybe, tris });
            }
        }
    }
    // a face its neighbours' surfaces do not meet near the mesh becomes facets, the weaker of two first; where they
    // missed, by candidate; a face a check blames, the same, the defect's kind its reason and its place where
    let mut keep = vec![true; cands.len()];
    // each one's mesh area (its facets' share of their mesh facets'), and whether too much is lost by now
    let share = |&t: &usize| -> Option<f64> {
        let m = *f.src.get(t)?;
        Some(mesh.areas.get(m)? / at.get(m)?.len().max(1) as f64)
    };
    let areas: Vec<f64> = watch.watched(&cands).map(|c| watch.watched(&c.tris).filter_map(share).sum()).collect();
    way.begin();
    let passed = |keep: &[bool]| -> bool {
        let lost: f64 = watch.watched(keep.iter().zip(&areas)).filter(|(k, _)| !**k).map(|(_, a)| a).sum();
        way.lost.set(lost);
        way.passed.set(lost > way.most);
        way.passed.get()
    };
    let mut missed: Vec<Option<V3>> = vec![None; cands.len()];
    let mut reason: Vec<Reason> = vec![Reason::Missed; cands.len()];
    // each vertex where the layout moved it onto its faces' surfaces, kept from round to round: a face given up changes
    // the surfaces only at its own facets' corners, which are moved again (None: to be moved)
    let mut snapped: Vec<Option<V3>> = vec![None; verts.len()];
    let mut beside = Beside::of(way, verts.len(), cands.len());
    let beside_bytes = beside.bytes() + vec_bytes(&areas);
    let mut held_snapped = watch.charge("the solid's rounds");
    held_snapped.set(vec_bytes(&snapped) + beside_bytes);
    // the fans round the vertices, and each vertex's facets, which no choice of faces changes (merged vertices do:
    // they are made again)
    let mut fan = fans(&f.tv, &f.twin, watch);
    held_snapped.set(vec_bytes(&snapped) + vec_bytes(&fan) + beside_bytes);
    let mut around = Around::of(&f.tv, verts.len(), watch);
    let rounds = |snapped: &Vec<Option<V3>>, fan: &Vec<usize>, around: &Around| {
        vec_bytes(snapped) + vec_bytes(fan) + vec_bytes(&around.start) + vec_bytes(&around.facets) + beside_bytes
    };
    held_snapped.set(rounds(&snapped, &fan, &around));
    // what the merges keep from round to round
    let mut merges = merge::Merges::default();
    let mut held_merges = watch.charge("the solid's merged vertices");
    // the check's rounds: the mesh's area, and each candidate's (its facets' share of their mesh facets')
    let mesh_area: f64 = watch.watched(&mesh.areas).sum();
    let mut checked = Checked::none(mesh_area);
    // the area of the faces given up that the budget limits
    let mut limited = 0.0;
    let mut picked = vec![false; if check.is_some() { cands.len() } else { 0 }];
    let mut held_check = watch.charge("the solid's check");
    // the solid as first built, with none of the check's give-ups: the one returned unless the check repairs it
    let mut first: Option<Brep> = None;
    // the first solid the judge found valid, where some of it was still off the mesh, with the faces given up by then
    // and their area: returned where giving up more does not bring it onto the mesh
    let mut sound: Option<(Brep, usize, f64)> = None;
    let mut first_sound = false;
    // a round's solid was valid stating a finer tolerance: the later rounds' are asked so too
    let mut fine_before = false;
    let kept_bytes = |picked: &Vec<bool>, first: &Option<Brep>, sound: &Option<(Brep, usize, f64)>| {
        vec_bytes(picked) + first.as_ref().map_or(0, brep_bytes) + sound.as_ref().map_or(0, |(b, ..)| brep_bytes(b))
    };
    loop {
        let round = check.map(|c| {
            c.told.set(c.told.get() + 1);
            watch.begin(format!("{}.{}", c.step, c.told.get()), "round")
        });
        // the round: laid out (merges included) and assembled, and each face's candidate
        let built = (|| -> Result<(Brep, Vec<usize>), Error> {
            // the borders between the faces, brought up to date for each face given up
            let mut borders: Option<Borders> = None;
            let mut held_borders = watch.charge("the solid's borders");
            let (layout, cand_of) = loop {
                watch.check()?;
                let mut tri_face = vec![NONE; f.tv.len()];
                let mut surfaces = Vec::new();
                let mut cand_of = Vec::new();
                for (c, cand) in watch.watched(cands.iter().enumerate()).filter(|(c, _)| keep[*c]) {
                    for &t in watch.watched(&cand.tris) {
                        tri_face[t] = surfaces.len();
                    }
                    surfaces.push(Some(cand.surface));
                    cand_of.push(c);
                }
                for face in watch.watched(tri_face.iter_mut()).filter(|face| **face == NONE) {
                    *face = surfaces.len();
                    surfaces.push(None);
                    cand_of.push(NONE);
                }
                // stopped, the layout may fail for want of what it did not reach: the watch says why first
                let on = |t: usize| tri_face.get(t).copied().filter(|&g| matches!(surfaces.get(g), Some(Some(_))));
                let now = borders.get_or_insert_with(|| Borders::of(&f.tv, &f.twin, &fan, verts.len(), on, watch));
                held_borders.set(now.bytes());
                watch.check()?;
                // the one of some faces that goes where they have no place together
                let weakest = |faces: &[usize]| -> Option<usize> {
                    let of = |&face: &usize| cand_of.get(face).copied().filter(|&c| c != NONE);
                    watch.watched(faces).filter_map(of).min_by_key(|&c| (!cands[c].doubtful, cands[c].tris.len()))
                };
                let welded = (&f.tv[..], &f.twin[..], &fan[..], &around);
                let laid = lay_out(verts, welded, tri_face, surfaces, now, tol, (&mut snapped, &mut beside, &weakest), watch);
                watch.check()?;
                match laid? {
                    Ok(l) => {
                        // facet vertices within the tolerance merged; where some were, laid out again (which may give up a
                        // face, and that may bring more pairs: both only take away, so it ends)
                        let Some(slot) = original.as_deref_mut() else { break (l, cand_of) };
                        if !l.surfaces.iter().any(Option::is_none) {
                            break (l, cand_of);
                        }
                        let changed = merge::merge_close(&l, &mut f, &around, (&mut cands, &at, &shells), &mut merges, slot, tol, watch)?;
                        if changed.is_empty() {
                            break (l, cand_of);
                        }
                        drop(l);
                        if held_merges.set(merges.bytes() + slot.as_ref().map_or(0, merge::Facets::bytes)) {
                            watch.check()?;
                        }
                        at = sources(&f.src);
                        held.set(vec_bytes(&at) + f.src.len() * size_of::<usize>() + vec_bytes(&taken));
                        fan = fans(&f.tv, &f.twin, watch);
                        borders = None;
                        around = Around::of(&f.tv, verts.len(), watch);
                        for &v in watch.watched(&changed) {
                            beside.anew(v, &mut snapped);
                        }
                        held_snapped.set(rounds(&snapped, &fan, &around));
                        watch.check()?;
                    }
                    Err((faces, at)) => match weakest(&faces) {
                        Some(c) => {
                            keep[c] = false;
                            missed[c] = Some(at);
                            if passed(&keep) {
                                return Err(String::from("more lost than before").into());
                            }
                            if let Some(b) = &mut borders {
                                b.give_up(&cands[c].tris, &f.tv, &f.twin, &fan, watch);
                            }
                            for &t in watch.watched(&cands[c].tris) {
                                for i in f.tv.get(t).copied().unwrap_or_default() {
                                    beside.anew(i as usize, &mut snapped);
                                }
                            }
                        }
                        None => return Err(String::from("a facet's corner is off its own plane").into()),
                    },
                }
            };
            step(3)?;
            // each face demoted as the facet faces its facets became
            let mut demotions = Vec::new();
            let mut facets = 0usize;
            for (c, cand) in watch.watched(cands.iter().enumerate()).filter(|(c, _)| !keep[*c]) {
                let faces: Vec<usize> = watch.watched(&cand.tris).filter_map(|&t| layout.tri_face.get(t).copied()).collect();
                facets += faces.len();
                demotions.push(Demotion { faces, at: missed[c], reason: reason[c].clone() });
            }
            let mut held_demotions = watch.charge("the solid's demotions");
            held_demotions.set(vec_bytes(&demotions) + facets * size_of::<usize>());
            watch.check()?;
            // each mesh facet's face: that of the first facet it became here; one all of whose facets merged away, that of the
            // mesh facet beside it it went into (following those that went in turn)
            let face_of = |m: usize| -> usize {
                let mut m = m;
                loop {
                    if let Some(&t) = at.get(m).and_then(|ts| ts.first()) {
                        return layout.tri_face.get(t).copied().unwrap_or(NONE);
                    }
                    // each mesh facet's heir was there when it went: a chain, no cycle
                    match merges.heir.get(m) {
                        Some(&h) if h != NONE && h != m && !watch.ticks(1) => m = h,
                        _ => return NONE,
                    }
                }
            };
            let facet_face: Vec<usize> = watch.indices(mesh.count).map(face_of).collect();
            let mut held_faces = watch.charge("the solid's facets' faces");
            held_faces.set(facet_face.len() * size_of::<usize>());
            watch.check()?;
            let brep = assemble(tol, &f.tv, (&f.body, &f.shell), (bodies, shells.clone(), mesh_volume), layout, demotions, watch);
            step(4)?;
            brep.map(|b| (Brep { facet_face, ..b }, cand_of))
        })();
        let (mut brep, cand_of) = match built {
            Ok(x) => x,
            Err(Error::Refused(why)) => {
                // not repaired: the solid as first built, with none of the check's give-ups
                if let Some((b, given_up, area)) = sound.take() {
                    if let Some(r) = round {
                        r.done(|| format!("refused ({why}); the valid solid before kept"));
                    }
                    return Ok((b, Checked { given_up, area, ended: Ended::Refused, kept: true, ..checked }));
                }
                let Some(b) = first.take() else { return Err(Error::Refused(why)) };
                if let Some(r) = round {
                    r.done(|| format!("refused ({why}); nothing kept"));
                }
                checked.ended = Ended::Refused;
                return Ok((b, checked));
            }
            Err(e) => return Err(e),
        };
        let (Some(check), Some(round)) = (check, round) else { return Ok((brep, checked)) };
        checked.rounds += 1;
        // what is off the mesh is blamed too: a valid solid may not be the part
        let off = brep.off_mesh(mesh, watch)?;
        let on = |f: &usize| brep.faces.get(*f).is_some_and(Face::on_surface);
        let strays: Vec<Blame> = watch
            .watched(off.iter().zip(brep.faces_off(&off, watch)?))
            .map(|(o, at)| Blame { kind: o.what.name().to_string(), place: o.at, at: at.into_iter().filter(on).collect(), near: Vec::new() })
            .collect();
        if held_check.set(kept_bytes(&picked, &first, &sound) + vec_bytes(&strays)) {
            watch.check()?;
        }
        watch.check()?;
        // first, and alone: faces carried off the mesh cross others and turn their edges back, which the checks
        // blame on whatever is there; those left are blamed in the next round
        let left = |b: &Blame| b.at.iter().any(|&f| cand_of.get(f).is_some_and(|&c| c != NONE && keep[c]));
        let alone = watch.watched(&strays).any(left);
        let mut judged = check.judge(&brep, !alone, watch)?;
        let mut valid = judged.valid;
        // the solid as first built refused, with vertices nearer each other than its tolerance: the same, stating a finer one
        let mut refined = false;
        if !valid && (checked.given_up == 0 || fine_before) && !check.apart.get() {
            let fine = finer(&brep, watch);
            watch.check()?;
            if let Some(fine) = fine {
                let wide = std::mem::replace(&mut brep.tolerance, fine);
                // a fine tolerance has the edges followed at many more points: the retry is made where the quota lets it, and
                // the solid is as if it had not helped where not. (Not valid, it blames nothing: the round's own verdict does.)
                let again = watch.if_it_fits(|within| check.judge(&brep, false, within))?.unwrap_or_else(|| {
                    judged.line += &format!("; not judged with its tolerance {fine:.1e}, for want of memory");
                    Judged::default()
                });
                if again.valid && strays.is_empty() {
                    checked.ended = Ended::Clean;
                    checked.kept = true;
                    round.done(|| {
                        format!(
                            "{}; {} with its tolerance {fine:.1e}, under the least distance between its vertices (it was {wide:.1e})",
                            judged.line, again.line
                        )
                    });
                    return Ok((brep, checked));
                }
                if again.valid {
                    // valid so, but off the mesh: on from there
                    (valid, refined, fine_before) = (true, true, true);
                    judged = again;
                } else {
                    brep.tolerance = wide;
                }
            }
        }
        if !strays.is_empty() {
            judged.valid = false;
            judged.line = format!("{}; {} corners and edges off the mesh", judged.line, strays.len());
            if alone {
                judged.blames = strays;
            }
        }
        // each blame's weakest face left on a surface, where it lies, else beside it; a face once a round, and a blame
        // at a face the round gives up already passed over. Weakest:
        // doubtful first, then the least mesh area (not the fewest facets: those count the tessellation, and a large
        // flat face has few), then the first candidate
        let mut chosen: Vec<(usize, usize)> = Vec::new();
        // the blamed faces laid out again with their corners beside where their surfaces meet
        let mut again: Vec<usize> = Vec::new();
        // whether one goes that the budget does not limit: the next round may end otherwise than this one would
        let mut free = false;
        let (mut area, mut over) = (checked.area, false);
        for (k, blame) in watch.watched(judged.blames.iter().enumerate()) {
            let pick = |faces: &[usize]| {
                watch
                    .watched(faces)
                    .filter_map(|&face| cand_of.get(face).copied())
                    .filter(|&c| c != NONE && keep[c] && !picked[c])
                    .map(|c| (!cands[c].doubtful, areas[c], c))
                    .min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)))
            };
            // a defect at a face this round gives up already is left to it: that face's going may take it away
            let served = |faces: &[usize]| watch.watched(faces).any(|&face| cand_of.get(face).is_some_and(|&c| c != NONE && picked[c]));
            if served(&blame.at) || served(&blame.near) {
                continue;
            }
            let Some((_, a, c)) = pick(&blame.at).or_else(|| pick(&blame.near)) else { continue };
            let corners = |c: usize| watch.watched(&cands[c].tris).flat_map(|&t| f.tv.get(t).copied().unwrap_or_default()).map(|v| v as usize);
            let slid = |&v: &usize| {
                let moved = snapped.get(v).copied().flatten().zip(verts.get(v)).map_or(0.0, |(q, &x)| norm(sub(q, x)));
                moved > SLID * tol && !beside.is(v)
            };
            let slid: Vec<usize> = corners(c).filter(slid).collect();
            if !slid.is_empty() {
                beside.wanted.set(true);
                if let Some(at) = &mut beside.at {
                    for v in slid {
                        at[v] = true;
                        snapped[v] = None;
                    }
                    picked[c] = true;
                    again.push(c);
                    continue;
                }
            }
            if beside.spares(c, corners(c)) {
                free = true;
            } else if limited + a > check.budget * mesh_area {
                over = true;
                break;
            } else {
                limited += a;
            }
            area += a;
            picked[c] = true;
            chosen.push((c, k));
        }
        if held_check.set(kept_bytes(&picked, &first, &sound) + vec_bytes(&chosen) + vec_bytes(&again) + vec_bytes(&judged.blames)) {
            watch.check()?;
        }
        watch.check()?;
        let ended = match (over, chosen.is_empty()) {
            _ if judged.valid => Some(Ended::Clean),
            _ if free || !again.is_empty() => None,
            (true, _) => Some(Ended::Budget),
            (false, true) => Some(Ended::NothingToGiveUp),
            (false, false) => None,
        };
        if let Some(ended) = ended {
            checked.ended = ended;
            if ended != Ended::Clean && !first_sound {
                if let Some((b, given_up, area)) = sound.take() {
                    round.done(|| format!("{}; {}; the valid solid before kept", judged.line, ended.says()));
                    return Ok((b, Checked { given_up, area, kept: true, ..checked }));
                }
                if valid {
                    checked.kept = refined || checked.given_up > 0;
                    round.done(|| format!("{}; {}", judged.line, ended.says()));
                    return Ok((brep, checked));
                }
            }
            // repaired, or nothing given up yet: the solid as this round built it
            let Some(first) = first.take().filter(|_| ended != Ended::Clean) else {
                checked.kept = checked.given_up > 0;
                round.done(|| format!("{}; {}", judged.line, ended.says()));
                return Ok((brep, checked));
            };
            // not repaired: the solid as first built, with none of the check's give-ups
            round.done(|| format!("{}; {}; nothing kept", judged.line, ended.says()));
            return Ok((first, checked));
        }
        round.done(|| match again.len() {
            0 => format!("{}; {} faces given up", judged.line, chosen.len()),
            n => format!("{}; {} faces given up, {n} laid out again beside where their surfaces meet", judged.line, chosen.len()),
        });
        for &c in &again {
            picked[c] = false;
        }
        for &(c, k) in watch.watched(&chosen) {
            let Some(blame) = judged.blames.get(k) else { continue };
            keep[c] = false;
            picked[c] = false;
            missed[c] = Some(blame.place);
            reason[c] = Reason::Check(blame.kind.clone());
            for &t in watch.watched(&cands[c].tris) {
                for i in f.tv.get(t).copied().unwrap_or_default() {
                    beside.anew(i as usize, &mut snapped);
                }
            }
        }
        if passed(&keep) {
            return Err(Error::Refused(String::from("more lost than before")));
        }
        let before = (checked.given_up, checked.area);
        checked.given_up += chosen.len();
        checked.area = area;
        if sound.is_some() {
            // the first valid one is kept already
        } else if first.is_none() && !refined {
            first = Some(brep);
            first_sound = valid;
        } else if valid && !first_sound {
            sound = Some((brep, before.0, before.1));
        }
        if held_check.set(kept_bytes(&picked, &first, &sound)) {
            watch.check()?;
        }
    }
}

/// The corners laid beside where their surfaces meet ([`snap_beside`]), from layout to layout.
struct Beside<'a> {
    /// Each vertex: whether it is laid so (None: none is).
    at: Option<Vec<bool>>,
    /// Each vertex: the face (its candidate) lost there otherwise, as the corner lies where it does now for want of any
    /// other place (NONE: none).
    spared: Vec<usize>,
    /// Each candidate: whether it would have been lost at an edge of the last layout.
    along: Vec<bool>,
    /// Told that a face is lost that corners laid so might keep.
    wanted: &'a Cell<bool>,
}

impl<'a> Beside<'a> {
    /// None laid so yet, of `nv` vertices, with `nc` candidates for a face.
    fn of(way: &'a Way, nv: usize, nc: usize) -> Self {
        let n = |n| if way.beside { n } else { 0 };
        Beside { at: way.beside.then(|| vec![false; nv]), spared: vec![NONE; n(nv)], along: vec![false; n(nc)], wanted: &way.wanted }
    }

    fn bytes(&self) -> usize {
        self.at.as_ref().map_or(0, vec_bytes) + vec_bytes(&self.spared) + vec_bytes(&self.along)
    }

    /// Whether vertex `v` is laid so.
    fn is(&self, v: usize) -> bool {
        self.at.as_ref().and_then(|at| at.get(v)).is_some_and(|&b| b)
    }

    /// The corner at vertex `v`, or an edge (None), that has no place where its faces' surfaces meet, laid beside that by
    /// `lay` where corners may be. `lost`: the face that would go for it.
    fn hold<T>(&mut self, v: Option<usize>, lost: Option<usize>, lay: impl FnOnce() -> Option<T>) -> Option<T> {
        let laid = lay()?;
        self.wanted.set(true);
        let at = self.at.as_mut()?;
        match v {
            Some(v) => {
                if let Some((at, spared)) = at.get_mut(v).zip(self.spared.get_mut(v)) {
                    (*at, *spared) = (true, lost.unwrap_or(NONE));
                }
            }
            None => {
                if let Some(along) = lost.and_then(|c| self.along.get_mut(c)) {
                    *along = true;
                }
            }
        }
        Some(laid)
    }

    /// Vertex `v` is moved anew by the next layout, its faces not those it was `snapped` onto: a corner laid beside for want
    /// of another place may have one now, and its face is spared no longer.
    fn anew(&mut self, v: usize, snapped: &mut [Option<V3>]) {
        if let Some(s) = snapped.get_mut(v) {
            *s = None;
        }
        if let Some((at, spared)) = self.at.as_mut().and_then(|at| at.get_mut(v)).zip(self.spared.get_mut(v))
            && *spared != NONE
        {
            (*at, *spared) = (false, NONE);
        }
    }

    /// Whether the layout would have lost candidate `c`, as the faces are now, at one of its `corners` or an edge.
    fn spares(&self, c: usize, mut corners: impl Iterator<Item = usize>) -> bool {
        self.along.get(c).is_some_and(|&b| b) || corners.any(|v| self.spared.get(v) == Some(&c))
    }
}

/// The faces' topology and geometry; Ok(Err((faces, at))) when some corner or edge cannot lie on all its faces'
/// surfaces near the mesh (the faces concerned, one of which should become facets, and the corner's point or the
/// edge's middle vertex).
/// `fan`: each half-edge's fan ([`fans`]); `around`: each vertex's facets; `borders`: of these faces. `snapped`: each vertex where an earlier
/// layout moved it onto the surfaces it lies on, as it is moved again where those are the same (None: to be moved;
/// those moved here are kept in it). `weakest`: which of some faces goes where they have no place together, for `beside`.
/// Stopped by `watch`, it may fail for want of what it did not reach: the caller checks the watch first.
#[allow(clippy::type_complexity, clippy::too_many_arguments)] // the welded mesh, its faces, the tolerance and the watch
fn lay_out<'a>(
    verts: &[V3],
    (tv, twin, fan, around): (&[[u32; 3]], &[usize], &[usize], &Around),
    tri_face: Vec<usize>,
    surfaces: Vec<Option<On<'a>>>,
    borders: &Borders,
    tol: f64,
    (snapped, beside, weakest): (&mut [Option<V3>], &mut Beside, &dyn Fn(&[usize]) -> Option<usize>),
    watch: &Watch,
) -> Result<Result<Layout<'a>, (Vec<usize>, V3)>, String> {
    let stopped = || String::from("stopped");
    let he_from = |h: usize| tv[h / 3][h % 3] as usize;
    let he_to = |h: usize| tv[h / 3][(h % 3 + 1) % 3] as usize;
    let face = |h: usize| tri_face[h / 3];
    let boundary = |h: usize| face(h) != face(twin[h]);

    // corners: judged per fan, the facets round a vertex joined through the twins across the edges at it (bodies
    // touching at a vertex, or one body pinched there, have a fan each, and each fan is a vertex of its own at the
    // same point): every facet's vertices, and where three faces meet or the boundary forks, which is where the
    // fan's boundary half-edges leaving the vertex are neither none nor two
    let nv = verts.len();
    // each vertex's faces, in the order of its facets
    let faces_at = |v: usize| -> Vec<usize> {
        let mut f: Vec<usize> = Vec::new();
        for &t in around.of_vertex(v) {
            if let Some(&g) = tri_face.get(t)
                && !f.contains(&g)
            {
                f.push(g);
            }
        }
        f
    };
    // its tables by vertex (place) and by half-edge (edge, the fan's corner): charged once made, as they are made the
    // same size each time
    let mut held = watch.charge("the solid's layout");
    let per_half_edge = size_of::<usize>() + size_of::<bool>();
    if held.set(nv.saturating_mul(size_of::<V3>()) + (tv.len() * 3).saturating_mul(per_half_edge)) {
        return Err(stopped());
    }
    let nh = tv.len() * 3;
    // stopped: the fans, or the borders, may be partial
    if fan.len() != nh || borders.leaving.len() != nh || borders.out.len() != nv || watch.stopped() {
        return Err(stopped());
    }
    let out = &borders.out;
    // the fan of a vertex a half-edge arrives at, and of the one it leaves
    let fan_to = |h: usize| fan[h / 3 * 3 + (h % 3 + 1) % 3];
    let next_in_facet = |h: usize| h / 3 * 3 + (h % 3 + 1) % 3;
    // the boundary half-edge leaving the vertex half-edge h arrives at, turning round it through h's face's facets
    // (on within the facet, then across each inner edge into its twin's facet): it keeps to h's fan and face
    let turn = |h: usize| -> Option<usize> {
        let mut g = next_in_facet(h);
        // round one vertex: at most every half-edge once
        for _ in 0..nh {
            if boundary(g) {
                return Some(g);
            }
            if watch.ticks(1) {
                return None;
            }
            g = next_in_facet(twin[g]);
        }
        None
    };

    // vertices moved onto every surface they lie on
    beside.along.fill(false);
    let mut pos = verts.to_vec();
    for v in watch.indices(nv).filter(|&v| out[v] > 0) {
        if let Some(p) = snapped.get(v).copied().flatten() {
            pos[v] = p;
            continue;
        }
        let at = faces_at(v);
        let on: Vec<On> = at.iter().filter_map(|&f| surfaces[f]).collect();
        let lay = |snap: Snap| snap(verts[v], &on, tol, 100.0 * tol);
        let mut laid = lay(if beside.is(v) { snap_beside } else { snap });
        if laid.is_none() {
            laid = beside.hold(Some(v), weakest(&at), || lay(snap_beside));
        }
        match laid {
            Some(p) => {
                pos[v] = p;
                if let Some(s) = snapped.get_mut(v) {
                    *s = Some(p);
                }
            }
            None => return Ok(Err((at, verts[v]))),
        }
    }

    // each face's surface for its edges: a facet's own plane through its corners where they now are, so an edge
    // between a facet and a curved face follows where they meet, not the chord between its ends
    let mut geo = surfaces.clone();
    for (t, &f) in watch.watched(tri_face.iter().enumerate()) {
        if surfaces[f].is_none() {
            let a = pos[tv[t][0] as usize];
            geo[f] = Some(On::Fitted(Surface::Plane { origin: a, normal: facet_normal(t, tv, twin, &pos, watch) }));
        }
    }

    // whether each fan is a corner (by its first half-edge)
    let mut corner = vec![false; nh];
    for r in watch.indices(nh).filter(|&h| fan[h] == h) {
        corner[r] = borders.facet[r] || !(borders.leaving[r] == 0 || borders.leaving[r] == 2);
    }

    // edges: chains of boundary half-edges between corners, each with its twin chain, and each worked out as it is
    // found. No edge asks for another's: one that fails ends the layout there, the rest not looked for.
    // The edges whose surfaces meet in a known line or circle (a tangent one too: a fillet's) run through both its ends:
    // corners stay where their surfaces put them, and a tangent curve, which is only known to the band where the two
    // surfaces are within the tolerance of each other, is moved through them; a loop's own vertex moves onto it.
    // Two faces on one surface (or on coincident ones facing opposite ways) meet everywhere, in no curve: their edge
    // is the polyline through the mesh's vertices. A closed chain is no line, whatever line its points lie along.
    // Each edge's points then lie on both its surfaces.
    // A chain that turns back on its way ([`turns`]) is an edge for each stretch between its turns. One whose surfaces meet
    // in a known curve is not: that runs straight past the step. The chain is asked as a whole whether they do: along a few
    // points of it they may seem to meet in a line that the rest does not follow.
    let mut he_edge = vec![NONE; tv.len() * 3];
    let mut sides: Vec<(usize, usize)> = Vec::new(); // the faces left of the chain forward, and backward
    let mut ends_he: Vec<(usize, usize)> = Vec::new(); // its first and last half-edge forward
    let mut ends: Vec<(usize, usize)> = Vec::new(); // its first and last vertex
    let mut known: Vec<Option<Curve>> = Vec::new();
    let mut same: Vec<bool> = Vec::new();
    let mut edges: Vec<Vec<V3>> = Vec::new();
    let mut run: Vec<usize> = Vec::new(); // the chain's half-edges, forward
    // from the corners first, then the loops without any: one of a loop's vertices starts it
    for (h0, loops) in watch.indices(nh).map(|h| (h, false)).chain(watch.indices(nh).map(|h| (h, true))) {
        if !boundary(h0) || fan[h0] == NONE || he_edge[h0] != NONE || !(loops || corner[fan[h0]]) {
            continue;
        }
        corner[fan[h0]] = true;
        let (fa, fb) = (face(h0), face(twin[h0]));
        run.clear();
        run.push(h0);
        let mut h = h0;
        while !corner[fan_to(h)] && !watch.ticks(1) {
            h = turn(h).ok_or("a boundary that does not continue")?;
            run.push(h);
        }
        let on = geo[fa].zip(geo[fb]);
        let one = on.is_some_and(|(a, b)| same_on(&a, &b));
        // the points of a stretch of the chain, from vertex to vertex, and the curve known to run through both its ends
        let points = |run: &[usize], pos: &[V3]| -> Vec<V3> {
            let first = run.first().map(|&h| pos[he_from(h)]);
            first.into_iter().chain(watch.watched(run).map(|&h| pos[he_to(h)])).collect()
        };
        let curve = |p: &[V3], (va, vb): (usize, usize), pos: &mut [V3]| -> Option<Curve> {
            let (a, b) = on.filter(|_| !one)?;
            let k = meeting_curve(&a, &b, p, tol, watch).filter(|k| !(va == vb && matches!(k, Curve::Line { .. })))?;
            if va == vb && out[va] == 2 {
                pos[va] = k.project(pos[va]);
            }
            k.through(pos[va], pos[vb], tol)
        };
        // the chain, or where it is cut its stretches one after another, each asked the same again: its ends to come, the
        // next one last
        let (mut from, mut ends_at, mut round) = (0, vec![run.len()], loops);
        while let Some(&to) = ends_at.last() {
            let piece = &run[from..to];
            let (Some(&first), Some(&end)) = (piece.first(), piece.last()) else { break };
            let (va, vb) = (he_from(first), he_to(end));
            let mut p = points(piece, &pos);
            let k = curve(&p, (va, vb), &mut pos);
            let cuts = if k.is_none() { turns(&p, round, tol, watch) } else { Vec::new() };
            // stopped: p may be short
            if watch.stopped() {
                return Err(stopped());
            }
            if let Some(&turn) = cuts.first() {
                if std::mem::take(&mut round) {
                    // a loop runs from one of its turns
                    run.rotate_left(turn);
                } else {
                    ends_at.extend(watch.watched(cuts.iter().rev()).map(|&i| from + i));
                }
                continue;
            }
            ends_at.pop();
            from = to;
            for &h in watch.watched(piece) {
                he_edge[h] = sides.len();
                he_edge[twin[h]] = sides.len();
            }
            if watch.stopped() {
                return Err(stopped());
            }
            let last = p.len().saturating_sub(1);
            // a loop's own vertex may have moved
            for (i, v) in [(0, va), (last, vb)] {
                if let Some(q) = p.get_mut(i) {
                    *q = pos[v];
                }
            }
            match (geo[fa], geo[fb], k) {
                // on one surface the mesh's own points do, but for a step back
                _ if one => {
                    if let Cow::Owned(q) = steady(&p, tol, watch) {
                        p = q;
                    }
                }
                (_, _, Some(k)) => {
                    for q in watch.watched(p.get_mut(1..last).unwrap_or_default()) {
                        *q = k.project(*q);
                    }
                }
                (Some(a), Some(b), None) => {
                    let by = |snap: Snap| refine_by(snap, &p, &[a, b], tol, watch);
                    let near = beside.is(va) || piece.iter().any(|&h| beside.is(he_to(h)));
                    let along = by(if near { snap_beside } else { snap });
                    match along.or_else(|| beside.hold(None, weakest(&[fa, fb]), || by(snap_beside))) {
                        Some(q) => p = q,
                        None => return Ok(Err((vec![fa, fb], verts[he_to(piece[(piece.len() - 1) / 2])]))),
                    }
                }
                _ => {}
            }
            sides.push((fa, fb));
            ends_he.push((first, end));
            ends.push((va, vb));
            known.push(k);
            same.push(one);
            edges.push(p);
        }
    }

    // loops: each face's chains, end to start (a chain runs forward on its first side, backward on its second). A
    // loop arrives at a vertex by its chain's last half-edge in the face, and leaves by the boundary half-edge reached
    // turning round the vertex through the face's own facets: on within the facet, then across each inner edge into
    // its twin's facet. Where the face reaches a vertex twice (two holes touching at a corner), the turn keeps to the
    // piece of the face the loop runs along, so the boundary runs on round the other hole and back through the vertex:
    // one loop, the face's true boundary, passing that vertex twice.
    let nf = surfaces.len();
    let mut by_face: Vec<Vec<(usize, bool)>> = vec![Vec::new(); nf];
    // each chain's place in its two faces' lists
    let mut place = vec![(NONE, NONE); sides.len()];
    for (e, &(fa, fb)) in watch.watched(sides.iter().enumerate()) {
        place[e] = (by_face[fa].len(), by_face[fb].len());
        by_face[fa].push((e, true));
        by_face[fb].push((e, false));
    }
    // each chain's vertices at its ends in the solid: the fans'
    let fan_ends: Vec<(usize, usize)> = watch.watched(&ends_he).map(|&(h0, h)| (fan[h0], fan_to(h))).collect();
    // stopped: they may be short
    if watch.stopped() {
        return Err(stopped());
    }
    // the half-edge a chain run its way in a face arrives by: forward its last, backward its first's twin
    let arrives = |(e, fw): (usize, bool)| if fw { ends_he[e].1 } else { twin[ends_he[e].0] };
    // the chain and way a loop leaves by after arriving by half-edge h
    let leaves = |h: usize| -> Option<(usize, bool)> {
        let f = face(h);
        let g = turn(h)?;
        let e = *he_edge.get(g)?;
        (e != NONE && face(g) == f).then(|| (e, sides[e].0 == f))
    };
    let mut loops: Vec<Vec<Vec<(usize, bool)>>> = vec![Vec::new(); nf];
    for f in watch.indices(nf) {
        let mine = &by_face[f];
        let mut used = vec![false; mine.len()];
        for s in watch.indices(mine.len()) {
            if used[s] {
                continue;
            }
            used[s] = true;
            let mut lp = vec![mine[s]];
            let mut at = mine[s];
            loop {
                if watch.ticks(1) {
                    return Err(stopped());
                }
                let open = || format!("face {f}: a loop that does not close");
                let n = leaves(arrives(at)).ok_or_else(open)?;
                if n == mine[s] {
                    break;
                }
                let i = if n.1 { place[n.0].0 } else { place[n.0].1 };
                if used.get(i) != Some(&false) {
                    return Err(open());
                }
                used[i] = true;
                lp.push(n);
                at = n;
            }
            loops[f].push(lp);
        }
    }
    let on = watch.watched(&sides).map(|&(fa, fb)| Some([geo[fa]?, geo[fb]?])).collect();
    Ok(Ok(Layout { surfaces, geo, tri_face, pos, edges, known, on, same, ends, fan_ends, loops }))
}

/// The unit normal of facet `t` at its corners `pos`, outward. A facet whose corners span an area, however small,
/// has its own, the one its loop runs round; one whose corners lie exactly along a line (moved onto two surfaces
/// where they meet) or at one point has none to give, as any plane through that line holds them: it takes the
/// normal of the nearest facet across its edges that has one, made square to its line, so its plane is the one the
/// surface round it is near. A facet with no such facet near (none of some 64 nearest has an area that gives a
/// normal square to the line) lies in the plane through its line square to it, or through its point, the one
/// `perp` gives: any holds its corners.
fn facet_normal(t: usize, tv: &[[u32; 3]], twin: &[usize], pos: &[V3], watch: &Watch) -> V3 {
    let corners = |t: usize| tv.get(t).map(|v| v.map(|i| pos.get(i as usize).copied().unwrap_or_default()));
    // its own: its sides' cross product, of any length (scaled by its own, not to a length of at least 1e-14)
    let own = |t: usize| -> Option<V3> {
        let [a, b, c] = corners(t)?;
        let n = cross(sub(b, a), sub(c, a));
        let m = norm(n);
        (m > 0.0).then(|| [n[0] / m, n[1] / m, n[2] / m])
    };
    if let Some(n) = own(t) {
        return n;
    }
    // its line: its longest side's direction (none: its corners at one point)
    let line = corners(t).and_then(|[a, b, c]| {
        let d = [sub(b, a), sub(c, b), sub(a, c)].into_iter().max_by(|u, v| dot(*u, *u).total_cmp(&dot(*v, *v)))?;
        (norm(d) > 0.0).then(|| normalize_exact(d))
    });
    let square = |n: V3| -> Option<V3> {
        let s = line.map_or(n, |d| sub(n, scale(d, dot(n, d))));
        (norm(s) > 1e-6).then(|| normalize_exact(s))
    };
    // the facets nearest across their edges, breadth first
    let mut seen = vec![t];
    let mut next = 0;
    while next < seen.len() && !watch.ticks(1) {
        let u = seen[next];
        next += 1;
        if u != t
            && let Some(n) = own(u).and_then(square)
        {
            return n;
        }
        for k in 0..3 {
            let w = twin.get(3 * u + k).map_or(NONE, |h| h / 3);
            if w < tv.len() && seen.len() < 64 && !seen.contains(&w) {
                seen.push(w);
            }
        }
    }
    line.map_or([0.0, 0.0, 1.0], perp)
}

/// `v` scaled to unit length (`v` not of none).
fn normalize_exact(v: V3) -> V3 {
    let m = norm(v);
    [v[0] / m, v[1] / m, v[2] / m]
}

/// Each vertex's facets, in order: `facets[start[v]..start[v + 1]]`.
struct Around {
    start: Vec<usize>,
    facets: Vec<usize>,
}

impl Around {
    /// Of the facets `tv` over `nv` vertices. Stopped by `watch`, some may be missing.
    fn of(tv: &[[u32; 3]], nv: usize, watch: &Watch) -> Around {
        let mut start = vec![0usize; nv + 1];
        for v in watch.watched(tv.iter().flatten()) {
            if let Some(s) = start.get_mut(*v as usize + 1) {
                *s += 1;
            }
        }
        for v in watch.indices(nv) {
            start[v + 1] += start[v];
        }
        let mut next = start.clone();
        let mut facets = vec![NONE; start.last().copied().unwrap_or(0)];
        for (t, vs) in watch.watched(tv.iter().enumerate()) {
            for &v in vs {
                if let Some(n) = next.get_mut(v as usize)
                    && let Some(f) = facets.get_mut(*n)
                {
                    *f = t;
                    *n += 1;
                }
            }
        }
        Around { start, facets }
    }
    /// Vertex `v`'s facets.
    fn of_vertex(&self, v: usize) -> &[usize] {
        let (a, b) = (self.start.get(v).copied().unwrap_or(0), self.start.get(v + 1).copied().unwrap_or(0));
        self.facets.get(a..b).unwrap_or_default()
    }
}

/// Each half-edge's fan round the vertex it leaves: the first half-edge of it, turning from one facet to the next
/// across the edge arriving at the vertex (every edge paired, the turn comes round to where it began). Stopped by
/// `watch`, some are NONE.
fn fans(tv: &[[u32; 3]], twin: &[usize], watch: &Watch) -> Vec<usize> {
    let nh = tv.len() * 3;
    let prev_in_facet = |h: usize| h / 3 * 3 + (h % 3 + 2) % 3;
    let mut fan = vec![NONE; nh];
    for c in watch.indices(nh) {
        let mut g = c;
        while fan.get(g) == Some(&NONE) && !watch.ticks(1) {
            fan[g] = c;
            g = twin.get(prev_in_facet(g)).copied().unwrap_or(NONE);
        }
    }
    fan
}

/// The boundary half-edges, those between two faces, counted at the vertices; and the fans a facet given up is in.
struct Borders {
    /// By vertex: the boundary half-edges leaving it.
    out: Vec<u32>,
    /// By fan (its first half-edge): the boundary half-edges leaving its vertex.
    leaving: Vec<u32>,
    /// By fan: whether one of its facets is on no surface, a face of its own.
    facet: Vec<bool>,
    /// By facet: of the face being given up (all false between).
    within: Vec<bool>,
}

impl Borders {
    /// The borders of the faces `on` tells, by facet (None: a face of its own, on no surface). Stopped by `watch`,
    /// they are partial.
    fn of(tv: &[[u32; 3]], twin: &[usize], fan: &[usize], nv: usize, on: impl Fn(usize) -> Option<usize>, watch: &Watch) -> Borders {
        let nh = tv.len() * 3;
        let mut b = Borders { out: vec![0; nv], leaving: vec![0; nh], facet: vec![false; nh], within: vec![false; tv.len()] };
        for h in watch.indices(nh) {
            let face = on(h / 3);
            let boundary = face.is_none() || twin.get(h).is_some_and(|&g| on(g / 3) != face);
            b.count(h, boundary, face.is_none(), tv, fan);
        }
        b
    }

    /// Half-edge `h`: a boundary, and of a facet on no surface.
    fn count(&mut self, h: usize, boundary: bool, facet: bool, tv: &[[u32; 3]], fan: &[usize]) {
        if boundary && let Some(n) = tv.get(h / 3).and_then(|t| self.out.get_mut(t[h % 3] as usize)) {
            *n += 1;
        }
        let Some(&r) = fan.get(h) else { return };
        if boundary && let Some(n) = self.leaving.get_mut(r) {
            *n += 1;
        }
        if let Some(f) = self.facet.get_mut(r) {
            *f |= facet;
        }
    }

    /// The face of the facets `tris` given up, each a face of its own now: the half-edges between two of them, none
    /// a boundary till now, are boundaries; no other changes.
    fn give_up(&mut self, tris: &[usize], tv: &[[u32; 3]], twin: &[usize], fan: &[usize], watch: &Watch) {
        for &t in watch.watched(tris) {
            if let Some(w) = self.within.get_mut(t) {
                *w = true;
            }
        }
        for &t in watch.watched(tris) {
            for h in 3 * t..3 * t + 3 {
                let inner = twin.get(h).and_then(|g| self.within.get(g / 3)).is_some_and(|&w| w);
                self.count(h, inner, true, tv, fan);
            }
        }
        for &t in watch.watched(tris) {
            if let Some(w) = self.within.get_mut(t) {
                *w = false;
            }
        }
    }

    fn bytes(&self) -> usize {
        vec_bytes(&self.out) + vec_bytes(&self.leaving) + vec_bytes(&self.facet) + vec_bytes(&self.within)
    }
}

/// The solid from its layout: each edge's curve and each face's surface placed, the vertices numbered as the edges
/// first reach them. Cancelled when `watch` stopped it.
#[allow(clippy::too_many_arguments)] // the layout, what it was laid out from and the watch
fn assemble(
    tol: f64,
    tv: &[[u32; 3]],
    (body, shell): (&[usize], &[usize]),
    (bodies, shells, mesh_volume): (usize, Vec<Shell>, f64),
    mut l: Layout<'_>,
    demotions: Vec<Demotion>,
    watch: &Watch,
) -> Result<Brep, Error> {
    let mut vertex_of = HashMap::default();
    let mut vertices = Vec::new();
    let mut edges = Vec::with_capacity(l.edges.len());
    let ends = l.ends.iter().zip(&l.fan_ends);
    for ((((p, (&(va, vb), &(fa, fb))), k), on), &one) in watch.watched(l.edges.iter().zip(ends).zip(&l.known).zip(&l.on).zip(&l.same)) {
        // a vertex per fan, where the mesh vertex is
        let mut vx = |fan: usize, v: usize| {
            *vertex_of.entry(fan).or_insert_with(|| {
                vertices.push(l.pos[v]);
                vertices.len() - 1
            })
        };
        let (start, end) = (vx(fa, va), vx(fb, vb));
        let curve = match k {
            _ if one => polyline(p, watch),
            Some(k) => known_curve(k, p, watch),
            None => curve_through(p, on.as_ref(), tol, watch),
        };
        // stopped, a curve may be missing for want of its points
        let Some(curve) = curve else {
            return Err(if watch.stopped() { Error::Cancelled } else { String::from("an edge with no points to run through").into() });
        };
        edges.push(Edge { start, end, curve });
    }
    let nf = l.surfaces.len();
    let mut tris_of: Vec<Vec<usize>> = vec![Vec::new(); nf];
    for (t, &f) in watch.watched(l.tri_face.iter().enumerate()) {
        tris_of[f].push(t);
    }
    // the solid's vertices and edges, its faces to come and their facets
    let mut held = watch.charge("the solid's faces and edges");
    let each = size_of::<Face>() + size_of::<Vec<usize>>() + 2 * size_of::<Vec<(usize, bool)>>();
    if held.set(vec_bytes(&vertices) + vec_bytes(&edges) + nf * each + l.tri_face.len() * size_of::<usize>()) {
        watch.check()?;
    }
    // stopped: a face's facets may be missing
    if watch.stopped() {
        return Err(Error::Cancelled);
    }
    let corners = |t: usize| tv[t].map(|i| l.pos[i as usize]);
    let mut faces = Vec::with_capacity(nf);
    for f in watch.indices(nf) {
        // every face has a facet: each was made for some
        let Some(&t) = tris_of[f].first() else { return Err(String::from("a face with no facets").into()) };
        let (surface, same_sense) = match l.surfaces[f] {
            Some(On::Fitted(s)) => {
                // a cone turned to the nappe the face lies on, its sense and its placement both on that one
                let s = facing(s, watch.watched(&tris_of[f]).flat_map(|&t| corners(t)));
                let along: f64 = watch
                    .watched(&tris_of[f])
                    .map(|&t| {
                        let [a, b, c] = corners(t);
                        dot(cross(sub(b, a), sub(c, a)), s.normal(scale(add(add(a, b), c), 1.0 / 3.0)))
                    })
                    .sum();
                (placed(&s, || watch.watched(&tris_of[f]).flat_map(|&t| corners(t))), along >= 0.0)
            }
            Some(On::Patch(n)) => {
                // its sense as a fitted surface's: the patch's normal against its facets', at their centres
                let along: f64 = watch
                    .watched(&tris_of[f])
                    .map(|&t| {
                        let [a, b, c] = corners(t);
                        dot(cross(sub(b, a), sub(c, a)), n.normal(scale(add(add(a, b), c), 1.0 / 3.0)))
                    })
                    .sum();
                let surface = FaceSurface::BSpline { degree: n.degree(), count: n.count(), control: n.control().to_vec(), knots: n.knots().clone() };
                (surface, along >= 0.0)
            }
            None => {
                // a facet's plane, as its edges were laid out on
                let [a, b, c] = corners(t);
                let normal = match l.geo.get(f) {
                    Some(Some(On::Fitted(Surface::Plane { normal, .. }))) => *normal,
                    _ => normal_of([a, b, c]),
                };
                let frame = Frame::new(a, normal, sub(b, a));
                (FaceSurface::Plane { frame }, true)
            }
        };
        let (body, shell) = (body.get(t).copied().unwrap_or(NONE), shell.get(t).copied().unwrap_or(NONE));
        faces.push(Face { surface, same_sense, loops: std::mem::take(&mut l.loops[f]), body, shell, fit: l.surfaces[f].and_then(|o| o.fitted()) });
    }
    if watch.stopped() {
        return Err(Error::Cancelled);
    }
    Ok(Brep { tolerance: tol, bodies, shells, vertices, edges, faces, demoted: demotions.len(), demotions, mesh_volume, facet_face: Vec::new() })
}

/// The mesh as a solid's facets: welded, every edge paired, each facet in its body and every body turned outward.
struct Topology<'w, 'a> {
    verts: Vec<V3>,
    tv: Vec<[u32; 3]>,
    /// Each facet's mesh facet.
    src: Vec<usize>,
    /// Each facet's body.
    body: Vec<usize>,
    /// Each half-edge's twin.
    twin: Vec<usize>,
    bodies: usize,
    /// Each facet's shell.
    shell: Vec<usize>,
    shells: Vec<Shell>,
    /// The volume the shells enclose in all: the bodies' less their voids'.
    volume: f64,
    /// The distance within which facets lie on each other.
    tol: f64,
    /// The arrays above, in the ledger while they live.
    held: Charge<'w, 'a>,
}

/// What [`check`] found: the mesh is closed and manifold, each body enclosing a volume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Solidity {
    /// Its separate bodies (bodies touching along an edge or face to face count apart; a hollow body, its cavities'
    /// shells inside it, is one).
    pub bodies: usize,
}

/// Whether `mesh` is a solid [`build`] can rebuild, whatever its painting: closed, every edge's facets pairing, each
/// body enclosing a volume. It is build's own first steps, so it refuses exactly what build would, before any
/// painting; the error names what is wrong and counts the defects behind it (open edges, edges of more than two
/// facets, edges two facets run the same way, facets lying on another).
pub fn check(mesh: &Mesh) -> Result<Solidity, String> {
    check_watched(mesh, &Watch::none()).map_err(|e| e.to_string())
}

/// [`check`], watched: it stops when `watch` says to.
///
/// # Errors
/// [`Error::Cancelled`] when the watch said to stop; [`Error::Refused`] for a mesh that is no solid.
pub fn check_watched(mesh: &Mesh, watch: &Watch) -> Result<Solidity, Error> {
    let topo = topology(mesh, watch, &|_| watch.check())?;
    Ok(Solidity { bodies: topo.bodies })
}

/// A facet that is no body's ([`Bodies::of`]).
pub const NO_BODY: usize = usize::MAX;

/// A mesh's separate bodies, and which each facet is of ([`bodies`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bodies {
    /// How many there are.
    pub count: usize,
    /// Each mesh facet's body, numbered from 0; [`NO_BODY`] for a facet of no area none of whose corners is a
    /// corner of a facet with a body.
    pub of: Vec<usize>,
    /// Why the mesh is no solid, where it is none ([`check`]'s refusal): its bodies are then its pieces.
    pub refused: Option<String>,
}

/// The mesh's bodies, each facet told its own, before any painting. For a solid ([`check`]) they are the bodies
/// [`build`] makes of it, numbered as it numbers them: bodies touching along an edge or face to face come apart,
/// and a cavity's facets are their body's. For a mesh that is no solid (open, or not manifold) they are its pieces:
/// the facets joined, each to the next, across the mesh's own edges, numbered by their first facet; the refusal
/// says why. A facet the solid has not (one of no area, or a sliver filling a T-junction) is of the body at its
/// corners, the first of them that a facet with a body has; a facet of no area starts no piece.
pub fn bodies(mesh: &Mesh) -> Bodies {
    bodies_watched(mesh, &Watch::none()).unwrap_or_else(|e| Bodies { count: 0, of: vec![NO_BODY; mesh.count], refused: Some(e.to_string()) })
}

/// [`bodies`], watched: it stops when `watch` says to.
///
/// # Errors
/// [`Error::Cancelled`] when the watch said to stop, [`Error::OverQuota`] past its quota; never [`Error::Refused`].
pub fn bodies_watched(mesh: &Mesh, watch: &Watch) -> Result<Bodies, Error> {
    let mut held = watch.charge("the mesh's bodies");
    let mut of = vec![NO_BODY; mesh.count];
    if held.set(vec_bytes(&of)) {
        return watch.check().map(|()| Bodies { count: 0, of: Vec::new(), refused: None });
    }
    let (count, refused) = match topology(mesh, watch, &|_| watch.check()) {
        Ok(topo) => {
            // a mesh facet split at a T-junction has its halves in one shell, so in one body
            for (&t, &b) in watch.watched(topo.src.iter().zip(&topo.body)) {
                if let Some(o) = of.get_mut(t) {
                    *o = b;
                }
            }
            (topo.bodies, None)
        }
        Err(Error::Refused(why)) => (pieces(mesh, &mut of, watch), Some(why)),
        Err(e) => return Err(e),
    };
    // the facets left, where there are any: each of the body at its first corner that has one, a corner's body
    // that of the first facet with one there (corners as the solid welds them)
    if watch.watched(&of).any(|&b| b == NO_BODY) && !watch.stopped() {
        let grid = weld_grid(mesh);
        let mut at: HashMap<[i64; 3], usize> = HashMap::default();
        for t in watch.indices(mesh.count) {
            held.at(t, || vec_bytes(&of) + map_bytes(&at));
            if let Some(&b) = of.get(t).filter(|b| **b != NO_BODY) {
                for k in 0..3 {
                    at.entry(weld_key(mesh.corner(t, k), grid)).or_insert(b);
                }
            }
        }
        if held.set(vec_bytes(&of) + map_bytes(&at)) {
            return watch.check().map(|()| Bodies { count: 0, of: Vec::new(), refused: None });
        }
        for t in watch.indices(mesh.count) {
            if of.get(t) == Some(&NO_BODY)
                && let Some(&b) = (0..3).find_map(|k| at.get(&weld_key(mesh.corner(t, k), grid)))
            {
                of[t] = b;
            }
        }
    }
    watch.check()?;
    Ok(Bodies { count, of, refused })
}

/// The pieces of a mesh that is no solid, written to `of`: from each facet with area that has none yet, in order,
/// the facets with area reached from it across the mesh's edges. Returns how many. Stopped by `watch`, those found
/// so far.
fn pieces(mesh: &Mesh, of: &mut [usize], watch: &Watch) -> usize {
    let area = |t: usize| mesh.degenerate.get(t).is_some_and(|d| !d);
    let mut held = watch.charge("the mesh's pieces");
    let mut reached: Vec<usize> = Vec::new();
    let mut count = 0;
    for seed in watch.indices(of.len()) {
        if of[seed] != NO_BODY || !area(seed) {
            continue;
        }
        of[seed] = count;
        reached.clear();
        reached.push(seed);
        let mut next = 0;
        while next < reached.len() && !watch.ticks(1) {
            let t = reached[next];
            next += 1;
            if next.is_multiple_of(1024) && held.set(vec_bytes(&reached)) {
                break;
            }
            for e in mesh.adjacency.get(t).into_iter().flatten() {
                if area(e.neighbor) && of.get(e.neighbor) == Some(&NO_BODY) {
                    of[e.neighbor] = count;
                    reached.push(e.neighbor);
                }
            }
        }
        held.set(vec_bytes(&reached));
        count += 1;
    }
    count
}

/// Whether the mesh is in one piece: every facet with area reached from the first across the mesh's edges (a mesh
/// of none is). One piece is one body; of several, [`bodies`] says which are bodies apart and which a body's
/// cavities. It costs a walk over the facets, where bodies costs the solid's first steps. Stopped by `watch`, false.
pub fn in_one_piece(mesh: &Mesh, watch: &Watch) -> bool {
    let area = |t: usize| mesh.degenerate.get(t).is_some_and(|d| !d);
    let Some(seed) = watch.indices(mesh.count).find(|&t| area(t)) else { return !watch.stopped() };
    // each facet seen once and reached once at most
    let mut held = watch.charge("the mesh's pieces");
    if held.set(mesh.count.saturating_mul(size_of::<bool>() + size_of::<usize>())) {
        return false;
    }
    let mut seen = vec![false; mesh.count];
    let mut reached = Vec::with_capacity(mesh.count);
    reached.push(seed);
    seen[seed] = true;
    let mut next = 0;
    while next < reached.len() && !watch.ticks(1) {
        let t = reached[next];
        next += 1;
        for e in mesh.adjacency.get(t).into_iter().flatten() {
            if area(e.neighbor) && seen.get(e.neighbor) == Some(&false) {
                seen[e.neighbor] = true;
                reached.push(e.neighbor);
            }
        }
    }
    !watch.stopped() && reached.len() == watch.indices(mesh.count).filter(|&t| area(t)).count() && !watch.stopped()
}

/// The cell size vertices are welded by: 1e-6 of the diagonal.
fn weld_grid(mesh: &Mesh) -> f64 {
    1e-6 * mesh.diagonal.max(1e-300)
}

/// The cell a point is welded in.
fn weld_key(p: V3, grid: f64) -> [i64; 3] {
    p.map(|c| (c / grid + 0.5).floor() as i64)
}

/// Build's first steps ([`check`]), each reported to `step` (1: welded, 2: oriented). A refusal names the defects
/// of the mesh behind it ([`defects`]).
fn topology<'w, 'a>(mesh: &Mesh, watch: &'w Watch<'a>, step: &dyn Fn(usize) -> Result<(), Error>) -> Result<Topology<'w, 'a>, Error> {
    let (verts, mut tv, src) = weld(mesh, watch);
    step(1)?;
    if tv.is_empty() {
        return Err(String::from("the mesh has no facets with area").into());
    }
    // the facets as given, before orient turns any: what is wrong with a mesh that is no solid is counted on them
    let given = tv.clone();
    let mut held = watch.charge("the solid's facets");
    held.set(vec_bytes(&verts) + 2 * vec_bytes(&tv) + vec_bytes(&src));
    let refused = |why: String| -> Error {
        match defects(&given, watch) {
            d if watch.stopped() || d.is_empty() => why.into(),
            d => format!("{why}; in the mesh as given: {d}").into(),
        }
    };
    let tol = mesh.exact().max(1e-9 * mesh.diagonal);
    // stopped, orient may fail for want of what it did not reach: the watch says why first
    let oriented = orient(&verts, &mut tv, tol, watch);
    step(2)?;
    let Oriented { body, twin, bodies, shell, shells } = oriented.map_err(&refused)?;
    let arrays = vec_bytes(&body) + vec_bytes(&twin) + vec_bytes(&shell) + vec_bytes(&shells);
    held.set(vec_bytes(&verts) + 2 * vec_bytes(&tv) + vec_bytes(&src) + arrays);
    let mut members: Vec<Vec<usize>> = vec![Vec::new(); shells.len()];
    for (t, &s) in watch.watched(shell.iter().enumerate()) {
        members[s].push(t);
    }
    // each shell encloses a volume: a body's outer one outward, a void inward (so a void's counts against the total)
    let mut total = 0.0;
    for (m, sh) in watch.watched(members.iter().zip(&shells)) {
        let area: f64 = watch
            .watched(m)
            .map(|&t| {
                let [a, b, c] = tv[t].map(|i| verts[i as usize]);
                0.5 * norm(cross(sub(b, a), sub(c, a)))
            })
            .sum();
        let signed = volume(&verts, &tv, m, watch) / 6.0;
        let enclosed = signed * if sh.void { -1.0 } else { 1.0 };
        total += signed;
        if !(enclosed > 1e-9 * area.powf(1.5)) && !watch.stopped() {
            return Err(refused(String::from("a body encloses no volume (its facets lie flat on each other)")));
        }
    }
    watch.check()?;
    drop(given);
    held.set(vec_bytes(&verts) + vec_bytes(&tv) + vec_bytes(&src) + arrays);
    Ok(Topology { verts, tv, src, body, twin, bodies, shell, shells, volume: total, tol, held })
}

/// What keeps a mesh from being a solid, counted over its welded facets as given (before any is turned):
/// "<n> open edges (one facet), <n> edges of more than two facets, <n> edges two facets run the same way, <n> facets
/// lying on another (<n> the same way round)", the counts that are not 0; empty when there are none.
/// Stopped by `watch`, it counts what it reached.
fn defects(tv: &[[u32; 3]], watch: &Watch) -> String {
    let [open, crowded, same_way, stacked, stacked_same] = defects_found(tv, watch, |_| {});
    let parts = [
        (open, "open edges (one facet)".to_string()),
        (crowded, "edges of more than two facets".to_string()),
        (same_way, "edges two facets run the same way".to_string()),
        (stacked, format!("facets lying on another ({stacked_same} the same way round)")),
    ];
    parts.iter().filter(|(n, _)| *n > 0).map(|(n, what)| format!("{n} {what}")).collect::<Vec<_>>().join(", ")
}

/// A defect [`defects`] counts, by the welded vertices it is at.
enum Defect {
    /// An edge of one facet.
    Open([u32; 2]),
    /// An edge of more than two facets.
    Crowded([u32; 2]),
    /// An edge more of whose facets run it one way than the other.
    SameWay([u32; 2]),
    /// A facet on the same three vertices as one before it, and whether one of those runs round them the same way.
    Stacked([u32; 3], bool),
}

/// [`defects`]' counts (open, crowded, same way, stacked, stacked the same way round), each defect told to `found`
/// (nothing to tell: no more work than the counts).
fn defects_found(tv: &[[u32; 3]], watch: &Watch, mut found: impl FnMut(Defect)) -> [usize; 5] {
    let mut held = watch.charge("the solid's defects");
    let by_edge = edge_map(tv, &mut held, watch);
    let (mut open, mut crowded, mut same_way) = (0usize, 0usize, 0usize);
    for (&(a, b), hs) in watch.watched(&by_edge) {
        let fwd = hs.iter().filter(|&&h| tv[h / 3][h % 3] == a).count();
        let back = hs.len() - fwd;
        match hs.len() {
            1 => {
                open += 1;
                found(Defect::Open([a, b]));
            }
            n if n > 2 => {
                crowded += 1;
                found(Defect::Crowded([a, b]));
            }
            _ => {}
        }
        if hs.len() > 1 && fwd != back {
            same_way += 1;
            found(Defect::SameWay([a, b]));
        }
    }
    drop(by_edge);
    // facets on the same three vertices: each facet's corners sorted, and in the order they run (from the least)
    let mut by_corners: HashMap<[u32; 3], Vec<[u32; 3]>> = HashMap::default();
    for (t, v) in watch.watched(tv.iter().enumerate()) {
        held.at(t, || map_bytes(&by_corners) + by_corners.len() * size_of::<[u32; 3]>());
        let mut key = *v;
        key.sort_unstable();
        let k = (0..3).min_by_key(|&k| v[k]).unwrap_or(0);
        by_corners.entry(key).or_default().push([v[k], v[(k + 1) % 3], v[(k + 2) % 3]]);
    }
    let (mut stacked, mut stacked_same) = (0usize, 0usize);
    for (key, runs) in watch.watched(&by_corners) {
        stacked += runs.len() - 1;
        // the facets beyond the first of each way round that lie on one the same way
        let first = runs.first().copied();
        let same = runs.iter().filter(|r| Some(**r) == first).count();
        stacked_same += same - 1 + (runs.len() - same).saturating_sub(1);
        // each facet beyond the first, the same way round as one before it or not (as many of them as counted): a
        // facet runs round its three vertices one of two ways
        let mut other = false;
        for r in watch.watched(runs.iter().skip(1)) {
            let same = Some(*r) == first || std::mem::replace(&mut other, true);
            found(Defect::Stacked(*key, same));
        }
    }
    [open, crowded, same_way, stacked, stacked_same]
}

/// Where a mesh is no solid ([`defects_located`]), over its welded facets as given: the open edges (one facet), the
/// edges of more than two facets, the edges two facets run the same way (each by its two ends), and the facets lying
/// on another (each by its corners, and whether it runs round them as one of the others does).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Defects {
    pub open: Vec<[V3; 2]>,
    pub crowded: Vec<[V3; 2]>,
    pub same_way: Vec<[V3; 2]>,
    pub stacked: Vec<([V3; 3], bool)>,
}

/// What keeps `mesh` from being a solid, where it is: the defects [`check`]'s and [`build`]'s refusals count, each
/// located (all empty for a closed, consistently oriented mesh; a refusal of another kind has none to show).
///
/// # Errors
/// [`Error::Cancelled`] when the watch said to stop (or the quota was passed).
pub fn defects_located(mesh: &Mesh, watch: &Watch) -> Result<Defects, Error> {
    let (verts, tv, _) = weld(mesh, watch);
    let mut held = watch.charge("the solid's defects: where");
    held.set(vec_bytes(&verts) + vec_bytes(&tv));
    watch.check()?;
    let at = |i: u32| verts.get(i as usize).copied().unwrap_or([f64::NAN; 3]);
    let mut d = Defects::default();
    let mut n = 0usize;
    defects_found(&tv, watch, |f| {
        match f {
            Defect::Open(e) => d.open.push(e.map(at)),
            Defect::Crowded(e) => d.crowded.push(e.map(at)),
            Defect::SameWay(e) => d.same_way.push(e.map(at)),
            Defect::Stacked(c, same) => d.stacked.push((c.map(at), same)),
        }
        n += 1;
        let arrays = vec_bytes(&verts) + vec_bytes(&tv);
        held.at(n, || arrays + vec_bytes(&d.open) + vec_bytes(&d.crowded) + vec_bytes(&d.same_way) + vec_bytes(&d.stacked));
    });
    watch.check()?;
    Ok(d)
}

/// Distinct vertices (as the mesh pairs them, to 1e-6 of the diagonal), each facet with three of them, and the mesh
/// facet each came from. A sliver, a facet whose middle vertex lies on its long edge (an STL's way of filling a
/// T-junction), is dropped and the facet across that edge split at the vertex instead: the same surface, closed.
fn weld(mesh: &Mesh, watch: &Watch) -> (Vec<V3>, Vec<[u32; 3]>, Vec<usize>) {
    let grid = weld_grid(mesh);
    let mut ids: HashMap<[i64; 3], u32> = HashMap::default();
    let mut verts = Vec::new();
    let (mut tv, mut src) = (Vec::new(), Vec::new());
    // charged as they fill (build_watched holds what they come to)
    let mut held = watch.charge("the solid's vertices");
    for t in watch.indices(mesh.count) {
        held.at(t, || map_bytes(&ids) + vec_bytes(&verts) + vec_bytes(&tv) + vec_bytes(&src));
        let v = [0, 1, 2].map(|k| {
            let p = mesh.corner(t, k);
            *ids.entry(weld_key(p, grid)).or_insert_with(|| {
                verts.push(p);
                (verts.len() - 1) as u32
            })
        });
        if v[0] != v[1] && v[1] != v[2] && v[0] != v[2] {
            tv.push(v);
            src.push(t);
        }
    }
    if split_slivers(&verts, &mut tv, &mut src, grid, watch) {
        tv.clear();
        src.clear();
    }
    (verts, tv, src)
}

/// Each sliver (a vertex within `flat` of the opposite, longest edge) removed, the facet across that edge split in
/// two at the vertex; round after round, until a round splits nothing. One that cannot be split (no single facet
/// across, or a sliver lying on another) stays. Returns whether every facet is a sliver.
///
/// Each round judges the facets and their edges as they were when it began. Only the first looks at every facet:
/// no other facet's corners move, so a later round looks only at the slivers left and the facets the round before
/// made or changed, and the edges' map is mended by what changed rather than built again: a round costs what it
/// changes, not the mesh. A chain of slivers filling one long edge (T-junctions at many points of it) goes about
/// one sliver every two rounds: each sliver's long edge is the next sliver's, so only the one against the real
/// facet across shrinks the chain, while those between split each other into slivers again.
fn split_slivers(verts: &[V3], tv: &mut Vec<[u32; 3]>, src: &mut Vec<usize>, flat: f64, watch: &Watch) -> bool {
    let p = |i: u32| verts[i as usize];
    // the sliver's long edge as (k: from corner k to k + 1), where it is one
    let sliver = |t: &[u32; 3]| -> Option<usize> {
        let k = (0..3)
            .max_by(|&i, &j| {
                let l = |k: usize| norm(sub(p(t[(k + 1) % 3]), p(t[k])));
                l(i).total_cmp(&l(j))
            })
            .unwrap_or(0);
        let (a, b, c) = (p(t[k]), p(t[(k + 1) % 3]), p(t[(k + 2) % 3]));
        let e = sub(b, a);
        (norm(cross(sub(c, a), e)) <= flat * norm(e)).then_some(k)
    };
    let mut held = watch.charge("the solid's slivers");
    // the facets each round looks at (None: all of them), the facets removed, and the round that last touched each
    let mut candidates: Option<Vec<usize>> = None;
    let (mut dead, mut stamp): (Vec<bool>, Vec<usize>) = (Vec::new(), Vec::new());
    let mut removed = 0;
    // each directed edge's facets, made in the first round that has slivers
    let mut by_edge: Option<HashMap<(u32, u32), Vec<usize>>> = None;
    let mut bound = usize::MAX;
    let mut round = 0;
    let every = loop {
        // stopped: the caller asks again and returns Cancelled
        if watch.cancelled() {
            return false;
        }
        round += 1;
        let slivers: Vec<(usize, usize)> = match &candidates {
            None => watch.indices(tv.len()).filter_map(|t| sliver(&tv[t]).map(|k| (t, k))).collect(),
            Some(c) => watch.watched(c).filter(|&&t| !dead[t]).filter_map(|&t| sliver(&tv[t]).map(|k| (t, k))).collect(),
        };
        if slivers.is_empty() || watch.stopped() {
            break false;
        }
        if slivers.len() == tv.len() - removed {
            return true;
        }
        if by_edge.is_none() {
            // a guard against splits that only ever make slivers again: rounds enough for two per sliver
            bound = 100 + 4 * slivers.len();
            dead = vec![false; tv.len()];
            stamp = vec![0; tv.len()];
        }
        if round > bound {
            break false;
        }
        let by_edge = by_edge.get_or_insert_with(|| {
            let mut m: HashMap<(u32, u32), Vec<usize>> = HashMap::default();
            for (t, v) in watch.watched(tv.iter().enumerate()) {
                held.at(t, || map_bytes(&m) + 3 * m.len() * size_of::<usize>());
                for k in 0..3 {
                    m.entry((v[k], v[(k + 1) % 3])).or_default().push(t);
                }
            }
            m
        });
        if watch.stopped() {
            return false;
        }
        let mut split = false;
        // edges the splits so far made: two splits must not make one edge twice
        let mut made: super::hashing::HashSet<(u32, u32)> = super::hashing::HashSet::default();
        // the facets this round changed (with their corners before; None: made) and removed
        let (mut changed, mut killed): (Vec<(usize, Option<[u32; 3]>)>, Vec<usize>) = (Vec::new(), Vec::new());
        for &(t, k) in watch.watched(&slivers) {
            let v = tv[t];
            let (a, b, c) = (v[k], v[(k + 1) % 3], v[(k + 2) % 3]);
            let across = by_edge.get(&(b, a)).map_or(&[][..], |n| &n[..]);
            let [n] = across else { continue };
            let n = *n;
            if stamp[t] == round || stamp[n] == round || dead[n] {
                continue;
            }
            // n runs b to a, then d: it becomes (b, c, d) and (c, a, d)
            let w = tv[n];
            let Some(j) = (0..3).find(|&j| w[j] == b && w[(j + 1) % 3] == a) else { continue };
            let d = w[(j + 2) % 3];
            // two slivers on each other, or a vertex already joined to d (a thin face of a real solid, not a
            // T-junction: the split would lay two facets on the ones there): nothing to split
            let joined = |p: u32, q: u32| by_edge.contains_key(&(p, q)) || by_edge.contains_key(&(q, p)) || made.contains(&(p.min(q), p.max(q)));
            if d == c || joined(c, d) {
                continue;
            }
            made.insert((c.min(d), c.max(d)));
            dead[t] = true;
            removed += 1;
            stamp[t] = round;
            stamp[n] = round;
            killed.push(t);
            changed.push((n, Some(w)));
            tv[n] = [b, c, d];
            tv.push([c, a, d]);
            src.push(src[n]);
            dead.push(false);
            stamp.push(round);
            changed.push((tv.len() - 1, None));
            split = true;
        }
        if !split || watch.stopped() {
            break false;
        }
        // the map mended: the removed facets' edges and the changed ones' old edges out, the changed ones' new edges in
        let unlist = |m: &mut HashMap<(u32, u32), Vec<usize>>, f: usize, v: [u32; 3]| {
            for k in 0..3 {
                let e = (v[k], v[(k + 1) % 3]);
                if let Some(l) = m.get_mut(&e) {
                    l.retain(|&x| x != f);
                    if l.is_empty() {
                        m.remove(&e);
                    }
                }
            }
        };
        for &t in watch.watched(&killed) {
            unlist(by_edge, t, tv[t]);
        }
        for &(f, before) in watch.watched(&changed) {
            if let Some(w) = before {
                unlist(by_edge, f, w);
            }
            let v = tv[f];
            for k in 0..3 {
                by_edge.entry((v[k], v[(k + 1) % 3])).or_default().push(f);
            }
        }
        // the next round's: the slivers left and the facets changed, in their order
        let mut next: Vec<usize> = watch.watched(&slivers).map(|s| s.0).filter(|&t| !dead[t]).chain(changed.iter().map(|c| c.0)).collect();
        next.sort_unstable();
        next.dedup();
        held.set(map_bytes(by_edge) + 3 * by_edge.len() * size_of::<usize>() + vec_bytes(&dead) + vec_bytes(&stamp) + vec_bytes(&next));
        candidates = Some(next);
    };
    // the removed facets dropped, the rest in their order
    if removed > 0 {
        let keep: Vec<bool> = watch.indices(tv.len()).map(|t| !dead.get(t).copied().unwrap_or(false)).collect();
        // stopped: keep may be short (the caller asks again and returns Cancelled)
        if watch.stopped() {
            return false;
        }
        let mut i = 0;
        tv.retain(|_| (keep[i], i += 1).0);
        let mut i = 0;
        src.retain(|_| (keep[i], i += 1).0);
    }
    every
}

/// Each edge's half-edges (half-edge t * 3 + k runs from corner k to k + 1), by its two vertices, the lower first.
/// The edges' lists of two half-edges or so are charged to `held` as they fill, and with the caller's table of a
/// half-edge each once made.
fn edge_map(tv: &[[u32; 3]], held: &mut Charge, watch: &Watch) -> HashMap<(u32, u32), Vec<usize>> {
    let mut by_edge: HashMap<(u32, u32), Vec<usize>> = HashMap::with_capacity_and_hasher(tv.len() * 3 / 2, Fixed::default());
    for (t, v) in watch.watched(tv.iter().enumerate()) {
        held.at(t, || map_bytes(&by_edge) + 2 * by_edge.len() * size_of::<usize>());
        for k in 0..3 {
            let (a, b) = (v[k], v[(k + 1) % 3]);
            by_edge.entry((a.min(b), a.max(b))).or_default().push(t * 3 + k);
        }
    }
    held.set(map_bytes(&by_edge) + 2 * by_edge.len() * size_of::<usize>() + tv.len() * 3 * size_of::<usize>());
    by_edge
}

fn normal_of([a, b, c]: [V3; 3]) -> V3 {
    normalize(cross(sub(b, a), sub(c, a)))
}

/// Two directions square to `d` and to each other: perp's, and `d` cross it (unit when `d` is).
fn square_to(d: V3) -> (V3, V3) {
    let x = perp(d);
    (x, cross(d, x))
}

/// The mesh's shells and bodies, as [`orient`] finds them.
struct Oriented {
    /// Each facet's body.
    body: Vec<usize>,
    /// Each half-edge's twin.
    twin: Vec<usize>,
    bodies: usize,
    /// Each facet's shell, and each shell's body and whether it is a void.
    shell: Vec<usize>,
    shells: Vec<Shell>,
}

/// Each facet's shell and body and each half-edge's twin, every body's outer shell turned outward (positive volume)
/// and every void inward. Which facets pair round an edge that shells share is told by where their material is, so the
/// facets are paired as the mesh gives them, and only the closed shells this makes are turned outward, each
/// remembering which way the mesh gave it (the facets between shared edges alone are open, and the volume of an open
/// surface is nobody's); those that are cavities ([`voids`]) are turned to face into them; then they are paired, now
/// that it is known whose each is, and turned again until none turns. Bodies given inside out were paired through the
/// empty space round them, not through their material: they are turned over whole, cavities and all, and told from the
/// start.
/// Stopped by `watch`, it may fail for want of what it did not reach: the caller checks the watch first.
fn orient(verts: &[V3], tv: &mut [[u32; 3]], tol: f64, watch: &Watch) -> Result<Oriented, String> {
    let mut held = watch.charge("the solid's edges");
    let mut again = true;
    let outside = loop {
        let given = twins(verts, tv, &[], tol, watch)?;
        held.set(vec_bytes(&given));
        let (parts, turned) = turn_outward(verts, tv, &given, &[], watch);
        if !watch.watched(&turned).any(|t| *t) && !watch.stopped() {
            // every shell a body, as given
            return Ok(bodies_of(parts, given, &[], watch));
        }
        let given_out: Vec<bool> = watch.watched(&turned).map(|t| !t).collect();
        held.set(vec_bytes(&given) + vec_bytes(&given_out));
        let Nested { outside, root_out } = voids(verts, tv, &parts, &given_out, tol, watch);
        if watch.stopped() {
            return Err(String::from("stopped"));
        }
        if !again || watch.watched(&root_out).all(|out| *out) {
            held.set(vec_bytes(&given) + vec_bytes(&given_out) + vec_bytes(&outside));
            break outside;
        }
        // every shell faces outward now: those given the other way from the outermost round them face inward again
        again = false;
        for (v, &s) in watch.watched(tv.iter_mut().zip(&parts)) {
            if given_out[s] != root_out[s] {
                v.swap(1, 2);
            }
        }
    };
    let void: Vec<bool> = watch.watched(&outside).map(|&o| o != NONE).collect();
    held.set(vec_bytes(&outside) + vec_bytes(&void));
    for (t, _) in watch.watched(void.iter().enumerate()).filter(|(_, v)| **v) {
        tv[t].swap(1, 2);
    }
    for _ in 0..4 {
        let twin = twins(verts, tv, &outside, tol, watch)?;
        let (shell, turned) = turn_outward(verts, tv, &twin, &void, watch);
        if watch.stopped() {
            return Err(String::from("stopped"));
        }
        if !watch.watched(&turned).any(|t| *t) {
            return Ok(bodies_of(shell, twin, &outside, watch));
        }
    }
    Err("the mesh's bodies cannot be turned outward (facets touching along an edge overlap)".into())
}

/// The shells' bodies: a body for each shell with a facet that is no void's, in order; a void shell is of the body
/// of the shell just outside it (`outside`: for a void's facets, a facet of that shell; empty when there is none).
fn bodies_of(shell: Vec<usize>, twin: Vec<usize>, outside: &[usize], watch: &Watch) -> Oriented {
    let n = watch.watched(&shell).max().map_or(0, |s| s + 1);
    let mut shells = vec![Shell { body: NONE, void: true }; n];
    for (t, &s) in watch.watched(shell.iter().enumerate()) {
        if outside.get(t).is_none_or(|&o| o == NONE) {
            shells[s].void = false;
        }
    }
    let mut bodies = 0;
    for sh in watch.watched(shells.iter_mut()).filter(|sh| !sh.void) {
        sh.body = bodies;
        bodies += 1;
    }
    for (t, &o) in watch.watched(outside.iter().enumerate()).filter(|(_, o)| **o != NONE) {
        let s = shell[t];
        if shells[s].body == NONE {
            shells[s].body = shells[shell[o]].body;
        }
    }
    // a void with no body outside it (the shell outside it a void too: containment that does not nest) is a body
    for sh in watch.watched(shells.iter_mut()).filter(|sh| sh.body == NONE) {
        sh.body = bodies;
        bodies += 1;
    }
    let body = watch.watched(&shell).map(|&s| shells[s].body).collect();
    Oriented { body, twin, bodies, shell, shells }
}

/// How a mesh's shells lie in each other ([`voids`]).
struct Nested {
    /// For each facet of a void, a facet of the shell just outside it, NONE for the others: empty when no shell is a void.
    outside: Vec<usize>,
    /// Each shell: whether the outermost one round it, itself where there is none, was given facing outward.
    root_out: Vec<bool>,
}

/// Which of the mesh's shells are voids, and which way the body round each was given. `part`: each facet's shell, every
/// shell closed and turned outward; `given_out`: whether the mesh gave each facing outward. A void is told by which
/// way it faces, nesting alone telling only where it is. The shell just
/// outside one is the deepest of those it is inside; the outermost, at depth 0, is a body, and the way it was given
/// is the way the mesh gives material (a mesh given wholly inside out gives all its shells the other way). Then,
/// from the outside in: a shell given the way of the outermost one around it holds material, a body (an island in a
/// cavity, or one embedded in another body); given the other way inside a body's shell, it bounds a cavity of it, a
/// void, unless points of it lie on both sides of that shell (the two cross: a void that pokes out through its
/// body's skin bounds no cavity, so it is left a body, overlapping); given the other way inside a void, a cavity
/// in empty space, it means nothing as one and is left a body too. So no shell given as material is subtracted.
/// One shell is inside another when its box is within the other's and a point of it is inside the other
/// ([`inside::Shells::within`]). The pairs whose boxes nest are found by a sweep along the axis the boxes overlap least on, each
/// shell weighed only against those whose span on it holds the start of its own.
fn voids(verts: &[V3], tv: &[[u32; 3]], part: &[usize], given_out: &[bool], tol: f64, watch: &Watch) -> Nested {
    let n = watch.watched(part).max().map_or(0, |s| s + 1);
    let none = |root_out: Vec<bool>| Nested { outside: Vec::new(), root_out };
    if n < 2 {
        return none(given_out.to_vec());
    }
    let mut held = watch.charge("the solid's shells");
    let mut members: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (t, &s) in watch.watched(part.iter().enumerate()) {
        members[s].push(t);
    }
    let boxes: Vec<(V3, V3)> = watch
        .watched(&members)
        .map(|m| {
            let corners = watch.watched(m).flat_map(|&t| tv[t].map(|i| verts[i as usize]));
            corners.fold(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]), |(lo, hi), p| {
                (std::array::from_fn(|k| lo[k].min(p[k])), std::array::from_fn(|k| hi[k].max(p[k])))
            })
        })
        .collect();
    if held.set(vec_bytes(&members) + size_of_val(part) + vec_bytes(&boxes)) {
        return none(Vec::new());
    }
    let holds = |a: usize, b: usize| (0..3).all(|k| boxes[b].0[k] <= boxes[a].0[k] && boxes[a].1[k] <= boxes[b].1[k]);
    // the axis the boxes overlap least on: the least sum of their spans on it over the span of them all
    let crowd = |k: usize| {
        let (lo, hi) = watch.watched(&boxes).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), b| (lo.min(b.0[k]), hi.max(b.1[k])));
        watch.watched(&boxes).map(|b| b.1[k] - b.0[k]).sum::<f64>() / (hi - lo)
    };
    let axis = (0..3).map(|k| (crowd(k), k)).min_by(|p, q| p.0.total_cmp(&q.0)).map_or(0, |(_, k)| k);
    // the shells by where their boxes start on it; those begun and not yet ended there, the only ones that can hold
    // the next (a box ended before one starts holds neither it nor any after it)
    let mut order: Vec<usize> = watch.indices(n).collect();
    order.sort_by(|&p, &q| cmp_f64(boxes[p].0[axis], boxes[q].0[axis]).then(p.cmp(&q)));
    let (mut active, mut begun): (Vec<usize>, usize) = (Vec::new(), 0);
    let mut asked = inside::Shells::new(verts, tv, &members, tol, watch);
    // (inner, outer): which shells are inside which
    let mut inside: Vec<(usize, usize)> = Vec::new();
    for (i, &a) in watch.watched(order.iter().enumerate()) {
        let start = boxes[a].0[axis];
        while begun < n && boxes[order[begun]].0[axis] <= start && !watch.ticks(1) {
            active.push(order[begun]);
            begun += 1;
        }
        if watch.ticks(active.len()) {
            break;
        }
        active.retain(|&b| boxes[b].1[axis] >= start);
        for &b in watch.watched(&active) {
            if a != b && holds(a, b) && asked.within(a, b) {
                inside.push((a, b));
            }
        }
        held.at(i, || vec_bytes(&members) + size_of_val(part) + vec_bytes(&boxes) + vec_bytes(&order) + vec_bytes(&active) + vec_bytes(&inside));
    }
    // in the order of (inner, outer), so that of two shells as deep outside one the first is just outside it
    inside.sort_unstable();
    let mut depth = vec![0usize; n];
    for &(a, _) in watch.watched(&inside) {
        depth[a] += 1;
    }
    // the shell just outside each: the deepest of those it is inside
    let mut parent = vec![NONE; n];
    for &(a, b) in watch.watched(&inside) {
        if parent[a] == NONE || depth[b] > depth[parent[a]] {
            parent[a] = b;
        }
    }
    held.set(vec_bytes(&members) + vec_bytes(&boxes) + vec_bytes(&inside) + 4 * n * size_of::<usize>());
    if watch.stopped() {
        return none(Vec::new());
    }
    // from the outside in: the way the outermost shell around each was given, and whether each is a void
    let mut by_depth: Vec<usize> = watch.indices(n).collect();
    by_depth.sort_by_key(|&s| (depth[s], s));
    let (mut root_out, mut void) = (vec![false; n], vec![false; n]);
    for &s in watch.watched(&by_depth) {
        let p = parent[s];
        root_out[s] = if p == NONE { given_out[s] } else { root_out[p] };
        void[s] = p != NONE && given_out[s] != root_out[s] && !void[p] && {
            let (_, out) = asked.sides(s, p);
            !out
        };
    }
    if watch.stopped() || !watch.watched(&void).any(|v| *v) {
        return none(root_out);
    }
    drop(asked);
    let mut outside = vec![NONE; tv.len()];
    held.set(vec_bytes(&members) + vec_bytes(&outside) + vec_bytes(&boxes) + vec_bytes(&inside) + 4 * n * size_of::<usize>());
    for s in watch.indices(n).filter(|&s| void[s]) {
        let o = members[parent[s]][0];
        for &t in watch.watched(&members[s]) {
            outside[t] = o;
        }
    }
    if watch.stopped() { none(Vec::new()) } else { Nested { outside, root_out } }
}

/// The point of the triangle `[a, b, c]` nearest the origin (by the region of the triangle the origin faces: a
/// corner, an edge or the inside).
fn nearest_on_triangle([a, b, c]: [V3; 3]) -> V3 {
    let (ab, ac) = (sub(b, a), sub(c, a));
    let (d1, d2) = (-dot(ab, a), -dot(ac, a));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let (d3, d4) = (-dot(ab, b), -dot(ac, b));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return add(a, scale(ab, d1 / (d1 - d3)));
    }
    let (d5, d6) = (-dot(ab, c), -dot(ac, c));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return add(a, scale(ac, d2 / (d2 - d6)));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        return add(b, scale(sub(c, b), (d4 - d3) / ((d4 - d3) + (d5 - d6))));
    }
    let den = va + vb + vc;
    if !(den.abs() > 0.0) {
        return a;
    }
    add(a, add(scale(ab, vb / den), scale(ac, vc / den)))
}

/// Each facet's connected part over `twin` (NONE: no neighbour there), each turned outward, or inward where every
/// facet of it is in `void` (empty: none is); whether each part turned.
fn turn_outward(verts: &[V3], tv: &mut [[u32; 3]], twin: &[usize], void: &[bool], watch: &Watch) -> (Vec<usize>, Vec<bool>) {
    let mut body = vec![NONE; tv.len()];
    let (mut bodies, mut turned) = (0, Vec::new());
    for s in watch.indices(tv.len()) {
        if body[s] != NONE {
            continue;
        }
        let (mut stack, mut members) = (vec![s], vec![]);
        body[s] = bodies;
        while let Some(t) = stack.pop() {
            if watch.ticks(1) {
                break;
            }
            members.push(t);
            for k in 0..3 {
                let h = twin[t * 3 + k];
                if h != NONE && body[h / 3] == NONE {
                    body[h / 3] = bodies;
                    stack.push(h / 3);
                }
            }
        }
        let inward = !void.is_empty() && watch.watched(&members).all(|&t| void[t]);
        let turn = (volume(verts, tv, &members, watch) < 0.0) != inward;
        if turn {
            for &t in watch.watched(&members) {
                tv[t].swap(1, 2);
            }
        }
        turned.push(turn);
        bodies += 1;
    }
    (body, turned)
}

/// Six times the volume the facets enclose (about their first vertex, for precision).
fn volume(verts: &[V3], tv: &[[u32; 3]], tris: &[usize], watch: &Watch) -> f64 {
    let Some(&first) = tris.first() else { return 0.0 };
    let o = verts[tv[first][0] as usize];
    watch
        .watched(tris)
        .map(|&t| {
            let [a, b, c] = tv[t].map(|i| sub(verts[i as usize], o));
            dot(a, cross(b, c))
        })
        .sum()
}

/// How far (in tolerances) a point may slide along surfaces all but tangent to where they meet: what takes it farther is
/// the rounding of their fits, not the part's shape ([`snap_beside`]).
const SLID: f64 = 5.0;

/// How near (in tolerances) [`snap_beside`] brings a point to surfaces all but tangent: an edge between such points is
/// farther off than they are, and has the same tolerance to keep.
const BESIDE: f64 = 0.1;

/// A way to bring a point onto surfaces: [`snap`] or [`snap_beside`].
type Snap = fn(V3, &[On], f64, f64) -> Option<V3>;

/// [`snap`], but where surfaces all but tangent would have the point slide farther than [`SLID`] to where they meet, or
/// meet nowhere near, it goes straight onto them: a fillet and its wall touch in a line, and their fits' rounding moves
/// the line they cross in far along them, or parts them by a hair.
fn snap_beside(x0: V3, on: &[On], tol: f64, reach: f64) -> Option<V3> {
    let exact = snap(x0, on, tol, reach);
    if exact.is_some_and(|x| norm(sub(x, x0)) <= SLID * tol) {
        return exact;
    }
    snap_within(x0, on, tol, reach, Some(BESIDE * tol)).or(exact)
}

/// The point nearest `x0` on every surface (Gauss-Newton, the least-norm step, halved while it does not bring the
/// point closer; least squares past three surfaces), or None when they do not meet within `reach` of it, to `tol`.
/// Where a step cannot be solved, the point so far is judged.
/// Steps stop short of the surfaces only where they are tangent and the point is on both already.
/// A patch is asked once per step for its distance and normal together ([`On::foot`]).
fn snap(x0: V3, on: &[On], tol: f64, reach: f64) -> Option<V3> {
    snap_within(x0, on, tol, reach, on.iter().any(|f| matches!(f, On::Patch(_))).then_some(tol))
}

/// [`snap`]; with `near`, a step that slides along surfaces all but tangent is not taken: within `near` of all of them the
/// point stays, else it goes straight onto them.
fn snap_within(x0: V3, on: &[On], tol: f64, reach: f64, near: Option<f64>) -> Option<V3> {
    let worst = |x: V3| on.iter().map(|f| f.distance(x).abs()).fold(0.0, f64::max);
    let mut x = x0;
    let mut now = worst(x);
    // each surface's distance and normal at the point, over again at every step
    let (mut s, mut n): (Vec<f64>, Vec<V3>) = Default::default();
    for _ in 0..50 {
        if !(now > 1e-6 * tol) {
            break;
        }
        s.clear();
        n.clear();
        for f in on {
            let (distance, normal) = f.foot(x);
            s.push(distance);
            n.push(normal);
        }
        let mut dx = if on.len() <= 3 {
            let step = match on.len() {
                1 => least_norm::<1>(&s, &n),
                2 => least_norm::<2>(&s, &n),
                _ => least_norm::<3>(&s, &n),
            };
            let Some(d) = step else { break };
            d
        } else {
            // damped: surfaces whose normals agree (a plane tangent to a cylinder) leave a direction free
            let mut a = [[1e-12, 0.0, 0.0], [0.0, 1e-12, 0.0], [0.0, 0.0, 1e-12]];
            let mut r = [0.0; 3];
            for (ni, si) in n.iter().zip(&s) {
                for i in 0..3 {
                    r[i] -= ni[i] * si;
                    for j in 0..3 {
                        a[i][j] += ni[i] * ni[j];
                    }
                }
            }
            let Some(d) = solve3(a, r) else { break };
            d
        };
        // the step, halved until it brings the point nearer (None: 40 halvings did not)
        let nearer = |mut dx: V3| {
            for _ in 0..=40 {
                if worst(add(x, dx)) < now {
                    return Some(dx);
                }
                dx = scale(dx, 0.5);
            }
            None
        };
        // a patch all but tangent to another surface (two patches either side of a smooth seam, a patch rising
        // from a plane): their meeting is ill-conditioned, the least-norm step slides along them by the residual
        // over the sine of their angle, and the patch's own distances are resolved only so far. A step ten times
        // longer than the point is off is not taken: on both within `near`, the point stays; else it
        // moves by the mean of each surface's own step to it, onto both within how far they lie apart there
        if let Some(near) = near
            && norm(dx) > 10.0 * now
        {
            if now <= near {
                break;
            }
            let k = n.len() as f64;
            dx = (0..n.len()).fold([0.0; 3], |d, i| sub(d, scale(n[i], s[i] / k)));
        }
        let step = nearer(dx);
        let Some(dx) = step else { break };
        x = add(x, dx);
        now = worst(x);
    }
    (finite3(x) && now <= tol && norm(sub(x, x0)) <= reach).then_some(x)
}

/// The shortest step that takes a point onto K surfaces as they lie there: its distances `s` from them along their normals
/// `n`. None where the normals leave it open.
fn least_norm<const K: usize>(s: &[f64], n: &[V3]) -> Option<V3> {
    let g = std::array::from_fn(|i| std::array::from_fn(|j| dot(n[i], n[j]) + if i == j { 1e-12 } else { 0.0 }));
    let y = solve_n::<K>(g, std::array::from_fn(|i| s[i]))?;
    Some((0..K).fold([0.0; 3], |d, i| sub(d, scale(n[i], y[i]))))
}

/// How far an edge on a patch may bow from its chord, as a share of its length, and be drawn straight: an arc turning
/// some 2 degrees in all.
const STRAIGHT: f64 = 0.004;

/// The share of the tolerance below which a bow is the fit's own unevenness, not the face's shape.
const UNEVEN: f64 = 0.05;

/// How near an edge's curve through `p` keeps to its surfaces. A patch bends by itself, and under a loose tolerance a
/// short edge on it bows less than that altogether: there no more than a [`STRAIGHT`] share of its length, so that it
/// bends as its face does; but no nearer than twice what its own points are off or an [`UNEVEN`] share of `tol`, nor farther than `tol`.
fn nearness(p: &[V3], on: &[On; 2], tol: f64, watch: &Watch) -> f64 {
    if !on.iter().any(|f| matches!(f, On::Patch(_))) {
        return tol;
    }
    let length: f64 = watch.watched(p.windows(2)).map(|w| norm(sub(w[1], w[0]))).sum();
    let least = (STRAIGHT * length).max(UNEVEN * tol);
    if least >= tol {
        return tol;
    }
    let off = watch.watched(p).flat_map(|&q| on.iter().map(move |f| f.distance(q).abs())).fold(0.0, f64::max);
    least.max(2.0 * off).min(tol)
}

/// Points along an edge on both surfaces: between each two, while the chord's middle strays from either by more
/// than `tol` (on a patch, [`nearness`]), the middle moved onto both (at most a quarter of the chord away: a curve farther off is not this
/// boundary), past a step back within `tol` ([`steady`]). None when that fails.
fn refine(p: &[V3], on: &[On; 2], tol: f64, watch: &Watch) -> Option<Vec<V3>> {
    refine_by(snap, p, on, tol, watch)
}

/// [`refine`], each middle moved by `snap`.
fn refine_by(snap: Snap, p: &[V3], on: &[On; 2], tol: f64, watch: &Watch) -> Option<Vec<V3>> {
    let p = &*steady(p, tol, watch);
    // nearer than the tolerance asks where the surfaces allow it; where they do not (all but tangent), as it asks
    let near = nearness(p, on, tol, watch);
    if near < tol
        && let Some(out) = refined(snap, p, on, near, watch)
    {
        return Some(out);
    }
    refined(snap, p, on, tol, watch)
}

/// [`refine`]'s points, to within `tol` as it is given.
fn refined(snap: Snap, p: &[V3], on: &[On; 2], tol: f64, watch: &Watch) -> Option<Vec<V3>> {
    // each split a tick: a recursion as long as the edge is
    fn split((a, b): (V3, V3), snap: Snap, on: &[On; 2], tol: f64, depth: u32, out: &mut Vec<V3>, watch: &Watch) -> Option<()> {
        if watch.ticks(1) {
            return None;
        }
        let m = scale(add(a, b), 0.5);
        if on.iter().all(|f| f.distance(m).abs() <= tol) {
            out.push(b);
            return Some(());
        }
        let reach = (0.25 * norm(sub(b, a))).max(100.0 * tol);
        let m = if depth > 0 {
            snap(m, on, tol, reach)?
        } else {
            return None;
        };
        split((a, m), snap, on, tol, depth - 1, out, watch)?;
        split((m, b), snap, on, tol, depth - 1, out, watch)
    }
    let mut out = vec![*p.first()?];
    for w in p.windows(2) {
        split((w[0], w[1]), snap, on, tol, 12, &mut out, watch)?;
    }
    Some(out)
}

/// Where two surfaces meet along given points ([`meeting`]).
pub struct Meeting {
    /// The points given, moved onto both surfaces (one as near the one before it as the tolerance left out).
    pub points: Vec<V3>,
    /// The curve through them.
    pub curve: EdgeCurve,
}

/// Why [`meeting`] found no curve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unmet {
    /// The surfaces do not meet within reach of this point (its number).
    Apart(usize),
    /// Two points at least are needed: the curve is no circle known from the surfaces alone.
    TooFew,
    /// Between two points the curve strays too far from them: they need more between, or are not in order along it.
    Strays,
    /// The two are one surface (of one kind with the same parameters, facing either way): they meet everywhere, in
    /// no curve.
    Same,
    /// Told to stop.
    Stopped,
}

/// The curve two surfaces meet in along `points`, in order (closed: the first again at the end), as a solid's edge is made
/// along a border's vertices: each point moved onto both surfaces, at most `reach`; then the line or circle the two meet in
/// where that is one, else a B-spline through the points and as many more as keep it within `tol` of both. It is the branch
/// the points lie along: the others are not looked for. One point is enough for a circle, whole.
///
/// # Errors
/// [`Unmet`]: why there is none.
pub fn meeting(a: &Surface, b: &Surface, points: &[V3], tol: f64, reach: f64, watch: &Watch) -> Result<Meeting, Unmet> {
    meeting_on([On::Fitted(*a), On::Fitted(*b)], points, tol, reach, watch)
}

/// [`meeting`], either surface a patch or a linear extrusion too: with one of those no circle is known from the surfaces
/// alone, so two points at least are needed, and the curve is the one through the points.
///
/// # Errors
/// [`Unmet`]: why there is none.
pub fn meeting_on(on: [On; 2], points: &[V3], tol: f64, reach: f64, watch: &Watch) -> Result<Meeting, Unmet> {
    if same_on(&on[0], &on[1]) {
        return Err(Unmet::Same);
    }
    let mut p: Vec<V3> = Vec::with_capacity(points.len());
    for (k, &q) in watch.watched(points.iter().enumerate()) {
        let x = snap(q, &on, tol, reach).ok_or(Unmet::Apart(k))?;
        if p.last().is_none_or(|&l| norm(sub(x, l)) > tol) {
            p.push(x);
        }
    }
    if watch.stopped() {
        return Err(Unmet::Stopped);
    }
    let (Some(&first), Some(&last)) = (p.first(), p.last()) else { return Err(Unmet::TooFew) };
    // stopped, a step below may find nothing for want of what it did not reach: the watch says why
    let failed = |e: Unmet| if watch.stopped() { Unmet::Stopped } else { e };
    let curve = if let Some(k) = meeting_curve(&on[0], &on[1], &p, tol, watch) {
        let k = k.through(first, last, tol).unwrap_or(k);
        if p.len() < 2 && matches!(k, Curve::Line { .. }) {
            return Err(Unmet::TooFew);
        }
        for q in watch.watched(p.iter_mut()) {
            *q = k.project(*q);
        }
        known_curve(&k, &p, watch).ok_or_else(|| failed(Unmet::TooFew))?
    } else {
        if p.len() < 2 {
            return Err(Unmet::TooFew);
        }
        let fine = refine(&p, &on, tol, watch).ok_or_else(|| failed(Unmet::Strays))?;
        curve_through(&fine, Some(&on), tol, watch).ok_or_else(|| failed(Unmet::TooFew))?
    };
    if watch.stopped() { Err(Unmet::Stopped) } else { Ok(Meeting { points: p, curve }) }
}

impl EdgeCurve {
    /// Points along the curve to draw it by, from its start to `end` (a circle's, where it stops: its start again, or none
    /// told apart from it, the whole circle). A B-spline whose degree, control points and knots do not agree (or of a
    /// degree past the cubic): its control points.
    pub fn drawn(&self, end: V3, watch: &Watch) -> Vec<V3> {
        use std::f64::consts::TAU;
        match self {
            EdgeCurve::Line { origin, dir, length } => vec![*origin, add(*origin, scale(*dir, *length))],
            EdgeCurve::Circle { frame, radius } => {
                let side = cross(frame.axis, frame.ref_dir);
                let d = sub(end, frame.origin);
                let to = dot(d, side).atan2(dot(d, frame.ref_dir)).rem_euclid(TAU);
                let to = if to > 1e-9 && to < TAU - 1e-9 { to } else { TAU };
                // a chord every 3 degrees at most
                let n = (to / TAU * 120.0).ceil().max(1.0) as usize;
                let at = |k: usize| {
                    let (sin, cos) = (to * k as f64 / n as f64).sin_cos();
                    add(frame.origin, scale(add(scale(frame.ref_dir, cos), scale(side, sin)), *radius))
                };
                (0..=n).map(at).collect()
            }
            EdgeCurve::BSpline { degree, control, knots } => {
                let formed = *degree <= MAX_DEGREE && control.len() > *degree && control.len().checked_add(degree + 1) == Some(knots.len());
                if *degree <= 1 || !formed {
                    return control.clone();
                }
                let mut out = Vec::new();
                for w in watch.watched(knots.windows(2)).filter(|w| w[1] > w[0]) {
                    out.extend((0..8).map(|k| eval(knots, *degree, control, w[0] + (w[1] - w[0]) * k as f64 / 8.0)));
                }
                out.extend(control.last());
                out
            }
        }
    }
}

/// The surface `s` turned to the points `pts`: a cone's distance and normal are those of the nappe its axis points
/// to, so points lying on the whole behind its apex (on the other nappe) take the same cone round the axis reversed,
/// its apex and half angle kept (there its normal is `u cos(a) + axis sin(a)`, not `u cos(a) - axis sin(a)`). Any other
/// surface, or a cone the points lie in front of, as it is.
fn facing(s: Surface, pts: impl Iterator<Item = V3>) -> Surface {
    let Surface::Cone { axis, apex, half_angle } = s else { return s };
    let behind = pts.map(|p| dot(sub(p, apex), axis)).sum::<f64>() < 0.0;
    if behind { Surface::Cone { axis: neg(axis), apex, half_angle } } else { s }
}

/// A fitted surface placed: a cone at the face's mean height above its apex (`pts`: the face's points, read for a
/// cone only), where its radius is.
fn placed<I: Iterator<Item = V3>>(s: &Surface, pts: impl FnOnce() -> I) -> FaceSurface {
    match *s {
        Surface::Plane { origin, normal } => FaceSurface::Plane { frame: Frame::new(origin, normal, perp(normal)) },
        Surface::Cylinder { axis, point, radius } => FaceSurface::Cylinder { frame: Frame::new(point, axis, perp(axis)), radius },
        Surface::Cone { axis, apex, half_angle } => {
            let mut count = 0usize;
            let sum = pts().inspect(|_| count += 1).map(|p| dot(sub(p, apex), axis)).sum::<f64>();
            let h = sum / count.max(1) as f64;
            // a guard: a face behind the apex (`facing` turns its cone before) placed round the axis reversed, its
            // radius positive
            let (along, h) = if h < 0.0 { (neg(axis), -h) } else { (axis, h) };
            FaceSurface::Cone { frame: Frame::new(add(apex, scale(along, h)), along, perp(axis)), radius: h * half_angle.tan(), half_angle }
        }
        Surface::Sphere { center, radius } => FaceSurface::Sphere { frame: Frame::new(center, [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]), radius },
        Surface::Torus { axis, center, major, minor } => FaceSurface::Torus { frame: Frame::new(center, axis, perp(axis)), major, minor },
    }
}

/// A known line or circle, run the way `p` goes along it, through both its end vertices exactly (they are on it to
/// the tolerance; a reader checks a vertex's gap to its edge against its own, smaller one). None for no points.
fn known_curve(k: &Curve, p: &[V3], watch: &Watch) -> Option<EdgeCurve> {
    let (&a, &z) = (p.first()?, p.last()?);
    Some(match *k {
        Curve::Line { dir, .. } => {
            let len = norm(sub(z, a));
            let d = if len > 0.0 { scale(sub(z, a), 1.0 / len) } else { dir };
            EdgeCurve::Line { origin: a, dir: d, length: len.max(1e-12) }
        }
        Curve::Circle { centre, axis, radius } => {
            // an arc: the circle through its ends and its middle, on the known one
            let mid = if p.len() >= 3 { p.get(p.len() / 2).copied().unwrap_or(a) } else { k.project(scale(add(a, z), 0.5)) };
            let (centre, axis, radius) = match circle(a, mid, z) {
                Some((c, n, r)) if a != z && dot(n, axis).abs() > 0.5 => (c, if dot(n, axis) >= 0.0 { n } else { neg(n) }, r),
                _ => (centre, axis, radius),
            };
            let turn: f64 = watch.watched(p.windows(2)).map(|w| dot(cross(sub(w[0], centre), sub(w[1], centre)), axis)).sum();
            let ax = if turn >= 0.0 { axis } else { neg(axis) };
            EdgeCurve::Circle { frame: Frame::new(centre, ax, sub(a, centre)), radius }
        }
    })
}

/// The curve through `p` in order: a line or a circle when every point is within `tol` of one (on a patch,
/// [`nearness`]) and the circle keeps to both surfaces between its points too, else a cubic B-spline through them. None
/// for fewer than two points.
fn curve_through(p: &[V3], on: Option<&[On; 2]>, tol: f64, watch: &Watch) -> Option<EdgeCurve> {
    let (&a, &z) = (p.first()?, p.last()?);
    let tol = on.map_or(tol, |on| nearness(p, on, tol, watch));
    let d = sub(z, a);
    let len = norm(d);
    if len > tol && watch.watched(p).all(|&q| norm(cross(sub(q, a), d)) / len <= tol) {
        return Some(EdgeCurve::Line { origin: a, dir: scale(d, 1.0 / len), length: len });
    }
    if p.len() >= 3 {
        let n = p.len() - 1;
        let closed = len <= tol;
        let (i, j) = if closed { (n / 3, 2 * n / 3) } else { (n / 2, n) };
        if let (Some(&pi), Some(&pj)) = (p.get(i), p.get(j))
            && let Some((c, ax, rad)) = circle(a, pi, pj)
        {
            let fits = watch.watched(p).all(|&q| dot(sub(q, c), ax).abs() <= tol && (norm(sub(q, c)) - rad).abs() <= tol);
            // and turns one way: every step goes round the axis the same way
            let one_way = watch.watched(p.windows(2)).all(|w| dot(cross(sub(w[0], c), sub(w[1], c)), ax) > 0.0);
            // and lies on both surfaces between its points: some circle runs through any three, and on a long step, or along a
            // curve that is nearly a circle, it may leave them on its way to the next
            let k = Curve::Circle { centre: c, axis: ax, radius: rad };
            let between = on.is_none_or(|on| {
                watch.watched(p.windows(2)).all(|w| {
                    let q = k.project(scale(add(w[0], w[1]), 0.5));
                    on.iter().all(|f| f.distance(q).abs() <= tol)
                })
            });
            if fits && one_way && between && i > 0 && j > i {
                return Some(EdgeCurve::Circle { frame: Frame::new(c, ax, sub(a, c)), radius: rad });
            }
        }
    }
    bspline(p, on, tol, watch)
}

/// The polyline through `p`: a line between two points apart, else a B-spline of degree 1 at chord-length
/// parameters ([`chords`]). None for fewer than two points.
fn polyline(p: &[V3], watch: &Watch) -> Option<EdgeCurve> {
    let (&a, &z) = (p.first()?, p.last()?);
    let d = sub(z, a);
    let len = norm(d);
    if p.len() == 2 && len > 0.0 {
        return Some(EdgeCurve::Line { origin: a, dir: scale(d, 1.0 / len), length: len });
    }
    let (control, t) = chords(p, watch)?;
    let mut knots = vec![0.0];
    knots.extend(t);
    knots.push(1.0);
    Some(EdgeCurve::BSpline { degree: 1, control, knots })
}

/// The points `p` at chord-length parameters from 0 to 1, those whose parameter would not be past the one before
/// left out (a point on the one before, or a hair from it where the length so far is long): each knot of a curve
/// through them past the one before. The last point stays, the one before it left out instead. None for fewer
/// than two points, or a length that is not a number.
fn chords(p: &[V3], watch: &Watch) -> Option<(Vec<V3>, Vec<f64>)> {
    if p.len() < 2 {
        return None;
    }
    let mut t = vec![0.0; p.len()];
    for k in watch.watched(1..p.len()) {
        t[k] = t[k - 1] + norm(sub(p[k], p[k - 1])).max(1e-300);
    }
    let total = t[p.len() - 1];
    if watch.stopped() || !(total.is_finite() && total > 0.0) {
        return None;
    }
    watch.watched(t.iter_mut()).for_each(|v| *v /= total);
    // every parameter past the one before: the points as they are
    if watch.watched(t.windows(2)).all(|w| w[0] < w[1]) {
        return Some((p.to_vec(), t));
    }
    let (mut q, mut u): (Vec<V3>, Vec<f64>) = (vec![p[0]], vec![t[0]]);
    for (&x, &v) in watch.watched(p.iter().zip(&t).skip(1)) {
        match u.last() {
            Some(&last) if v > last => {
                q.push(x);
                u.push(v);
            }
            _ => {}
        }
    }
    // the last point is the curve's end: in place of the one kept before it, unless that is the first
    if q.last() != p.last()
        && let (Some(&x), Some(&v)) = (p.last(), t.last())
    {
        if q.len() >= 2 {
            q.pop();
            u.pop();
        }
        q.push(x);
        u.push(v);
    }
    (!watch.stopped() && q.len() >= 2).then_some((q, u))
}

/// The cubic (or lower) B-spline through every point, at chord-length parameters with knots by averaging (The NURBS
/// Book 9.8); on a patch, through as few of them as keep it on both surfaces ([`thinned`]).
/// None for fewer than two points.
fn bspline(p: &[V3], on: Option<&[On; 2]>, tol: f64, watch: &Watch) -> Option<EdgeCurve> {
    if let Some(c) = on.and_then(|on| sectioned(p, on, tol, watch)) {
        return Some(c);
    }
    if let Some(on) = on.filter(|on| on.iter().any(|o| matches!(o, On::Patch(_))))
        && let Some(c) = thinned(p, on, tol, watch)
    {
        return Some(c);
    }
    let (q, t) = chords(p, watch)?;
    let p = q.as_slice();
    let n = p.len();
    let deg = MAX_DEGREE.min(n - 1);
    let mut knots = vec![0.0; deg + 1];
    for j in watch.watched(1..n - deg) {
        knots.push(t[j..j + deg].iter().sum::<f64>() / deg as f64);
    }
    knots.extend(std::iter::repeat_n(1.0, deg + 1));
    // the cubic where it stays on both surfaces between its points (it can swing out where they bunch up)
    let ctrl = if deg <= 1 {
        Some(p.to_vec())
    } else {
        interpolate(&knots, deg, &t, p, watch).filter(|c| {
            on.is_none_or(|on| {
                watch.watched(t.windows(2)).all(|w| {
                    let q = eval(&knots, deg, c, 0.5 * (w[0] + w[1]));
                    on.iter().all(|f| f.distance(q).abs() <= tol)
                })
            })
        })
    };
    Some(match ctrl {
        Some(control) => EdgeCurve::BSpline { degree: deg, control, knots },
        // a singular system, or a cubic that strays: the polyline through them, as close as the points are
        None => {
            let mut knots = vec![0.0];
            knots.extend(watch.watched(t.iter().copied()));
            knots.push(1.0);
            EdgeCurve::BSpline { degree: 1, control: p.to_vec(), knots }
        }
    })
}

/// The least cosine between an extrusion's direction and a plane's normal for its profile to be carried onto the plane:
/// past it the plane runs so nearly along the direction that a hair's move across it is a long one along the edge.
const SECTION_LEAST: f64 = 0.1;

/// The edge where a linear extrusion ([`Nurbs::extrusion`]) meets a plane across its direction: its profile, each control
/// point carried along the direction onto the plane, the stretch between the edge's ends. Exact, and with no more
/// pieces than the profile has there. None for any other two surfaces, a plane nearly along the direction, or an edge
/// that is not one run along the profile (its points `p` turning back), or lies off the two surfaces or its ends by
/// more than `tol`.
fn sectioned(p: &[V3], on: &[On; 2], tol: f64, watch: &Watch) -> Option<EdgeCurve> {
    let (n, origin, normal) = match on {
        [On::Patch(n), On::Fitted(Surface::Plane { origin, normal })] | [On::Fitted(Surface::Plane { origin, normal }), On::Patch(n)] => {
            (n, *origin, *normal)
        }
        _ => return None,
    };
    let dir = normalize(n.extrusion()?);
    let across = dot(dir, normal);
    if !(across.abs() >= SECTION_LEAST) {
        return None;
    }
    let (&start, &end) = (p.first()?, p.last()?);
    // where each point lies along the profile: one way, or it is no single run
    let along: Vec<f64> = watch.watched(p).filter_map(|&q| n.nearest(q, None)).map(|f| f.uv[0]).collect();
    if watch.stopped() || along.len() != p.len() {
        return None;
    }
    let (from, to) = (*along.first()?, *along.last()?);
    let back = to < from;
    let slack = tol / norm(n.derivs([0.5 * (from + to), n.domain()[1][0]]).du).max(f64::MIN_POSITIVE);
    if watch.watched(along.windows(2)).any(|w| if back { w[1] > w[0] + slack } else { w[1] < w[0] - slack }) {
        return None;
    }
    let degree = n.degree()[0];
    let profile: Vec<V3> = n.control().iter().step_by(2).map(|&c| add(c, scale(dir, dot(sub(origin, c), normal) / across))).collect();
    let (mut control, mut knots) = stretch(&n.knots()[0], degree, &profile, from.min(to), from.max(to))?;
    if back {
        control.reverse();
        knots.reverse();
        knots.iter_mut().for_each(|k| *k = 1.0 - *k);
    }
    // through both its vertices exactly: they are on both surfaces to within the tolerance
    if !(norm(sub(*control.first()?, start)) <= tol && norm(sub(*control.last()?, end)) <= tol) {
        return None;
    }
    *control.first_mut()? = start;
    *control.last_mut()? = end;
    let holds = |u: f64| {
        let q = eval(&knots, degree, &control, u);
        on.iter().all(|f| f.distance(q).abs() <= tol)
    };
    let fits = watch.watched(knots.windows(2)).filter(|w| w[1] > w[0]).all(|w| [0.25, 0.5, 0.75].iter().all(|&a| holds(w[0] + a * (w[1] - w[0]))));
    (fits && !watch.stopped()).then_some(EdgeCurve::BSpline { degree, control, knots })
}

/// The stretch from `a` to `b` of the B-spline curve of these knots and control points, clamped at both, its parameter
/// run from 0 to 1: each new control point the curve's polar form at the new knots it answers for (The NURBS Book 5.2,
/// as knots inserted until `a` and `b` cut it). None where `a` and `b` are not in its domain, `a` before `b`.
fn stretch(knots: &[f64], deg: usize, control: &[V3], a: f64, b: f64) -> Option<(Vec<V3>, Vec<f64>)> {
    let n = control.len();
    let (&lo, &hi) = (knots.get(deg)?, knots.get(n)?);
    if !(1..=MAX_DEGREE).contains(&deg) || n > ASK_EVERY || !(lo <= a && a < b && b <= hi) {
        return None;
    }
    // a knot a hair from an end is the end's: no span of rounding alone
    let hair = 1e-9 * (b - a);
    let mut cut = vec![a; deg + 1];
    cut.extend(knots.iter().copied().filter(|&k| k > a + hair && k < b - hair));
    cut.extend(std::iter::repeat_n(b, deg + 1));
    let mut out = Vec::with_capacity(cut.len() - deg - 1);
    for i in 0..cut.len() - deg - 1 {
        // a new span the point has a say in, and the old one it lies in
        let w = cut.get(i..=i + deg + 1)?.windows(2).find(|w| w[1] > w[0])?;
        let middle = 0.5 * (w[0] + w[1]);
        let span = knots.partition_point(|&k| k <= middle).checked_sub(1)?.clamp(deg, n - 1);
        let mut d = [[0.0; 3]; MAX_DEGREE + 1];
        for (j, e) in d.iter_mut().enumerate().take(deg + 1) {
            *e = *control.get(span - deg + j)?;
        }
        for r in 1..=deg {
            let t = *cut.get(i + r)?;
            for j in (r..=deg).rev() {
                let (k0, k1) = (*knots.get(span - deg + j)?, *knots.get(j + 1 + span - r)?);
                let s = if k1 > k0 { (t - k0) / (k1 - k0) } else { 0.0 };
                d[j] = add(scale(d[j - 1], 1.0 - s), scale(d[j], s));
            }
        }
        out.push(d[deg]);
    }
    // 0 and 1 exactly at the ends
    let unit = cut
        .iter()
        .map(|&k| {
            if k == a {
                0.0
            } else if k == b {
                1.0
            } else {
                (k - a) / (b - a)
            }
        })
        .collect();
    Some((out, unit))
}

/// The cubic through every second, fourth, eighth... of the points `p` along an edge on a patch (and the last), the
/// sparsest that still holds both surfaces `on` within `tol` at every point's parameter and the quarters between,
/// and passes each point within a quarter of the chords beside it (refine's own reach). An edge's points are placed
/// so that the chords between them hold the surfaces, far closer than a cubic needs, and every span of an edge is a
/// piece a reader integrates a face over. None where not even every second point will do, or for fewer than five.
fn thinned(p: &[V3], on: &[On; 2], tol: f64, watch: &Watch) -> Option<EdgeCurve> {
    let (q, t) = chords(p, watch)?;
    let n = q.len();
    if n < 5 {
        return None;
    }
    let mut best = None;
    let mut step = 2;
    while (n - 1) / step >= 1 && !watch.stopped() {
        // every step-th point, and the last
        let mut pick: Vec<usize> = watch.watched((0..n).step_by(step)).collect();
        if pick.last() != Some(&(n - 1)) {
            pick.push(n - 1);
        }
        let (sp, st): (Vec<V3>, Vec<f64>) = watch.watched(&pick).map(|&k| (q[k], t[k])).unzip();
        if watch.stopped() {
            return None;
        }
        let deg = MAX_DEGREE.min(sp.len() - 1);
        let mut knots = vec![0.0; deg + 1];
        for j in watch.watched(1..sp.len() - deg) {
            knots.push(st[j..j + deg].iter().sum::<f64>() / deg as f64);
        }
        knots.extend(std::iter::repeat_n(1.0, deg + 1));
        // stopped: the knots may be short
        if watch.stopped() {
            return None;
        }
        let control = if deg <= 1 { Some(sp.clone()) } else { interpolate(&knots, deg, &st, &sp, watch) };
        let Some(control) = control else { break };
        let holds = |u: f64| {
            let x = eval(&knots, deg, &control, u);
            on.iter().all(|f| f.distance(x).abs() <= tol)
        };
        // on both at each point's parameter and at the quarters of each span between two
        let between = |k: usize| [0.25, 0.5, 0.75].iter().all(|&a| holds(t[k] + a * (t[k + 1] - t[k])));
        let fits = watch.watched(0..n).all(|k| {
            let x = eval(&knots, deg, &control, t[k]);
            // where the surfaces all but touch, their meeting is ill-defined and the points placed on both wander
            // along them: a point dropped is passed within a quarter of the chords beside it
            let room = [k.checked_sub(1), Some(k + 1)]
                .iter()
                .filter_map(|&j| j.and_then(|j| q.get(j)))
                .map(|&p| 0.25 * norm(sub(p, q[k])))
                .fold(0.0, f64::max);
            norm(sub(x, q[k])) <= room && holds(t[k]) && (k + 1 == n || between(k))
        });
        if !fits {
            break;
        }
        best = Some(EdgeCurve::BSpline { degree: deg, control, knots });
        if pick.len() <= 2 {
            break;
        }
        step *= 2;
    }
    best
}

/// The control points of the B-spline through `p` at parameters `t`: the collocation system is banded (a row's
/// nonzeros are one span's deg + 1 basis functions), solved by elimination within the band without pivoting, which
/// it needs none of (The NURBS Book 9.2.1).
fn interpolate(knots: &[f64], deg: usize, t: &[f64], p: &[V3], watch: &Watch) -> Option<Vec<V3>> {
    let n = p.len();
    let rows: Vec<(usize, [f64; MAX_DEGREE + 1])> = watch.watched(t).map(|&u| basis(knots, deg, n, u)).collect();
    // stopped: rows may be short
    if watch.stopped() {
        return None;
    }
    let bw = watch
        .watched(rows.iter().enumerate())
        .map(|(i, (s, _))| (i as isize - *s as isize).unsigned_abs().max((*s + deg).abs_diff(i)))
        .max()
        .unwrap_or(0);
    let width = 2 * bw + 1;
    let mut a = vec![0.0; n * width];
    let at = |i: usize, k: usize| i * width + k + bw - i;
    for (i, (s, nb)) in watch.watched(rows.iter().enumerate()) {
        for (j, &v) in nb.iter().take(deg + 1).enumerate() {
            a[at(i, s + j)] = v;
        }
    }
    let mut x = p.to_vec();
    for j in watch.indices(n) {
        let piv = a[at(j, j)];
        if !(piv.abs() > 1e-14) {
            return None;
        }
        for i in j + 1..n.min(j + bw + 1) {
            let f = a[at(i, j)] / piv;
            if f == 0.0 {
                continue;
            }
            for k in j..n.min(j + bw + 1) {
                a[at(i, k)] -= f * a[at(j, k)];
            }
            x[i] = sub(x[i], scale(x[j], f));
        }
    }
    for j in watch.watched((0..n).rev()) {
        let mut v = x[j];
        for k in j + 1..n.min(j + bw + 1) {
            v = sub(v, scale(x[k], a[at(j, k)]));
        }
        x[j] = scale(v, 1.0 / a[at(j, j)]);
    }
    (!watch.stopped() && watch.watched(&x).all(|&q| finite3(q))).then_some(x)
}

/// The circle through three points: its centre, unit normal (turning a to b to c) and radius.
fn circle(a: V3, b: V3, c: V3) -> Option<(V3, V3, f64)> {
    let (u, v) = (sub(b, a), sub(c, a));
    let n = cross(u, v);
    let nn = dot(n, n);
    if !(nn > 1e-24 * dot(u, u) * dot(v, v)) {
        return None;
    }
    let off = scale(add(scale(cross(n, u), dot(v, v)), scale(cross(v, n), dot(u, u))), 0.5 / nn);
    let centre = add(a, off);
    Some((centre, scale(n, 1.0 / nn.sqrt()), norm(off)))
}

/// A line or a circle where two surfaces meet.
#[derive(Clone, Copy, Debug)]
enum Curve {
    Line { at: V3, dir: V3 },
    Circle { centre: V3, axis: V3, radius: f64 },
}

/// A surface's section in a plane of 2D coordinates: a line (a point and a unit direction) or a circle.
#[derive(Clone, Copy)]
enum Section {
    Line([f64; 2], [f64; 2]),
    Circle([f64; 2], f64),
}

impl Curve {
    /// The curve through both points, within `tol`: as it is, or moved to them along its own direction (a line) or
    /// axis (a circle, to their height and radius).
    fn through(&self, a: V3, b: V3, tol: f64) -> Option<Curve> {
        let on = |k: &Curve| [a, b].iter().all(|&q| norm(sub(k.project(q), q)) <= tol);
        if on(self) {
            return Some(*self);
        }
        let moved = match *self {
            Curve::Line { dir, .. } => Curve::Line { at: a, dir },
            Curve::Circle { centre, axis, .. } => {
                let (ha, hb) = (dot(sub(a, centre), axis), dot(sub(b, centre), axis));
                let centre = add(centre, scale(axis, 0.5 * (ha + hb)));
                let radial = |q: V3| norm(sub(sub(q, centre), scale(axis, dot(sub(q, centre), axis))));
                Curve::Circle { centre, axis, radius: 0.5 * (radial(a) + radial(b)) }
            }
        };
        on(&moved).then_some(moved)
    }

    fn project(&self, q: V3) -> V3 {
        match *self {
            Curve::Line { at, dir } => add(at, scale(dir, dot(sub(q, at), dir))),
            Curve::Circle { centre, axis, radius } => {
                let d = sub(q, centre);
                let rad = sub(d, scale(axis, dot(d, axis)));
                let u = if norm(rad) > 1e-300 { normalize(rad) } else { perp(axis) };
                add(centre, scale(u, radius))
            }
        }
    }

    /// Where two surfaces meet along points `p`, when that is a line or a circle: coaxial surfaces of revolution (a
    /// plane square to the axis among them) meet in circles, where their profiles in (height, radius) meet; surfaces
    /// along one direction (planes, cylinders) in lines, where their sections square to it meet. Tangent ones too:
    /// the profiles' meeting is solved in closed form, so a fillet's edge is its tangent circle or line, not points
    /// scattered across the band where the two surfaces are within the tolerance of each other.
    fn meeting(a: &Surface, b: &Surface, p: &[V3], tol: f64, watch: &Watch) -> Option<Curve> {
        let (mean, extent) = spread(p, tol, watch);
        let parallel = |u: V3, v: V3| norm(cross(u, v)) * extent <= tol;
        let square = |u: V3, v: V3| dot(u, v).abs() * extent <= tol;
        let curve = Self::revolved(a, b, mean, tol, &parallel).or_else(|| Self::extruded(a, b, mean, tol, &parallel, &square))?;
        // it must be this edge: through its points
        (watch.watched(p).all(|&q| norm(sub(curve.project(q), q)) <= 100.0 * tol) && !watch.stopped()).then_some(curve)
    }

    /// Coaxial surfaces of revolution: a circle about the axis, where their profiles (height, radius) meet.
    fn revolved(a: &Surface, b: &Surface, mean: V3, tol: f64, parallel: &dyn Fn(V3, V3) -> bool) -> Option<Curve> {
        use Surface::*;
        // the axis: a cylinder's, cone's or torus's, else a plane's normal through a sphere's centre, or two spheres'
        let axis_of = |s: &Surface| match *s {
            Cylinder { axis, point, .. } => Some((point, axis)),
            Cone { axis, apex, .. } => Some((apex, axis)),
            Torus { axis, center, .. } => Some((center, axis)),
            _ => None,
        };
        let (o, ax) = match (axis_of(a).or(axis_of(b)), a, b) {
            (Some(x), _, _) => x,
            (None, Plane { normal, .. }, Sphere { center, .. }) | (None, Sphere { center, .. }, Plane { normal, .. }) => (*center, *normal),
            (None, Sphere { center: c1, .. }, Sphere { center: c2, .. }) => (*c1, normalize(sub(*c2, *c1))),
            _ => return None,
        };
        if !finite3(ax) {
            return None;
        }
        let on_axis = |q: V3| {
            let d = sub(q, o);
            norm(sub(d, scale(ax, dot(d, ax)))) <= tol
        };
        let height = |q: V3| dot(sub(q, o), ax);
        let profile = |s: &Surface| -> Option<Section> {
            match *s {
                Plane { origin, normal } if parallel(normal, ax) => Some(Section::Line([height(origin), 0.0], [0.0, 1.0])),
                Cylinder { axis, point, radius } if parallel(axis, ax) && on_axis(point) => Some(Section::Line([0.0, radius], [1.0, 0.0])),
                Cone { axis, apex, half_angle } if parallel(axis, ax) && on_axis(apex) => {
                    let s = dot(axis, ax).signum();
                    Some(Section::Line([height(apex), 0.0], [s * half_angle.cos(), half_angle.sin()]))
                }
                Sphere { center, radius } if on_axis(center) => Some(Section::Circle([height(center), 0.0], radius)),
                Torus { axis, center, major, minor } if parallel(axis, ax) && on_axis(center) => {
                    Some(Section::Circle([height(center), major], minor))
                }
                _ => None,
            }
        };
        let (pa, pb) = (profile(a)?, profile(b)?);
        let z = height(mean);
        let near = [z, norm(sub(sub(mean, o), scale(ax, z)))];
        let [z, r] = meet(pa, pb, near, tol)?;
        (r > tol).then(|| Curve::Circle { centre: add(o, scale(ax, z)), axis: ax, radius: r })
    }

    /// Surfaces along one direction (planes along it, cylinders about it): a line along it, where their sections
    /// square to it meet.
    fn extruded(a: &Surface, b: &Surface, mean: V3, tol: f64, parallel: &dyn Fn(V3, V3) -> bool, square: &dyn Fn(V3, V3) -> bool) -> Option<Curve> {
        use Surface::*;
        let dir = match (a, b) {
            (Cylinder { axis, .. }, _) | (_, Cylinder { axis, .. }) => *axis,
            (Plane { normal: n1, .. }, Plane { normal: n2, .. }) => normalize(cross(*n1, *n2)),
            _ => return None,
        };
        if !finite3(dir) {
            return None;
        }
        let (e1, e2) = square_to(dir);
        let flat = |q: V3| [dot(sub(q, mean), e1), dot(sub(q, mean), e2)];
        let section = |s: &Surface| -> Option<Section> {
            match *s {
                // a plane along the direction: its normal square to it
                Plane { origin, normal } if square(normal, dir) => {
                    let along = normalize(cross(normal, dir));
                    Some(Section::Line(flat(origin), [dot(along, e1), dot(along, e2)]))
                }
                Cylinder { axis, point, radius } if parallel(axis, dir) => Some(Section::Circle(flat(point), radius)),
                _ => None,
            }
        };
        let [u, v] = meet(section(a)?, section(b)?, [0.0, 0.0], tol)?;
        Some(Curve::Line { at: add(mean, add(scale(e1, u), scale(e2, v))), dir })
    }
}

/// The points' mean, and how far they reach from it (at least 1000 x `tol`): the scale over which a turn of a plane or
/// an axis shows.
fn spread(p: &[V3], tol: f64, watch: &Watch) -> (V3, f64) {
    let mean = scale(watch.watched(p).fold([0.0; 3], |s, &q| add(s, q)), 1.0 / p.len() as f64);
    let extent = watch.watched(p).map(|&q| norm(sub(q, mean))).fold(1000.0 * tol, f64::max);
    (mean, extent)
}

/// A cone's half angle in (0, pi/2): one given negative is the same cone with its axis reversed. None for a cone with
/// no such angle; any other surface as it is.
fn canonical(s: Surface) -> Option<Surface> {
    match s {
        Surface::Cone { axis, apex, half_angle } => {
            let (axis, half_angle) = if half_angle < 0.0 { (neg(axis), -half_angle) } else { (axis, half_angle) };
            (half_angle > 0.0 && half_angle < std::f64::consts::FRAC_PI_2).then_some(Surface::Cone { axis, apex, half_angle })
        }
        s => Some(s),
    }
}

/// Whether two surfaces are one: of one kind with exactly the same parameters, or the same surface facing the other
/// way (a plane's normal negated; a cylinder's or torus's axis negated; a cone's axis and half angle both negated).
/// They meet everywhere, in no curve. Surfaces that only agree within a tolerance are two. (Exact equality, no
/// tolerance; +0 and -0 are one number, as a negated axis gives them.)
fn coincide(a: &Surface, b: &Surface) -> bool {
    use Surface::*;
    let eq = |x: f64, y: f64| cmp_f64(x, y) == std::cmp::Ordering::Equal;
    let same = |u: V3, v: V3| (0..3).all(|k| eq(u[k], v[k]));
    let either = |u: V3, v: V3| same(u, v) || same(u, neg(v));
    match (*a, *b) {
        (Plane { origin: o1, normal: n1 }, Plane { origin: o2, normal: n2 }) => same(o1, o2) && either(n1, n2),
        (Cylinder { axis: a1, point: p1, radius: r1 }, Cylinder { axis: a2, point: p2, radius: r2 }) => either(a1, a2) && same(p1, p2) && eq(r1, r2),
        (Cone { axis: a1, apex: x1, half_angle: h1 }, Cone { axis: a2, apex: x2, half_angle: h2 }) => {
            same(x1, x2) && ((same(a1, a2) && eq(h1, h2)) || (same(a1, neg(a2)) && eq(h1, -h2)))
        }
        (Sphere { center: c1, radius: r1 }, Sphere { center: c2, radius: r2 }) => same(c1, c2) && eq(r1, r2),
        (Torus { axis: a1, center: c1, major: m1, minor: n1 }, Torus { axis: a2, center: c2, major: m2, minor: n2 }) => {
            either(a1, a2) && same(c1, c2) && eq(m1, m2) && eq(n1, n2)
        }
        _ => false,
    }
}

/// Where two sections meet nearest `near`; where they touch, or cross within `tol` of touching (fits of tangent
/// surfaces), the touching point.
fn meet(a: Section, b: Section, near: [f64; 2], tol: f64) -> Option<[f64; 2]> {
    let dist = |p: [f64; 2]| (p[0] - near[0]).hypot(p[1] - near[1]);
    let nearer = |p: [f64; 2], q: [f64; 2]| if dist(p) <= dist(q) { p } else { q };
    match (a, b) {
        (Section::Line(p, d), Section::Line(q, e)) => {
            let den = d[0] * e[1] - d[1] * e[0];
            if den.abs() < 1e-12 {
                return None;
            }
            let t = ((q[0] - p[0]) * e[1] - (q[1] - p[1]) * e[0]) / den;
            Some([p[0] + t * d[0], p[1] + t * d[1]])
        }
        (Section::Line(p, d), Section::Circle(c, r)) | (Section::Circle(c, r), Section::Line(p, d)) => {
            let t = (c[0] - p[0]) * d[0] + (c[1] - p[1]) * d[1];
            let foot = [p[0] + t * d[0], p[1] + t * d[1]];
            let h = (c[0] - foot[0]).hypot(c[1] - foot[1]);
            if h > r + tol {
                return None;
            }
            let s = if r - h <= tol { 0.0 } else { (r * r - h * h).sqrt() };
            Some(nearer([foot[0] + s * d[0], foot[1] + s * d[1]], [foot[0] - s * d[0], foot[1] - s * d[1]]))
        }
        (Section::Circle(c1, r1), Section::Circle(c2, r2)) => {
            let (dx, dy) = (c2[0] - c1[0], c2[1] - c1[1]);
            let d = dx.hypot(dy);
            if d < 1e-12 {
                return None;
            }
            let (outside, inside) = ((d - (r1 + r2)).abs() <= tol, (d - (r1 - r2).abs()).abs() <= tol);
            if !(outside || inside) && (d > r1 + r2 || d < (r1 - r2).abs()) {
                return None;
            }
            // touching: on the line of centres, midway between the two circles' points there (outside: the near
            // sides, c1 + r1 and c2 - r2 along it; inside: the far sides, both on the larger one's side), so within
            // tol / 2 of both whatever their radii
            let along = |s: f64| [c1[0] + s * dx / d, c1[1] + s * dy / d];
            if outside {
                return Some(along(0.5 * (r1 + d - r2)));
            }
            if inside {
                let s = if r1 >= r2 { 0.5 * (r1 + d + r2) } else { 0.5 * (-r1 + d - r2) };
                return Some(along(s));
            }
            let a = (r1 * r1 - r2 * r2 + d * d) / (2.0 * d);
            let h = (r1 * r1 - a * a).max(0.0).sqrt();
            let m = along(a);
            Some(nearer([m[0] - h * dy / d, m[1] + h * dx / d], [m[0] + h * dy / d, m[1] - h * dx / d]))
        }
    }
}

/// How a painting's borders agree with its surfaces ([`conflicts`]): each vertex where two painted groups on a surface
/// meet, and each where three or more do.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Conflicts {
    /// Border vertices (two groups') judged.
    pub border: usize,
    /// Of them, on both groups' surfaces (within each one's tolerance): on the intersection.
    pub on: usize,
    /// Of them, where the two surfaces are so near tangent that their intersection is unsure by more than a facet:
    /// not judged further.
    pub tangent: usize,
    /// Of them, off a surface where both meet near it (within a facet): the border is off the intersection.
    pub misplaced: usize,
    /// Of them, off a surface and the two meeting nowhere near: the edge does not close.
    pub unclosed: usize,
    /// The farthest a misplaced vertex is from where the two surfaces meet (model units).
    pub misplaced_by: f64,
    /// Corner vertices (three groups' or more) judged, and of them where their surfaces meet nowhere near.
    pub corners: usize,
    pub corners_unclosed: usize,
    /// Pairs of neighbouring groups on surfaces (sharing an edge), and of them those one of whose surfaces holds every
    /// corner of the other's facets within the reach (SHORT_REACH x the mesh's tolerance): one face painted as two;
    /// and of those, the pairs of the same kind.
    pub pairs: usize,
    pub mergeable: usize,
    pub mergeable_same_kind: usize,
    /// Of the mergeable, those held within the mesh's tolerance itself (the painter's own merge test, but facing).
    pub mergeable_exact: usize,
    /// Of those, held facing along too (holds_all_faces, the painter's merge test in full).
    pub mergeable_faces: usize,
    /// Groups with no surface, and their facets.
    pub no_surface_groups: usize,
    pub no_surface_facets: usize,
}

impl Conflicts {
    /// What is wrong with the borders, each fault said once (none: healthy): vertices off the intersection, edges or
    /// corners whose surfaces do not meet, and neighbours the painter's own merge test holds as one (one face painted
    /// as two). Near-tangent vertices are not judged, and pairs held at their corners alone are faces narrower than the
    /// tolerance at an angle, not faults.
    pub fn faults(&self) -> Vec<&'static str> {
        [
            (self.misplaced > 0, "border vertices off the intersection of their surfaces"),
            (self.unclosed > 0, "edges whose surfaces do not meet"),
            (self.corners_unclosed > 0, "corners whose surfaces do not meet"),
            (self.mergeable_faces > 0, "neighbours one surface holds whole (one face painted as two)"),
        ]
        .into_iter()
        .filter_map(|(bad, what)| bad.then_some(what))
        .collect()
    }
}

/// Where the painting's borders lie off its surfaces' intersections, judged at the vertices only (no shell built, so
/// an open mesh too): a vertex on the border of two groups on surfaces lies on both where the border is a true edge;
/// one off a surface is misplaced where the two meet within a facet of it ([`snap`]), else the edge does not close,
/// unless the surfaces are near tangent there (their intersection then unsure past the facets). The mesh's tolerance
/// judges every surface, not a group's own (widened past its farthest corner, so its border's vertices always within
/// it): a CAD tessellation's vertices lie on their surfaces to it. A facet's size is the longest edge round the vertex.
pub fn conflicts(mesh: &Mesh, painted: &Painted, face_tol: super::measurements::FaceTol, watch: &Watch) -> Result<Conflicts, Error> {
    judged(mesh, painted, face_tol, watch, |_| {})
}

/// How a border vertex lies off its two surfaces ([`conflicts`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VertexFault {
    /// The two surfaces so near tangent there that their intersection is unsure past a facet: not judged.
    Tangent,
    /// Off a surface, the two meeting within a facet of it: the border is off their intersection.
    Misplaced,
    /// Off a surface, the two meeting nowhere near: the edge does not close.
    Unclosed,
}

/// A border vertex not on both its groups' surfaces: how, where, the groups (their ids), and for one off the
/// intersection the nearest point where the two surfaces meet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BorderVertex {
    pub fault: VertexFault,
    pub at: V3,
    pub groups: [i64; 2],
    pub meet: Option<V3>,
}

/// A corner (three groups' or more) whose surfaces meet nowhere near it: where, and its groups.
#[derive(Clone, Debug, PartialEq)]
pub struct BorderCorner {
    pub at: V3,
    pub groups: Vec<i64>,
}

/// A neighbouring pair one of whose surfaces holds every corner of the other's facets within the reach, and how far
/// it holds: the two of one kind, within the mesh's tolerance itself, facing along too (one face painted as two).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeldPair {
    pub groups: [i64; 2],
    pub same_kind: bool,
    pub within: bool,
    pub facing: bool,
}

/// Where [`conflicts`] finds its faults: the border vertices not on both surfaces (as many as its tangent, misplaced
/// and unclosed), the corners not closing, the pairs held as one (as many as its mergeable).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Located {
    pub vertices: Vec<BorderVertex>,
    pub corners: Vec<BorderCorner>,
    pub pairs: Vec<HeldPair>,
}

/// [`conflicts`], and where each fault it counts is: judged the same way, the counts the same.
///
/// # Errors
/// [`Error::Cancelled`] when the watch said to stop (or the quota was passed).
pub fn conflicts_located(
    mesh: &Mesh,
    painted: &Painted,
    face_tol: super::measurements::FaceTol,
    watch: &Watch,
) -> Result<(Conflicts, Located), Error> {
    let mut l = Located::default();
    let mut held = watch.charge("brep conflicts: where");
    let mut n = 0usize;
    let c = judged(mesh, painted, face_tol, watch, |f| {
        match f {
            Found::Vertex(v) => l.vertices.push(v),
            Found::Corner(at, groups) => l.corners.push(BorderCorner { at, groups: groups.to_vec() }),
            Found::Pair(p) => l.pairs.push(p),
        }
        n += 1;
        held.at(n, || vec_bytes(&l.vertices) + vec_bytes(&l.corners) + 4 * l.corners.len() * size_of::<i64>() + vec_bytes(&l.pairs));
    })?;
    Ok((c, l))
}

/// A fault [`conflicts`] finds, where it is: the groups by their ids.
enum Found<'a> {
    Vertex(BorderVertex),
    Corner(V3, &'a [i64]),
    Pair(HeldPair),
}

/// [`conflicts`], each fault told to `found` where it is judged (nothing to tell: no more work than the counts).
fn judged(
    mesh: &Mesh,
    painted: &Painted,
    face_tol: super::measurements::FaceTol,
    watch: &Watch,
    mut found: impl FnMut(Found<'_>),
) -> Result<Conflicts, Error> {
    use super::mesh::exact_key;
    let exact = mesh.exact();
    // each group's surface (or patch) and tolerance, by its id
    let mut of_id: HashMap<i64, (On, f64)> = HashMap::default();
    for g in watch.watched(&painted.groups) {
        match (g.surface, &g.patch) {
            (Some(s), _) => {
                of_id.insert(g.id as i64, (On::Fitted(s), exact));
            }
            (None, Some(n)) => {
                of_id.insert(g.id as i64, (On::Patch(n), exact));
            }
            (None, None) => {}
        }
    }
    // each vertex: its point, the groups on a surface round it, and its longest facet edge
    let mut at: HashMap<[u64; 3], (V3, Vec<i64>, f64)> = HashMap::default();
    let mut held = watch.charge("brep conflicts: the vertices");
    for t in watch.indices(mesh.count) {
        let Some(&id) = painted.owner.get(t) else { continue };
        if held.at(t, || map_bytes(&at)) {
            break;
        }
        let longest = (0..3).map(|k| norm(sub(mesh.corner(t, (k + 1) % 3), mesh.corner(t, k)))).fold(0.0, f64::max);
        for k in 0..3 {
            let q = mesh.corner(t, k);
            let e = at.entry(exact_key(q)).or_insert((q, Vec::new(), 0.0));
            e.2 = e.2.max(longest);
            if of_id.contains_key(&id) && !e.1.contains(&id) {
                e.1.push(id);
            }
        }
    }
    watch.check()?;
    let mut c = Conflicts::default();
    for (q, ids, size) in watch.watched(at.values()) {
        let on: Vec<(On, f64)> = ids.iter().filter_map(|i| of_id.get(i).copied()).collect();
        let (q, size) = (*q, *size);
        match on.len() {
            0 | 1 => {}
            2 => {
                c.border += 1;
                let ((a, ta), (b, tb)) = (on[0], on[1]);
                if a.distance(q).abs() <= ta && b.distance(q).abs() <= tb {
                    c.on += 1;
                    continue;
                }
                // near tangent: the intersection unsure by the tolerance over the angle's sine, past a facet
                let sin = norm(cross(a.normal(q), b.normal(q)));
                let groups = [ids[0], ids[1]];
                if sin * size <= ta.max(tb) {
                    c.tangent += 1;
                    found(Found::Vertex(BorderVertex { fault: VertexFault::Tangent, at: q, groups, meet: None }));
                    continue;
                }
                match snap(q, &[a, b], ta.min(tb), size) {
                    Some(x) => {
                        c.misplaced += 1;
                        c.misplaced_by = c.misplaced_by.max(norm(sub(x, q)));
                        found(Found::Vertex(BorderVertex { fault: VertexFault::Misplaced, at: q, groups, meet: Some(x) }));
                    }
                    None => {
                        c.unclosed += 1;
                        found(Found::Vertex(BorderVertex { fault: VertexFault::Unclosed, at: q, groups, meet: None }));
                    }
                }
            }
            _ => {
                c.corners += 1;
                let surfaces: Vec<On> = on.iter().map(|o| o.0).collect();
                let tol = on.iter().map(|o| o.1).fold(f64::INFINITY, f64::min);
                if snap(q, &surfaces, tol, size).is_none() {
                    c.corners_unclosed += 1;
                    found(Found::Corner(q, ids));
                }
            }
        }
    }
    watch.check()?;
    // the neighbouring pairs, by the edges between their facets
    let mut pairs: Vec<(i64, i64)> = Vec::new();
    for t in watch.indices(mesh.count) {
        let Some(&a) = painted.owner.get(t) else { continue };
        for e in &mesh.adjacency[t] {
            if let Some(&b) = painted.owner.get(e.neighbor)
                && a < b
                && of_id.contains_key(&a)
                && of_id.contains_key(&b)
            {
                pairs.push((a, b));
            }
        }
    }
    pairs.sort_unstable();
    pairs.dedup();
    let reach = super::painting::SHORT_REACH * exact;
    let tris_of: HashMap<i64, &[usize]> = painted.groups.iter().map(|g| (g.id as i64, g.tris.as_slice())).collect();
    // whether surface `s` holds every corner of facets `tris` within the reach
    let holds_within = |s: &On, tris: &[usize], r: f64| watch.watched(tris).all(|&f| (0..3).all(|k| s.distance(mesh.corner(f, k)).abs() <= r));
    let holds_all = |s: &On, tris: &[usize]| holds_within(s, tris, reach);
    // facing along too, which the painter's merge test asks of a fitted surface only
    let holds_faces =
        |s: &On, tris: &[usize]| s.fitted().is_some_and(|s| super::measurements::holds_all_faces(&s, tris, mesh, exact, face_tol, watch));
    for &(a, b) in watch.watched(&pairs) {
        let (Some(&(sa, _)), Some(&(sb, _))) = (of_id.get(&a), of_id.get(&b)) else { continue };
        let (ta, tb) = (tris_of.get(&a).copied().unwrap_or(&[]), tris_of.get(&b).copied().unwrap_or(&[]));
        c.pairs += 1;
        if holds_all(&sa, tb) || holds_all(&sb, ta) {
            c.mergeable += 1;
            let same_kind = sa.kind() == sb.kind();
            if same_kind {
                c.mergeable_same_kind += 1;
            }
            let within = holds_within(&sa, tb, exact) || holds_within(&sb, ta, exact);
            if within {
                c.mergeable_exact += 1;
            }
            let facing = holds_faces(&sa, tb) || holds_faces(&sb, ta);
            if facing {
                c.mergeable_faces += 1;
            }
            found(Found::Pair(HeldPair { groups: [a, b], same_kind, within, facing }));
        }
    }
    for g in watch.watched(&painted.groups) {
        if g.surface.is_none() && g.patch.is_none() {
            c.no_surface_groups += 1;
            c.no_surface_facets += g.tris.len();
        }
    }
    watch.check()?;
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::super::watch::{ASK_EVERY, Progress};
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const TOL: f64 = 1e-4;

    /// Numbers from 0 to 1, the same ones for a seed.
    fn random(mut seed: u32) -> impl FnMut() -> f64 {
        move || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            f64::from(seed >> 16 & 0x7fff) / f64::from(0x7fff)
        }
    }

    /// Fitted surfaces as the layout asks them.
    fn fitted(s: &[Surface]) -> Vec<On<'static>> {
        s.iter().map(|&s| On::Fitted(s)).collect()
    }
    const Z: V3 = [0.0, 0.0, 1.0];

    fn plane(origin: V3, normal: V3) -> Surface {
        Surface::Plane { origin, normal: normalize(normal) }
    }

    /// The parameters bspline gives `p`: chord lengths, 0 to 1.
    fn params(p: &[V3]) -> Vec<f64> {
        let mut t = vec![0.0; p.len()];
        for k in 1..p.len() {
            t[k] = t[k - 1] + norm(sub(p[k], p[k - 1])).max(1e-300);
        }
        let total = t[p.len() - 1];
        t.iter().map(|v| v / total).collect()
    }

    /// An attempt that lost faces and was given up (the merged facets refused) says nothing of the one after it, from the facets
    /// as welded: that one, which has no face to lose, has lost none.
    #[test]
    fn an_attempt_given_up_says_nothing_of_the_next() {
        let corner = |i: usize| [i & 1, i >> 1 & 1, i >> 2].map(|b| b as f64);
        let sides = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        let facets = sides.iter().flat_map(|q| [q[0], q[1], q[2], q[0], q[2], q[3]]);
        let mesh = Mesh::new(facets.flat_map(corner).collect()).expect("a cube");
        let painted = Painted { owner: vec![-1; mesh.count], unpainted: mesh.count, ..Painted::default() };
        let way = Way { beside: true, most: 2.0, ..Way::default() };
        way.lost.set(3.0);
        way.passed.set(true);
        way.wanted.set(true);
        let none = Watch::none();
        build_laid(&mesh, &painted, None, &way, &none, &|_| none.check()).expect("a solid");
        assert_eq!((way.lost.get(), way.passed.get(), way.wanted.get()), (0.0, false, false));
    }

    /// The faces of a torus's facets given up one after another, some of patches, some of facets here and there: the
    /// borders kept up to date are those counted anew.
    #[test]
    fn borders_kept_as_faces_are_given_up_are_those_counted_anew() {
        let (n, m, faces) = (24, 18, 30);
        let at = |i: usize, j: usize| ((i % n) * m + j % m) as u32;
        let mut tv = Vec::new();
        for (i, j) in (0..n).flat_map(|i| (0..m).map(move |j| (i, j))) {
            let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
            tv.extend([[a, b, c], [a, c, d]]);
        }
        let ends = |h: usize| (tv[h / 3][h % 3], tv[h / 3][(h % 3 + 1) % 3]);
        let by_ends: HashMap<(u32, u32), usize> = (0..3 * tv.len()).map(|h| (ends(h), h)).collect();
        let twin: Vec<usize> = (0..3 * tv.len()).map(ends).map(|(a, b)| by_ends[&(b, a)]).collect();
        let watch = Watch::none();
        let fan = fans(&tv, &twin, &watch);
        let mut s = 0x9e37_79b9_7f4a_7c15_u64;
        let mut face: Vec<Option<usize>> = (0..tv.len())
            .map(|t| {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                let patch = t / 2 / m / 6 * 6 + t / 2 % m / 3;
                match s % 10 {
                    0 => None,
                    1 | 2 => Some(24 + (s >> 32) as usize % 6),
                    _ => Some(patch),
                }
            })
            .collect();
        let anew = |face: &[Option<usize>]| Borders::of(&tv, &twin, &fan, n * m, |t| face[t], &watch);
        let mut kept = anew(&face);
        for g in (0..faces).map(|k| k * 7 % faces) {
            let tris: Vec<usize> = (0..tv.len()).filter(|&t| face[t] == Some(g)).collect();
            assert!(!tris.is_empty());
            kept.give_up(&tris, &tv, &twin, &fan, &watch);
            face.iter_mut().filter(|f| **f == Some(g)).for_each(|f| *f = None);
            let new = anew(&face);
            assert_eq!((&kept.out, &kept.leaving, &kept.facet, &kept.within), (&new.out, &new.leaving, &new.facet, &new.within), "face {g}");
        }
        assert!(kept.out.iter().all(|&k| k == 6) && kept.facet.iter().filter(|&&f| f).count() == n * m);
    }

    /// A plane and a cylinder tangent to it along a line, from a point 10 x tol off both: snapped onto both, within
    /// tol of each, and moved less than 100 x tol.
    #[test]
    fn snap_onto_a_plane_and_a_cylinder_tangent_to_it() {
        let floor = plane([0.0; 3], Z);
        let roll = Surface::Cylinder { axis: [1.0, 0.0, 0.0], point: [0.0, 0.0, 1.0], radius: 1.0 };
        let x0 = [0.3, 0.0, -10.0 * TOL];
        assert!((floor.distance(x0).abs() - 10.0 * TOL).abs() < 1e-12 && (roll.distance(x0).abs() - 10.0 * TOL).abs() < 1e-12);
        let x = snap(x0, &fitted(&[floor, roll]), TOL, 100.0 * TOL).expect("they meet along the tangent line");
        assert!(floor.distance(x).abs() <= TOL && roll.distance(x).abs() <= TOL, "{x:?}");
        assert!(norm(sub(x, x0)) < 100.0 * TOL, "moved {}", norm(sub(x, x0)));
    }

    /// A fillet fitted a part of a tol into its wall, or short of it: the two cross tens or hundreds of tol away, or
    /// nowhere. A corner beside the line where the part has them touch stays there, on both. Surfaces that cross at any
    /// other angle have it where they meet, as [`snap`] does.
    #[test]
    fn snap_beside_stays_where_a_fillet_all_but_touches_its_wall() {
        let wall = plane([0.0; 3], Z);
        for deep in [0.3, 0.5, -0.5] {
            let fillet = Surface::Cylinder { axis: [1.0, 0.0, 0.0], point: [0.0, 0.0, 10.0 - deep * TOL], radius: 10.0 };
            let x0 = [0.3, 0.02, 0.0];
            let on = fitted(&[wall, fillet]);
            assert!(snap(x0, &on, TOL, 100.0 * TOL).is_none_or(|x| norm(sub(x, x0)) > SLID * TOL), "{deep}: it slides nowhere");
            let x = snap_beside(x0, &on, TOL, 100.0 * TOL).unwrap_or_else(|| panic!("{deep}: nowhere"));
            assert!(norm(sub(x, x0)) <= TOL, "{deep}: moved {}", norm(sub(x, x0)));
            assert!(wall.distance(x).abs() <= TOL && fillet.distance(x).abs() <= TOL, "{deep}: {x:?}");
        }
        for height in [0.0, 9.0] {
            let roll = Surface::Cylinder { axis: [1.0, 0.0, 0.0], point: [0.0, 0.0, height], radius: 10.0 };
            let x0 = [0.3, (100.0_f64 - height * height).sqrt() + 2.0 * TOL, TOL];
            let on = fitted(&[wall, roll]);
            assert_eq!(snap_beside(x0, &on, TOL, 100.0 * TOL), snap(x0, &on, TOL, 100.0 * TOL), "{height}");
        }
    }

    /// One plane given twice, from a point 5 x tol off it: the point moved onto that plane.
    #[test]
    fn snap_onto_the_same_surface_twice() {
        let p = plane([0.0, 0.0, 2.0], [0.0, 1.0, 1.0]);
        let x0 = add([1.0, 1.0, 1.0], scale(normalize([0.0, 1.0, 1.0]), 5.0 * TOL - p.distance([1.0, 1.0, 1.0])));
        let x = snap(x0, &fitted(&[p, p]), TOL, 100.0 * TOL).expect("one plane meets itself everywhere");
        assert!(p.distance(x).abs() <= TOL && norm(sub(x, x0)) < 100.0 * TOL, "{x:?}");
        let s = Surface::Sphere { center: [0.0; 3], radius: 3.0 };
        let y0 = [0.0, 0.0, 3.0 + 5.0 * TOL];
        let y = snap(y0, &fitted(&[s, s]), TOL, 100.0 * TOL).expect("one sphere meets itself everywhere");
        assert!(s.distance(y).abs() <= TOL, "{y:?}");
    }

    /// Four planes through the origin (least squares past three), from a point a few tol off: the origin, within tol.
    #[test]
    fn snap_onto_four_planes_through_one_point() {
        let on = [plane([0.0; 3], [1.0, 0.0, 0.0]), plane([0.0; 3], [0.0, 1.0, 0.0]), plane([0.0; 3], Z), plane([0.0; 3], [1.0, 1.0, 1.0])];
        let x0 = [3.0 * TOL, -2.0 * TOL, TOL];
        let x = snap(x0, &fitted(&on), TOL, 100.0 * TOL).expect("they meet at the origin");
        assert!(norm(x) <= TOL && on.iter().all(|s| s.distance(x).abs() <= TOL), "{x:?}");
        // the fourth moved by 0.5 x tol: they meet within tol of one point still
        let mut near = on;
        near[3] = plane(scale(normalize([1.0, 1.0, 1.0]), 0.5 * TOL), [1.0, 1.0, 1.0]);
        let x = snap(x0, &fitted(&near), TOL, 100.0 * TOL).expect("within tol of one point");
        assert!(near.iter().all(|s| s.distance(x).abs() <= TOL), "{x:?}");
    }

    /// No surfaces to lie on: the point stays where it is.
    #[test]
    fn snap_onto_no_surfaces_keeps_the_point() {
        assert_eq!(snap([1.0, 2.0, 3.0], &[], TOL, 100.0 * TOL), Some([1.0, 2.0, 3.0]));
    }

    /// A point on a cone's apex and on a coaxial cylinder's axis, where neither has a normal: an answer or none, never
    /// a point that is not finite.
    #[test]
    fn snap_at_a_cone_apex_and_a_cylinder_axis_is_finite() {
        let cone = Surface::Cone { axis: Z, apex: [0.0; 3], half_angle: 0.5 };
        let cyl = Surface::Cylinder { axis: Z, point: [0.0; 3], radius: 1.0 };
        let cases: [(&str, Vec<Surface>); 4] =
            [("cone", vec![cone]), ("cylinder", vec![cyl]), ("both", vec![cone, cyl]), ("cone and a plane across", vec![cone, plane([0.0; 3], Z)])];
        for (name, on) in &cases {
            if let Some(x) = snap([0.0; 3], &fitted(on), TOL, 100.0 * TOL) {
                assert!(finite3(x) && on.iter().all(|s| s.distance(x).abs() <= TOL), "{name}: {x:?}");
            }
        }
        // the apex lies on the cone: it stays
        assert_eq!(snap([0.0; 3], &fitted(&[cone]), TOL, 100.0 * TOL), Some([0.0; 3]));
    }

    /// Two lines crossing meet where they cross; parallel ones, apart or on each other, meet nowhere; lines at a tiny
    /// angle meet where they cross, however far.
    #[test]
    fn meet_two_lines() {
        let x = [1.0, 0.0];
        let at = meet(Section::Line([0.0, 1.0], x), Section::Line([2.0, 0.0], [0.0, 1.0]), [0.0, 0.0], TOL).unwrap();
        assert!((at[0] - 2.0).abs() < 1e-12 && (at[1] - 1.0).abs() < 1e-12, "{at:?}");
        assert!(meet(Section::Line([0.0, 0.0], x), Section::Line([0.0, 2.0 * TOL], x), [0.0, 0.0], TOL).is_none());
        assert!(meet(Section::Line([0.0, 0.0], x), Section::Line([5.0, 0.0], x), [0.0, 0.0], TOL).is_none());
        let a = 1e-3_f64;
        let at = meet(Section::Line([0.0, 0.0], x), Section::Line([100.0, 0.0], [a.cos(), a.sin()]), [0.0, 0.0], TOL).unwrap();
        assert!((at[0] - 100.0).abs() < 1e-6 && at[1].abs() < 1e-9, "{at:?}");
    }

    /// A line and the unit circle: crossing, the crossing nearer the point given; touching, and crossing or passing
    /// within tol of touching, the touching point; 2 x tol apart, none.
    #[test]
    fn meet_a_line_and_a_circle() {
        let c = Section::Circle([0.0, 0.0], 1.0);
        let line = |y: f64| Section::Line([-3.0, y], [1.0, 0.0]);
        let s = 0.75_f64.sqrt();
        for (near, want) in [([1.0, 0.0], s), ([-1.0, 0.0], -s)] {
            for (a, b) in [(line(0.5), c), (c, line(0.5))] {
                let at = meet(a, b, near, TOL).unwrap();
                assert!((at[0] - want).abs() < 1e-12 && (at[1] - 0.5).abs() < 1e-12, "{at:?}");
            }
        }
        for y in [1.0, 1.0 - 0.5 * TOL, 1.0 + 0.5 * TOL] {
            let at = meet(line(y), c, [0.3, 1.0], TOL).unwrap();
            assert!(at[0].abs() < 1e-12 && (at[1] - y).abs() < 1e-12, "touching at y {y}: {at:?}");
        }
        assert!(meet(line(1.0 + 2.0 * TOL), c, [0.0, 1.0], TOL).is_none());
    }

    /// Two circles: crossing, the crossing nearer the point given; touching outside or inside, and crossing within
    /// tol of touching, the touching point; 2 x tol apart, or concentric, none.
    #[test]
    fn meet_two_circles() {
        let unit = Section::Circle([0.0, 0.0], 1.0);
        let at = meet(unit, Section::Circle([1.5, 0.0], 1.0), [0.0, 1.0], TOL).unwrap();
        assert!((at[0] - 0.75).abs() < 1e-12 && (at[1] - (1.0f64 - 0.5625).sqrt()).abs() < 1e-12, "{at:?}");
        let at = meet(unit, Section::Circle([1.5, 0.0], 1.0), [0.0, -1.0], TOL).unwrap();
        assert!(at[1] < 0.0, "{at:?}");
        for (other, want) in [
            (Section::Circle([2.0, 0.0], 1.0), [1.0, 0.0]),
            (Section::Circle([2.0 - 0.5 * TOL, 0.0], 1.0), [1.0 - 0.25 * TOL, 0.0]),
            (Section::Circle([2.0 + 0.5 * TOL, 0.0], 1.0), [1.0 + 0.25 * TOL, 0.0]),
            (Section::Circle([0.5, 0.0], 0.5), [1.0, 0.0]),
        ] {
            let at = meet(unit, other, [0.0, 0.0], TOL).unwrap_or_else(|| panic!("{want:?}: none"));
            assert!((at[0] - want[0]).abs() < 1e-9 && (at[1] - want[1]).abs() < 1e-9, "want {want:?}: {at:?}");
        }
        assert!(meet(unit, Section::Circle([2.0 + 2.0 * TOL, 0.0], 1.0), [0.0, 0.0], TOL).is_none());
        assert!(meet(unit, Section::Circle([0.5 - 2.0 * TOL, 0.0], 0.5), [0.0, 0.0], TOL).is_none());
        assert!(meet(unit, Section::Circle([0.0, 0.0], 2.0), [0.0, 0.0], TOL).is_none());
        assert!(meet(unit, unit, [0.0, 0.0], TOL).is_none());
    }

    /// A circle inside the unit circle, crossing it within tol of touching it from inside: the point they meet at lies
    /// within tol of both, as the touching point does, whatever the inner radius.
    #[test]
    fn circles_touching_inside_within_tol_meet_on_both() {
        let unit = Section::Circle([0.0, 0.0], 1.0);
        for r in [0.5, 0.9, 0.99] {
            for gap in [0.25, 0.5, 0.9] {
                // the inner circle's far side `gap` x tol outside the unit circle
                let (d, gap) = (1.0 - r + gap * TOL, gap * TOL);
                let at = meet(unit, Section::Circle([d, 0.0], r), [0.0, 0.0], TOL).unwrap_or_else(|| panic!("r {r}, gap {gap}: none"));
                let (off_unit, off_inner) = ((at[0].hypot(at[1]) - 1.0).abs(), ((at[0] - d).hypot(at[1]) - r).abs());
                assert!(
                    off_unit <= TOL && off_inner <= TOL,
                    "r {r}, {gap:e} out: {at:?}, {:.1} and {:.1} x tol off",
                    off_unit / TOL,
                    off_inner / TOL
                );
            }
        }
    }

    /// Three points on one line have no circle; three on a tilted circle give back its centre, radius and the normal
    /// they turn round.
    #[test]
    fn a_circle_through_three_points() {
        assert!(circle([0.0; 3], [1.0, 1.0, 1.0], [3.0, 3.0, 3.0]).is_none());
        assert!(circle([0.0; 3], [0.0; 3], [1.0, 0.0, 0.0]).is_none());
        let (centre, n, r) = ([1.0, 2.0, 3.0], normalize([1.0, -2.0, 0.5]), 2.5);
        let (u, v) = square_to(n);
        let on = |a: f64| add(centre, scale(add(scale(u, a.cos()), scale(v, a.sin())), r));
        let (c, m, rad) = circle(on(0.1), on(1.7), on(4.0)).unwrap();
        assert!(norm(sub(c, centre)) < 1e-12 && (rad - r).abs() < 1e-12 && norm(sub(m, n)) < 1e-12, "{c:?} {m:?} {rad}");
        // the other way round: the normal reversed
        let (_, m, _) = circle(on(4.0), on(1.7), on(0.1)).unwrap();
        assert!(norm(add(m, n)) < 1e-12, "{m:?}");
    }

    /// The B-spline bspline makes through 2, 3, 4 and 50 points on a twisted curve, and through points whose
    /// spacings differ by 1e6, passes through every point at its chord-length parameter.
    #[test]
    fn the_bspline_passes_through_its_points() {
        let twisted = |s: f64| [s, s * s, s * s * s - s];
        let even = |n: usize| (0..n).map(|k| twisted(k as f64 / (n - 1).max(1) as f64)).collect::<Vec<_>>();
        let mut uneven = vec![twisted(0.0)];
        let mut s = 0.0;
        for k in 0..20 {
            s += if k % 2 == 0 { 1.0 } else { 1e-6 };
            uneven.push([s, (s * 0.3).sin(), (s * 0.2).cos()]);
        }
        for (name, p) in [("2", even(2)), ("3", even(3)), ("4", even(4)), ("50", even(50)), ("uneven", uneven)] {
            let Some(EdgeCurve::BSpline { degree, control, knots }) = bspline(&p, None, TOL, &Watch::none()) else {
                panic!("{name}: no B-spline");
            };
            assert_eq!(knots.len(), control.len() + degree + 1, "{name}");
            let t = params(&p);
            let size = p.iter().map(|q| norm(*q)).fold(1.0, f64::max);
            for (k, (&u, q)) in t.iter().zip(&p).enumerate() {
                let at = eval(&knots, degree, &control, u);
                assert!(norm(sub(at, *q)) <= 1e-9 * size, "{name} (degree {degree}): point {k} off by {}", norm(sub(at, *q)));
            }
        }
    }

    /// Points given twice or more over (and all of them on one point) make a finite curve, or the polyline through
    /// them, never one that is not a number.
    #[test]
    fn repeated_points_give_a_finite_curve() {
        let (a, b, c, d) = ([0.0; 3], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [2.0, 1.0, 1.0]);
        for p in [vec![a, a, b, c, c, c, d], vec![a, b, b, c, d], vec![a, a, a, a], vec![a, b, a, b, a]] {
            let curve = bspline(&p, None, TOL, &Watch::none()).unwrap();
            if let EdgeCurve::BSpline { control, knots, .. } = &curve {
                assert!(control.iter().all(|q| finite3(*q)) && knots.iter().all(|k| k.is_finite()), "{p:?}");
            }
            assert!(curve.drawn(p[p.len() - 1], &Watch::none()).iter().all(|q| finite3(*q)), "{p:?}");
            let through = curve_through(&p, None, TOL, &Watch::none()).unwrap();
            assert!(through.drawn(p[p.len() - 1], &Watch::none()).iter().all(|q| finite3(*q)), "{p:?}");
        }
    }

    /// Whether a B-spline's knots go up, its inner ones each at most `degree` times (as STEP takes them), and are as
    /// many as its control points and degree ask.
    fn well_knotted(c: &EdgeCurve) -> bool {
        let EdgeCurve::BSpline { degree, control, knots } = c else { return true };
        let inner = &knots[degree + 1..knots.len() - degree - 1];
        knots.len() == control.len() + degree + 1
            && knots.windows(2).all(|w| w[0] <= w[1])
            && inner.windows(*degree).all(|w| w.first() != w.last() || *degree == 1)
            && (*degree > 1
                || inner.windows(2).all(|w| w[0] < w[1]) && inner.first().is_none_or(|&k| k > 0.0) && inner.last().is_none_or(|&k| k < 1.0))
    }

    /// Points a hair apart where the length run so far is long (a step under the length's last bit) and points on
    /// the one before: the polyline and the cubic through them have knots that go up, the inner ones once each (no
    /// span of no length inside, which STEP refuses), and run from the first point to the last.
    #[test]
    fn points_whose_parameter_stays_put_are_left_out() {
        let (a, b, c, d) = ([0.0; 3], [1e3, 0.0, 0.0], [1e3 + 1e-14, 0.0, 0.0], [2e3, 1.0, 0.0]);
        for p in [vec![a, b, c, d], vec![a, b, b, b, d], vec![a, b, c], vec![a, d, d], vec![a, b, c, [1e3 + 2e-14, 0.0, 0.0], d]] {
            for curve in [polyline(&p, &Watch::none()), bspline(&p, None, TOL, &Watch::none())] {
                let Some(curve @ EdgeCurve::BSpline { .. }) = curve else { continue };
                let EdgeCurve::BSpline { knots, .. } = &curve else { continue };
                assert!(well_knotted(&curve), "{p:?}: knots {knots:?}");
                let EdgeCurve::BSpline { control, .. } = &curve else { continue };
                assert_eq!((control.first(), control.last()), (p.first(), p.last()), "{p:?}");
            }
        }
        // the parameters of points apart are the points' own: those curves as they were
        let p = [a, b, d, [3e3, 0.0, 5.0]];
        let Some(EdgeCurve::BSpline { knots, .. }) = polyline(&p, &Watch::none()) else { panic!("a polyline") };
        let t = params(&p);
        let total = t[t.len() - 1];
        assert_eq!(knots[1..knots.len() - 1], t.iter().map(|v| v / total).collect::<Vec<_>>()[..]);
        assert!(polyline(&[a], &Watch::none()).is_none() && bspline(&[], None, TOL, &Watch::none()).is_none());
        assert!(curve_through(&[], None, TOL, &Watch::none()).is_none());
        assert!(known_curve(&Curve::Line { at: a, dir: Z }, &[], &Watch::none()).is_none());
    }

    /// A B-spline whose degree, control points and knots do not agree is drawn as its control points, not read past
    /// its arrays.
    #[test]
    fn a_malformed_bspline_is_drawn_by_its_control_points() {
        let control = vec![[0.0; 3], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [2.0, 1.0, 0.0]];
        for (degree, knots) in [(3, vec![0.0, 0.0, 1.0]), (7, vec![0.0; 12]), (2, vec![]), (3, vec![1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0])] {
            let curve = EdgeCurve::BSpline { degree, control: control.clone(), knots };
            let drawn = curve.drawn([2.0, 1.0, 0.0], &Watch::none());
            assert!(!drawn.is_empty(), "degree {degree}");
        }
        assert_eq!(EdgeCurve::BSpline { degree: 3, control: control.clone(), knots: vec![0.0] }.drawn([0.0; 3], &Watch::none()), control);
    }

    /// A frame whose reference direction is along its axis or of no length takes one square to the axis: a valid
    /// placement, where the direction normalised alone is the axis itself.
    #[test]
    fn a_frame_toward_its_axis_is_still_square() {
        for (axis, toward) in
            [(Z, Z), (Z, neg(Z)), (Z, [0.0; 3]), (normalize([1.0, 2.0, 3.0]), normalize([1.0, 2.0, 3.0])), ([1.0, 0.0, 0.0], [0.0; 3])]
        {
            let f = Frame::new([1.0, 2.0, 3.0], axis, toward);
            assert!((norm(f.ref_dir) - 1.0).abs() < 1e-12 && dot(f.ref_dir, axis).abs() < 1e-12, "{axis:?} {toward:?}: {f:?}");
        }
        // a direction with some of it square to the axis: that part, as it was
        let f = Frame::new([0.0; 3], Z, [1.0, 0.0, 5.0]);
        assert_eq!(f.ref_dir, [1.0, 0.0, 0.0]);
    }

    /// A cone face on the nappe its fitted axis points away from (its points below the apex, the axis up) is placed
    /// round the axis reversed, its radius positive there: the same cone, every point of the face on it.
    #[test]
    fn a_cone_face_below_its_apex_is_placed_with_a_positive_radius() {
        let half = std::f64::consts::FRAC_PI_6;
        let ring = |z: f64| {
            (0..8).map(move |k| {
                let a = std::f64::consts::TAU * k as f64 / 8.0;
                let r = z.abs() * half.tan();
                [r * a.cos(), r * a.sin(), z]
            })
        };
        for (z, axis) in [(-4.0, Z), (4.0, Z), (4.0, neg(Z)), (-4.0, neg(Z))] {
            let s = Surface::Cone { axis, apex: [0.0; 3], half_angle: half };
            let FaceSurface::Cone { frame, radius, half_angle } = placed(&s, || ring(z)) else { panic!("a cone") };
            assert!(radius > 0.0 && half_angle == half, "z {z}, axis {axis:?}: radius {radius}");
            assert!(dot(frame.axis, frame.ref_dir).abs() < 1e-12 && (norm(frame.axis) - 1.0).abs() < 1e-12);
            // each point at the STEP cone's radius at its height along the placed axis
            for q in ring(z) {
                let d = sub(q, frame.origin);
                let h = dot(d, frame.axis);
                let off = norm(sub(d, scale(frame.axis, h))) - (radius + h * half_angle.tan());
                assert!(off.abs() < 1e-9, "z {z}, axis {axis:?}: {off}");
            }
        }
    }

    /// Points behind a cone's apex (on the nappe its axis points away from): the given cone's normal there is
    /// `u cos(a) - axis sin(a)`, the true one `u cos(a) + axis sin(a)`, their dot cos(2a), against each other past 45
    /// degrees. `facing` turns the cone round, its normal there the true one; points in front leave it as it is.
    #[test]
    fn a_cone_is_turned_to_the_nappe_its_points_lie_on() {
        for degrees in [30.0f64, 60.0] {
            let a = degrees.to_radians();
            let s = Surface::Cone { axis: Z, apex: [0.0; 3], half_angle: a };
            let q = [4.0 * a.tan(), 0.0, -4.0];
            let truth = [a.cos(), 0.0, a.sin()];
            assert!((dot(s.normal(q), truth) - (2.0 * a).cos()).abs() < 1e-12);
            let turned = facing(s, [q].into_iter());
            assert_eq!(turned, Surface::Cone { axis: neg(Z), apex: [0.0; 3], half_angle: a });
            assert!((dot(turned.normal(q), truth) - 1.0).abs() < 1e-12 && turned.distance(q).abs() < 1e-12);
            assert_eq!(facing(s, [[q[0], 0.0, 4.0]].into_iter()), s);
        }
    }

    /// A facet whose corners lie exactly along a line has no normal of its own: it takes its neighbour's across an
    /// edge, made square to its line; corners at one point take it as it is; one with no neighbour that has a normal
    /// lies in a plane through its line. A facet with an area, however small, keeps its own.
    #[test]
    fn a_facet_of_no_area_takes_the_plane_of_a_facet_that_has_one() {
        let w = Watch::none();
        // facet 0 along x (0 -> 2 -> 1), facet 1 across its edge 0 -> 1 rising to (1, -1, 1): normal (0, 1, 1) / sqrt 2
        let tv = [[0, 1, 2], [1, 0, 3]];
        let twin = [3, 1, 2, 0, 4, 5];
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let near = |a: V3, b: V3| norm(sub(a, b)) < 1e-12;
        let pos = [[0.0; 3], [2.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, -1.0, 1.0]];
        assert!(near(facet_normal(1, &tv, &twin, &pos, &w), [0.0, s, s]));
        assert!(near(facet_normal(0, &tv, &twin, &pos, &w), [0.0, s, s]));
        // its third corner off the line, its cross product 2e-20 long (below the 1e-14 normalize asks), or 2.8e-8:
        // its own
        for (off, want) in [([0.0, 1e-20, 0.0], Z), ([0.0, 1e-8, 1e-8], [0.0, -s, s])] {
            let pos = [[0.0; 3], [2.0, 0.0, 0.0], add([1.0, 0.0, 0.0], off), [1.0, -1.0, 1.0]];
            let n = facet_normal(0, &tv, &twin, &pos, &w);
            assert!(near(n, want), "{off:?}: {n:?}");
        }
        // a neighbour along the line too: the next one's (rising to (1, 1, 1)), square to the line
        let tv3 = [[0, 1, 2], [1, 0, 3], [3, 0, 4]];
        let twin3 = [3, 1, 2, 0, 6, 5, 4, 7, 8];
        let pos3 = [[0.0; 3], [2.0, 0.0, 0.0], [1.0, 0.0, 0.0], [3.0, 0.0, 0.0], [1.0, 1.0, 1.0]];
        let n = facet_normal(0, &tv3, &twin3, &pos3, &w);
        assert!(near(n, [0.0, s, -s]), "{n:?}");
        // all at one point: the neighbour's as it is
        let pos = [[1.0, -1.0, 1.0], [1.0, -1.0, 1.0], [1.0, -1.0, 1.0], [0.0; 3], [0.0, 1.0, 1.0], [0.0, 0.0, 1.0]];
        let n = facet_normal(0, &[[0, 1, 2], [3, 4, 5]], &[3, 1, 2, 0, 4, 5], &pos, &w);
        assert!(near(n, [1.0, 0.0, 0.0]), "{n:?}");
        // alone: a plane through its line, square to it
        let pos = [[0.0; 3], [2.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
        let n = facet_normal(0, &[[0, 1, 2]], &[0, 1, 2], &pos, &w);
        assert!((norm(n) - 1.0).abs() < 1e-12 && n[0].abs() < 1e-12, "{n:?}");
    }

    /// An edge's points that step back within the tolerance, in one step or in several, at an end or inside: the edge runs
    /// on past them, an arc where the others lie on one. A longer step back stays in it.
    #[test]
    fn an_edge_runs_on_past_a_step_back_within_the_tolerance() {
        let at = |deg: f64| [deg.to_radians().cos(), deg.to_radians().sin(), 0.0];
        let hair = (TOL / 8.0).to_degrees();
        let curve = |degs: &[f64]| {
            let p: Vec<V3> = degs.iter().map(|&d| at(d)).collect();
            let p = steady(&p, TOL, &Watch::none());
            (curve_through(&p, None, TOL, &Watch::none()).expect("a curve"), p.len())
        };
        let even = [0.0, 10.0, 20.0, 30.0, 40.0];
        assert_eq!(curve(&even).1, 5);
        for back in [
            vec![0.0, 10.0, 20.0, 20.0 - hair, 30.0, 40.0],
            vec![0.0, 10.0, 20.0, 20.0 - hair, 20.0 + hair, 20.0 - 2.0 * hair, 30.0, 40.0],
            vec![0.0, -hair, 10.0, 20.0, 30.0, 40.0 + hair, 40.0],
        ] {
            let (edge, left) = curve(&back);
            assert!(matches!(edge, EdgeCurve::Circle { radius, .. } if (radius - 1.0).abs() < TOL), "{back:?}");
            assert_eq!(left, 5, "{back:?}");
        }
        let (edge, left) = curve(&[0.0, 10.0, 20.0, 15.0, 30.0, 40.0]);
        assert!(matches!(edge, EdgeCurve::BSpline { .. }) && left == 6);
    }

    /// Ways that run to and fro in steps of up to 1.6 tolerances, and two that run out in short steps and come back in a long
    /// one: cut where they turn back, as the layout cuts them, each stretch is longer than the tolerance, the points that
    /// stay in it turn back nowhere, and each one left out lies within the tolerance of one that stays, or beside the way where
    /// a fold is. Loops of a few points, most of them within two tolerances, too: one left whole keeps three points apart, or
    /// all it has.
    #[test]
    fn a_way_cut_at_its_turns_runs_on_without_one() {
        let none = Watch::none();
        let mut step = random(1);
        let mut ways: Vec<Vec<V3>> = [vec![0.0, 0.9, 1.8, 2.7, 3.6, 0.3], vec![9.0, 0.0, 0.9, 1.8, 2.7, 3.6, 4.5, -3.0]]
            .map(|xs| xs.iter().map(|&x: &f64| [x * TOL, 0.0, 0.0]).collect())
            .to_vec();
        for _ in 0..2000 {
            let (drift, mut at) = (0.6 * step(), [0.0; 3]);
            let mut way = vec![at];
            for _ in 0..40 {
                at = add(at, [drift + 2.0 * step() - 1.0, step() - 0.5, step() - 0.5].map(|x| x * TOL));
                way.push(at);
            }
            ways.push(way);
        }
        for k in 0..2000 {
            let (points, wide) = (3 + k % 4, TOL * (0.3 + 3.0 * step()));
            let mut way: Vec<V3> = (0..points).map(|_| [wide * step(), wide * step(), 0.1 * wide * step()]).collect();
            way.push(way[0]);
            ways.push(way);
        }
        let near = |a: V3, b: V3| norm(sub(a, b)) <= TOL;
        let beside = |q: V3, way: &[V3]| way.windows(2).any(|w| segment_distance(q, w[0], w[1]) <= 3.0 * TOL);
        let (mut cut, mut left_out, mut whole, mut unfolded) = (0, 0, 0, 0);
        for mut p in ways {
            let (mut from, mut ends_at, mut round) = (0, vec![p.len() - 1], p[0] == p[p.len() - 1]);
            while let Some(&to) = ends_at.last() {
                let piece = &p[from..=to];
                let cuts = turns(piece, round, TOL, &none);
                if !cuts.is_empty() {
                    if std::mem::take(&mut round) {
                        p.pop();
                        p.rotate_left(cuts[0]);
                        p.push(p[0]);
                        continue;
                    }
                    ends_at.extend(cuts.iter().rev().map(|i| from + i));
                    cut += cuts.len();
                    continue;
                }
                let stay = steady(piece, TOL, &none);
                left_out += piece.len() - stay.len();
                if piece[0] == piece[piece.len() - 1] && stay.len() == piece.len() {
                    whole += 1;
                } else {
                    let long: f64 = stay.windows(2).map(|w| norm(sub(w[1], w[0]))).sum();
                    assert!(long > TOL || to - from == p.len() - 1, "{piece:?}: its ends stand on each other");
                    assert!(!stay.windows(3).any(|w| back(w[0], w[1], w[2])), "{stay:?} turns back");
                    assert!(stay[0] != stay[stay.len() - 1] || stay.len() > 3, "{piece:?} is a loop of {} points", stay.len() - 1);
                }
                let folds = steps(piece, TOL, &none).len() < strides(piece, TOL, &none).len();
                for &q in piece {
                    assert!(stay.iter().any(|&k| near(k, q)) || folds && beside(q, &stay), "{q:?} of {piece:?} is far from {stay:?}");
                }
                unfolded += usize::from(folds);
                ends_at.pop();
                from = to;
            }
        }
        assert!(cut > 1000 && left_out > 10_000, "{cut} turns, {left_out} points left out");
        assert!(whole > 500 && unfolded > 100, "{whole} loops left whole, {unfolded} edges without a fold");
    }

    /// A step back of half the tolerance on a patch: the edge bends as its face does, held to a small share of the
    /// tolerance, and runs on past the step all the same.
    #[test]
    fn an_edge_on_a_patch_runs_on_past_a_step_back_within_the_tolerance() {
        let tol = 0.17;
        let (n, _) = strip(3.6, 18.0, 2);
        let on = [On::Patch(&n), On::Fitted(plane([0.0, 0.0, 0.2], Z))];
        let p: Vec<V3> = [0.0, 0.3, 0.6, 0.6 - 0.5 * tol / 3.6, 1.0].iter().map(|&u| n.point([u, 0.4])).collect();
        assert!(p[3][0] < p[2][0] && nearness(&p, &on, tol, &Watch::none()) < norm(sub(p[3], p[2])), "no step back to run past");
        let drawn = edge_of(&p, &on, tol).drawn(p[4], &Watch::none());
        assert!(drawn.windows(2).all(|w| w[1][0] >= w[0][0]), "the edge turns back: {drawn:?}");
    }

    /// Where a way turns back, in steps of the tolerance: reached by short steps or left by them, at the far end of it; not
    /// where it steps back within the tolerance, nor beside an end; round a loop, at the point it is taken from too.
    #[test]
    fn a_way_turns_back_where_it_has_gone_farther_than_the_tolerance() {
        let at = |xs: &[f64], round: bool| turns(&xs.iter().map(|&x| [x * TOL, 0.0, 0.0]).collect::<Vec<V3>>(), round, TOL, &Watch::none());
        assert_eq!(at(&[0.0, 10.0, 10.9, 11.8, 5.0], false), [3]);
        assert_eq!(at(&[0.0, 0.9, 1.8, 2.7, 3.6, 0.3], false), [4]);
        assert_eq!(at(&[0.0, 10.0, 9.1, 8.2, 20.0], false), [1, 3]);
        assert_eq!(at(&[0.0, 10.0, 10.1, 5.0, 20.0], false), [1, 3]);
        // its end within the tolerance of the last step, and farther from the tip past that
        assert_eq!(at(&[0.0, 10.0, 10.9, 9.5], false), [2]);
        assert!(at(&[0.0, 10.0, 9.5, 20.0], false).is_empty());
        assert!(at(&[0.0, 10.0, 20.0, 19.5], false).is_empty() && at(&[0.0], false).is_empty() && at(&[], true).is_empty());
        assert_eq!(at(&[0.0, 10.0, 5.0, 0.0], true), [0, 1]);
        assert_eq!(at(&[5.0, 10.0, 0.0, 0.5, 5.0], true), [1, 2]);
        // a square corner is no turn back
        let square: Vec<V3> = [[0.0, 0.0], [9.0, 0.0], [9.0, 9.0], [0.0, 9.0], [0.0, 0.0]].map(|[x, y]| [x * TOL, y * TOL, 0.0]).to_vec();
        assert!(turns(&square, true, TOL, &Watch::none()).is_empty());
    }

    /// A way that turns back beside another turn of it, or beside an end, and passes over the same ground again: no vertex
    /// there, nor at the turn between, and an edge that runs straight on. Of a fold that goes farther than the way on, or
    /// beside it, the vertices stay.
    #[test]
    fn a_way_that_turns_beside_another_turn_runs_straight_on() {
        let way = |x: &[f64]| -> Vec<V3> { x.iter().enumerate().map(|(k, x)| [x * TOL, 0.2 * TOL * (k % 2) as f64, 0.0]).collect() };
        let fine: Vec<f64> = (0..=10).chain((1..10).rev()).chain([0]).chain(1..=20).map(|x| 1.5 * f64::from(x)).collect();
        let cases: [(&[f64], &[usize]); 8] = [
            (&[0.0, 10.0, 0.5, 20.0], &[]),
            (&fine, &[]),
            (&[0.0, 10.0, 0.5, 20.0, 0.3, 30.0], &[]),
            (&[0.0, 10.0, 0.5, 20.0, 0.6, 20.5], &[]),
            (&[0.0, 10.0, 5.0, 10.5, 3.0], &[1]),
            (&[0.0, 10.0, 5.0, 20.0], &[1, 2]),
            (&[0.0, 10.0, 0.5, 5.0], &[1, 2]),
            (&[0.0, -10.0, 0.5, 20.0], &[1]),
        ];
        let none = Watch::none();
        for (x, cuts) in cases {
            let (p, n) = (way(x), x.len() - 1);
            let back: Vec<V3> = p.iter().rev().copied().collect();
            assert_eq!(turns(&p, false, TOL, &none), cuts, "{x:?}");
            if x.len() != 5 {
                assert_eq!(turns(&back, false, TOL, &none), cuts.iter().rev().map(|i| n - i).collect::<Vec<_>>(), "{x:?} from its end");
            }
            if cuts.is_empty() {
                let stay = steady(&p, TOL, &none);
                assert_eq!((stay[0], stay[stay.len() - 1]), (p[0], p[n]), "{x:?}");
                assert!(stay.windows(2).all(|w| w[1][0] > w[0][0]), "{x:?}: {stay:?}");
            }
        }
        // beside the way on, not over it
        let p = [[0.0, 0.0], [10.0, 4.0], [0.5, 0.0], [20.0, 0.0]].map(|[x, y]| [x * TOL, y * TOL, 0.0]);
        assert_eq!(turns(&p, false, TOL, &none), [1, 2]);
    }

    /// Ways to and fro along one line, their turns at a dozen places, so that many lie beside each other or beside an end. With
    /// one turn between them two vertices do so only where that turn goes farther than the way before them and the way after:
    /// there the border itself runs out and back again.
    #[test]
    fn a_way_to_and_fro_has_vertices_beside_each_other_only_at_a_spur() {
        let none = Watch::none();
        let mut step = random(7);
        let near = |a: V3, b: V3| norm(sub(a, b)) <= TOL;
        // how many pairs of them lie beside each other
        let pairs = |x: &[V3]| (0..x.len()).map(|i| x[..i].iter().filter(|&&y| near(x[i], y)).count()).sum::<usize>();
        let (mut before, mut after) = (0, 0);
        for _ in 0..4000 {
            let turn: [f64; 8] = std::array::from_fn(|_| (3.0 * (12.0 * step()).floor() + 0.6 * step()) * TOL);
            let mut p = Vec::new();
            for w in turn.windows(2) {
                let n = ((w[1] - w[0]).abs() / TOL * (0.3 + step())).ceil().max(1.0);
                p.extend((0..n as usize).map(|k| [w[0] + (w[1] - w[0]) * k as f64 / n, 0.3 * TOL * step(), 0.0]));
            }
            p.push([turn[7], 0.0, 0.0]);
            let vertices = |cuts: &[usize]| -> Vec<V3> { [0].iter().chain(cuts).chain(&[p.len() - 1]).map(|&i| p[i]).collect() };
            let at = strides(&p, TOL, &none);
            let all: Vec<usize> = at.windows(3).filter(|w| back(p[w[0]], p[w[1]], p[w[2]])).map(|w| w[1]).collect();
            let x = vertices(&turns(&p, false, TOL, &none));
            before += pairs(&vertices(&all));
            after += pairs(&x);
            for (i, w) in x.windows(3).enumerate().filter(|(_, w)| near(w[0], w[2])) {
                let out = w[1][0] - w[0][0];
                let covers = |y: &V3| (y[0] - w[0][0]) * out.signum() >= out.abs();
                let beside = [i.checked_sub(1).and_then(|h| x.get(h)), x.get(i + 3)];
                assert!(!beside.into_iter().flatten().any(covers), "{turn:?}: {x:?}");
            }
        }
        assert!(before > 3000 && after < before * 2 / 3, "{before} pairs of turns or ends beside each other, {after} of vertices");
    }

    /// A loop within the tolerance across, one of up to two, where two points of it alone lie apart, and a needle: none has a
    /// cut, and its edge runs through all its points. One of three points apart has its cuts, as before.
    #[test]
    fn a_loop_too_small_for_its_steps_is_left_as_it_is() {
        for round in [true, false] {
            for (size, high, cuts) in [(0.8, 0.5, false), (1.3, 0.8, false), (10.0, 0.8, false), (1.3, 1.2, true)] {
                let p: Vec<V3> = [[0.0, 0.0], [size, 0.0], [0.1, high], [0.0, 0.0]].map(|[x, y]| [x * TOL, y * TOL, 0.0]).to_vec();
                assert_eq!(!turns(&p, round, TOL, &Watch::none()).is_empty(), cuts, "{size} by {high}");
                assert_eq!(steady(&p, TOL, &Watch::none())[..], p[..], "{size} by {high}");
            }
        }
    }

    /// An arc of the unit circle made from its points runs from the first point to the last the way they go, round
    /// either sign of the known axis: a quarter from two points either way, and a half turn from three or many.
    #[test]
    fn a_known_arc_runs_the_way_its_points_go() {
        let on = |deg: f64| [deg.to_radians().cos(), deg.to_radians().sin(), 0.0];
        let arc = |from: f64, to: f64, n: usize| (0..=n).map(|k| on(from + (to - from) * k as f64 / n as f64)).collect::<Vec<_>>();
        for axis in [Z, neg(Z)] {
            let k = Curve::Circle { centre: [0.0; 3], axis, radius: 1.0 };
            for (name, p) in [
                ("quarter forward", vec![on(0.0), on(90.0)]),
                ("quarter back", vec![on(90.0), on(0.0)]),
                ("half forward, 3", arc(0.0, 180.0, 2)),
                ("half back, 3", arc(0.0, -180.0, 2)),
                ("half forward, 12", arc(0.0, 180.0, 12)),
                ("half back, 12", arc(0.0, -180.0, 12)),
            ] {
                let curve = known_curve(&k, &p, &Watch::none()).unwrap();
                let end = p[p.len() - 1];
                let path = curve.drawn(end, &Watch::none());
                assert!(norm(sub(path[0], p[0])) < 1e-9 && norm(sub(path[path.len() - 1], end)) < 1e-9, "{name}: {path:?}");
                // every drawn point on the side of the chord the given points are on
                let (a, z) = (p[0], end);
                let side = |q: V3| dot(cross(sub(z, a), sub(q, a)), Z);
                let want = p.iter().map(|&q| side(q)).fold(0.0, |s: f64, v: f64| if v.abs() > s.abs() { v } else { s });
                let want = if p.len() == 2 { side(on(45.0)) } else { want };
                assert!(path.iter().all(|&q| side(q) * want >= -1e-9), "{name}, axis {axis:?}: {path:?}");
            }
            // a half turn from its two ends alone: from the first to the last, whichever way
            let curve = known_curve(&k, &[on(0.0), on(180.0)], &Watch::none()).unwrap();
            let path = curve.drawn(on(180.0), &Watch::none());
            assert!(norm(sub(path[0], on(0.0))) < 1e-9 && norm(sub(path[path.len() - 1], on(180.0))) < 1e-9, "{path:?}");
        }
    }

    /// A sliver laid on another (the same three vertices the other way round) and a sliver with no facet across its
    /// long edge stay as they are; a mesh of slivers only is said to be one.
    #[test]
    fn slivers_that_cannot_be_split_stay() {
        let verts: Vec<V3> = vec![[0.0; 3], [1.0, 0.0, 0.0], [0.5, 1e-9, 0.0], [5.0, 5.0, 5.0], [6.0, 5.0, 5.0], [5.0, 6.0, 5.0]];
        let other = [3, 4, 5];
        for tv0 in [vec![[0, 1, 2], [1, 0, 2], other], vec![[0, 1, 2], other]] {
            let mut tv = tv0.clone();
            let mut src: Vec<usize> = (0..tv.len()).collect();
            assert!(!split_slivers(&verts, &mut tv, &mut src, 1e-6, &Watch::none()));
            assert_eq!(tv, tv0);
            assert_eq!(src, (0..tv0.len()).collect::<Vec<_>>());
        }
        let mut tv = vec![[0, 1, 2]];
        let mut src = vec![0];
        assert!(split_slivers(&verts, &mut tv, &mut src, 1e-6, &Watch::none()));
        // a sliver with one facet across its long edge: that facet split at the sliver's vertex
        let mut tv = vec![[0, 1, 2], [1, 0, 3]];
        let mut src = vec![0, 1];
        assert!(!split_slivers(&verts, &mut tv, &mut src, 1e-6, &Watch::none()));
        assert_eq!((tv, src), (vec![[1, 2, 3], [2, 0, 3]], vec![1, 1]));
    }

    /// Two corners 1e-9 x the diagonal apart, either side of a boundary of the weld's grid (1e-6 x the diagonal):
    /// they fall in two cells and stay two vertices (the facets they belong to share no vertex there); the same two
    /// inside one cell are one vertex.
    #[test]
    fn weld_two_corners_either_side_of_a_grid_boundary() {
        let mesh_of = |x1: f64, x2: f64| {
            let p = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [x1, 0.5, 0.5], [0.0, 1.0, 1.0], [1.0, 1.0, 1.0], [x2, 0.5, 0.5]];
            Mesh::new(p.iter().flatten().copied().collect()).unwrap()
        };
        let diagonal = mesh_of(0.5, 0.5).diagonal;
        let grid = 1e-6 * diagonal;
        let boundary = ((0.5 / grid).round() + 0.5) * grid;
        let gap = 1e-9 * diagonal;
        let across = mesh_of(boundary - 0.5 * gap, boundary + 0.5 * gap);
        assert_eq!(across.diagonal, diagonal);
        let (verts, tv, _) = weld(&across, &Watch::none());
        assert_eq!((verts.len(), tv.len()), (6, 2), "either side of the boundary: two vertices");
        let mid = boundary - 0.5 * grid;
        let (verts, tv, _) = weld(&mesh_of(mid - 0.5 * gap, mid + 0.5 * gap), &Watch::none());
        assert_eq!((verts.len(), tv.len()), (5, 2), "within one cell: one vertex");
    }

    /// A watch that counts its asks.
    fn counting(asks: &AtomicUsize) -> impl Fn() -> bool + Sync + '_ {
        || {
            asks.fetch_add(1, Ordering::Relaxed);
            false
        }
    }

    /// A B-spline edge through 20000 points along half an ellipse (a tilted plane across a cylinder) asks the watch at
    /// least once a ASK_EVERY points while it is built, and so does each pass over the points apart: the
    /// interpolation, the check that the cubic stays on both surfaces between the points, and drawing it.
    #[test]
    fn a_long_bspline_edge_asks_the_watch() {
        let n = 20000;
        let on = [plane([0.0, 0.0, 2.0], [1.0, 0.0, 2.0]), Surface::Cylinder { axis: Z, point: [0.0; 3], radius: 5.0 }];
        let ellipse = |a: f64| [5.0 * a.cos(), 5.0 * a.sin(), 2.0 - 2.5 * a.cos()];
        let p: Vec<V3> = (0..n).map(|k| std::f64::consts::PI * k as f64 / (n - 1) as f64).map(ellipse).collect();
        let progress = |_: Progress<'_>| {};
        let asked = |f: &dyn Fn(&Watch)| {
            let asks = AtomicUsize::new(0);
            let cancelled = counting(&asks);
            f(&Watch::new(&cancelled, &progress));
            asks.load(Ordering::Relaxed)
        };
        let least = n / ASK_EVERY;
        let whole = asked(&|w| {
            let Some(EdgeCurve::BSpline { degree: 3, .. }) = curve_through(&p, Some(&on.map(On::Fitted)), TOL, w) else { panic!("no cubic") };
        });
        assert!(whole >= least, "{whole} asks for {n} points");
        let t = params(&p);
        let Some(EdgeCurve::BSpline { knots, control, .. }) = curve_through(&p, Some(&on.map(On::Fitted)), TOL, &Watch::none()) else {
            panic!("no cubic")
        };
        let solving = asked(&|w| {
            interpolate(&knots, 3, &t, &p, w).unwrap();
        });
        assert!(solving >= least, "the interpolation: {solving} asks");
        // the stray check (the cubic stays on both, so it runs its whole length)
        let straying = asked(&|w| {
            let Some(EdgeCurve::BSpline { degree: 3, .. }) = bspline(&p, Some(&on.map(On::Fitted)), TOL, w) else { panic!("put aside") };
        }) - solving;
        assert!(straying >= least, "the stray check: {straying} asks");
        let curve = EdgeCurve::BSpline { degree: 3, control: control.clone(), knots: knots.clone() };
        let drawing = asked(&|w| {
            assert!(curve.drawn(p[n - 1], w).len() >= n);
        });
        assert!(drawing >= least, "drawing: {drawing} asks");
    }

    /// An L-shaped prism, outward: the L (0,0) (10,0) (10,5) (5,5) (5,10) (0,10) from z = 0 to 1, its concave edge
    /// along (5, 5, z). Its corners and facets.
    fn l_prism() -> (Vec<V3>, Vec<[u32; 3]>) {
        let l = [[0.0, 0.0], [10.0, 0.0], [10.0, 5.0], [5.0, 5.0], [5.0, 10.0], [0.0, 10.0]];
        let mut verts: Vec<V3> = l.iter().map(|p| [p[0], p[1], 0.0]).collect();
        verts.extend(l.iter().map(|p| [p[0], p[1], 1.0]));
        let mut tv = Vec::new();
        for k in 1..5u32 {
            tv.push([0, k + 1, k]);
            tv.push([6, 6 + k, 6 + k + 1]);
        }
        for k in 0..6u32 {
            let j = (k + 1) % 6;
            tv.push([k, j, 6 + j]);
            tv.push([k, 6 + j, 6 + k]);
        }
        (verts, tv)
    }

    /// A point on a concave edge of a closed shell winds by three quarters, near enough a whole one to pass for
    /// inside: within skips it (it is on the shell) and is told by the next, outside.
    #[test]
    fn a_point_on_a_concave_edge_tells_nothing() {
        let (mut verts, mut tv) = l_prism();
        let w = Watch::none();
        let outer: Vec<usize> = (0..tv.len()).collect();
        let (inside, gap) = inside::winding(&verts, &tv, &outer, [2.0, 2.0, 0.5], &w);
        assert!((inside - 1.0).abs() < 1e-9 && gap > 0.4, "{inside} {gap}");
        let (on_edge, gap) = inside::winding(&verts, &tv, &outer, [5.0, 5.0, 0.5], &w);
        assert!((on_edge - 0.75).abs() < 1e-9 && gap < 1e-12, "{on_edge} {gap}");
        // two facets of another shell: the first's centre on the concave edge, the second's in the notch
        let n = verts.len() as u32;
        verts.extend([[4.5, 5.5, 0.5], [5.5, 4.5, 0.5], [5.0, 5.0, 0.5], [6.0, 7.0, 0.5], [8.0, 7.0, 0.5], [7.0, 7.0, 0.5]]);
        tv.extend([[n, n + 1, n + 2], [n + 3, n + 4, n + 5]]);
        let members = [vec![tv.len() - 2, tv.len() - 1], outer];
        assert!(!inside::Shells::new(&verts, &tv, &members, 1e-9, &w).within(0, 1));
    }

    #[test]
    fn the_nearest_point_of_a_triangle() {
        let t = |p: V3| [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0]].map(|c| sub(c, p));
        // inside, past each edge, past each corner
        for (p, want) in [
            ([0.5, 0.5, 3.0], [0.5, 0.5, 0.0]),
            ([1.0, -1.0, 0.0], [1.0, 0.0, 0.0]),
            ([-1.0, 1.0, 0.0], [0.0, 1.0, 0.0]),
            ([2.0, 2.0, 0.0], [1.0, 1.0, 0.0]),
            ([-1.0, -1.0, 1.0], [0.0, 0.0, 0.0]),
            ([3.0, -1.0, 0.0], [2.0, 0.0, 0.0]),
            ([-1.0, 3.0, 0.0], [0.0, 2.0, 0.0]),
        ] {
            let q = add(nearest_on_triangle(t(p)), p);
            assert!(norm(sub(q, want)) < 1e-12, "{p:?}: {q:?}");
        }
    }

    /// A strip `long` along an arc turning `turn` degrees in all, half a unit wide along z, as an extrusion or (`rows` of
    /// 3) as any other patch, with its corners: the arc's start and end at z = 0.
    fn strip(long: f64, turn: f64, rows: usize) -> (Nurbs, [V3; 2]) {
        let a = turn.to_radians();
        let r = long / a;
        let at = |t: f64| [r * (t - 0.5 * a).sin(), r * (t - 0.5 * a).cos() - r, 0.0];
        let along = |t: f64| [(t - 0.5 * a).cos(), -(t - 0.5 * a).sin(), 0.0];
        let k = 4.0 / 3.0 * (0.25 * a).tan() * r;
        let profile = [at(0.0), add(at(0.0), scale(along(0.0), k)), sub(at(a), scale(along(a), k)), at(a)];
        let step = 0.5 / (rows - 1) as f64;
        let control = profile.iter().flat_map(|&c| (0..rows).map(move |j| add(c, [0.0, 0.0, step * j as f64]))).collect();
        let ends = |d: usize| [vec![0.0; d + 1], vec![1.0; d + 1]].concat();
        let n = Nurbs::new([3, rows - 1], [4, rows], control, [ends(3), ends(rows - 1)], &Watch::none()).unwrap();
        assert_eq!(n.extrusion().is_some(), rows == 2);
        (n, [at(0.0), at(a)])
    }

    /// The edge as a solid makes it of its border's vertices.
    fn edge_of(p: &[V3], on: &[On; 2], tol: f64) -> EdgeCurve {
        let fine = refine(p, on, tol, &Watch::none()).expect("on both");
        curve_through(&fine, Some(on), tol, &Watch::none()).expect("a curve")
    }

    /// An edge of three points, two of them all but at one place, along the line a plane touches a cylinder in: the circle
    /// through the three bulges far off the cylinder on its way to the third, so the edge is none. Round the cylinder, in
    /// a plane square to it, three points make an arc.
    #[test]
    fn an_arc_keeps_to_its_surfaces_between_its_points() {
        let side = Surface::Cylinder { axis: [1.0, 0.0, 0.0], point: [0.0, 0.0, -1.0], radius: 1.0 };
        let along = [side, plane([0.0; 3], Z)].map(On::Fitted);
        let p = [[0.0; 3], [2e-4, 2e-4, 0.0], [1.0, 0.0, 0.0]];
        let edge = edge_of(&p, &along, TOL);
        assert!(!matches!(edge, EdgeCurve::Circle { .. }), "no arc");
        let far = edge.drawn(p[2], &Watch::none()).iter().flat_map(|&q| along.iter().map(move |f| f.distance(q).abs())).fold(0.0, f64::max);
        assert!(far <= TOL, "{far}");
        let round = [side, plane([0.0; 3], [1.0, 0.0, 0.0])].map(On::Fitted);
        let at = |deg: f64| [0.0, deg.to_radians().sin(), deg.to_radians().cos() - 1.0];
        let edge = edge_of(&[at(0.0), at(0.02), at(60.0)], &round, TOL);
        assert!(matches!(edge, EdgeCurve::Circle { radius, .. } if (radius - 1.0).abs() < TOL), "an arc");
    }

    /// An edge on a patch bends as its face does, though it bows from its chord by less than a loose tolerance: with
    /// vertices between its ends or none, on an extrusion or another patch, against a plane square to it or aslant.
    #[test]
    fn a_short_edge_on_a_bent_patch_is_no_line() {
        for (long, turn) in [(3.6, 18.0), (3.6, 8.0), (2.45, 18.0), (1.2, 40.0)] {
            for rows in [2, 3] {
                let (n, [a, z]) = strip(long, turn, rows);
                for lean in [0.0, 0.2] {
                    let on = [On::Patch(&n), On::Fitted(plane([0.0, 0.0, 0.2], normalize([0.0, lean, 1.0])))];
                    let put = |q: V3| snap(q, &on, TOL, 1.0).expect("on both");
                    let middle = put(n.point([0.4, 0.3]));
                    for p in [vec![put(a), put(z)], vec![put(a), middle, put(z)]] {
                        for tol in [0.17, 0.05, TOL] {
                            let e = edge_of(&p, &on, tol);
                            let what = format!("{long} long, {turn} degrees, {rows} rows, lean {lean}, {} vertices, {tol}", p.len());
                            assert!(!matches!(e, EdgeCurve::Line { .. }), "{what}: a line");
                            let off = e.drawn(put(z), &Watch::none()).iter().map(|&q| n.distance(q).abs()).fold(0.0, f64::max);
                            assert!(off <= tol.min((STRAIGHT * long).max(UNEVEN * tol)) * 1.1, "{what}: {off} off its face");
                        }
                    }
                }
            }
        }
    }

    /// An edge across the bend is a line still, its vertices a little off the faces too; so is one along a strip that
    /// hardly bends, and one between fitted surfaces is held to the tolerance alone, as it was.
    #[test]
    fn a_straight_edge_on_a_patch_is_a_line() {
        let line = |e: EdgeCurve| matches!(e, EdgeCurve::Line { .. });
        for rows in [2, 3] {
            let (n, [a, _]) = strip(3.6, 18.0, rows);
            let along = n.derivs([0.0, 0.0]).du;
            let on = [On::Patch(&n), On::Fitted(plane(a, normalize(along)))];
            for off in [0.0, 0.004] {
                let p = [add(a, [0.0, off, 0.0]), add(a, [0.0, -off, 0.5])];
                assert!(line(edge_of(&p, &on, 0.17)), "{rows} rows, {off} off");
            }
            let (n, [a, z]) = strip(3.6, 1.0, rows);
            assert!(line(edge_of(&[a, z], &[On::Patch(&n), On::Fitted(plane([0.0; 3], Z))], 0.17)), "{rows} rows, hardly bent");
        }
        let round = Surface::Cylinder { axis: Z, point: [0.0, -11.5, 0.0], radius: 11.5 };
        let on = [On::Fitted(round), On::Fitted(plane([0.0; 3], Z))];
        assert_eq!(nearness(&[[0.0; 3], [1.0, 0.0, 0.0]], &on, 0.17, &Watch::none()), 0.17);
    }
}
