//! A solid in memory ([`Brep`]) as its checks see it: the same model its STEP file reads back as, made without the file.
//!
//! What a file of the solid holds is settled here first ([`lay`]), for the file's writer and for the model alike: the
//! seams given to the faces that wind round their surfaces ([`seal`]), and what must be left out for the rest to be
//! valid STEP (a number not finite, an edge with no vertex, ..: [`Omitted`]).
//!
//! The model ([`of_brep`]) is then what a reader makes of that file, number for number: every real rounded to the
//! digits a file gives it ([`filed`]), every direction made unit from those, and vertices, edges and faces in the order
//! a reader meets them, body by body (a vertex or edge two bodies share is one of each). So what the checks find in it
//! they find in the file. Beside the model, each part's faces of the solid ([`Made::faces_at`]), to say which of them a
//! defect lies at.

use super::super::brep::seams::{Sealed, seal};
use super::super::brep::{Brep, EdgeCurve, FaceSurface, Frame};
use super::super::geom::{V3, add, cross, dot, finite3, norm, perp, scale, sub};
use super::super::hashing::HashMap;
use super::super::nurbs::extrusion_of;
use super::super::watch::{Error, Watch, map_bytes, vec_bytes};
use super::{BSplineCurve, BSplineSurface, Body, Bound, Curve, Edge, Face, Loop, Model, Part, Shell, Surface};
use std::collections::BTreeMap;
use std::f64::consts::FRAC_PI_2;
use std::fmt::{self, Display, Write};

/// The seams a solid was given: seam edges added to faces that wind round their surface, and the faces winding
/// round theirs that no seam was found for (left with their loops alone, as legal STEP; a reader adds their
/// seams itself).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seams {
    pub added: usize,
    pub left: usize,
}

/// What a STEP file leaves out of the solid it is written from: the least that keeps the file
/// valid STEP, whatever the model holds. A solid [`Brep::faults`] finds nothing wrong with loses nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Omitted {
    /// Vertices, curves and surfaces left out for a number in them that is not finite, and the tolerance.
    pub not_finite: usize,
    /// Edges' curves that cannot be written: a number not finite, a direction of no length, a frame's reference
    /// direction along its axis, a radius not positive, a line's length negative, a B-spline record that is not well
    /// formed (its degree, control points, knots and their multiplicities as STEP asks).
    pub curves: usize,
    /// Faces' surfaces that cannot be written: as curves; a cone's radius negative or its half angle outside
    /// (0, pi/2), a torus's radii not positive, a B-spline surface whose net is not its two counts' product or
    /// whose knots either way are not formed as a curve's must be.
    pub surfaces: usize,
    /// Edges not written: a vertex or the curve it names missing or not written.
    pub edges: usize,
    /// Loops not written: empty, or naming an edge not written. The face keeps the others.
    pub loops: usize,
    /// Faces not written: their surface not written, none of their loops written, no loop on a surface that is not
    /// closed (a whole sphere or torus has none), or their shell missing or not written.
    pub faces: usize,
    /// Shells not written: their body missing, a second outer shell of it, a void of a body not written, or no face
    /// written.
    pub shells: usize,
    /// Bodies with no solid written: no outer shell written, or no shell at all.
    pub bodies: usize,
    /// The tolerance is not finite and positive: the file's uncertainty is [`FALLBACK_TOLERANCE`] instead.
    pub tolerance: bool,
    /// No solid at all: the file holds the shape's representation with its placement alone.
    pub no_solid: bool,
}

/// The file's uncertainty when the solid's tolerance is not finite and positive.
pub const FALLBACK_TOLERANCE: f64 = 1e-6;

impl Omitted {
    /// Nothing left out.
    pub fn is_empty(&self) -> bool {
        *self == Omitted::default()
    }
}

impl Display for Omitted {
    /// What was left out, the counts that are not 0: "3 edges, 1 loop, 2 faces (2 numbers not finite)"; empty when
    /// nothing was.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let counts = [
            (self.bodies, "body", "bodies"),
            (self.shells, "shell", "shells"),
            (self.faces, "face", "faces"),
            (self.loops, "loop", "loops"),
            (self.edges, "edge", "edges"),
            (self.surfaces, "surface", "surfaces"),
            (self.curves, "curve", "curves"),
        ];
        let mut parts: Vec<String> =
            counts.iter().filter(|c| c.0 > 0).map(|&(n, one, many)| format!("{n} {}", if n == 1 { one } else { many })).collect();
        if self.tolerance {
            parts.push(format!("the tolerance ({FALLBACK_TOLERANCE:.15E} written)"));
        }
        if self.no_solid {
            parts.push("every solid".into());
        }
        write!(f, "{}", parts.join(", "))?;
        match self.not_finite {
            0 => Ok(()),
            1 => write!(f, " (1 number not finite)"),
            n => write!(f, " ({n} numbers not finite)"),
        }
    }
}

/// Why a value cannot be written.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Unwritable {
    /// A number in it is not finite.
    NotFinite,
    /// Otherwise not what STEP takes.
    Malformed,
}

fn finite(ok: bool) -> Result<(), Unwritable> {
    if ok { Ok(()) } else { Err(Unwritable::NotFinite) }
}

fn formed(ok: bool) -> Result<(), Unwritable> {
    if ok { Ok(()) } else { Err(Unwritable::Malformed) }
}

/// A DIRECTION: of some length.
fn direction(d: V3) -> Result<(), Unwritable> {
    finite(finite3(d))?;
    formed(norm(d) > 0.0)
}

/// An AXIS2_PLACEMENT_3D: its directions of some length, the reference direction not along the axis.
fn placement(f: &Frame) -> Result<(), Unwritable> {
    finite(finite3(f.origin))?;
    direction(f.axis)?;
    direction(f.ref_dir)?;
    formed(norm(cross(f.axis, f.ref_dir)) > 1e-12 * norm(f.axis) * norm(f.ref_dir))
}

/// A length that must be positive (a radius).
fn length(x: f64) -> Result<(), Unwritable> {
    finite(x.is_finite())?;
    formed(x > 0.0)
}

fn surface_writable(s: &FaceSurface, watch: &Watch) -> Result<(), Unwritable> {
    match s {
        FaceSurface::Plane { frame } => placement(frame),
        FaceSurface::Cylinder { frame, radius } | FaceSurface::Sphere { frame, radius } => {
            placement(frame)?;
            length(*radius)
        }
        FaceSurface::Cone { frame, radius, half_angle } => {
            placement(frame)?;
            finite(radius.is_finite() && half_angle.is_finite())?;
            formed(*radius >= 0.0 && *half_angle > 0.0 && *half_angle < FRAC_PI_2)
        }
        FaceSurface::Torus { frame, major, minor } => {
            placement(frame)?;
            length(*major)?;
            length(*minor)
        }
        FaceSurface::BSpline { degree, count, control, knots } => {
            finite(watch.watched(control).all(|&p| finite3(p)) && watch.watched(knots.iter().flatten()).all(|k| k.is_finite()))?;
            // STEP's B_SPLINE_SURFACE_WITH_KNOTS: each way as a B-spline curve's knots, and the control points a
            // full net of count[0] rows of count[1]
            formed(count[0].checked_mul(count[1]) == Some(control.len()))?;
            knots_formed(degree[0], count[0], &knots[0], watch)?;
            knots_formed(degree[1], count[1], &knots[1], watch)
        }
    }
}

/// A B-spline's degree `d` and knots for `n` control points as STEP asks: a degree of at least 1, more control
/// points than it, as many knots as they and the degree ask, the knots going up, each distinct knot's multiplicity
/// at most the degree + 1 at the ends and the degree inside.
fn knots_formed(d: usize, n: usize, knots: &[f64], watch: &Watch) -> Result<(), Unwritable> {
    formed(d >= 1 && n > d && n.checked_add(d + 1) == Some(knots.len()))?;
    formed(watch.watched(knots.windows(2)).all(|w| w[0] <= w[1]))?;
    let mult = multiplicities(knots, watch);
    let last = mult.len().saturating_sub(1);
    formed(mult.len() >= 2 && watch.watched(mult.iter().enumerate()).all(|(i, &(_, m))| m <= if i == 0 || i == last { d + 1 } else { d }))
}

fn curve_writable(c: &EdgeCurve, watch: &Watch) -> Result<(), Unwritable> {
    match c {
        EdgeCurve::Line { origin, dir, length } => {
            finite(finite3(*origin) && length.is_finite())?;
            direction(*dir)?;
            formed(*length >= 0.0)
        }
        EdgeCurve::Circle { frame, radius } => {
            placement(frame)?;
            length(*radius)
        }
        EdgeCurve::BSpline { degree, control, knots } => {
            finite(watch.watched(control).all(|&p| finite3(p)) && watch.watched(knots).all(|k| k.is_finite()))?;
            // STEP's B_SPLINE_CURVE_WITH_KNOTS
            knots_formed(*degree, control.len(), knots, watch)
        }
    }
}

/// The distinct knots, each with its multiplicity.
pub fn multiplicities(knots: &[f64], watch: &Watch) -> Vec<(f64, usize)> {
    let mut out: Vec<(f64, usize)> = Vec::new();
    for &k in watch.watched(knots) {
        match out.last_mut() {
            Some((u, m)) if *u == k => *m += 1,
            _ => out.push((k, 1)),
        }
    }
    out
}

/// A solid sealed, and which of its parts a file of it holds ([`lay`]).
pub struct Laid<'a> {
    /// The solid with its seams.
    pub sealed: Sealed<'a>,
    /// Whether each sealed edge is written.
    pub edge_ok: Vec<bool>,
    /// Whether each face is written, and its loops that are (indices into the sealed ones).
    pub face_ok: Vec<bool>,
    pub kept: Vec<Vec<usize>>,
    /// Each body written: its outer shell, or the open sheet it is, and its voids (the solid's shells' indices), in the
    /// bodies' order.
    pub solids: Vec<(usize, Vec<usize>)>,
    /// The distance the file states it is accurate to.
    pub tolerance: f64,
    pub omitted: Omitted,
}

impl Laid<'_> {
    /// The seams the solid was given.
    pub fn seams(&self) -> Seams {
        Seams { added: self.sealed.seams, left: self.sealed.left }
    }

    /// Each sealed edge's faces of the solid, ascending (a seam's: the face it closes), those not written too.
    pub fn edge_faces(&self, watch: &Watch) -> Vec<Vec<usize>> {
        let mut out: Vec<Vec<usize>> = vec![Vec::new(); self.sealed.edges.len()];
        for (fi, loops) in watch.watched(self.sealed.loops.iter().enumerate()) {
            for &(e, _) in watch.watched(loops.iter().flatten()) {
                if let Some(at) = out.get_mut(e)
                    && at.last() != Some(&fi)
                {
                    at.push(fi);
                }
            }
        }
        out
    }
}

/// What a file of the solid holds: its parts that can be written, sealed (`seamed`: with seams; else as they are).
/// Stopped by `watch`, it is not whole: the caller checks the watch first.
pub fn lay<'a>(brep: &'a Brep, seamed: bool, watch: &'a Watch<'a>) -> Laid<'a> {
    let mut om = Omitted::default();
    let mut count = |bad: Unwritable, kind: &mut usize| {
        *kind += 1;
        if bad == Unwritable::NotFinite {
            om.not_finite += 1;
        }
    };
    // the faces whose surface can be written: the others are neither seamed nor written
    let mut surfaces = 0;
    let surface_ok: Vec<bool> = watch.map(&brep.faces, |f| surface_writable(&f.surface, watch).map_err(|bad| count(bad, &mut surfaces)).is_ok());
    let sealed = seal(brep, seamed, &surface_ok, watch);
    // the vertices and curves that can be written (a seam's own are), and so the edges: an edge naming a vertex or
    // curve the solid has not or that cannot be written is not written, a loop naming such an edge is left out of its
    // face, and a face left with none of the loops it had is left out: never a reference to nothing
    let mut curves = 0;
    let curve_ok: Vec<bool> = watch.map(&sealed.curves, |c| curve_writable(c.curve(), watch).map_err(|bad| count(bad, &mut curves)).is_ok());
    let vertex_ok: Vec<bool> = watch.map(&sealed.vertices, |&p| finite3(p));
    om.not_finite += watch.watched(&vertex_ok).filter(|ok| !**ok).count();
    (om.surfaces, om.curves) = (surfaces, curves);
    let ok = |flags: &[bool], i: usize| flags.get(i).copied().unwrap_or(false);
    let edge_ok: Vec<bool> = watch.map(&sealed.edges, |e| ok(&vertex_ok, e.start) && ok(&vertex_ok, e.end) && ok(&curve_ok, e.curve));
    om.edges = watch.watched(&edge_ok).filter(|ok| !**ok).count();
    // each face's loops written, and whether it can be: on its surface, by loops or as the whole of a closed one
    let mut kept: Vec<Vec<usize>> = Vec::with_capacity(brep.faces.len());
    let mut face_ok: Vec<bool> = Vec::with_capacity(brep.faces.len());
    for (fi, (f, loops)) in watch.watched(brep.faces.iter().zip(&sealed.loops).enumerate()) {
        let written = |lp: &Vec<(usize, bool)>| !lp.is_empty() && watch.watched(lp).all(|&(e, _)| ok(&edge_ok, e));
        let lps: Vec<usize> = watch.watched(loops.iter().enumerate()).filter(|(_, lp)| written(lp)).map(|(i, _)| i).collect();
        om.loops += loops.len() - lps.len();
        let whole = loops.is_empty() && matches!(f.surface, FaceSurface::Sphere { .. } | FaceSurface::Torus { .. });
        face_ok.push(ok(&surface_ok, fi) && (!lps.is_empty() || whole));
        kept.push(lps);
    }
    // each body's outer shell (its first) and voids, by body; a shell of a body the solid has not, or a second outer
    // shell of one, is not written
    let mut shell_faces = vec![0usize; brep.shells.len()];
    for (f, _) in watch.watched(brep.faces.iter().zip(&face_ok)).filter(|(_, ok)| **ok) {
        if let Some(n) = shell_faces.get_mut(f.shell) {
            *n += 1;
        }
    }
    let mut by_body: BTreeMap<usize, (Option<usize>, Vec<usize>)> = BTreeMap::new();
    for (s, sh) in watch.watched(brep.shells.iter().enumerate()).filter(|(_, sh)| sh.body < brep.bodies) {
        let (outer, voids) = by_body.entry(sh.body).or_default();
        if sh.void {
            voids.push(s);
        } else if outer.is_none() {
            *outer = Some(s);
        }
    }
    // a body's shells written when its outer shell has a face, each with one
    let has_face = |s: &usize| shell_faces.get(*s).is_some_and(|&n| n > 0);
    let mut shell_ok = vec![false; brep.shells.len()];
    let mut solids: Vec<(usize, Vec<usize>)> = Vec::new();
    for (outer, voids) in watch.watched(by_body.values()) {
        let Some(outer) = outer.filter(has_face) else { continue };
        let voids: Vec<usize> = watch.watched(voids).copied().filter(has_face).collect();
        for &s in watch.watched(std::iter::once(&outer).chain(&voids)) {
            if let Some(x) = shell_ok.get_mut(s) {
                *x = true;
            }
        }
        solids.push((outer, voids));
    }
    om.bodies = brep.bodies.saturating_sub(solids.len());
    om.shells = watch.watched(&shell_ok).filter(|ok| !**ok).count();
    for (f, x) in watch.watched(brep.faces.iter().zip(face_ok.iter_mut())) {
        *x &= ok(&shell_ok, f.shell);
    }
    om.faces = watch.watched(&face_ok).filter(|ok| !**ok).count();
    om.no_solid = solids.is_empty();
    let tolerance = if brep.tolerance.is_finite() && brep.tolerance > 0.0 {
        brep.tolerance
    } else {
        om.tolerance = true;
        om.not_finite += usize::from(!brep.tolerance.is_finite());
        FALLBACK_TOLERANCE
    };
    Laid { sealed, edge_ok, face_ok, kept, solids, tolerance, omitted: om }
}

/// The circles bounding a face that is the whole of a torus, from the point where both start (its outermost, along the
/// reference direction): the parallel round the axis and the meridian round the tube, each run the way its parameter
/// grows (the meridian's axis, the reference direction cross the axis).
pub fn whole_torus(frame: &Frame, major: f64, minor: f64) -> (V3, EdgeCurve, EdgeCurve) {
    let parallel = EdgeCurve::Circle { frame: *frame, radius: major + minor };
    let tube = Frame { origin: add(frame.origin, scale(frame.ref_dir, major)), axis: cross(frame.ref_dir, frame.axis), ref_dir: frame.ref_dir };
    (add(frame.origin, scale(frame.ref_dir, major + minor)), parallel, EdgeCurve::Circle { frame: tube, radius: minor })
}

/// The vertex bounding a face that is the whole of a sphere: its pole.
pub fn whole_sphere(frame: &Frame, radius: f64) -> V3 {
    add(frame.origin, scale(frame.axis, radius))
}

/// `x` as a file gives it: rounded to sixteen significant digits, no zero negative.
pub fn filed(x: f64) -> f64 {
    // room for the longest (a sign, a point, sixteen digits, E-308) at once: every number of the solid comes by here
    let mut digits = String::with_capacity(24);
    if x == 0.0 || write!(digits, "{x:.15E}").is_err() { 0.0 } else { digits.parse().unwrap_or(x) }
}

fn filed3(p: V3) -> V3 {
    p.map(filed)
}

/// A direction as read from a file: rounded, and made unit.
fn filed_dir(d: V3) -> V3 {
    let d = filed3(d);
    scale(d, 1.0 / norm(d))
}

/// A placement's frame from its axis and a direction toward its reference direction (made square to the axis; any
/// square direction where it is along the axis or absent), as a reader takes them.
pub fn frame_of(origin: V3, axis: V3, toward: Option<V3>) -> Frame {
    let along = |t: V3| sub(t, scale(axis, dot(t, axis)));
    let r = toward.map(along).filter(|r| norm(*r) > 1e-12).unwrap_or_else(|| perp(axis));
    Frame { origin, axis, ref_dir: scale(r, 1.0 / norm(r)) }
}

fn filed_frame(f: &Frame) -> Frame {
    frame_of(filed3(f.origin), filed_dir(f.axis), Some(filed_dir(f.ref_dir)))
}

fn curve_of(c: &EdgeCurve, watch: &Watch) -> Curve {
    match c {
        EdgeCurve::Line { origin, dir, .. } => Curve::Line { origin: filed3(*origin), dir: filed_dir(*dir) },
        EdgeCurve::Circle { frame, radius } => Curve::Circle { frame: filed_frame(frame), radius: filed(*radius) },
        EdgeCurve::BSpline { degree, control, knots } => Curve::BSpline(BSplineCurve {
            degree: *degree,
            control: watch.map(control, |&p| filed3(p)),
            weights: None,
            knots: watch.map(knots, |&k| filed(k)),
        }),
    }
}

fn surface_of(s: &FaceSurface, watch: &Watch) -> Surface {
    match s {
        FaceSurface::Plane { frame } => Surface::Plane { frame: filed_frame(frame) },
        FaceSurface::Cylinder { frame, radius } => Surface::Cylinder { frame: filed_frame(frame), radius: filed(*radius) },
        FaceSurface::Cone { frame, radius, half_angle } => {
            Surface::Cone { frame: filed_frame(frame), radius: filed(*radius), half_angle: filed(*half_angle) }
        }
        FaceSurface::Sphere { frame, radius } => Surface::Sphere { frame: filed_frame(frame), radius: filed(*radius) },
        FaceSurface::Torus { frame, major, minor } => Surface::Torus { frame: filed_frame(frame), major: filed(*major), minor: filed(*minor) },
        FaceSurface::BSpline { degree, count, control, knots } => match extrusion_of(*degree, *count, control) {
            Some(along) => Surface::Extrusion {
                profile: Box::new(curve_of(&swept_profile(degree[0], control, &knots[0], watch), watch)),
                along: scale(filed_dir(along), filed(norm(along))),
            },
            None => Surface::BSpline(BSplineSurface {
                u_degree: degree[0],
                v_degree: degree[1],
                control: watch.watched(control.chunks(count[1].max(1))).map(|row| watch.map(row, |&p| filed3(p))).collect(),
                weights: None,
                u_knots: watch.map(&knots[0], |&k| filed(k)),
                v_knots: watch.map(&knots[1], |&k| filed(k)),
            }),
        },
    }
}

/// The profile of a linear extrusion given as a net of two rows along v: the first of them.
pub fn swept_profile(degree: usize, control: &[V3], knots: &[f64], watch: &Watch) -> EdgeCurve {
    EdgeCurve::BSpline { degree, control: watch.watched(control.iter().step_by(2)).copied().collect(), knots: knots.to_vec() }
}

/// A solid's model ([`of_brep`]), and the solid's faces its parts belong to.
pub struct Made {
    pub model: Model,
    pub seams: Seams,
    pub omitted: Omitted,
    /// Each model face's face of the solid.
    faces: Vec<usize>,
    /// Each model edge's and vertex's faces of the solid, ascending.
    edges: Vec<Vec<usize>>,
    vertices: Vec<Vec<usize>>,
}

impl Made {
    /// The solid's faces (`Brep::faces`' indices, ascending) a part of the model belongs to: a face, that face; an
    /// edge, the faces either side of it; a vertex, the faces round it. A seam's edge and vertices belong to the face
    /// it closes, an edge a seam split to the faces of the edge it was. None for a body, and for a part the model has
    /// not.
    pub fn faces_at(&self, part: Part) -> &[usize] {
        match part {
            Part::Body(_) => &[],
            Part::Face(f) => self.faces.get(f).map_or(&[], std::slice::from_ref),
            Part::Edge(e) => self.edges.get(e).map_or(&[], Vec::as_slice),
            Part::Vertex(v) => self.vertices.get(v).map_or(&[], Vec::as_slice),
        }
    }
}

impl Made {
    /// The bytes the lists of its parts' faces hold.
    pub(super) fn faces_bytes(&self, watch: &Watch) -> usize {
        let lists = |l: &Vec<Vec<usize>>| vec_bytes(l) + watch.watched(l).map(vec_bytes).sum::<usize>();
        vec_bytes(&self.faces) + lists(&self.edges) + lists(&self.vertices)
    }
}

/// The model's parts as they are met, each sealed vertex's and edge's place in it (of the body being made).
struct Maker<'a> {
    laid: &'a Laid<'a>,
    m: Model,
    vertex_at: HashMap<usize, usize>,
    edge_at: HashMap<usize, usize>,
    /// Each model vertex's and edge's own of the sealed solid; the whole of a closed surface's, its face.
    vertices: Vec<Of>,
    edges: Vec<Of>,
    faces: Vec<usize>,
    /// What the curves, surfaces and loops made hold.
    bytes: usize,
    watch: &'a Watch<'a>,
}

#[derive(Clone, Copy)]
enum Of {
    Sealed(usize),
    Whole(usize),
}

impl Maker<'_> {
    fn vertex(&mut self, v: usize) -> usize {
        if let Some(&at) = self.vertex_at.get(&v) {
            return at;
        }
        let at = self.m.vertices.len();
        self.m.vertices.push(filed3(self.laid.sealed.vertices.get(v).copied().unwrap_or_default()));
        self.vertices.push(Of::Sealed(v));
        self.vertex_at.insert(v, at);
        at
    }

    fn edge(&mut self, e: usize) -> Option<usize> {
        if let Some(&at) = self.edge_at.get(&e) {
            return Some(at);
        }
        let sealed = &self.laid.sealed;
        let edge = sealed.edges.get(e)?;
        let curve = curve_of(sealed.curves.get(edge.curve)?.curve(), self.watch);
        let (start, end) = (self.vertex(edge.start), self.vertex(edge.end));
        let at = self.m.edges.len();
        self.bytes += curve.bytes();
        self.m.edges.push(Edge { start, end, curve, same_sense: true });
        self.edges.push(Of::Sealed(e));
        self.edge_at.insert(e, at);
        Some(at)
    }

    /// The bound of the face `fi` that is the whole of its closed surface, its normal along the surface's (`along`) or
    /// against it: a sphere's, its pole; a torus's, its two circles, each run once each way.
    fn whole(&mut self, fi: usize, s: &FaceSurface, along: bool) -> Option<Bound> {
        let mut vertex = |p: V3| {
            self.vertices.push(Of::Whole(fi));
            self.m.vertices.push(filed3(p));
            self.m.vertices.len() - 1
        };
        match s {
            FaceSurface::Sphere { frame, radius } => {
                let v = vertex(whole_sphere(frame, *radius));
                Some(Bound { outer: false, orientation: true, lp: Loop::Vertex(v) })
            }
            FaceSurface::Torus { frame, major, minor } => {
                let (p, parallel, meridian) = whole_torus(frame, *major, *minor);
                let v = vertex(p);
                let [a, b] = [parallel, meridian].map(|c| {
                    self.edges.push(Of::Whole(fi));
                    self.m.edges.push(Edge { start: v, end: v, curve: curve_of(&c, self.watch), same_sense: true });
                    self.m.edges.len() - 1
                });
                Some(Bound { outer: false, orientation: along, lp: Loop::Edges(vec![(a, true), (b, true), (a, false), (b, false)]) })
            }
            _ => None,
        }
    }

    /// The face `fi` of the solid, in the body `body`.
    fn face(&mut self, brep: &Brep, fi: usize, void: bool, body: usize) -> Option<usize> {
        let laid = self.laid;
        let f = brep.faces.get(fi)?;
        // a sphere turned to the axis its face's loops go round (its seam's)
        let surface = match (&f.surface, laid.sealed.frames.get(fi).copied().flatten()) {
            (FaceSurface::Sphere { radius, .. }, Some(frame)) => Surface::Sphere { frame: filed_frame(&frame), radius: filed(*radius) },
            (s, _) => surface_of(s, self.watch),
        };
        // a void's shell is given facing out of its cavity and turned round: each face's sense and loops reversed
        let same_sense = f.same_sense != void;
        let loops = laid.sealed.loops.get(fi)?;
        let mut bounds = Vec::new();
        for lp in self.watch.watched(laid.kept.get(fi)?).filter_map(|&l| loops.get(l)) {
            let mut es = Vec::with_capacity(lp.len());
            for &(e, forward) in self.watch.watched(lp) {
                es.push((self.edge(e)?, forward));
            }
            self.bytes += vec_bytes(&es);
            bounds.push(Bound { outer: false, orientation: !void, lp: Loop::Edges(es) });
        }
        if loops.is_empty() {
            bounds.extend(self.whole(fi, &f.surface, same_sense));
        }
        self.bytes += surface.bytes() + vec_bytes(&bounds);
        self.m.faces.push(Face { surface, same_sense, bounds, body: Some(body) });
        self.faces.push(fi);
        Some(self.m.faces.len() - 1)
    }

    fn held(&self) -> usize {
        self.bytes
            + vec_bytes(&self.m.vertices)
            + vec_bytes(&self.m.edges)
            + vec_bytes(&self.m.faces)
            + vec_bytes(&self.vertices)
            + vec_bytes(&self.edges)
            + vec_bytes(&self.faces)
            + map_bytes(&self.vertex_at)
            + map_bytes(&self.edge_at)
    }
}

/// The solid as its STEP file would read back, made without one, and its parts' faces of the solid.
///
/// # Errors
/// The watch said to stop, or what the model holds passed its quota.
pub fn of_brep(brep: &Brep, watch: &Watch) -> Result<Made, Error> {
    let laid = lay(brep, true, watch);
    let mut held = watch.charge("a solid's model");
    let s = &laid.sealed;
    let loops: usize = watch.watched(&s.loops).map(|l| vec_bytes(l) + watch.watched(l).map(vec_bytes).sum::<usize>()).sum();
    let sealed = loops + vec_bytes(&s.vertices) + vec_bytes(&s.edges) + vec_bytes(&s.curves) + vec_bytes(&s.loops) + vec_bytes(&s.frames);
    held.set(sealed);
    watch.check()?;
    // each shell's faces written, in the solid's order
    let mut shells: Vec<Vec<usize>> = vec![Vec::new(); brep.shells.len()];
    for (fi, f) in watch.watched(brep.faces.iter().enumerate()).filter(|(fi, _)| laid.face_ok.get(*fi) == Some(&true)) {
        if let Some(sh) = shells.get_mut(f.shell) {
            sh.push(fi);
        }
    }
    let m = Model { uncertainty: Some(filed(laid.tolerance)), ..Model::default() };
    let mut mk = Maker {
        laid: &laid,
        m,
        vertex_at: HashMap::default(),
        edge_at: HashMap::default(),
        vertices: Vec::new(),
        edges: Vec::new(),
        faces: Vec::new(),
        bytes: 0,
        watch,
    };
    for (b, (outer, voids)) in watch.watched(laid.solids.iter().enumerate()) {
        mk.vertex_at.clear();
        mk.edge_at.clear();
        let open = brep.shells.get(*outer).is_some_and(|sh| sh.open.is_some());
        let mut made = Vec::with_capacity(1 + voids.len());
        for (&s, void) in watch.watched(std::iter::once((outer, false)).chain(voids.iter().map(|v| (v, true)))) {
            let own = shells.get(s).map_or(&[][..], Vec::as_slice);
            let mut faces = Vec::with_capacity(own.len());
            for (i, &fi) in watch.watched(own.iter().enumerate()) {
                faces.extend(mk.face(brep, fi, void, b).map(|f| (f, void)));
                held.at(i, || sealed + mk.held());
            }
            made.push(Shell { faces, void, closed: !open });
        }
        mk.m.bodies.push(Body { sheet: open, shells: made });
        held.set(sealed + mk.held());
        watch.check()?;
    }
    watch.check()?;
    // the faces at each sealed edge and vertex, and so at each of the model's
    let by_edge = laid.edge_faces(watch);
    let mut by_vertex: Vec<Vec<usize>> = vec![Vec::new(); laid.sealed.vertices.len()];
    for ((e, _), fs) in watch.watched(laid.sealed.edges.iter().zip(&laid.edge_ok).zip(&by_edge)).filter(|((_, ok), _)| **ok) {
        for v in [e.start, e.end] {
            if let Some(at) = by_vertex.get_mut(v) {
                at.extend(fs);
            }
        }
    }
    for at in watch.watched(&mut by_vertex) {
        at.sort_unstable();
        at.dedup();
    }
    let of = |lists: &[Vec<usize>], of: &Of| match *of {
        Of::Sealed(i) => lists.get(i).cloned().unwrap_or_default(),
        Of::Whole(f) => vec![f],
    };
    let edges = watch.map(&mk.edges, |e| of(&by_edge, e));
    let vertices = watch.map(&mk.vertices, |v| of(&by_vertex, v));
    let Maker { m, faces, .. } = mk;
    watch.check()?;
    Ok(Made { model: m, seams: laid.seams(), omitted: laid.omitted, faces, edges, vertices })
}
