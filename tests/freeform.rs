//! Freeform forms on made-up surfaces: an involute extruded in flat strips is an extrusion (a B-spline profile swept
//! along the axis) holding every vertex; the same flank twisted round the axis (helical) in one strip, two rows of
//! vertices, is a ruled surface; in three strips it is neither, and no surface is fitted; a smooth bump sampled on a
//! grid is a B-spline patch.

use untessellator::freeform::{describe, FreeformKind, FreeformKinds, FreeformSurface};
use untessellator::geom::*;
use untessellator::mesh::Mesh;

/// The involute of a circle of radius r at roll angle a.
fn involute(r: f64, a: f64) -> [f64; 2] {
    [r * (a.cos() + a * a.sin()), r * (a.sin() - a * a.cos())]
}

/// The flank as strips: `n` profile segments, `rows` rows along z over 0..h, the profile turned by twist x z / h
/// round the z axis, then posed off the coordinate axes.
fn flank(n: usize, rows: usize, h: f64, twist: f64) -> Mesh {
    let pose = |q: V3| {
        let (a, b) = (0.3f64, 0.5f64);
        let r1 = [
            q[0],
            q[1] * a.cos() - q[2] * a.sin(),
            q[1] * a.sin() + q[2] * a.cos(),
        ];
        add(
            [
                r1[0] * b.cos() + r1[2] * b.sin(),
                r1[1],
                -r1[0] * b.sin() + r1[2] * b.cos(),
            ],
            [4.0, 1.0, -3.0],
        )
    };
    let at = |i: usize, j: usize| {
        let p = involute(10.0, 0.1 + 0.6 * i as f64 / n as f64);
        let z = h * j as f64 / rows as f64;
        let w = twist * z / h;
        pose([
            p[0] * w.cos() - p[1] * w.sin(),
            p[0] * w.sin() + p[1] * w.cos(),
            z,
        ])
    };
    let mut pos = Vec::new();
    for i in 0..n {
        for j in 0..rows {
            let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
            for q in [a, b, c, a, c, d] {
                pos.extend_from_slice(&q);
            }
        }
    }
    let mut mesh = Mesh::new(pos);
    mesh.freeform = FreeformKinds::ALL;
    mesh
}

#[test]
fn an_extruded_involute_is_an_extrusion() {
    let mesh = flank(24, 3, 8.0, 0.0);
    let tris: Vec<usize> = (0..mesh.count).collect();
    let (f, worst) = describe(&tris, &mesh);
    assert_eq!(f.kind, FreeformKind::Extrusion);
    let Some(FreeformSurface::Extrusion(e)) = &f.surface else {
        panic!("no surface")
    };
    assert!(worst <= 1e-5 * mesh.diagonal, "worst {worst}");
    assert!(
        e.profile.points.len() < 25,
        "fewer control points than profile points: {}",
        e.profile.points.len()
    );
    assert!(
        (e.to - e.from - 8.0).abs() < 1e-9,
        "length {}",
        e.to - e.from
    );
    for t in 0..mesh.count {
        for k in 0..3 {
            assert!(e.distance(mesh.corner(t, k)) <= worst + 1e-12);
        }
    }
}

#[test]
fn a_helical_flank_is_not_an_extrusion() {
    let mesh = flank(24, 3, 8.0, 0.3);
    let tris: Vec<usize> = (0..mesh.count).collect();
    let (f, worst) = describe(&tris, &mesh);
    assert_eq!(f.kind, FreeformKind::Patch);
    assert!(f.surface.is_none() && worst.is_nan());
}

#[test]
fn a_twisted_strip_is_ruled() {
    let mesh = flank(24, 1, 8.0, 0.3);
    let tris: Vec<usize> = (0..mesh.count).collect();
    let (f, worst) = describe(&tris, &mesh);
    assert_eq!(f.kind, FreeformKind::Ruled);
    let Some(FreeformSurface::Ruled(r)) = &f.surface else {
        panic!("no surface")
    };
    assert!(worst <= 1e-5 * mesh.diagonal, "worst {worst}");
    assert!(
        r.first.points.len() < 25,
        "{} control points",
        r.first.points.len()
    );
    for t in 0..mesh.count {
        for k in 0..3 {
            assert!(r.distance(mesh.corner(t, k)) <= worst + 1e-12);
        }
    }
}

#[test]
fn a_smooth_bump_is_a_patch() {
    let n = 12;
    let at = |i: usize, j: usize| {
        let (x, y) = (i as f64 / n as f64 * 3.0, j as f64 / n as f64 * 2.0);
        [x, y, 0.2 * (x * 0.8).sin() * (y * 1.1).cos()]
    };
    let mut pos = Vec::new();
    for i in 0..n {
        for j in 0..n {
            let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
            for q in [a, b, c, a, c, d] {
                pos.extend_from_slice(&q);
            }
        }
    }
    let mut mesh = Mesh::new(pos);
    mesh.freeform = FreeformKinds::ALL;
    let tris: Vec<usize> = (0..mesh.count).collect();
    let (f, worst) = describe(&tris, &mesh);
    assert_eq!(f.kind, FreeformKind::Patch);
    let Some(FreeformSurface::Patch(p)) = &f.surface else {
        panic!("no surface")
    };
    assert!(worst <= 1e-5 * mesh.diagonal, "worst {worst}");
    assert!(
        p.nu * p.nv * 2 <= (n + 1) * (n + 1),
        "{} x {} control points",
        p.nu,
        p.nv
    );
    for t in 0..mesh.count {
        for k in 0..3 {
            assert!(p.distance(mesh.corner(t, k)) <= worst + 1e-12);
        }
    }
}

#[test]
fn freeform_forms_are_off_by_default() {
    let mut mesh = flank(24, 3, 8.0, 0.0);
    mesh.freeform = FreeformKinds::NONE;
    let tris: Vec<usize> = (0..mesh.count).collect();
    let (f, worst) = describe(&tris, &mesh);
    assert_eq!(f.kind, FreeformKind::Patch);
    assert!(f.surface.is_none() && worst.is_nan());
    assert_eq!(Mesh::new(vec![0.0; 9]).freeform, FreeformKinds::NONE);
    // only the forms allowed: the twisted strip is ruled only when ruled surfaces are
    let mut mesh = flank(24, 1, 8.0, 0.3);
    mesh.freeform = FreeformKinds::parse("extrusion,patch").unwrap();
    let (f, _) = describe(&tris[..mesh.count], &mesh);
    assert_ne!(f.kind, FreeformKind::Ruled);
    assert_eq!(
        FreeformKinds::parse("ruled,extrusion").unwrap().to_string(),
        "extrusion,ruled"
    );
    assert!(FreeformKinds::parse("spline").is_err());
}
