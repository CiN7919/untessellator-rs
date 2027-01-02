//! What the checks leave out to be quick changes no answer.

use super::super::super::brep::Frame;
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

/// Edges between the same two vertices: a straight edge given twice is one curve, and so held; the two halves of a
/// circle lie on one curve as well, and a shallow arc stays near the straight edge at its ends, but neither lies side by
/// side.
#[test]
fn only_edges_side_by_side_are_held_as_one_curve() {
    let tol = 1e-3;
    let (a, b) = ([0.0, 0.0, 0.0], [10.0, 0.0, 0.0]);
    let mut m = Model { vertices: vec![a, b], ..Model::default() };
    let mut edge = |start: usize, curve: Curve| m.edges.push(Edge { start, end: 1 - start, curve, same_sense: true });
    let straight = |bow: f64| Curve::Polyline(vec![a, [4.0, bow, 0.0], b]);
    edge(0, straight(0.0));
    edge(0, straight(0.5 * tol));
    edge(0, straight(0.1));
    let frame = Frame { origin: [5.0, 0.0, 0.0], axis: [0.0, 0.0, 1.0], ref_dir: [1.0, 0.0, 0.0] };
    edge(0, Curve::Circle { frame, radius: 5.0 });
    edge(1, Curve::Circle { frame, radius: 5.0 });
    let watch = Watch::none();
    let ck = Ck::new(&m, tol, 20.0, &watch).expect("the edges followed");
    let held = |x: usize, y: usize| (ck.side_by_side(x, y), ck.same_curve(x, y).is_some());
    assert_eq!(held(0, 1), (true, true), "one edge given twice");
    assert_eq!(held(0, 2), (false, false), "an edge that bows away");
    assert_eq!(held(3, 4), (false, true), "the two halves of a circle");
    assert_eq!(held(0, 3), (false, false), "a chord and its half circle");
}

/// An edge that begins a little before its closed curve's start runs in two pieces of as many points each, the first a
/// hundredth of it: its middle is halfway along it, not at the curve's start between them.
#[test]
fn the_middle_of_an_edge_is_halfway_along_it_however_short_its_first_piece() {
    let corners: Vec<V3> = vec![[0.0; 3], [30.0, 0.0, 0.0], [30.0, 20.0, 0.0], [0.0, 20.0, 0.0], [0.0; 3]];
    let curve = Curve::Polyline(corners);
    let m = Model {
        vertices: vec![[0.0, 0.3, 0.0], [29.7, 0.0, 0.0]],
        edges: vec![Edge { start: 0, end: 1, curve, same_sense: true }],
        ..Model::default()
    };
    let watch = Watch::none();
    let ck = Ck::new(&m, 1e-3, 36.0, &watch).expect("the edge followed");
    assert!((ck.len[0] - 30.0).abs() < 1e-9 && ck.pts[0].iter().filter(|p| p.joint).count() == 2, "{} long", ck.len[0]);
    let (mid, step) = (ck.midway(0).expect("a middle"), 29.7 / SAMPLES as f64);
    assert!((mid.p[0] - 14.7).abs() <= step && mid.p[1].abs() < 1e-9 && mid.d[0] > 0.0, "at {:?}", mid.p);
    assert_eq!(ck.middle(0), mid.p);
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

/// [`mesh_crosses`] with nothing left out: every facet near the place held against every other.
fn crosses_in_full(mesh: &Mesh, p: V3, r: f64) -> bool {
    let facets: Vec<[V3; 3]> = (0..mesh.count).map(|t| [0, 1, 2].map(|k| mesh.corner(t, k))).collect();
    let near = |c: &&[V3; 3]| {
        (0..3).all(|k| {
            c.iter().map(|q| q[k]).fold(f64::INFINITY, f64::min) - r <= p[k] && p[k] <= c.iter().map(|q| q[k]).fold(f64::NEG_INFINITY, f64::max) + r
        })
    };
    let near: Vec<&[V3; 3]> = facets.iter().filter(near).collect();
    // whether an edge of `a` runs through the inside of `b`, by the side of each of its edges, within reach
    let through = |a: &[V3; 3], b: &[V3; 3]| {
        let n = cross(sub(b[1], b[0]), sub(b[2], b[0]));
        [[0, 1], [1, 2], [2, 0]].into_iter().any(|[s, e]| {
            let (ds, de) = (dot(sub(a[s], b[0]), n), dot(sub(a[e], b[0]), n));
            let q = add(a[s], scale(sub(a[e], a[s]), ds / (ds - de)));
            ds * de < 0.0 && norm(sub(q, p)) <= r && (0..3).all(|j| dot(cross(sub(b[(j + 1) % 3], b[j]), sub(q, b[j])), n) > 0.0)
        })
    };
    near.iter().any(|a| near.iter().any(|b| !a.iter().any(|q| b.contains(q)) && through(a, b)))
}

/// Facets small and large thrown into a box, some sharing a corner: whether they pass through each other at a place is
/// what holding each against every other tells.
#[test]
fn a_mesh_crosses_itself_where_it_does_in_full() {
    let mut s = 0x1234_5678_9abc_def1u64;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut positions: Vec<f64> = Vec::new();
    for i in 0..600 {
        let size = [0.2, 0.5, 1.0, 4.0][i % 4];
        let at = [0; 3].map(|_| 10.0 * next());
        for k in 0..3 {
            // each third facet starts at a corner of the one before it
            let shared = if k == 0 && i % 3 == 1 { positions.last_chunk::<3>().copied() } else { None };
            positions.extend(shared.unwrap_or_else(|| at.map(|x| x + size * (next() - 0.5))));
        }
    }
    let mesh = Mesh::new(positions).unwrap();
    let (mut through, mut not) = (0, 0);
    for k in 0..600 {
        let (p, r) = ([0; 3].map(|_| 10.0 * next()), [0.1, 0.4, 1.0, 20.0][k % 4]);
        let full = crosses_in_full(&mesh, p, r);
        assert_eq!(mesh_crosses(&mesh, p, r, &Watch::none()), full, "{p:?} within {r}");
        if full { through += 1 } else { not += 1 }
    }
    assert!(through > 100 && not > 100, "{through} places passed through, {not} not");
}

/// Two waved sheets, one above the other, that nowhere meet: the work of telling so grows with their facets, not with
/// the pairs of them.
#[test]
fn a_mesh_that_does_not_cross_itself_is_told_soon() {
    let asked = |n: usize| {
        let at = |i: usize, j: usize, up: f64| [i as f64, j as f64, (0.3 * i as f64).sin() * (0.2 * j as f64).cos() + up];
        let mut positions: Vec<f64> = Vec::new();
        for (i, j) in (0..n).flat_map(|i| (0..n).map(move |j| (i, j))) {
            for up in [0.0, 0.1] {
                for p in [at(i, j, up), at(i + 1, j, up), at(i + 1, j + 1, up), at(i, j, up), at(i + 1, j + 1, up), at(i, j + 1, up)] {
                    positions.extend(p);
                }
            }
        }
        let mesh = Mesh::new(positions).unwrap();
        let asks = std::sync::atomic::AtomicUsize::new(0);
        let count = || {
            asks.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            false
        };
        assert!(!mesh_crosses(&mesh, [0.0; 3], 1e3, &Watch::new(&count, &|_| {})));
        asks.into_inner()
    };
    let (few, many) = (asked(20), asked(40));
    assert!(many < 6 * few, "{few} asks of the watch for 1600 facets, {many} for four times as many");
}
