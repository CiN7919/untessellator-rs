//! Freeform faces for the guided fit (`patch::fit_guided`), nearer the faces a person draws guides on than the plain
//! sheets of the tests: a blend (two flats and a fillet between, the curvature jumping along two lines), the same with
//! its border cut skew to the fillet, doubly curved pieces with an L-shaped and a six-sided border and with a hole, two
//! twisted ruled faces (a helicoid's piece and a loft between differently curved rails), an S-shaped sweep, a local
//! bump on a flat, a long narrow strip and a three-sided face; and on their own ([`staggered`]) bent strips whose
//! middle row and bottom arc are staggered against the top arc. One more strip is a mesher's own
//! ([`meshed`]). Each is a triangulated face and the sets of guides a
//! person would draw on it, each guide a chain of the mesh's edges (a CAD tessellation has its feature lines as such
//! chains: the meshes here are built so).
//!
//! The meshes are no regular grids aligned to the guides: a structured mesh's inner nodes are jittered by up to
//! JITTER of a cell, except along the lines the guides follow (and the border), and each cell is split along a diagonal
//! picked at random; the six-sided and three-sided faces are fans of subdivided triangles, the face with a hole rings
//! round it out to a square.
//!
//! Each is a struct of its sizes, its `Default` the face the tests are made on, which keeps its coordinates: the numbers
//! seen in the tests rest on them. [`plate`] makes a closed plate of a face.
//!
//! The root crate's example `patch_shapes` writes each face as the top of a solid for the page.

use std::collections::HashMap;
use std::f64::consts::PI;

use untessellator_core::geom::{cross, dot, sub};

pub type P3 = [f64; 3];

/// A guide drawn on a face: `u` a U guide (a line of one v, running along u), else a V guide (a line of one u); its
/// points in order, vertices of the face's mesh; `jump` marked a curvature break.
pub struct Line {
    pub u: bool,
    pub points: Vec<P3>,
    pub jump: bool,
}

/// The lines, each marked a curvature break.
fn breaks(lines: Vec<Line>) -> Vec<Line> {
    lines.into_iter().map(|l| Line { jump: true, ..l }).collect()
}

/// A face: its facets, and the guide sets a person would draw on it (what each set is, its guides).
pub struct Shape {
    pub name: &'static str,
    pub file: &'static str,
    pub tris: Vec<[P3; 3]>,
    /// With each facet, the true surface's point at the centroid of its corners' parameters: a point between them.
    pub between: Vec<P3>,
    pub sets: Vec<(&'static str, Vec<Line>)>,
}

/// The most a structured mesh's inner node is moved, in cells, each way: enough that no row or column of the grid is a
/// straight chain of edges, little enough that no cell folds (each node stays inside the square its neighbours span).
const JITTER: f64 = 0.3;

/// A small deterministic generator (xorshift64), so the faces are the same on every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// A structured mesh of n[0] x n[1] cells: node (i, j) at `at(fi, fj)`, (fi, fj) its index point moved by up to
/// the draw's jitter of a cell each way, except along the columns `fixed[0]`, the rows `fixed[1]` and the border (where it moves
/// along the line only), each cell kept where `keep(i, j)` says and split along a random diagonal. Its facets, and its
/// nodes (node (i, j) at i x (n[1] + 1) + j).
struct Grid {
    n: [usize; 2],
    tris: Vec<[P3; 3]>,
    between: Vec<P3>,
    nodes: Vec<P3>,
}

impl Grid {
    fn new(n: [usize; 2], at: &dyn Fn(f64, f64) -> P3, fixed: [&[usize]; 2], keep: &dyn Fn(usize, usize) -> bool, draw: Draw) -> Grid {
        let mut rng = Rng(draw.seed);
        let jitter = draw.jitter;
        let mut nodes = Vec::with_capacity((n[0] + 1) * (n[1] + 1));
        let mut index = Vec::with_capacity((n[0] + 1) * (n[1] + 1));
        for i in 0..=n[0] {
            for j in 0..=n[1] {
                let (a, b) = (rng.next(), rng.next());
                let di = if i == 0 || i == n[0] || fixed[0].contains(&i) { 0.0 } else { jitter * (2.0 * a - 1.0) };
                let dj = if j == 0 || j == n[1] || fixed[1].contains(&j) { 0.0 } else { jitter * (2.0 * b - 1.0) };
                nodes.push(at(i as f64 + di, j as f64 + dj));
                index.push([i as f64 + di, j as f64 + dj]);
            }
        }
        let id = |i: usize, j: usize| i * (n[1] + 1) + j;
        let mut tris = Vec::new();
        let mut between = Vec::new();
        for i in 0..n[0] {
            for j in 0..n[1] {
                let flip = rng.next() < 0.5;
                if !keep(i, j) {
                    continue;
                }
                let ids = [id(i, j), id(i + 1, j), id(i + 1, j + 1), id(i, j + 1)];
                let halves = if flip { [[0, 1, 2], [0, 2, 3]] } else { [[0, 1, 3], [1, 2, 3]] };
                for h in halves {
                    tris.push(h.map(|k| nodes[ids[k]]));
                    let c = h.iter().fold([0.0; 2], |c, &k| [c[0] + index[ids[k]][0] / 3.0, c[1] + index[ids[k]][1] / 3.0]);
                    between.push(at(c[0], c[1]));
                }
            }
        }
        Grid { n, tris, between, nodes }
    }
    fn node(&self, i: usize, j: usize) -> P3 {
        self.nodes[i * (self.n[1] + 1) + j]
    }
    /// The guide along column i, rows j0 to j1.
    fn column(&self, u: bool, i: usize, j0: usize, j1: usize) -> Line {
        Line { u, points: (j0..=j1).map(|j| self.node(i, j)).collect(), jump: false }
    }
    /// The guide along row j, columns i0 to i1.
    fn row(&self, u: bool, j: usize, i0: usize, i1: usize) -> Line {
        Line { u, points: (i0..=i1).map(|i| self.node(i, j)).collect(), jump: false }
    }
}

/// The point of triangle `p` (in the plane) at node (i, j) of its subdivision in n: p0 + (p1 - p0) i / n + (p2 - p0) j / n.
fn bary(p: [[f64; 2]; 3], n: usize, i: usize, j: usize) -> [f64; 2] {
    let (s, t) = (i as f64 / n as f64, j as f64 / n as f64);
    [p[0][0] + (p[1][0] - p[0][0]) * s + (p[2][0] - p[0][0]) * t, p[0][1] + (p[1][1] - p[0][1]) * s + (p[2][1] - p[0][1]) * t]
}

/// Triangle `p` (counter-clockwise in the plane) subdivided n times along each side, lifted by `g`: n^2 facets.
fn subdivided(p: [[f64; 2]; 3], n: usize, g: &dyn Fn(f64, f64) -> P3, tris: &mut Vec<[P3; 3]>, between: &mut Vec<P3>) {
    let mut put = |c: [(usize, usize); 3]| {
        let q = c.map(|(i, j)| bary(p, n, i, j));
        tris.push(q.map(|q| g(q[0], q[1])));
        between.push(g((q[0][0] + q[1][0] + q[2][0]) / 3.0, (q[0][1] + q[1][1] + q[2][1]) / 3.0));
    };
    for i in 0..n {
        for j in 0..n - i {
            put([(i, j), (i + 1, j), (i, j + 1)]);
            if i + j + 2 <= n {
                put([(i + 1, j), (i + 1, j + 1), (i, j + 1)]);
            }
        }
    }
}

/// How a mesh's inner nodes and its cells' diagonals are drawn: each node moved by up to `jitter` of a cell each way,
/// from `seed` (over 0).
#[derive(Clone, Copy, Debug)]
pub struct Draw {
    pub jitter: f64,
    pub seed: u64,
}

impl Draw {
    const fn by(seed: u64) -> Draw {
        Draw { jitter: JITTER, seed }
    }
    /// The `n`-th draw of the face this one is the first of, at another jitter.
    pub fn nth(self, n: u64, jitter: f64) -> Draw {
        Draw { jitter, seed: (self.seed ^ n.wrapping_sub(1).wrapping_mul(0x9e37_79b9_7f4a_7c15)).max(1) }
    }
}

/// A blend: a flat of length `flat`, a quarter of a circle of radius `fillet` tangent to it, then another flat tangent
/// to that, `width` along the fillet's axis; its border cut skew to the fillet, by `skew` along the axis a unit of arc
/// length. `flats` columns on each flat, `fillets` on the fillet. The curvature jumps along two columns.
#[derive(Clone, Copy, Debug)]
pub struct Blend {
    pub flat: f64,
    pub fillet: f64,
    pub width: f64,
    pub skew: f64,
    pub flats: usize,
    pub fillets: usize,
    pub rows: usize,
    pub draw: Draw,
}

impl Default for Blend {
    fn default() -> Blend {
        Blend { flat: 6.0, fillet: 4.0, width: 12.0, skew: 0.0, flats: 9, fillets: 12, rows: 20, draw: Draw::by(0x9e37_79b9_7f4a_7c15) }
    }
}

impl Blend {
    /// The cross-section at arc length s: (x, z).
    fn section(&self, s: f64) -> (f64, f64) {
        let (flat, fillet) = (self.flat, self.fillet);
        let arc = fillet * PI / 2.0;
        if s <= flat {
            (s, 0.0)
        } else if s <= flat + arc {
            let th = (s - flat) / fillet;
            (flat + fillet * th.sin(), fillet * (1.0 - th.cos()))
        } else {
            (flat + fillet, fillet + (s - flat - arc))
        }
    }

    /// Arc length along the section at column fi.
    fn along(&self, fi: f64) -> f64 {
        let arc = self.fillet * PI / 2.0;
        let (a, b) = (self.flats as f64, (self.flats + self.fillets) as f64);
        if fi <= a {
            self.flat * fi / a
        } else if fi <= b {
            self.flat + arc * (fi - a) / self.fillets as f64
        } else {
            self.flat + arc + self.flat * (fi - b) / a
        }
    }

    /// The jump lines (of one arc length, running along the fillet's axis) as guides, and marked as the curvature
    /// breaks they are.
    pub fn face(&self) -> Shape {
        let (a, b, columns, rows) = (self.flats, self.flats + self.fillets, 2 * self.flats + self.fillets, self.rows);
        let at = |fi: f64, fj: f64| {
            let s = self.along(fi);
            let (x, z) = self.section(s);
            [x, self.width * fj / rows as f64 + self.skew * s, z]
        };
        let m = Grid::new([columns, rows], &at, [&[a, b], &[rows / 2]], &|_, _| true, self.draw);
        let jumps = || vec![m.column(false, a, 0, rows), m.column(false, b, 0, rows)];
        let mut across = jumps();
        across.push(m.row(true, rows / 2, 0, columns));
        let sets = vec![("the jump lines", jumps()), ("the jump lines and one across", across), ("the jump lines as breaks", breaks(jumps()))];
        Shape { name: "a blend", file: "blend.stl", sets, tris: m.tris, between: m.between }
    }
}

/// A torus's piece cut by an L: `along` radians about its axis, `around` about its tube from `from`, `cells` each way,
/// those past the `cut`-th both ways left out.
#[derive(Clone, Copy, Debug)]
pub struct TorusL {
    pub major: f64,
    pub minor: f64,
    pub from: f64,
    pub along: f64,
    pub around: f64,
    pub cells: usize,
    pub cut: usize,
    pub draw: Draw,
}

impl Default for TorusL {
    fn default() -> TorusL {
        TorusL { major: 20.0, minor: 8.0, from: -0.5, along: 1.2, around: 1.8, cells: 30, cut: 18, draw: Draw::by(0x2545_f491_4f6c_dd1d) }
    }
}

impl TorusL {
    pub fn face(&self) -> Shape {
        let (n, cut, middle) = (self.cells, self.cut, self.cut / 2);
        let at = |fi: f64, fj: f64| {
            let (th, ph) = (self.along * fi / n as f64, self.from + self.around * fj / n as f64);
            let r = self.major + self.minor * ph.cos();
            [r * th.cos(), r * th.sin(), self.minor * ph.sin()]
        };
        let m = Grid::new([n, n], &at, [&[middle, cut], &[middle, cut]], &|i, j| i < cut || j < cut, self.draw);
        let set = vec![m.column(false, middle, 0, n), m.row(true, middle, 0, n)];
        Shape { name: "an L of a torus", file: "torus-l.stl", sets: vec![("a meridian and a parallel", set)], tris: m.tris, between: m.between }
    }
}

/// An ellipsoid's top, z = c sqrt(1 - x^2 / a^2 - y^2 / b^2) for the half axes [a, b, c]: doubly curved, its lines of
/// curvature through the top along x = 0 and y = 0.
fn ellipsoid(half: [f64; 3], x: f64, y: f64) -> P3 {
    let [a, b, c] = half;
    [x, y, c * (1.0 - x * x / (a * a) - y * y / (b * b)).max(0.0).sqrt()]
}

/// An ellipsoid's piece within a six-sided border: a fan of six triangles from the top, each subdivided `cells` times,
/// the lines x = 0 and y = 0 among its spokes. `size` scales the border alone.
#[derive(Clone, Copy, Debug)]
pub struct EllipsoidSix {
    pub half: [f64; 3],
    pub size: f64,
    pub cells: usize,
}

impl Default for EllipsoidSix {
    fn default() -> EllipsoidSix {
        EllipsoidSix { half: [14.0, 9.0, 6.0], size: 1.0, cells: 12 }
    }
}

impl EllipsoidSix {
    /// The border's corners, seen from above.
    pub fn corners(&self) -> [[f64; 2]; 6] {
        let corners = [(0.0_f64, 8.0_f64), (50.0, 6.5), (90.0, 6.0), (150.0, 7.0), (180.0, 8.5), (270.0, 6.5)];
        corners.map(|(a, r)| [self.size * r * a.to_radians().cos(), self.size * r * a.to_radians().sin()])
    }

    pub fn face(&self) -> Shape {
        let (n, v) = (self.cells, self.corners());
        let mut tris = Vec::new();
        let mut between = Vec::new();
        let fan = |k: usize| [[0.0, 0.0], v[k], v[(k + 1) % 6]];
        for k in 0..v.len() {
            subdivided(fan(k), n, &|x, y| ellipsoid(self.half, x, y), &mut tris, &mut between);
        }
        // the spoke to corner k: nodes (m, 0) of triangle k, as subdivided puts them
        let spoke = |k: usize, m: usize| {
            let q = bary(fan(k), n, m, 0);
            ellipsoid(self.half, q[0], q[1])
        };
        let through = |a: usize, b: usize, u: bool| Line {
            u,
            points: (0..=n).rev().map(|m| spoke(a, m)).chain((1..=n).map(|m| spoke(b, m))).collect(),
            jump: false,
        };
        let sets = vec![("its two lines of curvature through the top", vec![through(4, 0, true), through(5, 2, false)])];
        Shape { name: "a six-sided ellipsoid piece", file: "ellipsoid-six.stl", sets, tris, between }
    }
}

/// An ellipsoid's piece with a round hole: rings from the hole (radius `hole` about `at`) out to a square of half side
/// `reach` about it, eight times `spokes` spokes (so the square's corners are spokes' ends); the lines through the
/// hole's centre along x and y are spokes, each in two pieces.
#[derive(Clone, Copy, Debug)]
pub struct EllipsoidHole {
    pub half: [f64; 3],
    pub at: [f64; 2],
    pub reach: f64,
    pub hole: f64,
    pub rings: usize,
    pub spokes: usize,
    /// (its nodes are not moved: the seed alone, for the diagonals)
    pub draw: Draw,
}

impl Default for EllipsoidHole {
    fn default() -> EllipsoidHole {
        let draw = Draw::by(0x1234_5678_9abc_def1);
        EllipsoidHole { half: [14.0, 9.0, 6.0], at: [1.0, 0.5], reach: 6.0, hole: 2.0, rings: 10, spokes: 6, draw }
    }
}

impl EllipsoidHole {
    pub fn face(&self) -> Shape {
        let (c, h, r0, rings, spokes) = (self.at, self.reach, self.hole, self.rings, 8 * self.spokes);
        let within = |k: f64, j: f64| {
            let a = 2.0 * PI * j / spokes as f64;
            let (ca, sa) = (a.cos(), a.sin());
            let r = r0 + (h / ca.abs().max(sa.abs()) - r0) * k / rings as f64;
            ellipsoid(self.half, c[0] + r * ca, c[1] + r * sa)
        };
        let at = |k: usize, j: usize| within(k as f64, j as f64);
        let mut rng = Rng(self.draw.seed);
        let mut tris = Vec::new();
        let mut between = Vec::new();
        for k in 0..rings {
            for j in 0..spokes {
                let ids = [(k, j), (k + 1, j), (k + 1, j + 1), (k, j + 1)];
                let halves = if rng.next() < 0.5 { [[0, 1, 2], [0, 2, 3]] } else { [[0, 1, 3], [1, 2, 3]] };
                for hf in halves {
                    tris.push(hf.map(|q| at(ids[q].0, ids[q].1 % spokes)));
                    let (fk, fj) = hf.iter().fold((0.0, 0.0), |(a, b), &q| (a + ids[q].0 as f64 / 3.0, b + ids[q].1 as f64 / 3.0));
                    between.push(within(fk, fj));
                }
            }
        }
        let spoke = |j: usize, inward: bool, u: bool| {
            let mut points: Vec<P3> = (0..=rings).map(|k| at(k, j)).collect();
            if inward {
                points.reverse();
            }
            Line { u, points, jump: false }
        };
        let quarter = spokes / 4;
        let set = vec![spoke(2 * quarter, false, true), spoke(0, true, true), spoke(quarter, false, false), spoke(3 * quarter, true, false)];
        let sets = vec![("the lines through the hole, in two pieces each", set)];
        Shape { name: "an ellipsoid piece with a hole", file: "ellipsoid-hole.stl", sets, tris, between }
    }
}

impl EllipsoidHole {
    /// The piece with its hole moved by `by` off the square's middle, over its border too: then the hole is a bite, of a
    /// side or a corner. No guides. An error, for a person, where that leaves no hole or no one piece.
    ///
    /// The mesh is laid along rays from the hole's middle, each from the hole to the side it leaves the square by. What
    /// bounds a ray changes only at the square's corners and where the circle crosses a side, so there is a ray at each of
    /// those and the others lie evenly between; a shorter ray has fewer nodes. Where the middle is past a side, or so near
    /// one that rays would graze it and leave slivers, they start on that side instead: still within the hole, so each
    /// leaves it once.
    pub fn moved(&self, by: [f64; 2]) -> Result<Vec<[P3; 3]>, &'static str> {
        let (h, r0) = (self.reach, self.hole);
        let clear = by.map(|c| (c.abs() - h).max(0.0));
        if clear[0].hypot(clear[1]) >= r0 {
            return Err("the hole is clear of the piece: move it nearer, or make it larger");
        }
        // where the rays start, within the square and the hole; and that from the hole's middle
        let from = by.map(|c| if c.abs() > h - 0.5 * r0 { h.copysign(c) } else { c });
        let from = if (from[0] - by[0]).hypot(from[1] - by[1]) < 0.9 * r0 { from } else { by.map(|c| c.clamp(-h, h)) };
        let aside = [from[0] - by[0], from[1] - by[1]];
        let step = PI / 4.0 / self.spokes as f64;
        let apart = |a: f64, b: f64| {
            let d = (a - b).abs() % (2.0 * PI);
            d.min(2.0 * PI - d)
        };
        // the rays there must be: to the corners the hole leaves, and to where its circle crosses a side
        let mut wanted: Vec<[f64; 2]> = [[h, h], [-h, h], [-h, -h], [h, -h]].into();
        wanted.retain(|q| (q[0] - by[0]).hypot(q[1] - by[1]) > r0);
        for (d, side) in [(0, h), (0, -h), (1, h), (1, -h)] {
            let off = side - by[d];
            if off.abs() < r0 {
                let half = (r0 * r0 - off * off).sqrt();
                let ends = [by[1 - d] + half, by[1 - d] - half].into_iter().filter(|e| e.abs() <= h);
                wanted.extend(ends.map(|e| if d == 0 { [side, e] } else { [e, side] }));
            }
        }
        let mut angles: Vec<f64> = Vec::new();
        for q in wanted {
            let a = (q[1] - from[1]).atan2(q[0] - from[0]).rem_euclid(2.0 * PI);
            if angles.iter().all(|&b| apart(a, b) > 1e-6) {
                angles.push(a);
            }
        }
        // and, where no other is near, those along x and y
        for a in [0.0, 0.5 * PI, PI, 1.5 * PI] {
            if angles.iter().all(|&b| apart(a, b) > 0.5 * step) {
                angles.push(a);
            }
        }
        angles.sort_unstable_by(f64::total_cmp);

        // how far the ray at `a` leaves the hole, and the side across axis d that it runs to as `s` says
        let leaves = |a: f64| {
            let along = aside[0] * a.cos() + aside[1] * a.sin();
            (along * along + r0 * r0 - aside[0] * aside[0] - aside[1] * aside[1]).max(0.0).sqrt() - along
        };
        let to = |d: usize, s: f64, a: f64| (h - s * from[d]) / (s * [a.cos(), a.sin()][d]).abs();
        // between two neighbouring rays: the rays there, each its angle and its ends; none where nothing is left
        let between = |start: f64, end: f64| -> Vec<(f64, f64, f64)> {
            let middle = 0.5 * (start + end);
            let s = [middle.cos(), middle.sin()].map(f64::signum);
            let out = if to(0, s[0], middle) < to(1, s[1], middle) { 0 } else { 1 };
            let ends = |a: f64| (a, leaves(a), to(out, s[out], a).max(leaves(a)));
            let (_, lo, hi) = ends(middle);
            if hi - lo <= 1e-9 * h {
                return Vec::new();
            }
            let n = ((end - start) / step - 1e-9).ceil().max(1.0) as usize;
            (0..=n).map(|k| ends(start + (end - start) * k as f64 / n as f64)).collect()
        };
        let sectors: Vec<_> = (0..angles.len()).map(|k| between(angles[k], angles.get(k + 1).copied().unwrap_or(angles[0] + 2.0 * PI))).collect();
        let n = sectors.len();
        let starts: Vec<usize> = (0..n).filter(|&k| !sectors[k].is_empty() && sectors[(k + n - 1) % n].is_empty()).collect();
        if sectors.iter().all(Vec::is_empty) {
            return Err("the hole takes the whole piece: make it smaller, or move it off");
        }
        if starts.len() > 1 {
            return Err("the hole cuts the piece apart: make it smaller, or move it");
        }
        // the rays in order, one between two sectors taken once
        let round = starts.is_empty();
        let first = starts.first().copied().unwrap_or(0);
        let mut rays: Vec<(f64, f64, f64)> = Vec::new();
        for k in 0..n {
            rays.extend(sectors[(first + k) % n].iter().skip(usize::from(!rays.is_empty())));
        }
        if round {
            rays.pop();
        }
        let inner = if round { &rays[..] } else { &rays[1..rays.len() - 1] };
        if inner.iter().any(|(_, lo, hi)| hi - lo < 1e-5 * h) {
            return Err("the hole only just touches the piece's side: move it a little");
        }

        let widest = rays.iter().fold(0.0f64, |m, (_, lo, hi)| m.max(hi - lo));
        let cell = if round { h - r0 } else { widest } / self.rings as f64;
        let nodes: Vec<Vec<[f64; 2]>> = rays
            .iter()
            .map(|&(a, lo, hi)| {
                // (where the circle meets a side the ray is a point)
                let m = if hi - lo <= 1e-9 * h { 0 } else { (((hi - lo) / cell - 1e-9).ceil() as usize).clamp(1, self.rings) };
                let r = |k: usize| if m == 0 { lo } else { lo + (hi - lo) * k as f64 / m as f64 };
                (0..=m).map(|k| [from[0] + r(k) * a.cos(), from[1] + r(k) * a.sin()]).collect()
            })
            .collect();
        let mut rng = Rng(self.draw.seed);
        let mut flat: Vec<[[f64; 2]; 3]> = Vec::new();
        for k in 0..if round { nodes.len() } else { nodes.len() - 1 } {
            let (a, b) = (&nodes[k], &nodes[(k + 1) % nodes.len()]);
            let (m, n) = (a.len() - 1, b.len() - 1);
            let (mut i, mut j) = (0, 0);
            while i < m || j < n {
                // outward along the ray whose next node is the nearer, by its share of the ray; either where they are level
                let along = match ((i + 1) * n).cmp(&((j + 1) * m)) {
                    _ if i == m => false,
                    _ if j == n => true,
                    std::cmp::Ordering::Equal => rng.next() < 0.5,
                    order => order.is_lt(),
                };
                if along {
                    flat.push([a[i], a[i + 1], b[j]]);
                    i += 1;
                } else {
                    flat.push([a[i], b[j + 1], b[j]]);
                    j += 1;
                }
            }
        }
        if flat.iter().any(|t| turn(t[0], t[1], t[2]).is_nan() || turn(t[0], t[1], t[2]) <= 0.0) {
            return Err("the hole leaves too thin a sliver of the piece: move it a little");
        }
        Ok(flat.into_iter().map(|t| t.map(|q| ellipsoid(self.half, self.at[0] + q[0], self.at[1] + q[1]))).collect())
    }
}

/// A helicoid's piece: from radius `inner`, `width` out (columns), over `angle` radians (rows), rising `rise` a radian;
/// the rulings are rows, the rails (helices) columns.
#[derive(Clone, Copy, Debug)]
pub struct Helicoid {
    pub inner: f64,
    pub width: f64,
    pub angle: f64,
    pub rise: f64,
    pub columns: usize,
    pub rows: usize,
    pub draw: Draw,
}

impl Default for Helicoid {
    fn default() -> Helicoid {
        Helicoid { inner: 3.0, width: 6.0, angle: 1.5, rise: 3.0, columns: 24, rows: 30, draw: Draw::by(0x0bad_5eed_dead_beef) }
    }
}

impl Helicoid {
    pub fn face(&self) -> Shape {
        let (nx, ny) = (self.columns, self.rows);
        let at = |fi: f64, fj: f64| {
            let (r, th) = (self.inner + self.width * fi / nx as f64, self.angle * fj / ny as f64);
            [r * th.cos(), r * th.sin(), self.rise * th]
        };
        let m = Grid::new([nx, ny], &at, [&[nx / 2], &[ny / 2]], &|_, _| true, self.draw);
        let set = vec![m.row(false, ny / 2, 0, nx), m.column(true, nx / 2, 0, ny)];
        Shape { name: "a helicoid piece", file: "helicoid.stl", sets: vec![("a ruling and a rail", set)], tris: m.tris, between: m.between }
    }
}

/// A loft between two differently curved rails, s over `length` (columns): (s, 0, `wave` sin(s / 3)) and (s, `width` +
/// `bow` sin(s / 4), `curl` (s - length / 2)^2), the rulings straight across (rows from one to the other).
#[derive(Clone, Copy, Debug)]
pub struct Loft {
    pub length: f64,
    pub width: f64,
    pub wave: f64,
    pub bow: f64,
    pub curl: f64,
    pub columns: usize,
    pub rows: usize,
    pub draw: Draw,
}

impl Default for Loft {
    fn default() -> Loft {
        Loft { length: 12.0, width: 8.0, wave: 2.0, bow: 1.2, curl: 0.12, columns: 30, rows: 16, draw: Draw::by(0x5151_7a7a_0f0f_3c3c) }
    }
}

impl Loft {
    pub fn face(&self) -> Shape {
        let (nx, ny) = (self.columns, self.rows);
        let at = |fi: f64, fj: f64| {
            let (s, t) = (self.length * fi / nx as f64, fj / ny as f64);
            let middle = 0.5 * self.length;
            let a = [s, 0.0, self.wave * (s / 3.0).sin()];
            let b = [s, self.width + self.bow * (s / 4.0).sin(), self.curl * (s - middle) * (s - middle)];
            [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
        };
        let m = Grid::new([nx, ny], &at, [&[nx / 2], &[ny / 2]], &|_, _| true, self.draw);
        let set = vec![m.column(false, nx / 2, 0, ny), m.row(true, ny / 2, 0, nx)];
        let sets = vec![("a ruling and the curve midway between the rails", set)];
        Shape { name: "a loft between two rails", file: "loft.stl", sets, tris: m.tris, between: m.between }
    }
}

/// An S-shaped sweep: a cap-shaped profile z = `crown` cos(pi w / `width`), w across it (rows), swept along the path
/// (s, `sway` sin(2 pi s / `length`)), s over `length` (columns), w along the path's normal in the plane: the path's
/// centre line is the middle row, the cross-sections at its bends the columns a quarter and three quarters along.
#[derive(Clone, Copy, Debug)]
pub struct Sweep {
    pub length: f64,
    pub width: f64,
    pub sway: f64,
    pub crown: f64,
    pub columns: usize,
    pub rows: usize,
    pub draw: Draw,
}

impl Default for Sweep {
    fn default() -> Sweep {
        Sweep { length: 40.0, width: 6.0, sway: 4.0, crown: 1.2, columns: 48, rows: 12, draw: Draw::by(0x7777_1111_3333_9999) }
    }
}

impl Sweep {
    /// The path's least radius of curvature, at its bends: half the width must stay under it, or the face folds.
    pub fn least_radius(&self) -> f64 {
        let om = PI / (0.5 * self.length);
        1.0 / (self.sway * om * om)
    }

    pub fn face(&self) -> Shape {
        let (nx, ny) = (self.columns, self.rows);
        let at = |fi: f64, fj: f64| {
            let (s, w) = (self.length * fi / nx as f64, -0.5 * self.width + self.width * fj / ny as f64);
            let om = PI / (0.5 * self.length);
            let (tx, ty) = (1.0, self.sway * om * (om * s).cos());
            let l = (tx * tx + ty * ty).sqrt();
            let (nx, ny) = (-ty / l, tx / l);
            [s + w * nx, self.sway * (om * s).sin() + w * ny, self.crown * (PI * w / self.width).cos()]
        };
        let (a, b) = (nx / 4, 3 * nx / 4);
        let m = Grid::new([nx, ny], &at, [&[a, b], &[ny / 2]], &|_, _| true, self.draw);
        let along = || vec![m.row(true, ny / 2, 0, nx)];
        let mut both = along();
        both.extend([m.column(false, a, 0, ny), m.column(false, b, 0, ny)]);
        let sets = vec![("the path", along()), ("the path and two across at its bends", both)];
        Shape { name: "an S-shaped sweep", file: "s-sweep.stl", sets, tris: m.tris, between: m.between }
    }
}

/// A bump on a flat: z = `height` exp(-d^2 / `spread`^2), d the distance from `at`, over a square of side `size` about
/// the origin.
#[derive(Clone, Copy, Debug)]
pub struct Bump {
    pub size: f64,
    pub height: f64,
    pub spread: f64,
    pub at: [f64; 2],
    pub cells: usize,
    pub draw: Draw,
}

impl Default for Bump {
    fn default() -> Bump {
        Bump { size: 12.0, height: 1.2, spread: 2.0, at: [1.2, -0.4], cells: 30, draw: Draw::by(0x0123_4567_89ab_cdef) }
    }
}

impl Bump {
    pub fn face(&self) -> Shape {
        let (n, [cx, cy]) = (self.cells, self.at);
        let half = 0.5 * self.size;
        let at = |fi: f64, fj: f64| {
            let (x, y) = (-half + self.size * fi / n as f64, -half + self.size * fj / n as f64);
            [x, y, self.height * (-((x - cx) * (x - cx) + (y - cy) * (y - cy)) / (self.spread * self.spread)).exp()]
        };
        // the column and the row nearest its top
        let [i, j] = self.at.map(|c| (((c + half) * n as f64 / self.size).round().max(0.0) as usize).min(n));
        let m = Grid::new([n, n], &at, [&[i], &[j]], &|_, _| true, self.draw);
        // the lines marked breaks too: a wrong mark (the bump is smooth), to see what it costs
        let set = || vec![m.row(true, j, 0, n), m.column(false, i, 0, n)];
        let sets = vec![("both ways through the bump's top", set()), ("both ways, wrongly marked as breaks", breaks(set()))];
        Shape { name: "a bump on a flat", file: "bump.stl", sets, tris: m.tris, between: m.between }
    }
}

/// A long narrow strip: along an arc of `radius` over `angle` radians (columns), `width` across (rows), waving by
/// `wave` along its length and curved a little across, by `crown` times the square of the distance from its centre line.
#[derive(Clone, Copy, Debug)]
pub struct LongStrip {
    pub radius: f64,
    pub angle: f64,
    pub width: f64,
    pub wave: f64,
    pub crown: f64,
    pub columns: usize,
    pub rows: usize,
    pub draw: Draw,
}

impl Default for LongStrip {
    fn default() -> LongStrip {
        LongStrip { radius: 40.0, angle: 1.4, width: 5.0, wave: 0.8, crown: 0.1, columns: 90, rows: 8, draw: Draw::by(0x4242_4242_1717_1717) }
    }
}

impl LongStrip {
    pub fn face(&self) -> Shape {
        let (nx, ny) = (self.columns, self.rows);
        let at = |fi: f64, fj: f64| {
            let (a, w) = (self.angle * fi / nx as f64, -0.5 * self.width + self.width * fj / ny as f64);
            let r = self.radius + w;
            [r * a.cos(), r * a.sin(), self.wave * (self.radius * a / 6.0).sin() + self.crown * w * w]
        };
        let m = Grid::new([nx, ny], &at, [&[nx / 2], &[ny / 2]], &|_, _| true, self.draw);
        let along = || vec![m.row(true, ny / 2, 0, nx)];
        let mut both = along();
        both.push(m.column(false, nx / 2, 0, ny));
        let sets = vec![("its centre line", along()), ("its centre line and one across", both)];
        Shape { name: "a long narrow strip", file: "strip.stl", sets, tris: m.tris, between: m.between }
    }
}

/// A three-sided face: the triangle (0, 0), (12, 0), (4, 10), `size` times as large, subdivided in `cells`, on a
/// sphere's cap of `radius`; the guides lines parallel to two of its sides (chains of the subdivision's edges).
#[derive(Clone, Copy, Debug)]
pub struct ThreeSided {
    pub radius: f64,
    pub size: f64,
    pub cells: usize,
}

impl Default for ThreeSided {
    fn default() -> ThreeSided {
        ThreeSided { radius: 15.0, size: 1.0, cells: 24 }
    }
}

impl ThreeSided {
    pub fn face(&self) -> Shape {
        let (r, n, c) = (self.radius, self.cells, [5.0, 3.0].map(|x| self.size * x));
        let cap = |x: f64, y: f64| [x, y, (r * r - (x - c[0]) * (x - c[0]) - (y - c[1]) * (y - c[1])).max(0.0).sqrt() - (r - 1.5)];
        let p = [[0.0, 0.0], [12.0, 0.0], [4.0, 10.0]].map(|q: [f64; 2]| q.map(|x| self.size * x));
        let mut tris = Vec::new();
        let mut between = Vec::new();
        subdivided(p, n, &cap, &mut tris, &mut between);
        let lift = |q: [f64; 2]| cap(q[0], q[1]);
        let (a, b) = (n / 2, n / 3);
        let u = Line { u: true, points: (0..=n - a).map(|i| lift(bary(p, n, i, a))).collect(), jump: false };
        let v = Line { u: false, points: (0..=n - b).map(|j| lift(bary(p, n, b, j))).collect(), jump: false };
        let sets = vec![("a line parallel to each of two sides", vec![u, v])];
        Shape { name: "a three-sided face", file: "three-sided.stl", sets, tris, between }
    }
}

/// Every face, with its guide sets.
pub fn all() -> Vec<Shape> {
    vec![
        Blend::default().face(),
        Shape { name: "a blend cut skew", file: "blend-skew.stl", ..Blend { skew: 0.5, ..Blend::default() }.face() },
        TorusL::default().face(),
        EllipsoidSix::default().face(),
        EllipsoidHole::default().face(),
        Helicoid::default().face(),
        Loft::default().face(),
        Sweep::default().face(),
        Bump::default().face(),
        LongStrip::default().face(),
        ThreeSided::default().face(),
    ]
}

/// The face's outer border (the longest of its loops) split at its corners, where it turns by 30 degrees or more within
/// the face: its sides, each a chain of vertices from one corner to the next the way the facets turn, the first from the
/// corner nearest `start`.
fn sides(tris: &[[P3; 3]], start: P3) -> Vec<Vec<P3>> {
    let key = |p: P3| p.map(f64::to_bits);
    let sub = |a: P3, b: P3| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: P3, b: P3| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let dist = |a: P3, b: P3| dot(sub(a, b), sub(a, b)).sqrt();
    let mut edges = std::collections::BTreeSet::new();
    let mut angle = std::collections::BTreeMap::new();
    for t in tris {
        for k in 0..3 {
            let (p, q, r) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
            edges.insert((key(p), key(q)));
            *angle.entry(key(p)).or_insert(0.0) += (dot(sub(q, p), sub(r, p)) / (dist(p, q) * dist(p, r))).clamp(-1.0, 1.0).acos();
        }
    }
    let border: Vec<(P3, P3)> =
        tris.iter().flat_map(|t| (0..3).map(|k| (t[k], t[(k + 1) % 3]))).filter(|&(p, q)| !edges.contains(&(key(q), key(p)))).collect();
    let next: std::collections::BTreeMap<_, _> = border.iter().map(|&(p, q)| (key(p), q)).collect();
    let mut seen = std::collections::BTreeSet::new();
    let mut outer: (f64, Vec<P3>) = (0.0, Vec::new());
    for &(p, _) in &border {
        let (mut at, mut long, mut around) = (p, 0.0, Vec::new());
        while seen.insert(key(at)) {
            around.push(at);
            let to = next[&key(at)];
            long += dist(at, to);
            at = to;
        }
        if long > outer.0 {
            outer = (long, around);
        }
    }
    let around = outer.1;
    let n = around.len();
    let corner = |i: &usize| PI - angle[&key(around[*i])] >= PI / 6.0;
    let mut corners: Vec<usize> = (0..n).filter(corner).collect();
    let first = (0..corners.len()).min_by(|&a, &b| dist(around[corners[a]], start).total_cmp(&dist(around[corners[b]], start))).unwrap_or(0);
    corners.rotate_left(first);
    let c = corners.len();
    (0..c)
        .map(|k| {
            let (a, b) = (corners[k], corners[(k + 1) % c]);
            (0..=(b + n - a) % n).map(|d| around[(a + d) % n]).collect()
        })
        .collect()
}

/// A four-sided freeform face: over the quadrilateral of `corners` (counter-clockwise from above), its first side
/// bulging by `bulge` in an arc, the surface z = `wave` sin(x / 4) cos(y / 5) + 0.02 x y.
#[derive(Clone, Copy, Debug)]
pub struct Quad {
    pub corners: [[f64; 2]; 4],
    pub bulge: f64,
    pub wave: f64,
    pub columns: usize,
    pub rows: usize,
    pub draw: Draw,
}

impl Default for Quad {
    fn default() -> Quad {
        let corners = [[0.0, 0.0], [13.0, 1.0], [12.0, 9.0], [1.0, 8.0]];
        Quad { corners, bulge: 0.0, wave: 1.5, columns: 26, rows: 18, draw: Draw::by(0x6a09_e667_f3bc_c908) }
    }
}

impl Quad {
    fn at(&self, fi: f64, fj: f64) -> P3 {
        let (s, t, c) = (fi / self.columns as f64, fj / self.rows as f64, self.corners);
        let p = [0, 1].map(|k| (1.0 - t) * ((1.0 - s) * c[0][k] + s * c[1][k]) + t * ((1.0 - s) * c[3][k] + s * c[2][k]));
        let (x, y) = (p[0], p[1] - self.bulge * 4.0 * s * (1.0 - s) * (1.0 - t));
        [x, y, self.wave * (x / 4.0).sin() * (y / 5.0).cos() + 0.02 * x * y]
    }

    fn grid(&self) -> Grid {
        let (nx, ny) = (self.columns, self.rows);
        Grid::new([nx, ny], &|fi, fj| self.at(fi, fj), [&[nx / 2], &[ny / 2]], &|_, _| true, self.draw)
    }

    /// Its facets alone: the guides are its walls ([`walled`]).
    pub fn tris(&self) -> Vec<[P3; 3]> {
        self.grid().tris
    }
}

/// Faces whose walls are marked (guides along the border): four-sided freeform faces, one with its sides about as long
/// as those across from them, one skew (each side longer or shorter than the one across), one with a side bulging in an
/// arc; and faces of [`all`] with their walls marked: three-sided, with a hole, and four-sided ones. Sides alternate
/// U and V from the first.
pub fn walled() -> Vec<Shape> {
    let mut out = Vec::new();
    let line = |u: bool, points: &[P3]| Line { u, points: points.to_vec(), jump: false };
    // the walls of the sides `of`, U for the even ones
    let walls = |s: &[Vec<P3>], of: &[usize]| of.iter().map(|&k| line(k % 2 == 0, &s[k])).collect::<Vec<Line>>();
    let quads = [
        ("a four-sided face", "quad.stl", [[0.0, 0.0], [13.0, 1.0], [12.0, 9.0], [1.0, 8.0]], 0.0),
        ("a skew four-sided face", "quad-skew.stl", [[0.0, 0.0], [14.0, 1.0], [9.0, 9.0], [2.0, 5.0]], 0.0),
        ("a four-sided face with a curved side", "quad-curved.stl", [[0.0, 0.0], [13.0, 0.0], [12.0, 9.0], [1.0, 8.0]], 3.0),
    ];
    for (q, (name, file, c, bulge)) in quads.into_iter().enumerate() {
        let quad = Quad { corners: c, bulge, draw: Draw::by(0x6a09_e667_f3bc_c908 + q as u64), ..Quad::default() };
        let m = quad.grid();
        let s = sides(&m.tris, quad.at(0.0, 0.0));
        let mut crossed = walls(&s, &[0, 1, 2, 3]);
        crossed.extend([m.row(true, 9, 0, 26), m.column(false, 13, 0, 18)]);
        let mut sets = vec![("all four walls", walls(&s, &[0, 1, 2, 3])), ("all four walls and the middle lines", crossed)];
        if file == "quad-skew.stl" {
            sets.push(("one wall", walls(&s, &[0])));
            sets.push(("two adjacent walls", walls(&s, &[0, 1])));
            sets.push(("two opposite walls", walls(&s, &[0, 2])));
            sets.push(("three walls", walls(&s, &[0, 1, 2])));
            sets.push(("one wall and the middle line across it", vec![line(true, &s[0]), m.column(false, 13, 0, 18)]));
        }
        if file == "quad-curved.stl" {
            sets.push(("its curved wall", walls(&s, &[0])));
        }
        out.push(Shape { name, file, sets, tris: m.tris, between: m.between });
    }
    for shape in all() {
        let mut sets = Vec::new();
        match shape.file {
            "three-sided.stl" => {
                let s = sides(&shape.tris, [0.0, 0.0, 0.0]);
                sets.push(("two of its walls", walls(&s, &[0, 1])));
                sets.push(("all three walls", walls(&s, &[0, 1, 2])));
            }
            "ellipsoid-hole.stl" => {
                let s = sides(&shape.tris, [-5.0, -5.5, 0.0]);
                sets.push(("all four walls", walls(&s, &[0, 1, 2, 3])));
                let mut both = walls(&s, &[0, 1, 2, 3]);
                both.extend(shape.sets.into_iter().flat_map(|(_, l)| l));
                sets.push(("all four walls and the lines through the hole", both));
            }
            "blend-skew.stl" | "helicoid.stl" | "loft.stl" | "strip.stl" => {
                let s = sides(&shape.tris, shape.tris[0][0]);
                sets.push(("all four walls", walls(&s, &[0, 1, 2, 3])));
            }
            _ => continue,
        }
        out.push(Shape { sets, ..shape });
    }
    out
}

/// A bent strip whose inner edges say nothing of the way it bends: `angle` degrees of a cylinder of `radius` about y,
/// `width` wide, its top arc in `steps` even steps, its bottom arc's inner vertices `bottom` of a step along from the
/// top's (0 to under 1), and one row of vertices midway between the arcs, `middle` steps along (over 0, at most half
/// of them all): the first that far from one end, the last no nearer the other. Each row's k-th vertex is joined to the
/// next row's k-th, so the inner edges lean by the offsets. Its ends are square to the arcs whatever these are, one edge
/// each.
#[derive(Clone, Copy, Debug)]
pub struct Strip {
    pub radius: f64,
    pub angle: f64,
    pub width: f64,
    pub steps: usize,
    pub middle: f64,
    pub bottom: f64,
}

impl Default for Strip {
    fn default() -> Strip {
        Strip { radius: 20.0, angle: 30.0, width: 8.0, steps: 12, middle: 1.5, bottom: 0.0 }
    }
}

/// [`Strip`] at these offsets.
pub fn staggered(name: &'static str, file: &'static str, middle: f64, bottom: f64) -> Shape {
    Shape { name, file, ..Strip { middle, bottom, ..Strip::default() }.face() }
}

impl Strip {
    pub fn face(&self) -> Shape {
        let Strip { radius, angle, width, steps, middle, bottom } = *self;
        let (end, half) = (steps as f64, 0.5 * width);
        let at = |k: f64, y: f64| {
            let a = (angle * k / end - 0.5 * angle).to_radians();
            [radius * a.sin(), y, radius * a.cos()]
        };
        // a row's vertices: their places in steps, and each one's number in the row (the corners' the arc's first and last)
        let arc = |off: f64| -> Vec<(f64, usize)> {
            let inner = (usize::from(off <= 0.0)..steps).map(|k| (k as f64 + off, k));
            std::iter::once((0.0, 0)).chain(inner).chain([(end, steps)]).collect()
        };
        let row: Vec<(f64, usize)> = (0..steps).map(|k| (k as f64 + middle, k)).filter(|p| p.0 <= end - middle).collect();
        let mut cells: Vec<[[f64; 2]; 3]> = Vec::new();
        for (y, up, side) in [(0.0, false, arc(bottom)), (width, true, arc(0.0))] {
            let mut put = |c: [[f64; 2]; 3]| cells.push(if up { [c[0], c[2], c[1]] } else { c });
            let (mut i, mut j) = (0, 0);
            loop {
                let (p, q) = ([side[i].0, y], [row[j].0, half]);
                match (side.get(i + 1), row.get(j + 1)) {
                    (Some(n), m) if m.is_none_or(|m| n.1 <= m.1) => {
                        put([p, [n.0, y], q]);
                        i += 1;
                    }
                    (_, Some(m)) => {
                        put([p, [m.0, half], q]);
                        j += 1;
                    }
                    _ => break,
                }
            }
        }
        let (first, last) = ([row[0].0, half], [row[row.len() - 1].0, half]);
        cells.extend([[[0.0, 0.0], first, [0.0, width]], [[end, 0.0], [end, width], last]]);
        let along = |r: &[(f64, usize)], y: f64| Line { u: true, points: r.iter().map(|p| at(p.0, y)).collect(), jump: false };
        let across = |k: f64| Line { u: false, points: vec![at(k, 0.0), at(k, width)], jump: false };
        let arcs = || [along(&arc(bottom), 0.0), along(&arc(0.0), width)];
        let [low, high] = arcs();
        Shape {
            name: "a bent strip",
            file: "bent-strip.stl",
            sets: vec![
                ("its ends along V", vec![across(0.0), across(end)]),
                ("its arcs along U", arcs().into()),
                ("its whole border", vec![low, across(end), high, across(0.0)]),
                ("its middle row along U", vec![along(&row, half)]),
            ],
            between: cells.iter().map(|c| at((c[0][0] + c[1][0] + c[2][0]) / 3.0, (c[0][1] + c[1][1] + c[2][1]) / 3.0)).collect(),
            tris: cells.iter().map(|c| c.map(|q| at(q[0], q[1]))).collect(),
        }
    }
}

/// A facet split where the side from `a` to `b` is, at the vertex `at` on it: every facet with that side.
fn split(facets: &mut Vec<[usize; 3]>, a: usize, b: usize, at: usize) {
    for k in 0..facets.len() {
        let f = facets[k];
        let Some(i) = (0..3).find(|&i| (f[i], f[(i + 1) % 3]) == (a, b) || (f[i], f[(i + 1) % 3]) == (b, a)) else { continue };
        let (p, q, r) = (f[i], f[(i + 1) % 3], f[(i + 2) % 3]);
        facets[k] = [p, at, r];
        facets.push([at, q, r]);
    }
}

/// Twice the area, signed, of the triangle p, q, r in the plane.
fn turn(p: [f64; 2], q: [f64; 2], r: [f64; 2]) -> f64 {
    (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
}

/// The outlines cut out of a strip by [`pierced`], seen from above (x along the bend, y across it): a "+", its bars 3.2
/// long and 1 wide, and a "<", its bars 1 wide along the bend. Off the strip's middle line, so that none of their
/// corners lies on a side of a facet.
pub fn plus_and_less() -> [Vec<[f64; 2]>; 2] {
    let plus = [[-1.6, -0.5], [-0.5, -0.5], [-0.5, -1.6], [0.5, -1.6], [0.5, -0.5], [1.6, -0.5]];
    let plus = plus.into_iter().chain(plus.map(|p| [-p[0], -p[1]])).map(|p| [p[0] - 2.13, p[1] + 4.07]).collect();
    let less = [[0.0, 0.0], [2.2, -2.2], [3.2, -2.2], [1.0, 0.0], [3.2, 2.2], [2.2, 2.2]];
    [plus, less.map(|p| [p[0] + 0.91, p[1] + 4.07]).into()]
}

/// The most sides of facets one side of an outline crosses.
const CROSSINGS: usize = 10_000;

/// The strip `shape` ([`Strip`], of `radius`) with the outlines `holes` cut through it straight down: its facets split along them,
/// those within left out, the points added on the cylinder as a CAD file has them. Its middle row, which the holes break,
/// is no guide any more.
pub fn pierced(shape: Shape, radius: f64, name: &'static str, file: &'static str, holes: &[Vec<[f64; 2]>]) -> Shape {
    let lift = |p: [f64; 2]| [p[0], p[1], (radius * radius - p[0] * p[0]).max(0.0).sqrt()];
    let mut points: Vec<[f64; 2]> = Vec::new();
    let mut lifted: Vec<P3> = Vec::new();
    let mut facets: Vec<[usize; 3]> = Vec::new();
    for t in &shape.tris {
        facets.push(t.map(|c| {
            lifted.iter().position(|q| *q == c).unwrap_or_else(|| {
                points.push([c[0], c[1]]);
                lifted.push(c);
                points.len() - 1
            })
        }));
    }
    for hole in holes {
        // its corners, each in the facet it lies in
        let first = points.len();
        for &c in hole {
            let at = points.len();
            let within =
                |f: &[usize; 3]| (0..3).all(|k| turn(points[f[k]], points[f[(k + 1) % 3]], c) * turn(points[f[0]], points[f[1]], points[f[2]]) > 0.0);
            // (one off the strip, of an outline over its border, is no facet's corner)
            if let Some(k) = facets.iter().position(within) {
                let [a, b, d] = facets[k];
                facets[k] = [a, b, at];
                facets.extend([[b, d, at], [d, a, at]]);
            }
            points.push(c);
        }
        // its sides: every facet's side one crosses split there, and what is left between the crossings are sides
        for k in 0..hole.len() {
            let (a, b) = (first + k, first + (k + 1) % hole.len());
            // (each crossing splits a side once: the bound is for numbers too coarse to tell)
            for _ in 0..CROSSINGS {
                let crossed = facets.iter().flat_map(|f| [(f[0], f[1]), (f[1], f[2]), (f[2], f[0])]).find_map(|(p, q)| {
                    if [p, q].iter().any(|v| [a, b].contains(v)) {
                        return None;
                    }
                    let (sp, sq) = (turn(points[a], points[b], points[p]), turn(points[a], points[b], points[q]));
                    let (sa, sb) = (turn(points[p], points[q], points[a]), turn(points[p], points[q], points[b]));
                    let near = 1e-9;
                    let crosses = sp.abs() > near && sq.abs() > near && (sp > 0.0) != (sq > 0.0) && (sa > 0.0) != (sb > 0.0);
                    let f = sp / (sp - sq);
                    crosses.then(|| (p, q, [0, 1].map(|k| points[p][k] + f * (points[q][k] - points[p][k]))))
                });
                let Some((p, q, at)) = crossed else { break };
                points.push(at);
                split(&mut facets, p, q, points.len() - 1);
            }
        }
        // (a point is within where a ray along x leaves the outline an odd number of times)
        let inside = |c: [f64; 2]| {
            let sides = (0..hole.len()).map(|k| (hole[k], hole[(k + 1) % hole.len()]));
            sides.filter(|(p, q)| (p[1] > c[1]) != (q[1] > c[1]) && c[0] < p[0] + (c[1] - p[1]) / (q[1] - p[1]) * (q[0] - p[0])).count() % 2 == 1
        };
        facets.retain(|f| !inside([0, 1].map(|k| (points[f[0]][k] + points[f[1]][k] + points[f[2]][k]) / 3.0)));
    }
    // the strip's own vertices as they were
    lifted.extend(points[lifted.len()..].iter().map(|&p| lift(p)));
    Shape {
        name,
        file,
        tris: facets.iter().map(|f| f.map(|v| lifted[v])).collect(),
        between: facets.iter().map(|f| lift([0, 1].map(|k| (points[f[0]][k] + points[f[1]][k] + points[f[2]][k]) / 3.0))).collect(),
        sets: shape.sets.into_iter().filter(|s| !s.0.contains("middle")).collect(),
    }
}

/// The strips of [`strips`], each with a "+" and a "<" cut through it.
pub fn strips_cut() -> Vec<Shape> {
    let files = [
        "strip-m1.5-b0-cut.stl",
        "strip-m0.5-b0-cut.stl",
        "strip-m3-b0-cut.stl",
        "strip-m1-b0.5-cut.stl",
        "strip-m1.5-b0.75-cut.stl",
        "strip-m2.5-b0.25-cut.stl",
        "strip-m4-b0.5-cut.stl",
    ];
    strips()
        .into_iter()
        .zip(files)
        .map(|(s, file)| pierced(s, 20.0, "a bent strip with a + and a < cut through it", file, &plus_and_less()))
        .collect()
}

/// The hole of [`strips_bitten`]: its radius, and its sides, none of whose corners lies on the arc.
pub const BITE: (f64, usize) = (2.0, 24);

/// A round hole of radius `r` in `n` sides centred on the middle of the top arc of a strip `width` wide.
pub fn bite(r: f64, n: usize, width: f64) -> Vec<[f64; 2]> {
    let half = PI / n as f64;
    (0..n).map(|k| half * (2 * k + 1) as f64).map(|a| [r * a.cos(), width + r * a.sin()]).collect()
}

/// The strips of [`strips`], each with a round hole ([`BITE`]) centred on the middle of its top arc: half of it bites into
/// the strip, and the arc is two pieces, one each side of it.
pub fn strips_bitten() -> Vec<Shape> {
    let files = [
        "strip-m1.5-b0-bite-cut.stl",
        "strip-m0.5-b0-bite-cut.stl",
        "strip-m3-b0-bite-cut.stl",
        "strip-m1-b0.5-bite-cut.stl",
        "strip-m1.5-b0.75-bite-cut.stl",
        "strip-m2.5-b0.25-bite-cut.stl",
        "strip-m4-b0.5-bite-cut.stl",
    ];
    let (r, n) = BITE;
    let half = PI / n as f64;
    let hole = bite(r, n, 8.0);
    // the hole's sides across the arc run straight along y, this far each side of its middle
    let x = r * half.cos();
    let bitten = |(s, file): (Shape, &'static str)| {
        let [low, high]: [Line; 2] =
            s.sets[1].1.iter().map(|l| Line { points: l.points.clone(), ..*l }).collect::<Vec<_>>().try_into().ok().expect("two arcs");
        let ends = || s.sets[0].1.iter().map(|l| Line { points: l.points.clone(), ..*l });
        let end = |x: f64| [x, 8.0, (400.0 - x * x).sqrt()];
        let piece = |points: Vec<P3>| Line { u: true, points, jump: false };
        let pieces = || {
            let left = high.points.iter().copied().filter(|p| p[0] < -x).chain([end(-x)]).collect();
            let right = std::iter::once(end(x)).chain(high.points.iter().copied().filter(|p| p[0] > x)).collect();
            [piece(left), piece(right)]
        };
        let whole = || piece(low.points.clone());
        let sets = vec![
            ("its ends along V", ends().collect()),
            ("its whole arc along U", vec![whole()]),
            ("its bitten arc's two pieces along U", pieces().into()),
            ("its arcs along U", std::iter::once(whole()).chain(pieces()).collect()),
            ("its border but the bite", ends().chain([whole()]).chain(pieces()).collect()),
        ];
        Shape { sets, ..pierced(s, 20.0, "a bent strip with a round hole over the middle of an arc", file, std::slice::from_ref(&hole)) }
    };
    strips().into_iter().zip(files).map(bitten).collect()
}

/// [`staggered`] at a few offsets, for the page: the middle row's alone, half a step to three; the bottom arc's alone;
/// and both.
pub fn strips() -> Vec<Shape> {
    vec![
        staggered("a bent strip, middle row 1.5 steps along", "strip-m1.5-b0.stl", 1.5, 0.0),
        staggered("a bent strip, middle row 0.5 steps along", "strip-m0.5-b0.stl", 0.5, 0.0),
        staggered("a bent strip, middle row 3 steps along", "strip-m3-b0.stl", 3.0, 0.0),
        staggered("a bent strip, bottom arc half a step along, middle row 1", "strip-m1-b0.5.stl", 1.0, 0.5),
        staggered("a bent strip, bottom arc 0.75 steps along, middle row 1.5", "strip-m1.5-b0.75.stl", 1.5, 0.75),
        staggered("a bent strip, bottom arc 0.25 steps along, middle row 2.5", "strip-m2.5-b0.25.stl", 2.5, 0.25),
        staggered("a bent strip, bottom arc half a step along, middle row 4", "strip-m4-b0.5.stl", 4.0, 0.5),
    ]
}

/// The six-sided piece of [`all`], every other of its sides marked a U wall: one more than a face has.
pub fn six_walls() -> Shape {
    let shape = all().into_iter().find(|s| s.file == "ellipsoid-six.stl").expect("the six-sided piece");
    let s = sides(&shape.tris, [0.0; 3]);
    let set = [0, 2, 4].iter().filter_map(|&k| s.get(k)).map(|p| Line { u: true, points: p.clone(), jump: false }).collect();
    Shape { sets: vec![("every other wall along U", set)], ..shape }
}

/// A narrow strip bent by 18 degrees as a mesher left it, taken off a mesh whole (no true surface known, so no points
/// between its vertices): two sides half a millimetre apart and one row between them, staggered against both by half a
/// step and stopping short of the ends, so no edge between the ends runs straight across. The guide sets: its two
/// ends, its two sides, and all four.
pub fn meshed() -> Shape {
    const AT: [[f32; 3]; 24] = [
        [128.18358, 116.50044, 24.263338],
        [128.1812, 117.000435, 24.263338],
        [128.36952, 116.75179, 23.928318],
        [128.40813, 117.002205, 23.859318],
        [128.56935, 116.75427, 23.608065],
        [128.65337, 117.00566, 23.476473],
        [128.7813, 116.75804, 23.300945],
        [128.91599, 117.011116, 23.1119],
        [129.00484, 116.76329, 23.00533],
        [129.19499, 117.01889, 22.762697],
        [129.34198, 116.77364, 22.601133],
        [129.48947, 117.0293, 22.425957],
        [129.69995, 116.78787, 22.212234],
        [129.79843, 117.04264, 22.09878],
        [130.0772, 116.80647, 21.833921],
        [130.45598, 117.07945, 21.46149],
        [130.14882, 116.560036, 21.77826],
        [130.4883, 116.58049, 21.46149],
        [129.82208, 116.543205, 22.09878],
        [129.50906, 116.52968, 22.425957],
        [129.21072, 116.519135, 22.762697],
        [128.92804, 116.51126, 23.1119],
        [128.66197, 116.50574, 23.476473],
        [128.41348, 116.502235, 23.859318],
    ];
    const TRIS: [[usize; 3]; 29] = [
        [0, 1, 2],
        [2, 1, 3],
        [2, 3, 4],
        [4, 3, 5],
        [4, 5, 6],
        [6, 5, 7],
        [6, 7, 8],
        [8, 7, 9],
        [8, 9, 10],
        [10, 9, 11],
        [10, 11, 12],
        [12, 11, 13],
        [12, 13, 14],
        [14, 13, 15],
        [14, 15, 16],
        [16, 15, 17],
        [16, 18, 14],
        [14, 18, 12],
        [18, 19, 12],
        [12, 19, 10],
        [19, 20, 10],
        [10, 20, 8],
        [20, 21, 8],
        [8, 21, 6],
        [21, 22, 6],
        [6, 22, 4],
        [22, 23, 4],
        [4, 23, 2],
        [23, 0, 2],
    ];
    let p = |k: usize| AT[k].map(f64::from);
    let line = |u: bool, at: &[usize]| Line { u, points: at.iter().map(|&k| p(k)).collect(), jump: false };
    let ends = || vec![line(false, &[0, 1]), line(false, &[17, 15])];
    let sides = || vec![line(true, &[1, 3, 5, 7, 9, 11, 13, 15]), line(true, &[0, 23, 22, 21, 20, 19, 18, 16, 17])];
    Shape {
        name: "a narrow bent strip as a mesher left it",
        file: "strip-meshed.stl",
        tris: TRIS.iter().map(|t| t.map(p)).collect(),
        between: Vec::new(),
        sets: vec![("its ends along V", ends()), ("its sides along U", sides()), ("its whole border", ends().into_iter().chain(sides()).collect())],
    }
}

/// The face as a plate cut out straight down (along z), `below` giving the bottom's point under each of the top's: its
/// facets and the bottom's, turned over, and two facets a border edge for the sides, every one of them upright.
pub fn cut_out(tris: &[[P3; 3]], below: impl Fn(P3) -> P3) -> Vec<[P3; 3]> {
    let bits = |p: P3| p.map(f64::to_bits);
    let edges: HashMap<_, _> =
        tris.iter().flat_map(|t| [0, 1, 2].map(|k| (t[k], t[(k + 1) % 3]))).map(|(a, b)| ((bits(a), bits(b)), (a, b))).collect();
    let mut out: Vec<[P3; 3]> = tris.iter().flat_map(|t| [*t, [below(t[0]), below(t[2]), below(t[1])]]).collect();
    let mut border: Vec<_> = edges.iter().filter(|((a, b), _)| !edges.contains_key(&(*b, *a))).collect();
    border.sort_unstable_by_key(|e| *e.0);
    for (_, &(a, b)) in border {
        out.extend([[b, a, below(a)], [b, below(a), below(b)]]);
    }
    out
}

/// The face's facets made a closed plate `thick` through: its vertices welded, each moved inward along its normal (the facets' normals
/// summed, weighted by area) for the bottom, the bottom's facets turned over, two facets a border edge for the sides;
/// all turned over if the plate's volume comes out negative (the face's facets turned inward).
/// None where the face bends too tightly for it: over a hundredth of the bottom would be turned over.
pub fn plate(tris: &[[P3; 3]], thick: f64) -> Option<Vec<[P3; 3]>> {
    let key = |p: P3| p.map(|x| (x * 1e9).round() as i64);
    let mut ids: HashMap<[i64; 3], usize> = HashMap::new();
    let mut points: Vec<P3> = Vec::new();
    let faces: Vec<[usize; 3]> = tris
        .iter()
        .map(|t| {
            t.map(|p| {
                *ids.entry(key(p)).or_insert_with(|| {
                    points.push(p);
                    points.len() - 1
                })
            })
        })
        .collect();
    let mut normal = vec![[0.0; 3]; points.len()];
    for f in &faces {
        let n = cross(sub(points[f[1]], points[f[0]]), sub(points[f[2]], points[f[0]]));
        for &v in f {
            normal[v] = [normal[v][0] + n[0], normal[v][1] + n[1], normal[v][2] + n[2]];
        }
    }
    let below: Vec<P3> = points
        .iter()
        .zip(&normal)
        .map(|(p, n)| {
            let l = dot(*n, *n).sqrt();
            [p[0] - thick * n[0] / l, p[1] - thick * n[1] / l, p[2] - thick * n[2] / l]
        })
        .collect();
    let (mut turned, mut whole) = (0.0, 0.0);
    for f in &faces {
        let facing = |p: &[P3]| cross(sub(p[f[1]], p[f[0]]), sub(p[f[2]], p[f[0]]));
        let (up, down) = (facing(&points), facing(&below));
        let area = dot(down, down).sqrt();
        whole += area;
        turned += if dot(up, down) > 0.0 { 0.0 } else { area };
    }
    // (a sliver among the face's facets may turn over where the face itself does not bend so tightly)
    if turned.is_nan() || turned > 0.01 * whole {
        return None;
    }
    let mut edges: HashMap<(usize, usize), usize> = HashMap::new();
    for f in &faces {
        for k in 0..3 {
            *edges.entry((f[k], f[(k + 1) % 3])).or_insert(0) += 1;
        }
    }
    let mut out = Vec::with_capacity(2 * faces.len() + 2 * edges.len());
    for f in &faces {
        out.push(f.map(|v| points[v]));
        out.push([below[f[0]], below[f[2]], below[f[1]]]);
    }
    let mut border: Vec<(usize, usize)> = edges.keys().filter(|&&(a, b)| !edges.contains_key(&(b, a))).copied().collect();
    border.sort_unstable();
    for (a, b) in border {
        out.push([points[b], points[a], below[a]]);
        out.push([points[b], below[a], below[b]]);
    }
    let volume: f64 = out.iter().map(|t| dot(t[0], cross(t[1], t[2]))).sum();
    if volume < 0.0 {
        for t in &mut out {
            t.swap(1, 2);
        }
    }
    Some(out)
}
