//! Exploring (painting::Explorer, the classic walk painting::Classic) on meshes made, not stored (untessellator-shapes): each
//! primitive, faces joined at creases and tangent, the facets reordered, split, flipped or moved off their surface. A
//! fault found is kept as an ignored test naming it, until the walk reads it.

mod bend;
mod borders;
mod face_tol;
mod merged;
mod ng;
#[cfg(feature = "steps")]
mod ng_trace;
mod places;

use untessellator::geom::*;
use untessellator::measurements::FaceTol;
use untessellator::mesh::Mesh;
use untessellator::painting::{Classic, Explorer};
use untessellator::surface::{Kind, Surface};
use untessellator::watch::Watch;
use untessellator_shapes as shapes;

/// Exploring from `t` as the game's trial does: the planes held at the mesh's tolerance, its surface and facets.
fn explore(t: usize, mesh: &Mesh, owner: &[usize], face_tol: FaceTol, watch: &Watch) -> (Surface, Vec<usize>) {
    let e = Classic.explore(t, mesh, owner, face_tol, mesh.exact(), watch);
    (e.surface, e.facets)
}

/// A quarter fillet of radius 10 round z (6 strips, facets 4 to 15) between two planes tangent to it (x from -20 to
/// 0 at y = 10, facets 0 to 3; y from 0 to -20 at x = 10, facets 16 to 19), height 5, each quad split in half.
fn fillet_between_planes() -> Mesh {
    let at = |deg: f64, z: f64| {
        let a = deg.to_radians();
        [10.0 * a.cos(), 10.0 * a.sin(), z]
    };
    let mut p = Vec::new();
    let mut quad = |a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]| {
        for q in [a, b, c, a, c, d] {
            p.extend(q);
        }
    };
    for x0 in [-20.0, -10.0] {
        quad([x0, 10.0, 0.0], [x0, 10.0, 5.0], [x0 + 10.0, 10.0, 5.0], [x0 + 10.0, 10.0, 0.0]);
    }
    for k in 0..6 {
        let (a0, a1) = (90.0 - 15.0 * k as f64, 75.0 - 15.0 * k as f64);
        quad(at(a0, 0.0), at(a0, 5.0), at(a1, 5.0), at(a1, 0.0));
    }
    for y0 in [0.0, -10.0] {
        quad([10.0, y0, 0.0], [10.0, y0, 5.0], [10.0, y0 - 10.0, 5.0], [10.0, y0 - 10.0, 0.0]);
    }
    Mesh::new(p).unwrap()
}

#[test]
fn exploring_takes_the_fillet_not_the_tangent_plane() {
    let m = fillet_between_planes();
    let owner = vec![usize::MAX; m.count];
    let fillet: Vec<usize> = (4..16).collect();
    // from the fillet's strip beside a plane (the plane's bend there the smaller), and from its middle
    for seed in [4, 8, 15] {
        let (s, mut tris) = explore(seed, &m, &owner, FaceTol::Chord, &Watch::none());
        tris.sort_unstable();
        assert_eq!(s.kind(), Kind::Cylinder, "from {seed}: {s:?} on {tris:?}");
        assert_eq!(tris, fillet, "from {seed}");
    }
}

#[test]
fn a_crease_stops_the_curve() {
    // four strips of a cylinder of radius 10 round z (15 degrees each, facets 0 to 7), then past a 60 degree crease
    // at its last edge a flat strip (facets 8 and 9), each quad split in half
    let at = |deg: f64, z: f64| {
        let a = deg.to_radians();
        [10.0 * a.cos(), 10.0 * a.sin(), z]
    };
    let mut p = Vec::new();
    let mut quad = |a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]| {
        for q in [a, b, c, a, c, d] {
            p.extend(q);
        }
    };
    for k in 0..4 {
        let (a0, a1) = (15.0 * k as f64, 15.0 * (k + 1) as f64);
        quad(at(a0, 0.0), at(a1, 0.0), at(a1, 5.0), at(a0, 5.0));
    }
    // the last strip's chord (from 45 to 60 degrees: towards 142.5 degrees), turned 60 degrees further: on 10 mm
    let (e0, e1) = (at(60.0, 0.0), at(60.0, 5.0));
    let d = (142.5f64 + 60.0).to_radians();
    let off = [10.0 * d.cos(), 10.0 * d.sin(), 0.0];
    quad(e0, add(e0, off), add(e1, off), e1);
    let m = Mesh::new(p).unwrap();
    let bend = m.adjacency[7].iter().chain(&m.adjacency[6]).find(|e| e.neighbor >= 8).map(|e| e.angle).unwrap();
    // past the bend the walk may cross (painting's BEND_MAX, 30 degrees)
    assert!(bend > 30.0, "the crease bends {bend}");
    let w = Watch::none();
    // exploring from the cylinder never crosses it
    let (_, tris) = explore(2, &m, &vec![usize::MAX; m.count], FaceTol::Chord, &w);
    assert!(!tris.contains(&8) && !tris.contains(&9), "{tris:?}");
}

/// Exploring `m` from `seed` with nothing owned: the kind found and its facets, sorted.
fn explored(m: &Mesh, seed: usize) -> (Kind, Vec<usize>) {
    explored_by(&Classic, m, seed)
}

/// [`explored`], by explorer `e`.
fn explored_by(e: &dyn Explorer, m: &Mesh, seed: usize) -> (Kind, Vec<usize>) {
    let got = e.explore(seed, m, &vec![usize::MAX; m.count], FaceTol::Chord, m.exact(), &Watch::none());
    let mut tris = got.facets;
    tris.sort_unstable();
    (got.surface.kind(), tris)
}

#[test]
fn exploring_takes_each_primitive_whole() {
    use shapes::{cone, cylinder, plane, sphere, torus};
    let cases = [
        ("a plane patch", plane(4.0, 3.0, 4, 3), Kind::Plane),
        ("a quarter cylinder", cylinder(5.0, 4.0, 3, 0.0, 90.0, 12), Kind::Cylinder),
        ("a half cylinder, its rims only", cylinder(5.0, 4.0, 1, 0.0, 180.0, 24), Kind::Cylinder),
        ("a cone", cone(2.0, 4.0, 3.0, 3, 0.0, 120.0, 12), Kind::Cone),
        ("a sphere's band", sphere(5.0, -30.0, 30.0, 6, 0.0, 90.0, 12), Kind::Sphere),
        ("a torus's outer quarter", torus(10.0, 2.0, -45.0, 45.0, 6, 0.0, 60.0, 12), Kind::Torus),
    ];
    for (name, soup, want) in cases {
        let placed =
            [("as made", soup.clone()), ("turned", soup.clone().turned(30.0).moved([3.0, -2.0, 5.0])), ("in metres", soup.clone().scaled(0.001))];
        for (how, s) in placed {
            let m = s.mesh();
            let all: Vec<usize> = (0..m.count).collect();
            // from its first facet (a corner of the patch) and from one in its middle
            for seed in [0, m.count / 2] {
                assert_eq!(explored(&m, seed), (want, all.clone()), "{name} {how}, from {seed}");
            }
        }
    }
}

#[test]
fn exploring_stops_at_a_crease_between_two_planes() {
    use shapes::plane;
    // z = 0 for x from 0 to 4, and folded up along x = 0 to x = 0 for z from 0 to 4: a 90 degree crease
    let flat = plane(4.0, 3.0, 4, 3);
    let wall = flat.clone().map(|[x, y, _]| [0.0, y, x]);
    let n = flat.count();
    let m = flat.and(&wall).mesh();
    for seed in [0, n - 1, n, m.count - 1] {
        let own: Vec<usize> = if seed < n { (0..n).collect() } else { (n..m.count).collect() };
        assert_eq!(explored(&m, seed), (Kind::Plane, own), "from {seed}");
    }
}

#[test]
fn exploring_from_any_facet_returns_its_own_face() {
    let m = fillet_between_planes();
    for seed in 0..m.count {
        let want = match seed {
            0..4 => (Kind::Plane, (0..4).collect()),
            4..16 => (Kind::Cylinder, (4..16).collect()),
            _ => (Kind::Plane, (16..20).collect()),
        };
        assert_eq!(explored(&m, seed), want, "from {seed}");
    }
}

#[test]
fn exploring_leaves_facets_others_own() {
    use shapes::cylinder;
    // a quarter cylinder, its first half of columns owned by region 0 (facets in column order: 6 a column)
    let m = cylinder(5.0, 4.0, 3, 0.0, 90.0, 12).mesh();
    let owner: Vec<usize> = (0..m.count).map(|f| if f < m.count / 2 { 0 } else { usize::MAX }).collect();
    let (s, mut tris) = explore(m.count - 1, &m, &owner, FaceTol::Chord, &Watch::none());
    tris.sort_unstable();
    assert_eq!(s.kind(), Kind::Cylinder);
    assert_eq!(tris, (m.count / 2..m.count).collect::<Vec<_>>());
}

#[test]
fn exploring_twice_gives_the_same_result() {
    use shapes::{cylinder, torus};
    let m = torus(10.0, 2.0, -45.0, 45.0, 6, 0.0, 60.0, 12).and(&cylinder(3.0, 2.0, 2, 0.0, 90.0, 8).moved([30.0, 0.0, 0.0])).mesh();
    // the same surface, to the bit, and the same facets in the same order
    let run = |seed: usize| format!("{:?}", explore(seed, &m, &vec![usize::MAX; m.count], FaceTol::Chord, &Watch::none()));
    for seed in [0, m.count / 3, m.count - 1] {
        assert_eq!(run(seed), run(seed), "from {seed}");
    }
}

#[test]
fn a_stopped_walk_returns_only_facets_of_the_mesh() {
    use shapes::torus;
    let m = torus(10.0, 2.0, -45.0, 45.0, 6, 0.0, 60.0, 12).mesh();
    let (stop, quiet) = (|| true, |_: untessellator::watch::Progress<'_>| {});
    let w = Watch::new(&stop, &quiet);
    let (_, tris) = explore(m.count / 2, &m, &vec![usize::MAX; m.count], FaceTol::Chord, &w);
    assert!(tris.iter().all(|&f| f < m.count), "{tris:?}");
}

/// A test shape: its name, facets, kind and the projection of a point onto its surface.
type Primitive = (&'static str, shapes::Soup, Kind, Box<dyn Fn(V3) -> V3>);

/// The five primitives (as in exploring_takes_each_primitive_whole), each with its kind and the projection of a
/// point onto its surface.
fn primitives() -> Vec<Primitive> {
    use shapes::{cone, cylinder, plane, sphere, torus};
    let rho = |q: V3| q[0].hypot(q[1]);
    // the cone's meridian from (2, 0) towards (4, 3), its unit direction
    let (dr, dz) = (2.0 / 13f64.sqrt(), 3.0 / 13f64.sqrt());
    vec![
        ("a plane patch", plane(4.0, 3.0, 4, 3), Kind::Plane, Box::new(|q: V3| [q[0], q[1], 0.0])),
        (
            "a quarter cylinder",
            cylinder(5.0, 4.0, 3, 0.0, 90.0, 12),
            Kind::Cylinder,
            Box::new(move |q: V3| [5.0 * q[0] / rho(q), 5.0 * q[1] / rho(q), q[2]]),
        ),
        (
            "a cone",
            cone(2.0, 4.0, 3.0, 3, 0.0, 120.0, 12),
            Kind::Cone,
            Box::new(move |q: V3| {
                let s = (rho(q) - 2.0) * dr + q[2] * dz;
                let r = 2.0 + s * dr;
                [r * q[0] / rho(q), r * q[1] / rho(q), s * dz]
            }),
        ),
        ("a sphere's band", sphere(5.0, -30.0, 30.0, 6, 0.0, 90.0, 12), Kind::Sphere, Box::new(|q: V3| scale(q, 5.0 / norm(q)))),
        (
            "a torus's outer quarter",
            torus(10.0, 2.0, -45.0, 45.0, 6, 0.0, 60.0, 12),
            Kind::Torus,
            Box::new(move |q: V3| {
                let c = scale([q[0], q[1], 0.0], 10.0 / rho(q));
                add(c, scale(sub(q, c), 2.0 / norm(sub(q, c))))
            }),
        ),
    ]
}

/// Where exploring misreads the primitives named in `names`, each changed by `change` (from a seed, 1 to 4): from
/// its first, middle and last facet, anything but its own kind on every facet.
fn misread(names: &[&str], change: impl Fn(&shapes::Soup, u64, &dyn Fn(V3) -> V3) -> shapes::Soup) -> Vec<String> {
    misread_by(&Classic, names, change)
}

/// [`misread`], by explorer `e`.
fn misread_by(e: &dyn Explorer, names: &[&str], change: impl Fn(&shapes::Soup, u64, &dyn Fn(V3) -> V3) -> shapes::Soup) -> Vec<String> {
    let mut bad = Vec::new();
    for (name, soup, want, onto) in primitives().iter().filter(|p| names.iter().any(|n| p.0.contains(n))) {
        for seed in 1..=4 {
            let m = change(soup, seed, onto).mesh();
            let all: Vec<usize> = (0..m.count).collect();
            for t in [0, m.count / 2, m.count - 1] {
                let (kind, tris) = explored_by(e, &m, t);
                if (kind, &tris) != (*want, &all) {
                    bad.push(format!("{name}, seed {seed}, from {t}: {kind:?} on {} of {}", tris.len(), m.count));
                }
            }
        }
    }
    bad
}

const CURVES: [&str; 4] = ["cylinder", "cone", "sphere", "torus"];

#[test]
fn exploring_ignores_the_facets_order() {
    let bad = misread(&["plane", "cylinder", "cone", "sphere", "torus"], |s, seed, _| s.clone().shuffled(seed));
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn exploring_takes_a_plane_however_it_is_faceted() {
    let changes: [(&str, &dyn Fn(&shapes::Soup, u64) -> shapes::Soup); 5] = [
        ("split", &|s, seed| s.clone().split(seed, 0.4, (0.2, 0.8), |q| q)),
        ("slivers", &|s, seed| s.clone().split(seed, 0.3, (0.01, 0.05), |q| q)),
        ("flipped", &|s, seed| s.clone().flipped(seed, 0.5)),
        ("noise", &|s, seed| s.clone().noisy(seed, 0.3 * s.mesh().exact())),
        ("all", &|s, seed| s.clone().split(seed, 0.4, (0.2, 0.8), |q| q).flipped(seed, 0.5).shuffled(seed).noisy(seed, 0.3 * s.mesh().exact())),
    ];
    for (how, change) in changes {
        let bad = misread(&["plane"], |s, seed, _| change(s, seed));
        assert!(bad.is_empty(), "{how}: {bad:#?}");
    }
}

/// Edges split at points moved onto the surface (as a finer export would place them).
fn split_onto(s: &shapes::Soup, seed: u64, onto: &dyn Fn(V3) -> V3) -> shapes::Soup {
    s.clone().split(seed, 0.4, (0.2, 0.8), onto)
}

/// Every corner off the surface by up to 0.3 x the point tolerance.
fn noisy(s: &shapes::Soup, seed: u64, _: &dyn Fn(V3) -> V3) -> shapes::Soup {
    s.clone().noisy(seed, 0.3 * s.mesh().exact())
}

/// Split onto the surface, half the diagonals flipped, shuffled.
fn all_changes(s: &shapes::Soup, seed: u64, onto: &dyn Fn(V3) -> V3) -> shapes::Soup {
    split_onto(s, seed, onto).flipped(seed, 0.5).shuffled(seed)
}

#[test]
fn exploring_takes_a_cylinder_and_a_sphere_split_onto_them_or_with_noise() {
    let bad = misread(&["cylinder", "sphere"], split_onto);
    assert!(bad.is_empty(), "split onto: {bad:#?}");
    let bad = misread(&["cylinder", "sphere"], noisy);
    assert!(bad.is_empty(), "noise: {bad:#?}");
}

#[test]
#[ignore = "known fault: a cone and a torus split onto them are misread from some seeds (planes on one facet, or a \
            torus on all but one facet)"]
fn exploring_takes_a_cone_and_a_torus_split_onto_them() {
    let bad = misread(&["cone", "torus"], split_onto);
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
#[ignore = "known fault: a torus with its corners off it by 0.3 x the point tolerance is read as a cone on 24 \
            facets; a cone so, from one seed"]
fn exploring_takes_a_cone_and_a_torus_with_noise() {
    let bad = misread(&["cone", "torus"], noisy);
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
#[ignore = "known fault: with half the diagonals flipped, a cone, a sphere and a torus are misread from some seeds"]
fn exploring_takes_curves_with_flipped_diagonals() {
    let bad = misread(&CURVES, |s, seed, _| s.clone().flipped(seed, 0.5));
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
#[ignore = "known fault: split onto them, flipped and shuffled, every curved kind is misread from some seeds"]
fn exploring_takes_curves_split_flipped_and_shuffled() {
    let bad = misread(&CURVES, all_changes);
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Where exploring a swept shape misreads a face: anything but the face's own kind on exactly its facets. Seeded
/// from `every` facet, or from each face's first, middle and last (a walk takes tens of milliseconds: the tests
/// that run with the rest sample).
fn misread_faces(name: &str, s: &shapes::Swept, every: bool) -> Vec<String> {
    misread_faces_by(&Classic, name, s, every)
}

/// [`misread_faces`], by explorer `e`.
fn misread_faces_by(e: &dyn Explorer, name: &str, s: &shapes::Swept, every: bool) -> Vec<String> {
    let m = s.soup.mesh();
    let faces = s.faces();
    let mut seeds: Vec<usize> = faces.iter().flat_map(|f| [f[0], f[f.len() / 2], f[f.len() - 1]]).collect();
    seeds.dedup();
    if every {
        seeds = (0..m.count).collect();
    }
    let mut bad = Vec::new();
    for t in seeds {
        let want = (s.kinds[s.face[t]], faces[s.face[t]].clone());
        let got = explored_by(e, &m, t);
        if got != want {
            let on: Vec<usize> = (0..faces.len()).map(|f| got.1.iter().filter(|&&u| s.face[u] == f).count()).collect();
            bad.push(format!("{name}, from {t} (face {} {:?}): {:?} on {on:?} facets by face", s.face[t], want.0, got.0));
        }
    }
    bad
}

/// A quarter turn in 8 columns: every revolved shape below is swept through it.
fn quarter() -> Vec<f64> {
    shapes::steps(0.0, 90.0, 8)
}

#[test]
fn two_coaxial_cones_at_a_crease_stay_two() {
    use shapes::Profile;
    // the crease of 20 degrees (under BEND_MAX: the walk may cross it) and of 40 (past it)
    let cases = [
        ("20 degrees", Profile::start((5.0, 0.0)).line((6.0, 3.0), 3).line((8.0, 5.0), 3)),
        ("40 degrees", Profile::start((5.0, 0.0)).line((5.5, 3.0), 3).line((8.0, 5.0), 3)),
    ];
    for (name, p) in cases {
        let bad = misread_faces(name, &p.revolve(&quarter()), false);
        assert!(bad.is_empty(), "{bad:#?}");
    }
}

#[test]
fn a_cup_is_explored_face_by_face() {
    use shapes::Profile;
    // a flat floor ring, a quarter fillet, a straight wall, a cone flaring out
    let p = Profile::start((2.0, 0.0)).line((8.0, 0.0), 3).arc((8.0, 2.0), 90.0, 4).line((10.0, 8.0), 3).line((11.0, 10.0), 2);
    let bad = misread_faces("a cup", &p.revolve(&quarter()), false);
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
#[ignore = "known fault: from the fillet's first strip (beside the plane, and flat itself) the walk returns that \
            strip alone, as a plane"]
fn a_plane_strip_into_a_fillet_is_explored_face_by_face() {
    use shapes::Profile;
    // a strip one quad wide (and six), a quarter fillet of radius 5 in 6 strips, a plane tangent to it
    for (name, wide) in [("narrow", 1.0), ("wide", 6.0)] {
        let spans = if wide > 1.0 { 3 } else { 1 };
        let p = Profile::start((0.0, 0.0)).line((wide, 0.0), spans).arc((wide, 5.0), 90.0, 6).tangent_line(10.0, 2);
        let bad = misread_faces(name, &p.extrude(5.0, 2), true);
        assert!(bad.is_empty(), "{bad:#?}");
    }
}

#[test]
#[ignore = "known fault: from every facet of the torus the walk returns a ring of 8 facets read as a cylinder; with \
            a cone of three rings beyond it, also the cone's seeds return planes on 6 facets"]
fn a_torus_tube_into_a_tangent_cone_is_explored_face_by_face() {
    use shapes::Profile;
    // the tube (radius 2, 10 from the axis) from its outer equator up 60 degrees in 4 rings, then a cone tangent
    // to it of one ring, and of three
    for (name, length, rings) in [("one ring", 2.0, 1), ("three rings", 3.0, 3)] {
        let p = Profile::start((12.0, 0.0)).arc((10.0, 0.0), 60.0, 4).tangent_line(length, rings);
        let bad = misread_faces(name, &p.revolve(&quarter()), true);
        assert!(bad.is_empty(), "{bad:#?}");
    }
}

#[test]
#[ignore = "known fault: from the cap's facets the walk returns one ring of 16 facets read as a cone"]
fn a_cylinder_with_a_tangent_sphere_cap_is_explored_face_by_face() {
    use shapes::Profile;
    // a cylinder of radius 5, 6 high in 3 rings, then the sphere of radius 5 tangent to its rim, 60 degrees in 4
    let p = Profile::start((5.0, 0.0)).line((5.0, 6.0), 3).arc((0.0, 6.0), 60.0, 4);
    let bad = misread_faces("a capped cylinder", &p.revolve(&quarter()), true);
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
#[ignore = "known fault: from 6 of the cone's facets the walk returns them alone, as a plane"]
fn a_cylinder_into_a_cone_through_a_fillet_is_explored_face_by_face() {
    use shapes::Profile;
    // a cylinder of radius 5, a torus fillet of radius 2 turning in by 45 degrees, a cone tangent to it
    let p = Profile::start((5.0, 0.0)).line((5.0, 4.0), 2).arc((3.0, 4.0), 45.0, 3).tangent_line(4.0, 3);
    let bad = misread_faces("cylinder, fillet, cone", &p.revolve(&quarter()), true);
    assert!(bad.is_empty(), "{bad:#?}");
}

/// A counterbore's straight wall faceted as an exporter does, its rims only (rim to rim facets), finely round: every
/// vertex lies on the cylinder and on the sphere through both rims (centred mid-height, R^2 = r^2 + (h/2)^2), and each
/// rim-to-rim edge's midpoint is off that sphere by exactly the sag such a chord has on it.
#[test]
#[ignore = "known fault: at a coarse point tolerance flat_pieces joins several of the wall's segments into one, so \
            arcs_seen refuses the cylinder, and the sphere through both rims is taken; that refusal is also what stops \
            the tolerance game widening exact meshes, so it waits on the game"]
fn a_straight_wall_faceted_rim_to_rim_is_a_cylinder_not_the_sphere_through_its_rims() {
    use shapes::{cylinder, plane};
    // fine: the default tolerance
    let fine = cylinder(3.0, 3.3, 1, 0.0, 360.0, 126).mesh();
    assert_eq!(explored(&fine, 0), (Kind::Cylinder, (0..fine.count).collect()), "fine");
    // coarse, in metres: the wall (radius 3 mm, 3.3 mm high) in a part 0.2 across (a plate far off), the point
    // tolerance 0.22 mm (1.1e-3 x the diagonal, as the bends may read it off a mesh of fine holes), the face floor
    // half as much again
    let wall = cylinder(0.003, 0.0033, 1, 0.0, 360.0, 126);
    let n = wall.count();
    let mut m = wall.and(&plane(0.02, 0.02, 1, 1).moved([0.15, 0.12, 0.0])).mesh();
    m.set_tolerance(2.2e-4).unwrap();
    let e = Classic.explore(0, &m, &vec![usize::MAX; m.count], FaceTol::ChordAtLeast(3.4e-4), m.exact(), &Watch::none());
    assert_eq!((e.surface.kind(), e.facets), (Kind::Cylinder, (0..n).collect::<Vec<_>>()), "coarse");
}
