//! JOINING: neighbouring groups that one surface holds are one face split in painting, and become one group
//! carrying that surface (not in the studio). The surfaces tried are each group's own fit, the joint fit of groups
//! that repeat round an axis (a gear's teeth: such copies often lie on one surface of revolution about it), and the
//! fit of a sliver with its neighbour. A group lies on a surface when it fits it about as well as its own fit.

use super::fit::fit_region_as;
use super::geom::*;
use super::grow::tolerances;
use super::mesh::Mesh;
use super::on_surface::{faces_along, fit_on, worst_distance};
use super::paint::Group;
use super::par::par_map;
use super::scaffold::{Outcome, Step, Trace, built};
use super::surface::{Kind, Surface};
use super::watch::Watch;
use std::collections::BTreeSet;

/// A group lies on a surface when every vertex is within this many times its own fit's largest deviation of it (it
/// fits the shared surface about as well as its own), and never less than the tolerance (Mesh::exact); but never past
/// the bar of its own verdict (deviation.rs), so sharing a surface never turns a group from on its surface to
/// doubtful, or doubtful to likely wrong.
pub const ON_FACTOR: f64 = 4.0;
/// Lengths (x the diagonal) and angles (radians) within which two surfaces are copies about an axis.
pub const COPY_LEN: f64 = 1e-3;
pub const COPY_ANGLE: f64 = 0.5 * std::f64::consts::PI / 180.0;
/// Copies of one surface round an axis, at least this many, are fitted jointly as a candidate.
pub const COPIES_MIN: usize = 3;
/// Axes tried for copies: those of this many of the part's largest coaxial families of cylinders, cones and tori.
pub const COPY_AXES: usize = 5;

/// faces_along, allowing for a coarse mesh of a small radius: a facet with its corners on a curved surface faces
/// within the surface's normals at its corners, so it tilts from the normal at its centroid by up to the widest angle
/// between them, which on a small hole a few facets round (or a facet skewed along the axis) is past growth's
/// angle; each facet may
/// tilt that far, up to MAX_CHORD_TILT (a flat cap triangulated from its rim faces 90 degrees off and stays out).
/// Only for a group painted as the surface's type, or exactly on it (lies_on): elsewhere, on coarse gears, it lets
/// wrong surfaces through (a coarse gear's flanks). `base` is growth's angle (radians: grow_angle).
pub(crate) fn faces_along_coarse(tris: &[usize], mesh: &Mesh, s: &Surface, base: f64, watch: &Watch) -> bool {
    watch.watched(tris).all(|&t| {
        if mesh.degenerate[t] {
            return true;
        }
        let c = mesh.centroids[t];
        // the widest angle between the surface's normals at the corners
        let n = [0, 1, 2].map(|k| s.normal(mesh.corner(t, k)));
        let spread = (0..3).map(|k| dot(n[k], n[(k + 1) % 3]).clamp(-1.0, 1.0).acos()).fold(0.0, f64::max);
        let tilt = base.max(spread).min(MAX_CHORD_TILT.to_radians());
        dot(mesh.normals[t], s.normal(c)).abs() >= tilt.cos()
    })
}

/// Growth's angle (radians; grow::tolerances), the least faces_along_coarse lets a facet tilt.
fn grow_angle(mesh: &Mesh) -> f64 {
    tolerances(mesh).1.acos()
}

/// The most a facet may tilt from a curved surface it lies on (faces_along), in degrees.
const MAX_CHORD_TILT: f64 = 45.0;

/// The tolerance for a group whose own fit is off by `own` (NaN: no fit).
fn on_tol(own: f64, mesh: &Mesh) -> f64 {
    let own = if own.is_finite() { own } else { 0.0 };
    let tol = (ON_FACTOR * own).max(mesh.exact());
    let bar = [mesh.on_rel, super::deviation::doubt_rel(mesh.on_rel)].into_iter().map(|b| b * mesh.diagonal).find(|&b| own <= b);
    bar.map_or(tol, |b| tol.min(b))
}

fn parallel(a: V3, b: V3, angle: f64) -> bool {
    dot(a, b).abs() >= angle.cos()
}

/// A surface described about a candidate axis: what a rotation about the axis keeps (shape, the height and distance
/// of a reference point, a direction in the cylindrical frame there). None when the surface is symmetric about it.
struct Placed {
    kind: Kind,
    shape: Vec<f64>,
    z: f64,
    r: f64,
    /// (axial, radial, tangential) components; flippable for planes, cylinders and tori.
    dir: Option<(V3, bool)>,
}

fn place(s: &Surface, p: V3, a: V3, len: f64, angle: f64) -> Option<Placed> {
    let (q, d, flip, shape): (V3, Option<V3>, bool, Vec<f64>) = match *s {
        Surface::Plane { origin, normal } => (sub(p, scale(normal, dot(sub(p, origin), normal))), Some(normal), true, vec![]),
        Surface::Cylinder { axis, point, radius } => {
            let b = dot(axis, a);
            let w = sub(point, p);
            let q = if 1.0 - b * b < 1e-12 {
                add(point, scale(axis, -dot(w, axis)))
            } else {
                // the cylinder's axis point nearest the line
                let t = (b * dot(a, w) - dot(axis, w)) / (1.0 - b * b);
                add(point, scale(axis, t))
            };
            (q, Some(axis), true, vec![radius])
        }
        Surface::Cone { axis, apex, half_angle } => (apex, Some(axis), false, vec![half_angle]),
        Surface::Sphere { center, radius } => (center, None, false, vec![radius]),
        Surface::Torus { axis, center, major, minor } => (center, Some(axis), true, vec![major, minor]),
    };
    let w = sub(q, p);
    let z = dot(w, a);
    let rv = sub(w, scale(a, z));
    let r = norm(rv);
    let e_r = if r > len {
        scale(rv, 1.0 / r)
    } else {
        let d = d?;
        let perp = sub(d, scale(a, dot(d, a)));
        if norm(perp) < angle.sin() {
            return None;
        }
        normalize(perp)
    };
    let e_t = cross(a, e_r);
    Some(Placed { kind: s.kind(), shape, z, r: if r > len { r } else { 0.0 }, dir: d.map(|d| ([dot(d, a), dot(d, e_r), dot(d, e_t)], flip)) })
}

fn same_placed(x: &Placed, y: &Placed, len: f64, angle: f64) -> bool {
    if x.kind != y.kind || (x.z - y.z).abs() > len || (x.r - y.r).abs() > len {
        return false;
    }
    let shape_tol = if x.kind == Kind::Cone { angle } else { len };
    if x.shape.iter().zip(&y.shape).any(|(a, b)| (a - b).abs() > shape_tol) {
        return false;
    }
    match (x.dir, y.dir) {
        (None, None) => true,
        (Some((u, flip)), Some((v, _))) => {
            let close = |v: V3| (0..3).all(|i| (u[i] - v[i]).abs() <= angle);
            close(v) || (flip && close(neg(v)))
        }
        _ => false,
    }
}

/// Candidate axes: lines shared by the part's cylinders, cones and tori, largest families by area first.
fn copy_axes(groups: &[Group], mesh: &Mesh, len: f64, angle: f64, watch: &Watch) -> Vec<(V3, V3)> {
    let mut lines: Vec<(V3, V3, f64)> = Vec::new();
    for g in watch.watched(groups) {
        let Some(f) = g.fit else { continue };
        let (axis, point) = match f.surface {
            Surface::Cylinder { axis, point, .. } => (axis, point),
            Surface::Cone { axis, apex, .. } => (axis, apex),
            Surface::Torus { axis, center, .. } => (axis, center),
            _ => continue,
        };
        let area: f64 = watch.watched(&g.tris).map(|&t| mesh.areas[t]).sum();
        let found = watch.watched(lines.iter_mut()).find(|(a, p, _)| {
            let d = sub(point, *p);
            parallel(*a, axis, angle) && norm(sub(d, scale(*a, dot(d, *a)))) <= len
        });
        match found {
            Some(l) => l.2 += area,
            None => lines.push((normalize(axis), point, area)),
        }
    }
    let mut order: Vec<usize> = watch.indices(lines.len()).collect();
    order.sort_by(|&i, &j| cmp_f64(lines[j].2, lines[i].2).then(i.cmp(&j)));
    order.into_iter().take(COPY_AXES).map(|i| (lines[i].0, lines[i].1)).collect()
}

/// Sets of typed groups that are copies of one surface round one of the part's axes.
fn copy_sets(groups: &[Group], mesh: &Mesh, watch: &Watch) -> Vec<Vec<usize>> {
    let (len, angle) = (COPY_LEN * mesh.diagonal, COPY_ANGLE);
    let mut sets = Vec::new();
    for (a, p) in copy_axes(groups, mesh, len, angle, watch) {
        let placed: Vec<Option<Placed>> = watch.watched(groups).map(|g| g.fit.and_then(|f| place(&f.surface, p, a, len, angle))).collect();
        // stopped: placed may be short
        if watch.stopped() {
            break;
        }
        let mut taken = vec![false; groups.len()];
        for i in watch.indices(groups.len()) {
            let Some(x) = &placed[i] else { continue };
            if taken[i] {
                continue;
            }
            let copies: Vec<usize> =
                watch.watched(i..groups.len()).filter(|&j| !taken[j] && placed[j].as_ref().is_some_and(|y| same_placed(x, y, len, angle))).collect();
            if copies.len() >= COPIES_MIN {
                for &j in watch.watched(&copies) {
                    taken[j] = true;
                }
                sets.push(copies);
            }
        }
    }
    sets
}

/// The simplest primitive that holds every vertex of `tris` within the tolerance of members of deviation `own`.
fn joint_fit(tris: &[usize], mesh: &Mesh, own: f64, watch: &Watch) -> Option<(Surface, f64)> {
    let tol = on_tol(own, mesh);
    // a large set is fitted first on a sample spread over it (every k-th facet): a kind whose fit does not hold the
    // sample holds the whole no better, and is not fitted on it
    let step = tris.len().div_ceil(JOINT_SAMPLE).max(1);
    let sample: Vec<usize> = if step > 1 { watch.watched(tris.iter().step_by(step)).copied().collect() } else { Vec::new() };
    Kind::ALL.into_iter().find_map(|k| {
        if step > 1 {
            let f = fit_region_as(k, &sample, mesh, watch)?;
            let held = worst_distance(&sample, mesh, &f.surface, tol, watch) <= tol && faces_along(&sample, mesh, &f.surface, watch);
            if !held {
                return None;
            }
        }
        let f = fit_region_as(k, tris, mesh, watch)?;
        let d = worst_distance(tris, mesh, &f.surface, tol, watch);
        (d <= tol && faces_along(tris, mesh, &f.surface, watch)).then_some((f.surface, d))
    })
}

/// How many facets a joint fit is tried on first (joint_fit).
const JOINT_SAMPLE: usize = 128;

/// Candidate surfaces: each group's fit, then each set of copies' joint fit.
fn candidates(mesh: &Mesh, groups: &[Group], watch: &Watch, trace: &Trace) -> Vec<Surface> {
    let mut out: Vec<Surface> = watch.watched(groups).filter_map(|g| g.fit.map(|f| f.surface)).collect();
    let sets = copy_sets(groups, mesh, watch);
    let fits = par_map(sets.len(), |i| {
        if watch.cancelled() {
            return None;
        }
        let tris: Vec<usize> = watch.watched(sets[i].iter().flat_map(|&m| groups[m].tris.iter().copied())).collect();
        let own = watch.watched(&sets[i]).map(|&m| groups[m].max_deviation).fold(0.0, f64::max);
        joint_fit(&tris, mesh, own, watch).map(|(s, _)| (s, tris))
    });
    for (i, (s, tris)) in watch.watched(fits.into_iter().enumerate()).filter_map(|(i, f)| Some((i, f?))) {
        trace.record(|| {
            let what = format!("{} fitted on {} copies round an axis, a candidate", s.kind().name(), sets[i].len());
            built(Step::Joining, s, &tris, what, Outcome::Held)
        });
        out.push(s);
    }
    out
}

/// A group of at most this many facets is a sliver: too few to pin its surface down by itself; and how many of a
/// neighbour's facets nearest it a sliver is fitted with.
const SLIVER_FACETS: usize = 4;
const SLIVER_REACH: usize = 64;

/// join_neighbours' candidates from slivers: a sliver's own fit is whatever its few facets happen to give (a cone's
/// strip with a few vertices inside a fillet's arc fits a torus no one else is on). A sliver of a richer type than a
/// curved neighbour, off the neighbour's own surface, holds what the neighbour's facets lack: vertices off it, so the
/// surface they share is that of the two together, of the sliver's type. (A plane neighbour is left out: a curved
/// strip off a plane is the ordinary crease between them, everywhere on a coarse curved part, and a plane's facets
/// that are a curve's chords are left to the votes.) For each such sliver and neighbour it
/// touches (`touching`, pairs), the fit of the sliver with the neighbour's facets nearest it (up to SLIVER_REACH,
/// grown from the sliver), when it holds both groups whole exactly (Mesh::exact).
fn sliver_candidates<'a>(
    mesh: &Mesh,
    groups: &[Group],
    owner: &[i64],
    touching: impl Iterator<Item = &'a (usize, usize)>,
    watch: &Watch,
    trace: &Trace,
) -> Vec<Surface> {
    let tol = mesh.exact();
    let pairs: Vec<(usize, usize)> = watch
        .watched(touching)
        .flat_map(|&(a, b)| [(a, b), (b, a)])
        .filter(|&(a, b)| {
            groups[a].tris.len() <= SLIVER_FACETS
                && groups[a].kind.zip(groups[b].kind).is_some_and(|(ka, kb)| kb != Kind::Plane && ka as usize > kb as usize)
                && !groups[b].fit.is_some_and(|f| worst_distance(&groups[a].tris, mesh, &f.surface, tol, watch) <= tol)
        })
        .collect();
    let fits = par_map(pairs.len(), |i| {
        if watch.cancelled() {
            return None;
        }
        let (a, b) = pairs[i];
        // the sliver and the neighbour's facets nearest it
        let mut near: Vec<usize> = groups[a].tris.clone();
        let mut seen: BTreeSet<usize> = near.iter().copied().collect();
        let mut k = 0;
        while k < near.len() && near.len() < groups[a].tris.len() + SLIVER_REACH {
            for e in &mesh.adjacency[near[k]] {
                if owner[e.neighbor] == b as i64 && seen.insert(e.neighbor) {
                    near.push(e.neighbor);
                }
            }
            k += 1;
        }
        let s = groups[a].kind.and_then(|k| fit_region_as(k, &near, mesh, watch))?.surface;
        let ok = worst_distance(&groups[a].tris, mesh, &s, tol, watch) <= tol && worst_distance(&groups[b].tris, mesh, &s, tol, watch) <= tol;
        Some((s, near, ok))
    });
    let mut out = Vec::new();
    for (i, (s, near, ok)) in watch.watched(fits.into_iter().enumerate()).filter_map(|(i, f)| Some((i, f?))) {
        trace.record(|| {
            let (a, b) = pairs[i];
            let what = format!(
                "{} fitted on a sliver of {} facets with {} of the {} beside it, a candidate",
                s.kind().name(),
                groups[a].tris.len(),
                near.len() - groups[a].tris.len(),
                groups[b].kind.map_or("group", |k| k.name())
            );
            built(Step::Joining, s, &near, what, if ok { Outcome::Held } else { Outcome::Missed })
        });
        if ok {
            out.push(s);
        }
    }
    out
}

/// A group lies on a surface: every vertex within its tolerance (on_tol), every facet facing along it. A group whose
/// own fit is likely wrong (past deviation::doubt_rel) gets no tolerance from it: it lies on a surface only exactly (within the
/// tolerance, Mesh::exact), as a piece of a neighbour's face painted with the wrong type does. A group with every
/// vertex exactly on it may face along it as a coarse mesh does, whatever its type: the pieces of an octagonal hole
/// painted as tori and planes.
/// `base` is growth's angle (grow_angle).
fn lies_on(g: &Group, s: &Surface, mesh: &Mesh, base: f64, watch: &Watch) -> bool {
    let exact = mesh.exact();
    let tol = if g.max_deviation > super::deviation::doubt_rel(mesh.on_rel) * mesh.diagonal { exact } else { on_tol(g.max_deviation, mesh) };
    // within the exact tolerance already when that is the tolerance
    !g.tris.is_empty()
        && worst_distance(&g.tris, mesh, s, tol, watch) <= tol
        && (faces_along(&g.tris, mesh, s, watch)
            || ((g.kind == Some(s.kind()) || tol == exact || worst_distance(&g.tris, mesh, s, exact, watch) <= exact)
                && faces_along_coarse(&g.tris, mesh, s, base, watch)))
}

/// For each candidate, the groups lying on it.
fn holdings(mesh: &Mesh, groups: &[Group], candidates: &[Surface], watch: &Watch) -> Vec<Vec<usize>> {
    let base = grow_angle(mesh);
    par_map(candidates.len(), |c| {
        if watch.cancelled() {
            return Vec::new();
        }
        watch.indices(groups.len()).filter(|&g| lies_on(&groups[g], &candidates[c], mesh, base, watch)).collect()
    })
}

/// Neighbouring groups (sharing mesh edges below the surface type's crease) that one surface holds are one face
/// split in painting, and become one group carrying that surface. The surfaces tried are the candidates (each
/// group's fit, the joint fit of groups repeating round an axis, a sliver's with its neighbour), and a group lies on
/// one when its vertices are within on_tol of it and its facets face along it (lies_on). Neighbours join only with one verdict on the surface (on it with on
/// it, doubtful with doubtful): a group's verdict is its farthest corner's, and a doubtful neighbour must not take a
/// good face's area with it. The candidate whose joinable neighbours hold the most area joins them first, then the
/// next. Returns the groups, renumbered (a joined group takes its first member's place), with `owner` updated, and
/// how many groups were joined into another.
/// Each candidate fitted, and each join made, is recorded in `trace`.
pub fn join_neighbours(mesh: &Mesh, groups: Vec<Group>, owner: &mut [i64], watch: &Watch, trace: &Trace) -> (Vec<Group>, usize) {
    let n = groups.len();
    // touching groups, with the steepest edge between them
    let mut steepest: std::collections::BTreeMap<(usize, usize), f64> = Default::default();
    for (a, g) in watch.watched(groups.iter().enumerate()) {
        for &t in watch.watched(&g.tris) {
            for e in &mesh.adjacency[t] {
                let o = owner[e.neighbor];
                if o >= 0 && o as usize != a {
                    let key = (a.min(o as usize), a.max(o as usize));
                    let s = steepest.entry(key).or_insert(0.0);
                    *s = s.max(e.angle);
                }
            }
        }
    }
    if steepest.is_empty() {
        return (groups, 0);
    }
    let area: Vec<f64> = watch.watched(&groups).map(|g| watch.watched(&g.tris).map(|&t| mesh.areas[t]).sum()).collect();
    // stopped: what was gathered may be short
    if watch.stopped() {
        return (groups, 0);
    }
    let mut candidates = candidates(mesh, &groups, watch, trace);
    candidates.extend(sliver_candidates(mesh, &groups, owner, steepest.keys(), watch, trace));
    let holds = holdings(mesh, &groups, &candidates, watch);
    let class = |g: &Group, s: &Surface| {
        let d = worst_distance(&g.tris, mesh, s, f64::INFINITY, watch) / mesh.diagonal;
        if d <= mesh.on_rel {
            0u8
        } else if d <= super::deviation::doubt_rel(mesh.on_rel) {
            1
        } else {
            2
        }
    };
    // each group's touching groups, with the steepest edge between them (steepest, both ways)
    let mut touching: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
    for (&(a, b), &angle) in watch.watched(steepest.iter()) {
        touching[a].push((b, angle));
        touching[b].push((a, angle));
    }
    // the touching pieces (two groups or more) of the free groups a candidate holds
    let pieces = |c: usize, free: &[bool]| -> Vec<Vec<usize>> {
        let s = candidates[c];
        let crease = super::grow::crease_for(mesh, s.kind());
        let members: Vec<usize> = watch.watched(&holds[c]).copied().filter(|&g| free[g]).collect();
        if members.len() < 2 {
            return Vec::new();
        }
        let cls: Vec<u8> = watch.map(&members, |&g| class(&groups[g], &s));
        // the members joined, by their places in `members`: each with the members it touches (its touching groups,
        // not every other member: a candidate may hold a thousand groups, and this runs for every candidate each round)
        let place: std::collections::HashMap<usize, usize> = watch.watched(members.iter().enumerate()).map(|(i, &g)| (g, i)).collect();
        let mut rep: Vec<usize> = watch.indices(members.len()).collect();
        // stopped: cls, place and rep may be short
        if watch.stopped() {
            return Vec::new();
        }
        for (i, &a) in watch.watched(members.iter().enumerate()) {
            for &(b, angle) in watch.watched(&touching[a]) {
                let Some(&j) = place.get(&b) else { continue };
                if j > i && angle < crease && cls[i] == cls[j] {
                    let (ri, rj) = (find(&mut rep, i, watch), find(&mut rep, j, watch));
                    rep[ri.max(rj)] = ri.min(rj);
                }
            }
        }
        let mut by_root: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
        for (i, &g) in watch.watched(members.iter().enumerate()) {
            by_root.entry(find(&mut rep, i, watch)).or_default().push(g);
        }
        watch.watched(by_root.into_values()).filter(|p| p.len() >= 2).collect()
    };
    let mut free = vec![true; n];
    let mut joins: Vec<(Vec<usize>, Surface)> = Vec::new();
    while !watch.cancelled() {
        let mut best: Option<(f64, usize, Vec<Vec<usize>>)> = None;
        for c in watch.indices(candidates.len()) {
            let p = pieces(c, &free);
            let a: f64 = watch.watched(p.iter().flatten()).map(|&g| area[g]).sum();
            if a > 0.0 && best.as_ref().is_none_or(|(b, _, _)| a > *b) {
                best = Some((a, c, p));
            }
        }
        let Some((_, c, p)) = best else { break };
        for piece in watch.watched(p) {
            for &g in watch.watched(&piece) {
                free[g] = false;
            }
            joins.push((piece, candidates[c]));
        }
    }
    if joins.is_empty() {
        return (groups, 0);
    }
    let joined = watch.watched(&joins).map(|(p, _)| p.len() - 1).sum();
    // each group's join (by its piece's first member)
    let mut join_of: Vec<Option<usize>> = vec![None; n];
    for (j, (piece, _)) in watch.watched(joins.iter().enumerate()) {
        for &g in watch.watched(piece) {
            join_of[g] = Some(j);
        }
    }
    let mut slots: Vec<Option<Group>> = watch.watched(groups).map(Some).collect();
    // stopped: slots may be short (the groups are given back empty: the caller checks the watch)
    if watch.stopped() {
        return (Vec::new(), 0);
    }
    let mut out = Vec::new();
    for r in watch.indices(n) {
        let mut g = match join_of[r] {
            None => match slots[r].take() {
                Some(g) => g,
                None => continue,
            },
            Some(j) if joins[j].0[0] != r => continue,
            Some(j) => {
                let (piece, candidate) = &joins[j];
                let members: Vec<Group> = watch.watched(piece).filter_map(|&m| slots[m].take()).collect();
                let mut tris: Vec<usize> = watch.watched(members.iter().flat_map(|m| m.tris.iter().copied())).collect();
                tris.sort_unstable();
                let surface = candidate;
                trace.record(|| {
                    let what = format!("{} groups joined on one {}", piece.len(), surface.kind().name());
                    built(Step::Joining, *surface, &tris, what, Outcome::Taken)
                });
                let Some(largest) = members.iter().max_by_key(|m| m.tris.len()) else { continue };
                let (fit, max_deviation) = fit_on(&tris, mesh, surface, watch);
                Group {
                    tol: None,
                    id: 0,
                    painted: largest.painted,
                    kind: Some(surface.kind()),
                    fit: Some(fit),
                    max_deviation,
                    typed_by: "joined: neighbours on one surface",
                    tris,
                }
            }
        };
        g.id = out.len();
        for &t in watch.watched(&g.tris) {
            owner[t] = g.id as i64;
        }
        out.push(g);
    }
    (out, joined)
}

/// Union-find root, halving the path on the way (which root a set has depends on its unions only). An index out of
/// `parent` is its own root.
pub(crate) fn find(parent: &mut [usize], mut i: usize, watch: &Watch) -> usize {
    while let Some(&p) = parent.get(i) {
        if p == i || watch.ticks(1) {
            break;
        }
        let up = parent.get(p).copied().unwrap_or(p);
        if let Some(x) = parent.get_mut(i) {
            *x = up;
        }
        i = p;
    }
    i
}
