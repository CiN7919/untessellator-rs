//! Small 3-vector and dense linear algebra helpers (js/meshCore.js, js/gaussMap.js).

use super::watch::Watch;

pub type V3 = [f64; 3];

#[inline]
pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
#[inline]
pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
#[inline]
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
#[inline]
pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
#[inline]
pub fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
#[inline]
pub fn neg(a: V3) -> V3 {
    [-a[0], -a[1], -a[2]]
}
#[inline]
pub fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}
#[inline]
pub fn hypot3(x: f64, y: f64, z: f64) -> f64 {
    (x * x + y * y + z * z).sqrt()
}
pub fn finite3(a: V3) -> bool {
    a.iter().all(|v| v.is_finite())
}

/// Unit vector; [0, 0, 1] for a vector of next to no length.
pub fn normalize(v: V3) -> V3 {
    let n = norm(v);
    if n > 1e-14 { [v[0] / n, v[1] / n, v[2] / n] } else { [0.0, 0.0, 1.0] }
}

/// A unit vector perpendicular to `v` (crossed with the axis `v` is smallest along).
pub fn perp(v: V3) -> V3 {
    let a = [v[0].abs(), v[1].abs(), v[2].abs()];
    let mut i = 0;
    for k in 1..3 {
        if a[k] < a[i] {
            i = k;
        }
    }
    let mut e = [0.0; 3];
    e[i] = 1.0;
    normalize(cross(v, e))
}

/// The least eigenvalue of a symmetric 3x3 matrix given as [m00, m01, m02, m11, m12, m22], in closed form (the
/// trigonometric solution of its characteristic cubic): accurate to about 1e-16 of its largest, against eigen3's
/// iterations.
pub fn least_eigenvalue(m: [f64; 6]) -> f64 {
    let p1 = m[1] * m[1] + m[2] * m[2] + m[4] * m[4];
    let q = (m[0] + m[3] + m[5]) / 3.0;
    let p2 = (m[0] - q).powi(2) + (m[3] - q).powi(2) + (m[5] - q).powi(2) + 2.0 * p1;
    if !(p2 > 0.0) {
        return q;
    }
    let p = (p2 / 6.0).sqrt();
    // B = (A - q I) / p, its determinant half the cosine of three times the angle
    let (b0, b3, b5) = ((m[0] - q) / p, (m[3] - q) / p, (m[5] - q) / p);
    let (b1, b2, b4) = (m[1] / p, m[2] / p, m[4] / p);
    let det = b0 * (b3 * b5 - b4 * b4) - b1 * (b1 * b5 - b4 * b2) + b2 * (b1 * b4 - b3 * b2);
    let phi = (0.5 * det).clamp(-1.0, 1.0).acos() / 3.0;
    q + 2.0 * p * (phi + 2.0 * std::f64::consts::PI / 3.0).cos()
}

/// Eigen-decomposition of a symmetric 3x3 matrix given as [m00, m01, m02, m11, m12, m22] (Jacobi), values ascending.
#[allow(clippy::needless_range_loop)] // rows and columns of one matrix, indexed together
pub fn eigen3(m: [f64; 6]) -> ([f64; 3], [V3; 3]) {
    let mut a = [[m[0], m[1], m[2]], [m[1], m[3], m[4]], [m[2], m[4], m[5]]];
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..100 {
        let (mut off, mut p, mut q) = (0.0f64, 0usize, 1usize);
        for i in 0..3 {
            for j in (i + 1)..3 {
                if a[i][j].abs() > off {
                    off = a[i][j].abs();
                    p = i;
                    q = j;
                }
            }
        }
        if off < 1e-15 {
            break;
        }
        let theta = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
        let t = (if theta >= 0.0 { 1.0 } else { -1.0 }) / (theta.abs() + (1.0 + theta * theta).sqrt());
        let c = 1.0 / (1.0 + t * t).sqrt();
        let s = t * c;
        let apq = a[p][q];
        a[p][p] -= t * apq;
        a[q][q] += t * apq;
        a[p][q] = 0.0;
        a[q][p] = 0.0;
        for r in 0..3 {
            if r == p || r == q {
                continue;
            }
            let (apr, aqr) = (a[p][r], a[q][r]);
            a[p][r] = c * apr - s * aqr;
            a[r][p] = a[p][r];
            a[q][r] = s * apr + c * aqr;
            a[r][q] = a[q][r];
        }
        for r in 0..3 {
            let (vp, vq) = (v[r][p], v[r][q]);
            v[r][p] = c * vp - s * vq;
            v[r][q] = s * vp + c * vq;
        }
    }
    let mut order = [0usize, 1, 2];
    order.sort_by(|&i, &j| cmp_f64(a[i][i], a[j][j]));
    let values = [a[order[0]][order[0]], a[order[1]][order[1]], a[order[2]][order[2]]];
    let vectors = [
        [v[0][order[0]], v[1][order[0]], v[2][order[0]]],
        [v[0][order[1]], v[1][order[1]], v[2][order[1]]],
        [v[0][order[2]], v[1][order[2]], v[2][order[2]]],
    ];
    (values, vectors)
}

/// 3x3 solve by Gaussian elimination with partial pivoting (meshCore.solve3); None when singular: a pivot under 1e-13
/// of its column's largest entry, so that the test does not depend on the units (a part drawn in metres has sums
/// many orders of magnitude below one in millimetres; an absolute floor read its fits as singular).
#[allow(clippy::needless_range_loop)] // rows and columns of one matrix, indexed together
pub fn solve3(a: [[f64; 3]; 3], b: V3) -> Option<V3> {
    let scale: [f64; 3] = std::array::from_fn(|c| a[0][c].abs().max(a[1][c].abs()).max(a[2][c].abs()));
    let mut m = [[a[0][0], a[0][1], a[0][2], b[0]], [a[1][0], a[1][1], a[1][2], b[1]], [a[2][0], a[2][1], a[2][2], b[2]]];
    for col in 0..3 {
        let mut piv = col;
        for r in (col + 1)..3 {
            if m[r][col].abs() > m[piv][col].abs() {
                piv = r;
            }
        }
        m.swap(col, piv);
        if !(m[col][col].abs() >= 1e-13 * scale[col]) || scale[col] == 0.0 {
            return None;
        }
        for r in (col + 1)..3 {
            let f = m[r][col] / m[col][col];
            for c in col..4 {
                m[r][c] -= f * m[col][c];
            }
        }
    }
    let mut x = [0.0; 3];
    for i in (0..3).rev() {
        x[i] = m[i][3];
        for j in (i + 1)..3 {
            x[i] -= m[i][j] * x[j];
        }
        x[i] /= m[i][i];
    }
    Some(x)
}

/// K x K solve with partial pivoting (gaussMap.solveN); None when singular or not finite. On arrays: a solid's corners and
/// edges ask it at every step of theirs.
#[allow(clippy::needless_range_loop)] // rows and columns of one matrix, indexed together
pub fn solve_n<const K: usize>(a: [[f64; K]; K], b: [f64; K]) -> Option<[f64; K]> {
    let (mut m, mut y) = (a, b);
    for c in 0..K {
        let mut p = c;
        for r in (c + 1)..K {
            if m[r][c].abs() > m[p][c].abs() {
                p = r;
            }
        }
        if !(m[p][c].abs() > 1e-300) {
            return None;
        }
        m.swap(c, p);
        y.swap(c, p);
        for r in (c + 1)..K {
            let f = m[r][c] / m[c][c];
            if f == 0.0 {
                continue;
            }
            for j in c..K {
                m[r][j] -= f * m[c][j];
            }
            y[r] -= f * y[c];
        }
    }
    let mut x = [0.0; K];
    for i in (0..K).rev() {
        let mut s = y[i];
        for j in (i + 1)..K {
            s -= m[i][j] * x[j];
        }
        x[i] = s / m[i][i];
    }
    x.iter().all(|v| v.is_finite()).then_some(x)
}

/// The height of `q` along the axis through `origin` in the unit direction `axis`, and its distance from that axis.
pub fn axial(q: V3, origin: V3, axis: V3) -> (f64, f64) {
    let d = sub(q, origin);
    let h = dot(d, axis);
    (h, norm(sub(d, scale(axis, h))))
}

/// One weighted row of a least-squares problem `row . x = y` added to its normal equations `a x = b`, in the order
/// every fit sums them.
#[inline(always)]
#[allow(clippy::needless_range_loop)] // rows and columns of one matrix, indexed together
pub fn accumulate<const N: usize>(a: &mut [[f64; N]; N], b: &mut [f64; N], row: [f64; N], w: f64, y: f64) {
    for j in 0..N {
        b[j] += w * y * row[j];
        for k in 0..N {
            a[j][k] += w * row[j] * row[k];
        }
    }
}

/// n x n Gauss-Jordan with a pivot threshold relative to the matrix's scale (gaussMap.solve4, curvature.solve3sym).
#[allow(clippy::needless_range_loop)] // rows and columns of one matrix, indexed together
pub fn solve_scaled<const N: usize>(a: [[f64; N]; N], b: [f64; N]) -> Option<[f64; N]> {
    // on the stack: the matrix and its right-hand side, swapped and reduced together
    let (mut m, mut rhs) = (a, b);
    let mut scale = 0.0f64;
    for row in &m {
        for v in row {
            scale = scale.max(v.abs());
        }
    }
    if !(scale > 0.0) {
        return None;
    }
    for i in 0..N {
        let mut piv = i;
        for r in (i + 1)..N {
            if m[r][i].abs() > m[piv][i].abs() {
                piv = r;
            }
        }
        if m[piv][i].abs() < 1e-14 * scale {
            return None;
        }
        m.swap(i, piv);
        rhs.swap(i, piv);
        for r in 0..N {
            if r == i {
                continue;
            }
            let f = m[r][i] / m[i][i];
            for c in i..N {
                m[r][c] -= f * m[i][c];
            }
            rhs[r] -= f * rhs[i];
        }
    }
    let mut x = [0.0; N];
    for i in 0..N {
        x[i] = rhs[i] / m[i][i];
    }
    Some(x)
}

/// `x` held between `lo` and `hi` as f64::clamp holds it, where they may be no range: `lo` past `hi`, or either not a
/// number, has nothing between (NaN), which clamp panics on.
pub fn clamped(x: f64, lo: f64, hi: f64) -> f64 {
    if lo <= hi { x.clamp(lo, hi) } else { f64::NAN }
}

/// Orders two numbers as partial_cmp does (-0 and +0 equal), and a NaN at an end instead of failing: for sorting
/// what may hold a NaN without a panic.
pub fn cmp_f64(a: f64, b: f64) -> std::cmp::Ordering {
    (a + 0.0).total_cmp(&(b + 0.0))
}

/// Weighted mean of points (the loop watched: see watch.rs); a weight past the points counts for nothing.
pub fn wmean(watch: &Watch, p: &[V3], w: &[f64], wsum: f64) -> V3 {
    let w = w.get(..p.len()).unwrap_or(w);
    wmean_by(watch, |i| p[i], w, wsum)
}

/// wmean of the points q(0), q(1), ... (one per weight), never stored.
pub fn wmean_by(watch: &Watch, q: impl Fn(usize) -> V3, w: &[f64], wsum: f64) -> V3 {
    let mut s = [0.0; 3];
    for span in watch.spans(w.len()) {
        for i in span {
            let (q, wi) = (q(i), w[i]);
            s[0] += wi * q[0];
            s[1] += wi * q[1];
            s[2] += wi * q[2];
        }
    }
    [s[0] / wsum, s[1] / wsum, s[2] / wsum]
}

/// Weighted covariance about `mean`, as [c00, c01, c02, c11, c12, c22]; a weight past the points counts for nothing.
pub fn wcov(watch: &Watch, p: &[V3], w: &[f64], wsum: f64, mean: V3) -> [f64; 6] {
    let w = w.get(..p.len()).unwrap_or(w);
    wcov_by(watch, |i| p[i], w, wsum, mean)
}

/// wcov of the points q(0), q(1), ... (one per weight), never stored.
pub fn wcov_by(watch: &Watch, q: impl Fn(usize) -> V3, w: &[f64], wsum: f64, mean: V3) -> [f64; 6] {
    let mut c = [0.0; 6];
    for span in watch.spans(w.len()) {
        for i in span {
            let (q, wi) = (q(i), w[i]);
            let (x, y, z) = (q[0] - mean[0], q[1] - mean[1], q[2] - mean[2]);
            c[0] += wi * x * x;
            c[1] += wi * x * y;
            c[2] += wi * x * z;
            c[3] += wi * y * y;
            c[4] += wi * y * z;
            c[5] += wi * z * z;
        }
    }
    let s = 1.0 / wsum;
    c.map(|v| v * s)
}
