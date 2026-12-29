//! The solid (untessellator-core's `brep::Brep`) as STEP AP214: one MANIFOLD_SOLID_BREP per body (a BREP_WITH_VOIDS
//! for one with cavities), every face an ADVANCED_FACE on its surface, every edge an EDGE_CURVE on its line, circle
//! or B-spline.
//!
//! A face that winds round its closed surface (a band round a cylinder, cone, sphere or torus, a cap round a sphere's
//! pole or a cone's apex) is written with a seam, as STEP's writers give one and its readers expect: one edge along
//! the surface's closing direction used twice in the face's one loop, once each way (`seams`). The seams are the
//! file's, not the solid's: the `Brep` is written as it is otherwise, its edges split only where a seam ends on one.
//!
//! A file is judged before it is handed on (`judge`): read back, measured and checked, with what makes it no valid
//! solid.

mod blame;
mod checks;
mod judge;
mod measure;
mod read;
mod seams;

pub use blame::{StepJudge, as_facets, blame};
pub use checks::{Checks, Defect, DefectKind, check, check_at, mesh_crosses};
pub use judge::{Verdict, judge};
pub use measure::{BodyMeasure, Measure, edge_points, measure};

pub use read::{BSplineCurve, BSplineSurface, Body, Bound, Curve, Edge, Face, Loop, Model, Shell, Surface, read};

use super::report::joined;
use std::collections::BTreeMap;
use std::fmt::{self, Display, Write};
use untessellator_core::brep::{Brep, EdgeCurve, FaceSurface, Frame};
use untessellator_core::geom::{V3, add, cross, finite3, norm, scale};
use untessellator_core::nurbs::extrusion_of;

/// The seams a STEP file was given: seam edges added to faces that wind round their surface, and the faces winding
/// round theirs that no seam was found for (written with their loops alone, as legal STEP; a reader adds their
/// seams itself).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seams {
    pub added: usize,
    pub left: usize,
}

/// What a STEP file left out of the solid it was written from ([`write_reported`]): the least that keeps the file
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

/// The product's name when the one given has no character a STEP string may hold as it is.
pub const FALLBACK_NAME: &str = "solid";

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
            parts.push(format!("the tolerance ({} written)", r(FALLBACK_TOLERANCE)));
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

/// Each face, edge and vertex record of a STEP file ([`write_mapped`]) with the solid's faces it belongs to: a face's
/// record, that face; an edge's, the faces either side of it; a vertex's, the faces round it. The records the file
/// makes of its own belong to the faces they were made for: a seam's edge and vertices to the face it closes, an edge
/// a seam split to the faces of the edge it was, the vertex and edges bounding the whole of a closed surface to that
/// face. A record not written is in it no more than any other number the file does not hold.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Records {
    faces: BTreeMap<u64, Vec<usize>>,
}

impl Records {
    /// The solid's faces (`Brep::faces`' indices, ascending) the record numbered `record` belongs to; empty for a record
    /// that is none of a face, edge or vertex, or that the file does not hold.
    pub fn faces(&self, record: u64) -> &[usize] {
        self.faces.get(&record).map_or(&[], Vec::as_slice)
    }

    /// `faces` of the record: the face `f` among them.
    fn add(&mut self, record: usize, f: usize) {
        let at = self.faces.entry(record as u64).or_default();
        if let Err(k) = at.binary_search(&f) {
            at.insert(k, f);
        }
    }
}

/// A STEP file written ([`write_mapped`]): its text, the seams it was given, what it left out of the solid, and its
/// records' faces.
#[derive(Clone, Debug)]
pub struct Written {
    pub text: String,
    pub seams: Seams,
    pub omitted: Omitted,
    pub records: Records,
}

/// [`write_reported`], and each face, edge and vertex record's faces of the solid ([`Records`]).
pub fn write_mapped(brep: &Brep, name: &str) -> Written {
    let (text, seams, omitted, records) = written(brep, name, true);
    Written { text, seams, omitted, records }
}

/// The STEP file of the solid, its product named `name`.
pub fn write(brep: &Brep, name: &str) -> String {
    write_with_seams(brep, name).0
}

/// The STEP file of the solid, its product named `name`, and the seams it was given.
pub fn write_with_seams(brep: &Brep, name: &str) -> (String, Seams) {
    let (text, seams, _, _) = written(brep, name, true);
    (text, seams)
}

/// [`write_with_seams`], and what the file left out of the solid to stay valid STEP (nothing for a solid without
/// [`Brep::faults`]).
pub fn write_reported(brep: &Brep, name: &str) -> (String, Seams, Omitted) {
    let (text, seams, omitted, _) = written(brep, name, true);
    (text, seams, omitted)
}

/// The STEP file of the solid as the model holds it, with no seams: every face bounded by its loops alone, a face
/// that winds round its surface too (legal STEP, which a reader gives its seams itself). Each of the model's
/// vertices, edges and faces is a record of the file, in its order: for checking the writer against the model.
pub fn write_without_seams(brep: &Brep, name: &str) -> String {
    written(brep, name, false).0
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

fn surface_writable(s: &FaceSurface) -> Result<(), Unwritable> {
    match s {
        FaceSurface::Plane { frame } => placement(frame),
        FaceSurface::Cylinder { frame, radius } | FaceSurface::Sphere { frame, radius } => {
            placement(frame)?;
            length(*radius)
        }
        FaceSurface::Cone { frame, radius, half_angle } => {
            placement(frame)?;
            finite(radius.is_finite() && half_angle.is_finite())?;
            formed(*radius >= 0.0 && *half_angle > 0.0 && *half_angle < std::f64::consts::FRAC_PI_2)
        }
        FaceSurface::Torus { frame, major, minor } => {
            placement(frame)?;
            length(*major)?;
            length(*minor)
        }
        FaceSurface::BSpline { degree, count, control, knots } => {
            finite(control.iter().all(|&p| finite3(p)) && knots.iter().flatten().all(|k| k.is_finite()))?;
            // STEP's B_SPLINE_SURFACE_WITH_KNOTS: each way as a B-spline curve's knots, and the control points a
            // full net of count[0] rows of count[1]
            formed(count[0].checked_mul(count[1]) == Some(control.len()))?;
            knots_formed(degree[0], count[0], &knots[0])?;
            knots_formed(degree[1], count[1], &knots[1])
        }
    }
}

/// A B-spline's degree `d` and knots for `n` control points as STEP asks: a degree of at least 1, more control
/// points than it, as many knots as they and the degree ask, the knots going up, each distinct knot's multiplicity
/// at most the degree + 1 at the ends and the degree inside.
fn knots_formed(d: usize, n: usize, knots: &[f64]) -> Result<(), Unwritable> {
    formed(d >= 1 && n > d && n.checked_add(d + 1) == Some(knots.len()))?;
    formed(knots.windows(2).all(|w| w[0] <= w[1]))?;
    let mult = multiplicities(knots);
    let last = mult.len().saturating_sub(1);
    formed(mult.len() >= 2 && mult.iter().enumerate().all(|(i, &(_, m))| m <= if i == 0 || i == last { d + 1 } else { d }))
}

fn curve_writable(c: &EdgeCurve) -> Result<(), Unwritable> {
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
            finite(control.iter().all(|&p| finite3(p)) && knots.iter().all(|k| k.is_finite()))?;
            // STEP's B_SPLINE_CURVE_WITH_KNOTS
            knots_formed(*degree, control.len(), knots)
        }
    }
}

/// The distinct knots, each with its multiplicity.
fn multiplicities(knots: &[f64]) -> Vec<(f64, usize)> {
    let mut out: Vec<(f64, usize)> = Vec::new();
    for &k in knots {
        match out.last_mut() {
            Some((u, m)) if *u == k => *m += 1,
            _ => out.push((k, 1)),
        }
    }
    out
}

fn written(brep: &Brep, name: &str, seamed: bool) -> (String, Seams, Omitted, Records) {
    let mut om = Omitted::default();
    let mut records = Records::default();
    let mut count = |bad: Unwritable, kind: &mut usize| {
        *kind += 1;
        if bad == Unwritable::NotFinite {
            om.not_finite += 1;
        }
    };
    // the faces whose surface can be written: the others are neither seamed nor written
    let mut surfaces = 0;
    let surface_ok: Vec<bool> = brep.faces.iter().map(|f| surface_writable(&f.surface).map_err(|bad| count(bad, &mut surfaces)).is_ok()).collect();
    let sealed = seams::seal(brep, seamed, &surface_ok);
    // the vertices and curves that can be written (a seam's own are), and so the edges: an edge naming a vertex or
    // curve the solid has not or that cannot be written is not written, a loop naming such an edge is left out of its
    // face, and a face left with none of the loops it had is left out: never a reference to nothing
    let mut curves = 0;
    let curve_ok: Vec<bool> = sealed.curves.iter().map(|c| curve_writable(c.curve()).map_err(|bad| count(bad, &mut curves)).is_ok()).collect();
    let vertex_ok: Vec<bool> = sealed.vertices.iter().map(|&p| finite3(p)).collect();
    om.not_finite += vertex_ok.iter().filter(|ok| !**ok).count();
    (om.surfaces, om.curves) = (surfaces, curves);
    let ok = |flags: &[bool], i: usize| flags.get(i).copied().unwrap_or(false);
    let edge_ok: Vec<bool> = sealed.edges.iter().map(|e| ok(&vertex_ok, e.start) && ok(&vertex_ok, e.end) && ok(&curve_ok, e.curve)).collect();
    om.edges = edge_ok.iter().filter(|ok| !**ok).count();
    // each face's loops written, and whether it can be: on its surface, by loops or as the whole of a closed one
    let mut kept: Vec<Vec<&Vec<(usize, bool)>>> = Vec::with_capacity(brep.faces.len());
    let mut face_ok: Vec<bool> = Vec::with_capacity(brep.faces.len());
    for (fi, (f, loops)) in brep.faces.iter().zip(&sealed.loops).enumerate() {
        let lps: Vec<&Vec<(usize, bool)>> = loops.iter().filter(|lp| !lp.is_empty() && lp.iter().all(|&(e, _)| ok(&edge_ok, e))).collect();
        om.loops += loops.len() - lps.len();
        let whole = loops.is_empty() && matches!(f.surface, FaceSurface::Sphere { .. } | FaceSurface::Torus { .. });
        face_ok.push(ok(&surface_ok, fi) && (!lps.is_empty() || whole));
        kept.push(lps);
    }
    // each body's outer shell (its first) and voids, by body; a shell of a body the solid has not, or a second outer
    // shell of one, is not written
    let mut shell_faces = vec![0usize; brep.shells.len()];
    for f in brep.faces.iter().zip(&face_ok).filter(|(_, ok)| **ok).map(|(f, _)| f) {
        if let Some(n) = shell_faces.get_mut(f.shell) {
            *n += 1;
        }
    }
    let mut by_body: BTreeMap<usize, (Option<usize>, Vec<usize>)> = BTreeMap::new();
    for (s, sh) in brep.shells.iter().enumerate().filter(|(_, sh)| sh.body < brep.bodies) {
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
    let mut solids_of: Vec<(usize, Vec<usize>)> = Vec::new();
    for (outer, voids) in by_body.values() {
        let Some(outer) = outer.filter(has_face) else { continue };
        let voids: Vec<usize> = voids.iter().copied().filter(has_face).collect();
        for &s in std::iter::once(&outer).chain(&voids) {
            if let Some(x) = shell_ok.get_mut(s) {
                *x = true;
            }
        }
        solids_of.push((outer, voids));
    }
    om.bodies = brep.bodies.saturating_sub(solids_of.len());
    om.shells = shell_ok.iter().filter(|ok| !**ok).count();
    for (f, x) in brep.faces.iter().zip(face_ok.iter_mut()) {
        *x &= ok(&shell_ok, f.shell);
    }
    om.faces = face_ok.iter().filter(|ok| !**ok).count();
    om.no_solid = solids_of.is_empty();

    let mut w = Step::default();
    let tol = if brep.tolerance.is_finite() && brep.tolerance > 0.0 {
        brep.tolerance
    } else {
        om.tolerance = true;
        om.not_finite += usize::from(!brep.tolerance.is_finite());
        FALLBACK_TOLERANCE
    };
    let ctx = w.header(name, tol);
    // each edge's faces (a seam's: the face it closes, twice), and so each vertex's
    let mut edge_faces: Vec<Vec<usize>> = vec![Vec::new(); sealed.edges.len()];
    for (fi, loops) in sealed.loops.iter().enumerate() {
        for &(e, _) in loops.iter().flatten() {
            if let Some(at) = edge_faces.get_mut(e) {
                at.push(fi);
            }
        }
    }
    // each vertex's entity, written when an edge first reaches it, and each curve's, when an edge first runs on it
    let mut vertex_ent: Vec<Option<usize>> = vec![None; sealed.vertices.len()];
    let mut curve_ent: Vec<Option<usize>> = vec![None; sealed.curves.len()];
    let mut edge_ent: Vec<Option<usize>> = Vec::with_capacity(sealed.edges.len());
    for (e, &good) in sealed.edges.iter().zip(&edge_ok) {
        let (Some(pa), Some(pb), Some(src)) = (sealed.vertices.get(e.start), sealed.vertices.get(e.end), sealed.curves.get(e.curve)) else {
            edge_ent.push(None);
            continue;
        };
        if !good {
            edge_ent.push(None);
            continue;
        }
        let mut vx = |w: &mut Step, v: usize, p: V3| {
            vertex_ent.get_mut(v).map(|slot| {
                *slot.get_or_insert_with(|| {
                    let c = w.point(p);
                    w.add(format_args!("VERTEX_POINT('',#{c})"))
                })
            })
        };
        let (Some(a), Some(b)) = (vx(&mut w, e.start, *pa), vx(&mut w, e.end, *pb)) else {
            edge_ent.push(None);
            continue;
        };
        let curve = match curve_ent.get(e.curve).copied().flatten() {
            Some(c) => c,
            None => {
                let c = w.curve(src.curve());
                if let Some(slot) = curve_ent.get_mut(e.curve) {
                    *slot = Some(c);
                }
                c
            }
        };
        let ent = w.add(format_args!("EDGE_CURVE('',#{a},#{b},#{curve},.T.)"));
        for &fi in edge_faces.get(edge_ent.len()).map_or(&[][..], Vec::as_slice) {
            for x in [ent, a, b] {
                records.add(x, fi);
            }
        }
        edge_ent.push(Some(ent));
    }
    let mut shells: Vec<Vec<usize>> = vec![Vec::new(); brep.shells.len()];
    for (fi, ((f, loops), lps)) in brep.faces.iter().zip(&sealed.loops).zip(&kept).enumerate() {
        if !ok(&face_ok, fi) {
            continue;
        }
        // a void's closed shell is written facing out of its cavity, as STEP's closed shells face, and turned round
        // by the ORIENTED_CLOSED_SHELL that makes it a void: each face's sense and loops reversed
        let void = brep.shells.get(f.shell).is_some_and(|sh| sh.void);
        let written: Vec<Vec<(usize, bool)>> = lps
            .iter()
            .filter_map(|lp| lp.iter().map(|&(e, fw)| edge_ent.get(e).copied().flatten().map(|x| (x, fw))).collect::<Option<Vec<_>>>())
            .collect();
        // a sphere turned to the axis its face's loops go round (its seam's)
        let turned = match (&f.surface, sealed.frames.get(fi).copied().flatten()) {
            (FaceSurface::Sphere { radius, .. }, Some(frame)) => Some(FaceSurface::Sphere { frame, radius: *radius }),
            _ => None,
        };
        let surf = w.surface(turned.as_ref().unwrap_or(&f.surface));
        let mut bounds = Vec::with_capacity(written.len());
        for lp in &written {
            let oes = joined(lp.iter().map(|&(x, fw)| Ref(w.add(format_args!("ORIENTED_EDGE('',*,*,#{x},{})", b(fw))))), ",");
            let lp = w.add(format_args!("EDGE_LOOP('',({oes}))"));
            bounds.push(Ref(w.add(format_args!("FACE_BOUND('',#{lp},{})", b(!void)))));
        }
        // the whole surface's bound, and its own vertex and edges
        if loops.is_empty()
            && let Some((bound, own)) = w.whole(&f.surface, f.same_sense != void)
        {
            bounds.push(Ref(bound));
            for x in own {
                records.add(x, fi);
            }
        }
        let af = w.add(format_args!("ADVANCED_FACE('',({}),#{surf},{})", joined(&bounds, ","), b(f.same_sense != void)));
        records.add(af, fi);
        if let Some(sh) = shells.get_mut(f.shell) {
            sh.push(af);
        }
    }
    // each body: its outer shell, its voids, and the solid
    let mut solids = Vec::with_capacity(solids_of.len());
    for (outer, voids) in solids_of {
        let closed = |w: &mut Step, s: usize| {
            let faces = shells.get(s).map_or(&[][..], Vec::as_slice);
            w.add(format_args!("CLOSED_SHELL('',({}))", joined(faces.iter().map(|&f| Ref(f)), ",")))
        };
        let outer = closed(&mut w, outer);
        let voids: Vec<Ref> = voids
            .into_iter()
            .map(|s| {
                let c = closed(&mut w, s);
                Ref(w.add(format_args!("ORIENTED_CLOSED_SHELL('',*,#{c},.F.)")))
            })
            .collect();
        solids.push(Ref(if voids.is_empty() {
            w.add(format_args!("MANIFOLD_SOLID_BREP('',#{outer})"))
        } else {
            w.add(format_args!("BREP_WITH_VOIDS('',#{outer},({}))", joined(&voids, ",")))
        }));
    }
    w.footer(ctx, &solids);
    (w.text, Seams { added: sealed.seams, left: sealed.left }, om, records)
}

/// A reference to an entity: `#` and its number.
struct Ref(usize);

impl Display for Ref {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

fn b(v: bool) -> &'static str {
    if v { ".T." } else { ".F." }
}

/// A STEP real: always with a decimal point.
fn r(x: f64) -> String {
    if x == 0.0 { "0.".into() } else { format!("{x:.15E}") }
}

#[derive(Default)]
struct Step {
    text: String,
    n: usize,
    /// The product's shape, which the representation is linked to.
    pds: usize,
}

impl Step {
    /// The entity `e`, numbered next: its number.
    fn add(&mut self, e: fmt::Arguments) -> usize {
        self.n += 1;
        let _ = write!(self.text, "#{}=", self.n);
        let _ = self.text.write_fmt(e);
        self.text.push_str(";\n");
        self.n
    }
    fn point(&mut self, p: V3) -> usize {
        self.add(format_args!("CARTESIAN_POINT('',({},{},{}))", r(p[0]), r(p[1]), r(p[2])))
    }
    fn dir(&mut self, d: V3) -> usize {
        self.add(format_args!("DIRECTION('',({},{},{}))", r(d[0]), r(d[1]), r(d[2])))
    }
    fn placement(&mut self, f: &Frame) -> usize {
        let (p, a, x) = (self.point(f.origin), self.dir(f.axis), self.dir(f.ref_dir));
        self.add(format_args!("AXIS2_PLACEMENT_3D('',#{p},#{a},#{x})"))
    }

    /// The header and the product and context entities; returns the representation context.
    fn header(&mut self, name: &str, tol: f64) -> usize {
        let name: String = name.chars().filter(|c| c.is_ascii_graphic() && *c != '\'' && *c != '\\').collect();
        let name = if name.is_empty() { FALLBACK_NAME } else { &name };
        let _ = write!(
            self.text,
            "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('untessellator B-rep'),'2;1');\n\
             FILE_NAME('{name}.step','',(''),(''),'untessellator','untessellator','');\n\
             FILE_SCHEMA(('AUTOMOTIVE_DESIGN {{ 1 0 10303 214 1 1 1 1 }}'));\nENDSEC;\nDATA;\n"
        );
        let app = self.add(format_args!("APPLICATION_CONTEXT('automotive design')"));
        self.add(format_args!("APPLICATION_PROTOCOL_DEFINITION('international standard','automotive_design',2000,#{app})"));
        let pc = self.add(format_args!("PRODUCT_CONTEXT('',#{app},'mechanical')"));
        let pdc = self.add(format_args!("PRODUCT_DEFINITION_CONTEXT('part definition',#{app},'design')"));
        let prod = self.add(format_args!("PRODUCT('{name}','{name}','',(#{pc}))"));
        let pdf = self.add(format_args!("PRODUCT_DEFINITION_FORMATION('','',#{prod})"));
        let pd = self.add(format_args!("PRODUCT_DEFINITION('design','',#{pdf},#{pdc})"));
        let pds = self.add(format_args!("PRODUCT_DEFINITION_SHAPE('','',#{pd})"));
        let len = self.add(format_args!("(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.))"));
        let ang = self.add(format_args!("(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.))"));
        let sol = self.add(format_args!("(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT())"));
        let unc =
            self.add(format_args!("UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE({}),#{len},'distance_accuracy_value','confusion accuracy')", r(tol)));
        let ctx = self.add(format_args!(
            "(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#{unc}))\
             GLOBAL_UNIT_ASSIGNED_CONTEXT((#{len},#{ang},#{sol}))REPRESENTATION_CONTEXT('3D','3D'))"
        ));
        // the product's shape is linked in footer, once the solids are known
        self.pds = pds;
        ctx
    }

    fn footer(&mut self, ctx: usize, solids: &[Ref]) {
        let origin = self.placement(&Frame::new([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]));
        // the solids and the placement; with no solid, the placement alone
        let items = joined(solids.iter().map(|s| s.to_string()).chain(std::iter::once(format!("#{origin}"))), ",");
        let rep = self.add(format_args!("ADVANCED_BREP_SHAPE_REPRESENTATION('',({items}),#{ctx})"));
        let pds = self.pds;
        self.add(format_args!("SHAPE_DEFINITION_REPRESENTATION(#{pds},#{rep})"));
        self.text.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    }

    /// The bound of a face that is the whole of its closed surface (STEP gives every face one), its normal along
    /// the surface's (`along`) or against it: a sphere's, a vertex loop at its pole; a torus's, its seams, the outer
    /// parameters. None for a surface that is not closed; with the bound, its vertex and edge records.
    fn whole(&mut self, s: &FaceSurface, along: bool) -> Option<(usize, Vec<usize>)> {
        match s {
            FaceSurface::Sphere { frame, radius } => {
                let c = self.point(add(frame.origin, scale(frame.axis, *radius)));
                let v = self.add(format_args!("VERTEX_POINT('',#{c})"));
                let lp = self.add(format_args!("VERTEX_LOOP('',#{v})"));
                Some((self.add(format_args!("FACE_BOUND('',#{lp},.T.)")), vec![v]))
            }
            FaceSurface::Torus { frame, major, minor } => {
                let c = self.point(add(frame.origin, scale(frame.ref_dir, major + minor)));
                let v = self.add(format_args!("VERTEX_POINT('',#{c})"));
                // the parallel round the axis, and the meridian round the tube: both start at the vertex and run
                // the way their parameter grows (the meridian's axis, the reference direction cross the axis)
                let parallel = self.curve(&EdgeCurve::Circle { frame: *frame, radius: major + minor });
                let tube =
                    Frame { origin: add(frame.origin, scale(frame.ref_dir, *major)), axis: cross(frame.ref_dir, frame.axis), ref_dir: frame.ref_dir };
                let meridian = self.curve(&EdgeCurve::Circle { frame: tube, radius: *minor });
                let p = self.add(format_args!("EDGE_CURVE('',#{v},#{v},#{parallel},.T.)"));
                let m = self.add(format_args!("EDGE_CURVE('',#{v},#{v},#{meridian},.T.)"));
                let oes: Vec<Ref> = [(p, true), (m, true), (p, false), (m, false)]
                    .map(|(e, fw)| Ref(self.add(format_args!("ORIENTED_EDGE('',*,*,#{e},{})", b(fw)))))
                    .into();
                let lp = self.add(format_args!("EDGE_LOOP('',({}))", joined(&oes, ",")));
                Some((self.add(format_args!("FACE_BOUND('',#{lp},{})", b(along))), vec![v, p, m]))
            }
            _ => None,
        }
    }

    fn surface(&mut self, s: &FaceSurface) -> usize {
        match s {
            FaceSurface::Plane { frame } => {
                let pl = self.placement(frame);
                self.add(format_args!("PLANE('',#{pl})"))
            }
            FaceSurface::Cylinder { frame, radius } => {
                let pl = self.placement(frame);
                self.add(format_args!("CYLINDRICAL_SURFACE('',#{pl},{})", r(*radius)))
            }
            FaceSurface::Cone { frame, radius, half_angle } => {
                let pl = self.placement(frame);
                self.add(format_args!("CONICAL_SURFACE('',#{pl},{},{})", r(*radius), r(*half_angle)))
            }
            FaceSurface::Sphere { frame, radius } => {
                let pl = self.placement(frame);
                self.add(format_args!("SPHERICAL_SURFACE('',#{pl},{})", r(*radius)))
            }
            FaceSurface::Torus { frame, major, minor } => {
                let pl = self.placement(frame);
                self.add(format_args!("TOROIDAL_SURFACE('',#{pl},{},{})", r(*major), r(*minor)))
            }
            // a linear extrusion: its profile (the control points' first row along v) swept along the step to the second;
            // u runs along the profile and v along the sweep either way, so the normal is the net's own
            FaceSurface::BSpline { degree, count, control, knots } if extrusion_of(*degree, *count, control).is_some() => {
                let along = extrusion_of(*degree, *count, control).unwrap_or_default();
                let profile =
                    EdgeCurve::BSpline { degree: degree[0], control: control.iter().copied().step_by(2).collect(), knots: knots[0].clone() };
                let (c, d) = (self.curve(&profile), self.dir(along));
                let v = self.add(format_args!("VECTOR('',#{d},{})", r(norm(along))));
                self.add(format_args!("SURFACE_OF_LINEAR_EXTRUSION('',#{c},#{v})"))
            }
            FaceSurface::BSpline { degree, count, control, knots } => {
                // the control points' rows along u, each its points along v
                let rows: Vec<String> =
                    control.chunks(count[1].max(1)).map(|row| format!("({})", joined(row.iter().map(|&c| Ref(self.point(c))), ","))).collect();
                let [(mu, ku), (mv, kv)] = [&knots[0], &knots[1]].map(|k| {
                    let m = multiplicities(k);
                    (joined(m.iter().map(|x| x.1), ","), joined(m.iter().map(|x| r(x.0)), ","))
                });
                self.add(format_args!(
                    "B_SPLINE_SURFACE_WITH_KNOTS('',{},{},({}),.UNSPECIFIED.,.F.,.F.,.F.,({mu}),({mv}),({ku}),({kv}),.UNSPECIFIED.)",
                    degree[0],
                    degree[1],
                    joined(&rows, ",")
                ))
            }
        }
    }

    fn curve(&mut self, c: &EdgeCurve) -> usize {
        match c {
            EdgeCurve::Line { origin, dir, length } => {
                let (pa, d) = (self.point(*origin), self.dir(*dir));
                let v = self.add(format_args!("VECTOR('',#{d},{})", r(*length)));
                self.add(format_args!("LINE('',#{pa},#{v})"))
            }
            EdgeCurve::Circle { frame, radius } => {
                let pl = self.placement(frame);
                self.add(format_args!("CIRCLE('',#{pl},{})", r(*radius)))
            }
            EdgeCurve::BSpline { degree, control, knots } => {
                let pts = joined(control.iter().map(|&c| Ref(self.point(c))), ",");
                let (mut mult, mut uniq): (Vec<usize>, Vec<f64>) = (vec![], vec![]);
                for &k in knots {
                    if let (Some(&u), Some(m)) = (uniq.last(), mult.last_mut())
                        && u == k
                    {
                        *m += 1;
                    } else {
                        uniq.push(k);
                        mult.push(1);
                    }
                }
                self.add(format_args!(
                    "B_SPLINE_CURVE_WITH_KNOTS('',{degree},({pts}),.UNSPECIFIED.,.F.,.F.,({}),({}),.UNSPECIFIED.)",
                    joined(&mult, ","),
                    joined(uniq.iter().map(|&k| r(k)), ",")
                ))
            }
        }
    }
}
