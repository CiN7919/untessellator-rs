//! The STEP writer on solids made by hand: a face that is the whole of its closed surface (no loop in the model) is
//! bounded all the same, a sphere by a vertex loop at its pole, a torus by its two seams; a body with a cavity is a
//! BREP_WITH_VOIDS; a face that winds round its closed surface gets a seam (one edge used once each way in its one
//! loop), and each such file reads back as the same solid, its volume and area those of the shape.

use std::f64::consts::{FRAC_PI_2, PI, TAU};
use untessellator_core::brep::{Brep, Edge, EdgeCurve, Face, FaceSurface, Frame, Sheet, Shell};
use untessellator_core::geom::V3;
use untessellator_export::step::{self, Seams};

#[path = "../../../tests/common/filed.rs"]
mod filed;

/// The STEP text of the solid, which reads back as the core makes it in memory.
fn written(b: &Brep, name: &str) -> String {
    assert_eq!(filed::differs(b), None, "{name}");
    step::write(b, name)
}

/// A solid of one body, one shell and the one face on `surface` with no loop.
fn whole(surface: FaceSurface) -> Brep {
    Brep {
        tolerance: 1e-5,
        bodies: 1,
        shells: vec![Shell { body: 0, void: false, open: None }],
        vertices: vec![],
        edges: vec![],
        faces: vec![Face { surface, same_sense: true, loops: vec![], body: 0, shell: 0, fit: None }],
        demoted: 0,
        demotions: Vec::new(),
        mesh_volume: 0.0,
        facet_face: Vec::new(),
    }
}

/// The entities of `text` of the type `kind`, each its parameters' text.
fn entities<'a>(text: &'a str, kind: &str) -> Vec<&'a str> {
    let tag = format!("={kind}(");
    text.lines().filter_map(|l| l.split_once(&tag).map(|(_, rest)| rest.trim_end_matches(");"))).collect()
}

fn frame() -> Frame {
    Frame { origin: [1.0, 2.0, 3.0], axis: [0.0, 0.0, 1.0], ref_dir: [1.0, 0.0, 0.0] }
}

/// A whole sphere: one face bounded by a vertex loop, its vertex at the pole on the frame's axis.
#[test]
fn a_whole_sphere_is_bounded_by_a_vertex_loop_at_its_pole() {
    let text = written(&whole(FaceSurface::Sphere { frame: frame(), radius: 10.0 }), "sphere");
    assert_eq!(entities(&text, "ADVANCED_FACE").len(), 1);
    assert_eq!(entities(&text, "SPHERICAL_SURFACE").len(), 1);
    assert_eq!(entities(&text, "VERTEX_LOOP").len(), 1);
    assert_eq!(entities(&text, "EDGE_CURVE").len(), 0);
    assert_eq!(entities(&text, "VERTEX_POINT").len(), 1);
    assert!(text.contains("CARTESIAN_POINT('',(1.000000000000000E0,2.000000000000000E0,1.300000000000000E1))"), "the pole: {text}");
    assert_eq!(entities(&text, "MANIFOLD_SOLID_BREP").len(), 1);
}

/// A whole torus: one face bounded by one loop of its two seams, the outer parallel and a meridian, each run both
/// ways from their one vertex on the outer equator.
#[test]
fn a_whole_torus_is_bounded_by_its_seams() {
    let text = written(&whole(FaceSurface::Torus { frame: frame(), major: 10.0, minor: 3.0 }), "torus");
    assert_eq!(entities(&text, "ADVANCED_FACE").len(), 1);
    assert_eq!(entities(&text, "TOROIDAL_SURFACE").len(), 1);
    assert_eq!(entities(&text, "VERTEX_POINT").len(), 1);
    assert!(text.contains("CARTESIAN_POINT('',(1.400000000000000E1,2.000000000000000E0,3.000000000000000E0))"), "the vertex: {text}");
    let circles = entities(&text, "CIRCLE");
    assert_eq!(circles.len(), 2);
    assert!(
        circles.iter().any(|c| c.ends_with(",1.300000000000000E1")) && circles.iter().any(|c| c.ends_with(",3.000000000000000E0")),
        "{circles:?}"
    );
    assert_eq!(entities(&text, "EDGE_CURVE").len(), 2);
    let loops = entities(&text, "EDGE_LOOP");
    assert_eq!(loops.len(), 1);
    assert_eq!(loops[0].matches('#').count(), 4, "each seam both ways: {}", loops[0]);
    let oriented = entities(&text, "ORIENTED_EDGE");
    assert_eq!((oriented.iter().filter(|o| o.ends_with(".T.")).count(), oriented.iter().filter(|o| o.ends_with(".F.")).count()), (2, 2));
}

/// Two nested spheres, each whole (a face with no loops is legal only as the whole of a closed surface), the inner a
/// void: written as one BREP_WITH_VOIDS whose void is an
/// ORIENTED_CLOSED_SHELL turned round, its faces written facing out of the cavity (sense and bounds reversed).
#[test]
fn a_body_with_a_void_is_a_brep_with_voids() {
    let sphere = |radius: f64| FaceSurface::Sphere { frame: Frame { origin: [0.0; 3], axis: [0.0, 0.0, 1.0], ref_dir: [1.0, 0.0, 0.0] }, radius };
    let face = |radius: f64, shell: usize| Face { surface: sphere(radius), same_sense: true, loops: vec![], body: 0, shell, fit: None };
    let b = Brep {
        tolerance: 1e-5,
        bodies: 1,
        shells: vec![Shell { body: 0, void: false, open: None }, Shell { body: 0, void: true, open: None }],
        vertices: vec![],
        edges: vec![],
        faces: vec![face(2.0, 0), face(1.0, 1)],
        demoted: 0,
        demotions: Vec::new(),
        mesh_volume: 0.0,
        facet_face: Vec::new(),
    };
    let text = written(&b, "hollow");
    assert_eq!(entities(&text, "MANIFOLD_SOLID_BREP").len(), 0);
    let solids = entities(&text, "BREP_WITH_VOIDS");
    assert_eq!(solids.len(), 1);
    let voids = entities(&text, "ORIENTED_CLOSED_SHELL");
    assert_eq!(voids.len(), 1);
    assert!(voids[0].ends_with(",.F."), "turned round: {}", voids[0]);
    let faces = entities(&text, "ADVANCED_FACE");
    assert_eq!((faces[0].ends_with(",.T."), faces[1].ends_with(",.F.")), (true, true), "the void's face reversed: {faces:?}");
}

/// The plate of 2 x 3 below, as its mesh would give it.
const PLATE: Sheet = Sheet { facets: 2, area: 6.0, sides: 4, border: 10.0 };

/// An open sheet is the surface model of an open shell, never a solid: beside a solid in a representation of its own,
/// an advanced B-rep one holding solids alone, the two related; alone the product's own. A solid alone names none of it.
#[test]
fn an_open_sheet_is_a_surface_model_beside_the_solids() {
    let sheet = || {
        let mut h = Hand::default();
        let c = [[0.0, 0.0, 9.0], [2.0, 0.0, 9.0], [2.0, 3.0, 9.0], [0.0, 3.0, 9.0]].map(|p| h.vertex(p));
        let along = [(X, 2.0), ([0.0, 1.0, 0.0], 3.0), ([-1.0, 0.0, 0.0], 2.0), ([0.0, -1.0, 0.0], 3.0)];
        let edges = [0, 1, 2, 3].map(|k| {
            let line = EdgeCurve::Line { origin: h.vertices[c[k]], dir: along[k].0, length: along[k].1 };
            (h.edge(c[k], c[(k + 1) % 4], line), true)
        });
        let surface = FaceSurface::Plane { frame: Frame { origin: [0.0, 0.0, 9.0], axis: Z, ref_dir: X } };
        h.faces.push(Face { surface, same_sense: true, loops: vec![edges.to_vec()], body: 0, shell: 0, fit: None });
        let mut b = h.brep();
        b.shells = vec![Shell { body: 0, void: false, open: Some(PLATE) }];
        b
    };
    let ball = || whole(FaceSurface::Sphere { frame: frame(), radius: 1.0 });
    let mut both = ball();
    let plate = sheet();
    (both.vertices, both.edges, both.bodies) = (plate.vertices, plate.edges, 2);
    both.shells.push(Shell { body: 1, void: false, open: Some(PLATE) });
    both.faces.extend(plate.faces.into_iter().map(|f| Face { body: 1, shell: 1, ..f }));
    for (name, b, solids, sheets) in [("solid", ball(), 1, 0), ("sheet", sheet(), 0, 1), ("both", both, 1, 1)] {
        let text = written(&b, name);
        let count = |kind: &str| entities(&text, kind).len();
        assert_eq!((count("MANIFOLD_SOLID_BREP"), count("CLOSED_SHELL")), (solids, solids), "{name}");
        assert_eq!((count("SHELL_BASED_SURFACE_MODEL"), count("OPEN_SHELL")), (sheets, sheets), "{name}");
        assert_eq!(count("ADVANCED_BREP_SHAPE_REPRESENTATION"), solids, "{name}");
        assert_eq!(count("MANIFOLD_SURFACE_SHAPE_REPRESENTATION"), sheets, "{name}");
        assert_eq!(count("SHAPE_REPRESENTATION_RELATIONSHIP"), solids * sheets, "{name}");
        assert_eq!(count("SHAPE_DEFINITION_REPRESENTATION"), 1, "{name}");
        let m = step::measure(&step::read(&text).unwrap());
        let of = |sheet: bool| m.bodies.iter().filter(|b| b.sheet == sheet).collect::<Vec<_>>();
        assert!(of(false).len() == solids && of(false).iter().all(|b| b.closed), "{name}: {}", m.summary());
        assert!(of(true).len() == sheets && of(true).iter().all(|b| !b.closed), "{name}: {}", m.summary());
        assert!(of(true).iter().all(|b| (b.area.as_ref().unwrap() - 6.0).abs() < 1e-9), "{name}: {}", m.summary());
        assert_eq!(m.summary().contains("NOT closed"), solids == 0, "{name}: {}", m.summary());
    }
}

// --- seams ---

const Z: V3 = [0.0, 0.0, 1.0];
const X: V3 = [1.0, 0.0, 0.0];

/// A solid built by hand: its vertices, edges and faces, one body, one shell (or a void's).
#[derive(Default)]
struct Hand {
    vertices: Vec<V3>,
    edges: Vec<Edge>,
    faces: Vec<Face>,
}

impl Hand {
    fn vertex(&mut self, p: V3) -> usize {
        self.vertices.push(p);
        self.vertices.len() - 1
    }
    fn edge(&mut self, start: usize, end: usize, curve: EdgeCurve) -> usize {
        self.edges.push(Edge { start, end, curve });
        self.edges.len() - 1
    }
    /// A circle about `axis` through `c`, from `a` round to `b` (closed when they are one).
    fn circle(&mut self, c: V3, axis: V3, r: f64, a: usize, b: usize) -> usize {
        let p = self.vertices[a];
        let d = [p[0] - c[0], p[1] - c[1], p[2] - c[2]];
        let frame = Frame::new(c, axis, d);
        self.edge(a, b, EdgeCurve::Circle { frame, radius: r })
    }
    fn line(&mut self, a: usize, b: usize) -> usize {
        let (p, q) = (self.vertices[a], self.vertices[b]);
        let d = [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
        let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        self.edge(a, b, EdgeCurve::Line { origin: p, dir: [d[0] / length, d[1] / length, d[2] / length], length })
    }
    fn face(&mut self, surface: FaceSurface, same_sense: bool, loops: Vec<Vec<(usize, bool)>>) -> usize {
        self.faces.push(Face { surface, same_sense, loops, body: 0, shell: 0, fit: None });
        self.faces.len() - 1
    }
    fn brep(self) -> Brep {
        Brep {
            tolerance: 1e-5,
            bodies: 1,
            shells: vec![Shell { body: 0, void: false, open: None }],
            vertices: self.vertices,
            edges: self.edges,
            faces: self.faces,
            demoted: 0,
            demotions: Vec::new(),
            mesh_volume: 0.0,
            facet_face: Vec::new(),
        }
    }
}

fn at(r: f64, angle: f64, z: f64) -> V3 {
    [r * angle.cos(), r * angle.sin(), z]
}

fn plane(z: f64, up: bool) -> FaceSurface {
    FaceSurface::Plane { frame: Frame::new([0.0, 0.0, z], if up { Z } else { [0.0, 0.0, -1.0] }, X) }
}

/// A round solid about z between two discs at heights `z0` < `z1` (radii `r0`, `r1`), its side on `side`: each disc's
/// rim one closed circle, its vertex at angle `a0` and `a1`.
fn turned(side: FaceSurface, (z0, r0, a0): (f64, f64, f64), (z1, r1, a1): (f64, f64, f64)) -> Brep {
    let mut h = Hand::default();
    let (v0, v1) = (h.vertex(at(r0, a0, z0)), h.vertex(at(r1, a1, z1)));
    let (e0, e1) = (h.circle([0.0, 0.0, z0], Z, r0, v0, v0), h.circle([0.0, 0.0, z1], Z, r1, v1, v1));
    // the side outward: its bottom rim run round the axis (the face above it), its top the other way
    h.face(side, true, vec![vec![(e0, true)], vec![(e1, false)]]);
    h.face(plane(z0, false), true, vec![vec![(e0, false)]]);
    h.face(plane(z1, true), true, vec![vec![(e1, true)]]);
    h.brep()
}

fn cylinder(r: f64, h: f64, a1: f64) -> Brep {
    turned(FaceSurface::Cylinder { frame: Frame::new([0.0; 3], Z, X), radius: r }, (0.0, r, 0.0), (h, r, a1))
}

fn frustum(r0: f64, r1: f64, h: f64) -> Brep {
    let half_angle = ((r1 - r0) / h).atan();
    turned(FaceSurface::Cone { frame: Frame::new([0.0; 3], Z, X), radius: r0, half_angle }, (0.0, r0, 0.3), (h, r1, 0.3))
}

/// The zone of a sphere of radius `r` between heights `z0` and `z1`.
fn zone(r: f64, z0: f64, z1: f64) -> Brep {
    let (r0, r1) = ((r * r - z0 * z0).sqrt(), (r * r - z1 * z1).sqrt());
    turned(FaceSurface::Sphere { frame: Frame::new([0.0; 3], Z, X), radius: r }, (z0, r0, 0.0), (z1, r1, 0.0))
}

/// The cap of a sphere of radius `r` above height `z0` (`up`), or below it, closed by a disc.
fn cap(r: f64, z0: f64, up: bool) -> Brep {
    let mut h = Hand::default();
    let r0 = (r * r - z0 * z0).sqrt();
    let v = h.vertex(at(r0, 0.0, z0));
    let e = h.circle([0.0, 0.0, z0], Z, r0, v, v);
    h.face(FaceSurface::Sphere { frame: Frame::new([0.0; 3], Z, X), radius: r }, true, vec![vec![(e, up)]]);
    h.face(plane(z0, !up), true, vec![vec![(e, !up)]]);
    h.brep()
}

/// A cone from its apex at the origin up to a disc of radius `r` at height `h`.
fn spike(r: f64, h: f64) -> Brep {
    let mut b = Hand::default();
    let v = b.vertex(at(r, 0.0, h));
    let e = b.circle([0.0, 0.0, h], Z, r, v, v);
    b.face(FaceSurface::Cone { frame: Frame::new([0.0, 0.0, h], Z, X), radius: r, half_angle: (r / h).atan() }, true, vec![vec![(e, false)]]);
    b.face(plane(h, true), true, vec![vec![(e, true)]]);
    b.brep()
}

/// The outer half of a torus (major `rm`, minor `r`) round z, closed by the cylinder of radius `rm` its rims lie on.
fn half_torus(rm: f64, r: f64) -> Brep {
    let mut h = Hand::default();
    let (v0, v1) = (h.vertex(at(rm, 0.0, -r)), h.vertex(at(rm, 0.0, r)));
    let (e0, e1) = (h.circle([0.0, 0.0, -r], Z, rm, v0, v0), h.circle([0.0, 0.0, r], Z, rm, v1, v1));
    h.face(FaceSurface::Torus { frame: Frame::new([0.0; 3], Z, X), major: rm, minor: r }, true, vec![vec![(e0, true)], vec![(e1, false)]]);
    // the cylinder faces the axis: against its surface's normal
    h.face(FaceSurface::Cylinder { frame: Frame::new([0.0; 3], Z, X), radius: rm }, false, vec![vec![(e0, false)], vec![(e1, true)]]);
    h.brep()
}

/// The top of a spindle torus (major `rm` < minor `r`, its tube across the axis) above its parallel at tube angle
/// `v` (outer part, under the apex's angle), up to the apex: a ring dipping to the axis, closed by the disc at
/// the parallel's height.
fn spindle_top(rm: f64, r: f64, v: f64) -> Brep {
    let mut h = Hand::default();
    let (rho, z) = (rm + r * v.cos(), r * v.sin());
    let p = h.vertex(at(rho, 0.0, z));
    let e = h.circle([0.0, 0.0, z], Z, rho, p, p);
    h.face(FaceSurface::Torus { frame: Frame::new([0.0; 3], Z, X), major: rm, minor: r }, true, vec![vec![(e, true)]]);
    h.face(plane(z, false), true, vec![vec![(e, false)]]);
    h.brep()
}

/// A quarter of a torus's tube (major `rm`, minor `r`) round z from angle 0 to a quarter turn, closed by two discs.
fn elbow(rm: f64, r: f64) -> Brep {
    let mut h = Hand::default();
    let (c0, c1) = ([rm, 0.0, 0.0], [0.0, rm, 0.0]);
    let (v0, v1) = (h.vertex([rm + r, 0.0, 0.0]), h.vertex([0.0, rm + r, 0.0]));
    // each end's circle round the way the tube's angle grows (its axis the radial direction cross z)
    let (e0, e1) = (h.circle(c0, [0.0, -1.0, 0.0], r, v0, v0), h.circle(c1, X, r, v1, v1));
    // the wall lies past the first end's circle the way the angle round the axis grows, before the second's
    h.face(FaceSurface::Torus { frame: Frame::new([0.0; 3], Z, X), major: rm, minor: r }, true, vec![vec![(e0, false)], vec![(e1, true)]]);
    h.face(FaceSurface::Plane { frame: Frame::new(c0, [0.0, -1.0, 0.0], X) }, true, vec![vec![(e0, true)]]);
    h.face(FaceSurface::Plane { frame: Frame::new(c1, [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]) }, true, vec![vec![(e1, false)]]);
    h.brep()
}

/// A cylinder whose rims are each two arcs, the bottom's vertices at 0 and pi, the top's a quarter turn on: no vertex
/// of one on the ruling of one of the other, and no rim a single circle.
fn split_rims(r: f64, h: f64) -> Brep {
    let mut b = Hand::default();
    let (b0, b1) = (b.vertex(at(r, 0.0, 0.0)), b.vertex(at(r, PI, 0.0)));
    let (t0, t1) = (b.vertex(at(r, FRAC_PI_2, h)), b.vertex(at(r, 3.0 * FRAC_PI_2, h)));
    let (c0, c1) = ([0.0; 3], [0.0, 0.0, h]);
    let (eb0, eb1) = (b.circle(c0, Z, r, b0, b1), b.circle(c0, Z, r, b1, b0));
    let (et0, et1) = (b.circle(c1, Z, r, t0, t1), b.circle(c1, Z, r, t1, t0));
    b.face(
        FaceSurface::Cylinder { frame: Frame::new([0.0; 3], Z, X), radius: r },
        true,
        vec![vec![(eb0, true), (eb1, true)], vec![(et1, false), (et0, false)]],
    );
    b.face(plane(0.0, false), true, vec![vec![(eb1, false), (eb0, false)]]);
    b.face(plane(h, true), true, vec![vec![(et0, true), (et1, true)]]);
    b.brep()
}

/// A quarter of a cylinder between two planes through its axis: a face that does not wind round its axis.
fn quarter(r: f64, h: f64) -> Brep {
    let mut b = Hand::default();
    let (o0, a0, q0) = (b.vertex([0.0; 3]), b.vertex(at(r, 0.0, 0.0)), b.vertex(at(r, FRAC_PI_2, 0.0)));
    let (o1, a1, q1) = (b.vertex([0.0, 0.0, h]), b.vertex(at(r, 0.0, h)), b.vertex(at(r, FRAC_PI_2, h)));
    let (arc0, arc1) = (b.circle([0.0; 3], Z, r, a0, q0), b.circle([0.0, 0.0, h], Z, r, a1, q1));
    let (la, lq, lo) = (b.line(a0, a1), b.line(q0, q1), b.line(o0, o1));
    let (x0, y0, x1, y1) = (b.line(o0, a0), b.line(q0, o0), b.line(o1, a1), b.line(q1, o1));
    b.face(
        FaceSurface::Cylinder { frame: Frame::new([0.0; 3], Z, X), radius: r },
        true,
        vec![vec![(arc0, true), (lq, true), (arc1, false), (la, false)]],
    );
    b.face(plane(0.0, false), true, vec![vec![(x0, false), (y0, false), (arc0, false)]]);
    b.face(plane(h, true), true, vec![vec![(x1, true), (arc1, true), (y1, true)]]);
    b.face(
        FaceSurface::Plane { frame: Frame::new([0.0; 3], [0.0, -1.0, 0.0], X) },
        true,
        vec![vec![(x0, true), (la, true), (x1, false), (lo, false)]],
    );
    b.face(
        FaceSurface::Plane { frame: Frame::new([0.0; 3], [-1.0, 0.0, 0.0], Z) },
        true,
        vec![vec![(y0, true), (lo, true), (y1, false), (lq, false)]],
    );
    b.brep()
}

/// The ADVANCED_FACE of `text` on the surface entity of kind `surface` (the first), and its bounds' loops: each a list
/// of (EDGE_CURVE number, forward).
fn face_loops(text: &str, surface: &str) -> Vec<Vec<(usize, bool)>> {
    let ent = |n: usize| -> &str {
        let tag = format!("#{n}=");
        text.lines().find_map(|l| l.strip_prefix(&tag)).unwrap()
    };
    let refs = |s: &str| -> Vec<usize> {
        s.split('#').skip(1).map(|r| r.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap()).collect()
    };
    let surf = text.lines().find(|l| l.contains(&format!("={surface}("))).unwrap();
    let sn: usize = surf[1..surf.find('=').unwrap()].parse().unwrap();
    let face = text.lines().find(|l| l.contains("=ADVANCED_FACE(") && l.contains(&format!("),#{sn},"))).unwrap();
    let bounds = refs(&face[face.find("',(").unwrap() + 2..face.find("),#").unwrap()]);
    bounds
        .iter()
        .map(|&fb| {
            let lp = refs(ent(fb))[0];
            refs(ent(lp))
                .iter()
                .map(|&oe| {
                    let o = ent(oe);
                    (refs(o)[0], o.ends_with(".T.);"))
                })
                .collect()
        })
        .collect()
}

/// The seam of a face's loops: the edges used twice, each once each way.
fn seams_in(lp: &[(usize, bool)]) -> Vec<usize> {
    let mut out: Vec<usize> = lp.iter().map(|u| u.0).filter(|e| lp.iter().filter(|u| u.0 == *e).count() == 2).collect();
    out.sort_unstable();
    out.dedup();
    for &e in &out {
        let senses: Vec<bool> = lp.iter().filter(|u| u.0 == e).map(|u| u.1).collect();
        assert!(senses.contains(&true) && senses.contains(&false), "seam #{e} used both ways: {lp:?}");
    }
    out
}

/// The solid written, read back and measured: one closed body, its volume and area.
fn read_back(b: &Brep, name: &str) -> (String, Seams, f64, f64) {
    let (text, seams) = {
        assert_eq!(filed::differs(b), None, "{name}");
        step::write_with_seams(b, name)
    };
    if let Ok(dir) = std::env::var("STEP_SEAMS_OUT") {
        std::fs::write(format!("{dir}/{name}.step"), &text).unwrap();
    }
    let m = step::measure(&step::read(&text).unwrap());
    assert_eq!(m.bodies.len(), 1, "{name}");
    let body = &m.bodies[0];
    assert!(body.closed, "{name}: {}", m.summary());
    assert!(body.vertex_gap <= 1e-6 && body.edge_gap <= 1e-6, "{name}: gaps {} {}", body.vertex_gap, body.edge_gap);
    (text, seams, *body.volume.as_ref().unwrap(), *body.area.as_ref().unwrap())
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * b.abs().max(1.0)
}

/// A solid whose loops name what it has not: a loop naming a missing edge, an edge naming a missing vertex. The
/// writer never refers to nothing: such an edge is not written, a loop using one is left out of its face, a face left
/// with none of its loops out of its shell; the rest is written, and reads with no record malformed.
#[test]
fn a_loop_naming_a_missing_edge_is_left_out_never_referred_to() {
    let mut b = cylinder(5.0, 10.0, 0.0);
    // the top disc (face 2) given a loop through an edge the solid has not; the bottom disc (face 1) one through an
    // edge whose end is a vertex it has not
    b.faces[2].loops[0].push((99, true));
    b.edges.push(Edge { start: 0, end: 77, curve: EdgeCurve::Line { origin: [0.0; 3], dir: X, length: 1.0 } });
    let bad = b.edges.len() - 1;
    b.faces[1].loops[0].push((bad, true));
    let (text, seams) = step::write_with_seams(&b, "missing");
    assert!(!text.contains("#0,") && !text.contains("#0)"), "a reference to #0: {text}");
    let m = step::read(&text).unwrap();
    assert_eq!(m.malformed, 0, "{:?}", m.faults);
    // the side is written, with its seam; both discs left out
    assert_eq!(entities(&text, "ADVANCED_FACE").len(), 1, "{text}");
    assert_eq!(seams.added, 1);
    // a reference is to an entity the file has
    let defined: std::collections::HashSet<&str> = text.lines().filter_map(|l| l.split('=').next()).filter(|x| x.starts_with('#')).collect();
    for l in text.lines() {
        for r in l.split('=').skip(1).flat_map(|rest| rest.split(|c: char| c != '#' && !c.is_ascii_digit())) {
            if r.starts_with('#') && r.len() > 1 {
                assert!(defined.contains(r), "{r} referred to, not written: {l}");
            }
        }
    }
}

/// A cylinder's side, a band between its two rims, gets one seam: a line from the bottom rim's vertex to the top's,
/// on one ruling, used once each way in its one loop; nothing else added.
#[test]
fn a_cylinder_band_gets_a_seam_between_its_rims_vertices() {
    let b = cylinder(5.0, 10.0, 0.0);
    let (text, seams, volume, area) = read_back(&b, "cylinder");
    assert_eq!(seams, Seams { added: 1, left: 0 });
    assert_eq!(entities(&text, "VERTEX_POINT").len(), 2);
    assert_eq!(entities(&text, "EDGE_CURVE").len(), 3);
    assert_eq!(entities(&text, "LINE").len(), 1);
    let side = face_loops(&text, "CYLINDRICAL_SURFACE");
    assert_eq!(side.len(), 1, "one bound: {side:?}");
    assert_eq!(side[0].len(), 4);
    assert_eq!(seams_in(&side[0]).len(), 1);
    assert!(close(volume, PI * 25.0 * 10.0) && close(area, 2.0 * PI * 5.0 * 10.0 + 2.0 * PI * 25.0), "{volume} {area}");
}

/// Rims whose vertices are not on one ruling: the top circle's vertex, nothing else on it, moved round to the
/// bottom's ruling (its circle started there), no edge split.
#[test]
fn a_rim_circles_vertex_moves_to_the_seam() {
    let b = cylinder(5.0, 10.0, 1.0);
    let (text, seams, volume, area) = read_back(&b, "moved");
    assert_eq!(seams, Seams { added: 1, left: 0 });
    assert_eq!((entities(&text, "VERTEX_POINT").len(), entities(&text, "EDGE_CURVE").len()), (2, 3));
    let on_seam = entities(&text, "CARTESIAN_POINT").iter().any(|p| {
        let c: Vec<f64> = p.trim_start_matches("'',(").trim_end_matches(')').split(',').map(|x| x.parse().unwrap()).collect();
        (c[0] - 5.0).abs() < 1e-12 && c[1].abs() < 1e-12 && c[2] == 10.0
    });
    assert!(on_seam, "the top vertex on the seam: {text}");
    assert!(close(volume, PI * 25.0 * 10.0) && close(area, 2.0 * PI * 5.0 * 10.0 + 2.0 * PI * 25.0), "{volume} {area}");
}

/// Rims whose vertices are a hair apart round the axis (within the tolerance): the seam along the ruling through the
/// bottom's, the top's vertex seated on it (turned round the axis, its height and radius kept), so the line runs
/// straight up the cylinder, not slanting across its closing direction by that hair.
#[test]
fn a_vertex_a_hair_off_the_seams_ruling_is_seated_on_it() {
    let b = cylinder(5.0, 10.0, 1e-6);
    let (text, seams, volume, area) = read_back(&b, "seated");
    assert_eq!(seams, Seams { added: 1, left: 0 });
    assert_eq!((entities(&text, "VERTEX_POINT").len(), entities(&text, "EDGE_CURVE").len()), (2, 3));
    let line = text.lines().find(|l| l.contains("=LINE(")).unwrap();
    let dir_id = line.split(",#").nth(2).unwrap().trim_end_matches(");");
    let vec = text.lines().find(|l| l.starts_with(&format!("#{dir_id}="))).unwrap();
    let d_id = vec.split("',#").nth(1).unwrap().split(',').next().unwrap();
    let dir = text.lines().find(|l| l.starts_with(&format!("#{d_id}="))).unwrap();
    let c: Vec<f64> = dir.split("',(").nth(1).unwrap().trim_end_matches("));").split(',').map(|x| x.parse().unwrap()).collect();
    assert!(c[0].abs() <= 1e-15 && c[1].abs() <= 1e-15 && (c[2] - 1.0).abs() <= 1e-15, "the seam along the axis: {dir}");
    assert!(close(volume, PI * 25.0 * 10.0) && close(area, 2.0 * PI * 5.0 * 10.0 + 2.0 * PI * 25.0), "{volume} {area}");
}

/// Rims of two arcs each, no vertex of one on a ruling through one of the other: the seam from the bottom's first
/// vertex to where its ruling crosses the top, that arc split there, the top disc given both its parts.
#[test]
fn a_rim_edge_is_split_where_the_seam_ends_and_its_other_face_uses_both_parts() {
    let b = split_rims(5.0, 10.0);
    let (text, seams, volume, area) = read_back(&b, "split");
    assert_eq!(seams, Seams { added: 1, left: 0 });
    assert_eq!(entities(&text, "VERTEX_POINT").len(), 5);
    // four arcs, one split in two, and the seam
    assert_eq!(entities(&text, "EDGE_CURVE").len(), 6);
    assert_eq!(entities(&text, "CIRCLE").len(), 4, "the split arc's parts on one circle");
    let side = face_loops(&text, "CYLINDRICAL_SURFACE");
    assert_eq!(side.len(), 1);
    assert_eq!(side[0].len(), 2 + 3 + 2);
    assert_eq!(seams_in(&side[0]).len(), 1);
    let planes: Vec<usize> = text.lines().filter(|l| l.contains("=ADVANCED_FACE(")).map(|l| l.matches("#").count()).collect();
    assert_eq!(planes.len(), 3);
    // the top disc (the last face) runs round three edges now
    let top = text.lines().rfind(|l| l.contains("=EDGE_LOOP(")).unwrap();
    assert_eq!(top.matches('#').count() - 1, 3, "{top}");
    assert!(close(volume, PI * 25.0 * 10.0) && close(area, 2.0 * PI * 5.0 * 10.0 + 2.0 * PI * 25.0), "{volume} {area}");
}

/// A cone frustum's side: a seam along a ruling between its rims.
#[test]
fn a_cone_band_gets_a_seam_along_a_ruling() {
    let (r0, r1, h) = (3.0, 6.0, 4.0);
    let (text, seams, volume, area) = read_back(&frustum(r0, r1, h), "frustum");
    assert_eq!(seams, Seams { added: 1, left: 0 });
    let side = face_loops(&text, "CONICAL_SURFACE");
    assert_eq!((side.len(), seams_in(&side[0]).len()), (1, 1));
    assert_eq!(entities(&text, "LINE").len(), 1);
    let slant = ((r0 - r1) * (r0 - r1) + h * h).sqrt();
    let (v, a) = (PI * h / 3.0 * (r0 * r0 + r0 * r1 + r1 * r1), PI * (r0 + r1) * slant + PI * (r0 * r0 + r1 * r1));
    assert!(close(volume, v) && close(area, a), "{volume} {v} {area} {a}");
}

/// A cone up to its apex: a seam from its base circle's vertex to a new vertex at the apex, out and back.
#[test]
fn a_cone_to_its_apex_gets_a_seam_to_it() {
    let (r, h) = (3.0, 4.0);
    let (text, seams, volume, area) = read_back(&spike(r, h), "spike");
    assert_eq!(seams, Seams { added: 1, left: 0 });
    assert_eq!((entities(&text, "VERTEX_POINT").len(), entities(&text, "EDGE_CURVE").len()), (2, 2));
    assert!(text.contains("CARTESIAN_POINT('',(0.,0.,0.))"), "the apex: {text}");
    let side = face_loops(&text, "CONICAL_SURFACE");
    assert_eq!((side.len(), side[0].len(), seams_in(&side[0]).len()), (1, 3, 1));
    let (v, a) = (PI * r * r * h / 3.0, PI * r * 5.0 + PI * r * r);
    assert!(close(volume, v) && close(area, a), "{volume} {v} {area} {a}");
}

/// A sphere's zone between two parallels: a seam along an arc of its meridian.
#[test]
fn a_sphere_zone_gets_a_meridian_seam() {
    let (r, z0, z1) = (5.0, -3.0, 4.0);
    let (text, seams, volume, area) = read_back(&zone(r, z0, z1), "zone");
    assert_eq!(seams, Seams { added: 1, left: 0 });
    let side = face_loops(&text, "SPHERICAL_SURFACE");
    assert_eq!((side.len(), side[0].len(), seams_in(&side[0]).len()), (1, 4, 1));
    assert_eq!(entities(&text, "CIRCLE").len(), 3, "two rims and the meridian");
    let v = PI * (r * r * (z1 - z0) - (z1 * z1 * z1 - z0 * z0 * z0) / 3.0);
    let a = 2.0 * PI * r * (z1 - z0) + PI * (r * r - z0 * z0) + PI * (r * r - z1 * z1);
    assert!(close(volume, v) && close(area, a), "{volume} {v} {area} {a}");
}

/// The same zone on a sphere whose frame's axis is x, square to the zone's: the sphere is written turned to the
/// zone's axis (z), and the seam is a meridian about it.
#[test]
fn a_sphere_zone_about_another_axis_is_seamed_on_its_sphere_turned() {
    let (r, z0, z1) = (5.0, -3.0, 4.0);
    let mut b = zone(r, z0, z1);
    b.faces[0].surface = FaceSurface::Sphere { frame: Frame::new([0.0; 3], X, Z), radius: r };
    let (text, seams, volume, area) = read_back(&b, "zone-turned");
    assert_eq!(seams, Seams { added: 1, left: 0 });
    let side = face_loops(&text, "SPHERICAL_SURFACE");
    assert_eq!((side.len(), side[0].len(), seams_in(&side[0]).len()), (1, 4, 1));
    // the sphere's placement: its axis the zone's
    let sphere = entities(&text, "SPHERICAL_SURFACE")[0];
    let placement: usize = sphere.split('#').nth(1).unwrap().split(',').next().unwrap().parse().unwrap();
    let axis_ref: usize = text
        .lines()
        .find(|l| l.starts_with(&format!("#{placement}=")))
        .unwrap()
        .split('#')
        .nth(3)
        .unwrap()
        .split(',')
        .next()
        .unwrap()
        .trim_end_matches(')')
        .parse()
        .unwrap();
    let axis = text.lines().find(|l| l.starts_with(&format!("#{axis_ref}="))).unwrap();
    assert!(axis.contains("DIRECTION('',(0.,0.,1."), "{axis}");
    let v = PI * (r * r * (z1 - z0) - (z1 * z1 * z1 - z0 * z0 * z0) / 3.0);
    let a = 2.0 * PI * r * (z1 - z0) + PI * (r * r - z0 * z0) + PI * (r * r - z1 * z1);
    assert!(close(volume, v) && close(area, a), "{volume} {v} {area} {a}");
}

/// A sphere's cap, above its rim or below it: a seam from the rim's vertex to the pole on its side, a new vertex.
#[test]
fn a_sphere_cap_gets_a_seam_to_its_pole() {
    let (r, z0) = (5.0, 3.0);
    for (up, name) in [(true, "dome"), (false, "bowl")] {
        let (text, seams, volume, area) = read_back(&cap(r, z0, up), name);
        assert_eq!(seams, Seams { added: 1, left: 0 }, "{name}");
        let pole = if up { "CARTESIAN_POINT('',(0.,0.,5.000000000000000E0))" } else { "CARTESIAN_POINT('',(0.,0.,-5.000000000000000E0))" };
        assert!(text.contains(pole), "{name}: the pole {pole}: {text}");
        let side = face_loops(&text, "SPHERICAL_SURFACE");
        assert_eq!((side.len(), side[0].len(), seams_in(&side[0]).len()), (1, 3, 1), "{name}");
        let h = if up { r - z0 } else { r + z0 };
        let (v, a) = (PI * h * h * (3.0 * r - h) / 3.0, 2.0 * PI * r * h + PI * (r * r - z0 * z0));
        assert!(close(volume, v) && close(area, a), "{name}: {volume} {v} {area} {a}");
    }
}

/// A torus's outer half, between its top and bottom parallels: a seam round its tube (an arc of the tube's
/// meridian, on the outside); and the cylinder closing it, a band too, its own seam.
#[test]
fn a_torus_band_round_its_axis_gets_a_seam_round_its_tube() {
    let (rm, r) = (10.0, 3.0);
    let (text, seams, volume, area) = read_back(&half_torus(rm, r), "half-torus");
    assert_eq!(seams, Seams { added: 2, left: 0 });
    let side = face_loops(&text, "TOROIDAL_SURFACE");
    assert_eq!((side.len(), side[0].len(), seams_in(&side[0]).len()), (1, 4, 1));
    // Pappus: the half disc and the half circle turned round the axis at their centroids
    let v = PI * r * r / 2.0 * TAU * (rm + 4.0 * r / (3.0 * PI));
    let a = PI * r * TAU * (rm + 2.0 * r / PI) + TAU * rm * 2.0 * r;
    assert!(close(volume, v) && close(area, a), "{volume} {v} {area} {a}");
}

/// A cylinder of radius `r` up to a disc at height `h`, its bottom stepped: at height 0 from angle 0 to `b`, at
/// height 1 from `b` round to 2 pi, the two steps' radial walls at `b` and at 0; the bottom rim's rise at 0 a hair
/// (`hair` radians) short of the ruling, the top rim's vertex `hair` past it.
fn stepped(r: f64, h: f64, b: f64, hair: f64) -> Brep {
    let mut k = Hand::default();
    let (o0, o1) = (k.vertex([0.0; 3]), k.vertex([0.0, 0.0, 1.0]));
    let (p0a, p0b, p1b, p1a) = (k.vertex(at(r, 0.0, 0.0)), k.vertex(at(r, b, 0.0)), k.vertex(at(r, b, 1.0)), k.vertex(at(r, -hair, 1.0)));
    let t = k.vertex(at(r, hair, h));
    let lo = k.circle([0.0; 3], Z, r, p0a, p0b);
    let rise_b = k.line(p0b, p1b);
    let hi = k.circle([0.0, 0.0, 1.0], Z, r, p1b, p1a);
    let fall_0 = k.line(p1a, p0a);
    let (r0a, r0b, r1b, r1a, axis) = (k.line(o0, p0a), k.line(o0, p0b), k.line(o1, p1b), k.line(o1, p1a), k.line(o0, o1));
    let top = k.circle([0.0, 0.0, h], Z, r, t, t);
    let side = FaceSurface::Cylinder { frame: Frame::new([0.0; 3], Z, X), radius: r };
    k.face(side, true, vec![vec![(lo, true), (rise_b, true), (hi, true), (fall_0, true)], vec![(top, false)]]);
    k.face(plane(0.0, false), true, vec![vec![(r0b, true), (lo, false), (r0a, false)]]);
    k.face(plane(1.0, false), true, vec![vec![(r1a, true), (hi, false), (r1b, false)]]);
    let wall = |a: f64, n: V3| FaceSurface::Plane { frame: Frame::new([0.0; 3], n, [a.cos(), a.sin(), 0.0]) };
    k.face(wall(b, [-b.sin(), b.cos(), 0.0]), true, vec![vec![(rise_b, false), (r0b, false), (axis, true), (r1b, true)]]);
    k.face(wall(0.0, [0.0, -1.0, 0.0]), true, vec![vec![(fall_0, false), (r1a, false), (axis, false), (r0a, true)]]);
    k.face(plane(h, true), true, vec![vec![(top, true)]]);
    k.brep()
}

/// A rim's stretch that runs along the closing direction a hair off one ruling (within the tolerance) blocks that
/// angle as one exactly on it does: the seam is not put along it, overlapping the rim's own edge, but where the
/// widest clear range's middle crosses the rims.
#[test]
fn a_rim_running_a_hair_off_a_ruling_keeps_the_seam_off_it() {
    let (r, h, b, hair) = (5.0, 10.0, PI / 2.0, 2e-8);
    let (text, seams, volume, area) = read_back(&stepped(r, h, b, hair), "stepped");
    assert_eq!(seams, Seams { added: 1, left: 0 });
    let side = face_loops(&text, "CYLINDRICAL_SURFACE");
    let seam = seams_in(&side[0]);
    assert_eq!((side.len(), seam.len()), (1, 1));
    // the seam's line: its angle the middle of the clear range from b round to 2 pi, away from both walls
    let ent = |n: usize| text.lines().find_map(|l| l.strip_prefix(&format!("#{n}="))).unwrap().to_string();
    let refs = |s: &str| -> Vec<usize> {
        s.split('#').skip(1).map(|r| r.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap()).collect()
    };
    // EDGE_CURVE('',#start,#end,#curve,.T.), LINE('',#point,#vector)
    let line = ent(refs(&ent(seam[0]))[2]);
    assert!(line.starts_with("LINE("), "{line}");
    let point = ent(refs(&line)[0]);
    let c: Vec<f64> = point.split("',(").nth(1).unwrap().trim_end_matches("));").split(',').map(|x| x.parse().unwrap()).collect();
    let angle = c[1].atan2(c[0]).rem_euclid(TAU);
    assert!((angle - 1.25 * PI).abs() < 1e-6, "the seam at {angle}");
    let v = PI * r * r * (h - 1.0) + 0.5 * r * r * b;
    let a = r * (b * h + (TAU - b) * (h - 1.0)) + 0.5 * r * r * TAU + 2.0 * r + PI * r * r;
    assert!((volume - v).abs() <= 1e-6 * v && (area - a).abs() <= 1e-6 * a, "{volume} {v} {area} {a}");
}

/// A cone from its apex at the origin (radius `t` a unit up) to a stepped top: at height `h1` from angle 0 to `b`, at
/// `h0` from `b` round to 2 pi, the step's radial walls at 0 and at `b` meeting the cone along two of its rulings.
fn stepped_cone(t: f64, h0: f64, h1: f64, b: f64) -> Brep {
    let mut k = Hand::default();
    let (c0, c1) = (k.vertex([0.0, 0.0, h0]), k.vertex([0.0, 0.0, h1]));
    let (v0, v1) = (k.vertex(at(t * h1, 0.0, h1)), k.vertex(at(t * h1, b, h1)));
    let (v2, v3) = (k.vertex(at(t * h0, b, h0)), k.vertex(at(t * h0, 0.0, h0)));
    let a1 = k.circle([0.0, 0.0, h1], Z, t * h1, v0, v1);
    let a0 = k.circle([0.0, 0.0, h0], Z, t * h0, v2, v3);
    let (ruling_b, ruling_0) = (k.line(v1, v2), k.line(v3, v0));
    let (t0, t1, b2, b3, axis) = (k.line(c1, v0), k.line(c1, v1), k.line(c0, v2), k.line(c0, v3), k.line(c0, c1));
    let side = FaceSurface::Cone { frame: Frame::new([0.0, 0.0, 1.0], Z, X), radius: t, half_angle: t.atan() };
    k.face(side, true, vec![vec![(ruling_0, false), (a0, false), (ruling_b, false), (a1, false)]]);
    k.face(plane(h1, true), true, vec![vec![(t0, true), (a1, true), (t1, false)]]);
    k.face(plane(h0, true), true, vec![vec![(b2, true), (a0, true), (b3, false)]]);
    let wall = |a: f64, n: V3| FaceSurface::Plane { frame: Frame::new([0.0; 3], n, [a.cos(), a.sin(), 0.0]) };
    k.face(wall(b, [-b.sin(), b.cos(), 0.0]), true, vec![vec![(t1, true), (ruling_b, true), (b2, false), (axis, true)]]);
    k.face(wall(0.0, [0.0, -1.0, 0.0]), true, vec![vec![(ruling_0, true), (t0, false), (axis, false), (b3, true)]]);
    k.brep()
}

/// A cap whose loop has edges along two of the cone's rulings: their angles are blocked as a band's rim's are, so
/// the seam to the apex does not run along either (overlapping the loop's own edge) but leaves the loop where the
/// middle of the widest clear range crosses it.
#[test]
fn a_cap_seam_never_runs_along_a_ruling_edge_of_its_loop() {
    let (t, h0, h1, b) = (0.5, 2.0, 3.0, PI / 2.0);
    let (text, seams, volume, _) = read_back(&stepped_cone(t, h0, h1, b), "stepped-cone");
    assert_eq!(seams, Seams { added: 1, left: 0 });
    let side = face_loops(&text, "CONICAL_SURFACE");
    let seam = seams_in(&side[0]);
    assert_eq!((side.len(), seam.len()), (1, 1));
    let ent = |n: usize| text.lines().find_map(|l| l.strip_prefix(&format!("#{n}="))).unwrap().to_string();
    let refs = |s: &str| -> Vec<usize> {
        s.split('#').skip(1).map(|r| r.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap()).collect()
    };
    // EDGE_CURVE('',#start,#end,#curve,.T.): the seam's end off the apex, at the clear range's middle
    let ends: Vec<Vec<f64>> = refs(&ent(seam[0]))[..2]
        .iter()
        .map(|&v| {
            let point = ent(refs(&ent(v))[0]);
            point.split("',(").nth(1).unwrap().trim_end_matches("));").split(',').map(|x| x.parse().unwrap()).collect()
        })
        .collect();
    let rim = ends.iter().find(|c| c[0].hypot(c[1]) > 1e-9).unwrap();
    let angle = rim[1].atan2(rim[0]).rem_euclid(TAU);
    assert!((angle - (b + TAU) / 2.0).abs() < 1e-6, "the seam at {angle}");
    let v = b / TAU * PI * t * t * h1.powi(3) / 3.0 + (TAU - b) / TAU * PI * t * t * h0.powi(3) / 3.0;
    assert!((volume - v).abs() <= 1e-6 * v, "{volume} {v}");
}

/// A spindle torus's cap round its axis, up to its apex: left with its loop alone and counted (a reader follows a
/// seam out to such an apex only from some of the loop's vertices); the file still reads back as the solid.
#[test]
fn a_spindle_torus_cap_is_left_with_its_loop_and_counted() {
    let (rm, r, v0) = (1.0, 2.0, PI / 3.0);
    let (text, seams, volume, area) = read_back(&spindle_top(rm, r, v0), "spindle");
    assert_eq!(seams, Seams { added: 0, left: 1 });
    let side = face_loops(&text, "TOROIDAL_SURFACE");
    assert_eq!((side.len(), side[0].len(), seams_in(&side[0]).len()), (1, 1, 0));
    // turned round the axis: the profile from the rim (v0) up over the top to the apex (pi - v0); the volume
    // between it and the disc, the integral of pi rho^2 dz along it; its area, of 2 pi rho ds, and the disc's
    let n = 20_000;
    let (mut v, mut a) = (0.0, 0.0);
    for k in 0..n {
        let t = v0 + (PI - 2.0 * v0) * (k as f64 + 0.5) / n as f64;
        let dt = (PI - 2.0 * v0) / n as f64;
        let rho = rm + r * t.cos();
        v += PI * rho * rho * r * t.cos() * dt;
        a += TAU * rho * r * dt;
    }
    a += PI * (rm + r * v0.cos()).powi(2);
    assert!((volume - v).abs() <= 1e-7 * v && (area - a).abs() <= 1e-7 * a, "{volume} {v} {area} {a}");
}

/// A quarter elbow, a torus's tube between two of its meridians: a seam round the axis (an arc of a parallel).
#[test]
fn a_torus_band_round_its_tube_gets_a_seam_round_its_axis() {
    let (rm, r) = (10.0, 3.0);
    let (text, seams, volume, area) = read_back(&elbow(rm, r), "elbow");
    assert_eq!(seams, Seams { added: 1, left: 0 });
    let side = face_loops(&text, "TOROIDAL_SURFACE");
    assert_eq!((side.len(), side[0].len(), seams_in(&side[0]).len()), (1, 4, 1));
    let (v, a) = (PI * r * r * rm * FRAC_PI_2, TAU * r * rm * FRAC_PI_2 + 2.0 * PI * r * r);
    assert!(close(volume, v) && close(area, a), "{volume} {v} {area} {a}");
}

/// A cylindrical hole in a ball, a void: its side faces the axis, written turned round with its bounds reversed
/// like every face of a void, and its seam with it.
#[test]
fn a_voids_band_gets_its_seam_and_stays_reversed() {
    let hole = cylinder(2.0, 4.0, 0.0);
    let mut h = Hand { vertices: hole.vertices, edges: hole.edges, ..Default::default() };
    // the void's faces face into it: each turned round, its loops run the other way
    for f in hole.faces {
        let loops = f.loops.iter().map(|l| l.iter().rev().map(|&(e, fw)| (e, !fw)).collect()).collect();
        h.faces.push(Face { surface: f.surface, same_sense: !f.same_sense, loops, body: 0, shell: 1, fit: None });
    }
    h.faces.push(Face {
        surface: FaceSurface::Sphere { frame: Frame::new([0.0, 0.0, 2.0], Z, X), radius: 10.0 },
        same_sense: true,
        loops: vec![],
        body: 0,
        shell: 0,
        fit: None,
    });
    let mut b = h.brep();
    b.shells = vec![Shell { body: 0, void: false, open: None }, Shell { body: 0, void: true, open: None }];
    let (text, seams, volume, area) = read_back(&b, "hollow-ball");
    assert_eq!(seams, Seams { added: 1, left: 0 });
    let face = text.lines().find(|l| l.contains("=ADVANCED_FACE(") && l.ends_with(".T.);")).unwrap();
    assert!(face.contains(",.T.);"), "{face}");
    let bounds = entities(&text, "FACE_BOUND");
    assert!(bounds.iter().take(3).all(|b| b.ends_with(",.F.")), "the void's bounds reversed: {bounds:?}");
    let side = face_loops(&text, "CYLINDRICAL_SURFACE");
    assert_eq!((side.len(), seams_in(&side[0]).len()), (1, 1));
    let (v, a) = (4.0 / 3.0 * PI * 1000.0 - PI * 4.0 * 4.0, 4.0 * PI * 100.0 + 2.0 * PI * 2.0 * 4.0 + 2.0 * PI * 4.0);
    assert!(close(volume, v) && close(area, a), "{volume} {v} {area} {a}");
}

/// A face that does not wind round its surface (a quarter of a cylinder) is written as it is: no seam, no vertex or
/// edge more.
#[test]
fn a_face_that_does_not_wind_is_written_as_it_is() {
    let b = quarter(5.0, 10.0);
    let (nv, ne) = (b.vertices.len(), b.edges.len());
    let (text, seams, volume, area) = read_back(&b, "quarter");
    assert_eq!(seams, Seams::default());
    assert_eq!((entities(&text, "VERTEX_POINT").len(), entities(&text, "EDGE_CURVE").len()), (nv, ne));
    assert_eq!(face_loops(&text, "CYLINDRICAL_SURFACE")[0].len(), 4);
    assert!(
        close(volume, PI * 25.0 * 10.0 / 4.0) && close(area, 2.0 * PI * 5.0 * 10.0 / 4.0 + 2.0 * PI * 25.0 / 4.0 + 2.0 * 50.0),
        "{volume} {area}"
    );
}

/// The same solid gives the same text.
#[test]
fn seams_are_placed_the_same_every_time() {
    for b in [split_rims(5.0, 10.0), half_torus(10.0, 3.0), cap(5.0, 3.0, false)] {
        assert_eq!(written(&b, "again"), written(&b, "again"));
    }
}
