//! Each kind of defect that fails a file, blamed on a small made solid: a box whose sides but its top are faces on
//! their planes, its top two facet faces. The defect names parts as the checks name them for that kind.

use super::super::super::brep::{self, Blame, Brep};
use super::super::super::mesh::Mesh;
use super::super::super::painting::{Group, Painted};
use super::super::super::surface::Surface;
use super::super::super::watch::Watch;
use super::super::gaps::{BodyGaps, Gaps};
use super::super::of_brep::{Made, of_brep};
use super::super::{Checks, Defect, DefectKind, Note, Part};
use super::{blame, blame_gaps, judge, judged};

/// The box, 10 wide, its corners' facets outward: bottom, top, then the four sides; every side but the top painted on
/// its plane.
fn boxed() -> (Brep, Made) {
    let c = |i: usize| [10.0 * (i & 1) as f64, 10.0 * ((i >> 1) & 1) as f64, 10.0 * ((i >> 2) & 1) as f64];
    let quads: [([usize; 4], [f64; 3]); 6] = [
        ([0, 2, 3, 1], [0.0, 0.0, -1.0]),
        ([4, 5, 7, 6], [0.0, 0.0, 1.0]),
        ([0, 1, 5, 4], [0.0, -1.0, 0.0]),
        ([2, 6, 7, 3], [0.0, 1.0, 0.0]),
        ([0, 4, 6, 2], [-1.0, 0.0, 0.0]),
        ([1, 3, 7, 5], [1.0, 0.0, 0.0]),
    ];
    let mut pos = Vec::new();
    for (q, _) in &quads {
        for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
            pos.extend(t.iter().flat_map(|&i| c(i)));
        }
    }
    let mesh = Mesh::new(pos).expect("a mesh");
    let mut owner = vec![-1; mesh.count];
    let mut groups = Vec::new();
    for (k, (q, normal)) in quads.iter().enumerate().filter(|(k, _)| *k != 1) {
        let id = groups.len();
        owner[2 * k] = id as i64;
        owner[2 * k + 1] = id as i64;
        let surface = Some(Surface::Plane { origin: c(q[0]), normal: *normal });
        groups.push(Group { id, tris: vec![2 * k, 2 * k + 1], surface, patch: None, max_deviation: 0.0, tol: None });
    }
    let painted = Painted { owner, groups, unpainted: 2, ..Default::default() };
    let b = brep::build(&mesh, &painted).expect("the box");
    let w = of_brep(&b, &Watch::none()).expect("the model");
    (b, w)
}

/// The model's face that is the solid's face `f`, an edge of it between faces `fa` and `fb`, a vertex at all of `fs`.
fn face_part(w: &Made, f: usize) -> Part {
    (0..w.model.faces.len()).map(Part::Face).find(|&p| w.faces_at(p) == [f]).expect("the face")
}

fn edges_of(w: &Made) -> impl Iterator<Item = Part> {
    (0..w.model.edges.len()).map(Part::Edge)
}

fn edge_part(w: &Made, fa: usize, fb: usize) -> Part {
    let want = [fa.min(fb), fa.max(fb)];
    edges_of(w).find(|&p| w.faces_at(p) == want).expect("the edge")
}

fn vertex_part(w: &Made, fs: &[usize]) -> Part {
    (0..w.model.vertices.len()).map(Part::Vertex).find(|&p| fs.iter().all(|f| w.faces_at(p).contains(f))).expect("the vertex")
}

/// The blame of the one defect of `kind` naming `part` and `other`.
fn one(b: &Brep, w: &Made, kind: DefectKind, part: Part, other: Option<Part>) -> Blame {
    let d = Defect { kind, body: Some(0), part, other, surface: String::new(), at: [1.0, 2.0, 3.0], size: 0.0, note: Note::default() };
    let checks = Checks { tolerance: 1e-6, defects: vec![d], unjudged: Vec::new(), corner: None, pairs: 0 };
    let mut found = blame(&checks, w, b, &Watch::none());
    assert_eq!(found.len(), 1, "{kind:?}");
    found.remove(0)
}

/// The box's faces: (the two facet faces of its top, the faces on surfaces).
fn faces(b: &Brep) -> (Vec<usize>, Vec<usize>) {
    let (on, off): (Vec<usize>, Vec<usize>) = (0..b.faces.len()).partition(|&f| b.faces[f].on_surface());
    (off, on)
}

/// Defects named by a face on a surface: that face, nothing near.
#[test]
fn a_face_on_a_surface_is_blamed_for_its_own_defects() {
    let (b, w) = boxed();
    let (_, on) = faces(&b);
    for kind in [DefectKind::LoopDirection, DefectKind::LoopOpen, DefectKind::LoopOnPole, DefectKind::ConeApex] {
        let x = one(&b, &w, kind, face_part(&w, on[0]), None);
        assert_eq!((x.at, x.near, x.kind, x.place), (vec![on[0]], vec![], kind.name().to_string(), [1.0, 2.0, 3.0]), "{kind:?}");
    }
}

/// Two faces named (passing through each other): those on surfaces; a facet face among them is not blamed.
#[test]
fn faces_crossing_blame_the_faces_on_surfaces_named() {
    let (b, w) = boxed();
    let (top, on) = faces(&b);
    let x = one(&b, &w, DefectKind::FacesCross, face_part(&w, on[0]), Some(face_part(&w, on[1])));
    let mut both = vec![on[0], on[1]];
    both.sort_unstable();
    assert_eq!((x.at, x.near), (both, vec![]));
    let x = one(&b, &w, DefectKind::FacesCross, face_part(&w, top[0]), Some(face_part(&w, on[0])));
    assert_eq!((x.at, x.near), (vec![on[0]], vec![]));
}

/// A defect at facet faces alone: nothing at, the faces on surfaces sharing a vertex with them near (the top's four
/// sides, not the bottom).
#[test]
fn a_facet_faces_defect_blames_the_faces_on_surfaces_beside_it() {
    let (b, w) = boxed();
    let (top, on) = faces(&b);
    let bottom =
        on.iter().copied().find(|&f| b.faces[f].loops.iter().flatten().all(|&(e, _)| b.vertices[b.edges[e].start][2] < 1.0)).expect("bottom");
    let sides: Vec<usize> = on.iter().copied().filter(|&f| f != bottom).collect();
    for kind in [DefectKind::LoopDirection, DefectKind::LoopOpen] {
        let x = one(&b, &w, kind, face_part(&w, top[0]), None);
        assert_eq!((x.at, x.near), (vec![], sides.clone()), "{kind:?}");
    }
    let x = one(&b, &w, DefectKind::FacesCross, face_part(&w, top[0]), Some(face_part(&w, top[1])));
    assert_eq!((x.at, x.near), (vec![], sides));
}

/// A gap past the tolerance with no defect beside it is blamed on the face it is at, or on those beside a facet face; one
/// within the tolerance on nothing.
#[test]
fn a_gap_alone_blames_the_face_it_is_at() {
    let (b, w) = boxed();
    let (top, on) = faces(&b);
    let at = |face: usize, gap: f64| {
        let Part::Face(f) = face_part(&w, face) else { panic!("a face") };
        let body =
            BodyGaps { closed: true, open_edges: 0, vertex_gap: 0.0, edge_gap: gap, edge_gap_at: Some((Some(0), f, [1.0, 2.0, 3.0])), unmeasured: 0 };
        blame_gaps(&Gaps { tolerance: 1e-6, bodies: vec![body] }, &w, &b, &Watch::none())
    };
    let own = at(on[0], 2e-6);
    assert_eq!((own.len(), &own[0].at, own[0].near.len(), own[0].place), (1, &vec![on[0]], 0, [1.0, 2.0, 3.0]));
    let beside = at(top[0], 2e-6);
    assert_eq!((beside.len(), beside[0].at.len(), beside[0].near.len()), (1, 0, 4));
    assert!(at(on[0], 5e-7).is_empty());
}

/// Defects named by an edge: the faces on surfaces either side, nothing near, though one side be a facet face.
#[test]
fn an_edges_defect_blames_the_faces_at_it() {
    let (b, w) = boxed();
    let (top, on) = faces(&b);
    // an edge between two faces on surfaces, and one between a side and the top
    let side = on.iter().copied().find(|&s| edges_of(&w).any(|r| w.faces_at(r).contains(&top[0]) && w.faces_at(r).contains(&s))).expect("a side");
    let other = on
        .iter()
        .copied()
        .find(|&s| {
            s != side
                && edges_of(&w).any(|r| {
                    w.faces_at(r) == {
                        let mut p = [s, side];
                        p.sort_unstable();
                        p
                    }
                })
        })
        .expect("its neighbour");
    let mut pair = vec![side, other];
    pair.sort_unstable();
    for kind in [DefectKind::EdgeUse, DefectKind::EdgeTurnsBack, DefectKind::EdgeDoubled] {
        let x = one(&b, &w, kind, edge_part(&w, side, other), None);
        assert_eq!((x.at, x.near), (pair.clone(), vec![]), "{kind:?}");
        let x = one(&b, &w, kind, edge_part(&w, side, top[0]), None);
        assert_eq!((x.at, x.near), (vec![side], vec![]), "{kind:?}");
    }
    // a gap at an edge and a vertex of it: the faces at both
    let v = vertex_part(&w, &[side, other]);
    let x = one(&b, &w, DefectKind::GapPastEdge, edge_part(&w, side, other), Some(v));
    let mut round: Vec<usize> = w.faces_at(v).iter().copied().filter(|&f| b.faces[f].on_surface()).collect();
    round.extend(&pair);
    round.sort_unstable();
    round.dedup();
    assert_eq!((x.at, x.near), (round, vec![]));
    // an edge off a face: that face
    let x = one(&b, &w, DefectKind::EdgeOff, edge_part(&w, side, other), Some(face_part(&w, other)));
    assert_eq!((x.at, x.near), (vec![other], vec![]));
}

/// Defects named by vertices: the faces on surfaces round them (a vertex off a face: that face); two that coincide,
/// the faces round either, nothing near.
#[test]
fn a_vertexs_defect_blames_the_faces_round_it() {
    let (b, w) = boxed();
    let (top, on) = faces(&b);
    let v = vertex_part(&w, &[top[0], top[1]]);
    let round: Vec<usize> = w.faces_at(v).iter().copied().filter(|&f| b.faces[f].on_surface()).collect();
    assert!(!round.is_empty());
    let x = one(&b, &w, DefectKind::CornerOpen, v, None);
    assert_eq!((x.at, x.near), (round.clone(), vec![]));
    let x = one(&b, &w, DefectKind::CornerOff, v, Some(face_part(&w, round[0])));
    assert_eq!((x.at, x.near), (vec![round[0]], vec![]));
    let u = vertex_part(&w, &on[..1]);
    let x = one(&b, &w, DefectKind::VerticesCoincide, v, Some(u));
    let mut either: Vec<usize> = w.faces_at(v).iter().chain(w.faces_at(u)).copied().filter(|&f| b.faces[f].on_surface()).collect();
    either.sort_unstable();
    either.dedup();
    assert_eq!((x.at, x.near), (either, vec![]));
}

/// Only failing defects are blamed.
#[test]
fn defects_only_noted_blame_nothing() {
    let (b, w) = boxed();
    let (_, on) = faces(&b);
    let d = |kind| Defect {
        kind,
        body: Some(0),
        part: face_part(&w, on[0]),
        other: None,
        surface: String::new(),
        at: [0.0; 3],
        size: 0.0,
        note: Note::default(),
    };
    let checks = Checks {
        tolerance: 1e-6,
        defects: vec![d(DefectKind::FacesTouch), d(DefectKind::LoopThin), d(DefectKind::TangentEdge)],
        unjudged: Vec::new(),
        corner: None,
        pairs: 0,
    };
    assert!(blame(&checks, &w, &b, &Watch::none()).is_empty());
}

/// A clean box judged for real: valid, nothing to blame. With a face's surface not to be written, or a corner moved off
/// its surfaces, it is not.
#[test]
fn a_box_is_judged_for_real() {
    let (mut b, _) = boxed();
    let none = Watch::none();
    let j = judge(&b, &none).expect("a verdict");
    assert_eq!((j.valid, j.blames.len(), j.line.as_str()), (true, 0, "valid"));
    let corner = b.vertices[0];
    b.vertices[0][0] += 0.01;
    let j = judge(&b, &none).expect("a verdict");
    assert!(!j.valid && !j.blames.is_empty() && j.line.contains("the checks find"), "{}", j.line);
    b.vertices[0] = corner;
    let (_, on) = faces(&b);
    if let brep::FaceSurface::Plane { frame } = &mut b.faces[on[0]].surface {
        frame.origin = [f64::NAN; 3];
    }
    let j = judge(&b, &none).expect("a verdict");
    assert!(!j.valid && j.line.contains("the body is not closed") && j.line.contains("the file leaves out 1 face"), "{}", j.line);
}

/// Without its blames asked for, a solid is valid or not as with them, and one its gaps refuse says so without the checks.
#[test]
fn a_solid_its_gaps_refuse_is_not_checked_further() {
    let (mut b, _) = boxed();
    let none = Watch::none();
    let both = |b: &Brep| [true, false].map(|blames| judged(b, blames, &none).expect("a verdict"));
    let [full, short] = both(&b);
    assert!(full.valid && full == short);
    b.vertices[0][0] += 0.01;
    let [full, short] = both(&b);
    assert!(!full.valid && !full.blames.is_empty() && full.line.contains("the checks find"), "{}", full.line);
    assert!(!short.valid && short.blames.is_empty() && short.line.ends_with("; not checked further"), "{}", short.line);
    let gap = short.line.trim_end_matches("; not checked further");
    assert!(full.line.starts_with(gap), "{} / {}", full.line, short.line);
}
