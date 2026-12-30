//! A face's loops in its surface's parameters ([`Chart`]): which way they run, whether they bound a region, and
//! whether that region holds a point.

use super::super::geom::{V3, cross, dot, norm, perp, scale, sub};
use super::super::hashing::HashMap;
use super::super::watch::{Watch, map_bytes, vec_bytes};
use super::Surface;
use super::curves::{directions, wrap};
use super::surfaces::{apex, polar};
use std::collections::BTreeMap;
use std::f64::consts::TAU;

/// A loop whose polygon holds less than this times its perimeter squared has no area to judge its direction by.
const SLIT: f64 = 1e-10;

/// A surface's parameters (u, v), their normal u × v the surface's own.
pub(super) enum Map {
    Plane {
        o: V3,
        x: V3,
        y: V3,
    },
    /// u round the axis, v along it.
    Cylinder {
        o: V3,
        a: V3,
        x: V3,
        y: V3,
    },
    /// u round the axis, v the height from the apex along it, on the side the axis points to; on the other side
    /// (`far`) both negated (the same chart turned half round), so that v grows away from the apex on either.
    Cone {
        apex: V3,
        a: V3,
        x: V3,
        y: V3,
        far: bool,
    },
    /// The sphere seen from the point opposite z, onto the plane across z (stereographic: it keeps the sense of a
    /// loop seen from outside); z is chosen with that point far from the loops, so no loop comes near it.
    Sphere {
        c: V3,
        x: V3,
        y: V3,
        z: V3,
    },
    /// A sphere's own parameters: u round its axis, v the latitude.
    Globe {
        c: V3,
        a: V3,
        x: V3,
        y: V3,
    },
    /// u round the axis, v round the tube (a torus whose tube stays clear of its axis).
    Torus {
        c: V3,
        a: V3,
        x: V3,
        y: V3,
        major: f64,
    },
    /// A torus whose tube reaches its axis, one of its two parts: the outer one, between the two points where the
    /// tube meets the axis, or the inner one (`lemon`), the spindle between them. u round the axis, v round the
    /// tube's centre (for the inner part the one across the axis, so that v grows along the axis on both); each part
    /// is closed as a sphere is, those two points its poles.
    Spindle {
        c: V3,
        a: V3,
        x: V3,
        y: V3,
        major: f64,
        minor: f64,
        lemon: bool,
    },
}

/// Which part of a torus whose tube reaches its axis a point of it (as `polar` gives it) lies on: positive on the
/// inner one (the tube's radius from the tube's centre across the axis), negative on the outer one, nothing where
/// they meet on the axis.
fn spindle_part((rho, _, z): (f64, V3, f64), major: f64, minor: f64) -> f64 {
    ((rho - major).powi(2) + z * z - minor * minor).abs() - ((rho + major).powi(2) + z * z - minor * minor).abs()
}

impl Map {
    /// The chart of a face on the surface, its loops through `pts`; None for a surface with no chart here.
    pub(super) fn of(s: &Surface, pts: &[V3], tol: f64, watch: &Watch) -> Option<Map> {
        match s {
            Surface::Plane { frame } => Some(Map::Plane { o: frame.origin, x: frame.ref_dir, y: cross(frame.axis, frame.ref_dir) }),
            Surface::Cylinder { frame, radius } if *radius > 0.0 => {
                Some(Map::Cylinder { o: frame.origin, a: frame.axis, x: frame.ref_dir, y: cross(frame.axis, frame.ref_dir) })
            }
            Surface::Cone { frame, .. } => {
                let q = apex(s)?;
                // the side most of the loops' points lie on (a face on both is a defect of its own)
                let (mut near, mut far) = (0usize, 0usize);
                for &p in watch.watched(pts) {
                    let t = dot(sub(p, q), frame.axis);
                    if t > tol {
                        near += 1;
                    } else if t < -tol {
                        far += 1;
                    }
                }
                if near > 0 && far > 0 {
                    return None;
                }
                Some(Map::Cone { apex: q, a: frame.axis, x: frame.ref_dir, y: cross(frame.axis, frame.ref_dir), far: far > 0 })
            }
            Surface::Sphere { frame, radius } if *radius > 0.0 => {
                let mut best = ([0.0, 0.0, 1.0], -1.0);
                for z in directions() {
                    let pole = sub(frame.origin, scale(z, *radius));
                    let clear = watch.watched(pts).map(|&p| norm(sub(p, pole))).fold(f64::INFINITY, f64::min);
                    if clear > best.1 {
                        best = (z, clear);
                    }
                }
                let x = perp(best.0);
                Some(Map::Sphere { c: frame.origin, x, y: cross(best.0, x), z: best.0 })
            }
            Surface::Torus { frame, major, minor } if *major > *minor && *minor > 0.0 => {
                Some(Map::Torus { c: frame.origin, a: frame.axis, x: frame.ref_dir, y: cross(frame.axis, frame.ref_dir), major: *major })
            }
            Surface::Torus { frame, major, minor } if *major >= 0.0 && *minor > 0.0 => {
                // the part the loops lie on
                let side = |p: V3| spindle_part(polar(p, frame.origin, frame.axis), *major, *minor);
                let clear = 1e-9 * (major + minor) * (major + minor);
                let lemon = watch.watched(pts).any(|&p| side(p) > clear) && !watch.watched(pts).any(|&p| side(p) < -clear);
                Some(Map::Spindle {
                    c: frame.origin,
                    a: frame.axis,
                    x: frame.ref_dir,
                    y: cross(frame.axis, frame.ref_dir),
                    major: *major,
                    minor: *minor,
                    lemon,
                })
            }
            _ => None,
        }
    }

    /// Which of u and v go round (by a whole turn).
    pub(super) fn periodic(&self) -> [bool; 2] {
        match self {
            Map::Plane { .. } | Map::Sphere { .. } => [false, false],
            Map::Cylinder { .. } | Map::Cone { .. } | Map::Globe { .. } | Map::Spindle { .. } => [true, false],
            Map::Torus { .. } => [true, true],
        }
    }

    /// Whether the surface goes on without end (so a face on it is bounded: the far end is outside it).
    fn unbounded(&self) -> bool {
        matches!(self, Map::Plane { .. } | Map::Cylinder { .. } | Map::Cone { .. })
    }

    /// Whether p, a point of the surface, is on the part of it the chart is of: a cone's side of its apex, the outer
    /// or inner part of a torus whose tube reaches its axis.
    fn on(&self, p: V3) -> bool {
        match *self {
            Map::Cone { apex, a, far, .. } => (dot(sub(p, apex), a) < 0.0) == far,
            Map::Spindle { c, a, major, minor, lemon, .. } => (spindle_part(polar(p, c, a), major, minor) > 0.0) == lemon,
            _ => true,
        }
    }

    /// (u, v) of p; u is None at a pole, where it has no value: within `near` of a cone's apex or a globe's axis.
    pub(super) fn uv(&self, p: V3, near: f64) -> (Option<f64>, f64) {
        match *self {
            Map::Plane { o, x, y } => (Some(dot(sub(p, o), x)), dot(sub(p, o), y)),
            Map::Cylinder { o, a, x, y } => {
                let d = sub(p, o);
                (Some(dot(d, y).atan2(dot(d, x))), dot(d, a))
            }
            Map::Cone { apex, a, x, y, far } => {
                let d = sub(p, apex);
                let (rx, ry, t) = (dot(d, x), dot(d, y), dot(d, a));
                let sg = if far { -1.0 } else { 1.0 };
                ((rx.hypot(ry) > near).then(|| sg * ry.atan2(rx)), sg * t)
            }
            Map::Sphere { c, x, y, z } => {
                let d = sub(p, c);
                let n = norm(d);
                let w = n + dot(d, z);
                if !(w > 1e-12 * n) {
                    return (None, 0.0);
                }
                (Some(dot(d, x) / w), dot(d, y) / w)
            }
            Map::Globe { c, a, x, y } => {
                let d = sub(p, c);
                let (rx, ry) = (dot(d, x), dot(d, y));
                let rho = rx.hypot(ry);
                ((rho > near).then(|| ry.atan2(rx)), dot(d, a).atan2(rho))
            }
            Map::Torus { c, a, x, y, major } => {
                let d = sub(p, c);
                let (rx, ry) = (dot(d, x), dot(d, y));
                (Some(ry.atan2(rx)), dot(d, a).atan2(rx.hypot(ry) - major))
            }
            Map::Spindle { c, a, x, y, major, lemon, .. } => {
                let d = sub(p, c);
                let (rx, ry) = (dot(d, x), dot(d, y));
                let rho = rx.hypot(ry);
                ((rho > near).then(|| ry.atan2(rx)), dot(d, a).atan2(if lemon { rho + major } else { rho - major }))
            }
        }
    }
}

/// A loop in a chart: its points in turn (the last joins the first, moved by the loop's turns), run with the face on
/// their left and unwrapped.
pub(super) struct Poly {
    /// Which of the face's bounds it is.
    pub(super) bound: usize,
    pub(super) pts: Vec<[f64; 2]>,
    /// The same points in space.
    pub(super) space: Vec<V3>,
    /// The edge each step (from point i to the next) belongs to.
    pub(super) edge: Vec<usize>,
    /// Its turns round u and v.
    pub(super) wind: [i32; 2],
    /// A point of it in space, and its length.
    pub(super) at: V3,
    pub(super) extent: f64,
    /// The box round its points.
    pub(super) lo: [f64; 2],
    pub(super) hi: [f64; 2],
    /// Of each RUN steps in turn, how far they reach along u ([`runs`]).
    pub(super) runs: Vec<[f64; 2]>,
}

/// The steps in a run: a line along v is held against a run's reach along u before its steps.
const RUN: usize = 32;

/// How far along u each RUN steps of a loop reach, from its points and its turns: none for a loop of two runs or fewer,
/// whose steps are soon gone through.
pub(super) fn runs(pts: &[[f64; 2]], wind: [i32; 2], watch: &Watch) -> Vec<[f64; 2]> {
    let (Some(first), true) = (pts.first(), pts.len() > 2 * RUN) else { return Vec::new() };
    let end = first[0] + TAU * f64::from(wind[0]);
    let of = |r: usize| {
        // its steps' points, and the far end of its last
        let from = r * RUN;
        let points = pts.get(from..(from + RUN + 1).min(pts.len())).unwrap_or_default();
        let us = points.iter().map(|p| p[0]).chain((from + RUN >= pts.len()).then_some(end));
        us.fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], u| [lo.min(u), hi.max(u)])
    };
    watch.indices(pts.len().div_ceil(RUN)).map(of).collect()
}

/// A loop's points in a map, unwrapped (each parameter that goes round follows on from the last point's), the edge of
/// each step, and its turns round u and v from its last point back to its first. At a pole u has no value: the loop
/// comes to it at the angle it had and leaves at the next point's (a point more, on the pole), and the pole takes up
/// the loop's turns round u, so a loop through a pole always closes. None for a loop with no two points in turn off a
/// pole, or once the watch says to stop.
#[allow(clippy::type_complexity, reason = "the polygon, its points in space, its steps' edges, its turns")]
pub(super) fn lift(map: &Map, ps: &[V3], es: &[usize], near: f64, watch: &Watch) -> Option<(Vec<[f64; 2]>, Vec<V3>, Vec<usize>, [i32; 2])> {
    let per = map.periodic();
    let n = ps.len();
    let raw: Vec<(Option<f64>, f64)> = watch.map(ps, |&p| map.uv(p, near));
    if watch.stopped() {
        return None;
    }
    // begun at a point off a pole that follows another such, so that every pole lies inside the run
    let first = watch.indices(n).find(|&i| raw[i].0.is_some() && raw[(i + n - 1) % n].0.is_some())?;
    let step = |d: f64, k: usize| if per[k] { wrap(d) } else { d };
    let (mut out, mut edges): (Vec<[f64; 2]>, Vec<usize>) = (Vec::with_capacity(n + 2), Vec::with_capacity(n + 2));
    let mut space: Vec<V3> = Vec::with_capacity(n + 2);
    let mut before = (raw[first].0?, raw[first].1);
    let mut leaves: Option<usize> = None;
    let mut on_pole = false;
    for k in watch.indices(n) {
        let i = (first + k) % n;
        let (u, v) = raw[i];
        let Some(&last) = out.last() else {
            out.push([before.0, v]);
            space.push(ps[i]);
            edges.push(es[i]);
            continue;
        };
        let lv = last[1] + step(v - before.1, 1);
        match u {
            None => {
                out.push([last[0], lv]);
                space.push(ps[i]);
                on_pole = true;
            }
            Some(u) => {
                let lu = last[0] + step(u - before.0, 0);
                if on_pole {
                    out.push([lu, last[1]]);
                    space.push(ps[(i + n - 1) % n]);
                    edges.push(es[(i + n - 1) % n]);
                    leaves = leaves.or(Some(out.len() - 1));
                    on_pole = false;
                }
                out.push([lu, lv]);
                space.push(ps[i]);
                before.0 = u;
            }
        }
        before.1 = v;
        edges.push(es[i]);
    }
    if watch.stopped() {
        return None;
    }
    let (end, start) = (*out.last()?, *out.first()?);
    let close = |k: usize, raw_step: f64| if per[k] { ((end[k] + wrap(raw_step) - start[k]) / TAU).round() as i32 } else { 0 };
    let mut wind = [close(0, raw[first].0? - before.0), close(1, raw[first].1 - before.1)];
    if wind[0] != 0
        && let Some(k) = leaves
    {
        for q in watch.watched(out.iter_mut().skip(k)) {
            q[0] -= TAU * f64::from(wind[0]);
        }
        wind[0] = 0;
    }
    Some((out, space, edges, wind))
}

/// A face in its surface's parameters.
pub(super) struct Chart {
    pub(super) map: Map,
    pub(super) per: [bool; 2],
    pub(super) polys: Vec<Poly>,
    /// The loops' count at a point of the face, once they are found to bound one (`judge`).
    pub(super) inside: Option<i32>,
}

/// Where a line the counts are taken along ends, on a surface that goes round both ways: a parallel and a meridian.
const CUT: [f64; 2] = [0.7366, 2.1543];
/// A loop is tested at up to this many of its steps, spread along it; the count most of them give is taken (edges
/// that cross each other within the tolerance leave small lobes where a single step's count is not the loop's).
const TESTS: usize = 7;

impl Chart {
    /// A step's far end: the next point, or the first moved by the loop's turns.
    fn next(poly: &Poly, i: usize) -> [f64; 2] {
        if i + 1 < poly.pts.len() {
            poly.pts[i + 1]
        } else {
            [poly.pts[0][0] + TAU * f64::from(poly.wind[0]), poly.pts[0][1] + TAU * f64::from(poly.wind[1])]
        }
    }

    /// How many times each loop goes round p: for each, the sum over its steps that a line from p crosses of +1
    /// where the step has p on its left, −1 on its right. The line runs from p along +v without end; so does one
    /// from each copy of p a whole turn of u or v away, for a loop that does not wind round (its polygon closes, and
    /// holds p where it holds a copy of it: only copies in its box need be asked, and a p with none there is
    /// outside it). For a loop that winds round a surface closed both ways no line is
    /// without end: it runs to the parallel `CUT`, then along that parallel (+u) to the meridian `CUT`, so that the
    /// counts of two points differ as the loop's turns between them do. `skip`: a step left out of the line along
    /// +v (the one p lies on).
    fn winds(&self, p: [f64; 2], skip: Option<(usize, usize)>, watch: &Watch) -> Vec<i32> {
        // the whole turns k for which x + k turns lies in [lo, hi)
        let lifts = |x: f64, lo: f64, hi: f64, round: bool| -> (i64, i64) {
            if !round {
                return if x >= lo && x < hi { (0, 1) } else { (0, 0) };
            }
            if !(hi > lo) || !(hi - lo).is_finite() || !x.is_finite() {
                return (0, 0);
            }
            let k0 = ((lo - x) / TAU).ceil() as i64;
            let k1 = ((hi - x) / TAU).ceil() as i64;
            (k0, k1.clamp(k0, k0 + 8))
        };
        // x and its copies whole turns away (where it goes round) that lie within lo..=hi
        let copies = |x: f64, lo: f64, hi: f64, round: bool, out: &mut Vec<f64>| {
            out.clear();
            if !round {
                if x >= lo && x <= hi {
                    out.push(x);
                }
            } else if hi >= lo && (hi - lo).is_finite() && x.is_finite() {
                let k0 = ((lo - x) / TAU).ceil();
                out.extend((0..8).map(|k| x + TAU * (k0 + f64::from(k))).take_while(|&c| c <= hi));
            }
        };
        let (mut us, mut vs) = (Vec::new(), Vec::new());
        let mut out = vec![0i32; self.polys.len()];
        for (li, poly) in watch.watched(self.polys.iter().enumerate()) {
            let n = poly.pts.len();
            let steps = |r: usize| r * RUN..((r + 1) * RUN).min(n);
            if poly.wind == [0, 0] {
                // a loop that does not wind round: it holds p where it holds a copy of p, all of them in its box;
                // each line along +v from one crosses the steps over that copy's u and above its v
                copies(p[0], poly.lo[0], poly.hi[0], self.per[0], &mut us);
                copies(p[1], poly.lo[1], poly.hi[1], self.per[1], &mut vs);
                if us.is_empty() || vs.is_empty() {
                    continue;
                }
                let over = |[lo, hi]: [f64; 2]| us.iter().any(|&u| u >= lo && u < hi);
                for i in watch.watched(0..n.div_ceil(RUN)).filter(|&r| poly.runs.get(r).is_none_or(|&x| over(x))).flat_map(steps) {
                    let (a, b) = (poly.pts[i], Chart::next(poly, i));
                    let (lo, hi) = (a[0].min(b[0]), a[0].max(b[0]));
                    if !(hi > lo) || skip == Some((li, i)) {
                        continue;
                    }
                    for &u in us.iter().filter(|&&u| u >= lo && u < hi) {
                        let v = a[1] + (b[1] - a[1]) * (u - a[0]) / (b[0] - a[0]);
                        let times = vs.iter().filter(|&&c| c <= v).count() as i32;
                        out[li] += times * if b[0] > a[0] { -1 } else { 1 };
                    }
                }
                continue;
            }
            let both = self.per[1];
            let top = if both { CUT[1] + TAU * ((p[1] - CUT[1]) / TAU).ceil() } else { f64::INFINITY };
            let end = CUT[0] + TAU * ((p[0] - CUT[0]) / TAU).ceil();
            // on a surface closed both ways a step counts for the line along the parallel too, wherever it is along u
            let over = |[lo, hi]: [f64; 2]| {
                let (k0, k1) = lifts(p[0], lo, hi, self.per[0]);
                both || k1 > k0 || !(hi - lo).is_finite()
            };
            for i in watch.watched(0..n.div_ceil(RUN)).filter(|&r| poly.runs.get(r).is_none_or(|&x| over(x))).flat_map(steps) {
                let (a, b) = (poly.pts[i], Chart::next(poly, i));
                // the line along +v: steps over p's u (in any turn), above p (or a copy of it) and below the top
                let (lo, hi) = (a[0].min(b[0]), a[0].max(b[0]));
                if hi > lo && skip != Some((li, i)) {
                    let (k0, k1) = lifts(p[0], lo, hi, self.per[0]);
                    for k in k0..k1 {
                        let u = p[0] + TAU * k as f64;
                        let v = a[1] + (b[1] - a[1]) * (u - a[0]) / (b[0] - a[0]);
                        let times = if both {
                            let (j0, j1) = lifts(v, p[1], top, true);
                            j1 - j0
                        } else {
                            i64::from(v >= p[1])
                        };
                        out[li] += times as i32 * if b[0] > a[0] { -1 } else { 1 };
                    }
                }
                // then along the parallel at the top, from p's u to the end: steps over that v, in any turn
                if both {
                    let (lo, hi) = (a[1].min(b[1]), a[1].max(b[1]));
                    if hi > lo {
                        let (j0, j1) = lifts(top, lo, hi, true);
                        for j in j0..j1 {
                            let v = top + TAU * j as f64;
                            let u = a[0] + (b[0] - a[0]) * (v - a[1]) / (b[1] - a[1]);
                            let (k0, k1) = lifts(u, p[0], end, true);
                            out[li] += (k1 - k0) as i32 * if b[1] > a[1] { 1 } else { -1 };
                        }
                    }
                }
            }
        }
        out
    }

    /// The loops that run against the face, and `inside` set where none does. A loop is tested at points just on
    /// its left, beside the middle of some of its steps: its own count there says which way it runs (for a loop
    /// that does not wind round, the sign of the area it holds says so: 1 anticlockwise, 0 clockwise), the others'
    /// which loops hold it.
    /// With no loop winding round, on a surface without end or one closed both ways (where a face's region must lie
    /// within its outer loop), a loop held by an even number of others must run anticlockwise (the face inside it),
    /// by an odd number clockwise (a hole). On a surface without end with loops winding round, the counts must sum
    /// to 1 at every loop's left. Otherwise (a surface closed as a sphere is, or loops winding round a closed one)
    /// the face may be either side of a loop: the sums at every loop's left must be one value, and the loops where
    /// it is another (the fewer) run against the rest. A loop holding no area (a slit) is not judged. Also given
    /// back: the loops narrower than the tolerance, each with its mean width (judged all the same: as the file has
    /// them they run one way).
    pub(super) fn judge(&mut self, tol: f64, watch: &Watch) -> (Vec<usize>, Vec<(usize, f64)>) {
        let mut counted = watch.charge("a face's edge uses");
        let mut uses: HashMap<usize, usize> = HashMap::default();
        for p in watch.watched(&self.polys) {
            let mut seen: Vec<usize> = p.edge.clone();
            seen.sort_unstable();
            seen.dedup();
            for e in watch.watched(seen) {
                *uses.entry(e).or_default() += 1;
            }
            counted.set(map_bytes(&uses));
        }
        // (loop, its own count at its left, the others' counts there)
        let mut held = watch.charge("a face's loops held against each other");
        let mut seen: Vec<(usize, i32, Vec<i32>)> = Vec::new();
        let mut thin = Vec::new();
        for (li, poly) in watch.watched(self.polys.iter().enumerate()) {
            // each loop judged keeps a count for every loop, and up to TESTS more are held while it is
            if held.set((seen.len() + TESTS).saturating_mul(self.polys.len()).saturating_mul(size_of::<i32>())) {
                break;
            }
            let n = poly.pts.len();
            let still = poly.wind == [0, 0];
            let mut area = 0.0;
            if still {
                let mut around = 0.0;
                for i in watch.spans(n).flatten() {
                    let (a, b) = (poly.pts[i], Chart::next(poly, i));
                    area += a[0] * b[1] - a[1] * b[0];
                    around += (b[0] - a[0]).hypot(b[1] - a[1]);
                }
                if !(area.abs() > SLIT * around * around) {
                    continue;
                }
                // what it holds in space, as triangles from its first point, each counted the way it turns in the
                // parameters: under the tolerance times half its length, it is narrower than the tolerance
                let (q0, p0) = (poly.pts[0], poly.space[0]);
                let mut held = 0.0;
                for i in watch.watched(1..n.saturating_sub(1)) {
                    let turn = (poly.pts[i][0] - q0[0]) * (poly.pts[i + 1][1] - q0[1]) - (poly.pts[i][1] - q0[1]) * (poly.pts[i + 1][0] - q0[0]);
                    held += 0.5 * norm(cross(sub(poly.space[i], p0), sub(poly.space[i + 1], p0))) * turn.signum();
                }
                if held.abs() <= 0.5 * tol * poly.extent {
                    thin.push((li, 2.0 * held.abs() / poly.extent.max(f64::MIN_POSITIVE)));
                }
            }
            // in each stretch of it, its widest step along u of an edge the face uses once (a seam's two uses lie on
            // each other)
            let wide = |i: usize| (Chart::next(poly, i)[0] - poly.pts[i][0]).abs();
            let mut votes: Vec<(i32, Vec<i32>)> = Vec::new();
            for t in 0..TESTS.min(n) {
                let (from, to) = (t * n / TESTS.min(n), (t + 1) * n / TESTS.min(n));
                let Some(i) = watch
                    .watched(from..to)
                    .filter(|&i| uses.get(&poly.edge[i]) == Some(&1) && wide(i) > 0.0)
                    .max_by(|&i, &j| wide(i).total_cmp(&wide(j)))
                else {
                    continue;
                };
                let (a, b) = (poly.pts[i], Chart::next(poly, i));
                let mut w = self.winds([0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])], Some((li, i)), watch);
                // just left of a step run toward −u is below it: the line from there crosses the step
                let own = if still { i32::from(area > 0.0) } else { w[li] + i32::from(b[0] < a[0]) };
                w[li] = 0;
                votes.push((own, w));
            }
            // what most of them say
            let mut best: Option<(usize, usize)> = None;
            for (k, v) in votes.iter().enumerate() {
                if watch.ticks(v.1.len()) {
                    break;
                }
                let same = votes.iter().filter(|x| *x == v).count();
                if best.is_none_or(|b| same > b.0) {
                    best = Some((same, k));
                }
            }
            if let Some((_, k)) = best {
                let (own, w) = votes.swap_remove(k);
                seen.push((li, own, w));
            }
        }
        let winding = watch.watched(&self.polys).any(|p| p.wind != [0, 0]);
        let mut wrong = Vec::new();
        if !winding && (self.map.unbounded() || self.per == [true, true]) {
            for (li, own, others) in watch.watched(&seen) {
                let held = watch.watched(others).filter(|&&c| c != 0).count();
                if (*own == 1) != held.is_multiple_of(2) {
                    wrong.push(*li);
                }
            }
            self.inside = wrong.is_empty().then_some(1);
        } else {
            let sums: Vec<(usize, i32)> = watch.map(&seen, |(li, own, others)| (*li, own + watch.watched(others).sum::<i32>()));
            let value = if self.map.unbounded() {
                Some(1)
            } else {
                // the value most loops' lefts have (of two as many, that of the longer loops)
                let mut by: BTreeMap<i32, (usize, f64)> = BTreeMap::new();
                for &(li, s) in watch.watched(&sums) {
                    let x = by.entry(s).or_default();
                    *x = (x.0 + 1, x.1 + self.polys[li].extent);
                }
                by.into_iter().max_by(|a, b| a.1.0.cmp(&b.1.0).then(a.1.1.total_cmp(&b.1.1))).map(|x| x.0)
            };
            // with no loop to judge by (a whole sphere, or slits alone), the face is the whole surface
            let value = value.unwrap_or(0);
            wrong.extend(watch.watched(&sums).filter(|x| x.1 != value).map(|x| x.0));
            self.inside = wrong.is_empty().then_some(value);
        }
        (wrong, thin)
    }

    /// What its polygons hold.
    pub(super) fn bytes(&self, watch: &Watch) -> usize {
        let each = |p: &Poly| vec_bytes(&p.pts) + vec_bytes(&p.space) + vec_bytes(&p.edge) + vec_bytes(&p.runs);
        vec_bytes(&self.polys) + watch.watched(&self.polys).map(each).sum::<usize>()
    }

    /// Whether the face holds the point of its surface nearest p; None where that cannot be said (the loops bound no
    /// region, p at a pole of the chart).
    pub(super) fn holds(&self, p: V3, watch: &Watch) -> Option<bool> {
        let inside = self.inside?;
        if !self.map.on(p) {
            return Some(false);
        }
        let (u, v) = self.map.uv(p, 0.0);
        let q = [u?, v];
        if !(q[0].is_finite() && q[1].is_finite()) {
            return None;
        }
        Some(watch.watched(&self.winds(q, None, watch)).sum::<i32>() == inside)
    }
}

#[cfg(test)]
#[path = "chart_tests.rs"]
mod tests;
