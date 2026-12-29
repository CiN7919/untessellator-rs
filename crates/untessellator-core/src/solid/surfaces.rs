//! How far points are from a solid's analytic surfaces, and which way.

use super::super::geom::{V3, add, dot, norm, perp, scale, solve3, sub};
use super::super::watch::Watch;
use super::Surface;
use std::f64::consts::PI;

/// The distance from the axis through o along a, the unit direction away from it, and the height along it.
pub(super) fn polar(p: V3, o: V3, a: V3) -> (f64, V3, f64) {
    let d = sub(p, o);
    let z = dot(d, a);
    let r = sub(d, scale(a, z));
    let rho = norm(r);
    (rho, if rho > 0.0 { scale(r, 1.0 / rho) } else { perp(a) }, z)
}

/// A cone's apex, where its half angle is one a cone has.
pub fn apex(s: &Surface) -> Option<V3> {
    match s {
        Surface::Cone { frame, radius, half_angle } if *half_angle > 0.0 && *half_angle < PI / 2.0 => {
            Some(sub(frame.origin, scale(frame.axis, radius / half_angle.tan())))
        }
        _ => None,
    }
}

/// The signed distance of p from an analytic surface (positive on the side its normal points to) and the unit
/// direction it grows in; None for any other surface. A cone is both its nappes (the distance from the nearer); a
/// torus whose tube reaches its axis is both its sheets (the distance from the nearer, positive outside both and
/// inside both, so that it changes side through each: there the direction is not the surface's own normal).
#[inline]
pub fn off(s: &Surface, p: V3) -> Option<(f64, V3)> {
    match s {
        Surface::Plane { frame } => Some((dot(sub(p, frame.origin), frame.axis), frame.axis)),
        Surface::Cylinder { frame, radius } => {
            let (rho, e, _) = polar(p, frame.origin, frame.axis);
            Some((rho - radius, e))
        }
        Surface::Cone { frame, half_angle, .. } => {
            let (rho, e, z) = polar(p, apex(s)?, frame.axis);
            let (sn, cs) = half_angle.sin_cos();
            let up = if z < 0.0 { -1.0 } else { 1.0 };
            Some((rho * cs - z.abs() * sn, sub(scale(e, cs), scale(frame.axis, sn * up))))
        }
        Surface::Sphere { frame, radius } => {
            let d = sub(p, frame.origin);
            let n = norm(d);
            Some((n - radius, if n > 0.0 { scale(d, 1.0 / n) } else { frame.axis }))
        }
        Surface::Torus { frame, major, minor } => {
            let (rho, e, z) = polar(p, frame.origin, frame.axis);
            let side = |sg: f64| {
                let x = sg * rho - major;
                let h = x.hypot(z);
                (h - minor, if h > 0.0 { add(scale(e, sg * x / h), scale(frame.axis, z / h)) } else { frame.axis })
            };
            let near = side(1.0);
            if major > minor {
                return Some(near);
            }
            // the tube reaches the axis: two sheets, the outer and the inner one. The nearer one's distance, its
            // side turned where p is inside the other's tube, so that the side changes through either sheet and
            // nowhere else
            let far = side(-1.0);
            let (own, other) = if near.0.abs() <= far.0.abs() { (near, far.0) } else { (far, near.0) };
            let turn = if other < 0.0 { -1.0 } else { 1.0 };
            Some((own.0 * turn, scale(own.1, turn)))
        }
        _ => None,
    }
}

/// The poles of a surface: where its parameter round its axis has no value. A cone's apex, the two points of a
/// sphere on its axis, the two where the tube of a torus meets its axis.
pub(super) fn poles(s: &Surface) -> Vec<V3> {
    match s {
        Surface::Cone { .. } => apex(s).into_iter().collect(),
        Surface::Sphere { frame, radius } => vec![add(frame.origin, scale(frame.axis, *radius)), sub(frame.origin, scale(frame.axis, *radius))],
        Surface::Torus { frame, major, minor } if minor.abs() >= major.abs() => {
            let h = (minor * minor - major * major).max(0.0).sqrt();
            vec![add(frame.origin, scale(frame.axis, h)), sub(frame.origin, scale(frame.axis, h))]
        }
        _ => Vec::new(),
    }
}

/// The least radius a surface curves with (for a cone, at `rho` from its axis): None for a plane or a surface not
/// analytic.
pub(super) fn bend(s: &Surface, rho: f64) -> Option<f64> {
    match s {
        Surface::Cylinder { radius, .. } | Surface::Sphere { radius, .. } => Some(radius.abs()),
        Surface::Cone { half_angle, .. } => Some(rho / half_angle.cos().max(1e-12)),
        Surface::Torus { minor, .. } => Some(minor.abs()),
        _ => None,
    }
}

/// The distance of q from the segment a b.
pub(super) fn segment_distance(q: V3, a: V3, b: V3) -> f64 {
    let d = sub(b, a);
    let l2 = dot(d, d);
    let f = if l2 > 0.0 { (dot(sub(q, a), d) / l2).clamp(0.0, 1.0) } else { 0.0 };
    norm(sub(q, add(a, scale(d, f))))
}

/// The point nearest all the surfaces, from p: Gauss–Newton steps on the sum of their squared distances (damped: two
/// surfaces meet along a curve, tangent ones leave a direction free), and how far it stays from the farthest of them.
pub(super) fn meet(on: &[&Surface], p: V3, watch: &Watch) -> (V3, f64) {
    let left = |x: V3| watch.watched(on).filter_map(|s| off(s, x)).map(|d| d.0.abs()).fold(0.0, f64::max);
    let (mut x, mut best) = (p, left(p));
    for _ in 0..30 {
        let (mut a, mut b) = ([[0.0; 3]; 3], [0.0; 3]);
        for s in watch.watched(on) {
            let Some((d, n)) = off(s, x) else { continue };
            for r in 0..3 {
                for c in 0..3 {
                    a[r][c] += n[r] * n[c];
                }
                b[r] -= n[r] * d;
            }
        }
        let damp = 1e-9 * (a[0][0] + a[1][1] + a[2][2]);
        for (k, row) in a.iter_mut().enumerate() {
            row[k] += damp;
        }
        let Some(step) = solve3(a, b) else { break };
        // halved until it brings the farthest surface nearer
        let mut f = 1.0;
        let mut moved = false;
        for _ in 0..20 {
            let y = add(x, scale(step, f));
            let l = left(y);
            if l < best {
                (x, best, moved) = (y, l, true);
                break;
            }
            f *= 0.5;
        }
        if !moved {
            break;
        }
    }
    (x, best)
}
