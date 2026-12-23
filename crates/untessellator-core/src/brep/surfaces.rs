//! The solid built from the faces' surfaces alone (RFC 0006), the mesh read only as each face's points: no facet is
//! joined to another across faces, so a hole, a facet given twice, facets turned over or a fold far below the
//! tolerance change nothing where they lie inside a face, and a gap or a T-junction along a border is crossed by the
//! points' reach.
//!
//! - **Faces**: each group on a surface it holds (as the mesh build takes them), groups on one surface that touch made
//!   one face; every facet of area must be on one.
//! - **Neighbours** (contacts.rs): faces whose points touch, where their two surfaces meet near the points.
//! - **Corners**: where three faces' points touch, the point on their surfaces nearest the points (`snap`: where the
//!   surfaces fix the point it goes there; along a direction they leave open, at a tangency, it stays where the points
//!   are). The corners of more faces are those of three that lie at one point.
//! - **Edges**: each pair's curve (the line or circle known in closed form, else a B-spline through its contacts in
//!   order), in its branches, cut at the corners on it: each piece between two corners the contacts cover is an edge,
//!   a circle no corner cuts a closed one.
//! - **Loops**: each face's edges joined at their corners, turned so the face lies on their left seen from where it
//!   faces out. **Sense**: a face's facets' normals against its surface's, by area. **Shells**: the faces joined
//!   through their edges; one enclosing a negative volume is a void of the body round it, or a body given inside out.
//!
//! What cannot be read so is refused, with the place: area on no face, a curve's end at no corner, a loop that does
//! not close, an edge its faces run the same way, and whatever the solid's own checks find (`Brep::faults`).

use super::super::geom::{V3, add, cross, dot, norm, normalize, perp, scale, sub};
use super::super::measurements::Verdict;
use super::super::mesh::Mesh;
use super::super::painting::Painted;
use super::super::watch::{Error, Stage, Watch, vec_bytes};
use super::contacts::{Cloud, Met, contacts, mean, met};
use super::{
    Brep, Curve, Edge, EdgeCurve, Face, FaceSurface, NONE, On, Shell, canonical, curve_through, facing, known_curve, meeting_curve, placed, refine,
    same_on, snap, topology,
};

/// How an edge's curve was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// The line or circle its two surfaces meet in, known in closed form, its contacts all along it.
    Closed,
    /// A curve through its contacts in order, moved onto both surfaces.
    Contacts,
    /// Across a gap in its contacts (a hole in the mesh along the border): the closed form or the curve through them,
    /// bridged.
    Bridged,
}

/// How an edge of the solid was made.
#[derive(Clone, Debug)]
pub struct EdgeMade {
    /// Its two faces (the solid's).
    pub faces: [usize; 2],
    pub how: How,
    /// The angle its two surfaces cross at its middle, in degrees (0: tangent, 90: square).
    pub angle: f64,
    /// Its middle.
    pub at: V3,
}

/// How a vertex of the solid was made.
#[derive(Clone, Debug)]
pub struct CornerMade {
    /// Its faces (the solid's): three or more at a corner, two at the vertex of a closed edge.
    pub faces: Vec<usize>,
    /// How far it moves per unit of error of its surfaces (the inverse of the least singular value of their normals
    /// there): past 1000 the surfaces do not fix it and the points placed it. Infinite for a closed edge's vertex.
    pub conditioning: f64,
}

/// How the solid was made: each edge's and vertex's making, in the solid's order, and each face's groups.
#[derive(Clone, Debug, Default)]
pub struct Made {
    pub edges: Vec<EdgeMade>,
    pub vertices: Vec<CornerMade>,
    /// Each face's groups of the painting (`Painted::groups`' indices).
    pub groups: Vec<Vec<usize>>,
}

/// Why the solid was not built, and where: the first fault found, and how many more.
#[derive(Clone, Debug, PartialEq)]
pub struct Refusal {
    pub why: String,
    /// Where (None: not known).
    pub at: Option<V3>,
    /// The faults found besides it.
    pub more: usize,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.why)?;
        if let Some(p) = self.at {
            write!(f, " at ({:.6}, {:.6}, {:.6})", p[0], p[1], p[2])?;
        }
        if self.more > 0 {
            write!(f, "; {} more {}", self.more, if self.more == 1 { "fault" } else { "faults" })?;
        }
        Ok(())
    }
}

/// The steps of [`build_from_surfaces`], each a step of [`Stage::Building`]: the contacts, the corners, the edges,
/// the loops, the shells.
const STEPS: usize = 5;

/// A conditioning past which the points, not the surfaces, place a corner.
pub const PLACED_BY_POINTS: f64 = 1000.0;

/// A face of the build: its surface, tolerance, facets and groups.
struct FaceIn<'a> {
    on: On<'a>,
    tol: f64,
    tris: Vec<usize>,
    groups: Vec<usize>,
}

/// An edge of the build: its faces, ends (vertices), curve, how it was made and its middle.
struct EdgeIn {
    faces: [usize; 2],
    start: usize,
    end: usize,
    curve: EdgeCurve,
    how: How,
    at: V3,
}

/// The faults found so far, the first kept with its place.
#[derive(Default)]
struct Faults {
    first: Option<(String, Option<V3>)>,
    count: usize,
}

impl Faults {
    fn add(&mut self, why: impl FnOnce() -> String, at: Option<V3>) {
        if self.first.is_none() {
            self.first = Some((why(), at));
        }
        self.count += 1;
    }

    fn refusal(&self) -> Option<Refusal> {
        self.first.as_ref().map(|(why, at)| Refusal { why: why.clone(), at: *at, more: self.count.saturating_sub(1) })
    }
}

/// The solid of `painted` built from its groups' surfaces (see the module), and how it was made; or why not, and where.
///
/// # Errors
/// [`Error::Cancelled`] when the watch said to stop, [`Error::OverQuota`] past its quota. A refusal of the input is
/// no error: it is the inner `Err`, with its place.
pub fn build_from_surfaces(mesh: &Mesh, painted: &Painted, watch: &Watch) -> Result<Result<(Brep, Made), Refusal>, Error> {
    let step = |k: usize| -> Result<(), Error> {
        watch.check()?;
        watch.progress(Stage::Building, k, STEPS);
        Ok(())
    };
    let mut held = watch.charge("the solid from the surfaces");
    let exact = mesh.exact().max(1e-9 * mesh.diagonal);
    // the reach: how far apart two faces' points may lie and still touch (the facets' own scale), and the step the
    // points of a face's border are sampled at
    let reach = mesh.median_size.max(1e-9 * mesh.diagonal);
    let step_len = 0.5 * reach;

    // ── faces: each group on a surface it holds, as the mesh build takes them ──
    let mut cands: Vec<FaceIn> = Vec::new();
    let mut taken = vec![NONE; mesh.count];
    if held.set(vec_bytes(&taken)) {
        watch.check()?;
    }
    for (gi, g) in watch.watched(painted.groups.iter().enumerate()) {
        let (on, verdict) = match (g.surface, &g.patch) {
            (Some(s), _) => {
                let Some(s) = canonical(s) else { continue };
                (On::Fitted(s), Verdict::of(g.max_deviation / mesh.diagonal, mesh.on_rel))
            }
            (None, Some(n)) => {
                let own = g.tol.map_or(mesh.on_rel, |t| (t / mesh.diagonal).max(mesh.on_rel));
                (On::Patch(n), Verdict::of(g.max_deviation / mesh.diagonal, own))
            }
            (None, None) => continue,
        };
        if verdict == Verdict::Off {
            continue;
        }
        let c = cands.len();
        let mut tris = Vec::new();
        for &t in watch.watched(&g.tris) {
            match taken.get_mut(t) {
                Some(o) if *o == NONE => {
                    *o = c;
                    tris.push(t);
                }
                Some(_) => {}
                None => return Ok(Err(Refusal { why: "a group names a facet the mesh has not".into(), at: None, more: 0 })),
            }
        }
        if tris.is_empty() {
            continue;
        }
        // a cone turned to the nappe its facets lie on
        let on = match on {
            On::Fitted(s) => On::Fitted(facing(s, watch.watched(&tris).flat_map(|&t| (0..3).map(move |k| mesh.corner(t, k))))),
            patch => patch,
        };
        cands.push(FaceIn { on, tol: g.tol.map_or(exact, |t| t.max(exact)), tris, groups: vec![gi] });
    }
    watch.check()?;
    // every facet of area on a face
    let mut faults = Faults::default();
    for t in watch.indices(mesh.count) {
        if taken[t] == NONE && !mesh.degenerate.get(t).copied().unwrap_or(true) {
            faults.add(
                || "facets on no face's surface (unpainted, or on a surface judged off them): nothing to build them from".into(),
                mesh.centroids.get(t).copied(),
            );
        }
    }
    watch.check()?;
    if let Some(r) = faults.refusal() {
        return Ok(Err(r));
    }

    // ── the points: each face's border sides, sampled ──
    let (points, of, inward) = border_points(mesh, &taken, step_len, watch);
    watch.check()?;
    let Some(mut cloud) = Cloud::new(points, of, reach, watch, &mut held) else { return Err(halted(watch)) };
    // groups on one surface that touch are one face: they meet everywhere, in no curve
    let mut found = contacts(&cloud, step_len, watch, &mut held).ok_or_else(|| halted(watch))?;
    let mut parent: Vec<usize> = (0..cands.len()).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        // halving: each step a constant
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let mut merged = false;
    for ([a, b], _) in watch.watched(&found.pairs) {
        let (a, b) = (*a as usize, *b as usize);
        if same_on(&cands[a].on, &cands[b].on) {
            let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
            if ra != rb {
                parent[ra.max(rb)] = ra.min(rb);
                merged = true;
            }
        }
    }
    watch.check()?;
    let mut face_of_cand = vec![NONE; cands.len()];
    let mut faces: Vec<FaceIn> = Vec::new();
    for c in watch.indices(cands.len()) {
        let r = root(&mut parent, c);
        if r == c {
            face_of_cand[c] = faces.len();
            let (on, tol) = (cands[c].on, cands[c].tol);
            let (tris, groups) = (std::mem::take(&mut cands[c].tris), std::mem::take(&mut cands[c].groups));
            faces.push(FaceIn { on, tol, tris, groups });
        }
    }
    for c in watch.indices(cands.len()) {
        let r = root(&mut parent, c);
        if r != c {
            let f = face_of_cand[r];
            let tris = std::mem::take(&mut cands[c].tris);
            let groups = std::mem::take(&mut cands[c].groups);
            let tol = cands[c].tol;
            if let Some(face) = faces.get_mut(f) {
                face.tris.extend(tris);
                face.groups.extend(groups);
                face.tol = face.tol.max(tol);
            }
            face_of_cand[c] = f;
        }
    }
    drop(cands);
    watch.check()?;
    // each mesh facet's face
    let facet_face: Vec<usize> = watch.watched(&taken).map(|&c| face_of_cand.get(c).copied().unwrap_or(NONE)).collect();
    drop(taken);
    if merged {
        for f in watch.watched(cloud.face.iter_mut()) {
            *f = face_of_cand.get(*f as usize).map_or(u32::MAX, |&x| x as u32);
        }
        found = contacts(&cloud, step_len, watch, &mut held).ok_or_else(|| halted(watch))?;
    }
    let nf = faces.len();
    let surfaces: Vec<On> = faces.iter().map(|f| f.on).collect();
    let tols: Vec<f64> = faces.iter().map(|f| f.tol).collect();
    let pairs =
        met(&cloud, &found, (&surfaces, &tols), &|a, b| same_on(&surfaces[a], &surfaces[b]), watch, &mut held).ok_or_else(|| halted(watch))?;
    let base = cloud.bytes() + found.bytes() + pairs.iter().map(|p| vec_bytes(&p.points)).sum::<usize>() + vec_bytes(&facet_face);
    if held.set(base) {
        watch.check()?;
    }
    step(1)?;

    // ── corners ──
    let corners = corners_of(&cloud, &found, (&surfaces, &tols, exact), watch);
    watch.check()?;
    drop(found);
    let mut vertices: Vec<V3> = corners.iter().map(|c| c.at).collect();
    let mut made_vertices: Vec<CornerMade> = corners.iter().map(|c| CornerMade { faces: c.faces.clone(), conditioning: c.cond }).collect();
    if held.set(base + vec_bytes(&vertices) + made_vertices.len() * 64) {
        watch.check()?;
    }
    step(2)?;

    // ── edges: each pair's branches cut at its corners ──
    let mut edges: Vec<EdgeIn> = Vec::new();
    // the corners each face is at
    let mut at_face: Vec<Vec<usize>> = vec![Vec::new(); nf];
    for (i, c) in watch.watched(corners.iter().enumerate()) {
        for &f in &c.faces {
            if let Some(l) = at_face.get_mut(f) {
                l.push(i);
            }
        }
    }
    for (k, m) in watch.watched(pairs.iter().enumerate()) {
        let [a, b] = m.faces;
        // the corners on both faces
        let shared: Vec<usize> = at_face[a].iter().copied().filter(|c| corners[*c].faces.contains(&b)).collect();
        let on = [surfaces[a], surfaces[b]];
        let tol = tols[a].max(tols[b]);
        let ctx = PairCtx { faces: [a, b], on, tol, reach, corners: &corners, shared: &shared };
        pair_edges(&ctx, m, (&mut edges, &mut vertices, &mut made_vertices), &mut faults, watch);
        if held.at(k, || base + vec_bytes(&vertices) + vec_bytes(&edges) + edges.iter().map(|e| curve_bytes(&e.curve)).sum::<usize>()) {
            watch.check()?;
        }
    }
    watch.check()?;
    if let Some(r) = faults.refusal() {
        return Ok(Err(r));
    }
    drop(pairs);
    step(3)?;

    // ── sense, then loops ──
    let sense: Vec<bool> = watch
        .watched(&faces)
        .map(|f| {
            let along: f64 = watch
                .watched(&f.tris)
                .map(|&t| {
                    let (n, c) = (mesh.normals.get(t).copied().unwrap_or_default(), mesh.centroids.get(t).copied().unwrap_or_default());
                    mesh.areas.get(t).copied().unwrap_or(0.0) * dot(n, f.on.normal(c))
                })
                .sum();
            along >= 0.0
        })
        .collect();
    watch.check()?;
    let mut loops = loops_of(nf, &edges, (&surfaces, &sense), (&cloud, &inward), &mut faults, watch);
    watch.check()?;
    if let Some(r) = faults.refusal() {
        return Ok(Err(r));
    }
    if held.set(
        base + vec_bytes(&inward)
            + vec_bytes(&vertices)
            + vec_bytes(&edges)
            + loops.iter().map(|l| l.iter().map(vec_bytes).sum::<usize>()).sum::<usize>(),
    ) {
        watch.check()?;
    }
    drop(inward);
    step(4)?;

    // ── shells and bodies ──
    let mut sense = sense;
    let (shells, face_shell, bodies) = shells_of(mesh, &faces, &edges, (&mut sense, &mut loops), watch);
    watch.check()?;
    // the mesh's own volume, where it is a solid
    let mesh_volume = match topology(mesh, watch, &|_| watch.check()) {
        Ok(t) => t.volume,
        Err(Error::Refused(_)) => f64::NAN,
        Err(e) => return Err(e),
    };

    // ── the solid ──
    let tolerance = tols.iter().copied().fold(exact, f64::max);
    let mut out_faces = Vec::with_capacity(nf);
    for (f, face) in watch.watched(faces.iter().enumerate()) {
        let corners_of = || watch.watched(&face.tris).flat_map(|&t| (0..3).map(move |k| mesh.corner(t, k)));
        let (surface, fit) = match face.on {
            On::Fitted(s) => (placed(&s, corners_of), Some(s)),
            On::Patch(n) => {
                (FaceSurface::BSpline { degree: n.degree(), count: n.count(), control: n.control().to_vec(), knots: n.knots().clone() }, None)
            }
        };
        let (shell, body) = face_shell.get(f).copied().unwrap_or((NONE, NONE));
        out_faces.push(Face { surface, same_sense: sense[f], loops: std::mem::take(&mut loops[f]), body, shell, fit });
    }
    let mut made_edges = Vec::with_capacity(edges.len());
    let mut out_edges = Vec::with_capacity(edges.len());
    for e in watch.watched(edges) {
        let angle = crossing(&surfaces[e.faces[0]], &surfaces[e.faces[1]], e.at);
        made_edges.push(EdgeMade { faces: e.faces, how: e.how, angle, at: e.at });
        out_edges.push(Edge { start: e.start, end: e.end, curve: e.curve });
    }
    let groups = faces.into_iter().map(|f| f.groups).collect();
    watch.check()?;
    let brep =
        Brep { tolerance, bodies, shells, vertices, edges: out_edges, faces: out_faces, demoted: 0, demotions: Vec::new(), mesh_volume, facet_face };
    // the solid's own checks: what a reader relies on
    let found = brep.faults(watch)?;
    if let Some(first) = found.first() {
        let at = fault_at(&brep, first);
        return Ok(Err(Refusal { why: format!("the solid built fails its own checks: {first:?}"), at, more: found.len() - 1 }));
    }
    step(5)?;
    Ok(Ok((brep, Made { edges: made_edges, vertices: made_vertices, groups })))
}

/// Why the work stopped: past the quota, or told to.
fn halted(watch: &Watch) -> Error {
    watch.check().err().unwrap_or(Error::Cancelled)
}

/// A place for a fault of the solid's own checks: its vertex, its edge's start, its face's first edge's start.
fn fault_at(b: &Brep, f: &super::Fault) -> Option<V3> {
    use super::Fault::*;
    let edge = |e: usize| b.edges.get(e).and_then(|e| b.vertices.get(e.start).copied());
    let face = |f: usize| b.faces.get(f).and_then(|f| f.loops.first()).and_then(|l| l.first()).and_then(|&(e, _)| edge(e));
    match *f {
        Vertex(v) => b.vertices.get(v).copied(),
        EdgeVertex(e) | Curve(e) | Ends(e) | EdgeUse(e) => edge(e),
        Surface(f) | FaceShell(f) | Loop(f, _) | Whole(f) => face(f),
        _ => None,
    }
}

/// The bytes a curve holds beyond itself.
fn curve_bytes(c: &EdgeCurve) -> usize {
    match c {
        EdgeCurve::BSpline { control, knots, .. } => vec_bytes(control) + vec_bytes(knots),
        _ => 0,
    }
}

/// The angle two surfaces cross at near `x`, in degrees (0: tangent, 90: square).
fn crossing(a: &On, b: &On, x: V3) -> f64 {
    let (na, nb) = (a.normal(x), b.normal(x));
    norm(cross(na, nb)).atan2(dot(na, nb).abs()).to_degrees()
}

/// Each side of each face's facets that no other facet of the face shares (`face_of`: each facet's face, NONE for
/// none), by the mesh's own neighbours: where the mesh is broken inside a face the break is border too. `each` is
/// told the face, the side's two ends, the facet's third corner, and the face of a facet of another face that shares
/// the side (a border between two faces as the mesh joins them; NONE for none). Stopped by `watch`: some.
pub(super) fn border_sides(mesh: &Mesh, face_of: &[usize], watch: &Watch, mut each: impl FnMut(usize, V3, V3, V3, usize)) {
    for t in watch.indices(mesh.count) {
        let f = face_of.get(t).copied().unwrap_or(NONE);
        if f == NONE {
            continue;
        }
        let c = [mesh.corner(t, 0), mesh.corner(t, 1), mesh.corner(t, 2)];
        for k in 0..3 {
            let (p, q) = (c[k], c[(k + 1) % 3]);
            let (mut inner, mut across) = (false, NONE);
            for e in mesh.adjacency.get(t).into_iter().flatten() {
                let o = [mesh.corner(e.neighbor, 0), mesh.corner(e.neighbor, 1), mesh.corner(e.neighbor, 2)];
                if !(o.contains(&p) && o.contains(&q)) {
                    continue;
                }
                match face_of.get(e.neighbor) {
                    Some(&g) if g == f => inner = true,
                    Some(&g) if g != NONE => across = g,
                    _ => {}
                }
            }
            if !inner {
                each(f, p, q, c[(k + 2) % 3], across);
            }
        }
    }
}

/// Each face's border points ([`border_sides`]): each side's ends and points between at most `step` apart, each
/// side's points from its lower end so a side two facets share gives the same points; each point once a face. With
/// each point the way into its facet from its side (in the facet's plane, square to the side): which side of an edge
/// the face lies.
#[allow(clippy::type_complexity)] // the points, their faces, the ways in
fn border_points(mesh: &Mesh, face_of: &[usize], step: f64, watch: &Watch) -> (Vec<V3>, Vec<u32>, Vec<V3>) {
    let mut out: Vec<(u32, [u64; 3], V3, V3)> = Vec::new();
    let mut held = watch.charge("the faces' border points");
    let bits = |p: V3| p.map(f64::to_bits);
    let (mut over, mut sides) = (false, 0usize);
    border_sides(mesh, face_of, watch, |f, p, q, r, _| {
        if over {
            return;
        }
        let (d, w) = (sub(q, p), sub(r, p));
        let dd = dot(d, d);
        let inward = if dd > 0.0 { normalize(sub(w, scale(d, dot(w, d) / dd))) } else { [0.0; 3] };
        let (p, q) = if bits(p) <= bits(q) { (p, q) } else { (q, p) };
        let len = norm(sub(q, p));
        let n = if len > step && len.is_finite() { (len / step).ceil().min(1e7) as usize } else { 1 };
        if watch.ticks(n) {
            return;
        }
        for i in 0..=n {
            let x = if i == n { q } else { add(p, scale(sub(q, p), i as f64 / n as f64)) };
            out.push((f as u32, bits(x), x, inward));
        }
        sides += 1;
        over = held.at(sides, || vec_bytes(&out));
    });
    if over || held.set(vec_bytes(&out)) || watch.stopped() {
        return (Vec::new(), Vec::new(), Vec::new());
    }
    out.sort_unstable_by_key(|a| (a.0, a.1));
    out.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    let points = watch.watched(&out).map(|x| x.2).collect();
    let faces = watch.watched(&out).map(|x| x.0).collect();
    let inward = watch.watched(&out).map(|x| x.3).collect();
    (points, faces, inward)
}

/// A corner: where it is, its faces (ascending) and its conditioning.
pub(super) struct Corner {
    pub(super) at: V3,
    pub(super) faces: Vec<usize>,
    pub(super) cond: f64,
}

/// How far a point on `on` moves per unit of their error at `x`: the inverse of the least singular value of their
/// normals there (infinite where they do not fix it).
fn conditioning(on: &[On], x: V3) -> f64 {
    let mut m = [0.0; 6];
    for s in on {
        let n = s.normal(x);
        m[0] += n[0] * n[0];
        m[1] += n[0] * n[1];
        m[2] += n[0] * n[2];
        m[3] += n[1] * n[1];
        m[4] += n[1] * n[2];
        m[5] += n[2] * n[2];
    }
    let least = super::super::geom::least_eigenvalue(m).max(0.0).sqrt();
    if least > 0.0 { 1.0 / least } else { f64::INFINITY }
}

/// The corners: for each three faces whose points touch at a place (contacts.rs's triples, the first six faces of
/// each), the points within a reach of each other, their mean moved onto the three surfaces (`snap`, within three
/// reaches, to the widest of the three tolerances); then the corners found of several triples at one place (the
/// corner of four faces or more) one, where all their surfaces meet there, else those within twice the tolerance.
fn corners_of(cloud: &Cloud, found: &super::contacts::Contacts, (surfaces, tols, exact): (&[On], &[f64], f64), watch: &Watch) -> Vec<Corner> {
    let reach = cloud.cell;
    let mut keyed: Vec<([u32; 3], u32)> = Vec::new();
    let mut held = watch.charge("the solid's corners");
    for (k, (i, fs)) in watch.watched(found.triples.iter().enumerate()) {
        let fs = &fs[..fs.len().min(6)];
        for x in 0..fs.len() {
            for y in x + 1..fs.len() {
                for z in y + 1..fs.len() {
                    keyed.push(([fs[x], fs[y], fs[z]], *i));
                }
            }
        }
        if held.at(k, || vec_bytes(&keyed)) {
            return Vec::new();
        }
    }
    if held.set(vec_bytes(&keyed)) || watch.stopped() {
        return Vec::new();
    }
    keyed.sort_unstable();
    let mut cands: Vec<Corner> = Vec::new();
    let mut start = 0;
    let mut used: Vec<bool> = Vec::new();
    let mut cluster: Vec<V3> = Vec::new();
    for k in watch.indices(keyed.len()) {
        if k + 1 < keyed.len() && keyed[k + 1].0 == keyed[k].0 {
            continue;
        }
        let run = &keyed[start..=k];
        start = k + 1;
        let fs = run[0].0.map(|f| f as usize);
        let (Some(on), Some(tol)) = (
            fs.iter().map(|&f| surfaces.get(f).copied()).collect::<Option<Vec<On>>>(),
            fs.iter().map(|&f| tols.get(f).copied()).try_fold(exact, |m, t| t.map(|t| m.max(t))),
        ) else {
            continue;
        };
        used.clear();
        used.resize(run.len(), false);
        for i in 0..run.len() {
            if used[i] {
                continue;
            }
            used[i] = true;
            cluster.clear();
            cluster.push(cloud.points[run[i].1 as usize]);
            let mut c = 0;
            while c < cluster.len() {
                if watch.ticks(run.len()) {
                    return Vec::new();
                }
                for j in 0..run.len() {
                    if !used[j] && norm(sub(cloud.points[run[j].1 as usize], cluster[c])) <= reach {
                        used[j] = true;
                        cluster.push(cloud.points[run[j].1 as usize]);
                    }
                }
                c += 1;
            }
            let m = mean(&cluster, watch);
            if let Some(x) = snap(m, &on, tol, 3.0 * reach) {
                cands.push(Corner { at: x, faces: fs.to_vec(), cond: conditioning(&on, x) });
            }
        }
        if held.at(k, || vec_bytes(&keyed) + vec_bytes(&cands) * 2) {
            return Vec::new();
        }
    }
    drop(keyed);
    if held.set(vec_bytes(&cands) * 2) || watch.stopped() {
        return Vec::new();
    }
    // the candidates at one place one corner
    let n = cands.len();
    let at: Vec<V3> = cands.iter().map(|c| c.at).collect();
    let Some(near) = Cloud::new(at, vec![0; n], 2.0 * reach, watch, &mut held) else { return Vec::new() };
    let mut done = vec![false; n];
    let mut out: Vec<Corner> = Vec::new();
    for i in watch.indices(n) {
        if done[i] {
            continue;
        }
        done[i] = true;
        // the candidates within two reaches, those reached from them too
        let mut group = vec![i];
        let mut g = 0;
        while g < group.len() {
            let here = cands[group[g]].at;
            near.around(here, 1, watch, |j| {
                let j = j as usize;
                if !done[j] && norm(sub(cands[j].at, here)) <= 2.0 * reach {
                    done[j] = true;
                    group.push(j);
                }
            });
            g += 1;
            if watch.ticks(1) {
                return Vec::new();
            }
        }
        let mut faces: Vec<usize> = group.iter().flat_map(|&j| cands[j].faces.iter().copied()).collect();
        faces.sort_unstable();
        faces.dedup();
        let on: Vec<On> = faces.iter().filter_map(|&f| surfaces.get(f).copied()).collect();
        let tol = faces.iter().filter_map(|&f| tols.get(f).copied()).fold(exact, f64::max);
        let m = mean(&group.iter().map(|&j| cands[j].at).collect::<Vec<_>>(), watch);
        if group.len() == 1 {
            out.push(Corner { at: cands[i].at, faces: cands[i].faces.clone(), cond: cands[i].cond });
            continue;
        }
        if let Some(x) = snap(m, &on, tol, 3.0 * reach) {
            out.push(Corner { at: x, cond: conditioning(&on, x), faces });
            continue;
        }
        // several corners near each other (a short edge): those within twice the tolerance one
        let mut left: Vec<usize> = group;
        while let Some(&first) = left.first() {
            let (one, rest): (Vec<usize>, Vec<usize>) = left.iter().partition(|&&j| norm(sub(cands[j].at, cands[first].at)) <= 2.0 * tol);
            let mut fs: Vec<usize> = one.iter().flat_map(|&j| cands[j].faces.iter().copied()).collect();
            fs.sort_unstable();
            fs.dedup();
            let on: Vec<On> = fs.iter().filter_map(|&f| surfaces.get(f).copied()).collect();
            let x = mean(&one.iter().map(|&j| cands[j].at).collect::<Vec<_>>(), watch);
            let x = snap(x, &on, tol, 3.0 * reach).unwrap_or(cands[first].at);
            out.push(Corner { at: x, cond: conditioning(&on, x), faces: fs });
            left = rest;
            if watch.ticks(1) {
                return Vec::new();
            }
        }
    }
    if held.set(vec_bytes(&out) * 2) || watch.stopped() {
        return Vec::new();
    }
    out
}

/// What the edges of one pair of neighbours are made from: its faces, surfaces, tolerance, the reach, the corners and
/// those on both its faces.
struct PairCtx<'a, 'b> {
    faces: [usize; 2],
    on: [On<'b>; 2],
    tol: f64,
    reach: f64,
    corners: &'a [Corner],
    shared: &'a [usize],
}

/// The edges of a pair of neighbours (`m`: its contacts on both surfaces): its contacts in pieces (each point within a
/// reach of the next), each piece's curve known in closed form or its points in order, the pieces of one branch
/// together; each branch cut at the corners on it. New vertices (a closed edge's) are added to `vertices`.
fn pair_edges(
    ctx: &PairCtx,
    m: &Met,
    (edges, vertices, made): (&mut Vec<EdgeIn>, &mut Vec<V3>, &mut Vec<CornerMade>),
    faults: &mut Faults,
    watch: &Watch,
) {
    let pieces = pieces(&m.points, ctx.reach, watch);
    // known branches (with their points), and the pieces of no known curve
    let mut known: Vec<(Curve, Vec<V3>)> = Vec::new();
    let mut other: Vec<Vec<V3>> = Vec::new();
    for p in watch.watched(pieces) {
        match meeting_curve(&ctx.on[0], &ctx.on[1], &p, ctx.tol, watch) {
            Some(k) => match known.iter_mut().find(|(b, _)| same_curve(b, &k, ctx.tol)) {
                Some((_, pts)) => pts.extend(p),
                None => known.push((k, p)),
            },
            None => other.push(p),
        }
    }
    if watch.stopped() {
        return;
    }
    for (k, pts) in watch.watched(&known) {
        known_edges(ctx, k, pts, (edges, vertices, made), faults, watch);
    }
    let chains: Vec<Vec<V3>> = watch.watched(other).flat_map(|p| walk(&p, ctx.reach, watch)).collect();
    chain_edges(ctx, chains, (edges, vertices, made), faults, watch);
}

/// Points in pieces: each point within `link` of another of its piece. Stopped: some.
fn pieces(p: &[V3], link: f64, watch: &Watch) -> Vec<Vec<V3>> {
    let mut held = watch.charge("an edge's points");
    let Some(cloud) = Cloud::new(p.to_vec(), vec![0; p.len()], link, watch, &mut held) else { return Vec::new() };
    let mut seen = vec![false; p.len()];
    let mut out = Vec::new();
    for s in watch.indices(p.len()) {
        if seen[s] {
            continue;
        }
        seen[s] = true;
        let mut piece = vec![p[s]];
        let mut k = 0;
        while k < piece.len() {
            let here = piece[k];
            cloud.around(here, 1, watch, |j| {
                let j = j as usize;
                if !seen[j] && norm(sub(p[j], here)) <= link {
                    seen[j] = true;
                    piece.push(p[j]);
                }
            });
            k += 1;
            if watch.ticks(1) {
                return out;
            }
        }
        out.push(piece);
    }
    out
}

/// Whether two known curves are one, within `tol`.
fn same_curve(a: &Curve, b: &Curve, tol: f64) -> bool {
    match (*a, *b) {
        (Curve::Line { at, dir }, Curve::Line { at: at2, dir: dir2 }) => {
            let d = sub(at2, at);
            norm(cross(dir, dir2)) <= 1e-9 && norm(sub(d, scale(dir, dot(d, dir)))) <= tol
        }
        (Curve::Circle { centre, axis, radius }, Curve::Circle { centre: c2, axis: a2, radius: r2 }) => {
            norm(sub(centre, c2)) <= tol && norm(cross(axis, a2)) <= 1e-9 && (radius - r2).abs() <= tol
        }
        _ => false,
    }
}

/// A frame round a circle's axis: its reference direction and the one square to it and the axis.
fn circle_frame(axis: V3) -> (V3, V3) {
    let r = perp(axis);
    (r, cross(axis, r))
}

/// Where a point lies along a known curve: a line's distance from its point, a circle's angle in [0, 2 pi).
fn param(k: &Curve, q: V3) -> f64 {
    match *k {
        Curve::Line { at, dir } => dot(sub(q, at), dir),
        Curve::Circle { centre, axis, .. } => {
            let (r, s) = circle_frame(axis);
            let d = sub(q, centre);
            dot(d, s).atan2(dot(d, r)).rem_euclid(std::f64::consts::TAU)
        }
    }
}

/// The point of a known curve at a parameter ([`param`]).
fn at_param(k: &Curve, t: f64) -> V3 {
    match *k {
        Curve::Line { at, dir } => add(at, scale(dir, t)),
        Curve::Circle { centre, axis, radius } => {
            let (r, s) = circle_frame(axis);
            let (sin, cos) = t.sin_cos();
            add(centre, scale(add(scale(r, cos), scale(s, sin)), radius))
        }
    }
}

/// The edges along a known branch: its corners (those of the pair within a reach of it) in order, each stretch between
/// two the contacts cover for half its length or more an edge; a circle no corner cuts whole, a closed edge from a
/// vertex of its own. Contacts running on a reach past the last corner of a line say a corner was not found.
fn known_edges(
    ctx: &PairCtx,
    k: &Curve,
    pts: &[V3],
    (edges, vertices, made): (&mut Vec<EdgeIn>, &mut Vec<V3>, &mut Vec<CornerMade>),
    faults: &mut Faults,
    watch: &Watch,
) {
    use std::f64::consts::TAU;
    let circle = matches!(k, Curve::Circle { .. });
    let radius = match *k {
        Curve::Circle { radius, .. } => radius.max(1e-300),
        Curve::Line { .. } => 1.0,
    };
    // along the curve, as lengths
    let along = |q: V3| param(k, q) * radius;
    let period = TAU * radius;
    let mut ts: Vec<f64> = watch.watched(pts).map(|&q| along(q)).collect();
    ts.sort_unstable_by(|a, b| a.total_cmp(b));
    let mut cs: Vec<(f64, usize)> = watch
        .watched(ctx.shared)
        .filter(|&&c| norm(sub(k.project(ctx.corners[c].at), ctx.corners[c].at)) <= ctx.reach)
        .map(|&c| (along(ctx.corners[c].at), c))
        .collect();
    cs.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    if watch.stopped() || ts.is_empty() {
        return;
    }
    let reach = ctx.reach;
    // how much of a stretch the contacts cover: the share of points along it, a reach apart or closer, with a contact
    // within a reach
    let covered = |t0: f64, t1: f64| -> f64 {
        let len = t1 - t0;
        let n = ((len / reach).ceil() as usize).clamp(3, 1 << 20);
        let mut hit = 0;
        for j in 0..n {
            if watch.ticks(1) {
                return 0.0;
            }
            let t = t0 + len * (j as f64 + 0.5) / n as f64;
            let t = if circle { t.rem_euclid(period) } else { t };
            let i = ts.partition_point(|&x| x < t);
            let near = |x: Option<&f64>| x.is_some_and(|&x| (x - t).abs() <= reach || (circle && period - (x - t).abs() <= reach));
            if near(ts.get(i)) || near(i.checked_sub(1).and_then(|i| ts.get(i))) || (circle && (near(ts.first()) || near(ts.last()))) {
                hit += 1;
            }
        }
        hit as f64 / n as f64
    };
    let emit = |from: (f64, usize), to: (f64, usize), cover: f64, edges: &mut Vec<EdgeIn>, vertices: &[V3], faults: &mut Faults| {
        let (x0, x1) = (vertices[from.1], vertices[to.1]);
        let how = if cover < 1.0 { How::Bridged } else { How::Closed };
        // the points along it: its ends and every reach or so between, on the curve
        let len = to.0 - from.0;
        let n = ((len / reach).ceil() as usize).clamp(2, 1 << 16);
        let mut p = vec![x0];
        for j in 1..n {
            p.push(at_param(k, (from.0 + len * j as f64 / n as f64) / radius));
        }
        p.push(x1);
        let closed_form = k.through(x0, x1, ctx.tol).and_then(|kk| known_curve(&kk, &p, watch));
        let (curve, how) = match closed_form {
            Some(c) => (Some(c), how),
            // its ends off the curve past the tolerance (a tangent's corners): through points on both surfaces
            None => (
                refine(&p, &ctx.on, ctx.tol, watch).and_then(|q| curve_through(&q, Some(&ctx.on), ctx.tol, watch)),
                if how == How::Closed { How::Contacts } else { how },
            ),
        };
        let mid = at_param(k, (from.0 + 0.5 * len) / radius);
        match curve {
            Some(curve) => edges.push(EdgeIn { faces: ctx.faces, start: from.1, end: to.1, curve, how, at: mid }),
            None => faults.add(|| "the surfaces of an edge's two faces do not meet along it".into(), Some(mid)),
        }
    };
    if cs.is_empty() {
        if !circle {
            faults.add(|| "two faces meet along a line no corner ends".into(), Some(at_param(k, ts[ts.len() / 2])));
            return;
        }
        let cover = covered(0.0, period);
        if cover < 0.5 {
            return;
        }
        // a closed edge from a vertex of its own, where the first contact is
        let v = vertices.len();
        vertices.push(at_param(k, ts[0] / radius));
        made.push(CornerMade { faces: ctx.faces.to_vec(), conditioning: f64::INFINITY });
        emit((ts[0], v), (ts[0] + period, v), cover, edges, vertices, faults);
        return;
    }
    if !circle {
        // contacts past the end corners by more than a reach: a corner not found there
        let (first, last) = (cs[0].0, cs[cs.len() - 1].0);
        let before = ts.iter().filter(|&&t| t < first - 2.0 * reach).count();
        let after = ts.iter().filter(|&&t| t > last + 2.0 * reach).count();
        let run = |sel: &dyn Fn(f64) -> bool| {
            ts.iter().copied().filter(|&t| sel(t)).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), t| (lo.min(t), hi.max(t)))
        };
        let (lo, _) = run(&|t| t < first - 2.0 * reach);
        let (_, hi) = run(&|t| t > last + 2.0 * reach);
        if before > 0 && first - lo > 3.0 * reach {
            faults.add(|| "two faces' contacts run on past the corner that ends their edge: a corner not found".into(), Some(at_param(k, lo)));
        }
        if after > 0 && hi - last > 3.0 * reach {
            faults.add(|| "two faces' contacts run on past the corner that ends their edge: a corner not found".into(), Some(at_param(k, hi)));
        }
    }
    let n = cs.len();
    let stretches = if circle { n } else { n - 1 };
    for i in 0..stretches {
        let from = cs[i];
        let to = if i + 1 < n { cs[i + 1] } else { (cs[0].0 + period, cs[0].1) };
        if to.0 - from.0 <= 0.0 && !(circle && n == 1) {
            continue;
        }
        let to = if circle && n == 1 { (from.0 + period, from.1) } else { to };
        let cover = covered(from.0, to.0);
        if cover >= 0.5 {
            emit(from, to, cover, edges, vertices, faults);
        }
    }
}

/// Points along a curve in order, walked from one end (the point farthest from the first) to the nearest point
/// ahead within two `reach`es, those within half a reach of each point passed taken with it; the points the walk left
/// walked again. Each walk of two points or more is a chain.
fn walk(p: &[V3], reach: f64, watch: &Watch) -> Vec<Vec<V3>> {
    let mut held = watch.charge("an edge's points");
    let Some(cloud) = Cloud::new(p.to_vec(), vec![0; p.len()], reach, watch, &mut held) else { return Vec::new() };
    let mut seen = vec![false; p.len()];
    let mut out = Vec::new();
    let mut cursor = 0;
    loop {
        while cursor < p.len() && seen[cursor] {
            cursor += 1;
            if watch.ticks(1) {
                return out;
            }
        }
        let first = cursor;
        if first >= p.len() {
            break;
        }
        // the far end from the first point left
        let start = cloud_far(&cloud, p, &seen, first, watch);
        let mut chain = vec![p[start]];
        let mut cur = start;
        let mut dir: Option<V3> = None;
        loop {
            if watch.ticks(1) {
                return out;
            }
            let here = p[cur];
            seen[cur] = true;
            // those here taken with it
            cloud.around(here, 1, watch, |j| {
                if norm(sub(p[j as usize], here)) <= 0.5 * reach {
                    seen[j as usize] = true;
                }
            });
            let mut best: Option<(f64, usize)> = None;
            cloud.around(here, 2, watch, |j| {
                let j = j as usize;
                if seen[j] {
                    return;
                }
                let d = sub(p[j], here);
                let len = norm(d);
                if !(len <= 2.0 * reach) || dir.is_some_and(|u| dot(d, u) <= 0.0) {
                    return;
                }
                if best.is_none_or(|(b, _)| len < b) {
                    best = Some((len, j));
                }
            });
            let Some((len, next)) = best else { break };
            dir = Some(scale(sub(p[next], here), 1.0 / len.max(1e-300)));
            chain.push(p[next]);
            cur = next;
        }
        if chain.len() >= 2 {
            out.push(chain);
        }
    }
    out
}

/// The point not yet seen farthest from point `from`, of those reached from it (an end of the curve it lies on).
fn cloud_far(cloud: &Cloud, p: &[V3], seen: &[bool], from: usize, watch: &Watch) -> usize {
    let mut reached = vec![from];
    let mut mark = vec![false; p.len()];
    mark[from] = true;
    let mut k = 0;
    while k < reached.len() {
        if watch.ticks(1) {
            break;
        }
        let here = p[reached[k]];
        cloud.around(here, 1, watch, |j| {
            let j = j as usize;
            if !mark[j] && !seen[j] && norm(sub(p[j], here)) <= cloud.cell {
                mark[j] = true;
                reached.push(j);
            }
        });
        k += 1;
    }
    reached.iter().copied().max_by(|&a, &b| norm(sub(p[a], p[from])).total_cmp(&norm(sub(p[b], p[from])))).unwrap_or(from)
}

/// The length along a polyline to its point nearest `x`, and how far `x` is from it.
fn along_chain(c: &[V3], x: V3) -> (f64, f64) {
    let mut best = (0.0, f64::INFINITY);
    let mut s = 0.0;
    for w in c.windows(2) {
        let d = sub(w[1], w[0]);
        let l = norm(d);
        let u = if l > 0.0 { (dot(sub(x, w[0]), d) / (l * l)).clamp(0.0, 1.0) } else { 0.0 };
        let q = add(w[0], scale(d, u));
        let e = norm(sub(x, q));
        if e < best.1 {
            best = (s + u * l, e);
        }
        s += l;
    }
    if c.len() == 1 {
        best = (0.0, norm(sub(x, c[0])));
    }
    best
}

/// A polyline's length.
fn chain_length(c: &[V3]) -> f64 {
    c.windows(2).map(|w| norm(sub(w[1], w[0]))).sum()
}

/// The edges along a pair's chains (its contacts in order where its curve is known in no closed form): chains whose
/// ends are at no corner joined end to end, nearest first (bridged across the gap); a chain whose two ends meet
/// closed; each cut at the corners on it (within a reach), its pieces between two corners edges through its points.
fn chain_edges(
    ctx: &PairCtx,
    mut chains: Vec<Vec<V3>>,
    (edges, vertices, made): (&mut Vec<EdgeIn>, &mut Vec<V3>, &mut Vec<CornerMade>),
    faults: &mut Faults,
    watch: &Watch,
) {
    let reach = ctx.reach;
    // the corners on a chain: (length along it, corner)
    let on_chain = |c: &[V3]| -> Vec<(f64, usize)> {
        let mut out: Vec<(f64, usize)> =
            ctx.shared.iter().map(|&k| (along_chain(c, ctx.corners[k].at), k)).filter(|(a, _)| a.1 <= reach).map(|(a, k)| (a.0, k)).collect();
        out.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        out
    };
    // an end loose: no corner within two reaches of it
    let loose = |c: &[V3], at_end: bool| -> bool {
        let len = chain_length(c);
        !on_chain(c).iter().any(|&(s, _)| if at_end { len - s <= 2.0 * reach } else { s <= 2.0 * reach })
    };
    let mut bridged = vec![false; chains.len()];
    // join loose ends, the nearest first
    loop {
        if watch.ticks(chains.len().max(1)) {
            return;
        }
        let mut best: Option<(f64, usize, bool, usize, bool)> = None;
        let ends: Vec<(usize, bool, V3)> = chains
            .iter()
            .enumerate()
            .flat_map(|(i, c)| {
                [(i, false), (i, true)].into_iter().filter(|&(_, e)| loose(c, e)).map(move |(i, e)| (i, e, if e { c[c.len() - 1] } else { c[0] }))
            })
            .collect();
        for (x, &(i, ei, pi)) in ends.iter().enumerate() {
            for &(j, ej, pj) in &ends[x + 1..] {
                if i == j && (chain_length(&chains[i]) <= 4.0 * reach) {
                    continue;
                }
                let d = norm(sub(pi, pj));
                if best.is_none_or(|b| d < b.0) {
                    best = Some((d, i, ei, j, ej));
                }
            }
        }
        let Some((_, i, ei, j, ej)) = best else { break };
        if i == j {
            // its two ends: closed, across the gap
            let first = chains[i][0];
            chains[i].push(first);
            bridged[i] = true;
            break;
        }
        // chain i's loose end to chain j's
        let mut a = std::mem::take(&mut chains[i]);
        let mut b = std::mem::take(&mut chains[j]);
        if !ei {
            a.reverse();
        }
        if ej {
            b.reverse();
        }
        a.extend(b);
        let (lo, hi) = (i.min(j), i.max(j));
        chains[lo] = a;
        chains.swap_remove(hi);
        bridged[lo] = true;
        bridged.swap_remove(hi);
    }
    for (c, &br) in watch.watched(chains.iter().zip(&bridged)) {
        let (Some(&first), Some(&last)) = (c.first(), c.last()) else { continue };
        let closed = norm(sub(first, last)) <= 2.0 * reach && chain_length(c) > 6.0 * reach;
        let cs = on_chain(c);
        let len = chain_length(c);
        let how = if br { How::Bridged } else { How::Contacts };
        // the points between two lengths along it, and the ends
        let emit = |from: (f64, usize), to: (f64, usize), wrap: bool, edges: &mut Vec<EdgeIn>, vertices: &[V3], faults: &mut Faults| {
            let (x0, x1) = (vertices[from.1], vertices[to.1]);
            let mut p = vec![x0];
            let mut s = 0.0;
            let mut mid = x0;
            let half = if wrap { 0.5 * (from.0 + to.0 + len) } else { 0.5 * (from.0 + to.0) };
            let between = |s: f64| {
                if wrap { s > from.0 + 0.25 * reach || s < to.0 - 0.25 * reach } else { s > from.0 + 0.25 * reach && s < to.0 - 0.25 * reach }
            };
            let mut tail = Vec::new();
            for (i, &q) in c.iter().enumerate() {
                if i > 0 {
                    s += norm(sub(q, c[i - 1]));
                }
                if (s - half).abs() <= reach {
                    mid = q;
                }
                if between(s) {
                    if wrap && s < to.0 { tail.push(q) } else { p.push(q) }
                }
            }
            p.extend(tail);
            p.push(x1);
            match refine(&p, &ctx.on, ctx.tol, watch).and_then(|q| curve_through(&q, Some(&ctx.on), ctx.tol, watch)) {
                Some(curve) => edges.push(EdgeIn { faces: ctx.faces, start: from.1, end: to.1, curve, how, at: mid }),
                None => faults.add(|| "the surfaces of an edge's two faces do not meet along it".into(), Some(mid)),
            }
        };
        if cs.is_empty() {
            if !closed {
                faults.add(|| "two faces meet along a curve no corner ends".into(), Some(c[c.len() / 2]));
                continue;
            }
            let v = vertices.len();
            vertices.push(first);
            made.push(CornerMade { faces: ctx.faces.to_vec(), conditioning: f64::INFINITY });
            emit((0.0, v), (len, v), false, edges, vertices, faults);
            continue;
        }
        if !closed {
            if loose(c, false) || loose(c, true) {
                faults.add(|| "two faces meet along a curve that ends at no corner".into(), Some(if loose(c, false) { first } else { last }));
                continue;
            }
            for w in cs.windows(2) {
                emit(w[0], w[1], false, edges, vertices, faults);
            }
        } else {
            let n = cs.len();
            for i in 0..n {
                let (from, to) = (cs[i], cs[(i + 1) % n]);
                emit(from, to, i + 1 == n, edges, vertices, faults);
            }
        }
    }
}

/// Each face's loops of (edge, run forward): its edges joined at their vertices, each loop turned so the face lies on
/// its left seen from where the face faces out (`sense`), as its border points say (`border`: the way into the face
/// from its point nearest each edge's middle). Faults: an edge's end at no other edge of the face, a face meeting
/// itself at a vertex, a loop whose side no point tells.
fn loops_of(
    nf: usize,
    edges: &[EdgeIn],
    (surfaces, sense): (&[On], &[bool]),
    (border, inward): (&Cloud, &[V3]),
    faults: &mut Faults,
    watch: &Watch,
) -> Vec<Vec<Vec<(usize, bool)>>> {
    let mut out: Vec<Vec<Vec<(usize, bool)>>> = vec![Vec::new(); nf];
    // each face's (vertex, edge, at its end)
    let mut ends: Vec<(usize, usize, usize, bool)> = Vec::with_capacity(4 * edges.len());
    for (e, x) in watch.watched(edges.iter().enumerate()) {
        for f in x.faces {
            ends.push((f, x.start, e, false));
            ends.push((f, x.end, e, true));
        }
    }
    ends.sort_unstable();
    let mut used = vec![false; ends.len()];
    // the other end at the same face and vertex
    let other = |k: usize| -> Option<usize> {
        let (f, v, ..) = ends[k];
        let lo = ends.partition_point(|x| (x.0, x.1) < (f, v));
        let hi = ends.partition_point(|x| (x.0, x.1) <= (f, v));
        (hi - lo == 2).then(|| if lo == k { lo + 1 } else { lo })
    };
    for s in watch.indices(ends.len()) {
        if used[s] {
            continue;
        }
        let (f, v, e, _) = ends[s];
        let count = ends.partition_point(|x| (x.0, x.1) <= (f, v)) - ends.partition_point(|x| (x.0, x.1) < (f, v));
        if count != 2 {
            faults.add(
                || {
                    if count < 2 {
                        "a face's edge ends where no other of its edges does: its loop does not close".into()
                    } else {
                        "a face meets itself at a vertex".into()
                    }
                },
                edges.get(e).map(|x| x.at),
            );
            used[s] = true;
            continue;
        }
        // walk the loop from this end: leave the vertex along edge e
        let mut lp: Vec<(usize, bool)> = Vec::new();
        let mut k = s;
        loop {
            if watch.ticks(1) {
                return out;
            }
            used[k] = true;
            let (_, _, e, at_end) = ends[k];
            // leaving by its start runs it forward
            let forward = !at_end;
            lp.push((e, forward));
            // its far end
            let far = (f, if forward { edges[e].end } else { edges[e].start }, e, forward);
            let lo = ends.partition_point(|x| *x < far);
            if ends.get(lo) != Some(&far) {
                break;
            }
            used[lo] = true;
            let Some(next) = other(lo) else {
                faults.add(|| "a face's edge ends where no other of its edges does: its loop does not close".into(), Some(edges[e].at));
                break;
            };
            if next == s || used[next] {
                break;
            }
            k = next;
        }
        // its side: the face's facets near each edge's middle, left of it seen from outside
        let mut vote = 0.0;
        for &(e, forward) in &lp {
            let x = &edges[e];
            let (m, tangent) = middle(&x.curve, x.at, watch);
            let t = if forward { tangent } else { scale(tangent, -1.0) };
            let n = scale(surfaces[f].normal(m), if sense[f] { 1.0 } else { -1.0 });
            let left = cross(n, t);
            let mut best: Option<(f64, V3)> = None;
            border.around(m, 2, watch, |i| {
                let i = i as usize;
                if border.face[i] as usize != f {
                    return;
                }
                let d = norm(sub(border.points[i], m));
                if best.is_none_or(|b| d < b.0) {
                    best = Some((d, inward.get(i).copied().unwrap_or_default()));
                }
            });
            if let Some((_, way)) = best {
                vote += dot(way, left).signum();
            }
        }
        if vote == 0.0 {
            faults.add(|| "no facet of a face near its edges tells which side of them it lies".into(), lp.first().map(|&(e, _)| edges[e].at));
        }
        if vote < 0.0 {
            lp.reverse();
            for x in &mut lp {
                x.1 = !x.1;
            }
        }
        out[f].push(lp);
    }
    // each edge run once each way by its two faces
    let mut runs: Vec<[u8; 2]> = vec![[0; 2]; edges.len()];
    for lps in watch.watched(&out) {
        for &(e, fw) in lps.iter().flatten() {
            if let Some(r) = runs.get_mut(e) {
                r[usize::from(fw)] += 1;
            }
        }
    }
    for (e, r) in watch.watched(runs.iter().enumerate()) {
        if *r != [1, 1] {
            faults.add(
                || "an edge its two faces run the same way: a face facing the wrong way, or its loop the wrong way round".into(),
                Some(edges[e].at),
            );
        }
    }
    out
}

/// A curve's point nearest its middle `at` as drawn, and its unit tangent there (run from its start).
fn middle(c: &EdgeCurve, at: V3, watch: &Watch) -> (V3, V3) {
    let end = match c {
        EdgeCurve::Line { origin, dir, length } => add(*origin, scale(*dir, *length)),
        EdgeCurve::Circle { frame, radius } => add(frame.origin, scale(frame.ref_dir, *radius)),
        EdgeCurve::BSpline { control, .. } => control.last().copied().unwrap_or(at),
    };
    let p = c.drawn(end, watch);
    let mut best = (f64::INFINITY, at, [1.0, 0.0, 0.0]);
    for w in p.windows(2) {
        let q = scale(add(w[0], w[1]), 0.5);
        let d = norm(sub(q, at));
        if d < best.0 && norm(sub(w[1], w[0])) > 0.0 {
            best = (d, q, normalize(sub(w[1], w[0])));
        }
    }
    (best.1, best.2)
}

/// The shells (the faces joined through their edges), each face's (shell, body), and how many bodies. A shell
/// enclosing a negative volume (its facets turned as its faces face) is a void of the body whose shell holds it, the
/// smallest; one no shell holds is a body given inside out, turned (its faces' senses and loops).
#[allow(clippy::type_complexity)] // the shells, each face's place, the bodies
fn shells_of(
    mesh: &Mesh,
    faces: &[FaceIn],
    edges: &[EdgeIn],
    (sense, loops): (&mut [bool], &mut [Vec<Vec<(usize, bool)>>]),
    watch: &Watch,
) -> (Vec<Shell>, Vec<(usize, usize)>, usize) {
    let nf = faces.len();
    let mut parent: Vec<usize> = (0..nf).collect();
    let root = |parent: &mut Vec<usize>, mut i: usize| {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    };
    for e in watch.watched(edges) {
        let (a, b) = (root(&mut parent, e.faces[0]), root(&mut parent, e.faces[1]));
        if a != b {
            parent[a.max(b)] = a.min(b);
        }
    }
    let mut shell_of = vec![NONE; nf];
    let mut members: Vec<Vec<usize>> = Vec::new();
    for f in watch.indices(nf) {
        let r = root(&mut parent, f);
        if shell_of[r] == NONE {
            shell_of[r] = members.len();
            members.push(Vec::new());
        }
        shell_of[f] = shell_of[r];
        members[shell_of[f]].push(f);
    }
    if watch.stopped() {
        return (Vec::new(), Vec::new(), 0);
    }
    // each facet turned as its face faces out
    let out_sign = |f: usize, t: usize, sense: &[bool]| -> f64 {
        let n = mesh.normals.get(t).copied().unwrap_or_default();
        let c = mesh.centroids.get(t).copied().unwrap_or_default();
        let s = faces[f].on.normal(c);
        let along = dot(n, s) * if sense[f] { 1.0 } else { -1.0 };
        if along >= 0.0 { 1.0 } else { -1.0 }
    };
    let volume = |m: &[usize], sense: &[bool]| -> f64 {
        let o = m.first().and_then(|&f| faces[f].tris.first()).map_or([0.0; 3], |&t| mesh.corner(t, 0));
        let mut v = 0.0;
        for &f in m {
            for &t in watch.watched(&faces[f].tris) {
                let [a, b, c] = [0, 1, 2].map(|k| sub(mesh.corner(t, k), o));
                v += out_sign(f, t, sense) * dot(a, cross(b, c)) / 6.0;
            }
        }
        v
    };
    let mut vol: Vec<f64> = members.iter().map(|m| volume(m, sense)).collect();
    // the winding of shell `s`'s facets round `p`
    let winding = |s: usize, p: V3, sense: &[bool]| -> f64 {
        let mut w = 0.0;
        for &f in &members[s] {
            for &t in watch.watched(&faces[f].tris) {
                let [a, b, c] = [0, 1, 2].map(|k| sub(mesh.corner(t, k), p));
                let (la, lb, lc) = (norm(a), norm(b), norm(c));
                let den = la * lb * lc + dot(a, b) * lc + dot(b, c) * la + dot(c, a) * lb;
                w += out_sign(f, t, sense) * 2.0 * dot(a, cross(b, c)).atan2(den);
            }
        }
        w / (4.0 * std::f64::consts::PI)
    };
    let probe = |s: usize| members[s].first().and_then(|&f| faces[f].tris.first()).and_then(|&t| mesh.centroids.get(t).copied()).unwrap_or_default();
    let ns = members.len();
    // the shells holding a negative one
    let mut holder = vec![NONE; ns];
    for s in watch.indices(ns) {
        if vol[s] >= 0.0 {
            continue;
        }
        let p = probe(s);
        let mut best: Option<(f64, usize)> = None;
        for (o, &v) in vol.iter().enumerate() {
            if watch.ticks(1) {
                break;
            }
            if o == s || v <= 0.0 {
                continue;
            }
            if winding(o, p, sense).abs() > 0.5 && best.is_none_or(|b| v < b.0) {
                best = Some((v, o));
            }
        }
        match best {
            Some((_, o)) => holder[s] = o,
            None => {
                // inside out: turned
                for &f in &members[s] {
                    sense[f] = !sense[f];
                    for lp in &mut loops[f] {
                        lp.reverse();
                        for x in lp.iter_mut() {
                            x.1 = !x.1;
                        }
                    }
                }
                vol[s] = -vol[s];
            }
        }
    }
    // bodies: the outer shells in order, each with its voids after it
    let mut body_of = vec![NONE; ns];
    let mut bodies = 0;
    for s in 0..ns {
        if holder[s] == NONE {
            body_of[s] = bodies;
            bodies += 1;
        }
    }
    let mut shells = Vec::with_capacity(ns);
    let mut index = vec![NONE; ns];
    for s in 0..ns {
        if holder[s] == NONE {
            index[s] = shells.len();
            shells.push(Shell { body: body_of[s], void: false });
            for v in 0..ns {
                if holder[v] == s {
                    index[v] = shells.len();
                    shells.push(Shell { body: body_of[s], void: true });
                }
            }
        }
    }
    let place: Vec<(usize, usize)> = (0..nf)
        .map(|f| {
            let at = index.get(shell_of[f]).copied().unwrap_or(NONE);
            (at, shells.get(at).map_or(NONE, |s| s.body))
        })
        .collect();
    (shells, place, bodies)
}
