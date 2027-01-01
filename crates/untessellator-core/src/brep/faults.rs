//! A solid checked against what its writer and any reader of it rely on ([`Brep::faults`]): its numbers finite and
//! its placements proper, its curves well formed and through their edges' vertices, every index in range, and its
//! shells closed and oriented: each loop closing, each edge run once each way by the faces of one shell (an open
//! sheet's border once).

use super::super::geom::{V3, add, dot, finite3, norm, scale, sub};
use super::super::nurbs::Nurbs;
use super::super::watch::{Error, Watch, vec_bytes};
use super::{Brep, EdgeCurve, FaceSurface, Frame, MAX_DEGREE, NONE};

/// What [`Brep::faults`] finds wrong with a solid, each by the index of what it is found in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Its tolerance is not finite and positive.
    Tolerance,
    /// It counts more bodies than it has shells.
    Bodies,
    /// A vertex with a coordinate that is not finite.
    Vertex(usize),
    /// An edge naming a vertex the solid has not.
    EdgeVertex(usize),
    /// An edge's curve that is not well formed: a number not finite, a direction not unit, a frame's reference
    /// direction not square to its axis, a radius or a line's length not positive; a B-spline of a degree outside
    /// 1 to the cubic, its control points fewer than its degree asks, its knots going down, not clamped, all one, or
    /// not as many as its control points and degree ask.
    Curve(usize),
    /// An edge whose vertices are farther than the tolerance from its curve's ends: a line's or a B-spline's two
    /// ends; a circle's start, and its end anywhere on the circle (a closed one: its start). A closed line too.
    Ends(usize),
    /// A face's surface that is not well formed (as a curve; a cylinder's, sphere's or torus's radii not positive, a
    /// cone's half angle outside (0, pi/2) or its radius negative; a B-spline's numbers as [`Nurbs::formed`] refuses).
    Surface(usize),
    /// A face naming a shell the solid has not, or a body other than its shell's.
    FaceShell(usize),
    /// A face's loop (the face, the loop) that is empty, names an edge the solid has not, or whose edges do not
    /// meet end to start round it.
    Loop(usize, usize),
    /// A face without loops that is not the whole of a sphere or a torus alone in its shell.
    Whole(usize),
    /// An edge not run exactly twice, once each way, by the faces of one shell; or, on an open shell's border, once.
    EdgeUse(usize),
    /// A shell naming a body the solid has not, or with no face.
    Shell(usize),
    /// A body without exactly one outer shell.
    Body(usize),
    /// A facet whose face (`facet_face`) the solid has not.
    FacetFace(usize),
    /// A demotion naming a face the solid has not.
    Demotion(usize),
}

/// How far a unit vector's length may be from 1, and a frame's reference direction's cosine with its axis from 0.
const SQUARE: f64 = 1e-9;

fn unit(v: V3) -> bool {
    (norm(v) - 1.0).abs() <= SQUARE
}

fn frame_ok(f: &Frame) -> bool {
    finite3(f.origin) && unit(f.axis) && unit(f.ref_dir) && dot(f.axis, f.ref_dir).abs() <= SQUARE
}

fn positive(x: f64) -> bool {
    x.is_finite() && x > 0.0
}

/// Whether `s` is a well formed surface (see [`Fault::Surface`]); a B-spline's control points and knots counted to
/// `watch`.
fn surface_ok(s: &FaceSurface, watch: &Watch) -> bool {
    match s {
        FaceSurface::Plane { frame } => frame_ok(frame),
        FaceSurface::Cylinder { frame, radius } | FaceSurface::Sphere { frame, radius } => frame_ok(frame) && positive(*radius),
        FaceSurface::Cone { frame, radius, half_angle } => {
            frame_ok(frame) && radius.is_finite() && *radius >= 0.0 && *half_angle > 0.0 && *half_angle < std::f64::consts::FRAC_PI_2
        }
        FaceSurface::Torus { frame, major, minor } => frame_ok(frame) && positive(*major) && positive(*minor),
        FaceSurface::BSpline { degree, count, control, knots } => Nurbs::formed(*degree, *count, control, knots, watch),
    }
}

/// Whether `c` is a well formed curve (see [`Fault::Curve`]); its control points and knots counted to `watch`.
fn curve_ok(c: &EdgeCurve, watch: &Watch) -> bool {
    match c {
        EdgeCurve::Line { origin, dir, length } => finite3(*origin) && unit(*dir) && positive(*length),
        EdgeCurve::Circle { frame, radius } => frame_ok(frame) && positive(*radius),
        EdgeCurve::BSpline { degree, control, knots } => {
            let d = *degree;
            let (Some(&first), Some(&last)) = (knots.first(), knots.last()) else { return false };
            (1..=MAX_DEGREE).contains(&d)
                && control.len() > d
                && control.len().checked_add(d + 1) == Some(knots.len())
                && first < last
                && knots.iter().take(d + 1).all(|&k| k == first)
                && knots.iter().rev().take(d + 1).all(|&k| k == last)
                && watch.watched(knots.windows(2)).all(|w| w[0].is_finite() && w[0] <= w[1])
                && last.is_finite()
                && watch.watched(control).all(|&p| finite3(p))
        }
    }
}

/// Whether the edge from `a` to `b` (vertices `start`, `end`) runs between its curve `c`'s ends, within `tol`.
fn ends_ok(c: &EdgeCurve, (start, end): (usize, usize), a: V3, b: V3, tol: f64) -> bool {
    let near = |p: V3, q: V3| norm(sub(p, q)) <= tol;
    match c {
        EdgeCurve::Line { origin, dir, length } => start != end && near(*origin, a) && near(add(*origin, scale(*dir, *length)), b),
        EdgeCurve::Circle { frame, radius } => {
            let d = sub(b, frame.origin);
            let h = dot(d, frame.axis);
            let off = h.abs().max((norm(sub(d, scale(frame.axis, h))) - radius).abs());
            near(add(frame.origin, scale(frame.ref_dir, *radius)), a) && off <= tol
        }
        EdgeCurve::BSpline { control, .. } => control.first().is_some_and(|&p| near(p, a)) && control.last().is_some_and(|&p| near(p, b)),
    }
}

/// How an edge is run by the faces' loops: forward, backward, and the shell of the faces running it (NONE: none
/// yet; MIXED: faces of more than one).
#[derive(Clone, Copy)]
struct Runs {
    forward: u32,
    backward: u32,
    shell: usize,
}

const MIXED: usize = NONE - 1;

impl Brep {
    /// What is wrong with the solid, in the order found (see [`Fault`]): none for one its writer writes as a valid
    /// file of oriented shells, closed but for the open sheets', each edge on its curve between its vertices. Counted to `watch`.
    ///
    /// # Errors
    /// [`Error::Cancelled`] when the watch said to stop (or the quota was passed).
    pub fn faults(&self, watch: &Watch) -> Result<Vec<Fault>, Error> {
        let mut out = Vec::new();
        let mut held = watch.charge("the solid's faults");
        let tol = self.tolerance;
        let tol_ok = positive(tol);
        if !tol_ok {
            out.push(Fault::Tolerance);
        }
        for (v, &p) in watch.watched(self.vertices.iter().enumerate()) {
            if !finite3(p) {
                out.push(Fault::Vertex(v));
            }
        }
        for (e, edge) in watch.watched(self.edges.iter().enumerate()) {
            let ends = (self.vertices.get(edge.start), self.vertices.get(edge.end));
            let (Some(&a), Some(&b)) = ends else {
                out.push(Fault::EdgeVertex(e));
                continue;
            };
            if !curve_ok(&edge.curve, watch) {
                out.push(Fault::Curve(e));
            } else if tol_ok && !ends_ok(&edge.curve, (edge.start, edge.end), a, b, tol) {
                out.push(Fault::Ends(e));
            }
            held.at(e, || vec_bytes(&out));
        }
        // each edge's runs, each shell's faces and each body's outer shells
        let mut runs = vec![Runs { forward: 0, backward: 0, shell: NONE }; self.edges.len()];
        let mut faces_in = vec![0usize; self.shells.len()];
        held.set(vec_bytes(&out) + vec_bytes(&runs) + vec_bytes(&faces_in));
        watch.check()?;
        for (fi, f) in watch.watched(self.faces.iter().enumerate()) {
            if !surface_ok(&f.surface, watch) {
                out.push(Fault::Surface(fi));
            }
            match self.shells.get(f.shell) {
                Some(sh) if sh.body == f.body => {
                    if let Some(n) = faces_in.get_mut(f.shell) {
                        *n += 1;
                    }
                }
                _ => out.push(Fault::FaceShell(fi)),
            }
            for (li, lp) in watch.watched(f.loops.iter().enumerate()) {
                let ends = |&(e, fw): &(usize, bool)| self.edges.get(e).map(|x| if fw { (x.start, x.end) } else { (x.end, x.start) });
                let mut good = !lp.is_empty();
                // each edge's end the next one's start, the last's the first's
                let (mut prev, first) = (None::<usize>, lp.first().and_then(ends));
                for run in watch.watched(lp) {
                    let Some((s, t)) = ends(run) else {
                        good = false;
                        continue;
                    };
                    good &= prev.is_none_or(|p| p == s);
                    prev = Some(t);
                    if let Some(r) = runs.get_mut(run.0) {
                        if run.1 {
                            r.forward = r.forward.saturating_add(1);
                        } else {
                            r.backward = r.backward.saturating_add(1);
                        }
                        r.shell = if r.shell == NONE || r.shell == f.shell { f.shell } else { MIXED };
                    }
                }
                good &= prev.zip(first).is_some_and(|(t, (s, _))| t == s);
                if !good {
                    out.push(Fault::Loop(fi, li));
                }
            }
            let closed = matches!(f.surface, FaceSurface::Sphere { .. } | FaceSurface::Torus { .. });
            if f.loops.is_empty() && !closed {
                out.push(Fault::Whole(fi));
            }
            held.at(fi, || vec_bytes(&out) + vec_bytes(&runs) + vec_bytes(&faces_in));
        }
        watch.check()?;
        // a face without loops: alone in its shell
        for (fi, f) in watch.watched(self.faces.iter().enumerate()) {
            let closed = matches!(f.surface, FaceSurface::Sphere { .. } | FaceSurface::Torus { .. });
            if f.loops.is_empty() && closed && faces_in.get(f.shell).is_some_and(|&n| n != 1) {
                out.push(Fault::Whole(fi));
            }
        }
        for (e, r) in watch.watched(runs.iter().enumerate()) {
            let border = r.forward + r.backward == 1 && self.shells.get(r.shell).is_some_and(|sh| sh.open.is_some());
            if !border && (r.forward != 1 || r.backward != 1 || r.shell == MIXED) {
                out.push(Fault::EdgeUse(e));
            }
        }
        for (s, sh) in watch.watched(self.shells.iter().enumerate()) {
            if sh.body >= self.bodies || faces_in.get(s).is_none_or(|&n| n == 0) {
                out.push(Fault::Shell(s));
            }
        }
        drop(runs);
        drop(faces_in);
        // each body's outer shells: a body for each shell at most
        if self.bodies > self.shells.len() {
            out.push(Fault::Bodies);
        } else {
            let mut outer = vec![0usize; self.bodies];
            held.set(vec_bytes(&out) + vec_bytes(&outer));
            for sh in watch.watched(self.shells.iter().filter(|sh| !sh.void)) {
                if let Some(n) = outer.get_mut(sh.body) {
                    *n += 1;
                }
            }
            for (b, &n) in watch.watched(outer.iter().enumerate()) {
                if n != 1 {
                    out.push(Fault::Body(b));
                }
            }
        }
        for (t, &f) in watch.watched(self.facet_face.iter().enumerate()) {
            if f != NONE && f >= self.faces.len() {
                out.push(Fault::FacetFace(t));
            }
        }
        for (d, dm) in watch.watched(self.demotions.iter().enumerate()) {
            if watch.watched(&dm.faces).any(|&f| f >= self.faces.len()) {
                out.push(Fault::Demotion(d));
            }
        }
        held.set(vec_bytes(&out));
        watch.check()?;
        Ok(out)
    }
}
