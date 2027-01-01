//! Where a solid's volume differs from its mesh's: the gap between each facet of the mesh and the face of the solid it
//! lies in. A facet of a face on a surface stands off that surface (a chord under a round face, a plane fitted a little
//! off its facets); the volume between the two is what the face adds to the mesh's volume where the surface lies
//! outside the facet, or takes from it where it lies inside. A facet the solid keeps as a facet has no gap.
//!
//! For the numbers, each facet's gap is measured along the facet's own normal (the height of the surface over the
//! facet), integrated over the facet: summed over a face's facets, the volume between them and the surface. What the
//! faces' borders add or take where two surfaces meet off the mesh's edge is not in it. An open sheet beside the bodies
//! encloses nothing, so its facets have no gap either. For the drawing, each facet
//! gives the vector from points of it to the nearest of the surface (the same from both the facets sharing an edge).

use super::manual::num;
use std::sync::Arc;
use untessellator_core::brep::{Brep, FaceSurface};
use untessellator_core::geom::{V3, add, cross, dot, norm, scale, sub};
use untessellator_core::mesh::Mesh;
use untessellator_core::nurbs::Nurbs;
use untessellator_core::painting::{Painted, patch_kind};
use untessellator_core::surface::{Kind, Surface};
use untessellator_core::watch::Watch;

/// A surface a face of the solid lies on: a fitted one, or a patch's B-spline.
#[derive(Clone, Debug)]
enum Shape {
    Fitted(Surface),
    Patch(Arc<Nurbs>),
}

impl Shape {
    /// The signed distance of `q` from it and its unit normal at the point of it nearest `q` (a patch's, from one
    /// search for that point).
    fn foot(&self, q: V3) -> (f64, V3) {
        match self {
            Shape::Fitted(s) => (s.distance(q), s.normal(q)),
            Shape::Patch(n) => n.nearest(q, None).map_or((f64::NAN, [0.0, 0.0, 1.0]), |f| (f.distance, f.normal)),
        }
    }

    fn distance(&self, q: V3) -> f64 {
        self.foot(q).0
    }

    fn normal(&self, q: V3) -> V3 {
        self.foot(q).1
    }

    /// Its kind's name ("plane" .. "torus", "patch", "extrusion"), and whether it is curved.
    fn kind(&self) -> (&'static str, bool) {
        match self {
            Shape::Fitted(s) => (s.kind().name(), s.kind() != Kind::Plane),
            Shape::Patch(n) => (patch_kind(n), true),
        }
    }
}

/// A face of the solid on a surface: the surface, which way is out of the material along its normal (1 or -1), and the
/// painting's group it came from (usize::MAX: none).
#[derive(Clone, Debug)]
struct On {
    surface: Shape,
    out: f64,
    group: usize,
}

/// What the gaps of a solid are measured from, kept from its build: its faces on surfaces, and each facet of the mesh's
/// one (u32::MAX: the solid keeps it as a facet).
#[derive(Debug, Default)]
pub struct Basis {
    faces: Vec<On>,
    of: Vec<u32>,
}

impl Basis {
    /// None built yet.
    pub const fn empty() -> Basis {
        Basis { faces: Vec::new(), of: Vec::new() }
    }
}

/// The basis of the solid `b`, built from `painted`: of its bodies, the open sheets beside them having no volume.
pub fn basis(b: &Brep, painted: &Painted) -> Basis {
    let mut entry = vec![u32::MAX; b.faces.len()];
    let mut faces = Vec::new();
    let mut of = Vec::with_capacity(b.facet_face.len());
    // each patch face's surface, made once from the face's numbers
    let mut made: Vec<Option<Arc<Nurbs>>> = vec![None; b.faces.len()];
    let shape = |f: usize, made: &mut Vec<Option<Arc<Nurbs>>>| -> Option<Shape> {
        let face = b.faces.get(f).filter(|face| b.shells.get(face.shell).is_none_or(|s| s.open.is_none()))?;
        if let Some(s) = face.fit {
            return Some(Shape::Fitted(s));
        }
        let FaceSurface::BSpline { degree, count, control, knots } = &face.surface else { return None };
        if made[f].is_none() {
            made[f] = Nurbs::new(*degree, *count, control.clone(), knots.clone(), &Watch::none()).map(Arc::new);
        }
        made[f].clone().map(Shape::Patch)
    };
    for (t, &f) in b.facet_face.iter().enumerate() {
        // a body's face on a fitted surface or a patch; a facet face has no gap
        let Some((face, surface)) = shape(f, &mut made).and_then(|s| b.faces.get(f).map(|face| (face, s))) else {
            of.push(u32::MAX);
            continue;
        };
        if entry[f] == u32::MAX {
            entry[f] = u32::try_from(faces.len()).unwrap_or(u32::MAX);
            let group = painted.owner.get(t).and_then(|&g| usize::try_from(g).ok()).unwrap_or(usize::MAX);
            faces.push(On { surface, out: if face.same_sense { 1.0 } else { -1.0 }, group });
        }
        of.push(entry[f]);
    }
    Basis { faces, of }
}

/// A rule exact to the fifth degree on a triangle: each point's weights of the three corners, and its own weight.
const RULE: [([f64; 3], f64); 7] = {
    const A: f64 = 0.059_715_871_789_769_8;
    const B: f64 = 0.470_142_064_105_115_1;
    const C: f64 = 0.797_426_985_353_087_3;
    const D: f64 = 0.101_286_507_323_456_3;
    const W1: f64 = 0.132_394_152_788_506_2;
    const W2: f64 = 0.125_939_180_544_827_1;
    [([1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0], 0.225), ([A, B, B], W1), ([B, A, B], W1), ([B, B, A], W1), ([C, D, D], W2), ([D, C, D], W2), ([D, D, C], W2)]
};

/// The parts each side of a curved facet is drawn in.
const PARTS: usize = 4;

/// How far along the unit `n` from `p` the surface lies (negative: behind): where the line meets it, found from `p`
/// by Newton's steps. `out`: which way along the surface's normal `n` points. A line that runs along the surface, or
/// finds it nowhere near: the surface's own distance, signed along `n`.
fn height(s: &Shape, p: V3, n: V3, out: f64) -> f64 {
    let near = -s.distance(p) * out;
    let mut t = 0.0;
    for _ in 0..8 {
        let q = add(p, scale(n, t));
        let (dq, nq) = s.foot(q);
        let slope = dot(nq, n);
        if slope.abs() < 0.25 {
            return near;
        }
        let step = dq / slope;
        t -= step;
        if step.abs() <= 1e-13 * (1.0 + t.abs()) {
            break;
        }
    }
    // a surface met far past its own distance is another sheet of it (a cylinder's far side)
    if t.is_finite() && t.abs() <= 4.0 * near.abs() + 1e-9 { t } else { near }
}

/// A point of the triangle by its corners' weights.
fn mix([a, b, c]: [V3; 3], w: [f64; 3]) -> V3 {
    add(add(scale(a, w[0]), scale(b, w[1])), scale(c, w[2]))
}

/// What a face's facets add up to.
#[derive(Clone, Copy)]
struct Sum {
    facets: usize,
    area: f64,
    added: f64,
    removed: f64,
    /// The gap farthest from none, signed (out of the material: positive), and where on the mesh.
    worst: f64,
    at: V3,
    lo: V3,
    hi: V3,
}

/// The gaps between `mesh`'s facets and the faces of the solid built from it (`basis`): each facet's face (u32, an
/// index into the info's `faces`; u32::MAX: none), the vectors to draw (four f32 a point: the vector from the point
/// to the nearest of the surface, and its length signed, positive where the surface lies outside the material's
/// facet; a plane's facet its three corners, a curved face's the fifteen points of its sides each in four, row by
/// row from the first corner: toward the second within a row, toward the third from row to row), in the facets'
/// order, and the info (JSON: `faces`, each with its `group`, `kind` ("plane" .. "torus", "patch"), `curved`,
/// `facets`, `area`, the volume it `added` and `removed` (negative), its `worst` gap, signed, `at` where, and its
/// `box`; `added` and `removed` in all).
///
/// # Errors
/// No solid was built of this mesh.
pub fn gaps_of(mesh: &Mesh, basis: &Basis) -> Result<(Vec<u8>, Vec<u8>, String), String> {
    if basis.of.is_empty() || basis.of.len() != mesh.count || mesh.positions.len() != 9 * mesh.count {
        return Err("no solid built of this painting: build it first".into());
    }
    let none = Sum { facets: 0, area: 0.0, added: 0.0, removed: 0.0, worst: 0.0, at: [0.0; 3], lo: [f64::INFINITY; 3], hi: [f64::NEG_INFINITY; 3] };
    let mut sums = vec![none; basis.faces.len()];
    let mut facets = Vec::with_capacity(4 * mesh.count);
    let mut vectors = Vec::new();
    for (t, &k) in basis.of.iter().enumerate() {
        facets.extend(k.to_le_bytes());
        let (Some(on), Some(sum)) = (basis.faces.get(k as usize), sums.get_mut(k as usize)) else { continue };
        let p = &mesh.positions[9 * t..9 * t + 9];
        let tri = [[p[0], p[1], p[2]], [p[3], p[4], p[5]], [p[6], p[7], p[8]]];
        let s = &on.surface;
        let curved = s.kind().1;
        // the points drawn, and the gap farthest from none among them
        let parts = if curved { PARTS } else { 1 };
        let mut point = |q: V3| {
            let (d, normal) = s.foot(q);
            let v = scale(normal, -d);
            let signed = -d * on.out;
            for x in [v[0], v[1], v[2], signed] {
                vectors.extend((x as f32).to_le_bytes());
            }
            if signed.abs() > sum.worst.abs() {
                sum.worst = signed;
                sum.at = q;
            }
        };
        if curved {
            for j in 0..=parts {
                for i in 0..=parts - j {
                    let (u, v) = (i as f64 / parts as f64, j as f64 / parts as f64);
                    point(mix(tri, [1.0 - u - v, u, v]));
                }
            }
        } else {
            tri.into_iter().for_each(&mut point);
        }
        sum.facets += 1;
        for c in tri {
            for x in 0..3 {
                sum.lo[x] = sum.lo[x].min(c[x]);
                sum.hi[x] = sum.hi[x].max(c[x]);
            }
        }
        // the volume between the facet and the surface: the surface's height over it, along its normal turned out
        // of the material
        let n = cross(sub(tri[1], tri[0]), sub(tri[2], tri[0]));
        let twice = norm(n);
        if twice <= 0.0 || !twice.is_finite() {
            continue;
        }
        let area = 0.5 * twice;
        let centre = mix(tri, [1.0 / 3.0; 3]);
        let n = scale(n, if dot(n, s.normal(centre)) * on.out < 0.0 { -1.0 / twice } else { 1.0 / twice });
        sum.area += area;
        // a curved face's facet in four (its corners' and its sides' middles'), the rule on each
        let mids = [mix(tri, [0.5, 0.5, 0.0]), mix(tri, [0.0, 0.5, 0.5]), mix(tri, [0.5, 0.0, 0.5])];
        let quarters = [[tri[0], mids[0], mids[2]], [mids[0], tri[1], mids[1]], [mids[2], mids[1], tri[2]], [mids[0], mids[1], mids[2]]];
        let pieces: &[[V3; 3]] = if curved { &quarters } else { std::slice::from_ref(&tri) };
        let piece = area / pieces.len() as f64;
        for &sub_tri in pieces {
            for (w, weight) in RULE {
                let h = height(s, mix(sub_tri, w), n, on.out);
                if h > 0.0 {
                    sum.added += weight * piece * h;
                } else {
                    sum.removed += weight * piece * h;
                }
            }
        }
    }
    let v3 = |v: V3| format!("[{},{},{}]", num(v[0]), num(v[1]), num(v[2]));
    let faces: Vec<String> = basis
        .faces
        .iter()
        .zip(&sums)
        .map(|(on, s)| {
            format!(
                "{{\"group\":{},\"kind\":\"{}\",\"curved\":{},\"facets\":{},\"area\":{},\"added\":{},\"removed\":{},\"worst\":{},\"at\":{},\"box\":[{},{}]}}",
                if on.group == usize::MAX { "null".to_string() } else { on.group.to_string() },
                on.surface.kind().0,
                on.surface.kind().1,
                s.facets,
                num(s.area),
                num(s.added),
                num(s.removed),
                num(s.worst),
                v3(s.at),
                v3(s.lo),
                v3(s.hi)
            )
        })
        .collect();
    let info = format!(
        "{{\"faces\":[{}],\"added\":{},\"removed\":{}}}",
        faces.join(","),
        num(sums.iter().map(|s| s.added).sum()),
        num(sums.iter().map(|s| s.removed).sum())
    );
    Ok((facets, vectors, info))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;
    use untessellator_core::brep;
    use untessellator_core::painting::Group;
    use untessellator_export::step;

    /// A ring about z, its outer and inner walls `n` flat sides each (their corners on the radii `outer` and `inner`),
    /// `h` high: the facets, and each one's group (0 the top, 1 the bottom, 2 the outer wall, 3 the inner).
    fn ring(outer: f64, inner: f64, h: f64, n: usize) -> (Vec<f64>, Vec<usize>) {
        let at = |r: f64, i: usize, z: f64| {
            let a = 2.0 * PI * (i % n) as f64 / n as f64;
            [r * a.cos(), r * a.sin(), z]
        };
        let (mut p, mut labels) = (Vec::new(), Vec::new());
        let mut quad = |q: [V3; 4], label: usize| {
            for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                p.extend(t.concat());
                labels.push(label);
            }
        };
        for i in 0..n {
            quad([at(outer, i, h), at(outer, i + 1, h), at(inner, i + 1, h), at(inner, i, h)], 0);
            quad([at(outer, i + 1, 0.0), at(outer, i, 0.0), at(inner, i, 0.0), at(inner, i + 1, 0.0)], 1);
            quad([at(outer, i, 0.0), at(outer, i + 1, 0.0), at(outer, i + 1, h), at(outer, i, h)], 2);
            quad([at(inner, i + 1, 0.0), at(inner, i, 0.0), at(inner, i, h), at(inner, i + 1, h)], 3);
        }
        (p, labels)
    }

    fn hand(labels: &[usize], surfaces: &[Option<Surface>]) -> Painted {
        let groups: Vec<Group> = surfaces
            .iter()
            .enumerate()
            .map(|(id, s)| Group {
                id,
                tris: (0..labels.len()).filter(|&t| labels[t] == id).collect(),
                surface: *s,
                patch: None,
                max_deviation: if s.is_some() { 0.0 } else { f64::NAN },
                tol: None,
            })
            .collect();
        Painted { fills: groups.len(), owner: labels.iter().map(|&l| l as i64).collect(), groups, unpainted: 0 }
    }

    /// The number after the first `key` of `info` (a face's own, given the info from that face on).
    fn field(info: &str, key: &str) -> f64 {
        number(info, info.find(&format!("\"{key}\":")).expect(key), key)
    }

    /// The number after the last `key` of `info`: the one of all the faces.
    fn total(info: &str, key: &str) -> f64 {
        number(info, info.rfind(&format!("\"{key}\":")).expect(key), key)
    }

    fn number(info: &str, at: usize, key: &str) -> f64 {
        let rest = &info[at + key.len() + 3..];
        rest[..rest.find([',', '}']).expect("its end")].parse().expect(key)
    }

    /// A ring of flat sides painted as two cylinders between two planes: the outer wall's surface adds what a circle
    /// holds past the polygon in it, the inner wall's takes it, the planes nothing; together, what the solid's volume
    /// is past the mesh's.
    #[test]
    fn a_rings_walls_add_and_take_what_their_circles_hold_past_their_sides() {
        let (outer, inner, h, n) = (10.0, 4.0, 3.0, 24);
        let (p, labels) = ring(outer, inner, h, n);
        let mesh = Mesh::new(p).unwrap();
        let z = [0.0, 0.0, 1.0];
        let surfaces = [
            Some(Surface::Plane { origin: [0.0, 0.0, h], normal: z }),
            Some(Surface::Plane { origin: [0.0; 3], normal: z }),
            Some(Surface::Cylinder { axis: z, point: [0.0; 3], radius: outer }),
            Some(Surface::Cylinder { axis: z, point: [0.0; 3], radius: inner }),
        ];
        let painted = hand(&labels, &surfaces);
        let b = brep::build(&mesh, &painted).unwrap();
        assert_eq!((b.surface_faces(), b.facet_faces()), (4, 0));
        let basis = basis(&b, &painted);
        let (facets, vectors, info) = gaps_of(&mesh, &basis).unwrap();
        // each facet its face, the faces in the order their first facets come; a plane's facet three points, a
        // wall's fifteen
        assert_eq!(facets.len(), 4 * mesh.count);
        let face = |t: usize| u32::from_le_bytes(facets[4 * t..4 * t + 4].try_into().unwrap()) as usize;
        assert!((0..mesh.count).all(|t| face(t) == labels[t]), "{info}");
        assert_eq!(vectors.len(), 16 * (4 * n * 3 + 4 * n * 15));
        // what a circle of radius r holds past the polygon of n sides in it, h high
        let past = |r: f64| h * (PI * r * r - 0.5 * n as f64 * r * r * (2.0 * PI / n as f64).sin());
        let faces: Vec<&str> = info.split("{\"group\":").skip(1).collect();
        assert_eq!(faces.len(), 4);
        for (k, want) in [(0, 0.0), (1, 0.0), (2, past(outer)), (3, -past(inner))] {
            assert!(faces[k].starts_with(&format!("{k},")), "{}", faces[k]);
            let (added, removed) = (field(faces[k], "added"), field(faces[k], "removed"));
            assert!((added + removed - want).abs() <= 1e-6 * past(outer), "face {k}: {added} {removed}, want {want}");
            assert!(added.min(-removed) <= 1e-9, "face {k}: both ways, {added} {removed}");
        }
        // the gap farthest from none: a side's middle under (or over) its circle
        let sag = |r: f64| r * (1.0 - (PI / n as f64).cos());
        assert!((field(faces[2], "worst") - sag(outer)).abs() <= 1e-9, "{}", faces[2]);
        assert!((field(faces[3], "worst") + sag(inner)).abs() <= 1e-9, "{}", faces[3]);
        // in all, the solid's volume past the mesh's
        let (added, removed) = (total(&info, "added"), total(&info, "removed"));
        let solid = step::measure(&step::read(&step::write(&b, "ring")).unwrap()).bodies[0].volume.clone().unwrap();
        assert!((solid - b.mesh_volume - (added + removed)).abs() <= 1e-6 * past(outer), "{solid} - {} against {added} + {removed}", b.mesh_volume);
        // a wall's vectors: none at a corner, the sag toward the circle at a side's middle (the third point of a
        // wall facet's first row: halfway from its first corner to its second), four f32 a point
        let t = labels.iter().position(|&l| l == 2).unwrap();
        let first = 16 * vectors_before(&labels, t);
        let f = |at: usize| f32::from_le_bytes(vectors[at..at + 4].try_into().unwrap()) as f64;
        assert!((0..4).all(|x| f(first + 4 * x).abs() <= 1e-6));
        let mid = first + 16 * 2;
        assert!((f(mid + 12) - sag(outer)).abs() <= 1e-6, "{}", f(mid + 12));
        assert!(((f(mid).powi(2) + f(mid + 4).powi(2) + f(mid + 8).powi(2)).sqrt() - sag(outer)).abs() <= 1e-6);
    }

    /// A half pipe beside a ring is an open sheet and encloses nothing: none of its facets has a gap, and the gaps told are
    /// the ring's alone, face for face and in all.
    #[test]
    fn an_open_sheet_beside_a_body_has_no_gaps() {
        let (outer, inner, h, n) = (10.0, 4.0, 3.0, 24);
        let (mut p, mut labels) = ring(outer, inner, h, n);
        let alone = Mesh::new(p.clone()).unwrap();
        let (z, far) = ([0.0, 0.0, 1.0], [30.0, 0.0, 0.0]);
        let mut surfaces = vec![
            Some(Surface::Plane { origin: [0.0, 0.0, h], normal: z }),
            Some(Surface::Plane { origin: [0.0; 3], normal: z }),
            Some(Surface::Cylinder { axis: z, point: [0.0; 3], radius: outer }),
            Some(Surface::Cylinder { axis: z, point: [0.0; 3], radius: inner }),
        ];
        let told = |mesh: &Mesh, painted: &Painted| {
            let b = brep::build(mesh, painted).unwrap();
            let (facets, _, info) = gaps_of(mesh, &basis(&b, painted)).unwrap();
            (b.sheets(), facets, info)
        };
        let (_, facets, info) = told(&alone, &hand(&labels, &surfaces));
        let at = |i: usize, z: f64| {
            let a = PI * i as f64 / 12.0;
            [far[0] + 5.0 * a.cos(), 5.0 * a.sin(), z]
        };
        for i in 0..12 {
            let q = [at(i, 0.0), at(i + 1, 0.0), at(i + 1, h), at(i, h)];
            p.extend([q[0], q[1], q[2], q[0], q[2], q[3]].concat());
            labels.extend([4, 4]);
        }
        surfaces.push(Some(Surface::Cylinder { axis: z, point: far, radius: 5.0 }));
        let (sheets, beside, both) = told(&Mesh::new(p).unwrap(), &hand(&labels, &surfaces));
        assert_eq!(sheets, 1);
        assert_eq!(beside, [facets, [0xff; 4].repeat(24)].concat());
        assert_eq!(both, info);
    }

    /// The points drawn before facet `t`'s: three a plane's facet (groups 0 and 1), fifteen a wall's.
    fn vectors_before(labels: &[usize], t: usize) -> usize {
        labels[..t].iter().map(|&l| if l < 2 { 3 } else { 15 }).sum()
    }

    /// A plane fitted off its facets, a face the solid keeps as facets, and no solid built.
    #[test]
    fn a_plane_off_its_facets_adds_its_slab_and_facets_kept_have_no_gap() {
        let cube = |s: f64| -> Vec<f64> {
            let c = |i: usize| [if i & 1 == 0 { 0.0 } else { s }, if i & 2 == 0 { 0.0 } else { s }, if i & 4 == 0 { 0.0 } else { s }];
            // each side's corners, counter-clockwise seen from outside
            let sides = [[4, 5, 7, 6], [0, 2, 3, 1], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
            sides.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).flat_map(|t| t.map(c).concat()).collect()
        };
        let mesh = Mesh::new(cube(1.0)).unwrap();
        let labels: Vec<usize> = (0..12).map(|t| t / 2).collect();
        let plane = |origin: V3, normal: V3| Some(Surface::Plane { origin, normal });
        // the top's plane a little above its facets (within the solid's reach), the bottom with no surface
        let lift = 1e-7;
        let surfaces = [
            plane([0.0, 0.0, 1.0 + lift], [0.0, 0.0, 1.0]),
            None,
            plane([0.0; 3], [0.0, -1.0, 0.0]),
            plane([0.0, 1.0, 0.0], [0.0, 1.0, 0.0]),
            plane([0.0; 3], [-1.0, 0.0, 0.0]),
            plane([1.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
        ];
        let painted = hand(&labels, &surfaces);
        let b = brep::build(&mesh, &painted).unwrap();
        assert_eq!((b.surface_faces(), b.facet_faces(), b.demoted), (5, 2, 0));
        let (facets, vectors, info) = gaps_of(&mesh, &basis(&b, &painted)).unwrap();
        let face = |t: usize| u32::from_le_bytes(facets[4 * t..4 * t + 4].try_into().unwrap());
        assert_eq!((face(2), face(3)), (u32::MAX, u32::MAX));
        assert_eq!(vectors.len(), 16 * 3 * 10);
        // the top's slab: its area by the lift; nothing else
        assert!((total(&info, "added") - lift).abs() <= 1e-12, "{info}");
        assert_eq!(total(&info, "removed"), 0.0, "{info}");
        let top = info.split("{\"group\":").nth(1).unwrap();
        assert!(top.starts_with("0,\"kind\":\"plane\",\"curved\":false,\"facets\":2,"), "{top}");
        assert!((field(top, "worst") - lift).abs() <= 1e-12, "{top}");
        // no solid built, or one of another mesh: an error
        assert!(gaps_of(&mesh, &Basis::empty()).is_err());
        let other = Mesh::new(ring(2.0, 1.0, 1.0, 6).0).unwrap();
        assert!(gaps_of(&other, &basis(&b, &painted)).is_err());
    }
}
