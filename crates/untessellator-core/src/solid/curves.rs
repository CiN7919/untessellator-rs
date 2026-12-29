//! A solid's curves followed: their points, their parameters, the run of an edge along its curve, and what else the
//! checks and an outside measure of the solid share (a box, wrapped angles, directions to look from).

use super::super::geom::{V3, add, cross, dot, norm, normalize, scale, sub};
use super::super::watch::{Watch, vec_bytes};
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
            let mut held = watch.charge("a curve's points");
            let mut ts = Vec::new();
            let mut knots = b.knots.get(b.degree..=b.control.len())?.to_vec();
            knots.dedup();
            for (k, w) in watch.watched(knots.windows(2).enumerate()) {
                held.at(k, || vec_bytes(&ts) + vec_bytes(&knots));
                for i in 0..8 {
                    ts.push(w[0] + (w[1] - w[0]) * i as f64 / 8.0);
                }
            }
            ts.push(t1);
            if held.set(vec_bytes(&ts) + vec_bytes(&knots)) {
                return None;
            }
            nearest(c, p, &ts, t0, t1, watch)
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

/// The parameter in [t0, t1] nearest p: the best of the samples `ts`, narrowed by golden section between its
/// neighbours, then polished by Newton's steps on (C − p)·C′.
pub fn nearest(c: &Curve, p: V3, ts: &[f64], t0: f64, t1: f64, watch: &Watch) -> Option<f64> {
    let dist = |t: f64| at(c, t).map_or(f64::INFINITY, |(q, _)| norm(sub(q, p)));
    let (mut i, mut best) = (0, f64::INFINITY);
    for (k, &t) in watch.watched(ts.iter().enumerate()) {
        let d = dist(t);
        if d < best {
            (i, best) = (k, d);
        }
    }
    if !best.is_finite() || watch.stopped() {
        return None;
    }
    let (mut lo, mut hi) = (ts[i.saturating_sub(1)], ts[(i + 1).min(ts.len() - 1)]);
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
        let (q, d) = at(c, t)?;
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
/// in pieces where a closed curve is run across its own start. A closed edge (from a vertex round to it) runs the
/// whole curve.
pub fn run(m: &Model, e: &Edge, c: &Curve, watch: &Watch) -> Result<Vec<(f64, f64)>, String> {
    if let Curve::Unread(_) = c {
        return Err(format!("an edge on a {} (not read)", c.type_name()));
    }
    let (ps, pe) = (*m.vertices.get(e.start).ok_or("a vertex not read")?, *m.vertices.get(e.end).ok_or("a vertex not read")?);
    let bad = || format!("an edge whose vertices cannot be placed on its {}", c.type_name());
    let (ts, te) = (param(c, ps, watch).ok_or_else(bad)?, param(c, pe, watch).ok_or_else(bad)?);
    let same = e.start == e.end || norm(sub(ps, pe)) <= 1e-12 * (1.0 + norm(ps).max(norm(pe)));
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
            if same && round {
                if fwd { vec![(ts, t1), (t0, ts)] } else { vec![(ts, t0), (t1, ts)] }
            } else if same {
                if fwd { vec![(t0, t1)] } else { vec![(t1, t0)] }
            } else if (te >= ts) == fwd || !round {
                vec![(ts, te)]
            } else if fwd {
                vec![(ts, t1), (t0, te)]
            } else {
                vec![(ts, t0), (t1, te)]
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
