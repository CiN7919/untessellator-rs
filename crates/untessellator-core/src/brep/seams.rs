//! Seam edges for the faces that wind round their closed surface, as STEP's writers give them and its readers expect.
//!
//! A face on a cylinder, cone, sphere or torus may go all the way round the surface: a band between two loops that
//! each wind once round its axis, a cap whose one loop winds round a sphere's axis or a cone's (a pole or apex inside
//! it), or, on a torus, a band whose loops wind round its tube. Such a face is legal bounded by those loops
//! alone, but in the surface's parameters (u round the axis, v across) its loops are not closed: the convention is a
//! seam, one edge along the surface's closing direction (a ruling LINE of a cylinder or cone, an arc of a sphere's
//! meridian, an arc of a torus's tube meridian round the axis or of its parallel round the tube) used twice in the
//! face's loop, once each way. The band's two loops become one: the first from the seam's end on it round to it,
//! the seam, the second from the seam's other end round to it, the seam back; a cap's loop: round from the seam's
//! end, the seam out to the pole or apex (a new vertex), and back.
//!
//! Which faces: a loop winds where its angle round the surface's axis (or round a torus's tube) sums to a whole turn
//! along its edges, sampled along their curves (more closely where they pass near the axis). The face lies on the left
//! of its loops seen from its normal: in the surface's (u, v), whose normal u x v points out of the surface, above
//! (higher v) a loop running +u when the face has the surface's sense, below when it has not; left of a loop running +v
//! is lower u. A sphere's frame is the writer's choice (any right-handed frame about its centre is the same surface,
//! its normal outward), and each face is written on a sphere of its own: a face on one whose loops wind round no axis
//! of its frame but go round another line through its centre (a zone between parallel circles about it) is seamed about
//! that line, its sphere written turned to it; and one with a corner beside a pole, on neither side of it for certain,
//! is written on a sphere turned so that both its poles are clear of it. A loop with a vertex on a pole (a cone's apex, a sphere's pole) has its
//! seam there already (a spindle torus's apexes too) and is not counted.
//!
//! Where a seam goes: along a closing line (a value of the winding angle) that each of the two loops crosses once and
//! no other loop of the face reaches: each rim's stretches that turn back over one another and its edges that run along
//! a closing line end to end, and every other loop's whole range of angles, are blocked, each widened at its ends by
//! the tolerance at the distance from the axis there. A band's seam, the first of these that does in the loops' order:
//! 1. a vertex of each loop on the same closing line, within the tolerance: no vertex and no edge split;
//! 2. else a vertex of one loop and the point the closing line through it crosses the other: a loop that is a
//!    single closed edge whose vertex nothing else uses has that vertex moved there (its circle started there);
//!    otherwise the crossed edge is split there (a new vertex, the edge's two parts on its curve, every face that
//!    uses it given both in order);
//! 3. else the middle of the widest clear range of angles, both loops split there.
//!
//! A seam's ends lie on its closing line exactly. A vertex within the tolerance of it but a hair off (the second
//! of a pair in 1., an edge's end the line crosses beside) is seated on it: turned round the axis (or round the
//! tube) to the line's angle, its height and distance from the axis kept, so it stays on its rim and its surface
//! as nearly as it was; the edges ending at it keep their curves. Left a hair off, the seam would slant across the
//! closing direction, and a reader's check takes such a vertex for one near a missing seam (a part its check
//! fails is then healed, which on a large part takes the import from seconds to most of an hour).
//!
//! A cap's seam leaves its loop from the clear vertex farthest from the axis (the first of those as far, within the
//! tolerance), where the loop's angle turns slowest: one beside a stretch swinging round close to the pole is one a
//! reader may fail to follow; else from where the middle of the widest clear range crosses it. The same solid gives the
//! same file. A face whose loops wind otherwise (more than once, round both the axis and the tube, more than two of
//! them, a single one round a cylinder or a torus, a cap whose loop has the face away from its pole) or where no
//! closing line is clear is left as it is, and counted. A cap round a spindle torus's apex is among those left: a
//! reader takes such a torus for its tube's arc turned round the axis, apex to apex, and a seam out to the apex, though
//! closed in the torus's own (u, v), is one it reads back only from some of the loop's vertices, failing its check (and
//! healing the part, slowly) from others, with nothing in the geometry to tell which.

use super::super::geom::{V3, add, cross, dot, norm, normalize, scale, sub};
use super::super::solid::of_brep::surface_writable;
use super::super::watch::{Charge, Error, Watch, vec_bytes};
use super::{Brep, EdgeCurve, FaceSurface, Frame, square_to};
use std::f64::consts::{PI, TAU};

/// A curve of the sealed solid: the solid's own, or one made here (a seam, a circle started at its moved vertex).
pub enum Src<'a> {
    Of(&'a EdgeCurve),
    Own(EdgeCurve),
}

impl Src<'_> {
    pub fn curve(&self) -> &EdgeCurve {
        match self {
            Src::Of(c) => c,
            Src::Own(c) => c,
        }
    }
}

/// An edge of the sealed solid: its vertices and its curve (`curves`' index), and on a B-spline the stretch of its
/// parameter it runs over (an edge split shares its curve with its other part).
pub struct Edge {
    pub start: usize,
    pub end: usize,
    pub curve: usize,
    span: [f64; 2],
}

/// The solid as the file holds it: the solid's vertices, curves and edges and those the seams added, each face's
/// loops, and how many seams were added and how many faces winding round their surface were left without one.
pub struct Sealed<'a> {
    pub vertices: Vec<V3>,
    pub curves: Vec<Src<'a>>,
    pub edges: Vec<Edge>,
    pub loops: Vec<Vec<Vec<(usize, bool)>>>,
    /// Each face's sphere turned (its frame about the axis its loops go round, or one clear of them), where it was.
    pub frames: Vec<Option<Frame>>,
    pub seams: usize,
    pub left: usize,
    watch: &'a Watch<'a>,
}

/// The solid with a seam on every face that winds round its surface and can be given one (`add`), or as it is. Only
/// the faces `seamed` says are looked at (those whose surface can be written). Stopped by `watch`, it is not whole: the
/// caller checks the watch first.
pub fn seal<'a>(brep: &'a Brep, add: bool, seamed: &[bool], watch: &'a Watch<'a>) -> Sealed<'a> {
    let mut s = Sealed {
        vertices: brep.vertices.clone(),
        curves: watch.watched(&brep.edges).map(|e| Src::Of(&e.curve)).collect(),
        edges: watch
            .watched(brep.edges.iter().enumerate())
            .map(|(i, e)| Edge { start: e.start, end: e.end, curve: i, span: knot_span(&e.curve) })
            .collect(),
        loops: watch.map(&brep.faces, |f| f.loops.clone()),
        frames: vec![None; brep.faces.len()],
        seams: 0,
        left: 0,
        watch,
    };
    if !add {
        return s;
    }
    let mut work = Work::new(&s, brep.tolerance);
    let mut held = watch.charge("the seams");
    held.set(s.bytes() + vec_bytes(&work.faces_of) + watch.watched(&work.faces_of).map(vec_bytes).sum::<usize>() + vec_bytes(&work.ends));
    for (fi, f) in watch.watched(brep.faces.iter().enumerate()).filter(|(fi, _)| seamed.get(*fi) == Some(&true)) {
        let Some(round) = Round::of(&f.surface) else { continue };
        let mut outcome = s.seam_face(fi, &round, f.same_sense, &mut work);
        if matches!(outcome, Outcome::Plain) && matches!(round.kind, Kind::Sphere(_)) {
            // a sphere's frame is the writer's choice (any right-handed frame about its centre is the same surface,
            // its normal outward), and each face is written on a sphere of its own: a face whose loops go round
            // another axis through the centre (a zone between parallel circles about it) is seamed about that axis,
            // its sphere turned to it
            for z in watch.watched(s.circle_axes(fi, &round, brep.tolerance)) {
                let turned = round.turned(z);
                outcome = s.seam_face(fi, &turned, f.same_sense, &mut work);
                if matches!(outcome, Outcome::Seamed)
                    && let Some(slot) = s.frames.get_mut(fi)
                {
                    *slot = Some(Frame { origin: turned.o, axis: turned.z, ref_dir: turned.x });
                }
                if !matches!(outcome, Outcome::Plain) {
                    break;
                }
            }
            if matches!(outcome, Outcome::Plain)
                && let Some(turned) = s.beside_pole(fi, &round, brep.tolerance)
                && let Some(slot) = s.frames.get_mut(fi)
            {
                *slot = Some(Frame { origin: turned.o, axis: turned.z, ref_dir: turned.x });
            }
        }
        match outcome {
            Outcome::Plain => {}
            Outcome::Seamed => s.seams += 1,
            Outcome::Left => s.left += 1,
        }
    }
    s
}

impl Brep {
    /// The solid with what its STEP file gives it besides: a seam on every face that winds round its surface, where one can
    /// be laid ([`seal`]), and each sphere in the frame its face is bounded in. For a program that takes the solid as it is,
    /// without a file, and asks of a face what a file's reader does: that its loops close in its surface's own parameters.
    /// A circle about no axis of a sphere's frame bounds two caps, and without its seam nothing in the face tells which.
    ///
    /// The faces are the solid's, in their order; its vertices and edges keep their numbers, and those added come after. A
    /// vertex beside a seam's line is moved onto it, by no more than the tolerance, and the edges that end at it with it.
    ///
    /// # Errors
    /// The watch said to stop, or what the solid holds passed its quota.
    pub fn sealed(mut self, watch: &Watch) -> Result<Brep, Error> {
        let fits: Vec<bool> = watch.map(&self.faces, |f| surface_writable(&f.surface, watch).is_ok());
        let s = seal(&self, true, &fits, watch);
        let mut held = watch.charge("the solid with its seams");
        held.set(s.bytes());
        watch.check()?;
        // the edges added, and those cut short, started elsewhere on their curve or with an end that moved; the others are the
        // solid's as they are
        let moved = |v: usize| self.vertices.get(v) != s.vertices.get(v);
        let mut edges: Vec<(usize, super::Edge)> = Vec::new();
        for (i, e) in watch.watched(s.edges.iter().enumerate()) {
            let Some(c) = s.curves.get(e.curve) else { continue };
            let other = self.edges.get(i).is_none_or(|o| (o.start, o.end) != (e.start, e.end));
            if matches!(c, Src::Own(_)) || other || moved(e.start) || moved(e.end) {
                edges.push((i, super::Edge { start: e.start, end: e.end, curve: s.stretch(e, c.curve()) }));
            }
        }
        // (those added come last; the list is laid anew once, with room for just them)
        let more = s.edges.len().saturating_sub(self.edges.len());
        let of = |n: usize| n * size_of::<super::Edge>();
        held.set(s.bytes() + vec_bytes(&edges) + of(self.edges.len() + more));
        watch.check()?;
        let Sealed { vertices, loops, frames, .. } = s;
        self.edges.reserve_exact(more);
        self.vertices = vertices;
        for (i, e) in watch.watched(edges) {
            match self.edges.get_mut(i) {
                Some(own) => *own = e,
                None => self.edges.push(e),
            }
        }
        for (f, (loops, turned)) in watch.watched(self.faces.iter_mut().zip(loops.into_iter().zip(frames))) {
            f.loops = loops;
            if let (FaceSurface::Sphere { frame, .. }, Some(turned)) = (&mut f.surface, turned) {
                *frame = turned;
            }
        }
        watch.check()?;
        Ok(self)
    }
}

impl Sealed<'_> {
    /// What it holds.
    pub fn bytes(&self) -> usize {
        let of = |l: &Vec<Vec<(usize, bool)>>| vec_bytes(l) + self.watch.watched(l).map(vec_bytes).sum::<usize>();
        let loops = vec_bytes(&self.loops) + self.watch.watched(&self.loops).map(of).sum::<usize>();
        loops + vec_bytes(&self.vertices) + vec_bytes(&self.edges) + vec_bytes(&self.curves) + vec_bytes(&self.frames)
    }

    /// The curve of an edge added, cut short or with an end that moved, run from the edge's start to its end as every edge's
    /// is: `c` or the stretch of it between them. Where an end moved, a line and a spline go to where it is now, and no point
    /// of them moves farther than it did; a circle stays, and starts on it where the vertex now is.
    fn stretch(&self, e: &Edge, c: &EdgeCurve) -> EdgeCurve {
        let [a, b] = [e.start, e.end].map(|v| self.vertices.get(v).copied().unwrap_or_default());
        match c {
            EdgeCurve::Line { dir, .. } => {
                let (along, length) = (sub(b, a), norm(sub(b, a)));
                EdgeCurve::Line { origin: a, dir: if length > 0.0 { scale(along, 1.0 / length) } else { *dir }, length }
            }
            EdgeCurve::Circle { frame, radius } => {
                EdgeCurve::Circle { frame: Frame::new(frame.origin, frame.axis, sub(a, frame.origin)), radius: *radius }
            }
            EdgeCurve::BSpline { degree, control, knots } => {
                let (mut control, knots) = cut_spline(knots, *degree, control, e.span).unwrap_or_else(|| (control.clone(), knots.clone()));
                if let [first, .., last] = &mut control[..] {
                    (*first, *last) = (a, b);
                }
                EdgeCurve::BSpline { degree: *degree, control, knots }
            }
        }
    }
}

/// The stretch of a clamped B-spline over `span` of its parameter, clamped itself: its control points and knots. Each new
/// control point is the curve's blossom (its polar form, linear in each of its arguments) at the new knots it stands
/// between. None for a curve malformed, or a span of no length.
fn cut_spline(knots: &[f64], p: usize, ctrl: &[V3], [from, to]: [f64; 2]) -> Option<(Vec<V3>, Vec<f64>)> {
    if p == 0 || !(from < to) || knots.len() != ctrl.len() + p + 1 {
        return None;
    }
    let ends = |u: f64| std::iter::repeat_n(u, p + 1);
    let cut: Vec<f64> = ends(from).chain(knots.iter().copied().filter(|&k| from < k && k < to)).chain(ends(to)).collect();
    let control = (0..cut.len() - p - 1).map(|j| {
        let around = cut.get(j..=j + p + 1)?;
        // a piece of the curve this point has a say in
        let inside = around.windows(2).find(|w| w[0] < w[1])?;
        blossom(knots, p, ctrl, 0.5 * (inside[0] + inside[1]), |r| around.get(r).copied())
    });
    Some((control.collect::<Option<_>>()?, cut))
}

enum Outcome {
    /// No loop winds: nothing to do.
    Plain,
    /// Given its seam.
    Seamed,
    /// Winds, but no seam was found for it.
    Left,
}

/// What the search keeps up to date as edges are split and seams added: the faces using each edge, and how many
/// edge ends each vertex is.
struct Work {
    tol: f64,
    faces_of: Vec<Vec<usize>>,
    ends: Vec<usize>,
}

impl Work {
    fn new(s: &Sealed, tol: f64) -> Work {
        let mut faces_of = vec![Vec::new(); s.edges.len()];
        for (fi, loops) in s.watch.watched(s.loops.iter().enumerate()) {
            for &(e, _) in s.watch.watched(loops.iter().flatten()) {
                if let Some(f) = faces_of.get_mut(e)
                    && f.last() != Some(&fi)
                {
                    f.push(fi);
                }
            }
        }
        let mut ends = vec![0; s.vertices.len()];
        for e in s.watch.watched(&s.edges) {
            for v in [e.start, e.end] {
                if let Some(n) = ends.get_mut(v) {
                    *n += 1;
                }
            }
        }
        Work { tol: if tol.is_finite() && tol > 0.0 { tol } else { 1e-6 }, faces_of, ends }
    }
}

/// The surface a face winds round: its frame (x, y = z x x), and its kind.
struct Round {
    o: V3,
    z: V3,
    x: V3,
    y: V3,
    kind: Kind,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Cylinder,
    /// Its apex.
    Cone(V3),
    Sphere(f64),
    Torus {
        major: f64,
        minor: f64,
    },
}

/// Which angle the face's loops wind in: round the axis, or round a torus's tube.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Axis,
    Tube,
}

impl Round {
    fn of(s: &FaceSurface) -> Option<Round> {
        let (f, kind): (&Frame, Kind) = match s {
            // a plane, and a patch's B-spline (clamped, open both ways), close nowhere
            FaceSurface::Plane { .. } | FaceSurface::BSpline { .. } => return None,
            FaceSurface::Cylinder { frame, .. } => (frame, Kind::Cylinder),
            FaceSurface::Cone { frame, radius, half_angle } => {
                let t = half_angle.tan();
                if !(t.is_finite() && t != 0.0) {
                    return None;
                }
                (frame, Kind::Cone(sub(frame.origin, scale(frame.axis, radius / t))))
            }
            FaceSurface::Sphere { frame, radius } => (frame, Kind::Sphere(*radius)),
            FaceSurface::Torus { frame, major, minor } => (frame, Kind::Torus { major: *major, minor: *minor }),
        };
        let r = Round { o: f.origin, z: f.axis, x: f.ref_dir, y: cross(f.axis, f.ref_dir), kind };
        let finite = [r.o, r.z, r.x].iter().flatten().all(|c| c.is_finite());
        finite.then_some(r)
    }

    /// The same surface about the unit axis `z` through its origin (a sphere's frame turned): its reference
    /// direction the old axis made square to `z`, or the old reference direction where the two axes are one.
    fn turned(&self, z: V3) -> Round {
        let square = |d: V3| sub(d, scale(z, dot(d, z)));
        let x = if norm(square(self.z)) > 1e-9 { normalize(square(self.z)) } else { normalize(square(self.x)) };
        Round { o: self.o, z, x, y: cross(z, x), kind: self.kind }
    }

    /// The angle round the axis (u) or round the tube (a torus's v) of `p`.
    fn angle(&self, way: Way, p: V3) -> f64 {
        let q = sub(p, self.o);
        let (a, b) = (dot(q, self.x), dot(q, self.y));
        match (way, self.kind) {
            (Way::Tube, Kind::Torus { major, .. }) => dot(q, self.z).atan2(a.hypot(b) - major),
            _ => b.atan2(a),
        }
    }

    /// The distance over which the angle `way` turns a radian at `p`.
    fn radius(&self, way: Way, p: V3) -> f64 {
        match (way, self.kind) {
            (Way::Tube, Kind::Torus { minor, .. }) => minor,
            _ => {
                let q = sub(p, self.o);
                norm(sub(q, scale(self.z, dot(q, self.z))))
            }
        }
    }

    /// How far `p` is along the direction the face lies in from a loop running the way the angle grows (v): the
    /// height along the axis on a cylinder or cone, on a sphere too (its latitude grows with it).
    fn height(&self, p: V3) -> f64 {
        dot(sub(p, self.o), self.z)
    }

    /// The poles a loop passing through has its seam at already: a cone's apex, a sphere's two, the two apexes
    /// of a spindle torus (its tube wider than its ring, crossing the axis).
    fn poles(&self) -> Vec<V3> {
        match self.kind {
            Kind::Cone(apex) => vec![apex],
            Kind::Sphere(r) => vec![sub(self.o, scale(self.z, r)), add(self.o, scale(self.z, r))],
            Kind::Torus { .. } => self.apex_height().map_or(vec![], |h| vec![sub(self.o, scale(self.z, h)), add(self.o, scale(self.z, h))]),
            _ => vec![],
        }
    }

    /// A spindle torus's apexes' height above its centre: where its tube's meridian, turned round the axis, meets
    /// the axis (the tube angle v0 with major + minor cos v0 = 0).
    fn apex_height(&self) -> Option<f64> {
        match self.kind {
            Kind::Torus { major, minor } if minor > major && major >= 0.0 => Some((minor * minor - major * major).sqrt()),
            _ => None,
        }
    }

    /// `p` turned to angle `at` (`way`): round the axis, or round a torus's tube in its meridian plane; its height
    /// and distance from the axis, or its distance from the tube's centre, kept. A vertex within the tolerance of a
    /// closing line is put on it so: on its rim and its surface as nearly as it was.
    fn seat(&self, way: Way, at: f64, p: V3) -> Option<V3> {
        let q = sub(p, self.o);
        let h = dot(q, self.z);
        let flat = sub(q, scale(self.z, h));
        let rho = norm(flat);
        let out = match (way, self.kind) {
            (Way::Tube, Kind::Torus { major, .. }) => {
                if !(rho > 0.0) {
                    return None;
                }
                let radial = scale(flat, 1.0 / rho);
                let len = (rho - major).hypot(h);
                let (s, c) = at.sin_cos();
                add(self.o, add(scale(radial, major + len * c), scale(self.z, len * s)))
            }
            _ => add(self.o, add(scale(self.z, h), scale(self.radial(at), rho))),
        };
        out.iter().all(|c| c.is_finite()).then_some(out)
    }

    /// The radial unit direction at angle `u` round the axis.
    fn radial(&self, u: f64) -> V3 {
        let (s, c) = u.sin_cos();
        add(scale(self.x, c), scale(self.y, s))
    }

    /// The seam's curve from `a` to `b` along the closing line at angle `at` (`way`): a line on a cylinder or cone;
    /// on a sphere its meridian there, run from `a` north (the way v grows) to `b`; on a torus the tube's meridian
    /// there, run the way v grows, or round the tube the parallel there, run the way u grows. `a` is the end the
    /// face lies on the growing side of.
    fn seam(&self, way: Way, at: f64, a: V3, b: V3) -> Option<EdgeCurve> {
        let curve = match (way, self.kind) {
            (Way::Axis, Kind::Cylinder | Kind::Cone(_)) => {
                let d = sub(b, a);
                let length = norm(d);
                EdgeCurve::Line { origin: a, dir: normalize(d), length }
            }
            (Way::Axis, Kind::Sphere(radius)) => {
                let r = self.radial(at);
                EdgeCurve::Circle { frame: Frame { origin: self.o, axis: cross(r, self.z), ref_dir: r }, radius }
            }
            (Way::Axis, Kind::Torus { major, minor }) => {
                let r = self.radial(at);
                EdgeCurve::Circle { frame: Frame { origin: add(self.o, scale(r, major)), axis: cross(r, self.z), ref_dir: r }, radius: minor }
            }
            (Way::Tube, Kind::Torus { major, minor }) => {
                let (s, c) = at.sin_cos();
                let radial = normalize(sub(sub(a, self.o), scale(self.z, dot(sub(a, self.o), self.z))));
                EdgeCurve::Circle {
                    frame: Frame { origin: add(self.o, scale(self.z, minor * s)), axis: self.z, ref_dir: radial },
                    radius: major + minor * c,
                }
            }
            _ => return None,
        };
        let ok = match &curve {
            EdgeCurve::Line { origin, dir, length } => length.is_finite() && *length > 0.0 && origin.iter().chain(dir).all(|c| c.is_finite()),
            EdgeCurve::Circle { frame, radius } => {
                radius.is_finite() && *radius > 0.0 && [frame.origin, frame.axis, frame.ref_dir].iter().flatten().all(|c| c.is_finite())
            }
            EdgeCurve::BSpline { .. } => false,
        };
        ok.then_some(curve)
    }
}

/// How a loop goes round the surface.
struct Wind {
    /// Whole turns round the axis and round the tube.
    turns: [i64; 2],
    /// Through a pole: its seam there already.
    pole: bool,
    /// Its angle could not be followed (an edge not sampled, a step past a quarter turn).
    lost: bool,
}

/// A loop's stretch along which its angle runs one way: from `lo` to `hi` (unwrapped), its points' angles (unwrapped)
/// and distances from the axis in order.
struct Piece {
    lo: f64,
    hi: f64,
    /// Its angle does not change (a ruling of a cylinder along the loop).
    still: bool,
    pts: Vec<(f64, f64)>,
}

impl Piece {
    /// Its distance from the axis where it is at angle `a` (unwrapped): the nearer of the two points either side,
    /// or of its end nearest past them.
    fn r_at(&self, a: f64, watch: &Watch) -> f64 {
        let between = watch.watched(self.pts.windows(2)).filter(|w| (w[0].0 - a) * (w[1].0 - a) <= 0.0).map(|w| w[0].1.min(w[1].1));
        between.min_by(f64::total_cmp).unwrap_or_else(|| {
            let near = watch.watched(&self.pts).min_by(|x, y| (x.0 - a).abs().total_cmp(&(y.0 - a).abs()));
            near.map_or(0.0, |x| x.1)
        })
    }
}

/// An arc of angles, from `lo` (in [0, 2pi)) on by `len`.
#[derive(Clone, Copy)]
struct Arc {
    lo: f64,
    len: f64,
}

impl Arc {
    /// From `lo` to `hi`, widened by `pad_lo` below and `pad_hi` above.
    fn new(lo: f64, hi: f64, pad_lo: f64, pad_hi: f64) -> Arc {
        Arc { lo: (lo - pad_lo).rem_euclid(TAU), len: (hi - lo + pad_lo + pad_hi).max(0.0) }
    }
    fn holds(&self, a: f64) -> bool {
        self.len >= TAU || (a - self.lo).rem_euclid(TAU) <= self.len
    }
}

/// The wrapped difference of two angles, in (-pi, pi].
fn wrap(a: f64) -> f64 {
    let w = a.rem_euclid(TAU);
    if w > PI { w - TAU } else { w }
}

/// Where along a crossed edge a closing line meets it.
struct Meet {
    edge: usize,
    t: f64,
    p: V3,
}

/// Where a seam ends on a loop: at a vertex there, or at a point on an edge to split (or the vertex of a single
/// closed edge to move there).
enum End {
    Vertex(usize),
    /// A vertex within the tolerance of the closing line, moved onto it (to the point).
    Seat(usize, V3),
    Split(Meet),
    Move(Meet),
}

impl<'a> Sealed<'a> {
    /// The point at `t` (0 its start, 1 its end) along edge `e`.
    fn at(&self, e: &Edge, t: f64) -> Option<V3> {
        let (a, b) = (*self.vertices.get(e.start)?, *self.vertices.get(e.end)?);
        match self.curves.get(e.curve)?.curve() {
            EdgeCurve::Line { .. } => Some(add(a, scale(sub(b, a), t))),
            EdgeCurve::Circle { frame, radius } => {
                let (from, sweep) = circle_run(frame, a, b, e.start == e.end);
                let (s, c) = (from + sweep * t).sin_cos();
                Some(add(frame.origin, scale(add(scale(frame.ref_dir, c), scale(cross(frame.axis, frame.ref_dir), s)), *radius)))
            }
            EdgeCurve::BSpline { degree, control, knots } => de_boor(knots, *degree, control, e.span[0] + (e.span[1] - e.span[0]) * t),
        }
    }

    /// The parameters (0 to 1) edge `e` is sampled at: enough that its angle round any axis it does not pass near
    /// moves by a small step. A spline is sampled span by span, its knots among the samples: a polyline's corners
    /// (where it may turn back round the axis) are on it.
    fn ts(&self, e: &Edge) -> Vec<f64> {
        let n = match self.curves.get(e.curve).map(Src::curve) {
            Some(EdgeCurve::Line { .. }) => 8,
            Some(EdgeCurve::Circle { frame, .. }) => {
                let (a, b) = (self.vertices.get(e.start).copied().unwrap_or_default(), self.vertices.get(e.end).copied().unwrap_or_default());
                let (_, sweep) = circle_run(frame, a, b, e.start == e.end);
                ((sweep / (PI / 64.0)).ceil() as usize).clamp(4, 128)
            }
            Some(EdgeCurve::BSpline { knots, .. }) => {
                let [s0, s1] = e.span;
                let width = s1 - s0;
                // the spans inside the edge's, as parts of it (0 to 1)
                let spans: Vec<(f64, f64)> = self
                    .watch
                    .watched(knots.windows(2))
                    .filter(|w| w[1] > w[0] && w[1] > s0 && w[0] < s1)
                    .map(|w| ((w[0].max(s0) - s0) / width, (w[1].min(s1) - s0) / width))
                    .collect();
                if width > 0.0 && !spans.is_empty() && spans.len() * 8 <= 1 << 14 {
                    let mut out = vec![0.0];
                    for (a, b) in self.watch.watched(spans) {
                        out.extend((1..=8).map(|k| a + (b - a) * k as f64 / 8.0));
                    }
                    if let Some(last) = out.last_mut() {
                        *last = 1.0;
                    }
                    return out;
                }
                (spans.len() * 8).clamp(8, 1 << 14)
            }
            None => 0,
        };
        self.watch.map_indices(n + 1, |k| k as f64 / n.max(1) as f64)
    }

    /// The points along loop `lp`, each use from its start to its end (each use's last point is the next one's
    /// first, so it is left out), and for each point its use; None where an edge cannot be followed. Where the angle
    /// round `round`'s axis (or tube) turns by more than an eighth of a turn between two points, more are taken
    /// between them, down to the tolerance: an edge passing near the axis is followed round it. With them their charge, to
    /// be held as long as they are.
    fn loop_points(&self, lp: &[(usize, bool)], round: &Round, tol: f64) -> Option<(Vec<(V3, usize)>, Charge<'a, 'a>)> {
        let mut out = Vec::new();
        let mut held = self.watch.charge("the points along a face's loops");
        for (k, &(ei, fw)) in self.watch.watched(lp.iter().enumerate()) {
            let e = self.edges.get(ei)?;
            let mut ts = self.ts(e);
            if !fw {
                ts.reverse();
            }
            let mut prev: Option<(f64, V3)> = None;
            for &t in self.watch.watched(&ts) {
                let p = self.at(e, t)?;
                if !p.iter().all(|c| c.is_finite()) {
                    return None;
                }
                if let Some((t0, p0)) = prev {
                    out.push((p0, k));
                    self.refine(e, (t0, p0), (t, p), round, tol, 24, &mut |q| out.push((q, k)))?;
                }
                prev = Some((t, p));
            }
            held.set(vec_bytes(&out));
        }
        Some((out, held))
    }

    /// The points between `a` and `b` along edge `e` that keep each step's turn round the surface's axis (and a
    /// torus's tube) under an eighth of a turn, or its length within the tolerance; `depth` halvings at most.
    fn refine(&self, e: &Edge, a: (f64, V3), b: (f64, V3), round: &Round, tol: f64, depth: u32, put: &mut dyn FnMut(V3)) -> Option<()> {
        if depth == 0 || self.watch.ticks(1) || norm(sub(b.1, a.1)) <= tol {
            return Some(());
        }
        let ways: &[Way] = if matches!(round.kind, Kind::Torus { .. }) { &[Way::Axis, Way::Tube] } else { &[Way::Axis] };
        if ways.iter().all(|&w| wrap(round.angle(w, b.1) - round.angle(w, a.1)).abs() <= PI / 8.0) {
            return Some(());
        }
        let t = 0.5 * (a.0 + b.0);
        let m = self.at(e, t)?;
        self.refine(e, a, (t, m), round, tol, depth - 1, put)?;
        put(m);
        self.refine(e, (t, m), b, round, tol, depth - 1, put)
    }

    fn wind(&self, round: &Round, lp: &[(usize, bool)], tol: f64) -> Wind {
        let lost = Wind { turns: [0; 2], pole: false, lost: true };
        // through a pole at a vertex: the loop has its seam there (an edge passing through one mid-way is followed
        // round it as far as the tolerance lets, or not at all)
        let poles = round.poles();
        let at_pole = |p: V3| poles.iter().any(|&q| norm(sub(p, q)) <= 2.0 * tol);
        let pole =
            self.watch.watched(lp).any(|&(e, fw)| self.edges.get(e).and_then(|e| self.vertex(if fw { e.start } else { e.end })).is_some_and(at_pole));
        if pole {
            return Wind { turns: [0; 2], pole, lost: false };
        }
        let Some((pts, _held)) = self.loop_points(lp, round, tol) else { return lost };
        let mut turns = [0; 2];
        let mut lost = pts.is_empty();
        let ways: &[Way] = if matches!(round.kind, Kind::Torus { .. }) { &[Way::Axis, Way::Tube] } else { &[Way::Axis] };
        for &way in ways {
            let mut sum = 0.0;
            // the loop closed: its first point again at its end
            let angles: Vec<f64> = self.watch.watched(pts.iter().chain(pts.first())).map(|&(p, _)| round.angle(way, p)).collect();
            for w in self.watch.watched(angles.windows(2)) {
                let d = wrap(w[1] - w[0]);
                lost |= d.abs() > PI / 2.0;
                sum += d;
            }
            let k = (sum / TAU).round();
            lost |= !k.is_finite() || (sum - k * TAU).abs() > 1e-6;
            if let Some(slot) = turns.get_mut(usize::from(way == Way::Tube)) {
                *slot = if k.is_finite() { k as i64 } else { 0 };
            }
        }
        Wind { turns, pole, lost }
    }

    /// The stretches along which a loop's angle `way` runs one way, from its points `pts` (each with its use), and
    /// its edges that run along a closing line (`still`): each whose points all stay within the tolerance of the
    /// closing line through its start, end to end, and that is longer than the tolerance. A seam on that line would
    /// run along the edge, or a hair beside it; an edge that only sets off along a closing line and leaves it (one
    /// grazing a seam from the vertex they share) is not one.
    fn pieces(&self, round: &Round, way: Way, pts: &[(V3, usize)], tol: f64) -> Vec<Piece> {
        let mut out: Vec<Piece> = Vec::new();
        let Some(&(p0, k0)) = pts.first() else { return out };
        let mut un = round.angle(way, p0);
        let mut piece = Piece { lo: un, hi: un, still: false, pts: vec![(un, round.radius(way, p0))] };
        let mut dir = 0i8;
        // the edge being followed: its use, first point, angle there (unwrapped), the largest distance across from
        // the closing line through it so far, and its least radius
        let (mut use_k, mut use_from, mut use_un, mut use_side, mut use_r) = (k0, p0, un, 0.0_f64, round.radius(way, p0));
        let eps = 1e-12;
        // the loop closed: its first point again at its end (the last use's end)
        let closing = (p0, usize::MAX);
        for &(p, k) in self.watch.watched(pts.iter().skip(1).chain(std::iter::once(&closing))) {
            let d = wrap(round.angle(way, p) - un);
            let r = round.radius(way, p);
            let s = if d > eps {
                1
            } else if d < -eps {
                -1
            } else {
                0
            };
            if s != 0 && dir != 0 && s != dir {
                // turned back: a new stretch from here
                let last = piece.pts.last().copied().unwrap_or((un, r));
                out.push(std::mem::replace(&mut piece, Piece { lo: un, hi: un, still: false, pts: vec![last] }));
            }
            if s != 0 {
                dir = s;
            }
            un += d;
            // this point ends the edge being followed (it is the next use's first, or the loop's end)
            use_side = use_side.max((un - use_un).abs() * r.min(use_r));
            use_r = use_r.min(r);
            if k != use_k {
                if use_side <= tol && norm(sub(p, use_from)) > tol {
                    let (lo, hi) = (use_un.min(un), use_un.max(un));
                    out.push(Piece { lo, hi, still: true, pts: vec![(lo, use_r), (hi, use_r)] });
                }
                (use_k, use_from, use_un, use_side, use_r) = (k, p, un, 0.0, r);
            }
            piece.lo = piece.lo.min(un);
            piece.hi = piece.hi.max(un);
            piece.pts.push((un, r));
        }
        out.push(piece);
        out
    }

    /// The angles a seam may not take on a face between its rims `rims` (its loops winding round): every other
    /// loop's range, and where a rim covers an angle more than once or has an edge along a closing line; each
    /// widened at its ends by the tolerance at the radius there.
    fn blocked(&self, round: &Round, way: Way, loops: &[Vec<(usize, bool)>], rims: &[usize], tol: f64) -> Option<Vec<Arc>> {
        let pad = |r: f64| if r > tol { (tol / r).min(PI) } else { PI };
        let watch = self.watch;
        let mut arcs = Vec::new();
        for (li, lp) in watch.watched(loops.iter().enumerate()) {
            let (pts, _held) = self.loop_points(lp, round, tol)?;
            let pieces = self.pieces(round, way, &pts, tol);
            let ends = |p: &Piece, lo: f64, hi: f64| Arc::new(lo, hi, pad(p.r_at(lo, watch)), pad(p.r_at(hi, watch)));
            if !rims.contains(&li) {
                arcs.extend(watch.watched(&pieces).map(|p| ends(p, p.lo, p.hi)));
                continue;
            }
            for (i, p) in watch.watched(pieces.iter().enumerate()) {
                if p.still {
                    arcs.push(ends(p, p.lo, p.hi));
                    continue;
                }
                if p.hi - p.lo > TAU + 1e-9 {
                    // round more than once on its own: the angles it covers twice
                    arcs.push(ends(p, p.lo, p.hi - TAU));
                }
                for q in watch.watched(pieces.iter().skip(i + 1)).filter(|q| !q.still) {
                    // q moved by whole turns to lie over p, and a turn either side
                    let base = ((p.lo - q.lo) / TAU).round() * TAU;
                    for k in [-1.0, 0.0, 1.0] {
                        let shift = base + k * TAU;
                        let (lo, hi) = (p.lo.max(q.lo + shift), p.hi.min(q.hi + shift));
                        // pieces meeting end to end touch at a point: not an overlap
                        if hi - lo > 1e-9 {
                            let (r_lo, r_hi) = (p.r_at(lo, watch).min(q.r_at(lo - shift, watch)), p.r_at(hi, watch).min(q.r_at(hi - shift, watch)));
                            arcs.push(Arc::new(lo, hi, pad(r_lo), pad(r_hi)));
                        }
                    }
                }
            }
        }
        Some(arcs)
    }
}

/// A circle edge's start angle round its frame and its sweep (a whole turn when closed).
fn circle_run(frame: &Frame, a: V3, b: V3, closed: bool) -> (f64, f64) {
    let side = cross(frame.axis, frame.ref_dir);
    let ang = |p: V3| {
        let d = sub(p, frame.origin);
        dot(d, side).atan2(dot(d, frame.ref_dir))
    };
    let from = ang(a);
    let sweep = (ang(b) - from).rem_euclid(TAU);
    (from, if closed || !(1e-9..TAU - 1e-9).contains(&sweep) { TAU } else { sweep })
}

fn knot_span(c: &EdgeCurve) -> [f64; 2] {
    match c {
        EdgeCurve::BSpline { knots, .. } => [knots.first().copied().unwrap_or(0.0), knots.last().copied().unwrap_or(1.0)],
        _ => [0.0, 1.0],
    }
}

/// A clamped B-spline's point at `u` (de Boor); None for one malformed.
fn de_boor(knots: &[f64], p: usize, ctrl: &[V3], u: f64) -> Option<V3> {
    let n = ctrl.len();
    if n == 0 || p == 0 && n == 1 {
        return ctrl.first().copied();
    }
    if knots.len() != n + p + 1 || p >= n || !u.is_finite() {
        return None;
    }
    blossom(knots, p, ctrl, u, |_| Some(u))
}

/// The blossom (the polar form) of the piece of a clamped B-spline round `u`, `at` giving its `p` arguments (1 to p); all of
/// them `u`, the curve's point there. None for one malformed.
fn blossom(knots: &[f64], p: usize, ctrl: &[V3], u: f64, at: impl Fn(usize) -> Option<f64>) -> Option<V3> {
    let n = ctrl.len();
    let (lo, hi) = (*knots.get(p)?, *knots.get(n)?);
    // knots going down (or not numbers): no curve
    if !(lo <= hi) {
        return None;
    }
    let u = u.clamp(lo, hi);
    // the span k with knots[k] <= u < knots[k + 1], the last one at its end
    let k = p + knots.get(p + 1..n)?.partition_point(|&x| x <= u);
    let mut d: Vec<V3> = (0..=p).map(|j| ctrl.get(j + k - p).copied()).collect::<Option<_>>()?;
    for r in 1..=p {
        let u = at(r)?.clamp(lo, hi);
        for j in (r..=p).rev() {
            let i = j + k - p;
            let (a0, a1) = (*knots.get(i)?, *knots.get(i + p + 1 - r)?);
            let alpha = if a1 > a0 { (u - a0) / (a1 - a0) } else { 0.0 };
            let (prev, cur) = (*d.get(j - 1)?, *d.get(j)?);
            *d.get_mut(j)? = add(scale(prev, 1.0 - alpha), scale(cur, alpha));
        }
    }
    d.get(p).copied()
}

impl Sealed<'_> {
    /// Gives face `fi` its seam if it winds round its surface.
    fn seam_face(&mut self, fi: usize, round: &Round, same_sense: bool, w: &mut Work) -> Outcome {
        let tol = w.tol;
        let Some(loops) = self.loops.get(fi) else { return Outcome::Plain };
        // each winding loop: its index, the angle it winds in, and its turns seen with the face's sense (+1: the face
        // lies on the side of its surface's growing v, a loop round the axis; or of lower u, a loop round the tube)
        let watch = self.watch;
        let sense = if same_sense { 1 } else { -1 };
        let mut winding: Vec<(usize, Way, i64)> = Vec::new();
        let mut lost = false;
        for (li, lp) in watch.watched(loops.iter().enumerate()) {
            let wd = self.wind(round, lp, tol);
            if wd.lost {
                lost = true;
                continue;
            }
            if wd.pole {
                continue;
            }
            match wd.turns {
                [0, 0] => {}
                [k, 0] => winding.push((li, Way::Axis, k * sense)),
                [0, k] => winding.push((li, Way::Tube, k * sense)),
                _ => return Outcome::Left,
            }
        }
        if winding.is_empty() {
            return if lost { Outcome::Left } else { Outcome::Plain };
        }
        let Some(&(_, way, _)) = winding.first() else { return Outcome::Plain };
        if lost || watch.watched(&winding).any(|&(_, w, s)| s.abs() != 1 || w != way) {
            return Outcome::Left;
        }
        let done = match *winding.as_slice() {
            [(li, Way::Axis, s)] => self.cap(fi, li, s, round, w),
            [(a, _, sa), (b, _, sb)] if sa != sb => {
                // the loop the seam leaves from: the face on the side its closing line runs to (higher v round
                // the axis, higher u round the tube)
                let up = if way == Way::Axis { 1 } else { -1 };
                let (from, to) = if sa == up { (a, b) } else { (b, a) };
                self.band(fi, from, to, way, round, w)
            }
            _ => None,
        };
        if done.is_some() { Outcome::Seamed } else { Outcome::Left }
    }

    /// The vertices loop `li` of face `fi` starts its uses at, each with its use, those it passes once.
    fn loop_vertices(&self, fi: usize, li: usize) -> Vec<(usize, usize)> {
        let Some(lp) = self.loops.get(fi).and_then(|l| l.get(li)) else { return vec![] };
        let starts: Vec<usize> = self.watch.watched(lp).filter_map(|&(e, fw)| self.edges.get(e).map(|e| if fw { e.start } else { e.end })).collect();
        let mut once: Vec<(usize, usize)> = Vec::new();
        let mut sorted = starts.clone();
        sorted.sort_unstable();
        for (k, &v) in self.watch.watched(starts.iter().enumerate()) {
            let lo = sorted.partition_point(|&x| x < v);
            if sorted.get(lo + 1) != Some(&v) {
                once.push((k, v));
            }
        }
        once
    }

    fn vertex(&self, v: usize) -> Option<V3> {
        self.vertices.get(v).copied()
    }

    /// The axes other than `round`'s through its centre that loops of face `fi` go round: each loop's whose edges
    /// are all circles about one line through the centre (within the tolerance), unit, once each.
    fn circle_axes(&self, fi: usize, round: &Round, tol: f64) -> Vec<V3> {
        let mut out: Vec<V3> = Vec::new();
        let parallel = |a: V3, b: V3| norm(cross(a, b)) <= 1e-9;
        for lp in self.watch.watched(self.loops.get(fi).map_or(&[][..], |l| l.as_slice())) {
            let mut axis: Option<V3> = None;
            for &(ei, _) in self.watch.watched(lp) {
                let curve = self.edges.get(ei).and_then(|e| self.curves.get(e.curve)).map(Src::curve);
                let Some(EdgeCurve::Circle { frame, .. }) = curve else {
                    axis = None;
                    break;
                };
                let on_line = norm(cross(sub(frame.origin, round.o), frame.axis)) <= tol;
                if !on_line || axis.is_some_and(|a| !parallel(a, frame.axis)) {
                    axis = None;
                    break;
                }
                axis = Some(normalize(frame.axis));
            }
            if let Some(z) = axis
                && !parallel(z, round.z)
                && !self.watch.watched(&out).any(|&a| parallel(a, z))
            {
                out.push(z);
            }
        }
        out
    }

    /// `round`'s sphere turned so that its poles are clear of face `fi`, where a corner of the face lies beside one of
    /// them: within the tolerance, but not on it (a ball corner between three rounds, its axis one of theirs). The
    /// angle round the axis is anything there, and a reader follows the loop past the pole to the wrong side. Its axis
    /// is square to the middle of the face's loops, of two such the one they keep further from, and its reference
    /// direction that middle; None where a loop would wind round it.
    fn beside_pole(&self, fi: usize, round: &Round, tol: f64) -> Option<Round> {
        let Kind::Sphere(r) = round.kind else { return None };
        let loops = self.loops.get(fi)?;
        let off = |round: &Round, p: V3| self.watch.watched(round.poles()).map(|q| norm(sub(p, q))).fold(f64::INFINITY, f64::min);
        let mut corners = self
            .watch
            .watched(loops.iter().flatten())
            .filter_map(|&(e, fw)| self.edges.get(e).and_then(|e| self.vertex(if fw { e.start } else { e.end })));
        if !corners.any(|p| (1e-10 * r..=2.0 * tol).contains(&off(round, p))) {
            return None;
        }
        let rings: Vec<(Vec<(V3, usize)>, Charge)> = self.watch.watched(loops).map(|lp| self.loop_points(lp, round, tol)).collect::<Option<_>>()?;
        let points = || self.watch.watched(rings.iter().flat_map(|(ring, _)| ring)).map(|q| q.0);
        let middle = normalize(points().fold([0.0; 3], |m, p| add(m, sub(p, round.o))));
        let (x, y) = square_to(middle);
        let about = |z: V3| Round { o: round.o, z, x: middle, y: cross(z, middle), kind: round.kind };
        let (away, turned) = [x, y]
            .map(about)
            .into_iter()
            .map(|a| (points().map(|p| off(&a, p)).fold(f64::INFINITY, f64::min), a))
            .max_by(|a, b| a.0.total_cmp(&b.0))?;
        let plain = |lp: &Vec<(usize, bool)>| {
            let w = self.wind(&turned, lp, tol);
            !w.lost && w.turns == [0; 2]
        };
        (away > 2.0 * tol && self.watch.watched(loops).all(plain)).then_some(turned)
    }

    /// Where loop `li` of face `fi` crosses the closing line at angle `at`: its edge, the parameter along it and the
    /// point; the first in the loop's order.
    fn crossing(&self, fi: usize, li: usize, round: &Round, way: Way, at: f64) -> Option<Meet> {
        let lp = self.loops.get(fi)?.get(li)?;
        let off = |p: V3| wrap(round.angle(way, p) - at);
        for &(ei, _) in self.watch.watched(lp) {
            let e = self.edges.get(ei)?;
            let ts = self.ts(e);
            let mut prev: Option<(f64, f64)> = None;
            for &t in self.watch.watched(&ts) {
                let f = off(self.at(e, t)?);
                if let Some((t0, f0)) = prev
                    && (f0 <= 0.0) != (f <= 0.0)
                    && (f - f0).abs() < PI / 2.0
                {
                    // bisect for the crossing
                    let (mut lo, mut hi, mut flo) = (t0, t, f0);
                    for _ in 0..60 {
                        let mid = 0.5 * (lo + hi);
                        let fm = off(self.at(e, mid)?);
                        if (fm <= 0.0) == (flo <= 0.0) {
                            lo = mid;
                            flo = fm;
                        } else {
                            hi = mid;
                        }
                    }
                    let t = 0.5 * (lo + hi);
                    return Some(Meet { edge: ei, t, p: self.at(e, t)? });
                }
                prev = Some((t, f));
            }
        }
        None
    }

    /// Whether loop `li` of face `fi` is one closed circle whose vertex nothing else uses: that vertex may move
    /// round it.
    fn movable(&self, fi: usize, li: usize, w: &Work) -> bool {
        let Some(lp) = self.loops.get(fi).and_then(|l| l.get(li)) else { return false };
        let [(ei, _)] = lp.as_slice() else { return false };
        let Some(e) = self.edges.get(*ei) else { return false };
        e.start == e.end && w.ends.get(e.start) == Some(&2) && matches!(self.curves.get(e.curve).map(Src::curve), Some(EdgeCurve::Circle { .. }))
    }

    /// The end a seam has where `m` crosses loop `li`: the vertex of the crossed edge it is at (within the
    /// tolerance), seated there, else that edge's vertex moved there (a single closed circle) or the edge split there.
    fn end_at(&self, fi: usize, li: usize, m: Meet, w: &Work) -> Option<End> {
        let e = self.edges.get(m.edge)?;
        for v in [e.start, e.end] {
            if norm(sub(self.vertex(v)?, m.p)) <= w.tol {
                return self.watch.watched(self.loop_vertices(fi, li)).any(|(_, x)| x == v).then(|| self.seated(v, m.p));
            }
        }
        Some(if self.movable(fi, li, w) { End::Move(m) } else { End::Split(m) })
    }

    /// Vertex `v` as a seam's end at `p` on the closing line: as it is when there already (to rounding), else
    /// seated there. A seam line between points a hair either side of the line would slant across the surface's
    /// closing direction, and a reader takes the vertex off it for one near a missing seam.
    fn seated(&self, v: usize, p: V3) -> End {
        match self.vertex(v) {
            Some(q) if norm(sub(q, p)) > 1e-12 * (1.0 + norm(p)) => End::Seat(v, p),
            _ => End::Vertex(v),
        }
    }

    /// Where `end` is.
    fn end_point(&self, end: &End) -> Option<V3> {
        match end {
            End::Vertex(v) => self.vertex(*v),
            End::Seat(_, p) => Some(*p),
            End::Move(m) | End::Split(m) => Some(m.p),
        }
    }

    /// Makes `end` a vertex: seats a vertex on the closing line, moves the vertex of a closed circle, or splits the
    /// crossed edge. Returns it. A seated vertex moves by no more than the tolerance; the edges ending at it keep
    /// their curves here, their ends that far from it at most, as a file may have them ([`Brep::sealed`] moves them too).
    fn settle(&mut self, end: End, w: &mut Work) -> Option<usize> {
        match end {
            End::Vertex(v) => Some(v),
            End::Seat(v, p) => {
                *self.vertices.get_mut(v)? = p;
                Some(v)
            }
            End::Move(m) => {
                let e = self.edges.get(m.edge)?;
                let (v, ci) = (e.start, e.curve);
                let EdgeCurve::Circle { frame, radius } = self.curves.get(ci)?.curve() else { return None };
                let d = sub(m.p, frame.origin);
                let ref_dir = normalize(sub(d, scale(frame.axis, dot(d, frame.axis))));
                if !ref_dir.iter().all(|c| c.is_finite()) {
                    return None;
                }
                let circle = EdgeCurve::Circle { frame: Frame { origin: frame.origin, axis: frame.axis, ref_dir }, radius: *radius };
                // the vertex at the circle's start, where the point lies
                let p = add(frame.origin, scale(ref_dir, *radius));
                *self.curves.get_mut(ci)? = Src::Own(circle);
                *self.vertices.get_mut(v)? = p;
                Some(v)
            }
            End::Split(m) => {
                let e = self.edges.get(m.edge)?;
                let v = self.vertices.len();
                let mid = e.span[0] + (e.span[1] - e.span[0]) * m.t;
                let next = Edge { start: v, end: e.end, curve: e.curve, span: [mid, e.span[1]] };
                let ne = self.edges.len();
                self.vertices.push(m.p);
                w.ends.push(2);
                let e = self.edges.get_mut(m.edge)?;
                e.end = v;
                e.span[1] = mid;
                self.edges.push(next);
                // every face using the edge: both parts, in order
                let faces = w.faces_of.get(m.edge).cloned().unwrap_or_default();
                let watch = self.watch;
                for &f in &faces {
                    for lp in watch.watched(self.loops.get_mut(f).into_iter().flatten()) {
                        if watch.watched(&*lp).any(|&(x, _)| x == m.edge) {
                            *lp = watch
                                .watched(&*lp)
                                .flat_map(|&(x, fw)| match (x == m.edge, fw) {
                                    (false, _) => vec![(x, fw)],
                                    (true, true) => vec![(x, true), (ne, true)],
                                    (true, false) => vec![(ne, false), (x, false)],
                                })
                                .collect();
                        }
                    }
                }
                w.faces_of.push(faces);
                Some(v)
            }
        }
    }

    /// Adds the seam edge from `a` to `b` on `curve`, used only by face `fi`.
    fn add_seam(&mut self, fi: usize, a: usize, b: usize, curve: EdgeCurve, w: &mut Work) -> usize {
        let ci = self.curves.len();
        self.curves.push(Src::Own(curve));
        let e = self.edges.len();
        self.edges.push(Edge { start: a, end: b, curve: ci, span: [0.0, 1.0] });
        w.faces_of.push(vec![fi]);
        for v in [a, b] {
            if let Some(n) = w.ends.get_mut(v) {
                *n += 1;
            }
        }
        e
    }

    /// Loop `li` of face `fi` started at its use that starts at vertex `v`.
    fn rotated(&self, fi: usize, li: usize, v: usize) -> Option<Vec<(usize, bool)>> {
        let lp = self.loops.get(fi)?.get(li)?;
        let k = self.watch.watched(lp).position(|&(e, fw)| self.edges.get(e).is_some_and(|e| (if fw { e.start } else { e.end }) == v))?;
        Some(self.watch.watched(lp.iter().skip(k).chain(lp.iter().take(k))).copied().collect())
    }

    /// The middle of the widest range of angles no arc blocks; None when they block all.
    fn widest_clear(&self, arcs: &[Arc], fallback: f64) -> Option<f64> {
        if arcs.is_empty() {
            return Some(fallback);
        }
        if self.watch.watched(arcs).any(|a| a.len >= TAU) {
            return None;
        }
        // walk once round from the first arc's start, the arcs in order: a gap wherever the next starts past all
        // reached so far, and the last from there round to the first (an arc across 2 pi reaches past it)
        let mut sorted: Vec<Arc> = arcs.to_vec();
        sorted.sort_by(|a, b| a.lo.total_cmp(&b.lo).then(b.len.total_cmp(&a.len)));
        let start = sorted.first()?.lo;
        let mut reach = start;
        let mut best: Option<(f64, f64)> = None;
        let gaps = self.watch.watched(&sorted).map(|a| (a.lo, a.lo + a.len)).chain(std::iter::once((start + TAU, start + TAU)));
        for (lo, hi) in gaps {
            if lo > reach && best.is_none_or(|b| lo - reach > b.1 - b.0) {
                best = Some((reach, lo));
            }
            reach = reach.max(hi);
        }
        best.map(|(a, b)| 0.5 * (a + b))
    }

    /// The seam of a band, face `fi` between its loops `from` and `to` winding `way`: from `from` (the face on the
    /// side its closing line grows to) to `to`; the two loops made one. None when no seam was found; should a step
    /// after `settle` fail, the edge it split or the vertex it moved stays so (every face using it given both parts):
    /// the file may hold such a split with no seam beside it, the face then written with its loops alone and counted.
    fn band(&mut self, fi: usize, from: usize, to: usize, way: Way, round: &Round, w: &mut Work) -> Option<()> {
        let tol = w.tol;
        let loops = self.loops.get(fi)?.clone();
        if way == Way::Axis && !matches!(round.kind, Kind::Torus { .. }) {
            // along the axis the face lies above `from` and below `to`
            let mean = |li: usize| -> Option<f64> {
                let (vs, _held) = self.loop_points(loops.get(li)?, round, tol)?;
                Some(self.watch.watched(&vs).map(|&(p, _)| round.height(p)).sum::<f64>() / vs.len().max(1) as f64)
            };
            if mean(from)? >= mean(to)? {
                return None;
            }
        }
        let arcs = self.blocked(round, way, &loops, &[from, to], tol)?;
        let watch = self.watch;
        let clear = |a: f64| !watch.watched(&arcs).any(|x| x.holds(a));
        let angle = |s: &Self, v: usize| s.vertex(v).map(|p| round.angle(way, p));
        let (vf, vt) = (self.loop_vertices(fi, from), self.loop_vertices(fi, to));
        // 1. a vertex of each on one closing line
        let mut pick: Option<(End, End, f64)> = None;
        'pairs: for &(_, a) in watch.watched(&vf) {
            let (Some(pa), Some(ua)) = (self.vertex(a), angle(self, a)) else { continue };
            if !clear(ua) {
                continue;
            }
            let r = round.radius(way, pa);
            for &(_, b) in watch.watched(&vt) {
                let (Some(pb), Some(ub)) = (self.vertex(b), angle(self, b)) else { continue };
                let d = wrap(ub - ua);
                if d.abs() * r <= tol && clear(ub) && norm(sub(pa, pb)) > tol {
                    // the seam on the closing line through `a`, `b` seated on it
                    let Some(q) = round.seat(way, ua, pb) else { continue };
                    pick = Some((End::Vertex(a), self.seated(b, q), ua));
                    break 'pairs;
                }
            }
        }
        // 2. a vertex of one and where its closing line crosses the other: a closed circle's vertex moved there
        // first, then an edge split there
        if pick.is_none() {
            'vertex: for moving in [true, false] {
                for (src, dst) in [(from, to), (to, from)] {
                    if moving && !self.movable(fi, dst, w) {
                        continue;
                    }
                    let vs = if src == from { &vf } else { &vt };
                    for &(_, v) in watch.watched(vs) {
                        let (Some(p), Some(u)) = (self.vertex(v), angle(self, v)) else { continue };
                        if !clear(u) {
                            continue;
                        }
                        let Some(m) = self.crossing(fi, dst, round, way, u) else { continue };
                        if norm(sub(m.p, p)) <= tol {
                            continue;
                        }
                        let Some(end) = self.end_at(fi, dst, m, w) else { continue };
                        if !moving && matches!(end, End::Move(_)) {
                            continue;
                        }
                        pick = Some(if src == from { (End::Vertex(v), end, u) } else { (end, End::Vertex(v), u) });
                        break 'vertex;
                    }
                }
            }
        }
        // 3. both where the widest clear range's middle crosses them
        if pick.is_none() {
            let fallback = vf.first().and_then(|&(_, v)| angle(self, v)).map_or(0.0, |u| u + PI);
            let u = self.widest_clear(&arcs, fallback)?;
            let mf = self.crossing(fi, from, round, way, u)?;
            let mt = self.crossing(fi, to, round, way, u)?;
            if norm(sub(mf.p, mt.p)) <= tol {
                return None;
            }
            pick = Some((self.end_at(fi, from, mf, w)?, self.end_at(fi, to, mt, w)?, u));
        }
        let (ef, et, u) = pick?;
        let curve = round.seam(way, u, self.end_point(&ef)?, self.end_point(&et)?)?;
        let a = self.settle(ef, w)?;
        let b = self.settle(et, w)?;
        let rf = self.rotated(fi, from, a)?;
        let rt = self.rotated(fi, to, b)?;
        let seam = self.add_seam(fi, a, b, curve, w);
        let mut merged = rf;
        merged.push((seam, true));
        merged.extend(rt);
        merged.push((seam, false));
        let lps = self.loops.get_mut(fi)?;
        let (first, second) = (from.min(to), from.max(to));
        if second >= lps.len() {
            return None;
        }
        lps.remove(second);
        *lps.get_mut(first)? = merged;
        Some(())
    }

    /// The seam of a cap, face `fi` whose one loop `li` winds round the axis with the face on its side `s` (+1:
    /// the growing v): from a vertex of the loop to the pole there (a sphere's) or the apex (a cone's), a new
    /// vertex. As in `band`, a split or move `settle` made stays should a later step fail.
    fn cap(&mut self, fi: usize, li: usize, s: i64, round: &Round, w: &mut Work) -> Option<()> {
        let tol = w.tol;
        let loops = self.loops.get(fi)?.clone();
        let (pts, _held) = self.loop_points(loops.get(li)?, round, tol)?;
        let pole = match round.kind {
            Kind::Sphere(r) => add(round.o, scale(round.z, r * s as f64)),
            Kind::Cone(apex) => {
                // a loop round a cone's axis parts its nappe into the disc round the apex and the rest, out to no
                // end: the face is the disc, on the side of the loop the apex is on
                let mean = self.watch.watched(&pts).map(|&(p, _)| round.height(p)).sum::<f64>() / pts.len().max(1) as f64;
                if (round.height(apex) - mean) * s as f64 <= 0.0 {
                    return None;
                }
                apex
            }
            // a torus: a loop round its axis bounds a cap only on a spindle torus, round an apex, left (see above)
            _ => return None,
        };
        let arcs = self.blocked(round, Way::Axis, &loops, &[li], tol)?;
        let watch = self.watch;
        let clear = |a: f64| !watch.watched(&arcs).any(|x| x.holds(a));
        // the clear vertex farthest from the axis, where the loop's angle turns slowest (the first of those as far
        // within the tolerance): a seam beside a stretch that swings round close to the pole is one a reader may
        // not follow
        let mut pick: Option<(End, f64)> = None;
        let mut far = f64::NEG_INFINITY;
        for (_, v) in watch.watched(self.loop_vertices(fi, li)) {
            let Some(p) = self.vertex(v) else { continue };
            let (u, r) = (round.angle(Way::Axis, p), round.radius(Way::Axis, p));
            if clear(u) && norm(sub(p, pole)) > tol && r > far + tol {
                pick = Some((End::Vertex(v), u));
                far = r;
            }
        }
        if pick.is_none() {
            let fallback = pts.first().map_or(0.0, |&(p, _)| round.angle(Way::Axis, p));
            let u = self.widest_clear(&arcs, fallback)?;
            let m = self.crossing(fi, li, round, Way::Axis, u)?;
            pick = Some((self.end_at(fi, li, m, w)?, u));
        }
        let (end, u) = pick?;
        // the seam runs the way v grows: from the loop up to a pole above it, from a pole below up to the loop
        let pa = self.end_point(&end)?;
        let curve = if s > 0 { round.seam(Way::Axis, u, pa, pole) } else { round.seam(Way::Axis, u, pole, pa) }?;
        let a = self.settle(end, w)?;
        let p = self.vertices.len();
        self.vertices.push(pole);
        w.ends.push(0);
        let (start, end) = if s > 0 { (a, p) } else { (p, a) };
        let ring = self.rotated(fi, li, a)?;
        let seam = self.add_seam(fi, start, end, curve, w);
        let mut merged = ring;
        merged.push((seam, start == a));
        merged.push((seam, start != a));
        *self.loops.get_mut(fi)?.get_mut(li)? = merged;
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The stretch of a spline between two of its parameters is that spline there, wherever they lie: at a knot, one that
    /// counts twice, within one piece, over several, at the curve's ends; and it is clamped, from its first control point
    /// to its last.
    #[test]
    fn a_stretch_of_a_spline_is_the_spline_there() {
        for p in 1..=4 {
            let inner = [1.0, 2.0, 2.0, 3.5, 4.0];
            let knots: Vec<f64> = vec![0.0; p + 1].into_iter().chain(inner).chain(vec![5.0; p + 1]).collect();
            let n = knots.len() - p - 1;
            let ctrl: Vec<V3> = (0..n).map(|i| [i as f64, (i * i % 7) as f64, (i * 5 % 11) as f64 - 4.0]).collect();
            for [from, to] in [[0.0, 5.0], [0.0, 2.0], [0.3, 0.9], [1.0, 3.5], [1.7, 4.2], [2.0, 5.0], [3.9, 4.0]] {
                let (c, k) = cut_spline(&knots, p, &ctrl, [from, to]).unwrap();
                assert_eq!(k.len(), c.len() + p + 1, "degree {p}, {from} to {to}");
                for i in 0..=20 {
                    let u = from + (to - from) * f64::from(i) / 20.0;
                    let (a, b) = (de_boor(&knots, p, &ctrl, u).unwrap(), de_boor(&k, p, &c, u).unwrap());
                    // a curve of degree 1 may jump where a knot counts twice: either side is its point there
                    assert!(p == 1 && u == 2.0 || norm(sub(a, b)) < 1e-12, "degree {p}, {from} to {to}: at {u} {b:?}, not {a:?}");
                }
                assert!(norm(sub(c[0], de_boor(&k, p, &c, from).unwrap())) < 1e-12);
            }
        }
        assert!(cut_spline(&[0.0, 0.0, 1.0, 1.0], 1, &[[0.0; 3], [1.0; 3]], [0.5, 0.5]).is_none(), "no length");
    }
}
