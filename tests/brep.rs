//! The solid (brep.rs): the exact test parts become solids of one face per group on its own surface, every edge an
//! exact line or circle; an open mesh is refused. Where SolidCraft is installed (solidcraft-cli on the PATH, or
//! $SOLIDCRAFT_CLI), it builds each and finds it closed, every face kept, its volume the mesh's, and no edge off its
//! faces or its vertices. Meshes made here: bodies touching along an edge, the right way out or not, come apart; a
//! sliver filling a T-junction is absorbed; a mesh with no area or no volume is refused; `brep::check` refuses a
//! mesh that is no solid before any painting, counting its defects. A reconstructed part's corners and edges stay on
//! its mesh, also where two surfaces hardly slope from each other.

mod common;

use common::testdata;
use untessellator::{brep, geom::*, mesh::Mesh, paint, solidcraft, step, stl};

const EXACT: [&str; 5] = ["ball-seat", "cone-sweep", "countersunk-plate", "SampleBracket", "tangent-fillet"];

fn painted(name: &str) -> (Mesh, paint::Painted) {
    let mesh = Mesh::new(stl::load(&testdata().join(format!("{name}.stl"))).unwrap()).unwrap();
    let painted = common::hints::painted(&mesh);
    (mesh, painted)
}

fn volume(mesh: &Mesh) -> f64 {
    (0..mesh.count).map(|t| dot(mesh.corner(t, 0), cross(mesh.corner(t, 1), mesh.corner(t, 2))) / 6.0).sum::<f64>().abs()
}

#[test]
fn exact_parts_become_exact_solids() {
    let available = solidcraft::available();
    if !available {
        println!("{} not found: the solids are not built in SolidCraft", solidcraft::cli());
    }
    let dir = std::env::temp_dir().join(format!("untessellator-brep-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let results: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = EXACT
            .map(|name| {
                let dir = &dir;
                scope.spawn(move || {
                    let (mesh, painted) = painted(name);
                    let b = brep::build(&mesh, &painted).unwrap();
                    let text = step::write(&b, name);
                    assert_eq!(b.bodies, 1, "{name}");
                    assert_eq!(b.surface_faces(), painted.groups.len(), "{name}: one face per group");
                    assert_eq!((b.facet_faces(), b.demoted), (0, 0), "{name}: no facets");
                    assert_eq!(b.curve_counts()[2], 0, "{name}: every edge a line or a circle");
                    assert!(text.starts_with("ISO-10303-21;") && text.ends_with("END-ISO-10303-21;\n"));
                    if !available {
                        return (name, b.surface_faces(), None);
                    }
                    let path = dir.join(format!("{name}.step"));
                    std::fs::write(&path, &text).unwrap();
                    let json = solidcraft::eval(&path).unwrap().replace([' ', '\n'], "");
                    assert!(json.contains("\"closed\":true"), "{name}: SolidCraft finds it open: {json}");
                    assert!(
                        json.contains(&format!("\"faces\":{},", b.surface_faces())),
                        "{name}: SolidCraft kept other than {} faces: {json}",
                        b.surface_faces()
                    );
                    let v: f64 = json
                        .split("\"volume_mm3\":")
                        .nth(1)
                        .and_then(|r| r.split([',', '}']).next())
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(f64::NAN);
                    // gaps between an edge and its vertices or faces are ours (SolidCraft's own conversions it
                    // may still find fault with)
                    for ours in ["Bad Gap", "lie off their faces"] {
                        assert!(!json.contains(ours), "{name}: SolidCraft finds {ours}: {json}");
                    }
                    let mv = volume(&mesh);
                    assert!((v - mv).abs() <= 5e-3 * mv, "{name}: volume {v}, the mesh's {mv}");
                    (name, b.surface_faces(), Some((v, mv)))
                })
            })
            .into_iter()
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let _ = std::fs::remove_dir_all(&dir);
    for (name, faces, v) in results {
        match v {
            Some((v, mv)) => println!("{name:<20} {faces:>3} faces, volume {v:.3} (mesh {mv:.3})"),
            None => println!("{name:<20} {faces:>3} faces"),
        }
    }
}

#[test]
fn an_open_mesh_is_refused() {
    let (mesh, painted) = painted("strip-fillet-A");
    let err = brep::build(&mesh, &painted).err().expect("open");
    assert!(err.contains("not closed"), "{err}");
}

/// A unit cube's 12 facets, outward, at `o`; turned inside out when `inward`.
fn cube(o: V3, inward: bool) -> Vec<f64> {
    let quads = [
        [[0, 0, 0], [0, 1, 0], [1, 1, 0], [1, 0, 0]],
        [[0, 0, 1], [1, 0, 1], [1, 1, 1], [0, 1, 1]],
        [[0, 0, 0], [1, 0, 0], [1, 0, 1], [0, 0, 1]],
        [[0, 1, 0], [0, 1, 1], [1, 1, 1], [1, 1, 0]],
        [[0, 0, 0], [0, 0, 1], [0, 1, 1], [0, 1, 0]],
        [[1, 0, 0], [1, 1, 0], [1, 1, 1], [1, 0, 1]],
    ];
    let mut out = Vec::new();
    for q in quads {
        for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
            let t = if inward { [t[0], t[2], t[1]] } else { t };
            for v in t {
                for k in 0..3 {
                    out.push(o[k] + v[k] as f64);
                }
            }
        }
    }
    out
}

fn solid(positions: Vec<f64>) -> Result<brep::Brep, String> {
    let mesh = Mesh::new(positions).unwrap();
    let painted = common::hints::painted(&mesh);
    brep::build(&mesh, &painted)
}

#[test]
fn bodies_touching_along_an_edge_come_apart() {
    for inward in [false, true] {
        let mut p = cube([0.0; 3], inward);
        p.extend(cube([1.0, 1.0, 0.0], inward));
        let b = solid(p).unwrap();
        assert_eq!((b.bodies, b.surface_faces()), (2, 12), "inward {inward}");
    }
}

#[test]
fn a_sliver_filling_a_t_junction_is_absorbed() {
    // the top's edge from (0,1,1) to (1,1,1) split at its middle on the side face, the sliver closing the top
    let mut p = cube([0.0; 3], false);
    // the side y = 1's first facet, (0,1,0),(0,1,1),(1,1,1), as two through (0.5,1,1), and the sliver
    let s = 9 * 6;
    let m = [0.5, 1.0, 1.0];
    let tri = [[0.0, 1.0, 0.0], [0.0, 1.0, 1.0], m, [0.0, 1.0, 0.0], m, [1.0, 1.0, 1.0]];
    p.splice(s..s + 9, tri.iter().flatten().copied());
    p.extend([0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.5, 1.0, 1.0]);
    let b = solid(p).unwrap();
    assert_eq!((b.bodies, b.surface_faces(), b.facet_faces()), (1, 6, 0));
}

#[test]
fn no_area_or_no_volume_is_refused() {
    let none = solid(vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 2.0, 0.0, 0.0]).err().unwrap();
    assert!(none.contains("no facets with area"), "{none}");
    let t = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let flat = [t, [0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0]].concat();
    let err = solid(flat).err().unwrap();
    assert!(err.contains("no volume"), "{err}");
}

#[test]
fn the_check_refuses_before_painting_what_build_refuses() {
    // a cube, and two touching along an edge: solids
    let check = |p: Vec<f64>| brep::check(&Mesh::new(p).unwrap());
    assert_eq!(check(cube([0.0; 3], false)), Ok(brep::Solidity { bodies: 1 }));
    let mut two = cube([0.0; 3], false);
    two.extend(cube([1.0, 1.0, 0.0], false));
    assert_eq!(check(two), Ok(brep::Solidity { bodies: 2 }));

    // a sheet on the cube's top: its two facets laid again on it, once the same way round and once the other
    let mut sheet = cube([0.0; 3], false);
    let top = sheet[18..36].to_vec();
    sheet.extend(&top[..9]);
    sheet.extend([&top[9..12], &top[15..18], &top[12..15]].concat());
    let err = check(sheet.clone()).unwrap_err();
    assert!(err.contains("not manifold"), "{err}");
    assert!(err.contains("2 facets lying on another (1 the same way round)"), "{err}");
    assert!(err.contains("edges of more than two facets"), "{err}");
    // build refuses it the same way
    assert_eq!(solid(sheet.clone()).err().map(|e| e.split(';').next().map(String::from)), Some(err.split(';').next().map(String::from)));

    // an open mesh: its open edges counted
    let mut open = cube([0.0; 3], false);
    open.truncate(9 * 11);
    let err = check(open).unwrap_err();
    assert!(err.contains("not closed") && err.contains("3 open edges (one facet)"), "{err}");

    // reconstruct refuses the sheet before it paints: no painting progress reported
    let stages = std::sync::Mutex::new(Vec::new());
    let (no, progress) = (
        || false,
        |p: untessellator::watch::Progress| {
            if let untessellator::watch::Progress::Done { stage, .. } = p {
                stages.lock().unwrap().push(stage);
            }
        },
    );
    let watch = untessellator::watch::Watch::new(&no, &progress);
    let points: Vec<[f64; 3]> = sheet.chunks(3).map(|c| [c[0], c[1], c[2]]).collect();
    let tris: Vec<[u32; 3]> = (0..points.len() as u32 / 3).map(|t| [3 * t, 3 * t + 1, 3 * t + 2]).collect();
    let err = untessellator::reconstruct_watched(&points, &tris, 1e-4, &watch).err().map(|e| e.to_string()).unwrap();
    assert!(err.contains("not manifold"), "{err}");
    assert!(stages.lock().unwrap().is_empty(), "painted first: {:?}", stages.lock().unwrap());
}

#[test]
fn a_thin_face_of_a_real_solid_is_not_split() {
    // a tetrahedron whose face (0,0,0),(1,0,0),(0.5,1e-7,0) is a sliver by its shape, but each of its vertices is
    // already joined to the apex: splitting it would lay facets on the faces there (the whole of it is within 1e-7
    // of one plane, so painting may join its faces)
    let [a, b, c, d] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.5, 1e-7, 0.0], [0.0, 0.0, 1.0]];
    let tris = [[a, c, b], [a, b, d], [b, c, d], [c, a, d]];
    let p: Vec<f64> = tris.iter().flatten().flatten().copied().collect();
    // (split, it was refused: two facets laid on two others make the mesh not manifold)
    let b = solid(p).expect("a closed solid, not split");
    assert_eq!(b.bodies, 1);
}

/// How far `p` is from the nearest of the facets.
fn off_mesh(p: V3, positions: &[V3], triangles: &[[u32; 3]]) -> f64 {
    let to_facet = |t: &[u32; 3]| {
        let c = t.map(|i| positions[i as usize]);
        let n = cross(sub(c[1], c[0]), sub(c[2], c[0]));
        if norm(n) > 0.0 && (0..3).all(|k| dot(cross(sub(c[(k + 1) % 3], c[k]), sub(p, c[k])), n) >= 0.0) {
            return dot(sub(p, c[0]), normalize(n)).abs();
        }
        let to_side = |k: usize| {
            let d = sub(c[(k + 1) % 3], c[k]);
            let along = (dot(sub(p, c[k]), d) / dot(d, d).max(1e-300)).clamp(0.0, 1.0);
            norm(sub(p, add(c[k], scale(d, along))))
        };
        (0..3).map(to_side).fold(f64::INFINITY, f64::min)
    };
    triangles.iter().map(to_facet).fold(f64::INFINITY, f64::min)
}

/// A circle of radius 15 drawn over 20 mm into a square of 18, turned by `turn`: `around` points to a ring and `up`
/// rows of facets, the ends closed round their middles.
fn round_to_square(around: usize, up: usize, turn: f64) -> (Vec<V3>, Vec<[u32; 3]>) {
    let mut positions = Vec::new();
    for row in 0..=up {
        let s = row as f64 / up as f64;
        for i in 0..around {
            let a = std::f64::consts::TAU * i as f64 / around as f64;
            let (sin, cos) = a.sin_cos();
            let half = 9.0 / cos.abs().max(sin.abs());
            let (round, square) = ([15.0 * cos, 15.0 * sin], [half * (a + turn).cos(), half * (a + turn).sin()]);
            positions.push([round[0] + (square[0] - round[0]) * s, round[1] + (square[1] - round[1]) * s, 20.0 * s]);
        }
    }
    let at = |row: usize, i: usize| (row * around + i % around) as u32;
    let mut triangles = Vec::new();
    for (row, i) in (0..up).flat_map(|row| (0..around).map(move |i| (row, i))) {
        triangles.push([at(row, i), at(row, i + 1), at(row + 1, i + 1)]);
        triangles.push([at(row, i), at(row + 1, i + 1), at(row + 1, i)]);
    }
    let (bottom, top) = (positions.len() as u32, positions.len() as u32 + 1);
    positions.extend([[0.0; 3], [0.0, 0.0, 20.0]]);
    for i in 0..around {
        triangles.push([bottom, at(0, i + 1), at(0, i)]);
        triangles.push([top, at(up, i), at(up, i + 1)]);
    }
    (positions, triangles)
}

/// `reconstruct` moves each corner onto all its faces' surfaces. Where two of them hardly slope from each other they
/// meet far from the boundary the mesh has, and the faces used to be carried there: 10.1 mm on the watch stand and
/// 1.5 mm on a loft 30 mm across. No corner may be farther from the mesh than the 2.5 tolerances a face's own
/// vertices may be from its surface, nor, on the last loft (0.31 mm off), the middle of a straight edge. A coarse
/// mesh's edges are chords of its curved faces, so the others' edges may bulge past it. The bracket keeps every face:
/// nothing there leaves the mesh.
#[test]
fn a_solids_corners_and_edges_stay_on_the_mesh() {
    let soup = |file: &str| {
        let flat = stl::load(&testdata().join(file)).unwrap();
        let positions: Vec<V3> = flat.chunks(3).map(|c| [c[0], c[1], c[2]]).collect();
        let triangles = (0..positions.len() as u32 / 3).map(|t| [3 * t, 3 * t + 1, 3 * t + 2]).collect();
        (positions, triangles)
    };
    // the part, its tolerance over its diagonal, whether its straight edges are measured too, the faces it must keep
    let parts = [
        ("watch stand", soup("obj_1_Galaxy_Watch_Stand.step.stl"), 2e-3, false, None),
        ("loft", round_to_square(32, 12, 0.0), 2e-3, false, None),
        ("fine loft", round_to_square(96, 12, 0.0), 2e-4, false, None),
        ("loft's edges", round_to_square(96, 4, 0.0), 5e-4, true, None),
        ("bracket", soup("SampleBracket.stl"), 2e-4, false, Some(24)),
    ];
    let failed: Vec<String> = std::thread::scope(|scope| {
        let handles = parts.each_ref().map(|(name, (positions, triangles), relative, edges, faces)| {
            scope.spawn(move || {
                let low = positions.iter().fold([f64::MAX; 3], |a, p| [0, 1, 2].map(|k| a[k].min(p[k])));
                let high = positions.iter().fold([f64::MIN; 3], |a, p| [0, 1, 2].map(|k| a[k].max(p[k])));
                let built = untessellator::reconstruct(positions, triangles, relative * norm(sub(high, low))).unwrap();
                let b = &built.brep;
                let straight = b.edges.iter().filter(|e| *edges && matches!(e.curve, brep::EdgeCurve::Line { .. }));
                let middles = straight.map(|e| scale(add(b.vertices[e.start], b.vertices[e.end]), 0.5));
                let far = b.vertices.iter().copied().chain(middles).map(|p| off_mesh(p, positions, triangles)).fold(0.0, f64::max);
                let count = (b.surface_faces(), b.facet_faces());
                println!("{name:<12} {far:.4} mm off, tolerance {:.4}, {count:?} faces on surfaces and facets", built.tolerance);
                let kept = faces.is_none_or(|n| count == (n, 0));
                (far > 2.5 * built.tolerance || !kept).then(|| format!("{name}: {far:.4} mm off the mesh, {count:?} faces"))
            })
        });
        handles.into_iter().filter_map(|h| h.join().unwrap()).collect()
    });
    assert!(failed.is_empty(), "{failed:?}");
}
