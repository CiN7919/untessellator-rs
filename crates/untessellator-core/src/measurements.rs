//! MEASUREMENTS: every measure of a painting, in one place.
//!
//! How far the mesh is from the surfaces it was painted onto: the studio's deviation views (js/studio/studio.js
//! measureTriangle, deviationBand), as numbers.
//!
//! Every corner's distance from its group's surface is measured, divided by the part's diagonal so parts of any size
//! compare. A group's verdict is its farthest corner's, on the export check's bars: up to PREFLIGHT_DEV (1e-5) it is on
//! its surface (or the part's tolerance, Mesh::on_rel, or the group's own when it has one, Group::tol); up to DOUBT_DEV (1e-3), or twice the tolerance when that is
//! more, doubtful; past that likely wrong. A group with no surface (freeform) has none.
//!
//! And every other measure of a surface against facets, in one place: a corner's distance, a facet's angle to the
//! surface and the distance of its interior, whether a facet faces along a surface (as a chord of a curved one may)
//! and whether a surface holds a facet, a set of facets or its vertices, and a given surface as a set's fit. The
//! regions, the validator and the viewer measure with them.
//!
//! And the outlines: the boundary between groups, its length (the perimeter) and its turning (outline: how smooth
//! it is), the length of the edge two facets share, the perimeter of a painting's regions, and a region's
//! area and perimeter as a facet joins or leaves it (the regions' fill and compactness).

use super::geom::*;
use super::hashing::{HashMap, HashSet};
use super::mesh::{Mesh, exact_key};
use super::nurbs::Nurbs;
use super::painting::Painted;
use super::surface::Surface;
use super::watch::Watch;

/// Up to this (x the diagonal) a group is on its surface (the export's preflight bar).
pub const PREFLIGHT_DEV: f64 = 1e-5;
/// Past this a group is likely wrong (the export check's doubt bar; right 94-100% of the time on Onshape parts).
pub const DOUBT_DEV: f64 = 1e-3;
/// The most a tolerance may be (x the diagonal; Mesh::set_tolerance): past it a surface holds what it should not.
pub const MAX_TOL: f64 = 1e-2;

/// The bar past which a group is likely wrong, for a part on its surface up to `on_rel`: DOUBT_DEV, or twice the
/// tolerance when that is more (a tolerance raised past half of DOUBT_DEV keeps a doubtful band above it).
pub fn doubt_rel(on_rel: f64) -> f64 {
    DOUBT_DEV.max(2.0 * on_rel)
}
/// The heat map's log10 range per corner (an exact zero has no log).
pub const LEVEL_RANGE: (f64, f64) = (-12.0, 3.0);
/// A corner with no surface to measure against.
pub const NO_LEVEL: f64 = -100.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    On,
    Maybe,
    Off,
    None,
}

impl Verdict {
    /// The verdict of a farthest corner `worst_rel` x the diagonal off, on its surface up to `on_rel`.
    pub fn of(worst_rel: f64, on_rel: f64) -> Verdict {
        if worst_rel.is_nan() {
            Verdict::None
        } else if worst_rel <= on_rel {
            Verdict::On
        } else if worst_rel <= doubt_rel(on_rel) {
            Verdict::Maybe
        } else {
            Verdict::Off
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Verdict::On => "on",
            Verdict::Maybe => "maybe",
            Verdict::Off => "off",
            Verdict::None => "none",
        }
    }
}

/// One group's deviation: distances of its distinct vertices from its surface (absolute and x the diagonal).
#[derive(Clone, Copy, Debug)]
pub struct GroupDeviation {
    pub max: f64,
    pub rms: f64,
    pub p95: f64,
    pub mean: f64,
    pub max_rel: f64,
    pub verdict: Verdict,
}

/// The whole part's deviation.
pub struct Deviation {
    /// log10(distance / diagonal) of every corner (3 per triangle), clamped to LEVEL_RANGE; NO_LEVEL off any surface.
    pub levels: Vec<f32>,
    /// Each triangle's farthest corner, x the diagonal; NaN with no surface.
    pub triangle: Vec<f64>,
    /// Per group, in the order of `Painted::groups`.
    pub groups: Vec<GroupDeviation>,
    /// Area shares of the part on its surface, doubtful, likely wrong, with no surface (unpainted counts as none).
    pub share: [f64; 4],
    /// The part's farthest painted corner from its surface, x the diagonal.
    pub worst_rel: f64,
    /// Area-weighted RMS of the corners' distances, x the diagonal, over groups with a surface.
    pub rms_rel: f64,
}

/// Stopped by `watch`, it measures what it reached: the caller checks the watch before using it. A painting that is
/// not of this mesh is measured as far as it fits: a group's facet the mesh has none of is left out, a facet the
/// painting's owners do not reach is in no group.
pub fn measure(mesh: &Mesh, painted: &Painted, watch: &Watch) -> Deviation {
    let diag = if mesh.diagonal > 0.0 { mesh.diagonal } else { 1.0 };
    // its tables by corner and by facet, in the ledger (over the quota, it stops as at a cancel)
    let mut held = watch.charge("the deviation");
    held.set(mesh.count.saturating_mul(3 * size_of::<f32>() + size_of::<f64>()));
    let mut levels = vec![NO_LEVEL as f32; mesh.count * 3];
    let mut triangle = vec![f64::NAN; mesh.count];
    let mut groups = Vec::with_capacity(painted.groups.len());
    let (mut share, mut total) = ([0.0f64; 4], 0.0);
    let (mut worst_rel, mut sq, mut sq_area) = (0.0f64, 0.0, 0.0);
    for g in watch.watched(&painted.groups) {
        let t0 = watch.step_clock();
        let area: f64 = watch.watched(&g.tris).filter_map(|&t| mesh.areas.get(t)).sum();
        // a corner's distance from the group's surface, or its patch's (from its foot on it)
        let from = |q: V3| match (&g.surface, &g.patch) {
            (Some(s), _) => s.distance(q).abs(),
            (None, Some(n)) => n.distance(q).abs(),
            (None, None) => f64::NAN,
        };
        if g.surface.is_none() && g.patch.is_none() {
            groups.push(GroupDeviation { max: f64::NAN, rms: f64::NAN, p95: f64::NAN, mean: f64::NAN, max_rel: f64::NAN, verdict: Verdict::None });
            share[3] += area;
            continue;
        }
        // each corner's distance, asked once: the facets round a corner share it, and a patch is slow to ask
        let mut seen: HashMap<[u64; 3], f64> = HashMap::default();
        let mut d: Vec<f64> = Vec::new();
        for &t in watch.watched(&g.tris) {
            let Some(&facet_area) = mesh.areas.get(t) else { continue };
            let (Some(worst), Some(corners)) = (triangle.get_mut(t), levels.as_chunks_mut::<3>().0.get_mut(t)) else { continue };
            let mut tw = 0.0f64;
            for (k, level) in corners.iter_mut().enumerate() {
                let q = mesh.corner(t, k);
                let dist = *seen.entry(exact_key(q)).or_insert_with(|| {
                    let dist = from(q);
                    let dist = if dist.is_nan() { f64::INFINITY } else { dist }; // a NaN distance counts as far
                    d.push(dist);
                    dist
                });
                let rel = dist / diag;
                *level = rel.log10().clamp(LEVEL_RANGE.0, LEVEL_RANGE.1) as f32;
                tw = tw.max(rel);
                sq += facet_area / 3.0 * rel * rel;
            }
            sq_area += facet_area;
            *worst = tw;
        }
        d.sort_by(|a, b| cmp_f64(*a, *b));
        let n = d.len().max(1) as f64;
        let max = d.last().copied().unwrap_or(0.0);
        let gd = GroupDeviation {
            max,
            rms: (watch.watched(&d).map(|v| v * v).sum::<f64>() / n).sqrt(),
            p95: d.get(((0.95 * (d.len().max(1) - 1) as f64).round()) as usize).copied().unwrap_or(0.0),
            mean: watch.watched(&d).sum::<f64>() / n,
            max_rel: max / diag,
            // judged against the tolerance its surface holds it within (a region's own), never below the mesh's
            verdict: Verdict::of(max / diag, g.tol.map_or(mesh.on_rel, |t| (t / diag).max(mesh.on_rel))),
        };
        worst_rel = worst_rel.max(gd.max_rel);
        share[match gd.verdict {
            Verdict::On => 0,
            Verdict::Maybe => 1,
            Verdict::Off => 2,
            Verdict::None => 3,
        }] += area;
        groups.push(gd);
        watch.worked("a group's deviation measured", g.tris.len(), t0);
    }
    for (t, &facet_area) in watch.watched(mesh.areas.iter().enumerate()) {
        total += facet_area;
        if painted.owner.get(t).is_none_or(|&o| o < 0) {
            share[3] += facet_area;
        }
    }
    if total > 0.0 {
        for s in share.iter_mut() {
            *s /= total;
        }
    }
    let rms_rel = if sq_area > 0.0 { (sq / sq_area).sqrt() } else { f64::NAN };
    Deviation { levels, triangle, groups, share, worst_rel, rms_rel }
}

// ── a surface against facets ────────────────────────────────────────────────

/// The angle (degrees) between facet `t`'s normal and `s`'s normal at the facet's centre, either way round (face
/// based: a surface may pass through every corner and still lean against the facet). The viewer's face-angle view
/// shows it, and the regions judge facets by it (faces_along). A degenerate facet: 0.
pub fn face_angle(t: usize, mesh: &Mesh, s: &Surface) -> f64 {
    if mesh.degenerate.get(t).copied().unwrap_or(true) {
        return 0.0;
    }
    dot(mesh.normals[t], s.normal(mesh.centroids[t])).abs().min(1.0).acos().to_degrees()
}

/// [`face_angle`] against a patch: its normal at the foot of the facet's centre.
pub fn patch_face_angle(t: usize, mesh: &Mesh, n: &Nurbs) -> f64 {
    if mesh.degenerate.get(t).copied().unwrap_or(true) {
        return 0.0;
    }
    dot(mesh.normals[t], n.normal(mesh.centroids[t])).abs().min(1.0).acos().to_degrees()
}

/// [`face_distances`] against a patch: each point's distance from its foot on it, asked of `from` (which may keep them:
/// the facets beside `t` ask for the same points).
pub fn patch_face_distances(t: usize, mesh: &Mesh, mut from: impl FnMut(V3) -> f64) -> [f64; 6] {
    let p = [mesh.corner(t, 0), mesh.corner(t, 1), mesh.corner(t, 2)];
    let mut d = [0.0; 6];
    for k in 0..3 {
        d[2 * k] = from(p[k]).abs();
        d[2 * k + 1] = from(scale(add(p[k], p[(k + 1) % 3]), 0.5)).abs();
    }
    d
}

/// The distances from `s` of facet `t`'s six points: each corner, then the midpoint of the edge from it to the next
/// (corner 0, edge 0-1, corner 1, edge 1-2, corner 2, edge 2-0). On a curved surface a facet is a chord: its corners
/// on the surface, its edges' midpoints off it by the chord's sag.
pub fn face_distances(t: usize, mesh: &Mesh, s: &Surface) -> [f64; 6] {
    let p = [mesh.corner(t, 0), mesh.corner(t, 1), mesh.corner(t, 2)];
    let mut d = [0.0; 6];
    for k in 0..3 {
        d[2 * k] = s.distance(p[k]).abs();
        d[2 * k + 1] = s.distance(scale(add(p[k], p[(k + 1) % 3]), 0.5)).abs();
    }
    d
}

/// How far a facet's edges' midpoints may lie from the surface holding it (lies_along).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FaceTol {
    /// By the chord each edge is: the sag a chord of its length has on the surface, along the edge's direction
    /// (chord_sag), CHORD_SAG_MARGIN times, past the corners' tolerance.
    Chord,
    /// Within this distance (mm), at least the corners' tolerance.
    Within(f64),
    /// By the chord each edge is (as Chord), or within this distance (mm) where that allows more: a mesh whose
    /// vertices stray off their surfaces strays at its midpoints too, whatever its chords' sag.
    ChordAtLeast(f64),
}

/// A chord's midpoint may lie this many times as far off its surface as the chord would sag on it (FaceTol::Chord):
/// a surface's curvature changes along a chord (a torus's, a cone's), and a fit leaves its corners a little off.
pub const CHORD_SAG_MARGIN: f64 = 1.5;

/// How many times the corners' rounding a chord may be longer than one of a quarter turn and still be told as one
/// ([`chord_sag`]): its two ends' and the radius's.
const QUARTER_ROUNDINGS: f64 = 2.0;

/// The sag of the chord from `a` to `b` of `s`: how far its midpoint lies from the surface were its ends on it, by the
/// surface's curvature along the chord's direction where its midpoint falls on it (a cylinder curves round its axis,
/// not along it). A chord spanning more than a quarter turn of that curve (a cap's edge across a rim) is no chord of
/// it: no sag. One of a quarter turn is a chord, told to the mesh's `rounding` ([`Mesh::rounding`]): a curve cut in
/// four has such chords, and its corners' rounding must not decide which of them is one.
pub fn chord_sag(s: &Surface, a: V3, b: V3, rounding: f64) -> f64 {
    if matches!(s, Surface::Plane { .. }) {
        return 0.0;
    }
    let (m, e) = (scale(add(a, b), 0.5), sub(b, a));
    let len = norm(e);
    if len <= 0.0 || !len.is_finite() {
        return 0.0;
    }
    let n = s.normal(m);
    // the curvature where the chord's midpoint falls on the surface (the midpoint itself lies inside a convex curve)
    let m = sub(m, scale(n, s.distance(m)));
    let d = scale(e, 1.0 / len);
    let tangent = sub(d, scale(n, dot(d, n)));
    let tn = norm(tangent);
    if tn <= 1e-12 {
        return 0.0;
    }
    let tangent = scale(tangent, 1.0 / tn);
    // the normal curvature along the chord: of a sphere its own; of a surface of revolution round the parallel
    // (Meusnier: the normal's share pointing off the axis over the distance from it) and along the meridian
    let revolution = |axis: V3, centre: V3, meridian: f64| {
        let w = sub(m, centre);
        let r = sub(w, scale(axis, dot(w, axis)));
        let rho = norm(r);
        if rho <= 1e-12 {
            return f64::INFINITY;
        }
        let out = scale(r, 1.0 / rho);
        let parallel = normalize(cross(axis, out));
        let c = dot(tangent, parallel);
        c * c * dot(n, out).abs() / rho + (1.0 - c * c) * meridian
    };
    let k = match *s {
        Surface::Plane { .. } => 0.0,
        Surface::Sphere { radius, .. } => 1.0 / radius.abs(),
        Surface::Cylinder { axis, point, .. } => revolution(axis, point, 0.0),
        Surface::Cone { axis, apex, .. } => revolution(axis, apex, 0.0),
        Surface::Torus { axis, center, minor, .. } => revolution(axis, center, 1.0 / minor.abs()),
    };
    if !(k > 0.0) || !k.is_finite() {
        return 0.0;
    }
    let (r, half) = (1.0 / k, 0.5 * len);
    // the chord's length and the radius are each known to about the corners' rounding (a curve no larger than that has
    // no chords to tell)
    let quarter = r * std::f64::consts::FRAC_1_SQRT_2 * (1.0 + 1e-9) + QUARTER_ROUNDINGS * rounding;
    if half > quarter || half >= r {
        return 0.0;
    }
    r - (r * r - half * half).sqrt()
}

/// Facet `t` lies along `s` by its face distance (face_distances): each of its edges' midpoints within what `face`
/// allows it past `tol` (FaceTol: the chord's own sag, or a set distance), as a facet's midpoints lie no farther off a
/// plane than its corners; by its chords, it also faces as the surface does at its centre, to within half the angle
/// its edges span (CHORD_LEAN_SLACK more). A chord of a curved surface sags off it at its midpoints, and a facet across a curved
/// surface (a cap on a rim) sits far off it there. Its corners are not judged here (holds_face). A degenerate
/// facet: true.
pub(crate) fn lies_along(t: usize, mesh: &Mesh, s: &Surface, tol: f64, face: FaceTol) -> bool {
    if mesh.degenerate.get(t).copied().unwrap_or(true) {
        return true;
    }
    let p = [mesh.corner(t, 0), mesh.corner(t, 1), mesh.corner(t, 2)];
    let mut span = 0.0f64;
    let along = (0..3).all(|k| {
        let (a, b) = (p[k], p[(k + 1) % 3]);
        let allowed = match face {
            FaceTol::Within(f) => f.max(tol),
            FaceTol::Chord | FaceTol::ChordAtLeast(_) => {
                let sag = chord_sag(s, a, b, mesh.rounding);
                // half the angle the chord spans of its curve: its half length over the curve's radius, the radius
                // from the sag (r = (h^2 + g^2) / 2g)
                let half = 0.5 * norm(sub(b, a));
                if sag > 0.0 && half > 0.0 {
                    let r = (half * half + sag * sag) / (2.0 * sag);
                    span = span.max((half / r).min(1.0).asin());
                }
                let chord = tol + CHORD_SAG_MARGIN * sag;
                if let FaceTol::ChordAtLeast(f) = face { chord.max(f) } else { chord }
            }
        };
        s.distance(scale(add(a, b), 0.5)).abs() <= allowed
    });
    // a chord faces as its surface does to within half the angle its edges span: a facet whose edges are each a chord of
    // one curve but that lies across it (a cap with its corners on a rim) faces far off it
    along
        && (matches!(face, FaceTol::Within(_)) || {
            let c = s.normal(mesh.centroids[t]);
            let lean = dot(mesh.normals[t], c).abs().min(1.0).acos();
            lean <= span + CHORD_LEAN_SLACK.to_radians()
        })
}

/// How much further than half the angle its edges span a chord's facet may face off its surface (degrees,
/// FaceTol::Chord): a facet's own normal is its corners' rounding, and a curve's curvature changes along a chord.
pub const CHORD_LEAN_SLACK: f64 = 15.0;

/// `s` holds facet `t` by its face distance: its corners within `tol`, its edges' midpoints within what its lean allows
/// (lies_along).
pub(crate) fn holds_face(t: usize, mesh: &Mesh, s: &Surface, tol: f64, face_tol: FaceTol) -> bool {
    (0..3).all(|k| s.distance(mesh.corner(t, k)).abs() <= tol) && lies_along(t, mesh, s, tol, face_tol)
}

/// `s` is of a plausible size (surface_plausible) and holds every facet of `tris` by its face distance (holds_face).
pub(crate) fn holds_all_faces(s: &Surface, tris: &[usize], mesh: &Mesh, tol: f64, face_tol: FaceTol, watch: &Watch) -> bool {
    surface_plausible(s, mesh) && watch.watched(tris).all(|&t| holds_face(t, mesh, s, tol, face_tol))
}

/// The farthest of facet `t`'s six points (face_distances) from `s`.
pub fn face_distance(t: usize, mesh: &Mesh, s: &Surface) -> f64 {
    face_distances(t, mesh, s).into_iter().fold(0.0, f64::max)
}

/// The distance of facet `t`'s farthest corner from `s` (corners at no number, NaN, left out).
pub fn corner_dist(t: usize, mesh: &Mesh, s: &Surface) -> f64 {
    (0..3).map(|k| s.distance(mesh.corner(t, k)).abs()).fold(0.0, f64::max)
}

/// Meshes whose median bending edge is this steep (degrees) or more are low-poly: their facets lean further from
/// their surface.
const LOWPOLY_STEP: f64 = 18.0;

/// The cosine of the angle a facet may lean from its surface and still face as it does (regionGrow.lowPolyDefaults):
/// 15 degrees, on a low-poly mesh 1.5 times its median bend.
fn face_along_cos(mesh: &Mesh) -> f64 {
    let angle = if mesh.step_angle < LOWPOLY_STEP { 15.0 } else { (1.5 * mesh.step_angle).max(15.0) };
    f64::to_radians(angle).cos()
}

/// Every facet of `tris` faces as `s` does there (within face_along_cos): a flat cap triangulated from its rim alone
/// has every vertex on the cylinder, but is not part of it.
pub(crate) fn all_face_along(tris: &[usize], mesh: &Mesh, s: &Surface, watch: &Watch) -> bool {
    let cos_tol = face_along_cos(mesh);
    // a span at a time (each a plain loop)
    watch
        .spans(tris.len())
        .all(|span| tris[span].iter().all(|&t| mesh.degenerate[t] || dot(mesh.normals[t], s.normal(mesh.centroids[t])).abs() >= cos_tol))
}

/// The farthest corner of `tris` from the patch `n`, each from its foot on it (a corner with none: infinitely far).
/// Stopped by `watch`, what it reached.
pub(crate) fn patch_worst(tris: &[usize], mesh: &Mesh, n: &Nurbs, watch: &Watch) -> f64 {
    let mut held = watch.charge("a patch's corners");
    let mut seen: HashSet<[u64; 3]> = HashSet::default();
    let mut worst = 0.0f64;
    for span in watch.spans(tris.len()) {
        for &t in &tris[span] {
            for q in [0, 1, 2].map(|k| mesh.corner(t, k)).into_iter().filter(|&q| seen.insert(exact_key(q))) {
                let d = n.distance(q).abs();
                worst = worst.max(if d.is_nan() { f64::INFINITY } else { d });
            }
        }
        held.set(seen.capacity() * size_of::<[u64; 3]>());
    }
    worst
}

/// Largest distance of the vertices of `tris` from `s`, stopping early past `limit` (and once the work is to stop:
/// `watch`).
pub(crate) fn worst_distance(tris: &[usize], mesh: &Mesh, s: &Surface, limit: f64, watch: &Watch) -> f64 {
    let mut worst = 0.0f64;
    // a span at a time (each a plain loop)
    for span in watch.spans(tris.len()) {
        for &t in &tris[span] {
            for k in 0..3 {
                worst = worst.max(s.distance(mesh.corner(t, k)).abs());
                if worst > limit {
                    return worst;
                }
            }
        }
    }
    worst
}

/// `s` holds `tris`: every vertex within `tol`, every facet facing along it.
pub(crate) fn holds(tris: &[usize], mesh: &Mesh, s: &Surface, tol: f64, watch: &Watch) -> bool {
    worst_distance(tris, mesh, s, tol, watch) <= tol && all_face_along(tris, mesh, s, watch) && !watch.stopped()
}

// ── outlines: the perimeter and turning of the boundary between groups, and a region's area and perimeter as it
// grows and shrinks ──

/// The boundary between the groups `owner` paints (facets < 0 belong to none, and border nothing): its vertices'
/// positions and, for each vertex, the vertices it is joined to by boundary edges.
fn boundary(mesh: &Mesh, owner: &[i64], watch: &Watch) -> (Vec<V3>, Vec<Vec<usize>>) {
    let mut id: HashMap<[u64; 3], usize> = HashMap::default();
    let mut pos: Vec<V3> = Vec::new();
    let mut links: Vec<Vec<usize>> = Vec::new();
    let mut vertex = |q: V3, pos: &mut Vec<V3>, links: &mut Vec<Vec<usize>>| -> usize {
        *id.entry(exact_key(q)).or_insert_with(|| {
            pos.push(q);
            links.push(Vec::new());
            pos.len() - 1
        })
    };
    // a facet `owner` does not reach belongs to none
    let of = |t: usize| owner.get(t).copied().unwrap_or(-1);
    for t in watch.indices(mesh.count) {
        for e in mesh.edges(t) {
            let n = e.neighbor;
            if n <= t || of(t) < 0 || of(n) < 0 || of(t) == of(n) {
                continue;
            }
            let theirs: [[u64; 3]; 3] = std::array::from_fn(|k| exact_key(mesh.corner(n, k)));
            let mut shared = [[0.0; 3]; 3];
            let mut count = 0;
            for k in 0..3 {
                let q = mesh.corner(t, k);
                if theirs.contains(&exact_key(q)) {
                    shared[count] = q;
                    count += 1;
                }
            }
            if count != 2 {
                continue;
            }
            let a = vertex(shared[0], &mut pos, &mut links);
            let b = vertex(shared[1], &mut pos, &mut links);
            if a != b && !links[a].contains(&b) {
                links[a].push(b);
                links[b].push(a);
            }
        }
    }
    (pos, links)
}

/// The turning (radians) at a boundary vertex `v` joined to `a` and `b`: pi less the angle between the two edges.
pub fn turning_at(v: V3, a: V3, b: V3) -> f64 {
    let (x, y) = (sub(a, v), sub(b, v));
    let (nx, ny) = (norm(x), norm(y));
    if !(nx > 0.0 && ny > 0.0) {
        return 0.0;
    }
    std::f64::consts::PI - (dot(x, y) / (nx * ny)).clamp(-1.0, 1.0).acos()
}

/// The groups' outlines: their total turning (in turns) and length.
#[derive(Clone, Copy, Debug)]
pub struct Outline {
    pub turns: f64,
    pub length: f64,
}

/// The total turning and length of the boundary between the groups `owner` paints.
/// Stopped by `watch`, it measures what it reached.
pub fn outline(mesh: &Mesh, owner: &[i64], watch: &Watch) -> Outline {
    let (pos, links) = boundary(mesh, owner, watch);
    let mut turning = 0.0;
    let mut length = 0.0;
    for (v, l) in watch.watched(links.iter().enumerate()) {
        for &w in l {
            if w > v {
                length += norm(sub(pos[w], pos[v]));
            }
        }
        if l.len() == 2 {
            turning += turning_at(pos[v], pos[l[0]], pos[l[1]]);
        }
    }
    Outline { turns: turning / std::f64::consts::TAU, length }
}

/// The length of the edge facets `t` and `u` share (0 if none).
pub fn shared_edge(mesh: &Mesh, t: usize, u: usize) -> f64 {
    let a = [0, 1, 2].map(|k| mesh.corner(t, k));
    let mut common = [[0.0; 3]; 2];
    let mut n = 0;
    for k in 0..3 {
        let v = mesh.corner(u, k);
        if a.contains(&v) {
            if let Some(c) = common.get_mut(n) {
                *c = v;
            }
            n += 1;
        }
    }
    if n == 2 { norm(sub(common[0], common[1])) } else { 0.0 }
}

/// A region's (area, perimeter) once facet `u` joins it (`inside`: whether a facet is in it): its area added, its
/// edges along the region's facets taken off the perimeter, the others added.
pub fn grown_outline((area, perimeter): (f64, f64), u: usize, mesh: &Mesh, inside: impl Fn(usize) -> bool) -> (f64, f64) {
    // a facet the mesh has none of joins nothing
    let Some(edges) = mesh.adjacency.get(u) else { return (area, perimeter) };
    let c = [mesh.corner(u, 0), mesh.corner(u, 1), mesh.corner(u, 2)];
    let own: f64 = (0..3).map(|k| norm(sub(c[k], c[(k + 1) % 3]))).sum();
    let along: f64 = edges.iter().filter(|e| inside(e.neighbor)).map(|e| shared_edge(mesh, u, e.neighbor)).sum();
    (area + mesh.areas.get(u).copied().unwrap_or(0.0), (perimeter + own - 2.0 * along).max(0.0))
}

/// A region's (area, perimeter) once facet `u` leaves it (`inside`: whether a facet is in it): the inverse of
/// [`grown_outline`].
pub fn shrunk_outline((area, perimeter): (f64, f64), u: usize, mesh: &Mesh, inside: impl Fn(usize) -> bool) -> (f64, f64) {
    // a facet the mesh has none of leaves nothing
    let Some(edges) = mesh.adjacency.get(u) else { return (area, perimeter) };
    let c = [mesh.corner(u, 0), mesh.corner(u, 1), mesh.corner(u, 2)];
    let own: f64 = (0..3).map(|k| norm(sub(c[k], c[(k + 1) % 3]))).sum();
    let along: f64 = edges.iter().filter(|e| inside(e.neighbor)).map(|e| shared_edge(mesh, u, e.neighbor)).sum();
    ((area - mesh.areas.get(u).copied().unwrap_or(0.0)).max(0.0), (perimeter - own + 2.0 * along).max(0.0))
}

/// A region's perimeter over its area (0 for an empty one).
pub fn outline_ratio((area, perimeter): (f64, f64)) -> f64 {
    if area > 0.0 { perimeter / area } else { 0.0 }
}

/// The length of the boundary between the regions `owner` paints, each facet's region its entry (a facet of none,
/// usize::MAX, is a region of its own kind: its edges with a region count): each edge between two once.
pub fn owners_perimeter(mesh: &Mesh, owner: &[usize], watch: &Watch) -> f64 {
    let mut perimeter = 0.0;
    for t in watch.indices(mesh.count.min(owner.len())) {
        let o = owner[t];
        for e in &mesh.adjacency[t] {
            if e.neighbor > t && owner.get(e.neighbor) != Some(&o) {
                perimeter += shared_edge(mesh, t, e.neighbor);
            }
        }
    }
    perimeter
}

/// A surface of a plausible size: no radius past a thousand diagonals, nothing that is not finite.
pub(crate) fn surface_plausible(s: &Surface, mesh: &Mesh) -> bool {
    let big = 1e3 * mesh.diagonal;
    match *s {
        Surface::Plane { origin, normal } => finite3(origin) && finite3(normal),
        Surface::Cylinder { axis, point, radius } => finite3(axis) && finite3(point) && radius.is_finite() && radius < big,
        Surface::Cone { axis, apex, half_angle } => finite3(axis) && finite3(apex) && half_angle.is_finite(),
        Surface::Sphere { center, radius } => finite3(center) && radius.is_finite() && radius < big,
        Surface::Torus { axis, center, major, minor } => {
            finite3(axis) && finite3(center) && major.is_finite() && minor.is_finite() && major < big && minor < big
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mesh of the given facets (three corners each).
    fn mesh_of(facets: &[[[f64; 3]; 3]]) -> Mesh {
        Mesh::new(facets.iter().flatten().flatten().copied().collect()).unwrap()
    }

    const Z_PLANE: Surface = Surface::Plane { origin: [0.0, 0.0, 0.0], normal: [0.0, 0.0, 1.0] };
    const CYLINDER: Surface = Surface::Cylinder { axis: [0.0, 0.0, 1.0], point: [0.0, 0.0, 0.0], radius: 1.0 };

    /// A facet of the unit cylinder about z: corners at 0 and `deg` degrees round it at z = 0, and at 0 at z = 1.
    fn chord(deg: f64) -> [[f64; 3]; 3] {
        let a = deg.to_radians();
        [[1.0, 0.0, 0.0], [a.cos(), a.sin(), 0.0], [1.0, 0.0, 1.0]]
    }

    #[test]
    fn a_facet_on_its_plane_is_held_exactly() {
        let mesh = mesh_of(&[[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]]);
        assert_eq!(corner_dist(0, &mesh, &Z_PLANE), 0.0);
        assert_eq!(face_angle(0, &mesh, &Z_PLANE), 0.0);
        assert_eq!(face_distances(0, &mesh, &Z_PLANE), [0.0; 6]);
    }

    #[test]
    fn a_tilted_facet_shows_its_angle_and_its_corners_distance() {
        // the facet turned 10 degrees about the x axis: its far corner lifted by sin(10)
        let a = 10.0f64.to_radians();
        let mesh = mesh_of(&[[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, a.cos(), a.sin()]]]);
        assert!((face_angle(0, &mesh, &Z_PLANE) - 10.0).abs() < 1e-9);
        assert!((corner_dist(0, &mesh, &Z_PLANE) - a.sin()).abs() < 1e-12);
    }

    #[test]
    fn a_chord_of_a_cylinder_has_its_corners_on_it_and_its_edges_off_by_the_sag() {
        let mesh = mesh_of(&[chord(20.0)]);
        assert!(corner_dist(0, &mesh, &CYLINDER) < 1e-12);
        let d = face_distances(0, &mesh, &CYLINDER);
        let sag = 1.0 - 10.0f64.to_radians().cos();
        // the corners on it; the edges across the axis off by the sag at their middle (the one from corner 1 to the
        // corner above corner 0 crosses half as far round: its middle, at 10 degrees, is the same sag off); the
        // edge along the axis on it
        assert!(d[0] < 1e-12 && d[2] < 1e-12 && d[4] < 1e-12);
        assert!((d[1] - sag).abs() < 1e-12);
        assert!((d[3] - sag).abs() < 1e-12);
        assert!(d[5] < 1e-12);
    }

    #[test]
    fn a_chord_leans_from_the_normal_at_its_centre_by_a_part_of_its_span() {
        // the facet's normal points half way round (10 degrees), its centre about a third of the way: the angle
        // between them is a few degrees, under the span between its corners' normals (20 degrees)
        let mesh = mesh_of(&[chord(20.0)]);
        let a = face_angle(0, &mesh, &CYLINDER);
        let centre = (20.0f64.to_radians().sin() / 3.0).atan2((2.0 + 20.0f64.to_radians().cos()) / 3.0).to_degrees();
        assert!((a - (10.0 - centre)).abs() < 1e-9, "{a}");
    }

    #[test]
    fn a_cap_with_its_corners_on_the_rim_does_not_face_along_the_cylinder() {
        // three points of the unit circle at z = 0 (their centre off the axis, where the normal is defined): every
        // corner on the cylinder, the facet across it
        let p = |deg: f64| [deg.to_radians().cos(), deg.to_radians().sin(), 0.0];
        let mesh = mesh_of(&[[p(0.0), p(90.0), p(180.0)]]);
        assert!(corner_dist(0, &mesh, &CYLINDER) < 1e-12);
        assert!((face_angle(0, &mesh, &CYLINDER) - 90.0).abs() < 1e-6);
        assert!(!all_face_along(&[0], &mesh, &CYLINDER, &Watch::none()));
    }

    #[test]
    fn a_set_is_held_while_its_worst_vertex_is_within_the_tolerance() {
        let mesh = mesh_of(&[chord(10.0), chord(20.0)]);
        let worst = worst_distance(&[0, 1], &mesh, &CYLINDER, f64::INFINITY, &Watch::none());
        assert!(worst < 1e-12);
        // the plane through the first chord's corners holds it, not the second, whose corners it misses
        let off = Surface::Plane { origin: [1.0, 0.0, 0.0], normal: [0.0, 1.0, 0.0] };
        assert!(worst_distance(&[1], &mesh, &off, f64::INFINITY, &Watch::none()) > 0.3);
        assert!(holds_all_faces(&CYLINDER, &[0, 1], &mesh, 1e-9, FaceTol::Within(0.02), &Watch::none()));
        assert!(!holds_all_faces(&off, &[0, 1], &mesh, 1e-3, FaceTol::Within(0.02), &Watch::none()));
    }

    #[test]
    fn a_facet_s_midpoints_are_judged_by_the_face_tolerance_its_corners_by_the_tolerance() {
        // turned 10 degrees about the x axis: the edge up the slope has its midpoint sin(10) / 2 = 0.087 off the plane
        let a = 10.0f64.to_radians();
        let mesh = mesh_of(&[[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, a.cos(), a.sin()]]]);
        assert!(!lies_along(0, &mesh, &Z_PLANE, 0.0, FaceTol::Within(0.08)));
        assert!(lies_along(0, &mesh, &Z_PLANE, 0.0, FaceTol::Within(0.09)));
        // never held tighter than the corners: a face tolerance under the tolerance is the tolerance
        assert!(lies_along(0, &mesh, &Z_PLANE, 0.2, FaceTol::Within(0.01)));
        // held only with its corners (the top one sin(10) = 0.17 off) within the tolerance as well
        assert!(!holds_face(0, &mesh, &Z_PLANE, 0.1, FaceTol::Within(0.09)));
        assert!(holds_face(0, &mesh, &Z_PLANE, 0.2, FaceTol::Within(0.09)));
    }

    #[test]
    fn a_chord_lies_along_its_cylinder_while_its_sag_is_within_the_face_tolerance() {
        // 20 degrees round a unit cylinder: its edges sag by 1 - cos(10) = 0.015 at their middles
        let mesh = mesh_of(&[chord(20.0)]);
        assert!(holds_face(0, &mesh, &CYLINDER, 1e-9, FaceTol::Within(0.02)));
        assert!(!holds_face(0, &mesh, &CYLINDER, 1e-9, FaceTol::Within(0.01)));
        // a quarter turn in one chord sags by 1 - cos(45) = 0.29
        let p = |deg: f64, z: f64| [deg.to_radians().cos(), deg.to_radians().sin(), z];
        let coarse = mesh_of(&[[p(0.0, 0.0), p(90.0, 0.0), p(45.0, 0.5)]]);
        assert!(!lies_along(0, &coarse, &CYLINDER, 1e-9, FaceTol::Within(0.2)));
        assert!(lies_along(0, &coarse, &CYLINDER, 1e-9, FaceTol::Within(0.3)));
    }

    #[test]
    fn a_chord_is_allowed_its_own_sag_and_no_more() {
        // 20 degrees round a unit cylinder: its circumferential edge sags 1 - cos(10), the one along the axis none
        let mesh = mesh_of(&[chord(20.0)]);
        let p = [mesh.corner(0, 0), mesh.corner(0, 1), mesh.corner(0, 2)];
        let sags: Vec<f64> = (0..3).map(|k| chord_sag(&CYLINDER, p[k], p[(k + 1) % 3], mesh.rounding)).collect();
        assert!(sags.iter().any(|&g| (g - (1.0 - 10.0f64.to_radians().cos())).abs() < 2e-3), "{sags:?}");
        assert!(holds_face(0, &mesh, &CYLINDER, 1e-9, FaceTol::Chord));
        // a coarse quarter-turn chord too: it sags as a chord of the circle does
        let q = |deg: f64, z: f64| [deg.to_radians().cos(), deg.to_radians().sin(), z];
        let coarse = mesh_of(&[[q(0.0, 0.0), q(90.0, 0.0), q(45.0, 0.5)]]);
        assert!(lies_along(0, &coarse, &CYLINDER, 1e-9, FaceTol::Chord));
        // a plane has no sag to allow: a facet leaning from it is refused at its midpoints
        let a = 10.0f64.to_radians();
        let leaning = mesh_of(&[[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, a.cos(), a.sin()]]]);
        assert!(!lies_along(0, &leaning, &Z_PLANE, 0.01, FaceTol::Chord));
        // a cylinder too flat for the chord: its midpoint lies off by more than the chord's sag on it
        let wide = Surface::Cylinder { axis: [0.0, 0.0, 1.0], point: [0.0, 0.0, 0.0], radius: 1.05 };
        assert!(!lies_along(0, &coarse, &wide, 1e-9, FaceTol::Chord));
    }

    #[test]
    fn a_quarter_turn_chord_is_one_however_its_corners_are_rounded() {
        // a quarter of a cylinder of radius 3.25, 1000 along the part, its corners stored to single precision: turned a
        // little at a time, the chord comes out longer than a quarter turn's about as often as shorter
        let at = |y: f64| Surface::Cylinder { axis: [0.0, 0.0, 1.0], point: [0.0, y, 0.0], radius: 3.25 };
        let stored = |deg: f64, z: f64, y: f64| [3.25 * deg.to_radians().cos(), y + 3.25 * deg.to_radians().sin(), z].map(|x| f64::from(x as f32));
        let (mut longer, mut shorter) = (0, 0);
        for i in 0..90 {
            let (from, y) = (f64::from(i), 1000.0 + 90.0 * f64::from(i % 7));
            let mesh = mesh_of(&[[stored(from, 0.0, y), stored(from + 90.0, 0.0, y), stored(from + 45.0, 1.0, y)]]);
            let len = norm(sub(mesh.corner(0, 1), mesh.corner(0, 0)));
            if len > 3.25 * std::f64::consts::SQRT_2 * (1.0 + 1e-9) {
                longer += 1
            } else {
                shorter += 1
            }
            assert!(lies_along(0, &mesh, &at(y), 1e-3, FaceTol::Chord), "from {from}, at {y}: {len}");
            // a chord clearly past a quarter turn is still none
            let past = mesh_of(&[[stored(from, 0.0, y), stored(from + 91.0, 0.0, y), stored(from + 45.0, 1.0, y)]]);
            assert!(!lies_along(0, &past, &at(y), 1e-3, FaceTol::Chord), "91 degrees from {from}, at {y}");
        }
        assert!(longer > 10 && shorter > 10, "{longer} longer, {shorter} shorter");
        // a curve smaller than the rounding: no chord, and no number that is none
        assert_eq!(chord_sag(&CYLINDER, [1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], 10.0), 0.0);
    }

    #[test]
    fn a_cap_with_its_corners_on_the_rim_lies_off_the_cylinder_at_its_midpoints() {
        // across the circle: the edge from 0 to 180 degrees passes through the axis, a radius off at its middle
        let p = |deg: f64| [deg.to_radians().cos(), deg.to_radians().sin(), 0.0];
        let mesh = mesh_of(&[[p(0.0), p(90.0), p(180.0)]]);
        assert!(corner_dist(0, &mesh, &CYLINDER) < 1e-12);
        assert!((face_distance(0, &mesh, &CYLINDER) - 1.0).abs() < 1e-12);
        assert!(!holds_face(0, &mesh, &CYLINDER, 1e-9, FaceTol::Within(0.5)));
        // and by its chords: the edge across the circle spans half a turn, no chord of it
        assert!(!holds_face(0, &mesh, &CYLINDER, 1e-9, FaceTol::Chord));
    }

    #[test]
    fn a_cap_with_its_edges_chords_of_the_rim_faces_across_the_surface_and_is_refused() {
        // a cap of a quarter turn: each edge a chord of the rim (within a quarter turn), its sags allowed, but the facet
        // faces along the axis, across the surface
        let p = |deg: f64| [deg.to_radians().cos(), deg.to_radians().sin(), 0.0];
        let cap = mesh_of(&[[p(0.0), p(45.0), p(90.0)]]);
        assert!(corner_dist(0, &cap, &CYLINDER) < 1e-12);
        assert!(!lies_along(0, &cap, &CYLINDER, 1e-3, FaceTol::Chord));
    }

    /// Two triangles making a unit square in the plane z = 0, sharing the diagonal from (1, 0) to (0, 1).
    fn square() -> Mesh {
        let p = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]];
        Mesh::new(p.iter().flatten().copied().collect()).unwrap()
    }

    #[test]
    fn a_shared_edge_is_its_length() {
        let m = square();
        assert!((shared_edge(&m, 0, 1) - 2f64.sqrt()).abs() < 1e-12);
    }

    #[test]
    fn a_region_grows_and_shrinks_back() {
        let m = square();
        let one = grown_outline((0.0, 0.0), 0, &m, |_| false);
        assert!((one.0 - 0.5).abs() < 1e-12 && (one.1 - (2.0 + 2f64.sqrt())).abs() < 1e-12);
        // the second triangle joins: the diagonal is inside now, the square's four sides its perimeter
        let both = grown_outline(one, 1, &m, |n| n == 0);
        assert!((both.0 - 1.0).abs() < 1e-12 && (both.1 - 4.0).abs() < 1e-12);
        assert!((outline_ratio(both) - 4.0).abs() < 1e-12);
        let back = shrunk_outline(both, 1, &m, |n| n == 0);
        assert!((back.0 - one.0).abs() < 1e-12 && (back.1 - one.1).abs() < 1e-12);
    }

    #[test]
    fn the_perimeter_counts_each_edge_between_two_regions_once() {
        let m = square();
        let w = Watch::none();
        assert_eq!(owners_perimeter(&m, &[0, 0], &w), 0.0);
        assert!((owners_perimeter(&m, &[0, 1], &w) - 2f64.sqrt()).abs() < 1e-12);
        let o = outline(&m, &[0, 1], &w);
        assert!((o.length - 2f64.sqrt()).abs() < 1e-12, "{o:?}");
        assert_eq!(o.turns, 0.0, "a straight boundary does not turn");
        assert_eq!(outline(&m, &[0, 0], &w).length, 0.0);
    }

    #[test]
    fn turning_is_zero_straight_on_and_a_quarter_at_a_right_angle() {
        let v = [0.0, 0.0, 0.0];
        assert!(turning_at(v, [-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]).abs() < 1e-12);
        assert!((turning_at(v, [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]) - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
    }
}
