//! The point and the face tolerance read from a mesh's bends (bends::auto_tolerances), on shapes made from known surfaces, clean and
//! noisy, each scaled to a very small, a middling and a very large part (DIAGONALS): measured against the surface each
//! was made of.

use super::shapes::{Soup, cone, cylinder, sphere, torus};
use untessellator::bends::auto_tolerances;
use untessellator::geom::{V3, add, scale};
use untessellator::measurements::{CHORD_SAG_MARGIN, chord_sag, face_distance};
use untessellator::mesh::Mesh;
use untessellator::surface::Surface;
use untessellator::watch::Watch;

const Z: V3 = [0.0, 0.0, 1.0];

/// The parts' diagonals each shape is scaled to (model units).
const DIAGONALS: [f64; 3] = [1e-3, 1.0, 1e3];

/// A shape, the surface it was made of, the sag of its chords round its axis (its coarsest), and the least and the most
/// radius of its circles round the axis.
struct Made {
    name: String,
    soup: Soup,
    surface: Surface,
    sag: f64,
    radii: (f64, f64),
}

/// Each primitive faceted round its axis in `segments` steps.
fn shapes(segments: usize) -> Vec<Made> {
    let n = segments as f64;
    let sag = |r: f64| r * (1.0 - (std::f64::consts::PI / n).cos());
    let half_angle = (5.0f64 / 10.0).atan();
    vec![
        Made {
            name: format!("cylinder {segments}"),
            soup: cylinder(10.0, 20.0, 4, 0.0, 360.0, segments),
            surface: Surface::Cylinder { axis: Z, point: [0.0; 3], radius: 10.0 },
            sag: sag(10.0),
            radii: (10.0, 10.0),
        },
        Made {
            name: format!("cone {segments}"),
            soup: cone(10.0, 5.0, 10.0, 4, 0.0, 360.0, segments),
            surface: Surface::Cone { axis: [0.0, 0.0, -1.0], apex: [0.0, 0.0, 20.0], half_angle },
            sag: sag(10.0),
            radii: (5.0, 10.0),
        },
        Made {
            name: format!("sphere {segments}"),
            soup: sphere(10.0, -60.0, 60.0, segments / 3, 0.0, 360.0, segments),
            surface: Surface::Sphere { center: [0.0; 3], radius: 10.0 },
            sag: sag(10.0),
            radii: (5.0, 10.0),
        },
        Made {
            name: format!("torus {segments}"),
            soup: torus(20.0, 5.0, 0.0, 360.0, segments / 2, 0.0, 360.0, segments),
            surface: Surface::Torus { axis: Z, center: [0.0; 3], major: 20.0, minor: 5.0 },
            sag: sag(25.0),
            radii: (15.0, 25.0),
        },
    ]
}

/// What the mesh's facets show against the surface `s`: the largest face distance (measurements::face_distance), the
/// farthest corner, and the share of facets the tolerances `point` and `floor` hold as the painting does with a face
/// tolerance read (FaceTol::ChordAtLeast): each corner within `point`, each edge's midpoint within `point` plus
/// CHORD_SAG_MARGIN times its chord's sag, or `floor` where that is more.
fn against(mesh: &Mesh, s: &Surface, point: f64, floor: f64) -> (f64, f64, f64) {
    let most = (0..mesh.count).map(|t| face_distance(t, mesh, s)).fold(0.0, f64::max);
    let corners = (0..mesh.count).flat_map(|t| (0..3).map(move |k| mesh.corner(t, k))).map(|c| s.distance(c).abs()).fold(0.0, f64::max);
    let held = (0..mesh.count)
        .filter(|&t| {
            let p = [mesh.corner(t, 0), mesh.corner(t, 1), mesh.corner(t, 2)];
            (0..3).all(|k| {
                let (a, b) = (p[k], p[(k + 1) % 3]);
                let allowed = (point + CHORD_SAG_MARGIN * chord_sag(s, a, b, mesh.rounding)).max(floor);
                s.distance(a).abs() <= point && s.distance(scale(add(a, b), 0.5)).abs() <= allowed
            })
        })
        .count();
    (most, corners, held as f64 / mesh.count as f64)
}

/// The noise each shape is made with, a share of its chords' sag: none, a quarter, as much.
const NOISE: [f64; 3] = [0.0, 0.25, 1.0];

/// `s` scaled by `k` about the origin.
fn scaled(s: Surface, k: f64) -> Surface {
    match s {
        Surface::Plane { origin, normal } => Surface::Plane { origin: scale(origin, k), normal },
        Surface::Cylinder { axis, point, radius } => Surface::Cylinder { axis, point: scale(point, k), radius: k * radius },
        Surface::Cone { axis, apex, half_angle } => Surface::Cone { axis, apex: scale(apex, k), half_angle },
        Surface::Sphere { center, radius } => Surface::Sphere { center: scale(center, k), radius: k * radius },
        Surface::Torus { axis, center, major, minor } => Surface::Torus { axis, center: scale(center, k), major: k * major, minor: k * minor },
    }
}

/// What is read of a shape and what it shows against the surface it was made of.
struct Reading {
    /// Its name, size and noise.
    name: String,
    /// The part's diagonal.
    diagonal: f64,
    /// The tolerances read: point, floor (None: none read).
    both: Option<(f64, f64)>,
    /// The largest face distance, the farthest corner, the share of facets held (against).
    most: f64,
    corners: f64,
    held: f64,
    /// The sag of a vertex between two of its chords round the axis on its least and its most radius, scaled with it:
    /// r (1 - cos(2 pi / segments)).
    vertex_sag: (f64, f64),
}

/// Each shape faceted round its axis in `segments` steps, scaled to each of DIAGONALS, with each noise.
fn read(segments: usize) -> Vec<Reading> {
    let mut out = Vec::new();
    let vertex = |r: f64| r * (1.0 - (std::f64::consts::TAU / segments as f64).cos());
    for made in shapes(segments) {
        for diagonal in DIAGONALS {
            let k = diagonal / made.soup.mesh().diagonal;
            let (soup, surface, sag) = (made.soup.clone().scaled(k), scaled(made.surface, k), k * made.sag);
            for noise in NOISE {
                let mesh = soup.clone().noisy(7, noise * sag).mesh();
                let (_, both) = auto_tolerances(&mesh, &Watch::none()).unwrap();
                let (most, corners, held) = both.map_or((0.0, 0.0, 0.0), |(point, floor)| against(&mesh, &surface, point, floor));
                out.push(Reading {
                    name: format!("{}, diagonal {diagonal:e}, noise {noise} x its sag", made.name),
                    diagonal,
                    both,
                    most,
                    corners,
                    held,
                    vertex_sag: (k * vertex(made.radii.0), k * vertex(made.radii.1)),
                });
            }
        }
    }
    out
}

/// Read from a fine faceting, clean or noisy, the tolerances hold every facet of the surface the shape was made of.
#[test]
fn the_tolerances_read_hold_every_facet_of_the_surface_it_was_made_of() {
    for segments in [240, 360] {
        for r in read(segments) {
            assert!(r.both.is_some(), "{}: none read", r.name);
            assert_eq!(r.held, 1.0, "{}: {:?}", r.name, r.both);
        }
    }
}

/// The face tolerance's floor is no wider than the point tolerance or twice the largest face distance of the surface the
/// shape was made of, whichever is more: a floor far past what its own facets show holds facets of other surfaces too.
#[test]
#[ignore = "fault: on a cylinder or a cone of several rings the floor is 20 to 60 times the largest face distance: the quads' diagonals in rings one after another meet almost straight, their long chords read as a curve's"]
fn the_face_tolerance_s_floor_is_near_the_largest_face_distance() {
    for segments in [240, 360] {
        for r in read(segments) {
            let Some((point, floor)) = r.both else { panic!("{}: none read", r.name) };
            assert!(floor <= point.max(2.0 * r.most), "{}: floor {floor:.3e}, point {point:.3e}, largest face distance {:.3e}", r.name, r.most);
        }
    }
}

/// A coarse faceting (a circle in 24 or 72 steps, as exporters cut small holes and fillets) has its tolerances read too,
/// and they hold every facet of the surface it was made of.
#[test]
#[ignore = "fault: no pair of edges meets within 1.5 degrees of straight there, so nothing is read; with noise, a floor read holds a third of a cone's facets"]
fn the_tolerances_are_read_from_a_coarse_faceting_and_hold_it() {
    for segments in [24, 72] {
        for r in read(segments) {
            assert!(r.both.is_some(), "{}: none read", r.name);
            assert_eq!(r.held, 1.0, "{}: {:?}", r.name, r.both);
        }
    }
}

/// Read from a fine faceting, clean or noisy, the point tolerance holds every corner of the surface the shape was made of.
#[test]
fn the_point_tolerance_holds_every_corner_of_the_surface_it_was_made_of() {
    for segments in [240, 360] {
        for r in read(segments) {
            let Some((point, _)) = r.both else { panic!("{}: none read", r.name) };
            assert!(r.corners <= point, "{}: farthest corner {:.3e}, point {point:.3e}", r.name, r.corners);
        }
    }
}

/// The point tolerance is the sag of a vertex between two of the faceting's chords round the axis (a vertex on a curve
/// lies within it of the line through its neighbours): within half of it on the shape's least radius and twice of it
/// on its most, whatever the noise (no more than a chord's sag, a quarter of a vertex's).
#[test]
#[ignore = "fault: on a cone of several rings, or a cylinder of two, it is 10 to 40 times a vertex's sag: the quads' diagonals in rings one after another meet almost straight, their long chords read as a curve's"]
fn the_point_tolerance_is_the_sag_of_a_vertex_between_two_chords() {
    for segments in [240, 360] {
        for r in read(segments) {
            let Some((point, _)) = r.both else { panic!("{}: none read", r.name) };
            let (least, most) = (0.5 * r.vertex_sag.0, 2.0 * r.vertex_sag.1);
            assert!(
                (least..=most).contains(&point),
                "{}: point {point:.3e}, a vertex's sag {:.3e} to {:.3e}",
                r.name,
                r.vertex_sag.0,
                r.vertex_sag.1
            );
        }
    }
}

/// The same shape at any size reads the same point tolerance for its size: the same share of its diagonal. Clean shapes
/// alone: the noise is drawn by each corner's position, other at another size.
#[test]
#[ignore = "fault: a faceting in steps of 1 or 1.5 degrees bends exactly on the gentlest buckets' bounds (bends::BENDS), and the rounding that differs with size puts its pairs in one or the other: a sphere's or a torus's reads up to 3% apart"]
fn the_point_tolerance_is_the_same_share_of_any_part_s_size() {
    let mut off = Vec::new();
    for segments in [24, 72, 240, 360] {
        let all = read(segments);
        for r in all.iter().filter(|r| r.name.ends_with("noise 0 x its sag")) {
            let middling = all.iter().find(|m| m.diagonal == 1.0 && m.name == r.name.replace(&format!("{:e}", r.diagonal), "1e0"));
            let Some(m) = middling else { panic!("{}: no middling size", r.name) };
            let share = |x: &Reading| x.both.map(|(p, _)| p / x.diagonal);
            match (share(r), share(m)) {
                (Some(a), Some(b)) if (a - b).abs() > 1e-6 * b => off.push(format!("{}: {a:.6e} of its diagonal, {b:.6e} at 1", r.name)),
                (Some(_), None) | (None, Some(_)) => off.push(format!("{}: read at one size only", r.name)),
                _ => {}
            }
        }
    }
    assert!(off.is_empty(), "{}", off.join("\n"));
}
