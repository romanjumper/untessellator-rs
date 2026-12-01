//! Each fitter on an exact tessellation of its own primitive, posed off the axes: the parameters must come back.

use untessellator::fit::{classify, fit_region_as};
use untessellator::geom::*;
use untessellator::mesh::Mesh;
use untessellator::surface::{Kind, Surface};

#[path = "common/shared.rs"]
mod shared;
use shared::{grid, pose};

fn axis_z() -> V3 {
    normalize(sub(pose([0.0, 0.0, 1.0]), pose([0.0, 0.0, 0.0])))
}

fn fitted(kind: Kind, positions: Vec<f64>) -> (Surface, Mesh) {
    let mesh = Mesh::new(positions);
    let all: Vec<usize> = (0..mesh.count).collect();
    let fit = fit_region_as(kind, &all, &mesh).expect("a fit");
    assert!(
        fit.rel_residual < 1e-6,
        "{kind:?} residual {}",
        fit.rel_residual
    );
    // and the classifier names it (the simplest type that fits)
    assert_eq!(classify(&all, &mesh).map(|f| f.kind()), Some(kind));
    (fit.surface, mesh)
}

const TAU: f64 = std::f64::consts::TAU;

#[test]
fn cylinder() {
    let (s, _) = fitted(
        Kind::Cylinder,
        grid(24, 6, |u, v| {
            pose([
                4.0 * (TAU * 0.6 * u).cos(),
                4.0 * (TAU * 0.6 * u).sin(),
                10.0 * v,
            ])
        }),
    );
    let Surface::Cylinder { axis, radius, .. } = s else {
        panic!()
    };
    assert!((radius - 4.0).abs() < 1e-4, "radius {radius}");
    assert!(dot(axis, axis_z()).abs() > 1.0 - 1e-8);
}

#[test]
fn cone() {
    let half = 25f64.to_radians();
    let (s, _) = fitted(
        Kind::Cone,
        grid(24, 6, |u, v| {
            let z = 2.0 + 8.0 * v;
            let r = z * half.tan();
            pose([r * (TAU * 0.7 * u).cos(), r * (TAU * 0.7 * u).sin(), z])
        }),
    );
    let Surface::Cone {
        half_angle, apex, ..
    } = s
    else {
        panic!()
    };
    assert!(
        (half_angle - half).abs() < 1e-5,
        "half angle {}",
        half_angle.to_degrees()
    );
    assert!(
        norm(sub(apex, pose([0.0, 0.0, 0.0]))) < 1e-3,
        "apex {apex:?}"
    );
}

#[test]
fn sphere() {
    let (s, _) = fitted(
        Kind::Sphere,
        grid(20, 10, |u, v| {
            let (th, ph) = (TAU * 0.5 * u, 0.3 + 1.2 * v);
            pose([
                6.0 * ph.sin() * th.cos(),
                6.0 * ph.sin() * th.sin(),
                6.0 * ph.cos(),
            ])
        }),
    );
    let Surface::Sphere { radius, center } = s else {
        panic!()
    };
    assert!((radius - 6.0).abs() < 1e-4 && norm(sub(center, pose([0.0; 3]))) < 1e-4);
}

#[test]
fn torus() {
    let (s, _) = fitted(
        Kind::Torus,
        grid(32, 12, |u, v| {
            let (th, ph) = (TAU * 0.5 * u, -1.2 + 2.4 * v);
            let rho = 10.0 + 2.5 * ph.cos();
            pose([rho * th.cos(), rho * th.sin(), 2.5 * ph.sin()])
        }),
    );
    let Surface::Torus { major, minor, .. } = s else {
        panic!()
    };
    assert!(
        (major - 10.0).abs() < 1e-3 && (minor - 2.5).abs() < 1e-3,
        "radii {major} {minor}"
    );
}

#[test]
fn plane() {
    let (s, _) = fitted(
        Kind::Plane,
        grid(5, 5, |u, v| pose([8.0 * u, 3.0 * v + u * u, 0.0])),
    );
    let Surface::Plane { normal, .. } = s else {
        panic!()
    };
    assert!(dot(normal, axis_z()).abs() > 1.0 - 1e-10);
}
