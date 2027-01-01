//! How far a model's parts lie from each other, and whether its shells close ([`gaps`]): a vertex from its edges'
//! curves, an edge from the surfaces of the faces it bounds, each edge used once each way. A body that is not closed,
//! or a gap past the tolerance, makes no solid whatever else the checks find ([`Gaps::blockers`]).

use super::super::geom::{V3, cross, dot, norm, sub};
use super::super::hashing::{HashMap, HashSet};
use super::super::watch::{Error, Watch, vec_bytes};
use super::curves::{SAMPLES, anchored, at, breaks, param, run, tolerance};
use super::params::Param;
use super::{Curve, Face, Loop, Model, Part, Surface};

/// Every edge of a model followed: its curve (a line's origin moved to the edge's start: a line given from far off would
/// round every point on it to its origin's size), its run along it (the curve's parameter from its start vertex to its
/// end, in pieces; an error where it is not found), and points along it.
pub struct Followed {
    pub curves: Vec<Curve>,
    pub runs: Vec<Result<Vec<(f64, f64)>, String>>,
    pub samples: Vec<Vec<V3>>,
}

impl Followed {
    /// # Errors
    /// The watch said to stop, or what this holds passed its quota.
    pub fn of(m: &Model, watch: &Watch) -> Result<Followed, Error> {
        let mut held = watch.charge("a solid's edges followed");
        let mut bytes = 0;
        let mut out = Followed { curves: Vec::new(), runs: Vec::new(), samples: Vec::new() };
        for e in watch.watched(&m.edges) {
            let c = anchored(m, e);
            let r = run(m, e, &c, watch);
            let s = r.as_ref().map(|r| sample(&c, r, watch)).unwrap_or_default();
            bytes += size_of::<(Curve, Vec<V3>)>() + c.bytes() + vec_bytes(&s) + r.as_ref().map_or(0, vec_bytes);
            held.set(bytes);
            out.curves.push(c);
            out.runs.push(r);
            out.samples.push(s);
        }
        watch.check()?;
        Ok(out)
    }
}

/// Points along an edge's run, its smooth pieces' ends and [`SAMPLES`] steps in each.
fn sample(c: &Curve, run: &[(f64, f64)], watch: &Watch) -> Vec<V3> {
    let mut out = Vec::new();
    for &(a, b) in watch.watched(run) {
        let mut ts = vec![a];
        ts.extend(breaks(c, a, b, watch));
        ts.push(b);
        for w in watch.watched(ts.windows(2)) {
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

/// One body's gaps, in millimetres.
#[derive(Clone, Debug, PartialEq)]
pub struct BodyGaps {
    /// Every shell closed: each edge used once each way within it, every loop read.
    pub closed: bool,
    /// As closed as it is meant to be: a solid `closed`; a sheet with every loop read, and no edge used more than once
    /// one way.
    pub whole: bool,
    /// Edges not used exactly once each way within their shell, and loops that could not be read.
    pub open_edges: usize,
    /// The largest distance of a vertex from its edge's curve.
    pub vertex_gap: f64,
    /// The largest distance of an edge's points from the surface of a face it bounds.
    pub edge_gap: f64,
    /// Where that is, where there is any: the edge (none for a vertex loop's vertex), the face, the point.
    pub edge_gap_at: Option<(Option<usize>, usize, V3)>,
    /// Faces whose edges' distance from their surface could not be measured (a surface not read).
    pub unmeasured: usize,
}

/// Every body's gaps, and the distance they are judged by: the model's own tolerance, else 1e-6 of its size.
#[derive(Clone, Debug, PartialEq)]
pub struct Gaps {
    pub tolerance: f64,
    pub bodies: Vec<BodyGaps>,
}

impl Gaps {
    /// What makes the model no solid, a line each: no body, bodies not closed (an open sheet beside them is none of
    /// those), the largest gap of a vertex from its
    /// edge's curve and of an edge from its face's surface where past the tolerance. `named`: a part's name.
    pub fn blockers(&self, named: impl Fn(Part) -> String) -> Vec<String> {
        let mut out = Vec::new();
        if self.bodies.is_empty() {
            out.push("read back with no body".to_string());
            return out;
        }
        let open: Vec<_> = self.bodies.iter().filter(|b| !b.whole).collect();
        if !open.is_empty() {
            let edges: usize = open.iter().map(|b| b.open_edges).sum();
            out.push(format!(
                "{} not closed ({edges} {} not used once each way)",
                match (open.len(), self.bodies.len()) {
                    (_, 1) => "the body is".to_string(),
                    (1, all) => format!("1 of {all} bodies is"),
                    (n, all) => format!("{n} of {all} bodies are"),
                },
                if edges == 1 { "edge" } else { "edges" }
            ));
        }
        let worst = |gap: fn(&BodyGaps) -> f64| self.bodies.iter().map(gap).fold(0.0, f64::max);
        let (vertex, edge) = (worst(|b| b.vertex_gap), worst(|b| b.edge_gap));
        if vertex > self.tolerance {
            out.push(format!("a vertex {vertex:.3e} mm from its edge's end, past the file's tolerance {:.1e} mm", self.tolerance));
        }
        if edge > self.tolerance {
            let at = self.bodies.iter().find(|b| b.edge_gap == edge).and_then(|b| b.edge_gap_at);
            let at = at.map_or(String::new(), |(e, f, p)| {
                let e = e.map_or(String::new(), |e| format!("{} of ", named(Part::Edge(e))));
                format!(": {e}{} at ({:.4}, {:.4}, {:.4})", named(Part::Face(f)), p[0], p[1], p[2])
            });
            out.push(format!("an edge {edge:.3e} mm from its face's surface, past the file's tolerance {:.1e} mm{at}", self.tolerance));
        }
        out
    }
}

/// Every body's gaps, the edges followed as `along` has them.
///
/// # Errors
/// The watch said to stop.
pub fn gaps(m: &Model, along: &Followed, watch: &Watch) -> Result<Gaps, Error> {
    let (tolerance, _) = tolerance(m, watch);
    let cx = Cx { m, along, tol: tolerance, watch };
    let bodies = watch.map(&m.bodies, |b| cx.body(b));
    watch.check()?;
    Ok(Gaps { tolerance, bodies })
}

struct Cx<'a> {
    m: &'a Model,
    along: &'a Followed,
    tol: f64,
    watch: &'a Watch<'a>,
}

impl Cx<'_> {
    fn body(&self, b: &super::Body) -> BodyGaps {
        let watch = self.watch;
        let any = !b.shells.is_empty();
        let mut out = BodyGaps { closed: any, whole: any, open_edges: 0, vertex_gap: 0.0, edge_gap: 0.0, edge_gap_at: None, unmeasured: 0 };
        let mut seen: HashSet<usize> = HashSet::default();
        for sh in watch.watched(&b.shells) {
            let mut uses: HashMap<usize, (u32, u32)> = HashMap::default();
            if sh.faces.is_empty() {
                (out.closed, out.whole) = (false, false);
            }
            for &(fi, turned) in watch.watched(&sh.faces) {
                let Some(f) = self.m.faces.get(fi) else {
                    (out.closed, out.whole) = (false, false);
                    continue;
                };
                let Some((edges, points)) = self.loops(f) else {
                    (out.closed, out.whole) = (false, false);
                    out.open_edges += 1;
                    continue;
                };
                for &(e, forward) in watch.watched(&edges) {
                    let u = uses.entry(e).or_default();
                    if forward != turned {
                        u.0 += 1;
                    } else {
                        u.1 += 1;
                    }
                    if seen.insert(e) {
                        out.vertex_gap = out.vertex_gap.max(self.ends(e));
                    }
                }
                match self.gap(f, &edges, &points) {
                    Some((g, at)) if g > out.edge_gap => {
                        out.edge_gap = g;
                        out.edge_gap_at = at.map(|(e, p)| (e, fi, p));
                    }
                    Some(_) => {}
                    None => out.unmeasured += 1,
                }
            }
            let open = watch.watched(uses.values()).filter(|&&u| u != (1, 1)).count();
            out.open_edges += open;
            out.closed &= open == 0;
            out.whole &= if b.sheet { watch.watched(uses.values()).all(|u| u.0 <= 1 && u.1 <= 1) } else { open == 0 };
        }
        out
    }

    /// The face's edge uses, each run its way, and its vertex loops' vertices; None for a loop not read or an edge that
    /// cannot be run.
    #[allow(clippy::type_complexity, reason = "the edges and the points")]
    fn loops(&self, f: &Face) -> Option<(Vec<(usize, bool)>, Vec<V3>)> {
        let (mut edges, mut points) = (Vec::new(), Vec::new());
        for bd in self.watch.watched(&f.bounds) {
            match &bd.lp {
                Loop::Edges(es) => {
                    for &(e, forward) in self.watch.watched(es) {
                        self.along.runs.get(e)?.as_ref().ok()?;
                        edges.push((e, forward == bd.orientation));
                    }
                }
                Loop::Vertex(v) => points.push(*self.m.vertices.get(*v)?),
                Loop::Unread(_) => return None,
            }
        }
        Some((edges, points))
    }

    /// The larger distance of the edge's two vertices from its curve.
    fn ends(&self, e: usize) -> f64 {
        let (Some(edge), Some(curve)) = (self.m.edges.get(e), self.along.curves.get(e)) else { return 0.0 };
        let mut gap = 0.0f64;
        for v in [edge.start, edge.end] {
            let Some(&p) = self.m.vertices.get(v) else { continue };
            if let Some((q, _)) = param(curve, p, self.watch).and_then(|t| at(curve, t)) {
                gap = gap.max(norm(sub(p, q)));
            }
        }
        gap
    }

    /// The largest distance of the face's edges' sampled points from its surface, with the edge (none for a vertex
    /// loop's vertex) and the point it is at; None for a surface that cannot be measured.
    #[allow(clippy::type_complexity, reason = "a distance and where it is")]
    fn gap(&self, f: &Face, edges: &[(usize, bool)], points: &[V3]) -> Option<(f64, Option<(Option<usize>, V3)>)> {
        let watch = self.watch;
        let mut worst = (0.0f64, None);
        let mut each = |d: &dyn Fn(V3) -> Option<f64>| -> Option<()> {
            for &(e, _) in watch.watched(edges) {
                for &p in watch.watched(self.along.samples.get(e)?) {
                    let g = d(p)?;
                    if g > worst.0 {
                        worst = (g, Some((Some(e), p)));
                    }
                }
            }
            for &p in watch.watched(points) {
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
                // searched only where that lands farther than the placing tolerance (the model's own may be below what
                // its coordinates hold); and for a point that would be the farthest yet, past the model's own: where a
                // surface passes itself nearer than the placing tolerance, the last place may lead to the wrong side
                let ps = Param::of(&f.surface)?;
                let last = std::cell::Cell::new((None, 0.0f64));
                let near = self.tol.max(1e-3);
                each(&|p| {
                    let (from, most) = last.get();
                    let mut found = ps.invert(p, from, near, watch)?;
                    if found.2 > self.tol.max(most) && self.tol < near {
                        found = ps.invert(p, from, self.tol, watch)?;
                    }
                    last.set((Some((found.0, found.1)), most.max(found.2)));
                    Some(found.2)
                })?
            }
        }
        Some(worst)
    }
}
