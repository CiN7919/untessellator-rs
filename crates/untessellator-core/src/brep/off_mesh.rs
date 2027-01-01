//! Where a solid has left the mesh it was built of ([`Brep::off_mesh`]). A solid may be closed and valid, every corner
//! and edge on its faces' surfaces, and yet not be the part: two surfaces that hardly slope from each other meet far
//! from the boundary the mesh has. Its corners, and points along its edges' curves as they are written, are measured
//! from the nearest facet of the mesh.

use std::ops::Range;

use super::super::geom::{V3, add, cross, dot, finite3, norm, scale, sub};
use super::super::hashing::HashMap;
use super::super::mesh::Mesh;
use super::super::nurbs::{Nurbs, eval};
use super::super::painting::SHORT_REACH;
use super::super::surface::Surface;
use super::super::watch::{Charge, Error, Watch, map_bytes, vec_bytes};
use super::{Brep, EdgeCurve, Face, FaceSurface, NONE, nearest_on_triangle};

/// What of a solid is off its mesh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stray {
    /// A vertex, by its index.
    Corner(usize),
    /// An edge, by its index.
    Edge(usize),
}

impl Stray {
    /// The names of what may be off the mesh, for tables: a corner's, an edge's.
    pub const NAMES: [&'static str; 2] = ["corner-off-mesh", "edge-off-mesh"];

    /// Its name for tables, one of [`Stray::NAMES`].
    pub fn name(self) -> &'static str {
        match self {
            Stray::Corner(_) => Self::NAMES[0],
            Stray::Edge(_) => Self::NAMES[1],
        }
    }
}

/// A corner or an edge of a solid off its mesh ([`Brep::off_mesh`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OffMesh {
    pub what: Stray,
    /// Where: the corner, or the edge's point farthest past what it may be off.
    pub at: V3,
    /// How far that is from the mesh.
    pub gap: f64,
    /// How far it might have been: what any corner or edge may be, and `bulge`.
    pub allowed: f64,
    /// What of that is for the edge's surfaces standing off the mesh's facets there (0 for a corner).
    pub bulge: f64,
}

impl OffMesh {
    /// Where it is and how far off, in words.
    pub fn says(&self) -> String {
        let [x, y, z] = self.at;
        let bulge = match self.what {
            Stray::Edge(_) if self.bulge > 1e-3 * self.allowed => {
                format!(", {:.1e} of it for its surfaces standing off the facets there", self.bulge)
            }
            _ => String::new(),
        };
        format!("at ({x:.3}, {y:.3}, {z:.3}), {:.3e} mm off the mesh, {:.1e} mm allowed{bulge}", self.gap, self.allowed)
    }
}

/// The points an edge is measured at, between its ends: along a line or a circle, and along each span of a B-spline.
const ALONG: usize = 8;
const ALONG_SPAN: usize = 4;

impl Brep {
    /// The solid's corners and edges off `mesh`, the one it was built of: the corners first, then the edges, each by
    /// index. A corner may be SHORT_REACH tolerances (the mesh's, or the solid's where wider) from the mesh, as a face's own vertices may be from its surface.
    /// An edge may be that, and what its two faces' surfaces stand off the mesh's own facets there: a coarse mesh's
    /// are chords of a curved face, and its edges bulge past them. Edges between two facets run along the mesh.
    ///
    /// # Errors
    /// [`Error::Cancelled`] when the watch said to stop, [`Error::OverQuota`] when its quota was passed.
    pub fn off_mesh(&self, mesh: &Mesh, watch: &Watch) -> Result<Vec<OffMesh>, Error> {
        // the tolerance it was built to: the one it states may be finer, for edges shorter than that
        let reach = SHORT_REACH * self.tolerance.max(mesh.exact());
        let boxes = Boxes::of(mesh, watch)?;
        let mut held = watch.charge("the solid against its mesh");
        let mut out = Vec::new();
        for (v, &p) in watch.watched(self.vertices.iter().enumerate()) {
            let gap = boxes.past(p, reach, watch);
            if gap.is_finite() && gap > reach {
                out.push(OffMesh { what: Stray::Corner(v), at: p, gap, allowed: reach, bulge: 0.0 });
            }
            held.at(v, || vec_bytes(&out));
        }
        // each edge's two faces
        let mut sides = vec![[NONE; 2]; self.edges.len()];
        held.set(vec_bytes(&out) + vec_bytes(&sides));
        watch.check()?;
        for (f, face) in watch.watched(self.faces.iter().enumerate()) {
            for &(e, forward) in watch.watched(face.loops.iter().flatten()) {
                if let Some(s) = sides.get_mut(e) {
                    s[usize::from(!forward)] = f;
                }
            }
        }
        // each face's places in the tree, listed once an edge asks for its own faces' facets
        let places = std::cell::OnceCell::new();
        let stands = Stands { facet_face: &self.facet_face, mesh };
        for (e, (edge, &faces)) in watch.watched(self.edges.iter().zip(&sides).enumerate()) {
            if !faces.iter().any(|&f| self.faces.get(f).is_some_and(Face::on_surface)) {
                continue;
            }
            let ends = [edge.start, edge.end].map(|v| self.vertices.get(v).copied().unwrap_or([f64::NAN; 3]));
            let mut worst: Option<OffMesh> = None;
            // its faces' surfaces, made once, where they are asked
            let on = std::cell::OnceCell::new();
            along(&edge.curve, ends, edge.start == edge.end, watch, |p| {
                let gap = boxes.past(p, reach, watch);
                // what its surfaces stand off is asked only where it matters
                if !gap.is_finite() || gap <= reach || worst.is_some_and(|w| gap - reach <= w.gap - w.allowed) {
                    return;
                }
                // the facets there of its own faces: another face's, or another body's, may be nearer
                let places = places.get_or_init(|| Places::of(&boxes, &self.facet_face, self.faces.len(), watch));
                let (_, t) = boxes.nearest_of(p, faces, places, watch);
                let on = on.get_or_init(|| faces.map(|f| self.faces.get(f).and_then(|f| Asked::of(f, watch))));
                let bulge = stands.off(t, faces, on, watch);
                let allowed = reach + bulge;
                if gap > allowed && worst.is_none_or(|w| gap - allowed > w.gap - w.allowed) {
                    worst = Some(OffMesh { what: Stray::Edge(e), at: p, gap, allowed, bulge });
                }
            });
            out.extend(worst);
            held.at(e, || vec_bytes(&out) + vec_bytes(&sides));
        }
        watch.check()?;
        Ok(out)
    }

    /// The faces each of `off` bounds, in order ([`Brep::faces_at`] of them all, in one pass).
    pub(super) fn faces_off(&self, off: &[OffMesh], watch: &Watch) -> Result<Vec<Vec<usize>>, Error> {
        let mut out = vec![Vec::new(); off.len()];
        if off.is_empty() {
            return Ok(out);
        }
        let mut held = watch.charge("the faces off the mesh");
        // the corners off it, and by each edge what of `off` it is or ends at
        let mut corners: HashMap<usize, usize> = HashMap::default();
        let mut by_edge: HashMap<usize, Vec<usize>> = HashMap::default();
        for (i, o) in watch.watched(off.iter().enumerate()) {
            match o.what {
                Stray::Corner(v) => _ = corners.insert(v, i),
                Stray::Edge(e) => by_edge.entry(e).or_default().push(i),
            }
        }
        for (e, edge) in watch.watched(self.edges.iter().enumerate()) {
            for v in [edge.start, edge.end] {
                if let Some(&i) = corners.get(&v) {
                    by_edge.entry(e).or_default().push(i);
                }
            }
            held.at(e, || vec_bytes(&out) + map_bytes(&corners) + map_bytes(&by_edge));
        }
        for (f, face) in watch.watched(self.faces.iter().enumerate()) {
            for (e, _) in watch.watched(face.loops.iter().flatten()) {
                for &i in by_edge.get(e).into_iter().flatten() {
                    if let Some(faces) = out.get_mut(i).filter(|x: &&mut Vec<usize>| x.last() != Some(&f)) {
                        faces.push(f);
                    }
                }
            }
        }
        watch.check()?;
        Ok(out)
    }

    /// The faces a corner or an edge off the mesh bounds, in order: for [`OffMesh::what`].
    pub fn faces_at(&self, what: Stray, watch: &Watch) -> Vec<usize> {
        let at = |&(e, _): &(usize, bool)| match what {
            Stray::Edge(x) => e == x,
            Stray::Corner(v) => self.edges.get(e).is_some_and(|x| x.start == v || x.end == v),
        };
        let faces = watch.watched(self.faces.iter().enumerate());
        faces.filter(|(_, f)| watch.watched(f.loops.iter().flatten()).any(at)).map(|(f, _)| f).collect()
    }
}

/// Points along the inside of an edge's curve, each told to `each`.
fn along(curve: &EdgeCurve, [a, b]: [V3; 2], closed: bool, watch: &Watch, mut each: impl FnMut(V3)) {
    let part = |k: usize, of: usize| k as f64 / of as f64;
    match curve {
        EdgeCurve::Line { .. } => (1..ALONG).for_each(|k| each(add(a, scale(sub(b, a), part(k, ALONG))))),
        EdgeCurve::Circle { frame, radius } => {
            let square = cross(frame.axis, frame.ref_dir);
            let angle = |p: V3| {
                let d = sub(p, frame.origin);
                dot(d, square).atan2(dot(d, frame.ref_dir))
            };
            let turn = std::f64::consts::TAU;
            let from = angle(a);
            let sweep = if closed { turn } else { (angle(b) - from).rem_euclid(turn) };
            for k in 1..2 * ALONG {
                let (sin, cos) = (from + sweep * part(k, 2 * ALONG)).sin_cos();
                each(add(frame.origin, add(scale(frame.ref_dir, radius * cos), scale(square, radius * sin))));
            }
        }
        EdgeCurve::BSpline { degree, control, knots } => {
            for w in watch.watched(knots.windows(2)) {
                let &[u, v] = w else { continue };
                if v > u {
                    (0..ALONG_SPAN).for_each(|k| each(eval(knots, *degree, control, u + (v - u) * (part(k, ALONG_SPAN) + 0.5 / ALONG_SPAN as f64))));
                }
            }
        }
    }
}

/// A face's surface to be asked how far a point is from it.
enum Asked {
    Fitted(Surface),
    Patch(Box<Nurbs>),
}

impl Asked {
    /// The surface of `face`; None for a facet, whose own plane holds it.
    fn of(face: &Face, watch: &Watch) -> Option<Asked> {
        match (&face.fit, &face.surface) {
            (Some(s), _) => Some(Asked::Fitted(*s)),
            (None, FaceSurface::BSpline { degree, count, control, knots }) => {
                Nurbs::new(*degree, *count, control.clone(), knots.clone(), watch).map(|n| Asked::Patch(Box::new(n)))
            }
            _ => None,
        }
    }

    /// How far `p` is from it (0 where that cannot be told).
    fn stands_off(&self, p: V3) -> f64 {
        let d = match self {
            Asked::Fitted(s) => s.distance(p).abs(),
            Asked::Patch(n) => n.distance(p).abs(),
        };
        if d.is_finite() { d } else { 0.0 }
    }
}

/// How far the faces' surfaces stand off the mesh's facets.
struct Stands<'a> {
    facet_face: &'a [usize],
    mesh: &'a Mesh,
}

/// The sine of 60 degrees: where two surfaces cross at that, a point on one, moved along it onto the other, goes the
/// distance between them over this.
const ACROSS: f64 = 0.866_025_403_784_438_6;

impl Stands<'_> {
    /// How far the surfaces `on` of the two faces `of` an edge stand off the mesh's facets at facet `t`, it and those
    /// across its edges: each surface at the farthest of its own facets' edges' middles, the two together, over
    /// ACROSS (surfaces that cross at 60 degrees or more meet no farther off than that; those that hardly slope from
    /// each other may).
    fn off(&self, t: usize, of: [usize; 2], on: &[Option<Asked>; 2], watch: &Watch) -> f64 {
        let mut far = [0.0_f64; 2];
        let beside = self.mesh.edges(t).iter().map(|e| e.neighbor);
        for u in watch.watched(std::iter::once(t).chain(beside)) {
            let Some(&f) = self.facet_face.get(u) else { continue };
            let corners = [0, 1, 2].map(|k| self.mesh.corner(u, k));
            for ((side, on), far) in of.iter().zip(on).zip(&mut far) {
                if *side == f
                    && let Some(on) = on
                {
                    for k in 0..3 {
                        *far = far.max(on.stands_off(scale(add(corners[k], corners[(k + 1) % 3]), 0.5)));
                    }
                }
            }
        }
        (far[0] + far[1]) / ACROSS
    }
}

/// The facets in a leaf of the tree, and the bits of a place along each axis its order is made of.
const LEAF: usize = 4;
const BITS: u32 = 21;

/// A mesh's facets in a tree of boxes: in the order of their middles along a curve that keeps near ones near (each
/// coordinate's bits interleaved), the leaves runs of LEAF of them, each box above holding the two below it.
struct Boxes<'a> {
    mesh: &'a Mesh,
    order: Vec<(u64, usize)>,
    /// The leaves' boxes from `leaves` on, box k's two at 2k and 2k + 1, the root at 1.
    boxes: Vec<[V3; 2]>,
    leaves: usize,
    /// The facet the last point asked of was found by ([`Boxes::past`]): the next one, along the same edge, mostly lies
    /// by it too.
    last: std::cell::Cell<usize>,
    _held: Charge<'a, 'a>,
}

const EMPTY: [V3; 2] = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];

fn hold([lo, hi]: [V3; 2], [l, h]: [V3; 2]) -> [V3; 2] {
    [[0, 1, 2].map(|k| lo[k].min(l[k])), [0, 1, 2].map(|k| hi[k].max(h[k]))]
}

/// The square of the distance from `p` to the box (infinite to an empty one).
fn to_box(p: V3, [lo, hi]: [V3; 2]) -> f64 {
    (0..3).map(|k| (lo[k] - p[k]).max(p[k] - hi[k]).max(0.0).powi(2)).sum()
}

/// The places in the tree's order of each face's facets, rising: whether a box holds any of a face's.
struct Places<'a> {
    facet_face: &'a [usize],
    /// Face f's places are `at[from[f]..from[f + 1]]`; after the faces', those of the facets in none.
    from: Vec<usize>,
    at: Vec<usize>,
    _held: Charge<'a, 'a>,
}

impl<'a> Places<'a> {
    /// Empty where the watch stops it: the caller checks that before it uses what was found.
    fn of(boxes: &Boxes, facet_face: &'a [usize], faces: usize, watch: &'a Watch<'a>) -> Places<'a> {
        let mut held = watch.charge("the faces' places among the mesh's boxes");
        if held.set((faces + 2 + boxes.order.len()) * size_of::<usize>()) {
            return Places { facet_face, from: Vec::new(), at: Vec::new(), _held: held };
        }
        let face = |t: usize| facet_face.get(t).map_or(faces, |&f| f.min(faces));
        let mut from = vec![0; faces + 2];
        for &(_, t) in watch.watched(&boxes.order) {
            from[face(t) + 1] += 1;
        }
        for f in watch.indices(faces + 1) {
            from[f + 1] += from[f];
        }
        let mut at = vec![0; boxes.order.len()];
        // each face's next place to fill: `from` moved on by one face as it fills, and moved back after
        if !watch.stopped() {
            for (i, &(_, t)) in watch.watched(boxes.order.iter().enumerate()) {
                let next = &mut from[face(t)];
                at[*next] = i;
                *next += 1;
            }
            from.rotate_right(1);
            from[0] = 0;
        }
        Places { facet_face, from, at, _held: held }
    }

    /// Whether some facet of face `f` is at one of the places `run`.
    fn any(&self, f: usize, run: &Range<usize>) -> bool {
        let f = f.min(self.from.len().saturating_sub(2));
        let (Some(&a), Some(&b)) = (self.from.get(f), self.from.get(f + 1)) else { return false };
        let own = self.at.get(a..b).unwrap_or_default();
        own.get(own.partition_point(|&i| i < run.start)).is_some_and(|&i| i < run.end)
    }
}

impl<'a> Boxes<'a> {
    fn of(mesh: &'a Mesh, watch: &'a Watch<'a>) -> Result<Boxes<'a>, Error> {
        let facet = |t: usize| {
            let c = [0, 1, 2].map(|k| mesh.corner(t, k));
            c.iter().all(|&p| finite3(p)).then(|| c.iter().fold(EMPTY, |b, &p| hold(b, [p, p])))
        };
        let whole = watch.indices(mesh.count).filter_map(facet).fold(EMPTY, hold);
        let size = (0..3).map(|k| whole[1][k] - whole[0][k]).fold(0.0, f64::max).max(f64::MIN_POSITIVE);
        let spread = |x: f64| (0..BITS).fold(0u64, |s, b| s | ((((x * f64::from(1u32 << BITS)) as u64).min((1 << BITS) - 1) >> b & 1) << (3 * b)));
        let mut held = watch.charge("the mesh's boxes");
        let leaves = mesh.count.div_ceil(LEAF).max(1).next_power_of_two();
        if held.set(mesh.count * size_of::<(u64, usize)>() + 2 * leaves * size_of::<[V3; 2]>()) {
            watch.check()?;
        }
        let mut order = Vec::with_capacity(mesh.count);
        order.extend(watch.indices(mesh.count).filter_map(|t| {
            let [lo, hi] = facet(t)?;
            let place = (0..3).fold(0, |s, k| s | (spread((0.5 * (lo[k] + hi[k]) - whole[0][k]) / size) << k));
            Some((place, t))
        }));
        watch.check()?;
        order.sort_unstable();
        let mut boxes = vec![EMPTY; 2 * leaves];
        for (i, run) in watch.watched(order.chunks(LEAF).enumerate()) {
            if let Some(b) = boxes.get_mut(leaves + i) {
                *b = run.iter().filter_map(|&(_, t)| facet(t)).fold(EMPTY, hold);
            }
        }
        for k in watch.indices(leaves.saturating_sub(1)).map(|i| leaves - 1 - i) {
            boxes[k] = hold(boxes[2 * k], boxes[2 * k + 1]);
        }
        watch.check()?;
        Ok(Boxes { mesh, order, boxes, leaves, last: std::cell::Cell::new(NONE), _held: held })
    }

    /// The distance from `p` to the nearest facet (infinite for none) where that is past `reach`; else the distance to
    /// one no farther than that, the first come upon: most points are by the mesh, and how near is not asked.
    fn past(&self, p: V3, reach: f64, watch: &Watch) -> f64 {
        if self.last.get() < self.mesh.count {
            let d = self.to_facet(p, self.last.get());
            if d <= reach {
                return d;
            }
        }
        let (d, t) = self.search(p, |_| true, |_| true, reach, watch);
        self.last.set(t);
        d
    }

    /// The distance from `p` to facet `t`.
    fn to_facet(&self, p: V3, t: usize) -> f64 {
        norm(nearest_on_triangle([0, 1, 2].map(|c| sub(self.mesh.corner(t, c), p))))
    }

    /// The distance from `p` to the nearest facet of the two `faces`, and that facet (infinite and NONE for none).
    fn nearest_of(&self, p: V3, faces: [usize; 2], places: &Places, watch: &Watch) -> (f64, usize) {
        let own = |t: usize| places.facet_face.get(t).is_some_and(|f| faces.contains(f));
        let holds = |run: Range<usize>| faces.iter().any(|&f| places.any(f, &run));
        self.search(p, own, holds, f64::NEG_INFINITY, watch)
    }

    /// The places in the tree's order that box `k` holds (some past its end, in the last ones).
    fn run(&self, k: usize) -> Range<usize> {
        let level = k.checked_ilog2().unwrap_or(0);
        let wide = (self.leaves >> level) * LEAF;
        let from = (k - (1 << level)) * wide;
        from..from + wide
    }

    /// The nearest facet to `p` `of` those asked for, or the first come upon no farther than `enough`. `holds`:
    /// whether some of those asked for may be at the places told: a box without any is passed over, however near.
    fn search(&self, p: V3, of: impl Fn(usize) -> bool, holds: impl Fn(Range<usize>) -> bool, enough: f64, watch: &Watch) -> (f64, usize) {
        let mut best = (f64::INFINITY, NONE);
        let far = |k: usize| self.boxes.get(k).map_or(f64::INFINITY, |&b| to_box(p, b));
        // the boxes still to look in, each with the square of its distance: two a level at most
        let mut todo = vec![(far(1), 1)];
        while let Some((d, k)) = todo.pop() {
            if watch.ticks(1) {
                break;
            }
            if !(d < best.0 * best.0) || !holds(self.run(k)) {
                continue;
            }
            if k >= self.leaves {
                let from = (k - self.leaves) * LEAF;
                for &(_, t) in self.order.iter().skip(from).take(LEAF).filter(|&&(_, t)| of(t)) {
                    let d = self.to_facet(p, t);
                    if d < best.0 {
                        best = (d, t);
                    }
                }
                if best.0 <= enough {
                    break;
                }
                continue;
            }
            let (a, b) = ((far(2 * k), 2 * k), (far(2 * k + 1), 2 * k + 1));
            // the nearer one looked in first
            todo.extend(if a.0 <= b.0 { [b, a] } else { [a, b] });
        }
        best
    }
}

#[cfg(test)]
#[path = "off_mesh_tests.rs"]
mod tests;
