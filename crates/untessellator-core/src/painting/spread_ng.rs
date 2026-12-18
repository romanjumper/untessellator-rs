//! HOW EVENLY THE FACETS LIE OFF A SURFACE (the NG walk): the spread of their centroids' distances from it, each with its side.
//! A chord's centroid lies off its curve by its sag, so on the right surface an even mesh's all lie off it by the same, and the
//! spread is nothing; on another they drift from one side to the other, each within the hold limit. The hypotheses are compared by it.

use super::super::mesh::Mesh;
use super::super::surface::{Kind, Surface};

/// The spread of the distances of a hypothesis's facets' centroids from its surface (model units, with their side).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Spread {
    count: usize,
    mean: f64,
    /// The sum of the squares of how far each lies from the mean.
    squares: f64,
    least: f64,
    most: f64,
}

impl Spread {
    /// With facet `t`'s counted in.
    pub fn with(mut self, t: usize, mesh: &Mesh, s: &Surface) -> Spread {
        let d = s.distance(mesh.centroids[t]);
        (self.least, self.most) = if self.count == 0 { (d, d) } else { (self.least.min(d), self.most.max(d)) };
        self.count += 1;
        let by = d - self.mean;
        self.mean += by / self.count as f64;
        self.squares += by * (d - self.mean);
        self
    }

    /// Their standard deviation.
    pub fn deviation(&self) -> f64 {
        (self.squares / self.count.max(1) as f64).sqrt()
    }

    /// The largest less the least.
    pub fn span(&self) -> f64 {
        self.most - self.least
    }
}

/// How many numbers fix a surface of `kind`: a plane's direction (2) and offset; a sphere's centre and radius; a cylinder's axis
/// (4: a line) and radius; a cone's axis, apex along it and half angle; a torus's axis, centre along it and two radii.
pub(super) fn free_parameters(kind: Kind) -> usize {
    match kind {
        Kind::Plane => 3,
        Kind::Sphere => 4,
        Kind::Cylinder => 5,
        Kind::Cone => 6,
        Kind::Torus => 7,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A quarter of a cylinder of radius 10 about z, 12 chords of it, two facets each.
    fn quarter() -> Mesh {
        let at = |k: usize, z: f64| {
            let a = (k as f64 * 7.5).to_radians();
            [10.0 * a.cos(), 10.0 * a.sin(), z]
        };
        let strip = (0..12).flat_map(|k| [at(k, 0.0), at(k + 1, 0.0), at(k + 1, 5.0), at(k, 0.0), at(k + 1, 5.0), at(k, 5.0)]);
        Mesh::new(strip.flatten().collect()).unwrap()
    }

    fn spread(m: &Mesh, s: &Surface) -> Spread {
        (0..m.count).fold(Spread::default(), |all, t| all.with(t, m, s))
    }

    #[test]
    fn an_even_mesh_spreads_over_nothing_on_its_own_surface_and_widely_on_another() {
        let m = quarter();
        let own = spread(&m, &Surface::Cylinder { axis: [0.0, 0.0, 1.0], point: [0.0; 3], radius: 10.0 });
        // every one a sag off, none of it spread
        assert!(own.mean < -0.005 && own.span() < 1e-9 && own.deviation() < 1e-9, "{own:?}");
        // the plane through its two ends: the distances counted by hand
        let h = 0.5f64.sqrt();
        let plane = Surface::Plane { origin: [10.0, 0.0, 0.0], normal: [h, h, 0.0] };
        let off: Vec<f64> = m.centroids.iter().map(|c| (c[0] - 10.0) * h + c[1] * h).collect();
        let mean = off.iter().sum::<f64>() / off.len() as f64;
        let deviation = (off.iter().map(|d| (d - mean).powi(2)).sum::<f64>() / off.len() as f64).sqrt();
        let span = off.iter().copied().fold(f64::MIN, f64::max) - off.iter().copied().fold(f64::MAX, f64::min);
        let flat = spread(&m, &plane);
        assert!((flat.deviation() - deviation).abs() < 1e-9 && (flat.span() - span).abs() < 1e-9, "{flat:?}");
        assert!(flat.span() > 2.0);
    }

    #[test]
    fn a_facet_alone_spreads_over_nothing() {
        let m = quarter();
        let one = Spread::default().with(3, &m, &Surface::Sphere { center: [0.0; 3], radius: 4.0 });
        assert_eq!((one.deviation(), one.span()), (0.0, 0.0));
    }
}
