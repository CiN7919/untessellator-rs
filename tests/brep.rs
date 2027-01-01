//! The solid (brep.rs): the exact test parts become solids of one face per group on its own surface, every edge an
//! exact line or circle; an open mesh is refused. Each STEP written is read back from its text alone (step::read,
//! step::measure) and found closed, every face kept, its volume the mesh's, and no edge off its faces or its
//! vertices. Meshes made here: bodies touching along an edge, the right way out or not, come apart; a
//! sliver filling a T-junction is absorbed; a mesh with no area or no volume is refused; `brep::check` refuses a
//! mesh that is no solid before any painting, counting its defects; `brep::bodies` tells each facet's body before
//! any painting, the solid's own; facet vertices closer than the tolerance are merged (an edge's ends, two apexes
//! across an edge, a chain, beside a face's border, folding facets refused, a demoted face's facets kept in it), the
//! file's checks then finding none that coincide.

mod common;

use common::gridded::unpainted;
use common::testdata;
use untessellator::{brep, geom::*, mesh::Mesh, nurbs::Nurbs, painting, patch, step, stl, surface::Surface, watch::Watch};
use untessellator_shapes::{gridded_box, lines};

const EXACT: [&str; 5] = ["ball-seat", "cone-sweep", "countersunk-plate", "SampleBracket", "tangent-fillet"];

fn painted(name: &str) -> (Mesh, painting::Painted) {
    let mesh = Mesh::new(stl::load(&testdata().join(format!("{name}.stl"))).unwrap()).unwrap();
    let painted = common::hints::painted(&mesh);
    (mesh, painted)
}

fn volume(mesh: &Mesh) -> f64 {
    (0..mesh.count).map(|t| dot(mesh.corner(t, 0), cross(mesh.corner(t, 1), mesh.corner(t, 2))) / 6.0).sum::<f64>().abs()
}

#[test]
fn exact_parts_become_exact_solids() {
    let results: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = EXACT
            .map(|name| {
                scope.spawn(move || {
                    let (mesh, painted) = painted(name);
                    let b = brep::build(&mesh, &painted).unwrap();
                    valid(&b).unwrap_or_else(|e| panic!("{name}: {e}"));
                    if let Some(v) = loop_volume(&b) {
                        let mv = volume(&mesh);
                        assert!((v - mv).abs() <= 1e-6 * mv, "{name}: volume by the loops {v}, the mesh's {mv}");
                    }
                    let text = step::write(&b, name);
                    assert_eq!(b.bodies, 1, "{name}");
                    assert_eq!(b.surface_faces(), painted.groups.len(), "{name}: one face per group");
                    assert_eq!((b.facet_faces(), b.demoted), (0, 0), "{name}: no facets");
                    assert_eq!(b.curve_counts()[2], 0, "{name}: every edge a line or a circle");
                    assert!(text.starts_with("ISO-10303-21;") && text.ends_with("END-ISO-10303-21;\n"));
                    // the text read back: one closed body, every face kept, no gap, the mesh's volume
                    let v = measured(&text, name, b.surface_faces());
                    let mv = volume(&mesh);
                    assert!((v - mv).abs() <= 5e-3 * mv, "{name}: volume {v}, the mesh's {mv}");
                    (name, b.surface_faces(), v, mv)
                })
            })
            .into_iter()
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for (name, faces, v, mv) in results {
        println!("{name:<20} {faces:>3} faces, volume {v:.3} (mesh {mv:.3})");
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
    let b = brep::build(&mesh, &painted)?;
    assert_eq!(b.faults(&Watch::none()).unwrap(), vec![], "the solid built has faults");
    read_back(&b).unwrap_or_else(|e| panic!("the STEP written reads back otherwise: {e}"));
    assert_eq!(common::filed::differs(&b), None);
    Ok(b)
}

/// The solid's STEP with its seams (step::write) reads back as the solid without them (`plain`, the model as the
/// file of no seams holds it): the same bodies, each closed as that one, its faces by kind, no gap wider than that
/// one's or the tolerance, the same volume and area; each seam (an edge used twice in one loop) used once each way,
/// as many as the writer says it added.
fn seams_read_back(b: &brep::Brep, plain: &step::Model) -> Result<(), String> {
    use step::Loop;
    let (text, seams) = step::write_with_seams(b, "read-back");
    let m = step::read(&text).map_err(|e| format!("seamed: not read: {e}"))?;
    if m.malformed > 0 || !m.unread.is_empty() {
        return Err(format!("seamed: {} records malformed ({:?}), unread {:?}", m.malformed, m.faults, m.unread));
    }
    let (ms, mp) = (step::measure(&m), step::measure(plain));
    if ms.bodies.len() != mp.bodies.len() {
        return Err(format!("seamed: {} bodies read, {} without seams", ms.bodies.len(), mp.bodies.len()));
    }
    let same = |x: &Result<f64, String>, y: &Result<f64, String>| match (x, y) {
        (Ok(x), Ok(y)) => (x - y).abs() <= 1e-9 * x.abs().max(y.abs()).max(1.0),
        (Err(_), Err(_)) => true,
        _ => false,
    };
    for (s, p) in ms.bodies.iter().zip(&mp.bodies) {
        let gaps = s.vertex_gap <= p.vertex_gap.max(b.tolerance) && s.edge_gap <= p.edge_gap.max(b.tolerance);
        if s.closed != p.closed || s.faces != p.faces || !gaps || !same(&s.volume, &p.volume) || !same(&s.area, &p.area) {
            return Err(format!("seamed: read back as {}, without seams {}", ms.summary(), mp.summary()));
        }
    }
    let mut found = 0;
    for f in &m.faces {
        for bd in &f.bounds {
            let Loop::Edges(es) = &bd.lp else { continue };
            let mut twice: Vec<usize> = es.iter().map(|u| u.0).filter(|e| es.iter().filter(|u| u.0 == *e).count() == 2).collect();
            twice.sort_unstable();
            twice.dedup();
            for e in &twice {
                if es.iter().filter(|u| u.0 == *e && u.1).count() != 1 {
                    return Err(format!("seamed: edge {e} used twice one way in a loop"));
                }
            }
            found += twice.len();
        }
    }
    // a whole torus is bounded by its two seams already, with or without
    let whole = b.faces.iter().filter(|f| f.loops.is_empty() && matches!(f.surface, brep::FaceSurface::Torus { .. })).count();
    if found != seams.added + 2 * whole {
        return Err(format!("seamed: {found} seams read, {} said added and {} of whole tori", seams.added, 2 * whole));
    }
    Ok(())
}

/// The solid's STEP without seams (step::write_without_seams) read back (step::read) is the solid: every vertex where it was (within the
/// 16 digits written), every edge of its kind between the same vertices, every face of its kind on the same
/// surface, the same loops of the same edges each way, each body's outer shell and voids of the same faces, the
/// voids' faces turned round as a void's closed shell is written; a whole sphere bounded by a vertex loop at its
/// pole and a whole torus by its two seams, each run both ways. Records are matched by the order the writer gives
/// them: edges as the solid's, then faces as the solid's.
fn read_back(b: &brep::Brep) -> Result<(), String> {
    use brep::{EdgeCurve, FaceSurface};
    use step::{Curve as C, Loop, Surface as S};
    let m = step::read(&step::write_without_seams(b, "read-back")).map_err(|e| format!("not read: {e}"))?;
    if m.malformed > 0 || !m.unread.is_empty() {
        return Err(format!("{} records malformed ({:?}), unread {:?}", m.malformed, m.faults, m.unread));
    }
    seams_read_back(b, &m)?;
    let close = |p: V3, q: V3| (0..3).all(|k| (p[k] - q[k]).abs() <= 1e-13 * (1.0 + p[k].abs().max(q[k].abs())));
    let near = |x: f64, y: f64| (x - y).abs() <= 1e-13 * (1.0 + x.abs().max(y.abs()));
    // the solid's edges are the first records of their kind, in its order; its faces likewise
    let mut edges: Vec<usize> = (0..m.edges.len()).collect();
    edges.sort_by_key(|&e| m.edge_records[e]);
    let mut faces: Vec<usize> = (0..m.faces.len()).collect();
    faces.sort_by_key(|&f| m.face_records[f]);
    if faces.len() != b.faces.len() || edges.len() < b.edges.len() {
        return Err(format!("{} faces and {} edges read, {} and {} written", faces.len(), edges.len(), b.faces.len(), b.edges.len()));
    }
    let edge_of: std::collections::HashMap<usize, usize> = edges.iter().enumerate().map(|(i, &e)| (e, i)).collect();
    // vertices: the solid's and the model's, one to one
    let mut vx: Vec<Option<usize>> = vec![None; b.vertices.len()];
    let mut taken: std::collections::HashMap<usize, usize> = Default::default();
    for (i, e) in b.edges.iter().enumerate() {
        let me = &m.edges[edges[i]];
        let kind = |c: &EdgeCurve| match c {
            EdgeCurve::Line { .. } => "line",
            EdgeCurve::Circle { .. } => "circle",
            EdgeCurve::BSpline { .. } => "B-spline curve",
        };
        if me.curve.type_name() != kind(&e.curve) || !me.same_sense {
            return Err(format!("edge {i}: a {} read, a {} written", me.curve.type_name(), kind(&e.curve)));
        }
        match (&e.curve, &me.curve) {
            (EdgeCurve::Line { origin, dir, .. }, C::Line { origin: o, dir: d }) if close(*origin, *o) && close(*dir, *d) => {}
            (EdgeCurve::Circle { frame, radius }, C::Circle { frame: f, radius: r })
                if close(frame.origin, f.origin) && close(frame.axis, f.axis) && close(frame.ref_dir, f.ref_dir) && near(*radius, *r) => {}
            (EdgeCurve::BSpline { degree, control, knots }, C::BSpline(c))
                if c.degree == *degree
                    && c.weights.is_none()
                    && c.knots.len() == knots.len()
                    && c.knots.iter().zip(knots).all(|(x, y)| near(*x, *y))
                    && c.control.iter().zip(control).all(|(p, q)| close(*p, *q)) => {}
            _ => return Err(format!("edge {i}: its curve read otherwise")),
        }
        for (v, mv) in [(e.start, me.start), (e.end, me.end)] {
            if !close(b.vertices[v], m.vertices[mv]) {
                return Err(format!("vertex {v} written at {:?}, read at {:?}", b.vertices[v], m.vertices[mv]));
            }
            if *vx[v].get_or_insert(mv) != mv || *taken.entry(mv).or_insert(v) != v {
                return Err(format!("vertex {v}: not one vertex read"));
            }
        }
    }
    let void = |f: &brep::Face| b.shells[f.shell].void;
    for (i, f) in b.faces.iter().enumerate() {
        let mf = &m.faces[faces[i]];
        let surf = match (&f.surface, &mf.surface) {
            (FaceSurface::Plane { frame }, S::Plane { frame: g }) => close(frame.origin, g.origin) && close(frame.axis, g.axis),
            (FaceSurface::Cylinder { frame, radius }, S::Cylinder { frame: g, radius: r }) => {
                close(frame.origin, g.origin) && close(frame.axis, g.axis) && near(*radius, *r)
            }
            (FaceSurface::Cone { frame, radius, half_angle }, S::Cone { frame: g, radius: r, half_angle: h }) => {
                close(frame.origin, g.origin) && close(frame.axis, g.axis) && near(*radius, *r) && near(*half_angle, *h)
            }
            (FaceSurface::Sphere { frame, radius }, S::Sphere { frame: g, radius: r }) => close(frame.origin, g.origin) && near(*radius, *r),
            (FaceSurface::Torus { frame, major, minor }, S::Torus { frame: g, major: a, minor: n }) => {
                close(frame.origin, g.origin) && close(frame.axis, g.axis) && near(*major, *a) && near(*minor, *n)
            }
            (FaceSurface::BSpline { degree, count, control, knots }, S::BSpline(g)) => {
                [g.u_degree, g.v_degree] == *degree
                    && g.weights.is_none()
                    && g.control.len() == count[0]
                    && g.control.iter().all(|row| row.len() == count[1])
                    && g.control.iter().flatten().zip(control).all(|(p, q)| close(*p, *q))
                    && g.u_knots.len() == knots[0].len()
                    && g.v_knots.len() == knots[1].len()
                    && g.u_knots.iter().zip(&knots[0]).chain(g.v_knots.iter().zip(&knots[1])).all(|(x, y)| near(*x, *y))
            }
            // a linear extrusion: its profile, the first row of control points along v, and the step to the second
            (FaceSurface::BSpline { degree, count, control, knots }, S::Extrusion { profile, along }) => {
                let C::BSpline(c) = &**profile else { return Err(format!("face {i}: an extrusion of no B-spline")) };
                untessellator::nurbs::extrusion_of(*degree, *count, control).is_some_and(|step| close(step, *along))
                    && c.degree == degree[0]
                    && c.weights.is_none()
                    && c.control.len() == count[0]
                    && c.control.iter().zip(control.iter().step_by(2)).all(|(p, q)| close(*p, *q))
                    && c.knots.len() == knots[0].len()
                    && c.knots.iter().zip(&knots[0]).all(|(x, y)| near(*x, *y))
            }
            _ => false,
        };
        if !surf || mf.body != Some(f.body) {
            return Err(format!("face {i}: a {} of body {:?} read", mf.surface.type_name(), mf.body));
        }
        if mf.same_sense != (f.same_sense != void(f)) {
            return Err(format!("face {i}: its sense read otherwise"));
        }
        if f.loops.is_empty() {
            let ok = match (&f.surface, &mf.bounds[..]) {
                (FaceSurface::Sphere { frame, radius }, [bd]) => {
                    matches!(bd.lp, Loop::Vertex(v) if close(m.vertices[v], add(frame.origin, scale(frame.axis, *radius))))
                }
                (FaceSurface::Torus { .. }, [bd]) => match &bd.lp {
                    // the parallel and the meridian, each run both ways, each from the one vertex round to it
                    Loop::Edges(es) => {
                        es.len() == 4
                            && es[0].0 == es[2].0
                            && es[1].0 == es[3].0
                            && es[0].1 != es[2].1
                            && es[1].1 != es[3].1
                            && es.iter().all(|&(e, _)| matches!(m.edges[e].curve, C::Circle { .. }) && m.edges[e].start == m.edges[e].end)
                    }
                    _ => false,
                },
                _ => false,
            };
            if !ok {
                return Err(format!("face {i}: the whole {} bounded otherwise", mf.surface.type_name()));
            }
            continue;
        }
        let read: Vec<Vec<(usize, bool)>> = mf
            .bounds
            .iter()
            .map(|bd| match &bd.lp {
                Loop::Edges(es) if bd.orientation != void(f) => Ok(es.iter().map(|&(e, fw)| (edge_of[&e], fw)).collect()),
                _ => Err(format!("face {i}: a bound read otherwise")),
            })
            .collect::<Result<_, _>>()?;
        if read != f.loops {
            return Err(format!("face {i}: loops {read:?} read, {:?} written", f.loops));
        }
    }
    // the shells: each body's outer one first, then its voids, turned round
    let sheets = m.bodies.iter().filter(|mb| mb.sheet).count();
    if m.bodies.len() != b.bodies || sheets != b.sheets() {
        return Err(format!("{} bodies read, {sheets} sheets, {} and {} written", m.bodies.len(), b.bodies, b.sheets()));
    }
    let face_of: std::collections::HashMap<usize, usize> = faces.iter().enumerate().map(|(i, &f)| (f, i)).collect();
    for (k, mb) in m.bodies.iter().enumerate() {
        let written: Vec<usize> = (0..b.shells.len()).filter(|&s| b.shells[s].body == k).collect();
        let mut want: Vec<(bool, Vec<usize>)> =
            written.iter().map(|&s| (b.shells[s].void, (0..b.faces.len()).filter(|&f| b.faces[f].shell == s).collect())).collect();
        if written.iter().any(|&s| b.shells[s].open.is_some() != mb.sheet) {
            return Err(format!("body {k}: an open shell read a solid's, or a closed one a sheet"));
        }
        let mut got: Vec<(bool, Vec<usize>)> = Vec::new();
        for sh in &mb.shells {
            if sh.closed == mb.sheet || sh.faces.iter().any(|&(_, turned)| turned != sh.void) {
                return Err(format!("body {k}: a shell read open or turned otherwise"));
            }
            let mut fs: Vec<usize> = sh.faces.iter().map(|&(f, _)| face_of[&f]).collect();
            fs.sort_unstable();
            got.push((sh.void, fs));
        }
        if got.first().is_some_and(|g| g.0) {
            return Err(format!("body {k}: its first shell read a void"));
        }
        want.sort();
        got.sort();
        if want != got {
            return Err(format!("body {k}: shells {got:?} read, {want:?} written"));
        }
    }
    Ok(())
}

#[test]
fn bodies_touching_along_an_edge_come_apart() {
    for inward in [false, true] {
        let mut p = cube([0.0; 3], inward);
        p.extend(cube([1.0, 1.0, 0.0], inward));
        let b = solid(p).unwrap();
        assert_eq!((b.bodies, b.surface_faces()), (2, 12), "inward {inward}");
        valid(&b).unwrap_or_else(|e| panic!("inward {inward}: {e}"));
        assert_volume(&b, 2.0, 1e-9);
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
    valid(&b).unwrap();
    assert_volume(&b, 1.0, 1e-9);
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

/// A facet laid on another the same way round, its corners a rounding off that one's: given bit for bit it would be a
/// repeat, which no mesh holds (mesh::once).
fn beside(facet: &[f64]) -> impl Iterator<Item = f64> + '_ {
    facet.iter().enumerate().map(|(i, x)| if i % 3 == 0 { x + 1e-9 } else { *x })
}

#[test]
fn the_check_refuses_before_painting_what_build_refuses() {
    // a cube, and two touching along an edge: solids
    let check = |p: Vec<f64>| brep::check(&Mesh::new(p).unwrap());
    assert_eq!(check(cube([0.0; 3], false)), Ok(brep::Solidity { bodies: 1 }));
    let mut two = cube([0.0; 3], false);
    two.extend(cube([1.0, 1.0, 0.0], false));
    assert_eq!(check(two), Ok(brep::Solidity { bodies: 2 }));

    // a cube with no bottom and a sheet on its top: the top's two facets laid again on it, once the same way round and
    // once the other
    let mut sheet = cube([0.0; 3], false)[18..].to_vec();
    let top = sheet[..18].to_vec();
    sheet.extend(beside(&top[..9]));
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

/// Where a mesh is no solid (brep::defects_located), as many of each as the refusal counts: none for a cube; the cube
/// with a facet left out, the three edges round the hole; the sheet on its top, its two facets on the top's (one the
/// same way round) and the edges they crowd; a facet turned round, the three edges it runs as its neighbours do.
#[test]
fn defects_located_say_where_a_mesh_is_no_solid() {
    let located = |p: Vec<f64>| brep::defects_located(&Mesh::new(p).unwrap(), &Watch::none()).unwrap();
    assert_eq!(located(cube([0.0; 3], false)), brep::Defects::default());

    let mut open = cube([0.0; 3], false);
    let gone: Vec<V3> = open[9 * 11..].chunks(3).map(|c| [c[0], c[1], c[2]]).collect();
    open.truncate(9 * 11);
    let d = located(open);
    assert_eq!((d.open.len(), d.crowded.len(), d.same_way.len(), d.stacked.len()), (3, 0, 0, 0), "{d:?}");
    for e in &d.open {
        assert!(e.iter().all(|p| gone.contains(p)) && e[0] != e[1], "{e:?} not round the hole {gone:?}");
    }

    let mut sheet = cube([0.0; 3], false);
    let top = sheet[18..36].to_vec();
    sheet.extend(beside(&top[..9]));
    sheet.extend([&top[9..12], &top[15..18], &top[12..15]].concat());
    let d = located(sheet);
    assert_eq!(d.stacked.len(), 2, "{d:?}");
    assert_eq!(d.stacked.iter().filter(|s| s.1).count(), 1, "{d:?}");
    assert!(d.stacked.iter().all(|(c, _)| c.iter().all(|p| p[2] == 1.0)), "{d:?}");
    assert!(!d.crowded.is_empty() && d.crowded.iter().all(|e| e.iter().all(|p| p[2] == 1.0)), "{d:?}");
    assert!(d.open.is_empty());

    let mut turned = cube([0.0; 3], false);
    for k in 0..3 {
        turned.swap(3 + k, 6 + k);
    }
    let d = located(turned);
    assert_eq!((d.open.len(), d.crowded.len(), d.same_way.len(), d.stacked.len()), (0, 0, 3, 0), "{d:?}");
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

/// The tetrahedron of `a_thin_face_of_a_real_solid_is_not_split` (1e-7 thick, so painted as two plane groups) gives a
/// valid solid: no edge a line closed on itself, and its loops enclose its volume.
#[test]
fn a_thin_tetrahedron_gives_a_valid_solid() {
    let [a, b, c, d] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.5, 1e-7, 0.0], [0.0, 0.0, 1.0]];
    let tris = [[a, c, b], [a, b, d], [b, c, d], [c, a, d]];
    let p: Vec<f64> = tris.iter().flatten().flatten().copied().collect();
    let area: f64 = tris.iter().map(|&[a, b, c]| 0.5 * norm(cross(sub(b, a), sub(c, a)))).sum();
    let b = solid(p).unwrap();
    valid(&b).unwrap();
    // painted as two planes, its faces can only be within the tolerance of its facets: the volume to their area
    // times it
    assert_volume(&b, 1e-7 / 6.0, area * b.tolerance);
}

/// Every pair of kinds placed to cross, along points guessed off it by a little: the curve lies on both surfaces to the
/// tolerance all along, through the points moved onto it.
#[test]
fn two_surfaces_meet_along_the_points_given() {
    use untessellator::{brep::EdgeCurve, surface::Surface, watch::Watch};
    let unit = |v: V3| normalize(v);
    let z = [0.0, 0.0, 1.0];
    let cylinder = Surface::Cylinder { axis: z, point: [0.0; 3], radius: 5.0 };
    let plane = |normal: V3| Surface::Plane { origin: [0.0, 0.0, 2.0], normal: unit(normal) };
    let round = |r: f64, n: usize, f: &dyn Fn(f64) -> f64| -> Vec<V3> {
        (0..=n).map(|k| 360.0 * k as f64 / n as f64).map(|a| [r * a.to_radians().cos(), r * a.to_radians().sin(), f(a)]).collect()
    };
    let cases: Vec<(&str, Surface, Surface, Vec<V3>, &str)> = vec![
        ("a plane across a cylinder", plane(z), cylinder, round(5.01, 12, &|_| 2.01), "circle"),
        ("a plane tilted on a cylinder", plane([1.0, 0.0, 2.0]), cylinder, round(5.0, 24, &|a| 2.0 - 2.5 * a.to_radians().cos()), "spline"),
        (
            "a plane along a cylinder",
            Surface::Plane { origin: [3.0, 0.0, 0.0], normal: [1.0, 0.0, 0.0] },
            cylinder,
            vec![[3.01, 4.01, 0.0], [2.99, 4.0, 7.0]],
            "line",
        ),
        ("two planes", plane(z), plane([1.0, 0.0, 0.0]), vec![[0.01, 0.0, 2.0], [0.0, 3.0, 2.01]], "line"),
        ("a sphere on a cylinder's axis", Surface::Sphere { center: [0.0; 3], radius: 6.0 }, cylinder, round(5.0, 12, &|_| 3.3), "circle"),
        (
            "a sphere off it",
            Surface::Sphere { center: [1.0, 0.0, 0.0], radius: 6.5 },
            cylinder,
            round(5.0, 24, &|a| (42.25 - 26.0 + 10.0 * a.to_radians().cos()).sqrt()),
            "spline",
        ),
        (
            "a torus tangent to a cylinder",
            Surface::Torus { axis: z, center: [0.0; 3], major: 7.0, minor: 2.0 },
            cylinder,
            round(5.0, 12, &|_| 0.0),
            "circle",
        ),
        ("a cone across a cylinder", Surface::Cone { axis: z, apex: [0.0; 3], half_angle: 0.6 }, cylinder, round(5.0, 12, &|_| 7.3), "circle"),
    ];
    let tol = 1e-4;
    for (name, a, b, points, want) in &cases {
        let m = brep::meeting(a, b, points, tol, 0.5, &Watch::none()).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let got = match m.curve {
            EdgeCurve::Line { .. } => "line",
            EdgeCurve::Circle { .. } => "circle",
            EdgeCurve::BSpline { .. } => "spline",
        };
        assert_eq!(got, *want, "{name}");
        let path = m.curve.drawn(m.points[m.points.len() - 1], &Watch::none());
        assert!(path.len() >= 2, "{name}");
        for q in &path {
            assert!(
                a.distance(*q).abs() < 2.0 * tol && b.distance(*q).abs() < 2.0 * tol,
                "{name}: {q:?} off by {}, {}",
                a.distance(*q),
                b.distance(*q)
            );
        }
        // from the first point to the last
        assert!(norm(sub(path[0], m.points[0])) < 2.0 * tol && norm(sub(path[path.len() - 1], m.points[m.points.len() - 1])) < 2.0 * tol, "{name}");
    }
    // a quarter of the circle, not the rest of it
    let quarter = brep::meeting(&cases[0].1, &cases[0].2, &cases[0].3[..4], tol, 0.5, &Watch::none()).unwrap();
    let path = quarter.curve.drawn(quarter.points[3], &Watch::none());
    assert!(path.iter().all(|q| q[0] > -0.01 && q[1] > -0.01), "{path:?}");
    // one point: the whole circle, but no tilted curve and no line
    let one = |k: usize| brep::meeting(&cases[k].1, &cases[k].2, &cases[k].3[..1], tol, 0.5, &Watch::none());
    let whole = one(0).unwrap();
    assert!(whole.curve.drawn(whole.points[0], &Watch::none()).iter().any(|q| q[0] < -4.9));
    assert_eq!(one(1).err(), Some(brep::Unmet::TooFew));
    assert_eq!(one(2).err(), Some(brep::Unmet::TooFew));
    // too far from where they meet; nothing given
    let far = brep::meeting(&cases[0].1, &cases[0].2, &[[5.0, 0.0, 2.0], [0.0, 5.0, 9.0]], tol, 0.5, &Watch::none());
    assert_eq!(far.err(), Some(brep::Unmet::Apart(1)));
    assert_eq!(brep::meeting(&cases[0].1, &cases[0].2, &[], tol, 0.5, &Watch::none()).err(), Some(brep::Unmet::TooFew));
}

// ---------------------------------------------------------------------------------------------------------------------
// The solid's validity, math only

/// Every rule a B-rep's topology and geometry must keep (see each check): Err lists what breaks them.
fn valid(b: &brep::Brep) -> Result<(), String> {
    use brep::{EdgeCurve, FaceSurface};
    let tol = b.tolerance;
    let w = Watch::none();
    let mut bad: Vec<String> = Vec::new();
    // the model's own check first: what valid finds, it finds too, and more besides
    bad.extend(b.faults(&w).unwrap().iter().map(|f| format!("{f:?}")));
    let unit = |v: V3| (norm(v) - 1.0).abs() <= 1e-9;
    let frame_bad = |f: &brep::Frame| !(finite3(f.origin) && unit(f.axis) && unit(f.ref_dir) && dot(f.axis, f.ref_dir).abs() <= 1e-9);
    let radius_bad = |r: f64| !(r > 0.0 && r.is_finite());
    // every frame square and unit, every radius positive, a cone's half angle in (0, pi/2)
    for (i, f) in b.faces.iter().enumerate() {
        let (frame, radii, half) = match &f.surface {
            // a patch's numbers: as Brep::faults judges them (Surface)
            FaceSurface::BSpline { .. } => continue,
            FaceSurface::Plane { frame } => (frame, vec![], None),
            FaceSurface::Cylinder { frame, radius } | FaceSurface::Sphere { frame, radius } => (frame, vec![*radius], None),
            FaceSurface::Cone { frame, radius, half_angle } => (frame, vec![*radius], Some(*half_angle)),
            FaceSurface::Torus { frame, major, minor } => (frame, vec![*major, *minor], None),
        };
        if frame_bad(frame) {
            bad.push(format!("face {i}: frame not unit and square: axis {:?}, ref_dir {:?}", frame.axis, frame.ref_dir));
        }
        for r in radii.into_iter().filter(|&r| radius_bad(r)) {
            bad.push(format!("face {i}: radius {r}"));
        }
        if let Some(h) = half.filter(|h| !(*h > 0.0 && *h < std::f64::consts::FRAC_PI_2)) {
            bad.push(format!("face {i}: cone half angle {h}"));
        }
        let closed = matches!(f.surface, FaceSurface::Sphere { .. } | FaceSurface::Torus { .. });
        if f.loops.is_empty() && !(closed && b.faces.iter().filter(|g| g.shell == f.shell).count() == 1) {
            bad.push(format!("face {i}: no loop, and not a whole sphere or torus alone in its shell"));
        }
    }
    // each edge used once each way, by faces of one body
    let mut uses: Vec<(usize, usize, Vec<usize>, Vec<usize>)> = vec![(0, 0, vec![], vec![]); b.edges.len()];
    for (i, f) in b.faces.iter().enumerate() {
        for &(e, fw) in f.loops.iter().flatten() {
            let Some(u) = uses.get_mut(e) else {
                bad.push(format!("face {i}: edge {e} does not exist"));
                continue;
            };
            if fw {
                u.0 += 1
            } else {
                u.1 += 1
            }
            u.2.push(f.body);
            u.3.push(i);
        }
    }
    // every face in a shell of its body; every body one outer shell
    for (i, f) in b.faces.iter().enumerate() {
        if b.shells.get(f.shell).is_none_or(|sh| sh.body != f.body) {
            bad.push(format!(
                "face {i}: in shell {} of body {}, not of its own body {}",
                f.shell,
                b.shells.get(f.shell).map_or(usize::MAX, |sh| sh.body),
                f.body
            ));
        }
    }
    for body in 0..b.bodies {
        let outer = b.shells.iter().filter(|sh| sh.body == body && !sh.void).count();
        if outer != 1 {
            bad.push(format!("body {body}: {outer} outer shells"));
        }
    }
    for (e, u) in uses.iter().enumerate() {
        if (u.0, u.1) != (1, 1) {
            bad.push(format!("edge {e}: used {} times forward and {} backward", u.0, u.1));
        }
        if u.2.windows(2).any(|p| p[0] != p[1]) {
            bad.push(format!("edge {e}: used by faces of bodies {:?}", u.2));
        }
        let shells: Vec<usize> = u.3.iter().map(|&f| b.faces[f].shell).collect();
        if shells.windows(2).any(|p| p[0] != p[1]) {
            bad.push(format!("edge {e}: used by faces of shells {shells:?}"));
        }
    }
    // loops close, and no loop runs one edge twice the same way (a loop is the face's boundary walk: it may pass a
    // vertex more than once, where the face reaches it twice)
    let start = |(e, fw): (usize, bool)| if fw { b.edges[e].start } else { b.edges[e].end };
    let end = |(e, fw): (usize, bool)| if fw { b.edges[e].end } else { b.edges[e].start };
    for (i, f) in b.faces.iter().enumerate() {
        for (l, lp) in f.loops.iter().enumerate() {
            if lp.iter().any(|&(e, _)| e >= b.edges.len()) {
                continue;
            }
            for k in 0..lp.len() {
                if end(lp[k]) != start(lp[(k + 1) % lp.len()]) {
                    bad.push(format!(
                        "face {i} loop {l}: edge {} ends at {}, the next starts at {}",
                        lp[k].0,
                        end(lp[k]),
                        start(lp[(k + 1) % lp.len()])
                    ));
                }
            }
            let mut runs = lp.clone();
            runs.sort_unstable();
            if let Some(p) = runs.windows(2).find(|p| p[0] == p[1]) {
                bad.push(format!("face {i} loop {l}: edge {} twice the same way", p[0].0));
            }
        }
    }
    // each loop runs with the face on its left seen from outside: on the surface's own parameters (u, v), whose
    // cross is its normal, the face's area -(v du round its loops), signed by same_sense, is positive. On a plane
    // each loop's own is judged, the largest's positive and the others' (holes) negative, but for a loop of no
    // width (no area to tell a way round by). On a cylinder the loops' turns round the axis must cancel (a finite
    // piece of it); on a cone those that do not close round the apex, which adds its edge of the square of
    // parameters. On a sphere or torus either side of a loop is a face, the way round choosing which: nothing to
    // judge there. Each edge run once each way, the loops of a shell all turn together, so one face judged in a
    // shell judges it all.
    for (i, f) in b.faces.iter().enumerate() {
        if f.loops.iter().flatten().any(|&(e, _)| e >= b.edges.len()) {
            continue;
        }
        let sense = if f.same_sense { 1.0 } else { -1.0 };
        let paths: Vec<Vec<V3>> = f.loops.iter().map(|lp| drawn_loop(b, lp)).collect();
        let measured: Vec<(f64, f64)> = paths.iter().map(|p| uv_area(&f.surface, p)).collect();
        let turns: f64 = measured.iter().map(|m| m.1).sum();
        let total = sense * measured.iter().map(|m| m.0).sum::<f64>();
        match f.surface {
            FaceSurface::Plane { .. } => {
                let outer = (0..measured.len()).max_by(|&p, &q| measured[p].0.abs().total_cmp(&measured[q].0.abs()));
                for (l, (&(a, _), p)) in measured.iter().zip(&paths).enumerate() {
                    let length: f64 = (0..p.len()).map(|k| norm(sub(p[(k + 1) % p.len()], p[k]))).sum();
                    if a.abs() > tol * length && (Some(l) == outer) != (sense * a > 0.0) {
                        bad.push(format!("face {i} loop {l}: runs the wrong way round (area {:.3e} seen from outside)", sense * a));
                    }
                }
            }
            FaceSurface::Cylinder { .. } if turns.abs() > 1.0 => {
                bad.push(format!("face {i}: its loops turn {turns:.3} round the cylinder's axis: no finite piece of it"));
            }
            FaceSurface::Cylinder { .. } if total <= 0.0 => {
                bad.push(format!("face {i}: its loops run the wrong way round (area {total:.3e} on its parameters)"));
            }
            FaceSurface::Cone { radius, half_angle, .. } => {
                let apex = -radius / half_angle.tan();
                let area = total + sense * apex * turns;
                if area <= 0.0 {
                    bad.push(format!("face {i}: its loops run the wrong way round (area {area:.3e} on its parameters)"));
                }
            }
            // a patch closes nowhere: its loops' area on its parameters (its outer loop's, less its holes'), positive
            FaceSurface::BSpline { .. } if total <= 0.0 => {
                bad.push(format!("face {i}: its loops run the wrong way round (area {total:.3e} on the patch's parameters)"));
            }
            _ => {}
        }
    }
    // vertices apart, but for those at exactly one point no edge joins (a vertex per fan of facets round one mesh
    // vertex: bodies touching there, or one pinched); no vertex in two bodies
    let joined: std::collections::HashSet<(usize, usize)> = b.edges.iter().map(|e| (e.start.min(e.end), e.start.max(e.end))).collect();
    for i in 0..b.vertices.len() {
        for j in i + 1..b.vertices.len() {
            let d = norm(sub(b.vertices[i], b.vertices[j]));
            if d <= tol && (b.vertices[i] != b.vertices[j] || joined.contains(&(i, j))) {
                bad.push(format!("vertices {i} and {j} {d:.3e} apart (tolerance {tol:.3e})"));
            }
        }
    }
    let mut vertex_bodies: Vec<Vec<usize>> = vec![vec![]; b.vertices.len()];
    for f in &b.faces {
        for &(e, _) in f.loops.iter().flatten().filter(|&&(e, _)| e < b.edges.len()) {
            for v in [b.edges[e].start, b.edges[e].end].into_iter().filter(|&v| v < b.vertices.len()) {
                if !vertex_bodies[v].contains(&f.body) {
                    vertex_bodies[v].push(f.body);
                }
            }
        }
    }
    for (v, bs) in vertex_bodies.iter().enumerate().filter(|(_, bs)| bs.len() > 1) {
        bad.push(format!("vertex {v}: in bodies {bs:?}"));
    }
    // each edge: its curve through its vertices, long enough, on its faces' surfaces
    let near = |p: V3, q: V3| norm(sub(p, q)) <= tol;
    for (e, edge) in b.edges.iter().enumerate() {
        let (Some(&vs), Some(&ve)) = (b.vertices.get(edge.start), b.vertices.get(edge.end)) else {
            bad.push(format!("edge {e}: a vertex that does not exist"));
            continue;
        };
        let closed = edge.start == edge.end;
        match &edge.curve {
            EdgeCurve::Line { origin, dir, length } => {
                if closed {
                    bad.push(format!("edge {e}: a closed line"));
                }
                if !(unit(*dir) && *length > 0.0 && length.is_finite()) {
                    bad.push(format!("edge {e}: line dir {dir:?}, length {length}"));
                }
                if !near(*origin, vs) || !near(add(*origin, scale(*dir, *length)), ve) {
                    bad.push(format!("edge {e}: line off its vertices"));
                }
            }
            EdgeCurve::Circle { frame, radius } => {
                if frame_bad(frame) || radius_bad(*radius) {
                    bad.push(format!("edge {e}: circle frame or radius {radius}"));
                }
                let d = sub(ve, frame.origin);
                let h = dot(d, frame.axis);
                let off = (h.abs()).max((norm(sub(d, scale(frame.axis, h))) - radius).abs());
                if !near(add(frame.origin, scale(frame.ref_dir, *radius)), vs) || off > tol {
                    bad.push(format!("edge {e}: circle off its vertices (end {off:.3e} off)"));
                }
            }
            EdgeCurve::BSpline { degree, control, knots } => {
                let clamped = |k: &[f64]| k.windows(2).all(|p| p[0] == p[1]);
                if *degree < 1
                    || knots.len() != control.len() + degree + 1
                    || knots.windows(2).any(|p| !(p[1] >= p[0]))
                    || !clamped(&knots[..=*degree])
                    || !clamped(&knots[knots.len() - degree - 1..])
                {
                    bad.push(format!("edge {e}: B-spline of degree {degree}, {} control points, knots {knots:?}", control.len()));
                } else if !near(control[0], vs) || !near(control[control.len() - 1], ve) {
                    bad.push(format!("edge {e}: B-spline off its vertices"));
                }
            }
        }
        let path = edge.curve.drawn(ve, &w);
        let length: f64 = path.windows(2).map(|p| norm(sub(p[1], p[0]))).sum();
        if !closed && length < tol {
            bad.push(format!("edge {e}: {length:.3e} long (tolerance {tol:.3e})"));
        }
        for &f in &uses.get(e).map_or(vec![], |u| u.3.clone()) {
            let face = &b.faces[f];
            let patch = patch_of(&face.surface);
            let off = |q: V3| match (&face.fit, &face.surface, &patch) {
                (Some(s), _, _) => s.distance(q).abs(),
                (None, FaceSurface::Plane { frame }, _) => dot(sub(q, frame.origin), frame.axis).abs(),
                (None, _, Some(n)) => n.distance(q).abs(),
                (None, _, None) => f64::INFINITY,
            };
            let worst = path.iter().map(|&q| off(q)).fold(0.0, f64::max);
            if !(worst <= 2.0 * tol) {
                bad.push(format!("edge {e}: drawn {worst:.3e} off face {f}'s surface"));
            }
        }
    }
    // per body, V - E + F - (L - F) = 2 (shells - genus) is even
    for body in 0..b.bodies {
        let faces: Vec<&brep::Face> = b.faces.iter().filter(|f| f.body == body).collect();
        let mut edges: Vec<usize> = faces.iter().flat_map(|f| f.loops.iter().flatten().map(|x| x.0)).collect();
        edges.sort_unstable();
        edges.dedup();
        let mut verts: Vec<usize> = edges.iter().filter_map(|&e| b.edges.get(e)).flat_map(|e| [e.start, e.end]).collect();
        verts.sort_unstable();
        verts.dedup();
        let (f, l) = (faces.len() as i64, faces.iter().map(|f| f.loops.len()).sum::<usize>() as i64);
        let chi = verts.len() as i64 - edges.len() as i64 + f - (l - f);
        if chi % 2 != 0 {
            bad.push(format!("body {body}: V - E + F - (L - F) = {chi}, odd"));
        }
    }
    if bad.is_empty() {
        read_back(b)?;
        return Ok(());
    }
    let n = bad.len();
    bad.truncate(12);
    Err(format!("{n} faults: {}", bad.join("; ")))
}

/// The volume the faces' loops enclose (divergence theorem: each face's area by its loops, outward by same_sense,
/// times its plane's distance from the origin, over 3), when every face is planar; None when one is not.
fn loop_volume(b: &brep::Brep) -> Option<f64> {
    let w = Watch::none();
    let mut v = 0.0;
    for f in &b.faces {
        let brep::FaceSurface::Plane { frame } = &f.surface else { return None };
        let n = if f.same_sense { frame.axis } else { neg(frame.axis) };
        let mut area = [0.0; 3];
        for lp in &f.loops {
            let mut pts: Vec<V3> = Vec::new();
            for &(e, fw) in lp {
                let edge = &b.edges[e];
                let mut d = edge.curve.drawn(b.vertices[edge.end], &w);
                if !fw {
                    d.reverse();
                }
                d.pop();
                pts.extend(d);
            }
            for k in 0..pts.len() {
                area = add(area, scale(cross(pts[k], pts[(k + 1) % pts.len()]), 0.5));
            }
        }
        v += dot(frame.origin, n) * dot(area, n) / 3.0;
    }
    Some(v)
}

/// The loops' volume (all faces planar) is `want`, within `slack`.
fn assert_loop_volume(b: &brep::Brep, want: f64, slack: f64) {
    let v = loop_volume(b).expect("every face planar");
    assert!((v - want).abs() <= slack, "volume by the loops {v}, want {want}");
}

/// The loops' volume (all faces planar) is `want`, within `slack`; and so is the volume its mesh encloses (the
/// bodies' less their voids'), as the solid says it: the faces lie where the facets do.
fn assert_volume(b: &brep::Brep, want: f64, slack: f64) {
    assert_loop_volume(b, want, slack);
    assert!((b.mesh_volume - want).abs() <= slack, "the mesh's volume {}, want {want}", b.mesh_volume);
}

/// A face's area by its loops, about its plane's normal (planar faces only).
fn face_area(b: &brep::Brep, f: usize) -> Option<f64> {
    let w = Watch::none();
    let face = &b.faces[f];
    let brep::FaceSurface::Plane { frame } = &face.surface else { return None };
    let mut area = [0.0; 3];
    for lp in &face.loops {
        let mut pts: Vec<V3> = Vec::new();
        for &(e, fw) in lp {
            let edge = &b.edges[e];
            let mut d = edge.curve.drawn(b.vertices[edge.end], &w);
            if !fw {
                d.reverse();
            }
            d.pop();
            pts.extend(d);
        }
        for k in 0..pts.len() {
            area = add(area, scale(cross(pts[k], pts[(k + 1) % pts.len()]), 0.5));
        }
    }
    Some(dot(area, frame.axis).abs())
}

/// A loop's drawn points, each edge run its way, the closing point left off.
fn drawn_loop(b: &brep::Brep, lp: &[(usize, bool)]) -> Vec<V3> {
    let w = Watch::none();
    let mut pts = Vec::new();
    for &(e, fw) in lp {
        let edge = &b.edges[e];
        let mut d = edge.curve.drawn(b.vertices[edge.end], &w);
        if !fw {
            d.reverse();
        }
        d.pop();
        pts.extend(d);
    }
    pts
}

/// The area a closed path of points on a face's surface bounds on the surface's parameters (u, v), -(v du) round
/// it, u's steps taken the short way round where u is an angle: positive where the path turns counter-clockwise
/// about the surface's normal (a plane's axis; a cylinder's, cone's, sphere's or torus's outward); and how far u
/// turns along it (a multiple of 2 pi where it is an angle).
fn uv_area(s: &brep::FaceSurface, path: &[V3]) -> (f64, f64) {
    use brep::FaceSurface::*;
    let (frame, angle) = match s {
        Plane { frame } => (frame, false),
        Cylinder { frame, .. } | Cone { frame, .. } | Sphere { frame, .. } | Torus { frame, .. } => (frame, true),
        // a patch: its own parameters, each point's at its foot (du x dv its normal)
        BSpline { .. } => {
            let Some(n) = patch_of(s) else { return (f64::NAN, 0.0) };
            let uv: Vec<[f64; 2]> = path.iter().map(|&p| n.nearest(p, None).map_or([f64::NAN; 2], |f| f.uv)).collect();
            let k = uv.len();
            let area = -(0..k).map(|i| 0.5 * (uv[i][1] + uv[(i + 1) % k][1]) * (uv[(i + 1) % k][0] - uv[i][0])).sum::<f64>();
            return (area, 0.0);
        }
    };
    let side = cross(frame.axis, frame.ref_dir);
    let uv = |p: V3| {
        let d = sub(p, frame.origin);
        let (x, y, z) = (dot(d, frame.ref_dir), dot(d, side), dot(d, frame.axis));
        match s {
            Plane { .. } => (x, y),
            Cylinder { .. } | Cone { .. } => (y.atan2(x), z),
            Sphere { .. } => (y.atan2(x), z.atan2(x.hypot(y))),
            Torus { major, .. } => (y.atan2(x), z.atan2(x.hypot(y) - major)),
            BSpline { .. } => (f64::NAN, f64::NAN),
        }
    };
    let wrap = |d: f64| if angle { (d + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI } else { d };
    // the torus's v is the angle round the tube: its steps the short way round too
    let wrap_v = |d: f64| if matches!(s, Torus { .. }) { wrap(d) } else { d };
    let n = path.len();
    let (mut area, mut turn, mut v_at) = (0.0, 0.0, None);
    for k in 0..n {
        let (p, q) = (uv(path[k]), uv(path[(k + 1) % n]));
        // v continuous along the path (unwrapped where it is an angle)
        let v0 = v_at.unwrap_or(p.1);
        let v1 = v0 + wrap_v(q.1 - p.1);
        let du = wrap(q.0 - p.0);
        area -= 0.5 * (v0 + v1) * du;
        turn += du;
        v_at = Some(v1);
    }
    (area, turn)
}

/// The patch a face's B-spline surface is (None for any other surface, or numbers that make none).
fn patch_of(s: &brep::FaceSurface) -> Option<Nurbs> {
    let brep::FaceSurface::BSpline { degree, count, control, knots } = s else { return None };
    Nurbs::new(*degree, *count, control.clone(), knots.clone(), &Watch::none())
}

/// Pairs of distinct edges of one body that lie on each other: the same ends and the middles of their drawn paths
/// within the tolerance.
fn coincident_edges(b: &brep::Brep) -> Vec<(usize, usize)> {
    let w = Watch::none();
    let body_of = |e: usize| b.faces.iter().find(|f| f.loops.iter().flatten().any(|x| x.0 == e)).map(|f| f.body);
    let mid = |e: usize| {
        let p = b.edges[e].curve.drawn(b.vertices[b.edges[e].end], &w);
        p[p.len() / 2]
    };
    let mut out = Vec::new();
    for i in 0..b.edges.len() {
        for j in i + 1..b.edges.len() {
            let (a, c) = (&b.edges[i], &b.edges[j]);
            let same_ends = (a.start, a.end) == (c.start, c.end) || (a.start, a.end) == (c.end, c.start);
            if same_ends && body_of(i) == body_of(j) && norm(sub(mid(i), mid(j))) <= b.tolerance {
                out.push((i, j));
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------------
// Hand-made meshes and paintings

/// A painting by hand: facet t in group `labels[t]` (usize::MAX: none), group g on `surfaces[g]`, every vertex on it.
fn hand(labels: &[usize], surfaces: &[Option<Surface>]) -> painting::Painted {
    let groups: Vec<painting::Group> = surfaces
        .iter()
        .enumerate()
        .map(|(id, s)| painting::Group {
            id,
            tris: (0..labels.len()).filter(|&t| labels[t] == id).collect(),
            surface: *s,
            patch: None,
            max_deviation: if s.is_some() { 0.0 } else { f64::NAN },
            tol: None,
        })
        .collect();
    let owner = labels.iter().map(|&l| if l == usize::MAX { -1 } else { l as i64 }).collect();
    let unpainted = labels.iter().filter(|&&l| l == usize::MAX).count();
    painting::Painted { fills: groups.len(), groups, owner, unpainted }
}

/// Facets as Mesh::new takes them, with each facet's group.
#[derive(Default, Clone)]
struct Soup {
    p: Vec<f64>,
    labels: Vec<usize>,
}

impl Soup {
    fn tri(&mut self, t: [V3; 3], label: usize) {
        for v in t {
            // no negative zeros: the mesh pairs corners by their bits
            self.p.extend(v.map(|c| c + 0.0));
        }
        self.labels.push(label);
    }
    fn extend(&mut self, o: &Soup) {
        self.p.extend(&o.p);
        self.labels.extend(&o.labels);
    }
    fn corner(&self, t: usize, k: usize) -> V3 {
        let i = 9 * t + 3 * k;
        [self.p[i], self.p[i + 1], self.p[i + 2]]
    }
    fn count(&self) -> usize {
        self.labels.len()
    }
    /// Six times its signed volume.
    fn volume6(&self) -> f64 {
        (0..self.count()).map(|t| dot(self.corner(t, 0), cross(self.corner(t, 1), self.corner(t, 2)))).sum()
    }
    /// Every facet turned round.
    fn flipped(mut self) -> Soup {
        for t in 0..self.count() {
            for k in 0..3 {
                self.p.swap(9 * t + 3 + k, 9 * t + 6 + k);
            }
        }
        self
    }
    /// Turned outward (positive volume).
    fn outward(self) -> Soup {
        if self.volume6() < 0.0 { self.flipped() } else { self }
    }
    fn mesh(&self) -> Mesh {
        Mesh::new(self.p.clone()).unwrap()
    }
}

/// A cube's quads, each counter-clockwise from outside, in the order -z, +z, -y, +y, -x, +x.
const QUADS: [[[i32; 3]; 4]; 6] = [
    [[0, 0, 0], [0, 1, 0], [1, 1, 0], [1, 0, 0]],
    [[0, 0, 1], [1, 0, 1], [1, 1, 1], [0, 1, 1]],
    [[0, 0, 0], [1, 0, 0], [1, 0, 1], [0, 0, 1]],
    [[0, 1, 0], [0, 1, 1], [1, 1, 1], [1, 1, 0]],
    [[0, 0, 0], [0, 0, 1], [0, 1, 1], [0, 1, 0]],
    [[1, 0, 0], [1, 1, 0], [1, 1, 1], [1, 0, 1]],
];
/// The outward normal of each of QUADS.
const OUT: [[i32; 3]; 6] = [[0, 0, -1], [0, 0, 1], [0, -1, 0], [0, 1, 0], [-1, 0, 0], [1, 0, 0]];

fn v3(v: [i32; 3]) -> V3 {
    v.map(f64::from)
}

/// A cube of side `s` at `o`, outward, face k of QUADS labelled `label + k`; the faces in `other` split along their
/// other diagonal.
fn cube_soup(o: V3, s: f64, label: usize, other: &[usize]) -> Soup {
    let mut soup = Soup::default();
    for (k, q) in QUADS.iter().enumerate() {
        let q = q.map(|c| add(o, scale(v3(c), s)));
        let tris = if other.contains(&k) { [[q[0], q[1], q[3]], [q[1], q[2], q[3]]] } else { [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] };
        for t in tris {
            soup.tri(t, label + k);
        }
    }
    soup
}

/// A cube's six planes, in the order of QUADS.
fn cube_planes(o: V3, s: f64) -> Vec<Option<Surface>> {
    (0..6)
        .map(|k| {
            let n = v3(OUT[k]);
            let origin = if n.iter().sum::<f64>() > 0.0 { add(o, scale(n, s)) } else { o };
            Some(Surface::Plane { origin, normal: n })
        })
        .collect()
}

/// A unit box whose faces are each `n` by `n` quads, face k of QUADS labelled k.
fn grid_cube(n: usize) -> Soup {
    let mut soup = Soup::default();
    let f = |i: usize| i as f64 / n as f64;
    for (k, q) in QUADS.iter().enumerate() {
        let [a, b, _, d] = q.map(v3);
        let (u, v) = (sub(b, a), sub(d, a));
        let at = |i: usize, j: usize| add(a, add(scale(u, f(i)), scale(v, f(j))));
        for i in 0..n {
            for j in 0..n {
                // counter-clockwise from outside, as QUADS runs a, b, c, d
                let (p00, p10, p11, p01) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
                soup.tri([p00, p10, p11], k);
                soup.tri([p00, p11, p01], k);
            }
        }
    }
    soup
}

/// Unit cells, each `(i, j, k)` the cube at that corner: the faces between a cell and an empty one, two facets a
/// face, labelled by their plane.
fn voxels(cells: &[[i32; 3]]) -> Soup {
    let mut soup = Soup::default();
    for c in cells {
        for (k, q) in QUADS.iter().enumerate() {
            let nb = [c[0] + OUT[k][0], c[1] + OUT[k][1], c[2] + OUT[k][2]];
            if cells.contains(&nb) {
                continue;
            }
            let q = q.map(|v| v3([v[0] + c[0], v[1] + c[1], v[2] + c[2]]));
            soup.tri([q[0], q[1], q[2]], 0);
            soup.tri([q[0], q[2], q[3]], 0);
        }
    }
    soup
}

/// Each facet labelled by its plane (normal and offset, rounded), and those planes: for meshes of flat faces.
fn by_planes(mut soup: Soup) -> (Soup, Vec<Option<Surface>>) {
    let mut keys: Vec<[i64; 4]> = Vec::new();
    let mut surfaces = Vec::new();
    for t in 0..soup.count() {
        let [a, b, c] = [0, 1, 2].map(|k| soup.corner(t, k));
        let n = normalize(cross(sub(b, a), sub(c, a)));
        let key = [n[0], n[1], n[2], dot(n, a)].map(|x| (x * 1e6).round() as i64);
        let label = keys.iter().position(|k| *k == key).unwrap_or_else(|| {
            keys.push(key);
            surfaces.push(Some(Surface::Plane { origin: a, normal: n }));
            keys.len() - 1
        });
        soup.labels[t] = label;
    }
    (soup, surfaces)
}

/// Built from a hand painting.
fn built(soup: &Soup, surfaces: &[Option<Surface>]) -> Result<brep::Brep, String> {
    let b = brep::build(&soup.mesh(), &hand(&soup.labels, surfaces))?;
    assert_eq!(b.faults(&Watch::none()).unwrap(), vec![], "the solid built has faults");
    read_back(&b).unwrap_or_else(|e| panic!("the STEP written reads back otherwise: {e}"));
    assert_eq!(common::filed::differs(&b), None);
    Ok(b)
}

/// A surface of revolution about z: the profile's points (radius, height), `n` facets round, segment k of the profile
/// (from point k to k + 1, the last to the first when `closed`) labelled `label(k, i)` in the i-th of them; a point
/// of radius 0 one vertex on the axis. Turned outward.
fn revolve(profile: &[(f64, f64)], n: usize, closed: bool, label: &dyn Fn(usize, usize) -> usize) -> Soup {
    let at = |k: usize, i: usize| -> V3 {
        let (r, z) = profile[k % profile.len()];
        if r == 0.0 {
            return [0.0, 0.0, z];
        }
        let a = std::f64::consts::TAU * (i % n) as f64 / n as f64;
        [r * a.cos(), r * a.sin(), z]
    };
    let segments = if closed { profile.len() } else { profile.len() - 1 };
    let mut soup = Soup::default();
    for k in 0..segments {
        for i in 0..n {
            let (a, b, c, d) = (at(k, i), at(k, i + 1), at(k + 1, i + 1), at(k + 1, i));
            if a != b {
                soup.tri([a, b, c], label(k, i));
            }
            if c != d {
                soup.tri([a, c, d], label(k, i));
            }
        }
    }
    soup.outward()
}

/// A prism: the closed profile `at(s)` (2D points, the same count at each station s) at each of `stations`, mapped to
/// space by `to3(u, v, w)`; side segment k labelled `side(k)`, the end caps (fans from their centroid) `caps`. Turned
/// outward.
fn extrude(
    at: &dyn Fn(usize) -> Vec<[f64; 2]>,
    stations: &[f64],
    to3: &dyn Fn(f64, f64, f64) -> V3,
    side: &dyn Fn(usize) -> usize,
    caps: [usize; 2],
) -> Soup {
    let mut soup = Soup::default();
    let ring = |s: usize| -> Vec<V3> { at(s).iter().map(|q| to3(q[0], q[1], stations[s])).collect() };
    for s in 0..stations.len() - 1 {
        let (lo, hi) = (ring(s), ring(s + 1));
        let m = lo.len();
        for k in 0..m {
            let j = (k + 1) % m;
            soup.tri([lo[k], lo[j], hi[j]], side(k));
            soup.tri([lo[k], hi[j], hi[k]], side(k));
        }
    }
    for (end, cap) in [(0, caps[0]), (stations.len() - 1, caps[1])] {
        let r = ring(end);
        let c = scale(r.iter().fold([0.0; 3], |s, &q| add(s, q)), 1.0 / r.len() as f64);
        for k in 0..r.len() {
            let t = [c, r[(k + 1) % r.len()], r[k]];
            soup.tri(if end == 0 { t } else { [t[0], t[2], t[1]] }, cap);
        }
    }
    soup.outward()
}

/// Faces whose fitted surface is a plane of normal ±`n`.
fn planes_along(b: &brep::Brep, n: V3) -> Vec<usize> {
    (0..b.faces.len()).filter(|&f| matches!(b.faces[f].fit, Some(Surface::Plane { normal, .. }) if norm(cross(normal, n)) < 1e-9)).collect()
}

/// The edges two faces share.
fn shared_edges(b: &brep::Brep, f: usize, g: usize) -> Vec<usize> {
    let of = |f: usize| -> Vec<usize> { b.faces[f].loops.iter().flatten().map(|x| x.0).collect() };
    let (ef, eg) = (of(f), of(g));
    ef.into_iter().filter(|e| eg.contains(e)).collect()
}

fn kind_name(c: &brep::EdgeCurve) -> &'static str {
    match c {
        brep::EdgeCurve::Line { .. } => "line",
        brep::EdgeCurve::Circle { .. } => "circle",
        brep::EdgeCurve::BSpline { .. } => "spline",
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Hand-painted solids

/// The plain hand-painted cube is a valid solid of six faces whose loops enclose its volume: the checks themselves
/// hold on the simplest solid.
#[test]
fn a_hand_painted_cube_is_valid() {
    let soup = cube_soup([0.0; 3], 1.0, 0, &[]);
    let b = built(&soup, &cube_planes([0.0; 3], 1.0)).unwrap();
    assert_eq!((b.bodies, b.surface_faces(), b.facet_faces(), b.edges.len(), b.vertices.len()), (1, 6, 0, 12, 8));
    valid(&b).unwrap();
    assert_volume(&b, 1.0, 1e-12);
    let g = grid_cube(4);
    let b = built(&g, &cube_planes([0.0; 3], 1.0)).unwrap();
    assert_eq!((b.surface_faces(), b.edges.len(), b.vertices.len()), (6, 12, 8));
    valid(&b).unwrap();
    assert_volume(&b, 1.0, 1e-12);
}

/// A cube of side 3 with a cube of side 1 hollowed out of its middle, its shell facing into the cavity.
fn hollow_cube() -> (Soup, Vec<Option<Surface>>) {
    let outer = cube_soup([0.0; 3], 3.0, 0, &[]);
    let inner = cube_soup([1.0; 3], 1.0, 6, &[]).flipped();
    let mut soup = outer;
    soup.extend(&inner);
    let mut surfaces = cube_planes([0.0; 3], 3.0);
    // the inner shell's planes, their normals into the cavity (out of the material)
    surfaces.extend(cube_planes([1.0; 3], 1.0).into_iter().map(|s| match s {
        Some(Surface::Plane { origin, normal }) => Some(Surface::Plane { origin, normal: neg(normal) }),
        s => s,
    }));
    (soup, surfaces)
}

/// The shells of `b` that are voids, and the faces in each.
fn voids(b: &brep::Brep) -> Vec<usize> {
    (0..b.shells.len()).filter(|&s| b.shells[s].void).map(|s| b.faces.iter().filter(|f| f.shell == s).count()).collect()
}

/// A cube of side 3 with a cube of side 1 hollowed out of its middle: one body with one void (the cavity's six
/// faces, facing into it), valid, of volume 26; check counts one body.
#[test]
fn a_cube_with_a_cavity_is_one_body_with_one_void() {
    let (soup, surfaces) = hollow_cube();
    assert_eq!(brep::check(&soup.mesh()), Ok(brep::Solidity { bodies: 1 }));
    let b = built(&soup, &surfaces).unwrap();
    assert_eq!((b.bodies, b.shells.len(), voids(&b)), (1, 2, vec![6]));
    valid(&b).unwrap();
    assert_volume(&b, 26.0, 1e-9);
}

/// Each mesh facet's body as the solid built has it: its face's shell's.
fn built_bodies(b: &brep::Brep) -> Vec<usize> {
    b.facet_face.iter().map(|&f| b.shells[b.faces[f].shell].body).collect()
}

/// The bodies told before any painting (brep::bodies) are the ones the solid is built with, facet for facet and
/// numbered alike: bodies apart, touching along an edge or face to face, one inside another, and a cavity's facets
/// with their body's.
#[test]
fn the_bodies_told_before_painting_are_the_solids_built() {
    let with = |o: V3, s: f64| {
        let mut soup = cube_soup([0.0; 3], 1.0, 0, &[]);
        soup.extend(&cube_soup(o, s, 6, &[]));
        by_planes(soup)
    };
    let cases = [
        ("a cube", by_planes(cube_soup([0.0; 3], 1.0, 0, &[])), 1),
        ("two apart", with([3.0, 0.0, 0.0], 2.0), 2),
        ("two touching along an edge", with([1.0, 1.0, 0.0], 1.0), 2),
        ("two face to face", with([1.0, 0.0, 0.0], 1.0), 2),
        ("a cavity", hollow_cube(), 1),
        ("many in a box with a cavity", by_planes(l_with_cubes(3)), 46),
    ];
    for (name, (soup, surfaces), count) in cases {
        let told = brep::bodies(&soup.mesh());
        assert_eq!((told.count, &told.refused), (count, &None), "{name}");
        let b = built(&soup, &surfaces).unwrap();
        assert_eq!(told.count, b.bodies, "{name}");
        assert_eq!(told.of, built_bodies(&b), "{name}");
        assert!((0..count).all(|k| told.of.contains(&k)), "{name}: a body of no facet");
    }
    // one inside another, both facing out: two, the inner one's facets its own
    let mut soup = cube_soup([0.0; 3], 3.0, 0, &[]);
    soup.extend(&cube_soup([1.0; 3], 1.0, 6, &[]));
    let told = brep::bodies(&soup.mesh());
    assert_eq!((told.count, &told.of[..12], &told.of[12..]), (2, &[0; 12][..], &[1; 12][..]));
}

/// A hand-painted soup's bodies (brep::bodies), each as a mesh of its own with its facets in the soup and its groups
/// (each group one body's, the bodies' groups one after another).
fn bodies_apart(soup: &Soup, painted: &painting::Painted) -> Vec<(Mesh, Vec<usize>, std::ops::Range<usize>)> {
    let mesh = soup.mesh();
    let told = brep::bodies(&mesh);
    assert_eq!(told.refused, None);
    (0..told.count)
        .map(|b| {
            let facets: Vec<usize> = (0..mesh.count).filter(|&t| told.of[t] == b).collect();
            let own = Mesh::new(facets.iter().flat_map(|&t| mesh.positions[t * 9..t * 9 + 9].to_vec()).collect()).unwrap();
            let ids: Vec<usize> = painted.groups.iter().filter(|g| told.of[g.tris[0]] == b).map(|g| g.id).collect();
            assert!(ids.windows(2).all(|w| w[1] == w[0] + 1), "body {b}: its groups are not one after another");
            (own, facets, ids[0]..ids[ids.len() - 1] + 1)
        })
        .collect()
}

fn built_apart(soup: &Soup, surfaces: &[Option<Surface>]) -> Result<brep::Brep, String> {
    let painted = hand(&soup.labels, surfaces);
    let bodies = bodies_apart(soup, &painted);
    let whole = soup.mesh();
    let solids = bodies.len() - brep::bodies(&whole).sheets;
    let apart: Vec<brep::Apart> = (0..)
        .zip(&bodies)
        .map(|(k, (mesh, facets, groups))| brep::Apart { mesh, facets, sheet: (k >= solids).then_some(&whole), groups: groups.clone() })
        .collect();
    brep::build_apart(&painted, &apart, &Watch::none()).map_err(|e| e.to_string())
}

/// A solid's bodies built each on its own and put together (brep::build_apart) are the solid built whole: bodies
/// apart, of very different sizes, touching along an edge or face to face, and one with a cavity beside another;
/// as many bodies, shells, voids, faces, edges and vertices, each facet in its own body's face, the volume the sum,
/// valid, and read back from STEP as written. Its tolerance is the widest of the bodies' own.
#[test]
fn bodies_built_apart_are_put_together_as_one_solid() {
    let with = |o: V3, s: f64| {
        let mut soup = cube_soup([0.0; 3], 1.0, 0, &[]);
        soup.extend(&cube_soup(o, s, 6, &[]));
        let mut surfaces = cube_planes([0.0; 3], 1.0);
        surfaces.extend(cube_planes(o, s));
        (soup, surfaces)
    };
    let (mut cavity, mut cavity_surfaces) = hollow_cube();
    cavity.extend(&cube_soup([5.0, 0.0, 0.0], 1.0, 12, &[]));
    cavity_surfaces.extend(cube_planes([5.0, 0.0, 0.0], 1.0));
    let cases = [
        ("two apart", with([3.0, 0.0, 0.0], 2.0), 9.0),
        ("a small one beside a large", with([3.0, 0.0, 0.0], 1000.0), 1.0 + 1e9),
        ("two touching along an edge", with([1.0, 1.0, 0.0], 1.0), 2.0),
        ("two face to face", with([1.0, 0.0, 0.0], 1.0), 2.0),
        ("a cavity and another body", (cavity, cavity_surfaces), 27.0),
    ];
    for (name, (soup, surfaces), volume) in cases {
        let whole = built(&soup, &surfaces).unwrap();
        let b = built_apart(&soup, &surfaces).unwrap_or_else(|e| panic!("{name}: {e}"));
        let counts = |b: &brep::Brep| (b.bodies, b.shells.len(), voids(b), b.faces.len(), b.edges.len(), b.vertices.len(), b.demoted);
        assert_eq!(counts(&b), counts(&whole), "{name}");
        assert_eq!(built_bodies(&b), built_bodies(&whole), "{name}");
        assert_eq!(b.faults(&Watch::none()).unwrap(), vec![], "{name}");
        valid(&b).unwrap_or_else(|e| panic!("{name}: {e}"));
        read_back(&b).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_volume(&b, volume, 1e-9 * volume);
        // each body's faces, shells, edges and vertices are its own: one after another, none shared
        for (f, face) in b.faces.iter().enumerate() {
            assert_eq!(b.shells[face.shell].body, face.body, "{name}: face {f}");
            for &(e, _) in face.loops.iter().flatten() {
                for v in [b.edges[e].start, b.edges[e].end] {
                    let users = b.faces.iter().filter(|g| g.loops.iter().flatten().any(|&(x, _)| b.edges[x].start == v || b.edges[x].end == v));
                    assert!(users.clone().all(|g| g.body == face.body), "{name}: vertex {v} is of two bodies");
                }
            }
        }
        let painted = hand(&soup.labels, &surfaces);
        let widest = bodies_apart(&soup, &painted).iter().map(|(m, ..)| m.exact().max(1e-9 * m.diagonal)).fold(0.0, f64::max);
        assert_eq!(b.tolerance, widest, "{name}");
        if name == "a small one beside a large" {
            // the small body is built within its own tolerance, where the whole's is the large one's
            assert!(whole.tolerance > 100.0 * bodies_apart(&soup, &painted)[0].0.exact(), "{name}");
        }
    }
}

/// A body whose facets alone are no solid is refused by its number, and nothing is built.
#[test]
fn a_body_that_alone_is_no_solid_is_refused_by_its_number() {
    let mut soup = cube_soup([0.0; 3], 1.0, 0, &[]);
    soup.extend(&cube_soup([3.0, 0.0, 0.0], 1.0, 6, &[]));
    let mut surfaces = cube_planes([0.0; 3], 1.0);
    surfaces.extend(cube_planes([3.0, 0.0, 0.0], 1.0));
    let painted = hand(&soup.labels, &surfaces);
    let mut bodies = bodies_apart(&soup, &painted);
    // the second body's mesh with its last facet left out
    let open = Mesh::new(bodies[1].0.positions[..9 * 11].to_vec()).unwrap();
    bodies[1].0 = open;
    bodies[1].1.truncate(11);
    let apart: Vec<brep::Apart> =
        bodies.iter().map(|(mesh, facets, groups)| brep::Apart { mesh, facets, sheet: None, groups: groups.clone() }).collect();
    let refused = brep::build_apart(&painted, &apart, &Watch::none()).err();
    assert!(
        matches!(&refused, Some(untessellator::watch::Error::Refused(why)) if why.starts_with("body 2: ") && why.contains("open edges")),
        "{refused:?}"
    );
    // no bodies: a solid of none
    let none = brep::build_apart(&painted, &[], &Watch::none()).unwrap();
    assert_eq!((none.bodies, none.faces.len(), none.facet_face.len()), (0, 0, 24));
}

/// A mesh in one piece is told so by a walk over its facets alone (brep::in_one_piece): a cube, and one with a
/// facet missing; two apart, two touching along an edge and a cube with a cavity are in more.
#[test]
fn a_mesh_in_one_piece_is_told_by_its_edges() {
    let one = cube_soup([0.0; 3], 1.0, 0, &[]);
    assert!(brep::in_one_piece(&one.mesh(), &Watch::none()));
    let mut open = one.clone();
    open.p.truncate(9 * 11);
    assert!(brep::in_one_piece(&Mesh::new(open.p).unwrap(), &Watch::none()));
    for (name, o, s) in [("apart", [3.0, 0.0, 0.0], 1.0), ("touching along an edge", [1.0, 1.0, 0.0], 1.0)] {
        let mut two = one.clone();
        two.extend(&cube_soup(o, s, 6, &[]));
        assert!(!brep::in_one_piece(&two.mesh(), &Watch::none()), "{name}");
    }
    assert!(!brep::in_one_piece(&hollow_cube().0.mesh(), &Watch::none()));
    // slivers the solid absorbs, of no area, are no pieces of their own
    assert!(brep::in_one_piece(&sliver_chain(12).mesh(), &Watch::none()));
}

/// An open sheet that stands on an edge of a body is no part of it, whichever of the body's facets the mesh pairs it with: on a
/// top edge of a cube wound inside out, in a cube from one of its edges, and two on one edge, one in and one out of it.
#[test]
fn a_mesh_with_a_sheet_on_an_edge_is_not_in_one_piece() {
    let cube = || cube_soup([0.0; 3], 1.0, 0, &[]);
    let up = |z: f64| [[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 0.0, z], [0.0, 0.0, z]];
    let within = [[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 0.5, 0.5], [0.0, 0.5, 0.5]];
    let cases = [
        ("on a cube inside out", cube().flipped(), quads(&[up(101.0)]), 1),
        ("turned over, on a cube inside out", cube().flipped(), quads(&[up(101.0)]).flipped(), 1),
        ("in a cube", cube(), quads(&[within]), 1),
        ("turned over, in a cube", cube(), quads(&[within]).flipped(), 1),
        ("in a cube and out of it", cube(), quads(&[within, up(2.0)]), 2),
    ];
    for (name, mut soup, sheet, sheets) in cases {
        soup.extend(&sheet);
        let mesh = soup.mesh();
        let told = brep::bodies(&mesh);
        assert_eq!((told.count, told.sheets, &told.refused), (1 + sheets, sheets, &None), "{name}");
        assert!(!brep::in_one_piece(&mesh, &Watch::none()), "{name}");
    }
}

/// A mesh that is no solid has its pieces for bodies, the facets joined across its edges, numbered by their first
/// facet, and says why it is none; a facet of no area starts none, and with no corner of a piece's it is no body's.
#[test]
fn a_mesh_that_is_no_solid_has_its_pieces_for_bodies() {
    // two cubes apart, each with a facet left out
    let open = |o: V3, label: usize| {
        let mut soup = cube_soup(o, 1.0, label, &[]);
        soup.p.truncate(9 * 11);
        soup.labels.truncate(11);
        soup
    };
    let mut soup = open([5.0, 0.0, 0.0], 0);
    soup.extend(&open([0.0; 3], 6));
    let told = brep::bodies(&soup.mesh());
    assert_eq!(told.count, 2);
    assert!(told.refused.as_deref().is_some_and(|why| why.contains("not closed")), "{:?}", told.refused);
    assert_eq!((&told.of[..11], &told.of[11..]), (&[0; 11][..], &[1; 11][..]));
    // a facet with two corners at one point, apart from both: no piece of its own, and no body
    soup.tri([[9.0; 3], [9.0; 3], [9.0, 9.0, 8.0]], 12);
    let told = brep::bodies(&soup.mesh());
    assert_eq!((told.count, told.of[22]), (2, brep::NO_BODY));
    // the same beside a solid: it is one still, the facet no body's
    let mut soup = cube_soup([0.0; 3], 1.0, 0, &[]);
    soup.tri([[9.0; 3], [9.0; 3], [9.0, 9.0, 8.0]], 6);
    let told = brep::bodies(&soup.mesh());
    assert_eq!((told.count, &told.refused, told.of[12]), (1, &None, brep::NO_BODY));
    assert_eq!(told.of[..12], [0; 12]);
}

/// The slivers filling T-junctions along an edge, which the solid absorbs, are of the body they lie in.
#[test]
fn slivers_the_solid_absorbs_are_of_its_body() {
    let mut soup = sliver_chain(12);
    let told = brep::bodies(&soup.mesh());
    assert_eq!((told.count, &told.refused), (1, &None));
    assert!(told.of.iter().all(|&b| b == 0), "{:?}", told.of);
    // and beside another body, each of its own
    let n = soup.count();
    soup.extend(&cube_soup([4.0, 0.0, 0.0], 1.0, 100, &[]));
    let told = brep::bodies(&soup.mesh());
    assert_eq!(told.count, 2);
    assert!(told.of[..n].iter().all(|&b| b == 0) && told.of[n..].iter().all(|&b| b == 1), "{:?}", told.of);
}

/// Stopped at any of its asks, the bodies' telling is cancelled: of a solid, of one with an open sheet beside it, and of
/// a mesh that is none.
#[test]
fn the_bodies_telling_stops_when_told() {
    let soup = l_with_cubes(6);
    let mut sheet = soup.clone();
    sheet.p.truncate(9 * (sheet.count() - 1));
    // a facet left out of each cube, and some of the L
    let open = soup.p.chunks(9).enumerate().filter(|(t, _)| t % 12 != 0).flat_map(|(_, f)| f.to_vec()).collect();
    for (name, mesh) in [("a solid", soup.mesh()), ("a sheet", Mesh::new(sheet.p).unwrap()), ("no solid", Mesh::new(open).unwrap())] {
        let asks = std::sync::atomic::AtomicUsize::new(0);
        let count = || {
            asks.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            false
        };
        let quiet = |_: untessellator::watch::Progress| {};
        let told = brep::bodies_watched(&mesh, &Watch::new(&count, &quiet)).unwrap();
        assert_eq!(told, brep::bodies(&mesh), "{name}");
        assert_eq!(told.refused.is_some(), name == "no solid", "{name}: {:?}", told.refused);
        let n = asks.load(std::sync::atomic::Ordering::Relaxed);
        assert!(n > 3, "{name}: {n} asks");
        for k in [0, 1, n / 4, n / 2, 3 * n / 4, n - 1] {
            let seen = std::sync::atomic::AtomicUsize::new(0);
            let stop_at_k = || seen.fetch_add(1, std::sync::atomic::Ordering::Relaxed) >= k;
            let stopped = brep::bodies_watched(&mesh, &Watch::new(&stop_at_k, &quiet));
            assert!(
                matches!(stopped, Err(untessellator::watch::Error::Cancelled)),
                "{name}: stopped at ask {k} of {n}: {:?}",
                stopped.map(|b| b.count)
            );
        }
    }
}

/// A STEP text read back and measured from the text alone (step::read, step::measure): it reads with no record
/// malformed, as one closed body of `faces` faces, no vertex off its edges' ends and no edge off its faces' surfaces
/// past the file's tolerance. Its volume.
fn measured(text: &str, name: &str, faces: usize) -> f64 {
    let m = step::read(text).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(m.malformed, 0, "{name}: {:?}", m.faults);
    let ms = step::measure(&m);
    let [b] = &ms.bodies[..] else { panic!("{name}: {} bodies: {}", ms.bodies.len(), ms.summary()) };
    assert!(b.closed && !b.sheet, "{name}: not closed: {}", ms.summary());
    assert_eq!(b.faces.values().sum::<usize>(), faces, "{name}: {}", ms.summary());
    assert!(b.vertex_gap <= ms.tolerance && b.edge_gap <= ms.tolerance && b.gap_unmeasured == 0, "{name}: {}", ms.summary());
    b.volume.clone().unwrap_or_else(|e| panic!("{name}: no volume: {e}"))
}

/// The hollow cube's STEP: one BREP_WITH_VOIDS, its void an ORIENTED_CLOSED_SHELL; read back, one closed body of 12
/// faces, one void, and volume 26.
#[test]
fn a_hollow_cube_is_a_brep_with_voids_in_step() {
    let (soup, surfaces) = hollow_cube();
    let b = built(&soup, &surfaces).unwrap();
    let text = step::write(&b, "hollow");
    assert_eq!(text.matches("=BREP_WITH_VOIDS(").count(), 1);
    assert_eq!(text.matches("=ORIENTED_CLOSED_SHELL(").count(), 1);
    assert_eq!(text.matches("=MANIFOLD_SOLID_BREP(").count(), 0);
    let v = measured(&text, "hollow", 12);
    assert!((v - 26.0).abs() <= 1e-12 * 26.0, "volume {v}");
    let ms = step::measure(&step::read(&text).unwrap());
    assert_eq!((ms.bodies[0].shells, ms.bodies[0].voids), (2, 1));
}

/// A cube of side 1 inside a cube of side 3, both facing outward as the mesh gives them (or both turned round): a
/// body embedded in another, not a cavity, since a void is told by facing the other way from the shell outside
/// it. Two bodies, no void, the inner left outward: its volume is added, not subtracted.
#[test]
fn a_cube_inside_a_cube_both_facing_out_is_two_bodies() {
    let mut soup = cube_soup([0.0; 3], 3.0, 0, &[]);
    soup.extend(&cube_soup([1.0; 3], 1.0, 6, &[]));
    let mut surfaces = cube_planes([0.0; 3], 3.0);
    surfaces.extend(cube_planes([1.0; 3], 1.0));
    for (name, soup) in [("as given", soup.clone()), ("turned round", soup.flipped())] {
        assert_eq!(brep::check(&soup.mesh()), Ok(brep::Solidity { bodies: 2 }), "{name}");
        let b = built(&soup, &surfaces).unwrap();
        assert_eq!((b.bodies, b.shells.len(), voids(&b)), (2, 2, vec![]), "{name}");
        valid(&b).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_volume(&b, 28.0, 1e-9);
    }
}

/// An L of 4 x 4 x 2 unit cells less the quarter x, y >= 2, and a unit cube at (2.5, `y`, 0.5) across the L's wall
/// y = 2 into that quarter (its box inside the L's), facing out or (`inward`) in as given. The cube's facets'
/// centres are the points sampled against the L, the first (on its -z face) at y + 2/3: inside the L for y = 1.2,
/// outside for y = 1.5, the others on both sides either way.
fn l_crossed(y: f64, inward: bool) -> Soup {
    let cells: Vec<[i32; 3]> =
        (0..4).flat_map(|i| (0..4).flat_map(move |j| (0..2).map(move |k| [i, j, k]))).filter(|c| !(c[0] >= 2 && c[1] >= 2)).collect();
    let mut soup = voxels(&cells);
    let cube = cube_soup([2.5, y, 0.5], 1.0, 0, &[]);
    soup.extend(&if inward { cube.flipped() } else { cube });
    soup
}

/// A cube poking through the wall of an L, a mesh that crosses itself: whatever way the cube was given and wherever
/// the first sampled point falls, it builds, without panic, two bodies and no void, the cube outward. Given outward,
/// the cube faces as the L does, so it is material: a body, inside the L or not. Given inward, it is no cavity of
/// the L either: if the first point falls inside, the others show it crossing the L's skin (a void poking out of
/// its body bounds no cavity and would make no valid solid); if outside, it is not in the L at all. Either way it is
/// kept a body: two overlapping solids, which a CAD tool can fuse, lose no material the mesh gave and describe no
/// impossible cavity, the least wrong reading of a mesh that has no single solid.
#[test]
fn a_cube_crossing_the_wall_of_an_l_stays_a_body() {
    for (y, first) in [(1.2, "inside"), (1.5, "outside")] {
        for inward in [false, true] {
            let name = format!("first point {first}, cube facing {}", if inward { "in" } else { "out" });
            let soup = l_crossed(y, inward);
            assert_eq!(brep::check(&soup.mesh()), Ok(brep::Solidity { bodies: 2 }), "{name}");
            let (soup, surfaces) = by_planes(soup);
            let b = built(&soup, &surfaces).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!((b.bodies, b.shells.len(), voids(&b)), (2, 2, vec![]), "{name}");
            valid(&b).unwrap_or_else(|e| panic!("{name}: {e}"));
            // the L's 24 and the cube's 1, the overlap counted twice: nothing subtracted
            assert_volume(&b, 25.0, 1e-9);
        }
    }
}

/// The hollow cube given wholly inside out (every facet turned round): the same body with its void.
#[test]
fn a_hollow_cube_given_inside_out_is_one_body_with_one_void() {
    let (soup, surfaces) = hollow_cube();
    let soup = soup.flipped();
    assert_eq!(brep::check(&soup.mesh()), Ok(brep::Solidity { bodies: 1 }));
    let b = built(&soup, &surfaces).unwrap();
    assert_eq!((b.bodies, b.shells.len(), voids(&b)), (1, 2, vec![6]));
    valid(&b).unwrap();
    assert_volume(&b, 26.0, 1e-9);
}

/// A cube of 5 x 5 x 5 cells with the 3 x 3 x 3 in its middle hollowed out but for a column along one of its corners,
/// and a loose cell in there that touches the column along an edge. Given wholly inside out, the facets round that edge
/// bound the empty space beside them as they bound material given the right way out, yet the loose cell is a body either
/// way, and stays one: two bodies, one void, of volume 125 - 27 + 3 + 1. So it is beside another body given the right
/// way out.
#[test]
fn a_body_touching_the_wall_of_the_cavity_round_it_is_one_inside_out_too() {
    let inner = |c: &[i32; 3]| c.iter().all(|&x| (1..4).contains(&x));
    let cells: Vec<[i32; 3]> = (0..125).map(|i| [i % 5, i / 5 % 5, i / 25]).filter(|c| !inner(c) || c[..2] == [1, 1] || *c == [2, 2, 2]).collect();
    let hollow = voxels(&cells);
    let mut beside = hollow.clone().flipped();
    beside.extend(&cube_soup([7.0, 0.0, 0.0], 2.0, 0, &[]));
    for (name, soup, bodies, volume) in
        [("as it is", hollow.clone(), 2, 102.0), ("inside out", hollow.flipped(), 2, 102.0), ("inside out beside another", beside, 3, 110.0)]
    {
        assert_eq!(brep::check(&soup.mesh()), Ok(brep::Solidity { bodies }), "{name}");
        let (soup, surfaces) = by_planes(soup);
        let b = built(&soup, &surfaces).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!((b.bodies, b.shells.len(), voids(&b).len()), (bodies, bodies + 1, 1), "{name}");
        valid(&b).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_volume(&b, volume, 1e-9);
    }
}

/// A cube of 5 x 5 x 5 cells with the 3 x 3 x 3 in its middle hollowed out but for the centre cell: the cavity's
/// shell is inside one other (a void of the outer body), the centre cell's inside two (an island, a body of its
/// own): two bodies, three shells, one void, of volume 125 - 27 + 1.
#[test]
fn an_island_in_a_cavity_is_a_second_body() {
    let cells: Vec<[i32; 3]> = (0..5)
        .flat_map(|i| (0..5).flat_map(move |j| (0..5).map(move |k| [i, j, k])))
        .filter(|c| c.iter().any(|&x| x == 0 || x == 4) || *c == [2, 2, 2])
        .collect();
    let soup = voxels(&cells);
    assert_eq!(brep::check(&soup.mesh()), Ok(brep::Solidity { bodies: 2 }));
    let (soup, surfaces) = by_planes(soup);
    let b = built(&soup, &surfaces).unwrap();
    assert_eq!((b.bodies, b.shells.len(), voids(&b)), (2, 3, vec![6]));
    valid(&b).unwrap();
    assert_volume(&b, 99.0, 1e-9);
    // the void is the outer body's, the island a body alone
    let void = (0..b.shells.len()).find(|&s| b.shells[s].void).unwrap();
    let island = b
        .faces
        .iter()
        .find(|f| f.loops.iter().flatten().all(|&(e, _)| (0..3).all(|k| (b.vertices[b.edges[e].start][k] - 2.5).abs() <= 0.5)))
        .unwrap();
    assert_ne!(island.body, b.shells[void].body);
}

/// An L of 10 x 10 x 3 unit cells less the quarter x, y >= 5, with the cavity cell (1, 1, 1) hollowed out of it, and
/// `per` x `per` x 5 cubes in a grid in the missing quarter, inside the L's box and outside the L.
fn l_with_cubes(per: i32) -> Soup {
    let cells: Vec<[i32; 3]> = (0..10)
        .flat_map(|i| (0..10).flat_map(move |j| (0..3).map(move |k| [i, j, k])))
        .filter(|c| !(c[0] >= 5 && c[1] >= 5) && *c != [1, 1, 1])
        .collect();
    let mut soup = voxels(&cells);
    let step = 5.0 / f64::from(per);
    for i in 0..per {
        for j in 0..per {
            for k in 0..5 {
                let o = [5.0 + step * (f64::from(i) + 0.1), 5.0 + step * (f64::from(j) + 0.1), 0.2 + 0.5 * f64::from(k)];
                soup.extend(&cube_soup(o, 0.4 * step, 0, &[]));
            }
        }
    }
    soup
}

/// This thread's CPU time so far, in seconds (Linux: /proc/thread-self/stat's user and system ticks, at 100 a
/// second); NaN elsewhere.
fn thread_cpu() -> f64 {
    let Ok(stat) = std::fs::read_to_string("/proc/thread-self/stat") else { return f64::NAN };
    let after = stat.rsplit(')').next().unwrap_or_default();
    let f: Vec<f64> = after.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    // after the name: state, then the numbers from ppid on; utime and stime are fields 14 and 15 of the line
    f.get(10..12).map_or(f64::NAN, |t| (t[0] + t[1]) / 100.0)
}

/// The L with 2000 cubes in its box but outside it and one true cavity: check counts 2001 bodies, and the solid
/// has them, the cavity a void of the L. The watch is asked to the end: stopping it at any of its asks, the last
/// included, stops the check.
#[test]
fn many_shells_in_a_box_but_outside_its_body_are_bodies() {
    let soup = l_with_cubes(20);
    let mesh = soup.mesh();
    let asks = std::sync::atomic::AtomicUsize::new(0);
    let count = || {
        asks.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        false
    };
    let quiet = |_: untessellator::watch::Progress| {};
    let cpu = thread_cpu();
    let checked = brep::check_watched(&mesh, &Watch::new(&count, &quiet));
    println!("brep::check on {} facets: {:.2} s CPU", mesh.count, thread_cpu() - cpu);
    assert_eq!(checked.map_err(|e| e.to_string()), Ok(brep::Solidity { bodies: 2001 }));
    let n = asks.load(std::sync::atomic::Ordering::Relaxed);
    for k in [n / 4, n / 2, 3 * n / 4, n - 1] {
        let seen = std::sync::atomic::AtomicUsize::new(0);
        let stop_at_k = || seen.fetch_add(1, std::sync::atomic::Ordering::Relaxed) >= k;
        let stopped = brep::check_watched(&mesh, &Watch::new(&stop_at_k, &quiet));
        assert!(matches!(stopped, Err(untessellator::watch::Error::Cancelled)), "stopped at ask {k} of {n}: {:?}", stopped.map(|s| s.bodies));
    }
    let (soup, surfaces) = by_planes(soup);
    let b = built(&soup, &surfaces).unwrap();
    assert_eq!((b.bodies, b.shells.len(), voids(&b)), (2001, 2002, vec![6]));
    let void = (0..b.shells.len()).find(|&s| b.shells[s].void).unwrap();
    let l = b.faces.iter().find(|f| f.loops.iter().flatten().any(|&(e, _)| b.vertices[b.edges[e].start] == [0.0; 3])).unwrap();
    assert_eq!(b.shells[void].body, l.body, "the cavity is the L's");
    valid(&b).unwrap();
    assert_volume(&b, 75.0 * 3.0 - 1.0 + 2000.0 * 1e-3, 1e-6);
}

/// The CPU time of brep::check on the L with `per` x `per` x 5 cubes, for each `per` in $CUBES_PER (comma-separated).
#[test]
#[ignore = "probe"]
fn probe_check_cpu_with_many_shells() {
    let Ok(list) = std::env::var("CUBES_PER") else { return };
    for per in list.split(',').filter_map(|p| p.parse::<i32>().ok()) {
        let mesh = l_with_cubes(per).mesh();
        let cpu = thread_cpu();
        let checked = brep::check(&mesh).map(|s| s.bodies);
        println!("{} cubes, {} facets: brep::check {:.2} s CPU, {checked:?}", per * per * 5, mesh.count, thread_cpu() - cpu);
    }
}

/// A cube of 3 x 3 x 3 cells, less the notch of cells (2, 2, k) down one edge and the cavity cell (1, 1, 1): the
/// cavity touches the notch along the edge x = y = 2 from z = 1 to 2, the material pinched there. Its shell faces
/// into it and joins the outer one through that edge (the facets round it paired across): one body, one shell, valid,
/// of volume 27 - 3 - 1; check counts one body.
#[test]
fn a_cavity_touching_the_outer_wall_along_an_edge_is_one_body() {
    let cells: Vec<[i32; 3]> = (0..3)
        .flat_map(|i| (0..3).flat_map(move |j| (0..3).map(move |k| [i, j, k])))
        .filter(|c| !(c[0] == 2 && c[1] == 2) && *c != [1, 1, 1])
        .collect();
    let soup = voxels(&cells);
    assert_eq!(brep::check(&soup.mesh()), Ok(brep::Solidity { bodies: 1 }));
    let (soup, surfaces) = by_planes(soup);
    let b = built(&soup, &surfaces).unwrap();
    assert_eq!((b.bodies, b.shells.len(), voids(&b)), (1, 1, vec![]));
    valid(&b).unwrap();
    assert_volume(&b, 23.0, 1e-9);
}

/// The planar face of `b` whose normal is along `n` with its origin at height `h` along it.
fn plane_face(b: &brep::Brep, n: V3, h: f64) -> usize {
    let on = |f: &&brep::Face| matches!(f.fit, Some(Surface::Plane { origin, normal }) if dot(normal, n) > 0.99 && (dot(origin, n) - h).abs() < 1e-6);
    let found: Vec<usize> = (0..b.faces.len()).filter(|&f| on(&&b.faces[f])).collect();
    assert_eq!(found.len(), 1, "one face on the plane {n:?} at {h}");
    found[0]
}

/// The vertices a loop passes, each as often as it passes it.
fn loop_vertices(b: &brep::Brep, lp: &[(usize, bool)]) -> Vec<usize> {
    lp.iter().map(|&(e, fw)| if fw { b.edges[e].start } else { b.edges[e].end }).collect()
}

/// The vertices of `b` at `p`.
fn vertices_at(b: &brep::Brep, p: V3) -> Vec<usize> {
    (0..b.vertices.len()).filter(|&v| norm(sub(b.vertices[v], p)) <= b.tolerance).collect()
}

/// A plate of 4 x 4 unit cells, two square through-holes in it meeting at one corner (the material pinched along the
/// line through it, two fans of facets round each end): that corner is two vertices on the top and on the bottom, one
/// per fan. The material is not joined there, so the holes are one opening: each face is bounded by its outline and
/// one simple loop round both holes, through both vertices at the corner.
#[test]
fn a_plate_with_two_holes_meeting_at_a_corner_has_simple_loops() {
    let cells: Vec<[i32; 3]> = (0..4).flat_map(|i| (0..4).map(move |j| [i, j, 0])).filter(|c| *c != [1, 1, 0] && *c != [2, 2, 0]).collect();
    let (soup, surfaces) = by_planes(voxels(&cells));
    let b = built(&soup, &surfaces).unwrap();
    assert_eq!((b.bodies, b.surface_faces(), b.facet_faces()), (1, 14, 0));
    valid(&b).unwrap();
    for (n, h) in [([0.0, 0.0, 1.0], 1.0), ([0.0, 0.0, -1.0], 0.0)] {
        let f = plane_face(&b, n, h);
        let corner = vertices_at(&b, [2.0, 2.0, h]);
        assert_eq!(corner.len(), 2, "the shared corner, one vertex per fan");
        let mut sizes: Vec<usize> = b.faces[f].loops.iter().map(Vec::len).collect();
        sizes.sort_unstable();
        assert_eq!(sizes, [4, 8], "the outline, and one loop round both holes");
        for lp in &b.faces[f].loops {
            let mut vs = loop_vertices(&b, lp);
            if lp.len() == 8 {
                assert!(corner.iter().all(|v| vs.contains(v)), "round both holes through both vertices at the corner");
            }
            vs.sort_unstable();
            assert!(vs.windows(2).all(|p| p[0] != p[1]), "a simple loop: {vs:?}");
        }
        assert!((face_area(&b, f).unwrap() - 14.0).abs() < 1e-9);
    }
    assert_volume(&b, 14.0, 1e-9);
}

/// A plate 4 x 4 x 2 with two blind pockets, each tapering from a unit square opening on the top to a floor 0.5 down
/// and 0.25 in from each side, the openings `cells` of the top's unit grid.
fn pocketed_plate(cells: [[i32; 2]; 2]) -> Soup {
    let mut soup = Soup::default();
    let (w, h, depth, inset) = (4, 2.0, 0.5, 0.25);
    let g = |x: i32, y: i32| [f64::from(x), f64::from(y), h];
    // the top: every cell of the grid but the openings
    for x in 0..w {
        for y in 0..w {
            if !cells.contains(&[x, y]) {
                soup.tri([g(x, y), g(x + 1, y), g(x + 1, y + 1)], 0);
                soup.tri([g(x, y), g(x + 1, y + 1), g(x, y + 1)], 0);
            }
        }
    }
    // each pocket: four sloping walls and a floor, facing into it
    for [x, y] in cells {
        let top = [g(x, y), g(x + 1, y), g(x + 1, y + 1), g(x, y + 1)];
        let (lo, hi) = (inset, 1.0 - inset);
        let floor = [[lo, lo], [hi, lo], [hi, hi], [lo, hi]].map(|[u, v]| [f64::from(x) + u, f64::from(y) + v, h - depth]);
        for k in 0..4 {
            let j = (k + 1) % 4;
            soup.tri([top[k], top[j], floor[j]], 0);
            soup.tri([top[k], floor[j], floor[k]], 0);
        }
        soup.tri([floor[0], floor[1], floor[2]], 0);
        soup.tri([floor[0], floor[2], floor[3]], 0);
    }
    // the sides, each a fan from its bottom corner under the top's grid points, and the bottom
    let wf = f64::from(w);
    for side in 0..4 {
        // along the side from corner a to corner b at the top, outward
        let (a, b): ([f64; 2], [f64; 2]) = [([0.0, 0.0], [wf, 0.0]), ([wf, 0.0], [wf, wf]), ([wf, wf], [0.0, wf]), ([0.0, wf], [0.0, 0.0])][side];
        let at = |t: f64| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
        let base = [a[0], a[1], 0.0];
        soup.tri([base, [b[0], b[1], 0.0], [b[0], b[1], h]], 0);
        for k in (0..w).rev() {
            let (p, q) = (at(f64::from(k + 1) / wf), at(f64::from(k) / wf));
            soup.tri([base, [p[0], p[1], h], [q[0], q[1], h]], 0);
        }
    }
    soup.tri([[0.0, 0.0, 0.0], [wf, wf, 0.0], [wf, 0.0, 0.0]], 0);
    soup.tri([[0.0, 0.0, 0.0], [0.0, wf, 0.0], [wf, wf, 0.0]], 0);
    soup.outward()
}

/// A plate with two tapered blind pockets whose openings meet at one corner of the top (the walls part below it, so
/// the facets round that vertex are one fan, the top face in it twice): the top is bounded by its outline and one
/// loop round both openings that passes that corner twice; the solid valid, of volume 32 less the two pockets.
#[test]
fn a_plate_with_two_pockets_meeting_at_a_corner_has_one_loop_round_both() {
    let soup = pocketed_plate([[1, 1], [2, 2]]);
    assert_eq!(brep::check(&soup.mesh()), Ok(brep::Solidity { bodies: 1 }));
    let (soup, surfaces) = by_planes(soup);
    let b = built(&soup, &surfaces).unwrap();
    assert_eq!((b.bodies, b.surface_faces(), b.facet_faces()), (1, 16, 0));
    valid(&b).unwrap();
    let top = plane_face(&b, [0.0, 0.0, 1.0], 2.0);
    let corner = vertices_at(&b, [2.0, 2.0, 2.0]);
    assert_eq!(corner.len(), 1, "the shared corner, one fan, one vertex");
    let mut twice = Vec::new();
    for lp in &b.faces[top].loops {
        let vs = loop_vertices(&b, lp);
        twice.push(vs.iter().filter(|&&v| v == corner[0]).count());
    }
    twice.sort_unstable();
    assert_eq!(twice, [0, 2], "the outline, and one loop round both openings passing their shared corner twice");
    assert!((face_area(&b, top).unwrap() - 14.0).abs() < 1e-9);
    for (x, y) in [(1.0, 1.0), (2.0, 2.0)] {
        let floor = (0..b.faces.len())
            .find(|&f| {
                matches!(b.faces[f].fit, Some(Surface::Plane { origin, normal }) if normal[2] > 0.99 && (origin[2] - 1.5).abs() < 1e-6 && {
                    let o = b.vertices[b.edges[b.faces[f].loops[0][0].0].start];
                    o[0] > x && o[0] < x + 1.0 && o[1] > y && o[1] < y + 1.0
                })
            })
            .unwrap();
        assert!((face_area(&b, floor).unwrap() - 0.25).abs() < 1e-9, "a pocket's floor, 0.5 x 0.5");
    }
    let frustum = 0.5 / 3.0 * (1.0 + 0.25 + 0.5);
    assert_volume(&b, 32.0 - 2.0 * frustum, 1e-9);
}

/// A solid turned inside out loop by loop (every loop run backwards, each edge still used once each way, so only
/// the loops' way round tells): valid finds its faces' loops the wrong way round, on its planes and its cylinder.
#[test]
fn valid_finds_loops_run_the_wrong_way_round() {
    for name in ["ball-seat", "countersunk-plate"] {
        let (mesh, painted) = painted(name);
        let mut b = brep::build(&mesh, &painted).unwrap();
        valid(&b).unwrap();
        for f in &mut b.faces {
            for lp in &mut f.loops {
                lp.reverse();
                for x in lp.iter_mut() {
                    x.1 = !x.1;
                }
            }
        }
        let err = valid(&b).expect_err(name);
        assert!(err.contains("the wrong way round"), "{name}: {err}");
    }
}

/// A face that is the whole of its closed surface, as `whole` says it is: one body of one face with no loop, no edge
/// and no vertex, valid; in STEP bounded all the same (`bound`: what bounds it there), and read back one closed body
/// of one face enclosing `volume`.
fn assert_whole(b: &brep::Brep, name: &str, bound: &str, volume: f64) {
    assert_eq!((b.bodies, b.faces.len(), b.surface_faces(), b.edges.len(), b.vertices.len()), (1, 1, 1, 0, 0), "{name}");
    assert!(b.faces[0].loops.is_empty(), "{name}: the whole surface, no loop");
    valid(b).unwrap();
    let text = step::write(b, name);
    assert!(text.contains(bound), "{name}: bounded by {bound}");
    let v = measured(&text, name, 1);
    assert!((v - volume).abs() <= 1e-12 * volume, "{name}: volume {v}, the surface's {volume}");
}

/// A whole sphere painted as one group is one face, the whole sphere: in STEP bounded by a vertex loop at its pole.
#[test]
fn a_whole_sphere_is_one_valid_face() {
    let (r, m) = (10.0, 12);
    let profile: Vec<(f64, f64)> = (0..=m)
        .map(|j| {
            let a = -std::f64::consts::FRAC_PI_2 + std::f64::consts::PI * j as f64 / m as f64;
            if j == 0 || j == m { (0.0, r * a.sin()) } else { (r * a.cos(), r * a.sin()) }
        })
        .collect();
    let soup = revolve(&profile, 24, false, &|_, _| 0);
    let b = built(&soup, &[Some(Surface::Sphere { center: [0.0; 3], radius: r })]).unwrap();
    assert_whole(&b, "sphere", "VERTEX_LOOP(", 4.0 / 3.0 * std::f64::consts::PI * r.powi(3));
}

/// An eighth of a ball turned by a hair, so that one of its corners lies beside the pole of its sphere, 2e-5 mm past it:
/// on neither side of it for a reader, which takes the face for another (loop-on-pole). Its sphere is written turned
/// clear of its corners: valid, its four faces kept, of an eighth of the ball's volume.
#[test]
fn a_ball_corner_beside_its_spheres_pole_is_written_on_a_sphere_turned_from_it() {
    let (r, n, hair) = (10.0, 12, 2e-6);
    let turned = |p: V3| normalize(add(p, scale(cross([0.6, -0.8, 0.0], p), hair)));
    let at = |i: usize, j: usize| scale(turned(normalize([i, j, n - i - j].map(|k| k as f64))), r);
    let mut soup = Soup::default();
    for (i, j) in (0..n).flat_map(|i| (0..n - i).map(move |j| (i, j))) {
        soup.tri([at(i, j), at(i + 1, j), at(i, j + 1)], 0);
        if i + j + 1 < n {
            soup.tri([at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)], 0);
        }
    }
    let o = [0.0; 3];
    for i in 0..n {
        soup.tri([o, at(i + 1, 0), at(i, 0)], 1);
        soup.tri([o, at(0, i), at(0, i + 1)], 2);
        soup.tri([o, at(n - i - 1, i + 1), at(n - i, i)], 3);
    }
    let side = |k: usize| Some(Surface::Plane { origin: o, normal: turned([0, 1, 2].map(|i| if i == k { -1.0 } else { 0.0 })) });
    let b = built(&soup, &[Some(Surface::Sphere { center: o, radius: r }), side(1), side(0), side(2)]).unwrap();
    assert_eq!((b.faces.len(), b.facet_faces()), (4, 0));
    assert!(b.vertices.iter().any(|p| (1e-5..b.tolerance).contains(&norm(sub(*p, [0.0, 0.0, r])))), "a corner beside the pole");
    assert_eq!(failing(&b), std::collections::BTreeMap::new());
    let (v, whole) = (measured(&step::write(&b, "ball"), "ball", 4), std::f64::consts::PI * r.powi(3) / 6.0);
    assert!((v - whole).abs() <= 1e-9 * whole, "volume {v}, an eighth of the ball's {whole}");
}

/// A whole torus painted as one group is one face, the whole torus: in STEP bounded by its two seams.
#[test]
fn a_whole_torus_is_one_valid_face() {
    let (major, minor, m) = (10.0, 3.0, 12);
    let profile: Vec<(f64, f64)> = (0..m)
        .map(|j| {
            let a = std::f64::consts::TAU * j as f64 / m as f64;
            (major + minor * a.cos(), minor * a.sin())
        })
        .collect();
    let soup = revolve(&profile, 24, true, &|_, _| 0);
    let b = built(&soup, &[Some(Surface::Torus { axis: [0.0, 0.0, 1.0], center: [0.0; 3], major, minor })]).unwrap();
    assert_whole(&b, "torus", "TOROIDAL_SURFACE(", 2.0 * std::f64::consts::PI.powi(2) * major * minor * minor);
}

/// Two unit cubes face to face, both touching faces meshed the same way or with their diagonals crossed, and two
/// touching at one corner only: two bodies of six faces each, valid, of volume 2, with a vertex of each body at
/// every point they share.
#[test]
fn cubes_touching_face_to_face_or_at_a_corner_are_two_valid_bodies() {
    let cases: Vec<(&str, Soup)> = vec![
        ("face to face", {
            let mut s = cube_soup([0.0; 3], 1.0, 0, &[]);
            s.extend(&cube_soup([1.0, 0.0, 0.0], 1.0, 0, &[]));
            s
        }),
        ("face to face, diagonals crossed", {
            let mut s = cube_soup([0.0; 3], 1.0, 0, &[]);
            s.extend(&cube_soup([1.0, 0.0, 0.0], 1.0, 0, &[4]));
            s
        }),
        ("at a corner", {
            let mut s = cube_soup([0.0; 3], 1.0, 0, &[]);
            s.extend(&cube_soup([1.0; 3], 1.0, 0, &[]));
            s
        }),
    ];
    for (name, soup) in cases {
        let (soup, surfaces) = by_planes(soup);
        let b = built(&soup, &surfaces).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!((b.bodies, b.surface_faces(), b.facet_faces()), (2, 12, 0), "{name}");
        valid(&b).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_volume(&b, 2.0, 1e-9);
        assert_eq!(vertices_at(&b, [1.0; 3]).len(), 2, "{name}: the corner both touch at, a vertex of each");
    }
}

/// Bodies that share edges come apart where a stretch of skin between shared edges would be turned the wrong way on its
/// own (the middle of a square tube's hole, a plug in each end of it and a collar round the tube, so that no other
/// stretch is all round it), and where the angles round an edge do not tell which facets belong together, by the
/// shells their other edges make: a cube and the same one turned by half a right angle about an edge they share, each
/// through the other; the corner of a cube cut off as a tetrahedron and laid back in the whole cube, three edges both
/// theirs; and a cube face to face with one whose side is meshed a little outward at its middle, so the two sides pass
/// through each other by more than the tolerance. Each body is told its own facets, and built, of its own volume.
#[test]
fn bodies_sharing_edges_come_apart_by_their_shells() {
    let cells = |n: [i32; 3], keep: &dyn Fn([i32; 3]) -> bool| {
        let all = (0..n[0] * n[1] * n[2]).map(|i| [i % n[0], i / n[0] % n[1], i / n[0] / n[1]]);
        voxels(&all.filter(|c| keep(*c)).collect::<Vec<_>>())
    };
    let inside = |c: [i32; 3], r: i32| (c[0] - 2).abs() <= r && (c[1] - 2).abs() <= r;
    let tube = cells([5, 5, 4], &|c| inside(c, 1) && !inside(c, 0));
    let collar = cells([5, 5, 2], &|c| !inside(c, 1) && c[2] == 1);
    let cube = || cube_soup([0.0; 3], 1.0, 0, &[]);
    let moved = |to: &dyn Fn(V3) -> V3| {
        let (cube, mut s) = (cube(), Soup::default());
        (0..cube.count()).for_each(|t| s.tri([0, 1, 2].map(|k| to(cube.corner(t, k))), 0));
        s
    };
    let h = 0.5f64.sqrt();
    let mut corner = Soup::default();
    let [o, x, y, z] = [[0; 3], [1, 0, 0], [0, 1, 0], [0, 0, 1]].map(v3);
    for t in [[o, y, x], [o, x, z], [o, z, y], [x, y, z]] {
        corner.tri(t, 0);
    }
    // the side x = 1 (the last of QUADS) as four facets round its middle, that 1e-3 out of it
    let mut bent = Soup::default();
    (0..10).for_each(|t| bent.tri([0, 1, 2].map(|k| cube().corner(t, k)), 0));
    let side = QUADS[5].map(v3);
    (0..4).for_each(|k| bent.tri([side[k], side[(k + 1) % 4], [1.001, 0.5, 0.5]], 0));
    let plug = |z: f64| cube_soup([2.0, 2.0, z], 1.0, 0, &[]);
    let cases = [
        ("a plugged tube in a collar", vec![tube, plug(0.0), plug(3.0), collar], 32.0 + 2.0 + 16.0),
        ("turned about an edge", vec![cube(), moved(&|p| [h * (p[0] - p[1]), h * (p[0] + p[1]), p[2]])], 2.0),
        ("a corner in the whole", vec![cube(), corner], 1.0 + 1.0 / 6.0),
        ("a side bent outward", vec![bent, moved(&|p| add(p, [1.0, 0.0, 0.0]))], 2.0 + 1e-3 / 3.0),
    ];
    for (name, bodies, volume) in cases {
        let (mut soup, mut of) = (Soup::default(), Vec::new());
        for (i, b) in bodies.iter().enumerate() {
            soup.extend(b);
            of.extend(vec![i; b.count()]);
        }
        let told = brep::bodies(&soup.mesh());
        assert_eq!((told.count, &told.refused), (bodies.len(), &None), "{name}");
        assert_eq!(told.of, of, "{name}");
        let (soup, surfaces) = by_planes(soup);
        let b = built(&soup, &surfaces).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(b.bodies, bodies.len(), "{name}");
        assert_volume(&b, volume, 1e-9);
    }
}

/// Two cubes with a side in common stay two where that side is meshed with slivers lower than the tolerance at each of
/// their edges. The facets beside such a sliver count as at one angle with it, though not with each other: along the rim
/// the sliver's two sides were paired as a body of no volume, and the mesh refused. So with one there, with one amid the
/// side, and with two there that each cube has split its own way, whichever facets come first.
#[test]
fn slivers_in_a_side_two_bodies_have_in_common_are_each_bodys_own() {
    // a cube's other five sides: those of QUADS but its last, x = 1, and the same over there
    let open = |there: bool| {
        let (cube, mut s) = (cube_soup([0.0; 3], 1.0, 0, &[]), Soup::default());
        for t in 0..10 {
            let [a, b, c] = [0, 1, 2].map(|k| cube.corner(t, k));
            let over = |p: V3| [2.0 - p[0], p[1], p[2]];
            s.tri(if there { [over(a), over(c), over(b)] } else { [a, b, c] }, 0);
        }
        s
    };
    // the side by its corners 0 to 3 and the slivers' `low`
    let side = |low: &[[f64; 2]], facets: &[[usize; 3]]| {
        let (mut s, at) = (Soup::default(), [&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], low].concat());
        facets.iter().for_each(|t| s.tri(t.map(|i| [1.0, at[i][0], at[i][1]]), 0));
        s
    };
    // half a turn of it lower than the tolerance (1e-5 of the diagonal), and no lower than the cell corners are welded in
    // (1e-6 of it)
    let h = 3.8e-6;
    let rim = side(&[[0.5, h]], &[[0, 1, 4], [1, 2, 4], [2, 3, 4], [3, 0, 4]]);
    let amid =
        side(&[[0.3, 0.5], [0.7, 0.5], [0.5, 0.5 + h]], &[[4, 5, 6], [0, 1, 5], [0, 5, 4], [1, 2, 5], [5, 2, 6], [2, 3, 6], [6, 3, 4], [3, 0, 4]]);
    let split = |low: [[usize; 3]; 2]| {
        let round = [[0, 1, 5], [0, 5, 4], [1, 2, 6], [1, 6, 5], [2, 3, 7], [2, 7, 6], [3, 0, 4], [3, 4, 7]];
        side(&[[0.3, 0.5], [0.7, 0.5], [0.7, 0.5 + h], [0.3, 0.5 + h]], &[&low[..], &round].concat())
    };
    for (name, a, b) in [
        ("along the rim", rim.clone(), rim),
        ("amid the side", amid.clone(), amid),
        ("split two ways", split([[4, 5, 6], [4, 6, 7]]), split([[4, 5, 7], [5, 6, 7]])),
    ] {
        let (sides, others) = ([(a, 0), (b.flipped(), 1)], [(open(false), 0), (open(true), 1)]);
        for first in [true, false] {
            let name = format!("{name}, the side first {first}");
            let (mut soup, mut of) = (Soup::default(), Vec::new());
            for (part, body) in if first { sides.iter().chain(&others) } else { others.iter().chain(&sides) } {
                soup.extend(part);
                of.extend(vec![*body; part.count()]);
            }
            let told = brep::bodies(&soup.mesh());
            assert_eq!((told.count, told.refused, told.of), (2, None, of), "{name}");
            assert_eq!(brep::check(&soup.mesh()), Ok(brep::Solidity { bodies: 2 }), "{name}");
        }
    }
}

/// A closed body that shares an edge with another and reaches out of it through the far side stays a body of its own
/// whichever way round either is given: inside out, its facets follow the other's round that edge as a cavity's would,
/// and the two were paired as one shell that crosses itself. So were an L and a wedge in its inner corner, too wide for
/// it. Wholly inside, the one given inside out is a cavity of the other, and one skin with it.
#[test]
fn a_body_reaching_out_of_another_at_their_edge_is_its_own() {
    let tetrahedron = |p: V3, q: V3| {
        let (mut s, [a, b]) = (Soup::default(), [[0.0, 0.0, 0.0], [0.0, 0.0, 2.0]]);
        [[a, p, b], [a, b, q], [a, q, p], [b, p, q]].into_iter().for_each(|t| s.tri(t, 0));
        s
    };
    // a prism of height 2, its ends fans round the corner on the z axis, its first
    let prism = |section: &[[f64; 2]]| {
        let (n, mut s) = (section.len(), Soup::default());
        let at = |i: usize, z: f64| [section[i % n][0], section[i % n][1], z];
        for i in 0..n {
            s.tri([at(i, 0.0), at(i + 1, 0.0), at(i + 1, 2.0)], 0);
            s.tri([at(i, 0.0), at(i + 1, 2.0), at(i, 2.0)], 0);
        }
        for i in 1..n - 1 {
            s.tri([at(0, 2.0), at(i, 2.0), at(i + 1, 2.0)], 0);
            s.tri([at(0, 0.0), at(i + 1, 0.0), at(i, 0.0)], 0);
        }
        s
    };
    let boxed = cube_soup([0.0; 3], 2.0, 0, &[]);
    let l = prism(&[[0.0, 0.0], [0.0, 1.0], [-1.0, 1.0], [-1.0, -1.0], [1.0, -1.0], [1.0, 0.0]]);
    let wedge = prism(&[[0.0, 0.0], [1.4, -0.5], [1.5, 1.5], [-0.5, 1.4]]);
    let (out, inside) = (tetrahedron([2.5, 1.0, 1.0], [1.7, 1.4, 1.0]), tetrahedron([0.5, 0.1, 1.0], [0.1, 0.42, 1.0]));
    for (name, a, b, [va, vb], cavity) in [
        ("through the far side", &boxed, &out, [8.0, 0.6], false),
        ("inside", &boxed, &inside, [8.0, 0.2 / 3.0], true),
        ("in a notch", &l, &wedge, [6.0, 5.7], false),
    ] {
        for turned in [[false, false], [false, true], [true, false], [true, true]] {
            let name = format!("{name}, inside out {turned:?}");
            let [a, b] = [a, b].map(Clone::clone);
            let (a, b) = (if turned[0] { a.flipped() } else { a }, if turned[1] { b.flipped() } else { b });
            let (mut soup, mut of) = (a.clone(), vec![0; a.count()]);
            soup.extend(&b);
            // (given one way and the other, the one inside is the other's cavity)
            let one = cavity && turned[0] != turned[1];
            of.extend(vec![usize::from(!one); b.count()]);
            let told = brep::bodies(&soup.mesh());
            assert_eq!((told.count, told.refused, told.of), (if one { 1 } else { 2 }, None, of), "{name}");
            let (soup, surfaces) = by_planes(soup);
            let solid = built(&soup, &surfaces).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(solid.bodies, told.count, "{name}");
            assert_volume(&solid, if one { va - vb } else { va + vb }, 1e-9);
        }
    }
}

/// A body given twice, the second a rounding off the first so that no facet repeats another bit for bit, is no two
/// bodies in one place: refused, the facets on others counted. So it is moved along any axis, or so far that half its
/// corners are not welded to the first's; given inside out; three times; and beside another body.
#[test]
fn a_body_given_twice_a_rounding_apart_is_refused() {
    let cube = |by: V3| cube_soup(by, 1.0, 0, &[]);
    let (x, diagonal) = ([1e-9, 0.0, 0.0], [1e-9; 3]);
    let cases = [
        ("along x", vec![cube(x)], 12),
        ("along y", vec![cube([0.0, 1e-9, 0.0])], 12),
        ("along z", vec![cube([0.0, 0.0, 1e-9])], 12),
        ("along the diagonal", vec![cube(diagonal)], 12),
        ("half welded", vec![cube([6e-7, 0.0, 0.0])], 2),
        ("inside out", vec![cube(x).flipped()], 12),
        ("three times", vec![cube(x), cube(diagonal)], 24),
        ("beside another", vec![cube([3.0, 0.0, 0.0]), cube(x)], 12),
    ];
    for (name, others, on) in cases {
        let mut soup = cube([0.0; 3]);
        others.iter().for_each(|o| soup.extend(o));
        let refused = brep::check(&soup.mesh()).expect_err(name);
        assert!(refused.contains("two bodies have facets in one place"), "{name}: {refused}");
        assert!(refused.contains(&format!(" {on} facets lying on another")), "{name}: {refused}");
    }
    // bit for bit it is left out
    let mut twice = cube([0.0; 3]);
    twice.extend(&cube([0.0; 3]));
    assert_eq!((twice.mesh().repeated, brep::check(&twice.mesh())), (12, Ok(brep::Solidity { bodies: 1 })));
}

/// Two double pyramids on one triangle share its three edges, and no edge joins a skin of either to the other of its
/// own: only the order round an edge can tell whose each is. Laid on each other and meshed a little through, they are
/// told apart, each its own facets; but one inside the other and the two through each other are one mesh, the same four
/// skins one over the other, so that is refused, and not paired one way or the other.
#[test]
fn bodies_sharing_all_their_edges_are_told_apart_or_refused() {
    let lens = |top: f64, under: f64| {
        let mut s = Soup::default();
        let round = [0.0f64, 2.0, 4.0].map(|k| (k * std::f64::consts::FRAC_PI_3).sin_cos()).map(|(y, x)| [x, y, 0.0]);
        for k in 0..3 {
            let (a, b) = (round[k], round[(k + 1) % 3]);
            s.tri([a, b, [0.0, 0.0, top]], 0);
            s.tri([b, a, [0.0, 0.0, under]], 0);
        }
        s
    };
    let both = |a: Soup, b: &Soup| {
        let mut soup = a;
        soup.extend(b);
        soup
    };
    let laid = both(lens(0.6, 0.0), &lens(0.002, -0.6));
    let told = brep::bodies(&laid.mesh());
    assert_eq!((told.count, told.refused), (2, None));
    assert_eq!(told.of, [[0; 6], [1; 6]].concat());
    for (name, soup) in [("inside", both(lens(0.6, -0.6), &lens(0.3, -0.3))), ("through", both(lens(0.6, -0.3), &lens(0.3, -0.6)))] {
        let refused = brep::check(&soup.mesh()).expect_err(name);
        assert!(refused.contains("3 edges where bodies overlap"), "{name}: {refused}");
    }
}

/// The facets `quads` (each four corners, in turn) are, two each.
fn quads(quads: &[[V3; 4]]) -> Soup {
    let mut soup = Soup::default();
    for &[a, b, c, d] in quads {
        soup.tri([a, b, c], 0);
        soup.tri([a, c, d], 0);
    }
    soup
}

/// The solid's STEP read back: each solid's volume and each open sheet's area, closed the one and open the other.
fn solids_and_sheets(b: &brep::Brep) -> (Vec<f64>, Vec<f64>) {
    let ms = step::measure(&step::read(&step::write(b, "sheets")).unwrap());
    let (sheets, solids): (Vec<_>, Vec<_>) = ms.bodies.iter().partition(|m| m.sheet);
    assert!(solids.iter().all(|m| m.closed) && sheets.iter().all(|m| !m.closed), "{}", ms.summary());
    (solids.iter().map(|m| *m.volume.as_ref().unwrap()).collect(), sheets.iter().map(|m| *m.area.as_ref().unwrap()).collect())
}

/// An open sheet beside closed bodies is a shell of its own, open, told by a warning, and the bodies are as they are
/// without it: a plate beside a cube; one standing on an edge of the cube's top, where three facets meet; one lying on
/// its top, turned over, and one reaching past it; one across the tops of two cubes, turned over as well. The same of
/// bodies built apart, and of `reconstruct`, a sheet a part as a body is.
#[test]
fn an_open_sheet_beside_solids_is_a_shell_of_its_own() {
    let cube = || cube_soup([0.0; 3], 1.0, 0, &[]);
    let two = || {
        let mut two = cube();
        two.extend(&cube_soup([2.0, 0.0, 0.0], 1.0, 0, &[]));
        two
    };
    // a plate from x0 to x1 over y 0 to 1 at height z
    let plate = |x0: f64, x1: f64, z: f64| [[x0, 0.0, z], [x1, 0.0, z], [x1, 1.0, z], [x0, 1.0, z]];
    let cases = [
        ("beside", cube(), quads(&[plate(0.0, 2.0, 3.0)]), 2.0),
        ("standing", cube(), quads(&[[[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 0.0, 3.0], [0.0, 0.0, 3.0]]]), 2.0),
        ("on its top, turned over", cube(), quads(&[plate(0.0, 1.0, 1.0)]).flipped(), 1.0),
        ("past its top, turned over", cube(), quads(&[plate(0.0, 1.0, 1.0), plate(1.0, 3.0, 1.0)]).flipped(), 3.0),
        ("across two, turned over", two(), quads(&[plate(0.0, 1.0, 1.0), plate(1.0, 2.0, 1.0), plate(2.0, 3.0, 1.0)]).flipped(), 3.0),
    ];
    for (name, solids, sheet, area) in cases {
        let count = solids.count() / 12;
        let mut soup = solids;
        soup.extend(&sheet);
        let notes = std::sync::Mutex::new(Vec::new());
        let note = |p: untessellator::watch::Progress| {
            if let untessellator::watch::Progress::Note(n) = p {
                notes.lock().unwrap().push(n.to_string());
            }
        };
        let told = brep::bodies_watched(&soup.mesh(), &Watch::new(&|| false, &note)).unwrap();
        assert_eq!((told.count, told.sheets, &told.refused), (count + 1, 1, &None), "{name}");
        assert_eq!(soup.mesh().repeated, 0, "{name}");
        assert_eq!(told.of.iter().filter(|&&b| b == count).count(), sheet.count(), "{name}");
        let warned = notes.into_inner().unwrap();
        let says = format!("warning: body {} is an open sheet, no solid: {} facets of {area:.3} mm2", count + 1, sheet.count());
        assert!(warned.iter().any(|n| n.starts_with(&says)), "{name}: {warned:?}");
        // a solid is counted one, a sheet none
        assert_eq!(brep::check(&soup.mesh()), Ok(brep::Solidity { bodies: count }), "{name}");

        // painted whole, a plane a group, whichever body's facets lie on it; and body by body
        let (flat, planes) = by_planes(soup.clone());
        let (mut labelled, mut surfaces) = (soup.clone(), Vec::new());
        for body in 0..told.count {
            let mine: Vec<usize> = (0..soup.count()).filter(|&t| told.of[t] == body).collect();
            let mut part = Soup::default();
            mine.iter().for_each(|&t| part.tri([0, 1, 2].map(|k| soup.corner(t, k)), 0));
            let (part, own) = by_planes(part);
            mine.iter().zip(&part.labels).for_each(|(&t, l)| labelled.labels[t] = surfaces.len() + l);
            surfaces.extend(own);
        }
        for (way, b) in [("whole", built(&flat, &planes)), ("apart", built_apart(&labelled, &surfaces))] {
            let b = b.unwrap_or_else(|e| panic!("{name}, {way}: {e}"));
            assert_eq!((b.bodies, b.sheets(), b.facet_faces(), b.demoted), (count + 1, 1, 0, 0), "{name}, {way}");
            assert_eq!(b.faces.len(), 6 * count + 1, "{name}, {way}");
            assert_eq!(b.facet_face.iter().filter(|&&f| b.shells[b.faces[f].shell].open.is_some()).count(), sheet.count(), "{name}, {way}");
            assert!((b.mesh_volume - count as f64).abs() < 1e-9, "{name}, {way}: {}", b.mesh_volume);
            let (volumes, areas) = solids_and_sheets(&b);
            assert!(volumes.len() == count && volumes.iter().all(|v| (v - 1.0).abs() < 1e-9), "{name}, {way}: {volumes:?}");
            assert!(areas.len() == 1 && (areas[0] - area).abs() < 1e-9, "{name}, {way}: {areas:?}");
        }

        let points: Vec<V3> = (0..soup.count() * 3).map(|c| soup.corner(c / 3, c % 3)).collect();
        let tris: Vec<[u32; 3]> = (0..soup.count() as u32).map(|t| [3 * t, 3 * t + 1, 3 * t + 2]).collect();
        let parts = untessellator::reconstruct(&points, &tris, 1e-4).unwrap();
        let sheets: Vec<usize> = parts.iter().map(|p| p.brep.sheets()).collect();
        assert_eq!(sheets, [vec![0; count], vec![1]].concat(), "{name}");
    }
}

/// Two closed bodies with a facet in common are no body and a sheet: the facet is there once, so one of them has a hole,
/// but the hole is not the file's. Nor is a sheet that lost a facet to the body it lies on told as whole.
#[test]
fn a_hole_a_repeated_facet_left_is_no_sheets() {
    let cube = || cube_soup([0.0; 3], 1.0, 0, &[]);
    // one that stands in the other on the whole of its floor
    let mut tall = cube();
    tall.p.as_chunks_mut::<3>().0.iter_mut().filter(|p| p[2] > 0.5).for_each(|p| p[2] = 2.0);
    let top = [[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 1.0, 1.0], [0.0, 1.0, 1.0]];
    let past = [[1.0, 0.0, 1.0], [3.0, 0.0, 1.0], [3.0, 1.0, 1.0], [1.0, 1.0, 1.0]];
    for (name, other) in [("one in the other", tall), ("a sheet on a body", quads(&[top, past]))] {
        let mut soup = cube();
        soup.extend(&other);
        let mesh = soup.mesh();
        assert_eq!((mesh.repeated, brep::bodies(&mesh).sheets), (2, 0), "{name}");
        assert!(brep::check(&mesh).is_err(), "{name}");
    }
    // a body given twice leaves no hole: the sheet beside it is the file's
    let mut soup = cube();
    soup.extend(&cube());
    soup.extend(&quads(&[past]));
    assert_eq!((soup.mesh().repeated, brep::bodies(&soup.mesh()).sheets), (12, 1));
}

/// A mesh is no solid where nothing of it is closed, as before, whatever lies on it: a cube with a hole, alone and with
/// a plate on its top. Beside a whole cube the one with the hole is an open sheet, never closed and never counted.
#[test]
fn a_body_with_a_hole_is_never_a_solid() {
    let hole = |o: V3| {
        let mut soup = cube_soup(o, 1.0, 0, &[]);
        soup.p.truncate(9 * 11);
        soup.labels.truncate(11);
        soup
    };
    let alone = hole([0.0; 3]);
    assert!(brep::check(&alone.mesh()).unwrap_err().contains("3 open edges (one facet)"));
    let mut on = alone.clone();
    on.extend(&quads(&[[[0.0, 0.0, 1.0], [0.0, 1.0, 1.0], [1.0, 1.0, 1.0], [1.0, 0.0, 1.0]]]));
    assert!(brep::check(&on.mesh()).is_err());
    let mut beside = cube_soup([3.0, 0.0, 0.0], 1.0, 0, &[]);
    beside.extend(&alone);
    let told = brep::bodies(&beside.mesh());
    assert_eq!((told.count, told.sheets, &told.refused), (2, 1, &None));
    assert_eq!(brep::check(&beside.mesh()), Ok(brep::Solidity { bodies: 1 }));
    let (beside, surfaces) = by_planes(beside);
    let b = built(&beside, &surfaces).unwrap();
    assert_eq!((b.sheets(), b.facet_faces()), (1, 0));
    assert!((b.mesh_volume - 1.0).abs() < 1e-9, "{}", b.mesh_volume);
}

/// A facet wound the wrong way leaves no border: beside a closed body its own, or the sheet it is of, is refused as it
/// is alone, and is not taken for two open sheets, that facet and the rest.
#[test]
fn a_facet_wound_the_wrong_way_makes_no_sheets() {
    let plate = quads(&[[[20.0, 0.0, 0.0], [25.0, 0.0, 0.0], [25.0, 5.0, 0.0], [20.0, 5.0, 0.0]]]);
    for (name, mut wrong, same_way) in [("a cube", cube_soup([20.0, 0.0, 0.0], 10.0, 0, &[]), 3), ("a plate", plate, 1)] {
        (0..3).for_each(|k| wrong.p.swap(3 + k, 6 + k));
        let mut beside = cube_soup([0.0; 3], 10.0, 0, &[]);
        beside.extend(&wrong);
        for (where_, soup) in [("alone", &wrong), ("beside a cube", &beside)] {
            let told = brep::bodies(&soup.mesh());
            let says = format!("{same_way} edges two facets run the same way");
            assert!(told.sheets == 0 && told.refused.as_ref().is_some_and(|why| why.contains(&says)), "{name}, {where_}: {:?}", told.refused);
        }
    }
}

/// A sheet is told to be one in the whole mesh's weld, and its own mesh is welded finer, by its own size. Where its facets
/// lie a little apart, between the two, it comes apart there: a plate in two, or along a slit from its border to its
/// middle. Built apart that is refused, and the mesh is built whole, with the one sheet that was told, its border the
/// plate's four sides.
#[test]
fn a_sheet_that_comes_apart_by_its_own_size_is_built_with_the_whole() {
    let at = |x: f64, y: f64| [2000.0 + x, y, 0.0];
    let (a, b, c, d, middle) = (at(0.0, 0.0), at(5.0, 0.0), at(5.0, 5.0), at(0.0, 5.0), at(2.5, 2.5));
    let off = 1e-4;
    let (a_off, c_off) = (at(0.0, off), at(5.0 - off, 5.0));
    let in_two = vec![[a, b, c], [a_off, c_off, d]];
    let slit = vec![[a, b, middle], [b, c, middle], [c, d, middle], [d, a_off, middle]];
    for (name, plate) in [("in two", in_two), ("a slit", slit)] {
        let mut soup = cube_soup([0.0; 3], 1000.0, 0, &[]);
        plate.iter().for_each(|&t| soup.tri(t, 0));
        let told = brep::bodies(&soup.mesh());
        assert_eq!((told.count, told.sheets, &told.refused), (2, 1, &None), "{name}");
        let (soup, surfaces) = by_planes(soup);
        let refused = built_apart(&soup, &surfaces).err().unwrap_or_else(|| panic!("{name}: built apart"));
        assert!(refused.contains("body 2: the open sheet comes apart"), "{name}: {refused}");
        let points: Vec<V3> = (0..soup.count() * 3).map(|c| soup.corner(c / 3, c % 3)).collect();
        let tris: Vec<[u32; 3]> = (0..soup.count() as u32).map(|t| [3 * t, 3 * t + 1, 3 * t + 2]).collect();
        let parts = untessellator::reconstruct(&points, &tris, 1e-3).unwrap();
        let sheets: Vec<Option<usize>> = parts.iter().map(|p| p.brep.shells[0].open.map(|s| s.sides)).collect();
        assert_eq!(sheets, [None, Some(4)], "{name}");
    }
}

/// Quads from each pair of points to the next.
fn ribbon(pairs: &[[V3; 2]]) -> Soup {
    quads(&pairs.windows(2).map(|w| [w[0][0], w[1][0], w[1][1], w[0][1]]).collect::<Vec<_>>())
}

/// `turns` of a strip `wide` along z round the radius 10, climbing `pitch` a turn, 128 facets' sides to a turn.
fn wound(turns: f64, pitch: f64, wide: f64) -> Vec<[V3; 2]> {
    let n = (128.0 * turns).ceil() as usize;
    let at = |k: usize| turns * k as f64 / n as f64;
    (0..=n)
        .map(|k| {
            let (sin, cos) = (std::f64::consts::TAU * at(k)).sin_cos();
            [0.0, wide].map(|up| [10.0 * cos, 10.0 * sin, pitch * at(k) + up])
        })
        .collect()
}

/// An open sheet whose border runs round nothing, seen from anywhere, is a sheet all the same: a sleeve with a slit, however
/// narrow, its two round ends run opposite ways; and a strip wound once or twice round, its two long sides. They are told
/// beside a cube, and built, one face on their cylinder.
#[test]
fn a_sheet_that_goes_all_the_way_round_is_no_crack() {
    let round = std::f64::consts::TAU * 10.0;
    let sleeve = |slit: f64| (format!("a sleeve, its slit {slit}"), wound(1.0 - slit / round, 0.0, 20.0), 20.0 * (round - slit));
    let strip = |turns: f64| (format!("a strip, {turns} turns"), wound(turns, 10.0, 5.0), 5.0 * round * turns);
    for (name, pairs, area) in [0.001, 0.01, 0.05, 0.07, 1.0].map(sleeve).into_iter().chain([0.5, 0.9, 1.0, 1.5, 2.0].map(strip)) {
        for (way, sheet) in [("as made", ribbon(&pairs)), ("turned over", ribbon(&pairs).flipped())] {
            let mut soup = cube_soup([30.0, 0.0, 0.0], 1.0, 0, &[]);
            soup.p.extend(&sheet.p);
            soup.labels.extend(sheet.labels.iter().map(|_| 6));
            let told = brep::bodies(&soup.mesh());
            assert_eq!((told.count, told.sheets, &told.refused), (2, 1, &None), "{name}, {way}");
            let on = Surface::Cylinder { axis: [0.0, 0.0, 1.0], point: [0.0; 3], radius: 10.0 };
            let b = built(&soup, &[cube_planes([30.0, 0.0, 0.0], 1.0), vec![Some(on)]].concat()).unwrap();
            assert_eq!((b.bodies, b.sheets(), b.facet_faces()), (2, 1, 0), "{name}, {way}");
            let (_, areas) = solids_and_sheets(&b);
            assert!(areas.len() == 1 && (areas[0] / area - 1.0).abs() < 1e-3, "{name}, {way}: {areas:?}, by hand {area}");
        }
    }
}

/// A closed body with a crack is no sheet, however long the crack and wherever it runs: a cylinder open along a slit from the
/// middle of its floor over its side to the middle of its lid, and one whose side is open along a line that climbs round it
/// almost once, the one bank as it was and the other up, or up and down by turns. Beside a cube it is refused as it is alone.
#[test]
fn a_body_with_a_crack_all_the_way_round_is_no_sheet() {
    let round = std::f64::consts::TAU * 10.0;
    let closed = |pairs: &[[V3; 2]]| {
        let mut soup = ribbon(pairs);
        for w in pairs.windows(2) {
            soup.tri([[0.0; 3], w[1][0], w[0][0]], 0);
            soup.tri([[0.0, 0.0, 20.0], w[0][1], w[1][1]], 0);
        }
        soup
    };
    let n = 64;
    // the side in n x n cells, each split along the way the line climbs: the corners on it moved for the facets over it
    let climbed = |bank: &dyn Fn(usize) -> f64| {
        let at = |i: usize, j: usize, over: bool| {
            let (sin, cos) = (std::f64::consts::TAU * (i % n) as f64 / n as f64).sin_cos();
            let on_it = over && i == j && (1..n).contains(&i);
            [10.0 * cos, 10.0 * sin, 20.0 * j as f64 / n as f64 + if on_it { bank(i) } else { 0.0 }]
        };
        let mut soup = Soup::default();
        for (i, j) in (0..n).flat_map(|i| (0..n).map(move |j| (i, j))) {
            soup.tri([at(i, j, i < j), at(i + 1, j, i < j), at(i + 1, j + 1, i < j)], 0);
            soup.tri([at(i, j, i <= j), at(i + 1, j + 1, i <= j), at(i, j + 1, i <= j)], 0);
        }
        for i in 0..n {
            soup.tri([[0.0; 3], at(i + 1, 0, false), at(i, 0, false)], 0);
            soup.tri([[0.0, 0.0, 20.0], at(i, n, false), at(i + 1, n, false)], 0);
        }
        soup
    };
    for (name, body) in [
        ("a slit", closed(&wound(1.0 - 0.01 / round, 0.0, 20.0))),
        ("a line that climbs", climbed(&|_| 0.01)),
        ("a line that climbs, up and down by turns", climbed(&|i| if i % 2 == 0 { 0.01 } else { -0.01 })),
    ] {
        let mut beside = cube_soup([30.0, 0.0, 0.0], 1.0, 0, &[]);
        beside.extend(&body);
        for (where_, soup) in [("alone", &body), ("beside a cube", &beside)] {
            let told = brep::bodies(&soup.mesh());
            assert!(told.sheets == 0 && told.refused.as_ref().is_some_and(|why| why.contains("not closed")), "{name}, {where_}: {told:?}");
        }
    }
    // with no gap it is closed
    assert_eq!(brep::check(&climbed(&|_| 0.0).mesh()), Ok(brep::Solidity { bodies: 1 }));
}

/// A sheet's border has no second face to tell its edges by, so its points do: a disc's is one circle; a half pipe's
/// two lines and two arcs; a plate's with rounded ends the same, where no corner shows but the lines end.
#[test]
fn a_sheets_border_is_lines_and_arcs() {
    let n = 32;
    let round = |k: usize| std::f64::consts::PI * k as f64 / n as f64;
    let flat = Surface::Plane { origin: [0.0; 3], normal: [0.0, 0.0, 1.0] };
    let mut disc = Soup::default();
    (0..2 * n).for_each(|k| disc.tri([[0.0; 3], [round(k).cos(), round(k).sin(), 0.0], [round(k + 1).cos(), round(k + 1).sin(), 0.0]], 0));
    let pipe = quads(
        &(0..n)
            .map(|k| {
                let [a, b] = [round(k), round(k + 1)].map(|a| [a.cos(), a.sin()]);
                [[a[0], a[1], 0.0], [b[0], b[1], 0.0], [b[0], b[1], 3.0], [a[0], a[1], 3.0]]
            })
            .collect::<Vec<_>>(),
    );
    let tube = Surface::Cylinder { axis: [0.0, 0.0, 1.0], point: [0.0; 3], radius: 1.0 };
    let mut slot = Soup::default();
    let rim: Vec<V3> = (0..=n)
        .map(|k| [2.0 + (round(k) - round(n) / 2.0).cos(), (round(k) - round(n) / 2.0).sin(), 0.0])
        .chain((0..=n).map(|k| [-2.0 - (round(k) - round(n) / 2.0).cos(), -(round(k) - round(n) / 2.0).sin(), 0.0]))
        .collect();
    (0..rim.len()).for_each(|k| slot.tri([[0.0; 3], rim[k], rim[(k + 1) % rim.len()]], 0));
    for (name, sheet, surface, curves, area) in [
        ("disc", disc, flat, [0, 1, 0], std::f64::consts::PI),
        ("half pipe", pipe, tube, [2, 2, 0], 3.0 * std::f64::consts::PI),
        ("slot", slot, flat, [2, 2, 0], 8.0 + std::f64::consts::PI),
    ] {
        let mut soup = cube_soup([0.0, 0.0, 10.0], 1.0, 0, &[]);
        soup.p.extend(&sheet.p);
        soup.labels.extend(sheet.labels.iter().map(|l| 6 + l));
        let b = built(&soup, &[cube_planes([0.0, 0.0, 10.0], 1.0), vec![Some(surface)]].concat()).unwrap();
        assert_eq!((b.bodies, b.sheets(), b.facet_faces()), (2, 1, 0), "{name}");
        let [lines, circles, others] = b.curve_counts();
        assert_eq!([lines - 12, circles, others], curves, "{name}");
        let (_, areas) = solids_and_sheets(&b);
        assert!((areas[0] - area).abs() < 1e-3 * area, "{name}: {areas:?}, want {area}");
    }
}

/// Two unit cubes sharing only an edge, joined by a bridge of three cubes above them: one body pinched along that
/// edge, of 12 faces, valid, of volume 5: the edge's lower end two vertices, one per fan of facets round it.
#[test]
fn a_body_pinched_along_an_edge_is_one_valid_body() {
    let (soup, surfaces) = by_planes(voxels(&[[0, 0, 0], [1, 1, 0], [0, 0, 1], [0, 1, 1], [1, 1, 1]]));
    let b = built(&soup, &surfaces).unwrap();
    assert_eq!((b.bodies, b.surface_faces(), b.facet_faces()), (1, 12, 0));
    valid(&b).unwrap();
    assert_eq!(vertices_at(&b, [1.0, 1.0, 0.0]).len(), 2, "the pinched edge's lower end, a vertex per fan");
    assert_volume(&b, 5.0, 1e-9);
}

/// A cube with one facet turned round is no solid: refused, the error counting the 3 edges that facet runs the same
/// way as its neighbours.
#[test]
fn a_cube_with_one_facet_turned_round_is_refused() {
    let soup = cube_soup([0.0; 3], 1.0, 0, &[]);
    let mut p = soup.p.clone();
    for k in 0..3 {
        p.swap(3 + k, 6 + k);
    }
    let turned = Soup { p, labels: soup.labels.clone() };
    let err = built(&turned, &cube_planes([0.0; 3], 1.0)).err().expect("refused");
    assert!(err.contains("3 edges two facets run the same way"), "{err}");
    let check = brep::check(&turned.mesh()).expect_err("refused");
    assert!(check.contains("3 edges two facets run the same way"), "{check}");
}

/// A unit cube whose top edge on the side y = 1 is split at `n` points, the side fanned from (0,1,0) over them and
/// the T-junctions closed by a fan of `n` unpainted slivers from (0,1,1).
fn sliver_chain(n: usize) -> Soup {
    let mut soup = Soup::default();
    let cube = cube_soup([0.0; 3], 1.0, 0, &[]);
    for t in 0..cube.count() {
        // the side y = 1's first facet, (0,1,0),(0,1,1),(1,1,1), replaced below
        if t != 6 {
            soup.tri([0, 1, 2].map(|k| cube.corner(t, k)), cube.labels[t]);
        }
    }
    let (a, b, low) = ([0.0, 1.0, 1.0], [1.0, 1.0, 1.0], [0.0, 1.0, 0.0]);
    let m = |k: usize| [k as f64 / (n + 1) as f64, 1.0, 1.0];
    // the side's fan from (0,1,0) over a, m(1), .., m(n), b
    let q = |k: usize| {
        if k == 0 {
            a
        } else if k == n + 1 {
            b
        } else {
            m(k)
        }
    };
    for k in 0..=n {
        soup.tri([low, q(k), q(k + 1)], 3);
    }
    // the slivers, fanned from a: (a, b, m(n)), then (a, m(k), m(k - 1)) down to (a, m(2), m(1))
    soup.tri([a, b, m(n)], usize::MAX);
    for k in (2..=n).rev() {
        soup.tri([a, m(k), m(k - 1)], usize::MAX);
    }
    soup
}

/// A cube whose top edge on the side y = 1 is split at 150 points, the T-junctions closed by a fan of 150 slivers
/// (unpainted): built closed with six faces on their planes and no face of zero area.
#[test]
fn a_chain_of_slivers_along_an_edge_is_absorbed() {
    let soup = sliver_chain(150);
    let b = built(&soup, &cube_planes([0.0; 3], 1.0)).unwrap();
    let zero: Vec<usize> = (0..b.faces.len()).filter(|&f| face_area(&b, f).is_some_and(|a| a <= b.tolerance * b.tolerance)).collect();
    assert!(zero.is_empty(), "{} faces of zero area ({} facet faces)", zero.len(), b.facet_faces());
    assert_eq!((b.bodies, b.surface_faces(), b.facet_faces()), (1, 6, 0));
    valid(&b).unwrap();
    assert_volume(&b, 1.0, 1e-9);
}

/// A cube whose top plane is painted 5 x tolerance above its facets: the top's corners move onto it (within reach),
/// all six faces kept on their surfaces, valid, the volume grown by that slab (the mesh's own, as the solid says it,
/// is the cube's still).
#[test]
fn a_plane_a_little_off_its_facets_moves_its_corners() {
    let soup = cube_soup([0.0; 3], 1.0, 0, &[]);
    let tol = soup.mesh().exact();
    let mut surfaces = cube_planes([0.0; 3], 1.0);
    surfaces[1] = Some(Surface::Plane { origin: [0.0, 0.0, 1.0 + 5.0 * tol], normal: [0.0, 0.0, 1.0] });
    let b = built(&soup, &surfaces).unwrap();
    assert_eq!((b.surface_faces(), b.facet_faces(), b.demoted), (6, 0, 0));
    for v in b.vertices.iter().filter(|v| v[2] > 0.5) {
        assert!((v[2] - (1.0 + 5.0 * tol)).abs() <= 0.01 * tol, "{v:?} off the moved plane");
    }
    valid(&b).unwrap();
    // the solid grown by the slab; its mesh's volume the cube's still
    assert_loop_volume(&b, 1.0 + 5.0 * tol, 1e-9);
    assert!((b.mesh_volume - 1.0).abs() <= 1e-12, "the mesh's volume {}", b.mesh_volume);
}

/// A cube whose top plane is painted 1000 x tolerance above its facets (out of any vertex's reach): that face alone is
/// demoted to its facets, the shell still valid and closed.
#[test]
fn a_plane_far_off_its_facets_is_demoted_alone() {
    let soup = cube_soup([0.0; 3], 1.0, 0, &[]);
    let tol = soup.mesh().exact();
    let mut surfaces = cube_planes([0.0; 3], 1.0);
    surfaces[1] = Some(Surface::Plane { origin: [0.0, 0.0, 1.0 + 1000.0 * tol], normal: [0.0, 0.0, 1.0] });
    let b = built(&soup, &surfaces).unwrap();
    valid(&b).unwrap();
    assert_volume(&b, 1.0, 1e-9);
    assert_eq!((b.demoted, b.surface_faces(), b.facet_faces()), (1, 5, 2));
    assert!(planes_along(&b, [0.0, 0.0, 1.0]).iter().all(|&f| matches!(b.faces[f].fit, Some(Surface::Plane { origin, .. }) if origin[2] < 0.5)));
    // the face demoted is the top's two facets, given up at one of its corners
    assert_eq!(b.demotions.len(), 1);
    let d = &b.demotions[0];
    let mut faces = d.faces.clone();
    faces.sort_unstable();
    faces.dedup();
    assert_eq!(faces.len(), 2);
    assert!(faces.iter().all(|&f| b.faces[f].is_facet()));
    let at = d.at.expect("where the surfaces missed");
    assert_eq!(at[2], 1.0, "{at:?}");
    // each facet of the mesh knows its face: the top's two the facet faces it became, the other sides' each side's
    // one face on its plane
    assert_eq!(b.facet_face.len(), soup.labels.len());
    for (t, &label) in soup.labels.iter().enumerate() {
        let f = b.facet_face[t];
        assert_eq!(d.faces.contains(&f), label == 1, "facet {t}");
        assert_eq!(b.faces[f].on_surface(), label != 1, "facet {t}");
        let same = (0..t).filter(|&u| b.facet_face[u] == f).all(|u| soup.labels[u] == label);
        assert!(same, "facet {t}: its face holds another side's facet");
    }
    let sides: std::collections::BTreeSet<usize> = b.facet_face.iter().copied().collect();
    assert_eq!(sides.len(), 7);
    // a face kept on its surface is no demotion
    let kept = built(&soup, &cube_planes([0.0; 3], 1.0)).unwrap();
    assert!(kept.demotions.is_empty());
}

/// A cube one of whose groups is judged off its surface (its deviation past the doubt) or has none: its two facets
/// become facet faces, the other five faces kept, nothing demoted, valid.
#[test]
fn a_group_off_its_surface_or_without_one_becomes_facets() {
    let soup = cube_soup([0.0; 3], 1.0, 0, &[]);
    let mesh = soup.mesh();
    for case in ["off", "none"] {
        let mut painted = hand(&soup.labels, &cube_planes([0.0; 3], 1.0));
        match case {
            "off" => painted.groups[1].max_deviation = 0.1 * mesh.diagonal,
            _ => painted.groups[1].surface = None,
        }
        let b = brep::build(&mesh, &painted).unwrap();
        assert_eq!((b.surface_faces(), b.facet_faces(), b.demoted), (5, 2, 0), "{case}");
        valid(&b).unwrap_or_else(|e| panic!("{case}: {e}"));
        assert_volume(&b, 1.0, 1e-9);
    }
}

/// A cube whose front face is painted as two groups on its plane, split 0.5 x tolerance from the corner: the two
/// corners there (where the top, the front and the strip meet) are one vertex, and no edge is shorter than the
/// tolerance.
#[test]
#[ignore = "fault: two corners 0.5 x tolerance apart stay two vertices, joined by an edge shorter than the tolerance"]
fn corners_closer_than_the_tolerance_are_one_vertex() {
    let tol = 1e-5 * 3f64.sqrt();
    let d = 1.0 - 0.5 * tol;
    let mut soup = Soup::default();
    let (top, front, strip, bottom) = (1, 2, 6, 0);
    // the front y = 0 (outward -y): its main part and the strip x in [d, 1]
    soup.tri([[0.0, 0.0, 0.0], [d, 0.0, 0.0], [d, 0.0, 1.0]], front);
    soup.tri([[0.0, 0.0, 0.0], [d, 0.0, 1.0], [0.0, 0.0, 1.0]], front);
    soup.tri([[d, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 1.0]], strip);
    soup.tri([[d, 0.0, 0.0], [1.0, 0.0, 1.0], [d, 0.0, 1.0]], strip);
    // the top z = 1, a fan from (1,1,1) over its edge through (d,0,1)
    let (t0, t1, t2, t3) = ([1.0, 1.0, 1.0], [0.0, 1.0, 1.0], [0.0, 0.0, 1.0], [d, 0.0, 1.0]);
    soup.tri([t0, t1, t2], top);
    soup.tri([t0, t2, t3], top);
    soup.tri([t0, t3, [1.0, 0.0, 1.0]], top);
    // the bottom z = 0 the same, outward -z
    let (b0, b1, b2, b3) = ([1.0, 1.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 0.0], [d, 0.0, 0.0]);
    soup.tri([b0, b2, b1], bottom);
    soup.tri([b0, b3, b2], bottom);
    soup.tri([b0, [1.0, 0.0, 0.0], b3], bottom);
    // the other three sides as the cube has them
    let cube = cube_soup([0.0; 3], 1.0, 0, &[]);
    for t in (0..cube.count()).filter(|&t| [3, 4, 5].contains(&cube.labels[t])) {
        soup.tri([0, 1, 2].map(|k| cube.corner(t, k)), cube.labels[t]);
    }
    assert!((soup.mesh().exact() - tol).abs() < 1e-12);
    let mut surfaces = cube_planes([0.0; 3], 1.0);
    surfaces.push(surfaces[front]);
    let b = built(&soup, &surfaces).unwrap();
    assert_eq!((b.bodies, b.demoted), (1, 0));
    valid(&b).unwrap();
}

/// A cylinder of radius 10 cut along its length by a plane 0.5 x tolerance inside its tangent (a flat strip 0.1
/// wide): the strip's two long edges are two distinct lines, or the strip is demoted; never two edges on each other.
#[test]
fn a_strip_narrower_than_the_tolerance_band_keeps_two_edges() {
    let (r, h, n): (f64, f64, usize) = (10.0, 10.0, 64);
    let tol = 1e-5 * (4.0 * r * r + 4.0 * r * r + h * h).sqrt();
    let eps = 0.5 * tol;
    let a0 = ((r - eps) / r).acos();
    let profile: Vec<[f64; 2]> = (0..=n)
        .map(|k| {
            let a = a0 + (std::f64::consts::TAU - 2.0 * a0) * k as f64 / n as f64;
            [r * a.cos(), r * a.sin()]
        })
        .collect();
    // segments 0..n the arc, n the chord (the strip); caps 2 and 3
    let soup = extrude(&|_| profile.clone(), &[0.0, h], &|u, v, w| [u, v, w], &|k| if k < n { 0 } else { 1 }, [2, 3]);
    let mesh = soup.mesh();
    assert!((mesh.exact() - tol).abs() < 1e-3 * tol, "{} {tol}", mesh.exact());
    let z = [0.0, 0.0, 1.0];
    let surfaces = [
        Some(Surface::Cylinder { axis: z, point: [0.0; 3], radius: r }),
        Some(Surface::Plane { origin: [r - eps, 0.0, 0.0], normal: [1.0, 0.0, 0.0] }),
        Some(Surface::Plane { origin: [0.0; 3], normal: neg(z) }),
        Some(Surface::Plane { origin: [0.0, 0.0, h], normal: z }),
    ];
    let b = built(&soup, &surfaces).unwrap();
    assert_eq!(coincident_edges(&b), vec![], "edges on each other");
    let strip = planes_along(&b, [1.0, 0.0, 0.0]);
    println!("the strip: {} faces demoted, {} on its plane", b.demoted, strip.len());
    if b.demoted == 0 {
        assert_eq!(strip.len(), 1);
        let cyl = (0..b.faces.len()).find(|&f| matches!(b.faces[f].fit, Some(Surface::Cylinder { .. }))).unwrap();
        let long = shared_edges(&b, strip[0], cyl);
        assert_eq!(long.len(), 2, "the strip's long edges");
        let w = Watch::none();
        let mid = |e: usize| {
            let p = b.edges[e].curve.drawn(b.vertices[b.edges[e].end], &w);
            p[p.len() / 2]
        };
        let gap = norm(sub(mid(long[0]), mid(long[1])));
        assert!(gap > 0.05, "the long edges {gap} apart");
    }
    valid(&b).unwrap();
}

/// The fillet profile in (x, z): a block 10 x 10 whose corner (10, 10) is rounded with radius 2 in `m` arcs, the border
/// vertices of the arc (where it meets the top and the side) given by `top` and `side`.
fn fillet_profile(m: usize, top: [f64; 2], side: [f64; 2]) -> Vec<[f64; 2]> {
    let (w, h, r) = (10.0, 10.0, 2.0);
    let c = [w - r, h - r];
    let mut p = vec![[0.0, 0.0], [w, 0.0], side];
    for k in 1..m {
        let a = std::f64::consts::FRAC_PI_2 * k as f64 / m as f64;
        p.push([c[0] + r * a.cos(), c[1] + r * a.sin()]);
    }
    p.extend([top, [0.0, h]]);
    p
}

/// A block with one edge filleted (a plane, a quarter cylinder tangent to it, a second plane), the border vertices
/// `off(station, top)` along the profile: built with no face demoted and both tangent edges lines.
fn filleted(off: &dyn Fn(usize, bool) -> [f64; 2]) -> brep::Brep {
    let (m, ys) = (8, [0.0, 2.5, 5.0, 7.5, 10.0]);
    let at = |s: usize| fillet_profile(m, off(s, true), off(s, false));
    // segments: 0 bottom, 1 side x = 10, 2..2 + m the arcs, then the top, then the back x = 0; caps 5 and 6
    let side = |k: usize| match k {
        0 => 0,
        1 => 1,
        k if k < 2 + m => 2,
        k if k == 2 + m => 3,
        _ => 4,
    };
    let soup = extrude(&at, &ys, &|u, v, w| [u, w, v], &side, [5, 6]);
    let plane = |origin: V3, normal: V3| Some(Surface::Plane { origin, normal });
    let surfaces = [
        plane([0.0; 3], [0.0, 0.0, -1.0]),
        plane([10.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
        Some(Surface::Cylinder { axis: [0.0, 1.0, 0.0], point: [8.0, 0.0, 8.0], radius: 2.0 }),
        plane([0.0, 0.0, 10.0], [0.0, 0.0, 1.0]),
        plane([0.0; 3], [-1.0, 0.0, 0.0]),
        plane([0.0; 3], [0.0, -1.0, 0.0]),
        plane([0.0, 10.0, 0.0], [0.0, 1.0, 0.0]),
    ];
    let b = built(&soup, &surfaces).unwrap();
    assert_eq!((b.demoted, b.surface_faces(), b.facet_faces()), (0, 7, 0));
    let cyl = (0..b.faces.len()).find(|&f| matches!(b.faces[f].fit, Some(Surface::Cylinder { .. }))).unwrap();
    for (name, n) in [("top", [0.0, 0.0, 1.0]), ("side", [1.0, 0.0, 0.0])] {
        let f = planes_along(&b, n).into_iter().find(|&f| shared_edges(&b, f, cyl).len() == 1).unwrap();
        let e = shared_edges(&b, f, cyl)[0];
        assert_eq!(kind_name(&b.edges[e].curve), "line", "the {name}'s tangent edge");
    }
    valid(&b).unwrap();
    b
}

/// The border vertex on the profile, `d` along it from the tangent point: onto the arc (d > 0) or along the plane.
fn border(top: bool, d: f64) -> [f64; 2] {
    let (c, r) = ([8.0, 8.0], 2.0);
    let a = if d > 0.0 { d / r } else { 0.0 };
    match (top, d > 0.0) {
        (true, true) => [c[0] + r * a.sin(), c[1] + r * a.cos()],
        (true, false) => [c[0] - d.abs(), 10.0],
        (false, true) => [c[0] + r * a.cos(), c[1] + r * a.sin()],
        (false, false) => [10.0, c[1] - d.abs()],
    }
}

/// A fillet whose border vertices all lie 5 x tolerance onto the arc from the tangent lines: its tangent edges lines,
/// nothing demoted.
#[test]
fn a_fillet_with_its_borders_moved_onto_the_arc_keeps_line_edges() {
    let tol = 1e-5 * 300f64.sqrt();
    filleted(&|_, top| border(top, 5.0 * tol));
}

/// A fillet whose border vertices lie 5 x tolerance off the tangent lines, onto the arc and onto the plane by turns
/// along the edge (all within the band where the two surfaces are within the tolerance): its tangent edges lines,
/// nothing demoted.
#[test]
fn a_fillet_with_its_borders_off_either_way_keeps_line_edges() {
    let tol = 1e-5 * 300f64.sqrt();
    filleted(&|s, top| border(top, if s % 2 == 0 { 5.0 } else { -5.0 } * tol));
}

/// The cone of height 10 and base radius 5, its apex a vertex of the mesh where every side facet meets: two faces,
/// valid, the cone's radius positive.
#[test]
fn a_cone_with_its_apex_a_vertex_is_valid() {
    let (r, h) = (5.0, 10.0);
    let soup = revolve(&[(0.0, 0.0), (r, h), (0.0, h)], 32, false, &|k, _| k);
    let surfaces = [
        Some(Surface::Cone { axis: [0.0, 0.0, 1.0], apex: [0.0; 3], half_angle: (r / h).atan() }),
        Some(Surface::Plane { origin: [0.0, 0.0, h], normal: [0.0, 0.0, 1.0] }),
    ];
    let b = built(&soup, &surfaces).unwrap();
    assert_eq!((b.bodies, b.surface_faces(), b.facet_faces()), (1, 2, 0));
    valid(&b).unwrap();
}

/// A frustum from radius 10 at z = 0 to 5 at z = 5 (apex at z = 10) on `cone`: three faces, nothing demoted, valid.
fn frustum_on(cone: Surface) {
    let soup = revolve(&[(0.0, 0.0), (10.0, 0.0), (5.0, 5.0), (0.0, 5.0)], 32, false, &|k, _| k);
    let surfaces = [
        Some(Surface::Plane { origin: [0.0; 3], normal: [0.0, 0.0, -1.0] }),
        Some(cone),
        Some(Surface::Plane { origin: [0.0, 0.0, 5.0], normal: [0.0, 0.0, 1.0] }),
    ];
    let b = built(&soup, &surfaces).unwrap();
    assert_eq!((b.surface_faces(), b.demoted), (3, 0));
    valid(&b).unwrap();
}

/// A frustum on its cone as the fitters give it (axis from the apex to the wide end, half angle 45 degrees): valid,
/// its radius positive.
#[test]
fn a_frustum_is_valid() {
    frustum_on(Surface::Cone { axis: [0.0, 0.0, -1.0], apex: [0.0, 0.0, 10.0], half_angle: std::f64::consts::FRAC_PI_4 });
}

/// A frustum on its cone given the other way round (axis from the wide end to the apex, half angle -45 degrees: the
/// same points by Surface::distance): valid, its radius positive and its half angle in (0, pi/2).
#[test]
fn a_frustum_on_a_cone_given_the_other_way_is_valid() {
    frustum_on(Surface::Cone { axis: [0.0, 0.0, 1.0], apex: [0.0, 0.0, 10.0], half_angle: -std::f64::consts::FRAC_PI_4 });
}

/// A cone's band between a narrow and a wide cylinder, each of two half shells, the wide rim's corners turned a hair from the
/// narrow rim's: the angle is within the tolerance at the narrow rim and twice it at the wide one. The seam goes through a
/// corner of the wide rim then, and the narrow rim's moves onto it: no corner moves past the tolerance, and no rim is split
/// beside one, in the solid or in its file, whichever rim is the lower.
#[test]
fn a_cones_seam_moves_no_corner_past_the_tolerance_and_splits_no_rim() {
    let (r, wide, n) = (1.0, 10.0, 32);
    for (low, high) in [(wide, r), (r, wide)] {
        let profile = [(0.0, 0.0), (low, 0.0), (low, 2.0), (high, 11.0), (high, 13.0), (0.0, 13.0)];
        let half = |k: usize, i: usize| usize::from(i >= n / 2) + k;
        let mut soup = revolve(&profile, n, false, &|k, i| match k {
            0 => 0,
            1 => half(1, i),
            2 => 3,
            3 => half(4, i),
            _ => 6,
        });
        let tol = soup.mesh().exact();
        let (sin, cos) = (2.0 * tol / wide).sin_cos();
        for p in soup.p.as_chunks_mut::<3>().0.iter_mut().filter(|p| (p[2] < 5.0) == (low == wide)) {
            (p[0], p[1]) = (p[0] * cos - p[1] * sin, p[0] * sin + p[1] * cos);
        }
        let z = [0.0, 0.0, 1.0];
        let cylinder = |radius| Some(Surface::Cylinder { axis: z, point: [0.0; 3], radius });
        let (axis, apex) = if low == wide { (neg(z), 12.0) } else { (z, 1.0) };
        let surfaces = [
            Some(Surface::Plane { origin: [0.0; 3], normal: neg(z) }),
            cylinder(low),
            cylinder(low),
            Some(Surface::Cone { axis, apex: [0.0, 0.0, apex], half_angle: std::f64::consts::FRAC_PI_4 }),
            cylinder(high),
            cylinder(high),
            Some(Surface::Plane { origin: [0.0, 0.0, 13.0], normal: z }),
        ];
        let b = built(&soup, &surfaces).unwrap();
        assert_eq!((b.surface_faces(), b.demoted, b.vertices.len()), (7, 0, 8), "lower radius {low}");
        for v in &b.vertices {
            let off = soup.p.as_chunks::<3>().0.iter().map(|p| norm(sub(*p, *v))).fold(f64::INFINITY, f64::min);
            assert!(off <= tol, "lower radius {low}: a corner moved by {:.2} x the tolerance", off / tol);
        }
        valid(&b).unwrap();
        let (text, seams) = step::write_with_seams(&b, "cone");
        assert_eq!((text.matches("VERTEX_POINT(").count(), seams.added, seams.left), (8, 1, 0), "lower radius {low}: a rim is split");
        step_ok(&text).unwrap();
    }
}

/// A cylinder of 8 facets round whose side is painted as two half shells (two seams along its length): each cap edge
/// is a half circle drawn on its own half, valid.
#[test]
fn a_cylinder_in_two_half_shells_has_half_circle_cap_edges() {
    let (r, h) = (5.0, 10.0);
    let soup = revolve(&[(0.0, 0.0), (r, 0.0), (r, h), (0.0, h)], 8, false, &|k, i| match k {
        0 => 0,
        1 if i < 4 => 1,
        1 => 2,
        _ => 3,
    });
    let z = [0.0, 0.0, 1.0];
    let cyl = Some(Surface::Cylinder { axis: z, point: [0.0; 3], radius: r });
    let surfaces = [Some(Surface::Plane { origin: [0.0; 3], normal: neg(z) }), cyl, cyl, Some(Surface::Plane { origin: [0.0, 0.0, h], normal: z })];
    let b = built(&soup, &surfaces).unwrap();
    assert_eq!((b.surface_faces(), b.demoted), (4, 0));
    valid(&b).unwrap();
    let w = Watch::none();
    let caps = planes_along(&b, z);
    let halves: Vec<usize> = (0..b.faces.len()).filter(|&f| matches!(b.faces[f].fit, Some(Surface::Cylinder { .. }))).collect();
    assert_eq!((caps.len(), halves.len()), (2, 2));
    for &cap in &caps {
        for &half in &halves {
            let e = shared_edges(&b, cap, half);
            assert_eq!(e.len(), 1, "one arc between a cap and a half");
            let edge = &b.edges[e[0]];
            assert_eq!(kind_name(&edge.curve), "circle");
            let path = edge.curve.drawn(b.vertices[edge.end], &w);
            // the faces come in the order of their groups: the first half is group 1, y >= 0, the second y <= 0
            let side = if half == halves[0] { 1.0 } else { -1.0 };
            assert!(path.iter().all(|q| q[1] * side >= -1e-9), "an arc off its half: {path:?}");
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// brep::conflicts on hand paintings of a cube whose faces are 4 x 4 quads

/// The conflicts of the unit cube of 4 x 4 quads a face, painted one group a face on its plane and then changed by
/// `edit`; and the mesh's tolerance.
fn cube_conflicts(edit: &dyn Fn(&mut Soup, &mut Vec<Option<Surface>>, f64)) -> (brep::Conflicts, f64) {
    let (c, _, tol) = cube_located(edit);
    (c, tol)
}

/// [`cube_conflicts`] located (brep::conflicts_located): its counts those of brep::conflicts, as many faults located
/// as each counts.
fn cube_located(edit: &dyn Fn(&mut Soup, &mut Vec<Option<Surface>>, f64)) -> (brep::Conflicts, brep::Located, f64) {
    let mut soup = grid_cube(4);
    let mesh = soup.mesh();
    let tol = mesh.exact();
    let mut surfaces = cube_planes([0.0; 3], 1.0);
    edit(&mut soup, &mut surfaces, tol);
    let painted = hand(&soup.labels, &surfaces);
    let face = untessellator::measurements::FaceTol::Chord;
    let c = brep::conflicts(&mesh, &painted, face, &Watch::none()).unwrap();
    let (cl, l) = brep::conflicts_located(&mesh, &painted, face, &Watch::none()).unwrap();
    assert_eq!(c, cl, "the counts located");
    let of = |f: brep::VertexFault| l.vertices.iter().filter(|v| v.fault == f).count();
    assert_eq!(
        (of(brep::VertexFault::Tangent), of(brep::VertexFault::Misplaced), of(brep::VertexFault::Unclosed)),
        (c.tangent, c.misplaced, c.unclosed)
    );
    assert_eq!((l.corners.len(), l.pairs.len()), (c.corners_unclosed, c.mergeable));
    let pairs = |f: &dyn Fn(&brep::HeldPair) -> bool| l.pairs.iter().filter(|p| f(p)).count();
    assert_eq!((pairs(&|p| p.same_kind), pairs(&|p| p.within), pairs(&|p| p.facing)), (c.mergeable_same_kind, c.mergeable_exact, c.mergeable_faces));
    // a vertex off the intersection, and it alone, with where the two meet: the farthest as far as the count says
    assert!(l.vertices.iter().all(|v| v.meet.is_some() == (v.fault == brep::VertexFault::Misplaced)));
    let far = l.vertices.iter().filter_map(|v| v.meet.map(|m| norm(sub(m, v.at)))).fold(0.0, f64::max);
    assert_eq!(far, c.misplaced_by);
    (c, l, tol)
}

/// The cube painted on its own planes: every border vertex (three along each edge) on both its surfaces, its eight
/// corners closed, its twelve neighbouring pairs none mergeable: no fault.
#[test]
fn conflicts_of_a_true_painting_are_none() {
    let (c, _) = cube_conflicts(&|_, _, _| {});
    assert_eq!((c.border, c.on, c.tangent, c.misplaced, c.unclosed), (36, 36, 0, 0, 0), "{c:?}");
    assert_eq!((c.corners, c.corners_unclosed, c.pairs, c.mergeable), (8, 0, 12, 0), "{c:?}");
    assert_eq!((c.no_surface_groups, c.no_surface_facets), (0, 0));
    assert!(c.faults().is_empty(), "{:?}", c.faults());
}

/// The cube's top plane painted 10 x tolerance above its facets: the twelve border vertices round the top are
/// misplaced, by 10 x tolerance (the nearest point where the top and a side meet), and the corners still close.
#[test]
fn conflicts_find_a_plane_moved_off_its_border() {
    let (c, tol) = cube_conflicts(&|_, s, tol| s[1] = Some(Surface::Plane { origin: [0.0, 0.0, 1.0 + 10.0 * tol], normal: [0.0, 0.0, 1.0] }));
    assert_eq!((c.border, c.on, c.misplaced, c.unclosed, c.corners_unclosed), (36, 24, 12, 0, 0), "{c:?}");
    assert!((c.misplaced_by - 10.0 * tol).abs() <= 0.01 * tol, "misplaced by {} (tolerance {tol})", c.misplaced_by);
    assert_eq!(c.faults(), vec!["border vertices off the intersection of their surfaces"]);
}

/// The cube's top painted on a plane parallel to its side x = 1, half a unit out: its border with the sides y = 0 and
/// y = 1 does not close (the planes meet a facet or more away), its border with the sides x = 0 and x = 1 is parallel
/// (tangent, not judged), and its corners do not close.
#[test]
fn conflicts_find_a_plane_parallel_to_its_neighbour() {
    let (c, _) = cube_conflicts(&|_, s, _| s[1] = Some(Surface::Plane { origin: [1.5, 0.5, 1.0], normal: [1.0, 0.0, 0.0] }));
    assert_eq!((c.unclosed, c.tangent, c.corners_unclosed), (6, 6, 4), "{c:?}");
    assert!(c.faults().contains(&"edges whose surfaces do not meet"), "{:?}", c.faults());
    assert!(c.faults().contains(&"corners whose surfaces do not meet"), "{:?}", c.faults());
}

/// The cube's top painted as two groups on the same plane (split down x = 0.5): the pair is mergeable, within the
/// mesh's tolerance itself and facing along, one face painted as two.
#[test]
fn conflicts_find_one_face_painted_as_two() {
    let (c, _) = cube_conflicts(&|soup, s, _| {
        for t in 0..soup.count() {
            if soup.labels[t] == 1 && (0..3).map(|k| soup.corner(t, k)[0]).sum::<f64>() > 1.5 {
                soup.labels[t] = 6;
            }
        }
        s.push(s[1]);
    });
    assert_eq!((c.pairs, c.mergeable, c.mergeable_same_kind, c.mergeable_exact, c.mergeable_faces), (15, 1, 1, 1, 1), "{c:?}");
    assert_eq!((c.corners, c.misplaced, c.unclosed), (10, 0, 0), "{c:?}");
    assert_eq!(c.faults(), vec!["neighbours one surface holds whole (one face painted as two)"]);
}

/// The faults of the cube's paintings above, located: none on its own planes; the top moved off, the twelve vertices
/// round it each on the top's border and the nearest point where the two meet 10 x tolerance above; the top parallel to
/// a side, the vertices and corners of its border with the two sides it crosses; the top as two, the pair of them.
#[test]
fn conflicts_located_say_where_and_which_groups() {
    let (_, l, _) = cube_located(&|_, _, _| {});
    assert_eq!(l, brep::Located::default());

    let (_, l, tol) = cube_located(&|_, s, tol| s[1] = Some(Surface::Plane { origin: [0.0, 0.0, 1.0 + 10.0 * tol], normal: [0.0, 0.0, 1.0] }));
    assert_eq!(l.vertices.len(), 12);
    for v in &l.vertices {
        assert!(v.groups.contains(&1) && (v.at[2] - 1.0).abs() < 1e-12, "{v:?}");
        let m = v.meet.unwrap();
        assert!((m[2] - (1.0 + 10.0 * tol)).abs() <= 0.01 * tol && norm(sub([m[0], m[1], 1.0], v.at)) <= 0.01 * tol, "{v:?}");
    }
    assert!(l.corners.is_empty() && l.pairs.is_empty());

    let (_, l, _) = cube_located(&|_, s, _| s[1] = Some(Surface::Plane { origin: [1.5, 0.5, 1.0], normal: [1.0, 0.0, 0.0] }));
    for v in &l.vertices {
        let side = if v.fault == brep::VertexFault::Tangent { [4, 5] } else { [2, 3] };
        assert!(v.groups.contains(&1) && side.iter().any(|g| v.groups.contains(g)), "{v:?}");
    }
    assert_eq!(l.corners.len(), 4);
    for k in &l.corners {
        assert!(k.groups.len() == 3 && k.groups.contains(&1) && k.at[2] == 1.0, "{k:?}");
    }

    let (_, l, _) = cube_located(&|soup, s, _| {
        for t in 0..soup.count() {
            if soup.labels[t] == 1 && (0..3).map(|k| soup.corner(t, k)[0]).sum::<f64>() > 1.5 {
                soup.labels[t] = 6;
            }
        }
        s.push(s[1]);
    });
    assert_eq!(l.pairs, vec![brep::HeldPair { groups: [1, 6], same_kind: true, within: true, facing: true }]);
    assert!(l.vertices.is_empty() && l.corners.is_empty());
}

/// The cube's top painted with no surface: one group and its 32 facets counted as without one, its borders not judged.
#[test]
fn conflicts_count_a_group_without_a_surface() {
    let (c, _) = cube_conflicts(&|_, s, _| s[1] = None);
    assert_eq!((c.no_surface_groups, c.no_surface_facets), (1, 32), "{c:?}");
    assert_eq!((c.pairs, c.misplaced, c.unclosed), (8, 0, 0), "{c:?}");
}

// ---------------------------------------------------------------------------------------------------------------------
// brep::meeting

/// `meeting` of `a` and `b` along `points` at tolerance `tol` (reach 0.5): a `want` curve ("line", "circle",
/// "spline"), every drawn point (a spline's at every eighth of each span) within 2 x tol of both surfaces, from the
/// first point to the last.
fn meets(name: &str, a: &Surface, b: &Surface, points: &[V3], tol: f64, want: &str) -> brep::Meeting {
    let m = brep::meeting(a, b, points, tol, 0.5, &Watch::none()).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    assert_eq!(kind_name(&m.curve), want, "{name}");
    let path = m.curve.drawn(m.points[m.points.len() - 1], &Watch::none());
    for q in &path {
        assert!(
            a.distance(*q).abs() <= 2.0 * tol && b.distance(*q).abs() <= 2.0 * tol,
            "{name}: {q:?} off by {:.3e}, {:.3e}",
            a.distance(*q),
            b.distance(*q)
        );
    }
    let (first, last) = (m.points[0], m.points[m.points.len() - 1]);
    assert!(norm(sub(path[0], first)) <= 2.0 * tol, "{name}: starts at {:?}, not {first:?}", path[0]);
    assert!(norm(sub(path[path.len() - 1], last)) <= 2.0 * tol || m.points.len() == 1, "{name}: ends at {:?}, not {last:?}", path[path.len() - 1]);
    m
}

/// Points round the circle of radius `r` about z at height `z`, at `angles` (degrees), pushed 0.01 off it by turns.
fn arc_points(r: f64, z: f64, angles: &[f64]) -> Vec<V3> {
    angles
        .iter()
        .enumerate()
        .map(|(k, a)| {
            let off = if k % 2 == 0 { 0.01 } else { -0.01 };
            let a = a.to_radians();
            [(r + off) * a.cos(), (r + off) * a.sin(), z + off]
        })
        .collect()
}

/// A plane across a cylinder, along arcs of 180, 270 and 350 degrees, either way round, from 3 points and from many:
/// the circle drawn covers the points in order and nothing of the rest of the circle.
#[test]
fn arcs_either_way_cover_their_points_only() {
    let tol = 1e-4;
    let z = [0.0, 0.0, 1.0];
    let (plane, cyl) = (Surface::Plane { origin: [0.0, 0.0, 2.0], normal: z }, Surface::Cylinder { axis: z, point: [0.0; 3], radius: 5.0 });
    for span in [180.0, 270.0, 350.0] {
        for way in [1.0, -1.0] {
            for count in [3, 36] {
                let name = format!("{span} degrees, way {way}, {count} points");
                let angles: Vec<f64> = (0..count).map(|k| way * span * k as f64 / (count - 1) as f64).collect();
                let m = meets(&name, &plane, &cyl, &arc_points(5.0, 2.0, &angles), tol, "circle");
                let path = m.curve.drawn(m.points[m.points.len() - 1], &Watch::none());
                // each drawn point's angle from the start, the way the points go: within the span
                let along = |q: &V3| {
                    let t = (way * q[1].atan2(q[0]).to_degrees()).rem_euclid(360.0);
                    if t > 360.0 - 1e-6 { 0.0 } else { t }
                };
                assert!(path.iter().all(|q| along(q) <= span + 1e-6), "{name}: drawn past the arc: {:?}", path.iter().map(along).collect::<Vec<_>>());
                // the points in order along the path
                let at: Vec<usize> = m
                    .points
                    .iter()
                    .map(|p| (0..path.len()).min_by(|&i, &j| norm(sub(path[i], *p)).total_cmp(&norm(sub(path[j], *p)))).unwrap())
                    .collect();
                assert!(at.windows(2).all(|w| w[0] <= w[1]), "{name}: points out of order along the path {at:?}");
                for p in &m.points {
                    let gap = path.windows(2).map(|w| seg_dist(*p, w[0], w[1])).fold(f64::INFINITY, f64::min);
                    // a chord every 3 degrees sags 5 x (1 - cos 1.5 degrees) = 1.7e-3 at most
                    assert!(gap <= 2e-3, "{name}: a point {gap} from the path");
                }
            }
        }
    }
}

/// The distance from `p` to the segment from `a` to `b`.
fn seg_dist(p: V3, a: V3, b: V3) -> f64 {
    let d = sub(b, a);
    let t = (dot(sub(p, a), d) / dot(d, d).max(1e-300)).clamp(0.0, 1.0);
    norm(sub(p, add(a, scale(d, t))))
}

/// An arc 5 x tolerance long on a circle of radius 10 (a plane across a cylinder), from 2 points and from 3: drawn
/// within 2 x tolerance of both surfaces, no longer than the arc.
#[test]
fn a_short_arc_stays_on_both_surfaces() {
    let tol = 1e-4;
    let z = [0.0, 0.0, 1.0];
    let (plane, cyl) = (Surface::Plane { origin: [0.0; 3], normal: z }, Surface::Cylinder { axis: z, point: [0.0; 3], radius: 10.0 });
    let a = 5.0 * tol / 10.0;
    for n in [2, 3] {
        let points: Vec<V3> = (0..n).map(|k| a * k as f64 / (n - 1) as f64).map(|t| [10.0 * t.cos(), 10.0 * t.sin(), 0.0]).collect();
        let m = meets(&format!("{n} points"), &plane, &cyl, &points, tol, "circle");
        let path = m.curve.drawn(m.points[m.points.len() - 1], &Watch::none());
        let length: f64 = path.windows(2).map(|w| norm(sub(w[1], w[0]))).sum();
        assert!(length <= 6.0 * tol, "{n} points: drawn {length} long");
    }
}

/// Surfaces that do not meet in a curve where the points are: an error, never a curve.
fn never_a_curve(name: &str, a: Surface, b: Surface, points: &[V3]) {
    let m = brep::meeting(&a, &b, points, 1e-4, 0.5, &Watch::none());
    assert!(
        m.is_err(),
        "{name}: a {} through {:?}",
        m.as_ref().map(|m| kind_name(&m.curve)).unwrap_or(""),
        m.as_ref().map(|m| m.points.clone()).unwrap_or_default()
    );
}

/// Concentric spheres of radius 5 and 6, points between them: they never meet.
#[test]
fn concentric_spheres_do_not_meet() {
    let s = |r: f64| Surface::Sphere { center: [0.0; 3], radius: r };
    never_a_curve("concentric spheres", s(5.0), s(6.0), &[[5.5, 0.0, 0.0], [0.0, 5.5, 0.0], [-5.5, 0.0, 0.0]]);
}

/// Parallel planes 1 apart, points between them: they never meet.
#[test]
fn parallel_planes_do_not_meet() {
    let p = |z: f64| Surface::Plane { origin: [0.0, 0.0, z], normal: [0.0, 0.0, 1.0] };
    never_a_curve("parallel planes", p(0.0), p(1.0), &[[0.0, 0.0, 0.5], [1.0, 0.0, 0.5]]);
}

/// Two coaxial cylinders of radius 5 and 6, points between them: they never meet.
#[test]
fn coaxial_cylinders_of_two_radii_do_not_meet() {
    let c = |r: f64| Surface::Cylinder { axis: [0.0, 0.0, 1.0], point: [0.0; 3], radius: r };
    never_a_curve("coaxial cylinders", c(5.0), c(6.0), &[[5.5, 0.0, 0.0], [0.0, 5.5, 3.0]]);
}

/// One plane given twice, points on it: they coincide, meeting in no curve.
#[test]
fn coincident_planes_do_not_meet_in_a_curve() {
    let p = Surface::Plane { origin: [0.0; 3], normal: [0.0, 0.0, 1.0] };
    let points = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 1.0, 0.0]];
    never_a_curve("coincident planes", p, p, &points);
    let w = Watch::none();
    assert_eq!(brep::meeting(&p, &p, &points, 1e-4, 0.5, &w).err(), Some(brep::Unmet::Same));
    // facing the other way: the same; moved by a little or turned by a little: two surfaces
    let q = Surface::Plane { origin: [0.0; 3], normal: [0.0, 0.0, -1.0] };
    assert_eq!(brep::meeting(&p, &q, &points, 1e-4, 0.5, &w).err(), Some(brep::Unmet::Same));
    for r in [
        Surface::Plane { origin: [0.0, 0.0, 1e-9], normal: [0.0, 0.0, 1.0] },
        Surface::Plane { origin: [0.0; 3], normal: normalize([1e-12, 0.0, 1.0]) },
    ] {
        assert_ne!(brep::meeting(&p, &r, &points, 1e-4, 0.5, &w).err(), Some(brep::Unmet::Same));
    }
}

/// One sphere, cylinder, cone or torus given twice with the same parameters, or facing the other way (the cylinder's
/// and torus's axes reversed, the cone's axis and half angle both negated): one surface, meeting itself in no curve.
#[test]
fn a_surface_given_twice_does_not_meet_itself() {
    let z = [0.0, 0.0, 1.0];
    let w = Watch::none();
    let cases = [
        (Surface::Sphere { center: [1.0, 2.0, 3.0], radius: 5.0 }, Surface::Sphere { center: [1.0, 2.0, 3.0], radius: 5.0 }),
        (Surface::Cylinder { axis: z, point: [0.0; 3], radius: 5.0 }, Surface::Cylinder { axis: neg(z), point: [0.0; 3], radius: 5.0 }),
        (Surface::Cone { axis: z, apex: [0.0; 3], half_angle: 0.6 }, Surface::Cone { axis: neg(z), apex: [0.0; 3], half_angle: -0.6 }),
        (
            Surface::Torus { axis: z, center: [0.0; 3], major: 6.0, minor: 2.0 },
            Surface::Torus { axis: neg(z), center: [0.0; 3], major: 6.0, minor: 2.0 },
        ),
    ];
    for (a, b) in cases {
        let points = [[5.0, 0.0, 0.0], [0.0, 5.0, 1.0]];
        assert_eq!(brep::meeting(&a, &b, &points, 1e-4, 0.5, &w).err(), Some(brep::Unmet::Same), "{:?}", a.kind());
    }
}

/// Two parallel cylinders of radius 5, 6 apart, crossing in two lines: the one near the points; and 10 apart,
/// touching along one: that line.
#[test]
fn parallel_cylinders_meet_in_the_line_near_the_points() {
    let tol = 1e-4;
    let c = |x: f64| Surface::Cylinder { axis: [0.0, 0.0, 1.0], point: [x, 0.0, 0.0], radius: 5.0 };
    let m = meets("crossing", &c(0.0), &c(6.0), &[[3.01, 4.0, 0.0], [2.99, 4.01, 7.0]], tol, "line");
    assert!(m.points.iter().all(|p| (p[0] - 3.0).abs() <= tol && (p[1] - 4.0).abs() <= tol), "{:?}", m.points);
    let m = meets("crossing, the other line", &c(0.0), &c(6.0), &[[3.01, -4.0, 0.0], [2.99, -4.01, 7.0]], tol, "line");
    assert!(m.points.iter().all(|p| (p[1] + 4.0).abs() <= tol), "{:?}", m.points);
    let m = meets("touching", &c(0.0), &c(10.0), &[[5.01, 0.0, 0.0], [4.99, 0.0, 7.0]], tol, "line");
    assert!(m.points.iter().all(|p| (p[0] - 5.0).abs() <= tol && p[1].abs() <= tol), "{:?}", m.points);
}

/// Coaxial pairs that meet in circles (sphere and plane, two spheres, sphere and torus, cone and plane square to its
/// axis, cone and a sphere on its axis), along a quarter of the circle: a circle on both; and a plane through a cone's
/// axis: a line, the one near the points.
#[test]
fn coaxial_surfaces_meet_in_circles() {
    let tol = 1e-4;
    let z = [0.0, 0.0, 1.0];
    let quarter = [0.0, 22.5, 45.0, 67.5, 90.0];
    // the sphere of radius 6.5 and the torus (6, 2) meet where r^2 - (r - 6)^2 = 12 r - 36 = 42.25 - 4
    let (tr, tz) = (74.25 / 12.0, (42.25f64 - (74.25f64 / 12.0).powi(2)).sqrt());
    let cases: Vec<(&str, Surface, Surface, f64, f64)> = vec![
        ("sphere and plane", Surface::Sphere { center: [0.0; 3], radius: 5.0 }, Surface::Plane { origin: [0.0, 0.0, 3.0], normal: z }, 4.0, 3.0),
        ("two spheres", Surface::Sphere { center: [0.0; 3], radius: 5.0 }, Surface::Sphere { center: [0.0, 0.0, 6.0], radius: 5.0 }, 4.0, 3.0),
        (
            "sphere and torus",
            Surface::Sphere { center: [0.0; 3], radius: 6.5 },
            Surface::Torus { axis: z, center: [0.0; 3], major: 6.0, minor: 2.0 },
            tr,
            tz,
        ),
        (
            "cone and plane",
            Surface::Cone { axis: z, apex: [0.0; 3], half_angle: 0.6 },
            Surface::Plane { origin: [0.0, 0.0, 7.0], normal: z },
            7.0 * 0.6f64.tan(),
            7.0,
        ),
        (
            "cone and sphere",
            Surface::Cone { axis: z, apex: [0.0; 3], half_angle: std::f64::consts::FRAC_PI_4 },
            Surface::Sphere { center: [0.0, 0.0, 5.0], radius: 5.0 },
            5.0,
            5.0,
        ),
    ];
    for (name, a, b, r, h) in &cases {
        assert!(a.distance([*r, 0.0, *h]).abs() < 1e-9 && b.distance([*r, 0.0, *h]).abs() < 1e-9, "{name}: the test's circle");
        meets(name, a, b, &arc_points(*r, *h, &quarter), tol, "circle");
    }
    let cone = Surface::Cone { axis: z, apex: [0.0; 3], half_angle: std::f64::consts::FRAC_PI_4 };
    let plane = Surface::Plane { origin: [0.0; 3], normal: [1.0, 0.0, 0.0] };
    let m = meets("a plane through a cone's axis", &cone, &plane, &[[0.01, 1.0, 1.0], [0.0, 3.01, 3.0], [-0.01, 5.0, 5.01]], tol, "line");
    assert!(m.points.iter().all(|p| (p[1] - p[2]).abs() <= 2.0 * tol && p[1] > 0.0), "{:?}", m.points);
}

/// A cone and a cylinder about one axis, the cylinder's given either way along it, and either surface first: the same
/// circle, drawn the same way through the same points.
#[test]
fn antiparallel_axes_meet_in_the_same_circle() {
    let tol = 1e-4;
    let z = [0.0, 0.0, 1.0];
    let cone = Surface::Cone { axis: z, apex: [0.0; 3], half_angle: 0.6 };
    let h = 4.0 / 0.6f64.tan();
    let points = arc_points(4.0, h, &[0.0, 30.0, 60.0, 90.0]);
    let paths: Vec<Vec<V3>> = [z, neg(z)]
        .iter()
        .flat_map(|&axis| {
            let cyl = Surface::Cylinder { axis, point: [0.0; 3], radius: 4.0 };
            [(cone, cyl), (cyl, cone)]
        })
        .map(|(a, b)| {
            let m = meets("cone and cylinder", &a, &b, &points, tol, "circle");
            m.curve.drawn(m.points[m.points.len() - 1], &Watch::none())
        })
        .collect();
    for p in &paths[1..] {
        assert_eq!(p.len(), paths[0].len());
        assert!(p.iter().zip(&paths[0]).all(|(q, r)| norm(sub(*q, *r)) <= tol), "{p:?} against {:?}", paths[0]);
    }
}

/// A plane tilted on a cylinder (an ellipse, met as a spline), its points given out of order along it: refused as
/// straying, or a curve on both surfaces at every eighth of each span.
#[test]
fn points_out_of_order_along_a_spline_stray_or_stay_on_both() {
    let tol = 1e-4;
    let cyl = Surface::Cylinder { axis: [0.0, 0.0, 1.0], point: [0.0; 3], radius: 5.0 };
    let plane = Surface::Plane { origin: [0.0, 0.0, 2.0], normal: normalize([1.0, 0.0, 2.0]) };
    let on = |a: f64| [5.0 * a.to_radians().cos(), 5.0 * a.to_radians().sin(), 2.0 - 2.5 * a.to_radians().cos()];
    for order in [vec![0, 30, 15, 45, 60, 90, 75, 120], vec![0, 60, 30, 90], vec![0, 90, 45, 135, 120, 180]] {
        let points: Vec<V3> = order.iter().map(|&a| on(a as f64)).collect();
        match brep::meeting(&plane, &cyl, &points, tol, 0.5, &Watch::none()) {
            Err(e) => assert_eq!(e, brep::Unmet::Strays, "{order:?}"),
            Ok(_) => {
                meets(&format!("{order:?}"), &plane, &cyl, &points, tol, "spline");
            }
        }
    }
}

/// A facet turned to face `n`.
fn facing(t: [V3; 3], n: V3) -> [V3; 3] {
    if dot(cross(sub(t[1], t[0]), sub(t[2], t[0])), n) < 0.0 { [t[0], t[2], t[1]] } else { t }
}

/// A plate (z from 0 to 1, its outer sides an `n`-sided prism of radius 3) with a hole of radius 1 through it, `n`
/// facets round. The top is one plane but for the facet on the hole's rim between corners 0 and 1, whose third
/// corner lies `apex` outside that chord; that facet's group has the surface `rim` (None: it is a facet). Labels:
/// top 0, bottom 1, the hole 2, the rim facet 3, the outer sides from 4.
fn plate_with_hole(n: usize, apex: f64, rim: Option<Surface>) -> (Soup, Vec<Option<Surface>>) {
    let (r, big, h) = (1.0, 3.0, 1.0);
    let ang = |i: usize| std::f64::consts::TAU * (i % n) as f64 / n as f64;
    let at = |rad: f64, i: usize, z: f64| -> V3 { [rad * ang(i).cos(), rad * ang(i).sin(), z] };
    let radial = |a: f64| -> V3 { [a.cos(), a.sin(), 0.0] };
    let mid = |i: usize| ang(i) + std::f64::consts::PI / n as f64;
    let z: V3 = [0.0, 0.0, 1.0];
    let mut soup = Soup::default();
    for i in 0..n {
        let (a0, a1, b0, b1) = (at(r, i, h), at(r, i + 1, h), at(big, i, h), at(big, i + 1, h));
        if i == 0 {
            let m = scale(add(a0, a1), 0.5);
            let q = add(m, scale(radial(mid(0)), apex));
            soup.tri(facing([q, a0, a1], z), 3);
            for t in [[q, b0, a0], [q, b1, b0], [q, a1, b1]] {
                soup.tri(facing(t, z), 0);
            }
        } else {
            soup.tri(facing([a0, b0, b1], z), 0);
            soup.tri(facing([a0, b1, a1], z), 0);
        }
        let (c0, c1, d0, d1) = (at(r, i, 0.0), at(r, i + 1, 0.0), at(big, i, 0.0), at(big, i + 1, 0.0));
        soup.tri(facing([c0, d0, d1], scale(z, -1.0)), 1);
        soup.tri(facing([c0, d1, c1], scale(z, -1.0)), 1);
        let inward = scale(radial(mid(i)), -1.0);
        soup.tri(facing([c0, c1, a1], inward), 2);
        soup.tri(facing([c0, a1, a0], inward), 2);
        soup.tri(facing([d0, d1, b1], radial(mid(i))), 4 + i);
        soup.tri(facing([d0, b1, b0], radial(mid(i))), 4 + i);
    }
    let mut surfaces = vec![
        Some(Surface::Plane { origin: [0.0, 0.0, h], normal: z }),
        Some(Surface::Plane { origin: [0.0; 3], normal: scale(z, -1.0) }),
        Some(Surface::Cylinder { axis: z, point: [0.0; 3], radius: r }),
        rim,
    ];
    surfaces.extend((0..n).map(|i| Some(Surface::Plane { origin: at(big, i, 0.0), normal: radial(mid(i)) })));
    (soup, surfaces)
}

/// The written solid read back and measured: closed, its face count, no gap, and its volume the mesh's to `rel`.
fn reads_back_whole(b: &brep::Brep, soup: &Soup, name: &str, rel: f64) {
    let text = step::write(b, name);
    let v = measured(&text, name, b.faces.len());
    let want = soup.volume6() / 6.0;
    assert!((v - want).abs() <= rel * want, "{name}: volume {v} against the mesh's {want}");
}

/// A facet on the rim of a hole whose third corner lies nearer the rim's chord than the rim's arc bulges (half its
/// sagitta): the arc that becomes the facet's edge with the hole must not cross the facet's other two edges. The
/// facet's loop encloses its triangle, counter-clockwise from outside, and the solid reads back whole. (The same fault
/// shows as an arc taken the long way round the facet's third corner, or as the arc bulging past the facet's other
/// side when that side is an arc too.)
#[test]
#[ignore = "fault: a facet's side drawn as its curved neighbour's arc bulges past the facet's opposite corner, so the facet's loop crosses itself and runs against its normal"]
fn a_facet_nearer_its_rim_than_the_rim_bulges_keeps_a_simple_loop() {
    let n = 32;
    let sagitta = 1.0 - (std::f64::consts::PI / n as f64).cos();
    let (soup, surfaces) = plate_with_hole(n, 0.5 * sagitta, None);
    let b = built(&soup, &surfaces).unwrap();
    valid(&b).unwrap();
    // the hole a true cylinder: less than the mesh's by its chords' segments, 6.5e-4 of the plate
    reads_back_whole(&b, &soup, "a facet on the rim", 2e-3);
}

/// Two cylinders whose axes are a little apart in direction meet along two nearly straight curves. A closed border
/// whose points go out along one of them and come back (a group of a few facets between the two, at a mesh too coarse
/// to tell them apart) bounds no area there: no curve, not one retracing itself.
#[test]
#[ignore = "fault: points that run out along the curve two surfaces meet in and back again give a closed B-spline that retraces itself, a face of no area"]
fn points_out_and_back_along_where_two_cylinders_meet_are_no_curve() {
    let a = Surface::Cylinder {
        axis: [0.9995615189344408, 0.0272869632819683, 0.01149745625440805],
        point: [-36.29866899383543, -0.2983574078700611, 2.77223310307305],
        radius: 3.697723740898,
    };
    let b = Surface::Cylinder {
        axis: [0.9999999964421104, 6.011682966290054e-06, 8.414059007285388e-05],
        point: [-395.970422946969, -0.001567764363426564, 1.693991380867334],
        radius: 4.775799809114154,
    };
    let (p, r) = ([-37.170589447021484, -1.862272024154663, 6.123994827270508], [-35.69916534423828, -1.8625370264053345, 6.123881816864014]);
    let m = brep::meeting(&a, &b, &[p, r, p], 1e-3, 0.5, &Watch::none());
    let drawn = m.map(|m| {
        let path = m.curve.drawn(m.points[m.points.len() - 1], &Watch::none());
        (kind_name(&m.curve), path.windows(2).map(|w| norm(sub(w[1], w[0]))).sum::<f64>())
    });
    assert!(drawn.is_err(), "a curve out and back: {drawn:?}");
}

/// A spindle torus (major radius below the minor) cut by a plane across its axis at 38 degrees, at three points
/// round a curve 0.8 across, given a tolerance of 0.013: the plane meets the torus in no circle, and the circle
/// through the three points leaves the torus by 1.6 x the tolerance between them. The curve given is within the
/// tolerance of both surfaces all along, as a B-spline is.
#[test]
#[ignore = "fault: a circle through the points two surfaces meet at is taken where it leaves one of them by more than the tolerance between the points"]
fn a_plane_across_a_spindle_torus_meets_it_within_the_tolerance() {
    let torus = Surface::Torus {
        axis: [3.220770223839236E-1, 9.27515870059022E-1, -1.896857992601478E-1],
        center: [4.626593380754939E1, 7.780515200259289E1, 6.473115226534856E1],
        major: 5.007752529552611E1,
        minor: 7.226694796908447E1,
    };
    let plane =
        Surface::Plane { origin: [32.557316, 23.144901, 80.881104], normal: [7.195012486043475E-1, 6.510064789409725E-1, 2.418853398485777E-1] };
    let pts = [[33.372631, 22.636391, 79.824501], [32.531437, 23.662117, 79.566055], [32.557316, 23.144901, 80.881104]];
    let tol = 0.013;
    let m = brep::meeting(&torus, &plane, &pts, tol, 0.5, &Watch::none()).unwrap();
    let path = m.curve.drawn(m.points[m.points.len() - 1], &Watch::none());
    let off = path.iter().map(|q| torus.distance(*q).abs().max(plane.distance(*q).abs())).fold(0.0, f64::max);
    assert!(off <= tol, "{} drawn {off:.3e} off a surface, past {tol}", kind_name(&m.curve));
}

// ---------------------------------------------------------------------------------------------------------------------
// Hardening: the model's own check (Brep::faults), and the writer, whatever model it is given

/// A cylinder of radius 5 along z on a cap at z = 0, its top a plane tilted to z = 10 + 0.3 x: its top edge an
/// ellipse, a cubic B-spline; its side in two halves meeting along two rulings of three points (degree 1 polylines).
fn tilted_cylinder() -> brep::Brep {
    let (r, n) = (5.0, 32);
    let at = |i: usize, level: usize| {
        let a = std::f64::consts::TAU * (i % n) as f64 / n as f64;
        let (x, y) = (r * a.cos(), r * a.sin());
        [x, y, [0.0, 0.5, 1.0][level] * (10.0 + 0.3 * x)]
    };
    let mut soup = Soup::default();
    let side = |i: usize| if i < n / 2 { 1 } else { 2 };
    for i in 0..n {
        for level in 0..2 {
            let (a, b, c, d) = (at(i, level), at(i + 1, level), at(i + 1, level + 1), at(i, level + 1));
            soup.tri([a, b, c], side(i));
            soup.tri([a, c, d], side(i));
        }
        soup.tri([[0.0; 3], at(i + 1, 0), at(i, 0)], 0);
        soup.tri([[0.0, 0.0, 10.0], at(i, 2), at(i + 1, 2)], 3);
    }
    let soup = soup.outward();
    let z = [0.0, 0.0, 1.0];
    let cyl = Some(Surface::Cylinder { axis: z, point: [0.0; 3], radius: r });
    let top = normalize([-0.3, 0.0, 1.0]);
    let surfaces =
        [Some(Surface::Plane { origin: [0.0; 3], normal: neg(z) }), cyl, cyl, Some(Surface::Plane { origin: [0.0, 0.0, 10.0], normal: top })];
    built(&soup, &surfaces).unwrap()
}

/// The solids the tests build of each kind of face and edge: a box, a cylinder with caps (its side seamed in the
/// file), a cone to its apex, a sphere and a torus whole, a cube with a cavity, and a cylinder cut on the slant (a
/// B-spline and polylines).
fn shapes() -> Vec<(&'static str, brep::Brep)> {
    let cube = built(&cube_soup([0.0; 3], 1.0, 0, &[]), &cube_planes([0.0; 3], 1.0)).unwrap();
    let (r, h, z) = (5.0, 10.0, [0.0, 0.0, 1.0]);
    let cylinder = {
        let soup = revolve(&[(0.0, 0.0), (r, 0.0), (r, h), (0.0, h)], 32, false, &|k, _| k);
        let surfaces = [
            Some(Surface::Plane { origin: [0.0; 3], normal: neg(z) }),
            Some(Surface::Cylinder { axis: z, point: [0.0; 3], radius: r }),
            Some(Surface::Plane { origin: [0.0, 0.0, h], normal: z }),
        ];
        built(&soup, &surfaces).unwrap()
    };
    let cone = {
        let soup = revolve(&[(0.0, 0.0), (r, h), (0.0, h)], 32, false, &|k, _| k);
        let surfaces =
            [Some(Surface::Cone { axis: z, apex: [0.0; 3], half_angle: (r / h).atan() }), Some(Surface::Plane { origin: [0.0, 0.0, h], normal: z })];
        built(&soup, &surfaces).unwrap()
    };
    let sphere = {
        let m = 12;
        let profile: Vec<(f64, f64)> = (0..=m)
            .map(|j| {
                let a = -std::f64::consts::FRAC_PI_2 + std::f64::consts::PI * j as f64 / m as f64;
                if j == 0 || j == m { (0.0, 10.0 * a.sin()) } else { (10.0 * a.cos(), 10.0 * a.sin()) }
            })
            .collect();
        built(&revolve(&profile, 24, false, &|_, _| 0), &[Some(Surface::Sphere { center: [0.0; 3], radius: 10.0 })]).unwrap()
    };
    let torus = {
        let profile: Vec<(f64, f64)> =
            (0..12).map(|j| std::f64::consts::TAU * j as f64 / 12.0).map(|a| (10.0 + 3.0 * a.cos(), 3.0 * a.sin())).collect();
        built(&revolve(&profile, 24, true, &|_, _| 0), &[Some(Surface::Torus { axis: z, center: [0.0; 3], major: 10.0, minor: 3.0 })]).unwrap()
    };
    let (soup, surfaces) = hollow_cube();
    let hollow = built(&soup, &surfaces).unwrap();
    vec![
        ("box", cube),
        ("cylinder", cylinder),
        ("cone", cone),
        ("sphere", sphere),
        ("torus", torus),
        ("hollow", hollow),
        ("tilted", tilted_cylinder()),
    ]
}

/// The solids the tests build have no faults, and are written whole: nothing left out of their files.
#[test]
fn built_solids_have_no_faults_and_lose_nothing_written() {
    for (name, b) in shapes() {
        assert_eq!(b.faults(&Watch::none()).unwrap(), vec![], "{name}");
        let (text, seams, omitted) = step::write_reported(&b, name);
        assert!(omitted.is_empty(), "{name}: {omitted}");
        assert_eq!((text.clone(), seams), step::write_with_seams(&b, name), "{name}");
        assert_eq!(omitted.to_string(), "", "{name}");
        if name == "tilted" {
            let degrees: Vec<usize> =
                b.edges.iter().filter_map(|e| if let brep::EdgeCurve::BSpline { degree, .. } = e.curve { Some(degree) } else { None }).collect();
            assert!(degrees.contains(&3) && degrees.contains(&1), "{name}: B-splines of degrees {degrees:?}");
        }
    }
}

/// What makes a STEP file one a reader takes, checked on the text: no number that is not one, no empty list where
/// STEP asks one member, every entity referenced defined once; and it reads back.
fn step_ok(text: &str) -> Result<(), String> {
    for bad in ["NaN", "inf,", "inf)", "'',()", "(,", ",)", ",,"] {
        if let Some(at) = text.find(bad) {
            let line = text[..at].rsplit('\n').next().unwrap_or("");
            return Err(format!("{bad:?} in {line}..."));
        }
    }
    let mut defined = std::collections::HashSet::new();
    let mut referenced = Vec::new();
    let data = text.split("DATA;").nth(1).ok_or("no DATA section")?;
    for line in data.lines().filter(|l| l.starts_with('#')) {
        let (id, body) = line.split_once('=').ok_or(format!("no '=' in {line}"))?;
        if !defined.insert(id[1..].parse::<usize>().map_err(|e| format!("{line}: {e}"))?) {
            return Err(format!("{id} defined twice"));
        }
        let mut rest = body;
        while let Some(i) = rest.find('#') {
            rest = &rest[i + 1..];
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            referenced.push(digits.parse::<usize>().map_err(|e| format!("{line}: {e}"))?);
        }
    }
    if let Some(r) = referenced.iter().find(|r| !defined.contains(r)) {
        return Err(format!("#{r} referenced, never defined"));
    }
    step::read(text).map(|_| ())
}

/// A small deterministic generator (xorshift64*): the same mutations on every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// The frame of a face's surface (a patch's has none).
fn frame_mut(s: &mut brep::FaceSurface) -> Option<&mut brep::Frame> {
    use brep::FaceSurface::*;
    match s {
        Plane { frame } | Cylinder { frame, .. } | Cone { frame, .. } | Sphere { frame, .. } | Torus { frame, .. } => Some(frame),
        BSpline { .. } => None,
    }
}

/// One change to a solid that breaks what `Brep::faults` checks: its name, and the faults that may say so. None
/// where the solid has nothing it could change.
fn mutate(b: &mut brep::Brep, kind: usize, rng: &mut Rng) -> Option<(&'static str, &'static [&'static str])> {
    use brep::{EdgeCurve, FaceSurface};
    let (nv, ne, nf, ns) = (b.vertices.len(), b.edges.len(), b.faces.len(), b.shells.len());
    let splines: Vec<usize> = (0..ne).filter(|&e| matches!(b.edges[e].curve, EdgeCurve::BSpline { .. })).collect();
    let rounds: Vec<usize> = (0..nf).filter(|&f| !matches!(b.faces[f].surface, FaceSurface::Plane { .. })).collect();
    let with_loops: Vec<usize> = (0..nf).filter(|&f| !b.faces[f].loops.is_empty()).collect();
    let pick = |rng: &mut Rng, of: &[usize]| (!of.is_empty()).then(|| of[rng.below(of.len())]);
    Some(match kind {
        0 | 1 => {
            if nv == 0 {
                return None;
            }
            let v = rng.below(nv);
            b.vertices[v][rng.below(3)] = if kind == 0 { f64::NAN } else { f64::INFINITY };
            ("vertex not finite", &["Vertex"])
        }
        2 | 3 => {
            let f = pick(rng, &rounds)?;
            let x = if kind == 2 { 0.0 } else { -1.0 };
            match &mut b.faces[f].surface {
                FaceSurface::Cylinder { radius, .. } | FaceSurface::Sphere { radius, .. } => *radius = x,
                FaceSurface::Cone { radius, .. } => *radius = -1.0,
                FaceSurface::Torus { minor, .. } => *minor = x,
                FaceSurface::Plane { .. } | FaceSurface::BSpline { .. } => return None,
            }
            ("radius 0 or negative", &["Surface"])
        }
        4 => {
            let f = rng.below(nf);
            frame_mut(&mut b.faces[f].surface)?.axis = [0.0; 3];
            ("axis of no length", &["Surface"])
        }
        5 => {
            let f = rng.below(nf);
            let fr = frame_mut(&mut b.faces[f].surface)?;
            fr.ref_dir = fr.axis;
            ("reference direction along the axis", &["Surface"])
        }
        6 => {
            if ne == 0 {
                return None;
            }
            b.edges[rng.below(ne)].start = nv + 5;
            ("edge's vertex out of range", &["EdgeVertex"])
        }
        7 => {
            let f = pick(rng, &with_loops)?;
            let l = rng.below(b.faces[f].loops.len());
            let k = rng.below(b.faces[f].loops[l].len());
            b.faces[f].loops[l][k].0 = ne + 3;
            ("loop's edge out of range", &["Loop"])
        }
        8 => {
            b.faces[rng.below(nf)].shell = ns + 1;
            ("face's shell out of range", &["FaceShell"])
        }
        9 => {
            b.shells[rng.below(ns)].body = b.bodies + 2;
            ("shell's body out of range", &["Shell", "Body", "FaceShell"])
        }
        10 => {
            let f = pick(rng, &with_loops)?;
            let l = rng.below(b.faces[f].loops.len());
            b.faces[f].loops[l].clear();
            ("loop emptied", &["Loop"])
        }
        11 => {
            b.faces.remove(rng.below(nf));
            ("face removed", &["EdgeUse", "Shell", "FacetFace", "Demotion", "Whole"])
        }
        12..=15 => {
            let e = pick(rng, &splines)?;
            let EdgeCurve::BSpline { degree, knots, .. } = &mut b.edges[e].curve else { return None };
            match kind {
                12 => knots.reverse(),
                13 => {
                    knots.pop();
                }
                14 => *degree = 0,
                _ => *degree = 7,
            }
            ("B-spline record broken", &["Curve"])
        }
        16 => {
            b.bodies += 1;
            ("a body more than its shells make", &["Body", "Bodies"])
        }
        17 => {
            b.bodies = 0;
            ("no bodies", &["Shell", "Bodies"])
        }
        18 | 19 => {
            b.tolerance = if kind == 18 { 0.0 } else { f64::NAN };
            ("tolerance not positive", &["Tolerance"])
        }
        20 => {
            if ne == 0 {
                return None;
            }
            match &mut b.edges[rng.below(ne)].curve {
                EdgeCurve::Line { origin, .. } => origin[rng.below(3)] = f64::NAN,
                EdgeCurve::Circle { radius, .. } => *radius = f64::INFINITY,
                EdgeCurve::BSpline { control, .. } => control[0][rng.below(3)] = f64::NAN,
            }
            ("curve not finite", &["Curve"])
        }
        _ => {
            if ne == 0 {
                return None;
            }
            match &mut b.edges[rng.below(ne)].curve {
                EdgeCurve::Line { dir, .. } => *dir = [0.0; 3],
                EdgeCurve::Circle { frame, .. } => frame.ref_dir = frame.axis,
                EdgeCurve::BSpline { knots, .. } => knots.iter_mut().for_each(|k| *k = 0.0),
            }
            ("curve's direction or knots degenerate", &["Curve"])
        }
    })
}

/// Single mutations of the solids the tests build, a few hundred: the writer never panics and always writes a file
/// a reader takes (no number that is not one, no empty list, every reference defined), leaving out what it says it
/// left out and only when the mutation broke something it writes; the model's own check finds every one.
#[test]
fn mutated_solids_are_written_as_valid_step_and_their_faults_found() {
    const KINDS: usize = 22;
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut runs = 0;
    // what a file holds: edges, loops, faces, shells and solids
    let counts = |text: &str| {
        ["EDGE_CURVE(", "EDGE_LOOP(", "ADVANCED_FACE(", "CLOSED_SHELL('',(", "MANIFOLD_SOLID_BREP(", "BREP_WITH_VOIDS("]
            .map(|what| text.matches(what).count())
    };
    for (name, original) in shapes() {
        let (plain, _, none) = step::write_reported(&original, name);
        assert!(none.is_empty(), "{name}");
        let whole = counts(&plain);
        for kind in 0..KINDS {
            for _ in 0..3 {
                let mut b = clone(&original);
                let Some((what, kinds)) = mutate(&mut b, kind, &mut rng) else { continue };
                runs += 1;
                let faults = b.faults(&Watch::none()).unwrap();
                let named: Vec<String> = faults.iter().map(|f| format!("{f:?}").split('(').next().unwrap_or("").to_string()).collect();
                assert!(named.iter().any(|n| kinds.contains(&n.as_str())), "{name}, {what}: faults {faults:?}, wanted one of {kinds:?}");
                step_ok(&step::write_without_seams(&b, name)).unwrap_or_else(|e| panic!("{name}, {what} (no seams): {e}"));
                let (text, _, omitted) = step::write_reported(&b, name);
                step_ok(&text).unwrap_or_else(|e| panic!("{name}, {what}: {e}"));
                // what the file holds is what the solid has, less what was left out
                let n = counts(&text);
                assert_eq!(n[2], b.faces.len() - omitted.faces, "{name}, {what}: {omitted:?}");
                assert_eq!(n[3], b.shells.len() - omitted.shells, "{name}, {what}: {omitted:?}");
                assert_eq!(n[4] + n[5], b.bodies - omitted.bodies.min(b.bodies), "{name}, {what}: {omitted:?}");
                assert_eq!(omitted.no_solid, n[4] + n[5] == 0, "{name}, {what}: {omitted:?}");
                assert_eq!(omitted.tolerance, kind == 18 || kind == 19, "{name}, {what}: {omitted:?}");
                // something left out exactly when the file holds less than the solid's own did (but for a face
                // taken away, which leaves out no other, and a body added, which has nothing to write)
                let o = omitted;
                let left_out = o.edges + o.loops + o.faces + o.shells + o.bodies + o.curves + o.surfaces > 0 || o.no_solid;
                match kind {
                    // a face taken away: the others written, its shell and body too unless it was their only one
                    11 => assert_eq!((o.faces + o.loops + o.edges, left_out), (0, n[3] < whole[3]), "{name}, {what}: {o:?}"),
                    16 => assert_eq!((o.bodies, n), (1, whole), "{name}, {what}"),
                    _ => assert_eq!(left_out, n != whole, "{name}, {what}: {o:?}, {n:?} of {whole:?}"),
                }
                assert_eq!(o.is_empty(), o.to_string().is_empty(), "{name}, {what}");
            }
        }
    }
    assert!(runs >= 300, "{runs} mutations");
}

/// A copy of a solid (Brep has no Clone: the tests copy it field by field).
fn clone(b: &brep::Brep) -> brep::Brep {
    use brep::{Edge, EdgeCurve, Face, FaceSurface};
    let curve = |c: &EdgeCurve| match c {
        EdgeCurve::Line { origin, dir, length } => EdgeCurve::Line { origin: *origin, dir: *dir, length: *length },
        EdgeCurve::Circle { frame, radius } => EdgeCurve::Circle { frame: *frame, radius: *radius },
        EdgeCurve::BSpline { degree, control, knots } => EdgeCurve::BSpline { degree: *degree, control: control.clone(), knots: knots.clone() },
    };
    let surface = |s: &FaceSurface| match s {
        FaceSurface::Plane { frame } => FaceSurface::Plane { frame: *frame },
        FaceSurface::Cylinder { frame, radius } => FaceSurface::Cylinder { frame: *frame, radius: *radius },
        FaceSurface::Cone { frame, radius, half_angle } => FaceSurface::Cone { frame: *frame, radius: *radius, half_angle: *half_angle },
        FaceSurface::Sphere { frame, radius } => FaceSurface::Sphere { frame: *frame, radius: *radius },
        FaceSurface::Torus { frame, major, minor } => FaceSurface::Torus { frame: *frame, major: *major, minor: *minor },
        FaceSurface::BSpline { degree, count, control, knots } => {
            FaceSurface::BSpline { degree: *degree, count: *count, control: control.clone(), knots: knots.clone() }
        }
    };
    brep::Brep {
        tolerance: b.tolerance,
        bodies: b.bodies,
        shells: b.shells.clone(),
        vertices: b.vertices.clone(),
        edges: b.edges.iter().map(|e| Edge { start: e.start, end: e.end, curve: curve(&e.curve) }).collect(),
        faces: b
            .faces
            .iter()
            .map(|f| Face {
                surface: surface(&f.surface),
                same_sense: f.same_sense,
                loops: f.loops.clone(),
                body: f.body,
                shell: f.shell,
                fit: f.fit,
            })
            .collect(),
        demoted: b.demoted,
        demotions: b.demotions.clone(),
        mesh_volume: b.mesh_volume,
        facet_face: b.facet_face.clone(),
    }
}

/// The writer on a solid with what it cannot write: each left out (the least that keeps the file valid STEP),
/// counted, and the file read back.
#[test]
fn the_writer_leaves_out_what_it_cannot_write_and_says_so() {
    use brep::FaceSurface;
    let cube = || built(&cube_soup([0.0; 3], 1.0, 0, &[]), &cube_planes([0.0; 3], 1.0)).unwrap();
    let written = |b: &brep::Brep, name: &str| {
        let (text, _, omitted) = step::write_reported(b, name);
        step_ok(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
        (text, omitted)
    };
    // a coordinate not a number: the three edges at the vertex, the three faces round it (their one loop each)
    let mut b = cube();
    b.vertices[0][0] = f64::NAN;
    let (_, o) = written(&b, "nan");
    assert_eq!((o.not_finite, o.edges, o.loops, o.faces, o.shells, o.bodies), (1, 3, 3, 3, 0, 0), "{o:?}");
    // a face of no loop on a plane, and a face naming a shell the solid has not: those faces alone
    let mut b = cube();
    b.faces[0].loops.clear();
    b.faces[1].shell = 9;
    let (text, o) = written(&b, "faces");
    assert_eq!((o.faces, o.loops, text.matches("ADVANCED_FACE(").count()), (2, 0, 4), "{o:?}");
    // no solid left: the representation holds its placement alone
    let mut b = cube();
    b.bodies = 0;
    let (text, o) = written(&b, "none");
    assert!(o.no_solid && o.shells == 1 && text.contains("ADVANCED_BREP_SHAPE_REPRESENTATION('',(#"), "{o:?}");
    assert!(!text.contains("MANIFOLD_SOLID_BREP") && o.to_string().contains("every solid"), "{o}");
    // a shell with no face left: its solid too
    let mut b = cube();
    b.faces.iter_mut().for_each(|f| f.loops.clear());
    let (_, o) = written(&b, "empty");
    assert_eq!((o.faces, o.shells, o.bodies, o.no_solid), (6, 1, 1, true), "{o:?}");
    // a tolerance of no size: the file's uncertainty 1e-6
    let mut b = cube();
    b.tolerance = -1.0;
    let (text, o) = written(&b, "tol");
    assert!(o.tolerance && o.not_finite == 0 && text.contains("LENGTH_MEASURE(1.000000000000000E-6)"), "{o:?}");
    // a radius of no size, a cone opening the wrong way, a torus inside out
    for (k, s) in [
        FaceSurface::Cylinder { frame: brep::Frame::new([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]), radius: 0.0 },
        FaceSurface::Cone { frame: brep::Frame::new([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]), radius: -2.0, half_angle: 0.5 },
        FaceSurface::Cone { frame: brep::Frame::new([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]), radius: 2.0, half_angle: 2.0 },
        FaceSurface::Torus { frame: brep::Frame::new([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]), major: 3.0, minor: -1.0 },
    ]
    .into_iter()
    .enumerate()
    {
        let mut b = cube();
        b.faces[2].surface = s;
        let (_, o) = written(&b, "surface");
        assert_eq!((o.surfaces, o.faces), (1, 1), "{k}: {o:?}");
    }
    // a B-spline record STEP refuses: an inner knot more often than the degree allows, too few control points
    for (degree, knots) in [(1, vec![0.0, 0.0, 0.5, 0.5, 1.0, 1.0]), (3, vec![0.0, 0.0, 1.0, 1.0])] {
        let mut b = cube();
        let (a, z) = (b.vertices[b.edges[0].start], b.vertices[b.edges[0].end]);
        let mid = scale(add(a, z), 0.5);
        let control = if degree == 1 { vec![a, mid, mid, z] } else { vec![a, z] };
        b.edges[0].curve = brep::EdgeCurve::BSpline { degree, control, knots };
        let (_, o) = written(&b, "spline");
        assert_eq!((o.curves, o.edges, o.loops, o.faces), (1, 1, 2, 2), "degree {degree}: {o:?}");
    }
    // a name with nothing a STEP string holds as it is
    let (text, o) = written(&cube(), "'\\'");
    assert!(o.is_empty() && text.contains("PRODUCT('solid','solid',") && text.contains("FILE_NAME('solid.step',"), "{o:?}");
}

/// A painting whose groups share facets, or name one the mesh has not, as a caller may hand the builder: a solid
/// (each facet the first group's) or an error, never a panic.
#[test]
fn groups_sharing_facets_or_naming_none_are_built_or_refused() {
    let soup = cube_soup([0.0; 3], 1.0, 0, &[]);
    let surfaces = cube_planes([0.0; 3], 1.0);
    let mut painted = hand(&soup.labels, &surfaces);
    // the first group's facets in the second too (before, the second took them and the first face had none)
    let first = painted.groups[0].tris.clone();
    painted.groups[1].tris.extend(first);
    let b = brep::build(&soup.mesh(), &painted).unwrap();
    assert_eq!((b.surface_faces(), b.faults(&Watch::none()).unwrap()), (6, vec![]));
    // a group the same as the first (before, the first face was left with no facet: a panic)
    let mut twice = hand(&soup.labels, &surfaces);
    twice.groups[1].tris = twice.groups[0].tris.clone();
    twice.groups[1].surface = twice.groups[0].surface;
    let b = brep::build(&soup.mesh(), &twice).unwrap();
    assert_eq!((b.surface_faces(), b.faults(&Watch::none()).unwrap()), (5, vec![]));
    painted.groups[2].tris.push(soup.count() + 7);
    let err = brep::build(&soup.mesh(), &painted).err().expect("a facet the mesh has not");
    assert!(err.contains("facet the mesh has not"), "{err}");
}

/// A frustum and a conical hole (through a cylinder) whose cone is painted with its axis pointing away from the face:
/// the face lies on the cone's other nappe. Built at half angles 30 and 60 degrees, each is valid, reads back closed
/// and holds the mesh's volume: the face placed on the cone round the axis reversed, its sense the surface's there (a
/// sense taken against the given nappe's normal is wrong past 45 degrees, and the volume shows it).
#[test]
fn a_cone_face_on_the_nappe_its_axis_points_away_from_is_built_facing_its_way() {
    let z = [0.0, 0.0, 1.0];
    for degrees in [30.0f64, 60.0] {
        let tan = degrees.to_radians().tan();
        // radius 10 at z = 0 to 5 at z = 5 / tan, the apex at 10 / tan; the axis up, away from the face below the apex
        let (top, apex) = (5.0 / tan, 10.0 / tan);
        let cone = Some(Surface::Cone { axis: z, apex: [0.0, 0.0, apex], half_angle: degrees.to_radians() });
        let frustum = revolve(&[(0.0, 0.0), (10.0, 0.0), (5.0, top), (0.0, top)], 96, false, &|k, _| k);
        let hole = revolve(&[(10.0, 0.0), (15.0, 0.0), (15.0, top), (5.0, top)], 96, true, &|k, _| k);
        let cases = [
            (
                "frustum",
                frustum,
                vec![Some(Surface::Plane { origin: [0.0; 3], normal: neg(z) }), cone, Some(Surface::Plane { origin: [0.0, 0.0, top], normal: z })],
            ),
            (
                "conical hole",
                hole,
                vec![
                    Some(Surface::Plane { origin: [0.0; 3], normal: neg(z) }),
                    Some(Surface::Cylinder { axis: z, point: [0.0; 3], radius: 15.0 }),
                    Some(Surface::Plane { origin: [0.0, 0.0, top], normal: z }),
                    cone,
                ],
            ),
        ];
        for (what, soup, surfaces) in cases {
            let name = format!("{what} at {degrees} degrees");
            let b = built(&soup, &surfaces).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!((b.surface_faces(), b.demoted), (surfaces.len(), 0), "{name}");
            reads_back_whole(&b, &soup, &name, 2e-3);
        }
    }
}

/// A unit cube whose edge where its top (z = 1) meets its side y = 0 is chamfered by a strip `eps` wide, its six
/// facets along it painted alternately on the side and the top, the third left unpainted: built, the strip's corners
/// go onto the edge where both planes meet, so that facet's corners lie along a line, to the rounding of where they
/// were moved, their cross product far below 1e-14. Its face's plane holds them, and the solid reads back closed
/// with the cube's volume, as it stands and turned (about y, then z). (Turned, with a normal of at least 1e-14 asked
/// of their cross product, the plane z = 1 through one corner missed the others, and no solid was built: "a facet's
/// corner is off its own plane".)
#[test]
fn a_facet_whose_corners_lie_along_a_line_has_a_plane_through_them() {
    for turned in [true, false] {
        let name = if turned { "turned" } else { "as it stands" };
        let eps = 1e-4;
        let (ca, sa, cb, sb) = (0.5f64.cos(), 0.5f64.sin(), 0.3f64.cos(), 0.3f64.sin());
        let turn = |p: V3| {
            if !turned {
                return p;
            }
            let q = [ca * p[0] + sa * p[2], p[1], -sa * p[0] + ca * p[2]];
            [cb * q[0] - sb * q[1], sb * q[0] + cb * q[1], q[2]]
        };
        let centre = [0.5; 3];
        let mut soup = Soup::default();
        // each facet the way round that faces away from the cube's centre
        let mut tri = |t: [V3; 3], label: usize| {
            let n = cross(sub(t[1], t[0]), sub(t[2], t[0]));
            let mid = scale(add(add(t[0], t[1]), t[2]), 1.0 / 3.0);
            let t = if dot(n, sub(mid, centre)) > 0.0 { t } else { [t[0], t[2], t[1]] };
            soup.tri(t.map(turn), label);
        };
        let mut fan = |poly: &[V3], label: usize| {
            let c = scale(poly.iter().fold([0.0; 3], |s, p| add(s, *p)), 1.0 / poly.len() as f64);
            for k in 0..poly.len() {
                tri([c, poly[k], poly[(k + 1) % poly.len()]], label);
            }
        };
        let xs = [0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0];
        let up: Vec<V3> = xs.iter().map(|&x| [x, eps, 1.0]).collect();
        let low: Vec<V3> = xs.iter().map(|&x| [x, 0.0, 1.0 - eps]).collect();
        let (top, side, bottom, back, x0, x1) = (0, 1, 2, 3, 4, 5);
        fan(&[up[0], up[1], up[2], up[3], [1.0, 1.0, 1.0], [0.0, 1.0, 1.0]], top);
        fan(&[low[0], low[1], low[2], low[3], [1.0, 0.0, 0.0], [0.0, 0.0, 0.0]], side);
        fan(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]], bottom);
        fan(&[[0.0, 1.0, 0.0], [1.0, 1.0, 0.0], [1.0, 1.0, 1.0], [0.0, 1.0, 1.0]], back);
        fan(&[[0.0, 0.0, 0.0], low[0], up[0], [0.0, 1.0, 1.0], [0.0, 1.0, 0.0]], x0);
        fan(&[[1.0, 0.0, 0.0], low[3], up[3], [1.0, 1.0, 1.0], [1.0, 1.0, 0.0]], x1);
        let strip = [(up[0], low[0], low[1], side), (up[0], low[1], up[1], top), (up[1], low[1], low[2], usize::MAX)];
        let strip = strip.into_iter().chain([(up[1], low[2], up[2], side), (up[2], low[2], low[3], top), (up[2], low[3], up[3], side)]);
        for (a, b, c, label) in strip {
            tri([a, b, c], label);
        }
        let plane = |o: V3, n: V3| Some(Surface::Plane { origin: turn(o), normal: turn(n) });
        let surfaces = [
            plane([0.0, 0.0, 1.0], [0.0, 0.0, 1.0]),
            plane([0.0; 3], [0.0, -1.0, 0.0]),
            plane([0.0; 3], [0.0, 0.0, -1.0]),
            plane([0.0, 1.0, 0.0], [0.0, 1.0, 0.0]),
            plane([0.0; 3], [-1.0, 0.0, 0.0]),
            plane([1.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
        ];
        let b = built(&soup, &surfaces).unwrap_or_else(|e| panic!("{name}: {e}"));
        // the strip's facets on the side or the top are faces of their own on its plane, apart from it: kept
        assert_eq!((b.facet_faces(), b.demoted), (1, 0), "{name}");
        let (i, f) = b.faces.iter().enumerate().find(|(_, f)| f.is_facet()).unwrap();
        let brep::FaceSurface::Plane { frame } = f.surface else { panic!("{name}: face {i}: a facet not on a plane") };
        let corners: Vec<V3> = f.loops.iter().flatten().map(|&(e, fw)| b.vertices[if fw { b.edges[e].start } else { b.edges[e].end }]).collect();
        let along = cross(sub(corners[1], corners[0]), sub(corners[2], corners[0]));
        assert!(norm(along) <= 1e-9 * b.tolerance, "{name}: face {i}: its corners {corners:?} not along a line");
        for c in &corners {
            assert!(dot(sub(*c, frame.origin), frame.axis).abs() <= 1e-12, "{name}: face {i}: corner {c:?} off its plane");
        }
        reads_back_whole(&b, &soup, name, 1e-6);
    }
}

// ── solids with patches ─────────────────────────────────────────────────────

use common::patched::{self, Boxed, Paint, SIDE, Side};

/// The distance of `q` from a face's surface: its fitted one, its patch, or a facet's plane.
fn off_face(f: &brep::Face, q: V3) -> f64 {
    match (&f.fit, &f.surface) {
        (Some(s), _) => s.distance(q).abs(),
        (None, brep::FaceSurface::Plane { frame }) => dot(sub(q, frame.origin), frame.axis).abs(),
        (None, s) => patch_of(s).map_or(f64::INFINITY, |n| n.distance(q).abs()),
    }
}

/// What a solid with patches is, as the report of these tests gives it.
struct PatchedSolid {
    /// Faces by kind: planes (on a surface), patches, facets.
    faces: [usize; 3],
    /// Edges: lines, circles, B-splines.
    edges: [usize; 3],
    demoted: usize,
    /// The farthest an edge's drawn points lie from each of its two faces' surfaces, x the tolerance, by the kinds
    /// of its two faces ("patch-plane", ...).
    off: std::collections::BTreeMap<String, f64>,
    check: String,
    unjudged: usize,
    volume: f64,
    mesh_volume: f64,
    bound: f64,
}

/// The solid of `painted` (the box `b` painted with `fitted` patches): built with no fault, valid and read back as
/// written (`valid`: its STEP read back record for record, seamed and not), `step::check` clean on its STEP, and its
/// volume read back within the bound the patches' faces allow against the mesh's: each patch face's area times
/// (the tolerance, how far the patch may lie off a vertex, plus the mesh's sag off it: the farthest of its facets'
/// centroids and edge midpoints from the patch), as the solid's volume differs from the mesh's only where its faces
/// leave the facets (the planes hold their facets exactly).
fn patched_solid(name: &str, b: &Boxed, painted: &painting::Painted, fitted: &[untessellator::patch::Patch]) -> PatchedSolid {
    let w = Watch::none();
    let solid = brep::build(&b.mesh, painted).unwrap_or_else(|e| panic!("{name}: {e}"));
    for d in &solid.demotions {
        println!("{name}: demoted at {:?}", d.at);
    }
    assert_eq!(solid.faults(&w).unwrap(), vec![], "{name}: the solid's faults");
    valid(&solid).unwrap_or_else(|e| panic!("{name}: {e}"));
    let tol = solid.tolerance;
    let kind = |f: &brep::Face| match (&f.surface, f.on_surface()) {
        (brep::FaceSurface::BSpline { .. }, _) => 1,
        (_, true) => 0,
        (_, false) => 2,
    };
    let mut faces = [0; 3];
    for f in &solid.faces {
        faces[kind(f)] += 1;
    }
    // each edge's faces, and its drawn points' distances from their surfaces
    let mut uses: Vec<Vec<usize>> = vec![vec![]; solid.edges.len()];
    for (i, f) in solid.faces.iter().enumerate() {
        for &(e, _) in f.loops.iter().flatten() {
            uses[e].push(i);
        }
    }
    let mut off = std::collections::BTreeMap::new();
    for (e, edge) in solid.edges.iter().enumerate() {
        let path = edge.curve.drawn(solid.vertices[edge.end], &w);
        let mut names: Vec<&str> = uses[e].iter().map(|&f| ["plane", "patch", "facet"][kind(&solid.faces[f])]).collect();
        names.sort_unstable();
        let key = names.join("-");
        for &f in &uses[e] {
            let worst = path.iter().map(|&q| off_face(&solid.faces[f], q)).fold(0.0, f64::max) / tol;
            let x = off.entry(key.clone()).or_insert(0.0f64);
            *x = x.max(worst);
        }
    }
    // the STEP read back: checked, measured
    let text = step::write(&solid, name);
    let m = step::read(&text).unwrap();
    let checks = step::check(&m);
    assert!(checks.valid(), "{name}: {}", checks.summary());
    let measured = step::measure(&m);
    assert_eq!(measured.bodies.len(), 1, "{name}: {}", measured.summary());
    let body = &measured.bodies[0];
    assert!(body.closed, "{name}: {}", measured.summary());
    // the faces read back by kind: the planes and facets planes, each patch a B-spline surface, none rational
    let mut kinds = std::collections::BTreeMap::new();
    let extrusions = solid.faces.iter().filter_map(|f| patch_of(&f.surface)).filter(|n| n.extrusion().is_some()).count();
    for (k, n) in [("plane", faces[0] + faces[2]), ("B-spline surface", faces[1] - extrusions), ("surface of linear extrusion", extrusions)] {
        if n > 0 {
            kinds.insert(k.to_string(), n);
        }
    }
    assert_eq!(body.faces, kinds, "{name}: the faces read back by kind");
    let volume = *body.volume.as_ref().unwrap_or_else(|e| panic!("{name}: no volume: {e}"));
    // the bound: each patch face's facets' area x (tolerance + the facets' sag off the patch)
    let mut bound = 0.0;
    for (g, n) in painted.groups.iter().filter_map(|g| g.patch.as_ref().map(|n| (g, n))) {
        let area: f64 = g.tris.iter().map(|&t| b.mesh.areas[t]).sum();
        let sag = g
            .tris
            .iter()
            .flat_map(|&t| {
                let c = [b.mesh.corner(t, 0), b.mesh.corner(t, 1), b.mesh.corner(t, 2)];
                [b.mesh.centroids[t], scale(add(c[0], c[1]), 0.5), scale(add(c[1], c[2]), 0.5), scale(add(c[2], c[0]), 0.5)]
            })
            .map(|q| n.distance(q).abs())
            .fold(0.0, f64::max);
        bound += area * (tol + sag);
    }
    let got = PatchedSolid {
        faces,
        edges: solid.curve_counts(),
        demoted: solid.demoted,
        off,
        check: checks.summary().lines().next().unwrap_or("").to_string(),
        unjudged: checks.unjudged.len(),
        volume,
        mesh_volume: solid.mesh_volume,
        bound,
    };
    println!(
        "{name}: faces {:?} (planes, patches, facets), edges {:?} (lines, circles, B-splines), demoted {}; edges off their \
         surfaces (x tol {tol:.3e}) {:?}; check: {} ({} faces unjudged); volume {:.6} against the mesh's {:.6}: {:.3e} off, \
         bound {:.3e}; patches' nets {:?}",
        got.faces,
        got.edges,
        got.demoted,
        got.off,
        got.check,
        got.unjudged,
        got.volume,
        got.mesh_volume,
        (got.volume - got.mesh_volume).abs(),
        got.bound,
        fitted.iter().map(|p| p.surface.count()).collect::<Vec<_>>()
    );
    assert!(
        (got.volume - got.mesh_volume).abs() <= got.bound,
        "{name}: volume {} against the mesh's {}, bound {}",
        got.volume,
        got.mesh_volume,
        got.bound
    );
    assert!(got.off.values().all(|&x| x <= 1.0), "{name}: an edge off its surfaces: {:?}", got.off);
    got
}

/// A box with a waved top, the top one patch: no face demoted, the top's edges B-splines on both surfaces, the
/// corners where the top meets two sides closed (each corner vertex on the patch and both planes).
#[test]
fn a_box_with_a_waved_top_patch_is_a_solid() {
    let (b, painted, fitted) = patched::waved_box(24);
    let got = patched_solid("waved top", &b, &painted, &fitted);
    assert_eq!((got.faces, got.demoted), ([5, 1, 0], 0));
    // the bottom's four lines and the uprights' four; the top's edges: along x = 0 the top is level (a line), the
    // other three B-splines
    assert_eq!(got.edges, [9, 0, 3]);
    let solid = brep::build(&b.mesh, &painted).unwrap();
    let tol = solid.tolerance;
    let n = patch_of(solid.faces.iter().find(|f| matches!(f.surface, brep::FaceSurface::BSpline { .. })).map(|f| &f.surface).unwrap()).unwrap();
    for (x, y) in [(0.0, 0.0), (SIDE, 0.0), (0.0, SIDE), (SIDE, SIDE)] {
        let want = [x, y, patched::wave(x, y)];
        let v = solid.vertices.iter().copied().min_by(|p, q| norm(sub(*p, want)).total_cmp(&norm(sub(*q, want)))).unwrap();
        assert!(norm(sub(v, want)) <= 10.0 * tol, "corner {want:?}: the nearest vertex {v:?}");
        let sides = [if x == 0.0 { Side::X0 } else { Side::X1 }, if y == 0.0 { Side::Y0 } else { Side::Y1 }];
        let d = [n.distance(v).abs(), patched::plane(sides[0]).distance(v).abs(), patched::plane(sides[1]).distance(v).abs()];
        assert!(d.iter().all(|&d| d <= tol), "corner {want:?}: {d:?} off the patch and the two sides, tol {tol}");
    }
}

/// A box whose top is a linear extrusion, along a side, tilted out of the level and skew to every side: one face, given
/// as a SURFACE_OF_LINEAR_EXTRUSION; the edges where a side cuts across the direction are the profile's own stretch
/// (no more control points than it has), those along it lines, all on both surfaces.
#[test]
fn a_box_with_an_extruded_top_is_a_solid() {
    let wave = |t: f64| 5.0 + 0.8 * (0.9 * t).sin();
    type Top<'a> = (&'a str, &'a dyn Fn(f64, f64) -> f64, V3, [usize; 3]);
    let tops: [Top; 3] = [
        ("extruded along y", &|x, _| wave(x), [0.0, 1.0, 0.0], [10, 0, 2]),
        ("extruded, tilted", &|x, y| wave(x) + 0.15 * y, [0.0, 1.0, 0.15], [10, 0, 2]),
        ("extruded, skew", &|x, y| wave((x + 0.5 * y) / 1.25f64.sqrt()), [-0.5, 1.0, 0.0], [8, 0, 4]),
    ];
    for (name, top, dir, edges) in tops {
        let b = patched::waved(top, 48);
        let (painted, fitted) = patched::with_top(&b, vec![(b.facets(Side::Top, |_| true), Paint::Extrusion, patched::plane(Side::Top))]);
        let along = fitted[0].surface.extrusion().expect("an extrusion");
        let off = norm(cross(normalize(along), normalize(dir)));
        assert!(off < 1e-4, "{name}: its direction {off:.2e} off");
        let got = patched_solid(name, &b, &painted, &fitted);
        assert_eq!((got.faces, got.demoted, got.edges), ([5, 1, 0], 0, edges), "{name}");
        let solid = brep::build(&b.mesh, &painted).unwrap();
        let most = fitted[0].surface.count()[0];
        for e in &solid.edges {
            if let brep::EdgeCurve::BSpline { degree, control, .. } = &e.curve {
                assert!(*degree == 3 && control.len() <= most, "{name}: an edge of {} control points, the profile's {most}", control.len());
            }
        }
        assert!(step::write(&solid, name).contains("SURFACE_OF_LINEAR_EXTRUSION"), "{name}");
    }
}

/// Where an extrusion meets the planes beside it, along the mesh's border: across the sweep its profile, along it a
/// straight run, each within the tolerance of both surfaces from one end to the other, whichever is given first. With
/// itself it meets in no curve, and one point is too few.
#[test]
fn an_extrusion_meets_the_planes_beside_it() {
    let (tol, none) = (1e-3, Watch::none());
    let wave = |t: f64| 5.0 + 0.8 * (0.9 * t).sin();
    let b = patched::waved(&|x, _| wave(x), 48);
    let (_, fitted) = patched::with_top(&b, vec![(b.facets(Side::Top, |_| true), Paint::Extrusion, patched::plane(Side::Top))]);
    let n = &fitted[0].surface;
    assert!(n.extrusion().is_some());
    let at = |k: usize| SIDE * k as f64 / 48.0;
    let across: Vec<V3> = (0..=48).map(|k| [at(k), 0.0, wave(at(k))]).collect();
    let along: Vec<V3> = (0..=48).map(|k| [0.0, at(k), wave(0.0)]).collect();
    let top = brep::On::Patch(n);
    for (name, side, points) in [("across", Side::Y0, &across), ("along", Side::X0, &along)] {
        let plane = brep::On::Fitted(patched::plane(side));
        for on in [[top, plane], [plane, top]] {
            let m = brep::meeting_on(on, points, tol, 0.1, &none).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            let path = m.curve.drawn(m.points[m.points.len() - 1], &none);
            for &p in &path {
                let off = n.distance(p).abs().max(patched::plane(side).distance(p).abs());
                assert!(off <= 1.5 * tol, "{name}: {off:.2e} off at {p:?}");
            }
            for (end, want) in [(path[0], points[0]), (path[path.len() - 1], points[48])] {
                assert!(norm(sub(end, want)) < 0.01, "{name}: ends at {end:?}, not {want:?}");
            }
        }
        assert_eq!(brep::meeting_on([top, plane], &points[..1], tol, 0.1, &none).err(), Some(brep::Unmet::TooFew), "{name}");
    }
    assert_eq!(brep::meeting_on([top, top], &across, tol, 0.1, &none).err(), Some(brep::Unmet::Same));
}

/// The same top as two patches across a seam where the surface is smooth (x = SIDE / 2): two patch faces, the seam an
/// edge between them.
#[test]
fn a_waved_top_of_two_patches_is_a_solid() {
    let b = patched::waved(&patched::wave, 24);
    let half = 0.5 * SIDE;
    let top = vec![
        (b.facets(Side::Top, |c| c[0] < half), Paint::Patch, patched::plane(Side::Top)),
        (b.facets(Side::Top, |c| c[0] > half), Paint::Patch, patched::plane(Side::Top)),
    ];
    let (painted, fitted) = patched::with_top(&b, top);
    let got = patched_solid("two patches", &b, &painted, &fitted);
    assert_eq!((got.faces, got.demoted), ([5, 2, 0], 0));
    assert!(got.off.contains_key("patch-patch"), "{:?}", got.off);
}

/// A top flat on one half and rising from it on the other, tangent to it along the seam: the flat half a plane,
/// the other a patch. The edge between them is where a plane and a patch tangent to it meet.
#[test]
fn a_patch_tangent_to_a_plane_is_a_solid() {
    let b = patched::waved(&patched::rising, 24);
    let half = 0.5 * SIDE;
    let flat = untessellator::surface::Surface::Plane { origin: [0.0, 0.0, 5.0], normal: [0.0, 0.0, 1.0] };
    let top = vec![(b.facets(Side::Top, |c| c[0] < half), Paint::Plane, flat), (b.facets(Side::Top, |c| c[0] > half), Paint::Patch, flat)];
    let (painted, fitted) = patched::with_top(&b, top);
    let got = patched_solid("tangent", &b, &painted, &fitted);
    assert_eq!((got.faces, got.demoted), ([6, 1, 0], 0));
    // the seam: its edge between the flat half and the patch
    let solid = brep::build(&b.mesh, &painted).unwrap();
    let w = Watch::none();
    for (e, edge) in solid.edges.iter().enumerate() {
        let faces: Vec<&brep::Face> = solid.faces.iter().filter(|f| f.loops.iter().flatten().any(|x| x.0 == e)).collect();
        let top = |f: &&brep::Face| {
            matches!(f.surface, brep::FaceSurface::BSpline { .. }) || matches!(f.fit, Some(Surface::Plane { normal, .. }) if normal[2] > 0.5)
        };
        if faces.len() == 2 && faces.iter().all(top) {
            let path = edge.curve.drawn(solid.vertices[edge.end], &w);
            let worst = |f: &brep::Face| path.iter().map(|&q| off_face(f, q)).fold(0.0, f64::max) / solid.tolerance;
            let xs = path.iter().map(|q| (q[0] - half).abs()).fold(0.0, f64::max);
            let kind = match &edge.curve {
                brep::EdgeCurve::Line { .. } => "a line".to_string(),
                brep::EdgeCurve::Circle { .. } => "a circle".to_string(),
                brep::EdgeCurve::BSpline { degree, control, .. } => format!("a B-spline of degree {degree}, {} control points", control.len()),
            };
            println!(
                "the seam (edge {e}): {kind} from {:?} to {:?}, {:.3} tol off the plane and {:.3} tol off the patch, at most {xs:.3e} from x = {half}",
                solid.vertices[edge.start],
                solid.vertices[edge.end],
                worst(faces[0]),
                worst(faces[1])
            );
        }
    }
}

/// The same top as one patch, guided by the seam marked as a curvature break (patch::Guide's `jump`): unguided no
/// patch holds the facets at the mesh's tolerance (the flat's curvature jumping to the rise's); with the break its
/// level is a double knot (C1 there) and the patch fits. The solid is built, valid, and its STEP read back passes
/// the checks with the patch a B-spline surface. Not yet measured: the edges where the patch meets the sides cross
/// the jump, the cubic edge fit (brep.rs, `thinned`) cannot follow it and they are polylines of many points, more
/// pieces than the reader's integrals take (FACE_PANELS_MAX in step/measure.rs): its volume is reported as not
/// measured, as asserted here until the edges are fitted with a knot at the jump.
#[test]
fn a_patch_with_a_curvature_break_is_a_solid() {
    let w = Watch::none();
    let b = patched::waved(&patched::rising, 24);
    let top = b.facets(Side::Top, |_| true);
    let at = |j: usize| SIDE * j as f64 / 24.0;
    let seam = |jump: bool| patch::Guide {
        way: patch::Way::V,
        points: (0..=24).map(|j| [0.5 * SIDE, at(j), patched::rising(0.5 * SIDE, at(j))]).collect(),
        jump,
        on: Vec::new(),
    };
    assert!(patch::fit(&b.mesh, &top, b.mesh.exact(), &w).is_err(), "unguided, a patch holds the top");
    assert!(patch::fit_guided(&b.mesh, &top, b.mesh.exact(), &[seam(false)], &w).is_err(), "guided, unmarked, a patch holds the top");
    let (painted, g) = patched::with_guided_top(&b, &[seam(true)]);
    assert_eq!(g.uses, vec![patch::Use::Used]);
    let level = g.levels[0].unwrap();
    let knots = g.patch.surface.knots();
    assert!(knots.iter().any(|k| k.iter().filter(|&&x| x == level).count() == 2), "the break's level {level} twice among the knots {knots:?}");
    let solid = brep::build(&b.mesh, &painted).unwrap();
    assert_eq!(solid.faults(&w).unwrap(), vec![]);
    valid(&solid).unwrap();
    let m = step::read(&step::write(&solid, "a break")).unwrap();
    let checks = step::check(&m);
    assert!(checks.valid(), "{}", checks.summary());
    let measured = step::measure(&m);
    assert_eq!(measured.bodies.len(), 1, "{}", measured.summary());
    let body = &measured.bodies[0];
    assert!(body.closed, "{}", measured.summary());
    assert_eq!(body.faces.get("B-spline surface"), Some(&1), "{}", measured.summary());
    println!("the break's net {:?}; the volume read back: {:?} (the mesh's {:.6})", g.patch.surface.count(), body.volume, solid.mesh_volume);
    assert!(body.volume.as_ref().is_err_and(|e| e.contains("panels")), "measured now: {:?}; assert it with patched_solid", body.volume);
}

/// A patch beside unpainted facets. Where the top is flat beside the patch (the patch rising from it, tangent), the
/// facets' planes meet the patch along the mesh's edge: the facets stay facets beside the patch's face. Where it is
/// waved, a facet's plane holds the mesh edge's chord, which the patch passes the sag of the mesh off at its middle:
/// the two meet, if at all, away from the mesh, and the patch's face is given up as any face whose neighbours do not
/// meet it near the mesh (its facets facets).
#[test]
fn a_patch_beside_unpainted_facets_is_a_solid() {
    let half = 0.5 * SIDE;
    let b = patched::waved(&patched::rising, 24);
    let top = vec![(b.facets(Side::Top, |c| c[0] > half), Paint::Patch, patched::plane(Side::Top))];
    let (painted, fitted) = patched::with_top(&b, top);
    let left = b.facets(Side::Top, |c| c[0] < half).len();
    let got = patched_solid("beside flat facets", &b, &painted, &fitted);
    assert_eq!((got.faces, got.demoted), ([5, 1, left], 0));

    let b = patched::waved(&patched::wave, 24);
    let top = vec![(b.facets(Side::Top, |c| c[0] < 7.0), Paint::Patch, patched::plane(Side::Top))];
    let (painted, fitted) = patched::with_top(&b, top);
    let all = b.facets(Side::Top, |_| true).len();
    let got = patched_solid("beside waved facets", &b, &painted, &fitted);
    assert_eq!((got.faces, got.demoted), ([5, 0, all], 1));
}

/// Not a test: the waved box of `a_box_with_a_waved_top_patch_is_a_solid`, its mesh written as an ASCII STL and its
/// solid as a STEP into the directory `PATCH_DEMO_DIR` names (`target/patch-demo/` by default), to open elsewhere.
/// `cargo test --release --test brep patch_demo -- --ignored --nocapture`
#[test]
#[ignore = "writes files: run by hand"]
fn patch_demo() {
    use std::fmt::Write as _;
    let dir = std::env::var_os("PATCH_DEMO_DIR")
        .map_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("patch-demo"), std::path::PathBuf::from);
    std::fs::create_dir_all(&dir).unwrap();
    let (b, painted, _) = patched::waved_box(24);
    let m = &b.mesh;
    let mut stl = String::from("solid waved-box\n");
    for t in 0..m.count {
        let c = [m.corner(t, 0), m.corner(t, 1), m.corner(t, 2)];
        let n = normalize(cross(sub(c[1], c[0]), sub(c[2], c[0])));
        writeln!(stl, "  facet normal {:e} {:e} {:e}\n    outer loop", n[0], n[1], n[2]).unwrap();
        for p in c {
            writeln!(stl, "      vertex {:e} {:e} {:e}", p[0], p[1], p[2]).unwrap();
        }
        stl.push_str("    endloop\n  endfacet\n");
    }
    stl.push_str("endsolid waved-box\n");
    let solid = brep::build(m, &painted).unwrap();
    let paths = [dir.join("waved-box.stl"), dir.join("waved-box.step")];
    std::fs::write(&paths[0], stl).unwrap();
    std::fs::write(&paths[1], step::write(&solid, "waved-box")).unwrap();
    for p in &paths {
        println!("wrote {}", p.display());
    }
}

/// A patch's surface with knots that go down: Brep::faults names its face, and the STEP writer leaves it out
/// (Omitted: one surface, its face, its shell and so its body), saying so.
#[test]
fn a_malformed_patch_surface_is_left_out_and_named() {
    let (b, painted, _) = patched::waved_box(24);
    let mut solid = brep::build(&b.mesh, &painted).unwrap();
    let fi = solid.faces.iter().position(|f| matches!(f.surface, brep::FaceSurface::BSpline { .. })).unwrap();
    if let brep::FaceSurface::BSpline { knots, .. } = &mut solid.faces[fi].surface {
        knots[0].reverse();
    }
    assert!(solid.faults(&Watch::none()).unwrap().contains(&brep::Fault::Surface(fi)));
    let (text, _, omitted) = step::write_reported(&solid, "malformed");
    assert_eq!((omitted.surfaces, omitted.faces, omitted.not_finite), (1, 1, 0), "{omitted}");
    assert!(omitted.to_string().contains("1 surface"), "{omitted}");
    assert!(!text.contains("B_SPLINE_SURFACE_WITH_KNOTS"));
    // a number not finite: the same, counted as one
    let mut solid = brep::build(&b.mesh, &painted).unwrap();
    if let brep::FaceSurface::BSpline { control, .. } = &mut solid.faces[fi].surface {
        control[3][2] = f64::NAN;
    }
    let (_, _, omitted) = step::write_reported(&solid, "not finite");
    assert_eq!((omitted.surfaces, omitted.not_finite), (1, 1), "{omitted}");
}

// ---------------------------------------------------------------------------------------------------------------------
// Facet vertices closer than the solid's tolerance, merged

/// The mesh with the facets `tris` painted one group on `surface`.
fn one_group(mesh: &Mesh, tris: Vec<usize>, surface: Surface) -> painting::Painted {
    let mut owner = vec![-1; mesh.count];
    for &t in &tris {
        owner[t] = 0;
    }
    let group = painting::Group { id: 0, tris, surface: Some(surface), patch: None, max_deviation: 0.0, tol: None };
    painting::Painted { owner, groups: vec![group], unpainted: mesh.count, ..Default::default() }
}

/// The solid of `mesh` painted so: valid (no faults, no vertices or edges within the tolerance), reading back as itself.
fn merged_solid(mesh: &Mesh, painted: &painting::Painted) -> brep::Brep {
    let b = brep::build(mesh, painted).unwrap();
    valid(&b).unwrap();
    close_solid(b)
}

/// The solid with no faults, reading back as itself.
fn close_solid(b: brep::Brep) -> brep::Brep {
    assert_eq!(b.faults(&Watch::none()).unwrap(), vec![], "the solid built has faults");
    read_back(&b).unwrap_or_else(|e| panic!("the STEP written reads back otherwise: {e}"));
    assert_eq!(common::filed::differs(&b), None);
    b
}

/// The closest two of the solid's vertices.
fn closest(b: &brep::Brep) -> f64 {
    let mut d = f64::INFINITY;
    for (i, p) in b.vertices.iter().enumerate() {
        for q in &b.vertices[i + 1..] {
            d = d.min(norm(sub(*p, *q)));
        }
    }
    d
}

/// The failing defects the STEP checks find in the solid's file, by kind.
fn failing(b: &brep::Brep) -> std::collections::BTreeMap<&'static str, usize> {
    let (text, _, omitted) = step::write_reported(b, "merged");
    let v = step::judge(&text, &omitted);
    assert_eq!((common::filed::differs(b), judged(b).valid), (None, v.valid()));
    let mut kinds = std::collections::BTreeMap::new();
    for d in v.checks.as_ref().map_or(&[][..], |c| &c.defects[..]).iter().filter(|d| d.kind.fails()) {
        *kinds.entry(d.kind.name()).or_insert(0) += 1;
    }
    assert_eq!(v.valid(), kinds.is_empty(), "{:?}", v.blockers);
    kinds
}

/// Every vertex of the mesh's facets in facet faces is within the tolerance of one of the solid's: none moved farther
/// than that.
fn none_moved_far(mesh: &Mesh, b: &brep::Brep) {
    for t in (0..mesh.count).filter(|&t| b.faces[b.facet_face[t]].is_facet()) {
        for k in 0..3 {
            let p = mesh.corner(t, k);
            let near = b.vertices.iter().map(|q| norm(sub(p, *q))).fold(f64::INFINITY, f64::min);
            assert!(near <= b.tolerance, "{p:?} is {near:e} from the nearest vertex, the tolerance {:e}", b.tolerance);
        }
    }
}

/// Unpainted facets of a box with a strip of cells across it narrower than the tolerance: the short edges' ends
/// merged, every vertex of the solid then farther from every other than the tolerance, the file's checks finding no
/// vertices that coincide (nor anything else), the volume the box's, and every facet of the mesh in a face.
#[test]
fn facet_vertices_closer_than_the_tolerance_are_merged() {
    let plain = Mesh::new(gridded_box([&lines(4, &[]), &lines(4, &[]), &lines(4, &[])])).unwrap();
    let tol = plain.exact();
    let strip = lines(4, &[1.0 + 0.5 * tol]);
    let mesh = Mesh::new(gridded_box([&strip, &lines(4, &[]), &lines(4, &[])])).unwrap();
    assert_eq!(mesh.exact(), tol);
    let b = merged_solid(&mesh, &unpainted(&mesh));
    assert_eq!(b.tolerance, tol);
    // the strip's cells went, on the four sides it crosses (4 cells and 8 facets each)
    assert_eq!(b.facet_faces(), mesh.count - 32, "facets {} of {}", b.facet_faces(), mesh.count);
    assert!(closest(&b) > tol, "vertices {:e} apart, the tolerance {tol:e}", closest(&b));
    assert_eq!(failing(&b), Default::default());
    none_moved_far(&mesh, &b);
    assert_volume(&b, 64.0, 1e-9);
    assert!(b.facet_face.iter().all(|&f| f < b.faces.len() && b.faces[f].is_facet()), "{:?}", b.facet_face);
    // the box without the strip: nothing merged, every facet a face
    let b = merged_solid(&plain, &unpainted(&plain));
    assert_eq!((b.facet_faces(), b.vertices.len()), (plain.count, 6 * 9 + 12 * 3 + 8));
    assert_eq!(failing(&b), Default::default());
}

/// A box's top facets with two apexes closer than the tolerance either side of an edge (no edge joins them): they are
/// merged, the two facets between them going, and the file's checks find nothing.
#[test]
fn apexes_either_side_of_an_edge_are_merged() {
    let mut p = cube([0.0; 3], false);
    for c in p.iter_mut() {
        *c *= 10.0;
    }
    let tol = Mesh::new(p.clone()).unwrap().exact();
    // the top (z = 10, its two facets the cube's 3rd and 4th) as ten facets round x, y and the apexes c, d either
    // side of the edge x y, 0.6 x the tolerance apart
    let e = 0.3 * tol;
    let (a, b, c4, d4) = ([0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]);
    let (x, y, c, d) = ([3.0, 5.0], [7.0, 5.0], [5.0, 5.0 + e], [5.0, 5.0 - e]);
    let top = [[x, y, c], [y, x, d], [a, b, d], [b, y, d], [b, c4, y], [c4, c, y], [c4, d4, c], [d4, x, c], [d4, a, x], [a, d, x]];
    let flat: Vec<f64> = top.iter().flat_map(|t| t.iter().flat_map(|q| [q[0], q[1], 10.0])).collect();
    p.splice(18..36, flat);
    let mesh = Mesh::new(p).unwrap();
    assert_eq!(mesh.exact(), tol);
    let before = unpainted(&mesh);
    let b = merged_solid(&mesh, &before);
    assert_eq!(b.facet_faces(), mesh.count - 2);
    assert!(closest(&b) > tol, "vertices {:e} apart", closest(&b));
    assert_eq!(failing(&b), Default::default());
    none_moved_far(&mesh, &b);
    assert_volume(&b, 1000.0, 1e-6);
    // the two facets that went in the faces beside them
    assert!(b.facet_face.iter().all(|&f| f < b.faces.len()));
}

/// A chain of three vertices along a box, each the next's 0.6 x the tolerance away (so the first and last 1.2 x it
/// apart): a vertex another went into does not go itself, so no vertex ends farther than the tolerance from where it
/// was; what is left is farther apart than the tolerance.
#[test]
fn a_chain_of_short_edges_moves_no_vertex_past_the_tolerance() {
    let tol = Mesh::new(gridded_box([&lines(4, &[]), &lines(4, &[]), &lines(4, &[])])).unwrap().exact();
    let chain = lines(4, &[1.0 + 0.6 * tol, 1.0 + 1.2 * tol]);
    let mesh = Mesh::new(gridded_box([&chain, &lines(4, &[]), &lines(4, &[])])).unwrap();
    let b = merged_solid(&mesh, &unpainted(&mesh));
    none_moved_far(&mesh, &b);
    assert!(closest(&b) > tol, "vertices {:e} apart", closest(&b));
    assert_eq!(failing(&b), Default::default());
    assert_volume(&b, 64.0, 1e-9);
}

/// A box whose bottom is a face on its plane and whose sides are unpainted facets, a row of side vertices just above
/// the bottom (0.5 x the tolerance): each side vertex goes into the bottom's border vertex below it, which stays
/// where it is (on its plane); the bottom stays one face.
#[test]
fn a_free_vertex_goes_into_a_border_vertex_beside_it() {
    let tol = Mesh::new(gridded_box([&lines(4, &[]), &lines(4, &[]), &lines(4, &[])])).unwrap().exact();
    let mesh = Mesh::new(gridded_box([&lines(4, &[]), &lines(4, &[]), &lines(4, &[0.5 * tol])])).unwrap();
    let bottom: Vec<usize> = (0..mesh.count).filter(|&t| (0..3).all(|k| mesh.corner(t, k)[2] == 0.0)).collect();
    assert_eq!(bottom.len(), 32);
    let painted = one_group(&mesh, bottom.clone(), Surface::Plane { origin: [0.0; 3], normal: [0.0, 0.0, -1.0] });
    let b = merged_solid(&mesh, &painted);
    assert_eq!((b.surface_faces(), b.demoted), (1, 0));
    // the row's cells went: 4 sides of 4 cells, two facets each
    assert_eq!(b.facet_faces(), mesh.count - bottom.len() - 32);
    assert!(b.vertices.iter().all(|v| v[2] == 0.0 || v[2] >= 1.0), "a vertex of the row is left");
    assert!(closest(&b) > tol, "vertices {:e} apart", closest(&b));
    assert_eq!(failing(&b), Default::default());
    none_moved_far(&mesh, &b);
    let f = b.facet_face[bottom[0]];
    assert!(b.faces[f].on_surface() && bottom.iter().all(|&t| b.facet_face[t] == f));
}

/// Where merging would fold facets onto each other the vertices stay: a tetrahedron's short edge (its two facets'
/// apexes joined by an edge of the other two, which would lie on each other) and a double pyramid's short edge round
/// its waist (its ends both joined to a third vertex the edge's facets do not close): the solid is built as it was,
/// every facet a face, and the file's checks find the vertices that coincide.
#[test]
fn the_link_condition_keeps_facets_from_folding() {
    let short = |tol: f64| [0.5 * tol, 0.0, 0.0];
    let tetra = |o: V3, b: V3| -> Vec<f64> {
        let (c, d) = ([5.0, 10.0, 0.0], [5.0, 5.0, 10.0]);
        [[o, c, b], [o, b, d], [b, c, d], [o, d, c]].iter().flatten().flatten().copied().collect()
    };
    let tol = Mesh::new(tetra([0.0; 3], [1.0, 0.0, 0.0])).unwrap().exact();
    let mesh = Mesh::new(tetra([0.0; 3], short(tol))).unwrap();
    assert_eq!(mesh.exact(), tol, "the short edge changes no extent");
    let b = close_solid(brep::build(&mesh, &unpainted(&mesh)).unwrap());
    assert_eq!((b.facet_faces(), b.vertices.len()), (4, 4));
    assert_eq!(failing(&b).get("vertices-coincide"), Some(&1));
    // a double pyramid: apexes up and down, a waist of three, the first two of the waist close
    let pyramids = |e1: V3| -> Vec<f64> {
        let (n, s) = ([3.0, 3.0, 10.0], [3.0, 3.0, -10.0]);
        let w = [[0.0, 0.0, 0.0], e1, [3.0, 9.0, 0.0]];
        let mut f = Vec::new();
        for k in 0..3 {
            let (p, q) = (w[k], w[(k + 1) % 3]);
            f.extend([p, q, n].iter().flatten());
            f.extend([q, p, s].iter().flatten());
        }
        f
    };
    let tol = Mesh::new(pyramids([1.0, 0.0, 0.0])).unwrap().exact();
    let mesh = Mesh::new(pyramids(short(tol))).unwrap();
    assert_eq!(mesh.exact(), tol, "the short edge changes no extent");
    let b = close_solid(brep::build(&mesh, &unpainted(&mesh)).unwrap());
    assert_eq!((b.facet_faces(), b.vertices.len()), (6, 5), "the waist's short edge kept");
    assert_eq!(failing(&b).get("vertices-coincide"), Some(&1));
}

/// A side of a box painted on a plane the mesh is nowhere near, so the solid gives it up, a strip of cells across it
/// narrower than the tolerance: the strip's facets merge away, and every facet of the mesh the side had still lies in
/// one of the facet faces the side became (Brep::facet_face), so what shows the faces demoted covers it whole.
#[test]
fn the_facets_merged_away_keep_their_demoted_face() {
    let tol = Mesh::new(gridded_box([&lines(4, &[]), &lines(4, &[]), &lines(4, &[])])).unwrap().exact();
    let mesh = Mesh::new(gridded_box([&lines(4, &[1.0 + 0.5 * tol]), &lines(4, &[]), &lines(4, &[])])).unwrap();
    // the side y = 0: its plane painted a millimetre off
    let side: Vec<usize> = (0..mesh.count).filter(|&t| (0..3).all(|k| mesh.corner(t, k)[1] == 0.0)).collect();
    let painted = one_group(&mesh, side.clone(), Surface::Plane { origin: [0.0, -1.0, 0.0], normal: [0.0, -1.0, 0.0] });
    let b = merged_solid(&mesh, &painted);
    assert_eq!((b.surface_faces(), b.demoted), (0, 1));
    assert_eq!(b.facet_faces(), mesh.count - 32);
    let faces = &b.demotions[0].faces;
    assert_eq!(faces.len(), side.len() - 8, "the side's facets but the strip's");
    assert!(faces.iter().all(|&f| f < b.faces.len() && b.faces[f].is_facet()));
    for &t in &side {
        assert!(faces.contains(&b.facet_face[t]), "facet {t}: face {} is not one the side became", b.facet_face[t]);
    }
    assert!(closest(&b) > tol);
    assert_eq!(failing(&b), Default::default());
}

/// A box whose bottom is a face on its plane, the rest unpainted facets, two of the bottom's border vertices 0.5 x
/// the tolerance apart along each of its sides across the strip: each pair merged along the border (the facet of
/// the bottom's and the side's facet beside the short edge going), the bottom staying one face on its plane, the
/// solid's vertices then farther apart than the tolerance and the file's checks finding nothing.
#[test]
fn a_pair_along_a_faces_border_is_merged() {
    let tol = Mesh::new(gridded_box([&lines(4, &[]), &lines(4, &[]), &lines(4, &[])])).unwrap().exact();
    let mesh = Mesh::new(gridded_box([&lines(4, &[1.0 + 0.5 * tol]), &lines(4, &[]), &lines(4, &[])])).unwrap();
    let bottom: Vec<usize> = (0..mesh.count).filter(|&t| (0..3).all(|k| mesh.corner(t, k)[2] == 0.0)).collect();
    let painted = one_group(&mesh, bottom.clone(), Surface::Plane { origin: [0.0; 3], normal: [0.0, 0.0, -1.0] });
    let b = merged_solid(&mesh, &painted);
    assert_eq!((b.surface_faces(), b.demoted), (1, 0));
    assert!(closest(&b) > tol, "vertices {:e} apart", closest(&b));
    assert_eq!(failing(&b), Default::default());
    none_moved_far(&mesh, &b);
    assert_volume(&b, 64.0, 1e-9);
    // the bottom's facets, those merged away too, in its face
    let f = b.facet_face[bottom[0]];
    assert!(b.faces[f].on_surface() && bottom.iter().all(|&t| b.facet_face[t] == f));
}

/// The exact parts' files (seamed): every face record is one face of the solid, each once, and every edge and vertex
/// record of a face's loops (a seam's too) is that face's (`step::Records`).
#[test]
fn every_record_of_a_file_names_its_faces() {
    for name in EXACT {
        let (mesh, painted) = painted(name);
        let b = brep::build(&mesh, &painted).unwrap();
        let w = step::write_mapped(&b, name);
        assert!(w.omitted.is_empty(), "{name}");
        assert_eq!(common::filed::differs(&b), None, "{name}");
        let m = step::read(&w.text).unwrap();
        let mut seen = vec![0usize; b.faces.len()];
        for (f, &record) in m.faces.iter().zip(&m.face_records) {
            let [one] = w.records.faces(record) else { panic!("{name}: face #{record} has faces {:?}", w.records.faces(record)) };
            seen[*one] += 1;
            for bd in &f.bounds {
                let step::Loop::Edges(es) = &bd.lp else { continue };
                for &(e, _) in es {
                    let edge = &m.edges[e];
                    assert!(w.records.faces(m.edge_records[e]).contains(one), "{name}: edge #{} not of face {one}", m.edge_records[e]);
                    for v in [edge.start, edge.end] {
                        assert!(w.records.faces(m.vertex_records[v]).contains(one), "{name}: vertex #{} not of face {one}", m.vertex_records[v]);
                    }
                }
            }
        }
        assert!(seen.iter().all(|&n| n == 1), "{name}: faces written {seen:?}");
        assert!(w.seams.added > 0 || name == "SampleBracket" || name == "countersunk-plate", "{name}: no seam to look at");
    }
}

/// A 4 x 4 x 4 box, its six sides painted on their planes (`all_sides`).
fn six_sides() -> (Mesh, painting::Painted) {
    let mesh = Mesh::new(gridded_box([&lines(4, &[]), &lines(4, &[]), &lines(4, &[])])).unwrap();
    let painted = common::gridded::all_sides(&mesh);
    (mesh, painted)
}

/// The face on a surface whose every vertex has coordinate `k` at `at` (a side of the box).
fn side(b: &brep::Brep, k: usize, at: f64) -> Option<usize> {
    (0..b.faces.len()).find(|&f| {
        b.faces[f].on_surface()
            && b.faces[f].loops.iter().flatten().all(|&(e, _)| [b.edges[e].start, b.edges[e].end].iter().all(|&v| b.vertices[v][k] == at))
    })
}

/// The solid built under a made judge: each round blamed for what `blames` makes of its solid.
fn checked_by(
    mesh: &Mesh,
    painted: &painting::Painted,
    budget: f64,
    blames: &dyn Fn(&brep::Brep) -> Vec<brep::Blame>,
) -> (brep::Brep, brep::Checked) {
    let judge = |b: &brep::Brep| {
        let blames = blames(b);
        brep::Judged { valid: blames.is_empty(), blames, line: "made".into() }
    };
    let check = brep::Check::by(&judge, budget, "8");
    brep::build_checked(mesh, painted, &check, &Watch::none()).unwrap()
}

fn blamed(kind: &str, at: Vec<usize>, near: Vec<usize>) -> brep::Blame {
    brep::Blame { kind: kind.into(), place: [1.0, 2.0, 4.0], at, near }
}

/// The judge blames the top while it is a face on its plane: it is given up, the defect's kind its reason and its
/// place where; the next round blames nothing and the check ends, two rounds judged.
#[test]
fn a_face_the_check_blames_is_given_up_with_its_reason() {
    let (mesh, painted) = six_sides();
    let (b, c) = checked_by(&mesh, &painted, 0.5, &|b| side(b, 2, 4.0).map(|f| vec![blamed("loop-direction", vec![f], vec![])]).unwrap_or_default());
    assert_eq!((c.rounds, c.given_up, c.ended, c.kept), (2, 1, brep::Ended::Clean, true));
    assert!((c.share() - 1.0 / 6.0).abs() < 1e-9, "{}", c.share());
    assert_eq!((b.surface_faces(), b.demoted), (5, 1));
    assert_eq!(b.demotions[0].reason, brep::Reason::Check("loop-direction".into()));
    assert_eq!(b.demotions[0].at, Some([1.0, 2.0, 4.0]));
    assert!(side(&b, 2, 4.0).is_none());
    close_solid(b);
}

/// `near` is used only where `at` has no face left to give up: with the top at and the bottom near, the top goes;
/// with nothing at (or a facet face), the bottom.
#[test]
fn faces_near_a_defect_are_given_up_only_where_none_at_it_is() {
    let (mesh, painted) = six_sides();
    let once = std::cell::Cell::new(true);
    let (b, c) = checked_by(&mesh, &painted, 0.5, &|b| {
        if !once.replace(false) {
            return Vec::new();
        }
        vec![blamed("faces-cross", vec![side(b, 2, 4.0).unwrap()], vec![side(b, 2, 0.0).unwrap()])]
    });
    assert_eq!((c.given_up, side(&b, 2, 4.0), side(&b, 2, 0.0).is_some()), (1, None, true));
    let once = std::cell::Cell::new(true);
    let (b, c) = checked_by(&mesh, &painted, 0.5, &|b| {
        if !once.replace(false) {
            return Vec::new();
        }
        vec![blamed("loop-direction", vec![], vec![side(b, 2, 0.0).unwrap()])]
    });
    assert_eq!((c.given_up, side(&b, 2, 4.0).is_some(), side(&b, 2, 0.0)), (1, true, None));
}

/// The solid unchecked, as STEP text.
fn unchecked(mesh: &Mesh, painted: &painting::Painted) -> String {
    step::write(&brep::build(mesh, painted).unwrap(), "a")
}

/// A judge blaming the first face left on a surface while more than `left` are.
fn one_a_round(left: usize) -> impl Fn(&brep::Brep) -> Vec<brep::Blame> {
    move |b: &brep::Brep| {
        if b.surface_faces() <= left {
            return Vec::new();
        }
        (0..b.faces.len()).filter(|&f| b.faces[f].on_surface()).take(1).map(|f| blamed("edge-off", vec![f], vec![])).collect()
    }
}

/// The budget: a give-up that would pass it is not made, and the check ends there; not repaired, the solid is the
/// one first built, byte for byte the unchecked one, whatever earlier rounds gave up.
#[test]
fn the_budget_stops_the_check_before_a_give_up_that_would_pass_it() {
    let (mesh, painted) = six_sides();
    let plain = unchecked(&mesh, &painted);
    let top = |b: &brep::Brep| side(b, 2, 4.0).map(|f| vec![blamed("gap-past-edge", vec![f], vec![])]).unwrap_or_default();
    let (b, c) = checked_by(&mesh, &painted, 0.1, &top);
    assert_eq!((c.rounds, c.given_up, c.ended, c.kept, b.demoted), (1, 0, brep::Ended::Budget, false, 0));
    assert_eq!(step::write(&b, "a"), plain);
    // two blamed, the first within the budget and the second past it: neither is made
    let two = |b: &brep::Brep| [side(b, 2, 4.0), side(b, 2, 0.0)].into_iter().flatten().map(|f| blamed("gap-past-edge", vec![f], vec![])).collect();
    let (b, c) = checked_by(&mesh, &painted, 0.25, &two);
    assert_eq!((c.rounds, c.given_up, c.ended, c.kept, b.demoted), (1, 0, brep::Ended::Budget, false, 0));
    let (b, c) = checked_by(&mesh, &painted, 0.34, &two);
    assert_eq!((c.given_up, c.ended, c.kept, b.demoted, c.rounds), (2, brep::Ended::Clean, true, 2, 2));
    assert_ne!(step::write(&b, "a"), plain);
    // a face a round: two given up, the third would pass the budget, and none is kept
    let (b, c) = checked_by(&mesh, &painted, 0.4, &one_a_round(0));
    assert_eq!((c.rounds, c.given_up, c.ended, c.kept, b.demoted), (3, 2, brep::Ended::Budget, false, 0));
    assert!((c.share() - 2.0 / 6.0).abs() < 1e-9, "{}", c.share());
    assert_eq!(step::write(&b, "a"), plain);
}

/// Blames with no face on a surface to give up end the check, the solid as first built (also after a round that
/// gave one up); a judge that blames nothing, after one round. The same input gives the same solid.
#[test]
fn a_check_with_nothing_to_give_up_ends_and_is_the_same_each_time() {
    let (mesh, painted) = six_sides();
    let plain = unchecked(&mesh, &painted);
    let (b, c) = checked_by(&mesh, &painted, 0.5, &|_| vec![blamed("vertices-coincide", vec![], vec![])]);
    assert_eq!((c.rounds, c.given_up, c.ended, b.demoted), (1, 0, brep::Ended::NothingToGiveUp, 0));
    let (b, c) = checked_by(&mesh, &painted, 0.5, &|b| match side(b, 2, 4.0) {
        Some(f) => vec![blamed("loop-open", vec![f], vec![])],
        None => vec![blamed("vertices-coincide", vec![], vec![])],
    });
    assert_eq!((c.rounds, c.given_up, c.ended, c.kept, b.demoted), (2, 1, brep::Ended::NothingToGiveUp, false, 0));
    assert_eq!(step::write(&b, "a"), plain);
    let (_, c) = checked_by(&mesh, &painted, 0.5, &|_| Vec::new());
    assert_eq!((c.rounds, c.ended, c.kept), (1, brep::Ended::Clean, false));
    let (b1, c1) = checked_by(&mesh, &painted, 0.6, &one_a_round(3));
    let (b2, c2) = checked_by(&mesh, &painted, 0.6, &one_a_round(3));
    assert_eq!((c1.rounds, c1.given_up, c1.ended, c1.kept), (4, 3, brep::Ended::Clean, true));
    assert_eq!(c1, c2);
    assert_eq!(b1.demotions, b2.demotions);
    assert_eq!(step::write(&b1, "a"), step::write(&b2, "a"));
}

/// Of the faces at a defect, the one with the least area goes, not the one of fewest facets: a box 4 x 4 x 1, cut
/// once along x, four times along y and z, its bottom (16 mm², 8 facets) and its -x side (4 mm², 32 facets) blamed
/// together: the side goes.
#[test]
fn the_face_of_least_area_is_given_up() {
    let mesh = Mesh::new(gridded_box([&[0.0, 4.0], &lines(4, &[]), &[0.0, 0.25, 0.5, 0.75, 1.0]])).unwrap();
    let painted = common::gridded::all_sides(&mesh);
    let plain = brep::build(&mesh, &painted).unwrap();
    let (bottom, minus_x) = (side(&plain, 2, 0.0).unwrap(), side(&plain, 0, 0.0).unwrap());
    let facets = |f: usize| plain.facet_face.iter().filter(|&&x| x == f).count();
    assert!(facets(bottom) < facets(minus_x), "{} {}", facets(bottom), facets(minus_x));
    let once = std::cell::Cell::new(true);
    let (b, c) = checked_by(&mesh, &painted, 0.5, &|b| {
        if !once.replace(false) {
            return Vec::new();
        }
        vec![blamed("faces-cross", vec![side(b, 2, 0.0).unwrap(), side(b, 0, 0.0).unwrap()], vec![])]
    });
    assert_eq!((c.given_up, c.kept), (1, true));
    assert!(side(&b, 0, 0.0).is_none() && side(&b, 2, 0.0).is_some());
}

/// A 4 x 4 x 4 box with a strip of cells `share` x its tolerance wide on its top, its six sides painted on their
/// planes but the strip on a plane of its own, tilted by `tilt` radians about the strip's edge.
fn a_strip_on_the_top(share: f64, tilt: f64) -> (Mesh, painting::Painted) {
    let m = common::gridded::strips(4, 2, share);
    let mut painted = common::gridded::all_sides(&m);
    let w = share * m.exact();
    let top = painted.groups.len() - 1;
    let on = |t: usize| (0..3).all(|c| (2.0..=2.0 + w).contains(&m.corner(t, c)[0]));
    let strip: Vec<usize> = painted.groups[top].tris.iter().copied().filter(|&t| on(t)).collect();
    painted.groups[top].tris.retain(|&t| !on(t));
    for &t in &strip {
        painted.owner[t] = painted.groups.len() as i64;
    }
    let surface = Some(Surface::Plane { origin: [2.0, 0.0, 4.0], normal: [-tilt.sin(), 0.0, tilt.cos()] });
    painted.groups.push(painting::Group { id: painted.groups.len(), tris: strip, surface, patch: None, max_deviation: 0.0, tol: None });
    (m, painted)
}

/// The mesh built as one body apart ([`brep::build_apart_checked`]), where the check states no finer tolerance.
fn apart_checked(m: &Mesh, painted: &painting::Painted, check: &brep::Check) -> (brep::Brep, brep::Checked) {
    let facets: Vec<usize> = (0..m.count).collect();
    let body = brep::Apart { mesh: m, facets: &facets, sheet: None, groups: 0..painted.groups.len() };
    brep::build_apart_checked(painted, &[body], check, &Watch::none()).unwrap()
}

/// The core's verdict on the solid in memory.
fn judged(b: &brep::Brep) -> brep::Judged {
    untessellator::solid::judge::judge(b, &Watch::none()).unwrap()
}

/// Edges shorter than the solid's tolerance (a strip's ends, 1.5 and 0.6 x the mesh's): the same solid is valid
/// stating a tolerance under them, and no face is given up; its file is valid.
#[test]
fn a_solid_with_edges_shorter_than_its_tolerance_states_a_finer_one() {
    for share in [1.5, 0.6] {
        let (m, painted) = a_strip_on_the_top(share, 1e-3);
        let plain = brep::build(&m, &painted).unwrap();
        assert!(!judged(&plain).valid);
        let check = brep::Check::new(brep::CHECK_BUDGET, "8");
        let (b, c) = brep::build_checked(&m, &painted, &check, &Watch::none()).unwrap();
        assert_eq!((c.rounds, c.given_up, c.ended, c.kept, b.demoted), (1, 0, brep::Ended::Clean, true, plain.demoted));
        assert_eq!(b.surface_faces(), plain.surface_faces());
        let ends = |e: &brep::Edge| norm(sub(b.vertices[e.start], b.vertices[e.end]));
        let least = b.edges.iter().filter(|e| e.start != e.end).map(ends).fold(f64::INFINITY, f64::min);
        assert!(b.tolerance < least && b.tolerance > 0.8 * least && b.tolerance < plain.tolerance, "{} {least} {}", b.tolerance, plain.tolerance);
        let verdict = step::judge(&step::write(&b, "made"), &Default::default());
        assert!(verdict.valid(), "{verdict:?}");
        // the solid is the one first built but for the tolerance it states
        assert_eq!(step::write(&brep::Brep { tolerance: plain.tolerance, ..b }, "made"), step::write(&plain, "made"));
    }
}

/// A round boss `height` high on a disc 3 high, its radius 4 and the disc's 14, in 64 steps, its tolerance 0.05 and its top in
/// `halves` pieces of one plane, as painted by hand; its facets given from the `from`-th on.
fn a_low_round_boss(height: f64, halves: usize, from: usize) -> (Mesh, painting::Painted) {
    let n = 64;
    let profile = [(0.0, 0.0), (14.0, 0.0), (14.0, 3.0), (4.0, 3.0), (4.0, 3.0 + height), (0.0, 3.0 + height)];
    let soup = revolve(&profile, n, false, &|k, i| if k == 4 { k + i * halves / n } else { k });
    let mut p = soup.p;
    let mut labels = soup.labels;
    p.rotate_left(9 * from);
    labels.rotate_left(from);
    let mut m = Mesh::new(p).unwrap();
    m.set_tolerance(0.05).unwrap();
    let flat = |z: f64, up: f64| Some(Surface::Plane { origin: [0.0, 0.0, z], normal: [0.0, 0.0, up] });
    let round = |radius: f64| Some(Surface::Cylinder { axis: [0.0, 0.0, 1.0], point: [0.0; 3], radius });
    let mut surfaces = vec![flat(0.0, -1.0), round(14.0), flat(3.0, 1.0), round(4.0)];
    surfaces.resize(4 + halves, flat(3.0 + height, 1.0));
    let painted = hand(&labels, &surfaces);
    (m, painted)
}

/// A round boss lower than the solid's tolerance, on a disc: the two rims of its wall have a vertex each, as near each other as
/// the wall is high where they stand at one place round it. The solid is valid stating a tolerance under that, with every
/// face it was painted with; its volume is the mesh's own.
#[test]
fn a_round_boss_lower_than_the_tolerance_is_kept() {
    for height in [0.01, 0.025, 0.04] {
        for from in [0, 7, 147] {
            let (m, painted) = a_low_round_boss(height, 1, from);
            let plain = brep::build(&m, &painted).unwrap();
            assert!(!judged(&plain).valid, "{height} high, from {from}");
            let check = brep::Check::new(brep::CHECK_BUDGET, "8");
            let (b, c) = brep::build_checked(&m, &painted, &check, &Watch::none()).unwrap();
            assert_eq!((c.rounds, c.given_up, c.ended, c.kept), (1, 0, brep::Ended::Clean, true), "{height} high, from {from}");
            assert_eq!((b.surface_faces(), b.facet_faces()), (5, 0), "{height} high, from {from}");
            assert!(b.tolerance < height, "{}", b.tolerance);
            let volume = measured(&step::write(&b, "boss"), "boss", 5);
            let whole = std::f64::consts::PI * (14.0 * 14.0 * 3.0 + 16.0 * height);
            assert!((volume - whole).abs() <= 1e-6 * whole, "{volume}, by hand {whole}");
        }
    }
}

/// The same boss with its top painted as two halves: its upper rim is two arcs, and either of their ends may stand over the
/// lower rim's vertex, which goes round with the order of the facets. Whatever that is, no face is given up.
#[test]
fn a_low_round_boss_with_its_top_in_halves_is_kept_in_any_order() {
    let mut refused = 0;
    let (m, _) = a_low_round_boss(0.025, 2, 0);
    for from in 0..m.count {
        let (m, painted) = a_low_round_boss(0.025, 2, from);
        refused += usize::from(!judged(&brep::build(&m, &painted).unwrap()).valid);
        let check = brep::Check::new(brep::CHECK_BUDGET, "8");
        let (b, c) = brep::build_checked(&m, &painted, &check, &Watch::none()).unwrap();
        assert_eq!((c.rounds, c.given_up, c.ended), (1, 0, brep::Ended::Clean), "from {from}");
        assert_eq!((b.surface_faces(), b.facet_faces()), (6, 0), "from {from}");
    }
    assert!(refused > 0, "no order has the ends over each other");
}

/// A finer tolerance that does not make the solid valid is not kept: the check goes on as without it, and the solid
/// has the tolerance it was built with. One with no edge that short is judged once a round.
#[test]
fn a_finer_tolerance_that_repairs_nothing_is_not_kept() {
    let (m, painted) = a_strip_on_the_top(1.5, 1e-3);
    let plain = brep::build(&m, &painted).unwrap();
    let judged = std::cell::RefCell::new(Vec::new());
    let judge = |b: &brep::Brep| {
        judged.borrow_mut().push(b.tolerance);
        brep::Judged { valid: false, blames: Vec::new(), line: "made".into() }
    };
    let check = brep::Check::by(&judge, 0.5, "8");
    let (b, c) = brep::build_checked(&m, &painted, &check, &Watch::none()).unwrap();
    assert_eq!((c.rounds, c.given_up, c.ended, c.kept), (1, 0, brep::Ended::NothingToGiveUp, false));
    assert_eq!((b.tolerance, judged.borrow().len()), (plain.tolerance, 2));
    assert!(judged.borrow()[1] < plain.tolerance);
    let (mesh, painted) = six_sides();
    judged.borrow_mut().clear();
    brep::build_checked(&mesh, &painted, &check, &Watch::none()).unwrap();
    assert_eq!(judged.borrow().len(), 1);
}

/// A plate of 4 x 4 at x = 6.
const PLATE: [V3; 4] = [[6.0, 0.0, 0.0], [6.0, 4.0, 0.0], [6.0, 4.0, 4.0], [6.0, 0.0, 4.0]];

/// The mesh with `plates` (each four corners, in turn) beside it, each painted on its plane: open sheets. Its tolerance,
/// x the diagonal, stays what it was.
fn beside_plates((alone, mut painted): (Mesh, painting::Painted), plates: &[[V3; 4]]) -> (Mesh, painting::Painted) {
    let mut at: Vec<f64> = (0..alone.count * 3).flat_map(|c| alone.corner(c / 3, c % 3)).collect();
    for &[a, b, c, d] in plates {
        let (id, first) = (painted.groups.len(), at.len() / 9);
        at.extend([a, b, c, a, c, d].concat());
        painted.owner.extend([id as i64; 2]);
        let surface = Some(Surface::Plane { origin: a, normal: normalize(cross(sub(b, a), sub(c, a))) });
        painted.groups.push(painting::Group { id, tris: vec![first, first + 1], surface, patch: None, max_deviation: 0.0, tol: None });
    }
    let mut mesh = Mesh::new(at).unwrap();
    mesh.on_rel = alone.on_rel;
    (mesh, painted)
}

/// A box and the plate beside it are checked each on its own, and what the checks did is kept of both or of neither:
/// where the one is repaired by giving up a face (so says the judge) while the other stays no valid solid, the file is
/// not valid, and the solid is the one first built, as it is of bodies built apart.
#[test]
fn a_repair_of_a_solid_or_of_the_sheet_beside_it_is_kept_of_both_or_of_neither() {
    let (m, painted) = beside_plates(six_sides(), &[PLATE]);
    let plain = unchecked(&m, &painted);
    for repaired in ["the sheet", "the solid"] {
        let judge = |b: &brep::Brep| {
            let sheet = b.sheets() == b.bodies;
            let face = if sheet { side(b, 0, 6.0) } else { side(b, 2, 4.0) };
            let blames = match face {
                Some(f) if sheet == (repaired == "the sheet") => vec![blamed("loop-open", vec![f], vec![])],
                _ => Vec::new(),
            };
            brep::Judged { valid: sheet == (repaired == "the sheet") && blames.is_empty(), blames, line: "made".into() }
        };
        let (b, c) = brep::build_checked(&m, &painted, &brep::Check::by(&judge, 1.0, "8"), &Watch::none()).unwrap();
        assert_eq!((c.given_up, c.ended, c.kept, b.demoted), (1, brep::Ended::NothingToGiveUp, false, 0), "{repaired}");
        assert_eq!(step::write(&b, "a"), plain, "{repaired}");
    }
}

/// Where nothing is kept, all that the checks gave up is told, of the part it did not mend as of the other: a side of a box,
/// which makes it valid, and one plate of two, which makes the sheets no better.
#[test]
fn what_was_given_up_and_gone_back_on_is_told_of_both() {
    let (m, painted) = beside_plates(six_sides(), &[PLATE, [[6.0, 0.0, 0.0], [6.0, 0.0, 4.0], [10.0, 0.0, 4.0], [10.0, 0.0, 0.0]]]);
    let judge = |b: &brep::Brep| {
        let sheet = b.sheets() == b.bodies;
        let face = if sheet { side(b, 0, 6.0) } else { side(b, 2, 4.0) };
        let blames: Vec<_> = face.map(|f| blamed("loop-open", vec![f], vec![])).into_iter().collect();
        brep::Judged { valid: !sheet && blames.is_empty(), blames, line: "made".into() }
    };
    let (b, c) = brep::build_checked(&m, &painted, &brep::Check::by(&judge, 1.0, "8"), &Watch::none()).unwrap();
    assert_eq!((c.given_up, c.area, c.kept, b.demoted), (2, 32.0, false, 0));
    assert_eq!(step::write(&b, "a"), unchecked(&m, &painted));
}

/// The solid and the sheets beside it may each give up the share of their own facets' area, as bodies built apart may: a
/// box's side, a sixth of its area, and one plate of two, half of theirs. Neither draws on what the other leaves.
#[test]
fn a_solid_and_its_sheets_each_have_the_budget_of_their_own_area() {
    let (m, painted) = beside_plates(six_sides(), &[PLATE, [[6.0, 0.0, 0.0], [6.0, 0.0, 4.0], [10.0, 0.0, 4.0], [10.0, 0.0, 0.0]]]);
    let blames = |b: &brep::Brep| {
        let face = if b.sheets() == b.bodies { side(b, 0, 6.0) } else { side(b, 2, 4.0) };
        face.map(|f| vec![blamed("loop-open", vec![f], vec![])]).unwrap_or_default()
    };
    for (budget, given_up, ended, kept) in
        [(0.15, 0, brep::Ended::Budget, false), (0.49, 1, brep::Ended::Budget, false), (0.51, 2, brep::Ended::Clean, true)]
    {
        let (b, c) = checked_by(&m, &painted, budget, &blames);
        assert_eq!((c.given_up, c.area, c.mesh_area), (given_up, 16.0 * given_up as f64, 128.0), "{budget}");
        assert_eq!((c.ended, c.kept, b.demoted), (ended, kept, if kept { given_up } else { 0 }), "{budget}");
    }
}

/// A finer tolerance a solid states is the whole file's, an open sheet beside it with it, where the sheet is valid by it
/// too: a plate beside the box. Where the sheet is valid by its own alone (so says the judge) none is stated, and the
/// solid is repaired as without it.
#[test]
fn a_finer_tolerance_is_the_sheets_too_or_is_not_stated() {
    let (m, painted) = beside_plates(a_strip_on_the_top(1.5, 1e-3), &[PLATE]);
    let plain = brep::build(&m, &painted).unwrap();
    assert!(!judged(&plain).valid);
    for held in [true, false] {
        let judge = |b: &brep::Brep| {
            let coarse = !held && b.sheets() == b.bodies && b.tolerance < plain.tolerance;
            if coarse { brep::Judged { valid: false, blames: Vec::new(), line: "made".into() } } else { judged(b) }
        };
        let check = brep::Check::by(&judge, brep::CHECK_BUDGET, "8");
        let (b, c) = brep::build_checked(&m, &painted, &check, &Watch::none()).unwrap();
        assert_eq!((b.bodies, b.sheets(), c.given_up, c.ended, c.kept), (2, 1, usize::from(!held), brep::Ended::Clean, true), "{held}");
        assert_eq!(b.tolerance < plain.tolerance, held, "{} of {}", b.tolerance, plain.tolerance);
        let verdict = step::judge(&step::write(&b, "made"), &Default::default());
        assert!(verdict.valid(), "{held}: {verdict:?}");
    }
}

/// A solid whose file the checks refuse (a strip a little wider than the tolerance, on a plane of its own: its
/// corners at either end lie closer than the checks' tolerance, vertices that coincide) is repaired by the check
/// where no finer tolerance may be stated (built apart): the strip is given up as facets, and the file is valid.
#[test]
fn a_solid_the_checks_refuse_is_repaired_by_giving_up_a_face() {
    let (m, painted) = a_strip_on_the_top(1.5, 1e-3);
    let plain = brep::build(&m, &painted).unwrap();
    let first = judged(&plain);
    assert!(!first.blames.is_empty() && first.line.starts_with("the checks find"), "{}", first.line);
    let check = brep::Check::new(brep::CHECK_BUDGET, "8");
    let (b, c) = apart_checked(&m, &painted, &check);
    assert_eq!((c.rounds, c.given_up, c.ended, c.kept), (2, 1, brep::Ended::Clean, true));
    assert!(c.share() > 0.0 && c.share() < brep::CHECK_BUDGET, "{}", c.share());
    assert_eq!((plain.surface_faces(), b.surface_faces()), (8, 7));
    let [d] = &b.demotions[..] else { panic!("{:?}", b.demotions) };
    assert!(matches!(&d.reason, brep::Reason::Check(k) if first.blames.iter().any(|x| &x.kind == k)), "{:?}", d.reason);
    let written = step::write(&b, "made");
    let verdict = step::judge(&written, &Default::default());
    assert!(verdict.valid(), "{verdict:?}");
    assert_ne!(written, step::write(&plain, "made"));
    close_solid(b);
    // with no budget the strip may not go: the solid as first built, refused
    let check = brep::Check::new(0.0, "8");
    let (b, c) = apart_checked(&m, &painted, &check);
    assert_eq!((c.rounds, c.given_up, c.ended, c.kept), (1, 0, brep::Ended::Budget, false));
    assert_eq!(step::write(&b, "made"), step::write(&plain, "made"));
}

/// A strip narrower than the tolerance given up (built apart, as above) is not repaired: its facets leave the file refused, and the check
/// ends at a budget of 5% (a whole side, a sixth of the area, would be next), the solid as first built.
#[test]
fn a_strip_narrower_than_the_tolerance_given_up_stays_refused() {
    let (m, painted) = a_strip_on_the_top(0.6, 1e-3);
    let check = brep::Check::new(0.05, "8");
    let (b, c) = apart_checked(&m, &painted, &check);
    assert_eq!((c.given_up, c.ended, c.kept), (1, brep::Ended::Budget, false));
    // not repaired: the solid and its file as first built, the unchecked ones
    let plain = step::write(&brep::build(&m, &painted).unwrap(), "made");
    assert_eq!(step::write(&b, "made"), plain);
    assert!(!step::judge(&plain, &Default::default()).valid());
}

/// A box whose top is unpainted facets, with a patch of them finer than the solid's tolerance (a grid of cells
/// 0.4 x the tolerance): merged as the solid is built, no two of its vertices end within the tolerance of each
/// other, each stays where it was in the mesh, and every mesh vertex of the top has one within the tolerance.
#[test]
fn a_patch_of_facets_finer_than_the_tolerance_is_merged_to_vertices_apart() {
    let plain = Mesh::new(gridded_box([&lines(4, &[]), &lines(4, &[]), &lines(4, &[])])).unwrap();
    let tol = brep::build(&plain, &common::gridded::all_but_the_top(&plain)).unwrap().tolerance;
    let dense: Vec<f64> = (1..12).map(|i| 2.0 + 0.4 * tol * i as f64).collect();
    let mesh = Mesh::new(gridded_box([&lines(4, &dense), &lines(4, &dense), &lines(4, &[])])).unwrap();
    let painted = common::gridded::all_but_the_top(&mesh);
    let b = brep::build(&mesh, &painted).unwrap();
    assert_eq!(b.tolerance, tol);
    let top: Vec<V3> = b.vertices.iter().copied().filter(|v| v[2] == 4.0).collect();
    let corners: Vec<V3> =
        (0..mesh.count).flat_map(|t| (0..3).map(move |c| (t, c))).map(|(t, c)| mesh.corner(t, c)).filter(|v| v[2] == 4.0).collect();
    for (i, p) in top.iter().enumerate() {
        for q in &top[i + 1..] {
            assert!(norm(sub(*p, *q)) > tol, "{p:?} and {q:?} within the tolerance {tol}");
        }
        assert!(corners.iter().any(|c| norm(sub(*c, *p)) < 1e-12), "{p:?} moved");
    }
    for c in &corners {
        assert!(top.iter().any(|p| norm(sub(*c, *p)) <= tol), "{c:?} has no vertex within the tolerance");
    }
    close_solid(b);
}

/// Clean means valid: faces given up in round 1, round 2 blames nothing yet the judge finds the solid no valid one
/// (what it refuses names no face): nothing is left to give up, and the first solid comes back.
#[test]
fn a_solid_not_valid_with_nothing_blamed_is_not_kept() {
    let (mesh, painted) = six_sides();
    let plain = unchecked(&mesh, &painted);
    let judge = |b: &brep::Brep| match side(b, 2, 4.0) {
        Some(f) => brep::Judged { valid: false, blames: vec![blamed("loop-open", vec![f], vec![])], line: "made".into() },
        None => brep::Judged { valid: false, blames: Vec::new(), line: "not closed".into() },
    };
    let check = brep::Check::by(&judge, 0.5, "8");
    let (b, c) = brep::build_checked(&mesh, &painted, &check, &Watch::none()).unwrap();
    assert_eq!((c.rounds, c.given_up, c.ended, c.kept, b.demoted), (2, 1, brep::Ended::NothingToGiveUp, false, 0));
    assert_eq!(step::write(&b, "a"), plain);
}

/// A prism of `n` sides round a circle of 10, 20 high, its ends fans: a coarse cylinder.
fn prism(n: usize) -> (Vec<V3>, Vec<[u32; 3]>) {
    let ring = |z: f64| (0..n).map(move |i| (std::f64::consts::TAU * i as f64 / n as f64).sin_cos()).map(move |(s, c)| [10.0 * c, 10.0 * s, z]);
    let mut positions: Vec<V3> = ring(0.0).chain(ring(20.0)).collect();
    positions.extend([[0.0; 3], [0.0, 0.0, 20.0]]);
    let at = |row: usize, i: usize| (row * n + i % n) as u32;
    let (bottom, top) = (2 * n as u32, 2 * n as u32 + 1);
    let sides = (0..n).flat_map(|i| {
        [[at(0, i), at(0, i + 1), at(1, i + 1)], [at(0, i), at(1, i + 1), at(1, i)], [bottom, at(0, i + 1), at(0, i)], [top, at(1, i), at(1, i + 1)]]
    });
    (positions, sides.collect())
}

fn mesh_of(positions: &[V3], triangles: &[[u32; 3]]) -> Mesh {
    Mesh::new(triangles.iter().flatten().flat_map(|&i| positions[i as usize]).collect()).unwrap()
}

/// `Brep::off_mesh`: nothing of the exact parts is off their meshes, nor of a coarse cylinder, whose rims bulge many
/// tolerances past the mesh's chords; a corner moved off is told, with how far, and so is a rim whose circle is made
/// larger, each with its faces.
#[test]
fn a_solids_corners_and_edges_off_its_mesh_are_told() {
    let none = Watch::none();
    for name in EXACT {
        let (mesh, painted) = painted(name);
        assert_eq!(brep::build(&mesh, &painted).unwrap().off_mesh(&mesh, &none).unwrap(), vec![], "{name}");
    }
    let (positions, triangles) = prism(24);
    let mesh = mesh_of(&positions, &triangles);
    let mut b = untessellator::reconstruct(&positions, &triangles, 1e-3).unwrap().remove(0).brep;
    assert_eq!((b.surface_faces(), b.facet_faces()), (3, 0));
    let sagitta = 10.0 * (1.0 - (std::f64::consts::PI / 24.0).cos());
    assert!(sagitta > 20.0 * b.tolerance, "the chords are no coarser than the tolerance");
    assert_eq!(b.off_mesh(&mesh, &none).unwrap(), vec![]);

    let rim = b.edges.iter().position(|e| matches!(e.curve, brep::EdgeCurve::Circle { .. })).unwrap();
    if let brep::EdgeCurve::Circle { radius, .. } = &mut b.edges[rim].curve {
        *radius += 0.5;
    }
    let off = b.off_mesh(&mesh, &none).unwrap();
    assert_eq!(off.iter().map(|o| o.what).collect::<Vec<_>>(), [brep::Stray::Edge(rim)]);
    assert!(off[0].gap > 0.5 && off[0].gap < 0.5 + 1.1 * sagitta, "{off:?}");
    assert_eq!(b.faces_at(off[0].what, &none).len(), 2);

    let (mesh, painted) = painted("SampleBracket");
    let mut b = brep::build(&mesh, &painted).unwrap();
    // out past the corner of the mesh's box nearest it: that far from every facet
    let far = |p: V3| dot(p, [1.0, 1.0, 1.0]);
    let v = (0..b.vertices.len()).max_by(|&x, &y| far(b.vertices[x]).total_cmp(&far(b.vertices[y]))).unwrap();
    b.vertices[v] = add(b.vertices[v], scale([1.0, 1.0, 1.0], 100.0 * b.tolerance));
    let off = b.off_mesh(&mesh, &none).unwrap();
    // within what the mesh's tolerance allows, whatever finer one the solid states
    let (was, tol) = (b.vertices[v], b.tolerance);
    b.vertices[v] = sub(was, scale([1.0, 1.0, 1.0], 99.0 * tol));
    b.tolerance = 0.01 * tol;
    assert_eq!(b.off_mesh(&mesh, &none).unwrap(), vec![]);
    (b.vertices[v], b.tolerance) = (was, tol);
    let corner = off.iter().find(|o| o.what == brep::Stray::Corner(v)).unwrap();
    assert!(corner.gap > 99.0 * b.tolerance && corner.gap < 174.0 * b.tolerance, "{corner:?}");
    assert!(b.faces_at(corner.what, &none).len() >= 3);
}

/// Two coarse cylinders end to end, a gap of a few tolerances between them and one turned by half a side: the corners
/// of each lie by the middles of the other's rim, nearer it than its own chords. The rims bulge past their own faces'
/// facets as they should, whatever other facets are near: nothing is off the mesh.
#[test]
fn an_edge_is_allowed_what_its_own_faces_stand_off() {
    let n = 24;
    let (one, triangles) = prism(n);
    let (sin, cos) = (std::f64::consts::PI / n as f64).sin_cos();
    let turned = one.iter().map(|p| [cos * p[0] - sin * p[1], sin * p[0] + cos * p[1], p[2] + 20.01]);
    let positions: Vec<V3> = one.iter().copied().chain(turned).collect();
    let k = one.len() as u32;
    let both: Vec<[u32; 3]> = triangles.iter().copied().chain(triangles.iter().map(|t| t.map(|i| i + k))).collect();
    let mesh = mesh_of(&positions, &both);
    let b = brep::build(&mesh, &common::hints::painted(&mesh)).unwrap();
    assert_eq!((b.bodies, b.surface_faces(), b.facet_faces()), (2, 6, 0));
    assert!(0.01 > 5.0 * b.tolerance, "the gap is within what any edge may be off");
    assert_eq!(b.off_mesh(&mesh, &Watch::none()).unwrap(), vec![]);
}

/// A coarse cone cut square to its axis, its side 65 degrees from its ends: a rim stands farther off its chords than
/// the cone does, by the sine of that. It is where the two surfaces meet, and nothing is off the mesh.
#[test]
fn an_edge_of_surfaces_not_square_to_each_other_is_on_the_mesh() {
    let (mut positions, triangles) = prism(24);
    let narrower = 25.0_f64.to_radians().tan() / 10.0;
    for p in &mut positions {
        p[2] *= 0.4;
        let share = 1.0 - narrower * p[2];
        (p[0], p[1]) = (share * p[0], share * p[1]);
    }
    let mesh = mesh_of(&positions, &triangles);
    let b = untessellator::reconstruct(&positions, &triangles, 1e-3).unwrap().remove(0).brep;
    assert_eq!((b.surface_faces(), b.facet_faces()), (3, 0));
    assert_eq!(b.off_mesh(&mesh, &Watch::none()).unwrap(), vec![]);
}

/// A straight shaft whose edge is rounded in two rows of 45 degrees, 64 steps round. Any three circles round one axis lie
/// on a sphere or a torus, so the wall and the first row fit one through all their corners; it bulges 0.65 mm where the
/// mesh is straight. reconstruct keeps the wall a cylinder, as the flow it runs does.
#[test]
fn a_straight_wall_beside_a_round_stays_straight() {
    let n = 64u32;
    let rings = [(0.0, 19.4294), (10.1488, 19.4294), (15.185, 17.3434), (17.271, 12.3072)];
    let mut points: Vec<V3> = Vec::new();
    for (z, r) in rings {
        points.extend((0..n).map(|i| {
            let (sin, cos) = (std::f64::consts::TAU * f64::from(i) / f64::from(n)).sin_cos();
            [r * cos, r * sin, z]
        }));
    }
    points.extend([[0.0; 3], [0.0, 0.0, 17.271]]);
    let mut triangles: Vec<[u32; 3]> = Vec::new();
    for i in 0..n {
        let k = (i + 1) % n;
        for a in [0, n, 2 * n] {
            triangles.extend([[a + i, a + k, a + n + k], [a + i, a + n + k, a + n + i]]);
        }
        triangles.extend([[4 * n, k, i], [4 * n + 1, 3 * n + i, 3 * n + k]]);
    }
    let made = untessellator::reconstruct(&points, &triangles, 0.05).unwrap();
    let wall = |f: &brep::Face| matches!(f.surface, brep::FaceSurface::Cylinder { radius, .. } if (radius - 19.4294).abs() < 0.05);
    assert_eq!(made[0].brep.faces.iter().filter(|f| wall(f)).count(), 1, "the wall is no cylinder");
}

/// reconstruct checks each body's solid and repairs it alone: of two circles drawn into turned squares, the first is a
/// valid file with nothing off its mesh once faces are given up, whatever comes of the second, which the check cannot
/// bring that far and leaves as it was first built.
#[test]
fn reconstruct_gives_up_the_faces_behind_a_defect() {
    let (mesh, beside) = (common::gridded::round_to_square(96, 8, 0.3), common::gridded::round_to_square(16, 8, 0.3));
    let mut points: Vec<V3> = mesh.positions.as_chunks::<3>().0.to_vec();
    points.extend(beside.positions.as_chunks::<3>().0.iter().map(|p| add(*p, [50.0, 0.0, 0.0])));
    let triangles: Vec<[u32; 3]> = (0..points.len() as u32 / 3).map(|t| [3 * t, 3 * t + 1, 3 * t + 2]).collect();
    let made = untessellator::reconstruct(&points, &triangles, 0.05).unwrap();
    let [one, other] = &made[..] else { panic!("{} solids", made.len()) };
    let (text, _, omitted) = step::write_reported(&one.brep, "loft");
    assert_eq!(step::judge(&text, &omitted).blockers, Vec::<String>::new());
    assert_eq!(one.brep.off_mesh(&mesh, &Watch::none()).unwrap(), vec![]);
    let c = one.checked;
    assert!(c.given_up > 0 && c.kept && c.ended == brep::Ended::Clean && c.share() <= brep::CHECK_BUDGET, "{c:?}");
    assert!(other.checked.ended != brep::Ended::Clean && !other.checked.kept, "{:?}", other.checked);
}

/// Solids whose edges leave the mesh, where a judge finds every file valid: the check gives up the faces there and ends
/// with nothing off the mesh; with no area to give up it returns the solid as it was, byte for byte.
#[test]
fn the_check_gives_up_faces_that_leave_the_mesh() {
    let none = Watch::none();
    let judge = |_: &brep::Brep| brep::Judged { valid: true, blames: Vec::new(), line: "made".into() };
    for (around, up, turn, rel) in [(32, 12, 0.0, 1e-3), (32, 4, 0.3, 5e-4), (16, 8, 0.3, 2e-3)] {
        let (m, painted) = common::gridded::painted_loft(around, up, turn, rel);
        let plain = brep::build(&m, &painted).unwrap();
        let off = plain.off_mesh(&m, &none).unwrap();
        assert!(!off.is_empty(), "{around} x {up}: nothing to repair");
        let (b, c) = brep::build_checked(&m, &painted, &brep::Check::by(&judge, 0.15, "8"), &none).unwrap();
        assert_eq!((c.ended, c.kept, b.off_mesh(&m, &none).unwrap()), (brep::Ended::Clean, true, vec![]), "{around} x {up}");
        assert!(c.given_up > 0 && c.share() < 0.15, "{around} x {up}: {c:?}");
        let why = |d: &&brep::Demotion| matches!(&d.reason, brep::Reason::Check(k) if brep::Stray::NAMES.contains(&k.as_str()));
        assert_eq!(b.demotions.iter().filter(why).count(), c.given_up, "{around} x {up}");
        let (b, c) = brep::build_checked(&m, &painted, &brep::Check::by(&judge, 0.0, "8"), &none).unwrap();
        assert_eq!((c.rounds, c.given_up, c.ended, c.kept), (1, 0, brep::Ended::Budget, false), "{around} x {up}");
        assert_eq!(step::write(&b, "a"), step::write(&plain, "a"), "{around} x {up}");
    }
}

/// A solid no valid file as first built, valid after the first give-ups but still off the mesh, and the next past the
/// area: the valid one is kept, not the one first built, and it is the last the judge was given.
#[test]
fn the_first_valid_solid_is_kept_where_the_mesh_is_not_reached() {
    let none = Watch::none();
    let (m, painted) = common::gridded::painted_loft(32, 10, 0.2, 1e-3);
    let given = std::cell::RefCell::new(Vec::new());
    let judge = |b: &brep::Brep| {
        given.borrow_mut().push(b.demoted);
        brep::Judged { valid: given.borrow().len() > 1, blames: Vec::new(), line: "made".into() }
    };
    let (_, all) = brep::build_checked(&m, &painted, &brep::Check::by(&judge, 1.0, "8"), &none).unwrap();
    assert_eq!((all.rounds, all.given_up, all.ended), (3, 3, brep::Ended::Clean));
    given.borrow_mut().clear();
    let (b, c) = brep::build_checked(&m, &painted, &brep::Check::by(&judge, 0.99 * all.share(), "8"), &none).unwrap();
    assert_eq!((c.rounds, c.given_up, c.ended, c.kept), (2, 2, brep::Ended::Budget, true));
    assert!(c.area > 0.0 && c.area < all.area);
    assert!(!b.off_mesh(&m, &none).unwrap().is_empty());
    assert_eq!(given.borrow().last(), Some(&b.demoted));
}

/// A solid found valid is kept beside an open sheet as it is alone, whatever its check ended at: still off its mesh, the next
/// face past the budget after some given up (a loft), and the same of the two built apart; or none left to give up, and a finer
/// tolerance stated (a box whose floor is painted on a plane under it, the judge finding no more valid once that is given up).
#[test]
fn a_valid_solid_off_its_mesh_is_kept_beside_a_sheet() {
    let none = Watch::none();
    let plate = |[x, y, z]: V3| [[x, y, z], [x, y + 1.0, z], [x, y + 1.0, z + 1.0], [x, y, z + 1.0]];
    let loft = common::gridded::painted_loft(32, 10, 0.2, 1e-3);
    let mut strip = a_strip_on_the_top(1.5, 1e-3);
    strip.1.groups[4].surface = Some(Surface::Plane { origin: [0.0, 0.0, -20.0 * strip.0.exact()], normal: [0.0, 0.0, -1.0] });
    // each plate in the solid's own bounds: one outside the loft's round, one in the box
    for (name, (m, painted), plate, finer) in [("a loft", loft, plate([14.0, 13.0, 0.0]), false), ("a strip", strip, plate([2.0; 3]), true)] {
        let plain = brep::build(&m, &painted).unwrap();
        assert!(!plain.off_mesh(&m, &none).unwrap().is_empty(), "{name}");
        let judge = |b: &brep::Brep| {
            let solid = if finer { b.tolerance < plain.tolerance && b.demoted == plain.demoted } else { b.demoted > plain.demoted };
            brep::Judged { valid: solid || b.sheets() == b.bodies, blames: Vec::new(), line: "made".into() }
        };
        let checked = |m: &Mesh, painted: &painting::Painted, budget: f64| {
            brep::build_checked(m, painted, &brep::Check::by(&judge, budget, "8"), &none).unwrap()
        };
        let (budget, ended) =
            if finer { (1.0, brep::Ended::NothingToGiveUp) } else { (0.99 * checked(&m, &painted, 1.0).1.share(), brep::Ended::Budget) };
        let (alone, was) = checked(&m, &painted, budget);
        assert_eq!((was.ended, was.valid, was.kept, was.given_up == 0), (ended, true, true, finer), "{name}: {was:?}");
        assert_eq!((alone.tolerance < plain.tolerance, alone.demoted > plain.demoted), (finer, !finer), "{name}");

        let groups = painted.groups.len();
        let (both, painted) = beside_plates((m, painted), &[plate]);
        let (b, c) = checked(&both, &painted, budget);
        assert_eq!((c.rounds, c.given_up, c.area, c.ended), (was.rounds + 1, was.given_up, was.area, ended), "{name}");
        assert_eq!((c.valid, c.kept, b.sheets(), b.tolerance, b.demoted), (true, true, 1, alone.tolerance, alone.demoted), "{name}");
        assert_eq!((b.faces.len(), b.edges.len()), (alone.faces.len() + 1, alone.edges.len() + 4), "{name}");

        // built apart none states a finer tolerance
        if finer {
            continue;
        }
        let facets: [Vec<usize>; 2] = [(0..both.count - 2).collect(), vec![both.count - 2, both.count - 1]];
        let meshes = facets.each_ref().map(|facets| {
            let mut part = Mesh::new(facets.iter().flat_map(|&t| [0, 1, 2].map(|k| both.corner(t, k))).flatten().collect()).unwrap();
            part.on_rel = both.on_rel;
            part
        });
        let apart = [
            brep::Apart { mesh: &meshes[0], facets: &facets[0], sheet: None, groups: 0..groups },
            brep::Apart { mesh: &meshes[1], facets: &facets[1], sheet: Some(&both), groups: groups..groups + 1 },
        ];
        let (b, c) = brep::build_apart_checked(&painted, &apart, &brep::Check::by(&judge, budget, "8"), &none).unwrap();
        assert_eq!(
            (c.given_up, c.ended, c.valid, c.kept, b.sheets(), b.demoted),
            (was.given_up, ended, true, true, 1, alone.demoted),
            "{name}, apart"
        );
    }
}

/// A solid valid only stating a finer tolerance, with edges off the mesh: the finer tolerance alone does not end the
/// check, and where the mesh is not reached the solid is kept stating it, with none given up.
#[test]
fn a_solid_stating_a_finer_tolerance_is_still_brought_onto_the_mesh() {
    let none = Watch::none();
    let (m, painted) = common::gridded::painted_loft(96, 8, 0.3, 1e-2);
    let plain = brep::build(&m, &painted).unwrap();
    let judge = |b: &brep::Brep| brep::Judged { valid: b.tolerance < plain.tolerance, blames: Vec::new(), line: "made".into() };
    let (b, c) = brep::build_checked(&m, &painted, &brep::Check::by(&judge, 0.5, "8"), &none).unwrap();
    assert!(c.rounds > 1, "ended at the finer tolerance: {c:?}");
    assert_eq!((c.given_up, c.ended, c.kept, b.demoted), (0, brep::Ended::NothingToGiveUp, true, plain.demoted));
    assert!(b.tolerance < plain.tolerance && !b.off_mesh(&m, &none).unwrap().is_empty());
}
