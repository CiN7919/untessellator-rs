//! VALIDATOR: checks a painted part for what is wrong besides deviation. Each issue is a bug (the painting
//! contradicts itself) or a warning (it is probably not what a CAD model has). Deviation is measured by
//! measurements.rs; its likely-wrong groups are reported here too, so one list holds everything to look at.
//!
//! Bugs:
//! - `owner`: a facet's owner and its group's facet list disagree, or a facet is in two groups.
//!
//! Warnings:
//! - `unpainted`: facets in no group.
//! - `split`: a group in pieces that share no edge (a CAD face is one piece).
//! - `sliver`: a group of at most SLIVER facets.
//! - `single-facet`: a group of one facet on a curved surface or none (one facet shows no curvature); the
//!   command line prints these.
//! - `same-surface-neighbour`: two touching groups where one's surface holds the other within the tolerance
//!   (Mesh::exact): probably one face.
//! - `likely-wrong`: a group further than DOUBT_DEV x the diagonal from its surface, or twice the tolerance when
//!   that is more (measurements::doubt_rel).

use super::geom::dot;
use super::measurements::{Deviation, Verdict, worst_distance};
use super::mesh::Mesh;
use super::painting::Painted;
use super::surface::Surface;
use super::watch::Watch;
use std::collections::BTreeMap;

/// Groups of at most this many facets are slivers.
pub const SLIVER: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Bug,
    Warning,
}

impl Severity {
    pub fn name(self) -> &'static str {
        match self {
            Severity::Bug => "bug",
            Severity::Warning => "warning",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Issue {
    pub severity: Severity,
    /// The check's name (module docs).
    pub check: &'static str,
    /// The groups concerned, ascending.
    pub groups: Vec<usize>,
    pub message: String,
}

/// Every issue of the painted part: bugs first, then by check and groups.
/// Stopped by `watch`, it reports what it reached.
pub fn validate(mesh: &Mesh, p: &Painted, dev: &Deviation, watch: &Watch) -> Vec<Issue> {
    let mut out = Vec::new();
    let mut issue = |severity, check, groups: Vec<usize>, message: String| out.push(Issue { severity, check, groups, message });

    // owner and the groups' facet lists agree, every facet once
    let mut seen = vec![usize::MAX; mesh.count];
    for (at, g) in watch.watched(p.groups.iter().enumerate()) {
        // the groups are named by their place: what follows looks them up by it
        if g.id != at {
            issue(Severity::Bug, "owner", vec![at], format!("group {at} is numbered {}", g.id));
        }
        for &t in watch.watched(&g.tris) {
            // a painting of another mesh: a facet this one has none of
            let Some(group) = seen.get_mut(t) else {
                issue(Severity::Bug, "owner", vec![at], format!("facet {t} of group {at} is past the mesh's {}", mesh.count));
                continue;
            };
            if *group != usize::MAX {
                issue(Severity::Bug, "owner", vec![*group, at], format!("facet {t} is in groups {} and {at}", *group));
            }
            *group = at;
            match p.owner.get(t) {
                Some(&o) if o == at as i64 => {}
                Some(&o) => issue(Severity::Bug, "owner", vec![at], format!("facet {t} is in group {at} but owned by {o}")),
                None => issue(Severity::Bug, "owner", vec![at], format!("facet {t} is in group {at} but owned by none")),
            }
        }
    }
    let unpainted: Vec<usize> = watch.indices(mesh.count).filter(|&t| seen[t] == usize::MAX).collect();
    if watch.stopped() {
        return out;
    }
    if !unpainted.is_empty() {
        issue(Severity::Warning, "unpainted", vec![], format!("{} facets in no group", unpainted.len()));
    }

    // touching pairs of groups and the edges they share
    let mut touch: BTreeMap<(usize, usize), (usize, f64)> = BTreeMap::new();
    for t in watch.indices(mesh.count) {
        for e in &mesh.adjacency[t] {
            let (a, b) = (seen[t], seen[e.neighbor]);
            if e.neighbor > t && a != b && a != usize::MAX && b != usize::MAX {
                let x = touch.entry((a.min(b), a.max(b))).or_insert((0, 0.0));
                x.0 += 1;
                x.1 = x.1.max(e.angle);
            }
        }
    }
    let tol = mesh.exact();
    for (&(a, b), &(edges, steepest)) in watch.watched(&touch) {
        let (Some(ga), Some(gb)) = (p.groups.get(a), p.groups.get(b)) else { continue };
        let on = |g: &super::painting::Group, h: &super::painting::Group| {
            g.surface.is_some_and(|s| g.max_deviation <= tol && holds(&h.tris, mesh, &s, tol, watch))
        };
        if on(ga, gb) || on(gb, ga) {
            issue(
                Severity::Warning,
                "same-surface-neighbour",
                vec![a, b],
                format!("groups {a} and {b} share {edges} edges (steepest {steepest:.1} deg) and one surface holds both exactly"),
            );
        }
    }

    for g in watch.watched(&p.groups) {
        if g.tris.len() <= SLIVER {
            issue(Severity::Warning, "sliver", vec![g.id], format!("group {} has {} facets", g.id, g.tris.len()));
        }
        // a curved surface (or none) on one facet: one facet shows no curvature, so it is no face of its own
        if g.tris.len() == 1 && g.kind() != Some(super::surface::Kind::Plane) {
            let name = super::painting::group_name(g);
            issue(Severity::Warning, "single-facet", vec![g.id], format!("{name} (group {}) is on a single facet", g.id));
        }
        let pieces = mesh.parts(&g.tris, watch).len();
        if pieces > 1 {
            issue(Severity::Warning, "split", vec![g.id], format!("group {} is in {pieces} pieces", g.id));
        }
        if dev.groups.get(g.id).is_some_and(|d| d.verdict == Verdict::Off) {
            issue(
                Severity::Warning,
                "likely-wrong",
                vec![g.id],
                format!("group {} is {:.2e} x the diagonal from its surface", g.id, dev.groups[g.id].max_rel),
            );
        }
    }
    out.sort_by(|x, y| (x.severity, x.check, &x.groups).cmp(&(y.severity, y.check, &y.groups)));
    out
}

/// Issue counts per severity: (bugs, warnings).
pub fn counts(issues: &[Issue]) -> (usize, usize) {
    let bugs = issues.iter().filter(|i| i.severity == Severity::Bug).count();
    (bugs, issues.len() - bugs)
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
fn all_face_along(tris: &[usize], mesh: &Mesh, s: &Surface, watch: &Watch) -> bool {
    let cos_tol = face_along_cos(mesh);
    // a span at a time (each a plain loop)
    watch
        .spans(tris.len())
        .all(|span| tris[span].iter().all(|&t| mesh.degenerate[t] || dot(mesh.normals[t], s.normal(mesh.centroids[t])).abs() >= cos_tol))
}

/// `s` holds `tris`: every vertex within `tol`, every facet facing along it.
fn holds(tris: &[usize], mesh: &Mesh, s: &Surface, tol: f64, watch: &Watch) -> bool {
    worst_distance(tris, mesh, s, tol, watch) <= tol && all_face_along(tris, mesh, s, watch) && !watch.stopped()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cap_with_its_corners_on_the_rim_does_not_face_along_the_cylinder() {
        // three points of the unit circle at z = 0: every corner on the cylinder, the facet across it
        let p = |deg: f64| [deg.to_radians().cos(), deg.to_radians().sin(), 0.0];
        let mesh = Mesh::new([p(0.0), p(90.0), p(180.0)].concat()).unwrap();
        let cylinder = Surface::Cylinder { point: [0.0; 3], axis: [0.0, 0.0, 1.0], radius: 1.0 };
        assert!(worst_distance(&[0], &mesh, &cylinder, 1.0, &Watch::none()) < 1e-12);
        assert!(!all_face_along(&[0], &mesh, &cylinder, &Watch::none()));
        assert!(!holds(&[0], &mesh, &cylinder, 1e-9, &Watch::none()));
    }
}
