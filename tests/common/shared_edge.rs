//! Solids of many bodies that share edges, so that as many facets as is asked for meet at one.

/// `n` thin wedges round one edge, each a closed body a little through the next, over half a turn.
pub fn wedges(n: usize) -> Vec<f64> {
    let at = |i: f64| (i * std::f64::consts::PI / n as f64).sin_cos();
    let of = |i: usize| {
        let ([o, z], (py, px), (qy, qx)) = ([[0.0, 0.0, 0.0], [0.0, 0.0, 1.0]], at(i as f64), at(i as f64 + 1.5));
        let (p, q) = ([px, py, 0.5], [qx, qy, 0.5]);
        [[o, p, z], [o, z, q], [o, q, p], [z, p, q]].concat().concat()
    };
    (0..n).flat_map(of).collect()
}

/// `n` double pyramids on one triangle, one inside another: they share its three edges, and nothing tells which skins
/// are whose.
pub fn lenses(n: usize) -> Vec<f64> {
    let round = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [-1.0, -1.0, 0.0]];
    let of = |(i, k): (usize, usize)| {
        let (a, b, h) = (round[k], round[(k + 1) % 3], (i + 1) as f64 / n as f64);
        [[a, b, [0.0, 0.0, h]], [b, a, [0.0, 0.0, -h]]].concat().concat()
    };
    (0..n).flat_map(|i| (0..3).map(move |k| (i, k))).flat_map(of).collect()
}
