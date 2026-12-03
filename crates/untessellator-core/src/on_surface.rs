//! Whether a surface holds a set of facets: their vertices' distances from it and whether they face along it, and a
//! given surface as their fit. Smoothing (smooth.rs), the validator and the votes use them.

use super::fit::Fit;
use super::geom::*;
use super::grow::tolerances;
use super::mesh::Mesh;
use super::surface::Surface;

/// Every facet of `tris` faces as `s` does there (within growth's angle tolerance): a flat cap triangulated from its
/// rim alone has every vertex on the cylinder, but is not part of it.
pub(crate) fn faces_along(tris: &[usize], mesh: &Mesh, s: &Surface) -> bool {
    let cos_tol = tolerances(mesh).1;
    tris.iter().all(|&t| mesh.degenerate[t] || dot(mesh.normals[t], s.normal(mesh.centroids[t])).abs() >= cos_tol)
}

/// Largest distance of the vertices of `tris` from `s`, stopping early past `limit`.
pub(crate) fn worst_distance(tris: &[usize], mesh: &Mesh, s: &Surface, limit: f64) -> f64 {
    let mut worst = 0.0f64;
    for &t in tris {
        for k in 0..3 {
            worst = worst.max(s.distance(mesh.corner(t, k)).abs());
            if worst > limit {
                return worst;
            }
        }
    }
    worst
}

/// `s` holds `tris`: every vertex within `tol`, every facet facing along it.
pub(crate) fn holds(tris: &[usize], mesh: &Mesh, s: &Surface, tol: f64) -> bool {
    worst_distance(tris, mesh, s, tol) <= tol && faces_along(tris, mesh, s)
}

/// A given surface as the fit of `tris`, with its largest deviation.
pub(crate) fn fit_on(tris: &[usize], mesh: &Mesh, surface: &Surface) -> (Fit, f64) {
    let d = vertex_distances(tris, mesh, surface);
    let max_deviation = d.iter().copied().fold(0.0, f64::max);
    let residual = (d.iter().map(|x| x * x).sum::<f64>() / d.len().max(1) as f64).sqrt();
    let fit = Fit {
        surface: *surface,
        residual,
        score: f64::INFINITY,
        axis_cost: f64::INFINITY,
        start_only: false,
        rel_residual: residual / mesh.diagonal,
    };
    (fit, max_deviation)
}

/// Distances of the distinct vertices of `tris` from `s`.
pub(crate) fn vertex_distances(tris: &[usize], mesh: &Mesh, s: &Surface) -> Vec<f64> {
    mesh.vertex_values(tris, |q| s.distance(q).abs())
}
