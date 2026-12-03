//! Helper geometry the viewer draws over the part (scaffold_viewer.rs): the votes (vote.rs) as surfaces, each with
//! its evidence and certainty; and the tests a surface holding a facet passes.

use super::fit::Fit;
use super::geom::*;
use super::mesh::Mesh;
use super::surface::Surface;

/// The certainty (1 - e^-evidence) a helper needs to be shown as one that painted.
pub const THRESHOLD: f64 = 0.5;
/// The most a facet may tilt from a curved surface it lies on (degrees).
const MAX_CHORD_TILT: f64 = 45.0;

/// The coarse paint: groups of facets, each with the surface it was flooded with (None: a facet no ring fitted).
#[derive(Clone, Debug, Default)]
pub struct Coarse {
    pub groups: Vec<CoarseGroup>,
    /// Each facet's coarse group (-1: degenerate).
    pub owner: Vec<i64>,
}

#[derive(Clone, Debug)]
pub struct CoarseGroup {
    pub tris: Vec<usize>,
    pub fit: Option<Fit>,
}

/// A helper's geometry.
#[derive(Clone, Debug)]
pub enum Shape {
    /// A surface facets can be painted on.
    Surface(Surface),
    /// An axis rotational surfaces share, drawn from `from` to `to` along `direction` from `point`.
    Axis { point: V3, direction: V3, from: f64, to: f64 },
    /// A circle two surfaces meet in round an axis.
    Circle { center: V3, normal: V3, radius: f64 },
    /// The plane two curved surfaces meet in, as a disk round their shared points.
    Joint { center: V3, normal: V3, radius: f64 },
    /// A run of rounds' spine (guide.rs).
    Spine { points: Vec<V3>, closed: bool, radius: f64 },
}

impl Shape {
    pub fn name(&self) -> &'static str {
        match self {
            Shape::Surface(_) => "surface",
            Shape::Axis { .. } => "axis",
            Shape::Circle { .. } => "circle",
            Shape::Joint { .. } => "joint",
            Shape::Spine { .. } => "spine",
        }
    }
}

/// A piece of helper geometry and how certain it is.
#[derive(Clone, Debug)]
pub struct Helper {
    pub id: usize,
    pub shape: Shape,
    /// The evidence for it, which only grows, and its certainty, 1 - e^-evidence.
    pub evidence: f64,
    pub certainty: f64,
    /// Each piece of evidence: what it was and how much.
    pub log: Vec<(String, f64)>,
    /// The coarse groups it was read from.
    pub groups: Vec<usize>,
    /// A surface's facets it holds exactly (sorted), and their area.
    pub support: Vec<usize>,
    pub area: f64,
    /// The helpers it was read with: an axis's, rim's, joint's or spine's surfaces; a surface's axis, rims, joints and
    /// spines.
    pub links: Vec<usize>,
    /// The final groups a surface painted in the clean pass.
    pub painted: Vec<usize>,
}

impl Helper {
    pub fn surface(&self) -> Option<&Surface> {
        match &self.shape {
            Shape::Surface(s) => Some(s),
            _ => None,
        }
    }
}

/// What the viewer draws over the part: helpers (the votes, vote.rs) and a coarse paint (none for the votes).
#[derive(Clone, Debug, Default)]
pub struct Scaffold {
    pub coarse: Coarse,
    pub helpers: Vec<Helper>,
    /// The certainty a helper needs to be shown as one that painted (THRESHOLD).
    pub threshold: f64,
}

/// A facet faces along curved `s` as a chord of it may: within growth's angle, or the widest angle between the
/// surface's normals at its corners, up to MAX_CHORD_TILT.
fn faces_along(t: usize, mesh: &Mesh, s: &Surface, cos_tol: f64) -> bool {
    if mesh.degenerate[t] {
        return true;
    }
    let along = dot(mesh.normals[t], s.normal(mesh.centroids[t])).abs();
    if along >= cos_tol {
        return true;
    }
    if !s.kind().curved() {
        return false;
    }
    let n = [0, 1, 2].map(|k| s.normal(mesh.corner(t, k)));
    let spread = (0..3).map(|k| dot(n[k], n[(k + 1) % 3]).clamp(-1.0, 1.0).acos()).fold(0.0, f64::max);
    let tilt = cos_tol.clamp(-1.0, 1.0).acos().max(spread).min(MAX_CHORD_TILT.to_radians());
    along >= tilt.cos()
}

/// `s` holds facet `t`: its corners within `tol`, facing along it.
pub fn holds_facet(t: usize, mesh: &Mesh, s: &Surface, tol: f64, cos_tol: f64) -> bool {
    (0..3).all(|k| s.distance(mesh.corner(t, k)).abs() <= tol) && faces_along(t, mesh, s, cos_tol)
}

/// A surface of a plausible size: no radius past a thousand diagonals, nothing that is not finite.
pub(crate) fn surface_plausible(s: &Surface, mesh: &Mesh) -> bool {
    let big = 1e3 * mesh.diagonal;
    match *s {
        Surface::Plane { origin, normal } => finite3(origin) && finite3(normal),
        Surface::Cylinder { axis, point, radius } => finite3(axis) && finite3(point) && radius.is_finite() && radius < big,
        Surface::Cone { axis, apex, half_angle } => finite3(axis) && finite3(apex) && half_angle.is_finite(),
        Surface::Sphere { center, radius } => finite3(center) && radius.is_finite() && radius < big,
        Surface::Torus { axis, center, major, minor } => {
            finite3(axis) && finite3(center) && major.is_finite() && minor.is_finite() && major < big && minor < big
        }
    }
}
