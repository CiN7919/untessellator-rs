//! Each record's faces of the solid (`Records`), on a small made one: a box whose sides but its top are faces on their
//! planes, its top two facet faces.

use super::{Written, write_mapped};
use untessellator_core::brep::{self, Brep};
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

/// The record of the solid's face `f`.
fn face_rec(w: &Written, f: usize) -> u64 {
    records_of(w, "ADVANCED_FACE").into_iter().find(|&r| w.records.faces(r) == [f]).expect("the face's record")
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

#[test]
fn every_record_has_its_faces() {
    let (b, w) = boxed();
    assert_eq!((b.facet_faces(), b.surface_faces()), (2, 5));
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

/// A face left out of the file (its surface not finite): the records written still name their faces, the face left
/// out none.
#[test]
fn records_stay_right_when_a_face_is_left_out() {
    let (mut b, _) = boxed();
    let gone = (0..b.faces.len()).find(|&f| b.faces[f].on_surface()).expect("a face on a surface");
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
