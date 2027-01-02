use super::brep::FaceSurface;
use super::*;

/// A closed cylinder of `radius` and `height` along z, `n` facets round, outward-facing.
fn cylinder(radius: f64, height: f64, n: u32) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
    let mut positions = Vec::new();
    for z in [0.0, height] {
        for i in 0..n {
            let a = std::f64::consts::TAU * f64::from(i) / f64::from(n);
            positions.push([radius * a.cos(), radius * a.sin(), z]);
        }
    }
    positions.push([0.0, 0.0, 0.0]);
    positions.push([0.0, 0.0, height]);
    let (bottom, top) = (2 * n, 2 * n + 1);
    let mut triangles = Vec::new();
    for i in 0..n {
        let j = (i + 1) % n;
        triangles.push([i, j, n + j]);
        triangles.push([i, n + j, n + i]);
        triangles.push([bottom, j, i]);
        triangles.push([top, n + i, n + j]);
    }
    (positions, triangles)
}

#[test]
fn a_tessellated_cylinder_is_fitted_a_cylinder_and_two_planes() {
    let (radius, height) = (10.0, 20.0);
    let (positions, triangles) = cylinder(radius, height, 64);
    let made = the_one(reconstruct(&positions, &triangles, 0.01).unwrap());
    let faces = &made.brep.faces;
    let cylinder_radius: Vec<f64> = faces
        .iter()
        .filter_map(|f| match f.surface {
            FaceSurface::Cylinder { radius, .. } => Some(radius),
            _ => None,
        })
        .collect();
    let planes = faces.iter().filter(|f| matches!(f.surface, FaceSurface::Plane { .. })).count();
    assert_eq!((cylinder_radius.len(), planes, faces.len()), (1, 2, 3));
    assert!((cylinder_radius[0] - radius).abs() < 1e-3, "radius {}", cylinder_radius[0]);
    assert_eq!((made.brep.surface_faces(), made.brep.facet_faces(), made.brep.bodies), (3, 0, 1));
    assert_eq!((made.checked.ended, made.checked.given_up), (brep::Ended::Clean, 0));
    assert!(made.triangles.iter().copied().eq(0..triangles.len()));
}

/// A shaft, a ball's zone on it hardly thicker than the shaft, and a round down to a thinner shaft, as made of its own
/// surfaces: every edge on the circle the mesh has it on. Ball and round meet in two circles, and the edge is on the
/// larger; ball and shaft are within the tolerance of touching, and cross 1.02 mm from where they would.
#[test]
fn a_ball_between_two_shafts_keeps_its_edges() {
    // the ball's middle and radius; the round's foot, which is on the ball, its middle circle and its size
    let (middle, ball, shaft) = (5.240_927_f64, 15.014_895_f64, 14.98_f64);
    let (foot, inner, size) = (14.093_365_f64, 9.088_713_f64, 3.039_f64);
    let on_ball = |z: f64| ((z - middle) / ball).asin();
    let (from, to) = ((shaft / ball).acos(), on_ball(foot));
    let mut rings = vec![[0.0, shaft]];
    rings.extend((0..=8).map(|i| from + (to - from) * f64::from(i) / 8.0).map(|a| [middle + ball * a.sin(), ball * a.cos()]));
    rings.extend((1..=12).map(|i| std::f64::consts::FRAC_PI_2 * f64::from(i) / 12.0).map(|a| [foot + size * a.sin(), inner + size * a.cos()]));
    rings.push([foot + size + 2.063, inner]);
    let (positions, triangles) = turned(&rings, 96);
    let made = the_one(reconstruct(&positions, &triangles, 0.05).unwrap());
    assert_eq!((made.brep.surface_faces(), made.brep.facet_faces(), made.checked.ended), (6, 0, brep::Ended::Clean));
    let mut circles: Vec<[f64; 2]> = Vec::new();
    for e in &made.brep.edges {
        let brep::EdgeCurve::Circle { frame, radius } = e.curve else { panic!("an edge that is no circle") };
        circles.push([frame.origin[2], radius]);
    }
    circles.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let want = [rings[0], rings[1], rings[9], rings[21], rings[22]];
    assert_eq!(circles.len(), want.len());
    for (got, want) in circles.iter().zip(want) {
        assert!((got[0] - want[0]).abs() < 0.02 && (got[1] - want[1]).abs() < 0.02, "{got:?}, not {want:?}");
    }
}

/// The closed mesh of a profile turned round z: `rings` (height, radius) from the lowest up, `n` facets round, a fan on
/// each end, outward-facing.
fn turned(rings: &[[f64; 2]], n: u32) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
    let mut positions = Vec::new();
    for &[z, r] in rings {
        for i in 0..n {
            let a = std::f64::consts::TAU * f64::from(i) / f64::from(n);
            positions.push([r * a.cos(), r * a.sin(), z]);
        }
    }
    let last = positions.len() as u32 - n;
    positions.extend([[0.0, 0.0, rings[0][0]], [0.0, 0.0, rings[rings.len() - 1][0]]]);
    let mut triangles = Vec::new();
    for i in 0..n {
        let j = (i + 1) % n;
        for a in (0..last).step_by(n as usize) {
            triangles.extend([[a + i, a + j, a + n + j], [a + i, a + n + j, a + n + i]]);
        }
        triangles.extend([[last + n, j, i], [last + n + 1, last + i, last + j]]);
    }
    (positions, triangles)
}

/// The one solid of a mesh of one body.
fn the_one(mut made: Vec<Reconstruction>) -> Reconstruction {
    assert_eq!(made.len(), 1);
    made.remove(0)
}

/// A cube of side `s` at `o` as points and triangles facing out, or into it (`inward`: a cavity's shell).
fn cube(o: [f64; 3], s: f64, inward: bool) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
    let positions = (0..8u32).map(|i| [0, 1, 2].map(|k| o[k] + s * f64::from((i >> k) & 1))).collect();
    let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
    let triangles = quads.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
    (positions, triangles.map(|[a, b, c]| if inward { [a, c, b] } else { [a, b, c] }).collect())
}

/// Meshes put into one, a triangle of each in turn while it has any; with each, its triangles' numbers in the whole.
fn together(meshes: &[(Vec<[f64; 3]>, Vec<[u32; 3]>)]) -> (Vec<[f64; 3]>, Vec<[u32; 3]>, Vec<Vec<usize>>) {
    let (mut positions, mut triangles, mut of) = (Vec::new(), Vec::new(), vec![Vec::new(); meshes.len()]);
    let mut first = Vec::new();
    for (p, _) in meshes {
        first.push(positions.len() as u32);
        positions.extend_from_slice(p);
    }
    for t in 0..meshes.iter().map(|m| m.1.len()).max().unwrap() {
        for (k, (_, tris)) in meshes.iter().enumerate() {
            if let Some(tri) = tris.get(t) {
                of[k].push(triangles.len());
                triangles.push(tri.map(|i| i + first[k]));
            }
        }
    }
    (positions, triangles, of)
}

/// A mesh of several bodies becomes a solid a body, each the very one it becomes alone: a coarse cylinder, one a tenth
/// its size too small for the tolerance given, painted at the most it takes, and a cube with a cavity, one body of two
/// shells. Each names its own triangles, though the mesh has them mixed.
#[test]
fn each_body_becomes_the_solid_it_is_alone() {
    let hollow = together(&[cube([0.0; 3], 30.0, false), cube([10.0; 3], 10.0, true)]);
    let moved = |(p, t): (Vec<[f64; 3]>, Vec<[u32; 3]>), x: f64| (p.iter().map(|q| [q[0] + x, q[1], q[2]]).collect(), t);
    let bodies = [cylinder(10.0, 20.0, 64), moved(cylinder(1.0, 2.0, 48), 50.0), moved((hollow.0, hollow.1), 100.0)];
    let (positions, triangles, of) = together(&bodies);
    let made = reconstruct(&positions, &triangles, 0.05).unwrap();
    assert_eq!(made.len(), 3);
    for (k, (one, (p, t))) in made.iter().zip(&bodies).enumerate() {
        let alone = the_one(reconstruct(p, t, 0.05).unwrap());
        assert_eq!(one.triangles, of[k], "body {k}");
        assert_eq!((one.tolerance, one.checked), (alone.tolerance, alone.checked), "body {k}");
        let (b, a) = (&one.brep, &alone.brep);
        assert_eq!((b.bodies, &b.shells, b.tolerance, b.mesh_volume), (1, &a.shells, a.tolerance, a.mesh_volume), "body {k}");
        assert_eq!((&b.vertices, &b.facet_face, &b.demotions), (&a.vertices, &a.facet_face, &a.demotions), "body {k}");
        let faces = |b: &brep::Brep| b.faces.iter().map(|f| (f.fit, f.same_sense, f.loops.clone(), f.body, f.shell)).collect::<Vec<_>>();
        assert_eq!(faces(b), faces(a), "body {k}");
    }
    assert_eq!((made[0].tolerance, made[2].brep.shells.len()), (0.05, 2));
    let most = measurements::MAX_TOL * 12.0f64.sqrt();
    assert!((made[1].tolerance - most).abs() < 1e-9 && most < 0.05, "{}", made[1].tolerance);
    assert!((made[2].brep.mesh_volume - 26000.0).abs() < 1e-6);
}

/// A mesh with facets repeated becomes the solids it becomes without them, each body's triangles by the caller's numbers:
/// the first of those on one place.
#[test]
fn triangles_repeated_leave_the_solids_and_their_numbers() {
    let (positions, triangles, of) = together(&[cylinder(10.0, 20.0, 64), cube([50.0, 0.0, 0.0], 5.0, false)]);
    let plain = reconstruct(&positions, &triangles, 0.05).unwrap();
    // every third triangle again right after itself, from its next corner on, and the first ten once more at the end
    let (mut many, mut first) = (Vec::new(), Vec::new());
    for (t, &[a, b, c]) in triangles.iter().enumerate() {
        first.push(many.len());
        many.push([a, b, c]);
        if t % 3 == 0 {
            many.push([b, c, a]);
        }
    }
    many.extend_from_slice(&triangles[..10]);
    let made = reconstruct(&positions, &many, 0.05).unwrap();
    assert_eq!((plain.len(), made.len()), (2, 2));
    for (k, (one, alone)) in made.iter().zip(&plain).enumerate() {
        assert_eq!(alone.triangles, of[k], "body {k}");
        assert!(one.triangles.iter().copied().eq(of[k].iter().map(|&t| first[t])), "body {k}: {:?}", one.triangles);
        assert_eq!((one.tolerance, one.checked), (alone.tolerance, alone.checked), "body {k}");
        assert_eq!((&one.brep.vertices, &one.brep.facet_face), (&alone.brep.vertices, &alone.brep.facet_face), "body {k}");
    }
}

/// A body whose facets alone are no solid (a corner of one facet off the others' by more than so small a mesh pairs
/// vertices within, and less than the whole does): the mesh is built whole, and taken apart, a solid a body all the
/// same, each with its own shells, faces, edges, vertices, triangles and volume.
#[test]
fn a_body_refused_alone_is_taken_out_of_the_whole() {
    let bodies = [cube([0.0; 3], 1000.0, false), cube([250.0; 3], 500.0, true), cube([2000.0, 0.0, 0.0], 1.0, false)];
    let cracked = |d: f64| {
        let mut small = bodies[2].clone();
        let c = small.1[0][0] as usize;
        small.0.push([small.0[c][0] + d, small.0[c][1], small.0[c][2]]);
        small.1[0][0] = 8;
        small
    };
    // one of the two ways the corner is paired with the others by the whole mesh
    let made = [5e-4, -5e-4].into_iter().find_map(|d| {
        assert!(reconstruct(&cracked(d).0, &cracked(d).1, 0.05).is_err_and(|e| e.contains("not closed")));
        let (positions, triangles, of) = together(&[bodies[0].clone(), bodies[1].clone(), cracked(d)]);
        reconstruct(&positions, &triangles, 0.05).ok().map(|made| (made, of))
    });
    let (made, of) = made.unwrap();
    let mut hollow = [of[0].clone(), of[1].clone()].concat();
    hollow.sort_unstable();
    assert_eq!(made.iter().map(|m| &m.triangles).collect::<Vec<_>>(), [&hollow, &of[2]]);
    for (one, (shells, volume)) in made.iter().zip([(vec![false, true], 1e9 - 1.25e8), (vec![false], 1.0)]) {
        let b = &one.brep;
        assert_eq!((b.bodies, b.shells.iter().map(|s| (s.body, s.void)).collect::<Vec<_>>()), (1, shells.iter().map(|v| (0, *v)).collect()));
        assert!((b.mesh_volume / volume - 1.0).abs() < 2e-3, "{} against {volume}", b.mesh_volume);
        assert_eq!((b.vertices.len(), b.facet_face.len()), (8 * shells.len(), one.triangles.len()));
        assert_eq!(b.vertices.len() + b.faces.len(), b.edges.len() + 2 * shells.len(), "Euler's count");
        assert!(b.faces.iter().all(|f| f.body == 0 && f.shell < shells.len()));
        // every edge used once each way, by the faces of its own solid
        let mut used = vec![[0, 0]; b.edges.len()];
        for &(e, forward) in b.faces.iter().flat_map(|f| f.loops.iter().flatten()) {
            used[e][usize::from(forward)] += 1;
        }
        assert!(used.iter().all(|u| *u == [1, 1]), "{used:?}");
        // each triangle's face lies on it
        for (&t, &f) in one.triangles.iter().zip(&b.facet_face) {
            let surface = b.faces[f].fit.unwrap();
            let (positions, triangles, _) = together(&[bodies[0].clone(), bodies[1].clone(), bodies[2].clone()]);
            assert!(triangles[t].iter().all(|&i| surface.distance(positions[i as usize]).abs() < 1e-3), "triangle {t}");
        }
    }
}

#[test]
fn hostile_meshes_are_refused_not_panicked_on() {
    let (positions, triangles) = cylinder(1.0, 1.0, 8);
    assert!(reconstruct(&positions, &[], 0.01).is_err());
    assert!(reconstruct(&positions, &[[0, 1, 99]], 0.01).is_err());
    assert!(reconstruct(&positions, &triangles, f64::NAN).is_err());
    assert!(reconstruct(&positions, &triangles, 0.0).is_err());
    let mut bad = positions.clone();
    bad[0] = [f64::NAN, 0.0, 0.0];
    assert!(reconstruct(&bad, &triangles, 0.01).is_err());
    // open: the top cap left out
    let open: Vec<[u32; 3]> = triangles.iter().enumerate().filter(|(k, _)| k % 4 != 3).map(|(_, t)| *t).collect();
    assert!(reconstruct(&positions, &open, 0.01).is_err());
    // every vertex on one point: no extent
    let flat = vec![[1.0, 1.0, 1.0]; 3];
    assert!(reconstruct(&flat, &[[0, 1, 2]], 0.01).is_err());
}

/// The cylinder as a mesh of its own, and a facet number past it.
fn cylinder_mesh() -> (mesh::Mesh, usize) {
    let (positions, triangles) = cylinder(3.0, 10.0, 24);
    let flat: Vec<f64> = triangles.iter().flat_map(|t| t.iter().flat_map(|&i| positions[i as usize])).collect();
    let mesh = mesh::Mesh::new(flat).unwrap();
    let past = mesh.count + 2;
    (mesh, past)
}

#[cfg(feature = "classic")]
#[test]
fn a_facet_the_mesh_has_none_of_gets_an_empty_answer_of_the_classic_flow() {
    use painting::Explorer;
    let (mesh, past) = cylinder_mesh();
    let w = watch::Watch::none();
    for t in [past, usize::MAX] {
        // a plane's checks read it as a facet with no neighbour
        let (facets, plane_of, set) = ([0, t, 1], vec![0; mesh.count], plane_detection::Settings::default());
        for check in [
            plane_detection::alike_beside,
            plane_detection::gentle_outline,
            plane_detection::open_strip,
            plane_detection::creased_round,
            plane_detection::stands_apart,
        ] {
            check(&mesh, &facets, &plane_of, 0, &set);
        }
        plane_detection::flat_inside(&mesh, &facets, &plane_of, 0, &set, &w);
        assert!(!plane_detection::chord_across_walls(&mesh, &[t], &plane_of, 0, &set, 1.0, &w));
        assert!(!plane_detection::chord_of_curve(&mesh, &facets, &plane_of, 1, &set, 1.0, &w));
        // a walk from it explores nothing
        let free = vec![usize::MAX; mesh.count];
        assert!(painting::Classic.explore(t, &mesh, &free, measurements::FaceTol::Chord, mesh.exact(), &w).facets.is_empty());
    }
}

#[test]
fn a_facet_the_mesh_has_none_of_gets_an_empty_answer() {
    use measurements::{face_distance, face_distances, grown_outline, shared_edge, shrunk_outline};
    use painting::Explorer;
    let (mesh, past) = cylinder_mesh();
    let w = watch::Watch::none();
    let plane = surface::Surface::Plane { origin: [0.0; 3], normal: [0.0, 0.0, 1.0] };
    for t in [past, usize::MAX] {
        assert!(mesh.corner(t, 0).iter().all(|c| c.is_nan()));
        assert!(mesh.edges(t).is_empty());
        assert_eq!(mesh.parts(&[t], &w), vec![vec![t]]);
        assert!(!mesh.shared_corners(&[t, t, t], 1, &w));
        assert_eq!(face_distance(t, &mesh, &plane), 0.0);
        assert!(face_distances(t, &mesh, &plane).iter().all(|d| d.is_nan()));
        assert_eq!((shared_edge(&mesh, t, 0), shared_edge(&mesh, 0, t)), (0.0, 0.0));
        assert_eq!(grown_outline((2.0, 3.0), t, &mesh, |_| true), (2.0, 3.0));
        assert_eq!(shrunk_outline((2.0, 3.0), t, &mesh, |_| true), (2.0, 3.0));
        // a region naming it is one nothing fits
        for kind in [surface::Kind::Plane, surface::Kind::Cylinder, surface::Kind::Cone, surface::Kind::Sphere, surface::Kind::Torus] {
            assert!(fit::fit_region_as(kind, &[0, t, 1], &mesh, &w).is_none());
            assert!(fit_ng::fit_region_as(kind, &[0, t, 1], &mesh, mesh.exact(), &w).is_none());
        }
        assert_eq!((fit::gather(&[0, t], &mesh, &w).n, fit_ng::gather(&[0, t], &mesh, &w).n), (0, 0));
        // a walk from it explores nothing
        let free = vec![usize::MAX; mesh.count];
        assert!(painting::ExplorerNg::default().explore(t, &mesh, &free, measurements::FaceTol::Chord, mesh.exact(), &w).facets.is_empty());
    }
    assert!(mesh.corner(0, 3).iter().all(|c| c.is_nan()));
    assert!(mesh.corner(0, 2).iter().all(|c| c.is_finite()));
}

#[cfg(feature = "validate")]
#[test]
fn a_painting_of_another_mesh_is_measured_and_reported() {
    use painting::{Group, Painted};
    let (mesh, past) = cylinder_mesh();
    let w = watch::Watch::none();
    let n = mesh.count;
    let plane = surface::Surface::Plane { origin: [0.0; 3], normal: [0.0, 0.0, 1.0] };
    let group = |id: usize, tris: Vec<usize>| Group { id, tris, surface: Some(plane), patch: None, max_deviation: 0.0, tol: None };
    let bugs = |p: &Painted| {
        let dev = measurements::measure(&mesh, p, &w);
        assert_eq!((dev.levels.len(), dev.triangle.len(), dev.groups.len()), (3 * n, n, p.groups.len()));
        measurements::outline(&mesh, &p.owner, &w);
        validate::counts(&validate::validate(&mesh, p, &dev, &w)).0
    };
    // a facet past the mesh, and owners that end before it does
    let p = Painted { groups: vec![group(0, vec![0, past, usize::MAX])], owner: vec![0], fills: 1, unpainted: 0 };
    assert_eq!(bugs(&p), 2);
    // what its owners do not reach is in no group: all but the first facet's area
    let dev = measurements::measure(&mesh, &p, &w);
    assert!(dev.share[3] > 0.9 && dev.share[3] < 1.0, "{:?}", dev.share);
    // no owners at all
    assert_eq!(bugs(&Painted { groups: vec![group(0, (0..n).collect())], owner: vec![], fills: 1, unpainted: 0 }), n);
    // groups numbered otherwise than by their place
    let halves = Painted {
        groups: vec![group(7, (0..n / 2).collect()), group(usize::MAX, (n / 2..n).collect())],
        owner: (0..n).map(|t| i64::from(t >= n / 2)).collect(),
        fills: 2,
        unpainted: 0,
    };
    assert_eq!(bugs(&halves), 2);
    // a painting that fits has none
    let whole = Painted { groups: vec![group(0, (0..n).collect())], owner: vec![0; n], fills: 1, unpainted: 0 };
    assert_eq!(bugs(&whole), 0);
}

#[test]
fn numbers_that_do_not_fit_get_no_answer() {
    use geom::{clamped, solve_n, wcov, wmean};
    let w = watch::Watch::none();
    // a singular system, and one whose answer is past any number; rows are put in another order as they need
    assert!(solve_n([[1.0, 2.0], [2.0, 4.0]], [1.0, 2.0]).is_none());
    assert!(solve_n([[1e-299]], [1e300]).is_none());
    assert_eq!(solve_n([[0.0, 4.0], [2.0, 0.0]], [4.0, 2.0]), Some([1.0, 1.0]));
    assert_eq!(solve_n([[1.0, 2.0, 1.0], [2.0, 4.0, 1.0], [0.0, 1.0, 3.0]], [4.0, 7.0, 4.0]), Some([1.0, 1.0, 1.0]));
    // weights past the points count for nothing
    assert_eq!(wmean(&w, &[[1.0, 2.0, 3.0]], &[1.0; 4], 1.0), [1.0, 2.0, 3.0]);
    assert_eq!(wcov(&w, &[[1.0, 2.0, 3.0]], &[1.0; 4], 1.0, [1.0, 2.0, 3.0]), [0.0; 6]);
    // bounds that are no range hold nothing; a range holds as clamp does
    assert!(clamped(1.0, 2.0, 1.0).is_nan() && clamped(1.0, f64::NAN, 2.0).is_nan() && clamped(1.0, 0.0, f64::NAN).is_nan());
    assert_eq!((clamped(0.5, 1.0, 2.0), clamped(1.5, 1.0, 2.0), clamped(9.0, 1.0, 2.0), clamped(3.0, 3.0, 3.0)), (1.0, 1.5, 2.0, 3.0));
    assert!(clamped(f64::NAN, 1.0, 2.0).is_nan());
    // a region numbered past any list
    let added = steps::Event::RegionAdded { region: usize::MAX, kind: surface::Kind::Plane, facets: vec![0, 9] };
    let merged = steps::Event::Merged { from: usize::MAX, into: usize::MAX - 1, refitted: None };
    assert_eq!(steps::owners(&[(0, added.clone())], 2), vec![usize::MAX, usize::MAX]);
    assert_eq!(steps::owners(&[(0, added), (1, merged)], 2), vec![usize::MAX - 1, usize::MAX]);
    // a line of more points than a count holds
    let flat = nurbs::Nurbs::new(
        [1, 1],
        [2, 2],
        vec![[0.0; 3], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
        [vec![0.0, 0.0, 1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]],
        &w,
    );
    assert!(flat.unwrap().iso(0, 0.5, usize::MAX, &w).is_empty());
}

/// A mesh's tolerance is its own fields (`diagonal`, `on_rel`), which a caller may write: with one that is no length
/// the flows still end, with an answer or a refusal.
#[test]
fn a_tolerance_that_is_no_length_ends_the_flows() {
    use pipeline::{FLOWS, Options, untessellate};
    use std::sync::atomic::{AtomicUsize, Ordering};
    type Change = fn(&mut mesh::Mesh);
    let changes: [Change; 5] = [|m| m.on_rel = -1.0, |m| m.on_rel = 0.0, |m| m.on_rel = f64::NAN, |m| m.diagonal = f64::NAN, |m| m.diagonal = -1.0];
    for change in changes {
        for &flow in FLOWS {
            for tol in [None, Some(1e-3)] {
                let (mut mesh, _) = cylinder_mesh();
                change(&mut mesh);
                // a run that would go on for ever is stopped, and fails here
                let asks = AtomicUsize::new(0);
                let stop = || asks.fetch_add(1, Ordering::Relaxed) > 50_000_000;
                let got = untessellate(mesh, &Options { flow, tol, ..Options::default() }, &watch::Watch::new(&stop, &|_| {}));
                assert!(!matches!(got, Err(watch::Error::Cancelled)), "{flow:?}, tol {tol:?}: it did not end");
            }
        }
    }
}
