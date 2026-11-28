//! Supergroups on a made-up part with known answers: strips of one cone, each flat enough to be fitted as a plane on
//! its own, must come out as one cone; a plane in two pieces as one plane; and a hub's end cap, triangulated from
//! its rim alone (every vertex on the hub's cylinder), must not join the cylinder.

use untessellator::fit::fit_region_as;
use untessellator::geom::*;
use untessellator::mesh::Mesh;
use untessellator::paint::Group;
use untessellator::supergroup::{find_supergroups, join_neighbours};
use untessellator::surface::{Kind, Surface};

const TAU: f64 = std::f64::consts::TAU;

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

/// The pieces as one mesh, each piece a group fitted as its kind.
fn painted(pieces: &[(Kind, Vec<f64>)]) -> (Mesh, Vec<Group>) {
    let positions: Vec<f64> = pieces.iter().flat_map(|(_, p)| p.iter().copied()).collect();
    let mesh = Mesh::new(positions);
    let mut groups: Vec<Group> = Vec::new();
    let mut first = 0;
    for (id, (kind, p)) in pieces.iter().enumerate() {
        let tris: Vec<usize> = (first..first + p.len() / 9).collect();
        first += p.len() / 9;
        let fit = fit_region_as(*kind, &tris, &mesh).expect("a fit");
        let max_deviation = tris
            .iter()
            .flat_map(|&t| (0..3).map(move |k| (t, k)))
            .map(|(t, k)| fit.surface.distance(mesh.corner(t, k)).abs())
            .fold(0.0, f64::max);
        groups.push(Group {
            id,
            tris,
            painted: Some(*kind),
            kind: Some(*kind),
            fit: Some(fit),
            max_deviation,
            typed_by: "test",
            supergroup: None,
            freeform: None,
        });
    }

    (mesh, groups)
}

#[test]
fn strips_of_one_cone_and_a_split_plane() {
    let mut pieces: Vec<(Kind, Vec<f64>)> = Vec::new();
    // the hub: a full cylinder of radius 10 on the z axis (the part's axis)
    pieces.push((
        Kind::Cylinder,
        grid(48, 4, |u, v| {
            pose([10.0 * (TAU * u).cos(), 10.0 * (TAU * u).sin(), 20.0 * v])
        }),
    ));
    // every other one of 24 segments of a cone round the same axis (apex at z = 60, 30 degrees): each strip lies
    // between two of the cone's lines through its apex, so it is exactly flat
    let (apex, half) = (60.0, 30f64.to_radians());
    for k in (0..24).step_by(2) {
        pieces.push((
            Kind::Plane,
            grid(1, 3, move |u, v| {
                let a = TAU * (k as f64 + u) / 24.0;
                let z = 30.0 + 20.0 * v;
                let r = (apex - z) * half.tan();
                pose([r * a.cos(), r * a.sin(), z])
            }),
        ));
    }
    // one plane (z = -5) in two separate squares
    for x0 in [-30.0, 20.0] {
        pieces.push((
            Kind::Plane,
            grid(4, 4, move |u, v| {
                pose([x0 + 10.0 * u, -5.0 + 10.0 * v, -5.0])
            }),
        ));
    }
    // the hub's top cap as a fan from one rim vertex: every vertex on the cylinder, every facet across it
    let rim = |i: usize| {
        let a = TAU * i as f64 / 48.0;
        pose([10.0 * a.cos(), 10.0 * a.sin(), 20.0])
    };
    let cap: Vec<f64> = (1..47)
        .flat_map(|i| [rim(0), rim(i + 1), rim(i)])
        .flatten()
        .collect();
    pieces.push((Kind::Plane, cap));

    let (mesh, groups) = painted(&pieces);

    let found = find_supergroups(&mesh, &groups);
    assert_eq!(found.len(), 2, "{found:?}");
    let cone = &found[0];
    assert_eq!(
        cone.members,
        (1..=12).collect::<Vec<_>>(),
        "the twelve strips"
    );
    let Surface::Cone {
        axis, half_angle, ..
    } = cone.surface
    else {
        panic!("one cone: {cone:?}")
    };
    let z = normalize(sub(pose([0.0, 0.0, 1.0]), pose([0.0, 0.0, 0.0])));
    assert!(dot(axis, z).abs() > 1.0 - 1e-9, "on the part's axis");
    assert!((half_angle - half).abs() < 1e-6, "half-angle {half_angle}");
    assert!(cone.max_deviation < 1e-6 * mesh.diagonal);
    let plane = &found[1];
    assert_eq!(
        (plane.kind(), plane.members.clone()),
        (Kind::Plane, vec![13, 14])
    );
    // the cap (15) is on no supergroup: not the hub's (0)
}

#[test]
fn neighbours_on_one_surface_are_joined_first() {
    // one plane (z = 0): a square painted as two touching halves, and a separate square
    let square = |x0: f64, w: f64| grid(4, 4, move |u, v| pose([x0 + w * u, 10.0 * v, 0.0]));
    let pieces = vec![
        (Kind::Plane, square(0.0, 5.0)),
        (Kind::Plane, square(5.0, 5.0)),
        (Kind::Plane, square(30.0, 10.0)),
    ];
    let (mesh, groups) = painted(&pieces);
    let mut owner: Vec<i64> = (0..mesh.count).map(|_| -1).collect();
    for g in &groups {
        for &t in &g.tris {
            owner[t] = g.id as i64;
        }
    }
    let (joined, n) = join_neighbours(&mesh, groups, &mut owner);
    assert_eq!(n, 1, "the two halves become one group");
    assert_eq!(joined.len(), 2);
    assert_eq!(joined[0].tris.len(), 64);
    assert_eq!(joined[0].kind, Some(Kind::Plane));
    assert!(joined[0].max_deviation < 1e-9 * mesh.diagonal);
    for (id, g) in joined.iter().enumerate() {
        assert_eq!(g.id, id);
        assert!(g.tris.iter().all(|&t| owner[t] == id as i64));
    }
    // then the supergroup: the joined square and the separate one, apart on the plane
    let left = find_supergroups(&mesh, &joined);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].members, vec![0, 1]);
}
