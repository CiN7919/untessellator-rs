//! The core's model of a solid in memory (`solid::of_brep`) against the one its STEP file reads back as.

use untessellator_core::brep::Brep;
use untessellator_core::solid::Part;
use untessellator_core::solid::of_brep::of_brep;
use untessellator_core::watch::Watch;
use untessellator_export::step;

/// What differs between the solid's model made in memory and the one its file reads back as, to the last bit of each
/// number: a list of them, or a part's faces of the solid. None: they are the same.
pub fn differs(b: &Brep) -> Option<String> {
    let made = of_brep(b, &Watch::none()).unwrap();
    let w = step::write_mapped(b, "made");
    let read = step::read(&w.text).unwrap();
    // each number is told apart by its shortest digits
    fn first<T: std::fmt::Debug>(what: &str, a: &[T], b: &[T]) -> Option<String> {
        if a.len() != b.len() {
            return Some(format!("{} {what} in memory, {} in the file", a.len(), b.len()));
        }
        let (i, (x, y)) = a.iter().zip(b).enumerate().find(|(_, (x, y))| format!("{x:?}") != format!("{y:?}"))?;
        Some(format!("{what} {i}: {x:?} in memory, {y:?} in the file"))
    }
    let m = &made.model;
    let lists = first("vertices", &m.vertices, &read.vertices)
        .or_else(|| first("edges", &m.edges, &read.edges))
        .or_else(|| first("faces", &m.faces, &read.faces))
        .or_else(|| first("bodies", &m.bodies, &read.bodies))
        .or_else(|| first("tolerances", &[m.uncertainty], &[read.uncertainty]));
    if lists.is_some() || (made.seams, made.omitted) != (w.seams, w.omitted) {
        return lists.or(Some("seams, or what is left out".into()));
    }
    let parts = (0..m.vertices.len())
        .map(|v| (Part::Vertex(v), read.vertex_records[v]))
        .chain((0..m.edges.len()).map(|e| (Part::Edge(e), read.edge_records[e])))
        .chain((0..m.faces.len()).map(|f| (Part::Face(f), read.face_records[f])));
    parts
        .filter(|&(p, r)| made.faces_at(p) != w.records.faces(r))
        .map(|(p, r)| format!("{p:?}: faces {:?} in memory, {:?} of #{r}", made.faces_at(p), w.records.faces(r)))
        .next()
}
