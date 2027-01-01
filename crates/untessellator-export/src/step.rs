//! The solid (untessellator-core's `brep::Brep`) as STEP AP214: one MANIFOLD_SOLID_BREP per body (a BREP_WITH_VOIDS
//! for one with cavities), every face an ADVANCED_FACE on its surface, every edge an EDGE_CURVE on its line, circle
//! or B-spline.
//!
//! A face that winds round its closed surface (a band round a cylinder, cone, sphere or torus, a cap round a sphere's
//! pole or a cone's apex) is written with a seam, as STEP's writers give one and its readers expect: one edge along
//! the surface's closing direction used twice in the face's one loop, once each way (the core's `brep::seams`). The seams are the
//! file's, not the solid's: the `Brep` is written as it is otherwise, its edges split only where a seam ends on one.
//!
//! A file is judged before it is handed on (`judge`): read back, measured and checked, with what makes it no valid
//! solid.

mod blame;
mod checks;
mod judge;
mod measure;
mod read;

pub use blame::{as_facets, bodies_said};
pub use checks::{Checks, Defect, DefectKind, check, check_at, mesh_crosses};
pub use judge::{Verdict, judge};
pub use measure::{BodyMeasure, Measure, edge_points, measure};

pub use read::{BSplineCurve, BSplineSurface, Body, Bound, Curve, Edge, Face, Loop, Model, Shell, Surface, read};

use super::report::joined;
use std::collections::BTreeMap;
use std::fmt::{self, Display, Write};
use untessellator_core::brep::{Brep, EdgeCurve, FaceSurface, Frame};
use untessellator_core::geom::{V3, norm};
use untessellator_core::nurbs::extrusion_of;
pub use untessellator_core::solid::of_brep::{FALLBACK_TOLERANCE, Omitted, Seams};
use untessellator_core::solid::of_brep::{lay, multiplicities, swept_profile, whole_sphere, whole_torus};
use untessellator_core::watch::Watch;

/// The product's name when the one given has no character a STEP string may hold as it is.
pub const FALLBACK_NAME: &str = "solid";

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

fn written(brep: &Brep, name: &str, seamed: bool) -> (String, Seams, Omitted, Records) {
    let watch = Watch::none();
    // what the file holds of the solid, sealed
    let laid = lay(brep, seamed, &watch);
    let sealed = &laid.sealed;
    let mut records = Records::default();
    let mut w = Step::default();
    let ctx = w.header(name, laid.tolerance);
    let edge_faces = laid.edge_faces(&watch);
    // each vertex's entity, written when an edge first reaches it, and each curve's, when an edge first runs on it
    let mut vertex_ent: Vec<Option<usize>> = vec![None; sealed.vertices.len()];
    let mut curve_ent: Vec<Option<usize>> = vec![None; sealed.curves.len()];
    let mut edge_ent: Vec<Option<usize>> = Vec::with_capacity(sealed.edges.len());
    for (e, &good) in sealed.edges.iter().zip(&laid.edge_ok) {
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
    for (fi, ((f, loops), kept)) in brep.faces.iter().zip(&sealed.loops).zip(&laid.kept).enumerate() {
        if laid.face_ok.get(fi) != Some(&true) {
            continue;
        }
        // a void's closed shell is written facing out of its cavity, as STEP's closed shells face, and turned round
        // by the ORIENTED_CLOSED_SHELL that makes it a void: each face's sense and loops reversed
        let void = brep.shells.get(f.shell).is_some_and(|sh| sh.void);
        let written: Vec<Vec<(usize, bool)>> = kept
            .iter()
            .filter_map(|&l| loops.get(l))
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
    // each body: its outer shell, its voids, and the solid; or the surface an open sheet is
    let (mut solids, mut sheets) = (Vec::with_capacity(laid.solids.len()), Vec::new());
    for (outer, voids) in &laid.solids {
        if brep.shells.get(*outer).is_some_and(|sh| sh.open.is_some()) {
            let faces = shells.get(*outer).map_or(&[][..], Vec::as_slice);
            let shell = w.add(format_args!("OPEN_SHELL('',({}))", joined(faces.iter().map(|&f| Ref(f)), ",")));
            sheets.push(Ref(w.add(format_args!("SHELL_BASED_SURFACE_MODEL('',(#{shell}))"))));
            continue;
        }
        let closed = |w: &mut Step, s: usize| {
            let faces = shells.get(s).map_or(&[][..], Vec::as_slice);
            w.add(format_args!("CLOSED_SHELL('',({}))", joined(faces.iter().map(|&f| Ref(f)), ",")))
        };
        let outer = closed(&mut w, *outer);
        let voids: Vec<Ref> = voids
            .iter()
            .map(|&s| {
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
    w.footer(ctx, &solids, &sheets);
    (w.text, laid.seams(), laid.omitted, records)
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

/// A STEP real: always with a decimal point. (The core's `solid::of_brep::filed` rounds a number as this does.)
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

    /// The product's shape: the solids in a representation of their own, the open sheets in another (an advanced B-rep
    /// one holds solids alone), the two related. Without sheets, or of sheets alone, the one is the product's.
    fn footer(&mut self, ctx: usize, solids: &[Ref], sheets: &[Ref]) {
        let origin = self.placement(&Frame::new([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]));
        // the bodies and the placement; with no body, the placement alone
        let items = |of: &[Ref]| joined(of.iter().map(|s| s.to_string()).chain(std::iter::once(format!("#{origin}"))), ",");
        let pds = self.pds;
        let brep = (!solids.is_empty() || sheets.is_empty())
            .then(|| self.add(format_args!("ADVANCED_BREP_SHAPE_REPRESENTATION('',({}),#{ctx})", items(solids))));
        let surfaces = (!sheets.is_empty()).then(|| self.add(format_args!("MANIFOLD_SURFACE_SHAPE_REPRESENTATION('',({}),#{ctx})", items(sheets))));
        if let Some(rep) = brep.or(surfaces) {
            self.add(format_args!("SHAPE_DEFINITION_REPRESENTATION(#{pds},#{rep})"));
        }
        if let (Some(rep), Some(surfaces)) = (brep, surfaces) {
            self.add(format_args!("SHAPE_REPRESENTATION_RELATIONSHIP('','',#{rep},#{surfaces})"));
        }
        self.text.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    }

    /// The bound of a face that is the whole of its closed surface (STEP gives every face one), its normal along
    /// the surface's (`along`) or against it: a sphere's, a vertex loop at its pole; a torus's, its seams, the outer
    /// parameters. None for a surface that is not closed; with the bound, its vertex and edge records.
    fn whole(&mut self, s: &FaceSurface, along: bool) -> Option<(usize, Vec<usize>)> {
        match s {
            FaceSurface::Sphere { frame, radius } => {
                let c = self.point(whole_sphere(frame, *radius));
                let v = self.add(format_args!("VERTEX_POINT('',#{c})"));
                let lp = self.add(format_args!("VERTEX_LOOP('',#{v})"));
                Some((self.add(format_args!("FACE_BOUND('',#{lp},.T.)")), vec![v]))
            }
            FaceSurface::Torus { frame, major, minor } => {
                let (p, parallel, meridian) = whole_torus(frame, *major, *minor);
                let c = self.point(p);
                let v = self.add(format_args!("VERTEX_POINT('',#{c})"));
                let (parallel, meridian) = (self.curve(&parallel), self.curve(&meridian));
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
                let profile = swept_profile(degree[0], control, &knots[0], &Watch::none());
                let (c, d) = (self.curve(&profile), self.dir(along));
                let v = self.add(format_args!("VECTOR('',#{d},{})", r(norm(along))));
                self.add(format_args!("SURFACE_OF_LINEAR_EXTRUSION('',#{c},#{v})"))
            }
            FaceSurface::BSpline { degree, count, control, knots } => {
                // the control points' rows along u, each its points along v
                let rows: Vec<String> =
                    control.chunks(count[1].max(1)).map(|row| format!("({})", joined(row.iter().map(|&c| Ref(self.point(c))), ","))).collect();
                let [(mu, ku), (mv, kv)] = [&knots[0], &knots[1]].map(|k| {
                    let m = multiplicities(k, &Watch::none());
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

#[cfg(test)]
mod records_tests;
