//! How far a solid's edges and corners run from the mesh (RFC 0006, 6.2): for each, its **away**, and where; and its
//! **tolerance**: a corner's the widest of its edges', an edge's from the widest of its faces' (each group's own, never
//! below the mesh's), `t`: a point within `t` of two surfaces crossing at `a` lies within `t / min(sin a/2, cos a/2)`
//! of their meeting curve (`t` times the square root of two where they are square), as far as a reach where they are
//! near tangent (no facet places their meeting better across it). An edge past its tolerance is
//! one the surfaces put where the mesh is not: the wrong branch of two surfaces' meeting, a corner slid along a
//! tangency, two faces that are no neighbours, a hole in the mesh along it (the contacts bridged).
//!
//! The mesh's border between two faces is its vertices along the sides the two faces' facets share: they lie on the
//! curve the faces meet in, within the tolerance, and the sides between them are chords of it (inside it by their
//! sag, which is no fault). So an edge's away is the farthest of those vertices from it, each vertex given to the
//! nearest edge between the same two faces within two reaches (none there: the vertex says nothing, a corner's away
//! says where the edges end); and, where the edge runs farther than two reaches from every border
//! point of one of its faces (no mesh there at all), that distance. A corner's away is its distance from the nearest
//! border point of each of its faces, the farthest (a closed edge's vertex, of two faces, has none of its own). The vertices are looked up in cells a reach wide, so a broken
//! mesh is measured as a sound one is; any solid with its `facet_face` is measured, the mesh build's too.

use super::super::geom::{V3, add, cross, dot, norm, scale, sub};
use super::super::mesh::Mesh;
use super::super::painting::Painted;
use super::super::watch::{Error, Watch, vec_bytes};
use super::contacts::Cloud;
use super::surfaces::border_sides;
use super::{Brep, EdgeCurve, NONE};

/// How far an edge or corner runs from the mesh (infinite: no border vertex of one of its faces within nine
/// reaches), where, and its tolerance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Far {
    pub away: f64,
    pub at: V3,
    pub tol: f64,
}

impl Far {
    /// Past its tolerance times `scale`.
    pub fn past(&self, scale: f64) -> bool {
        !(self.away <= self.tol * scale)
    }
}

/// Each edge's and vertex's away, in the solid's order.
#[derive(Clone, Debug, Default)]
pub struct Away {
    pub edges: Vec<Far>,
    pub vertices: Vec<Far>,
}

impl Away {
    /// The edges and the vertices past their tolerance times `scale`.
    pub fn past(&self, scale: f64) -> (usize, usize) {
        (self.edges.iter().filter(|f| f.past(scale)).count(), self.vertices.iter().filter(|f| f.past(scale)).count())
    }

    /// The farthest by its away over its tolerance: whether an edge (else a vertex), its index, and its away.
    pub fn worst(&self) -> Option<(bool, usize, Far)> {
        let ratio = |f: &Far| if f.tol > 0.0 { f.away / f.tol } else { f.away };
        let edges = self.edges.iter().enumerate().map(|(i, f)| (true, i, *f));
        let vertices = self.vertices.iter().enumerate().map(|(i, f)| (false, i, *f));
        edges.chain(vertices).max_by(|a, b| ratio(&a.2).total_cmp(&ratio(&b.2)))
    }
}

/// The distance from `x` to the segment from `a` to `b`, to the line through them past an end `open` says (\[past
/// a, past b\]): past an edge's end a point is no farther from the edge than across it, the corner's away says how far
/// along.
fn to_segment(x: V3, [a, b]: [V3; 2], open: [bool; 2]) -> f64 {
    let d = sub(b, a);
    let dd = dot(d, d);
    let u = if dd > 0.0 { dot(sub(x, a), d) / dd } else { 0.0 };
    let lo = if open[0] { f64::NEG_INFINITY } else { 0.0 };
    let hi = if open[1] { f64::INFINITY } else { 1.0 };
    norm(sub(x, add(a, scale(d, u.clamp(lo, hi)))))
}

/// The distance from `x` to an edge's curve, `chord` its distance from the curve as drawn: a line's and a B-spline's
/// as drawn (a B-spline's chords many and short), a circle's from the circle itself where its foot lies on the arc
/// drawn (within the drawn chords' sag of it), so no chord's sag counts.
fn to_curve(x: V3, curve: &EdgeCurve, chord: f64) -> f64 {
    match curve {
        EdgeCurve::Circle { frame, radius } => {
            let d = sub(x, frame.origin);
            let along = dot(d, frame.axis);
            let flat = sub(d, scale(frame.axis, along));
            let exact = (norm(flat) - radius).hypot(along);
            // the drawn chords (3 degrees) lie inside the circle by at most this
            let sag = radius * (1.0 - 2f64.to_radians().cos());
            if exact <= chord && chord - exact <= sag + 1e-12 * radius { exact } else { chord }
        }
        _ => chord,
    }
}

/// Each edge's and corner's away from the mesh (see the module); `painted` gives the faces' tolerances (each group's
/// own over the facets of each face).
///
/// # Errors
/// [`Error::Cancelled`] when the watch said to stop, [`Error::OverQuota`] past its quota.
pub fn away(mesh: &Mesh, painted: &Painted, brep: &Brep, watch: &Watch) -> Result<Away, Error> {
    let mut held = watch.charge("the solid's away from the mesh");
    let nf = brep.faces.len();
    let exact = mesh.exact().max(1e-9 * mesh.diagonal);
    let reach = mesh.median_size.max(1e-9 * mesh.diagonal);
    // each face's tolerance
    let mut tol = vec![exact; nf];
    for (t, &f) in watch.watched(brep.facet_face.iter().enumerate()) {
        let g = painted.owner.get(t).copied().unwrap_or(-1);
        let Some(group) = usize::try_from(g).ok().and_then(|g| painted.groups.get(g)) else { continue };
        if let Some(x) = tol.get_mut(f) {
            *x = x.max(group.tol.unwrap_or(0.0));
        }
    }
    watch.check()?;
    // the faces' border vertices (point bits, face, the other face sharing the side, point), and their sides sampled
    // at most half a reach apart (a long side's middle is border too)
    let bits = |p: V3| p.map(f64::to_bits);
    let mut ends: Vec<([u64; 3], u32, usize, V3)> = Vec::new();
    let (mut samples, mut sample_face): (Vec<V3>, Vec<u32>) = (Vec::new(), Vec::new());
    let (mut over, mut sides) = (false, 0usize);
    border_sides(mesh, &brep.facet_face, watch, |f, p, q, _, across| {
        if over {
            return;
        }
        ends.push((bits(p), f as u32, across, p));
        ends.push((bits(q), f as u32, across, q));
        let len = norm(sub(q, p));
        let n = if len > 0.5 * reach && len.is_finite() { (2.0 * len / reach).ceil().min(1e7) as usize } else { 1 };
        if watch.ticks(n) {
            return;
        }
        for i in 0..n {
            samples.push(add(p, scale(sub(q, p), i as f64 / n as f64)));
            sample_face.push(f as u32);
        }
        sides += 1;
        over = held.at(sides, || vec_bytes(&ends) + vec_bytes(&samples) + vec_bytes(&sample_face));
    });
    if over || held.set(vec_bytes(&ends) + vec_bytes(&samples) + vec_bytes(&sample_face)) || watch.stopped() {
        return Err(halted(watch));
    }
    // each vertex once a face and another face it is shared with
    ends.retain(|e| e.2 != NONE);
    ends.sort_unstable_by_key(|e| (e.1, e.2, e.0));
    ends.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1 && a.2 == b.2);
    let shared: Vec<(V3, u32, usize)> = watch.watched(&ends).map(|e| (e.3, e.1, e.2)).collect();
    drop(ends);
    watch.check()?;
    let base = vec_bytes(&shared);
    let Some(border) = Cloud::new(samples, sample_face, reach, watch, &mut held) else { return Err(halted(watch)) };
    let base = base + border.bytes();
    // the nearest border point of face `f` to `x`, looked for within 1, 3, then 9 reaches
    let nearest = |x: V3, f: usize| -> f64 {
        for rings in [1, 3, 9] {
            let mut best = f64::INFINITY;
            border.around(x, rings, watch, |i| {
                if border.face[i as usize] as usize == f {
                    best = best.min(norm(sub(border.points[i as usize], x)));
                }
            });
            if best <= rings as f64 * reach {
                return best;
            }
        }
        f64::INFINITY
    };
    // each edge's faces, and each vertex's
    let mut edge_faces: Vec<Vec<usize>> = vec![Vec::new(); brep.edges.len()];
    for (f, face) in watch.watched(brep.faces.iter().enumerate()) {
        for &(e, _) in face.loops.iter().flatten() {
            if let Some(l) = edge_faces.get_mut(e).filter(|l| !l.contains(&f)) {
                l.push(f);
            }
        }
    }
    let mut vertex_faces: Vec<Vec<usize>> = vec![Vec::new(); brep.vertices.len()];
    for (e, edge) in watch.watched(brep.edges.iter().enumerate()) {
        for v in [edge.start, edge.end] {
            for &f in &edge_faces[e] {
                if let Some(l) = vertex_faces.get_mut(v).filter(|l| !l.contains(&f)) {
                    l.push(f);
                }
            }
        }
    }
    watch.check()?;
    let lists = |l: &Vec<Vec<usize>>| vec_bytes(l) + l.iter().map(vec_bytes).sum::<usize>();
    let wide = |faces: &[usize]| faces.iter().filter_map(|&f| tol.get(f).copied()).fold(exact, f64::max);
    // an edge's tolerance: its faces' widest, opened by the angle their surfaces cross at its middle (square where a
    // face has no fitted surface)
    let across = |e: usize, path: &[V3]| {
        let t = wide(&edge_faces[e]);
        let x = path.get(path.len() / 2).copied().unwrap_or_default();
        let n: Vec<V3> = edge_faces[e].iter().filter_map(|&f| brep.faces.get(f)?.fit.map(|s| s.normal(x))).collect();
        let half = match n[..] {
            [a, b] => 0.5 * norm(cross(a, b)).atan2(dot(a, b)),
            _ => std::f64::consts::FRAC_PI_4,
        };
        let open = half.sin().min(half.cos());
        if t < open * reach { t / open } else { reach.max(t) }
    };
    // each edge drawn, its chords cut at most a reach long; the pieces in cells (their middles), to find the edges near
    // a border vertex
    let (mut mids, mut of): (Vec<V3>, Vec<u32>) = (Vec::new(), Vec::new());
    let mut pieces: Vec<([V3; 2], [bool; 2])> = Vec::new();
    let mut edges: Vec<Far> = Vec::with_capacity(brep.edges.len());
    for (e, edge) in watch.watched(brep.edges.iter().enumerate()) {
        let end = brep.vertices.get(edge.end).copied().unwrap_or_default();
        let path = edge.curve.drawn(end, watch);
        let mut worst = Far { away: 0.0, at: brep.vertices.get(edge.start).copied().unwrap_or_default(), tol: across(e, &path) };
        let last = path.len().saturating_sub(2);
        for (j, w) in path.windows(2).enumerate() {
            let n = ((norm(sub(w[1], w[0])) / reach).ceil() as usize).clamp(1, 1 << 16);
            if watch.ticks(n) {
                break;
            }
            for i in 0..n {
                let a = add(w[0], scale(sub(w[1], w[0]), i as f64 / n as f64));
                let b = add(w[0], scale(sub(w[1], w[0]), (i + 1) as f64 / n as f64));
                mids.push(scale(add(a, b), 0.5));
                of.push(e as u32);
                pieces.push(([a, b], [j == 0 && i == 0, j == last && i + 1 == n]));
                // no mesh near: the edge's point farther than two reaches from a face's every border point
                for &f in &edge_faces[e] {
                    let d = nearest(a, f);
                    if d > 2.0 * reach && !(d <= worst.away) {
                        (worst.away, worst.at) = (d, a);
                    }
                }
            }
        }
        edges.push(worst);
        if held.at(e, || base + lists(&edge_faces) + lists(&vertex_faces) + vec_bytes(&mids) + vec_bytes(&of) + vec_bytes(&pieces)) {
            break;
        }
    }
    watch.check()?;
    let Some(cells) = Cloud::new(mids, of, reach, watch, &mut held) else { return Err(halted(watch)) };
    if held.set(base + cells.bytes() + vec_bytes(&pieces) + lists(&edge_faces) + lists(&vertex_faces)) {
        watch.check()?;
    }
    // each border vertex two faces share given to the nearest edge between them within two reaches: its distance
    for &(x, f, g) in watch.watched(&shared) {
        let f = f as usize;
        let mut best: Option<(f64, usize)> = None;
        cells.around(x, 3, watch, |k| {
            let k = k as usize;
            let e = cells.face[k] as usize;
            if !edge_faces.get(e).is_some_and(|l| l.contains(&f) && l.contains(&g)) {
                return;
            }
            let d = to_segment(x, pieces[k].0, pieces[k].1);
            if d <= 2.0 * reach && best.is_none_or(|b| d < b.0) {
                best = Some((d, e));
            }
        });
        let Some((chord, e)) = best else { continue };
        let d = brep.edges.get(e).map_or(chord, |edge| to_curve(x, &edge.curve, chord));
        if let Some(w) = edges.get_mut(e).filter(|w| !(d <= w.away)) {
            (w.away, w.at) = (d, x);
        }
    }
    watch.check()?;
    let mut vertex_tol = vec![exact; brep.vertices.len()];
    for (edge, f) in watch.watched(brep.edges.iter().zip(&edges)) {
        for v in [edge.start, edge.end] {
            if let Some(t) = vertex_tol.get_mut(v) {
                *t = t.max(f.tol);
            }
        }
    }
    let mut vertices = Vec::with_capacity(brep.vertices.len());
    for (v, &x) in watch.watched(brep.vertices.iter().enumerate()) {
        let faces = &vertex_faces[v];
        // a vertex of two faces (a closed edge's) lies anywhere along its edge: its edge's away says it
        let away = if faces.len() < 3 { 0.0 } else { faces.iter().map(|&f| nearest(x, f)).fold(0.0, f64::max) };
        vertices.push(Far { away, at: x, tol: vertex_tol.get(v).copied().unwrap_or(exact) });
    }
    watch.check()?;
    Ok(Away { edges, vertices })
}

/// Why the work stopped: past the quota, or told to.
fn halted(watch: &Watch) -> Error {
    watch.check().err().unwrap_or(Error::Cancelled)
}
