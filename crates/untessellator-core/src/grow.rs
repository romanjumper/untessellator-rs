//! Growth's tolerances and crease barriers (js/regionGrow.js), which the regions use.

use super::mesh::Mesh;
/// Meshes whose median bending edge is this steep or more are low-poly: wider barriers and tolerances.
pub const LOWPOLY_STEP: f64 = 18.0;

/// (distance tolerance, cos of the angle tolerance) of growth (regionGrow.lowPolyDefaults).
pub fn tolerances(mesh: &Mesh) -> (f64, f64) {
    let (tol_scale, angle) = if mesh.step_angle < LOWPOLY_STEP { (0.5, 15.0) } else { (0.75, (1.5 * mesh.step_angle).max(15.0)) };
    (tol_scale * mesh.median_size, angle.to_radians().cos())
}
