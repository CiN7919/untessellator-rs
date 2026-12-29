//! Surfaces given by their parameters (B-splines, swept and turned curves, a torus whose tube reaches its axis): their
//! points and derivatives, and the parameters of the point nearest another.

use super::super::geom::{V3, add, cross, dot, norm, scale, sub};
use super::super::watch::{Charge, Watch, vec_bytes};
use super::curves::{at, bspline_surface_at, closed, domain, fits, param};
use super::{BSplineSurface, Curve, Surface};
use std::f64::consts::TAU;

/// A surface given by its parameters (B-spline, revolution, extrusion): S(u, v), its normal S_u × S_v.
pub enum Param<'a> {
    BSpline(&'a BSplineSurface),
    /// ISO 10303-42: S(u, v) = c + R_u (C(v) − c), u the angle round the axis.
    Revolution {
        profile: &'a Curve,
        c: V3,
        a: V3,
    },
    /// S(u, v) = C(u) + v V.
    Extrusion {
        profile: &'a Curve,
        along: V3,
    },
    /// A torus whose tube reaches its axis (major radius ≤ minor): S = c + (R + r cos v) e_ρ(u) + r sin v a, on the
    /// part where R + r cos v ≥ 0 (the outer "apple", v within ±v_m, cos v_m = −R/r) or ≤ 0 (the inner "lemon").
    Torus {
        c: V3,
        a: V3,
        e1: V3,
        major: f64,
        minor: f64,
        lemon: bool,
    },
}

impl<'a> Param<'a> {
    pub fn of(s: &'a Surface) -> Option<Param<'a>> {
        match s {
            Surface::BSpline(b) => Some(Param::BSpline(b)),
            Surface::Revolution { profile, origin, axis } => Some(Param::Revolution { profile, c: *origin, a: *axis }),
            Surface::Extrusion { profile, along } => Some(Param::Extrusion { profile, along: *along }),
            _ => None,
        }
    }

    pub fn at(&self, u: f64, v: f64) -> Option<(V3, V3, V3)> {
        match self {
            Param::BSpline(s) => bspline_surface_at(s, u, v),
            Param::Revolution { profile, c, a } => {
                let (q, dq) = at(profile, v)?;
                let r = |x: V3| rotate(x, *a, u);
                let p = add(*c, r(sub(q, *c)));
                Some((p, cross(*a, sub(p, *c)), r(dq)))
            }
            Param::Extrusion { profile, along } => {
                let (q, dq) = at(profile, u)?;
                Some((add(q, scale(*along, v)), dq, *along))
            }
            Param::Torus { c, a, e1, major, minor, .. } => {
                let e2 = cross(*a, *e1);
                let ((su, cu), (sv, cv)) = (u.sin_cos(), v.sin_cos());
                let rho = add(scale(*e1, cu), scale(e2, su));
                let along = add(scale(*e1, -su), scale(e2, cu));
                let w = major + minor * cv;
                Some((add(*c, add(scale(rho, w), scale(*a, minor * sv))), scale(along, w), add(scale(rho, -minor * sv), scale(*a, minor * cv))))
            }
        }
    }

    /// −1 where the surface's normal is against S_u × S_v (a torus's inner part, whose normal still points away from
    /// the tube's centre).
    pub fn sign(&self) -> f64 {
        match self {
            Param::Torus { lemon: true, .. } => -1.0,
            _ => 1.0,
        }
    }

    /// The parameter ranges (None for a direction without bounds).
    pub fn domain(&self) -> [Option<(f64, f64)>; 2] {
        match self {
            Param::BSpline(s) => {
                let n = s.control.len();
                let m = s.control.first().map_or(0, Vec::len);
                let d = |k: &[f64], p: usize, n: usize| fits(p, n, k).then(|| (k[p], k[n]));
                [d(&s.u_knots, s.u_degree, n), d(&s.v_knots, s.v_degree, m)]
            }
            Param::Revolution { profile, .. } => [Some((0.0, TAU)), domain(profile)],
            Param::Extrusion { profile, .. } => [domain(profile), None],
            Param::Torus { major, minor, lemon, .. } => {
                let vm = (-major / minor).clamp(-1.0, 1.0).acos();
                [Some((0.0, TAU)), Some(if *lemon { (vm, TAU - vm) } else { (-vm, vm) })]
            }
        }
    }

    /// The (u, v) Gauss–Newton on |S − p|² comes to from (u, v), each step halved until it brings S nearer, and S's
    /// distance from p there; `round`: the directions the surface closes in, whose ends the steps may cross.
    fn descend(&self, p: V3, u: f64, v: f64, round: [bool; 2], watch: &Watch) -> Option<(f64, f64, f64)> {
        let dom = self.domain();
        let dist = |u: f64, v: f64| self.at(u, v).map_or(f64::INFINITY, |(s, _, _)| norm(sub(p, s)));
        // kept in the ranges: across the seam where a direction closes (`round`), else at its end
        let keep = |u: f64, v: f64| {
            let k = |x: f64, k: usize| match dom[k] {
                Some((lo, hi)) if round[k] && hi > lo => lo + (x - lo).rem_euclid(hi - lo),
                Some((lo, hi)) => x.clamp(lo, hi),
                None => x,
            };
            (k(u, 0), k(v, 1))
        };
        let (mut u, mut v) = keep(u, v);
        let mut d = dist(u, v);
        for _ in 0..60 {
            // (with the halvings below)
            if watch.ticks(32) {
                return None;
            }
            let (s, su, sv) = self.at(u, v)?;
            let r = sub(p, s);
            let (a, b, c) = (dot(su, su), dot(su, sv), dot(sv, sv));
            let (x, y) = (dot(su, r), dot(sv, r));
            let det = a * c - b * b;
            // where the surface collapses (one derivative nothing) a step along the other alone
            let (du, dv) = if det.abs() > 1e-12 * a * c && det.abs() > 0.0 {
                ((c * x - b * y) / det, (a * y - b * x) / det)
            } else if a >= c && a > 0.0 {
                (x / a, 0.0)
            } else if c > 0.0 {
                (0.0, y / c)
            } else {
                break;
            };
            let mut f = 1.0;
            let mut moved = false;
            for _ in 0..30 {
                let (nu, nv) = keep(u + f * du, v + f * dv);
                let nd = dist(nu, nv);
                if nd < d {
                    (u, v, d) = (nu, nv, nd);
                    moved = true;
                    break;
                }
                f *= 0.5;
            }
            if !moved || d == 0.0 {
                break;
            }
        }
        Some((u, v, d))
    }

    /// The (u, v) of the surface's point nearest p and its distance: from the hint if Newton's steps from it reach
    /// within tol; else the nearest found from the hint and from the four best distinct points of a grid over the
    /// parameters (four to each span between knots, a profile's spans for a swept surface, an unbounded direction
    /// placed by projection).
    pub fn invert(&self, p: V3, hint: Option<(f64, f64)>, tol: f64, watch: &Watch) -> Option<(f64, f64, f64)> {
        let dom = self.domain();
        let dist = |u: f64, v: f64| self.at(u, v).map_or(f64::INFINITY, |(s, _, _)| norm(sub(p, s)));
        let newton = |u: f64, v: f64, round: [bool; 2]| self.descend(p, u, v, round, watch);
        let hinted = hint.and_then(|(u, v)| newton(u, v, [false; 2]));
        if let Some(x) = hinted
            && x.2 <= tol
        {
            return Some(x);
        }
        let mut held = watch.charge("a surface's points");
        let mut starts: Vec<(f64, f64, f64)> = Vec::new();
        let mut consider = |u: f64, v: f64| {
            let d = dist(u, v);
            if d.is_finite() {
                held.at(starts.len(), || vec_bytes(&starts));
                starts.push((u, v, d));
            }
        };
        match self {
            Param::Revolution { profile, c, a } => {
                for k in 0..=48 {
                    let u = TAU * k as f64 / 48.0;
                    if let Some(v) = param(profile, add(*c, rotate(sub(p, *c), *a, -u)), watch) {
                        consider(u, v);
                    }
                }
            }
            Param::Extrusion { profile, along } => {
                let l2 = dot(*along, *along);
                for u in watch.watched(spread(profile_spans(profile, watch), watch)) {
                    if let Some((q, _)) = at(profile, u) {
                        consider(u, if l2 > 0.0 { dot(sub(p, q), *along) / l2 } else { 0.0 });
                    }
                }
            }
            Param::Torus { .. } => {
                if let [Some((u0, u1)), Some((v0, v1))] = dom {
                    for a in 0..=48 {
                        for b in 0..=16 {
                            consider(u0 + (u1 - u0) * a as f64 / 48.0, v0 + (v1 - v0) * b as f64 / 16.0);
                        }
                    }
                }
            }
            Param::BSpline(s) => {
                let us = spread(spans(&s.u_knots, s.u_degree, s.control.len(), watch), watch);
                let vs = spread(spans(&s.v_knots, s.v_degree, s.control.first().map_or(0, Vec::len), watch), watch);
                for &u in &us {
                    for &v in watch.watched(&vs) {
                        consider(u, v);
                    }
                }
            }
        }
        // the best few starts at distinct points (where the surface collapses to a point, many grid points are one)
        if watch.stopped() {
            return None;
        }
        starts.sort_by(|a, b| a.2.total_cmp(&b.2));
        let mut picked: Vec<(f64, f64, V3)> = Vec::new();
        for &(u, v, _) in watch.watched(&starts) {
            let Some((q, _, _)) = self.at(u, v) else { continue };
            if picked.iter().all(|&(_, _, o)| norm(sub(o, q)) > 1e-9 * (1.0 + norm(q))) {
                picked.push((u, v, q));
                if picked.len() == 4 {
                    break;
                }
            }
        }
        let round = [self.closes(0, tol.max(1e-9), watch), self.closes(1, tol.max(1e-9), watch)];
        picked.iter().filter_map(|&(u, v, _)| newton(u, v, round)).chain(hinted).min_by(|a, b| a.2.total_cmp(&b.2))
    }

    /// Whether the surface closes on itself along u (`dir` 0) or v (1): S at the range's two ends the same, to tol.
    pub fn closes(&self, dir: usize, tol: f64, watch: &Watch) -> bool {
        let dom = self.domain();
        let (Some((lo, hi)), Some(other)) = (dom[dir], dom[1 - dir]) else {
            return match self {
                Param::Revolution { profile, .. } => dir == 0 || (dir == 1 && closed(profile, watch)),
                Param::Extrusion { profile, .. } => dir == 0 && closed(profile, watch),
                Param::BSpline(_) | Param::Torus { .. } => false,
            };
        };
        (0..=8).all(|k| {
            let w = other.0 + (other.1 - other.0) * k as f64 / 8.0;
            let (p, q) = if dir == 0 { (self.at(lo, w), self.at(hi, w)) } else { (self.at(w, lo), self.at(w, hi)) };
            matches!((p, q), (Some(p), Some(q)) if norm(sub(p.0, q.0)) <= tol)
        })
    }
}

/// The feet of points on a surface that may come back past itself (a B-spline, or one swept along a line): the nearest
/// of all its sheets, each point looked for afresh, from no other's foot.
pub(super) struct Feet<'a> {
    s: Param<'a>,
    /// A grid over the parameters, row by row along v (`wide` to a row; a swept surface's one, its profile's points).
    grid: Vec<(f64, f64, V3)>,
    wide: usize,
    round: [bool; 2],
    watch: &'a Watch<'a>,
    /// The grid, and room for the distances from it that each foot is looked for by.
    _held: Charge<'a, 'a>,
}

/// The most sheets of a surface a foot is looked for on.
const SHEETS: usize = 6;

impl<'a> Feet<'a> {
    /// None for a surface of another kind, or one with no parameters to look over.
    pub(super) fn of(s: &'a Surface, tol: f64, watch: &'a Watch<'a>) -> Option<Feet<'a>> {
        let s = Param::of(s)?;
        let (us, vs) = match &s {
            Param::BSpline(b) => {
                let across = b.control.first().map_or(0, Vec::len);
                (spread(spans(&b.u_knots, b.u_degree, b.control.len(), watch), watch), spread(spans(&b.v_knots, b.v_degree, across, watch), watch))
            }
            Param::Extrusion { profile, .. } => (spread(profile_spans(profile, watch), watch), vec![0.0]),
            _ => return None,
        };
        let mut held = watch.charge("a surface's grid");
        let each = size_of::<(f64, f64, V3)>() + size_of::<(f64, f64)>() + size_of::<usize>();
        if held.set(us.len().saturating_mul(vs.len()).saturating_mul(each)) {
            return None;
        }
        let mut grid = Vec::with_capacity(us.len() * vs.len());
        for &u in &us {
            for &v in watch.watched(&vs) {
                grid.push((u, v, s.at(u, v)?.0));
            }
        }
        let round = [s.closes(0, tol.max(1e-9), watch), s.closes(1, tol.max(1e-9), watch)];
        (!grid.is_empty() && !watch.stopped()).then_some(Feet { s, grid, wide: vs.len(), round, watch, _held: held })
    }

    /// The parameters of the surface's point nearest p: from every point of the grid nearer than those round it, the
    /// nearest SHEETS of them.
    pub(super) fn foot(&self, p: V3) -> Option<[f64; 2]> {
        let far: Vec<(f64, f64)> = self.watch.map(&self.grid, |&(_, v, q)| match &self.s {
            Param::Extrusion { along, .. } => {
                let l2 = dot(*along, *along);
                let v = if l2 > 0.0 { dot(sub(p, q), *along) / l2 } else { 0.0 };
                (norm(sub(p, add(q, scale(*along, v)))), v)
            }
            _ => (norm(sub(p, q)), v),
        });
        if self.watch.stopped() {
            return None;
        }
        let lowest = |k: usize| {
            let (i, j) = (k / self.wide, k % self.wide);
            (i.saturating_sub(1)..=i + 1)
                .all(|a| (j.saturating_sub(1)..=(j + 1).min(self.wide - 1)).all(|b| far.get(a * self.wide + b).is_none_or(|d| far[k].0 <= d.0)))
        };
        let mut low: Vec<usize> = self.watch.indices(far.len()).filter(|&k| lowest(k)).collect();
        low.sort_by(|&a, &b| far[a].0.total_cmp(&far[b].0));
        let feet = low.iter().take(SHEETS).filter_map(|&k| self.s.descend(p, self.grid[k].0, far[k].1, self.round, self.watch));
        feet.min_by(|a, b| a.2.total_cmp(&b.2)).map(|(u, v, _)| [u, v])
    }

    /// The surface's point halfway between two parameters, the short way round where it closes.
    pub(super) fn between(&self, a: [f64; 2], b: [f64; 2]) -> Option<V3> {
        let dom = self.s.domain();
        let mid = |k: usize| match dom[k] {
            Some((lo, hi)) if self.round[k] && (a[k] - b[k]).abs() > 0.5 * (hi - lo) => lo + (0.5 * (a[k] + b[k] + hi - lo) - lo).rem_euclid(hi - lo),
            _ => 0.5 * (a[k] + b[k]),
        };
        self.s.at(mid(0), mid(1)).map(|x| x.0)
    }
}

/// The non-empty spans between a B-spline's knots (degree p, n points).
fn spans(k: &[f64], p: usize, n: usize, watch: &Watch) -> Vec<(f64, f64)> {
    let mut v: Vec<f64> = k.get(p..=n).map(<[f64]>::to_vec).unwrap_or_default();
    v.dedup();
    watch.watched(v.windows(2)).filter(|w| w[1] > w[0]).map(|w| (w[0], w[1])).collect()
}

/// A profile curve's spans: its knots' for a B-spline, its whole range otherwise.
fn profile_spans(c: &Curve, watch: &Watch) -> Vec<(f64, f64)> {
    match c {
        Curve::BSpline(b) => spans(&b.knots, b.degree, b.control.len(), watch),
        _ => domain(c).into_iter().collect(),
    }
}

/// Four points to each span (and the last end), fewer to each past fifty spans, one at least.
fn spread(spans: Vec<(f64, f64)>, watch: &Watch) -> Vec<f64> {
    let per = (200 / spans.len().max(1)).clamp(1, 4);
    let mut out: Vec<f64> = watch.watched(&spans).flat_map(|&(a, b)| (0..per).map(move |i| a + (b - a) * i as f64 / per as f64)).collect();
    if let Some(&(_, b)) = spans.last() {
        out.push(b);
    }
    out
}

/// x turned by angle t round the unit axis a (Rodrigues).
pub fn rotate(x: V3, a: V3, t: f64) -> V3 {
    let (s, c) = t.sin_cos();
    add(add(scale(x, c), scale(cross(a, x), s)), scale(a, dot(a, x) * (1.0 - c)))
}
