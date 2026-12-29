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
pub mod borders;
pub mod brep;
pub mod certainty;
pub mod cloud;
pub mod fit;
pub mod fit_ng;
pub mod geom;
pub mod hashing;
pub mod measurements;
pub mod merged;
pub mod mesh;
pub mod nurbs;
pub mod painting;
pub mod patch;
pub mod pipeline;
pub mod plane_detection;
#[cfg(test)]
mod plane_examples;
pub mod similarity;
pub mod solid;
pub mod steps;
pub mod surface;
pub mod validate;
pub mod watch;
pub mod waves;

/// What [`reconstruct`] made of a mesh: the part as faces on fitted surfaces, with their edges and
/// vertices, and the tolerance the surfaces were fitted to.
pub struct Reconstruction {
    pub brep: brep::Brep,
    /// The tolerance the surfaces were fitted to (mm), after the limits [`reconstruct`] states.
    pub tolerance: f64,
}

/// `triangles` over `positions` (mm) painted into face groups by the regions (painting.rs), each on a plane, cylinder,
/// cone, sphere or torus that holds its vertices within `tolerance` (or a region's own, up to 2.5 times it) (or, for a fit that is only
/// doubtful, within the doubt band of [`deviation`]), and described as one closed solid on those
/// surfaces. Freeform forms are not fitted: a face no primitive holds stays the mesh's planar
/// facets. The tolerance is kept at most 1e-2 of the mesh's diagonal (beyond that a surface holds
/// what it should not), and at least 1e-5 of it.
///
/// # Errors
/// The input is hostile: no triangles, a tolerance that is not a positive length, a triangle naming
/// a vertex past `positions`, a vertex that is not a finite point, a mesh with no extent, a mesh that is
/// no solid (open, not manifold, or a body enclosing no volume: [`brep::check`], before any painting), or one of
/// several separate bodies.
pub fn reconstruct(positions: &[[f64; 3]], triangles: &[[u32; 3]], tolerance: f64) -> Result<Reconstruction, String> {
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
) -> Result<Reconstruction, watch::Error> {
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
    let mut mesh = mesh::Mesh::new_watched(flat, watch)?;
    if !(mesh.diagonal.is_finite() && mesh.diagonal > 0.0) {
        return Err(String::from("the mesh has no extent").into());
    }
    mesh.set_tolerance(tolerance.min(measurements::MAX_TOL * mesh.diagonal))?;
    // a mesh that is no solid is refused before it is painted, and so is one of several bodies
    let solidity = brep::check_watched(&mesh, watch)?;
    if solidity.bodies != 1 {
        return Err(format!("the mesh is {} separate bodies: reconstruct rebuilds one", solidity.bodies).into());
    }
    let regions = painting::surfaces(&mesh, watch)?;
    let painted = painting::painted(&mesh, &regions, watch)?;
    let brep = brep::build_watched(&mesh, &painted, watch)?;
    if brep.bodies != 1 {
        return Err(format!("the mesh is {} separate bodies: reconstruct rebuilds one", brep.bodies).into());
    }
    Ok(Reconstruction { brep, tolerance: mesh.exact() })
}

#[cfg(test)]
mod tests;
