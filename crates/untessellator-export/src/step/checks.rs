//! The checks of a STEP model's bodies (`check`): the defects a solid modeller refuses a solid for, or mends on its
//! way in, found from the model alone (no facets, no kernel), each named, located and sized.
//!
//! `measure` says whether a body is closed and how large; a closed body may still be no solid. Each body is checked
//! on its own for:
//! - edges not used once each way in their shell, and two edge records on one curve between the same two vertices
//!   (read as one edge) whose faces do not pair off round it;
//! - loops running against their face (the face's region on their right); loops that wind round their surface with
//!   no partner winding back (no region is bounded); loops that pass beside a pole of their surface and turn there;
//!   noted: a face winding round its surface without a seam, a loop narrower than the tolerance;
//! - vertices and edges off the surfaces of the faces they bound, and surfaces that have no common point near the
//!   vertex they meet at;
//! - gaps too large for what they join: an edge shorter than six times the gap at its ends or along it, and two
//!   vertices within the tolerance of each other;
//! - a cone's face on both sides of its apex, or on the side its placement does not name;
//! - an edge whose curve turns back on itself;
//! - faces that meet where they share no edge: passing through each other (by more than the tolerance) or touching
//!   (noted); edges along which their two faces stay tangent are noted too;
//! - noted: two edges of a face that run along each other within the tolerance (a splinter of a face, or a spur of
//!   one), and an edge that cannot be followed on the surface of a face it bounds, a B-spline or swept one: where the
//!   surface comes back past itself within reach of the edge, the points of it nearest the edge jump from one sheet to
//!   the other, however near each is. Modellers refuse faces for either.
//!
//! Every distance is judged by the file's own tolerance (`measure`'s) or by the sizes involved, and the file is
//! judged as it is written: a modeller that mends what it reads may take a file these checks refuse. Nothing here
//! knows how the file was made.
//!
//! Faces of two bodies passing through each other are noted (`bodies-cross`): two solids, each sound, that hold some
//! of the same space; one wholly inside another, no face of either through the other, is not found.
//!
//! What is not found: two faces that pass through each other with no edge of either through the other (a closed
//! curve of intersection inside both); an edge through a face between two of its sampled points and back; anything
//! on a surface with no chart here but an edge's nearest points jumping (a B-spline or swept surface: its faces' loops
//! are counted as not judged, its edges' and vertices' distances from it not measured).
//!
//! Loops are judged in their surface's parameters (`Chart`): each loop is a polygon there, through its edges' sampled
//! points, run with the face on its left, and unwrapped where a parameter goes round. A point's count (`Chart::winds`)
//! is how many times the loops go round it, taken from the edges a line from it crosses: +1 inside a loop run
//! anticlockwise, 0 outside; a face is where its loops' counts sum to one more than outside it.

use super::super::read::{Curve, Loop, Model, Surface};
use super::{Bbox, Feet, SAMPLES, anchored, at, breaks, directions, param, run, tolerance, wrap};
use std::collections::{BTreeMap, HashMap};
use std::f64::consts::{PI, TAU};
use untessellator_core::geom::{V3, add, cross, dot, norm, normalize, perp, scale, solve3, sub};
use untessellator_core::mesh::Mesh;

/// A gap, with half as much again for what it was measured with, may be a quarter of the length of an edge it lies
/// at: the gaps of an edge's two ends, each a ball of that radius, then cover at most half of it. Past that the ends
/// cannot be told apart.
const GAP_MARGIN: f64 = 1.5;
const GAP_SHARE: f64 = 0.25;
/// A loop whose polygon holds less than this times its perimeter squared has no area to judge its direction by.
const SLIT: f64 = 1e-10;
/// The most faces, edges and vertices named in one line of the summary.
const NAMED: usize = 1;
/// A leaf of the edges' tree holds at most this many.
const LEAF: usize = 8;
/// The most steps a smooth piece of an edge is followed in.
const STEPS: usize = 4096;
/// An edge is held against another of its face at this many points of it, evenly along it.
const ALONG: usize = 32;
/// Two edges run along each other where at least this share of the shorter lies within the tolerance of the other, and
/// no less than so many tolerances of its length: edges that only meet at a corner lie near each other there too.
const ALONG_SHARE: f64 = 0.5;
const ALONG_LEAST: f64 = 4.0;
/// An edge's nearest points on a surface are looked for at this many points of it at most, and between two whose feet
/// lie apart by halving, so many times.
const FEET: usize = 64;
const HALVINGS: usize = 8;

/// What a check found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DefectKind {
    /// An edge not used exactly once each way in its shell.
    EdgeUse,
    /// Two edge records on one curve between the same two vertices: one edge, whose faces (four, as a rule) do not
    /// pair off round it as the faces of two solids that meet along an edge do.
    EdgeDoubled,
    /// A loop running against its face: the face's region lies on its right.
    LoopDirection,
    /// A loop that winds round its surface with no partner winding back: it does not close in the surface's
    /// parameters and bounds no region.
    LoopOpen,
    /// A loop that passes a pole of its surface (a cone's apex, a point of a sphere on its axis) nearer than the
    /// tolerance but not through it, and turns there by a quarter turn or more round the axis: beside a pole the
    /// surface's parameters are not held by the tolerance, and the loop does not close in them as one through the
    /// pole itself does.
    LoopOnPole,
    /// A vertex farther than the tolerance from a surface that meets at it.
    CornerOff,
    /// The surfaces that meet at a vertex have no common point within the tolerance near it.
    CornerOpen,
    /// An edge farther than the tolerance from the surface of a face it bounds.
    EdgeOff,
    /// A gap at an edge's end, or along it, larger than a quarter of the edge.
    GapPastEdge,
    /// Two vertices within the tolerance of each other: the same point.
    VerticesCoincide,
    /// A cone's face on both sides of its apex, or on the side its placement does not name.
    ConeApex,
    /// An edge whose curve turns back on itself.
    EdgeTurnsBack,
    /// Two faces that share no edge pass through each other by more than the tolerance.
    FacesCross,
    /// Noted: two faces that share no edge touch (meet within the tolerance).
    FacesTouch,
    /// Noted: a face winds round its surface with no seam (its loops wind round, each with a partner or a pole).
    Unseamed,
    /// Noted: a loop narrower than the tolerance (it holds less area than its length times half of it).
    LoopThin,
    /// Noted: two edges of one face run along each other within the tolerance, for half the shorter one or more.
    EdgesOverlap,
    /// Noted: the points of a face's surface nearest an edge of it jump from one sheet of the surface to another: it
    /// comes back past itself there, and the edge has no curve of its own on it.
    EdgeJumps,
    /// Noted: an edge along which its two faces stay tangent within the tolerance.
    TangentEdge,
    /// Noted: faces of two bodies pass through each other by more than the tolerance: the bodies, each a solid of
    /// its own, hold some of the same space.
    BodiesCross,
}

impl DefectKind {
    pub const ALL: [DefectKind; 20] = [
        DefectKind::EdgeUse,
        DefectKind::EdgeDoubled,
        DefectKind::LoopDirection,
        DefectKind::LoopOpen,
        DefectKind::LoopOnPole,
        DefectKind::CornerOff,
        DefectKind::CornerOpen,
        DefectKind::EdgeOff,
        DefectKind::GapPastEdge,
        DefectKind::VerticesCoincide,
        DefectKind::ConeApex,
        DefectKind::EdgeTurnsBack,
        DefectKind::FacesCross,
        DefectKind::FacesTouch,
        DefectKind::Unseamed,
        DefectKind::LoopThin,
        DefectKind::EdgesOverlap,
        DefectKind::EdgeJumps,
        DefectKind::TangentEdge,
        DefectKind::BodiesCross,
    ];

    /// Whether one of these makes the file no valid solid; the others are noted.
    pub fn fails(self) -> bool {
        !matches!(
            self,
            DefectKind::FacesTouch
                | DefectKind::Unseamed
                | DefectKind::LoopThin
                | DefectKind::EdgesOverlap
                | DefectKind::EdgeJumps
                | DefectKind::TangentEdge
                | DefectKind::BodiesCross
        )
    }

    /// Whether one of these, no reason to call the file invalid, is told as a warning: a modeller may refuse the face
    /// or fail on it (a splinter of a face, a surface that folds back on itself at an edge).
    pub fn warns(self) -> bool {
        matches!(self, DefectKind::LoopThin | DefectKind::EdgesOverlap | DefectKind::EdgeJumps)
    }

    /// A short name for tables.
    pub fn name(self) -> &'static str {
        match self {
            DefectKind::EdgeUse => "edge-use",
            DefectKind::EdgeDoubled => "edge-doubled",
            DefectKind::LoopDirection => "loop-direction",
            DefectKind::LoopOpen => "loop-open",
            DefectKind::LoopOnPole => "loop-on-pole",
            DefectKind::CornerOff => "corner-off",
            DefectKind::CornerOpen => "corner-open",
            DefectKind::EdgeOff => "edge-off",
            DefectKind::GapPastEdge => "gap-past-edge",
            DefectKind::VerticesCoincide => "vertices-coincide",
            DefectKind::ConeApex => "cone-apex",
            DefectKind::EdgeTurnsBack => "edge-turns-back",
            DefectKind::FacesCross => "faces-cross",
            DefectKind::FacesTouch => "faces-touch",
            DefectKind::Unseamed => "unseamed",
            DefectKind::LoopThin => "loop-thin",
            DefectKind::EdgesOverlap => "edges-overlap",
            DefectKind::EdgeJumps => "edge-jumps",
            DefectKind::TangentEdge => "tangent-edge",
            DefectKind::BodiesCross => "bodies-cross",
        }
    }

    /// `n` of them, in words.
    pub fn says(self, n: usize) -> String {
        let (one, many) = match self {
            DefectKind::LoopOnPole => {
                ("loop passes beside a pole of its surface, within the tolerance", "loops pass beside a pole of their surface, within the tolerance")
            }
            DefectKind::LoopThin => ("loop narrower than the tolerance", "loops narrower than the tolerance"),
            DefectKind::EdgesOverlap => ("pair of edges of a face runs along each other", "pairs of edges of a face run along each other"),
            DefectKind::EdgeJumps => (
                "edge cannot be followed on its face's surface, which folds back there",
                "edges cannot be followed on their face's surface, which folds back there",
            ),
            DefectKind::EdgeUse => ("edge not used once each way", "edges not used once each way"),
            DefectKind::EdgeDoubled => ("edge given twice (two records on one curve)", "edges given twice (two records on one curve)"),
            DefectKind::LoopDirection => ("loop runs against its face", "loops run against their faces"),
            DefectKind::LoopOpen => ("loop does not close in its surface's parameters", "loops do not close in their surface's parameters"),
            DefectKind::CornerOff => ("vertex off a surface that meets at it", "vertices off a surface that meets at them"),
            DefectKind::CornerOpen => ("vertex whose surfaces have no common point", "vertices whose surfaces have no common point"),
            DefectKind::EdgeOff => ("edge off the surface of a face it bounds", "edges off the surface of a face they bound"),
            DefectKind::GapPastEdge => ("gap too large for the edge it lies at", "gaps too large for the edge they lie at"),
            DefectKind::VerticesCoincide => ("pair of vertices within the tolerance", "pairs of vertices within the tolerance"),
            DefectKind::ConeApex => ("cone face across its apex", "cone faces across their apex"),
            DefectKind::EdgeTurnsBack => ("edge turns back on itself", "edges turn back on themselves"),
            DefectKind::FacesCross => ("pair of faces passes through each other", "pairs of faces pass through each other"),
            DefectKind::FacesTouch => ("pair of faces that share no edge touches", "pairs of faces that share no edge touch"),
            DefectKind::Unseamed => ("face winds round its surface without a seam", "faces wind round their surface without a seam"),
            DefectKind::TangentEdge => ("edge between faces tangent along it", "edges between faces tangent along them"),
            DefectKind::BodiesCross => {
                ("pair of faces of two bodies passes through each other", "pairs of faces of two bodies pass through each other")
            }
        };
        format!("{n} {}", if n == 1 { one } else { many })
    }
}

/// One defect: where it is and how large.
#[derive(Clone, Debug)]
pub struct Defect {
    pub kind: DefectKind,
    /// Its body's record.
    pub body: u64,
    /// What it is found at ("face", "edge" or "vertex") and that record's number.
    pub what: &'static str,
    pub record: u64,
    /// The other record concerned, where there is one: the other face of a pair, the face a vertex is off, the
    /// vertex a gap is at, the other edge or vertex of two that coincide.
    pub other: Option<(&'static str, u64)>,
    /// The kind of the surface concerned ("plane", ...; both of a pair), "" where none is.
    pub surface: String,
    pub at: V3,
    /// Its size, in millimetres: a distance, a depth, or the length of the loop or edge at fault.
    pub size: f64,
    /// What `size` is, and the rest.
    pub note: String,
}

/// What the checks found in a model's bodies.
#[derive(Clone, Debug)]
pub struct Checks {
    /// The distance everything is judged by: `measure`'s tolerance, or the one asked for.
    pub tolerance: f64,
    pub defects: Vec<Defect>,
    /// Faces whose loops were not judged, each with its record and why: a surface with no chart here (a B-spline, a
    /// swept one, a torus whose tube reaches its axis), a loop or an edge not read, a loop that crosses itself.
    pub unjudged: Vec<(u64, String)>,
    /// The vertex farthest from a surface that meets at it, whatever the tolerance: its record, where it is, the
    /// distance, and that face's record.
    pub corner: Option<(u64, V3, f64, u64)>,
    /// Pairs of an edge and a face near it that the search for faces meeting measured (its cost).
    pub pairs: usize,
}

impl Checks {
    /// No defect that fails a solid (those only noted may remain).
    pub fn valid(&self) -> bool {
        !self.defects.iter().any(|d| d.kind.fails())
    }

    /// How many of each kind.
    pub fn counts(&self) -> BTreeMap<DefectKind, usize> {
        let mut out = BTreeMap::new();
        for d in &self.defects {
            *out.entry(d.kind).or_default() += 1;
        }
        out
    }

    /// The defects that fail a solid, and how many kinds of them (none: [`Checks::valid`]).
    pub fn failing(&self) -> (usize, usize) {
        let counts = self.counts();
        (counts.iter().filter(|(k, _)| k.fails()).map(|(_, n)| n).sum(), counts.keys().filter(|k| k.fails()).count())
    }

    /// The verdict in a line (valid, or how many defects of how many kinds), then a line for each kind found: how
    /// many, and its largest with its record, surface, place and size; then the kinds only noted, and the vertex
    /// farthest from its surfaces.
    pub fn summary(&self) -> String {
        let counts = self.counts();
        let (failing, kinds) = self.failing();
        let mut out = if failing == 0 {
            "valid".to_string()
        } else {
            format!(
                "NOT valid: {failing} {} of {kinds} {}",
                if failing == 1 { "defect" } else { "defects" },
                if kinds == 1 { "kind" } else { "kinds" }
            )
        };
        out.push_str(&format!(" (tolerance {:.1e} mm)", self.tolerance));
        for kind in DefectKind::ALL {
            let Some(&n) = counts.get(&kind) else { continue };
            let mut of: Vec<&Defect> = self.defects.iter().filter(|d| d.kind == kind).collect();
            of.sort_by(|a, b| b.size.total_cmp(&a.size));
            let named: Vec<String> = of.iter().take(NAMED).map(|d| d.says()).collect();
            out.push_str(&format!(
                "\n  {}{}: {}{}",
                if kind.fails() {
                    ""
                } else if kind.warns() {
                    "warning: a modeller may refuse it: "
                } else {
                    "noted: "
                },
                kind.says(n),
                if n > NAMED { "the largest " } else { "" },
                named.join("; ")
            ));
        }
        if let Some((f, why)) = self.unjudged.first() {
            let n = self.unjudged.len();
            out.push_str(&format!(
                "\n  {n} {} loops not judged: {}face #{f}: {why}",
                if n == 1 { "face's" } else { "faces'" },
                if n == 1 { "" } else { "the first " }
            ));
        }
        if let Some((v, p, d, f)) = self.corner {
            out.push_str(&format!("\n  the vertex farthest from a surface that meets at it: #{v} at {}, {d:.3e} mm off face #{f}", place(p)));
        }
        out
    }
}

impl Defect {
    /// The defect in words: its record, surface, place, size and note.
    pub fn says(&self) -> String {
        format!(
            "{} #{}{}{} at {}, {:.3e} mm{}",
            self.what,
            self.record,
            if self.surface.is_empty() { String::new() } else { format!(" ({})", self.surface) },
            self.other.map_or(String::new(), |(w, r)| format!(" and {w} #{r}")),
            place(self.at),
            self.size,
            if self.note.is_empty() { String::new() } else { format!(" ({})", self.note) }
        )
    }
}

fn place(p: V3) -> String {
    format!("({:.4}, {:.4}, {:.4})", p[0], p[1], p[2])
}

/// The defects of every body of the model, judged by `measure`'s tolerance.
pub fn check(m: &Model) -> Checks {
    check_at(m, None)
}

/// `check`, judged by another tolerance where one is given (in millimetres): what a reader holding the file to that
/// distance would find.
pub fn check_at(m: &Model, tol: Option<f64>) -> Checks {
    let (own, size) = tolerance(m);
    let tol = tol.filter(|t| *t > 0.0 && t.is_finite()).unwrap_or(own);
    let mut ck = Ck::new(m, tol, size);
    for b in 0..m.bodies.len() {
        ck.body(b);
    }
    ck.between();
    Checks { tolerance: tol, defects: ck.out, unjudged: ck.unjudged, corner: ck.corner, pairs: ck.pairs }
}

// ---- what the checks share ----

/// A point of an edge: its curve's parameter there, the point, the direction the edge runs in, and whether it starts
/// a new stretch of the curve (an edge across a closed curve's own start).
#[derive(Clone, Copy)]
struct Pt {
    t: f64,
    p: V3,
    d: V3,
    joint: bool,
}

/// A loop of a face: its edges run the face's way, or its one vertex; `read` false for one not read.
struct Lp {
    uses: Vec<(usize, bool)>,
    vertex: Option<usize>,
    read: bool,
}

struct Ck<'a> {
    m: &'a Model,
    tol: f64,
    /// What the coordinates hold: a distance below it is nothing.
    round: f64,
    /// The model's size: the diagonal of the box round its vertices.
    size: f64,
    curves: Vec<Curve>,
    /// Each edge's points from its start vertex to its end; none where its run along its curve is not found.
    pts: Vec<Vec<Pt>>,
    /// Each edge's length, along its points.
    len: Vec<f64>,
    /// Each face's loops.
    loops: Vec<Vec<Lp>>,
    /// The faces each edge bounds, and the edges that end at each vertex.
    edge_faces: Vec<Vec<usize>>,
    vertex_edges: Vec<Vec<usize>>,
    out: Vec<Defect>,
    unjudged: Vec<(u64, String)>,
    corner: Option<(u64, V3, f64, u64)>,
    pairs: usize,
    /// In a file of several bodies, each solid body judged: its record, its faces, its edges and its faces' charts
    /// (what `between` sets the bodies against each other by).
    judged: Vec<Judged>,
}

struct Judged {
    id: u64,
    faces: Vec<usize>,
    edges: Vec<usize>,
    charts: HashMap<usize, Chart>,
}

/// A vertex's record.
fn vrec(m: &Model, v: usize) -> u64 {
    m.vertex_records.get(v).copied().unwrap_or(0)
}

/// The points along an edge's run and its end: each smooth piece in `steps` steps, or as many more (up to STEPS) as
/// keep the polygon through them within `sag` of the curve, so that two loops farther apart than that stay apart
/// as polygons.
fn trace(c: &Curve, run: &[(f64, f64)], sag: f64, steps: usize) -> Vec<Pt> {
    let mut out = Vec::new();
    for &(a, b) in run {
        let way = if b < a { -1.0 } else { 1.0 };
        let mut ts = vec![a];
        ts.extend(breaks(c, a, b));
        ts.push(b);
        let mut joint = true;
        let mut push = |t: f64, out: &mut Vec<Pt>| {
            if let Some((p, d)) = at(c, t) {
                out.push(Pt { t, p, d: scale(d, way), joint });
                joint = false;
            }
        };
        for w in ts.windows(2) {
            let step = (w[1] - w[0]) / steps as f64;
            // how far the curve bows from its chord over a step: a quarter as far over half the step
            let mut bow = 0.0f64;
            if !matches!(c, Curve::Line { .. } | Curve::Polyline(_)) {
                for i in 0..steps {
                    let t = w[0] + step * i as f64;
                    if let (Some((p, _)), Some((q, _)), Some((r, _))) = (at(c, t), at(c, t + 0.5 * step), at(c, t + step)) {
                        bow = bow.max(norm(sub(q, scale(add(p, r), 0.5))));
                    }
                }
            }
            let finer = if bow > sag && sag > 0.0 { (bow / sag).sqrt().ceil().min((STEPS / steps) as f64) as usize } else { 1 };
            let n = steps * finer.max(1);
            for i in 0..n {
                push(w[0] + (w[1] - w[0]) * i as f64 / n as f64, &mut out);
            }
        }
        push(b, &mut out);
    }
    out
}

/// The distance from the axis through o along a, the unit direction away from it, and the height along it.
fn polar(p: V3, o: V3, a: V3) -> (f64, V3, f64) {
    let d = sub(p, o);
    let z = dot(d, a);
    let r = sub(d, scale(a, z));
    let rho = norm(r);
    (rho, if rho > 0.0 { scale(r, 1.0 / rho) } else { perp(a) }, z)
}

/// A cone's apex, where its half angle is one a cone has.
fn apex(s: &Surface) -> Option<V3> {
    match s {
        Surface::Cone { frame, radius, half_angle } if *half_angle > 0.0 && *half_angle < PI / 2.0 => {
            Some(sub(frame.origin, scale(frame.axis, radius / half_angle.tan())))
        }
        _ => None,
    }
}

/// The signed distance of p from an analytic surface (positive on the side its normal points to) and the unit
/// direction it grows in; None for any other surface. A cone is both its nappes (the distance from the nearer); a
/// torus whose tube reaches its axis is both its sheets (the distance from the nearer, positive outside both and
/// inside both, so that it changes side through each: there the direction is not the surface's own normal).
fn off(s: &Surface, p: V3) -> Option<(f64, V3)> {
    match s {
        Surface::Plane { frame } => Some((dot(sub(p, frame.origin), frame.axis), frame.axis)),
        Surface::Cylinder { frame, radius } => {
            let (rho, e, _) = polar(p, frame.origin, frame.axis);
            Some((rho - radius, e))
        }
        Surface::Cone { frame, half_angle, .. } => {
            let (rho, e, z) = polar(p, apex(s)?, frame.axis);
            let (sn, cs) = half_angle.sin_cos();
            let up = if z < 0.0 { -1.0 } else { 1.0 };
            Some((rho * cs - z.abs() * sn, sub(scale(e, cs), scale(frame.axis, sn * up))))
        }
        Surface::Sphere { frame, radius } => {
            let d = sub(p, frame.origin);
            let n = norm(d);
            Some((n - radius, if n > 0.0 { scale(d, 1.0 / n) } else { frame.axis }))
        }
        Surface::Torus { frame, major, minor } => {
            let (rho, e, z) = polar(p, frame.origin, frame.axis);
            let side = |sg: f64| {
                let x = sg * rho - major;
                let h = x.hypot(z);
                (h - minor, if h > 0.0 { add(scale(e, sg * x / h), scale(frame.axis, z / h)) } else { frame.axis })
            };
            let near = side(1.0);
            if major > minor {
                return Some(near);
            }
            // the tube reaches the axis: two sheets, the outer and the inner one. The nearer one's distance, its
            // side turned where p is inside the other's tube, so that the side changes through either sheet and
            // nowhere else
            let far = side(-1.0);
            let (own, other) = if near.0.abs() <= far.0.abs() { (near, far.0) } else { (far, near.0) };
            let turn = if other < 0.0 { -1.0 } else { 1.0 };
            Some((own.0 * turn, scale(own.1, turn)))
        }
        _ => None,
    }
}

/// The poles of a surface: where its parameter round its axis has no value. A cone's apex, the two points of a
/// sphere on its axis, the two where the tube of a torus meets its axis.
fn poles(s: &Surface) -> Vec<V3> {
    match s {
        Surface::Cone { .. } => apex(s).into_iter().collect(),
        Surface::Sphere { frame, radius } => vec![add(frame.origin, scale(frame.axis, *radius)), sub(frame.origin, scale(frame.axis, *radius))],
        Surface::Torus { frame, major, minor } if minor.abs() >= major.abs() => {
            let h = (minor * minor - major * major).max(0.0).sqrt();
            vec![add(frame.origin, scale(frame.axis, h)), sub(frame.origin, scale(frame.axis, h))]
        }
        _ => Vec::new(),
    }
}

/// The least radius a surface curves with (for a cone, at `rho` from its axis): None for a plane or a surface not
/// analytic.
fn bend(s: &Surface, rho: f64) -> Option<f64> {
    match s {
        Surface::Cylinder { radius, .. } | Surface::Sphere { radius, .. } => Some(radius.abs()),
        Surface::Cone { half_angle, .. } => Some(rho / half_angle.cos().max(1e-12)),
        Surface::Torus { minor, .. } => Some(minor.abs()),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments, reason = "a defect's fields as they come")]
fn defect(
    kind: DefectKind,
    body: u64,
    what: &'static str,
    record: u64,
    other: Option<(&'static str, u64)>,
    surface: String,
    at: V3,
    size: f64,
    note: String,
) -> Defect {
    Defect { kind, body, what, record, other, surface, at, size, note }
}

impl<'a> Ck<'a> {
    fn new(m: &'a Model, tol: f64, size: f64) -> Ck<'a> {
        let curves: Vec<Curve> = m.edges.iter().map(|e| anchored(m, e)).collect();
        let mut edge_faces = vec![Vec::new(); m.edges.len()];
        let mut vertex_edges = vec![Vec::new(); m.vertices.len()];
        for (e, edge) in m.edges.iter().enumerate() {
            for v in [edge.start, edge.end] {
                if let Some(es) = vertex_edges.get_mut(v)
                    && !es.contains(&e)
                {
                    es.push(e);
                }
            }
        }
        let mut loops = Vec::with_capacity(m.faces.len());
        for (fi, f) in m.faces.iter().enumerate() {
            let mut lps = Vec::new();
            for bd in &f.bounds {
                lps.push(match &bd.lp {
                    Loop::Edges(es) => {
                        let uses: Vec<(usize, bool)> = es.iter().map(|&(e, fwd)| (e, fwd == bd.orientation)).collect();
                        for &(e, _) in &uses {
                            if let Some(fs) = edge_faces.get_mut(e)
                                && !fs.contains(&fi)
                            {
                                fs.push(fi);
                            }
                        }
                        // a bound reversed runs its edges in the other order; one that names an edge the model has
                        // not is not read
                        let read = uses.iter().all(|&(e, _)| e < m.edges.len());
                        let uses = if !read {
                            Vec::new()
                        } else if bd.orientation {
                            uses
                        } else {
                            uses.into_iter().rev().collect()
                        };
                        Lp { read, uses, vertex: None }
                    }
                    Loop::Vertex(v) => Lp { uses: Vec::new(), vertex: Some(*v), read: *v < m.vertices.len() },
                    Loop::Unread(_) => Lp { uses: Vec::new(), vertex: None, read: false },
                });
            }
            loops.push(lps);
        }
        // a straight edge whose faces are all flat is its two ends: on a plane it is straight in the parameters too,
        // and as far from the plane as its farther end
        let flat = |e: usize, c: &Curve| {
            matches!(c, Curve::Line { .. }) && edge_faces[e].iter().all(|&f: &usize| matches!(m.faces[f].surface, Surface::Plane { .. }))
        };
        let pts: Vec<Vec<Pt>> = m
            .edges
            .iter()
            .zip(&curves)
            .enumerate()
            .map(|(e, (edge, c))| run(m, edge, c).map(|r| trace(c, &r, 0.25 * tol, if flat(e, c) { 1 } else { SAMPLES })).unwrap_or_default())
            .collect();
        let len = pts.iter().map(|ps| ps.windows(2).filter(|w| !w[1].joint).map(|w| norm(sub(w[1].p, w[0].p))).sum()).collect();
        Ck {
            m,
            tol,
            round: 1e-10 * size,
            size,
            curves,
            pts,
            len,
            loops,
            edge_faces,
            vertex_edges,
            out: Vec::new(),
            unjudged: Vec::new(),
            corner: None,
            pairs: 0,
            judged: Vec::new(),
        }
    }

    /// An edge's middle point (its start vertex where it has no points).
    fn middle(&self, e: usize) -> V3 {
        let ps = &self.pts[e];
        ps.get(ps.len() / 2).map(|q| q.p).or_else(|| self.m.edges.get(e).and_then(|x| self.m.vertices.get(x.start).copied())).unwrap_or([0.0; 3])
    }

    fn body(&mut self, bi: usize) {
        let m = self.m;
        let Some(body) = m.bodies.get(bi) else { return };
        let id = body.record;
        let mut faces: Vec<usize> = Vec::new();
        let mut seen = vec![false; m.faces.len()];
        for sh in &body.shells {
            // edges not used once each way in their shell
            let mut uses: BTreeMap<usize, (u32, u32)> = BTreeMap::new();
            for &(fi, turned) in &sh.faces {
                if fi >= m.faces.len() {
                    continue;
                }
                if !std::mem::replace(&mut seen[fi], true) {
                    faces.push(fi);
                }
                for lp in &self.loops[fi] {
                    for &(e, fwd) in &lp.uses {
                        let u = uses.entry(e).or_default();
                        if fwd != turned {
                            u.0 += 1;
                        } else {
                            u.1 += 1;
                        }
                    }
                }
            }
            for (e, u) in uses {
                if u != (1, 1)
                    && let Some(edge) = m.edges.get(e)
                {
                    let note = format!("its length; used {} times one way and {} the other", u.0, u.1);
                    self.out.push(defect(DefectKind::EdgeUse, id, "edge", edge.record, None, String::new(), self.middle(e), self.len[e], note));
                }
            }
        }
        if body.sheet {
            return;
        }
        let mut edges: Vec<usize> =
            faces.iter().flat_map(|&f| self.loops[f].iter().flat_map(|lp| lp.uses.iter().map(|u| u.0))).filter(|&e| e < m.edges.len()).collect();
        edges.sort_unstable();
        edges.dedup();
        let mut verts: Vec<usize> = edges.iter().flat_map(|&e| [m.edges[e].start, m.edges[e].end]).filter(|&v| v < m.vertices.len()).collect();
        for &f in &faces {
            verts.extend(self.loops[f].iter().filter_map(|lp| lp.vertex).filter(|&v| v < m.vertices.len()));
        }
        verts.sort_unstable();
        verts.dedup();

        let mut charts: HashMap<usize, Chart> = HashMap::new();
        for &f in &faces {
            let across = self.cone(id, f);
            if let Some(ch) = self.face(id, f, across) {
                charts.insert(f, ch);
            }
        }
        let gaps = self.corners(id, &verts);
        self.coincide(id, &verts);
        self.edges(id, &edges, &gaps);
        self.overlaps(id, &faces);
        self.jumps(id, &faces);
        self.meetings(id, &faces, &edges, &charts, &gaps);
        if m.bodies.len() > 1 {
            self.judged.push(Judged { id, faces, edges, charts });
        }
    }

    // ---- loops ----

    /// A cone's face must lie on one side of its apex, the side its placement names (where its radius grows along
    /// its axis from the radius given); whether it does not. The apex is a point, not a distance: a boundary any way
    /// past it (more than the coordinates' rounding) is on the other side, however near.
    fn cone(&mut self, body: u64, fi: usize) -> bool {
        let f = &self.m.faces[fi];
        let (Surface::Cone { frame, .. }, Some(q)) = (&f.surface, apex(&f.surface)) else { return false };
        let (mut lo, mut hi) = ((0.0f64, q), (0.0f64, q));
        for lp in &self.loops[fi] {
            for &(e, _) in &lp.uses {
                for pt in &self.pts[e] {
                    let t = dot(sub(pt.p, q), frame.axis);
                    if t < lo.0 {
                        lo = (t, pt.p);
                    }
                    if t > hi.0 {
                        hi = (t, pt.p);
                    }
                }
            }
        }
        if lo.0 < -self.round && hi.0 > self.round {
            // how far the lesser part reaches past the apex
            let (t, p) = if -lo.0 < hi.0 { (-lo.0, lo.1) } else { hi };
            let note = format!("how far past its apex; it reaches {:.3e} mm one way and {:.3e} mm the other", hi.0, -lo.0);
            self.out.push(defect(DefectKind::ConeApex, body, "face", f.record, None, "cone".into(), p, t, note));
            true
        } else if lo.0 < -self.round {
            let note = "how far behind its apex; all of it on the side its placement does not name".to_string();
            self.out.push(defect(DefectKind::ConeApex, body, "face", f.record, None, "cone".into(), lo.1, -lo.0, note));
            true
        } else {
            false
        }
    }

    /// A face's loops in its surface's parameters, judged: those that wind round with no partner, those that run
    /// against the face. The chart is returned where the loops bound a region (so a point can be asked for).
    fn face(&mut self, body: u64, fi: usize, across: bool) -> Option<Chart> {
        let f = &self.m.faces[fi];
        let kind = f.surface.type_name();
        if self.loops[fi].iter().any(|lp| !lp.read || lp.uses.iter().any(|&(e, _)| self.pts[e].len() < 2)) {
            self.unjudged.push((f.record, "a loop or an edge of it not read".into()));
            return None;
        }
        // each loop's points in space, run with the face on their left, and the edge of each step
        let mut rings: Vec<(usize, Vec<V3>, Vec<usize>)> = Vec::new();
        for (li, lp) in self.loops[fi].iter().enumerate() {
            if lp.uses.is_empty() {
                continue;
            }
            let (mut ps, mut es) = (Vec::new(), Vec::new());
            for &(e, fwd) in &lp.uses {
                let pts = &self.pts[e];
                let n = pts.len() - 1;
                for k in 0..n {
                    ps.push(pts[if fwd { k } else { n - k }].p);
                    es.push(e);
                }
            }
            if !f.same_sense {
                // turned round: step i then runs from old point n-1-i to old n-2-i, the old step n-2-i (the last, the old last)
                let n = ps.len();
                ps.reverse();
                es = (0..n).map(|i| es[(2 * n - 2 - i) % n]).collect();
            }
            rings.push((li, ps, es));
        }
        let all: Vec<V3> = rings.iter().flat_map(|r| r.1.iter().copied()).collect();
        let Some(map) = Map::of(&f.surface, &all, self.tol) else {
            // a cone's face across its apex is a defect of its own (`cone`)
            if !(matches!(f.surface, Surface::Cone { .. }) && apex(&f.surface).is_some()) {
                self.unjudged.push((f.record, format!("no chart of its {kind}")));
            }
            return None;
        };
        let per = map.periodic();
        let near = self.tol.max(self.round);
        // a sphere's own turns round its axis (its chart here has none)
        let globe = match &f.surface {
            Surface::Sphere { frame, .. } => {
                Some(Map::Globe { c: frame.origin, a: frame.axis, x: frame.ref_dir, y: cross(frame.axis, frame.ref_dir) })
            }
            _ => None,
        };
        let poles = poles(&f.surface);
        let mut round = 0;
        let mut polys = Vec::new();
        for (li, ps, es) in rings {
            // beside a pole of the surface: a stretch of the loop within the tolerance of it, not on it to the
            // coordinates' rounding, that the loop comes to and leaves at angles a quarter turn or more apart (a
            // cone's face across its apex is said already)
            let own = globe.as_ref().unwrap_or(&map);
            let n = ps.len();
            let by = |q: V3| poles.iter().map(|&pole| norm(sub(q, pole))).fold(f64::INFINITY, f64::min);
            let mut k = 0;
            while !across && k < n {
                if by(ps[k]) > near || by(ps[(k + n - 1) % n]) <= near {
                    k += 1;
                    continue;
                }
                // the stretch from k on, the points before and after it, and its point nearest the pole
                let mut end = k;
                while end - k < n && by(ps[(end + 1) % n]) <= near {
                    end += 1;
                }
                let (before, after) = (own.uv(ps[(k + n - 1) % n], near).0, own.uv(ps[(end + 1) % n], near).0);
                let nearest = (k..=end).map(|i| (by(ps[i % n]), ps[i % n])).min_by(|a, b| a.0.total_cmp(&b.0));
                if let (Some(u0), Some(u1), Some((d, q))) = (before, after, nearest)
                    && d > self.round
                    && wrap(u1 - u0).abs() >= 0.25 * TAU * (1.0 - 1e-9)
                {
                    let note = format!(
                        "how far from the pole; loop {} of {} comes to it and leaves {:.0} degrees apart",
                        li + 1,
                        self.loops[fi].len(),
                        wrap(u1 - u0).abs().to_degrees()
                    );
                    self.out.push(defect(DefectKind::LoopOnPole, body, "face", f.record, None, kind.clone(), q, d, note));
                }
                k = end + 1;
            }
            let Some((pts, space, edge, wind)) = lift(&map, &ps, &es, near) else {
                self.unjudged.push((f.record, format!("loop {} of {} lies on a pole of its {kind}", li + 1, self.loops[fi].len())));
                return None;
            };
            if globe.as_ref().and_then(|g| lift(g, &ps, &es, near)).is_some_and(|x| x.3[0] != 0) {
                round += 1;
            }
            let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
            for q in &pts {
                lo = [lo[0].min(q[0]), lo[1].min(q[1])];
                hi = [hi[0].max(q[0]), hi[1].max(q[1])];
            }
            polys.push(Poly { bound: li, pts, space, edge, wind, at: ps[0], extent: extent(&ps), lo, hi });
        }
        // the turns round the surface: a loop winding round with no partner winding back bounds nothing; a cone's
        // loop winding round its apex has the apex for a partner where a vertex loop gives it
        let mut total = [0i32; 2];
        for p in &polys {
            total = [total[0] + p.wind[0], total[1] + p.wind[1]];
        }
        let winding = polys.iter().filter(|p| p.wind != [0, 0]).count();
        let pole = matches!(map, Map::Cone { .. }) && self.loops[fi].iter().any(|lp| lp.vertex.is_some());
        let open = total != [0, 0] && !(pole && total[0].abs() == 1 && total[1] == 0);
        let many = polys.iter().any(|p| p.wind[0].abs() > 1 || p.wind[1].abs() > 1);
        if open || many {
            for p in polys.iter().filter(|p| p.wind != [0, 0]) {
                let note = format!(
                    "its length; loop {} of {} winds {} round the axis{}, with no partner winding back",
                    p.bound + 1,
                    self.loops[fi].len(),
                    turns(p.wind[0]),
                    if per[1] { format!(" and {} round the tube", turns(p.wind[1])) } else { String::new() }
                );
                self.out.push(defect(DefectKind::LoopOpen, body, "face", f.record, None, kind.clone(), p.at, p.extent, note));
            }
        } else if winding > 0 {
            let p = polys.iter().find(|p| p.wind != [0, 0])?;
            let note = format!("the loop's length; {winding} of its {} loops wind round it", self.loops[fi].len());
            self.out.push(defect(DefectKind::Unseamed, body, "face", f.record, None, kind.clone(), p.at, p.extent, note));
        }
        // a sphere's zone or cap without a seam is noted
        if round > 0
            && let Some(p) = polys.first()
        {
            let note = format!("the loop's length; {round} of its {} loops wind round its axis", self.loops[fi].len());
            self.out.push(defect(DefectKind::Unseamed, body, "face", f.record, None, kind.clone(), p.at, p.extent, note));
        }
        if (open && !matches!(map, Map::Cone { .. })) || many {
            return None;
        }
        let mut ch = Chart { map, per, polys, inside: None };
        let (wrong, thin) = ch.judge(self.tol);
        for (i, width) in thin {
            let p = &ch.polys[i];
            let note = format!("its mean width; loop {} of {}, {:.3e} mm long", p.bound + 1, self.loops[fi].len(), p.extent);
            self.out.push(defect(DefectKind::LoopThin, body, "face", f.record, None, kind.clone(), p.at, width, note));
        }
        for &i in &wrong {
            let p = &ch.polys[i];
            let note = format!("its length; loop {} of {}: the face lies on its right", p.bound + 1, self.loops[fi].len());
            self.out.push(defect(DefectKind::LoopDirection, body, "face", f.record, None, kind.clone(), p.at, p.extent, note));
        }
        ch.inside.is_some().then_some(ch)
    }

    // ---- vertices ----

    /// Each vertex against its edges' curves and the surfaces that meet at it: its gap (the farthest of them), a
    /// defect where a surface is past the tolerance, and one where the surfaces have no common point near it.
    fn corners(&mut self, body: u64, verts: &[usize]) -> Vec<f64> {
        let m = self.m;
        let mut gaps = vec![0.0f64; m.vertices.len()];
        for &v in verts {
            let p = m.vertices[v];
            let mut gap = 0.0f64;
            let mut faces: Vec<usize> = Vec::new();
            for &e in &self.vertex_edges[v] {
                if let Some((q, _)) = param(&self.curves[e], p).and_then(|t| at(&self.curves[e], t)) {
                    gap = gap.max(norm(sub(p, q)));
                }
                for &f in &self.edge_faces[e] {
                    if !faces.contains(&f) {
                        faces.push(f);
                    }
                }
            }
            let mut far: Option<(f64, usize)> = None;
            let on: Vec<&Surface> = faces.iter().map(|&f| &m.faces[f].surface).filter(|s| off(s, p).is_some()).collect();
            for &f in &faces {
                if let Some((d, _)) = off(&m.faces[f].surface, p)
                    && far.is_none_or(|x| d.abs() > x.0)
                {
                    far = Some((d.abs(), f));
                }
            }
            if let Some((d, f)) = far {
                gap = gap.max(d);
                let face = &m.faces[f];
                if self.corner.is_none_or(|c| d > c.2) {
                    self.corner = Some((vrec(m, v), p, d, face.record));
                }
                if d > self.tol {
                    let note = format!("its distance from that face; {} faces meet at it", faces.len());
                    self.out.push(defect(
                        DefectKind::CornerOff,
                        body,
                        "vertex",
                        vrec(m, v),
                        Some(("face", face.record)),
                        face.surface.type_name(),
                        p,
                        d,
                        note,
                    ));
                }
            }
            // (a vertex on all of them is their common point)
            if on.len() >= 2 && far.is_some_and(|x| x.0 > self.tol) {
                let (q, left) = meet(&on, p);
                if left > self.tol {
                    let kinds: Vec<String> = on.iter().map(|s| s.type_name()).collect();
                    let note = format!(
                        "how far the nearest point to its {} surfaces stays from one; that point {:.3e} mm from the vertex",
                        on.len(),
                        norm(sub(q, p))
                    );
                    self.out.push(defect(DefectKind::CornerOpen, body, "vertex", vrec(m, v), None, kinds.join(", "), p, left, note));
                }
            }
            gaps[v] = gap;
        }
        gaps
    }

    /// Vertices within the tolerance of each other: found by a grid of cells the tolerance wide.
    fn coincide(&mut self, body: u64, verts: &[usize]) {
        let m = self.m;
        let h = self.tol;
        if !(h > 0.0) {
            return;
        }
        let cell = |p: V3| [(p[0] / h).floor() as i64, (p[1] / h).floor() as i64, (p[2] / h).floor() as i64];
        let mut grid: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
        for &v in verts {
            grid.entry(cell(m.vertices[v])).or_default().push(v);
        }
        for &v in verts {
            let p = m.vertices[v];
            let c = cell(p);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        let Some(others) = grid.get(&[c[0] + dx, c[1] + dy, c[2] + dz]) else { continue };
                        for &w in others {
                            let d = norm(sub(m.vertices[w], p));
                            if w > v && d <= h {
                                let joined = self.vertex_edges[v].iter().find(|&&e| self.vertex_edges[w].contains(&e));
                                let note = match joined {
                                    Some(&e) => format!("their distance; the ends of edge #{}, {:.3e} mm long", m.edges[e].record, self.len[e]),
                                    None => "their distance; no edge joins them".to_string(),
                                };
                                self.out.push(defect(
                                    DefectKind::VerticesCoincide,
                                    body,
                                    "vertex",
                                    vrec(m, v),
                                    Some(("vertex", vrec(m, w))),
                                    String::new(),
                                    p,
                                    d,
                                    note,
                                ));
                            }
                        }
                    }
                }
            }
        }
    }

    // ---- edges ----

    /// Each edge: a gap at its ends or along it too large for its length, a curve that turns back, two records on one
    /// curve, and (noted) faces tangent all along it.
    fn edges(&mut self, body: u64, edges: &[usize], gaps: &[f64]) {
        let m = self.m;
        let mut between: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
        let mut alongs: Vec<(usize, f64)> = Vec::with_capacity(edges.len());
        for &e in edges {
            let edge = &m.edges[e];
            let pts = &self.pts[e];
            if pts.len() < 2 {
                continue;
            }
            between.entry((edge.start.min(edge.end), edge.start.max(edge.end))).or_default().push(e);
            let len = self.len[e];
            // the gap along it: its points against its faces' surfaces; and the angle between two faces' normals
            let mut along = 0.0f64;
            let mut sine = 0.0f64;
            let mut rho = 0.0f64;
            let faces = self.edge_faces[e].clone();
            let two = match faces[..] {
                [a, b] => Some((&m.faces[a].surface, &m.faces[b].surface)),
                _ => None,
            };
            let mut far: Option<(usize, V3)> = None;
            for q in pts {
                for &f in &faces {
                    if let Some((d, _)) = off(&m.faces[f].surface, q.p)
                        && d.abs() > along
                    {
                        along = d.abs();
                        far = Some((f, q.p));
                    }
                }
                if let Some((sa, sb)) = two
                    && let (Some((_, na)), Some((_, nb))) = (off(sa, q.p), off(sb, q.p))
                {
                    sine = sine.max(norm(cross(na, nb)));
                    for s in [sa, sb] {
                        if let (Surface::Cone { frame, .. }, Some(o)) = (s, apex(s)) {
                            rho = rho.max(polar(q.p, o, frame.axis).0);
                        }
                    }
                }
            }
            if along > self.tol
                && let Some((f, p)) = far
            {
                let face = &m.faces[f];
                let note = format!("its distance from that face's surface; the edge is {len:.3e} mm long");
                self.out.push(defect(
                    DefectKind::EdgeOff,
                    body,
                    "edge",
                    edge.record,
                    Some(("face", face.record)),
                    format!("{} on {}", self.curves[e].type_name(), face.surface.type_name()),
                    p,
                    along,
                    note,
                ));
            }
            alongs.push((e, along));
            // turning back: its direction at two neighbouring points more than a right angle apart
            if matches!(self.curves[e], Curve::BSpline(_) | Curve::Polyline(_))
                && let Some(w) = pts.windows(2).find(|w| dot(w[0].d, w[1].d) < 0.0)
            {
                let note = "its length; its direction reverses here".to_string();
                self.out.push(defect(DefectKind::EdgeTurnsBack, body, "edge", edge.record, None, self.curves[e].type_name(), w[1].p, len, note));
            }
            // tangent all along: the two surfaces' normals within the angle the tolerance hides, sqrt(2 tol / r)
            // across a surface curving with radius r (there it lifts off its tangent by the tolerance); between two
            // flat ones, the angle that parts them by the tolerance across the whole model
            if let Some((sa, sb)) = two {
                let r = [bend(sa, rho), bend(sb, rho)].into_iter().flatten().fold(f64::INFINITY, f64::min);
                let hidden = if r.is_finite() && r > 0.0 { (2.0 * self.tol / r).sqrt() } else { self.tol / self.size.max(self.tol) };
                if sine <= hidden.min(1.0) {
                    let kinds = format!("{}, {}", sa.type_name(), sb.type_name());
                    let note = format!("its length; its faces' normals within {sine:.2e} rad all along it");
                    self.out.push(defect(DefectKind::TangentEdge, body, "edge", edge.record, None, kinds, self.middle(e), len, note));
                }
            }
        }
        // a gap too large for an edge: at a vertex the gap is its own (from its edges' curves and its faces) and that
        // of every edge ending there (from its faces, anywhere along it: where the edge may be off its face, so may
        // its end be); each edge is held against the gaps of its two ends and its own
        let mut reach: Vec<(f64, Option<usize>)> = gaps.iter().map(|&g| (g, None)).collect();
        for &(e, along) in &alongs {
            for v in [m.edges[e].start, m.edges[e].end] {
                if let Some(r) = reach.get_mut(v)
                    && along > r.0
                {
                    *r = (along, Some(e));
                }
            }
        }
        for &(e, along) in &alongs {
            let (edge, len) = (&m.edges[e], self.len[e]);
            let (gs, ge) = (reach.get(edge.start).copied().unwrap_or((0.0, None)), reach.get(edge.end).copied().unwrap_or((0.0, None)));
            let gap = along.max(gs.0).max(ge.0);
            if !(gap > self.round && GAP_MARGIN * gap > GAP_SHARE * len) {
                continue;
            }
            let (v, from) = if gs.0 >= ge.0 { (edge.start, gs.1) } else { (edge.end, ge.1) };
            let (other, p, of) = if along >= gs.0 && along >= ge.0 {
                (None, self.middle(e), "of the edge from its faces".to_string())
            } else {
                let of = match from {
                    Some(x) => format!("at that vertex, where edge #{} ends, that far from its faces", m.edges[x].record),
                    None => "of that vertex from its edges and faces".to_string(),
                };
                (Some(("vertex", vrec(m, v))), m.vertices[v], of)
            };
            let note = format!("the gap {of}; the edge is {len:.3e} mm long");
            self.out.push(defect(DefectKind::GapPastEdge, body, "edge", edge.record, other, String::new(), p, gap, note));
        }
        // two records between the same two vertices on one curve, whose faces do not pair off round it
        let mut groups: Vec<&Vec<usize>> = between.values().filter(|g| g.len() > 1).collect();
        groups.sort();
        for g in groups {
            for (i, &a) in g.iter().enumerate() {
                for &b in &g[i + 1..] {
                    if let Some(apart) = self.same_curve(a, b)
                        && let Some(why) = self.unpaired(a, b)
                    {
                        let note = format!("its length; the two lie within {apart:.3e} mm of each other: {why}");
                        let p = self.middle(a);
                        self.out.push(defect(
                            DefectKind::EdgeDoubled,
                            body,
                            "edge",
                            m.edges[a].record,
                            Some(("edge", m.edges[b].record)),
                            String::new(),
                            p,
                            self.len[a],
                            note,
                        ));
                    }
                }
            }
        }
    }

    /// Two edges of one face that run along each other: the shorter, at points evenly along it, within the tolerance
    /// of the other for its larger part. Told of the face, by the shorter edge.
    fn overlaps(&mut self, body: u64, faces: &[usize]) {
        let m = self.m;
        for &fi in faces {
            let mut es: Vec<usize> = self.loops[fi].iter().flat_map(|lp| lp.uses.iter().map(|u| u.0)).filter(|&e| self.pts[e].len() >= 2).collect();
            es.sort_unstable();
            es.dedup();
            // by their boxes, a sweep along x
            let mut boxed: Vec<(V3, V3, usize)> = es
                .iter()
                .map(|&e| {
                    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
                    for q in &self.pts[e] {
                        for k in 0..3 {
                            lo[k] = lo[k].min(q.p[k] - self.tol);
                            hi[k] = hi[k].max(q.p[k] + self.tol);
                        }
                    }
                    (lo, hi, e)
                })
                .collect();
            boxed.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]).then(a.2.cmp(&b.2)));
            for (i, a) in boxed.iter().enumerate() {
                for b in boxed[i + 1..].iter().take_while(|b| b.0[0] <= a.1[0]) {
                    if (1..3).any(|k| b.0[k] > a.1[k] || a.0[k] > b.1[k]) {
                        continue;
                    }
                    let (short, long) = if self.len[a.2] <= self.len[b.2] { (a.2, b.2) } else { (b.2, a.2) };
                    let Some((run, p)) = self.along(short, long) else { continue };
                    let f = &m.faces[fi];
                    let note = format!(
                        "how much of that edge, {:.3e} mm long, lies within the tolerance of edge #{}",
                        self.len[short], m.edges[long].record
                    );
                    self.out.push(defect(
                        DefectKind::EdgesOverlap,
                        body,
                        "face",
                        f.record,
                        Some(("edge", m.edges[short].record)),
                        f.surface.type_name(),
                        p,
                        run,
                        note,
                    ));
                }
            }
        }
    }

    /// How much of the edge `a` lies within the tolerance of the edge `b`, and a point in the middle of that, where it
    /// is enough for the two to run along each other.
    fn along(&self, a: usize, b: usize) -> Option<(f64, V3)> {
        let len = self.len[a];
        if !(len > ALONG_LEAST * self.tol) {
            return None;
        }
        let far = |p: V3| {
            let steps = self.pts[b].windows(2).filter(|w| !w[1].joint).map(|w| {
                let (d, q) = (sub(w[1].p, w[0].p), sub(p, w[0].p));
                let l2 = dot(d, d);
                norm(sub(q, scale(d, if l2 > 0.0 { (dot(q, d) / l2).clamp(0.0, 1.0) } else { 0.0 })))
            });
            steps.fold(f64::INFINITY, f64::min)
        };
        // the middles of ALONG equal pieces of it
        let mut near: Vec<V3> = Vec::new();
        let (mut gone, mut k) = (0.0, 0usize);
        for w in self.pts[a].windows(2).filter(|w| !w[1].joint) {
            let step = norm(sub(w[1].p, w[0].p));
            while k < ALONG && (k as f64 + 0.5) * len / ALONG as f64 <= gone + step {
                let t = if step > 0.0 { ((k as f64 + 0.5) * len / ALONG as f64 - gone) / step } else { 0.0 };
                let p = add(w[0].p, scale(sub(w[1].p, w[0].p), t));
                if far(p) <= self.tol {
                    near.push(p);
                }
                k += 1;
            }
            gone += step;
        }
        let run = len * near.len() as f64 / ALONG as f64;
        (near.len() as f64 >= ALONG_SHARE * ALONG as f64 && run > ALONG_LEAST * self.tol).then(|| near.get(near.len() / 2).map(|&p| (run, p)))?
    }

    /// Edges that cannot be followed on the surface of a face they bound: between two points of the edge however near
    /// each other, the surface halfway between their feet (in its parameters) lies off the edge by more than the
    /// tolerance. On one sheet it comes to the edge as the two points do; where the feet lie on two sheets it does not.
    fn jumps(&mut self, body: u64, faces: &[usize]) {
        let m = self.m;
        for &fi in faces {
            let f = &m.faces[fi];
            let Some(feet) = Feet::of(&f.surface, self.tol) else { continue };
            let mut es: Vec<usize> = self.loops[fi].iter().flat_map(|lp| lp.uses.iter().map(|u| u.0)).filter(|&e| self.pts[e].len() >= 2).collect();
            es.sort_unstable();
            es.dedup();
            for e in es {
                let Some((d, p, n)) = self.jump(e, &feet) else { continue };
                let note = format!(
                    "how far the surface between the two feet lies from the edge; {n} {} along the edge, {:.3e} mm long",
                    if n == 1 { "jump" } else { "jumps" },
                    self.len[e]
                );
                self.out.push(defect(
                    DefectKind::EdgeJumps,
                    body,
                    "face",
                    f.record,
                    Some(("edge", m.edges[e].record)),
                    f.surface.type_name(),
                    p,
                    d,
                    note,
                ));
            }
        }
    }

    /// The largest jump of the edge's feet on a surface, where it is, and how many there are; None for none.
    fn jump(&self, e: usize, feet: &Feet) -> Option<(f64, V3, usize)> {
        let (pts, c) = (&self.pts[e], &self.curves[e]);
        let every = pts.len().div_ceil(FEET).max(1);
        let mut found: Option<(f64, V3, usize)> = None;
        let mut last: Option<(f64, [f64; 2])> = None;
        for (k, q) in pts.iter().enumerate() {
            let ends = q.joint || k + 1 == pts.len() || pts[k + 1].joint;
            if !ends && k % every != 0 {
                continue;
            }
            let Some(uv) = feet.foot(q.p) else {
                last = None;
                continue;
            };
            if let Some((t, was)) = last.filter(|_| !q.joint) {
                let (mut a, mut b) = ((t, was), (q.t, uv));
                for left in (0..HALVINGS).rev() {
                    let mid = 0.5 * (a.0 + b.0);
                    let (Some((p, _)), Some(s)) = (at(c, mid), feet.between(a.1, b.1)) else { break };
                    let off = norm(sub(s, p));
                    if off <= self.tol {
                        break;
                    }
                    if left == 0 {
                        let n = found.map_or(0, |x| x.2) + 1;
                        found = Some(found.filter(|x| x.0 >= off).map_or((off, p, n), |x| (x.0, x.1, n)));
                        break;
                    }
                    // the half whose own middle lies farther off
                    let Some(at_mid) = feet.foot(p) else { break };
                    let off_by = |x: (f64, [f64; 2]), y: (f64, [f64; 2])| match (at(c, 0.5 * (x.0 + y.0)), feet.between(x.1, y.1)) {
                        (Some((p, _)), Some(s)) => norm(sub(s, p)),
                        _ => 0.0,
                    };
                    let m = (mid, at_mid);
                    if off_by(a, m) >= off_by(m, b) { b = m } else { a = m }
                }
            }
            last = Some((q.t, uv));
        }
        found
    }

    /// Why the faces round one edge given as two records do not pair off, where they do not. Each face leaves the
    /// edge in a direction and has the solid on one side; taken in turn round the edge, the solid must lie between
    /// every other two (as where two solids meet along an edge), and no two may leave it the same way.
    fn unpaired(&self, a: usize, b: usize) -> Option<String> {
        let m = self.m;
        let mid = *self.pts[a].get(self.pts[a].len() / 2)?;
        let t = normalize(mid.d);
        let near = self.pts[b].iter().min_by(|p, q| norm(sub(p.p, mid.p)).total_cmp(&norm(sub(q.p, mid.p))))?;
        let against = dot(near.d, t) < 0.0;
        let (x, len) = (perp(t), self.len[a]);
        let y = cross(t, x);
        // (the angle it leaves at, whether the solid follows it round the edge, the direction it leaves in)
        let mut round: Vec<(f64, bool, V3)> = Vec::new();
        for (e, turned) in [(a, false), (b, against)] {
            for &f in &self.edge_faces[e] {
                let face = &m.faces[f];
                // (on a torus whose tube reaches its axis the side is not the surface's own)
                let spindle = matches!(face.surface, Surface::Torus { major, minor, .. } if major <= minor);
                let Some((_, n)) = off(&face.surface, mid.p).filter(|_| !spindle) else {
                    return Some("its faces are not all on surfaces their sides can be told on".into());
                };
                let n = if face.same_sense { n } else { scale(n, -1.0) };
                for &(used, fwd) in self.loops[f].iter().flat_map(|lp| &lp.uses) {
                    if used != e {
                        continue;
                    }
                    // the loop runs with its face on its left
                    let into = normalize(cross(n, if fwd != turned { t } else { scale(t, -1.0) }));
                    round.push((dot(into, y).atan2(dot(into, x)), dot(n, cross(t, into)) < 0.0, into));
                }
            }
        }
        if round.len() < 3 {
            return None;
        }
        round.sort_by(|p, q| p.0.total_cmp(&q.0));
        for i in 0..round.len() {
            let (p, q) = (round[i], round[(i + 1) % round.len()]);
            if dot(p.2, q.2) > 0.0 && norm(cross(p.2, q.2)) * len <= self.tol {
                return Some(format!("{} faces meet along it, two of them leaving it the same way", round.len()));
            }
            if p.1 == q.1 {
                return Some(format!("{} faces meet along it, the solid on both sides of one", round.len()));
            }
        }
        None
    }

    /// How far apart two edges between the same vertices lie, where that is within the tolerance all along: every
    /// point of each within it of the other's curve, and the middle of each beside the other's own stretch of that
    /// curve (two arcs of one circle between the same ends are not one edge).
    fn same_curve(&self, a: usize, b: usize) -> Option<f64> {
        let mut apart = 0.0f64;
        for (x, y) in [(a, b), (b, a)] {
            for q in &self.pts[x] {
                let (near, _) = param(&self.curves[y], q.p).and_then(|t| at(&self.curves[y], t))?;
                apart = apart.max(norm(sub(q.p, near)));
                if apart > self.tol {
                    return None;
                }
            }
            // the other's stretch as a polygon through its points sags from its curve by at most 3% of a step
            let mid = self.middle(x);
            let ps = &self.pts[y];
            let step = ps.windows(2).map(|w| norm(sub(w[1].p, w[0].p))).fold(0.0, f64::max);
            let near = ps.windows(2).map(|w| segment_distance(mid, w[0].p, w[1].p)).fold(f64::INFINITY, f64::min);
            if near > self.tol + 0.03 * step {
                return None;
            }
        }
        Some(apart)
    }

    // ---- faces that meet where they share no edge ----

    /// Each edge against each face near it that it does not bound: where it crosses the face's surface, or comes
    /// within the tolerance of it, inside the face. Near means the edge's box meets the face's (found in a tree of
    /// the edges' boxes), then the edge's own ball reaches the surface: the cost grows with what lies near each
    /// other, not with all pairs. An edge and a face that share a vertex meet there, and along the stretch from it
    /// that stays on the surface.
    fn meetings(&mut self, body: u64, faces: &[usize], edges: &[usize], charts: &HashMap<usize, Chart>, gaps: &[f64]) {
        let m = self.m;
        let boxes: Vec<(V3, V3)> = edges
            .iter()
            .map(|&e| {
                let mut b = Bbox::default();
                for q in &self.pts[e] {
                    b.add(q.p);
                }
                b.get().unwrap_or(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]))
            })
            .collect();
        let tree = Tree::new(&boxes);
        let mut found: BTreeMap<(usize, usize), (f64, V3, usize)> = BTreeMap::new();
        let mut near = Vec::new();
        for &fi in faces {
            let f = &m.faces[fi];
            let Some(ch) = charts.get(&fi) else { continue };
            if off(&f.surface, [0.0; 3]).is_none() {
                continue;
            }
            let Some(((lo, hi), own)) = self.reach(fi) else { continue };
            let mut corners: Vec<usize> = own.iter().flat_map(|&e| [m.edges[e].start, m.edges[e].end]).collect();
            corners.sort_unstable();
            corners.dedup();
            near.clear();
            tree.query(lo, hi, &mut near);
            for &k in &near {
                let (e, (elo, ehi)) = (edges[k], boxes[k]);
                if (0..3).any(|c| elo[c] > hi[c] || ehi[c] < lo[c]) || own.binary_search(&e).is_ok() {
                    continue;
                }
                // the edge's ball clear of the surface
                let (centre, radius) = (scale(add(elo, ehi), 0.5), 0.5 * norm(sub(ehi, elo)));
                if off(&f.surface, centre).is_none_or(|(d, _)| d.abs() > radius + self.tol) {
                    continue;
                }
                self.pairs += 1;
                let edge = &m.edges[e];
                let reach = |v: usize| corners.binary_search(&v).is_ok().then(|| self.tol + gaps.get(v).copied().unwrap_or(0.0));
                let Some((depth, p)) = self.meets(e, &f.surface, ch, reach(edge.start), reach(edge.end)) else { continue };
                // each of the edge's faces that shares no edge with this face passes through it (where all do, the
                // first)
                let shares = |a: usize| self.loops[a].iter().any(|lp| lp.uses.iter().any(|u| own.binary_search(&u.0).is_ok()));
                let mut with: Vec<usize> = self.edge_faces[e].iter().copied().filter(|&a| !shares(a)).collect();
                if with.is_empty() {
                    with.extend(self.edge_faces[e].first());
                }
                for a in with {
                    let key = (a.min(fi), a.max(fi));
                    if found.get(&key).is_none_or(|x| depth > x.0) {
                        found.insert(key, (depth, p, e));
                    }
                }
            }
        }
        for ((a, b), (depth, p, e)) in found {
            let (fa, fb) = (&m.faces[a], &m.faces[b]);
            let kind = if depth > self.tol { DefectKind::FacesCross } else { DefectKind::FacesTouch };
            let kinds = format!("{}, {}", fa.surface.type_name(), fb.surface.type_name());
            let note = format!("how far edge #{} passes through the other face's surface", m.edges[e].record);
            self.out.push(defect(kind, body, "face", fa.record, Some(("face", fb.record)), kinds, p, depth, note));
        }
    }

    /// A face's box, wider by the tolerance, and its own edges in order: the box is its edges' (a face on a plane,
    /// cylinder or cone lies within its boundary's box), a sphere's or torus's whole.
    fn reach(&self, fi: usize) -> Option<((V3, V3), Vec<usize>)> {
        let mut bb = Bbox::default();
        let mut own: Vec<usize> = Vec::new();
        for lp in &self.loops[fi] {
            for &(e, _) in &lp.uses {
                own.push(e);
                for q in &self.pts[e] {
                    bb.add(q.p);
                }
            }
        }
        own.sort_unstable();
        own.dedup();
        match &self.m.faces[fi].surface {
            Surface::Sphere { frame, radius } => {
                bb.add(add(frame.origin, [radius.abs(); 3]));
                bb.add(sub(frame.origin, [radius.abs(); 3]));
            }
            Surface::Torus { frame, major, minor } => {
                let r = major.abs() + minor.abs();
                bb.add(add(frame.origin, [r; 3]));
                bb.add(sub(frame.origin, [r; 3]));
            }
            _ => {}
        }
        let (lo, hi) = bb.get()?;
        Some(((sub(lo, [self.tol; 3]), add(hi, [self.tol; 3])), own))
    }

    /// How far `p` is from the edges `own` (a face's outline), at least. An edge followed through sampled points is a
    /// polygon that sags from its curve by at most 3% of a step, so `p` may be that much nearer the edge than the
    /// polygon, but never nearer than it is to the edge's whole curve.
    fn rim(&self, own: &[usize], p: V3) -> f64 {
        let mut least = f64::INFINITY;
        for &e in own {
            let ps = &self.pts[e];
            let sag = if ps.len() > 2 { 0.03 } else { 0.0 };
            let polygon = ps.windows(2).map(|w| segment_distance(p, w[0].p, w[1].p) - sag * norm(sub(w[1].p, w[0].p))).fold(f64::INFINITY, f64::min);
            let curve = param(&self.curves[e], p).and_then(|t| at(&self.curves[e], t)).map_or(0.0, |(q, _)| norm(sub(p, q)));
            least = least.min(polygon.max(curve));
        }
        least
    }

    /// The bodies of a file of several set against each other: each edge of one body against each face of another
    /// near it (as `meetings` finds what is near), where it passes through the face, inside it, by more than the
    /// tolerance: there the two bodies hold the same space. Bodies that only touch (a face of one on a face of the
    /// other, an edge of one along the other's face, or through its outline: a rod in the hole it fills) pass
    /// through nothing and are not told. Noted, never a defect of
    /// the file: each body may be a sound solid.
    fn between(&mut self) {
        let judged = std::mem::take(&mut self.judged);
        if judged.len() < 2 {
            return;
        }
        let m = self.m;
        // every body's edges, each with its body (an edge two bodies name is the first's)
        let mut body_of = vec![usize::MAX; m.edges.len()];
        let mut edges: Vec<usize> = Vec::new();
        for (k, j) in judged.iter().enumerate() {
            for &e in &j.edges {
                if body_of[e] == usize::MAX {
                    body_of[e] = k;
                    edges.push(e);
                }
            }
        }
        let boxes: Vec<(V3, V3)> = edges
            .iter()
            .map(|&e| {
                let mut b = Bbox::default();
                for q in &self.pts[e] {
                    b.add(q.p);
                }
                b.get().unwrap_or(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]))
            })
            .collect();
        let tree = Tree::new(&boxes);
        let mut found: BTreeMap<(usize, usize), (f64, V3, usize)> = BTreeMap::new();
        let mut near = Vec::new();
        for (k, j) in judged.iter().enumerate() {
            for &fi in &j.faces {
                let f = &m.faces[fi];
                let Some(ch) = j.charts.get(&fi) else { continue };
                if off(&f.surface, [0.0; 3]).is_none() {
                    continue;
                }
                let Some(((lo, hi), own)) = self.reach(fi) else { continue };
                near.clear();
                tree.query(lo, hi, &mut near);
                for &n in &near {
                    let (e, (elo, ehi)) = (edges[n], boxes[n]);
                    if body_of[e] == k || (0..3).any(|c| elo[c] > hi[c] || ehi[c] < lo[c]) {
                        continue;
                    }
                    let (centre, radius) = (scale(add(elo, ehi), 0.5), 0.5 * norm(sub(ehi, elo)));
                    if off(&f.surface, centre).is_none_or(|(d, _)| d.abs() > radius + self.tol) {
                        continue;
                    }
                    self.pairs += 1;
                    let Some((depth, p)) = self.meets(e, &f.surface, ch, None, None) else { continue };
                    // through the face's own outline (a rod through a hole it fills, a beam through its cutout) the
                    // edge runs along the other body's side, not through its material
                    if !(depth > self.tol) || self.rim(&own, p) <= self.tol {
                        continue;
                    }
                    // the pair is the face and the edge's first face (one edge through a face is one crossing)
                    let Some(&a) = self.edge_faces[e].first() else { continue };
                    let key = (a.min(fi), a.max(fi));
                    if found.get(&key).is_none_or(|x| depth > x.0) {
                        found.insert(key, (depth, p, e));
                    }
                }
            }
        }
        let body_of_face = |fi: usize| judged.iter().find(|j| j.faces.contains(&fi)).map_or(0, |j| j.id);
        for ((a, b), (depth, p, e)) in found {
            let (fa, fb) = (&m.faces[a], &m.faces[b]);
            let kinds = format!("{}, {}", fa.surface.type_name(), fb.surface.type_name());
            let note = format!("how far edge #{} passes through the face of the other body, #{}", m.edges[e].record, body_of_face(b));
            self.out.push(defect(DefectKind::BodiesCross, body_of_face(a), "face", fa.record, Some(("face", fb.record)), kinds, p, depth, note));
        }
    }

    /// Where edge `e` meets a face it does not bound, and how deep: the deepest of its crossings of the face's
    /// surface inside the face (the lesser of how far it goes on each side of the crossing), or a point where it
    /// comes within the tolerance of the surface inside the face (depth 0). `from_start` and `from_end`: the edge
    /// starts or ends at a vertex of the face, on its surface within that distance; the stretch from there that
    /// stays so near is the vertex's own meeting.
    fn meets(&self, e: usize, s: &Surface, ch: &Chart, from_start: Option<f64>, from_end: Option<f64>) -> Option<(f64, V3)> {
        // a straight edge kept as its two ends is followed in steps against a surface that is not flat
        let (kept, finer);
        let pts: &[Pt] = match &self.pts[e][..] {
            [a, b] if !matches!(s, Surface::Plane { .. }) => {
                let at = |i: usize| i as f64 / SAMPLES as f64;
                finer = (0..=SAMPLES)
                    .map(|i| Pt { t: a.t + (b.t - a.t) * at(i), p: add(a.p, scale(sub(b.p, a.p), at(i))), d: a.d, joint: i == 0 })
                    .collect::<Vec<Pt>>();
                &finer
            }
            all => {
                kept = all;
                kept
            }
        };
        let d: Vec<f64> = pts.iter().map(|q| off(s, q.p).map_or(f64::NAN, |x| x.0)).collect();
        let (mut lo, mut hi) = (0, pts.len());
        if let Some(r) = from_start {
            while lo < hi && d[lo].abs() <= r {
                lo += 1;
            }
        }
        if let Some(r) = from_end {
            while hi > lo && d[hi - 1].abs() <= r {
                hi -= 1;
            }
        }
        let mut best: Option<(f64, V3)> = None;
        let mut take = |depth: f64, p: V3| {
            if ch.holds(p) == Some(true) && best.is_none_or(|b| depth > b.0) {
                best = Some((depth, p));
            }
        };
        // crossings: the surface's side changes from one point to the next that is off the surface (points on it
        // exactly lie between)
        let mut crossed = vec![false; pts.len()];
        let mut last: Option<usize> = None;
        for k in lo..hi {
            if pts[k].joint || d[k].is_nan() {
                last = None;
            }
            if !(d[k] != 0.0) {
                continue;
            }
            let Some(i) = last.replace(k) else { continue };
            if !(d[i] * d[k] < 0.0) {
                continue;
            }
            for c in &mut crossed[i..=k] {
                *c = true;
            }
            let (mut a, mut b) = (pts[i].t, pts[k].t);
            let mut p = pts[i].p;
            for _ in 0..60 {
                let mid = 0.5 * (a + b);
                let Some((q, _)) = at(&self.curves[e], mid) else { break };
                p = q;
                match off(s, q) {
                    Some((x, _)) if x != 0.0 && (x < 0.0) == (d[i] < 0.0) => a = mid,
                    Some((x, _)) if x != 0.0 => b = mid,
                    _ => break,
                }
                if mid == a && mid == b {
                    break;
                }
            }
            // how far it goes on each side, while it stays on that side
            let before = (0..=i).rev().take_while(|&j| d[j] * d[i] > 0.0).map(|j| d[j].abs()).fold(0.0, f64::max);
            let after = (k..pts.len()).take_while(|&j| d[j] * d[k] > 0.0).map(|j| d[j].abs()).fold(0.0, f64::max);
            take(before.min(after), p);
        }
        // touches: a stretch within the tolerance of the surface that does not cross it
        let mut i = lo;
        while i < hi {
            if !(d[i].abs() <= self.tol) {
                i += 1;
                continue;
            }
            let start = i;
            while i < hi && d[i].abs() <= self.tol {
                i += 1;
            }
            if (start..i).any(|k| crossed[k]) {
                continue;
            }
            let least = (start..i).min_by(|&x, &y| d[x].abs().total_cmp(&d[y].abs())).unwrap_or(start);
            for k in [start, least, i - 1] {
                take(0.0, pts[k].p);
            }
        }
        best
    }
}

/// A loop's length, through its points.
fn extent(ps: &[V3]) -> f64 {
    (0..ps.len()).map(|i| norm(sub(ps[(i + 1) % ps.len()], ps[i]))).sum()
}

fn turns(n: i32) -> String {
    match n {
        0 => "not".into(),
        1 | -1 => "once".into(),
        n => format!("{} times", n.abs()),
    }
}

/// The distance of q from the segment a b.
fn segment_distance(q: V3, a: V3, b: V3) -> f64 {
    let d = sub(b, a);
    let l2 = dot(d, d);
    let f = if l2 > 0.0 { (dot(sub(q, a), d) / l2).clamp(0.0, 1.0) } else { 0.0 };
    norm(sub(q, add(a, scale(d, f))))
}

/// The point nearest all the surfaces, from p: Gauss–Newton steps on the sum of their squared distances (damped: two
/// surfaces meet along a curve, tangent ones leave a direction free), and how far it stays from the farthest of them.
fn meet(on: &[&Surface], p: V3) -> (V3, f64) {
    let left = |x: V3| on.iter().filter_map(|s| off(s, x)).map(|d| d.0.abs()).fold(0.0, f64::max);
    let (mut x, mut best) = (p, left(p));
    for _ in 0..30 {
        let (mut a, mut b) = ([[0.0; 3]; 3], [0.0; 3]);
        for s in on {
            let Some((d, n)) = off(s, x) else { continue };
            for r in 0..3 {
                for c in 0..3 {
                    a[r][c] += n[r] * n[c];
                }
                b[r] -= n[r] * d;
            }
        }
        let damp = 1e-9 * (a[0][0] + a[1][1] + a[2][2]);
        for (k, row) in a.iter_mut().enumerate() {
            row[k] += damp;
        }
        let Some(step) = solve3(a, b) else { break };
        // halved until it brings the farthest surface nearer
        let mut f = 1.0;
        let mut moved = false;
        for _ in 0..20 {
            let y = add(x, scale(step, f));
            let l = left(y);
            if l < best {
                (x, best, moved) = (y, l, true);
                break;
            }
            f *= 0.5;
        }
        if !moved {
            break;
        }
    }
    (x, best)
}

// ---- a face's loops in its surface's parameters ----

/// A surface's parameters (u, v), their normal u × v the surface's own.
enum Map {
    Plane {
        o: V3,
        x: V3,
        y: V3,
    },
    /// u round the axis, v along it.
    Cylinder {
        o: V3,
        a: V3,
        x: V3,
        y: V3,
    },
    /// u round the axis, v the height from the apex along it, on the side the axis points to; on the other side
    /// (`far`) both negated (the same chart turned half round), so that v grows away from the apex on either.
    Cone {
        apex: V3,
        a: V3,
        x: V3,
        y: V3,
        far: bool,
    },
    /// The sphere seen from the point opposite z, onto the plane across z (stereographic: it keeps the sense of a
    /// loop seen from outside); z is chosen with that point far from the loops, so no loop comes near it.
    Sphere {
        c: V3,
        x: V3,
        y: V3,
        z: V3,
    },
    /// A sphere's own parameters: u round its axis, v the latitude.
    Globe {
        c: V3,
        a: V3,
        x: V3,
        y: V3,
    },
    /// u round the axis, v round the tube (a torus whose tube stays clear of its axis).
    Torus {
        c: V3,
        a: V3,
        x: V3,
        y: V3,
        major: f64,
    },
    /// A torus whose tube reaches its axis, one of its two parts: the outer one, between the two points where the
    /// tube meets the axis, or the inner one (`lemon`), the spindle between them. u round the axis, v round the
    /// tube's centre (for the inner part the one across the axis, so that v grows along the axis on both); each part
    /// is closed as a sphere is, those two points its poles.
    Spindle {
        c: V3,
        a: V3,
        x: V3,
        y: V3,
        major: f64,
        minor: f64,
        lemon: bool,
    },
}

/// Which part of a torus whose tube reaches its axis a point of it (as `polar` gives it) lies on: positive on the
/// inner one (the tube's radius from the tube's centre across the axis), negative on the outer one, nothing where
/// they meet on the axis.
fn spindle_part((rho, _, z): (f64, V3, f64), major: f64, minor: f64) -> f64 {
    ((rho - major).powi(2) + z * z - minor * minor).abs() - ((rho + major).powi(2) + z * z - minor * minor).abs()
}

impl Map {
    /// The chart of a face on the surface, its loops through `pts`; None for a surface with no chart here.
    fn of(s: &Surface, pts: &[V3], tol: f64) -> Option<Map> {
        match s {
            Surface::Plane { frame } => Some(Map::Plane { o: frame.origin, x: frame.ref_dir, y: cross(frame.axis, frame.ref_dir) }),
            Surface::Cylinder { frame, radius } if *radius > 0.0 => {
                Some(Map::Cylinder { o: frame.origin, a: frame.axis, x: frame.ref_dir, y: cross(frame.axis, frame.ref_dir) })
            }
            Surface::Cone { frame, .. } => {
                let q = apex(s)?;
                // the side most of the loops' points lie on (a face on both is a defect of its own)
                let (mut near, mut far) = (0usize, 0usize);
                for &p in pts {
                    let t = dot(sub(p, q), frame.axis);
                    if t > tol {
                        near += 1;
                    } else if t < -tol {
                        far += 1;
                    }
                }
                if near > 0 && far > 0 {
                    return None;
                }
                Some(Map::Cone { apex: q, a: frame.axis, x: frame.ref_dir, y: cross(frame.axis, frame.ref_dir), far: far > 0 })
            }
            Surface::Sphere { frame, radius } if *radius > 0.0 => {
                let mut best = ([0.0, 0.0, 1.0], -1.0);
                for z in directions() {
                    let pole = sub(frame.origin, scale(z, *radius));
                    let clear = pts.iter().map(|&p| norm(sub(p, pole))).fold(f64::INFINITY, f64::min);
                    if clear > best.1 {
                        best = (z, clear);
                    }
                }
                let x = perp(best.0);
                Some(Map::Sphere { c: frame.origin, x, y: cross(best.0, x), z: best.0 })
            }
            Surface::Torus { frame, major, minor } if *major > *minor && *minor > 0.0 => {
                Some(Map::Torus { c: frame.origin, a: frame.axis, x: frame.ref_dir, y: cross(frame.axis, frame.ref_dir), major: *major })
            }
            Surface::Torus { frame, major, minor } if *major >= 0.0 && *minor > 0.0 => {
                // the part the loops lie on
                let side = |p: V3| spindle_part(polar(p, frame.origin, frame.axis), *major, *minor);
                let clear = 1e-9 * (major + minor) * (major + minor);
                let lemon = pts.iter().any(|&p| side(p) > clear) && !pts.iter().any(|&p| side(p) < -clear);
                Some(Map::Spindle {
                    c: frame.origin,
                    a: frame.axis,
                    x: frame.ref_dir,
                    y: cross(frame.axis, frame.ref_dir),
                    major: *major,
                    minor: *minor,
                    lemon,
                })
            }
            _ => None,
        }
    }

    /// Which of u and v go round (by a whole turn).
    fn periodic(&self) -> [bool; 2] {
        match self {
            Map::Plane { .. } | Map::Sphere { .. } => [false, false],
            Map::Cylinder { .. } | Map::Cone { .. } | Map::Globe { .. } | Map::Spindle { .. } => [true, false],
            Map::Torus { .. } => [true, true],
        }
    }

    /// Whether the surface goes on without end (so a face on it is bounded: the far end is outside it).
    fn unbounded(&self) -> bool {
        matches!(self, Map::Plane { .. } | Map::Cylinder { .. } | Map::Cone { .. })
    }

    /// Whether p, a point of the surface, is on the part of it the chart is of: a cone's side of its apex, the outer
    /// or inner part of a torus whose tube reaches its axis.
    fn on(&self, p: V3) -> bool {
        match *self {
            Map::Cone { apex, a, far, .. } => (dot(sub(p, apex), a) < 0.0) == far,
            Map::Spindle { c, a, major, minor, lemon, .. } => (spindle_part(polar(p, c, a), major, minor) > 0.0) == lemon,
            _ => true,
        }
    }

    /// (u, v) of p; u is None at a pole, where it has no value: within `near` of a cone's apex or a globe's axis.
    fn uv(&self, p: V3, near: f64) -> (Option<f64>, f64) {
        match *self {
            Map::Plane { o, x, y } => (Some(dot(sub(p, o), x)), dot(sub(p, o), y)),
            Map::Cylinder { o, a, x, y } => {
                let d = sub(p, o);
                (Some(dot(d, y).atan2(dot(d, x))), dot(d, a))
            }
            Map::Cone { apex, a, x, y, far } => {
                let d = sub(p, apex);
                let (rx, ry, t) = (dot(d, x), dot(d, y), dot(d, a));
                let sg = if far { -1.0 } else { 1.0 };
                ((rx.hypot(ry) > near).then(|| sg * ry.atan2(rx)), sg * t)
            }
            Map::Sphere { c, x, y, z } => {
                let d = sub(p, c);
                let n = norm(d);
                let w = n + dot(d, z);
                if !(w > 1e-12 * n) {
                    return (None, 0.0);
                }
                (Some(dot(d, x) / w), dot(d, y) / w)
            }
            Map::Globe { c, a, x, y } => {
                let d = sub(p, c);
                let (rx, ry) = (dot(d, x), dot(d, y));
                let rho = rx.hypot(ry);
                ((rho > near).then(|| ry.atan2(rx)), dot(d, a).atan2(rho))
            }
            Map::Torus { c, a, x, y, major } => {
                let d = sub(p, c);
                let (rx, ry) = (dot(d, x), dot(d, y));
                (Some(ry.atan2(rx)), dot(d, a).atan2(rx.hypot(ry) - major))
            }
            Map::Spindle { c, a, x, y, major, lemon, .. } => {
                let d = sub(p, c);
                let (rx, ry) = (dot(d, x), dot(d, y));
                let rho = rx.hypot(ry);
                ((rho > near).then(|| ry.atan2(rx)), dot(d, a).atan2(if lemon { rho + major } else { rho - major }))
            }
        }
    }
}

/// A loop in a chart: its points in turn (the last joins the first, moved by the loop's turns), run with the face on
/// their left and unwrapped.
struct Poly {
    /// Which of the face's bounds it is.
    bound: usize,
    pts: Vec<[f64; 2]>,
    /// The same points in space.
    space: Vec<V3>,
    /// The edge each step (from point i to the next) belongs to.
    edge: Vec<usize>,
    /// Its turns round u and v.
    wind: [i32; 2],
    /// A point of it in space, and its length.
    at: V3,
    extent: f64,
    /// The box round its points.
    lo: [f64; 2],
    hi: [f64; 2],
}

/// A loop's points in a map, unwrapped (each parameter that goes round follows on from the last point's), the edge of
/// each step, and its turns round u and v from its last point back to its first. At a pole u has no value: the loop
/// comes to it at the angle it had and leaves at the next point's (a point more, on the pole), and the pole takes up
/// the loop's turns round u, so a loop through a pole always closes. None for a loop with no two points in turn off a
/// pole.
#[allow(clippy::type_complexity, reason = "the polygon, its points in space, its steps' edges, its turns")]
fn lift(map: &Map, ps: &[V3], es: &[usize], near: f64) -> Option<(Vec<[f64; 2]>, Vec<V3>, Vec<usize>, [i32; 2])> {
    let per = map.periodic();
    let n = ps.len();
    let raw: Vec<(Option<f64>, f64)> = ps.iter().map(|&p| map.uv(p, near)).collect();
    // begun at a point off a pole that follows another such, so that every pole lies inside the run
    let first = (0..n).find(|&i| raw[i].0.is_some() && raw[(i + n - 1) % n].0.is_some())?;
    let step = |d: f64, k: usize| if per[k] { wrap(d) } else { d };
    let (mut out, mut edges): (Vec<[f64; 2]>, Vec<usize>) = (Vec::with_capacity(n + 2), Vec::with_capacity(n + 2));
    let mut space: Vec<V3> = Vec::with_capacity(n + 2);
    let mut before = (raw[first].0?, raw[first].1);
    let mut leaves: Option<usize> = None;
    let mut on_pole = false;
    for k in 0..n {
        let i = (first + k) % n;
        let (u, v) = raw[i];
        let Some(&last) = out.last() else {
            out.push([before.0, v]);
            space.push(ps[i]);
            edges.push(es[i]);
            continue;
        };
        let lv = last[1] + step(v - before.1, 1);
        match u {
            None => {
                out.push([last[0], lv]);
                space.push(ps[i]);
                on_pole = true;
            }
            Some(u) => {
                let lu = last[0] + step(u - before.0, 0);
                if on_pole {
                    out.push([lu, last[1]]);
                    space.push(ps[(i + n - 1) % n]);
                    edges.push(es[(i + n - 1) % n]);
                    leaves = leaves.or(Some(out.len() - 1));
                    on_pole = false;
                }
                out.push([lu, lv]);
                space.push(ps[i]);
                before.0 = u;
            }
        }
        before.1 = v;
        edges.push(es[i]);
    }
    let (end, start) = (out[out.len() - 1], out[0]);
    let close = |k: usize, raw_step: f64| if per[k] { ((end[k] + wrap(raw_step) - start[k]) / TAU).round() as i32 } else { 0 };
    let mut wind = [close(0, raw[first].0? - before.0), close(1, raw[first].1 - before.1)];
    if wind[0] != 0
        && let Some(k) = leaves
    {
        for q in out.iter_mut().skip(k) {
            q[0] -= TAU * f64::from(wind[0]);
        }
        wind[0] = 0;
    }
    Some((out, space, edges, wind))
}

/// A face in its surface's parameters.
struct Chart {
    map: Map,
    per: [bool; 2],
    polys: Vec<Poly>,
    /// The loops' count at a point of the face, once they are found to bound one (`judge`).
    inside: Option<i32>,
}

/// Where a line the counts are taken along ends, on a surface that goes round both ways: a parallel and a meridian.
const CUT: [f64; 2] = [0.7366, 2.1543];
/// A loop is tested at up to this many of its steps, spread along it; the count most of them give is taken (edges
/// that cross each other within the tolerance leave small lobes where a single step's count is not the loop's).
const TESTS: usize = 7;

impl Chart {
    /// A step's far end: the next point, or the first moved by the loop's turns.
    fn next(poly: &Poly, i: usize) -> [f64; 2] {
        if i + 1 < poly.pts.len() {
            poly.pts[i + 1]
        } else {
            [poly.pts[0][0] + TAU * f64::from(poly.wind[0]), poly.pts[0][1] + TAU * f64::from(poly.wind[1])]
        }
    }

    /// How many times each loop goes round p: for each, the sum over its steps that a line from p crosses of +1
    /// where the step has p on its left, −1 on its right. The line runs from p along +v without end; so does one
    /// from each copy of p a whole turn of u or v away, for a loop that does not wind round (its polygon closes, and
    /// holds p where it holds a copy of it: only copies in its box need be asked, and a p with none there is
    /// outside it). For a loop that winds round a surface closed both ways no line is
    /// without end: it runs to the parallel `CUT`, then along that parallel (+u) to the meridian `CUT`, so that the
    /// counts of two points differ as the loop's turns between them do. `skip`: a step left out of the line along
    /// +v (the one p lies on).
    fn winds(&self, p: [f64; 2], skip: Option<(usize, usize)>) -> Vec<i32> {
        // the whole turns k for which x + k turns lies in [lo, hi)
        let lifts = |x: f64, lo: f64, hi: f64, round: bool| -> (i64, i64) {
            if !round {
                return if x >= lo && x < hi { (0, 1) } else { (0, 0) };
            }
            if !(hi > lo) || !(hi - lo).is_finite() || !x.is_finite() {
                return (0, 0);
            }
            let k0 = ((lo - x) / TAU).ceil() as i64;
            let k1 = ((hi - x) / TAU).ceil() as i64;
            (k0, k1.clamp(k0, k0 + 8))
        };
        // x and its copies whole turns away (where it goes round) that lie within lo..=hi
        let copies = |x: f64, lo: f64, hi: f64, round: bool, out: &mut Vec<f64>| {
            out.clear();
            if !round {
                if x >= lo && x <= hi {
                    out.push(x);
                }
            } else if hi >= lo && (hi - lo).is_finite() && x.is_finite() {
                let k0 = ((lo - x) / TAU).ceil();
                out.extend((0..8).map(|k| x + TAU * (k0 + f64::from(k))).take_while(|&c| c <= hi));
            }
        };
        let (mut us, mut vs) = (Vec::new(), Vec::new());
        let mut out = vec![0i32; self.polys.len()];
        for (li, poly) in self.polys.iter().enumerate() {
            let n = poly.pts.len();
            if poly.wind == [0, 0] {
                // a loop that does not wind round: it holds p where it holds a copy of p, all of them in its box;
                // each line along +v from one crosses the steps over that copy's u and above its v
                copies(p[0], poly.lo[0], poly.hi[0], self.per[0], &mut us);
                copies(p[1], poly.lo[1], poly.hi[1], self.per[1], &mut vs);
                if us.is_empty() || vs.is_empty() {
                    continue;
                }
                for i in 0..n {
                    let (a, b) = (poly.pts[i], Chart::next(poly, i));
                    let (lo, hi) = (a[0].min(b[0]), a[0].max(b[0]));
                    if !(hi > lo) || skip == Some((li, i)) {
                        continue;
                    }
                    for &u in us.iter().filter(|&&u| u >= lo && u < hi) {
                        let v = a[1] + (b[1] - a[1]) * (u - a[0]) / (b[0] - a[0]);
                        let times = vs.iter().filter(|&&c| c <= v).count() as i32;
                        out[li] += times * if b[0] > a[0] { -1 } else { 1 };
                    }
                }
                continue;
            }
            let both = self.per[1];
            let top = if both { CUT[1] + TAU * ((p[1] - CUT[1]) / TAU).ceil() } else { f64::INFINITY };
            let end = CUT[0] + TAU * ((p[0] - CUT[0]) / TAU).ceil();
            for i in 0..n {
                let (a, b) = (poly.pts[i], Chart::next(poly, i));
                // the line along +v: steps over p's u (in any turn), above p (or a copy of it) and below the top
                let (lo, hi) = (a[0].min(b[0]), a[0].max(b[0]));
                if hi > lo && skip != Some((li, i)) {
                    let (k0, k1) = lifts(p[0], lo, hi, self.per[0]);
                    for k in k0..k1 {
                        let u = p[0] + TAU * k as f64;
                        let v = a[1] + (b[1] - a[1]) * (u - a[0]) / (b[0] - a[0]);
                        let times = if both {
                            let (j0, j1) = lifts(v, p[1], top, true);
                            j1 - j0
                        } else {
                            i64::from(v >= p[1])
                        };
                        out[li] += times as i32 * if b[0] > a[0] { -1 } else { 1 };
                    }
                }
                // then along the parallel at the top, from p's u to the end: steps over that v, in any turn
                if both {
                    let (lo, hi) = (a[1].min(b[1]), a[1].max(b[1]));
                    if hi > lo {
                        let (j0, j1) = lifts(top, lo, hi, true);
                        for j in j0..j1 {
                            let v = top + TAU * j as f64;
                            let u = a[0] + (b[0] - a[0]) * (v - a[1]) / (b[1] - a[1]);
                            let (k0, k1) = lifts(u, p[0], end, true);
                            out[li] += (k1 - k0) as i32 * if b[1] > a[1] { 1 } else { -1 };
                        }
                    }
                }
            }
        }
        out
    }

    /// The loops that run against the face, and `inside` set where none does. A loop is tested at points just on
    /// its left, beside the middle of some of its steps: its own count there says which way it runs (for a loop
    /// that does not wind round, the sign of the area it holds says so: 1 anticlockwise, 0 clockwise), the others'
    /// which loops hold it.
    /// With no loop winding round, on a surface without end or one closed both ways (where a face's region must lie
    /// within its outer loop), a loop held by an even number of others must run anticlockwise (the face inside it),
    /// by an odd number clockwise (a hole). On a surface without end with loops winding round, the counts must sum
    /// to 1 at every loop's left. Otherwise (a surface closed as a sphere is, or loops winding round a closed one)
    /// the face may be either side of a loop: the sums at every loop's left must be one value, and the loops where
    /// it is another (the fewer) run against the rest. A loop holding no area (a slit) is not judged. Also given
    /// back: the loops narrower than the tolerance, each with its mean width (judged all the same: as the file has
    /// them they run one way).
    fn judge(&mut self, tol: f64) -> (Vec<usize>, Vec<(usize, f64)>) {
        let mut uses: HashMap<usize, usize> = HashMap::new();
        for p in &self.polys {
            let mut seen: Vec<usize> = p.edge.clone();
            seen.sort_unstable();
            seen.dedup();
            for e in seen {
                *uses.entry(e).or_default() += 1;
            }
        }
        // (loop, its own count at its left, the others' counts there)
        let mut seen: Vec<(usize, i32, Vec<i32>)> = Vec::new();
        let mut thin = Vec::new();
        for (li, poly) in self.polys.iter().enumerate() {
            let n = poly.pts.len();
            let still = poly.wind == [0, 0];
            let mut area = 0.0;
            if still {
                let mut around = 0.0;
                for i in 0..n {
                    let (a, b) = (poly.pts[i], Chart::next(poly, i));
                    area += a[0] * b[1] - a[1] * b[0];
                    around += (b[0] - a[0]).hypot(b[1] - a[1]);
                }
                if !(area.abs() > SLIT * around * around) {
                    continue;
                }
                // what it holds in space, as triangles from its first point, each counted the way it turns in the
                // parameters: under the tolerance times half its length, it is narrower than the tolerance
                let (q0, p0) = (poly.pts[0], poly.space[0]);
                let mut held = 0.0;
                for i in 1..n.saturating_sub(1) {
                    let turn = (poly.pts[i][0] - q0[0]) * (poly.pts[i + 1][1] - q0[1]) - (poly.pts[i][1] - q0[1]) * (poly.pts[i + 1][0] - q0[0]);
                    held += 0.5 * norm(cross(sub(poly.space[i], p0), sub(poly.space[i + 1], p0))) * turn.signum();
                }
                if held.abs() <= 0.5 * tol * poly.extent {
                    thin.push((li, 2.0 * held.abs() / poly.extent.max(f64::MIN_POSITIVE)));
                }
            }
            // in each stretch of it, its widest step along u of an edge the face uses once (a seam's two uses lie on
            // each other)
            let wide = |i: usize| (Chart::next(poly, i)[0] - poly.pts[i][0]).abs();
            let mut votes: Vec<(i32, Vec<i32>)> = Vec::new();
            for t in 0..TESTS.min(n) {
                let (from, to) = (t * n / TESTS.min(n), (t + 1) * n / TESTS.min(n));
                let Some(i) =
                    (from..to).filter(|&i| uses.get(&poly.edge[i]) == Some(&1) && wide(i) > 0.0).max_by(|&i, &j| wide(i).total_cmp(&wide(j)))
                else {
                    continue;
                };
                let (a, b) = (poly.pts[i], Chart::next(poly, i));
                let mut w = self.winds([0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])], Some((li, i)));
                // just left of a step run toward −u is below it: the line from there crosses the step
                let own = if still { i32::from(area > 0.0) } else { w[li] + i32::from(b[0] < a[0]) };
                w[li] = 0;
                votes.push((own, w));
            }
            // what most of them say
            let mut best: Option<(usize, usize)> = None;
            for (k, v) in votes.iter().enumerate() {
                let same = votes.iter().filter(|x| *x == v).count();
                if best.is_none_or(|b| same > b.0) {
                    best = Some((same, k));
                }
            }
            if let Some((_, k)) = best {
                let (own, w) = votes.swap_remove(k);
                seen.push((li, own, w));
            }
        }
        let winding = self.polys.iter().any(|p| p.wind != [0, 0]);
        let mut wrong = Vec::new();
        if !winding && (self.map.unbounded() || self.per == [true, true]) {
            for (li, own, others) in &seen {
                let held = others.iter().filter(|&&c| c != 0).count();
                if (*own == 1) != held.is_multiple_of(2) {
                    wrong.push(*li);
                }
            }
            self.inside = wrong.is_empty().then_some(1);
        } else {
            let sums: Vec<(usize, i32)> = seen.iter().map(|(li, own, others)| (*li, own + others.iter().sum::<i32>())).collect();
            let value = if self.map.unbounded() {
                Some(1)
            } else {
                // the value most loops' lefts have (of two as many, that of the longer loops)
                let mut by: BTreeMap<i32, (usize, f64)> = BTreeMap::new();
                for &(li, s) in &sums {
                    let x = by.entry(s).or_default();
                    *x = (x.0 + 1, x.1 + self.polys[li].extent);
                }
                by.into_iter().max_by(|a, b| a.1.0.cmp(&b.1.0).then(a.1.1.total_cmp(&b.1.1))).map(|x| x.0)
            };
            // with no loop to judge by (a whole sphere, or slits alone), the face is the whole surface
            let value = value.unwrap_or(0);
            wrong.extend(sums.iter().filter(|x| x.1 != value).map(|x| x.0));
            self.inside = wrong.is_empty().then_some(value);
        }
        (wrong, thin)
    }

    /// Whether the face holds the point of its surface nearest p; None where that cannot be said (the loops bound no
    /// region, p at a pole of the chart).
    fn holds(&self, p: V3) -> Option<bool> {
        let inside = self.inside?;
        if !self.map.on(p) {
            return Some(false);
        }
        let (u, v) = self.map.uv(p, 0.0);
        let q = [u?, v];
        if !(q[0].is_finite() && q[1].is_finite()) {
            return None;
        }
        Some(self.winds(q, None).iter().sum::<i32>() == inside)
    }
}

// ---- the edges' boxes in a tree ----

/// Boxes in a tree, halved along their longest side down to `LEAF`: `query` gives those that may meet a box, in time
/// that grows with how many do.
struct Tree {
    lo: Vec<V3>,
    hi: Vec<V3>,
    /// Each node's children (none: a leaf), and its stretch of `order`.
    kids: Vec<Option<(usize, usize)>>,
    span: Vec<(usize, usize)>,
    order: Vec<usize>,
}

impl Tree {
    fn new(boxes: &[(V3, V3)]) -> Tree {
        let mut t = Tree { lo: Vec::new(), hi: Vec::new(), kids: Vec::new(), span: Vec::new(), order: (0..boxes.len()).collect() };
        if !boxes.is_empty() {
            t.split(boxes, 0, boxes.len());
        }
        t
    }

    fn split(&mut self, boxes: &[(V3, V3)], start: usize, end: usize) -> usize {
        let me = self.lo.len();
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for &i in &self.order[start..end] {
            for k in 0..3 {
                lo[k] = lo[k].min(boxes[i].0[k]);
                hi[k] = hi[k].max(boxes[i].1[k]);
            }
        }
        self.lo.push(lo);
        self.hi.push(hi);
        self.kids.push(None);
        self.span.push((start, end));
        if end - start > LEAF {
            let axis = (0..3).max_by(|&a, &b| (hi[a] - lo[a]).total_cmp(&(hi[b] - lo[b]))).unwrap_or(0);
            let mid = (start + end) / 2;
            let centre = |i: usize| boxes[i].0[axis] + boxes[i].1[axis];
            self.order[start..end].select_nth_unstable_by(mid - start, |&a, &b| centre(a).total_cmp(&centre(b)));
            let left = self.split(boxes, start, mid);
            let right = self.split(boxes, mid, end);
            self.kids[me] = Some((left, right));
        }
        me
    }

    /// The boxes of the leaves that meet the box lo..hi, into `out`.
    fn query(&self, lo: V3, hi: V3, out: &mut Vec<usize>) {
        if self.lo.is_empty() {
            return;
        }
        let mut stack = vec![0];
        while let Some(n) = stack.pop() {
            if (0..3).any(|k| self.lo[n][k] > hi[k] || self.hi[n][k] < lo[k]) {
                continue;
            }
            match self.kids[n] {
                Some((l, r)) => {
                    stack.push(l);
                    stack.push(r);
                }
                None => out.extend_from_slice(&self.order[self.span[n].0..self.span[n].1]),
            }
        }
    }
}

/// Whether a mesh passes through itself within `r` of `p` (asked where the faces of the solid made from it pass
/// through each other, to tell whether the mesh does so there itself): two of its facets with a corner in that reach that
/// share no corner, an edge of one through the inside of the other. An edge that meets the other's outline is not
/// counted, through it or not: facets that only touch meet each other's outlines too.
pub fn mesh_crosses(mesh: &Mesh, p: V3, r: f64) -> bool {
    let near: Vec<[[f64; 3]; 3]> = (0..mesh.count)
        .map(|t| [mesh.corner(t, 0), mesh.corner(t, 1), mesh.corner(t, 2)])
        .filter(|c| {
            (0..3).all(|k| {
                p[k] >= c.iter().map(|q| q[k]).fold(f64::INFINITY, f64::min) - r
                    && p[k] <= c.iter().map(|q| q[k]).fold(f64::NEG_INFINITY, f64::max) + r
            })
        })
        .collect();
    let pierces = |a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]| {
        let n = cross(sub(b[1], b[0]), sub(b[2], b[0]));
        (0..3).any(|k| {
            let (s, e) = (a[k], a[(k + 1) % 3]);
            let (ds, de) = (dot(sub(s, b[0]), n), dot(sub(e, b[0]), n));
            if !(ds * de < 0.0) {
                return false;
            }
            let q = add(s, scale(sub(e, s), ds / (ds - de)));
            norm(sub(q, p)) <= r && (0..3).all(|j| dot(cross(sub(b[(j + 1) % 3], b[j]), sub(q, b[j])), n) > 0.0)
        })
    };
    near.iter().enumerate().any(|(i, a)| near[i + 1..].iter().any(|b| !a.iter().any(|q| b.contains(q)) && (pierces(a, b) || pierces(b, a))))
}

#[cfg(test)]
#[path = "checks_tests.rs"]
mod tests;
