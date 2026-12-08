//! The mesh's bends: at every vertex, each two of its edges meeting at a shallow angle (BENDS, 180 degrees straight
//! on), bucketed by the angle, with their lengths and how far the vertex stands off the line through their far ends
//! (its sag). Two edges meeting almost straight on are chords of a curve the mesh was faceted from: their sags show
//! how coarsely it was faceted, and so the tolerances its surfaces hold it within ([`Bends::tolerances`]).

use super::geom::{V3, cross, dot, norm, sub};
use super::mesh::{Mesh, exact_key};
use super::watch::{Error, Watch, map_bytes, vec_bytes};
use std::collections::HashMap;

/// The buckets' bounds (degrees, 180 straight on): each from one bound up to the next, the last up to it inclusive;
/// wide at sharp bends, narrow near straight on (each about 0.6 times as far from straight as the one before), where
/// a curve's chords meet.
pub const BENDS: [f64; 9] = [140.0, 156.0, 166.0, 172.0, 175.0, 177.0, 178.0, 178.5, 179.0];

/// The sharpest angle (degrees) a curve's chords meet at: the buckets from it on are read for the face tolerance
/// (Bends::curve_chord_p95); sharper bends are mostly creases and corners.
pub const CURVE_BEND: f64 = 172.0;

/// The fewest pairs of edges the gentlest bucket needs before the tolerances are read from it.
pub const FEWEST_CHORDS: usize = 10;

/// The pairs of edges meeting at angles from `from` up to `to` (degrees).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bucket {
    pub from: f64,
    pub to: f64,
    /// The pairs of edges.
    pub pairs: usize,
    /// Both edges' lengths of every pair, summed.
    pub length: f64,
    /// The median and the 95th percentile of the vertices' sags (their distance from the line through the far ends).
    pub sag_median: f64,
    pub sag_p95: f64,
    /// The median and the 95th percentile of the edges' chord sags: each edge a chord of the circle through the vertex
    /// and both far ends, its midpoint's distance from that circle (chord_sag), what a facet's face distance is.
    pub chord_median: f64,
    pub chord_p95: f64,
}

/// Every bucket of [`BENDS`], with the mesh's vertices counted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bends {
    pub buckets: Vec<Bucket>,
    pub vertices: usize,
    /// The 95th percentile of the edges' chord sags in every bucket from CURVE_BEND on, together.
    pub curve_chord_p95: f64,
}

impl Bends {
    /// The tolerances (mm) the bends show: the point tolerance the gentlest bucket's median vertex sag (a vertex on
    /// a curve placed within the typical sag), the face tolerance the 95th percentile chord sag of every bucket from
    /// CURVE_BEND on (an edge's midpoint strays from its curve by its chord's sag, the coarsest chords bending the
    /// most). None when the gentlest bucket holds fewer than FEWEST_CHORDS pairs (a mesh of flat faces, or one faceted
    /// too coarsely to show its chords) or no sag at all.
    pub fn tolerances(&self) -> Option<(f64, f64)> {
        let b = self.buckets.last()?;
        (b.pairs >= FEWEST_CHORDS && b.sag_median > 0.0 && self.curve_chord_p95.is_finite()).then_some((b.sag_median, self.curve_chord_p95))
    }
}

/// The first pass, before any other: the mesh's bends, and from them (Bends::tolerances) both tolerances (mm): the
/// point tolerance (Mesh::set_tolerance; at least the mesh's, at most MAX_TOL x the diagonal) and the least a facet's
/// edges' midpoints may stray from their surface (painting::Settings::face_floor; at least that point tolerance),
/// each chord otherwise by its own sag. None for both when the bends show too few chords.
pub fn auto_tolerances(mesh: &Mesh, watch: &Watch) -> Result<(Bends, Option<(f64, f64)>), Error> {
    let bends = bends(mesh, watch);
    watch.check()?;
    let most = super::measurements::MAX_TOL * mesh.diagonal;
    let both = bends.tolerances().map(|(p, f)| {
        let point = p.clamp(mesh.exact(), most.max(mesh.exact()));
        (point, f.max(point))
    });
    Ok((bends, both))
}

/// The bucket of [`BENDS`] an angle falls in, none outside them.
fn bucket_of(angle: f64) -> Option<usize> {
    let (first, last) = (BENDS[0], BENDS[BENDS.len() - 1]);
    if !(first..=last).contains(&angle) {
        return None;
    }
    Some(BENDS.windows(2).position(|w| angle < w[1]).unwrap_or(BENDS.len() - 2))
}

/// How far the midpoint of a chord `e` long lies from a circle of radius `r` it spans (0 for a straight line, an
/// infinite or no radius).
fn chord_sag(r: f64, e: f64) -> f64 {
    if !(r.is_finite() && r > 0.0) {
        return 0.0;
    }
    let half = (0.5 * e).min(r);
    r - (r * r - half * half).sqrt()
}

/// The value at fraction `q` (0 to 1) of `v` sorted, NaN for none (reorders `v`).
fn quantile(v: &mut [f64], q: f64) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    let at = ((q * (v.len() - 1) as f64).round() as usize).min(v.len() - 1);
    let (_, x, _) = v.select_nth_unstable_by(at, f64::total_cmp);
    *x
}

/// The mesh's bends (see the module); empty once the work is to stop.
pub fn bends(mesh: &Mesh, watch: &Watch) -> Bends {
    // each vertex's neighbours along the edges of facets with an area
    let mut around: HashMap<[u64; 3], (V3, Vec<V3>)> = HashMap::new();
    let mut charge = watch.charge("the mesh's bends");
    for (i, t) in watch.indices(mesh.count).enumerate() {
        if mesh.degenerate.get(t).copied().unwrap_or(true) {
            continue;
        }
        for k in 0..3 {
            let (a, b) = (mesh.corner(t, k), mesh.corner(t, (k + 1) % 3));
            for (p, q) in [(a, b), (b, a)] {
                let near = &mut around.entry(exact_key(p)).or_insert_with(|| (p, Vec::new())).1;
                if !near.iter().any(|&o| exact_key(o) == exact_key(q)) {
                    near.push(q);
                }
            }
        }
        if charge.at(i, || map_bytes(&around).saturating_add(6 * i * size_of::<V3>())) {
            return Bends::default();
        }
    }
    if watch.stopped() {
        return Bends::default();
    }
    // the vertices in their positions' order (the map's own is not fixed)
    let mut vertices: Vec<&(V3, Vec<V3>)> = around.values().collect();
    vertices.sort_unstable_by_key(|a| exact_key(a.0));
    let buckets = BENDS.len() - 1;
    let (mut pairs, mut length) = (vec![0usize; buckets], vec![0.0f64; buckets]);
    let mut sags: Vec<Vec<f64>> = vec![Vec::new(); buckets];
    let mut chords: Vec<Vec<f64>> = vec![Vec::new(); buckets];
    let mut held = 0usize;
    for (v, near) in watch.watched(vertices.iter().copied()) {
        let edges: Vec<(V3, f64)> = near.iter().map(|&q| (sub(q, *v), norm(sub(q, *v)))).collect();
        for (i, &(e, l)) in edges.iter().enumerate() {
            for (j, &(f, m)) in edges.iter().enumerate().skip(i + 1) {
                if !(l > 0.0 && m > 0.0) {
                    continue;
                }
                let angle = (dot(e, f) / (l * m)).clamp(-1.0, 1.0).acos().to_degrees();
                let Some(b) = bucket_of(angle) else { continue };
                let (Some(&p), Some(&q)) = (near.get(i), near.get(j)) else { continue };
                // the vertex's distance from the line through the two far ends
                let chord = sub(q, p);
                let span = norm(chord);
                let sag = if span > 0.0 { norm(cross(sub(*v, p), chord)) / span } else { 0.0 };
                // the circle through the vertex and both far ends: its radius the triangle's sides' product over twice
                // its area (twice the area: the edges' cross product)
                let twice = norm(cross(e, f));
                let r = if twice > 0.0 { l * m * span / (2.0 * twice) } else { f64::INFINITY };
                if let (Some(n), Some(s), Some(list), Some(cs)) = (pairs.get_mut(b), length.get_mut(b), sags.get_mut(b), chords.get_mut(b)) {
                    *n += 1;
                    *s += l + m;
                    list.push(sag);
                    cs.push(chord_sag(r, l));
                    cs.push(chord_sag(r, m));
                    held += 1;
                }
            }
        }
        if charge.at(held, || map_bytes(&around).saturating_add(sags.iter().chain(&chords).map(vec_bytes).sum::<usize>())) {
            return Bends::default();
        }
    }
    if watch.stopped() {
        return Bends::default();
    }
    let mut curves: Vec<f64> = (0..buckets).filter(|&b| BENDS[b] >= CURVE_BEND).flat_map(|b| chords.get(b).cloned().unwrap_or_default()).collect();
    let curve_chord_p95 = quantile(&mut curves, 0.95);
    let buckets = (0..buckets)
        .map(|b| {
            let mut list = sags.get(b).cloned().unwrap_or_default();
            let mut cs = chords.get(b).cloned().unwrap_or_default();
            Bucket {
                from: BENDS[b],
                to: BENDS[b + 1],
                pairs: pairs.get(b).copied().unwrap_or(0),
                length: length.get(b).copied().unwrap_or(0.0),
                sag_median: quantile(&mut list, 0.5),
                sag_p95: quantile(&mut list, 0.95),
                chord_median: quantile(&mut cs, 0.5),
                chord_p95: quantile(&mut cs, 0.95),
            }
        })
        .collect();
    Bends { buckets, vertices: vertices.len(), curve_chord_p95 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buckets() {
        assert_eq!(bucket_of(139.9), None);
        assert_eq!(bucket_of(140.0), Some(0));
        assert_eq!(bucket_of(155.9), Some(0));
        assert_eq!(bucket_of(178.5), Some(7));
        assert_eq!(bucket_of(179.0), Some(7));
        assert_eq!(bucket_of(179.5), None);
    }

    #[test]
    fn chord_sags() {
        // a quarter circle's chord of radius 1: its midpoint 1 - cos 45 degrees off the circle
        let e = 2.0 * (std::f64::consts::FRAC_PI_4).sin();
        assert!((chord_sag(1.0, e) - (1.0 - std::f64::consts::FRAC_PI_4.cos())).abs() < 1e-12);
        assert_eq!(chord_sag(f64::INFINITY, 1.0), 0.0);
    }
}
