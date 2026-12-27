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
//! Only `std`, and neither `super::` nor `crate::`: the core's tests include it as a module, and the root crate's
//! example `patch_shapes` includes it by path, to write each face as the top of a solid for the page.

use std::f64::consts::PI;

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

/// A structured mesh of n[0] x n[1] cells: node (i, j) at `at(fi, fj)`, (fi, fj) its index point jittered by up to
/// JITTER of a cell each way, except along the columns `fixed[0]`, the rows `fixed[1]` and the border (where it moves
/// along the line only), each cell kept where `keep(i, j)` says and split along a random diagonal. Its facets, and its
/// nodes (node (i, j) at i x (n[1] + 1) + j).
struct Grid {
    n: [usize; 2],
    tris: Vec<[P3; 3]>,
    between: Vec<P3>,
    nodes: Vec<P3>,
}

impl Grid {
    fn new(n: [usize; 2], at: &dyn Fn(f64, f64) -> P3, fixed: [&[usize]; 2], keep: &dyn Fn(usize, usize) -> bool, seed: u64) -> Grid {
        let mut rng = Rng(seed);
        let mut nodes = Vec::with_capacity((n[0] + 1) * (n[1] + 1));
        let mut index = Vec::with_capacity((n[0] + 1) * (n[1] + 1));
        for i in 0..=n[0] {
            for j in 0..=n[1] {
                let (a, b) = (rng.next(), rng.next());
                let di = if i == 0 || i == n[0] || fixed[0].contains(&i) { 0.0 } else { JITTER * (2.0 * a - 1.0) };
                let dj = if j == 0 || j == n[1] || fixed[1].contains(&j) { 0.0 } else { JITTER * (2.0 * b - 1.0) };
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

/// The blend's cross-section at arc length s: a flat of length FLAT, a quarter of a circle of radius FILLET tangent to
/// it, then another flat of length FLAT tangent to that: (x, z). Its curvature jumps at s = FLAT and at the arc's end.
const FLAT: f64 = 6.0;
const FILLET: f64 = 4.0;
fn blend_section(s: f64) -> (f64, f64) {
    let arc = FILLET * PI / 2.0;
    if s <= FLAT {
        (s, 0.0)
    } else if s <= FLAT + arc {
        let th = (s - FLAT) / FILLET;
        (FLAT + FILLET * th.sin(), FILLET * (1.0 - th.cos()))
    } else {
        (FLAT + FILLET, FILLET + (s - FLAT - arc))
    }
}

/// Arc length along the blend's section at column fi of 30: columns 0 to 9 on the first flat, 9 to 21 on the fillet,
/// 21 to 30 on the second (the jump lines on columns 9 and 21).
fn blend_s(fi: f64) -> f64 {
    let arc = FILLET * PI / 2.0;
    if fi <= 9.0 {
        FLAT * fi / 9.0
    } else if fi <= 21.0 {
        FLAT + arc * (fi - 9.0) / 12.0
    } else {
        FLAT + arc + FLAT * (fi - 21.0) / 9.0
    }
}

fn blend(skew: f64) -> Grid {
    let at = move |fi: f64, fj: f64| {
        let s = blend_s(fi);
        let (x, z) = blend_section(s);
        [x, 12.0 * fj / 20.0 + skew * s, z]
    };
    Grid::new([30, 20], &at, [&[9, 21], &[10]], &|_, _| true, 0x9e37_79b9_7f4a_7c15)
}

/// An ellipsoid's top, z = 6 sqrt(1 - x^2 / 14^2 - y^2 / 9^2): doubly curved, its lines of curvature through the top
/// along x = 0 and y = 0.
fn ellipsoid(x: f64, y: f64) -> P3 {
    [x, y, 6.0 * (1.0 - x * x / 196.0 - y * y / 81.0).max(0.0).sqrt()]
}

/// A torus of radii 20 and 8 at angles (theta about its axis, phi about its tube): its outer side, doubly curved.
fn torus(th: f64, ph: f64) -> P3 {
    let r = 20.0 + 8.0 * ph.cos();
    [r * th.cos(), r * th.sin(), 8.0 * ph.sin()]
}

/// Every face, with its guide sets.
pub fn all() -> Vec<Shape> {
    let mut out = Vec::new();

    // a blend: the jump lines are columns 9 and 21 (lines of one arc length, running along the fillet's axis), drawn
    // as guides and marked as the curvature breaks they are
    for (name, file, skew) in [("a blend", "blend.stl", 0.0), ("a blend cut skew", "blend-skew.stl", 0.5)] {
        let m = blend(skew);
        let jumps = || vec![m.column(false, 9, 0, 20), m.column(false, 21, 0, 20)];
        let mut across = jumps();
        across.push(m.row(true, 10, 0, 30));
        let sets = vec![("the jump lines", jumps()), ("the jump lines and one across", across), ("the jump lines as breaks", breaks(jumps()))];
        out.push(Shape { name, file, sets, tris: m.tris, between: m.between });
    }

    // a torus piece cut by an L: theta over 1.2, phi from -0.5 to 1.3, the cells past column 18 and row 18 left out
    {
        let at = |fi: f64, fj: f64| torus(1.2 * fi / 30.0, -0.5 + 1.8 * fj / 30.0);
        let m = Grid::new([30, 30], &at, [&[9, 18], &[9, 18]], &|i, j| i < 18 || j < 18, 0x2545_f491_4f6c_dd1d);
        let set = vec![m.column(false, 9, 0, 30), m.row(true, 9, 0, 30)];
        out.push(Shape {
            name: "an L of a torus",
            file: "torus-l.stl",
            sets: vec![("a meridian and a parallel", set)],
            tris: m.tris,
            between: m.between,
        });
    }

    // an ellipsoid's piece within a six-sided border: a fan of six subdivided triangles from the top, the lines x = 0
    // and y = 0 its spokes
    {
        let corners = [(0.0_f64, 8.0_f64), (50.0, 6.5), (90.0, 6.0), (150.0, 7.0), (180.0, 8.5), (270.0, 6.5)];
        let v: Vec<[f64; 2]> = corners.iter().map(|&(a, r)| [r * a.to_radians().cos(), r * a.to_radians().sin()]).collect();
        let n = 12;
        let mut tris = Vec::new();
        let mut between = Vec::new();
        let fan = |k: usize| [[0.0, 0.0], v[k], v[(k + 1) % 6]];
        for k in 0..v.len() {
            subdivided(fan(k), n, &ellipsoid, &mut tris, &mut between);
        }
        // the spoke to corner k: nodes (m, 0) of triangle k, as subdivided puts them
        let spoke = |k: usize, m: usize| {
            let q = bary(fan(k), n, m, 0);
            ellipsoid(q[0], q[1])
        };
        let through = |a: usize, b: usize, u: bool| Line {
            u,
            points: (0..=n).rev().map(|m| spoke(a, m)).chain((1..=n).map(|m| spoke(b, m))).collect(),
            jump: false,
        };
        out.push(Shape {
            name: "a six-sided ellipsoid piece",
            file: "ellipsoid-six.stl",
            sets: vec![("its two lines of curvature through the top", vec![through(4, 0, true), through(5, 2, false)])],
            tris,
            between,
        });
    }

    // an ellipsoid's piece with a round hole: rings from the hole (radius 2 about (1, 0.5)) out to a square of half
    // side 6 about it, 48 spokes (every 7.5 degrees, so the square's corners are spokes' ends); the lines through the
    // hole's centre along x and y are spokes 0 and 24, 12 and 36, each in two pieces
    {
        let (c, h, r0, rings, spokes) = ([1.0, 0.5], 6.0, 2.0, 10usize, 48usize);
        let at = |k: usize, j: usize| {
            let a = 2.0 * PI * j as f64 / spokes as f64;
            let (ca, sa) = (a.cos(), a.sin());
            let edge = h / ca.abs().max(sa.abs());
            let r = r0 + (edge - r0) * k as f64 / rings as f64;
            ellipsoid(c[0] + r * ca, c[1] + r * sa)
        };
        let within = |k: f64, j: f64| {
            let a = 2.0 * PI * j / spokes as f64;
            let (ca, sa) = (a.cos(), a.sin());
            let r = r0 + (h / ca.abs().max(sa.abs()) - r0) * k / rings as f64;
            ellipsoid(c[0] + r * ca, c[1] + r * sa)
        };
        let mut rng = Rng(0x1234_5678_9abc_def1);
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
        let set = vec![spoke(24, false, true), spoke(0, true, true), spoke(12, false, false), spoke(36, true, false)];
        out.push(Shape {
            name: "an ellipsoid piece with a hole",
            file: "ellipsoid-hole.stl",
            sets: vec![("the lines through the hole, in two pieces each", set)],
            tris,
            between,
        });
    }

    // a helicoid's piece: radius 3 to 9 (columns), angle 0 to 1.5 (rows), rising 3 a radian; the rulings are rows,
    // the rails (helices) columns
    {
        let at = |fi: f64, fj: f64| {
            let (r, th) = (3.0 + 6.0 * fi / 24.0, 1.5 * fj / 30.0);
            [r * th.cos(), r * th.sin(), 3.0 * th]
        };
        let m = Grid::new([24, 30], &at, [&[12], &[15]], &|_, _| true, 0x0bad_5eed_dead_beef);
        let set = vec![m.row(false, 15, 0, 24), m.column(true, 12, 0, 30)];
        out.push(Shape {
            name: "a helicoid piece",
            file: "helicoid.stl",
            sets: vec![("a ruling and a rail", set)],
            tris: m.tris,
            between: m.between,
        });
    }

    // a loft between two differently curved rails: A(s) = (s, 0, 2 sin(s / 3)), B(s) = (s, 8 + 1.2 sin(s / 4),
    // 0.12 (s - 6)^2), s over 12 (columns), the rulings straight across (rows from A to B)
    {
        let at = |fi: f64, fj: f64| {
            let (s, t) = (12.0 * fi / 30.0, fj / 16.0);
            let a = [s, 0.0, 2.0 * (s / 3.0).sin()];
            let b = [s, 8.0 + 1.2 * (s / 4.0).sin(), 0.12 * (s - 6.0) * (s - 6.0)];
            [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
        };
        let m = Grid::new([30, 16], &at, [&[15], &[8]], &|_, _| true, 0x5151_7a7a_0f0f_3c3c);
        let set = vec![m.column(false, 15, 0, 16), m.row(true, 8, 0, 30)];
        out.push(Shape {
            name: "a loft between two rails",
            file: "loft.stl",
            sets: vec![("a ruling and the curve midway between the rails", set)],
            tris: m.tris,
            between: m.between,
        });
    }

    // an S-shaped sweep: a cap-shaped profile z = 1.2 cos(pi w / 6), w from -3 to 3 (rows), swept along the path
    // (s, 4 sin(pi s / 20)), s over 40 (columns), w along the path's normal in the plane: the path's centre line is row
    // 6, the cross-sections at its bends columns 12 and 36
    {
        let at = |fi: f64, fj: f64| {
            let (s, w) = (40.0 * fi / 48.0, -3.0 + 6.0 * fj / 12.0);
            let om = PI / 20.0;
            let (tx, ty) = (1.0, 4.0 * om * (om * s).cos());
            let l = (tx * tx + ty * ty).sqrt();
            let (nx, ny) = (-ty / l, tx / l);
            [s + w * nx, 4.0 * (om * s).sin() + w * ny, 1.2 * (PI * w / 6.0).cos()]
        };
        let m = Grid::new([48, 12], &at, [&[12, 36], &[6]], &|_, _| true, 0x7777_1111_3333_9999);
        let along = || vec![m.row(true, 6, 0, 48)];
        let mut both = along();
        both.extend([m.column(false, 12, 0, 12), m.column(false, 36, 0, 12)]);
        out.push(Shape {
            name: "an S-shaped sweep",
            file: "s-sweep.stl",
            sets: vec![("the path", along()), ("the path and two across at its bends", both)],
            tris: m.tris,
            between: m.between,
        });
    }

    // a bump on a flat: z = 1.2 exp(-((x - 1.2)^2 + (y + 0.4)^2) / 4) over [-6, 6]^2, its top at node (18, 14)
    {
        let at = |fi: f64, fj: f64| {
            let (x, y) = (-6.0 + 12.0 * fi / 30.0, -6.0 + 12.0 * fj / 30.0);
            [x, y, 1.2 * (-((x - 1.2) * (x - 1.2) + (y + 0.4) * (y + 0.4)) / 4.0).exp()]
        };
        let m = Grid::new([30, 30], &at, [&[18], &[14]], &|_, _| true, 0x0123_4567_89ab_cdef);
        // the lines marked breaks too: a wrong mark (the bump is smooth), to see what it costs
        let set = || vec![m.row(true, 14, 0, 30), m.column(false, 18, 0, 30)];
        let sets = vec![("both ways through the bump's top", set()), ("both ways, wrongly marked as breaks", breaks(set()))];
        out.push(Shape { name: "a bump on a flat", file: "bump.stl", sets, tris: m.tris, between: m.between });
    }

    // a long narrow strip: along an arc of radius 40 over 1.4 radians (56 long), 5 across (rows), waving along its
    // length and curved a little across: aspect 11; its centre line row 4, its middle across column 45
    {
        let at = |fi: f64, fj: f64| {
            let (a, w) = (1.4 * fi / 90.0, -2.5 + 5.0 * fj / 8.0);
            let r = 40.0 + w;
            [r * a.cos(), r * a.sin(), 0.8 * (40.0 * a / 6.0).sin() + 0.1 * w * w]
        };
        let m = Grid::new([90, 8], &at, [&[45], &[4]], &|_, _| true, 0x4242_4242_1717_1717);
        let along = || vec![m.row(true, 4, 0, 90)];
        let mut both = along();
        both.push(m.column(false, 45, 0, 8));
        out.push(Shape {
            name: "a long narrow strip",
            file: "strip.stl",
            sets: vec![("its centre line", along()), ("its centre line and one across", both)],
            tris: m.tris,
            between: m.between,
        });
    }

    // a three-sided face: the triangle (0, 0), (12, 0), (4, 10) subdivided in 24, on a sphere's cap of radius 15;
    // the guides lines parallel to two of its sides (chains of the subdivision's edges)
    {
        let cap = |x: f64, y: f64| [x, y, (225.0 - (x - 5.0) * (x - 5.0) - (y - 3.0) * (y - 3.0)).max(0.0).sqrt() - 13.5];
        let p = [[0.0, 0.0], [12.0, 0.0], [4.0, 10.0]];
        let n = 24;
        let mut tris = Vec::new();
        let mut between = Vec::new();
        subdivided(p, n, &cap, &mut tris, &mut between);
        let lift = |q: [f64; 2]| cap(q[0], q[1]);
        let u = Line { u: true, points: (0..=n - 12).map(|i| lift(bary(p, n, i, 12))).collect(), jump: false };
        let v = Line { u: false, points: (0..=n - 8).map(|j| lift(bary(p, n, 8, j))).collect(), jump: false };
        out.push(Shape {
            name: "a three-sided face",
            file: "three-sided.stl",
            sets: vec![("a line parallel to each of two sides", vec![u, v])],
            tris,
            between,
        });
    }
    out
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
        let at = move |fi: f64, fj: f64| {
            let (s, t) = (fi / 26.0, fj / 18.0);
            let p = [0, 1].map(|k| (1.0 - t) * ((1.0 - s) * c[0][k] + s * c[1][k]) + t * ((1.0 - s) * c[3][k] + s * c[2][k]));
            let (x, y) = (p[0], p[1] - bulge * 4.0 * s * (1.0 - s) * (1.0 - t));
            [x, y, 1.5 * (x / 4.0).sin() * (y / 5.0).cos() + 0.02 * x * y]
        };
        let m = Grid::new([26, 18], &at, [&[13], &[9]], &|_, _| true, 0x6a09_e667_f3bc_c908 + q as u64);
        let s = sides(&m.tris, at(0.0, 0.0));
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

/// A bent strip whose inner edges say nothing of the way it bends: 30 degrees of a cylinder of radius 20 about y, 8 wide,
/// its top arc in STEPS even steps, its bottom arc's inner vertices `bottom` of a step along from the top's (0 to under
/// 1), and one row of vertices midway between the arcs, `middle` steps along (over 0): the first that far from one end,
/// the last no nearer the other. Each row's k-th vertex is joined to the next row's k-th, so the inner edges lean by the
/// offsets. Its ends are square to the arcs whatever these are, one edge each.
pub fn staggered(name: &'static str, file: &'static str, middle: f64, bottom: f64) -> Shape {
    const STEPS: usize = 12;
    let end = STEPS as f64;
    let at = |k: f64, y: f64| {
        let a = (30.0 * k / end - 15.0).to_radians();
        [20.0 * a.sin(), y, 20.0 * a.cos()]
    };
    // a row's vertices: their places in steps, and each one's number in the row (the corners' the arc's first and last)
    let arc = |off: f64| -> Vec<(f64, usize)> {
        let inner = (usize::from(off <= 0.0)..STEPS).map(|k| (k as f64 + off, k));
        std::iter::once((0.0, 0)).chain(inner).chain([(end, STEPS)]).collect()
    };
    let row: Vec<(f64, usize)> = (0..STEPS).map(|k| (k as f64 + middle, k)).filter(|p| p.0 <= end - middle).collect();
    let mut cells: Vec<[[f64; 2]; 3]> = Vec::new();
    for (y, up, side) in [(0.0, false, arc(bottom)), (8.0, true, arc(0.0))] {
        let mut put = |c: [[f64; 2]; 3]| cells.push(if up { [c[0], c[2], c[1]] } else { c });
        let (mut i, mut j) = (0, 0);
        loop {
            let (p, q) = ([side[i].0, y], [row[j].0, 4.0]);
            match (side.get(i + 1), row.get(j + 1)) {
                (Some(n), m) if m.is_none_or(|m| n.1 <= m.1) => {
                    put([p, [n.0, y], q]);
                    i += 1;
                }
                (_, Some(m)) => {
                    put([p, [m.0, 4.0], q]);
                    j += 1;
                }
                _ => break,
            }
        }
    }
    let (first, last) = ([row[0].0, 4.0], [row[row.len() - 1].0, 4.0]);
    cells.extend([[[0.0, 0.0], first, [0.0, 8.0]], [[end, 0.0], [end, 8.0], last]]);
    let along = |r: &[(f64, usize)], y: f64| Line { u: true, points: r.iter().map(|p| at(p.0, y)).collect(), jump: false };
    let across = |k: f64| Line { u: false, points: vec![at(k, 0.0), at(k, 8.0)], jump: false };
    let arcs = || [along(&arc(bottom), 0.0), along(&arc(0.0), 8.0)];
    let [low, high] = arcs();
    Shape {
        name,
        file,
        sets: vec![
            ("its ends along V", vec![across(0.0), across(end)]),
            ("its arcs along U", arcs().into()),
            ("its whole border", vec![low, across(end), high, across(0.0)]),
            ("its middle row along U", vec![along(&row, 4.0)]),
        ],
        between: cells.iter().map(|c| at((c[0][0] + c[1][0] + c[2][0]) / 3.0, (c[0][1] + c[1][1] + c[2][1]) / 3.0)).collect(),
        tris: cells.iter().map(|c| c.map(|q| at(q[0], q[1]))).collect(),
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

/// The strip `shape` ([`staggered`]) with the outlines `holes` cut through it straight down: its facets split along them,
/// those within left out, the points added on the cylinder as a CAD file has them. Its middle row, which the holes break,
/// is no guide any more.
pub fn pierced(shape: Shape, name: &'static str, file: &'static str, holes: &[Vec<[f64; 2]>]) -> Shape {
    let lift = |p: [f64; 2]| [p[0], p[1], (400.0 - p[0] * p[0]).max(0.0).sqrt()];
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
            while let Some((p, q, at)) = facets.iter().flat_map(|f| [(f[0], f[1]), (f[1], f[2]), (f[2], f[0])]).find_map(|(p, q)| {
                if [p, q].iter().any(|v| [a, b].contains(v)) {
                    return None;
                }
                let (sp, sq) = (turn(points[a], points[b], points[p]), turn(points[a], points[b], points[q]));
                let (sa, sb) = (turn(points[p], points[q], points[a]), turn(points[p], points[q], points[b]));
                let near = 1e-9;
                let crosses = sp.abs() > near && sq.abs() > near && (sp > 0.0) != (sq > 0.0) && (sa > 0.0) != (sb > 0.0);
                let f = sp / (sp - sq);
                crosses.then(|| (p, q, [0, 1].map(|k| points[p][k] + f * (points[q][k] - points[p][k]))))
            }) {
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
    strips().into_iter().zip(files).map(|(s, file)| pierced(s, "a bent strip with a + and a < cut through it", file, &plus_and_less())).collect()
}

/// The hole of [`strips_bitten`]: its radius, and its sides, none of whose corners lies on the arc.
pub const BITE: (f64, usize) = (2.0, 24);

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
    let hole: Vec<[f64; 2]> = (0..n).map(|k| half * (2 * k + 1) as f64).map(|a| [r * a.cos(), 8.0 + r * a.sin()]).collect();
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
        Shape { sets, ..pierced(s, "a bent strip with a round hole over the middle of an arc", file, std::slice::from_ref(&hole)) }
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
#[allow(dead_code, reason = "for the tests, not the example's files")]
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
