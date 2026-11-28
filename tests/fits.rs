//! Each fitter on an exact tessellation of its own primitive, posed off the axes: the parameters must come back.

use untessellator::fit::{classify, fit_region_as};
use untessellator::geom::*;
use untessellator::mesh::Mesh;
use untessellator::surface::{Kind, Surface};

/// A (u, v) grid on `f`, two triangles per cell, as flat positions.
fn grid(nu: usize, nv: usize, f: impl Fn(f64, f64) -> V3) -> Vec<f64> {
    let mut p = Vec::new();
    for i in 0..nu {
        for j in 0..nv {
            let (u0, u1) = (i as f64 / nu as f64, (i + 1) as f64 / nu as f64);
            let (v0, v1) = (j as f64 / nv as f64, (j + 1) as f64 / nv as f64);
            let (a, b, c, d) = (f(u0, v0), f(u1, v0), f(u1, v1), f(u0, v1));
            for q in [a, b, c, a, c, d] {
                p.extend_from_slice(&q);
            }
        }
    }
    p
}

/// A rigid pose off the coordinate axes.
fn pose(q: V3) -> V3 {
    let (a, b) = (0.4f64, 0.7f64);
    let r1 = [
        q[0],
        q[1] * a.cos() - q[2] * a.sin(),
        q[1] * a.sin() + q[2] * a.cos(),
    ];
    let r2 = [
        r1[0] * b.cos() + r1[2] * b.sin(),
        r1[1],
        -r1[0] * b.sin() + r1[2] * b.cos(),
    ];
    add(r2, [3.0, -2.0, 5.0])
}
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
    assert_eq!(classify(&all, &mesh).fit.map(|f| f.kind()), Some(kind));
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
