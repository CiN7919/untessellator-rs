//! Growth's tolerances and crease barriers (js/regionGrow.js), which the regions use.

use super::mesh::Mesh;
use super::surface::Kind;
/// Meshes whose median bending edge is this steep or more are low-poly: wider barriers and tolerances.
pub const LOWPOLY_STEP: f64 = 18.0;

/// The dihedral (degrees) a fill of each type never grows across (regionGrow.CREASE_BARRIER, creaseTableFor).
pub fn crease_for(mesh: &Mesh, kind: Kind) -> f64 {
    let step = mesh.step_angle;
    let floor = match kind {
        Kind::Plane => return 2.0,
        Kind::Torus => 45.0,
        _ => 30.0,
    };
    if step < LOWPOLY_STEP { floor } else { (2.0 * step).clamp(floor, 80.0) }
}

/// (distance tolerance, cos of the angle tolerance) of growth (regionGrow.lowPolyDefaults).
pub fn tolerances(mesh: &Mesh) -> (f64, f64) {
    let (tol_scale, angle) = if mesh.step_angle < LOWPOLY_STEP { (0.5, 15.0) } else { (0.75, (1.5 * mesh.step_angle).max(15.0)) };
    (tol_scale * mesh.median_size, angle.to_radians().cos())
}
