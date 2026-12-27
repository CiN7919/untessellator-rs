//! The map as the face is seen: its vertices looked at along its facets' mean normal, its long bend straightened. The
//! mean-value map needs its border convex to be sure not to fold, so a side with a notch in it is laid flat: the facets
//! beside the notch are crowded together, those with all their corners on it collapse, and a surface fitted from there
//! may double back over the face, each vertex held by one layer or the other. Seen, a notch stays a notch and the
//! facets keep their shapes, but for their slant; a face that turns too far to be seen whole from one side has no such
//! map.

use super::super::geom::*;
use super::super::watch::Watch;
use super::guides::folds;
use super::{Refused, Region};

/// The numbers of the curve the face's middle is straightened along: a quartic, which follows a bend that turns twice
/// (an S with its ends curling) and is smooth enough to be no feature of its own.
const CURVE: usize = 5;

/// The parameters of the vertices of `r`: u along the face as seen (the longest way it lies, over half its length, so
/// about -1 to 1), v across it to the same scale, from the middle of the face there (a quartic of u, by the facets' areas).
/// That moves each vertex across alone, by an amount its u gives, so no facet turns over that was not seen from behind.
/// None where one is (of `whole`: see [`folds`]), or the face has no such numbers.
///
/// # Errors
/// `Refused::Stopped` once the watch stopped.
pub(super) fn seen(r: &Region, whole: &[[u32; 3]], watch: &Watch) -> Result<Option<Vec<[f64; 2]>>, Refused> {
    let corners = |t: &[u32; 3]| t.map(|v| r.points.get(v as usize).copied().unwrap_or_default());
    // the facets' middles and areas
    let mut held = watch.charge("a patch as it is seen");
    let mut facing = [0.0; 3];
    let mut middles: Vec<V3> = Vec::with_capacity(r.tris.len());
    let mut areas: Vec<f64> = Vec::with_capacity(r.tris.len());
    if held.set(r.tris.len() * (size_of::<V3>() + size_of::<f64>()) + r.points.len() * size_of::<[f64; 2]>()) {
        watch.check()?;
    }
    for t in watch.watched(&r.tris) {
        let [a, b, c] = corners(t);
        let n = scale(cross(sub(b, a), sub(c, a)), 0.5);
        facing = add(facing, n);
        middles.push(scale(add(add(a, b), c), 1.0 / 3.0));
        areas.push(norm(n));
    }
    watch.check()?;
    let area: f64 = watch.watched(&areas).sum();
    let normal = normalize(facing);
    if !(area > 0.0 && area.is_finite() && norm(facing) > 0.0 && finite3(normal)) {
        return Ok(None);
    }
    // the longest way it lies, square to the way it is seen
    let mean = wmean(watch, &middles, &areas, area);
    let (values, axes) =
        eigen3(wcov_by(watch, |i| middles.get(i).map_or(mean, |&m| sub(m, scale(normal, dot(sub(m, mean), normal)))), &areas, area, mean));
    let longest = (0..3).max_by(|&i, &j| cmp_f64(values[i], values[j])).unwrap_or(0);
    let along = normalize(sub(axes[longest], scale(normal, dot(axes[longest], normal))));
    let across = cross(normal, along);
    let half = watch.watched(&r.points).map(|&p| dot(sub(p, mean), along).abs()).fold(0.0, f64::max);
    watch.check()?;
    if !(half > 0.0 && half.is_finite() && finite3(across)) {
        return Ok(None);
    }
    let at = |p: V3| [dot(sub(p, mean), along) / half, dot(sub(p, mean), across) / half];
    let powers = |u: f64| {
        let mut row = [1.0; CURVE];
        for k in 1..CURVE {
            row[k] = row[k - 1] * u;
        }
        row
    };
    let (mut a, mut b) = ([[0.0; CURVE]; CURVE], [0.0; CURVE]);
    for (&m, &w) in watch.watched(middles.iter().zip(&areas)) {
        let [u, v] = at(m);
        accumulate(&mut a, &mut b, powers(u), w / area, v);
    }
    watch.check()?;
    let Some(curve) = solve_scaled(a, b) else { return Ok(None) };
    let uv = watch.map(&r.points, |&p| {
        let [u, v] = at(p);
        [u, v - powers(u).iter().zip(&curve).map(|(x, c)| x * c).sum::<f64>()]
    });
    watch.check()?;
    if watch.watched(&uv).any(|p| !(p[0].is_finite() && p[1].is_finite())) || folds(r, whole, &uv, &[], &[], watch)? {
        watch.check()?;
        return Ok(None);
    }
    Ok(Some(uv))
}
