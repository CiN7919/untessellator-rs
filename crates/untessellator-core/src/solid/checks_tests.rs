//! What the checks leave out to be quick changes no answer.

use super::super::Edge;
use super::*;

/// [`Ck::along`] with nothing left out: every point held against every step of the other edge.
fn along_in_full(ck: &Ck, a: usize, b: usize) -> Option<(f64, V3)> {
    let len = ck.len[a];
    let steps = |e: usize| ck.pts[e].windows(2).filter(|w| !w[1].joint);
    let far = |p: V3| {
        let apart = steps(b).map(|w| {
            let (d, q) = (sub(w[1].p, w[0].p), sub(p, w[0].p));
            let l2 = dot(d, d);
            norm(sub(q, scale(d, if l2 > 0.0 { (dot(q, d) / l2).clamp(0.0, 1.0) } else { 0.0 })))
        });
        apart.fold(f64::INFINITY, f64::min)
    };
    let mut near = Vec::new();
    let (mut gone, mut k) = (0.0, 0);
    for w in steps(a) {
        let step = norm(sub(w[1].p, w[0].p));
        while k < ALONG && (k as f64 + 0.5) * len / ALONG as f64 <= gone + step {
            let t = if step > 0.0 { ((k as f64 + 0.5) * len / ALONG as f64 - gone) / step } else { 0.0 };
            let p = add(w[0].p, scale(sub(w[1].p, w[0].p), t));
            if far(p) <= ck.tol {
                near.push(p);
            }
            k += 1;
        }
        gone += step;
    }
    let run = len * near.len() as f64 / ALONG as f64;
    let enough = near.len() as f64 >= ALONG_SHARE * ALONG as f64 && run > ALONG_LEAST * ck.tol;
    enough.then(|| (run, near[near.len() / 2]))
}

/// Broken lines beside each other, about the tolerance apart, for a part of their length about the share that tells, some
/// no longer than a few tolerances: whether two run along each other, how far and where is what holding every point
/// against every step finds.
#[test]
fn edges_run_along_each_other_as_held_in_full() {
    let tol = 0.01;
    let mut s = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut m = Model::default();
    for i in 0..160 {
        let long = [10.0, 5.0, 1.0, 0.06][i % 4] * (0.8 + 0.4 * next());
        let (from, n) = (10.0 * next() * f64::from(i % 3 != 0), 2 + (4.0 * next()) as usize);
        let (y, z) = (2.0 * tol * next(), tol * next());
        // some turn away part of the way along
        let away = if i % 2 == 0 { 0.0 } else { next() };
        let ps: Vec<V3> = (0..=n)
            .map(|k| {
                let t = k as f64 / n as f64;
                [from + long * t, y + 0.3 * tol * next() + if away > 0.0 && t > away { t - away } else { 0.0 }, z]
            })
            .collect();
        let start = m.vertices.len();
        m.vertices.extend([ps[0], ps[n]]);
        m.edges.push(Edge { start, end: start + 1, curve: Curve::Polyline(ps), same_sense: true });
    }
    let watch = Watch::none();
    let ck = Ck::new(&m, tol, 20.0, &watch).unwrap();
    assert!(ck.pts.iter().all(|p| p.len() > 1), "an edge not followed");
    let around = |e: usize| {
        let ps = &ck.pts[e];
        let to = |f: fn(f64, f64) -> f64, by: f64| std::array::from_fn(|k| ps.iter().map(|q| q.p[k]).reduce(f).unwrap() + by);
        (to(f64::min, -tol), to(f64::max, tol))
    };
    let (mut runs, mut not) = (0, 0);
    for a in 0..m.edges.len() {
        for b in (0..m.edges.len()).filter(|&b| b != a) {
            let full = if ck.len[a] > ALONG_LEAST * tol { along_in_full(&ck, a, b) } else { None };
            assert_eq!(ck.along(a, b, around(b)), full, "edges {a} and {b}");
            if full.is_some() { runs += 1 } else { not += 1 }
        }
    }
    assert!(runs > 1000 && not > 1000, "{runs} run along, {not} not");
}
