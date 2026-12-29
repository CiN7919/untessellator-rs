//! The checks on models made by hand, no file between: a cube, sound and broken. (The checks of every kind on solids
//! given as files are the export crate's tests.)

use super::super::brep::Frame;
use super::super::geom::{V3, cross, normalize, sub};
use super::super::watch::{Error, Watch};
use super::*;

/// A cube of side 10: its vertices, an edge between each two that share one, six flat faces, one shell.
fn cube() -> Model {
    let mut m = Model { uncertainty: Some(1e-3), ..Model::default() };
    m.vertices = (0..8).map(|i| [f64::from(i & 1) * 10.0, f64::from(i >> 1 & 1) * 10.0, f64::from(i >> 2) * 10.0]).collect();
    // each face's vertices in turn, anticlockwise seen from outside
    for ring in [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]] {
        let mut uses = Vec::new();
        for k in 0..4 {
            let (a, b): (usize, usize) = (ring[k], ring[(k + 1) % 4]);
            let (start, end) = (a.min(b), a.max(b));
            let e = m.edges.iter().position(|e| (e.start, e.end) == (start, end)).unwrap_or_else(|| {
                let (p, q) = (m.vertices[start], m.vertices[end]);
                m.edges.push(Edge { start, end, curve: Curve::Line { origin: p, dir: normalize(sub(q, p)) }, same_sense: true });
                m.edges.len() - 1
            });
            uses.push((e, a < b));
        }
        let p = |k: usize| m.vertices[ring[k]];
        let ref_dir: V3 = normalize(sub(p(1), p(0)));
        let frame = Frame { origin: p(0), axis: normalize(cross(ref_dir, sub(p(2), p(1)))), ref_dir };
        let bounds = vec![Bound { outer: true, orientation: true, lp: Loop::Edges(uses) }];
        m.faces.push(Face { surface: Surface::Plane { frame }, same_sense: true, bounds, body: Some(0) });
    }
    m.bodies.push(Body { sheet: false, shells: vec![Shell { faces: (0..6).map(|f| (f, false)).collect(), void: false, closed: true }] });
    m
}

fn checked(m: &Model) -> Checks {
    check(m, None, &Watch::none()).unwrap()
}

#[test]
fn a_sound_cube_has_no_defect() {
    let c = checked(&cube());
    assert!(c.valid() && c.defects.is_empty() && c.unjudged.is_empty(), "{c:?}");
    assert_eq!(c.tolerance, 1e-3);
    // the tolerance asked for, where it is one; else the model's own
    assert_eq!(check(&cube(), Some(0.1), &Watch::none()).unwrap().tolerance, 0.1);
    assert_eq!(check(&cube(), Some(f64::NAN), &Watch::none()).unwrap().tolerance, 1e-3);
}

/// Each defect names what it is found at by its index, and its note the parts it speaks of.
#[test]
fn defects_name_their_parts_by_index() {
    // a face left out of the shell: its four edges used once
    let mut m = cube();
    m.bodies[0].shells[0].faces.pop();
    let c = checked(&m);
    let Loop::Edges(open) = &m.faces[5].bounds[0].lp else { panic!("a loop of edges") };
    let mut open: Vec<Part> = open.iter().map(|&(e, _)| Part::Edge(e)).collect();
    open.sort_by_key(|p| format!("{p:?}"));
    let mut told: Vec<Part> = c.defects.iter().filter(|d| d.kind == DefectKind::EdgeUse).map(|d| d.part).collect();
    told.sort_by_key(|p| format!("{p:?}"));
    assert!(!c.valid() && told == open && c.defects.iter().all(|d| d.body == Some(0)), "{c:?}");
    // a face turned round
    let mut m = cube();
    m.faces[2].same_sense = false;
    let c = checked(&m);
    assert!(c.defects.iter().any(|d| d.kind == DefectKind::LoopDirection && d.part == Part::Face(2)), "{c:?}");
    // held to a distance past the cube's side: vertices that coincide, the note naming the edge between them
    let c = check(&cube(), Some(11.0), &Watch::none()).unwrap();
    let d = c.defects.iter().find(|d| d.kind == DefectKind::VerticesCoincide).unwrap();
    assert_eq!((d.part, d.other), (Part::Vertex(0), Some(Part::Vertex(1))));
    let named = |p: Part| if let Part::Edge(e) = p { format!("<{e}>") } else { "?".into() };
    let e = cube().edges.iter().position(|e| (e.start, e.end) == (0, 1)).unwrap();
    assert_eq!(d.note.words(named), format!("their distance; the ends of edge <{e}>, 1.000e1 mm long"));
}

/// A model whose indices point nowhere, with points that are none or B-splines whose lists do not fit: an answer, never
/// a panic.
#[test]
fn a_model_that_does_not_fit_never_panics() {
    let spline = |degree: usize, points: usize, knots: usize| {
        let control = (0..points).map(|i| [i as f64, 0.0, 0.0]).collect();
        Curve::BSpline(BSplineCurve { degree, control, weights: None, knots: (0..knots).map(|i| i as f64).collect() })
    };
    let broken: [&dyn Fn(&mut Model); 11] = [
        &|m| m.vertices.truncate(3),
        &|m| m.vertices.clear(),
        &|m| m.vertices[4] = [f64::NAN; 3],
        &|m| m.edges.truncate(5),
        &|m| m.faces.truncate(2),
        &|m| m.edges[3].end = 99,
        &|m| m.edges[0].curve = spline(3, 2, 1),
        &|m| m.edges[0].curve = spline(40, 60, 101),
        &|m| m.edges[0].curve = Curve::Polyline(vec![[0.0; 3]]),
        &|m| m.faces[0].bounds[0].lp = Loop::Vertex(77),
        &|m| {
            m.faces[1].surface = Surface::Extrusion { profile: Box::new(spline(1, 0, 0)), along: [0.0; 3] };
            m.faces[2].surface = Surface::Unread(String::new());
        },
    ];
    for (k, breaks) in broken.iter().enumerate() {
        let mut m = cube();
        breaks(&mut m);
        for tol in [None, Some(1e-9), Some(1e6)] {
            let c = check(&m, tol, &Watch::none());
            assert!(c.is_ok(), "{k}: {c:?}");
        }
    }
    assert!(checked(&Model::default()).valid());
}

#[test]
fn told_to_stop_it_gives_no_answer() {
    assert_eq!(check(&cube(), None, &Watch::new(&|| true, &|_| {})), Err(Error::Cancelled));
    assert!(matches!(check(&cube(), None, &Watch::none().with_quota(100)), Err(Error::OverQuota { .. })));
}
