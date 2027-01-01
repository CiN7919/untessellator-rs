//! The checks of a solid's bodies ([`check`]): the defects a solid modeller refuses a solid for, or mends on its
//! way in, found from the model alone (no facets, no kernel), each named, located and sized.
//!
//! A body whose edges all pair off is closed, but may still be no solid. Each body is checked on its own for:
//! - edges not used once each way in their shell, and two edges given on one curve between the same two vertices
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
//! Every distance is judged by the model's own tolerance (`curves::tolerance`) or by the sizes involved, and the model
//! is judged as it is given: a modeller that mends what it reads may take a solid these checks refuse. Nothing here
//! knows how the solid was made. What a defect is found at is named by its index in the model ([`Part`]).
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

use super::super::geom::{V3, add, cross, dot, norm, normalize, perp, scale, sub};
use super::super::hashing::HashMap;
use super::super::mesh::Mesh;
use super::super::watch::{Charge, Error, Watch, map_bytes, vec_bytes};
use super::chart::{Chart, Map, Poly, lift, runs};
use super::curves::{Bbox, SAMPLES, anchored, at, breaks, param, run, tolerance, wrap};
use super::params::Feet;
use super::surfaces::{apex, bend, meet, off, polar, poles, segment_distance};
use super::tree::Tree;
use super::{Curve, Loop, Model, Surface};
use std::collections::BTreeMap;
use std::f64::consts::TAU;

/// A gap, with half as much again for what it was measured with, may be a quarter of the length of an edge it lies
/// at: the gaps of an edge's two ends, each a ball of that radius, then cover at most half of it. Past that the ends
/// cannot be told apart.
const GAP_MARGIN: f64 = 1.5;
const GAP_SHARE: f64 = 0.25;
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
    /// Two edges given on one curve between the same two vertices: one edge, whose faces (four, as a rule) do not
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

    /// Whether one of these makes the body no valid solid; the others are noted.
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

    /// Whether one of these, no reason to call the solid invalid, is told as a warning: a modeller may refuse the face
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

/// A part of the model, by its index there. A body: none for a face no judged body holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Body(Option<usize>),
    Face(usize),
    Edge(usize),
    Vertex(usize),
}

/// A piece of a note: words, or a part named between them.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    Words(String),
    Part(Part),
}

/// What a defect's size is, and the rest: words, and the parts they name, for the caller to number as it knows them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note(pub Vec<Said>);

impl Note {
    /// The note as words, each part it names given by `named`.
    pub fn words(&self, named: impl Fn(Part) -> String) -> String {
        self.0
            .iter()
            .map(|s| match s {
                Said::Words(w) => w.clone(),
                Said::Part(p) => named(*p),
            })
            .collect()
    }
}

impl From<String> for Note {
    fn from(words: String) -> Note {
        Note(vec![Said::Words(words)])
    }
}

/// One defect: where it is and how large.
#[derive(Clone, Debug, PartialEq)]
pub struct Defect {
    pub kind: DefectKind,
    /// Its body.
    pub body: Option<usize>,
    /// The face, edge or vertex it is found at.
    pub part: Part,
    /// The other part concerned, where there is one: the other face of a pair, the face a vertex is off, the vertex a
    /// gap is at, the other edge or vertex of two that coincide.
    pub other: Option<Part>,
    /// The kind of the surface concerned ("plane", ...; both of a pair), "" where none is.
    pub surface: String,
    pub at: V3,
    /// Its size, in millimetres: a distance, a depth, or the length of the loop or edge at fault.
    pub size: f64,
    pub note: Note,
}

/// What the checks found in a model's bodies.
#[derive(Clone, Debug, PartialEq)]
pub struct Checks {
    /// The distance everything is judged by: the model's own tolerance, or the one asked for.
    pub tolerance: f64,
    pub defects: Vec<Defect>,
    /// Faces whose loops were not judged, each with why: a surface with no chart here (a B-spline, a swept one, a torus
    /// whose tube reaches its axis), a loop or an edge not read, a loop that crosses itself.
    pub unjudged: Vec<(usize, String)>,
    /// The vertex farthest from a surface that meets at it, whatever the tolerance: the vertex, where it is, the
    /// distance, and that surface's face.
    pub corner: Option<(usize, V3, f64, usize)>,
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
        counts(self.defects.iter().map(|d| d.kind))
    }

    /// Why the defects make it no valid solid, in a line; None where none of them fails one.
    pub fn blocker(&self) -> Option<String> {
        blocker(&self.counts())
    }
}

/// How many of each kind there are among `kinds`.
pub fn counts(kinds: impl Iterator<Item = DefectKind>) -> BTreeMap<DefectKind, usize> {
    let mut out = BTreeMap::new();
    for k in kinds {
        *out.entry(k).or_default() += 1;
    }
    out
}

/// Why defects of these `counts` make a solid no valid one, in a line: how many of them fail it, of how many kinds. None
/// where none does.
pub fn blocker(counts: &BTreeMap<DefectKind, usize>) -> Option<String> {
    let failing = || counts.iter().filter(|(k, _)| k.fails());
    let (defects, kinds) = (failing().map(|(_, n)| n).sum::<usize>(), failing().count());
    (defects > 0).then(|| {
        format!(
            "the checks find {defects} {} of {kinds} {}",
            if defects == 1 { "defect" } else { "defects" },
            if kinds == 1 { "kind" } else { "kinds" }
        )
    })
}

/// The defects of every body of the model, judged by its own tolerance, or by `tol` where one is given (in
/// millimetres): what a reader holding the model to that distance would find.
///
/// # Errors
/// The watch said to stop, or what the checks hold passed its quota.
pub fn check(m: &Model, tol: Option<f64>, watch: &Watch) -> Result<Checks, Error> {
    let (own, size) = tolerance(m, watch);
    let tol = tol.filter(|t| *t > 0.0 && t.is_finite()).unwrap_or(own);
    let mut ck = Ck::new(m, tol, size, watch)?;
    for b in 0..m.bodies.len() {
        ck.body(b);
        watch.check()?;
    }
    ck.between();
    watch.check()?;
    Ok(Checks { tolerance: tol, defects: ck.out, unjudged: ck.unjudged, corner: ck.corner, pairs: ck.pairs })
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
    unjudged: Vec<(usize, String)>,
    corner: Option<(usize, V3, f64, usize)>,
    pairs: usize,
    /// In a model of several bodies, each solid body judged: its faces, its edges and its faces' charts
    /// (what `between` sets the bodies against each other by).
    judged: Vec<Judged>,
    watch: &'a Watch<'a>,
    /// What is kept from one body to the next (`kept` bytes): the edges' curves and points, the faces' loops, the
    /// bodies judged, the defects.
    held: Charge<'a, 'a>,
    kept: usize,
}

struct Judged {
    body: usize,
    faces: Vec<usize>,
    edges: Vec<usize>,
    charts: HashMap<usize, Chart>,
}

/// The points along an edge's run and its end: each smooth piece in `steps` steps, or as many more (up to STEPS) as
/// keep the polygon through them within `sag` of the curve, so that two loops farther apart than that stay apart
/// as polygons.
fn trace(c: &Curve, run: &[(f64, f64)], sag: f64, steps: usize, watch: &Watch) -> Vec<Pt> {
    let mut held = watch.charge("an edge followed");
    let mut out = Vec::new();
    for &(a, b) in run {
        let way = if b < a { -1.0 } else { 1.0 };
        let mut ts = vec![a];
        ts.extend(breaks(c, a, b, watch));
        ts.push(b);
        let mut joint = true;
        let mut push = |t: f64, out: &mut Vec<Pt>| {
            if let Some((p, d)) = at(c, t) {
                out.push(Pt { t, p, d: scale(d, way), joint });
                joint = false;
            }
        };
        for w in watch.watched(ts.windows(2)) {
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
            for i in watch.indices(n) {
                push(w[0] + (w[1] - w[0]) * i as f64 / n as f64, &mut out);
            }
            held.set(vec_bytes(&out) + vec_bytes(&ts));
        }
        push(b, &mut out);
    }
    out
}

/// A note: its words and parts in turn.
macro_rules! note {
    ($($said:expr),+ $(,)?) => { Note(vec![$(Said::from($said)),+]) };
}

impl From<String> for Said {
    fn from(words: String) -> Said {
        Said::Words(words)
    }
}
impl From<&str> for Said {
    fn from(words: &str) -> Said {
        Said::Words(words.into())
    }
}
impl From<Part> for Said {
    fn from(part: Part) -> Said {
        Said::Part(part)
    }
}

impl<'a> Ck<'a> {
    fn new(m: &'a Model, tol: f64, size: f64, watch: &'a Watch<'a>) -> Result<Ck<'a>, Error> {
        let mut held = watch.charge("a solid's edges and loops");
        let mut kept = (m.edges.len() + m.vertices.len()).saturating_mul(size_of::<Vec<usize>>());
        let mut curves: Vec<Curve> = Vec::with_capacity(m.edges.len());
        for e in watch.watched(&m.edges) {
            let c = anchored(m, e);
            kept += size_of::<Curve>() + c.bytes();
            curves.push(c);
            held.set(kept);
        }
        let mut edge_faces = vec![Vec::new(); m.edges.len()];
        let mut vertex_edges = vec![Vec::new(); m.vertices.len()];
        for (e, edge) in watch.watched(m.edges.iter().enumerate()) {
            for v in [edge.start, edge.end] {
                if let Some(es) = vertex_edges.get_mut(v)
                    && es.last() != Some(&e)
                {
                    es.push(e);
                }
            }
        }
        let mut loops = Vec::with_capacity(m.faces.len());
        for (fi, f) in watch.watched(m.faces.iter().enumerate()) {
            let mut lps = Vec::new();
            for bd in watch.watched(&f.bounds) {
                lps.push(match &bd.lp {
                    Loop::Edges(es) => {
                        let uses: Vec<(usize, bool)> = watch.map(es, |&(e, fwd)| (e, fwd == bd.orientation));
                        for &(e, _) in watch.watched(&uses) {
                            if let Some(fs) = edge_faces.get_mut(e)
                                && fs.last() != Some(&fi)
                            {
                                fs.push(fi);
                            }
                        }
                        // a bound reversed runs its edges in the other order; one that names an edge the model has
                        // not is not read
                        let read = watch.watched(&uses).all(|&(e, _)| e < m.edges.len());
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
            // (and the lists of faces round each edge, and of edges round each vertex: about as many entries again)
            kept += vec_bytes(&lps) + size_of::<Vec<Lp>>() + watch.watched(&lps).map(|lp| 2 * vec_bytes(&lp.uses)).sum::<usize>();
            loops.push(lps);
            held.set(kept);
        }
        watch.check()?;
        // a straight edge whose faces are all flat is its two ends: on a plane it is straight in the parameters too,
        // and as far from the plane as its farther end
        let flat = |e: usize, c: &Curve| {
            matches!(c, Curve::Line { .. }) && watch.watched(&edge_faces[e]).all(|&f: &usize| matches!(m.faces[f].surface, Surface::Plane { .. }))
        };
        let mut pts: Vec<Vec<Pt>> = Vec::with_capacity(m.edges.len());
        for (e, (edge, c)) in watch.watched(m.edges.iter().zip(&curves).enumerate()) {
            let steps = if flat(e, c) { 1 } else { SAMPLES };
            let ps = run(m, edge, c, watch).map(|r| trace(c, &r, 0.25 * tol, steps, watch)).unwrap_or_default();
            kept += size_of::<Vec<Pt>>() + size_of::<f64>() + vec_bytes(&ps);
            pts.push(ps);
            held.set(kept);
        }
        let len = watch.map(&pts, |ps| watch.watched(ps.windows(2)).filter(|w| !w[1].joint).map(|w| norm(sub(w[1].p, w[0].p))).sum());
        watch.check()?;
        Ok(Ck {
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
            watch,
            held,
            kept,
        })
    }

    /// `bytes` more kept from here on.
    fn keep(&mut self, bytes: usize) {
        self.kept = self.kept.saturating_add(bytes);
        self.held.set(self.kept);
    }

    /// A defect of the body `body`.
    #[allow(clippy::too_many_arguments, reason = "a defect's fields as they come")]
    fn tell(
        &mut self,
        kind: DefectKind,
        body: impl Into<Option<usize>>,
        part: Part,
        other: Option<Part>,
        surface: String,
        at: V3,
        size: f64,
        note: impl Into<Note>,
    ) {
        let note = note.into();
        let words = |s: &Said| if let Said::Words(w) = s { w.capacity() } else { 0 };
        self.keep(size_of::<Defect>() + surface.capacity() + vec_bytes(&note.0) + note.0.iter().map(words).sum::<usize>());
        self.out.push(Defect { kind, body: body.into(), part, other, surface, at, size, note });
    }

    /// The edges a face's loops run, once each, in order, those with points alone.
    fn outline(&self, fi: usize) -> Vec<usize> {
        let mut es: Vec<usize> =
            self.watch.watched(self.loops[fi].iter().flat_map(|lp| lp.uses.iter().map(|u| u.0))).filter(|&e| self.pts[e].len() >= 2).collect();
        es.sort_unstable();
        es.dedup();
        es
    }

    /// The point of an edge halfway along it. (Not the middle one of its points: each piece of its run has as many, however
    /// short it is, and one beside a vertex would be taken.)
    fn midway(&self, e: usize) -> Option<Pt> {
        // (a hair less, so that the sum's roundings do not put it a point farther)
        let (ps, half) = (&self.pts[e], 0.5 * (1.0 - 1e-9) * self.len[e]);
        let mut gone = 0.0;
        let past = self.watch.watched(ps.windows(2)).position(|w| {
            gone += norm(sub(w[1].p, w[0].p));
            gone >= half
        });
        ps.get(past.map_or(0, |i| i + 1)).copied()
    }

    /// An edge's middle point (its start vertex where it has no points).
    fn middle(&self, e: usize) -> V3 {
        self.midway(e).map(|q| q.p).or_else(|| self.m.edges.get(e).and_then(|x| self.m.vertices.get(x.start).copied())).unwrap_or([0.0; 3])
    }

    fn body(&mut self, bi: usize) {
        let m = self.m;
        let Some(body) = m.bodies.get(bi) else { return };
        let watch = self.watch;
        let mut faces: Vec<usize> = Vec::new();
        let mut seen = vec![false; m.faces.len()];
        for sh in watch.watched(&body.shells) {
            // edges not used once each way in their shell (a sheet's: more than once one way)
            let mut counted = watch.charge("a shell's edge uses");
            let mut uses: BTreeMap<usize, (u32, u32)> = BTreeMap::new();
            for (i, &(fi, turned)) in watch.watched(sh.faces.iter().enumerate()) {
                counted.at(i, || uses.len() * 2 * size_of::<(usize, (u32, u32))>());
                if fi >= m.faces.len() {
                    continue;
                }
                if !std::mem::replace(&mut seen[fi], true) {
                    faces.push(fi);
                }
                for lp in watch.watched(&self.loops[fi]) {
                    for &(e, fwd) in watch.watched(&lp.uses) {
                        let u = uses.entry(e).or_default();
                        if fwd != turned {
                            u.0 += 1;
                        } else {
                            u.1 += 1;
                        }
                    }
                }
            }
            for (e, u) in watch.watched(uses) {
                if u != (1, 1) && !(body.sheet && u.0 <= 1 && u.1 <= 1) && e < m.edges.len() {
                    let note = format!("its length; used {} times one way and {} the other", u.0, u.1);
                    self.tell(DefectKind::EdgeUse, bi, Part::Edge(e), None, String::new(), self.middle(e), self.len[e], note);
                }
            }
        }
        let mut lists = watch.charge("a body's edges and vertices");
        let of = |&f: &usize| self.loops[f].iter().flat_map(|lp| lp.uses.iter().map(|u| u.0));
        let mut edges: Vec<usize> = watch.watched(faces.iter().flat_map(of)).filter(|&e| e < m.edges.len()).collect();
        edges.sort_unstable();
        edges.dedup();
        let mut verts: Vec<usize> =
            watch.watched(&edges).flat_map(|&e| [m.edges[e].start, m.edges[e].end]).filter(|&v| v < m.vertices.len()).collect();
        for &f in watch.watched(&faces) {
            verts.extend(watch.watched(&self.loops[f]).filter_map(|lp| lp.vertex).filter(|&v| v < m.vertices.len()));
        }
        verts.sort_unstable();
        verts.dedup();
        let seen_bytes = seen.len() + m.vertices.len() * size_of::<f64>();
        if lists.set(vec_bytes(&faces) + vec_bytes(&edges) + vec_bytes(&verts) + seen_bytes) {
            return;
        }

        let mut charted = watch.charge("the faces' charts");
        let mut held = 0;
        let mut charts: HashMap<usize, Chart> = HashMap::default();
        for &f in watch.watched(&faces) {
            let across = self.cone(bi, f);
            if let Some(ch) = self.face(bi, f, across) {
                held += ch.bytes(watch);
                charts.insert(f, ch);
                charted.set(held + map_bytes(&charts));
            }
        }
        if watch.stopped() {
            return;
        }
        let gaps = self.corners(bi, &verts);
        self.coincide(bi, &verts);
        self.edges(bi, &edges, &gaps);
        self.overlaps(bi, &faces);
        self.jumps(bi, &faces);
        self.meetings(bi, &faces, &edges, &charts, &gaps);
        if m.bodies.len() > 1 {
            self.keep(vec_bytes(&faces) + vec_bytes(&edges) + held + map_bytes(&charts));
            self.judged.push(Judged { body: bi, faces, edges, charts });
        }
    }

    // ---- loops ----

    /// A cone's face must lie on one side of its apex, the side its placement names (where its radius grows along
    /// its axis from the radius given); whether it does not. The apex is a point, not a distance: a boundary any way
    /// past it (more than the coordinates' rounding) is on the other side, however near.
    fn cone(&mut self, body: usize, fi: usize) -> bool {
        let f = &self.m.faces[fi];
        let (Surface::Cone { frame, .. }, Some(q)) = (&f.surface, apex(&f.surface)) else { return false };
        let watch = self.watch;
        let (mut lo, mut hi) = ((0.0f64, q), (0.0f64, q));
        for lp in watch.watched(&self.loops[fi]) {
            for &(e, _) in watch.watched(&lp.uses) {
                for pt in watch.watched(&self.pts[e]) {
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
            self.tell(DefectKind::ConeApex, body, Part::Face(fi), None, "cone".into(), p, t, note);
            true
        } else if lo.0 < -self.round {
            let note = "how far behind its apex; all of it on the side its placement does not name".to_string();
            self.tell(DefectKind::ConeApex, body, Part::Face(fi), None, "cone".into(), lo.1, -lo.0, note);
            true
        } else {
            false
        }
    }

    /// A face's loops in its surface's parameters, judged: those that wind round with no partner, those that run
    /// against the face. The chart is returned where the loops bound a region (so a point can be asked for).
    fn face(&mut self, body: usize, fi: usize, across: bool) -> Option<Chart> {
        let watch = self.watch;
        let f = &self.m.faces[fi];
        let kind = f.surface.type_name();
        if watch.watched(&self.loops[fi]).any(|lp| !lp.read || watch.watched(&lp.uses).any(|&(e, _)| self.pts[e].len() < 2)) {
            self.unjudged.push((fi, "a loop or an edge of it not read".into()));
            return None;
        }
        // each loop's points in space, run with the face on their left, and the edge of each step
        let mut held = watch.charge("a face's loops");
        let mut bytes = 0;
        let mut rings: Vec<(usize, Vec<V3>, Vec<usize>)> = Vec::new();
        for (li, lp) in watch.watched(self.loops[fi].iter().enumerate()) {
            if lp.uses.is_empty() {
                continue;
            }
            let (mut ps, mut es) = (Vec::new(), Vec::new());
            for &(e, fwd) in watch.watched(&lp.uses) {
                let pts = &self.pts[e];
                let n = pts.len() - 1;
                for k in watch.indices(n) {
                    ps.push(pts[if fwd { k } else { n - k }].p);
                    es.push(e);
                }
            }
            if !f.same_sense {
                // turned round: step i then runs from old point n-1-i to old n-2-i, the old step n-2-i (the last, the old last)
                let n = ps.len();
                ps.reverse();
                es = watch.map_indices(n, |i| es[(2 * n - 2 - i) % n]);
            }
            // (as many points again in `all`)
            bytes += 2 * vec_bytes(&ps) + vec_bytes(&es);
            rings.push((li, ps, es));
            held.set(bytes);
        }
        let all: Vec<V3> = watch.watched(rings.iter().flat_map(|r| r.1.iter().copied())).collect();
        if watch.stopped() {
            return None;
        }
        let Some(map) = Map::of(&f.surface, &all, self.tol, watch) else {
            // a cone's face across its apex is a defect of its own (`cone`)
            if !(matches!(f.surface, Surface::Cone { .. }) && apex(&f.surface).is_some()) {
                self.unjudged.push((fi, format!("no chart of its {kind}")));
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
        for (li, ps, es) in watch.watched(rings) {
            // beside a pole of the surface: a stretch of the loop within the tolerance of it, not on it to the
            // coordinates' rounding, that the loop comes to and leaves at angles a quarter turn or more apart (a
            // cone's face across its apex is said already)
            let own = globe.as_ref().unwrap_or(&map);
            let n = ps.len();
            let by = |q: V3| poles.iter().map(|&pole| norm(sub(q, pole))).fold(f64::INFINITY, f64::min);
            let mut k = 0;
            while !across && k < n && !watch.ticks(1) {
                if by(ps[k]) > near || by(ps[(k + n - 1) % n]) <= near {
                    k += 1;
                    continue;
                }
                // the stretch from k on, the points before and after it, and its point nearest the pole
                let mut end = k;
                while end - k < n && !watch.ticks(1) && by(ps[(end + 1) % n]) <= near {
                    end += 1;
                }
                let (before, after) = (own.uv(ps[(k + n - 1) % n], near).0, own.uv(ps[(end + 1) % n], near).0);
                let nearest = watch.watched(k..=end).map(|i| (by(ps[i % n]), ps[i % n])).min_by(|a, b| a.0.total_cmp(&b.0));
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
                    self.tell(DefectKind::LoopOnPole, body, Part::Face(fi), None, kind.clone(), q, d, note);
                }
                k = end + 1;
            }
            let Some((pts, space, edge, wind)) = lift(&map, &ps, &es, near, watch) else {
                self.unjudged.push((fi, format!("loop {} of {} lies on a pole of its {kind}", li + 1, self.loops[fi].len())));
                return None;
            };
            if globe.as_ref().and_then(|g| lift(g, &ps, &es, near, watch)).is_some_and(|x| x.3[0] != 0) {
                round += 1;
            }
            let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
            for q in watch.watched(&pts) {
                lo = [lo[0].min(q[0]), lo[1].min(q[1])];
                hi = [hi[0].max(q[0]), hi[1].max(q[1])];
            }
            let runs = runs(&pts, wind, watch);
            bytes += vec_bytes(&pts) + vec_bytes(&space) + vec_bytes(&edge) + vec_bytes(&runs);
            held.set(bytes);
            polys.push(Poly { bound: li, pts, space, edge, wind, at: ps[0], extent: extent(&ps, watch), lo, hi, runs });
        }
        // the turns round the surface: a loop winding round with no partner winding back bounds nothing; a cone's
        // loop winding round its apex has the apex for a partner where a vertex loop gives it
        let mut total = [0i32; 2];
        if watch.stopped() {
            return None;
        }
        for p in watch.watched(&polys) {
            total = [total[0] + p.wind[0], total[1] + p.wind[1]];
        }
        let winding = watch.watched(&polys).filter(|p| p.wind != [0, 0]).count();
        let pole = matches!(map, Map::Cone { .. }) && watch.watched(&self.loops[fi]).any(|lp| lp.vertex.is_some());
        let open = total != [0, 0] && !(pole && total[0].abs() == 1 && total[1] == 0);
        let many = watch.watched(&polys).any(|p| p.wind[0].abs() > 1 || p.wind[1].abs() > 1);
        if open || many {
            for p in watch.watched(&polys).filter(|p| p.wind != [0, 0]) {
                let note = format!(
                    "its length; loop {} of {} winds {} round the axis{}, with no partner winding back",
                    p.bound + 1,
                    self.loops[fi].len(),
                    turns(p.wind[0]),
                    if per[1] { format!(" and {} round the tube", turns(p.wind[1])) } else { String::new() }
                );
                self.tell(DefectKind::LoopOpen, body, Part::Face(fi), None, kind.clone(), p.at, p.extent, note);
            }
        } else if winding > 0 {
            let p = watch.watched(&polys).find(|p| p.wind != [0, 0])?;
            let note = format!("the loop's length; {winding} of its {} loops wind round it", self.loops[fi].len());
            self.tell(DefectKind::Unseamed, body, Part::Face(fi), None, kind.clone(), p.at, p.extent, note);
        }
        // a sphere's zone or cap without a seam is noted
        if round > 0
            && let Some(p) = polys.first()
        {
            let note = format!("the loop's length; {round} of its {} loops wind round its axis", self.loops[fi].len());
            self.tell(DefectKind::Unseamed, body, Part::Face(fi), None, kind.clone(), p.at, p.extent, note);
        }
        if (open && !matches!(map, Map::Cone { .. })) || many {
            return None;
        }
        let mut ch = Chart { map, per, polys, inside: None };
        let (wrong, thin) = ch.judge(self.tol, watch);
        for (i, width) in watch.watched(thin) {
            let p = &ch.polys[i];
            let note = format!("its mean width; loop {} of {}, {:.3e} mm long", p.bound + 1, self.loops[fi].len(), p.extent);
            self.tell(DefectKind::LoopThin, body, Part::Face(fi), None, kind.clone(), p.at, width, note);
        }
        for &i in watch.watched(&wrong) {
            let p = &ch.polys[i];
            let note = format!("its length; loop {} of {}: the face lies on its right", p.bound + 1, self.loops[fi].len());
            self.tell(DefectKind::LoopDirection, body, Part::Face(fi), None, kind.clone(), p.at, p.extent, note);
        }
        ch.inside.is_some().then_some(ch)
    }

    // ---- vertices ----

    /// Each vertex against its edges' curves and the surfaces that meet at it: its gap (the farthest of them), a
    /// defect where a surface is past the tolerance, and one where the surfaces have no common point near it.
    fn corners(&mut self, body: usize, verts: &[usize]) -> Vec<f64> {
        let (m, watch) = (self.m, self.watch);
        let mut gaps = vec![0.0f64; m.vertices.len()];
        for &v in watch.watched(verts) {
            let p = m.vertices[v];
            let mut gap = 0.0f64;
            let mut faces: Vec<usize> = Vec::new();
            for &e in watch.watched(&self.vertex_edges[v]) {
                if let Some((q, _)) = param(&self.curves[e], p, watch).and_then(|t| at(&self.curves[e], t)) {
                    gap = gap.max(norm(sub(p, q)));
                }
                for &f in watch.watched(&self.edge_faces[e]) {
                    if !watch.watched(&faces).any(|&g| g == f) {
                        faces.push(f);
                    }
                }
            }
            let mut far: Option<(f64, usize)> = None;
            let on: Vec<&Surface> = watch.watched(&faces).map(|&f| &m.faces[f].surface).filter(|s| off(s, p).is_some()).collect();
            for &f in watch.watched(&faces) {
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
                    self.corner = Some((v, p, d, f));
                }
                if d > self.tol {
                    let note = format!("its distance from that face; {} faces meet at it", faces.len());
                    self.tell(DefectKind::CornerOff, body, Part::Vertex(v), Some(Part::Face(f)), face.surface.type_name(), p, d, note);
                }
            }
            // (a vertex on all of them is their common point)
            if on.len() >= 2 && far.is_some_and(|x| x.0 > self.tol) {
                let (q, left) = meet(&on, p, watch);
                if left > self.tol {
                    let kinds: Vec<String> = watch.watched(&on).map(|s| s.type_name()).collect();
                    let note = format!(
                        "how far the nearest point to its {} surfaces stays from one; that point {:.3e} mm from the vertex",
                        on.len(),
                        norm(sub(q, p))
                    );
                    self.tell(DefectKind::CornerOpen, body, Part::Vertex(v), None, kinds.join(", "), p, left, note);
                }
            }
            gaps[v] = gap;
        }
        gaps
    }

    /// Vertices within the tolerance of each other: found by a grid of cells the tolerance wide.
    fn coincide(&mut self, body: usize, verts: &[usize]) {
        let (m, watch) = (self.m, self.watch);
        let h = self.tol;
        if !(h > 0.0) {
            return;
        }
        let cell = |p: V3| [(p[0] / h).floor() as i64, (p[1] / h).floor() as i64, (p[2] / h).floor() as i64];
        let mut grid: HashMap<[i64; 3], Vec<usize>> = HashMap::default();
        let mut held = watch.charge("the vertices by where they are");
        for (i, &v) in watch.watched(verts.iter().enumerate()) {
            grid.entry(cell(m.vertices[v])).or_default().push(v);
            // (a cell's list has room for four at first)
            held.at(i, || map_bytes(&grid) + grid.len() * 4 * size_of::<usize>());
        }
        held.set(map_bytes(&grid) + grid.len() * 4 * size_of::<usize>());
        for &v in watch.watched(verts) {
            let p = m.vertices[v];
            let c = cell(p);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        let Some(others) = grid.get(&[c[0] + dx, c[1] + dy, c[2] + dz]) else { continue };
                        for &w in watch.watched(others) {
                            let d = norm(sub(m.vertices[w], p));
                            if w > v && d <= h {
                                let joined = watch.watched(&self.vertex_edges[v]).find(|&&e| self.vertex_edges[w].binary_search(&e).is_ok());
                                let note = match joined {
                                    Some(&e) => note!["their distance; the ends of edge ", Part::Edge(e), format!(", {:.3e} mm long", self.len[e])],
                                    None => note!["their distance; no edge joins them"],
                                };
                                self.tell(DefectKind::VerticesCoincide, body, Part::Vertex(v), Some(Part::Vertex(w)), String::new(), p, d, note);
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
    fn edges(&mut self, body: usize, edges: &[usize], gaps: &[f64]) {
        let (m, watch) = (self.m, self.watch);
        let mut held = watch.charge("the edges between two vertices");
        let mut between: HashMap<(usize, usize), Vec<usize>> = HashMap::default();
        let mut alongs: Vec<(usize, f64)> = Vec::with_capacity(edges.len());
        for (i, &e) in watch.watched(edges.iter().enumerate()) {
            held.at(i, || map_bytes(&between) + between.len() * 4 * size_of::<usize>() + vec_bytes(&alongs));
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
            for q in watch.watched(pts) {
                for &f in watch.watched(&faces) {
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
                self.tell(
                    DefectKind::EdgeOff,
                    body,
                    Part::Edge(e),
                    Some(Part::Face(f)),
                    format!("{} on {}", self.curves[e].type_name(), face.surface.type_name()),
                    p,
                    along,
                    note,
                );
            }
            alongs.push((e, along));
            // turning back: its direction at two neighbouring points more than a right angle apart
            if matches!(self.curves[e], Curve::BSpline(_) | Curve::Polyline(_))
                && let Some(w) = watch.watched(self.pts[e].windows(2)).find(|w| dot(w[0].d, w[1].d) < 0.0)
            {
                let note = "its length; its direction reverses here".to_string();
                self.tell(DefectKind::EdgeTurnsBack, body, Part::Edge(e), None, self.curves[e].type_name(), w[1].p, len, note);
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
                    self.tell(DefectKind::TangentEdge, body, Part::Edge(e), None, kinds, self.middle(e), len, note);
                }
            }
        }
        // a gap too large for an edge: at a vertex the gap is its own (from its edges' curves and its faces) and that
        // of every edge ending there (from its faces, anywhere along it: where the edge may be off its face, so may
        // its end be); each edge is held against the gaps of its two ends and its own
        let mut reach: Vec<(f64, Option<usize>)> = watch.map(gaps, |&g| (g, None));
        if held.set(map_bytes(&between) + between.len() * 4 * size_of::<usize>() + vec_bytes(&alongs) + vec_bytes(&reach)) || watch.stopped() {
            return;
        }
        for &(e, along) in watch.watched(&alongs) {
            for v in [m.edges[e].start, m.edges[e].end] {
                if let Some(r) = reach.get_mut(v)
                    && along > r.0
                {
                    *r = (along, Some(e));
                }
            }
        }
        for &(e, along) in watch.watched(&alongs) {
            let (edge, len) = (&m.edges[e], self.len[e]);
            let (gs, ge) = (reach.get(edge.start).copied().unwrap_or((0.0, None)), reach.get(edge.end).copied().unwrap_or((0.0, None)));
            let gap = along.max(gs.0).max(ge.0);
            if !(gap > self.round && GAP_MARGIN * gap > GAP_SHARE * len) {
                continue;
            }
            let (v, from) = if gs.0 >= ge.0 { (edge.start, gs.1) } else { (edge.end, ge.1) };
            let (other, p, mut note) = if along >= gs.0 && along >= ge.0 {
                (None, self.middle(e), note!["the gap of the edge from its faces"])
            } else {
                let of = match from {
                    Some(x) => note!["the gap at that vertex, where edge ", Part::Edge(x), " ends, that far from its faces"],
                    None => note!["the gap of that vertex from its edges and faces"],
                };
                (Some(Part::Vertex(v)), m.vertices[v], of)
            };
            note.0.push(format!("; the edge is {len:.3e} mm long").into());
            self.tell(DefectKind::GapPastEdge, body, Part::Edge(e), other, String::new(), p, gap, note);
        }
        // two records between the same two vertices on one curve, whose faces do not pair off round it
        let mut groups: Vec<&Vec<usize>> = watch.watched(between.values()).filter(|g| g.len() > 1).collect();
        groups.sort();
        for g in watch.watched(groups) {
            for (i, &a) in watch.watched(g.iter().enumerate()) {
                for &b in watch.watched(&g[i + 1..]) {
                    // (how far apart they lie last: every point of both is asked for it)
                    if self.side_by_side(a, b)
                        && let Some(why) = self.unpaired(a, b)
                        && let Some(apart) = self.same_curve(a, b)
                    {
                        let note = format!("its length; the two lie within {apart:.3e} mm of each other: {why}");
                        let p = self.middle(a);
                        self.tell(DefectKind::EdgeDoubled, body, Part::Edge(a), Some(Part::Edge(b)), String::new(), p, self.len[a], note);
                    }
                }
            }
        }
    }

    /// Two edges of one face that run along each other: the shorter, at points evenly along it, within the tolerance
    /// of the other for its larger part. Told of the face, by the shorter edge.
    fn overlaps(&mut self, body: usize, faces: &[usize]) {
        let (m, watch) = (self.m, self.watch);
        for &fi in watch.watched(faces) {
            let es = self.outline(fi);
            // by their boxes, a sweep along x
            let mut held = watch.charge("a face's edges by their boxes");
            let mut boxed: Vec<(V3, V3, usize)> = watch.map(&es, |&e| {
                let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
                for q in watch.watched(&self.pts[e]) {
                    for k in 0..3 {
                        lo[k] = lo[k].min(q.p[k] - self.tol);
                        hi[k] = hi[k].max(q.p[k] + self.tol);
                    }
                }
                (lo, hi, e)
            });
            if held.set(vec_bytes(&es) + vec_bytes(&boxed)) || watch.stopped() {
                return;
            }
            boxed.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]).then(a.2.cmp(&b.2)));
            for (i, a) in watch.watched(boxed.iter().enumerate()) {
                for b in watch.watched(&boxed[i + 1..]).take_while(|b| b.0[0] <= a.1[0]) {
                    if (1..3).any(|k| b.0[k] > a.1[k] || a.0[k] > b.1[k]) {
                        continue;
                    }
                    let (short, long) = if self.len[a.2] <= self.len[b.2] { (a, b) } else { (b, a) };
                    let (around, short, long) = ((long.0, long.1), short.2, long.2);
                    let Some((run, p)) = self.along(short, long, around) else { continue };
                    let f = &m.faces[fi];
                    let much = format!("how much of that edge, {:.3e} mm long, lies within the tolerance of edge ", self.len[short]);
                    let note = note![much, Part::Edge(long)];
                    self.tell(DefectKind::EdgesOverlap, body, Part::Face(fi), Some(Part::Edge(short)), f.surface.type_name(), p, run, note);
                }
            }
        }
    }

    /// How much of the edge `a` lies within the tolerance of the edge `b`, and a point in the middle of that, where it
    /// is enough for the two to run along each other. `around`: a box that holds all within the tolerance of `b`.
    fn along(&self, a: usize, b: usize, around: (V3, V3)) -> Option<(f64, V3)> {
        let watch = self.watch;
        let len = self.len[a];
        if !(len > ALONG_LEAST * self.tol) {
            return None;
        }
        // most edges only meet at a corner: all but a point or two of the one is off the other's box
        let off = |p: V3| (0..3).any(|k| p[k] < around.0[k] - self.round || p[k] > around.1[k] + self.round);
        let by = |p: V3| {
            watch.watched(self.pts[b].windows(2)).filter(|w| !w[1].joint).any(|w| {
                let (d, q) = (sub(w[1].p, w[0].p), sub(p, w[0].p));
                let l2 = dot(d, d);
                norm(sub(q, scale(d, if l2 > 0.0 { (dot(q, d) / l2).clamp(0.0, 1.0) } else { 0.0 }))) <= self.tol
            })
        };
        // the middles of ALONG equal pieces of it
        let mut near: Vec<V3> = Vec::new();
        let (mut gone, mut k) = (0.0, 0usize);
        for w in watch.watched(self.pts[a].windows(2)).filter(|w| !w[1].joint) {
            let step = norm(sub(w[1].p, w[0].p));
            while k < ALONG && (k as f64 + 0.5) * len / ALONG as f64 <= gone + step {
                let t = if step > 0.0 { ((k as f64 + 0.5) * len / ALONG as f64 - gone) / step } else { 0.0 };
                let p = add(w[0].p, scale(sub(w[1].p, w[0].p), t));
                if !off(p) && by(p) {
                    near.push(p);
                }
                k += 1;
                // too few left to make it enough
                if ((near.len() + ALONG - k) as f64) < ALONG_SHARE * ALONG as f64 {
                    return None;
                }
            }
            gone += step;
        }
        let run = len * near.len() as f64 / ALONG as f64;
        (near.len() as f64 >= ALONG_SHARE * ALONG as f64 && run > ALONG_LEAST * self.tol).then(|| near.get(near.len() / 2).map(|&p| (run, p)))?
    }

    /// Edges that cannot be followed on the surface of a face they bound: between two points of the edge however near
    /// each other, the surface halfway between their feet (in its parameters) lies off the edge by more than the
    /// tolerance. On one sheet it comes to the edge as the two points do; where the feet lie on two sheets it does not.
    fn jumps(&mut self, body: usize, faces: &[usize]) {
        let (m, watch) = (self.m, self.watch);
        for &fi in watch.watched(faces) {
            let f = &m.faces[fi];
            let Some(feet) = Feet::of(&f.surface, self.tol, watch) else { continue };
            let es = self.outline(fi);
            for e in watch.watched(es) {
                let Some((d, p, n)) = self.jump(e, &feet) else { continue };
                let note = format!(
                    "how far the surface between the two feet lies from the edge; {n} {} along the edge, {:.3e} mm long",
                    if n == 1 { "jump" } else { "jumps" },
                    self.len[e]
                );
                self.tell(DefectKind::EdgeJumps, body, Part::Face(fi), Some(Part::Edge(e)), f.surface.type_name(), p, d, note);
            }
        }
    }

    /// The largest jump of the edge's feet on a surface, where it is, and how many there are; None for none.
    fn jump(&self, e: usize, feet: &Feet) -> Option<(f64, V3, usize)> {
        let (pts, c) = (&self.pts[e], &self.curves[e]);
        let every = pts.len().div_ceil(FEET).max(1);
        let mut found: Option<(f64, V3, usize)> = None;
        let mut last: Option<(f64, [f64; 2])> = None;
        for (k, q) in self.watch.watched(pts.iter().enumerate()) {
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
        let (m, watch) = (self.m, self.watch);
        let mid = self.midway(a)?;
        let t = normalize(mid.d);
        let near = watch.watched(&self.pts[b]).min_by(|p, q| norm(sub(p.p, mid.p)).total_cmp(&norm(sub(q.p, mid.p))))?;
        let against = dot(near.d, t) < 0.0;
        let (x, len) = (perp(t), self.len[a]);
        let y = cross(t, x);
        // (the angle it leaves at, whether the solid follows it round the edge, the direction it leaves in)
        let mut round: Vec<(f64, bool, V3)> = Vec::new();
        for (e, turned) in [(a, false), (b, against)] {
            for &f in watch.watched(&self.edge_faces[e]) {
                let face = &m.faces[f];
                // (on a torus whose tube reaches its axis the side is not the surface's own)
                let spindle = matches!(face.surface, Surface::Torus { major, minor, .. } if major <= minor);
                let Some((_, n)) = off(&face.surface, mid.p).filter(|_| !spindle) else {
                    return Some("its faces are not all on surfaces their sides can be told on".into());
                };
                let n = if face.same_sense { n } else { scale(n, -1.0) };
                for &(used, fwd) in watch.watched(self.loops[f].iter().flat_map(|lp| &lp.uses)) {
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
        for i in watch.indices(round.len()) {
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

    /// Whether the middle of each of two edges lies beside the other's own stretch of its curve: two arcs of one circle
    /// between the same ends, or the two parts of any closed curve, are not one edge.
    fn side_by_side(&self, a: usize, b: usize) -> bool {
        let watch = self.watch;
        [(a, b), (b, a)].into_iter().all(|(x, y)| {
            // the other's stretch as a polygon through its points sags from its curve by at most 3% of a step
            let mid = self.middle(x);
            let ps = &self.pts[y];
            let step = watch.watched(ps.windows(2)).map(|w| norm(sub(w[1].p, w[0].p))).fold(0.0, f64::max);
            let near = watch.watched(ps.windows(2)).map(|w| segment_distance(mid, w[0].p, w[1].p)).fold(f64::INFINITY, f64::min);
            near <= self.tol + 0.03 * step
        })
    }

    /// How far apart two edges [`Ck::side_by_side`] lie, where that is within the tolerance all along: every point of each
    /// within it of the other's curve.
    fn same_curve(&self, a: usize, b: usize) -> Option<f64> {
        let watch = self.watch;
        let mut apart = 0.0f64;
        for (x, y) in [(a, b), (b, a)] {
            for q in watch.watched(&self.pts[x]) {
                let (near, _) = param(&self.curves[y], q.p, watch).and_then(|t| at(&self.curves[y], t))?;
                apart = apart.max(norm(sub(q.p, near)));
                if apart > self.tol {
                    return None;
                }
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
    fn meetings(&mut self, body: usize, faces: &[usize], edges: &[usize], charts: &HashMap<usize, Chart>, gaps: &[f64]) {
        let (m, watch) = (self.m, self.watch);
        let mut held = watch.charge("the edges' boxes");
        let boxes = self.boxes(edges);
        if held.set(vec_bytes(&boxes)) {
            return;
        }
        let Some(tree) = Tree::new(&boxes, watch) else { return };
        let mut found: BTreeMap<(usize, usize), (f64, V3, usize)> = BTreeMap::new();
        let mut near = Vec::new();
        for &fi in watch.watched(faces) {
            let f = &m.faces[fi];
            let Some(ch) = charts.get(&fi) else { continue };
            if off(&f.surface, [0.0; 3]).is_none() {
                continue;
            }
            let Some(((lo, hi), own)) = self.reach(fi) else { continue };
            let mut corners: Vec<usize> = watch.watched(&own).flat_map(|&e| [m.edges[e].start, m.edges[e].end]).collect();
            corners.sort_unstable();
            corners.dedup();
            near.clear();
            tree.query(lo, hi, &mut near);
            for &k in watch.watched(&near) {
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
                let shares = |a: usize| watch.watched(&self.loops[a]).any(|lp| watch.watched(&lp.uses).any(|u| own.binary_search(&u.0).is_ok()));
                let mut with: Vec<usize> = watch.watched(&self.edge_faces[e]).copied().filter(|&a| !shares(a)).collect();
                if with.is_empty() {
                    with.extend(self.edge_faces[e].first());
                }
                for a in watch.watched(with) {
                    let key = (a.min(fi), a.max(fi));
                    if found.get(&key).is_none_or(|x| depth > x.0) {
                        found.insert(key, (depth, p, e));
                    }
                }
            }
        }
        for ((a, b), (depth, p, e)) in watch.watched(found) {
            let (fa, fb) = (&m.faces[a], &m.faces[b]);
            let kind = if depth > self.tol { DefectKind::FacesCross } else { DefectKind::FacesTouch };
            let kinds = format!("{}, {}", fa.surface.type_name(), fb.surface.type_name());
            let note = note!["how far edge ", Part::Edge(e), " passes through the other face's surface"];
            self.tell(kind, body, Part::Face(a), Some(Part::Face(b)), kinds, p, depth, note);
        }
    }

    /// The box round each edge's points.
    fn boxes(&self, edges: &[usize]) -> Vec<(V3, V3)> {
        self.watch.map(edges, |&e| {
            let mut b = Bbox::default();
            for q in self.watch.watched(&self.pts[e]) {
                b.add(q.p);
            }
            b.get().unwrap_or(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]))
        })
    }

    /// A face's box, wider by the tolerance, and its own edges in order: the box is its edges' (a face on a plane,
    /// cylinder or cone lies within its boundary's box), a sphere's or torus's whole.
    fn reach(&self, fi: usize) -> Option<((V3, V3), Vec<usize>)> {
        let mut bb = Bbox::default();
        let mut own: Vec<usize> = Vec::new();
        for lp in self.watch.watched(&self.loops[fi]) {
            for &(e, _) in self.watch.watched(&lp.uses) {
                own.push(e);
                for q in self.watch.watched(&self.pts[e]) {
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
        let watch = self.watch;
        let mut least = f64::INFINITY;
        for &e in watch.watched(own) {
            let ps = &self.pts[e];
            let sag = if ps.len() > 2 { 0.03 } else { 0.0 };
            let polygon = watch
                .watched(ps.windows(2))
                .map(|w| segment_distance(p, w[0].p, w[1].p) - sag * norm(sub(w[1].p, w[0].p)))
                .fold(f64::INFINITY, f64::min);
            let curve = param(&self.curves[e], p, watch).and_then(|t| at(&self.curves[e], t)).map_or(0.0, |(q, _)| norm(sub(p, q)));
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
        let (m, watch) = (self.m, self.watch);
        // every body's edges, each with its body (an edge two bodies name is the first's)
        let mut body_of = vec![usize::MAX; m.edges.len()];
        let mut edges: Vec<usize> = Vec::new();
        // and every face's body, the first that has it
        let mut body_of_face: Vec<Option<usize>> = vec![None; m.faces.len()];
        for (k, j) in watch.watched(judged.iter().enumerate()) {
            for &f in watch.watched(&j.faces) {
                body_of_face[f].get_or_insert(j.body);
            }
            for &e in watch.watched(&j.edges) {
                if body_of[e] == usize::MAX {
                    body_of[e] = k;
                    edges.push(e);
                }
            }
        }
        let mut held = watch.charge("the edges' boxes");
        let boxes = self.boxes(&edges);
        if held.set(vec_bytes(&boxes) + vec_bytes(&edges) + vec_bytes(&body_of) + vec_bytes(&body_of_face)) {
            return;
        }
        let Some(tree) = Tree::new(&boxes, watch) else { return };
        let mut found: BTreeMap<(usize, usize), (f64, V3, usize)> = BTreeMap::new();
        let mut near = Vec::new();
        for (k, j) in watch.watched(judged.iter().enumerate()) {
            for &fi in watch.watched(&j.faces) {
                let f = &m.faces[fi];
                let Some(ch) = j.charts.get(&fi) else { continue };
                if off(&f.surface, [0.0; 3]).is_none() {
                    continue;
                }
                let Some(((lo, hi), own)) = self.reach(fi) else { continue };
                near.clear();
                tree.query(lo, hi, &mut near);
                for &n in watch.watched(&near) {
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
        for ((a, b), (depth, p, e)) in watch.watched(found) {
            let (fa, fb) = (&m.faces[a], &m.faces[b]);
            let kinds = format!("{}, {}", fa.surface.type_name(), fb.surface.type_name());
            let note = note!["how far edge ", Part::Edge(e), " passes through the face of the other body, ", Part::Body(body_of_face[b])];
            self.tell(DefectKind::BodiesCross, body_of_face[a], Part::Face(a), Some(Part::Face(b)), kinds, p, depth, note);
        }
    }

    /// Where edge `e` meets a face it does not bound, and how deep: the deepest of its crossings of the face's
    /// surface inside the face (the lesser of how far it goes on each side of the crossing), or a point where it
    /// comes within the tolerance of the surface inside the face (depth 0). `from_start` and `from_end`: the edge
    /// starts or ends at a vertex of the face, on its surface within that distance; the stretch from there that
    /// stays so near is the vertex's own meeting.
    fn meets(&self, e: usize, s: &Surface, ch: &Chart, from_start: Option<f64>, from_end: Option<f64>) -> Option<(f64, V3)> {
        let watch = self.watch;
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
        let d: Vec<f64> = watch.map(pts, |q| off(s, q.p).map_or(f64::NAN, |x| x.0));
        if watch.stopped() {
            return None;
        }
        let (mut lo, mut hi) = (0, pts.len());
        if let Some(r) = from_start {
            while lo < hi && !watch.ticks(1) && d[lo].abs() <= r {
                lo += 1;
            }
        }
        if let Some(r) = from_end {
            while hi > lo && !watch.ticks(1) && d[hi - 1].abs() <= r {
                hi -= 1;
            }
        }
        let mut best: Option<(f64, V3)> = None;
        let mut take = |depth: f64, p: V3| {
            if ch.holds(p, watch) == Some(true) && best.is_none_or(|b| depth > b.0) {
                best = Some((depth, p));
            }
        };
        // crossings: the surface's side changes from one point to the next that is off the surface (points on it
        // exactly lie between)
        let mut crossed = vec![false; pts.len()];
        let mut last: Option<usize> = None;
        for k in watch.watched(lo..hi) {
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
            for c in watch.watched(&mut crossed[i..=k]) {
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
            let before = watch.watched((0..=i).rev()).take_while(|&j| d[j] * d[i] > 0.0).map(|j| d[j].abs()).fold(0.0, f64::max);
            let after = watch.watched(k..pts.len()).take_while(|&j| d[j] * d[k] > 0.0).map(|j| d[j].abs()).fold(0.0, f64::max);
            take(before.min(after), p);
        }
        // touches: a stretch within the tolerance of the surface that does not cross it
        let mut i = lo;
        while i < hi && !watch.ticks(1) {
            if !(d[i].abs() <= self.tol) {
                i += 1;
                continue;
            }
            let start = i;
            while i < hi && !watch.ticks(1) && d[i].abs() <= self.tol {
                i += 1;
            }
            if watch.watched(start..i).any(|k| crossed[k]) {
                continue;
            }
            let least = watch.watched(start..i).min_by(|&x, &y| d[x].abs().total_cmp(&d[y].abs())).unwrap_or(start);
            for k in [start, least, i.saturating_sub(1)] {
                take(0.0, pts[k].p);
            }
        }
        best
    }
}

/// A loop's length, through its points.
fn extent(ps: &[V3], watch: &Watch) -> f64 {
    watch.indices(ps.len()).map(|i| norm(sub(ps[(i + 1) % ps.len()], ps[i]))).sum()
}

fn turns(n: i32) -> String {
    match n {
        0 => "not".into(),
        1 | -1 => "once".into(),
        n => format!("{} times", n.abs()),
    }
}

/// Whether a mesh passes through itself within `r` of `p` (asked where the faces of the solid made from it pass
/// through each other, to tell whether the mesh does so there itself): two of its facets with a corner in that reach that
/// share no corner, an edge of one through the inside of the other. An edge that meets the other's outline is not
/// counted, through it or not: facets that only touch meet each other's outlines too. No once the watch says to stop.
pub fn mesh_crosses(mesh: &Mesh, p: V3, r: f64, watch: &Watch) -> bool {
    let mut held = watch.charge("the facets near a point");
    let near: Vec<[[f64; 3]; 3]> = watch
        .indices(mesh.count)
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
    let boxes: Vec<(V3, V3)> = watch.map(&near, |c| {
        let span = |k: usize| c.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), q| (lo.min(q[k]), hi.max(q[k])));
        let s = [span(0), span(1), span(2)];
        (s.map(|x| x.0), s.map(|x| x.1))
    });
    if held.set(vec_bytes(&near) + vec_bytes(&boxes)) {
        return false;
    }
    // an edge runs through the inside of a facet only where their boxes meet, to within the rounding of where it does
    let Some(tree) = Tree::new(&boxes, watch) else { return false };
    let slack = 1e-6 * mesh.diagonal;
    let mut met = Vec::new();
    watch.watched(near.iter().enumerate()).any(|(i, a)| {
        met.clear();
        tree.query(boxes[i].0.map(|x| x - slack), boxes[i].1.map(|x| x + slack), &mut met);
        watch.watched(&met).any(|&j| j > i && !a.iter().any(|q| near[j].contains(q)) && (pierces(a, &near[j]) || pierces(&near[j], a)))
    })
}

#[cfg(test)]
#[path = "checks_tests.rs"]
mod tests;
