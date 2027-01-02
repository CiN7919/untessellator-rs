//! A solid's curves followed: their points, their parameters, the run of an edge along its curve, and what else the
//! checks and an outside measure of the solid share (a box, wrapped angles, directions to look from).

use super::super::geom::{V3, add, cross, dot, norm, normalize, scale, sub};
use super::super::watch::Watch;
use super::{BSplineCurve, BSplineSurface, Curve, Edge, Model};
use std::f64::consts::{PI, TAU};

/// Points sampled along each smooth piece of an edge (gaps, distances, crossings, the box).
pub const SAMPLES: usize = 32;
/// Room for a B-spline's basis functions (degree 32 the highest, and one more).
pub const BASIS: usize = 34;

/// An angle wrapped into (−π, π].
pub fn wrap(x: f64) -> f64 {
    let w = (x + PI).rem_euclid(TAU) - PI;
    if w <= -PI { w + TAU } else { w }
}

/// 26 directions: the axes, the faces' and the corners' diagonals.
pub fn directions() -> Vec<V3> {
    let mut out = Vec::new();
    for x in [-1.0, 0.0, 1.0] {
        for y in [-1.0, 0.0, 1.0] {
            for z in [-1.0, 0.0, 1.0] {
                if x != 0.0 || y != 0.0 || z != 0.0 {
                    out.push(normalize([x, y, z]));
                }
            }
        }
    }
    out
}

/// A box.
#[derive(Default)]
pub struct Bbox(Option<(V3, V3)>);

impl Bbox {
    #[inline]
    pub fn add(&mut self, p: V3) {
        if !p.iter().all(|x| x.is_finite()) {
            return;
        }
        let (lo, hi) = self.0.get_or_insert((p, p));
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    pub fn get(&self) -> Option<(V3, V3)> {
        self.0
    }
    pub fn diagonal(&self) -> f64 {
        self.0.map_or(0.0, |(lo, hi)| norm(sub(hi, lo)))
    }
}

/// The distance the model's gaps are judged by (the one it states, else 1e-6 of its size), and that size: the diagonal
/// of the box round its vertices.
pub fn tolerance(m: &Model, watch: &Watch) -> (f64, f64) {
    let mut b = Bbox::default();
    for &p in watch.watched(&m.vertices) {
        b.add(p);
    }
    let size = b.diagonal();
    let tolerance = match m.uncertainty {
        Some(u) if u > 0.0 && u.is_finite() => u,
        _ => (1e-6 * size).max(1e-9),
    };
    (tolerance, size)
}

// ---- curves ----

/// The curve's point and derivative at `t`; None where it cannot be evaluated.
#[inline]
pub fn at(c: &Curve, t: f64) -> Option<(V3, V3)> {
    match c {
        Curve::Line { origin, dir } => Some((add(*origin, scale(*dir, t)), *dir)),
        Curve::Circle { frame, radius } => {
            let (x, y) = (frame.ref_dir, cross(frame.axis, frame.ref_dir));
            let (s, co) = t.sin_cos();
            Some((add(frame.origin, scale(add(scale(x, co), scale(y, s)), *radius)), scale(sub(scale(y, co), scale(x, s)), *radius)))
        }
        Curve::Ellipse { frame, semi_axis_1: a, semi_axis_2: b } => {
            let (x, y) = (frame.ref_dir, cross(frame.axis, frame.ref_dir));
            let (s, co) = t.sin_cos();
            Some((add(frame.origin, add(scale(x, a * co), scale(y, b * s))), sub(scale(y, b * co), scale(x, a * s))))
        }
        Curve::BSpline(b) => bspline_at(b, t),
        Curve::Polyline(ps) => {
            if ps.len() < 2 || !t.is_finite() {
                return None;
            }
            let i = t.floor().clamp(0.0, (ps.len() - 2) as f64);
            let k = i as usize;
            let (a, b) = (*ps.get(k)?, *ps.get(k + 1)?);
            Some((add(a, scale(sub(b, a), t - i)), sub(b, a)))
        }
        Curve::Unread(_) => None,
    }
}

/// The curve's parameter range, where it is bounded.
pub fn domain(c: &Curve) -> Option<(f64, f64)> {
    match c {
        Curve::Circle { .. } | Curve::Ellipse { .. } => Some((0.0, TAU)),
        Curve::BSpline(b) => {
            let (p, n) = (b.degree, b.control.len());
            let (t0, t1) = (*b.knots.get(p)?, *b.knots.get(n)?);
            (t1 > t0).then_some((t0, t1))
        }
        Curve::Polyline(ps) => (ps.len() >= 2).then(|| (0.0, (ps.len() - 1) as f64)),
        Curve::Line { .. } | Curve::Unread(_) => None,
    }
}

/// Whether the curve ends where it starts.
pub fn closed(c: &Curve, watch: &Watch) -> bool {
    match c {
        Curve::Circle { .. } | Curve::Ellipse { .. } => true,
        Curve::BSpline(b) => {
            let size = watch.watched(&b.control).fold(Bbox::default(), |mut x, &p| {
                x.add(p);
                x
            });
            match (domain(c).and_then(|(t0, _)| at(c, t0)), domain(c).and_then(|(_, t1)| at(c, t1))) {
                (Some((p, _)), Some((q, _))) => norm(sub(p, q)) <= 1e-9 * (1.0 + size.diagonal()),
                _ => false,
            }
        }
        Curve::Polyline(ps) => ps.len() > 2 && ps.first() == ps.last(),
        Curve::Line { .. } | Curve::Unread(_) => false,
    }
}

/// The parameter of the curve's point nearest p (none once the watch says to stop).
pub fn param(c: &Curve, p: V3, watch: &Watch) -> Option<f64> {
    match c {
        Curve::Line { origin, dir } => Some(dot(sub(p, *origin), *dir)),
        Curve::Circle { frame, .. } => {
            let d = sub(p, frame.origin);
            Some(dot(d, cross(frame.axis, frame.ref_dir)).atan2(dot(d, frame.ref_dir)))
        }
        Curve::Ellipse { frame, semi_axis_1: a, semi_axis_2: b } => {
            if !(*a > 0.0 && *b > 0.0) {
                return None;
            }
            let d = sub(p, frame.origin);
            Some((dot(d, cross(frame.axis, frame.ref_dir)) / b).atan2(dot(d, frame.ref_dir) / a))
        }
        Curve::BSpline(b) => {
            let (t0, t1) = domain(c)?;
            nearest(b, p, t0, t1, watch)
        }
        Curve::Polyline(ps) => {
            let mut best = (f64::INFINITY, 0.0);
            for (i, w) in watch.watched(ps.windows(2).enumerate()) {
                let d = sub(w[1], w[0]);
                let l2 = dot(d, d);
                let f = if l2 > 0.0 { (dot(sub(p, w[0]), d) / l2).clamp(0.0, 1.0) } else { 0.0 };
                let q = add(w[0], scale(d, f));
                let dist = norm(sub(p, q));
                if dist < best.0 {
                    best = (dist, i as f64 + f);
                }
            }
            (best.0.is_finite() && !watch.stopped()).then_some(best.1)
        }
        Curve::Unread(_) => None,
    }
}

/// Samples of each of a B-spline's spans its nearest point is first looked for among.
const SEEDS: usize = 8;

/// The parameter in [t0, t1], the curve's range, nearest p: the best of [`SEEDS`] samples of each span, narrowed by golden
/// section between its neighbours, then polished by Newton's steps on (C − p)·C′. A span runs within the box round its
/// control points: one whose box is farther from p than a point of the curve is not sampled. At the start of a curve that
/// comes back to it, the nearer point of the two sides is taken: the sample there is the same one on both.
fn nearest(b: &BSplineCurve, p: V3, t0: f64, t1: f64, watch: &Watch) -> Option<f64> {
    let dist = |t: f64| bspline_point(b, t).map_or(f64::INFINITY, |q| norm(sub(q, p)));
    let (deg, n) = (b.degree, b.control.len());
    if !fits(deg, n, &b.knots) {
        return None;
    }
    let knots = b.knots.get(deg..=n)?;
    let seed = |w: &[f64], i: usize| w[0] + (w[1] - w[0]) * i as f64 / SEEDS as f64;
    // the box bounds a span only where the knots never go back and the weights are positive
    let bounded = watch.watched(knots.windows(2)).all(|w| w[0] <= w[1]) && b.weights.as_ref().is_none_or(|ws| watch.watched(ws).all(|&w| w > 0.0));
    // how near some point of the curve is: one over the control point nearest p
    let mut near = f64::INFINITY;
    if bounded {
        let far = |q: &V3| dot(sub(*q, p), sub(*q, p));
        let first = watch.watched(b.control.iter().enumerate()).min_by(|x, y| far(x.1).total_cmp(&far(y.1))).map_or(0, |x| x.0);
        let over = knots.get(first.saturating_sub(deg / 2).min(n - deg)).copied().unwrap_or(t0);
        near = dist(over).min(dist(t0)).min(dist(t1));
    }
    let beyond = |span: usize, near: f64| {
        let Some(hull) = b.control.get(span..=span + deg) else { return false };
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for q in hull {
            for k in 0..3 {
                (lo[k], hi[k]) = (lo[k].min(q[k]), hi[k].max(q[k]));
            }
        }
        let out = [0, 1, 2].map(|k| (lo[k] - p[k]).max(p[k] - hi[k]).max(0.0));
        // past it by more than the evaluation rounds
        let round = 1e-12 * (0..3).map(|k| lo[k].abs().max(hi[k].abs()).max(p[k].abs())).fold(0.0, f64::max);
        norm(out) > near + round
    };
    // the best seed: its span and its number there
    let (mut at_best, mut best) = (None, f64::INFINITY);
    for (span, w) in watch.watched(knots.windows(2).enumerate()).filter(|(_, w)| w[0] != w[1]) {
        if bounded && beyond(span, near.min(best)) {
            continue;
        }
        for i in 0..SEEDS {
            let d = dist(seed(w, i));
            if d < best {
                (at_best, best) = (Some((span, i)), d);
            }
        }
    }
    let of = |span: usize| knots.get(span..span + 2);
    let before = |span: usize| knots.get(..=span).and_then(|k| k.windows(2).rev().find(|w| w[0] != w[1]));
    let end = || Some((seed(before(n - deg)?, SEEDS - 1), t1));
    let (lo, hi) = match at_best {
        _ if dist(t1) < best => end()?,
        Some((span, i)) => {
            let w = of(span)?;
            let lo = if i > 0 { seed(w, i - 1) } else { before(span).map_or(w[0], |w| seed(w, SEEDS - 1)) };
            (lo, if i + 1 < SEEDS { seed(w, i + 1) } else { w[1] })
        }
        None => return None,
    };
    if watch.stopped() {
        return None;
    }
    let t = narrowed(b, p, [lo, hi], [t0, t1])?;
    if lo > t0 && hi < t1 {
        return Some(t);
    }
    let (from, to) = (bspline_point(b, t0)?, bspline_point(b, t1)?);
    if norm(sub(from, to)) > 1e-9 * (1.0 + norm(from)) {
        return Some(t);
    }
    let (lo, hi) = if hi < t1 { end()? } else { (t0, seed(knots.windows(2).find(|w| w[0] != w[1])?, 1)) };
    let other = narrowed(b, p, [lo, hi], [t0, t1])?;
    Some(if dist(other) < dist(t) { other } else { t })
}

/// The parameter between `lo` and `hi` nearest p, by golden section and then Newton's steps, which stay in the curve's
/// range [t0, t1].
fn narrowed(b: &BSplineCurve, p: V3, [mut lo, mut hi]: [f64; 2], [t0, t1]: [f64; 2]) -> Option<f64> {
    let dist = |t: f64| bspline_point(b, t).map_or(f64::INFINITY, |q| norm(sub(q, p)));
    let g = 0.5 * (5f64.sqrt() - 1.0);
    for _ in 0..80 {
        let (x1, x2) = (hi - g * (hi - lo), lo + g * (hi - lo));
        if dist(x1) < dist(x2) {
            hi = x2;
        } else {
            lo = x1;
        }
    }
    let mut t = 0.5 * (lo + hi);
    for _ in 0..4 {
        let (q, d) = bspline_at(b, t)?;
        let dd = dot(d, d);
        if !(dd > 0.0) {
            break;
        }
        let next = (t - dot(sub(q, p), d) / dd).clamp(t0, t1);
        if dist(next) <= dist(t) {
            t = next;
        }
    }
    Some(t)
}

/// The edge's curve, a line's origin moved to where its start vertex falls on it.
pub fn anchored(m: &Model, e: &Edge) -> Curve {
    match (&e.curve, m.vertices.get(e.start)) {
        (Curve::Line { origin, dir }, Some(&p)) => Curve::Line { origin: add(*origin, scale(*dir, dot(sub(p, *origin), *dir))), dir: *dir },
        (c, _) => c.clone(),
    }
}

/// The edge's run along its curve: from its start vertex's parameter to its end's, the curve's way (or against it),
/// in pieces where a closed curve is run across its own start, none of them the hair between that start and a vertex
/// beside it by a rounding. A closed edge (from a vertex round to it) runs the
/// whole curve: in one piece from the curve's own start, where a corner is the edge's ends meeting, no bend on its way.
pub fn run(m: &Model, e: &Edge, c: &Curve, watch: &Watch) -> Result<Vec<(f64, f64)>, String> {
    if let Curve::Unread(_) = c {
        return Err(format!("an edge on a {} (not read)", c.type_name()));
    }
    let (ps, pe) = (*m.vertices.get(e.start).ok_or("a vertex not read")?, *m.vertices.get(e.end).ok_or("a vertex not read")?);
    let bad = || format!("an edge whose vertices cannot be placed on its {}", c.type_name());
    let (ts, te) = (param(c, ps, watch).ok_or_else(bad)?, param(c, pe, watch).ok_or_else(bad)?);
    let one = |p: V3, q: V3| norm(sub(p, q)) <= 1e-12 * (1.0 + norm(p).max(norm(q)));
    let same = e.start == e.end || one(ps, pe);
    let fwd = e.same_sense;
    let spans = match c {
        Curve::Line { .. } => vec![(ts, te)],
        Curve::Circle { .. } | Curve::Ellipse { .. } => vec![if same {
            (ts, if fwd { ts + TAU } else { ts - TAU })
        } else if fwd {
            (ts, ts + (te - ts).rem_euclid(TAU))
        } else {
            (ts, ts - (ts - te).rem_euclid(TAU))
        }],
        _ => {
            let (t0, t1) = domain(c).ok_or_else(bad)?;
            let round = closed(c, watch);
            // the vertex's parameter may come out a hair off the curve's ends, and a hair of it would run on its own
            let from_start = || at(c, t0).is_some_and(|(q, _)| one(q, ps));
            let point = |t: f64| at(c, t).map(|(p, _)| p);
            // (as near as a curve's ends count as one: closed)
            let hair = |(a, b): (f64, f64)| {
                (a - b).abs() < 0.5 * (t1 - t0) && point(a).zip(point(b)).is_some_and(|(p, q)| norm(sub(p, q)) <= 1e-9 * (1.0 + norm(p)))
            };
            let two = |first: (f64, f64), then: (f64, f64)| match (hair(first), hair(then)) {
                (true, false) => vec![then],
                (false, true) => vec![first],
                _ => vec![first, then],
            };
            if same && round && !from_start() {
                if fwd { two((ts, t1), (t0, ts)) } else { two((ts, t0), (t1, ts)) }
            } else if same {
                if fwd { vec![(t0, t1)] } else { vec![(t1, t0)] }
            } else if (te >= ts) == fwd || !round {
                vec![(ts, te)]
            } else if fwd {
                two((ts, t1), (t0, te))
            } else {
                two((ts, t0), (t1, te))
            }
        }
    };
    Ok(spans.into_iter().filter(|(a, b)| a != b).collect())
}

/// Where the curve is not smooth strictly between a and b (a B-spline's inner knots, a polyline's corners), in the
/// order run from a to b.
pub fn breaks(c: &Curve, a: f64, b: f64, watch: &Watch) -> Vec<f64> {
    let (lo, hi) = (a.min(b), a.max(b));
    let mut v: Vec<f64> = match c {
        Curve::BSpline(s) => {
            let inner = s.knots.get(s.degree + 1..s.control.len()).unwrap_or_default();
            watch.watched(inner).copied().filter(|&t| t > lo && t < hi).collect()
        }
        Curve::Polyline(p) => watch.watched(1..p.len().saturating_sub(1)).map(|i| i as f64).filter(|&t| t > lo && t < hi).collect(),
        _ => Vec::new(),
    };
    v.dedup();
    if b < a {
        v.reverse();
    }
    v
}

// ---- B-splines ----

/// The span i (degree p, n control points) with knots[i] ≤ t < knots[i + 1], the last non-empty one at the end.
pub fn span(k: &[f64], p: usize, n: usize, t: f64) -> usize {
    let (mut lo, mut hi) = (p, n - 1);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if k[mid] <= t {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if k[lo] >= k[lo + 1] {
        // an empty span (t at a repeated last knot): the one that ends where the repeats begin
        let before = k[p..lo].partition_point(|&x| x < k[lo]);
        lo = p + before.saturating_sub(1);
    }
    lo
}

/// The non-zero basis functions of degree p at t in span i, N_{i−p..=i} (de Boor–Cox, as The NURBS Book's A2.2).
pub fn basis(k: &[f64], i: usize, t: f64, p: usize) -> [f64; BASIS] {
    let (mut n, mut left, mut right) = ([0.0; BASIS], [0.0; BASIS], [0.0; BASIS]);
    n[0] = 1.0;
    for j in 1..=p {
        left[j] = t - k[i + 1 - j];
        right[j] = k[i + j] - t;
        let mut saved = 0.0;
        for r in 0..j {
            let den = right[r + 1] + left[j - r];
            let temp = if den != 0.0 { n[r] / den } else { 0.0 };
            n[r] = saved + right[r + 1] * temp;
            saved = left[j - r] * temp;
        }
        n[j] = saved;
    }
    n
}

/// The basis functions and their derivatives: N′_{j,p} = p (N_{j,p−1} / (u_{j+p} − u_j) − N_{j+1,p−1} / (u_{j+p+1} − u_{j+1})).
pub fn basis_d(k: &[f64], i: usize, t: f64, p: usize) -> ([f64; BASIS], [f64; BASIS]) {
    let n = basis(k, i, t, p);
    let mut d = [0.0; BASIS];
    if p == 0 {
        return (n, d);
    }
    let low = basis(k, i, t, p - 1);
    for kk in 0..=p {
        let j = i - p + kk;
        let mut v = 0.0;
        if kk >= 1 {
            let den = k[j + p] - k[j];
            if den != 0.0 {
                v += low[kk - 1] / den;
            }
        }
        if kk < p {
            let den = k[j + p + 1] - k[j + 1];
            if den != 0.0 {
                v -= low[kk] / den;
            }
        }
        d[kk] = p as f64 * v;
    }
    (n, d)
}

/// Whether a B-spline's degree, knots and points fit together (so that indexing them cannot fail).
pub fn fits(p: usize, n: usize, knots: &[f64]) -> bool {
    p + 1 < BASIS && n > p && knots.len() == n + p + 1 && knots[n] > knots[p]
}

/// A B-spline curve's point at `t`, held to its range: [`bspline_at`]'s, without the derivative.
fn bspline_point(b: &BSplineCurve, t: f64) -> Option<V3> {
    let (p, n, k) = (b.degree, b.control.len(), &b.knots);
    if !fits(p, n, k) || !t.is_finite() {
        return None;
    }
    let t = t.clamp(k[p], k[n]);
    let i = span(k, p, n, t);
    let nb = basis(k, i, t, p);
    let base = *b.control.get(i - p)?;
    let (mut a, mut w) = ([0.0; 3], 0.0);
    for (j, nj) in nb.iter().take(p + 1).enumerate() {
        let idx = i - p + j;
        let wt = match &b.weights {
            Some(ws) => *ws.get(idx)?,
            None => 1.0,
        };
        a = add(a, scale(sub(*b.control.get(idx)?, base), nj * wt));
        w += nj * wt;
    }
    (w > 0.0).then(|| add(base, scale(a, 1.0 / w)))
}

/// A B-spline curve's point and derivative at `t`, held to its range.
pub fn bspline_at(b: &BSplineCurve, t: f64) -> Option<(V3, V3)> {
    let (p, n, k) = (b.degree, b.control.len(), &b.knots);
    if !fits(p, n, k) || !t.is_finite() {
        return None;
    }
    let t = t.clamp(k[p], k[n]);
    let i = span(k, p, n, t);
    let (nb, db) = basis_d(k, i, t, p);
    // relative to the span's first point: the derivative's terms are large (N′ ~ 1/knot spacing) and cancel, so
    // they are kept to the span's size rather than the coordinates' (the basis sums to 1, its derivative to 0)
    let base = *b.control.get(i - p)?;
    let (mut a, mut ad, mut w, mut wd) = ([0.0; 3], [0.0; 3], 0.0, 0.0);
    for j in 0..=p {
        let idx = i - p + j;
        let wt = match &b.weights {
            Some(ws) => *ws.get(idx)?,
            None => 1.0,
        };
        let c = sub(*b.control.get(idx)?, base);
        a = add(a, scale(c, nb[j] * wt));
        ad = add(ad, scale(c, db[j] * wt));
        w += nb[j] * wt;
        wd += db[j] * wt;
    }
    if !(w > 0.0) {
        return None;
    }
    let pt = scale(a, 1.0 / w);
    Some((add(base, pt), scale(sub(ad, scale(pt, wd)), 1.0 / w)))
}

/// A B-spline surface's point and its derivatives along u and v.
pub fn bspline_surface_at(s: &BSplineSurface, u: f64, v: f64) -> Option<(V3, V3, V3)> {
    let (p, q) = (s.u_degree, s.v_degree);
    let (n, m) = (s.control.len(), s.control.first()?.len());
    if !fits(p, n, &s.u_knots) || !fits(q, m, &s.v_knots) || !u.is_finite() || !v.is_finite() {
        return None;
    }
    let u = u.clamp(s.u_knots[p], s.u_knots[n]);
    let v = v.clamp(s.v_knots[q], s.v_knots[m]);
    let (i, j) = (span(&s.u_knots, p, n, u), span(&s.v_knots, q, m, v));
    let (nu, du) = basis_d(&s.u_knots, i, u, p);
    let (nv, dv) = basis_d(&s.v_knots, j, v, q);
    let base = *s.control.get(i - p)?.get(j - q)?;
    let (mut a, mut au, mut av) = ([0.0; 3], [0.0; 3], [0.0; 3]);
    let (mut w, mut wu, mut wv) = (0.0, 0.0, 0.0);
    for x in 0..=p {
        let row = s.control.get(i - p + x)?;
        for y in 0..=q {
            let c = sub(*row.get(j - q + y)?, base);
            let wt = match &s.weights {
                Some(ws) => *ws.get(i - p + x)?.get(j - q + y)?,
                None => 1.0,
            };
            let (b, bu, bv) = (nu[x] * nv[y] * wt, du[x] * nv[y] * wt, nu[x] * dv[y] * wt);
            a = add(a, scale(c, b));
            au = add(au, scale(c, bu));
            av = add(av, scale(c, bv));
            w += b;
            wu += bu;
            wv += bv;
        }
    }
    if !(w > 0.0) {
        return None;
    }
    let pt = scale(a, 1.0 / w);
    Some((add(base, pt), scale(sub(au, scale(pt, wu)), 1.0 / w), scale(sub(av, scale(pt, wv)), 1.0 / w)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The nearest point's parameter with every span sampled.
    fn by_all_spans(c: &BSplineCurve, p: V3) -> Option<f64> {
        let (t0, t1) = (c.knots[c.degree], c.knots[c.control.len()]);
        let mut knots = c.knots[c.degree..=c.control.len()].to_vec();
        knots.dedup();
        let mut ts: Vec<f64> = knots.windows(2).flat_map(|w| (0..8).map(|i| w[0] + (w[1] - w[0]) * f64::from(i) / 8.0)).collect();
        ts.push(t1);
        let dist = |t: f64| bspline_at(c, t).map_or(f64::INFINITY, |(q, _)| norm(sub(q, p)));
        let i = (0..ts.len()).min_by(|&i, &j| dist(ts[i]).total_cmp(&dist(ts[j])))?;
        let (mut lo, mut hi) = (ts[i.saturating_sub(1)], ts[(i + 1).min(ts.len() - 1)]);
        let g = 0.5 * (5f64.sqrt() - 1.0);
        for _ in 0..80 {
            let (x1, x2) = (hi - g * (hi - lo), lo + g * (hi - lo));
            if dist(x1) < dist(x2) { hi = x2 } else { lo = x1 }
        }
        let mut t = 0.5 * (lo + hi);
        for _ in 0..4 {
            let (q, d) = bspline_at(c, t)?;
            if !(dot(d, d) > 0.0) {
                break;
            }
            let next = (t - dot(sub(q, p), d) / dot(d, d)).clamp(t0, t1);
            if dist(next) <= dist(t) {
                t = next;
            }
        }
        Some(t)
    }

    /// A closed edge whose vertex is its curve's own start, or a hair beside it, runs the curve in one piece either way, so
    /// that the corner there is on no way from one point of it to the next. From a vertex elsewhere it runs across the start.
    #[test]
    fn a_closed_edge_from_its_curves_start_runs_in_one_piece() {
        // a drop, its tip at the start
        let control = vec![[0.0; 3], [2.0, 1.0, 0.0], [4.0, 1.0, 0.0], [4.0, -1.0, 0.0], [2.0, -1.0, 0.0], [0.0; 3]];
        let curve = BSplineCurve { degree: 3, control, weights: None, knots: vec![0.0, 0.0, 0.0, 0.0, 0.3, 0.7, 1.0, 1.0, 1.0, 1.0] };
        let on = |t: f64| bspline_at(&curve, t).expect("a point of the curve").0;
        for (t, whole) in [(0.0, true), (1e-14, true), (1.0 - 1e-14, true), (1e-6, false), (0.4, false)] {
            for same_sense in [true, false] {
                let edge = Edge { start: 0, end: 0, curve: Curve::BSpline(curve.clone()), same_sense };
                let model = Model { vertices: vec![on(t)], edges: vec![edge.clone()], ..Model::default() };
                let spans = run(&model, &edge, &edge.curve, &Watch::none()).expect("a run");
                let ends = if same_sense { (0.0, 1.0) } else { (1.0, 0.0) };
                assert_eq!(spans.len(), if whole { 1 } else { 2 }, "{t}, {same_sense}: {spans:?}");
                assert!(!whole || spans == [ends], "{t}, {same_sense}: {spans:?}");
            }
        }
    }

    /// An edge from or to a vertex beside its closed curve's start by a rounding runs in one piece, whichever side of the
    /// start the vertex is on; from one farther before the start in two, and a short edge across it too.
    #[test]
    fn an_edge_to_a_vertex_beside_its_closed_curves_start_has_no_hair_of_a_piece() {
        let round = |i: usize| {
            let (sin, cos) = (std::f64::consts::TAU * (i % 24) as f64 / 24.0).sin_cos();
            [5.0 * cos, 3.0 * sin, 0.0]
        };
        let knots: Vec<f64> = [0.0; 3].into_iter().chain((0..=22).map(|i| f64::from(i) / 22.0)).chain([1.0; 3]).collect();
        let curve = BSplineCurve { degree: 3, control: (0..=24).map(round).collect(), weights: None, knots };
        let on = |t: f64| bspline_at(&curve, t.rem_euclid(1.0)).expect("a point of the curve").0;
        for (from, to, pieces) in
            [(-1e-11, 0.3, 1), (0.3, 1.0 + 1e-11, 1), (1e-11, 0.3, 1), (0.3, 1.0 - 1e-11, 1), (-1e-4, 0.3, 2), (0.7, 1.3, 2), (-1e-11, 1e-11, 2)]
        {
            for same_sense in [true, false] {
                let (start, end) = if same_sense { (0, 1) } else { (1, 0) };
                let edge = Edge { start, end, curve: Curve::BSpline(curve.clone()), same_sense };
                let model = Model { vertices: vec![on(from), on(to)], edges: vec![edge.clone()], ..Model::default() };
                let spans = run(&model, &edge, &edge.curve, &Watch::none()).expect("a run");
                let long: f64 = spans.iter().map(|(a, b)| (b - a).abs()).sum();
                assert_eq!(spans.len(), pieces, "from {from} to {to}, {same_sense}: {spans:?}");
                assert!((long - (to - from)).abs() < 1e-10, "from {from} to {to}, {same_sense}: {spans:?}");
            }
        }
    }

    /// The spans passed over change nothing: on winding curves of each degree, with knots repeated and with weights, the
    /// nearest point of points on the curve, beside it and far off is the one that sampling every span finds, to the bit.
    #[test]
    fn a_span_too_far_to_matter_changes_no_nearest_point() {
        let mut seed = 7u64;
        let mut any = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        for degree in 1..=5 {
            for (weighted, repeated) in [(false, false), (false, true), (true, false), (true, true)] {
                let n = 40 + degree;
                let winding = |i: usize, r: f64| [(0.4 * i as f64).cos() * (5.0 + r), (0.4 * i as f64).sin() * 5.0, 0.3 * i as f64 + r];
                let control: Vec<V3> = (0..n).map(|i| winding(i, any())).collect();
                let mut knots = vec![0.0; degree + 1];
                for i in 1..n - degree {
                    let last = knots[knots.len() - 1];
                    knots.push(if repeated && i % 7 == 0 { last } else { last + 0.1 + any() });
                }
                let end = knots[knots.len() - 1] + 1.0;
                knots.extend(vec![end; degree + 1]);
                let weights = weighted.then(|| (0..n).map(|_| 0.2 + any()).collect());
                let c = BSplineCurve { degree, control, weights, knots };
                for k in 0..60 {
                    let on = bspline_at(&c, any() * end).expect("a point of the curve").0;
                    let by = [0.0, 1e-7, 0.5, 200.0][k % 4];
                    let p = [0, 1, 2].map(|i| on[i] + by * (any() - 0.5));
                    let t = param(&Curve::BSpline(c.clone()), p, &Watch::none());
                    assert_eq!(t.map(f64::to_bits), by_all_spans(&c, p).map(f64::to_bits), "degree {degree}, {weighted}, {repeated}, {p:?}");
                }
            }
        }
    }

    /// A point of a closed spline a hair before its start, or after it, is found where it is: the sample nearest to it is the
    /// start, which is the end as well.
    #[test]
    fn a_point_beside_the_start_of_a_closed_spline_is_on_it() {
        let round = |i: usize| {
            let (sin, cos) = (std::f64::consts::TAU * (i % 24) as f64 / 24.0).sin_cos();
            [5.0 * cos, 3.0 * sin, 0.4 * (2.0 * cos * cos - 1.0)]
        };
        let control: Vec<V3> = (0..=24).map(round).collect();
        let knots: Vec<f64> = [0.0; 3].into_iter().chain((0..=22).map(|i| f64::from(i) / 22.0)).chain([1.0; 3]).collect();
        let c = BSplineCurve { degree: 3, control, weights: None, knots };
        for t in [1e-9, 1e-7, 1e-5, 1e-3, 1.0 - 1e-3, 1.0 - 1e-5, 1.0 - 1e-7, 1.0 - 1e-9, 0.0, 1.0] {
            let p = bspline_at(&c, t).expect("a point of the curve").0;
            let found = param(&Curve::BSpline(c.clone()), p, &Watch::none()).expect("a point near it");
            let off = norm(sub(bspline_at(&c, found).expect("a point of the curve").0, p));
            assert!(off < 1e-12, "the point at {t} is found at {found}, {off} from it");
        }
    }
}
