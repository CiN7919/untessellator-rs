//! Solids as the core's checks see them (`solid::Model`), for the tests of the checks' watch and memory: each written
//! and read back.

use super::{gridded, patched, testdata};
use untessellator::solid::{self, Loop, Model};
use untessellator::watch::Watch;
use untessellator::{brep, mesh::Mesh, painting, step, stl};

fn of(b: &brep::Brep) -> Model {
    step::read(&step::write(b, "a solid")).unwrap().solid
}

/// A test part's solid, the part moved `by` first.
fn part(name: &str, by: [f64; 3]) -> brep::Brep {
    let moved =
        stl::load(&testdata().join(format!("{name}.stl"))).unwrap().chunks(3).flat_map(|c| [c[0] + by[0], c[1] + by[1], c[2] + by[2]]).collect();
    let mesh = Mesh::new(moved).unwrap();
    let regions = painting::surfaces(&mesh, &Watch::none()).unwrap();
    let painted = painting::painted(&mesh, &regions, &Watch::none()).unwrap();
    brep::build(&mesh, &painted).unwrap()
}

/// Two models as one, of both one's bodies and the other's.
fn joined(mut a: Model, b: Model) -> Model {
    let (v, e, f, bodies) = (a.vertices.len(), a.edges.len(), a.faces.len(), a.bodies.len());
    a.vertices.extend(b.vertices);
    a.edges.extend(b.edges.into_iter().map(|x| solid::Edge { start: x.start + v, end: x.end + v, ..x }));
    a.faces.extend(b.faces.into_iter().map(|mut x| {
        for bound in &mut x.bounds {
            match &mut bound.lp {
                Loop::Edges(es) => es.iter_mut().for_each(|u| u.0 += e),
                Loop::Vertex(at) => *at += v,
                Loop::Unread(_) => {}
            }
        }
        x.body = x.body.map(|i| i + bodies);
        x
    }));
    a.bodies.extend(b.bodies.into_iter().map(|mut x| {
        x.shells.iter_mut().flat_map(|s| &mut s.faces).for_each(|u| u.0 += f);
        x
    }));
    a
}

/// The solids the checks are watched and counted on: curved parts, one with seams among them, one of many flat faces, and
/// one with faces on B-splines.
pub fn solids() -> Vec<(&'static str, brep::Brep)> {
    let faceted = gridded::strips(16, 3, 0.5);
    let waved = patched::waved(&patched::wave, 24);
    let top = vec![(waved.facets(patched::Side::Top, |_| true), patched::Paint::Patch, patched::plane(patched::Side::Top))];
    let (painted, _) = patched::with_top(&waved, top);
    vec![
        ("SampleBracket", part("SampleBracket", [0.0; 3])),
        ("countersunk-plate", part("countersunk-plate", [0.0; 3])),
        ("ball-seat", part("ball-seat", [0.0; 3])),
        ("many flat faces", brep::build(&faceted, &gridded::unpainted(&faceted)).unwrap()),
        ("a freeform face", brep::build(&waved.mesh, &painted).unwrap()),
    ]
}

/// Their models, and one of two bodies through each other.
pub fn all() -> Vec<(&'static str, Model)> {
    let mut out: Vec<_> = solids().iter().map(|(name, b)| (*name, of(b))).collect();
    let plate = |by| of(&part("countersunk-plate", by));
    out.push(("two bodies", joined(plate([0.0; 3]), plate([3.7, 2.3, 1.1]))));
    out
}
