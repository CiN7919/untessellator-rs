//! The B-spline basis the core's curves and surfaces share, and a tensor-product B-spline surface: a NURBS surface
//! whose weights are all 1, clamped at its ends, of degree up to [`MAX_DEGREE`] each way. Its points, derivatives and
//! normals, the point of it nearest a point of space (and from that the signed distance and the normal a surface
//! gives the solid's builder), and the lines to draw it by.

use super::geom::*;
use super::watch::{Watch, vec_bytes};
use std::sync::OnceLock;

/// The highest degree of a B-spline curve or surface in the core: a cubic.
pub const MAX_DEGREE: usize = 3;

/// The B-spline's point at u.
pub(crate) fn eval(knots: &[f64], deg: usize, ctrl: &[V3], u: f64) -> V3 {
    let (first, nb) = basis(knots, deg, ctrl.len(), u);
    nb.iter().take(deg + 1).enumerate().fold([0.0; 3], |s, (j, &w)| add(s, scale(ctrl.get(first + j).copied().unwrap_or_default(), w)))
}

/// The deg + 1 basis functions not zero at u (the rest of the array zero), and the first one's control point
/// (Cox-de Boor; u = 1 is the last span's end). `deg` is at most MAX_DEGREE.
pub(crate) fn basis(knots: &[f64], deg: usize, n: usize, u: f64) -> (usize, [f64; MAX_DEGREE + 1]) {
    let deg = deg.min(MAX_DEGREE);
    let span = deg + span_steps(knots, deg, n, u);
    let mut nb = [0.0; MAX_DEGREE + 1];
    nb[0] = 1.0;
    let (mut left, mut right) = ([0.0; MAX_DEGREE + 1], [0.0; MAX_DEGREE + 1]);
    for j in 1..=deg {
        left[j] = u - knots.get(span + 1 - j).copied().unwrap_or(u);
        right[j] = knots.get(span + j).copied().unwrap_or(u) - u;
        let mut saved = 0.0;
        for k in 0..j {
            let den = right[k + 1] + left[j - k];
            let tmp = if den != 0.0 { nb[k] / den } else { 0.0 };
            nb[k] = saved + right[k + 1] * tmp;
            saved = left[j - k] * tmp;
        }
        nb[j] = saved;
    }
    (span - deg, nb)
}

/// How far u's knot span is past the first, `deg`: the inner knots from deg + 1 to n - 1 at or below u, the knots being
/// non-decreasing (so those are the first of them), found by bisection.
fn span_steps(knots: &[f64], deg: usize, n: usize, u: f64) -> usize {
    knots.get(deg + 1..n.max(deg + 1)).map_or(0, |inner| inner.partition_point(|&k| k <= u))
}

/// The deg + 1 basis functions not zero at u (row 0) and their first and second derivatives (rows 1 and 2; a row past
/// the degree is zero), and the first one's control point (The NURBS Book A2.3). Below the first knot and past the
/// last, those of the end span's polynomials, as [`basis`] gives. `deg` is at most MAX_DEGREE.
#[allow(clippy::needless_range_loop)] // the triangle of knot differences and the basis rows, indexed together
pub(crate) fn ders(knots: &[f64], deg: usize, n: usize, u: f64) -> (usize, [[f64; MAX_DEGREE + 1]; 3]) {
    let deg = deg.min(MAX_DEGREE);
    let span = deg + span_steps(knots, deg, n, u);
    let knot = |i: usize| knots.get(i).copied().unwrap_or(u);
    let over = |x: f64, y: f64| if y != 0.0 { x / y } else { 0.0 };
    // ndu: the basis functions of each degree up to deg above the diagonal, the knot differences below it
    let mut ndu = [[0.0; MAX_DEGREE + 1]; MAX_DEGREE + 1];
    ndu[0][0] = 1.0;
    let (mut left, mut right) = ([0.0; MAX_DEGREE + 1], [0.0; MAX_DEGREE + 1]);
    for j in 1..=deg {
        left[j] = u - knot(span + 1 - j);
        right[j] = knot(span + j) - u;
        let mut saved = 0.0;
        for r in 0..j {
            ndu[j][r] = right[r + 1] + left[j - r];
            let tmp = over(ndu[r][j - 1], ndu[j][r]);
            ndu[r][j] = saved + right[r + 1] * tmp;
            saved = left[j - r] * tmp;
        }
        ndu[j][j] = saved;
    }
    let mut out = [[0.0; MAX_DEGREE + 1]; 3];
    for j in 0..=deg {
        out[0][j] = ndu[j][deg];
    }
    let top = deg.min(2);
    for r in 0..=deg {
        // a: the coefficients of the k-th derivative of function r, from those of the (k-1)-th
        let mut a = [[0.0; MAX_DEGREE + 1]; 2];
        let (mut s1, mut s2) = (0, 1);
        a[0][0] = 1.0;
        for k in 1..=top {
            let pk = deg - k;
            let mut d = 0.0;
            if r >= k {
                a[s2][0] = over(a[s1][0], ndu[pk + 1][r - k]);
                d = a[s2][0] * ndu[r - k][pk];
            }
            let first = if r + 1 >= k { 1 } else { k - r };
            let last = if r <= pk + 1 { k - 1 } else { deg - r };
            for j in first..=last {
                let at = r + j - k;
                a[s2][j] = over(a[s1][j] - a[s1][j - 1], ndu[pk + 1][at]);
                d += a[s2][j] * ndu[at][pk];
            }
            if r <= pk {
                a[s2][k] = over(-a[s1][k - 1], ndu[pk + 1][r]);
                d += a[s2][k] * ndu[r][pk];
            }
            out[k][r] = d;
            std::mem::swap(&mut s1, &mut s2);
        }
    }
    // the k-th derivative's factor deg! / (deg - k)!
    let mut f = deg as f64;
    for k in 1..=top {
        for j in 0..=deg {
            out[k][j] *= f;
        }
        f *= (deg - k) as f64;
    }
    (span - deg, out)
}

/// The most parameter values along each way of the points [`Nurbs::nearest`] starts from (so at most SEEDS x SEEDS
/// of them, fewer than the watch's ASK_EVERY: the search for the nearest point is bounded whatever the net's size,
/// and needs no watch).
const SEEDS: usize = 31;

/// How far past its domain's edge the surface goes on, as its end span's polynomial does: a twentieth of the domain's
/// width each way, about the margin a fitted surface leaves round the face it holds, so a point of the face's border
/// a little outside still has a foot that moves smoothly with it.
const REACH: f64 = 0.05;

/// Newton's steps towards the nearest point, and the halvings of one step that does not come nearer: bounded, their
/// product under the watch's ASK_EVERY. Newton from a seed converges in a handful.
const NEWTON_STEPS: usize = 32;
const HALVINGS: usize = 30;
/// A whole Newton's step of this share of the surface's width or less is the last: what is left is as its square, below
/// the rounding.
const LAST: f64 = 1e-8;
/// The most places the nearest point is looked for from: a surface that comes back near itself has one on each sheet.
const SHEETS: usize = 6;
/// The surface may leave the straight-sided piece through a cell's four corners by this many times what it was seen to leave
/// it by at the middles of the cell and of its sides.
const WAVES: f64 = 2.0;

/// One way's basis at a parameter: its first control point there, and each one's weight from it on.
type Basis = (usize, [f64; MAX_DEGREE + 1]);

/// A tensor-product B-spline surface, clamped, its weights all 1: the control points' net, count[0] along u by
/// count[1] along v, u outer (`control[i * count[1] + j]`), and each way's knots in full (each repeated as many times
/// as it counts). Made by [`Nurbs::new`] only, from numbers [`Nurbs::formed`] accepts, so every one is well formed.
#[derive(Clone, Debug)]
pub struct Nurbs {
    degree: [usize; 2],
    count: [usize; 2],
    control: Vec<V3>,
    knots: [Vec<f64>; 2],
    /// The parameters along each way of the points the search for the nearest starts from: the domain divided at its
    /// knots and between them, SEEDS values at most.
    along: [Vec<f64>; 2],
    /// What that search looks through, made when a nearest point is first asked for with no start: a fit makes many
    /// surfaces and knows where on each to start.
    places: OnceLock<Places>,
}

/// The same numbers: whether a nearest point was asked of either says nothing.
impl PartialEq for Nurbs {
    fn eq(&self, o: &Nurbs) -> bool {
        self.degree == o.degree && self.count == o.count && self.control == o.control && self.knots == o.knots
    }
}

/// Where a surface is looked for the point nearest another.
#[derive(Clone, Debug)]
struct Places {
    /// The points at the parameters `along` each way, row by row along u, each with its parameters.
    seeds: Vec<([f64; 2], V3)>,
    /// The surface between the seeds, and from the domain's edges on as far as it reaches (REACH).
    cells: Vec<Cell>,
    /// Each cell's ball, beside them: the search looks at every one of these and at few of the cells.
    balls: Vec<Ball>,
}

/// A piece of the surface between two parameters each way, seen as the flat piece nearest its corners: that one's two ways
/// across (between the middles of opposite sides), and how far the surface may leave it.
#[derive(Clone, Copy, Debug)]
struct Cell {
    lo: [f64; 2],
    hi: [f64; 2],
    across: [V3; 2],
    off: f64,
}

/// A cell's flat piece's middle, and how far from it the surface may be within the cell.
#[derive(Clone, Copy, Debug)]
struct Ball {
    middle: V3,
    reach: f64,
}

/// The surface and its first and second derivatives at a point of its parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Derivs {
    pub point: V3,
    pub du: V3,
    pub dv: V3,
    pub duu: V3,
    pub duv: V3,
    pub dvv: V3,
}

/// The point of the surface nearest a point of space: its parameters, the point, the signed distance to it (positive
/// on the side the normal points to) and the unit normal there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Foot {
    pub uv: [f64; 2],
    pub point: V3,
    pub distance: f64,
    pub normal: V3,
}

/// The surface's points and unit normals over its domain: `size[0]` values of u by `size[1]` of v, u outer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grid {
    pub size: [usize; 2],
    pub points: Vec<V3>,
    pub normals: Vec<V3>,
}

/// [`Nurbs::extrusion`] of a net given by its numbers (a solid's face). A profile of more control points than a loop may
/// run over without the watch is none.
pub fn extrusion_of(degree: [usize; 2], count: [usize; 2], control: &[V3]) -> Option<V3> {
    if degree[1] != 1 || count[1] != 2 || count[0] > super::watch::ASK_EVERY || control.len() != 2 * count[0] {
        return None;
    }
    let &[a, b, ..] = control else { return None };
    let step = sub(b, a);
    let size = control.iter().flatten().fold(0.0f64, |m, x| m.max(x.abs()));
    let alike = control.as_chunks::<2>().0.iter().all(|[p, q]| norm(sub(sub(*q, *p), step)) <= 1e-14 * size + 1e-12 * norm(step));
    (alike && norm(step) > 1e-9 * size).then_some(step)
}

impl Cell {
    /// How far the point `w` from its flat piece's middle is from that piece, and the parameters of the point there.
    fn nearest(&self, w: V3) -> (f64, [f64; 2]) {
        let [x, y] = self.across;
        let to = solve_pd([[dot(x, x), dot(x, y)], [dot(x, y), dot(y, y)]], [dot(w, x), dot(w, y)]).unwrap_or_default();
        let to = to.map(|t| if t.is_finite() { t.clamp(-0.5, 0.5) } else { 0.0 });
        let from = norm(sub(w, add(scale(x, to[0]), scale(y, to[1]))));
        (from, [0, 1].map(|k| self.lo[k] + (0.5 + to[k]) * (self.hi[k] - self.lo[k])))
    }
}

impl Nurbs {
    /// Whether these numbers make a surface: each degree from 1 to MAX_DEGREE and below its count of control points;
    /// count[0] x count[1] control points, every one a finite point; each way's knots count + degree + 1 finite
    /// numbers that never go down, its first degree + 1 equal and its last degree + 1 (clamped), a domain of some
    /// width between them, and no inner knot more than degree times (the surface continuous). False once the watch
    /// stopped.
    pub fn formed(degree: [usize; 2], count: [usize; 2], control: &[V3], knots: &[Vec<f64>; 2], watch: &Watch) -> bool {
        let way = |k: usize| {
            let (deg, n, kn) = (degree[k], count[k], &knots[k]);
            if !(1..=MAX_DEGREE).contains(&deg) || n <= deg || n.checked_add(deg + 1) != Some(kn.len()) {
                return false;
            }
            let (Some(&lo), Some(&hi)) = (kn.get(deg), kn.get(n)) else { return false };
            let ends = kn.first() == Some(&lo) && kn.last() == Some(&hi) && lo < hi;
            ends && watch.watched(kn).all(|k| k.is_finite())
                && watch.watched(kn.windows(2)).all(|w| w[0] <= w[1])
                // past the first knot and before the last, no deg + 1 alike: the ends clamped with deg + 1 each
                // exactly, the inner knots at most deg times
                && kn.get(1..kn.len() - 1).is_some_and(|inner| watch.watched(inner.windows(deg + 1)).all(|w| w.first() < w.last()))
        };
        way(0) && way(1) && count[0].checked_mul(count[1]) == Some(control.len()) && watch.watched(control).all(|&p| finite3(p)) && !watch.stopped()
    }

    /// The surface of these numbers; None when [`Nurbs::formed`] refuses them, or the watch stopped.
    pub fn new(degree: [usize; 2], count: [usize; 2], control: Vec<V3>, knots: [Vec<f64>; 2], watch: &Watch) -> Option<Nurbs> {
        if !Nurbs::formed(degree, count, &control, &knots, watch) {
            return None;
        }
        let mut s = Nurbs { degree, count, control, knots, along: [Vec::new(), Vec::new()], places: OnceLock::new() };
        s.along = [s.seed_values(0, watch), s.seed_values(1, watch)];
        (!watch.stopped()).then_some(s)
    }

    /// The seeds, the cells between them and those between the domain's edges and the ends of the surface's reach. A few
    /// times SEEDS x SEEDS points, whatever the net's size, so plain loops.
    fn places(&self) -> Places {
        let seeds = self.along[0].iter().flat_map(|&u| self.along[1].iter().map(move |&v| [u, v])).map(|uv| (uv, self.point(uv))).collect();
        // each way's parameters and the middles between them, and the basis there
        let reach = self.reach();
        let [us, vs] = [0, 1].map(|k| {
            let ends = [reach[k][0]].into_iter().chain(self.along[k].iter().copied()).chain([reach[k][1]]).collect::<Vec<f64>>();
            let steps = ends.windows(2).flat_map(|w| [w[0], 0.5 * (w[0] + w[1])]).chain([reach[k][1]]);
            steps.map(|t| (t, basis(&self.knots[k], self.degree[k], self.count[k], t))).collect::<Vec<_>>()
        });
        let row = vs.len();
        let points: Vec<V3> = us.iter().flat_map(|(_, u)| vs.iter().map(move |(_, v)| self.sum(u, v))).collect();
        let middle = |a: V3, b: V3| scale(add(a, b), 0.5);
        let (rows, columns) = (us.len() / 2, row / 2);
        let cell = |k: usize| {
            let (i, j) = (2 * (k / columns), 2 * (k % columns));
            let at = |a: usize, b: usize| points[(i + a) * row + j + b];
            let [a, b, c, d] = [at(0, 0), at(2, 0), at(0, 2), at(2, 2)];
            let sides = [middle(a, c), middle(b, d), middle(a, b), middle(c, d)];
            let flat = middle(sides[0], sides[1]);
            let seen = [at(0, 1), at(2, 1), at(1, 0), at(1, 2)];
            let off = sides.iter().zip(&seen).map(|(&p, &q)| norm(sub(p, q))).fold(norm(sub(at(1, 1), flat)), f64::max);
            // the surface leaves the straight-sided piece through the corners by so much, and where the cell is twisted that
            // one's corners lie off the flat piece, none of whose middles shows it
            let waves = WAVES * off;
            let twist = 0.25 * norm(sub(add(a, d), add(b, c)));
            let cell = Cell {
                lo: [us[i].0, vs[j].0],
                hi: [us[i + 2].0, vs[j + 2].0],
                across: [sub(sides[1], sides[0]), sub(sides[3], sides[2])],
                off: waves + twist,
            };
            // (the straight-sided piece lies within its corners)
            (cell, Ball { middle: flat, reach: waves + [a, b, c, d].iter().map(|&p| norm(sub(p, flat))).fold(0.0, f64::max) })
        };
        let (cells, balls) = (0..rows * columns).map(cell).unzip();
        Places { seeds, cells, balls }
    }

    /// The bytes its arrays hold beside its own size (see watch.rs, the ledger): the control points, the knots, and the
    /// places of the search for the nearest, made yet or not.
    pub fn bytes(&self) -> usize {
        let [u, v] = [0, 1].map(|k| self.along[k].len());
        let places = u * v * size_of::<([f64; 2], V3)>() + (u + 1) * (v + 1) * (size_of::<Cell>() + size_of::<Ball>());
        vec_bytes(&self.control) + [&self.knots, &self.along].into_iter().flatten().map(vec_bytes).sum::<usize>() + places
    }

    pub fn degree(&self) -> [usize; 2] {
        self.degree
    }

    pub fn count(&self) -> [usize; 2] {
        self.count
    }

    pub fn control(&self) -> &[V3] {
        &self.control
    }

    pub fn knots(&self) -> &[Vec<f64>; 2] {
        &self.knots
    }

    /// The step from its first row of control points along v to its second, where the surface is a linear extrusion:
    /// degree 1 and two rows along v, the step the same at every control point of the profile (to the rounding of
    /// their coordinates). None for any other. See patch/extruded.rs.
    pub fn extrusion(&self) -> Option<V3> {
        extrusion_of(self.degree, self.count, &self.control)
    }

    /// Each way's parameters from its first knot to its last: `[[u0, u1], [v0, v1]]`.
    pub fn domain(&self) -> [[f64; 2]; 2] {
        [0, 1].map(|k| {
            let kn = &self.knots[k];
            [kn.get(self.degree[k]).copied().unwrap_or(0.0), kn.get(self.count[k]).copied().unwrap_or(0.0)]
        })
    }

    /// The knots' distinct values along way `k` (0: u, 1: v), from the domain's start to its end: where the knot lines
    /// run, and the spans' ends.
    pub fn breaks(&self, k: usize, watch: &Watch) -> Vec<f64> {
        let Some(kn) = self.knots.get(k) else { return Vec::new() };
        let mut held = watch.charge("a patch's knot lines");
        let mut out: Vec<f64> = Vec::new();
        for (i, &x) in watch.watched(kn.iter().enumerate()) {
            if out.last().is_none_or(|&l| x > l) {
                out.push(x);
            }
            if held.at(i, || vec_bytes(&out)) {
                break;
            }
        }
        out
    }

    /// The parameter values along way `k` the seeds lie at: each span divided alike, SEEDS values at most; past that
    /// many spans, the domain divided evenly.
    fn seed_values(&self, k: usize, watch: &Watch) -> Vec<f64> {
        let [lo, hi] = self.domain()[k];
        let breaks = self.breaks(k, watch);
        let spans = breaks.len().saturating_sub(1);
        let last = SEEDS - 1;
        if spans == 0 || spans > last {
            return (0..=last).map(|j| lo + (hi - lo) * j as f64 / last as f64).collect();
        }
        let per = last / spans;
        let mut out: Vec<f64> = breaks.windows(2).flat_map(|w| (0..per).map(move |j| w[0] + (w[1] - w[0]) * j as f64 / per as f64)).collect();
        out.push(hi);
        out
    }

    /// The control point (i, j), along u and along v; the origin past the net (which a surface made by `new` never
    /// asks for).
    fn at(&self, i: usize, j: usize) -> V3 {
        self.control.get(i * self.count[1] + j).copied().unwrap_or_default()
    }

    /// The point at (u, v). Past the domain, the end spans' polynomials carried on.
    pub fn point(&self, [u, v]: [f64; 2]) -> V3 {
        self.sum(&basis(&self.knots[0], self.degree[0], self.count[0], u), &basis(&self.knots[1], self.degree[1], self.count[1], v))
    }

    /// The point where each way's basis is this.
    fn sum(&self, &(fu, nu): &Basis, &(fv, nv): &Basis) -> V3 {
        let mut s = [0.0; 3];
        for (i, &a) in nu.iter().take(self.degree[0] + 1).enumerate() {
            let mut row = [0.0; 3];
            for (j, &b) in nv.iter().take(self.degree[1] + 1).enumerate() {
                row = add(row, scale(self.at(fu + i, fv + j), b));
            }
            s = add(s, scale(row, a));
        }
        s
    }

    /// The point at (u, v) and its first and second derivatives. Past the domain, the end spans' polynomials'.
    #[allow(clippy::needless_range_loop)] // the two ways' basis rows and the net, indexed together
    pub fn derivs(&self, [u, v]: [f64; 2]) -> Derivs {
        let (fu, nu) = ders(&self.knots[0], self.degree[0], self.count[0], u);
        let (fv, nv) = ders(&self.knots[1], self.degree[1], self.count[1], v);
        // s[k][l]: the derivative k times along u and l times along v
        let mut s = [[[0.0; 3]; 3]; 3];
        for i in 0..=self.degree[0] {
            // the net's line i, l times along v
            let mut line = [[0.0; 3]; 3];
            for j in 0..=self.degree[1] {
                let p = self.at(fu + i, fv + j);
                for l in 0..3 {
                    line[l] = add(line[l], scale(p, nv[l][j]));
                }
            }
            for (k, l) in [(0, 0), (1, 0), (0, 1), (2, 0), (1, 1), (0, 2)] {
                s[k][l] = add(s[k][l], scale(line[l], nu[k][i]));
            }
        }
        Derivs { point: s[0][0], du: s[1][0], dv: s[0][1], duu: s[2][0], duv: s[1][1], dvv: s[0][2] }
    }

    /// The unit normal at (u, v), the u derivative crossed with the v one; None where they are parallel or one has no
    /// length (a net collapsed to a point there).
    pub fn normal_at(&self, uv: [f64; 2]) -> Option<V3> {
        let d = self.derivs(uv);
        unit_normal(&d)
    }

    /// Each way's parameters the nearest point is looked for in: the domain and REACH of its width past each end.
    fn reach(&self) -> [[f64; 2]; 2] {
        self.domain().map(|[lo, hi]| {
            let w = REACH * (hi - lo);
            [lo - w, hi + w]
        })
    }

    /// The point of the surface nearest `q`, by Newton on (u, v) from `start` (or, with none, from the nearest seed),
    /// each step halved until it comes nearer, a bounded number of steps. The parameters stay within REACH past the
    /// domain: a point whose foot would lie farther out is measured to that edge. With no start, it
    /// is looked for from every seed no farther than the seeds round it (SHEETS of them at most, the nearest): where the
    /// surface comes back past itself, as it may beyond the facets it was fitted to, the nearest seed can lie on the
    /// farther sheet. All of them can, or the foot lie past the domain's edge, where no seed is: so then from every
    /// cell that may come nearer than what was found, the nearest first. None for a point that is not finite.
    pub fn nearest(&self, q: V3, start: Option<[f64; 2]>) -> Option<Foot> {
        if !finite3(q) {
            return None;
        }
        if let Some(s) = start.filter(|s| s.iter().all(|x| x.is_finite())) {
            return self.descend(q, s);
        }
        let places = self.places.get_or_init(|| self.places());
        // the seeds' squared distances (SEEDS^2 at most), row by row along u
        let far: Vec<f64> = places.seeds.iter().map(|s| dist2(s.1, q)).collect();
        let wide = self.along[1].len().max(1);
        let lowest = |k: usize| {
            let j = k % wide;
            let row = |from: usize| far.get(from + j.saturating_sub(1)..from + (j + 2).min(wide)).is_none_or(|r| r.iter().all(|&d| far[k] <= d));
            row(k - j) && (k < wide || row(k - j - wide)) && row(k - j + wide)
        };
        let mut low: Vec<usize> = (0..far.len()).filter(|&k| lowest(k)).collect();
        low.sort_by(|&a, &b| far[a].total_cmp(&far[b]));
        let mut feet: Vec<Foot> = low.iter().take(SHEETS).filter_map(|&k| self.descend(q, places.seeds[k].0)).collect();
        // the first of equals: the nearest seed's
        let nearer = |a: Foot, b: Foot| if b.distance.abs() < a.distance.abs() { b } else { a };
        let mut best = feet.iter().copied().reduce(nearer)?;
        let within = best.distance.abs();
        let mut cells: Vec<(f64, &Cell, [f64; 2])> = Vec::new();
        for (ball, cell) in places.balls.iter().zip(&places.cells) {
            let w = sub(q, ball.middle);
            let most = within + ball.reach;
            if dot(w, w) < most * most {
                let (from, uv) = cell.nearest(w);
                if from - cell.off < within {
                    cells.push((from - cell.off, cell, uv));
                }
            }
        }
        cells.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (least, cell, uv) in cells {
            if least >= best.distance.abs() || feet.len() >= 2 * SHEETS {
                break;
            }
            // (a cell with a foot in it was looked into)
            if feet.iter().any(|f| (0..2).all(|k| cell.lo[k] <= f.uv[k] && f.uv[k] <= cell.hi[k])) {
                continue;
            }
            if let Some(foot) = self.descend(q, uv) {
                feet.push(foot);
                best = nearer(best, foot);
            }
        }
        Some(best)
    }

    /// [`Nurbs::nearest`]'s descent from the parameters `from`.
    fn descend(&self, q: V3, from: [f64; 2]) -> Option<Foot> {
        let box_ = self.reach();
        let clamp = |uv: [f64; 2]| [0, 1].map(|k| uv[k].clamp(box_[k][0], box_[k][1]));
        let mut uv = clamp(from);
        let within = |a: [f64; 2], b: [f64; 2], share: f64| (0..2).all(|k| (a[k] - b[k]).abs() <= share * (box_[k][1] - box_[k][0]));
        let mut d = self.derivs(uv);
        let mut f = dist2(d.point, q);
        for _ in 0..NEWTON_STEPS {
            let r = sub(d.point, q);
            let g = [dot(d.du, r), dot(d.dv, r)];
            let (uu, uvd, vv) = (dot(d.du, d.du), dot(d.du, d.dv), dot(d.dv, d.dv));
            // Newton's step, where the Hessian of the squared distance is positive definite; else Gauss-Newton's (the
            // surface's first derivatives alone); else down the gradient
            let whole = solve_pd([[uu + dot(d.duu, r), uvd + dot(d.duv, r)], [uvd + dot(d.duv, r), vv + dot(d.dvv, r)]], g);
            let mut newton = whole.is_some();
            let step =
                whole.or_else(|| solve_pd([[uu, uvd], [uvd, vv]], g)).or_else(|| (uu + vv > 0.0).then(|| [g[0] / (uu + vv), g[1] / (uu + vv)]));
            let Some(mut step) = step.filter(|s| s.iter().all(|x| x.is_finite())) else { break };
            // at the reach's edge, a step out along one way is the edge's: the other way alone, Newton's along it
            // (or Gauss-Newton's)
            let held = [0, 1].map(|k| (uv[k] <= box_[k][0] && step[k] > 0.0) || (uv[k] >= box_[k][1] && step[k] < 0.0));
            if held[0] && held[1] {
                break;
            }
            if let Some(k) = (0..2).find(|&k| !held[k]).filter(|_| held[0] || held[1]) {
                let (hk, jk) = if k == 0 { (uu + dot(d.duu, r), uu) } else { (vv + dot(d.dvv, r), vv) };
                newton = hk > 0.0;
                let along = if newton { hk } else { jk };
                if !(along > 0.0) {
                    break;
                }
                step = [0.0; 2];
                step[k] = g[k] / along;
            }
            let mut t = 1.0;
            let mut next = None;
            for _ in 0..HALVINGS {
                let to = clamp([uv[0] - t * step[0], uv[1] - t * step[1]]);
                // (the whole step is taken most often: its derivatives at once)
                let there = (t == 1.0).then(|| self.derivs(to));
                let fp = dist2(there.map_or_else(|| self.point(to), |d| d.point), q);
                let last = newton && t == 1.0 && within(to, uv, LAST);
                if fp < f {
                    next = Some((to, fp, there, last));
                    break;
                }
                // the step no longer moves the point, or comes no nearer for the rounding: nor does a shorter one
                if last || to == uv {
                    break;
                }
                t *= 0.5;
            }
            let Some((to, fp, there, last)) = next else { break };
            let small = last || within(to, uv, 1e-14);
            uv = to;
            f = fp;
            d = there.unwrap_or_else(|| self.derivs(uv));
            if small || f == 0.0 {
                break;
            }
        }
        let normal = unit_normal(&d)
            .or_else(|| {
                // a collapsed net there: the normal a little towards the domain's middle
                let mid = self.domain().map(|[lo, hi]| 0.5 * (lo + hi));
                self.normal_at([0, 1].map(|k| uv[k] + 1e-6 * (mid[k] - uv[k])))
            })
            .unwrap_or([0.0, 0.0, 1.0]);
        let off = sub(q, d.point);
        let len = norm(off);
        let distance = if dot(off, normal) < 0.0 { -len } else { len };
        Some(Foot { uv, point: d.point, distance, normal })
    }

    /// The signed distance from the surface (positive on the side its normal points to), to the nearest point
    /// [`Nurbs::nearest`] finds; NaN for a point that is not finite.
    pub fn distance(&self, q: V3) -> f64 {
        self.nearest(q, None).map_or(f64::NAN, |f| f.distance)
    }

    /// The unit normal at the point nearest q ([`Nurbs::nearest`]).
    pub fn normal(&self, q: V3) -> V3 {
        self.nearest(q, None).map_or([0.0, 0.0, 1.0], |f| f.normal)
    }

    /// The iso-parameter line along way `along` (0: u runs, v = `at`; 1: v runs, u = `at`), `at` held within the
    /// domain: `steps` + 1 points over the domain, from its start to its end. Once the watch stopped, those so far;
    /// none for more points than a count holds.
    pub fn iso(&self, along: usize, at: f64, steps: usize, watch: &Watch) -> Vec<V3> {
        let dom = self.domain();
        let Some(&[lo, hi]) = dom.get(along) else { return Vec::new() };
        let [alo, ahi] = dom[1 - along.min(1)];
        let at = if at.is_finite() { at.clamp(alo, ahi) } else { alo };
        let n = steps.max(1);
        let Some(points) = n.checked_add(1) else { return Vec::new() };
        let mut held = watch.charge("a patch's line");
        let mut out = Vec::new();
        for k in watch.indices(points) {
            let t = lo + (hi - lo) * k as f64 / n as f64;
            out.push(self.point(if along == 0 { [t, at] } else { [at, t] }));
            if held.at(k, || vec_bytes(&out)) {
                break;
            }
        }
        out
    }

    /// The points and unit normals over the domain, `steps[0]` + 1 values of u by `steps[1]` + 1 of v (each at least
    /// 1 step), evenly spaced, u outer. A normal the surface has none at (a collapsed net) is the one nearby
    /// [`Nurbs::normal`] gives. Empty for more points than an address holds, or once the watch stopped.
    pub fn grid(&self, steps: [usize; 2], watch: &Watch) -> Grid {
        let size = steps.map(|s| s.max(1).saturating_add(1));
        let Some(total) = size[0].checked_mul(size[1]) else { return Grid::default() };
        let dom = self.domain();
        let value = |k: usize, i: usize| dom[k][0] + (dom[k][1] - dom[k][0]) * i as f64 / (size[k] - 1) as f64;
        let mut held = watch.charge("a patch's grid");
        let (mut points, mut normals) = (Vec::new(), Vec::new());
        for span in watch.spans(total) {
            for at in span {
                let uv = [value(0, at / size[1]), value(1, at % size[1])];
                let d = self.derivs(uv);
                points.push(d.point);
                normals.push(unit_normal(&d).unwrap_or_else(|| self.normal(d.point)));
            }
            if held.set(vec_bytes(&points) + vec_bytes(&normals)) {
                break;
            }
        }
        if watch.stopped() {
            return Grid::default();
        }
        Grid { size, points, normals }
    }

    /// The same surface with its normal the other way: v run backwards (its knots mirrored, each row of the net
    /// reversed). None once the watch stopped.
    pub fn flipped(&self, watch: &Watch) -> Option<Nurbs> {
        let [lo, hi] = self.domain()[1];
        // the ends exactly each other's, so the domain stays the same numbers
        let mirror = |k: f64| {
            if k == hi {
                lo
            } else if k == lo {
                hi
            } else {
                lo + hi - k
            }
        };
        let mut held = watch.charge("a patch flipped");
        let knots_v: Vec<f64> = watch.map(&self.knots[1], |&k| mirror(k)).into_iter().rev().collect();
        let mut control = Vec::with_capacity(self.control.len());
        held.set(vec_bytes(&knots_v) + vec_bytes(&control));
        for row in watch.watched(self.control.chunks(self.count[1].max(1))) {
            control.extend(row.iter().rev());
        }
        if watch.stopped() {
            return None;
        }
        Nurbs::new(self.degree, self.count, control, [self.knots[0].clone(), knots_v], watch)
    }
}

fn dist2(a: V3, b: V3) -> f64 {
    let d = sub(a, b);
    dot(d, d)
}

/// The unit normal from the first derivatives; None where their cross product is next to nothing beside them.
fn unit_normal(d: &Derivs) -> Option<V3> {
    let c = cross(d.du, d.dv);
    let n = norm(c);
    (n > 1e-12 * norm(d.du) * norm(d.dv) && n > 0.0 && n.is_finite()).then(|| scale(c, 1.0 / n))
}

/// x with a x = b, for a symmetric 2 x 2 `a` that is positive definite (its pivots positive beside its size); None
/// otherwise.
fn solve_pd(a: [[f64; 2]; 2], b: [f64; 2]) -> Option<[f64; 2]> {
    let det = a[0][0] * a[1][1] - a[0][1] * a[1][0];
    let size = a[0][0].abs() * a[1][1].abs();
    if !(a[0][0] > 0.0 && det > 1e-14 * size && det.is_finite()) {
        return None;
    }
    Some([(b[0] * a[1][1] - b[1] * a[0][1]) / det, (a[0][0] * b[1] - a[1][0] * b[0]) / det])
}

#[cfg(test)]
mod tests {
    use super::super::watch::{ASK_EVERY, Progress};
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// The knots the solid's B-spline edges are given (`brep.rs`): at chord-length parameters `t`, averaged, clamped.
    fn averaged(t: &[f64], deg: usize) -> Vec<f64> {
        let n = t.len();
        let mut knots = vec![0.0; deg + 1];
        for j in 1..n - deg {
            knots.push(t[j..j + deg].iter().sum::<f64>() / deg as f64);
        }
        knots.extend(std::iter::repeat_n(1.0, deg + 1));
        knots
    }

    /// Chord-length parameters, 0 to 1.
    fn params(p: &[V3]) -> Vec<f64> {
        let mut t = vec![0.0; p.len()];
        for k in 1..p.len() {
            t[k] = t[k - 1] + norm(sub(p[k], p[k - 1])).max(1e-300);
        }
        let total = t[p.len() - 1];
        t.iter().map(|v| v / total).collect()
    }

    /// The basis functions of averaged knots (as the solid's edges have) sum to 1 at both ends, at every knot and
    /// between, and so do their first and second derivatives to 0, with row 0 of `ders` the basis itself.
    #[test]
    fn the_basis_functions_sum_to_one() {
        for n in [2usize, 3, 4, 5, 9, 30] {
            let p: Vec<V3> = (0..n).map(|k| [k as f64, (k * k % 7) as f64, (k % 3) as f64]).collect();
            let degree = MAX_DEGREE.min(n - 1);
            let knots = averaged(&params(&p), degree);
            let mut at: Vec<f64> = vec![0.0, 1.0];
            at.extend(&knots);
            at.extend(knots.windows(2).flat_map(|w| [0.25, 0.5, 0.75].map(|f| w[0] + f * (w[1] - w[0]))));
            for u in at {
                let (first, nb) = basis(&knots, degree, n, u);
                let sum: f64 = nb.iter().take(degree + 1).sum();
                assert!((sum - 1.0).abs() < 1e-12 && first + degree < n, "n {n}, degree {degree}, u {u}: sum {sum}, first {first}");
                let (first_d, d) = ders(&knots, degree, n, u);
                assert_eq!(first_d, first);
                for j in 0..=degree {
                    assert!((d[0][j] - nb[j]).abs() < 1e-12, "n {n}, u {u}: row 0 {:?}, basis {nb:?}", d[0]);
                }
                for row in &d[1..] {
                    let s: f64 = row.iter().sum();
                    let size: f64 = row.iter().map(|x| x.abs()).sum::<f64>().max(1.0);
                    assert!(s.abs() < 1e-9 * size, "n {n}, u {u}: derivatives sum to {s}");
                }
            }
        }
    }

    /// The basis functions' derivatives are their differences' limits: central differences of `basis` and of the
    /// first derivative, within a span, for each degree and repeated inner knots.
    #[test]
    fn the_derivatives_are_the_differences_limits() {
        let sets: Vec<(usize, Vec<f64>)> = vec![
            (1, vec![0.0, 0.0, 0.4, 1.0, 1.0]),
            (2, vec![0.0, 0.0, 0.0, 0.3, 0.7, 1.0, 1.0, 1.0]),
            (3, vec![0.0, 0.0, 0.0, 0.0, 0.25, 0.5, 0.5, 0.75, 1.0, 1.0, 1.0, 1.0]),
        ];
        let h = 1e-6;
        for (deg, knots) in &sets {
            let n = knots.len() - deg - 1;
            for u in [0.1, 0.37, 0.6, 0.9] {
                let (first, d) = ders(knots, *deg, n, u);
                let (f0, lo) = basis(knots, *deg, n, u - h);
                let (f1, hi) = basis(knots, *deg, n, u + h);
                assert_eq!((f0, f1), (first, first), "u {u} sits within a span");
                let (_, dlo) = ders(knots, *deg, n, u - h);
                let (_, dhi) = ders(knots, *deg, n, u + h);
                for j in 0..=*deg {
                    let fd = (hi[j] - lo[j]) / (2.0 * h);
                    assert!((d[1][j] - fd).abs() < 1e-6 * (1.0 + fd.abs()), "deg {deg}, u {u}, j {j}: {} against {fd}", d[1][j]);
                    let sd = (dhi[1][j] - dlo[1][j]) / (2.0 * h);
                    assert!((d[2][j] - sd).abs() < 1e-5 * (1.0 + sd.abs()), "deg {deg}, u {u}, j {j}: {} against {sd}", d[2][j]);
                }
                if *deg == 1 {
                    assert!(d[2].iter().all(|&x| x == 0.0), "a line has no second derivative");
                }
            }
        }
    }

    /// The knot span by bisection is the span the linear search from `deg` finds, for every u: below 0, at 0, at and
    /// between every knot (repeated ones too), at 1 and past it, and NaN.
    #[test]
    fn the_span_by_bisection_is_the_linear_one() {
        let linear = |knots: &[f64], deg: usize, n: usize, u: f64| {
            let mut span = deg;
            while span < n - 1 && knots[span + 1] <= u {
                span += 1;
            }
            span - deg
        };
        let sets: Vec<(usize, Vec<f64>)> = vec![
            (1, vec![0.0, 0.0, 1.0, 1.0]),
            (2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]),
            (3, vec![0.0, 0.0, 0.0, 0.0, 0.25, 0.5, 0.5, 0.75, 1.0, 1.0, 1.0, 1.0]),
            (3, vec![0.0, 0.0, 0.0, 0.0, 0.3, 0.3, 0.3, 1.0, 1.0, 1.0, 1.0]),
            (1, vec![0.0, 0.0, 0.1, 0.1, 0.2, 0.9, 1.0, 1.0]),
        ];
        for (deg, knots) in &sets {
            let n = knots.len() - deg - 1;
            let mut us: Vec<f64> = vec![-1.0, -1e-300, 0.0, 1.0, 1.0 + 1e-12, 2.0, f64::NAN];
            for w in knots.windows(2) {
                us.extend([w[0], 0.5 * (w[0] + w[1]), w[1] - 1e-15]);
            }
            for &u in &us {
                assert_eq!(span_steps(knots, *deg, n, u), linear(knots, *deg, n, u), "deg {deg}, knots {knots:?}, u {u}");
            }
        }
    }

    fn close(a: V3, b: V3, eps: f64) -> bool {
        norm(sub(a, b)) <= eps
    }

    /// A bilinear surface over four corners: a hyperbolic paraboloid (a saddle), z = u v over the unit square.
    fn saddle() -> Nurbs {
        let control = vec![[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 1.0]];
        Nurbs::new([1, 1], [2, 2], control, [vec![0.0, 0.0, 1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]], &Watch::none()).unwrap()
    }

    /// The bilinear surface's point, derivatives and normal are those of (u, v, u v).
    #[test]
    fn a_bilinear_surface_has_its_known_points_and_derivatives() {
        let s = saddle();
        for uv in [[0.0, 0.0], [1.0, 1.0], [0.25, 0.75], [0.5, 0.5], [1.0, 0.0]] {
            let [u, v] = uv;
            let d = s.derivs(uv);
            assert!(close(d.point, [u, v, u * v], 1e-14) && close(s.point(uv), [u, v, u * v], 1e-14), "{uv:?}: {d:?}");
            assert!(close(d.du, [1.0, 0.0, v], 1e-14) && close(d.dv, [0.0, 1.0, u], 1e-14), "{uv:?}: {d:?}");
            assert!(close(d.duv, [0.0, 0.0, 1.0], 1e-14) && close(d.duu, [0.0; 3], 0.0) && close(d.dvv, [0.0; 3], 0.0), "{uv:?}: {d:?}");
            let n = s.normal_at(uv).unwrap();
            assert!(close(n, normalize([-v, -u, 1.0]), 1e-14), "{uv:?}: {n:?}");
        }
        assert_eq!(s.domain(), [[0.0, 1.0], [0.0, 1.0]]);
        assert_eq!(s.breaks(0, &Watch::none()), vec![0.0, 1.0]);
    }

    /// The degree-3 blossom of x^2 at three knots: the control values that give x^2 (and of x, those that give x).
    fn squared(t: [f64; 3]) -> f64 {
        (t[0] * t[1] + t[0] * t[2] + t[1] * t[2]) / 3.0
    }

    /// A bicubic surface of two spans each way, (u, v, u^2 v^2) on [0, 2] x [0, 1]: its control points the blossoms of
    /// u and u^2 and of v and v^2 at the knots. Its points and derivatives are the function's, inside, at the knots and
    /// past the domain (the polynomial carried on).
    fn bicubic() -> Nurbs {
        let ku = vec![0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 2.0, 2.0, 2.0];
        let kv = vec![0.0, 0.0, 0.0, 0.0, 0.4, 1.0, 1.0, 1.0, 1.0];
        let blossoms = |k: &[f64]| -> Vec<(f64, f64)> {
            (0..5).map(|i| [k[i + 1], k[i + 2], k[i + 3]]).map(|t| ((t[0] + t[1] + t[2]) / 3.0, squared(t))).collect()
        };
        let (bu, bv) = (blossoms(&ku), blossoms(&kv));
        let mut control = Vec::new();
        for &(xu, su) in &bu {
            for &(xv, sv) in &bv {
                control.push([xu, xv, su * sv]);
            }
        }
        Nurbs::new([3, 3], [5, 5], control, [ku, kv], &Watch::none()).unwrap()
    }

    #[test]
    fn a_bicubic_surface_has_its_known_points_and_derivatives() {
        let s = bicubic();
        for uv in [[0.0, 0.0], [2.0, 1.0], [1.0, 0.4], [0.3, 0.7], [1.7, 0.1], [-0.05, 0.5], [2.08, 1.03]] {
            let [u, v] = uv;
            let d = s.derivs(uv);
            let want = [u, v, u * u * v * v];
            assert!(close(d.point, want, 1e-12) && close(s.point(uv), want, 1e-12), "{uv:?}: {:?} against {want:?}", d.point);
            assert!(close(d.du, [1.0, 0.0, 2.0 * u * v * v], 1e-12), "{uv:?}: du {:?}", d.du);
            assert!(close(d.dv, [0.0, 1.0, 2.0 * u * u * v], 1e-12), "{uv:?}: dv {:?}", d.dv);
            assert!(close(d.duu, [0.0, 0.0, 2.0 * v * v], 1e-11), "{uv:?}: duu {:?}", d.duu);
            assert!(close(d.duv, [0.0, 0.0, 4.0 * u * v], 1e-11), "{uv:?}: duv {:?}", d.duv);
            assert!(close(d.dvv, [0.0, 0.0, 2.0 * u * u], 1e-11), "{uv:?}: dvv {:?}", d.dvv);
        }
        assert_eq!(s.breaks(1, &Watch::none()), vec![0.0, 0.4, 1.0]);
    }

    /// The point nearest a point off the surface along its normal, near (1e-3) and far (0.5, the surface's radius of
    /// curvature farther), is the one it was put off from, from no start (the nearest seed) and from a start at the
    /// domain's far corner; its distance signed by the normal. No point of a dense sampling is nearer.
    #[test]
    fn the_nearest_point_from_near_and_far() {
        for s in [saddle(), bicubic()] {
            let dom = s.domain();
            let at = |a: f64, b: f64| [dom[0][0] + a * (dom[0][1] - dom[0][0]), dom[1][0] + b * (dom[1][1] - dom[1][0])];
            for (a, b) in [(0.3, 0.6), (0.5, 0.5), (0.8, 0.2)] {
                let uv = at(a, b);
                let p = s.point(uv);
                let n = s.normal_at(uv).unwrap();
                for off in [1e-3, -1e-3, 0.05, -0.05] {
                    let q = add(p, scale(n, off));
                    for start in [None, Some(at(1.0, 1.0)), Some(at(0.0, 0.0))] {
                        let f = s.nearest(q, start).unwrap();
                        assert!(close(f.point, p, 1e-9), "{uv:?} off {off}, from {start:?}: {:?} against {p:?}", f.point);
                        assert!((f.distance - off).abs() < 1e-9 && (s.distance(q) - off).abs() < 1e-9, "{uv:?} off {off}: {}", f.distance);
                        assert!(close(f.normal, n, 1e-6) && close(s.normal(q), n, 1e-6), "{uv:?}");
                    }
                }
                // far: no sampled point nearer than the foot found
                let q = add(p, scale(n, 0.5));
                let f = s.nearest(q, None).unwrap();
                let steps = 200;
                let g = s.grid([steps, steps], &Watch::none());
                let best = g.points.iter().map(|&x| norm(sub(x, q))).fold(f64::INFINITY, f64::min);
                assert!(f.distance.abs() <= best + 1e-9, "{uv:?}: {} against sampled {best}", f.distance);
            }
        }
    }

    /// Past the domain's edge, within its reach, the foot is the carried-on polynomial's (the saddle's points
    /// (u, v, u v) go on), so the distance changes smoothly across the edge; past the reach at a corner, the foot is
    /// the reach's corner, the distance to it.
    #[test]
    fn the_nearest_point_past_the_edge_and_at_a_corner() {
        let s = saddle();
        let mut last: Option<f64> = None;
        for k in 0..=20 {
            // across the edge u = 1, from inside to 0.04 past it (the reach is 0.05)
            let u = 0.96 + 0.004 * k as f64;
            let uv = [u, 0.5];
            let p = s.point(uv);
            let n = s.normal_at(uv).unwrap();
            let q = add(p, scale(n, 0.01));
            let f = s.nearest(q, None).unwrap();
            assert!((f.uv[0] - u).abs() < 1e-9 && (f.uv[1] - 0.5).abs() < 1e-9, "u {u}: {:?}", f.uv);
            assert!((f.distance - 0.01).abs() < 1e-12, "u {u}: {}", f.distance);
            if let Some(d) = last {
                assert!((f.distance - d).abs() < 1e-12, "u {u}: a jump");
            }
            last = Some(f.distance);
        }
        // far out past the corner (1, 1): the foot at the reach's corner
        let q = [3.0, 3.0, 0.0];
        let f = s.nearest(q, None).unwrap();
        assert!((f.uv[0] - 1.05).abs() < 1e-9 && (f.uv[1] - 1.05).abs() < 1e-9, "{:?}", f.uv);
        assert!(close(f.point, s.point([1.05, 1.05]), 1e-12));
        assert!((f.distance.abs() - norm(sub(q, f.point))).abs() < 1e-12);
        // far out past the edge u = 1 alone: the foot on the reach's edge, square to the surface along it (at u = 1.05
        // the points are (1.05, v, 1.05 v), nearest (3, 0.5, 0) at v = 0.5 / (1 + 1.05^2))
        let f = s.nearest([3.0, 0.5, 0.0], Some([0.5, 0.9])).unwrap();
        assert!((f.uv[0] - 1.05).abs() < 1e-12 && (f.uv[1] - 0.5 / (1.0 + 1.05 * 1.05)).abs() < 1e-9, "{:?}", f.uv);
        // at the corner itself, off along the normal
        let n = s.normal_at([0.0, 0.0]).unwrap();
        let f = s.nearest(scale(n, 0.01), None).unwrap();
        assert!(close(f.point, [0.0; 3], 1e-9) && (f.distance - 0.01).abs() < 1e-9, "{f:?}");
    }

    /// Numbers that make no surface are refused, and a point that is not finite has no foot.
    #[test]
    fn a_malformed_surface_answers_nothing() {
        let w = Watch::none();
        let ok = |deg: [usize; 2], count: [usize; 2], control: Vec<V3>, knots: [Vec<f64>; 2]| Nurbs::new(deg, count, control, knots, &w).is_some();
        let net = |n: usize| vec![[0.0, 0.0, 0.0]; n];
        let k1 = vec![0.0, 0.0, 1.0, 1.0];
        let k3 = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        assert!(ok([1, 1], [2, 2], net(4), [k1.clone(), k1.clone()]));
        assert!(ok([3, 1], [4, 2], net(8), [k3.clone(), k1.clone()]));
        for (name, deg, count, control, knots) in [
            ("degree 0", [0, 1], [2, 2], net(4), [vec![0.0, 0.5, 1.0], k1.clone()]),
            ("degree past the cubic", [4, 1], [5, 2], net(10), [vec![0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0], k1.clone()]),
            ("too few control points for the degree", [3, 1], [3, 2], net(6), [vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0], k1.clone()]),
            ("a net of the wrong size", [1, 1], [2, 2], net(5), [k1.clone(), k1.clone()]),
            ("too few knots", [1, 1], [2, 2], net(4), [vec![0.0, 1.0, 1.0], k1.clone()]),
            ("knots going down", [3, 1], [5, 2], net(10), [vec![0.0, 0.0, 0.0, 0.0, 0.7, 0.3, 1.0, 1.0, 1.0], k1.clone()]),
            ("not clamped", [3, 1], [4, 2], net(8), [vec![0.0, 0.0, 0.0, 0.1, 1.0, 1.0, 1.0, 1.0], k1.clone()]),
            ("no width", [1, 1], [2, 2], net(4), [vec![1.0; 4], k1.clone()]),
            ("an inner knot degree + 1 times", [2, 1], [6, 2], net(12), [vec![0.0, 0.0, 0.0, 0.5, 0.5, 0.5, 1.0, 1.0, 1.0], k1.clone()]),
            ("a knot not a number", [1, 1], [2, 2], net(4), [vec![0.0, 0.0, f64::NAN, 1.0], k1.clone()]),
            ("a control point not finite", [1, 1], [2, 2], vec![[0.0; 3], [f64::INFINITY, 0.0, 0.0], [0.0; 3], [0.0; 3]], [k1.clone(), k1.clone()]),
            ("counts overflowing", [1, 1], [usize::MAX, 2], net(4), [k1.clone(), k1.clone()]),
        ] {
            assert!(!ok(deg, count, control, knots), "{name}");
        }
        let s = saddle();
        assert!(s.nearest([f64::NAN, 0.0, 0.0], None).is_none() && s.distance([0.0, f64::INFINITY, 0.0]).is_nan());
        assert!(s.iso(2, 0.5, 4, &w).is_empty());
        assert!(s.grid([usize::MAX, usize::MAX], &w).points.is_empty());
    }

    /// Flipped, the surface is the same points with its normal the other way, its distances negated.
    #[test]
    fn a_flipped_surface_faces_the_other_way() {
        let s = bicubic();
        let t = s.flipped(&Watch::none()).unwrap();
        for q in [[0.5, 0.5, 1.0], [1.5, 0.2, -0.3], [1.0, 0.9, 0.5]] {
            assert!((s.distance(q) + t.distance(q)).abs() < 1e-9, "{q:?}");
            assert!(close(s.normal(q), neg(t.normal(q)), 1e-6), "{q:?}");
        }
        assert_eq!(t.flipped(&Watch::none()).unwrap(), s);
    }

    /// The iso-parameter lines and the grid lie on the surface, from the domain's start to its end.
    #[test]
    fn the_lines_and_the_grid_lie_on_the_surface() {
        let s = bicubic();
        let w = Watch::none();
        let line = s.iso(0, 0.4, 10, &w);
        assert_eq!(line.len(), 11);
        for (k, p) in line.iter().enumerate() {
            assert!(close(*p, s.point([0.2 * k as f64, 0.4]), 1e-12));
        }
        let line = s.iso(1, 5.0, 4, &w);
        assert!(close(line[0], s.point([2.0, 0.0]), 1e-12) && close(line[4], s.point([2.0, 1.0]), 1e-12), "at held within the domain");
        let g = s.grid([4, 2], &w);
        assert_eq!((g.size, g.points.len(), g.normals.len()), ([5, 3], 15, 15));
        assert!(close(g.points[0], s.point([0.0, 0.0]), 1e-12) && close(g.points[14], s.point([2.0, 1.0]), 1e-12));
        // index 3: the second value of u, the first of v
        assert!(close(g.points[3], s.point([0.5, 0.0]), 1e-12) && close(g.normals[3], s.normal_at([0.5, 0.0]).unwrap(), 1e-12));
    }

    /// A watch that counts its asks.
    fn counting(asks: &AtomicUsize) -> impl Fn() -> bool + Sync + '_ {
        || {
            asks.fetch_add(1, Ordering::Relaxed);
            false
        }
    }

    /// A sheet that turns back over itself, its folds nearer each other than its seeds are: every point of it but at the
    /// bend (where the folds are one place among the seeds) is found on it,
    /// though for some the nearest seed lies on the other fold, and the descent from that one ends there.
    #[test]
    fn the_nearest_point_is_on_the_nearer_fold() {
        let control: Vec<V3> =
            [[0.0, 0.0], [20.0, 0.0], [20.0, 0.05], [0.7, 0.05]].iter().flat_map(|c| [[c[0], 0.0, c[1]], [c[0], 1.0, c[1]]]).collect();
        let knots = [vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]];
        let s = Nurbs::new([3, 1], [4, 2], control, knots, &Watch::none()).unwrap();
        let seeds = s.places().seeds;
        let mut missed = 0;
        for k in (0..90).chain(110..=200) {
            let q = s.point([k as f64 / 200.0, 0.43]);
            let seed = seeds.iter().min_by(|a, b| dist2(a.1, q).total_cmp(&dist2(b.1, q))).unwrap();
            missed += usize::from(s.nearest(q, Some(seed.0)).unwrap().distance.abs() > 0.01);
            assert!(s.distance(q).abs() < 1e-7, "{k}: {}", s.distance(q));
        }
        assert!(missed > 10, "{missed}");
    }

    /// Sheets with a tight turn near an end: every point of each, over the domain and as far as it goes on past it, is found
    /// on it. Beside the turn the seeds round the foot all lie on the farther side of it, or the foot lies past the
    /// domain's edge where no seed is, and a descent from any seed ends at another place, thousandths off.
    #[test]
    fn the_nearest_point_is_found_beside_a_tight_turn() {
        for net in [
            [[-0.4, -1.8], [1.0, 1.2], [2.4, 1.6], [1.0, 0.8]],
            [[-1.2, 1.4], [3.0, 1.2], [3.4, -0.6], [1.8, 1.4]],
            [[0.4, -1.4], [0.0, -1.6], [3.4, 0.2], [5.0, 0.0]],
        ] {
            let control: Vec<V3> = net.iter().flat_map(|c| [[c[0], 0.0, c[1]], [c[0], 1.0, c[1]]]).collect();
            let knots = [vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]];
            let s = Nurbs::new([3, 1], [4, 2], control, knots, &Watch::none()).unwrap();
            for k in 0..=220 {
                let q = s.point([-0.05 + 1.1 * k as f64 / 220.0, 0.43]);
                assert!(s.distance(q).abs() < 1e-6, "{net:?} at {k}: {}", s.distance(q));
            }
        }
    }

    /// No point of a cell lies farther from its flat piece than the cell says, nor from the piece's middle than its ball: a
    /// cell skipped for that distance would hold the nearest point otherwise. On a saddle z = u v every cell's own middle and
    /// its sides' lie on the flat piece, and only its corners off it.
    #[test]
    fn a_cell_bounds_the_surface_within_it() {
        let line = |n: usize| [vec![0.0; n], vec![1.0; n]].concat();
        let saddle: Vec<V3> = vec![[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 1.0]];
        let twisted: Vec<V3> = (0..16).map(|k| (f64::from(k / 4), f64::from(k % 4))).map(|(u, v)| [u, v, 0.4 * u * v - 0.1 * u * u * v]).collect();
        let nets = [([1, 1], [2, 2], saddle, [line(2), line(2)]), ([3, 3], [4, 4], twisted, [line(4), line(4)])];
        for (degree, count, control, knots) in nets {
            let s = Nurbs::new(degree, count, control, knots, &Watch::none()).unwrap();
            let places = s.places();
            assert!(!places.cells.is_empty());
            for (cell, ball) in places.cells.iter().zip(&places.balls) {
                for k in 0..81 {
                    let share = [f64::from(k / 9) / 8.0, f64::from(k % 9) / 8.0];
                    let p = s.point([0, 1].map(|i| cell.lo[i] + share[i] * (cell.hi[i] - cell.lo[i])));
                    let w = sub(p, ball.middle);
                    let (from, _) = cell.nearest(w);
                    assert!(from <= cell.off + 1e-12, "{degree:?} {:?} at {share:?}: {from:.3e} off, {:.3e} said", cell.lo, cell.off);
                    assert!(norm(w) <= ball.reach + 1e-12, "{degree:?} {:?} at {share:?}: past its ball", cell.lo);
                }
            }
        }
    }

    /// A long net (3000 x 2 control points) asks the watch while it is checked and made, and so do its knot lines and
    /// a grid of 100 x 100 points, at least once a ASK_EVERY; a watch that stopped gets no surface and no grid.
    #[test]
    fn a_long_surface_asks_the_watch() {
        let n = 3000;
        let mut ku = vec![0.0; 4];
        ku.extend((1..n - 3).map(|k| k as f64));
        ku.extend([(n - 3) as f64; 4]);
        let control: Vec<V3> = (0..n).flat_map(|i| [[i as f64, 0.0, (i as f64 * 0.1).sin()], [i as f64, 1.0, 0.0]]).collect();
        let progress = |_: Progress<'_>| {};
        let asked = |f: &dyn Fn(&Watch)| {
            let asks = AtomicUsize::new(0);
            let cancelled = counting(&asks);
            f(&Watch::new(&cancelled, &progress));
            asks.load(Ordering::Relaxed)
        };
        let made = |w: &Watch| Nurbs::new([3, 1], [n, 2], control.clone(), [ku.clone(), vec![0.0, 0.0, 1.0, 1.0]], w);
        let least = n / ASK_EVERY;
        let making = asked(&|w| assert!(made(w).is_some()));
        assert!(making >= least, "made: {making} asks");
        let s = made(&Watch::none()).unwrap();
        let breaking = asked(&|w| assert_eq!(s.breaks(0, w).len(), n - 2));
        assert!(breaking >= least, "its knots: {breaking} asks");
        let gridding = asked(&|w| assert_eq!(s.grid([99, 99], w).points.len(), 10000));
        assert!(gridding >= 10000 / ASK_EVERY, "its grid: {gridding} asks");
        let stop = || true;
        let stopped = Watch::new(&stop, &progress);
        assert!(made(&stopped).is_none());
        assert!(s.grid([99, 99], &stopped).points.is_empty());
        // the nearest point of a surface of more spans than seeds (a seed every hundred spans) still found: a point a
        // little off along the normal comes back to its foot
        let uv = [1499.6, 0.4];
        let p = s.point(uv);
        let q = add(p, scale(s.normal_at(uv).unwrap(), 0.05));
        let f = s.nearest(q, None).unwrap();
        assert!(close(f.point, p, 1e-9) && (f.distance - 0.05).abs() < 1e-9, "{f:?}");
    }

    /// An inner knot twice, as a curvature break makes it (patch/guides.rs): formed (and four times not, past the
    /// degree), the basis summing to one at it and either side, the surface and its first derivatives continuous
    /// across it and the second free to jump; its breaks the distinct values, and flipped, the same surface run the
    /// other way along v, its double knot mirrored.
    #[test]
    fn a_double_knot_is_a_c1_knot_line() {
        let w = Watch::none();
        let ku = vec![0.0, 0.0, 0.0, 0.0, 0.4, 0.4, 1.0, 1.0, 1.0, 1.0];
        let kv = vec![0.0, 0.0, 0.0, 0.0, 0.3, 0.7, 0.7, 1.0, 1.0, 1.0, 1.0];
        let count = [6, 7];
        let control: Vec<V3> = (0..6).flat_map(|i| (0..7).map(move |j| [i as f64, j as f64, ((i * 7 + j * 3) % 5) as f64 * 0.3])).collect();
        let four = vec![0.0, 0.0, 0.0, 0.0, 0.4, 0.4, 0.4, 0.4, 1.0, 1.0, 1.0, 1.0];
        assert!(!Nurbs::formed([3, 3], [8, 7], &vec![[0.0; 3]; 56], &[four, kv.clone()], &w));
        let s = Nurbs::new([3, 3], count, control, [ku.clone(), kv.clone()], &w).unwrap();
        assert_eq!(s.breaks(0, &w), vec![0.0, 0.4, 1.0]);
        assert_eq!(s.breaks(1, &w), vec![0.0, 0.3, 0.7, 1.0]);
        for u in [0.0, 0.2, 0.4 - 1e-9, 0.4, 0.4 + 1e-9, 0.7, 1.0] {
            let (_, nb) = basis(&ku, 3, 6, u);
            assert!((nb.iter().sum::<f64>() - 1.0).abs() < 1e-12, "u {u}: {nb:?}");
        }
        let e = 1e-7;
        let mut jumps = 0;
        for v in [0.1, 0.5, 0.9] {
            let (a, b) = (s.derivs([0.4 - e, v]), s.derivs([0.4 + e, v]));
            assert!(close(a.point, b.point, 1e-5) && close(a.du, b.du, 1e-4 * norm(a.du).max(1.0)), "v {v}: {a:?} against {b:?}");
            jumps += usize::from(norm(sub(a.duu, b.duu)) > 1e-3 * norm(a.duu).max(1.0));
        }
        assert!(jumps > 0, "the second derivative never jumps across the double knot");
        let f = s.flipped(&w).unwrap();
        let want = [0.0, 0.0, 0.0, 0.0, 0.3, 0.3, 0.7, 1.0, 1.0, 1.0, 1.0];
        assert!(f.knots()[1].len() == want.len() && f.knots()[1].iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-12), "{:?}", f.knots()[1]);
        assert_eq!(f.knots()[1][4], f.knots()[1][5], "the mirrored knot double");
        for u in [0.0, 0.25, 0.4, 0.9] {
            for v in [0.0, 0.3, 0.5, 0.7, 1.0] {
                assert!(close(f.point([u, 1.0 - v]), s.point([u, v]), 1e-12), "({u}, {v})");
            }
        }
    }
}
