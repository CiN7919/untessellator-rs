//! THE KINDS OF SURFACE THAT HOLD A FEW POINTS NOWHERE, told without fitting one.
//!
//! Every plane, cylinder, cone and sphere is a quadric: a polynomial of ten monomials is zero on it. Every torus is a quartic of
//! fourteen: those ten, and the square of |p|² with |p|² times each coordinate. Where such a surface passes within the
//! tolerance of every point, its polynomial, its coefficients scaled to a unit vector, is nearly zero at each of them: no
//! more than the monomials change over the tolerance (`changes`). And no polynomial of unit coefficients is smaller over all
//! the points together than the least eigenvalue of the monomials' products summed over them. Where that is more, no such
//! surface comes that near.
//!
//! Of the quadrics, the matrix of a plane, a cylinder and a cone is singular: they run on without an end, or to a tip.
//! Where the points leave one quadric alone, up to some small share of the others, and its matrix is farther from a
//! singular one than that share could take it, it is a sphere or none of the four.

use super::super::geom::{V3, cross, dot, perp, sub};

/// By `Kind::rank`: whether no surface of the kind comes within `tol` of every one of `points`, a few of them. `up`: about
/// across them (any direction will do, but it tells the most where they extend the least along it).
pub(super) fn refused(points: &[V3], up: V3, tol: f64) -> [bool; 5] {
    let n = points.len() as f64;
    let mid = [0, 1, 2].map(|k| points.iter().map(|p| p[k]).sum::<f64>() / n);
    let side = perp(up);
    let frame = [side, cross(up, side), up];
    let own: Vec<V3> = points.iter().map(|&p| frame.map(|f| dot(sub(p, mid), f))).collect();
    // scaled to the points' extents, each way by its own: a surface of a kind but the sphere and the torus stays one of it, and
    // those two stay a quadric and such a quartic
    let far = [0, 1, 2].map(|k| own.iter().map(|p| p[k].abs()).fold(0.0, f64::max));
    let size = dot(far, far);
    let weight = far.map(|x| x * x / size);
    let scaled = |p: &V3| [0, 1, 2].map(|k| p[k] / far[k]);
    let off = tol * far.iter().map(|x| 1.0 / (x * x)).sum::<f64>().sqrt();
    let (mut quadric, mut quartic) = (0.0, 0.0);
    for p in &own {
        let (a, b) = changes(scaled(p).map(|x| x.abs() + off), weight);
        quadric += a;
        quartic += b;
    }
    // (and what the sums and the eigenvalues may be off by their rounding)
    let most = |changed: f64| changed * off * off + 1e-12 * n;
    let (quadric, quartic) = (most(quadric), most(quartic));
    if !quartic.is_finite() {
        return [false; 5];
    }
    let of = products(own.iter().map(|p| monomials(scaled(p), weight)));
    let torus = above(of, quartic);
    let of: [[f64; 10]; 10] = std::array::from_fn(|i| std::array::from_fn(|j| of[i][j]));
    if above(of, quadric) {
        return [true, true, true, true, torus];
    }
    // the polynomial is the least one, and of the others together no more than `share` of it, squared
    let [(_, [c, x, y, z, xx, yy, zz, xy, xz, yz]), (second, _), ..] = eigen(of);
    let share = quadric / (second - quadric);
    let matrix =
        [[xx, xy / 2.0, xz / 2.0, x / 2.0], [xy / 2.0, yy, yz / 2.0, y / 2.0], [xz / 2.0, yz / 2.0, zz, z / 2.0], [x / 2.0, y / 2.0, z / 2.0, c]];
    let singular = eigen(matrix).iter().map(|(x, _)| x.abs()).fold(f64::INFINITY, f64::min);
    let runs_on = second > quadric && singular > share.sqrt() + 1e-9;
    [runs_on, runs_on, runs_on, false, torus]
}

/// The monomials at `p` in the frame scaled to the extents, those of a quadric first. |p|² is there the sum of the squares,
/// each times its `weight` (scaled to be no more than one).
fn monomials(p: V3, weight: V3) -> [f64; 14] {
    let [x, y, z] = p;
    let s = dot(weight, [x * x, y * y, z * z]);
    [1.0, x, y, z, x * x, y * y, z * z, x * y, x * z, y * z, s * s, s * x, s * y, s * z]
}

/// How much those of a quadric and all of them change over a step d from a point no farther out than `a`, as the sum of
/// their squares over |d|²: no more than this. The coordinates change by |d|², their products by |p|²|d|² + (p·d)² + 2 Σ p²d²,
/// s² by (2s ∇s·d)², and s times the coordinates by |s d + p (∇s·d)|², where ∇s is twice the coordinates by their weights.
fn changes(a: V3, weight: V3) -> (f64, f64) {
    let r = dot(a, a);
    let largest = a.iter().fold(0.0, |x: f64, y| x.max(*y));
    let quadric = 1.0 + 2.0 * r + 2.0 * largest * largest;
    let half = [0, 1, 2].map(|k| weight[k] * a[k]);
    let (s, slope) = (dot(half, a), 2.0 * dot(half, half).sqrt());
    (quadric, quadric + (2.0 * s * slope).powi(2) + (s + r.sqrt() * slope).powi(2))
}

/// The products of each two of a row's numbers, summed over the rows.
fn products<const N: usize>(rows: impl Iterator<Item = [f64; N]>) -> [[f64; N]; N] {
    let mut m = [[0.0; N]; N];
    for of in rows {
        for (row, a) in m.iter_mut().zip(of) {
            for (sum, b) in row.iter_mut().zip(of) {
                *sum += a * b;
            }
        }
    }
    m
}

/// Whether every eigenvalue of the symmetric `m` is above `least`: less it, the matrix is positive definite, every pivot above 0.
fn above<const N: usize>(mut m: [[f64; N]; N], least: f64) -> bool {
    for (k, row) in m.iter_mut().enumerate() {
        row[k] -= least;
    }
    for k in 0..N {
        let pivot = m[k];
        if pivot[k].is_nan() || pivot[k] <= 0.0 {
            return false;
        }
        for row in &mut m[k + 1..] {
            let share = row[k] / pivot[k];
            for (x, y) in row.iter_mut().zip(pivot) {
                *x -= share * y;
            }
        }
    }
    true
}

/// The eigenvalues of the symmetric `m`, ascending, each with its unit vector (Jacobi's rotations).
fn eigen<const N: usize>(mut m: [[f64; N]; N]) -> [(f64, [f64; N]); N] {
    let mut vectors: [[f64; N]; N] = std::array::from_fn(|i| std::array::from_fn(|j| if i == j { 1.0 } else { 0.0 }));
    let none = 1e-16 * m.iter().flatten().fold(0.0, |a: f64, b| a.max(b.abs()));
    // (what is left beside the diagonal is squared each time once it is small: some eight rounds)
    for _ in 0..30 {
        let mut turned = false;
        for (p, q) in (0..N).flat_map(|p| (p + 1..N).map(move |q| (p, q))) {
            if m[p][q].abs() <= none {
                continue;
            }
            turned = true;
            let half = (m[q][q] - m[p][p]) / (2.0 * m[p][q]);
            let t = half.signum() / (half.abs() + (1.0 + half * half).sqrt());
            let c = 1.0 / (1.0 + t * t).sqrt();
            let s = t * c;
            for row in &mut m {
                (row[p], row[q]) = (c * row[p] - s * row[q], s * row[p] + c * row[q]);
            }
            for of in [&mut m, &mut vectors] {
                for k in 0..N {
                    (of[p][k], of[q][k]) = (c * of[p][k] - s * of[q][k], s * of[p][k] + c * of[q][k]);
                }
            }
        }
        if !turned {
            break;
        }
    }
    let mut out = std::array::from_fn(|k| (m[k][k], vectors[k]));
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

#[cfg(test)]
mod tests {
    use super::super::super::geom::{add, normalize, scale};
    use super::super::super::surface::Kind;
    use super::*;

    /// Numbers of 0 to 1.
    fn numbers(mut s: u64) -> impl FnMut() -> f64 {
        move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    /// 96 points of a surface of `kind` and the direction across them: a piece of a few degrees to half a turn of one a
    /// thousandth to a thousand in size, at a place and turned anyhow, each point as much as `tol` off it any way.
    fn piece(kind: Kind, tol: f64, next: &mut impl FnMut() -> f64) -> (Vec<V3>, V3) {
        let mut any = |r: f64| [0, 1, 2].map(|_| r * (2.0 * next() - 1.0));
        let (z, x, at) = (normalize(any(1.0)), any(1.0), any(100.0));
        let x = normalize(cross(z, x));
        let frame = [x, cross(z, x), z];
        let size = 10f64.powf(6.0 * next() - 3.0);
        let (wide, high, from) = (3.0 * next().powi(2) + 0.02, 3.0 * next().powi(2) + 0.02, 6.0 * next());
        let tube = 0.05 + 0.9 * next();
        let on = |u: f64, v: f64| {
            let (u, w) = (from + wide * u, high * (v - 0.5));
            let (r, z) = match kind {
                Kind::Plane => return [wide * u, high * v, 0.0],
                Kind::Cylinder => (1.0, w),
                Kind::Cone => (1.0 + tube * w, w),
                Kind::Sphere => ((from + w).cos(), (from + w).sin()),
                Kind::Torus => (1.0 + tube * (from + w).cos(), tube * (from + w).sin()),
            };
            [r * u.cos(), r * u.sin(), z]
        };
        let put = |p: V3| (0..3).fold(at, |sum, k| add(sum, scale(frame[k], size * p[k])));
        let [a, b, c] = [(0.5, 0.5), (0.51, 0.5), (0.5, 0.51)].map(|(u, v)| put(on(u, v)));
        let up = normalize(cross(sub(b, a), sub(c, a)));
        let points = (0..96).map(|_| {
            let p = put(on(next(), next()));
            add(p, scale(normalize([0, 1, 2].map(|_| next() - 0.5)), tol * next()))
        });
        (points.collect(), up)
    }

    /// No kind is refused where a surface of it comes within the tolerance of every point, whatever piece of it that is and
    /// however coarse the tolerance beside it. And the others are, where the piece is large enough to tell.
    #[test]
    fn a_kind_that_holds_the_points_is_never_refused() {
        let kinds = [Kind::Plane, Kind::Cylinder, Kind::Cone, Kind::Sphere, Kind::Torus];
        let mut next = numbers(0x9e37_79b9_7f4a_7c15);
        let mut others = [[0; 5]; 5];
        for kind in kinds {
            for k in 0..1000 {
                let tol = 10f64.powf(-9.0 + 8.0 * next());
                let (points, up) = piece(kind, tol, &mut next);
                let no = refused(&points, up, tol);
                assert!(!no[kind.rank()], "a {} refused, piece {k}, tolerance {tol}", kind.name());
                for (sum, no) in others[kind.rank()].iter_mut().zip(no) {
                    *sum += usize::from(no);
                }
            }
        }
        // a sphere's: no plane, cylinder or cone holds it; a torus's: none of the four does
        assert!(others[3][..3].iter().all(|&n| n > 375), "{others:?}");
        assert!(others[4][..4].iter().all(|&n| n > 375), "{others:?}");
    }

    /// A sheet waved both ways is none of the five, and is told so.
    #[test]
    fn a_waved_sheet_is_refused_of_every_kind() {
        let mut next = numbers(0x2545_f491_4f6c_dd1d);
        let points: Vec<V3> =
            (0..96).map(|_| [40.0 * next(), 30.0 * next()]).map(|[x, y]| [x, y, 5.0 * (x / 20.0).sin() * (y / 14.0 + 0.2).sin()]).collect();
        assert_eq!(refused(&points, [0.0, 0.0, 1.0], 1e-4), [true; 5]);
    }

    /// The eigenvalues and vectors are the matrix's.
    #[test]
    fn a_matrix_is_what_its_eigenvalues_and_vectors_give() {
        let mut next = numbers(7);
        for _ in 0..100 {
            let m = products((0..12).map(|_| [0; 10].map(|_| next() - 0.5)));
            let of = eigen(m);
            assert!(of.windows(2).all(|w| w[0].0 <= w[1].0));
            for (i, j) in (0..10).flat_map(|i| (0..10).map(move |j| (i, j))) {
                let sum: f64 = of.iter().map(|(x, v)| x * v[i] * v[j]).sum();
                assert!((sum - m[i][j]).abs() < 1e-12, "{sum} {}", m[i][j]);
            }
            assert!(above(m, of[0].0 - 1e-9) && !above(m, of[0].0 + 1e-9));
        }
    }
}
