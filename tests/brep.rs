//! The solid (brep.rs): the exact test parts become solids of one face per group on its own surface, every edge an
//! exact line or circle; an open mesh is refused. Where SolidCraft is installed (solidcraft-cli on the PATH, or
//! $SOLIDCRAFT_CLI), it builds each and finds it closed, every face kept, its volume the mesh's, and no edge off its
//! faces or its vertices. Meshes made here: bodies touching along an edge, the right way out or not, come apart; a
//! sliver filling a T-junction is absorbed; a mesh with no area or no volume is refused; `brep::check` refuses a
//! mesh that is no solid before any painting, counting its defects.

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
