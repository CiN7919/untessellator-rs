//! THE BEND ACROSS AN EDGE (the NG walk). A facet small against the hold limit lies within it however it is turned: where its
//! corners lie says little, how it faces against the facet beside it much. So a facet joins a bin across an edge only where
//! the two bend there as the surface does, to within what the bin's own facets stray from it (Autonoise).

use super::super::geom::{V3, add, cross, dot, norm, normalize, scale, sub};
use super::super::measurements::PREFLIGHT_DEV;
use super::super::mesh::Mesh;
use super::super::surface::Surface;

/// The noise a hypothesis begins with, as if one edge had shown it (degrees).
const SEED_NOISE: f64 = 5.0;
/// How many times its noise an edge may bend past its surface. The noise is a mean: many of a rough face's edges lie past it.
const NOISE_TIMES: f64 = 4.0;
/// The least a bend past the surface tells (degrees): on a clean face the noise comes down to nothing, and a corner a little
/// off would shut its facet out.
const LEAST_BEND: f64 = 4.0;
/// The most a facet facing neither side of a surface may face off it and be a sliver of its own for its centre alone lying
/// on it (degrees): nearer square to the surface than along it, it is of a face standing on it, unless it is a needle along
/// a straight line of the surface (along_line, nearer the line than across it by the same angle).
const SLIVER_MOST: f64 = 45.0;

/// How far the facets of a hypothesis stray from how their surface bends, learned from its own: the mean over the edges it
/// took (degrees), SEED_NOISE counted as one of them, so that it says less the more edges there are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Autonoise {
    mean: f64,
    edges: usize,
}

impl Autonoise {
    pub fn new() -> Autonoise {
        Autonoise { mean: SEED_NOISE, edges: 1 }
    }

    /// An edge taken, bending as `bend` says: what the mesh's rounding may have turned it by is no noise of the surface's.
    pub fn take(&mut self, bend: &Bend) {
        self.edges += 1;
        self.mean += ((bend.excess - bend.rounding).max(0.0) - self.mean) / self.edges as f64;
    }

    /// The noise (degrees).
    pub fn degrees(&self) -> f64 {
        self.mean
    }

    /// The most an edge like `bend` may bend past the surface (degrees).
    pub fn limit(&self, bend: &Bend) -> f64 {
        (NOISE_TIMES * self.mean).max(LEAST_BEND) + bend.rounding
    }

    pub fn holds(&self, bend: &Bend) -> bool {
        bend.excess <= self.limit(bend)
    }
}

/// The bend across an edge against a surface's there (degrees).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Bend {
    /// How far the two facets bend otherwise than the surface does, whichever way.
    pub excess: f64,
    /// How far the mesh's rounding of their corners may turn the two: much for a needle, next to nothing for others.
    pub rounding: f64,
}

impl Bend {
    /// Whether the two bend there as the surface does, on a clean face: by no more otherwise than LEAST_BEND and what the
    /// rounding may turn them.
    pub fn as_surface(&self) -> bool {
        self.excess <= LEAST_BEND + self.rounding
    }
}

/// How facets `f` and `u`, side by side, bend against `s`: by how much their leans off it differ.
pub(super) fn bend(f: usize, u: usize, mesh: &Mesh, s: &Surface) -> Bend {
    Lean::of(f, mesh, s).bend(&Lean::of(u, mesh, s))
}

/// How a facet lies against a surface, whichever edge of it is asked about: read once for all three.
#[derive(Clone, Copy, Debug)]
pub(super) struct Lean {
    /// How it leans off the surface (lean).
    off: V3,
    /// How it faces the surface (facing).
    faces: f64,
    /// How far the mesh's rounding of its corners may turn it (turned_by_rounding, degrees).
    rounding: f64,
}

impl Lean {
    pub fn of(t: usize, mesh: &Mesh, s: &Surface) -> Lean {
        let corners = [0, 1, 2].map(|k| mesh.corner(t, k));
        let at = corners.map(|c| s.normal(c));
        let (faces, rounding) = (facing(mesh.normals[t], at), turned_by_rounding(t, mesh));
        Lean { off: lean(t, mesh, s, corners, at, faces, rounding), faces, rounding }
    }

    /// How this facet and the one `beside` it bend against the surface: by how much their leans off it differ.
    pub fn bend(&self, beside: &Lean) -> Bend {
        let apart = norm(sub(beside.off, self.off));
        Bend { excess: 2.0 * (0.5 * apart).min(1.0).asin().to_degrees(), rounding: self.rounding + beside.rounding }
    }

    /// Which side of the surface it faces (side).
    pub fn side(&self) -> i8 {
        side_of(self.faces, self.rounding)
    }
}

/// How facet `t` leans off `s`: its normal less the nearest of those `s` has between its corners. A chord's facet, however
/// coarse, faces as its surface does somewhere on it, and leans by nothing; one across a curve, its corners along an arc (a
/// cap), stands up on the surface. That is the surface's own sliver where its corners lie on it to the mesh's rounding and
/// it may be one however it faces (own_sliver): then it is compared with the facet they make on it. One that may not, its
/// corners on the surface or not, leans by as much as it faces off: a flat face's facet with its corners on the rim where
/// the surface meets it stands up on the surface as that face does. Farther off, if within the tolerance, it is another
/// face's lying near. `at`: the surface's normals at its `corners`; `faces`: how it faces them; `rounding`: how far the
/// mesh's rounding may turn it.
fn lean(t: usize, mesh: &Mesh, s: &Surface, corners: [V3; 3], at: [V3; 3], faces: f64, rounding: f64) -> V3 {
    let n = mesh.normals[t];
    let near = nearest_normal(n, at, faces);
    let off = sub(n, near);
    let faces_off = angle_off(n, near);
    let away = corners.map(|c| s.distance(c));
    if away.iter().all(|d| d.abs() <= PREFLIGHT_DEV * mesh.diagonal) && sliver(t, mesh, s, faces_off, rounding, || side_of(faces, rounding)) {
        let [a, b, c] = [0, 1, 2].map(|k| sub(corners[k], scale(at[k], away[k])));
        let (ab, ac) = (sub(b, a), sub(c, a));
        let m = cross(ab, ac);
        // no facing of its own with its corners on a line
        return if norm(m) > 1e-9 * dot(ab, ab).max(dot(ac, ac)) { sub(n, normalize(m)) } else { [0.0; 3] };
    }
    off
}

/// Whether facet `t`, its corners on `s`, may be a sliver of the surface though it faces off it by `off` (degrees): the
/// mesh's rounding of its corners could turn it that far (turned_by_rounding: a needle, its plane left open by them); or
/// it faces one side of the surface (side: a thin facet cut between a coarse curve's chords, turned however far by where
/// its corners fall); or its centre lies on the surface to the mesh's tolerance (a needle along a straight line of it,
/// spanning no curve). One facing neither side, its plane fixed by its corners and its centre off the surface, stands
/// across the curve its corners span: a flat face's facet with its corners on the rim where the surface meets it.
/// On a rim of short chords such a facet's centre lies within the tolerance too: past SLIVER_MOST the centre excuses only a
/// needle that does run along a straight line of the surface (along_line).
pub(super) fn own_sliver(t: usize, mesh: &Mesh, s: &Surface, off: f64) -> bool {
    sliver(t, mesh, s, off, turned_by_rounding(t, mesh), || side(t, mesh, s))
}

/// [`own_sliver`], `rounding` how far the mesh's rounding of facet `t`'s corners may turn it and `side` the side it faces.
fn sliver(t: usize, mesh: &Mesh, s: &Surface, off: f64, rounding: f64, side: impl Fn() -> i8) -> bool {
    off <= rounding
        || side() != 0
        || (mesh.centroids.get(t).is_some_and(|&c| s.distance(c).abs() <= mesh.exact()) && (off <= SLIVER_MOST || along_line(t, mesh, s)))
}

/// The normal nearest facet normal `n` of those a surface has between a facet's corners, `at` its normals there, on the side
/// of it the facet faces (a hole's inside, a boss's outside; `faces`: facing).
fn nearest_normal(n: V3, at: [V3; 3], faces: f64) -> V3 {
    let sign = if faces < 0.0 { -1.0 } else { 1.0 };
    nearest(n, at.map(|a| scale(a, sign)))
}

/// The angle facet normal `n` faces off `near` (nearest_normal; degrees); none to face (the normals cancel): across.
fn angle_off(n: V3, near: V3) -> f64 {
    if norm(near) > 0.0 { norm(cross(n, near)).atan2(dot(n, near)).to_degrees() } else { 90.0 }
}

/// How far facet `t` faces off `s` (degrees): off the nearest of the normals `s` has between its corners. A chord's facet,
/// however coarse, faces as its surface does somewhere on it: by next to nothing.
pub(super) fn faces_off(t: usize, mesh: &Mesh, s: &Surface) -> f64 {
    let (n, at) = (mesh.normals[t], [0, 1, 2].map(|k| s.normal(mesh.corner(t, k))));
    angle_off(n, nearest_normal(n, at, facing(n, at)))
}

/// Whether facet `t` faces along `s` at one of its corners, on either side, to within `most` (degrees).
pub(super) fn faces_along(t: usize, mesh: &Mesh, s: &Surface, most: f64) -> bool {
    let least = most.to_radians().cos();
    (0..3).any(|k| dot(mesh.normals[t], s.normal(mesh.corner(t, k))).abs() >= least)
}

/// Whether the longest edge of facet `t` runs along a straight line of `s` (a cylinder's or a cone's through the edge's
/// middle), nearer it than across it: a needle there spans next to nothing of the curve, however it faces.
fn along_line(t: usize, mesh: &Mesh, s: &Surface) -> bool {
    let edge = |k: usize| (mesh.corner(t, k), mesh.corner(t, (k + 1) % 3));
    let long = |(a, b): (V3, V3)| norm(sub(b, a));
    let (a, b) = [edge(1), edge(2)].into_iter().fold(edge(0), |most, e| if long(e) > long(most) { e } else { most });
    let line = match *s {
        Surface::Plane { .. } => return true,
        Surface::Cylinder { axis, .. } => axis,
        Surface::Cone { apex, .. } => sub(scale(add(a, b), 0.5), apex),
        Surface::Sphere { .. } | Surface::Torus { .. } => return false,
    };
    let e = sub(b, a);
    dot(e, line).abs() >= SLIVER_MOST.to_radians().cos() * norm(e) * norm(line)
}

/// How facet normal `n` faces the surface's normals `at` at its corners: the cosine of the angle to their mean; 0 where they
/// cancel.
fn facing(n: V3, at: [V3; 3]) -> f64 {
    let mean = add(add(at[0], at[1]), at[2]);
    let l = norm(mean);
    if l > 0.0 { dot(n, mean) / l } else { 0.0 }
}

/// Which side of `s` facet `t` faces, as its lean takes it: 1 the side the surface's normals point to, -1 the other; 0
/// neither, its normal along the surface to within what the mesh's rounding of its corners may turn it (a cap standing
/// across a curve, its corners on one arc). A region lies on one side of its surface: a facet facing the other way is the
/// back of a sheet or the face of another body lying on the same surface, however it bends against it.
pub(super) fn side(t: usize, mesh: &Mesh, s: &Surface) -> i8 {
    let at = [0, 1, 2].map(|k| s.normal(mesh.corner(t, k)));
    side_of(facing(mesh.normals[t], at), turned_by_rounding(t, mesh))
}

/// The side a facet facing a surface by `faces` (facing) faces, its corners' rounding turning it by up to `rounding` (side).
fn side_of(faces: f64, rounding: f64) -> i8 {
    if !(faces.abs() > rounding.to_radians().sin()) {
        0
    } else if faces < 0.0 {
        -1
    } else {
        1
    }
}

/// The point of triangle `t` nearest `q`; `t` may be a segment or a point.
fn nearest(q: V3, t: [V3; 3]) -> V3 {
    let (u, v, w) = (sub(t[1], t[0]), sub(t[2], t[0]), sub(q, t[0]));
    let (uu, uv, vv, wu, wv) = (dot(u, u), dot(u, v), dot(v, v), dot(w, u), dot(w, v));
    let det = uu * vv - uv * uv;
    if det > 1e-12 * uu * vv {
        let (a, b) = ((vv * wu - uv * wv) / det, (uu * wv - uv * wu) / det);
        if a >= 0.0 && b >= 0.0 && a + b <= 1.0 {
            return add(t[0], add(scale(u, a), scale(v, b)));
        }
    }
    let on = |a: V3, b: V3| {
        let d = sub(b, a);
        let l = dot(d, d);
        if l > 0.0 { add(a, scale(d, (dot(sub(q, a), d) / l).clamp(0.0, 1.0))) } else { a }
    };
    let off = |p: &V3| norm(sub(q, *p));
    let (a, b, c) = (on(t[0], t[1]), on(t[1], t[2]), on(t[2], t[0]));
    let ab = if off(&b) < off(&a) { b } else { a };
    if off(&c) < off(&ab) { c } else { ab }
}

/// How far facet `t` turns when a corner of it moves by the mesh's rounding (degrees).
pub(super) fn turned_by_rounding(t: usize, mesh: &Mesh) -> f64 {
    let side = |k: usize| norm(sub(mesh.corner(t, (k + 1) % 3), mesh.corner(t, k)));
    let longest = side(0).max(side(1)).max(side(2));
    // its least height
    let height = 2.0 * mesh.areas[t] / longest;
    (PREFLIGHT_DEV * mesh.diagonal).atan2(height).to_degrees()
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::super::geom::perp;

    /// A small random source (SplitMix64).
    struct Rng(u64);

    impl Rng {
        fn range(&mut self, a: f64, b: f64) -> f64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            a + (b - a) * ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
        }
        fn direction(&mut self) -> V3 {
            normalize([self.range(-1.0, 1.0), self.range(-1.0, 1.0), self.range(0.1, 1.0)])
        }
    }

    /// One surface of each kind, at a random place and turned at random, its radii 2 to 8; and a point on it.
    fn surfaces(r: &mut Rng) -> [(Surface, V3); 5] {
        let (o, a) = ([r.range(-9.0, 9.0), r.range(-9.0, 9.0), r.range(-9.0, 9.0)], r.direction());
        let (x, turn, up, radius) = (perp(a), r.range(0.0, 6.0), r.range(3.0, 9.0), r.range(2.0, 8.0));
        let out = add(scale(x, turn.cos()), scale(cross(a, x), turn.sin()));
        let all = [
            Surface::Plane { origin: o, normal: a },
            Surface::Cylinder { axis: a, point: o, radius },
            Surface::Cone { axis: a, apex: o, half_angle: r.range(0.2, 1.2) },
            Surface::Sphere { center: o, radius },
            Surface::Torus { axis: a, center: o, major: 3.0 * radius, minor: radius },
        ];
        all.map(|s| {
            let near = add(add(o, scale(a, up)), scale(out, 3.5 * radius));
            (s, sub(near, scale(s.normal(near), s.distance(near))))
        })
    }

    /// The projection onto `s`, and two directions along it at `p`, across each other, turned at random.
    fn about(s: &Surface, p: V3, r: &mut Rng) -> (impl Fn(V3) -> V3 + use<>, V3, V3) {
        let s = *s;
        let (n, turn) = (s.normal(p), r.range(0.0, 6.0));
        let x = perp(n);
        let along = add(scale(x, turn.cos()), scale(cross(n, x), turn.sin()));
        (move |q: V3| sub(q, scale(s.normal(q), s.distance(q))), along, cross(n, along))
    }

    /// Two facets over the edge a-b, the first one's third corner `c`, the second's `d`.
    fn two(a: V3, b: V3, c: V3, d: V3) -> Mesh {
        Mesh::new([a, b, c, b, a, d].concat()).unwrap()
    }

    /// Of every kind, at random places, and small: a facet on the surface bends as it does; turned about the edge it shares, either
    /// way, by as much more.
    #[test]
    fn a_facet_turned_about_its_edge_bends_past_the_surface_by_as_much() {
        let mut r = Rng(7);
        for _ in 0..400 {
            for (s, p) in surfaces(&mut r) {
                let (onto, along, across) = about(&s, p, &mut r);
                let length = r.range(0.005, 0.02);
                let (a, b) = (onto(sub(p, scale(along, length))), onto(add(p, scale(along, length))));
                let (c, d) = (onto(add(p, scale(across, r.range(1.0, 2.0) * length))), onto(sub(p, scale(across, r.range(1.0, 2.0) * length))));
                let on = bend(0, 1, &two(a, b, c, d), &s);
                assert!(on.excess < 0.5, "{s:?}: on it, {on:?}");
                let by = r.range(4.0, 25.0) * if r.range(0.0, 1.0) < 0.5 { -1.0 } else { 1.0 };
                // d turned about a-b (Rodrigues)
                let (e, v, (sin, cos)) = (normalize(sub(b, a)), sub(d, a), by.to_radians().sin_cos());
                let turned = add(add(scale(v, cos), scale(cross(e, v), sin)), scale(e, dot(e, v) * (1.0 - cos)));
                let off = bend(0, 1, &two(a, b, c, add(a, turned)), &s);
                // the surface turns by a little over the facets themselves
                assert!((off.excess - by.abs()).abs() < 3.0, "{s:?}: turned by {by}, {off:?}");
            }
        }
    }

    /// Two halves of a quad along a cylinder bend by nothing past it however coarse, nor do two quads side by side; a cap across
    /// it, its corners on the same arc, by as much as it stands up.
    #[test]
    fn a_coarse_chord_bends_as_its_surface_and_a_cap_does_not() {
        let s = Surface::Cylinder { axis: [0.0, 0.0, 1.0], point: [0.0; 3], radius: 5.0 };
        let at = |deg: f64, z: f64| [5.0 * deg.to_radians().cos(), 5.0 * deg.to_radians().sin(), z];
        for step in [1.0, 10.0, 25.0] {
            let halves = two(at(0.0, 0.0), at(step, 4.0), at(0.0, 4.0), at(step, 0.0));
            assert!(bend(0, 1, &halves, &s).excess < 1e-6, "{step}: a quad's halves");
            let beside = two(at(0.0, 0.0), at(0.0, 4.0), at(-step, 0.0), at(step, 0.0));
            assert!(bend(0, 1, &beside, &s).excess < 1e-6, "{step}: two strips");
        }
        // the arc from 0 to 10 degrees sags by 5 (1 - cos 5), a third corner near its middle put 4 times as far down the axis
        let sag = 5.0 * (1.0 - 5f64.to_radians().cos());
        let cap = |off: f64| two(at(0.0, 0.0), at(10.0, 0.0), at(0.0, 4.0), scale(at(5.0, -4.0 * sag), 1.0 + off));
        let own = bend(0, 1, &cap(0.0), &s);
        assert!(own.excess < 1e-6, "its own sliver: {own:?}");
        let (stands, other) = (0.25f64.atan().to_degrees(), bend(0, 1, &cap(1e-4), &s));
        assert!((other.excess - stands).abs() < 1.0, "a cap near it: {other:?}, not {stands}");
    }

    /// A facet with its corners on one circle round a cylinder's axis, its plane well fixed by them (a flat cap's along
    /// its rim), faces as that cap does, 90 degrees off the cylinder: across its edge from the wall it bends by that,
    /// though its corners lie on the cylinder. A needle as thin as the rounding, its corners on the cylinder and its
    /// plane left open by them, leans by nothing however it faces.
    #[test]
    fn a_rim_sliver_of_a_cap_bends_off_its_cylinder_and_a_needle_does_not() {
        let s = Surface::Cylinder { axis: [0.0, 0.0, 1.0], point: [0.0; 3], radius: 5.0 };
        let at = |deg: f64, z: f64| [5.0 * deg.to_radians().cos(), 5.0 * deg.to_radians().sin(), z];
        // the wall's facet over the arc from 0 to 10 degrees, the cap's below it with its third corner on the arc's middle
        let rim = two(at(0.0, 0.0), at(10.0, 0.0), at(5.0, 4.0), at(5.0, 0.0));
        let stands = bend(0, 1, &rim, &s);
        assert!((stands.excess - 90.0).abs() < 1.0 && stands.rounding < 1.0, "a cap's rim sliver: {stands:?}");
        // over an arc of 0.02 degrees, the third corner as far up the axis as the arc sags: a needle facing 45 degrees off
        let sag = 5.0 * (1.0 - 0.01f64.to_radians().cos());
        let needle = two(at(0.0, 0.0), at(0.02, 0.0), at(0.01, 4.0), at(0.01, -sag));
        let own = bend(0, 1, &needle, &s);
        assert!(own.excess < 1e-3 && own.rounding > 45.0, "a needle: {own:?}");
    }

    /// Two facets square to a cylinder, their corners on it and their centres within the tolerance: one across the axis, a
    /// cap's on two chords of its rim, is none of its slivers; one along the axis, a needle turned a little off its line, is.
    #[test]
    fn a_facet_square_to_its_cylinder_is_its_sliver_along_the_axis_only() {
        let s = Surface::Cylinder { axis: [0.0, 0.0, 1.0], point: [0.0; 3], radius: 1.0 };
        let at = |deg: f64, z: f64| [deg.to_radians().cos(), deg.to_radians().sin(), z];
        for (corners, own) in [([at(-10.0, 0.0), at(0.0, 0.0), at(10.0, 0.0)], false), ([at(-10.0, -3.0), at(0.0, 0.0), at(10.0, 3.0)], true)] {
            let mut m = Mesh::new(corners.concat()).unwrap();
            m.on_rel = 0.011 / m.diagonal;
            assert!(s.distance(m.centroids[0]).abs() <= m.exact() && side(0, &m, &s) == 0 && turned_by_rounding(0, &m) < 1.0);
            assert_eq!(own_sliver(0, &m, &s, 90.0), own, "{corners:?}");
        }
    }

    /// A facet on a cylinder faces the side its winding gives, the outside or the inside; one standing across it, its corners
    /// on one arc, faces neither.
    #[test]
    fn a_facet_faces_one_side_of_its_surface_and_a_cap_neither() {
        let s = Surface::Cylinder { axis: [0.0, 0.0, 1.0], point: [0.0; 3], radius: 5.0 };
        let at = |deg: f64, z: f64| [5.0 * deg.to_radians().cos(), 5.0 * deg.to_radians().sin(), z];
        let (a, b, c, d) = (at(0.0, 0.0), at(10.0, 0.0), at(10.0, 4.0), at(0.0, 4.0));
        let m = two(a, b, c, d);
        // a-b-c winds round the outward normal, b-a-d (the second) round the inward one
        assert_eq!((side(0, &m, &s), side(1, &m, &s)), (1, -1));
        let cap = two(at(0.0, 0.0), at(20.0, 0.0), at(10.0, 0.0), at(10.0, -4.0));
        assert_eq!(side(0, &cap, &s), 0, "its corners on one arc");
    }

    /// The noise begins at its seed, comes down to what the edges show, and is worth less the more of them there are.
    #[test]
    fn the_noise_averages_its_seed_out() {
        let edge = |excess| Bend { excess, rounding: 0.0 };
        let mut noise = Autonoise::new();
        assert_eq!(noise.degrees(), SEED_NOISE);
        assert!(noise.holds(&edge(19.0)) && !noise.holds(&edge(21.0)));
        for _ in 0..99 {
            noise.take(&edge(1.0));
        }
        assert!((noise.degrees() - 1.04).abs() < 1e-9, "{noise:?}");
        assert!(noise.holds(&edge(4.0)) && !noise.holds(&edge(4.5)));
        assert!(noise.holds(&Bend { excess: 4.5, rounding: 1.0 }), "a needle its rounding turns");
        assert!(!noise.holds(&edge(f64::NAN)));
        for _ in 0..9999 {
            noise.take(&edge(0.0));
        }
        assert!(noise.holds(&edge(3.9)) && !noise.holds(&edge(4.1)), "on a clean face");
    }
}
