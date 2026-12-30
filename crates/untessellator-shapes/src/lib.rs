//! Test meshes made, not stored: the facets of a plane, a cylinder, a cone, a sphere and a torus (each a patch of
//! the surface, faceted as a CAD exporter does: its vertices on it, quads split in two), and the same moved, turned
//! or scaled, so a test states the shape instead of carrying its coordinates. Made harder for exploring, each from a
//! seed and the same for the same seed: noise off the surface, edges split at random points (on the chord or onto the
//! surface, slivers among them), diagonals flipped, facets shuffled; each keeps the mesh valid (no edge with a vertex
//! in its middle on one side only, no fold, every facet with an area). [`faces`] are freeform
//! ones. The tests call the shapes; the web page picks one
//! of [`catalogue`]'s by its number, with its parameters as numbers.
#![forbid(unsafe_code)]

pub mod catalogue;
pub mod faces;

use std::collections::HashMap;

use untessellator_core::geom::{V3, add, cross, dot, norm, scale, sub};
use untessellator_core::mesh::{Mesh, exact_key};
use untessellator_core::surface::Kind;

/// A small random source (SplitMix64): the same numbers for the same seed, on every platform.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    /// One for `seed` and a corner (its exact position): every facet sharing the corner draws the same numbers.
    fn at(seed: u64, keys: &[[u64; 3]]) -> Rng {
        let mut r = Rng(seed);
        for k in keys {
            for &b in k {
                r.0 ^= b;
                r.draw();
            }
        }
        r
    }

    pub fn draw(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in [0, 1).
    pub fn unit(&mut self) -> f64 {
        (self.draw() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Uniform in [a, b).
    pub fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.unit()
    }

    /// A direction, uniform over the sphere.
    pub fn direction(&mut self) -> V3 {
        loop {
            let v = [self.range(-1.0, 1.0), self.range(-1.0, 1.0), self.range(-1.0, 1.0)];
            let n = norm(v);
            if n > 1e-3 && n <= 1.0 {
                return scale(v, 1.0 / n);
            }
        }
    }
}

/// A facet's three corners.
type Tri = [V3; 3];

/// An edge's key, the same from either facet: its ends' keys, the lower first.
pub fn edge_key(a: V3, b: V3) -> [[u64; 3]; 2] {
    let (ka, kb) = (exact_key(a), exact_key(b));
    if ka <= kb { [ka, kb] } else { [kb, ka] }
}

/// A facet's area.
pub fn area(t: &Tri) -> f64 {
    0.5 * norm(cross(sub(t[1], t[0]), sub(t[2], t[0])))
}

/// Facets as Mesh::new takes them: nine coordinates a facet.
#[derive(Clone, Debug, Default)]
pub struct Soup(pub Vec<f64>);

impl Soup {
    /// The quad a, b, c, d (in order round it) as two facets, a-b-c and a-c-d.
    pub fn quad(&mut self, a: V3, b: V3, c: V3, d: V3) {
        for p in [a, b, c, a, c, d] {
            self.0.extend(p);
        }
    }

    /// The facet a-b-c.
    pub fn tri(&mut self, a: V3, b: V3, c: V3) {
        for p in [a, b, c] {
            self.0.extend(p);
        }
    }

    /// The facets of `other` after these.
    pub fn and(mut self, other: &Soup) -> Soup {
        self.0.extend_from_slice(&other.0);
        self
    }

    /// Every point mapped by `f`.
    pub fn map(mut self, f: impl Fn(V3) -> V3) -> Soup {
        for p in self.0.as_chunks_mut::<3>().0 {
            *p = f(*p);
        }
        self
    }

    /// Scaled by `s` about the origin (a part in metres: s = 0.001).
    pub fn scaled(self, s: f64) -> Soup {
        self.map(|p| scale(p, s))
    }

    /// Moved by `by`.
    pub fn moved(self, by: V3) -> Soup {
        self.map(|p| add(p, by))
    }

    /// Turned about the x axis by `deg` degrees, then about z by `deg` again: no axis left along a coordinate axis.
    pub fn turned(self, deg: f64) -> Soup {
        let (s, c) = deg.to_radians().sin_cos();
        self.map(|[x, y, z]| [x, c * y - s * z, s * y + c * z]).map(|[x, y, z]| [c * x - s * y, s * x + c * y, z])
    }

    /// Rotated about the x axis, then the y, then the z (each through the origin, counter-clockwise seen from its end) by
    /// these degrees.
    pub fn rotated(self, deg: V3) -> Soup {
        let [(sx, cx), (sy, cy), (sz, cz)] = deg.map(|d| d.to_radians().sin_cos());
        self.map(|[x, y, z]| [x, cx * y - sx * z, sx * y + cx * z])
            .map(|[x, y, z]| [cy * x + sy * z, y, cy * z - sy * x])
            .map(|[x, y, z]| [cz * x - sz * y, sz * x + cz * y, z])
    }

    /// Its facets as a mesh. Panics where the coordinates are not whole facets: a bug of the caller's.
    pub fn mesh(&self) -> Mesh {
        Mesh::new(self.0.clone()).unwrap()
    }

    /// Its facets as a binary STL (float32, as every STL), each with its normal.
    pub fn stl(&self) -> Vec<u8> {
        let mut out = b"untessellator-shapes".to_vec();
        out.resize(80, 0);
        out.extend((self.count() as u32).to_le_bytes());
        for t in self.tris() {
            let n = cross(sub(t[1], t[0]), sub(t[2], t[0]));
            let long = norm(n);
            let n = if long > 0.0 { scale(n, 1.0 / long) } else { n };
            for p in [n, t[0], t[1], t[2]] {
                out.extend(p.iter().flat_map(|&x| (x as f32).to_le_bytes()));
            }
            out.extend([0; 2]);
        }
        out
    }

    /// How many facets.
    pub fn count(&self) -> usize {
        self.0.len() / 9
    }

    /// Its facets' corners.
    pub fn tris(&self) -> Vec<Tri> {
        self.0.as_chunks::<9>().0.iter().map(|c| [[c[0], c[1], c[2]], [c[3], c[4], c[5]], [c[6], c[7], c[8]]]).collect()
    }

    fn from_tris(tris: &[Tri]) -> Soup {
        Soup(tris.iter().flat_map(|t| t.iter().flatten().copied()).collect())
    }

    /// The facets' total area.
    pub fn area(&self) -> f64 {
        self.tris().iter().map(area).sum()
    }

    /// How many facets use each edge: 1 on the border, 2 inside; any other count is an invalid mesh.
    pub fn edge_uses(&self) -> HashMap<[[u64; 3]; 2], usize> {
        let mut uses = HashMap::new();
        for t in self.tris() {
            for i in 0..3 {
                *uses.entry(edge_key(t[i], t[(i + 1) % 3])).or_insert(0) += 1;
            }
        }
        uses
    }

    /// Every corner moved off the surface by up to `amount`, in a direction and by a length drawn for the corner
    /// (by its position): the facets sharing it still share it.
    pub fn noisy(self, seed: u64, amount: f64) -> Soup {
        self.map(|p| {
            let mut r = Rng::at(seed, &[exact_key(p)]);
            let d = r.direction();
            add(p, scale(d, amount * r.unit()))
        })
    }

    /// Each edge split with chance `share`, at a point a fraction in `at` along it (from its lower end by position),
    /// moved by `onto` (`|p| p`: on the chord, the facets' planes kept; a projection: onto the surface). Both facets of
    /// an edge split it at the same point, and each facet is cut by its split edges into 2, 3 or 4, so no vertex lies
    /// in the middle of another facet's edge. `at` near 0 or 1 makes slivers.
    pub fn split(self, seed: u64, share: f64, at: (f64, f64), onto: impl Fn(V3) -> V3) -> Soup {
        let mid = |a: V3, b: V3| -> Option<V3> {
            let key = edge_key(a, b);
            let mut r = Rng::at(seed, &key);
            if r.unit() >= share {
                return None;
            }
            let (lo, hi) = if exact_key(a) == key[0] { (a, b) } else { (b, a) };
            Some(onto(add(lo, scale(sub(hi, lo), r.range(at.0, at.1)))))
        };
        let mut out = Vec::new();
        for t in self.tris() {
            let m = [mid(t[0], t[1]), mid(t[1], t[2]), mid(t[2], t[0])];
            // turned round so a single split is on the first edge, two on the first and second
            let n = m.iter().filter(|x| x.is_some()).count();
            let turn = (0..3)
                .find(|&k| match n {
                    1 => m[k].is_some(),
                    2 => m[(k + 2) % 3].is_none(),
                    _ => true,
                })
                .unwrap_or(0);
            let (a, b, c) = (t[turn], t[(turn + 1) % 3], t[(turn + 2) % 3]);
            let (ab, bc, ca) = (m[turn], m[(turn + 1) % 3], m[(turn + 2) % 3]);
            match (ab, bc, ca) {
                (Some(ab), None, None) => out.extend([[a, ab, c], [ab, b, c]]),
                (Some(ab), Some(bc), None) => out.extend([[ab, b, bc], [a, ab, bc], [a, bc, c]]),
                (Some(ab), Some(bc), Some(ca)) => out.extend([[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]),
                _ => out.push(t),
            }
        }
        Soup::from_tris(&out)
    }

    /// Each inside edge flipped with chance `share`: the two facets a-b-c and b-a-d become a-d-c and d-b-c. Refused
    /// where a new facet would face against the old two (a fold), have less than a tenth of their smaller area, or
    /// repeat an edge already there; each facet flipped once a call.
    pub fn flipped(self, seed: u64, share: f64) -> Soup {
        let mut tris = self.tris();
        let mut by_edge: HashMap<[[u64; 3]; 2], Vec<(usize, usize)>> = HashMap::new();
        for (f, t) in tris.iter().enumerate() {
            for i in 0..3 {
                by_edge.entry(edge_key(t[i], t[(i + 1) % 3])).or_default().push((f, i));
            }
        }
        let mut edges: Vec<_> = by_edge.keys().copied().collect();
        edges.sort_unstable();
        let mut used = vec![false; tris.len()];
        let mut have: std::collections::HashSet<[[u64; 3]; 2]> = by_edge.keys().copied().collect();
        for key in edges {
            let [(f, i), (g, j)] = by_edge[&key][..] else { continue };
            if used[f] || used[g] || Rng::at(seed, &key).unit() >= share {
                continue;
            }
            let (a, b, c) = (tris[f][i], tris[f][(i + 1) % 3], tris[f][(i + 2) % 3]);
            let (b2, a2, d) = (tris[g][j], tris[g][(j + 1) % 3], tris[g][(j + 2) % 3]);
            // the same edge both ways round: a consistently turned pair
            if exact_key(a) != exact_key(a2) || exact_key(b) != exact_key(b2) || have.contains(&edge_key(c, d)) {
                continue;
            }
            let normal = |t: &Tri| cross(sub(t[1], t[0]), sub(t[2], t[0]));
            let (old1, old2): (Tri, Tri) = ([a, b, c], [b, a, d]);
            let (new1, new2): (Tri, Tri) = ([a, d, c], [d, b, c]);
            let least = 0.1 * area(&old1).min(area(&old2));
            let along = add(normal(&old1), normal(&old2));
            if [new1, new2].iter().any(|t| area(t) < least || dot(normal(t), along) <= 0.0) {
                continue;
            }
            have.remove(&key);
            have.insert(edge_key(c, d));
            (tris[f], tris[g]) = (new1, new2);
            (used[f], used[g]) = (true, true);
        }
        Soup::from_tris(&tris)
    }

    /// The facets in an order drawn from `seed`, each one's corners turned round by a drawn step (each still faces
    /// the same way).
    pub fn shuffled(self, seed: u64) -> Soup {
        let mut tris = self.tris();
        let mut r = Rng::new(seed);
        for i in (1..tris.len()).rev() {
            let j = (r.draw() % (i as u64 + 1)) as usize;
            tris.swap(i, j);
        }
        for t in &mut tris {
            t.rotate_left((r.draw() % 3) as usize);
        }
        Soup::from_tris(&tris)
    }
}

/// A 2D profile of segments, each a line or a circular arc, in `steps` spans, every one labelled with the segment
/// it belongs to: swept ([`Profile::revolve`], [`Profile::extrude`]) into faces joined along their rims, each facet
/// knowing its face.
#[derive(Clone, Debug)]
pub struct Profile {
    points: Vec<(f64, f64)>,
    /// Per span (between points i and i + 1): its segment.
    span_of: Vec<usize>,
    /// Per segment: a line, or an arc with its centre.
    segments: Vec<Segment>,
}

#[derive(Clone, Copy, Debug)]
enum Segment {
    Line((f64, f64), (f64, f64)),
    Arc((f64, f64)),
}

/// A swept shape: its facets, and per facet the face (the profile's segment) it lies on.
#[derive(Clone, Debug)]
pub struct Swept {
    pub soup: Soup,
    pub face: Vec<usize>,
    pub kinds: Vec<Kind>,
}

impl Swept {
    /// Each face's facets, in order.
    pub fn faces(&self) -> Vec<Vec<usize>> {
        let mut out = vec![Vec::new(); self.kinds.len()];
        for (f, &s) in self.face.iter().enumerate() {
            out[s].push(f);
        }
        out
    }
}

impl Profile {
    /// A profile from `p`.
    pub fn start(p: (f64, f64)) -> Profile {
        Profile { points: vec![p], span_of: Vec::new(), segments: Vec::new() }
    }

    fn last(&self) -> (f64, f64) {
        self.points[self.points.len() - 1]
    }

    /// A straight segment to `to`, in `steps` spans.
    pub fn line(mut self, to: (f64, f64), steps: usize) -> Profile {
        let from = self.last();
        let s = self.segments.len();
        for i in 1..=steps {
            let t = i as f64 / steps as f64;
            self.points.push(if i == steps { to } else { (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t) });
            self.span_of.push(s);
        }
        self.segments.push(Segment::Line(from, to));
        self
    }

    /// An arc about `center` from the last point, turning by `deg` degrees (positive: anticlockwise), in `steps`
    /// spans; each point on the circle exactly as cos and sin give it.
    pub fn arc(mut self, center: (f64, f64), deg: f64, steps: usize) -> Profile {
        let from = self.last();
        let (dx, dy) = (from.0 - center.0, from.1 - center.1);
        let (r, a0) = (dx.hypot(dy), dy.atan2(dx));
        let s = self.segments.len();
        for i in 1..=steps {
            let a = a0 + (deg * i as f64 / steps as f64).to_radians();
            self.points.push((center.0 + r * a.cos(), center.1 + r * a.sin()));
            self.span_of.push(s);
        }
        self.segments.push(Segment::Arc(center));
        self
    }

    /// A line from the last point along the direction it leaves the last segment (tangent to it), `length` long.
    pub fn tangent_line(self, length: f64, steps: usize) -> Profile {
        let d = match self.segments.last() {
            Some(&Segment::Line(a, b)) => (b.0 - a.0, b.1 - a.1),
            Some(&Segment::Arc(c)) => {
                // the turn's sense from the last span: the radius turned a quarter that way
                let (p, q) = (self.points[self.points.len() - 2], self.last());
                let (rx, ry) = (q.0 - c.0, q.1 - c.1);
                let sense = if rx * (q.1 - p.1) - ry * (q.0 - p.0) >= 0.0 { 1.0 } else { -1.0 };
                (-ry * sense, rx * sense)
            }
            None => (1.0, 0.0),
        };
        let n = d.0.hypot(d.1);
        let from = self.last();
        self.line((from.0 + length * d.0 / n, from.1 + length * d.1 / n), steps)
    }

    /// Turned about z through `angles` (degrees), the profile as (distance from the axis, height): a line along the
    /// axis a cylinder, across it a plane, else a cone; an arc about a point on the axis a sphere, else a torus.
    pub fn revolve(&self, angles: &[f64]) -> Swept {
        let soup = revolved(&self.points, angles);
        let spans = self.span_of.len();
        let face = (0..soup.count()).map(|f| self.span_of[(f / 2) % spans]).collect();
        let kinds = self
            .segments
            .iter()
            .map(|s| match *s {
                Segment::Line(a, b) if a.0 == b.0 => Kind::Cylinder,
                Segment::Line(a, b) if a.1 == b.1 => Kind::Plane,
                Segment::Line(..) => Kind::Cone,
                Segment::Arc(c) if c.0 == 0.0 => Kind::Sphere,
                Segment::Arc(..) => Kind::Torus,
            })
            .collect();
        Swept { soup, face, kinds }
    }

    /// Moved up from z = 0 to `height` in `rings` rows, the profile as (x, y): a line a plane, an arc a cylinder.
    pub fn extrude(&self, height: f64, rings: usize) -> Swept {
        let mut soup = Soup::default();
        let mut face = Vec::new();
        let zs = steps(0.0, height, rings);
        for (i, w) in self.points.windows(2).enumerate() {
            let ((x0, y0), (x1, y1)) = (w[0], w[1]);
            for z in zs.windows(2) {
                soup.quad([x0, y0, z[0]], [x1, y1, z[0]], [x1, y1, z[1]], [x0, y0, z[1]]);
                face.extend([self.span_of[i]; 2]);
            }
        }
        let kinds = self.segments.iter().map(|s| if matches!(s, Segment::Line(..)) { Kind::Plane } else { Kind::Cylinder }).collect();
        Swept { soup, face, kinds }
    }
}

/// `n + 1` values from `a` to `b`, rising, each inner one moved from its even place by up to `spread` (below 0.5) of
/// a step, drawn from `seed`: a faceting with uneven steps.
pub fn uneven_steps(a: f64, b: f64, n: usize, spread: f64, seed: u64) -> Vec<f64> {
    let mut r = Rng::new(seed);
    let step = (b - a) / n.max(1) as f64;
    (0..=n).map(|i| if i == 0 || i == n { a + step * i as f64 } else { a + step * (i as f64 + r.range(-spread, spread)) }).collect()
}

/// `n + 1` values from `a` to `b`, evenly.
pub fn steps(a: f64, b: f64, n: usize) -> Vec<f64> {
    (0..=n).map(|i| a + (b - a) * i as f64 / n.max(1) as f64).collect()
}

/// A plane patch z = 0, `w` by `h`, `nx` by `ny` quads.
pub fn plane(w: f64, h: f64, nx: usize, ny: usize) -> Soup {
    let mut s = Soup::default();
    let (xs, ys) = (steps(0.0, w, nx), steps(0.0, h, ny));
    for x in xs.windows(2) {
        for y in ys.windows(2) {
            s.quad([x[0], y[0], 0.0], [x[1], y[0], 0.0], [x[1], y[1], 0.0], [x[0], y[1], 0.0]);
        }
    }
    s
}

/// A surface of revolution about z: its meridian through `profile` (distance from the axis, height), turned through
/// `angles` (degrees), a quad between each two points of the profile and each two angles.
pub fn revolved(profile: &[(f64, f64)], angles: &[f64]) -> Soup {
    let at = |(r, z): (f64, f64), deg: f64| {
        let (s, c) = deg.to_radians().sin_cos();
        [r * c, r * s, z]
    };
    let mut s = Soup::default();
    for a in angles.windows(2) {
        for p in profile.windows(2) {
            s.quad(at(p[0], a[0]), at(p[0], a[1]), at(p[1], a[1]), at(p[1], a[0]));
        }
    }
    s
}

/// A cylinder of `radius` about z, from height 0 to `height` in `rings` rows of quads (1: its two rims only, as an
/// exporter facets a straight wall), from `from` to `to` degrees in `segments` columns.
pub fn cylinder(radius: f64, height: f64, rings: usize, from: f64, to: f64, segments: usize) -> Soup {
    let profile: Vec<(f64, f64)> = steps(0.0, height, rings).into_iter().map(|z| (radius, z)).collect();
    revolved(&profile, &steps(from, to, segments))
}

/// A cylinder of `radius` about z cut evenly, in chords of `chord` degrees, `segments` of them from 0 degrees, and in rows
/// `rise` high, one for each of `skews`; but triangulated unevenly: in a row skewed 1 each facet joins a corner of the lower
/// rim to one two chords on along the upper, -1 the other way round, 0 each quad halved. A skewed facet spans two chords,
/// and two of them side by side bend across their edge by up to twice a chord's turn and as much again as they lean.
pub fn uneven_cylinder(radius: f64, chord: f64, segments: usize, rise: f64, skews: &[i32]) -> Soup {
    let at = |i: usize, z: f64| {
        let (s, c) = (chord * i as f64).to_radians().sin_cos();
        [radius * c, radius * s, z]
    };
    let n = segments;
    let mut s = Soup::default();
    for (row, &skew) in skews.iter().enumerate() {
        let (z0, z1) = (row as f64 * rise, (row + 1) as f64 * rise);
        let (b, t) = (|i: usize| at(i, z0), |i: usize| at(i, z1));
        match skew {
            0 => (0..n).for_each(|i| s.quad(b(i), b(i + 1), t(i + 1), t(i))),
            1 => {
                s.tri(b(0), t(1), t(0));
                s.tri(b(0), t(2), t(1));
                for i in 0..n {
                    s.tri(b(i), b(i + 1), t((i + 2).min(n)));
                    if i + 3 <= n {
                        s.tri(b(i + 1), t(i + 3), t(i + 2));
                    }
                }
            }
            _ => {
                s.tri(b(0), b(1), t(0));
                s.tri(b(1), b(2), t(0));
                for i in 0..n {
                    s.tri(t(i), b((i + 2).min(n)), t(i + 1));
                    if i + 3 <= n {
                        s.tri(t(i + 1), b(i + 2), b(i + 3));
                    }
                }
            }
        }
    }
    s
}

/// A whole cylinder as [`cylinder`] (0 to 360 degrees), closed at `height` by a flat cap cut as a fan from one corner
/// of its rim: every facet of the cap has its three corners on the rim's circle, so on the cylinder too, and those
/// next to the fan's corner are thin slivers along the rim, across its 90 degree edge from the wall. The cap's facets
/// come after the wall's.
pub fn cylinder_fan_capped(radius: f64, height: f64, rings: usize, segments: usize) -> Soup {
    let mut s = cylinder(radius, height, rings, 0.0, 360.0, segments);
    let rim = |i: usize| {
        let (sn, c) = (360.0 * i as f64 / segments as f64).to_radians().sin_cos();
        [radius * c, radius * sn, height]
    };
    for i in 1..segments.saturating_sub(1) {
        s.tri(rim(0), rim(i), rim(i + 1));
    }
    s
}

/// A cone about z, `r0` from the axis at height 0 to `r1` at `height`, otherwise as [`cylinder`].
pub fn cone(r0: f64, r1: f64, height: f64, rings: usize, from: f64, to: f64, segments: usize) -> Soup {
    let profile: Vec<(f64, f64)> = steps(0.0, 1.0, rings).into_iter().map(|t| (r0 + (r1 - r0) * t, t * height)).collect();
    revolved(&profile, &steps(from, to, segments))
}

/// A cone about z from `r1` from the axis at height 0 to `r0` at `height`, from 0 to `turn` degrees in one row of
/// `segments` chords, as a chamfer leaves it; its end at height 0 closed by a flat face, cut from the middle corner of
/// its rim to both ends, and so on in each half. Every facet of the flat has its three corners on the rim's circle, so
/// on the cone too, but faces off it by the cone's slope, not by 90 degrees as a cylinder's cap does. Both face out
/// (where `r0` is the larger); the flat's facets, `segments` - 1 of them, come after the cone's.
pub fn cone_flat_ended(r0: f64, r1: f64, height: f64, turn: f64, segments: usize) -> Soup {
    let at = |i: usize, r: f64, z: f64| {
        let (sn, c) = (turn * i as f64 / segments as f64).to_radians().sin_cos();
        [r * c, r * sn, z]
    };
    let mut s = Soup::default();
    for i in 0..segments {
        s.quad(at(i, r1, 0.0), at(i + 1, r1, 0.0), at(i + 1, r0, height), at(i, r0, height));
    }
    let mut spans = vec![(0, segments)];
    while let Some((a, b)) = spans.pop() {
        if b - a >= 2 {
            let m = a + (b - a) / 2;
            s.tri(at(b, r1, 0.0), at(m, r1, 0.0), at(a, r1, 0.0));
            spans.extend([(m, b), (a, m)]);
        }
    }
    s
}

/// The chords of [`flat_bend`]'s round.
pub const FLAT_BEND_CHORDS: usize = 17;

/// How a mesher cut [`flat_bend`]'s side face, by its outline's corners: 0 the slope's far end, 1 to 18 the round's.
const FLAT_BEND_SIDE: [[usize; 3]; FLAT_BEND_CHORDS] = [
    [0, 1, 18],
    [1, 2, 5],
    [1, 5, 6],
    [1, 6, 7],
    [1, 7, 18],
    [2, 3, 4],
    [2, 4, 5],
    [7, 8, 15],
    [7, 15, 18],
    [8, 9, 15],
    [9, 10, 12],
    [9, 12, 15],
    [10, 11, 12],
    [12, 13, 15],
    [13, 14, 15],
    [15, 16, 17],
    [15, 17, 18],
];

/// A strip `width` wide along x: a flat `slope` long, a round of `radius` turning by `deg` degrees in
/// [`FLAT_BEND_CHORDS`] chords and a flat `wall` long up z, tangent to each other, each quad split in two; and at x = 0
/// the flat side face within the round's corners and the slope's far end, cut unevenly. How the side is cut
/// sets which of the round's facets bend the most, and so where a painter begins. The faces: the slope, the round, the
/// wall, the side.
pub fn flat_bend(radius: f64, deg: f64, slope: f64, wall: f64, width: f64) -> Swept {
    let (sn, c) = deg.to_radians().sin_cos();
    let round = |i: usize| {
        let (sn, c) = (deg * i as f64 / FLAT_BEND_CHORDS as f64).to_radians().sin_cos();
        [radius - radius * c, -radius * sn]
    };
    let end = round(FLAT_BEND_CHORDS);
    let mut p = vec![[end[0] + slope * sn, end[1] - slope * c]];
    p.extend((0..=FLAT_BEND_CHORDS).rev().map(round));
    p.push([0.0, wall]);
    let at = |x: f64, i: usize| [x, p[i][0], p[i][1]];
    let mut soup = Soup::default();
    let mut face = Vec::new();
    for i in 0..p.len() - 1 {
        soup.quad(at(0.0, i), at(width, i), at(width, i + 1), at(0.0, i + 1));
        face.extend([if i == 0 { 0 } else { 1 + usize::from(i > FLAT_BEND_CHORDS) }; 2]);
    }
    for [a, b, c] in FLAT_BEND_SIDE {
        soup.tri(at(0.0, a), at(0.0, b), at(0.0, c));
        face.push(3);
    }
    Swept { soup, face, kinds: vec![Kind::Plane, Kind::Cylinder, Kind::Plane, Kind::Plane] }
}

/// A sphere of `radius` about the origin, from latitude `lat0` to `lat1` (degrees) in `rings` rows, otherwise as
/// [`cylinder`].
pub fn sphere(radius: f64, lat0: f64, lat1: f64, rings: usize, from: f64, to: f64, segments: usize) -> Soup {
    let profile: Vec<(f64, f64)> = steps(lat0, lat1, rings)
        .into_iter()
        .map(|la| {
            let (s, c) = la.to_radians().sin_cos();
            (radius * c, radius * s)
        })
        .collect();
    revolved(&profile, &steps(from, to, segments))
}

/// A torus about z, its tube of radius `minor` `major` from the axis, the tube from `t0` to `t1` degrees (0: its
/// outer equator, 90: its top) in `rings` rows, otherwise as [`cylinder`].
pub fn torus(major: f64, minor: f64, t0: f64, t1: f64, rings: usize, from: f64, to: f64, segments: usize) -> Soup {
    let profile: Vec<(f64, f64)> = steps(t0, t1, rings)
        .into_iter()
        .map(|t| {
            let (s, c) = t.to_radians().sin_cos();
            (major + minor * c, minor * s)
        })
        .collect();
    revolved(&profile, &steps(from, to, segments))
}

/// A box whose sides lie at the first and last of `lines[k]` along axis k, each side gridded by the lines of its two
/// axes (two facets a cell), every facet outward.
pub fn gridded_box(lines: [&[f64]; 3]) -> Vec<f64> {
    let mut out = Vec::new();
    for k in 0..3 {
        let (u, v) = ((k + 1) % 3, (k + 2) % 3);
        for high in [false, true] {
            let at = if high { *lines[k].last().unwrap() } else { lines[k][0] };
            let p = |i: usize, j: usize| {
                let mut q = [0.0; 3];
                q[k] = at;
                q[u] = lines[u][i];
                q[v] = lines[v][j];
                q
            };
            for i in 0..lines[u].len() - 1 {
                for j in 0..lines[v].len() - 1 {
                    for t in [[p(i, j), p(i + 1, j), p(i + 1, j + 1)], [p(i, j), p(i + 1, j + 1), p(i, j + 1)]] {
                        // e_u x e_v is e_k: outward on the high side, turned on the low one
                        let t = if high { t } else { [t[0], t[2], t[1]] };
                        out.extend(t.iter().flatten());
                    }
                }
            }
        }
    }
    out
}

/// The surface z = top(x, y) over the square from (`from`, `from`), `side` each way, in `n` x `n` cells of two facets,
/// up.
pub fn field(from: f64, side: f64, n: usize, top: &dyn Fn(f64, f64) -> f64) -> Soup {
    let at = |i: usize, j: usize| {
        let (x, y) = (from + side * i as f64 / n as f64, from + side * j as f64 / n as f64);
        [x, y, top(x, y)]
    };
    let mut s = Soup::default();
    for i in 0..n {
        for j in 0..n {
            s.tri(at(i, j), at(i + 1, j), at(i, j + 1));
            s.tri(at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
        }
    }
    s
}

/// A saddle z = (x^2 - y^2) / 10 over [-5, 5]^2, as a [`field`].
pub fn saddle(n: usize) -> Soup {
    field(-5.0, 10.0, n, &|x, y| (x * x - y * y) / 10.0)
}

/// A box over [0, `side`]^2 from z = 0 up to the surface z = top(x, y), its other sides planes: `n` x `n` cells of two
/// facets on the top and the bottom, `n` quads along each side, every facet facing out; and for each facet the way the
/// side it is on faces.
pub fn topped_box(side: f64, n: usize, top: &dyn Fn(f64, f64) -> f64) -> (Soup, Vec<V3>) {
    let at = |i: usize| side * i as f64 / n as f64;
    let mut s = Soup::default();
    let mut faces = Vec::new();
    let mut tri = |p: [V3; 3], out: V3| {
        let turned = dot(cross(sub(p[1], p[0]), sub(p[2], p[0])), out) < 0.0;
        if turned {
            s.tri(p[0], p[2], p[1])
        } else {
            s.tri(p[0], p[1], p[2])
        }
        faces.push(out);
    };
    for i in 0..n {
        for j in 0..n {
            let (x0, x1, y0, y1) = (at(i), at(i + 1), at(j), at(j + 1));
            let t = |x: f64, y: f64| [x, y, top(x, y)];
            tri([t(x0, y0), t(x1, y0), t(x0, y1)], [0.0, 0.0, 1.0]);
            tri([t(x1, y0), t(x1, y1), t(x0, y1)], [0.0, 0.0, 1.0]);
            let b = |x: f64, y: f64| [x, y, 0.0];
            tri([b(x0, y0), b(x1, y0), b(x0, y1)], [0.0, 0.0, -1.0]);
            tri([b(x1, y0), b(x1, y1), b(x0, y1)], [0.0, 0.0, -1.0]);
        }
    }
    for j in 0..n {
        let (a, b) = (at(j), at(j + 1));
        // each side's strip: along it from a to b, from the bottom up to the top's border
        for (out, p, q) in [
            ([-1.0, 0.0, 0.0], [0.0, a], [0.0, b]),
            ([1.0, 0.0, 0.0], [side, a], [side, b]),
            ([0.0, -1.0, 0.0], [a, 0.0], [b, 0.0]),
            ([0.0, 1.0, 0.0], [a, side], [b, side]),
        ] {
            let (lp, lq) = ([p[0], p[1], 0.0], [q[0], q[1], 0.0]);
            let (up, uq) = ([p[0], p[1], top(p[0], p[1])], [q[0], q[1], top(q[0], q[1])]);
            tri([lp, lq, uq], out);
            tri([lp, uq, up], out);
        }
    }
    (s, faces)
}

/// A top for [`topped_box`] of side 10, no line or circle on it, curved both ways.
pub fn wave(x: f64, y: f64) -> f64 {
    5.0 + 0.6 * (0.5 * x).sin() * (0.35 * y).cos() + 0.02 * x * y
}

/// 0, 1, .., n, with `extra` put among them.
pub fn lines(n: usize, extra: &[f64]) -> Vec<f64> {
    let mut l: Vec<f64> = (0..=n).map(|i| i as f64).chain(extra.iter().copied()).collect();
    l.sort_by(f64::total_cmp);
    l
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shape_has_its_vertices_on_its_surface() {
        let on = |s: &Soup, d: &dyn Fn(V3) -> f64| s.0.as_chunks::<3>().0.iter().all(|&p| d(p).abs() < 1e-12);
        let rho = |p: V3| p[0].hypot(p[1]);
        assert_eq!(plane(2.0, 1.0, 4, 2).count(), 16);
        assert!(on(&plane(2.0, 1.0, 4, 2), &|p| p[2]));
        let c = cylinder(3.0, 5.0, 1, 0.0, 360.0, 24);
        assert_eq!(c.count(), 48);
        assert!(on(&c, &|p| rho(p) - 3.0));
        assert!(on(&cone(1.0, 2.0, 1.0, 3, 0.0, 90.0, 6), &|p| rho(p) - 1.0 - p[2]));
        assert!(on(&sphere(2.0, -30.0, 30.0, 4, 0.0, 90.0, 6), &|p| norm(p) - 2.0));
        assert!(on(&torus(5.0, 1.0, 0.0, 90.0, 4, 0.0, 60.0, 6), &|p| (rho(p) - 5.0).hypot(p[2]) - 1.0));
        // moved, turned and scaled: still on the same shape, about the new place
        let m = cylinder(3.0, 5.0, 2, 0.0, 180.0, 12).scaled(0.001).moved([1.0, 2.0, 3.0]);
        assert!(on(&m, &|p| rho([p[0] - 1.0, p[1] - 2.0, 0.0]) - 0.003));
        assert_eq!(c.clone().turned(30.0).count(), c.count());
    }

    /// Every edge used by one facet (the border) or two (inside), every facet with an area.
    fn valid(s: &Soup) -> bool {
        s.edge_uses().values().all(|&n| n == 1 || n == 2) && s.tris().iter().all(|t| area(t) > 0.0)
    }

    /// The border's edges: those used once.
    fn border(s: &Soup) -> usize {
        s.edge_uses().values().filter(|&&n| n == 1).count()
    }

    #[test]
    fn noise_moves_each_corner_by_at_most_its_amount_and_keeps_shared_corners_shared() {
        let c = cylinder(3.0, 5.0, 3, 0.0, 180.0, 12);
        let n = c.clone().noisy(7, 0.01);
        let moved: Vec<f64> = c.0.as_chunks::<3>().0.iter().zip(n.0.as_chunks::<3>().0).map(|(&p, &q)| norm(sub(p, q))).collect();
        assert!(moved.iter().all(|&d| d <= 0.01), "{moved:?}");
        assert!(moved.iter().any(|&d| d > 0.001));
        // the same shared edges: no corner came apart
        assert_eq!(n.edge_uses().len(), c.edge_uses().len());
        assert!(valid(&n));
        assert_eq!(c.clone().noisy(7, 0.01).0, n.0);
        assert_ne!(c.noisy(8, 0.01).0, n.0);
    }

    #[test]
    fn splits_keep_the_mesh_valid_its_area_and_its_border() {
        let p = plane(4.0, 3.0, 4, 3);
        for (seed, share, at) in [(1, 0.3, (0.2, 0.8)), (2, 1.0, (0.5, 0.5)), (3, 0.5, (0.01, 0.05))] {
            let s = p.clone().split(seed, share, at, |q| q);
            assert!(s.count() > p.count(), "seed {seed}");
            assert!(valid(&s), "seed {seed}");
            assert!((s.area() - p.area()).abs() < 1e-9, "seed {seed}");
            // a split border edge is two border edges: the border's length kept, no facet edge left open inside
            let opened = s.edge_uses().values().filter(|&&n| n == 1).count();
            assert!(opened >= border(&p));
            assert!(s.tris().iter().all(|t| t.iter().all(|q| q[2] == 0.0)));
        }
        // splitting twice; and onto the cylinder: every corner still on it
        let c = cylinder(3.0, 5.0, 2, 0.0, 90.0, 6);
        let onto = |q: V3| {
            let r = q[0].hypot(q[1]);
            [3.0 * q[0] / r, 3.0 * q[1] / r, q[2]]
        };
        let s = c.split(4, 0.5, (0.3, 0.7), onto).split(5, 0.5, (0.3, 0.7), onto);
        assert!(valid(&s));
        assert!(s.0.as_chunks::<3>().0.iter().all(|q| (q[0].hypot(q[1]) - 3.0).abs() < 1e-12));
    }

    #[test]
    fn flips_keep_the_mesh_valid_and_never_fold_it() {
        let p = plane(4.0, 3.0, 4, 3);
        let f = p.clone().flipped(1, 0.5);
        assert_ne!(f.0, p.0);
        assert!(valid(&f));
        assert!((f.area() - p.area()).abs() < 1e-9);
        assert_eq!(border(&f), border(&p));
        // every facet still faces up
        assert!(f.tris().iter().all(|t| cross(sub(t[1], t[0]), sub(t[2], t[0]))[2] > 0.0));
        // on a curve the corners stay on it
        let c = cylinder(3.0, 5.0, 3, 0.0, 180.0, 12).flipped(2, 1.0);
        assert!(valid(&c));
        assert!(c.0.as_chunks::<3>().0.iter().all(|q| (q[0].hypot(q[1]) - 3.0).abs() < 1e-12));
    }

    #[test]
    fn shuffling_keeps_the_facets_and_their_facing() {
        let s = sphere(2.0, -30.0, 30.0, 4, 0.0, 90.0, 6);
        let t = s.clone().shuffled(9);
        assert_ne!(t.0, s.0);
        assert_eq!(t.edge_uses(), s.edge_uses());
        assert!((t.area() - s.area()).abs() < 1e-12);
        // each facet's normal as before, found by its corners
        let key = |tr: &Tri| {
            let mut k: Vec<[u64; 3]> = tr.iter().map(|&q| exact_key(q)).collect();
            k.sort_unstable();
            k
        };
        let facing: HashMap<_, _> = s.tris().iter().map(|tr| (key(tr), cross(sub(tr[1], tr[0]), sub(tr[2], tr[0])))).collect();
        assert!(t.tris().iter().all(|tr| dot(facing[&key(tr)], cross(sub(tr[1], tr[0]), sub(tr[2], tr[0]))) > 0.0));
    }

    #[test]
    fn a_swept_profile_labels_each_facet_with_its_face_and_joins_them() {
        // a cup's wall: a flat floor ring, a quarter fillet, a straight wall, a cone flaring out
        let p = Profile::start((2.0, 0.0)).line((8.0, 0.0), 3).arc((8.0, 2.0), 90.0, 4).line((10.0, 8.0), 3).line((11.0, 10.0), 2);
        let s = p.revolve(&steps(0.0, 90.0, 6));
        assert_eq!(s.kinds, vec![Kind::Plane, Kind::Torus, Kind::Cylinder, Kind::Cone]);
        assert_eq!(s.faces().iter().map(Vec::len).collect::<Vec<_>>(), vec![36, 48, 36, 24]);
        assert!(valid(&s.soup));
        // every face's facets on its surface
        let rho = |q: V3| q[0].hypot(q[1]);
        let on: [&dyn Fn(V3) -> f64; 4] =
            [&|q| q[2], &|q| (rho(q) - 8.0).hypot(q[2] - 2.0) - 2.0, &|q| rho(q) - 10.0, &|q| (rho(q) - 10.0) - (q[2] - 8.0) / 2.0];
        for (f, t) in s.soup.tris().iter().enumerate() {
            assert!(t.iter().all(|&q| on[s.face[f]](q).abs() < 1e-12), "facet {f} off face {}", s.face[f]);
        }
        // one mesh: each rim shared, nothing open but the profile's ends and the sweep's sides
        let m = s.soup.mesh();
        assert_eq!(border(&s.soup), 2 * 6 + 2 * 12);
        assert!(m.adjacency.iter().all(|a| !a.is_empty()));
        // extruded: lines planes, arcs cylinders; a tangent line leaves the arc along it
        let e = Profile::start((0.0, 0.0)).line((4.0, 0.0), 2).arc((4.0, 3.0), 90.0, 6).tangent_line(4.0, 2).extrude(5.0, 2);
        assert_eq!(e.kinds, vec![Kind::Plane, Kind::Cylinder, Kind::Plane]);
        assert!(valid(&e.soup));
        let top = e.soup.tris()[e.face.iter().rposition(|&f| f == 2).unwrap()];
        assert!(top.iter().all(|q| (q[0] - 7.0).abs() < 1e-12), "{top:?}");
    }

    #[test]
    fn uneven_steps_rise_from_end_to_end() {
        let v = uneven_steps(0.0, 90.0, 12, 0.4, 3);
        assert_eq!((v.len(), v[0], v[12]), (13, 0.0, 90.0));
        assert!(v.windows(2).all(|w| w[1] > w[0]));
        assert!(v.windows(2).any(|w| (w[1] - w[0] - 7.5).abs() > 0.5));
    }
}
