//! Joining (join.rs) on a made-up part with known answers: touching strips of one cone, each flat enough to be
//! fitted as a plane on its own, must come out as one cone; a plane painted as two touching halves as one plane, a
//! separate square on it apart; and a hub's end cap, triangulated from its rim alone (every vertex on the hub's
//! cylinder), must not join the cylinder.

use untessellator::fit::fit_region_as;
use untessellator::geom::*;
use untessellator::join::join_neighbours;
use untessellator::mesh::Mesh;
use untessellator::paint::Group;
use untessellator::scaffold::Trace;
use untessellator::surface::{Kind, Surface};
use untessellator::watch::Watch;

#[path = "common/shared.rs"]
mod shared;
use shared::{grid, pose};

const TAU: f64 = std::f64::consts::TAU;

/// The pieces as one mesh, each piece a group fitted as its kind, and each facet's group.
fn painted(pieces: &[(Kind, Vec<f64>)]) -> (Mesh, Vec<Group>, Vec<i64>) {
    let positions: Vec<f64> = pieces.iter().flat_map(|(_, p)| p.iter().copied()).collect();
    let mesh = Mesh::new(positions).unwrap();
    let mut groups: Vec<Group> = Vec::new();
    let mut first = 0;
    for (id, (kind, p)) in pieces.iter().enumerate() {
        let tris: Vec<usize> = (first..first + p.len() / 9).collect();
        first += p.len() / 9;
        let fit = fit_region_as(*kind, &tris, &mesh, &untessellator::watch::Watch::none()).expect("a fit");
        let max_deviation =
            tris.iter().flat_map(|&t| (0..3).map(move |k| (t, k))).map(|(t, k)| fit.surface.distance(mesh.corner(t, k)).abs()).fold(0.0, f64::max);
        groups.push(Group { tol: None, id, tris, painted: Some(*kind), kind: Some(*kind), fit: Some(fit), max_deviation, typed_by: "test" });
    }
    let mut owner = vec![-1i64; mesh.count];
    for g in &groups {
        for &t in &g.tris {
            owner[t] = g.id as i64;
        }
    }
    (mesh, groups, owner)
}

#[test]
fn touching_strips_of_one_cone_join_and_a_cap_stays_off_its_cylinder() {
    let mut pieces: Vec<(Kind, Vec<f64>)> = Vec::new();
    // the hub: a full cylinder of radius 10 on the z axis (the part's axis)
    pieces.push((Kind::Cylinder, grid(48, 4, |u, v| pose([10.0 * (TAU * u).cos(), 10.0 * (TAU * u).sin(), 20.0 * v]))));
    // the hub's top cap as a fan from one rim vertex: every vertex on the cylinder, every facet across it
    let rim = |i: usize| {
        let a = TAU * i as f64 / 48.0;
        pose([10.0 * a.cos(), 10.0 * a.sin(), 20.0])
    };
    let cap: Vec<f64> = (1..47).flat_map(|i| [rim(0), rim(i + 1), rim(i)]).flatten().collect();
    pieces.push((Kind::Plane, cap));
    // the 24 segments of a cone round the same axis (apex at z = 60, 30 degrees), each a plane group of its own:
    // each strip lies between two of the cone's lines through its apex, so it is exactly flat
    let (apex, half) = (60.0, 30f64.to_radians());
    for k in 0..24 {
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
    let (mesh, groups, mut owner) = painted(&pieces);
    let (joined, n) = join_neighbours(&mesh, groups, &mut owner, &Watch::none(), &Trace::off());
    assert_eq!((n, joined.len()), (23, 3), "the strips one group, the hub and its cap apart");
    assert_eq!((joined[0].kind, joined[1].kind), (Some(Kind::Cylinder), Some(Kind::Plane)), "the hub, then its cap");
    let cone = &joined[2];
    assert_eq!(cone.tris.len(), 24 * 6);
    let Some(Surface::Cone { axis, half_angle, .. }) = cone.fit.map(|f| f.surface) else { panic!("one cone: {:?}", cone.kind) };
    let z = normalize(sub(pose([0.0, 0.0, 1.0]), pose([0.0, 0.0, 0.0])));
    assert!(dot(axis, z).abs() > 1.0 - 1e-9, "on the part's axis");
    assert!((half_angle - half).abs() < 1e-6, "half-angle {half_angle}");
    assert!(cone.max_deviation < 1e-6 * mesh.diagonal);
}

#[test]
fn neighbours_on_one_surface_are_joined() {
    // one plane (z = 0): a square painted as two touching halves, and a separate square
    let square = |x0: f64, w: f64| grid(4, 4, move |u, v| pose([x0 + w * u, 10.0 * v, 0.0]));
    let pieces = vec![(Kind::Plane, square(0.0, 5.0)), (Kind::Plane, square(5.0, 5.0)), (Kind::Plane, square(30.0, 10.0))];
    let (mesh, groups, mut owner) = painted(&pieces);
    let (joined, n) = join_neighbours(&mesh, groups, &mut owner, &Watch::none(), &Trace::off());
    assert_eq!(n, 1, "the two halves become one group");
    assert_eq!(joined.len(), 2, "the separate square stays apart");
    assert_eq!(joined[0].tris.len(), 64);
    assert_eq!(joined[0].kind, Some(Kind::Plane));
    assert!(joined[0].max_deviation < 1e-9 * mesh.diagonal);
    for (id, g) in joined.iter().enumerate() {
        assert_eq!(g.id, id);
        assert!(g.tris.iter().all(|&t| owner[t] == id as i64));
    }
}
