//! Test meshes made, not stored: the facets of a plane, a cylinder, a cone, a sphere and a torus (each a patch of
//! the surface, faceted as a CAD exporter does: its vertices on it, quads split in two), and the same moved, turned
//! or scaled, so a test states the shape instead of carrying its coordinates.

use super::geom::{V3, add, scale};
use super::mesh::Mesh;

/// Facets as Mesh::new takes them: nine coordinates a facet.
#[derive(Clone, Debug, Default)]
pub struct Soup(pub Vec<f64>);

impl Soup {
    /// The quad a, b, c, d (in order round it) as two facets, a-b-c and a-c-d.
    pub fn quad(&mut self, a: V3, b: V3, c: V3, d: V3) {
        for p in [a, b, c, a, c, d] {
            self.0.extend(p);
        }
    }

    /// The facets of `other` after these.
    pub fn and(mut self, other: &Soup) -> Soup {
        self.0.extend_from_slice(&other.0);
        self
    }

    /// Every point mapped by `f`.
    pub fn map(mut self, f: impl Fn(V3) -> V3) -> Soup {
        for p in self.0.as_chunks_mut::<3>().0 {
            *p = f(*p);
        }
        self
    }

    /// Scaled by `s` about the origin (a part in metres: s = 0.001).
    pub fn scaled(self, s: f64) -> Soup {
        self.map(|p| scale(p, s))
    }

    /// Moved by `by`.
    pub fn moved(self, by: V3) -> Soup {
        self.map(|p| add(p, by))
    }

    /// Turned about the x axis by `deg` degrees, then about z by `deg` again: no axis left along a coordinate axis.
    pub fn turned(self, deg: f64) -> Soup {
        let (s, c) = deg.to_radians().sin_cos();
        self.map(|[x, y, z]| [x, c * y - s * z, s * y + c * z]).map(|[x, y, z]| [c * x - s * y, s * x + c * y, z])
    }

    /// Its facets as a mesh.
    pub fn mesh(&self) -> Mesh {
        Mesh::new(self.0.clone()).unwrap()
    }

    /// How many facets.
    pub fn count(&self) -> usize {
        self.0.len() / 9
    }
}

/// `n + 1` values from `a` to `b`, evenly.
pub fn steps(a: f64, b: f64, n: usize) -> Vec<f64> {
    (0..=n).map(|i| a + (b - a) * i as f64 / n.max(1) as f64).collect()
}

/// A plane patch z = 0, `w` by `h`, `nx` by `ny` quads.
pub fn plane(w: f64, h: f64, nx: usize, ny: usize) -> Soup {
    let mut s = Soup::default();
    let (xs, ys) = (steps(0.0, w, nx), steps(0.0, h, ny));
    for x in xs.windows(2) {
        for y in ys.windows(2) {
            s.quad([x[0], y[0], 0.0], [x[1], y[0], 0.0], [x[1], y[1], 0.0], [x[0], y[1], 0.0]);
        }
    }
    s
}

/// A surface of revolution about z: its meridian through `profile` (distance from the axis, height), turned through
/// `angles` (degrees), a quad between each two points of the profile and each two angles.
pub fn revolved(profile: &[(f64, f64)], angles: &[f64]) -> Soup {
    let at = |(r, z): (f64, f64), deg: f64| {
        let (s, c) = deg.to_radians().sin_cos();
        [r * c, r * s, z]
    };
    let mut s = Soup::default();
    for a in angles.windows(2) {
        for p in profile.windows(2) {
            s.quad(at(p[0], a[0]), at(p[0], a[1]), at(p[1], a[1]), at(p[1], a[0]));
        }
    }
    s
}

/// A cylinder of `radius` about z, from height 0 to `height` in `rings` rows of quads (1: its two rims only, as an
/// exporter facets a straight wall), from `from` to `to` degrees in `segments` columns.
pub fn cylinder(radius: f64, height: f64, rings: usize, from: f64, to: f64, segments: usize) -> Soup {
    let profile: Vec<(f64, f64)> = steps(0.0, height, rings).into_iter().map(|z| (radius, z)).collect();
    revolved(&profile, &steps(from, to, segments))
}

/// A cone about z, `r0` from the axis at height 0 to `r1` at `height`, otherwise as [`cylinder`].
pub fn cone(r0: f64, r1: f64, height: f64, rings: usize, from: f64, to: f64, segments: usize) -> Soup {
    let profile: Vec<(f64, f64)> = steps(0.0, 1.0, rings).into_iter().map(|t| (r0 + (r1 - r0) * t, t * height)).collect();
    revolved(&profile, &steps(from, to, segments))
}

/// A sphere of `radius` about the origin, from latitude `lat0` to `lat1` (degrees) in `rings` rows, otherwise as
/// [`cylinder`].
pub fn sphere(radius: f64, lat0: f64, lat1: f64, rings: usize, from: f64, to: f64, segments: usize) -> Soup {
    let profile: Vec<(f64, f64)> = steps(lat0, lat1, rings)
        .into_iter()
        .map(|la| {
            let (s, c) = la.to_radians().sin_cos();
            (radius * c, radius * s)
        })
        .collect();
    revolved(&profile, &steps(from, to, segments))
}

/// A torus about z, its tube of radius `minor` `major` from the axis, the tube from `t0` to `t1` degrees (0: its
/// outer equator, 90: its top) in `rings` rows, otherwise as [`cylinder`].
pub fn torus(major: f64, minor: f64, t0: f64, t1: f64, rings: usize, from: f64, to: f64, segments: usize) -> Soup {
    let profile: Vec<(f64, f64)> = steps(t0, t1, rings)
        .into_iter()
        .map(|t| {
            let (s, c) = t.to_radians().sin_cos();
            (major + minor * c, minor * s)
        })
        .collect();
    revolved(&profile, &steps(from, to, segments))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shape_has_its_vertices_on_its_surface() {
        let on = |s: &Soup, d: &dyn Fn(V3) -> f64| s.0.as_chunks::<3>().0.iter().all(|&p| d(p).abs() < 1e-12);
        let rho = |p: V3| p[0].hypot(p[1]);
        assert_eq!(plane(2.0, 1.0, 4, 2).count(), 16);
        assert!(on(&plane(2.0, 1.0, 4, 2), &|p| p[2]));
        let c = cylinder(3.0, 5.0, 1, 0.0, 360.0, 24);
        assert_eq!(c.count(), 48);
        assert!(on(&c, &|p| rho(p) - 3.0));
        assert!(on(&cone(1.0, 2.0, 1.0, 3, 0.0, 90.0, 6), &|p| rho(p) - 1.0 - p[2]));
        assert!(on(&sphere(2.0, -30.0, 30.0, 4, 0.0, 90.0, 6), &|p| super::super::geom::norm(p) - 2.0));
        assert!(on(&torus(5.0, 1.0, 0.0, 90.0, 4, 0.0, 60.0, 6), &|p| (rho(p) - 5.0).hypot(p[2]) - 1.0));
        // moved, turned and scaled: still on the same shape, about the new place
        let m = cylinder(3.0, 5.0, 2, 0.0, 180.0, 12).scaled(0.001).moved([1.0, 2.0, 3.0]);
        assert!(on(&m, &|p| rho([p[0] - 1.0, p[1] - 2.0, 0.0]) - 0.003));
        assert_eq!(c.clone().turned(30.0).count(), c.count());
    }
}
