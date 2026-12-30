//! The checks a fit must pass before the NG walk takes it (painting::ExplorerNg, RFC 0001): its own
//! copy of painting's (enough_data and its rules, profile_seen, arcs_seen, uncut), to be relaxed for it alone while
//! the classic walk and the painting keep theirs.

use super::super::steps::Missed;
use super::*;

/// The vertices a curved kind of two curvatures needs inside a patch (each a corner of 3 or more of its facets) before
/// a patch is read as it: a sphere bends every way at once, so a strip of facets one wide, each edge a chord of some
/// circle, fits one; a torus bends two ways, so needs a vertex inside its patch along each.
fn inner_corners(kind: Kind) -> usize {
    match kind {
        Kind::Sphere => 1,
        Kind::Torus => 2,
        Kind::Plane | Kind::Cylinder | Kind::Cone => 0,
    }
}

/// A curved surface is read in a patch only when its facets show its faceting's step (see [`arcs_seen`]): its
/// largest arc, give or take this fraction, on at least ARC_SEGMENTS segments.
const ARC_NEAR: f64 = 0.25;
/// Of the mesh's tolerance, how far off a flat piece's first plane a facet of it lies before the piece bends
/// ([`flat_pieces`]): less is the noise of a flat one's corners.
const BENT: f64 = 0.125;
/// The segments a curved surface's largest arc must be seen on: on one alone it may be no step of the faceting (a flat
/// face laid under a wide arc between two narrow ones), on two it is the faceting's own.
const ARC_SEGMENTS: usize = 2;

/// Whether the facets of `tris` show `s`'s faceting (a curved kind; any other: true): the segments they lie on (their
/// flat pieces: [`flat_pieces`]; a quad's two halves one, though on a cone they span a little apart), round its centre
/// (a cylinder's or a cone's axis; a torus's axis and its tube, each; a sphere's centre), the arc of each (the angle its
/// corners span round it), the largest seen on at least ARC_SEGMENTS of them, give or take ARC_NEAR
/// ([`largest_repeats`]). Uneven faceting passes (a step split by a vertex in two smaller arcs); one arc wider than the
/// rest does not. Round a torus's axis, where the largest does not repeat, it may on the segments facing off the axis:
/// the less the surface turns (towards the crown of the ring), the further round a segment goes within the tolerance,
/// as one over the root of how far it faces off the axis, so where that alone makes it longer than ARC_NEAR allows, one
/// wider than the rest is no flat face.
pub(super) fn arcs_seen(s: &Surface, tris: &[usize], mesh: &Mesh, watch: &Watch) -> bool {
    // the angle round `axis` (through `at`) of point `q` (degrees), from a direction across it
    let round = |axis: V3, at: V3| {
        let a = normalize(cross(axis, if axis[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] }));
        let b = cross(axis, a);
        move |q: V3| {
            let d = sub(q, at);
            dot(d, b).atan2(dot(d, a)).to_degrees()
        }
    };
    match *s {
        Surface::Plane { .. } => true,
        Surface::Cylinder { axis, point, .. } => largest_repeats(&segment_arcs(tris, mesh, round(axis, point), |_| true, true, watch), watch),
        Surface::Cone { axis, apex, .. } => largest_repeats(&segment_arcs(tris, mesh, round(axis, apex), |_| true, true, watch), watch),
        Surface::Torus { axis, center, major, .. } => {
            let tube = |q: V3| {
                let d = sub(q, center);
                let z = dot(d, axis);
                z.atan2(norm(sub(d, scale(axis, z))) - major).to_degrees()
            };
            let across = |n: V3| norm(cross(n, axis)) >= (1.0 - ARC_NEAR) * (1.0 - ARC_NEAR);
            (largest_repeats(&segment_arcs(tris, mesh, round(axis, center), |_| true, false, watch), watch)
                || largest_repeats(&segment_arcs(tris, mesh, round(axis, center), across, false, watch), watch))
                && largest_repeats(&segment_arcs(tris, mesh, tube, |_| true, false, watch), watch)
        }
        Surface::Sphere { center, .. } => largest_repeats(&flat_arcs(tris, mesh, center, watch), watch),
    }
}

/// Whether no facet of `tris` is cut through by `s` (a cone; any other kind: true): a faceted surface's facet is a chord,
/// its corners on the surface and the rest to one side, so a facet with points beyond the mesh's tolerance on both
/// sides (of its corners, its sides' middles and its centroid) has the surface passing through it, and is no facet of
/// it.
pub(super) fn uncut(s: &Surface, tris: &[usize], mesh: &Mesh, watch: &Watch) -> bool {
    if !matches!(s, Surface::Cone { .. }) {
        return true;
    }
    let noise = mesh.exact();
    watch.watched(tris).filter(|&&t| t < mesh.count).all(|&t| {
        let c = [0, 1, 2].map(|k| mesh.corner(t, k));
        let mid = |a: V3, b: V3| scale(add(a, b), 0.5);
        let points = [c[0], c[1], c[2], mid(c[0], c[1]), mid(c[1], c[2]), mid(c[2], c[0]), mesh.centroids[t]];
        let d = points.map(|q| s.distance(q));
        !(d.iter().any(|&x| x > noise) && d.iter().any(|&x| x < -noise))
    })
}

/// The flat pieces the facets of `tris` make: each the facets grown from one across their shared edges while on its
/// plane (each corner within the mesh's tolerance of it, facing alike; measured from the first facet, not each from the
/// last, so a fan of facets each all but on its neighbour's plane is no one piece); `even`, on that of the facet farthest
/// off the first's too: where the facets step by less than the tolerance a piece is then as wide as the tolerance lets
/// it, the same from wherever it is grown, not twice that from a facet with room on both sides. For the arcs of a cylinder
/// and a cone alone: a ring is settled on by its proof, and pieces all as wide would prove the wrong one a strip of few
/// facets fits before enough are tried to tell the right one. Empty once `watch` stops.
fn flat_pieces(tris: &[usize], mesh: &Mesh, even: bool, watch: &Watch) -> Vec<Vec<usize>> {
    let mut sorted: Vec<usize> = tris.iter().copied().filter(|&t| t < mesh.count).collect();
    sorted.sort_unstable();
    sorted.dedup();
    let at = |t: usize| sorted.binary_search(&t).ok();
    let on = mesh.exact();
    // how far facet `u`'s corners lie off a plane (its normal, a point of it)
    let off = |u: usize, (n, o): (V3, V3)| (0..3).map(|k| dot(sub(mesh.corner(u, k), o), n).abs()).fold(0.0, f64::max);
    let plane = |t: usize| (mesh.normals[t], mesh.corner(t, 0));
    let mut taken = vec![false; sorted.len()];
    let mut pieces = Vec::new();
    let mut stack = Vec::new();
    for (i, &first) in watch.watched(&sorted).enumerate() {
        if taken[i] {
            continue;
        }
        taken[i] = true;
        let from = plane(first);
        // the plane of the piece's facet farthest off the first's, and how far (at least BENT of the tolerance)
        let mut bent = (from, BENT * on);
        let mut run = vec![first];
        stack.push(first);
        while let Some(t) = stack.pop() {
            if watch.stopped() {
                return Vec::new();
            }
            for e in mesh.adjacency.get(t).map_or(&[][..], |a| &a[..]) {
                let u = e.neighbor;
                let Some(j) = at(u) else { continue };
                if taken[j] || dot(from.0, mesh.normals[u]) <= 0.0 {
                    continue;
                }
                let d = off(u, from);
                if d <= on && (!even || off(u, bent.0) <= on) {
                    if d > bent.1 {
                        bent = (plane(u), d);
                    }
                    taken[j] = true;
                    run.push(u);
                    stack.push(u);
                }
            }
        }
        pieces.push(run);
    }
    pieces
}

/// The arcs (degrees) of the segments the facets of `tris` lie on (their flat pieces: [`flat_pieces`]), `angle` giving
/// each corner's angle round the centre: each piece's span of its corners' angles, of the pieces whose normal (their
/// first facet's) `counts`; `even`: [`flat_pieces`].
fn segment_arcs(tris: &[usize], mesh: &Mesh, angle: impl Fn(V3) -> f64, counts: impl Fn(V3) -> bool, even: bool, watch: &Watch) -> Vec<f64> {
    let wrap = |d: f64| d - 360.0 * (d / 360.0).round();
    let mut arcs = Vec::new();
    for piece in flat_pieces(tris, mesh, even, watch) {
        if !piece.first().is_some_and(|&t| counts(mesh.normals[t])) {
            continue;
        }
        let a: Vec<f64> = piece.iter().flat_map(|&t| [0, 1, 2].map(|k| angle(mesh.corner(t, k)))).collect();
        let Some(&first) = a.first() else { continue };
        let (lo, hi) = a.iter().fold((0.0f64, 0.0f64), |(lo, hi), &x| (lo.min(wrap(x - first)), hi.max(wrap(x - first))));
        arcs.push(hi - lo);
    }
    arcs
}

/// The arcs (degrees) of the flat pieces of `tris` ([`flat_pieces`]) round `center` (a sphere's, whose faceting has no
/// one direction round it): each the widest angle two of its corners span from the centre (the corner farthest from
/// the piece's middle direction, and the corner farthest from that).
fn flat_arcs(tris: &[usize], mesh: &Mesh, center: V3, watch: &Watch) -> Vec<f64> {
    let angle = |a: V3, b: V3| dot(a, b).clamp(-1.0, 1.0).acos().to_degrees();
    let mut arcs = Vec::new();
    for piece in flat_pieces(tris, mesh, false, watch) {
        let d: Vec<V3> = piece.iter().flat_map(|&t| [0, 1, 2].map(|k| normalize(sub(mesh.corner(t, k), center)))).collect();
        let middle = normalize(d.iter().fold([0.0; 3], |s, &v| add(s, v)));
        let far = |from: V3| d.iter().copied().max_by(|&a, &b| angle(from, a).total_cmp(&angle(from, b)));
        let Some(p) = far(middle) else { continue };
        arcs.push(angle(p, far(p).unwrap_or(p)));
    }
    arcs
}

/// Whether the largest of `arcs` is seen, give or take ARC_NEAR, on ARC_SEGMENTS of them or more.
fn largest_repeats(arcs: &[f64], watch: &Watch) -> bool {
    let most = watch.watched(arcs).copied().fold(0.0, f64::max);
    most > 0.0 && watch.watched(arcs).filter(|&&a| a >= (1.0 - ARC_NEAR) * most).count() >= ARC_SEGMENTS
}

/// The distinct points a circle of a surface's profile needs among a patch's vertices before the patch is read as it:
/// one more than pass through it whatever it is (any 3 points lie on a circle), so the circle is seen in the facets,
/// not made up between them (two strips of flat facets read as a cylinder, a frustum's two rims as a torus).
const PROFILE_POINTS: usize = 4;
/// The fewest distinct points of a torus's tube that tell it (profile_seen): three fix the tube's circle, and the
/// simpler kinds are ruled out by where they lie, not by more of them (see profile_points).
const TORUS_TUBE_POINTS: usize = 3;

/// Whether `s`'s profile circle (a cylinder's cross-section, a torus's tube) passes through at least PROFILE_POINTS
/// distinct points of `tris`' vertices (apart by more than SHORT_REACH x the tolerance); a cone's, its cross-section
/// at the height of the patch's first corner off the apex, each vertex moved there along its line through the apex (a line's
/// vertices one point, as a cylinder's cross-section takes them; the apex itself none); a sphere, through one more
/// than any 4 points lie on (PROFILE_POINTS + 1 distinct vertices); a torus, its tube in its meridian, as a sphere one
/// more (PROFILE_POINTS + 1: its axis and major radius move the tube's circle, so a fit lays one through any 4 rings
/// of points, as a cylinder's two rims and a ring beside each), or TORUS_TUBE_POINTS where no simpler kind could lie
/// through them (tube_told); a plane: true.
pub(super) fn profile_seen(s: &Surface, tris: &[usize], mesh: &Mesh, watch: &Watch) -> bool {
    let apart = SHORT_REACH * mesh.exact();
    // a cone's section height: the first corner's off the apex, along the axis from it
    let section = match *s {
        Surface::Cone { axis, apex, .. } => watch
            .watched(tris)
            .filter(|&&t| t < mesh.count)
            .flat_map(|&t| (0..3).map(move |k| dot(sub(mesh.corner(t, k), apex), axis)))
            .find(|z| z.abs() > apart)
            .unwrap_or(0.0),
        _ => 0.0,
    };
    let flat = |q: V3| -> Option<Option<V3>> {
        match *s {
            Surface::Cylinder { axis, point, .. } => {
                let d = sub(q, point);
                Some(Some(sub(d, scale(axis, dot(d, axis)))))
            }
            Surface::Cone { axis, apex, .. } => {
                let d = sub(q, apex);
                let z = dot(d, axis);
                // a vertex at the apex lies on every line: no point of the section
                Some((z.abs() > apart).then(|| scale(sub(d, scale(axis, z)), section / z)))
            }
            Surface::Torus { axis, center, .. } => {
                let d = sub(q, center);
                let z = dot(d, axis);
                Some(Some([norm(sub(d, scale(axis, z))), z, 0.0]))
            }
            Surface::Sphere { .. } => Some(Some(q)),
            Surface::Plane { .. } => None,
        }
    };
    let needed = if matches!(s, Surface::Sphere { .. } | Surface::Torus { .. }) { PROFILE_POINTS + 1 } else { PROFILE_POINTS };
    if mesh.count == 0 || flat(mesh.corner(0, 0)).is_none() || (matches!(s, Surface::Cone { .. }) && section.abs() <= apart) {
        return true;
    }
    let mut seen: Vec<V3> = Vec::new();
    for &t in watch.watched(tris) {
        for k in 0..3 {
            let Some(p) = flat(mesh.corner(t, k)) else { return true };
            let Some(p) = p else { continue };
            if seen.iter().all(|&o| norm(sub(o, p)) > apart) {
                seen.push(p);
                if seen.len() >= needed {
                    return true;
                }
            }
        }
    }
    // a torus's tube on fewer: TORUS_TUBE_POINTS of them tell it where no simpler kind could hold them, the tube's
    // circle through them fixed: not on one line in the meridian (a cylinder's or a cone's rings, coaxial, lie on
    // one) and the circle through them not centred on the axis (a sphere's lie on one so), each by more than `apart`;
    // and where they divide the tube evenly (tube_even): a tessellation steps across one surface in equal steps, while
    // a cylinder's rims with a ring of the fillet beside each lie on a circle too (any four placed symmetrically do),
    // in steps far apart (the cylinder's whole length one step, the fillet's a small one)
    let Surface::Torus { major, minor, .. } = *s else { return false };
    seen.len() >= TORUS_TUBE_POINTS && tube_told(&seen, apart, watch) && tube_even(&seen, major, minor, apart)
}

/// How unevenly a tessellation may step across a torus's tube (tube_even): its largest step at most this many times its
/// smallest (equal steps, give or take rounding them to whole facets).
const TUBE_STEPS_EVEN: f64 = 1.5;

/// Whether `points` (a torus's tube in its meridian: distance from the axis, height along it) divide its tube about
/// its centre (`major` from the axis, at the centre's height) in steps alike: the largest between two next to each
/// other round it at most TUBE_STEPS_EVEN x the smallest. Three of them span at most a quarter of the tube (a
/// fillet's, in two steps), give or take the angle `apart` makes at its radius `minor`: three points fit a circle
/// whatever they are, so they tell a tube only where it bends no further than a fillet does.
fn tube_even(points: &[V3], major: f64, minor: f64, apart: f64) -> bool {
    let mut at: Vec<f64> = points.iter().map(|p| p[1].atan2(p[0] - major)).collect();
    at.sort_unstable_by(f64::total_cmp);
    // the steps between next ones round the tube, the gap the tube leaves unseen (the largest, past the last) not one
    let mut steps: Vec<f64> = at.windows(2).map(|w| w[1] - w[0]).collect();
    if let (Some(&first), Some(&last)) = (at.first(), at.last()) {
        steps.push(std::f64::consts::TAU - (last - first));
    }
    let Some(gap) = steps.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).map(|g| g.0) else { return false };
    steps.remove(gap);
    let most = steps.iter().copied().fold(0.0, f64::max);
    let least = steps.iter().copied().fold(f64::INFINITY, f64::min);
    let span: f64 = steps.iter().sum();
    let quarter = points.len() > TORUS_TUBE_POINTS || span <= std::f64::consts::FRAC_PI_2 + apart / minor.max(f64::MIN_POSITIVE);
    least > 0.0 && most <= TUBE_STEPS_EVEN * least && quarter
}

/// Whether some three of `points` (a torus's tube in its meridian: distance from the axis, height along it) lie off one
/// line and on a circle centred off the axis, each by more than `apart` (profile_seen).
fn tube_told(points: &[V3], apart: f64, watch: &Watch) -> bool {
    let n = points.len();
    for i in watch.indices(n) {
        for j in i + 1..n {
            for k in j + 1..n {
                let (a, b, c) = (points[i], points[j], points[k]);
                let (ab, ac) = ([b[0] - a[0], b[1] - a[1]], [c[0] - a[0], c[1] - a[1]]);
                let cross = ab[0] * ac[1] - ab[1] * ac[0];
                let span = (ab[0] * ab[0] + ab[1] * ab[1]).max(ac[0] * ac[0] + ac[1] * ac[1]).sqrt();
                // off the line by more than `apart`: twice the triangle's area over its longest side from `a`
                if span <= 0.0 || cross.abs() / span <= apart {
                    continue;
                }
                // the circumcentre, from `a`: its distance from the axis (r) is a's r plus its offset
                let (l1, l2) = (ab[0] * ab[0] + ab[1] * ab[1], ac[0] * ac[0] + ac[1] * ac[1]);
                let r = a[0] + (ac[1] * l1 - ab[1] * l2) / (2.0 * cross);
                if r.abs() > apart {
                    return true;
                }
            }
        }
    }
    false
}

/// What a set of facets is to [`enough_for`]: exploring's region as a whole, or a patch of joined facets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shown {
    Region,
    Patch,
}

/// Whether facets `tris` show enough of `kind` to fit it at all ([`enough_for`], for one kind).
pub(super) fn enough_for(kind: Kind, tris: &[usize], shown: Shown, mesh: &Mesh, watch: &Watch) -> bool {
    allows(kind, &shows(&[kind], tris, shown, mesh, watch), tris, shown)
}

/// What a set of facets shows, counted only as far as [`enough_for`]'s rules for some kinds ask: its vertices
/// inside (each a corner of 3 or more of its facets: a patch's), its distinct vertices and its flat pieces.
struct Shows {
    inner: usize,
    corners: usize,
    pieces: usize,
}

/// What `tris` shows of `kinds` ([`Shows`]).
fn shows(kinds: &[Kind], tris: &[usize], shown: Shown, mesh: &Mesh, watch: &Watch) -> Shows {
    let curved = shown != Shown::Region && kinds.iter().any(|k| k.curved());
    let inner_need = if shown == Shown::Patch { kinds.iter().map(|&k| inner_corners(k)).max().unwrap_or(0) } else { 0 };
    let inner = (1..=inner_need).rev().find(|&n| mesh.shared_corners(tris, n, watch)).unwrap_or(0);
    let corners_need = kinds.iter().map(|&k| profile_vertices(k)).max().unwrap_or(0);
    let corners = if curved { distinct_corners(tris, corners_need, mesh, watch) } else { 0 };
    let pieces = if curved { flat_pieces(tris, mesh, false, watch).len() } else { 0 };
    Shows { inner, corners, pieces }
}

/// Whether `seen` (of `tris`, as `shown`) is enough of `kind` ([`enough_for`]'s rules).
fn allows(kind: Kind, seen: &Shows, tris: &[usize], shown: Shown) -> bool {
    if !kind.curved() {
        return true;
    }
    match shown {
        Shown::Region => tris.len() >= CURVED_SEED,
        _ => (shown != Shown::Patch || seen.inner >= inner_corners(kind)) && seen.corners >= profile_vertices(kind) && seen.pieces >= ARC_SEGMENTS,
    }
}

/// The distinct vertices a fit of `kind` needs for profile_seen to see its profile circle: as many as the points it
/// asks (a vertex is one point of the profile, or none). A cone's is read at a height of its own, none asked.
fn profile_vertices(kind: Kind) -> usize {
    match kind {
        Kind::Cylinder => PROFILE_POINTS,
        Kind::Sphere => PROFILE_POINTS + 1,
        Kind::Torus => TORUS_TUBE_POINTS,
        Kind::Plane | Kind::Cone => 0,
    }
}

/// The distinct corners of `tris` (by their bits), counted up to `most`.
fn distinct_corners(tris: &[usize], most: usize, mesh: &Mesh, watch: &Watch) -> usize {
    let mut seen: HashSet<[u64; 3]> = HashSet::default();
    for &t in watch.watched(tris) {
        if t >= mesh.count {
            continue;
        }
        for k in 0..3 {
            seen.insert(exact_key(mesh.corner(t, k)));
            if seen.len() >= most {
                return seen.len();
            }
        }
    }
    seen.len()
}

/// Whether facet `t` lies along `s` (measurements::lies_along, the walk's own copy): its edges' midpoints within what `face`
/// allows past `tol`, and it faces as the surface does at its centre to within half the angle its edges span
/// (CHORD_LEAN_SLACK more), or, facing off it past that, where it may be a sliver of the surface however it faces
/// (bend_ng::own_sliver), its centre lies within what its edges allow. Three corners nearly on one line (a needle) fix
/// their plane poorly, and a thin facet cut between a coarse curve's chords leans off the surface by where its corners
/// fall, so either may face off a surface it lies on, while its centre lies no farther off than its longest edge sags;
/// one facing neither side, its plane fixed by its corners and its centre off the surface, stands across the curve, and
/// is another face's wherever its corners lie (a flat face's facet with its corners on the rim where the surface meets
/// it lies within its edges' sag at its centre). A facet across a curve (a cap with its corners on a rim) faces off it
/// and lies off it at its centre, by more than its edges sag. A degenerate facet lies along. Why not, if not: its first
/// edge off, or its facing; None: it lies along.
pub(super) fn along_miss(t: usize, mesh: &Mesh, s: &Surface, tol: f64, face: FaceTol) -> Option<Missed> {
    if plainly_along(t, mesh, s, tol, face) {
        return None;
    }
    let a = along(t, mesh, s, tol, face);
    if let Some(off) = a.first_off {
        return Some(Missed::Edge(off));
    }
    match a.lean_past {
        Some(past) if !(past <= 0.0) && !(a.centre <= a.most && bend_ng::own_sliver(t, mesh, s, past)) => Some(Missed::Facing(past)),
        _ => None,
    }
}

/// Whether facet `t` lies along `s` whatever its edges' sags are: each edge's midpoint as near as a chord that does not
/// sag must be, and the facet facing as one of a plane may. A sag only allows more of both, so none is worked out.
fn plainly_along(t: usize, mesh: &Mesh, s: &Surface, tol: f64, face: FaceTol) -> bool {
    if mesh.degenerate.get(t).copied().unwrap_or(true) {
        return true;
    }
    let least = match face {
        FaceTol::Chord => tol,
        FaceTol::Within(f) | FaceTol::ChordAtLeast(f) => f.max(tol),
    };
    let p = [0, 1, 2].map(|k| mesh.corner(t, k));
    (0..3).all(|k| s.distance(scale(add(p[k], p[(k + 1) % 3]), 0.5)).abs() <= least)
        && (matches!(face, FaceTol::Within(_))
            || dot(mesh.normals[t], s.normal(mesh.centroids[t])).abs().min(1.0).acos() <= super::super::measurements::CHORD_LEAN_SLACK.to_radians())
}

/// How facet `t` lies along `s`, every measure along_miss tests (as it would find them; nothing past its first edge
/// off is measured once one is).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Along {
    /// The first edge's midpoint off past what it allows: how far, in what it allows.
    pub first_off: Option<f64>,
    /// The edges' midpoints: the farthest off, in what each allows (1: at its limit).
    pub edge: f64,
    /// How far it leans past what its edges allow (degrees; within at 0 or less); None: not asked (`face` Within, or
    /// an edge off).
    pub lean_past: Option<f64>,
    /// Its centre off the surface (model units).
    pub centre: f64,
    /// The most any of its edges allows (model units): a centre within it lies along, facing as it may.
    pub most: f64,
}

/// Facet `t`'s measures along `s` (along_miss's).
pub(super) fn along(t: usize, mesh: &Mesh, s: &Surface, tol: f64, face: FaceTol) -> Along {
    use super::super::measurements::{CHORD_LEAN_SLACK, CHORD_SAG_MARGIN, chord_sag};
    let mut out = Along::default();
    if mesh.degenerate.get(t).copied().unwrap_or(true) {
        return out;
    }
    let p = [mesh.corner(t, 0), mesh.corner(t, 1), mesh.corner(t, 2)];
    let mut span = 0.0f64;
    for k in 0..3 {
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
        out.most = out.most.max(allowed);
        let off = s.distance(scale(add(a, b), 0.5)).abs();
        out.edge = out.edge.max(off / allowed);
        if !(off <= allowed) {
            out.first_off = Some(off / allowed);
            return out;
        }
    }
    out.centre = s.distance(mesh.centroids[t]).abs();
    if matches!(face, FaceTol::Within(_)) {
        return out;
    }
    let c = s.normal(mesh.centroids[t]);
    let lean = dot(mesh.normals[t], c).abs().min(1.0).acos();
    let allowed = span + CHORD_LEAN_SLACK.to_radians();
    // NaN past (lean or allowed NaN) is tested as off, as along_miss's `lean <= allowed` would
    out.lean_past = Some(if lean <= allowed { (lean - allowed).to_degrees().min(0.0) } else { (lean - allowed).to_degrees() });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A facet with its corners on one circle round a cylinder's axis, its plane well fixed by them (a flat cap's along its
    /// rim), faces 90 degrees off the cylinder: it lies along it by no excuse, though its corners lie on it and its centre
    /// within its edges' sag. A thin facet cut between two of the cylinder's chords, facing off by less than an edge of the
    /// faceting bends, and a needle as thin as the rounding, facing off as its corners leave it, lie along.
    #[test]
    fn a_rim_sliver_of_a_cap_lies_off_its_cylinder_and_the_cylinders_own_slivers_along() {
        let s = Surface::Cylinder { axis: [0.0, 0.0, 1.0], point: [0.0; 3], radius: 5.0 };
        let at = |deg: f64, z: f64| [5.0 * deg.to_radians().cos(), 5.0 * deg.to_radians().sin(), z];
        let one = |a: V3, b: V3, c: V3| Mesh::new([a, b, c].concat()).unwrap();
        let miss = |m: &Mesh| along_miss(0, m, &s, m.exact(), FaceTol::Chord);
        let rim = one(at(10.0, 0.0), at(0.0, 0.0), at(5.0, 0.0));
        assert!(matches!(miss(&rim), Some(Missed::Facing(past)) if past > BEND_MAX), "a cap's rim sliver: {:?}", miss(&rim));
        // the third corner 4 times as far down the axis as the arc sags: facing about 14 degrees off
        let sag = 5.0 * (1.0 - 5f64.to_radians().cos());
        let chords = one(at(10.0, 0.0), at(0.0, 0.0), at(5.0, -4.0 * sag));
        assert_eq!(miss(&chords), None, "a sliver between chords");
        // over 0.02 degrees, the third corner as far down as the arc sags (45 degrees off), with a corner far up the axis
        // so the mesh's rounding is wide against its height
        let thin = 5.0 * (1.0 - 0.01f64.to_radians().cos());
        let needle = Mesh::new([at(0.02, 0.0), at(0.0, 0.0), at(0.01, -thin), at(0.0, 0.0), at(0.02, 0.0), at(0.01, 4.0)].concat()).unwrap();
        assert_eq!(along_miss(0, &needle, &s, needle.exact(), FaceTol::Chord), None, "a needle");
    }

    #[test]
    fn a_cylinder_stepped_finer_than_the_tolerance_is_seen() {
        // rings of quads round a unit cylinder: many fine steps, several of them within the tolerance of one plane
        for steps in [90, 126, 200] {
            let at = |k: usize, z: f64| {
                let a = (k % steps) as f64 * std::f64::consts::TAU / steps as f64;
                [a.cos(), a.sin(), z]
            };
            let quads = (0..steps).flat_map(|k| [at(k, 0.0), at(k + 1, 0.0), at(k + 1, 1.0), at(k, 0.0), at(k + 1, 1.0), at(k, 1.0)]);
            let mut m = Mesh::new(quads.flatten().collect()).unwrap();
            m.on_rel = 0.02 / m.diagonal;
            let all: Vec<usize> = (0..m.count).collect();
            let own = Surface::Cylinder { axis: [0.0, 0.0, 1.0], point: [0.0; 3], radius: 1.0 };
            assert!(arcs_seen(&own, &all, &m, &Watch::none()), "{steps} steps");
        }
    }

    #[test]
    fn one_wide_flat_between_narrow_ones_is_no_step() {
        // an arc of a unit cylinder: a flat face of 40 degrees between steps of 2
        let turns: Vec<f64> = (0..=10).map(|k| 2.0 * k as f64).chain((0..=10).map(|k| 60.0 + 2.0 * k as f64)).collect();
        let at = |a: f64, z: f64| [a.to_radians().cos(), a.to_radians().sin(), z];
        let quads = turns.windows(2).flat_map(|w| [at(w[0], 0.0), at(w[1], 0.0), at(w[1], 1.0), at(w[0], 0.0), at(w[1], 1.0), at(w[0], 1.0)]);
        let mut m = Mesh::new(quads.flatten().collect()).unwrap();
        let all: Vec<usize> = (0..m.count).collect();
        let own = Surface::Cylinder { axis: [0.0, 0.0, 1.0], point: [0.0; 3], radius: 1.0 };
        for tol in [1e-5, 0.002] {
            m.on_rel = tol / m.diagonal;
            assert!(!arcs_seen(&own, &all, &m, &Watch::none()), "tolerance {tol}");
        }
    }

    #[test]
    fn a_torus_wide_and_flat_on_its_crown_is_seen() {
        // an eighth of a ring, `rows` of the 16 steps of its tube from its outer side in, one astride the crown: there the
        // facets are of one plane all the way round, elsewhere each step is its own
        let seen = |rows: std::ops::Range<usize>, tol: f64| {
            let at = |i: usize, j: usize| {
                let (a, b) = (i as f64 * std::f64::consts::TAU / 64.0, (j as f64 + 0.5) * std::f64::consts::TAU / 16.0);
                let r = 2.0 + 0.5 * b.cos();
                [r * a.cos(), r * a.sin(), 0.5 * b.sin()]
            };
            let quads = (0..8).flat_map(|i| rows.clone().map(move |j| (i, j)));
            let quads = quads.flat_map(|(i, j)| [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j), at(i + 1, j + 1), at(i, j + 1)]);
            let mut m = Mesh::new(quads.flatten().collect()).unwrap();
            m.on_rel = tol / m.diagonal;
            let all: Vec<usize> = (0..m.count).collect();
            let own = Surface::Torus { axis: [0.0, 0.0, 1.0], center: [0.0; 3], major: 2.0, minor: 0.5 };
            arcs_seen(&own, &all, &m, &Watch::none())
        };
        for tol in [1e-5, 0.003, 0.007] {
            assert!(seen(0..7, tol), "tolerance {tol}");
        }
        // the crown's row alone: flat, no step round the axis in it
        assert!(!seen(3..4, 1e-5), "the crown alone");
    }
}
