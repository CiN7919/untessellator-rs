//! Each kind of defect that fails a file, blamed on a small made solid: a box whose sides but its top are faces on
//! their planes, its top two facet faces. The defect names records as the checks name them for that kind.

use super::super::checks::{Checks, Defect, DefectKind};
use super::super::{Verdict, Written, write_mapped};
use super::blame;
use untessellator_core::brep::{self, Blame, Brep};
use untessellator_core::mesh::Mesh;
use untessellator_core::painting::{Group, Painted};
use untessellator_core::surface::Surface;

/// The box, 10 wide, its corners' facets outward: bottom, top, then the four sides; every side but the top painted on
/// its plane.
fn boxed() -> (Brep, Written) {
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
    let w = write_mapped(&b, "box");
    (b, w)
}

/// The record of the solid's face `f`, of an edge between faces `fa` and `fb`, of a vertex at all of `fs`.
fn face_rec(w: &Written, f: usize) -> u64 {
    records_of(w, "ADVANCED_FACE").into_iter().find(|&r| w.records.faces(r) == [f]).expect("the face's record")
}

fn edge_rec(w: &Written, fa: usize, fb: usize) -> u64 {
    let mut want = [fa, fb];
    want.sort_unstable();
    records_of(w, "EDGE_CURVE").into_iter().find(|&r| w.records.faces(r) == want).expect("the edge's record")
}

fn vertex_rec(w: &Written, fs: &[usize]) -> u64 {
    records_of(w, "VERTEX_POINT").into_iter().find(|&r| fs.iter().all(|f| w.records.faces(r).contains(f))).expect("the vertex's record")
}

/// The numbers of the records of type `kind` in the text.
fn records_of(w: &Written, kind: &str) -> Vec<u64> {
    w.text
        .lines()
        .filter_map(|l| l.strip_prefix('#')?.split_once('='))
        .filter(|(_, rest)| rest.starts_with(kind))
        .filter_map(|(n, _)| n.parse().ok())
        .collect()
}

/// The blame of the one defect of `kind` naming `what` `record` and `other`.
fn one(b: &Brep, w: &Written, kind: DefectKind, (what, record): (&'static str, u64), other: Option<(&'static str, u64)>) -> Blame {
    let d = Defect { kind, body: 0, what, record, other, surface: String::new(), at: [1.0, 2.0, 3.0], size: 0.0, note: String::new() };
    let checks = Checks { tolerance: 1e-6, defects: vec![d], unjudged: Vec::new(), corner: None, pairs: 0 };
    let v = Verdict { model: Err("made".into()), measure: None, checks: Some(checks), blockers: vec!["made".into()] };
    let mut found = blame(&v, &w.records, b);
    assert_eq!(found.len(), 1, "{kind:?}");
    found.remove(0)
}

/// The box's faces: (the two facet faces of its top, the faces on surfaces).
fn faces(b: &Brep) -> (Vec<usize>, Vec<usize>) {
    let (on, off): (Vec<usize>, Vec<usize>) = (0..b.faces.len()).partition(|&f| b.faces[f].on_surface());
    (off, on)
}

#[test]
fn every_record_has_its_faces() {
    let (b, w) = boxed();
    let (top, on) = faces(&b);
    assert_eq!((top.len(), on.len()), (2, 5));
    for f in 0..b.faces.len() {
        face_rec(&w, f);
    }
    // each edge between two faces, each vertex at three or more
    for r in records_of(&w, "EDGE_CURVE") {
        assert_eq!(w.records.faces(r).len(), 2, "edge #{r}");
    }
    for r in records_of(&w, "VERTEX_POINT") {
        assert!(w.records.faces(r).len() >= 3, "vertex #{r}");
    }
    assert!(w.records.faces(0).is_empty() && w.records.faces(1).is_empty());
}

/// Defects named by a face on a surface: that face, nothing near.
#[test]
fn a_face_on_a_surface_is_blamed_for_its_own_defects() {
    let (b, w) = boxed();
    let (_, on) = faces(&b);
    for kind in [DefectKind::LoopDirection, DefectKind::LoopOpen, DefectKind::LoopOnPole, DefectKind::ConeApex] {
        let x = one(&b, &w, kind, ("face", face_rec(&w, on[0])), None);
        assert_eq!((x.at, x.near, x.kind, x.place), (vec![on[0]], vec![], kind.name().to_string(), [1.0, 2.0, 3.0]), "{kind:?}");
    }
}

/// Two faces named (passing through each other): those on surfaces; a facet face among them is not blamed.
#[test]
fn faces_crossing_blame_the_faces_on_surfaces_named() {
    let (b, w) = boxed();
    let (top, on) = faces(&b);
    let x = one(&b, &w, DefectKind::FacesCross, ("face", face_rec(&w, on[0])), Some(("face", face_rec(&w, on[1]))));
    let mut both = vec![on[0], on[1]];
    both.sort_unstable();
    assert_eq!((x.at, x.near), (both, vec![]));
    let x = one(&b, &w, DefectKind::FacesCross, ("face", face_rec(&w, top[0])), Some(("face", face_rec(&w, on[0]))));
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
        let x = one(&b, &w, kind, ("face", face_rec(&w, top[0])), None);
        assert_eq!((x.at, x.near), (vec![], sides.clone()), "{kind:?}");
    }
    let x = one(&b, &w, DefectKind::FacesCross, ("face", face_rec(&w, top[0])), Some(("face", face_rec(&w, top[1]))));
    assert_eq!((x.at, x.near), (vec![], sides));
}

/// Defects named by an edge: the faces on surfaces either side, nothing near, though one side be a facet face.
#[test]
fn an_edges_defect_blames_the_faces_at_it() {
    let (b, w) = boxed();
    let (top, on) = faces(&b);
    // an edge between two faces on surfaces, and one between a side and the top
    let side = on
        .iter()
        .copied()
        .find(|&s| records_of(&w, "EDGE_CURVE").iter().any(|&r| w.records.faces(r).contains(&top[0]) && w.records.faces(r).contains(&s)))
        .expect("a side");
    let other = on
        .iter()
        .copied()
        .find(|&s| {
            s != side
                && records_of(&w, "EDGE_CURVE").iter().any(|&r| {
                    w.records.faces(r) == {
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
        let x = one(&b, &w, kind, ("edge", edge_rec(&w, side, other)), None);
        assert_eq!((x.at, x.near), (pair.clone(), vec![]), "{kind:?}");
        let x = one(&b, &w, kind, ("edge", edge_rec(&w, side, top[0])), None);
        assert_eq!((x.at, x.near), (vec![side], vec![]), "{kind:?}");
    }
    // a gap at an edge and a vertex of it: the faces at both
    let v = vertex_rec(&w, &[side, other]);
    let x = one(&b, &w, DefectKind::GapPastEdge, ("edge", edge_rec(&w, side, other)), Some(("vertex", v)));
    let mut round: Vec<usize> = w.records.faces(v).iter().copied().filter(|&f| b.faces[f].on_surface()).collect();
    round.extend(&pair);
    round.sort_unstable();
    round.dedup();
    assert_eq!((x.at, x.near), (round, vec![]));
    // an edge off a face: that face
    let x = one(&b, &w, DefectKind::EdgeOff, ("edge", edge_rec(&w, side, other)), Some(("face", face_rec(&w, other))));
    assert_eq!((x.at, x.near), (vec![other], vec![]));
}

/// Defects named by vertices: the faces on surfaces round them (a vertex off a face: that face); two that coincide,
/// the faces round either, nothing near.
#[test]
fn a_vertexs_defect_blames_the_faces_round_it() {
    let (b, w) = boxed();
    let (top, on) = faces(&b);
    let v = vertex_rec(&w, &[top[0], top[1]]);
    let round: Vec<usize> = w.records.faces(v).iter().copied().filter(|&f| b.faces[f].on_surface()).collect();
    assert!(!round.is_empty());
    let x = one(&b, &w, DefectKind::CornerOpen, ("vertex", v), None);
    assert_eq!((x.at, x.near), (round.clone(), vec![]));
    let x = one(&b, &w, DefectKind::CornerOff, ("vertex", v), Some(("face", face_rec(&w, round[0]))));
    assert_eq!((x.at, x.near), (vec![round[0]], vec![]));
    let u = vertex_rec(&w, &on[..1]);
    let x = one(&b, &w, DefectKind::VerticesCoincide, ("vertex", v), Some(("vertex", u)));
    let mut either: Vec<usize> = w.records.faces(v).iter().chain(w.records.faces(u)).copied().filter(|&f| b.faces[f].on_surface()).collect();
    either.sort_unstable();
    either.dedup();
    assert_eq!((x.at, x.near), (either, vec![]));
}

/// Only failing defects are blamed, and a file not checked blames nothing.
#[test]
fn defects_only_noted_and_files_not_checked_blame_nothing() {
    let (b, w) = boxed();
    let (_, on) = faces(&b);
    let d = |kind| Defect {
        kind,
        body: 0,
        what: "face",
        record: face_rec(&w, on[0]),
        other: None,
        surface: String::new(),
        at: [0.0; 3],
        size: 0.0,
        note: String::new(),
    };
    let checks = Checks {
        tolerance: 1e-6,
        defects: vec![d(DefectKind::FacesTouch), d(DefectKind::LoopThin), d(DefectKind::TangentEdge)],
        unjudged: Vec::new(),
        corner: None,
        pairs: 0,
    };
    let v = Verdict { model: Err("made".into()), measure: None, checks: Some(checks), blockers: Vec::new() };
    assert!(blame(&v, &w.records, &b).is_empty());
    let v = Verdict { model: Err("not read".into()), measure: None, checks: None, blockers: vec!["not read back".into()] };
    assert!(blame(&v, &w.records, &b).is_empty());
}

/// The file of a clean box judged for real: nothing to blame.
#[test]
fn a_valid_solid_is_blamed_for_nothing() {
    let (b, w) = boxed();
    let v = super::super::judge(&w.text, &w.omitted);
    assert!(v.valid(), "{:?}", v.blockers);
    assert!(blame(&v, &w.records, &b).is_empty());
}

/// A face left out of the file (its surface not finite): the records written still name their faces, the face left
/// out none.
#[test]
fn records_stay_right_when_a_face_is_left_out() {
    let (mut b, _) = boxed();
    let (_, on) = faces(&b);
    let gone = on[0];
    if let brep::FaceSurface::Plane { frame } = &mut b.faces[gone].surface {
        frame.origin = [f64::NAN; 3];
    }
    let w = write_mapped(&b, "box");
    assert_eq!(w.omitted.faces, 1);
    let mut seen = vec![0usize; b.faces.len()];
    for r in records_of(&w, "ADVANCED_FACE") {
        let [f] = w.records.faces(r) else { panic!("face #{r}: {:?}", w.records.faces(r)) };
        seen[*f] += 1;
    }
    assert_eq!(seen.iter().enumerate().filter(|(f, n)| **n != usize::from(*f != gone)).count(), 0, "{seen:?}");
    // its edges are written for the faces beside it, and still name it
    let edge_with_it = records_of(&w, "EDGE_CURVE").into_iter().filter(|&r| w.records.faces(r).contains(&gone)).count();
    assert_eq!(edge_with_it, 4);
}
