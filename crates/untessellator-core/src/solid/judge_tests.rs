//! Each kind of defect that fails a file, blamed on a small made solid: a box whose sides but its top are faces on
//! their planes, its top two facet faces. The defect names parts as the checks name them for that kind.

use super::super::super::brep::{self, Blame, Brep};
use super::super::super::geom::{norm, sub};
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
        let body = BodyGaps {
            closed: true,
            whole: true,
            open_edges: 0,
            vertex_gap: 0.0,
            edge_gap: gap,
            edge_gap_at: Some((Some(0), f, [1.0, 2.0, 3.0])),
            unmeasured: 0,
        };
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

/// A box ten wide, its top in two faces on one plane: the corners, then the points `on` the border from one corner of the
/// top to the one across, and the facets of either face beside it.
fn box_with_border(on: &[[f64; 3]], one: &[[usize; 3]], other: &[[usize; 3]]) -> Brep {
    box_with_top(on, one, other, None)
}

/// [`box_with_border`], its second top face `bent`: on that surface, the corner of it that is off the border that high.
fn box_with_top(on: &[[f64; 3]], one: &[[usize; 3]], other: &[[usize; 3]], bent: Option<(Surface, f64)>) -> Brep {
    let corner = |i: usize| [i & 1, i >> 1 & 1, i >> 2].map(|b| 10.0 * b as f64);
    let mut p: Vec<[f64; 3]> = (0..8).map(corner).chain(on.iter().copied()).collect();
    if let Some((_, height)) = bent {
        p[5][2] = height;
    }
    let (down, up, front, back, left, right) =
        ([0.0, 0.0, -1.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
    let sides: [(&[[usize; 3]], [f64; 3]); 7] = [
        (one, up),
        (other, up),
        (&[[0, 2, 3], [0, 3, 1]], down),
        (&[[0, 1, 5], [0, 5, 4]], front),
        (&[[2, 6, 7], [2, 7, 3]], back),
        (&[[0, 4, 6], [0, 6, 2]], left),
        (&[[1, 3, 7], [1, 7, 5]], right),
    ];
    let (mut pos, mut owner, mut groups) = (Vec::new(), Vec::new(), Vec::new());
    for (id, (facets, normal)) in sides.into_iter().enumerate() {
        let tris = (owner.len()..owner.len() + facets.len()).collect();
        owner.extend(facets.iter().map(|_| id as i64));
        pos.extend(facets.iter().flatten().flat_map(|&i| p[i]));
        let surface = Some(bent.filter(|_| id == 1).map_or(Surface::Plane { origin: p[facets[0][0]], normal }, |(s, _)| s));
        groups.push(Group { id, tris, surface, patch: None, max_deviation: 0.0, tol: None });
    }
    let mesh = Mesh::new(pos).expect("a mesh");
    brep::build(&mesh, &Painted { owner, groups, ..Default::default() }).expect("the box")
}

/// A border that runs back over itself on its way has a vertex where it turns back, and an edge for each stretch: the
/// solid is valid. So has one that turns back over two points within the tolerance of each other, at the first of them,
/// and one that comes to its turn in steps within the tolerance, more than that in all. A step back within the tolerance
/// has none: its two vertices would stand on each other.
#[test]
fn a_border_that_turns_back_has_a_vertex_there() {
    let (turn, back, near) = ([6.0, 4.0, 10.0], [4.0, 6.0, 10.0], 1e-5);
    let (one, other) = ([[4, 8, 9], [4, 9, 6], [9, 7, 6]], [[4, 5, 8], [5, 7, 8], [8, 7, 9]]);
    let plain = box_with_border(&[turn, back], &one, &other);
    let pair = [turn, [turn[0], turn[1] + near, turn[2]], back];
    let pair = box_with_border(&pair, &[[4, 8, 9], [4, 9, 10], [4, 10, 6], [10, 7, 6]], &[[4, 5, 8], [5, 7, 8], [8, 7, 9], [9, 7, 10]]);
    let within = box_with_border(&[[5.0, 5.0, 10.0], [5.0 - near, 5.0, 10.0]], &one, &other);
    let on = |steps: f64| [turn[0] + 0.74 * steps * plain.tolerance, turn[1] + 0.52 * steps * plain.tolerance, turn[2]];
    let short = box_with_border(
        &[turn, on(1.0), on(2.0), back],
        &[[4, 8, 9], [4, 9, 10], [4, 10, 11], [4, 11, 6], [11, 7, 6]],
        &[[4, 5, 8], [8, 5, 9], [9, 5, 10], [5, 7, 10], [10, 7, 11]],
    );
    // the box's eight vertices and twelve edges, and the border's
    for (b, turns, near_points) in [(plain, 2, false), (pair, 2, true), (short, 2, true), (within, 0, true)] {
        assert!(b.tolerance > near && b.tolerance < 1.0, "{}", b.tolerance);
        let j = judge(&b, &Watch::none()).expect("a verdict");
        assert!(j.valid, "{turns}: {}", j.line);
        assert_eq!((b.faces.len(), b.vertices.len(), b.edges.len()), (7, 8 + turns, 13 + turns));
        // through the points near each other an edge may bend, within the tolerance
        let lines = b.edges.iter().filter(|e| matches!(e.curve, brep::EdgeCurve::Line { .. })).count();
        assert!(lines >= 12 && (near_points || lines == b.edges.len()), "{turns}: {lines} lines");
    }
}

/// A border that runs ten tolerances out from its end, back to half a tolerance beside it, and on over the same ground: one
/// edge, as a vertex there would stand on its end. One that comes back to five has its two vertices. Both solids are valid,
/// no vertex within the tolerance of another.
#[test]
fn a_border_that_turns_back_beside_its_end_is_one_edge() {
    let (one, other) = ([[4, 8, 9], [4, 9, 6], [9, 7, 6]], [[4, 5, 8], [5, 7, 8], [8, 7, 9]]);
    let tol = box_with_border(&[[6.0, 4.0, 10.0], [4.0, 6.0, 10.0]], &one, &other).tolerance;
    // a point of the top by its way along the border and off it, in tolerances
    let at = |along: f64, off: f64| [(along + off) * tol * 0.5_f64.sqrt(), (along - off) * tol * 0.5_f64.sqrt(), 10.0];
    for (back, turns) in [(0.5, 0), (5.0, 2)] {
        let b = box_with_border(&[at(10.0, 0.3), at(back, -0.3)], &one, &other);
        assert!((b.tolerance - tol).abs() < 1e-9 * tol, "{} {tol}", b.tolerance);
        assert_eq!((b.faces.len(), b.vertices.len(), b.edges.len()), (7, 8 + turns, 13 + turns), "back to {back}");
        let j = judge(&b, &Watch::none()).expect("a verdict");
        assert!(j.valid, "back to {back}: {}", j.line);
        for (i, v) in b.vertices.iter().enumerate() {
            assert!(b.vertices[..i].iter().all(|w| norm(sub(*v, *w)) > b.tolerance), "back to {back}: vertex {i} beside another");
        }
    }
}

/// A cylinder that crosses a plane in a line, the border of the two, its axis turned about that line by a hair: along the
/// few points about a step back the two meet in a line as far as the tolerance tells, along the whole border in none. No
/// line runs past the step then, so it has its two vertices.
#[test]
fn a_border_is_asked_as_a_whole_whether_a_known_curve_runs_past_its_turns() {
    let (radius, slope, half) = (20.0_f64, 10.0_f64.to_radians(), 0.5_f64.sqrt());
    // a point by its way along the border, from the middle, its way off it in the plane, and its height
    let at = |s: f64, w: f64, z: f64| [5.0 + half * (s - w), 5.0 + half * (s + w), z];
    let on = [at(-1.5, 0.0, 10.0), at(0.5, -0.01, 10.0), at(-0.5, 0.01, 10.0), at(1.5, 0.0, 10.0)];
    let one = [[4, 8, 6], [8, 9, 10], [8, 10, 6], [10, 11, 6], [11, 7, 6]];
    let other = [[4, 5, 8], [8, 5, 9], [9, 5, 11], [9, 11, 10], [11, 5, 7]];
    // the axis, as far from the border along all of it, and how high the cylinder is at the corner off the border
    let (across, down) = (radius * slope.sin(), 10.0 - radius * slope.cos());
    let corner = down + (radius * radius - (50.0_f64.sqrt() + across).powi(2)).sqrt();
    let bent = |turn: f64| {
        let axis = [half * (1.0 - turn / slope.tan()), half * (1.0 + turn / slope.tan()), turn];
        let long = axis.iter().map(|x| x * x).sum::<f64>().sqrt();
        let surface = Surface::Cylinder { axis: axis.map(|x| x / long), point: at(0.0, across, down), radius };
        box_with_top(&on, &one, &other, Some((surface, corner)))
    };
    let tol = bent(0.0).tolerance;
    for (turn, turns) in [(0.0, 0), (0.3 * tol, 2)] {
        let b = bent(turn);
        assert_eq!((b.faces.len(), b.vertices.len(), b.edges.len()), (7, 8 + turns, 13 + turns), "{turn}");
        let j = judge(&b, &Watch::none()).expect("a verdict");
        assert!(j.valid, "{turn}: {}", j.line);
    }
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
