//! How alike two facets are, 0 to 1 ([`score`]): their sides sorted by length (so a facet mirrored or turned over an
//! edge, the other half of a quad, is the same), the worst difference of a side, and of their areas, against UNLIKE (a
//! facet differing by that much scores 0). The differences are measured against the facets' size: a side's against the
//! longest side of the two, the area's against the equilateral triangle on that side. So two near equilateral facets
//! compare as by their own sides and areas, and two long thin ones (rows of a ruled surface, cut across its curve
//! unevenly) by their length: a needle twice as wide as another is as much a needle. Two facets side by side with a pair of parallel sides (besides
//! the one they share, within PARALLEL degrees: a quad's halves, a row along a curve, a trapezoid strip) are one band
//! of a strip: their sizes count PARALLEL_EASE times less.

use super::super::geom::{V3, dot, norm, sub};
use super::super::mesh::Mesh;

/// The relative difference of a side or the area at which two facets score 0.
pub const UNLIKE: f64 = 0.25;
/// Two sides within this many degrees of parallel make their facets one band of a strip.
pub const PARALLEL: f64 = 4.0;
/// How many times less the sizes count for facets with parallel sides.
pub const PARALLEL_EASE: f64 = 4.0;

/// Facet `t`'s sides' lengths, sorted; zeros for a facet not on the mesh.
pub fn sides(mesh: &Mesh, t: usize) -> [f64; 3] {
    if t >= mesh.count {
        return [0.0; 3];
    }
    let c = |k: usize| mesh.corner(t, k);
    let mut s = [norm(sub(c(1), c(0))), norm(sub(c(2), c(1))), norm(sub(c(0), c(2)))];
    s.sort_unstable_by(f64::total_cmp);
    s
}

/// How alike facets `f` and `g` are, 0 (unlike) to 1 (the same); 0 for a facet not on the mesh.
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

/// The corners facet `t` shares with facet `u` (within a millionth of the diagonal): their numbers 0 to 2 in `t`.
fn shared(mesh: &Mesh, t: usize, u: usize) -> Vec<usize> {
    let close = 1e-6 * mesh.diagonal;
    (0..3).filter(|&k| (0..3).any(|j| norm(sub(mesh.corner(t, k), mesh.corner(u, j))) <= close)).collect()
}

/// Facet `t`'s side from corner `k` to the next, its direction (unit; zero for none).
fn side_dir(mesh: &Mesh, t: usize, k: usize) -> V3 {
    let d = sub(mesh.corner(t, (k + 1) % 3), mesh.corner(t, k));
    let l = norm(d);
    if l > 0.0 { [d[0] / l, d[1] / l, d[2] / l] } else { [0.0; 3] }
}

/// The least angle (degrees) between a side of facet `f` and a side of facet `g`, as lines (either way along), the
/// side they share left out; 90 for facets that share no side.
pub fn parallel(mesh: &Mesh, f: usize, g: usize) -> f64 {
    if f >= mesh.count || g >= mesh.count {
        return 90.0;
    }
    let (sf, sg) = (shared(mesh, f, g), shared(mesh, g, f));
    if sf.len() != 2 || sg.len() != 2 {
        return 90.0;
    }
    // the sides not shared: those from a corner to the next where not both are shared
    let own = |s: &[usize]| -> Vec<usize> { (0..3).filter(|&k| !(s.contains(&k) && s.contains(&((k + 1) % 3)))).collect() };
    let mut best = 0.0f64;
    for &i in &own(&sf) {
        for &j in &own(&sg) {
            best = best.max(dot(side_dir(mesh, f, i), side_dir(mesh, g, j)).abs());
        }
    }
    best.min(1.0).acos().to_degrees()
}

#[cfg(test)]
mod tests {
    use super::*;

    // a unit square of two facets, and a third facet beside it, twice as long, folded up by 90 degrees
    fn mesh() -> Mesh {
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
        let m = mesh();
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
        use super::super::examples::{PATCH_51, PATCH_51_PAIR};
        let m = Mesh::new(PATCH_51.to_vec()).unwrap();
        let [wide, narrow] = PATCH_51_PAIR;
        // twice as wide, as long: alike (by their own widths only 0.5)
        assert!(score(&m, wide, narrow) > 0.99, "{}", score(&m, wide, narrow));
    }

    #[test]
    fn a_larger_facet_is_unlike() {
        let m = mesh();
        assert_eq!(score(&m, 0, 2), 0.0);
        assert!((bend(&m, 0, 2) - 90.0).abs() < 1e-9);
        assert_eq!(score(&m, 0, 99), 0.0);
    }
}
