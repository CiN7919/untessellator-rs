//! The measure of a STEP model's bodies (`measure`), taken from the model alone: no facets, no kernel.
//!
//! For each body: whether it is closed (every edge used once each way in its shell), its faces by kind, the largest
//! gap between a vertex and its edge's curve, the largest distance of an edge from its faces' surfaces, its box, its
//! area and its volume.
//!
//! Area and volume are integrals round the faces' loops, each along its edges' own curves (Gauss–Legendre on every
//! smooth piece, halved until two estimates agree to 1e-13 of the integrand's size). The volume by the divergence
//! theorem, with n the outward normal:
//!
//!   V = 1/3 ∯ p·n dA = 1/3 Σ_faces ∬_f p·n dA,   ∬_f p·n dA = c·VA_f + ∬_f (p − c)·n dA
//!
//! about any point c, where VA_f = ∬_f n dA is the face's vector area. For any surface VA_f = ½ ∮_∂f p × dp round its
//! loops (run with the face on their left seen from its normal): for a constant vector a, a·∬ n dA =
//! ∬ curl(½ a × p)·n dA = ∮ ½ (a × p)·dp = a·½ ∮ p × dp by Stokes, the form being smooth on all of space. The rest,
//! ∬ (p − c)·n dA, and the area come from each surface's own formula (`Cx::face`), proved there and against
//! closed-form solids in the tests.

use super::read::{BSplineCurve, BSplineSurface, Body, Curve, Edge, Face, Loop, Model, Surface};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::f64::consts::{PI, TAU};
use untessellator_core::geom::{V3, add, cross, dot, norm, normalize, perp, scale, sub};

/// The agreement asked of an integral's two estimates, relative to the integral of its integrand's size.
const REL: f64 = 1e-13;
/// The most halvings of one piece of an edge, and the most panels in all, before its integral is given up.
const DEPTH_MAX: u32 = 48;
const PANELS_MAX: usize = 1 << 14;
/// The most panels all the integrals of one face may take (a numeric face integrates a column across the surface at
/// each of eight points of every piece of its loops): past it the face is not measured, so that no face runs long.
const FACE_PANELS_MAX: usize = 1 << 16;
/// Points sampled along each smooth piece of an edge (gaps, distances, crossings, the box).
const SAMPLES: usize = 32;
/// Gauss–Legendre nodes.
const NODES: usize = 16;
/// Room for a B-spline's basis functions (the reader's highest degree, 32, and one more).
const BASIS: usize = 34;
/// Values integrated at once: the vector area's three components, three of the surface's own, and the size of what
/// went into them (|p − o| |dp| and the others' sizes), which judges when a value that cancels to nothing has settled.
const K: usize = 7;
type Vals = [f64; K];

/// The measure of every body of a model.
#[derive(Clone, Debug)]
pub struct Measure {
    /// The distance the gaps are judged by: the file's uncertainty, else 1e-6 of the model's size.
    pub tolerance: f64,
    pub bodies: Vec<BodyMeasure>,
}

/// One body's measure, in millimetres.
#[derive(Clone, Debug)]
pub struct BodyMeasure {
    pub record: u64,
    /// An open sheet (SHELL_BASED_SURFACE_MODEL) rather than a solid.
    pub sheet: bool,
    pub shells: usize,
    pub voids: usize,
    /// Every shell closed: each edge used once each way within it, every loop read.
    pub closed: bool,
    /// Edges not used exactly once each way within their shell, and loops that could not be read.
    pub open_edges: usize,
    /// Faces by their surface's kind ("plane", "cylinder", ...).
    pub faces: BTreeMap<String, usize>,
    /// The largest distance of a vertex from its edge's curve.
    pub vertex_gap: f64,
    /// The largest distance of an edge's points from the surface of a face it bounds.
    pub edge_gap: f64,
    /// Where that is, where there is any: the edge's record (none for a vertex loop's vertex), the face's, the point.
    pub edge_gap_at: Option<(Option<u64>, u64, V3)>,
    /// Faces whose edges' distance from their surface could not be measured (a surface not read).
    pub gap_unmeasured: usize,
    /// The most panels the integrals of any one face of it took (each 16 evaluations; at most FACE_PANELS_MAX).
    pub face_panels: usize,
    /// The box round the body, where any of it could be placed.
    pub bbox: Option<(V3, V3)>,
    pub area: Result<f64, String>,
    /// The enclosed volume (voids taken off); an error with the reason where it cannot be measured.
    pub volume: Result<f64, String>,
}

impl Measure {
    /// A line for people: bodies, closed, faces by kind, volume; then, a line each, what is wrong: a body not
    /// closed, a gap past the tolerance, a volume that could not be measured.
    pub fn summary(&self) -> String {
        let n = self.bodies.len();
        let mut faces: BTreeMap<&str, usize> = BTreeMap::new();
        for b in &self.bodies {
            for (k, v) in &b.faces {
                *faces.entry(k).or_default() += v;
            }
        }
        let count: usize = faces.values().sum();
        let kinds: Vec<String> = faces.iter().map(|(k, v)| format!("{v} {k}")).collect();
        let volume: Result<f64, &String> = self.bodies.iter().map(|b| b.volume.as_ref()).sum();
        let (voids, sheets) = (self.bodies.iter().map(|b| b.voids).sum::<usize>(), self.bodies.iter().filter(|b| b.sheet).count());
        let mut out = format!(
            "{n} {}{}{}, {}, {count} faces ({}), volume {}",
            if n == 1 { "body" } else { "bodies" },
            if voids > 0 { format!(" ({voids} {})", if voids == 1 { "void" } else { "voids" }) } else { String::new() },
            if sheets > 0 { format!(" ({sheets} open {})", if sheets == 1 { "sheet" } else { "sheets" }) } else { String::new() },
            if n > 0 && self.bodies.iter().all(|b| b.closed) { "closed" } else { "NOT closed" },
            kinds.join(", "),
            volume.map_or("?".into(), |v| format!("{v:.3} mm3"))
        );
        for b in &self.bodies {
            let mut say = |what: String| out.push_str(&format!("\n  body #{}: {what}", b.record));
            if !b.closed {
                say(format!("{} edges not used once each way", b.open_edges));
            }
            if b.vertex_gap > self.tolerance {
                say(format!("a vertex {:.3e} mm from its edge's end (tolerance {:.1e} mm)", b.vertex_gap, self.tolerance));
            }
            if b.edge_gap > self.tolerance {
                say(format!("an edge {:.3e} mm from its face's surface (tolerance {:.1e} mm)", b.edge_gap, self.tolerance));
            }
            if b.gap_unmeasured > 0 {
                say(format!("{} faces' edges not measured against their surface", b.gap_unmeasured));
            }
            if let Err(e) = &b.volume
                && !b.sheet
            {
                say(format!("volume not measured: {e}"));
            }
        }
        out
    }
}

/// The points the measure samples along each edge of the model (its curve from its start vertex to its end, each
/// smooth piece at SAMPLES points); none for an edge whose run along its curve is not found.
pub fn edge_points(m: &Model) -> Vec<Vec<V3>> {
    m.edges
        .iter()
        .map(|e| {
            let c = anchored(m, e);
            run(m, e, &c).map(|r| sample(&c, &r)).unwrap_or_default()
        })
        .collect()
}

/// Every body's measure.
pub fn measure(m: &Model) -> Measure {
    let curves: Vec<Curve> = m.edges.iter().map(|e| anchored(m, e)).collect();
    let runs: Vec<Result<Vec<(f64, f64)>, String>> = m.edges.iter().zip(&curves).map(|(e, c)| run(m, e, c)).collect();
    let samples: Vec<Vec<V3>> = curves.iter().zip(&runs).map(|(c, r)| r.as_ref().map(|r| sample(c, r)).unwrap_or_default()).collect();
    let (tolerance, _) = tolerance(m);
    let cx = Cx { m, g: Gauss::new(), curves, runs, samples, tol: tolerance };
    Measure { tolerance, bodies: m.bodies.iter().map(|b| cx.body(b)).collect() }
}

/// The distance the model's gaps are judged by (the file's uncertainty, else 1e-6 of the model's size), and that
/// size: the diagonal of the box round its vertices.
fn tolerance(m: &Model) -> (f64, f64) {
    let mut b = Bbox::default();
    for &p in &m.vertices {
        b.add(p);
    }
    let size = b.diagonal();
    let tolerance = match m.uncertainty {
        Some(u) if u > 0.0 && u.is_finite() => u,
        _ => (1e-6 * size).max(1e-9),
    };
    (tolerance, size)
}

struct Cx<'a> {
    m: &'a Model,
    g: Gauss,
    /// Each edge's curve, a line's origin moved to the edge's start (a line given from far off would round every
    /// point on it to its origin's size).
    curves: Vec<Curve>,
    /// Each edge's run along its curve: the curve's parameter from its start vertex to its end, in pieces.
    runs: Vec<Result<Vec<(f64, f64)>, String>>,
    samples: Vec<Vec<V3>>,
    tol: f64,
}

/// A smooth piece of an edge as a face's loop runs it: its curve from parameter `a` to `b`.
#[derive(Clone, Copy)]
struct Piece<'a> {
    c: &'a Curve,
    a: f64,
    b: f64,
}

/// A face's loops as pieces run the face's way, the vertices of its vertex loops, and its edge uses.
struct Loops<'a> {
    pieces: Vec<Vec<Piece<'a>>>,
    points: Vec<V3>,
    uses: Vec<(usize, bool)>,
    /// The size of the loops (their box's diagonal), for judging what is nothing, and their box's centre: the
    /// vector area is taken about it (any point gives the same, the loops being closed; a near one rounds least).
    size: f64,
    centre: V3,
}

/// A face's area, its ∬ p·n dA (n its own normal), and points of it the box must hold that its edges do not.
struct FaceSum {
    area: f64,
    flux: f64,
    inner: Vec<V3>,
}

impl Cx<'_> {
    fn body(&self, b: &Body) -> BodyMeasure {
        let mut out = BodyMeasure {
            record: b.record,
            sheet: b.sheet,
            shells: b.shells.len(),
            voids: b.shells.iter().filter(|s| s.void).count(),
            closed: !b.shells.is_empty(),
            open_edges: 0,
            faces: BTreeMap::new(),
            vertex_gap: 0.0,
            edge_gap: 0.0,
            edge_gap_at: None,
            gap_unmeasured: 0,
            face_panels: 0,
            bbox: None,
            area: Ok(0.0),
            volume: Ok(0.0),
        };
        let mut bbox = Bbox::default();
        let mut edges_seen = HashSet::new();
        let fail = |acc: &mut Result<f64, String>, why: String| {
            if acc.is_ok() {
                *acc = Err(why);
            }
        };
        for sh in &b.shells {
            let mut uses: HashMap<usize, (u32, u32)> = HashMap::new();
            if sh.faces.is_empty() {
                out.closed = false;
            }
            for &(fi, turned) in &sh.faces {
                let Some(f) = self.m.faces.get(fi) else {
                    out.closed = false;
                    continue;
                };
                *out.faces.entry(f.surface.type_name()).or_default() += 1;
                let lp = match self.loops(f) {
                    Ok(lp) => lp,
                    Err(e) => {
                        out.closed = false;
                        out.open_edges += 1;
                        let why = format!("face #{}: {e}", f.record);
                        fail(&mut out.area, why.clone());
                        fail(&mut out.volume, why);
                        continue;
                    }
                };
                for &(e, fwd) in &lp.uses {
                    let u = uses.entry(e).or_default();
                    if fwd != turned {
                        u.0 += 1;
                    } else {
                        u.1 += 1;
                    }
                    if edges_seen.insert(e) {
                        self.edge_into(e, &mut out.vertex_gap, &mut bbox);
                    }
                }
                for &p in &lp.points {
                    bbox.add(p);
                }
                match self.gap(f, &lp) {
                    Some((g, at)) => {
                        if g > out.edge_gap {
                            out.edge_gap = g;
                            out.edge_gap_at = at.map(|(e, p)| (e.and_then(|e| self.m.edges.get(e)).map(|e| e.record), f.record, p));
                        }
                    }
                    None => out.gap_unmeasured += 1,
                }
                self.g.start();
                let sum = self.face(f, &lp);
                out.face_panels = out.face_panels.max(self.g.spent.get());
                match sum {
                    Ok(s) => {
                        for &p in &s.inner {
                            bbox.add(p);
                        }
                        if let Ok(a) = &mut out.area {
                            *a += s.area;
                        }
                        if let Ok(v) = &mut out.volume {
                            *v += if turned { -s.flux } else { s.flux } / 3.0;
                        }
                    }
                    Err(e) => {
                        let why = format!("face #{} ({}): {e}", f.record, f.surface.type_name());
                        fail(&mut out.area, why.clone());
                        fail(&mut out.volume, why);
                    }
                }
            }
            let open = uses.values().filter(|&&u| u != (1, 1)).count();
            out.open_edges += open;
            if open > 0 {
                out.closed = false;
            }
        }
        out.bbox = bbox.get();
        if b.sheet {
            out.volume = Err("an open sheet, not a solid".into());
        } else if !out.closed && out.volume.is_ok() {
            out.volume = Err(format!("not closed: {} edges not used once each way", out.open_edges));
        }
        out
    }

    /// The face's loops run its way: an oriented edge runs its edge forward where its own orientation and its bound's
    /// agree. An error for a loop not read or an edge that cannot be run.
    fn loops(&self, f: &Face) -> Result<Loops<'_>, String> {
        let mut out = Loops { pieces: Vec::new(), points: Vec::new(), uses: Vec::new(), size: 0.0, centre: [0.0; 3] };
        let mut bbox = Bbox::default();
        for bd in &f.bounds {
            match &bd.lp {
                Loop::Edges(es) => {
                    let mut lp = Vec::new();
                    for &(e, fwd) in es {
                        let fwd = fwd == bd.orientation;
                        out.uses.push((e, fwd));
                        let curve = self.curves.get(e).ok_or("an edge not read")?;
                        let run = self.runs.get(e).ok_or("an edge not read")?.as_ref().map_err(Clone::clone)?;
                        let mut ps = Vec::new();
                        for &(a, b) in run {
                            let mut ts = vec![a];
                            ts.extend(breaks(curve, a, b));
                            ts.push(b);
                            for w in ts.windows(2) {
                                ps.push(Piece { c: curve, a: w[0], b: w[1] });
                            }
                        }
                        if !fwd {
                            ps.reverse();
                            for p in &mut ps {
                                std::mem::swap(&mut p.a, &mut p.b);
                            }
                        }
                        lp.extend(ps);
                        for &p in self.samples.get(e).map(Vec::as_slice).unwrap_or_default() {
                            bbox.add(p);
                        }
                    }
                    out.pieces.push(lp);
                }
                Loop::Vertex(v) => {
                    let p = *self.m.vertices.get(*v).ok_or("a vertex not read")?;
                    out.points.push(p);
                    bbox.add(p);
                }
                Loop::Unread(n) => return Err(format!("a loop not read ({})", if n.is_empty() { "unknown" } else { n })),
            }
        }
        out.size = bbox.diagonal();
        out.centre = bbox.get().map_or([0.0; 3], |(lo, hi)| scale(add(lo, hi), 0.5));
        Ok(out)
    }

    /// The edge's vertices' distance from its curve, and its extent, into the body's.
    fn edge_into(&self, e: usize, gap: &mut f64, bbox: &mut Bbox) {
        let (Some(edge), Some(curve)) = (self.m.edges.get(e), self.curves.get(e)) else { return };
        for v in [edge.start, edge.end] {
            let Some(&p) = self.m.vertices.get(v) else { continue };
            bbox.add(p);
            if let Some((q, _)) = param(curve, p).and_then(|t| at(curve, t)) {
                *gap = gap.max(norm(sub(p, q)));
            }
        }
        if let Some(Ok(run)) = self.runs.get(e) {
            extent(curve, run, bbox);
        }
    }

    /// The largest distance of the face's edges' sampled points from its surface, with the edge (none for a vertex
    /// loop's vertex) and the point it is at; None for a surface that cannot be measured.
    #[allow(clippy::type_complexity, reason = "a distance and where it is")]
    fn gap(&self, f: &Face, lp: &Loops) -> Option<(f64, Option<(Option<usize>, V3)>)> {
        let mut worst = (0.0f64, None);
        let mut each = |d: &dyn Fn(V3) -> Option<f64>| -> Option<()> {
            for &(e, _) in &lp.uses {
                for &p in self.samples.get(e)? {
                    let g = d(p)?;
                    if g > worst.0 {
                        worst = (g, Some((Some(e), p)));
                    }
                }
            }
            for &p in &lp.points {
                let g = d(p)?;
                if g > worst.0 {
                    worst = (g, Some((None, p)));
                }
            }
            Some(())
        };
        match (&f.surface, f.surface.analytic()) {
            // a torus's points are r from its tube's centre circle, which meets each half-plane through the axis
            // twice (at ±R from it): the nearer counts, as on a spindle torus's inner part it is the far one
            (Surface::Torus { frame, major, minor }, _) => each(&|p| {
                let d = sub(p, frame.origin);
                let (z, rho) = (dot(d, frame.axis), norm(cross(d, frame.axis)));
                Some(((rho - major).hypot(z) - minor).abs().min(((rho + major).hypot(z) - minor).abs()))
            })?,
            (_, Some(s)) => each(&|p| Some(s.distance(p).abs()))?,
            (_, None) => {
                // each point found from the last one's place on the surface (neighbours along an edge), the grid
                // searched only where that lands farther than the placing tolerance (as `place` takes it: a file's
                // uncertainty may be below what its coordinates hold)
                let ps = Param::of(&f.surface)?;
                let last = std::cell::Cell::new(None);
                let near = self.tol.max(1e-3);
                each(&|p| {
                    let (u, v, d) = ps.invert(p, last.get(), near)?;
                    last.set(Some((u, v)));
                    Some(d)
                })?
            }
        }
        Some(worst)
    }

    /// The integral round the face's loops of `form(p, dp)` (each piece split where `cut` is crossed, see `split`).
    fn around(&self, pieces: &[Piece], form: &dyn Fn(V3, V3) -> Vals) -> Result<Vals, String> {
        let mut s = [0.0; K];
        for p in pieces {
            // a circle's or ellipse's points are rounded to its centre's size, not their own (a nearly straight
            // edge drawn as an arc of a great radius): so much more goes into the vector area
            let centre = match p.c {
                Curve::Circle { frame, .. } | Curve::Ellipse { frame, .. } => norm(frame.origin),
                _ => 0.0,
            };
            let v = self.g.integral(p.a, p.b, &|t| {
                at(p.c, t).map(|(q, d)| {
                    let mut v = form(q, d);
                    v[K - 1] += centre * norm(d);
                    v
                })
            })?;
            for k in 0..K {
                s[k] += v[k];
            }
        }
        Ok(s)
    }

    /// The face's area, its ∬ p·n dA and the points its box needs, by its surface's formula. σ is +1 where the face's
    /// normal is its surface's, −1 where it is turned; loops run with the face on their left seen from the face's
    /// normal, so seen from the surface's normal the face's region is on the left of σ times its loops.
    fn face(&self, f: &Face, lp: &Loops) -> Result<FaceSum, String> {
        let sg = if f.same_sense { 1.0 } else { -1.0 };
        let all: Vec<Piece> = lp.pieces.iter().flatten().copied().collect();
        let nothing = 1e-10 * lp.size * lp.size;
        let positive = |a: f64| if a >= -nothing { Ok(a.max(0.0)) } else { Err(format!("its loops run against its normal (area {a:.6e})")) };
        let va = |s: &Vals| [s[0], s[1], s[2]];
        match &f.surface {
            // Plane through o, normal n: (p − o)·n = 0, so ∬ p·n_f dA = o·VA; and VA = n_f A, so A = σ n·VA.
            Surface::Plane { frame } => {
                let o = frame.origin;
                let s = self.around(&all, &|p, d| half(lp.centre, p, d, 0.0, 0.0, 0.0))?;
                Ok(FaceSum { area: positive(sg * dot(frame.axis, va(&s)))?, flux: dot(o, va(&s)), inner: vec![] })
            }
            // Cylinder of radius r round the axis a through c. In its chart, u the angle round a (counter-clockwise
            // seen from a's tip) and z = (p − c)·a, the surface's normal S_u × S_z points away from the axis and
            // dA = r du dz. The 1-form ω = −r z du is smooth on the cylinder (du is: the cylinder never meets its
            // axis) and dω = r du ∧ dz is its area form, so by Stokes A = σ ∮ ω exactly: whether a loop goes round
            // the axis or not, with or without a seam (a seam run both ways adds nothing). In space,
            // du = (x dy − y dx)/(x² + y²) for x, y the components across the axis. About c, (p − c)·n = r:
            // ∬ p·n_f dA = c·VA + σ r A.
            Surface::Cylinder { frame, radius } => {
                let (a, e1, r) = (frame.axis, frame.ref_dir, *radius);
                // the axis's point level with the face, so that z stays small
                let c = add(frame.origin, scale(a, dot(sub(lp.centre, frame.origin), a)));
                let e2 = cross(a, e1);
                let s = self.around(&all, &|p, d| {
                    let (x, y, z) = coords(sub(p, c), e1, e2, a);
                    let (dx, dy, _) = coords(d, e1, e2, a);
                    let w = -r * z * (x * dy - y * dx) / (x * x + y * y);
                    // over ρ = r, the coordinates' rounding (that of p and c) grows by |p − c| / ρ
                    half_more(lp.centre, p, d, w, 0.0, 0.0, w.abs() * (norm(p) + norm(c)) / r)
                })?;
                let area = positive(sg * s[3])?;
                Ok(FaceSum { area, flux: dot(c, va(&s)) + sg * r * area, inner: vec![] })
            }
            // Cone with apex q, axis a, half angle α. STEP's cone S(u, v) = o + (R + v tan α)(cos u x + sin u y) + v a
            // has S_u × S_v ∝ (cos α) e_ρ − (sin α) a wherever R + v tan α > 0: the normal makes the same angle with
            // the axis everywhere, n·a = −sin α, so VA·a = −σ A sin α and A = −σ VA·a / sin α. Every generator
            // passes through q, so (p − q)·n = 0 and ∬ p·n_f dA = q·VA. Both hold on the nappe the cone's radius
            // grows on; a face reaching the other is refused. Its loops' turns round the axis, ∮ du / 2π, do not
            // cancel where the face holds the apex.
            Surface::Cone { frame, radius, half_angle } => {
                let alpha = *half_angle;
                if !(alpha > 0.0 && alpha < PI / 2.0) {
                    return Err(format!("a cone of half angle {alpha}"));
                }
                let a = frame.axis;
                let q = sub(frame.origin, scale(a, radius / alpha.tan()));
                let e1 = perp(a);
                let e2 = cross(a, e1);
                // an edge is placed only to the tolerance: one through the apex may pass that far below it
                let reach = -(self.tol + 1e-9 * lp.size.max(1.0));
                for &(e, _) in &lp.uses {
                    if self.samples.get(e).is_some_and(|s| s.iter().any(|&p| dot(sub(p, q), a) < reach)) {
                        return Err("it reaches the cone's other nappe".into());
                    }
                }
                let s = self.around(&all, &|p, d| half(lp.centre, p, d, 0.0, 0.0, 0.0))?;
                let area = positive(-sg * dot(va(&s), a) / alpha.sin())?;
                // the turns round the axis, for the box alone: a loop through the apex (where du has no limit, and
                // its integral does not settle) has the apex on the face
                let turns = self.around(&all, &|p, d| {
                    let (x, y, _) = coords(sub(p, q), e1, e2, a);
                    let (dx, dy, _) = coords(d, e1, e2, a);
                    let rho2 = x * x + y * y;
                    let du = if rho2 > 0.0 { (x * dy - y * dx) / rho2 } else { 0.0 };
                    // over ρ, the coordinates' rounding (that of p and the apex) grows by their size / ρ
                    let more = if rho2 > 0.0 { du.abs() * (norm(p) + norm(q)) / rho2.sqrt() } else { 0.0 };
                    half_more(lp.centre, p, d, du, 0.0, 0.0, more)
                });
                let inner = if turns.map_or(true, |t| t[3].abs() > PI) { vec![q] } else { vec![] };
                Ok(FaceSum { area, flux: dot(q, va(&s)), inner })
            }
            Surface::Sphere { frame, radius } => self.sphere(frame.origin, *radius, sg, lp, &all),
            Surface::Torus { frame, major, minor } => self.torus(frame.origin, frame.axis, frame.ref_dir, *major, *minor, sg, lp, &all),
            Surface::BSpline(_) | Surface::Revolution { .. } | Surface::Extrusion { .. } => match Param::of(&f.surface) {
                Some(ps) => self.numeric(&ps, sg, lp, &all),
                None => Err("a surface that cannot be evaluated".into()),
            },
            Surface::Unread(n) => Err(format!("a surface not read ({})", if n.is_empty() { "unknown" } else { n })),
        }
    }

    /// Sphere of radius r about c. Charted round a pole direction d (u the angle round d, φ the latitude, x, y, z
    /// the coordinates of p − c across and along d): x dy − y dx = r² cos²φ du, so
    ///   ω = r (x dy − y dx) / (r + z) = r² cos²φ / (1 + sin φ) du = r² (1 − sin φ) du,
    /// smooth everywhere but at the pole z = −r (at z = r it is r²(1 − sin φ) du ~ ½ r² ρ² du, smooth), and
    /// dω = r² cos φ du ∧ dφ is the area form (S_u × S_φ points outward). By Stokes on the face less a small disc
    /// round −r d: A = σ ∮ ω + (4πr² if the face holds −r d), the small circle there adding 2r²·2π. As 0 < A ≤ 4πr²,
    /// σ ∮ ω > 0 says the face does not hold that pole, ≤ 0 that it does. d is chosen with −r d farthest from the
    /// loops, so the integrand stays smooth on them. About c, (p − c)·n = r: ∬ p·n_f dA = c·VA + σ r A.
    /// A whole sphere (a vertex loop, or none) has ∮ ω = 0 and so A = 4πr².
    fn sphere(&self, c: V3, r: f64, sg: f64, lp: &Loops, all: &[Piece]) -> Result<FaceSum, String> {
        if !(r > 0.0) {
            return Err("a sphere of no radius".into());
        }
        let near = self.near_points(lp);
        let mut best = ([0.0, 0.0, 1.0], -1.0);
        for d in directions() {
            let pole = sub(c, scale(d, r));
            let clear = near.iter().map(|&p| norm(sub(p, pole))).fold(f64::INFINITY, f64::min);
            if clear > best.1 {
                best = (d, clear);
            }
        }
        let total = 4.0 * PI * r * r;
        let held = |d: V3| -> Result<(f64, Vals), String> {
            let e1 = perp(d);
            let e2 = cross(d, e1);
            let s = self.around(all, &|p, dp| {
                let (x, y, z) = coords(sub(p, c), e1, e2, d);
                let (dx, dy, _) = coords(dp, e1, e2, d);
                let w = r * (x * dy - y * dx) / (r + z);
                // over r + z, the coordinates' rounding (that of p and c) grows by their size / (r + z)
                half_more(lp.centre, p, dp, w, 0.0, 0.0, w.abs() * (norm(p) + norm(c)) / (r + z).abs().max(1e-300))
            })?;
            Ok((sg * s[3], s))
        };
        let (a, s) = held(best.0)?;
        let area = if a > 1e-12 * total { a } else { a + total };
        // the box: the sphere's extreme points the face holds (a point on a loop is on the face)
        let mut inner = Vec::new();
        for k in 0..3 {
            for sign in [1.0, -1.0] {
                let mut e = [0.0; 3];
                e[k] = sign;
                let q = add(c, scale(e, r));
                let clear = near.iter().map(|&p| norm(sub(p, q))).fold(f64::INFINITY, f64::min);
                // q as the chart's pole: the integral fails to settle only where q is all but on a loop (the
                // same loops settled with a pole far from them), and a point on a loop is on the face
                if clear < 1e-6 * r || held(scale(e, -1.0)).map_or(true, |h| h.0 <= 1e-12 * total) {
                    inner.push(q);
                }
            }
        }
        Ok(FaceSum { area, flux: dot(c, [s[0], s[1], s[2]]) + sg * r * area, inner })
    }

    /// Torus round the axis a through c, major radius R, minor r < R. Chart: u round a, v round the tube
    /// (S = c + (R + r cos v) e_ρ + r sin v a; S_u × S_v points out of the tube); dA = r (R + r cos v) du dv, and
    /// about c, (p − c)·n = R cos v + r. So the area's density is rR + r² cos v and that of ∬ (p − c)·n dA is
    /// (R cos v + r) r (R + r cos v) = (3/2) R r² + r (R² + r²) cos v + (R r²/2) cos 2v.
    ///
    /// The cos terms have primitives periodic in v: g(v) cos-part = d/dv of g, and −g(v) du is a smooth 1-form on the
    /// torus (du is: the torus never meets its axis) with d(−g du) = g′ du ∧ dv. The constant terms need ∬ du ∧ dv,
    /// whose primitive −v du is not single-valued: cut the torus along the parallel v = v0 and let
    /// w = (v − v0) mod 2π ∈ [0, 2π). On the face less the cut, d(−w du) = du ∧ dv, and the cut's two sides add
    /// 2π L, L the angle round a of the part of the parallel inside the face:
    ///   ∬_D du ∧ dv = ∮_∂D −w du + 2π L.
    /// L comes from where the loops cross the parallel: the face lies on the +u side of a loop crossing it downward
    /// (its left, seen from outside), so each downward crossing opens an arc inside the face that the next crossing
    /// round +u closes. With no crossing L is 0 or 2π: the face either misses the parallel or holds all of it. Either
    /// way A is fixed up to the whole torus's 4π²Rr, and 0 < A ≤ 4π²Rr settles it (∬ (p − c)·n dA moves by the
    /// whole torus's 6π²Rr² with it). v0 is chosen away from the loops' vertices and from where an edge turns in v,
    /// so every crossing is clean. ∬ p·n_f dA = c·VA + σ ∬ (p − c)·n dA.
    #[allow(clippy::too_many_arguments, reason = "the torus's frame and radii as they come")]
    fn torus(&self, c: V3, a: V3, e1: V3, rr: f64, r: f64, sg: f64, lp: &Loops, all: &[Piece]) -> Result<FaceSum, String> {
        if !(r > 0.0 && rr > -r) {
            return Err(format!("a torus of radii {rr} and {r}"));
        }
        if rr <= r {
            // its tube reaches the axis: measured in its own parameters, on the part the face lies on
            // a point of the inner part is r from the tube's centre circle on the axis's other side
            let e2 = cross(a, e1);
            // (on the axis, where both parts meet, a point says neither)
            let side = |p: V3| {
                let d = sub(p, c);
                let (rho, z) = (dot(d, e1).hypot(dot(d, e2)), dot(d, a));
                ((rho - rr).powi(2) + z * z - r * r).abs() - ((rho + rr).powi(2) + z * z - r * r).abs()
            };
            let near = self.near_points(lp);
            let clear = 1e-9 * (rr.abs() + r) * (rr.abs() + r);
            let lemon = near.iter().any(|&p| side(p) > clear) && !near.iter().any(|&p| side(p) < -clear);
            let ps = Param::Torus { c, a, e1, major: rr, minor: r, lemon };
            return self.numeric(&ps, sg, lp, all);
        }
        let e2 = cross(a, e1);
        let uv = |p: V3| {
            let (x, y, z) = coords(sub(p, c), e1, e2, a);
            (y.atan2(x), z.atan2(x.hypot(y) - rr))
        };
        let v0 = self.cut(lp, &|p| uv(p).1);
        let (pieces, crossings) = split(all, &|p| uv(p).1, v0);
        let s = self.around(&pieces, &|p, dp| {
            let (x, y, z) = coords(sub(p, c), e1, e2, a);
            let (dx, dy, _) = coords(dp, e1, e2, a);
            let rho2 = x * x + y * y;
            let du = (x * dy - y * dx) / rho2;
            let v = z.atan2(rho2.sqrt() - rr);
            let w = (v - v0).rem_euclid(TAU);
            let g_a = r * r * v.sin();
            let g_q = r * (rr * rr + r * r) * v.sin() + rr * r * r * (2.0 * v).sin() / 4.0;
            // v is known to the rounding of p and c over r: each term is rounded by its derivative in v that much
            // (on a torus whose tube is far larger than its distance from the axis, far past the term's own size)
            // (and du, over ρ, by their size / ρ)
            let dv = (norm(p) + norm(c)) / r;
            let slope = 1.0 + r * r * v.cos().abs() + (r * (rr * rr + r * r) * v.cos()).abs() + (rr * r * r * (2.0 * v).cos() / 2.0).abs();
            let by_rho = (w.abs() + g_a.abs() + g_q.abs()) * (norm(p) + norm(c)) / rho2.sqrt().max(1e-300);
            half_more(lp.centre, p, dp, -w * du, -g_a * du, -g_q * du, du.abs() * (dv * slope + by_rho))
        })?;
        let ups: Vec<(f64, f64)> = crossings.iter().map(|&(p, dir)| (uv(p).0, dir * sg)).collect();
        let l = inside(&ups)?;
        let cut = sg * s[3] + TAU * l;
        let (total_a, total_q) = (4.0 * PI * PI * rr * r, 6.0 * PI * PI * rr * r * r);
        let (mut area, mut q) = (r * rr * cut + sg * s[4], 1.5 * rr * r * r * cut + sg * s[5]);
        let k = (1e-12 - area / total_a).floor() + 1.0;
        area += k * total_a;
        q += k * total_q;
        // the box: where the torus is farthest along each axis, if the face holds it
        let mut inner = Vec::new();
        for k in 0..3 {
            let mut e = [0.0; 3];
            e[k] = 1.0;
            let along = dot(e, a);
            let across = sub(e, scale(a, along));
            for sign in [1.0, -1.0] {
                let q = if norm(across) > 1e-12 {
                    let out = scale(normalize(across), sign);
                    let (cv, sv) = (norm(across), sign * along);
                    add(c, add(scale(out, rr + r * cv), scale(a, r * sv)))
                } else {
                    add(c, add(scale(e1, rr), scale(a, r * sign * along.signum())))
                };
                if self.torus_holds(q, sg, all, area / total_a, &uv)? {
                    inner.push(q);
                }
            }
        }
        Ok(FaceSum { area, flux: dot(c, [s[0], s[1], s[2]]) + sg * q, inner })
    }

    /// Whether a torus face holds the point q (for the box): from q along its meridian (+v), the first loop crossed
    /// runs −u (seen from outside) if q is inside; failing a crossing there, along its parallel (+u), the first runs
    /// +v; failing both, the face holds q if it is most of the torus.
    fn torus_holds(&self, q: V3, sg: f64, all: &[Piece], share: f64, uv: &dyn Fn(V3) -> (f64, f64)) -> Result<bool, String> {
        let (uq, vq) = uv(q);
        for (first, level, along) in [(true, uq, vq), (false, vq, uq)] {
            let (_, xs) = split(all, &|p| if first { uv(p).0 } else { uv(p).1 }, level);
            let nearest = xs
                .iter()
                .map(|&(p, dir)| {
                    let w = if first { uv(p).1 } else { uv(p).0 };
                    ((w - along).rem_euclid(TAU), dir * sg)
                })
                .min_by(|x, y| x.0.total_cmp(&y.0));
            if let Some((_, dir)) = nearest {
                return Ok(if first { dir < 0.0 } else { dir > 0.0 });
            }
        }
        Ok(share > 0.5)
    }

    /// Points the loops pass through: their edges' samples and their vertex loops' vertices.
    fn near_points(&self, lp: &Loops) -> Vec<V3> {
        let mut out: Vec<V3> = lp.uses.iter().flat_map(|&(e, _)| self.samples.get(e).cloned().unwrap_or_default()).collect();
        out.extend(&lp.points);
        out
    }

    /// The level of `angle` to cut at: of 61 evenly spaced, the one farthest from the angle at the loops' vertices and
    /// wherever an edge turns back in it (a parallel turns everywhere).
    fn cut(&self, lp: &Loops, angle: &dyn Fn(V3) -> f64) -> f64 {
        let mut avoid = Vec::new();
        for &(e, _) in &lp.uses {
            let Some(s) = self.samples.get(e) else { continue };
            let vs: Vec<f64> = s.iter().map(|&p| angle(p)).collect();
            if let (Some(&f), Some(&l)) = (vs.first(), vs.last()) {
                avoid.push(f);
                avoid.push(l);
            }
            for w in vs.windows(3) {
                let (d0, d1) = (wrap(w[1] - w[0]), wrap(w[2] - w[1]));
                if d0 * d1 <= 0.0 || d0.abs() < 1e-9 {
                    avoid.push(w[1]);
                }
            }
        }
        let mut best = (0.0, -1.0);
        for k in 0..61 {
            let level = -PI + (k as f64 + 0.5) * TAU / 61.0;
            let clear = avoid.iter().map(|&v| wrap(v - level).abs()).fold(f64::INFINITY, f64::min);
            if clear > best.1 {
                best = (level, clear);
            }
        }
        best.0
    }
}

/// [½ (p − o) × dp, x, y, z, size]: the vector area's integrand (any fixed o: a loop closes, so it adds nothing),
/// three more, and the size of what went into them before they cancel (p's own size too: a curve's derivative is
/// rounded to its points' coordinates).
fn half(o: V3, p: V3, d: V3, x: f64, y: f64, z: f64) -> Vals {
    half_more(o, p, d, x, y, z, 0.0)
}

/// `half`, its size grown by `more` where the three are rounded past their own size.
fn half_more(o: V3, p: V3, d: V3, x: f64, y: f64, z: f64, more: f64) -> Vals {
    let r = sub(p, o);
    let h = scale(cross(r, d), 0.5);
    [h[0], h[1], h[2], x, y, z, (norm(r) + norm(p)) * norm(d) + x.abs() + y.abs() + z.abs() + more]
}

fn coords(d: V3, e1: V3, e2: V3, a: V3) -> (f64, f64, f64) {
    (dot(d, e1), dot(d, e2), dot(d, a))
}

/// An angle wrapped into (−π, π].
fn wrap(x: f64) -> f64 {
    let w = (x + PI).rem_euclid(TAU) - PI;
    if w <= -PI { w + TAU } else { w }
}

/// 26 directions: the axes, the faces' and the corners' diagonals.
fn directions() -> Vec<V3> {
    let mut out = Vec::new();
    for x in [-1.0, 0.0, 1.0] {
        for y in [-1.0, 0.0, 1.0] {
            for z in [-1.0, 0.0, 1.0] {
                if x != 0.0 || y != 0.0 || z != 0.0 {
                    out.push(normalize([x, y, z]));
                }
            }
        }
    }
    out
}

/// The pieces split wherever `angle` crosses `level` (modulo 2π), and those crossings: the point and +1 where the
/// angle grows through it, −1 where it falls. Each piece is sampled; a sign change of the wrapped difference that is
/// no jump across ±π is narrowed by bisection to the parameter's rounding.
fn split<'a>(pieces: &[Piece<'a>], angle: &dyn Fn(V3) -> f64, level: f64) -> (Vec<Piece<'a>>, Vec<(V3, f64)>) {
    let mut out = Vec::new();
    let mut crossings = Vec::new();
    let phi = |c: &Curve, t: f64| at(c, t).map(|(p, _)| wrap(angle(p) - level));
    for p in pieces {
        let mut a = p.a;
        let n = 64;
        let mut prev = (p.a, phi(p.c, p.a));
        for i in 1..=n {
            let t = p.a + (p.b - p.a) * i as f64 / n as f64;
            let cur = (t, phi(p.c, t));
            if let (Some(f0), Some(f1)) = (prev.1, cur.1)
                && (f0 < 0.0) != (f1 < 0.0)
                && (f1 - f0).abs() < PI
            {
                let (mut lo, mut hi) = (prev.0, cur.0);
                for _ in 0..200 {
                    let mid = 0.5 * (lo + hi);
                    if mid == lo || mid == hi {
                        break;
                    }
                    match phi(p.c, mid) {
                        Some(fm) if (fm < 0.0) == (f0 < 0.0) => lo = mid,
                        _ => hi = mid,
                    }
                }
                let t = 0.5 * (lo + hi);
                if let Some((q, _)) = at(p.c, t) {
                    crossings.push((q, if f1 > f0 { 1.0 } else { -1.0 }));
                }
                out.push(Piece { c: p.c, a, b: t });
                a = t;
            }
            prev = cur;
        }
        out.push(Piece { c: p.c, a, b: p.b });
    }
    (out, crossings)
}

/// The angle round a circle inside a face, from where its loops cross the circle: (angle, +1 crossing upward, −1
/// downward, seen from the surface's normal). The face is on the +angle side of a downward crossing; the arcs from
/// each downward crossing to the next crossing round are inside.
fn inside(crossings: &[(f64, f64)]) -> Result<f64, String> {
    if crossings.len() % 2 == 1 {
        return Err("its loops cross a parallel an odd number of times".into());
    }
    let mut xs: Vec<(f64, f64)> = crossings.iter().map(|&(u, d)| (u.rem_euclid(TAU), d)).collect();
    xs.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut l = 0.0;
    for i in 0..xs.len() {
        let next = xs[(i + 1) % xs.len()];
        if xs[i].1 == next.1 {
            return Err("its loops' crossings of a parallel do not alternate".into());
        }
        if xs[i].1 < 0.0 {
            l += (next.0 - xs[i].0).rem_euclid(TAU);
        }
    }
    Ok(l)
}

/// Gauss–Legendre nodes and weights on [−1, 1].
struct Gauss {
    x: [f64; NODES],
    w: [f64; NODES],
    /// Panels taken since the face began (`start`).
    spent: std::cell::Cell<usize>,
}

impl Gauss {
    fn new() -> Gauss {
        let (mut x, mut w) = ([0.0; NODES], [0.0; NODES]);
        let n = NODES;
        for i in 0..n / 2 {
            let mut z = (PI * (i as f64 + 0.75) / (n as f64 + 0.5)).cos();
            let mut dp = 1.0;
            for _ in 0..100 {
                let (mut p1, mut p2) = (1.0, 0.0);
                for j in 0..n {
                    let p3 = p2;
                    p2 = p1;
                    p1 = ((2 * j + 1) as f64 * z * p2 - j as f64 * p3) / (j + 1) as f64;
                }
                dp = n as f64 * (z * p1 - p2) / (z * z - 1.0);
                let step = p1 / dp;
                z -= step;
                if step.abs() < 1e-16 {
                    break;
                }
            }
            x[i] = -z;
            x[n - 1 - i] = z;
            w[i] = 2.0 / ((1.0 - z * z) * dp * dp);
            w[n - 1 - i] = w[i];
        }
        Gauss { x, w, spent: std::cell::Cell::new(0) }
    }

    /// A face begins: its integrals' panels counted from nothing.
    fn start(&self) {
        self.spent.set(0);
    }

    /// The rule on [a, b]: the integral and the integral of the integrand's size, component by component.
    fn rule(&self, a: f64, b: f64, f: &dyn Fn(f64) -> Option<Vals>) -> Option<(Vals, Vals)> {
        let (h, m) = (0.5 * (b - a), 0.5 * (a + b));
        let (mut s, mut z) = ([0.0; K], [0.0; K]);
        for i in 0..NODES {
            let v = f(m + h * self.x[i])?;
            for k in 0..K {
                if !v[k].is_finite() {
                    return None;
                }
                s[k] += self.w[i] * v[k];
                z[k] += self.w[i] * v[k].abs();
            }
        }
        for k in 0..K {
            s[k] *= h;
            z[k] *= h.abs();
        }
        Some((s, z))
    }

    /// ∫_a^b f, halving each panel until its two halves agree with it to REL of each value's size, or to rounding of
    /// the size of what went into it (the last value).
    fn integral(&self, a: f64, b: f64, f: &dyn Fn(f64) -> Option<Vals>) -> Result<Vals, String> {
        let bad = || "a curve that cannot be evaluated along an edge".to_string();
        let mut total = [0.0; K];
        if a == b {
            return Ok(total);
        }
        let first = self.rule(a, b, f).ok_or_else(bad)?;
        let mut stack = vec![(a, b, first.0, 0u32)];
        let mut panels = 0;
        while let Some((a, b, s, depth)) = stack.pop() {
            let m = 0.5 * (a + b);
            let l = self.rule(a, m, f).ok_or_else(bad)?;
            let r = self.rule(m, b, f).ok_or_else(bad)?;
            panels += 2;
            self.spent.set(self.spent.get() + 2);
            if self.spent.get() > FACE_PANELS_MAX {
                return Err(format!("its integrals need more than {FACE_PANELS_MAX} panels"));
            }
            let size = l.1[K - 1] + r.1[K - 1];
            let agree = (0..K - 1).all(|k| (l.0[k] + r.0[k] - s[k]).abs() <= REL * (l.1[k] + r.1[k]) + 1e-14 * size);
            if agree {
                for k in 0..K {
                    total[k] += l.0[k] + r.0[k];
                }
            } else if depth >= DEPTH_MAX || panels >= PANELS_MAX || m == a || m == b {
                return Err("an integral along an edge that does not settle".into());
            } else {
                stack.push((a, m, l.0, depth + 1));
                stack.push((m, b, r.0, depth + 1));
            }
        }
        Ok(total)
    }
}

/// A box.
#[derive(Default)]
struct Bbox(Option<(V3, V3)>);

impl Bbox {
    fn add(&mut self, p: V3) {
        if !p.iter().all(|x| x.is_finite()) {
            return;
        }
        let (lo, hi) = self.0.get_or_insert((p, p));
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    fn get(&self) -> Option<(V3, V3)> {
        self.0
    }
    fn diagonal(&self) -> f64 {
        self.0.map_or(0.0, |(lo, hi)| norm(sub(hi, lo)))
    }
}

// ---- curves ----

/// The curve's point and derivative at `t`; None where it cannot be evaluated.
fn at(c: &Curve, t: f64) -> Option<(V3, V3)> {
    match c {
        Curve::Line { origin, dir } => Some((add(*origin, scale(*dir, t)), *dir)),
        Curve::Circle { frame, radius } => {
            let (x, y) = (frame.ref_dir, cross(frame.axis, frame.ref_dir));
            let (s, co) = t.sin_cos();
            Some((add(frame.origin, scale(add(scale(x, co), scale(y, s)), *radius)), scale(sub(scale(y, co), scale(x, s)), *radius)))
        }
        Curve::Ellipse { frame, semi_axis_1: a, semi_axis_2: b } => {
            let (x, y) = (frame.ref_dir, cross(frame.axis, frame.ref_dir));
            let (s, co) = t.sin_cos();
            Some((add(frame.origin, add(scale(x, a * co), scale(y, b * s))), sub(scale(y, b * co), scale(x, a * s))))
        }
        Curve::BSpline(b) => bspline_at(b, t),
        Curve::Polyline(ps) => {
            if ps.len() < 2 || !t.is_finite() {
                return None;
            }
            let i = t.floor().clamp(0.0, (ps.len() - 2) as f64);
            let k = i as usize;
            let (a, b) = (*ps.get(k)?, *ps.get(k + 1)?);
            Some((add(a, scale(sub(b, a), t - i)), sub(b, a)))
        }
        Curve::Unread(_) => None,
    }
}

/// The curve's parameter range, where it is bounded.
fn domain(c: &Curve) -> Option<(f64, f64)> {
    match c {
        Curve::Circle { .. } | Curve::Ellipse { .. } => Some((0.0, TAU)),
        Curve::BSpline(b) => {
            let (p, n) = (b.degree, b.control.len());
            let (t0, t1) = (*b.knots.get(p)?, *b.knots.get(n)?);
            (t1 > t0).then_some((t0, t1))
        }
        Curve::Polyline(ps) => (ps.len() >= 2).then(|| (0.0, (ps.len() - 1) as f64)),
        Curve::Line { .. } | Curve::Unread(_) => None,
    }
}

/// Whether the curve ends where it starts.
fn closed(c: &Curve) -> bool {
    match c {
        Curve::Circle { .. } | Curve::Ellipse { .. } => true,
        Curve::BSpline(b) => {
            let size = b.control.iter().fold(Bbox::default(), |mut x, &p| {
                x.add(p);
                x
            });
            match (domain(c).and_then(|(t0, _)| at(c, t0)), domain(c).and_then(|(_, t1)| at(c, t1))) {
                (Some((p, _)), Some((q, _))) => norm(sub(p, q)) <= 1e-9 * (1.0 + size.diagonal()),
                _ => false,
            }
        }
        Curve::Polyline(ps) => ps.len() > 2 && ps.first() == ps.last(),
        Curve::Line { .. } | Curve::Unread(_) => false,
    }
}

/// The parameter of the curve's point nearest p.
fn param(c: &Curve, p: V3) -> Option<f64> {
    match c {
        Curve::Line { origin, dir } => Some(dot(sub(p, *origin), *dir)),
        Curve::Circle { frame, .. } => {
            let d = sub(p, frame.origin);
            Some(dot(d, cross(frame.axis, frame.ref_dir)).atan2(dot(d, frame.ref_dir)))
        }
        Curve::Ellipse { frame, semi_axis_1: a, semi_axis_2: b } => {
            if !(*a > 0.0 && *b > 0.0) {
                return None;
            }
            let d = sub(p, frame.origin);
            Some((dot(d, cross(frame.axis, frame.ref_dir)) / b).atan2(dot(d, frame.ref_dir) / a))
        }
        Curve::BSpline(b) => {
            let (t0, t1) = domain(c)?;
            let mut ts = Vec::new();
            let mut knots = b.knots.get(b.degree..=b.control.len())?.to_vec();
            knots.dedup();
            for w in knots.windows(2) {
                for i in 0..8 {
                    ts.push(w[0] + (w[1] - w[0]) * i as f64 / 8.0);
                }
            }
            ts.push(t1);
            nearest(c, p, &ts, t0, t1)
        }
        Curve::Polyline(ps) => {
            let mut best = (f64::INFINITY, 0.0);
            for (i, w) in ps.windows(2).enumerate() {
                let d = sub(w[1], w[0]);
                let l2 = dot(d, d);
                let f = if l2 > 0.0 { (dot(sub(p, w[0]), d) / l2).clamp(0.0, 1.0) } else { 0.0 };
                let q = add(w[0], scale(d, f));
                let dist = norm(sub(p, q));
                if dist < best.0 {
                    best = (dist, i as f64 + f);
                }
            }
            best.0.is_finite().then_some(best.1)
        }
        Curve::Unread(_) => None,
    }
}

/// The parameter in [t0, t1] nearest p: the best of the samples `ts`, narrowed by golden section between its
/// neighbours, then polished by Newton's steps on (C − p)·C′.
fn nearest(c: &Curve, p: V3, ts: &[f64], t0: f64, t1: f64) -> Option<f64> {
    let dist = |t: f64| at(c, t).map_or(f64::INFINITY, |(q, _)| norm(sub(q, p)));
    let (mut i, mut best) = (0, f64::INFINITY);
    for (k, &t) in ts.iter().enumerate() {
        let d = dist(t);
        if d < best {
            (i, best) = (k, d);
        }
    }
    if !best.is_finite() {
        return None;
    }
    let (mut lo, mut hi) = (ts[i.saturating_sub(1)], ts[(i + 1).min(ts.len() - 1)]);
    let g = 0.5 * (5f64.sqrt() - 1.0);
    for _ in 0..80 {
        let (x1, x2) = (hi - g * (hi - lo), lo + g * (hi - lo));
        if dist(x1) < dist(x2) {
            hi = x2;
        } else {
            lo = x1;
        }
    }
    let mut t = 0.5 * (lo + hi);
    for _ in 0..4 {
        let (q, d) = at(c, t)?;
        let dd = dot(d, d);
        if !(dd > 0.0) {
            break;
        }
        let next = (t - dot(sub(q, p), d) / dd).clamp(t0, t1);
        if dist(next) <= dist(t) {
            t = next;
        }
    }
    Some(t)
}

/// The edge's curve, a line's origin moved to where its start vertex falls on it.
fn anchored(m: &Model, e: &Edge) -> Curve {
    match (&e.curve, m.vertices.get(e.start)) {
        (Curve::Line { origin, dir }, Some(&p)) => Curve::Line { origin: add(*origin, scale(*dir, dot(sub(p, *origin), *dir))), dir: *dir },
        (c, _) => c.clone(),
    }
}

/// The edge's run along its curve: from its start vertex's parameter to its end's, the curve's way (or against it),
/// in pieces where a closed curve is run across its own start. A closed edge (from a vertex round to it) runs the
/// whole curve.
fn run(m: &Model, e: &Edge, c: &Curve) -> Result<Vec<(f64, f64)>, String> {
    if let Curve::Unread(_) = c {
        return Err(format!("an edge on a {} (not read)", c.type_name()));
    }
    let (ps, pe) = (*m.vertices.get(e.start).ok_or("a vertex not read")?, *m.vertices.get(e.end).ok_or("a vertex not read")?);
    let bad = || format!("an edge whose vertices cannot be placed on its {}", c.type_name());
    let (ts, te) = (param(c, ps).ok_or_else(bad)?, param(c, pe).ok_or_else(bad)?);
    let same = e.start == e.end || norm(sub(ps, pe)) <= 1e-12 * (1.0 + norm(ps).max(norm(pe)));
    let fwd = e.same_sense;
    let spans = match c {
        Curve::Line { .. } => vec![(ts, te)],
        Curve::Circle { .. } | Curve::Ellipse { .. } => vec![if same {
            (ts, if fwd { ts + TAU } else { ts - TAU })
        } else if fwd {
            (ts, ts + (te - ts).rem_euclid(TAU))
        } else {
            (ts, ts - (ts - te).rem_euclid(TAU))
        }],
        _ => {
            let (t0, t1) = domain(c).ok_or_else(bad)?;
            let round = closed(c);
            if same && round {
                if fwd { vec![(ts, t1), (t0, ts)] } else { vec![(ts, t0), (t1, ts)] }
            } else if same {
                if fwd { vec![(t0, t1)] } else { vec![(t1, t0)] }
            } else if (te >= ts) == fwd || !round {
                vec![(ts, te)]
            } else if fwd {
                vec![(ts, t1), (t0, te)]
            } else {
                vec![(ts, t0), (t1, te)]
            }
        }
    };
    Ok(spans.into_iter().filter(|(a, b)| a != b).collect())
}

/// Where the curve is not smooth strictly between a and b (a B-spline's inner knots, a polyline's corners), in the
/// order run from a to b.
fn breaks(c: &Curve, a: f64, b: f64) -> Vec<f64> {
    let (lo, hi) = (a.min(b), a.max(b));
    let mut v: Vec<f64> = match c {
        Curve::BSpline(s) => s.knots.get(s.degree + 1..s.control.len()).map(<[f64]>::to_vec).unwrap_or_default(),
        Curve::Polyline(p) => (1..p.len().saturating_sub(1)).map(|i| i as f64).collect(),
        _ => Vec::new(),
    };
    v.retain(|&t| t > lo && t < hi);
    v.dedup();
    if b < a {
        v.reverse();
    }
    v
}

/// Points along the edge's run (and at the run's ends).
fn sample(c: &Curve, run: &[(f64, f64)]) -> Vec<V3> {
    let mut out = Vec::new();
    for &(a, b) in run {
        let mut ts = vec![a];
        ts.extend(breaks(c, a, b));
        ts.push(b);
        for w in ts.windows(2) {
            for i in 0..SAMPLES {
                if let Some((p, _)) = at(c, w[0] + (w[1] - w[0]) * i as f64 / SAMPLES as f64) {
                    out.push(p);
                }
            }
        }
        if let Some((p, _)) = at(c, b) {
            out.push(p);
        }
    }
    out
}

/// The edge's extent into the box: its ends, a circle's extremes along each axis where its run reaches them, and
/// for other curves the extremes of its samples narrowed by golden section.
fn extent(c: &Curve, run: &[(f64, f64)], bbox: &mut Bbox) {
    for &(a, b) in run {
        for t in [a, b] {
            if let Some((p, _)) = at(c, t) {
                bbox.add(p);
            }
        }
        match c {
            Curve::Line { .. } => {}
            Curve::Circle { frame, .. } => {
                let (x, y) = (frame.ref_dir, cross(frame.axis, frame.ref_dir));
                let (lo, hi) = (a.min(b), a.max(b));
                for k in 0..3 {
                    let phi = y[k].atan2(x[k]);
                    for base in [phi, phi + PI] {
                        let t = base + TAU * ((lo - base) / TAU).ceil();
                        if t <= hi
                            && let Some((p, _)) = at(c, t)
                        {
                            bbox.add(p);
                        }
                    }
                }
            }
            _ => {
                let mut ts = vec![a];
                ts.extend(breaks(c, a, b));
                ts.push(b);
                for w in ts.windows(2) {
                    let n = SAMPLES;
                    let tt: Vec<f64> = (0..=n).map(|i| w[0] + (w[1] - w[0]) * i as f64 / n as f64).collect();
                    let pts: Vec<Option<V3>> = tt.iter().map(|&t| at(c, t).map(|x| x.0)).collect();
                    for k in 0..3 {
                        for sign in [1.0, -1.0] {
                            let f = |t: f64| at(c, t).map_or(f64::NEG_INFINITY, |(p, _)| sign * p[k]);
                            let Some(i) = (0..=n).filter(|&i| pts[i].is_some()).max_by(|&i, &j| f(tt[i]).total_cmp(&f(tt[j]))) else { continue };
                            let (mut lo, mut hi) = (tt[i.saturating_sub(1)], tt[(i + 1).min(n)]);
                            let g = 0.5 * (5f64.sqrt() - 1.0);
                            for _ in 0..60 {
                                let (x1, x2) = (hi - g * (hi - lo), lo + g * (hi - lo));
                                if f(x1) > f(x2) {
                                    hi = x2;
                                } else {
                                    lo = x1;
                                }
                            }
                            if let Some((p, _)) = at(c, 0.5 * (lo + hi)) {
                                bbox.add(p);
                            }
                        }
                    }
                }
            }
        }
    }
}

// ---- B-splines ----

/// The span i (degree p, n control points) with knots[i] ≤ t < knots[i + 1], the last non-empty one at the end.
fn span(k: &[f64], p: usize, n: usize, t: f64) -> usize {
    let (mut lo, mut hi) = (p, n - 1);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if k[mid] <= t {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    while lo > p && k[lo] >= k[lo + 1] {
        lo -= 1;
    }
    lo
}

/// The non-zero basis functions of degree p at t in span i, N_{i−p..=i} (de Boor–Cox, as The NURBS Book's A2.2).
fn basis(k: &[f64], i: usize, t: f64, p: usize) -> [f64; BASIS] {
    let (mut n, mut left, mut right) = ([0.0; BASIS], [0.0; BASIS], [0.0; BASIS]);
    n[0] = 1.0;
    for j in 1..=p {
        left[j] = t - k[i + 1 - j];
        right[j] = k[i + j] - t;
        let mut saved = 0.0;
        for r in 0..j {
            let den = right[r + 1] + left[j - r];
            let temp = if den != 0.0 { n[r] / den } else { 0.0 };
            n[r] = saved + right[r + 1] * temp;
            saved = left[j - r] * temp;
        }
        n[j] = saved;
    }
    n
}

/// The basis functions and their derivatives: N′_{j,p} = p (N_{j,p−1} / (u_{j+p} − u_j) − N_{j+1,p−1} / (u_{j+p+1} − u_{j+1})).
fn basis_d(k: &[f64], i: usize, t: f64, p: usize) -> ([f64; BASIS], [f64; BASIS]) {
    let n = basis(k, i, t, p);
    let mut d = [0.0; BASIS];
    if p == 0 {
        return (n, d);
    }
    let low = basis(k, i, t, p - 1);
    for kk in 0..=p {
        let j = i - p + kk;
        let mut v = 0.0;
        if kk >= 1 {
            let den = k[j + p] - k[j];
            if den != 0.0 {
                v += low[kk - 1] / den;
            }
        }
        if kk < p {
            let den = k[j + p + 1] - k[j + 1];
            if den != 0.0 {
                v -= low[kk] / den;
            }
        }
        d[kk] = p as f64 * v;
    }
    (n, d)
}

/// Whether a B-spline's degree, knots and points fit together (so that indexing them cannot fail).
fn fits(p: usize, n: usize, knots: &[f64]) -> bool {
    p + 1 < BASIS && n > p && knots.len() == n + p + 1 && knots[n] > knots[p]
}

fn bspline_at(b: &BSplineCurve, t: f64) -> Option<(V3, V3)> {
    let (p, n, k) = (b.degree, b.control.len(), &b.knots);
    if !fits(p, n, k) || !t.is_finite() {
        return None;
    }
    let t = t.clamp(k[p], k[n]);
    let i = span(k, p, n, t);
    let (nb, db) = basis_d(k, i, t, p);
    // relative to the span's first point: the derivative's terms are large (N′ ~ 1/knot spacing) and cancel, so
    // they are kept to the span's size rather than the coordinates' (the basis sums to 1, its derivative to 0)
    let base = *b.control.get(i - p)?;
    let (mut a, mut ad, mut w, mut wd) = ([0.0; 3], [0.0; 3], 0.0, 0.0);
    for j in 0..=p {
        let idx = i - p + j;
        let wt = match &b.weights {
            Some(ws) => *ws.get(idx)?,
            None => 1.0,
        };
        let c = sub(*b.control.get(idx)?, base);
        a = add(a, scale(c, nb[j] * wt));
        ad = add(ad, scale(c, db[j] * wt));
        w += nb[j] * wt;
        wd += db[j] * wt;
    }
    if !(w > 0.0) {
        return None;
    }
    let pt = scale(a, 1.0 / w);
    Some((add(base, pt), scale(sub(ad, scale(pt, wd)), 1.0 / w)))
}

/// A B-spline surface's point and its derivatives along u and v.
fn bspline_surface_at(s: &BSplineSurface, u: f64, v: f64) -> Option<(V3, V3, V3)> {
    let (p, q) = (s.u_degree, s.v_degree);
    let (n, m) = (s.control.len(), s.control.first()?.len());
    if !fits(p, n, &s.u_knots) || !fits(q, m, &s.v_knots) || !u.is_finite() || !v.is_finite() {
        return None;
    }
    let u = u.clamp(s.u_knots[p], s.u_knots[n]);
    let v = v.clamp(s.v_knots[q], s.v_knots[m]);
    let (i, j) = (span(&s.u_knots, p, n, u), span(&s.v_knots, q, m, v));
    let (nu, du) = basis_d(&s.u_knots, i, u, p);
    let (nv, dv) = basis_d(&s.v_knots, j, v, q);
    let base = *s.control.get(i - p)?.get(j - q)?;
    let (mut a, mut au, mut av) = ([0.0; 3], [0.0; 3], [0.0; 3]);
    let (mut w, mut wu, mut wv) = (0.0, 0.0, 0.0);
    for x in 0..=p {
        let row = s.control.get(i - p + x)?;
        for y in 0..=q {
            let c = sub(*row.get(j - q + y)?, base);
            let wt = match &s.weights {
                Some(ws) => *ws.get(i - p + x)?.get(j - q + y)?,
                None => 1.0,
            };
            let (b, bu, bv) = (nu[x] * nv[y] * wt, du[x] * nv[y] * wt, nu[x] * dv[y] * wt);
            a = add(a, scale(c, b));
            au = add(au, scale(c, bu));
            av = add(av, scale(c, bv));
            w += b;
            wu += bu;
            wv += bv;
        }
    }
    if !(w > 0.0) {
        return None;
    }
    let pt = scale(a, 1.0 / w);
    Some((add(base, pt), scale(sub(au, scale(pt, wu)), 1.0 / w), scale(sub(av, scale(pt, wv)), 1.0 / w)))
}

// ---- surfaces measured in their own parameters ----

/// A surface given by its parameters (B-spline, revolution, extrusion): S(u, v), its normal S_u × S_v.
enum Param<'a> {
    BSpline(&'a BSplineSurface),
    /// ISO 10303-42: S(u, v) = c + R_u (C(v) − c), u the angle round the axis.
    Revolution {
        profile: &'a Curve,
        c: V3,
        a: V3,
    },
    /// S(u, v) = C(u) + v V.
    Extrusion {
        profile: &'a Curve,
        along: V3,
    },
    /// A torus whose tube reaches its axis (major radius ≤ minor): S = c + (R + r cos v) e_ρ(u) + r sin v a, on the
    /// part where R + r cos v ≥ 0 (the outer "apple", v within ±v_m, cos v_m = −R/r) or ≤ 0 (the inner "lemon").
    Torus {
        c: V3,
        a: V3,
        e1: V3,
        major: f64,
        minor: f64,
        lemon: bool,
    },
}

impl<'a> Param<'a> {
    fn of(s: &'a Surface) -> Option<Param<'a>> {
        match s {
            Surface::BSpline(b) => Some(Param::BSpline(b)),
            Surface::Revolution { profile, origin, axis } => Some(Param::Revolution { profile, c: *origin, a: *axis }),
            Surface::Extrusion { profile, along } => Some(Param::Extrusion { profile, along: *along }),
            _ => None,
        }
    }

    fn at(&self, u: f64, v: f64) -> Option<(V3, V3, V3)> {
        match self {
            Param::BSpline(s) => bspline_surface_at(s, u, v),
            Param::Revolution { profile, c, a } => {
                let (q, dq) = at(profile, v)?;
                let r = |x: V3| rotate(x, *a, u);
                let p = add(*c, r(sub(q, *c)));
                Some((p, cross(*a, sub(p, *c)), r(dq)))
            }
            Param::Extrusion { profile, along } => {
                let (q, dq) = at(profile, u)?;
                Some((add(q, scale(*along, v)), dq, *along))
            }
            Param::Torus { c, a, e1, major, minor, .. } => {
                let e2 = cross(*a, *e1);
                let ((su, cu), (sv, cv)) = (u.sin_cos(), v.sin_cos());
                let rho = add(scale(*e1, cu), scale(e2, su));
                let along = add(scale(*e1, -su), scale(e2, cu));
                let w = major + minor * cv;
                Some((add(*c, add(scale(rho, w), scale(*a, minor * sv))), scale(along, w), add(scale(rho, -minor * sv), scale(*a, minor * cv))))
            }
        }
    }

    /// −1 where the surface's normal is against S_u × S_v (a torus's inner part, whose normal still points away from
    /// the tube's centre).
    fn sign(&self) -> f64 {
        match self {
            Param::Torus { lemon: true, .. } => -1.0,
            _ => 1.0,
        }
    }

    /// The parameter ranges (None for a direction without bounds).
    fn domain(&self) -> [Option<(f64, f64)>; 2] {
        match self {
            Param::BSpline(s) => {
                let n = s.control.len();
                let m = s.control.first().map_or(0, Vec::len);
                let d = |k: &[f64], p: usize, n: usize| fits(p, n, k).then(|| (k[p], k[n]));
                [d(&s.u_knots, s.u_degree, n), d(&s.v_knots, s.v_degree, m)]
            }
            Param::Revolution { profile, .. } => [Some((0.0, TAU)), domain(profile)],
            Param::Extrusion { profile, .. } => [domain(profile), None],
            Param::Torus { major, minor, lemon, .. } => {
                let vm = (-major / minor).clamp(-1.0, 1.0).acos();
                [Some((0.0, TAU)), Some(if *lemon { (vm, TAU - vm) } else { (-vm, vm) })]
            }
        }
    }

    /// The (u, v) Gauss–Newton on |S − p|² comes to from (u, v), each step halved until it brings S nearer, and S's
    /// distance from p there; `round`: the directions the surface closes in, whose ends the steps may cross.
    fn descend(&self, p: V3, u: f64, v: f64, round: [bool; 2]) -> Option<(f64, f64, f64)> {
        let dom = self.domain();
        let dist = |u: f64, v: f64| self.at(u, v).map_or(f64::INFINITY, |(s, _, _)| norm(sub(p, s)));
        // kept in the ranges: across the seam where a direction closes (`round`), else at its end
        let keep = |u: f64, v: f64| {
            let k = |x: f64, k: usize| match dom[k] {
                Some((lo, hi)) if round[k] && hi > lo => lo + (x - lo).rem_euclid(hi - lo),
                Some((lo, hi)) => x.clamp(lo, hi),
                None => x,
            };
            (k(u, 0), k(v, 1))
        };
        let (mut u, mut v) = keep(u, v);
        let mut d = dist(u, v);
        for _ in 0..60 {
            let (s, su, sv) = self.at(u, v)?;
            let r = sub(p, s);
            let (a, b, c) = (dot(su, su), dot(su, sv), dot(sv, sv));
            let (x, y) = (dot(su, r), dot(sv, r));
            let det = a * c - b * b;
            // where the surface collapses (one derivative nothing) a step along the other alone
            let (du, dv) = if det.abs() > 1e-12 * a * c && det.abs() > 0.0 {
                ((c * x - b * y) / det, (a * y - b * x) / det)
            } else if a >= c && a > 0.0 {
                (x / a, 0.0)
            } else if c > 0.0 {
                (0.0, y / c)
            } else {
                break;
            };
            let mut f = 1.0;
            let mut moved = false;
            for _ in 0..30 {
                let (nu, nv) = keep(u + f * du, v + f * dv);
                let nd = dist(nu, nv);
                if nd < d {
                    (u, v, d) = (nu, nv, nd);
                    moved = true;
                    break;
                }
                f *= 0.5;
            }
            if !moved || d == 0.0 {
                break;
            }
        }
        Some((u, v, d))
    }

    /// The (u, v) of the surface's point nearest p and its distance: from the hint if Newton's steps from it reach
    /// within tol; else the nearest found from the hint and from the four best distinct points of a grid over the
    /// parameters (four to each span between knots, a profile's spans for a swept surface, an unbounded direction
    /// placed by projection).
    fn invert(&self, p: V3, hint: Option<(f64, f64)>, tol: f64) -> Option<(f64, f64, f64)> {
        let dom = self.domain();
        let dist = |u: f64, v: f64| self.at(u, v).map_or(f64::INFINITY, |(s, _, _)| norm(sub(p, s)));
        let newton = |u: f64, v: f64, round: [bool; 2]| self.descend(p, u, v, round);
        let hinted = hint.and_then(|(u, v)| newton(u, v, [false; 2]));
        if let Some(x) = hinted
            && x.2 <= tol
        {
            return Some(x);
        }
        let mut starts: Vec<(f64, f64, f64)> = Vec::new();
        let mut consider = |u: f64, v: f64| {
            let d = dist(u, v);
            if d.is_finite() {
                starts.push((u, v, d));
            }
        };
        match self {
            Param::Revolution { profile, c, a } => {
                for k in 0..=48 {
                    let u = TAU * k as f64 / 48.0;
                    if let Some(v) = param(profile, add(*c, rotate(sub(p, *c), *a, -u))) {
                        consider(u, v);
                    }
                }
            }
            Param::Extrusion { profile, along } => {
                let l2 = dot(*along, *along);
                for u in spread(profile_spans(profile)) {
                    if let Some((q, _)) = at(profile, u) {
                        consider(u, if l2 > 0.0 { dot(sub(p, q), *along) / l2 } else { 0.0 });
                    }
                }
            }
            Param::Torus { .. } => {
                if let [Some((u0, u1)), Some((v0, v1))] = dom {
                    for a in 0..=48 {
                        for b in 0..=16 {
                            consider(u0 + (u1 - u0) * a as f64 / 48.0, v0 + (v1 - v0) * b as f64 / 16.0);
                        }
                    }
                }
            }
            Param::BSpline(s) => {
                let us = spread(spans(&s.u_knots, s.u_degree, s.control.len()));
                let vs = spread(spans(&s.v_knots, s.v_degree, s.control.first().map_or(0, Vec::len)));
                for &u in &us {
                    for &v in &vs {
                        consider(u, v);
                    }
                }
            }
        }
        // the best few starts at distinct points (where the surface collapses to a point, many grid points are one)
        starts.sort_by(|a, b| a.2.total_cmp(&b.2));
        let mut picked: Vec<(f64, f64, V3)> = Vec::new();
        for &(u, v, _) in &starts {
            let Some((q, _, _)) = self.at(u, v) else { continue };
            if picked.iter().all(|&(_, _, o)| norm(sub(o, q)) > 1e-9 * (1.0 + norm(q))) {
                picked.push((u, v, q));
                if picked.len() == 4 {
                    break;
                }
            }
        }
        let round = [self.closes(0, tol.max(1e-9)), self.closes(1, tol.max(1e-9))];
        picked.iter().filter_map(|&(u, v, _)| newton(u, v, round)).chain(hinted).min_by(|a, b| a.2.total_cmp(&b.2))
    }
}

/// The feet of points on a surface that may come back past itself (a B-spline, or one swept along a line): the nearest
/// of all its sheets, each point looked for afresh, from no other's foot.
struct Feet<'a> {
    s: Param<'a>,
    /// A grid over the parameters, row by row along v (`wide` to a row; a swept surface's one, its profile's points).
    grid: Vec<(f64, f64, V3)>,
    wide: usize,
    round: [bool; 2],
}

/// The most sheets of a surface a foot is looked for on.
const SHEETS: usize = 6;

impl<'a> Feet<'a> {
    /// None for a surface of another kind, or one with no parameters to look over.
    fn of(s: &'a Surface, tol: f64) -> Option<Feet<'a>> {
        let s = Param::of(s)?;
        let (us, vs) = match &s {
            Param::BSpline(b) => {
                (spread(spans(&b.u_knots, b.u_degree, b.control.len())), spread(spans(&b.v_knots, b.v_degree, b.control.first().map_or(0, Vec::len))))
            }
            Param::Extrusion { profile, .. } => (spread(profile_spans(profile)), vec![0.0]),
            _ => return None,
        };
        let mut grid = Vec::with_capacity(us.len() * vs.len());
        for &u in &us {
            for &v in &vs {
                grid.push((u, v, s.at(u, v)?.0));
            }
        }
        let round = [s.closes(0, tol.max(1e-9)), s.closes(1, tol.max(1e-9))];
        (!grid.is_empty()).then_some(Feet { s, grid, wide: vs.len(), round })
    }

    /// The parameters of the surface's point nearest p: from every point of the grid nearer than those round it, the
    /// nearest SHEETS of them.
    fn foot(&self, p: V3) -> Option<[f64; 2]> {
        let far: Vec<(f64, f64)> = self
            .grid
            .iter()
            .map(|&(_, v, q)| match &self.s {
                Param::Extrusion { along, .. } => {
                    let l2 = dot(*along, *along);
                    let v = if l2 > 0.0 { dot(sub(p, q), *along) / l2 } else { 0.0 };
                    (norm(sub(p, add(q, scale(*along, v)))), v)
                }
                _ => (norm(sub(p, q)), v),
            })
            .collect();
        let lowest = |k: usize| {
            let (i, j) = (k / self.wide, k % self.wide);
            (i.saturating_sub(1)..=i + 1)
                .all(|a| (j.saturating_sub(1)..=(j + 1).min(self.wide - 1)).all(|b| far.get(a * self.wide + b).is_none_or(|d| far[k].0 <= d.0)))
        };
        let mut low: Vec<usize> = (0..far.len()).filter(|&k| lowest(k)).collect();
        low.sort_by(|&a, &b| far[a].0.total_cmp(&far[b].0));
        let feet = low.iter().take(SHEETS).filter_map(|&k| self.s.descend(p, self.grid[k].0, far[k].1, self.round));
        feet.min_by(|a, b| a.2.total_cmp(&b.2)).map(|(u, v, _)| [u, v])
    }

    /// The surface's point halfway between two parameters, the short way round where it closes.
    fn between(&self, a: [f64; 2], b: [f64; 2]) -> Option<V3> {
        let dom = self.s.domain();
        let mid = |k: usize| match dom[k] {
            Some((lo, hi)) if self.round[k] && (a[k] - b[k]).abs() > 0.5 * (hi - lo) => lo + (0.5 * (a[k] + b[k] + hi - lo) - lo).rem_euclid(hi - lo),
            _ => 0.5 * (a[k] + b[k]),
        };
        self.s.at(mid(0), mid(1)).map(|x| x.0)
    }
}

/// The non-empty spans between a B-spline's knots (degree p, n points).
fn spans(k: &[f64], p: usize, n: usize) -> Vec<(f64, f64)> {
    let mut v: Vec<f64> = k.get(p..=n).map(<[f64]>::to_vec).unwrap_or_default();
    v.dedup();
    v.windows(2).filter(|w| w[1] > w[0]).map(|w| (w[0], w[1])).collect()
}

/// A profile curve's spans: its knots' for a B-spline, its whole range otherwise.
fn profile_spans(c: &Curve) -> Vec<(f64, f64)> {
    match c {
        Curve::BSpline(b) => spans(&b.knots, b.degree, b.control.len()),
        _ => domain(c).into_iter().collect(),
    }
}

/// Four points to each span (and the last end), at most about 200 in all.
fn spread(spans: Vec<(f64, f64)>) -> Vec<f64> {
    let per = (200 / spans.len().max(1)).clamp(1, 4);
    let mut out: Vec<f64> = spans.iter().flat_map(|&(a, b)| (0..per).map(move |i| a + (b - a) * i as f64 / per as f64)).collect();
    if let Some(&(_, b)) = spans.last() {
        out.push(b);
    }
    out
}

/// x turned by angle t round the unit axis a (Rodrigues).
fn rotate(x: V3, a: V3, t: f64) -> V3 {
    let (s, c) = t.sin_cos();
    add(add(scale(x, c), scale(cross(a, x), s)), scale(a, dot(a, x) * (1.0 - c)))
}

/// The most points one face's loops may be placed at in its surface's parameters.
const PLACED_MAX: usize = 1 << 16;

/// A face's surface in the chart its integral is taken in: `outer` along the loops, `inner` integrated across
/// (never a closed direction), swapped from the surface's (u, v) and the inner one reversed as needed so that a
/// point the surface pinches to lies at the inner direction's start.
struct Chart<'a> {
    ps: &'a Param<'a>,
    swap: bool,
    reverse: bool,
    /// The outer direction's period, where it closes, and its range.
    period: Option<f64>,
    outer: Option<(f64, f64)>,
    inner: Option<(f64, f64)>,
    /// The inner direction's end is one point of the surface (a pole), and where.
    pole: Option<V3>,
    /// The surface's normal against the chart's (S_outer × S_inner).
    sn: f64,
    /// Where the inner integrals start (the inner range's start, else 0) and where they may not be smooth.
    start: f64,
    knots: Vec<f64>,
}

impl Chart<'_> {
    /// The outer parameter brought into its range where it closes (the loops' run unwrapped past it).
    fn wrapped(&self, o: f64) -> f64 {
        match (self.period, self.outer) {
            (Some(p), Some((lo, _))) => lo + (o - lo).rem_euclid(p),
            _ => o,
        }
    }

    /// The point and its derivatives along outer and inner.
    fn at(&self, o: f64, i: f64) -> Option<(V3, V3, V3)> {
        let o = self.wrapped(o);
        let i = match (self.reverse, self.inner) {
            (true, Some((lo, hi))) => lo + hi - i,
            _ => i,
        };
        let (u, v) = if self.swap { (i, o) } else { (o, i) };
        let (s, su, sv) = self.ps.at(u, v)?;
        let (so, si) = if self.swap { (sv, su) } else { (su, sv) };
        Some((s, so, if self.reverse { scale(si, -1.0) } else { si }))
    }

    /// The chart's (outer, inner) of the surface's point nearest p, and its distance.
    fn invert(&self, p: V3, hint: Option<(f64, f64)>, tol: f64) -> Option<(f64, f64, f64)> {
        let unmap = |o: f64, i: f64| {
            let i = match (self.reverse, self.inner) {
                (true, Some((lo, hi))) => lo + hi - i,
                _ => i,
            };
            if self.swap { (i, o) } else { (o, i) }
        };
        let (u, v, d) = self.ps.invert(p, hint.map(|(o, i)| unmap(self.wrapped(o), i)), tol)?;
        let (o, i) = if self.swap { (v, u) } else { (u, v) };
        let i = match (self.reverse, self.inner) {
            (true, Some((lo, hi))) => lo + hi - i,
            _ => i,
        };
        Some((o, i, d))
    }

    /// H(o, i) = ∫ from the start to i of [|S_o × S_i|, (S − c)·(S_o × S_i)] along the inner direction.
    fn column(&self, g: &Gauss, c: V3, o: f64, i: f64) -> Result<(f64, f64), String> {
        let mut ts = vec![self.start];
        let (lo, hi) = (self.start.min(i), self.start.max(i));
        let mut inside: Vec<f64> = self.knots.iter().copied().filter(|&k| k > lo && k < hi).collect();
        if i < self.start {
            inside.reverse();
        }
        ts.extend(inside);
        ts.push(i);
        let (mut a, mut q) = (0.0, 0.0);
        for w in ts.windows(2) {
            let v = g
                .integral(w[0], w[1], &|x| {
                    let (s, so, si) = self.at(o, x)?;
                    let n = cross(so, si);
                    let (fa, fq) = (norm(n), dot(sub(s, c), n));
                    // the size before they cancel: each derivative is rounded to the size of the larger (both come
                    // from the same control points), so n = S_o × S_i to (|S_o| + |S_i|)² (a strip far narrower one way
                    // than the other, or a surface collapsing to a point, has n far below it); (S − c)·n to |S − c| that
                    let d = norm(so) + norm(si);
                    Some([fa, fq, 0.0, 0.0, 0.0, 0.0, d * d * (1.0 + norm(sub(s, c)))])
                })
                .map_err(|e| e.replace("along an edge", "across the surface"))?;
            a += v[0];
            q += v[1];
        }
        Ok((a, q))
    }
}

impl<'a> Param<'a> {
    /// Whether the surface closes on itself along u (`dir` 0) or v (1): S at the range's two ends the same, to tol.
    fn closes(&self, dir: usize, tol: f64) -> bool {
        let dom = self.domain();
        let (Some((lo, hi)), Some(other)) = (dom[dir], dom[1 - dir]) else {
            return match self {
                Param::Revolution { profile, .. } => dir == 0 || (dir == 1 && closed(profile)),
                Param::Extrusion { profile, .. } => dir == 0 && closed(profile),
                Param::BSpline(_) | Param::Torus { .. } => false,
            };
        };
        (0..=8).all(|k| {
            let w = other.0 + (other.1 - other.0) * k as f64 / 8.0;
            let (p, q) = if dir == 0 { (self.at(lo, w), self.at(hi, w)) } else { (self.at(w, lo), self.at(w, hi)) };
            matches!((p, q), (Some(p), Some(q)) if norm(sub(p.0, q.0)) <= tol)
        })
    }

    /// The point the surface pinches to along its `dir` direction's end `at` (S(·, at) one point), if it does.
    fn pinch(&self, dir: usize, at: f64, tol: f64) -> Option<V3> {
        let other = self.domain()[1 - dir].unwrap_or((0.0, TAU));
        let pts: Vec<V3> = (0..=8)
            .filter_map(|k| {
                let w = other.0 + (other.1 - other.0) * k as f64 / 8.0;
                if dir == 0 { self.at(at, w) } else { self.at(w, at) }.map(|x| x.0)
            })
            .collect();
        let first = *pts.first()?;
        (pts.len() == 9 && pts.iter().all(|&p| norm(sub(p, first)) <= tol)).then_some(first)
    }

    /// Where the surface may not be smooth along `dir`: a B-spline's inner knots, a profile's.
    fn knots(&self, dir: usize) -> Vec<f64> {
        let mut k = match (self, dir) {
            (Param::BSpline(s), 0) => s.u_knots.get(s.u_degree + 1..s.control.len()).map(<[f64]>::to_vec).unwrap_or_default(),
            (Param::BSpline(s), _) => s.v_knots.get(s.v_degree + 1..s.control.first().map_or(0, Vec::len)).map(<[f64]>::to_vec).unwrap_or_default(),
            (Param::Revolution { profile, .. }, 1) | (Param::Extrusion { profile, .. }, 0) => match domain(profile) {
                Some((a, b)) => breaks(profile, a, b),
                None => Vec::new(),
            },
            _ => Vec::new(),
        };
        k.dedup();
        k
    }
}

impl Cx<'_> {
    /// A face on a surface given by its parameters (B-spline, revolution, extrusion), integrated in them.
    ///
    /// With f = |S_o × S_i| (the area's density) or (S − c)·(S_o × S_i) (that of ∬ (p − c)·n dA, signed by the
    /// chart), Green's theorem in the chart gives ∬_D f do di = ∮_∂D −H do, H(o, i) = ∫_{i0}^{i} f(o, s) ds: dH/di = f.
    /// The form −H do is single-valued where o closes (H is periodic in o) as long as i does not, so the chart's inner
    /// direction is one that does not close; one closing both ways is refused. Along a pole (all of S(·, i0) one
    /// point) H = 0, so a loop passing through it adds nothing however o jumps there; a surface pinched at the inner
    /// direction's other end is turned round to start there. One pinched at both ends (closed round o, a sphere's
    /// topology) is fixed as the sphere is: a face holding the far pole gains the whole surface's integral,
    /// 0 < A ≤ A_total deciding; a loop through the far pole runs along it the −o way (the face on its left).
    /// The loops are placed in the chart point by point (each edge sampled, each point found on the surface from
    /// the last, halving wherever the chart's straight segment strays from the edge by more than the tolerance)
    /// and the integrals taken along that polygon: the face's area and volume come to within about the tolerance
    /// times its perimeter. Edges not on the surface within the tolerance leave the face unmeasured.
    fn numeric(&self, ps: &Param, sg: f64, lp: &Loops, all: &[Piece]) -> Result<FaceSum, String> {
        let tol = self.tol.max(1e-3);
        let dom = ps.domain();
        // a direction whose two ends are each one point (a horn torus's tube, pinched at its centre) does not close:
        // it runs between two poles
        let pinched = |k: usize| dom[k].is_some_and(|(lo, hi)| ps.pinch(k, lo, tol).is_some() && ps.pinch(k, hi, tol).is_some());
        let closes = [ps.closes(0, tol) && !pinched(0), ps.closes(1, tol) && !pinched(1)];
        if closes[0] && closes[1] {
            return Err("a surface closed both ways".into());
        }
        let swap = closes[1];
        let (od, id) = if swap { (1, 0) } else { (0, 1) };
        let inner = dom[id];
        let (mut lo_pole, mut hi_pole) = (None, None);
        if let Some((lo, hi)) = inner {
            lo_pole = ps.pinch(id, lo, tol);
            hi_pole = ps.pinch(id, hi, tol);
        }
        let reverse = hi_pole.is_some() && lo_pole.is_none();
        let far = if reverse { None } else { hi_pole };
        let period = if closes[od] { dom[od].map(|(a, b)| b - a) } else { None };
        if far.is_some() && period.is_none() {
            return Err("a patch pinched at both ends".into());
        }
        let mut knots = ps.knots(id);
        if let (true, Some((lo, hi))) = (reverse, inner) {
            knots = knots.iter().rev().map(|&k| lo + hi - k).collect();
        }
        let mut ch = Chart {
            ps,
            swap,
            reverse,
            period,
            outer: dom[od],
            inner,
            pole: far,
            sn: ps.sign() * if swap != reverse { -1.0 } else { 1.0 },
            start: inner.map_or(0.0, |(lo, _)| lo),
            knots,
        };
        // c: the loops' centre, so that (S − c) stays small
        let mut bb = Bbox::default();
        for p in self.near_points(lp) {
            bb.add(p);
        }
        let c = bb.get().map_or([0.0; 3], |(a, b)| scale(add(a, b), 0.5));
        let va = self.around(all, &|p, d| half(c, p, d, 0.0, 0.0, 0.0))?;
        let mut placed = 0;
        let mut polys = Vec::new();
        for pieces in &lp.pieces {
            polys.push(self.place(&ch, pieces, tol, &mut placed)?);
        }
        // where the outer direction does not close, any fixed start gives the same ∮ −H do (a change of start adds
        // ∮ g(o) do, nothing round a loop that does not wrap): start where the loops do, sparing the columns the
        // spans of the surface below the face
        if ch.period.is_none()
            && let Some(lowest) = polys.iter().flatten().map(|p| p.1).min_by(f64::total_cmp)
        {
            ch.start = lowest;
        }
        let (mut ia, mut iq) = (0.0, 0.0);
        for poly in &polys {
            for w in poly.windows(2) {
                let ((o0, i0), (o1, i1)) = (w[0], w[1]);
                let d = o1 - o0;
                if d == 0.0 {
                    continue;
                }
                for k in 0..8 {
                    let (x, wt) = (0.5 * (1.0 + GL8.0[k]), 0.5 * GL8.1[k]);
                    let (a, q) = ch.column(&self.g, c, o0 + x * d, i0 + x * (i1 - i0))?;
                    ia -= wt * a * d;
                    iq -= wt * q * d;
                }
            }
        }
        let (mut ja, mut jq) = (sg * ch.sn * ia, sg * ch.sn * iq);
        let mut far_held = lp.pieces.is_empty();
        if let (Some(_), Some(p), Some((_, hi))) = (ch.pole, ch.period, ch.inner) {
            let (mut ta, mut tq) = (0.0, 0.0);
            let o0 = dom[od].map_or(0.0, |r| r.0);
            for k in 0..64 {
                for j in 0..8 {
                    let (x, wt) = ((k as f64 + 0.5 * (1.0 + GL8.0[j])) / 64.0, 0.5 * GL8.1[j] / 64.0);
                    let (a, q) = ch.column(&self.g, c, o0 + x * p, hi)?;
                    ta += wt * a * p;
                    tq += wt * q * p;
                }
            }
            if ja <= 1e-12 * ta {
                ja += ta;
                jq += tq;
                far_held = true;
            }
        }
        let nothing = 1e-10 * lp.size * lp.size;
        if ja < -nothing {
            return Err(format!("its loops run against its normal (area {ja:.6e})"));
        }
        let inner = self.held_grid(&ch, &polys, sg * ch.sn, far_held);
        Ok(FaceSum { area: ja.max(0.0), flux: dot(c, [va[0], va[1], va[2]]) + sg * ch.sn * jq, inner })
    }

    /// Points of the face for its box: a 33 × 33 grid over its parameters (over its loops' reach where a direction
    /// is unbounded), kept where the face holds them. From a point up the inner direction, the first loop crossed
    /// runs −outer (seen with the region on its left) if the point is inside; failing one, the first below runs
    /// +outer; failing both, the face holds the column if it holds the far end. The grid's farthest point each way
    /// along each axis is then moved, by steps halving from the grid's spacing, while it goes farther and stays
    /// in the face: an extreme inside the face is found to the rounding, one on its loops comes from the loops.
    fn held_grid(&self, ch: &Chart, polys: &[Vec<(f64, f64)>], region: f64, far_held: bool) -> Vec<V3> {
        let reach = |k: usize| -> Option<(f64, f64)> {
            let xs = polys.iter().flatten().map(|p| if k == 0 { p.0 } else { p.1 });
            let (lo, hi) = xs.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| (a.min(x), b.max(x)));
            (lo <= hi).then_some((lo, hi))
        };
        let (Some((olo, ohi)), Some((ilo, ihi))) = (ch.outer.or_else(|| reach(0)), ch.inner.or_else(|| reach(1))) else { return Vec::new() };
        let holds = |o: f64, i: f64| -> bool {
            let (mut up, mut down): (Option<(f64, f64)>, Option<(f64, f64)>) = (None, None);
            for poly in polys {
                for w in poly.windows(2) {
                    let ((o0, i0), (o1, i1)) = (w[0], w[1]);
                    if o0 == o1 {
                        continue;
                    }
                    let (lo, hi) = (o0.min(o1), o0.max(o1));
                    let x = match ch.period {
                        Some(p) => o + p * ((lo - o) / p).ceil(),
                        None => o,
                    };
                    if !(x >= lo && x < hi) {
                        continue;
                    }
                    let ic = i0 + (x - o0) / (o1 - o0) * (i1 - i0);
                    let dir = (o1 - o0).signum() * region;
                    if ic >= i {
                        if up.is_none_or(|u| ic - i < u.0) {
                            up = Some((ic - i, dir));
                        }
                    } else if down.is_none_or(|d| i - ic < d.0) {
                        down = Some((i - ic, dir));
                    }
                }
            }
            match (up, down) {
                (Some((_, d)), _) => d < 0.0,
                (None, Some((_, d))) => d > 0.0,
                (None, None) => far_held,
            }
        };
        let n = 32;
        let (so, si) = ((ohi - olo) / n as f64, (ihi - ilo) / n as f64);
        let mut held: Vec<(f64, f64, V3)> = Vec::new();
        for a in 0..=n {
            let o = olo + so * a as f64;
            for b in 0..=n {
                let i = ilo + si * b as f64;
                if holds(o, i)
                    && let Some((p, _, _)) = ch.at(o, i)
                {
                    held.push((o, i, p));
                }
            }
        }
        let mut out: Vec<V3> = held.iter().map(|h| h.2).collect();
        for k in 0..6 {
            let along = |p: V3| if k < 3 { p[k] } else { -p[k - 3] };
            let Some(&(mut o, mut i, mut p)) = held.iter().max_by(|a, b| along(a.2).total_cmp(&along(b.2))) else { break };
            let (mut do_, mut di) = (so, si);
            for _ in 0..48 {
                for _ in 0..64 {
                    let mut moved = false;
                    for (eo, ei) in [(do_, 0.0), (-do_, 0.0), (0.0, di), (0.0, -di)] {
                        let (no, ni) = (o + eo, i + ei);
                        if !(no >= olo && no <= ohi && ni >= ilo && ni <= ihi) {
                            continue;
                        }
                        if let Some((q, _, _)) = ch.at(no, ni)
                            && along(q) > along(p)
                            && holds(no, ni)
                        {
                            (o, i, p, moved) = (no, ni, q, true);
                        }
                    }
                    if !moved {
                        break;
                    }
                }
                (do_, di) = (0.5 * do_, 0.5 * di);
            }
            out.push(p);
        }
        out
    }

    /// One loop placed in the chart: a polygon of (outer, inner), the outer direction unwrapped along it.
    fn place(&self, ch: &Chart, pieces: &[Piece], tol: f64, placed: &mut usize) -> Result<Vec<(f64, f64)>, String> {
        let off = || "its edges do not lie on its surface within the tolerance".to_string();
        // (point on the loop, its chart position, whether it is the far pole)
        let mut pts: Vec<(f64, f64, bool)> = Vec::new();
        let mut hint: Option<(f64, f64)> = None;
        let unwrap = |o: f64, prev: Option<(f64, f64)>| match (ch.period, prev) {
            (Some(p), Some((po, _))) => o + p * ((po - o) / p).round(),
            _ => o,
        };
        let locate = |p: V3, hint: &mut Option<(f64, f64)>| -> Result<(f64, f64, bool), String> {
            if ch.pole.is_some_and(|q| norm(sub(p, q)) <= tol) {
                let i = ch.inner.map_or(0.0, |r| r.1);
                return Ok((hint.map_or(0.0, |h| h.0), i, true));
            }
            let (o, i, d) = ch.invert(p, *hint, tol).ok_or_else(off)?;
            if d > tol {
                return Err(format!("its edges do not lie on its surface within the tolerance {tol:.1e} mm (a point {d:.3e} mm off)"));
            }
            let o = unwrap(o, *hint);
            *hint = Some((o, i));
            Ok((o, i, false))
        };
        for pc in pieces {
            let n = 8;
            let mut seg: Vec<(f64, (f64, f64, bool))> = Vec::new();
            for k in 0..=n {
                let t = pc.a + (pc.b - pc.a) * k as f64 / n as f64;
                let (p, _) = at(pc.c, t).ok_or_else(off)?;
                seg.push((t, locate(p, &mut hint)?));
            }
            // halve where the chart's segment strays from the edge
            let mut k = 0;
            while k + 1 < seg.len() {
                let ((ta, a), (tb, b)) = (seg[k], seg[k + 1]);
                let tm = 0.5 * (ta + tb);
                let stray = if a.2 || b.2 {
                    false
                } else {
                    let (q, _, _) = ch.at(0.5 * (a.0 + b.0), 0.5 * (a.1 + b.1)).ok_or_else(off)?;
                    off_edge(pc.c, ta, tb, q) > tol && (tb - ta).abs() > 1e-12 * (1.0 + ta.abs())
                };
                if stray {
                    *placed += 1;
                    if *placed > PLACED_MAX {
                        return Err("its loops need too many points to place".into());
                    }
                    let (p, _) = at(pc.c, tm).ok_or_else(off)?;
                    let mut h = Some((a.0, a.1));
                    let m = locate(p, &mut h)?;
                    let m = (unwrap(m.0, Some((a.0, a.1))), m.1, m.2);
                    seg.insert(k + 1, (tm, m));
                } else {
                    k += 1;
                }
            }
            *placed += seg.len();
            pts.extend(seg.into_iter().map(|x| x.1));
        }
        // across the far pole the loop runs along it the −outer way
        let mut out: Vec<(f64, f64)> = Vec::with_capacity(pts.len() + 2);
        let mut k = 0;
        while k < pts.len() {
            let (o, i, pole) = pts[k];
            if !pole {
                let o = match out.last() {
                    Some(&(po, _)) => unwrap(o, Some((po, 0.0))),
                    None => o,
                };
                out.push((o, i));
                k += 1;
                continue;
            }
            let prev = out.last().copied();
            let next = pts[k + 1..].iter().find(|x| !x.2).copied().or_else(|| pts.iter().find(|x| !x.2).copied());
            if let (Some((po, _)), Some((no, _, _)), Some(p)) = (prev, next, ch.period) {
                let to = po - (po - no).rem_euclid(p);
                out.push((po, i));
                out.push((to, i));
            } else if let Some((po, _)) = prev {
                out.push((po, i));
            }
            // the next point follows on from the path's end
            while k < pts.len() && pts[k].2 {
                k += 1;
            }
        }
        Ok(out)
    }
}

/// The distance of q from the curve between parameters a and b (golden section on the distance).
fn off_edge(c: &Curve, a: f64, b: f64, q: V3) -> f64 {
    let dist = |t: f64| at(c, t).map_or(f64::INFINITY, |(p, _)| norm(sub(p, q)));
    let (mut lo, mut hi) = (a.min(b), a.max(b));
    let g = 0.5 * (5f64.sqrt() - 1.0);
    for _ in 0..60 {
        let (x1, x2) = (hi - g * (hi - lo), lo + g * (hi - lo));
        if dist(x1) < dist(x2) {
            hi = x2;
        } else {
            lo = x1;
        }
    }
    dist(0.5 * (lo + hi)).min(dist(a)).min(dist(b))
}

/// 8-point Gauss–Legendre on [−1, 1].
const GL8: ([f64; 8], [f64; 8]) = (
    [
        -0.960_289_856_497_536_3,
        -0.796_666_477_413_626_7,
        -0.525_532_409_916_329,
        -0.183_434_642_495_649_8,
        0.183_434_642_495_649_8,
        0.525_532_409_916_329,
        0.796_666_477_413_626_7,
        0.960_289_856_497_536_3,
    ],
    [
        0.101_228_536_290_376_3,
        0.222_381_034_453_374_5,
        0.313_706_645_877_887_3,
        0.362_683_783_378_362,
        0.362_683_783_378_362,
        0.313_706_645_877_887_3,
        0.222_381_034_453_374_5,
        0.101_228_536_290_376_3,
    ],
);

#[path = "checks.rs"]
mod checks;
pub use checks::{Checks, Defect, DefectKind, check, check_at, mesh_crosses};

#[cfg(test)]
#[path = "measure_tests.rs"]
mod tests;
