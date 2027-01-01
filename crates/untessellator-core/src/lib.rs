//! Untessellator's geometry in Rust, math only (no files, no processes): paint a triangle mesh into face groups by
//! the surfaces its facets lie on (painting.rs), each group on an analytic surface (plane, cylinder, cone, sphere,
//! torus), and rebuild the part as a solid ([`reconstruct`] does all of it for a mesh given as points and triangles).
//! Its fitters and mesh model are a port of the studio's JavaScript (js/meshCore.js, js/gaussMap.js, js/regionGrow.js).
//!
//! It never panics on purpose: no unwrap, expect, panic, assert or unreachable outside the tests; what can fail
//! returns its error to the caller (`reconstruct`, `Mesh::new`, `brep::build`, `Mesh::set_tolerance`). `ci/check.sh` enforces it
//! with these lints.
#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::manual_assert,
        clippy::unwrap_in_result,
        clippy::get_unwrap
    )
)]

pub mod bends;
#[cfg(feature = "seams")]
pub mod borders;
pub mod brep;
pub mod certainty;
pub mod cloud;
pub mod fit;
pub mod fit_ng;
pub mod geom;
pub mod hashing;
pub mod measurements;
#[cfg(feature = "seams")]
pub mod merged;
pub mod mesh;
pub mod nurbs;
pub mod painting;
pub mod patch;
pub mod pipeline;
#[cfg(feature = "classic")]
pub mod plane_detection;
#[cfg(test)]
#[cfg_attr(not(feature = "classic"), allow(dead_code, reason = "most are the plane detection's"))]
mod plane_examples;
pub mod similarity;
pub mod solid;
pub mod steps;
pub mod surface;
mod union_find;
#[cfg(feature = "validate")]
pub mod validate;
pub mod watch;
#[cfg(feature = "seams")]
pub mod waves;

/// What [`reconstruct`] made of one body of a mesh: a solid of faces on fitted surfaces, with their edges and
/// vertices, the tolerance the surfaces were fitted to, and what the check of it found. Or of one open sheet beside the
/// bodies, which is no solid and encloses nothing: [`brep::Brep::sheets`] is 1 then, and 0 of a body.
pub struct Reconstruction {
    /// The body's solid, of this one body, or the sheet; its `facet_face` is by `triangles`.
    pub brep: brep::Brep,
    /// The tolerance the surfaces were fitted to (mm), after the limits [`reconstruct`] states.
    pub tolerance: f64,
    /// The body's triangles, as the caller numbered them, ascending. (One of no area may be no body's; one that repeats
    /// another, the same corners in the same turn, is left out: [`mesh::once`].)
    pub triangles: Vec<usize>,
    /// What the B-rep check did ([`brep::build_checked`]), and whether the solid is a valid one: on its mesh too where it
    /// ended [`brep::Ended::Clean`].
    pub checked: brep::Checked,
}

/// `triangles` over `positions` (mm) rebuilt by THE FLOW ([`pipeline`]) as the command line does it with `--tol`,
/// `--bodies` and `--solid`: painted into face groups by the NG flow, each on a plane, cylinder, cone, sphere or torus
/// that holds its vertices within `tolerance` (or a region's own, up to 2.5 times it), and built into closed solids
/// on those surfaces, one a body, in the order of [`brep::bodies`] (a cavity is its body's), then the open sheets that
/// lie beside them or on them, each a [`Reconstruction`] of its own ([`brep::Brep::sheets`]). Each solid is checked as it
/// is built ([`brep::build_checked`]): faces on surfaces behind a defect, or where the solid leaves its mesh, are given
/// up to the mesh's planar facets, up to [`brep::CHECK_BUDGET`] of the body's area. Freeform forms are not fitted: a
/// face no primitive holds stays facets too. Each body is painted, built and checked as the part it is. The tolerance is
/// kept at most 1e-2 of the body's diagonal (beyond that a surface holds what it should not), and at least 1e-5 of it.
///
/// # Errors
/// The input is hostile: no triangles, a tolerance that is not a positive length, a triangle naming
/// a vertex past `positions`, a vertex that is not a finite point, a mesh with no extent, or a mesh that is
/// no solid (nothing closed in it, not manifold, or a body enclosing no volume: [`brep::check`], before any painting).
pub fn reconstruct(positions: &[[f64; 3]], triangles: &[[u32; 3]], tolerance: f64) -> Result<Vec<Reconstruction>, String> {
    reconstruct_watched(positions, triangles, tolerance, &watch::Watch::none()).map_err(|e| e.to_string())
}

/// [`reconstruct`], watched: it stops when `watch` says to, and tells it its progress by stage (painting,
/// grouping, building; see [`watch`]). With a watch that never cancels its result is reconstruct's exactly.
///
/// # Errors
/// [`watch::Error::Cancelled`] when the watch said to stop; [`watch::Error::Refused`] for what reconstruct refuses.
pub fn reconstruct_watched(
    positions: &[[f64; 3]],
    triangles: &[[u32; 3]],
    tolerance: f64,
    watch: &watch::Watch,
) -> Result<Vec<Reconstruction>, watch::Error> {
    if triangles.is_empty() {
        return Err(String::from("the mesh has no triangles").into());
    }
    if !tolerance.is_finite() || tolerance <= 0.0 {
        return Err(String::from("the tolerance must be a positive length").into());
    }
    let mut flat = Vec::with_capacity(triangles.len() * 9);
    for tri in watch.watched(triangles) {
        for &i in tri {
            let p = usize::try_from(i)
                .ok()
                .and_then(|i| positions.get(i))
                .ok_or_else(|| format!("a triangle names vertex {i}, past the mesh's {}", positions.len()))?;
            if !p.iter().all(|c| c.is_finite()) {
                return Err(String::from("the mesh has a vertex that is not a finite point").into());
            }
            flat.extend(p);
        }
    }
    watch.check()?;
    let mesh = mesh::Mesh::new_watched(flat, watch)?;
    if !(mesh.diagonal.is_finite() && mesh.diagonal > 0.0) {
        return Err(String::from("the mesh has no extent").into());
    }
    let tol = Some(tolerance.min(measurements::MAX_TOL * mesh.diagonal));
    let options = pipeline::Options { tol, solid: true, flow: pipeline::Flow::Ng, bodies: true, ..pipeline::Options::default() };
    let painted = pipeline::untessellate(mesh, &options, watch)?;
    pipeline::solids_checked(&painted, brep::CHECK_BUDGET, watch)
}

#[cfg(test)]
mod tests;
