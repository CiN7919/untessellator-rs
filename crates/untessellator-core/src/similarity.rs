//! How alike two facets side by side are, 0 to 1 ([`score`]): their sides sorted by length (so a facet mirrored or
//! turned over an edge, the other half of a quad, is the same), the worst difference of a side, and of their areas,
//! against UNLIKE (a facet differing by that much scores 0). The differences are measured against the facets' size: a
//! side's against the longest side of the two, the area's against the equilateral triangle on that side. So two near
//! equilateral facets compare as by their own sides and areas, and two long thin ones (rows of a ruled surface, cut
//! across its curve unevenly) by their length: a needle twice as wide as another is as much a needle. Two facets side
//! by side with a pair of parallel sides (besides the one they share, within PARALLEL degrees: a quad's halves, a row
//! along a curve, a trapezoid strip) are one band of a strip: their sizes count PARALLEL_EASE times less. Also how far
//! they bend apart ([`bend`]) and how near parallel their sides are ([`parallel`]). The plane detection reads by it.

use super::geom::{V3, dot, norm, sub};
use super::mesh::Mesh;

/// The relative difference of a side or the area at which two facets score 0 ([`score`]).
pub const UNLIKE: f64 = 0.25;
/// Two sides within this many degrees of parallel make their facets one band of a strip ([`score`]).
pub const PARALLEL: f64 = 4.0;
/// How many times less the sizes count for facets with parallel sides ([`score`]).
pub const PARALLEL_EASE: f64 = 4.0;

/// Facet `t`'s sides' lengths, sorted; zeros for a facet not on the mesh.
pub fn sides(mesh: &Mesh, t: usize) -> [f64; 3] {
    if t >= mesh.count {
        return [0.0; 3];
    }
    let mut s = edges(mesh, t).map(norm);
    s.sort_unstable_by(f64::total_cmp);
    s
}

/// Facet `t`'s sides, each from a corner to the next.
fn edges(mesh: &Mesh, t: usize) -> [V3; 3] {
    let c = [0, 1, 2].map(|k| mesh.corner(t, k));
    [0, 1, 2].map(|k| sub(c[(k + 1) % 3], c[k]))
}

/// How alike facets `f` and `g` are, 0 (unlike) to 1 (the same); 0 for a facet not on the mesh. Their sides sorted by
/// length (so a facet mirrored or turned over an edge, the other half of a quad, is the same), the worst difference of
/// a side, and of their areas, against UNLIKE (a facet differing by that much scores 0). The differences are measured
/// against the facets' size: a side's against the longest side of the two, the area's against the equilateral
/// triangle on that side. So two near equilateral facets compare as by their own sides and areas, and two long thin
/// ones (rows of a ruled surface, cut across its curve unevenly) by their length: a needle twice as wide as another is
/// as much a needle. Two facets side by side with a pair of parallel sides (besides the one they share, within
/// PARALLEL degrees: a quad's halves, a row along a curve, a trapezoid strip) are one band of a strip: their sizes
/// count PARALLEL_EASE times less.
pub fn score(mesh: &Mesh, f: usize, g: usize) -> f64 {
    if f >= mesh.count || g >= mesh.count {
        return 0.0;
    }
    let (a, b) = (sides(mesh, f), sides(mesh, g));
    // the facets' size: the longest side of the two, and the equilateral triangle's area on it
    let longest = a[2].max(b[2]);
    let full = 3f64.sqrt() / 4.0 * longest * longest;
    if longest <= 0.0 || full <= 0.0 {
        return if a == b { 1.0 } else { 0.0 };
    }
    let mut worst = (mesh.areas[f] - mesh.areas[g]).abs() / full;
    for k in 0..3 {
        worst = worst.max((a[k] - b[k]).abs() / longest);
    }
    if parallel(mesh, f, g) <= PARALLEL {
        worst /= PARALLEL_EASE;
    }
    if !worst.is_finite() {
        return 0.0;
    }
    (1.0 - worst / UNLIKE).max(0.0)
}

/// The bend between facets `f` and `g` (degrees, 0 coplanar): the angle between their normals.
pub fn bend(mesh: &Mesh, f: usize, g: usize) -> f64 {
    match (mesh.normals.get(f), mesh.normals.get(g)) {
        (Some(&a), Some(&b)) => dot(a, b).clamp(-1.0, 1.0).acos().to_degrees(),
        _ => 180.0,
    }
}

/// Which corners of facets `t` and `u` the other has as well (within a millionth of the diagonal).
fn shared(mesh: &Mesh, t: usize, u: usize) -> [[bool; 3]; 2] {
    let close = 1e-6 * mesh.diagonal;
    let (a, b) = ([0, 1, 2].map(|k| mesh.corner(t, k)), [0, 1, 2].map(|k| mesh.corner(u, k)));
    let mut all = [[false; 3]; 2];
    for (k, &p) in a.iter().enumerate() {
        for (j, &q) in b.iter().enumerate() {
            if norm(sub(p, q)) <= close {
                (all[0][k], all[1][j]) = (true, true);
            }
        }
    }
    all
}

/// Which of facet `t`'s sides are its own, not between two corners `shared`, their directions (unit; zero for none).
fn own_sides(mesh: &Mesh, t: usize, shared: [bool; 3]) -> [Option<V3>; 3] {
    let e = edges(mesh, t);
    [0, 1, 2].map(|k| {
        (!(shared[k] && shared[(k + 1) % 3])).then(|| {
            let (d, l) = (e[k], norm(e[k]));
            if l > 0.0 { [d[0] / l, d[1] / l, d[2] / l] } else { [0.0; 3] }
        })
    })
}

/// The least angle (degrees) between a side of facet `f` and a side of facet `g`, as lines (either way along), the
/// side they share left out; 90 for facets that share no side.
pub fn parallel(mesh: &Mesh, f: usize, g: usize) -> f64 {
    if f >= mesh.count || g >= mesh.count {
        return 90.0;
    }
    let [sf, sg] = shared(mesh, f, g);
    if [sf, sg].iter().any(|s| s.iter().filter(|&&k| k).count() != 2) {
        return 90.0;
    }
    let (of, beside) = (own_sides(mesh, f, sf), own_sides(mesh, g, sg));
    let mut best = 0.0f64;
    for &a in of.iter().flatten() {
        for &b in beside.iter().flatten() {
            best = best.max(dot(a, b).abs());
        }
    }
    best.min(1.0).acos().to_degrees()
}

#[cfg(test)]
mod tests {
    use super::*;

    // a unit square of two facets, and a third facet beside it, twice as long, folded up by 90 degrees
    fn folded() -> Mesh {
        #[rustfmt::skip]
        let p = vec![
            0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0,
            0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0,
            1.0, 0.0, 0.0, 1.0, 0.0, 2.0, 1.0, 1.0, 0.0,
        ];
        Mesh::new(p).unwrap()
    }

    #[test]
    fn a_quads_halves_are_the_same() {
        let m = folded();
        assert!((score(&m, 0, 1) - 1.0).abs() < 1e-12);
        assert!(parallel(&m, 0, 1) < 1e-9);
        assert!(bend(&m, 0, 1) < 1e-9);
    }

    #[test]
    fn needles_of_one_length_are_alike_however_wide() {
        // two rows of a ruled surface side by side, 0.94 long, one 0.001 wide and one 0.0005 (as an arc cut unevenly)
        #[rustfmt::skip]
        let p = vec![
            0.0, 0.0, 0.0, 0.94, 0.0, 0.0, 0.0, 0.001, 0.0,
            0.94, 0.0, 0.0, 0.0, 0.0, 0.0, 0.94, -0.0005, 0.0,
        ];
        let m = Mesh::new(p).unwrap();
        assert!(score(&m, 0, 1) > 0.99);
        // two equilateral facets scaled by a tenth: their area a fifth apart, as compared by their own size
        let e = |s: f64, x: f64| vec![x, 0.0, 0.0, x + s, 0.0, 0.0, x + s / 2.0, s * 3f64.sqrt() / 2.0, 0.0];
        let m = Mesh::new([e(1.0, 0.0), e(0.9, 5.0)].concat()).unwrap();
        assert!((score(&m, 0, 1) - (1.0 - 0.19 / UNLIKE)).abs() < 1e-9);
    }

    #[test]
    fn rows_of_an_unevenly_cut_arc_are_alike() {
        use super::super::plane_examples::{PATCH_51, PATCH_51_PAIR};
        let m = Mesh::new(PATCH_51.to_vec()).unwrap();
        let [wide, narrow] = PATCH_51_PAIR;
        // twice as wide, as long: alike (by their own widths only 0.5)
        assert!(score(&m, wide, narrow) > 0.99, "{}", score(&m, wide, narrow));
    }

    #[test]
    fn a_larger_facet_is_unlike() {
        let m = folded();
        assert_eq!(score(&m, 0, 2), 0.0);
        assert!((bend(&m, 0, 2) - 90.0).abs() < 1e-9);
        assert_eq!(score(&m, 0, 99), 0.0);
    }
}
