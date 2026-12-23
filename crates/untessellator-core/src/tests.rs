use super::brep::FaceSurface;
use super::*;

/// A closed cylinder of `radius` and `height` along z, `n` facets round, outward-facing.
fn cylinder(radius: f64, height: f64, n: u32) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
    let mut positions = Vec::new();
    for z in [0.0, height] {
        for i in 0..n {
            let a = std::f64::consts::TAU * f64::from(i) / f64::from(n);
            positions.push([radius * a.cos(), radius * a.sin(), z]);
        }
    }
    positions.push([0.0, 0.0, 0.0]);
    positions.push([0.0, 0.0, height]);
    let (bottom, top) = (2 * n, 2 * n + 1);
    let mut triangles = Vec::new();
    for i in 0..n {
        let j = (i + 1) % n;
        triangles.push([i, j, n + j]);
        triangles.push([i, n + j, n + i]);
        triangles.push([bottom, j, i]);
        triangles.push([top, n + i, n + j]);
    }
    (positions, triangles)
}

#[test]
fn a_tessellated_cylinder_is_fitted_a_cylinder_and_two_planes() {
    let (radius, height) = (10.0, 20.0);
    let (positions, triangles) = cylinder(radius, height, 64);
    let made = reconstruct(&positions, &triangles, 0.01).unwrap();
    let faces = &made.brep.faces;
    let cylinder_radius: Vec<f64> = faces
        .iter()
        .filter_map(|f| match f.surface {
            FaceSurface::Cylinder { radius, .. } => Some(radius),
            _ => None,
        })
        .collect();
    let planes = faces.iter().filter(|f| matches!(f.surface, FaceSurface::Plane { .. })).count();
    assert_eq!((cylinder_radius.len(), planes, faces.len()), (1, 2, 3));
    assert!((cylinder_radius[0] - radius).abs() < 1e-3, "radius {}", cylinder_radius[0]);
    assert_eq!((made.brep.surface_faces(), made.brep.facet_faces(), made.brep.bodies), (3, 0, 1));
}

#[test]
fn hostile_meshes_are_refused_not_panicked_on() {
    let (positions, triangles) = cylinder(1.0, 1.0, 8);
    assert!(reconstruct(&positions, &[], 0.01).is_err());
    assert!(reconstruct(&positions, &[[0, 1, 99]], 0.01).is_err());
    assert!(reconstruct(&positions, &triangles, f64::NAN).is_err());
    assert!(reconstruct(&positions, &triangles, 0.0).is_err());
    let mut bad = positions.clone();
    bad[0] = [f64::NAN, 0.0, 0.0];
    assert!(reconstruct(&bad, &triangles, 0.01).is_err());
    // open: the top cap left out
    let open: Vec<[u32; 3]> = triangles.iter().enumerate().filter(|(k, _)| k % 4 != 3).map(|(_, t)| *t).collect();
    assert!(reconstruct(&positions, &open, 0.01).is_err());
    // every vertex on one point: no extent
    let flat = vec![[1.0, 1.0, 1.0]; 3];
    assert!(reconstruct(&flat, &[[0, 1, 2]], 0.01).is_err());
}

/// The cylinder as a mesh of its own, and a facet number past it.
fn cylinder_mesh() -> (mesh::Mesh, usize) {
    let (positions, triangles) = cylinder(3.0, 10.0, 24);
    let flat: Vec<f64> = triangles.iter().flat_map(|t| t.iter().flat_map(|&i| positions[i as usize])).collect();
    let mesh = mesh::Mesh::new(flat).unwrap();
    let past = mesh.count + 2;
    (mesh, past)
}

#[test]
fn a_facet_the_mesh_has_none_of_gets_an_empty_answer() {
    use measurements::{face_distance, face_distances, grown_outline, shared_edge, shrunk_outline};
    use painting::Explorer;
    let (mesh, past) = cylinder_mesh();
    let w = watch::Watch::none();
    let plane = surface::Surface::Plane { origin: [0.0; 3], normal: [0.0, 0.0, 1.0] };
    for t in [past, usize::MAX] {
        assert!(mesh.corner(t, 0).iter().all(|c| c.is_nan()));
        assert!(mesh.edges(t).is_empty());
        assert_eq!(mesh.parts(&[t], &w), vec![vec![t]]);
        assert!(!mesh.shared_corners(&[t, t, t], 1, &w));
        assert_eq!(face_distance(t, &mesh, &plane), 0.0);
        assert!(face_distances(t, &mesh, &plane).iter().all(|d| d.is_nan()));
        assert_eq!((shared_edge(&mesh, t, 0), shared_edge(&mesh, 0, t)), (0.0, 0.0));
        assert_eq!(grown_outline((2.0, 3.0), t, &mesh, |_| true), (2.0, 3.0));
        assert_eq!(shrunk_outline((2.0, 3.0), t, &mesh, |_| true), (2.0, 3.0));
        // a region naming it is one nothing fits
        for kind in [surface::Kind::Plane, surface::Kind::Cylinder, surface::Kind::Cone, surface::Kind::Sphere, surface::Kind::Torus] {
            assert!(fit::fit_region_as(kind, &[0, t, 1], &mesh, &w).is_none());
            assert!(fit_ng::fit_region_as(kind, &[0, t, 1], &mesh, mesh.exact(), &w).is_none());
        }
        assert_eq!((fit::gather(&[0, t], &mesh, &w).n, fit_ng::gather(&[0, t], &mesh, &w).n), (0, 0));
        // a plane's checks read it as a facet with no neighbour
        let (facets, plane_of, set) = ([0, t, 1], vec![0; mesh.count], plane_detection::Settings::default());
        for check in [
            plane_detection::alike_beside,
            plane_detection::gentle_outline,
            plane_detection::open_strip,
            plane_detection::creased_round,
            plane_detection::stands_apart,
        ] {
            check(&mesh, &facets, &plane_of, 0, &set);
        }
        plane_detection::flat_inside(&mesh, &facets, &plane_of, 0, &set, &w);
        assert!(!plane_detection::chord_across_walls(&mesh, &[t], &plane_of, 0, &set, 1.0, &w));
        assert!(!plane_detection::chord_of_curve(&mesh, &facets, &plane_of, 1, &set, 1.0, &w));
        // a walk from it explores nothing
        let free = vec![usize::MAX; mesh.count];
        assert!(painting::Classic.explore(t, &mesh, &free, measurements::FaceTol::Chord, mesh.exact(), &w).facets.is_empty());
        assert!(painting::ExplorerNg::default().explore(t, &mesh, &free, measurements::FaceTol::Chord, mesh.exact(), &w).facets.is_empty());
    }
    assert!(mesh.corner(0, 3).iter().all(|c| c.is_nan()));
    assert!(mesh.corner(0, 2).iter().all(|c| c.is_finite()));
}

#[test]
fn a_painting_of_another_mesh_is_measured_and_reported() {
    use painting::{Group, Painted};
    let (mesh, past) = cylinder_mesh();
    let w = watch::Watch::none();
    let n = mesh.count;
    let plane = surface::Surface::Plane { origin: [0.0; 3], normal: [0.0, 0.0, 1.0] };
    let group = |id: usize, tris: Vec<usize>| Group { id, tris, surface: Some(plane), patch: None, max_deviation: 0.0, tol: None };
    let bugs = |p: &Painted| {
        let dev = measurements::measure(&mesh, p, &w);
        assert_eq!((dev.levels.len(), dev.triangle.len(), dev.groups.len()), (3 * n, n, p.groups.len()));
        measurements::outline(&mesh, &p.owner, &w);
        validate::counts(&validate::validate(&mesh, p, &dev, &w)).0
    };
    // a facet past the mesh, and owners that end before it does
    let p = Painted { groups: vec![group(0, vec![0, past, usize::MAX])], owner: vec![0], fills: 1, unpainted: 0 };
    assert_eq!(bugs(&p), 2);
    // what its owners do not reach is in no group: all but the first facet's area
    let dev = measurements::measure(&mesh, &p, &w);
    assert!(dev.share[3] > 0.9 && dev.share[3] < 1.0, "{:?}", dev.share);
    // no owners at all
    assert_eq!(bugs(&Painted { groups: vec![group(0, (0..n).collect())], owner: vec![], fills: 1, unpainted: 0 }), n);
    // groups numbered otherwise than by their place
    let halves = Painted {
        groups: vec![group(7, (0..n / 2).collect()), group(usize::MAX, (n / 2..n).collect())],
        owner: (0..n).map(|t| i64::from(t >= n / 2)).collect(),
        fills: 2,
        unpainted: 0,
    };
    assert_eq!(bugs(&halves), 2);
    // a painting that fits has none
    let whole = Painted { groups: vec![group(0, (0..n).collect())], owner: vec![0; n], fills: 1, unpainted: 0 };
    assert_eq!(bugs(&whole), 0);
}

#[test]
fn numbers_that_do_not_fit_get_no_answer() {
    use geom::{clamped, solve_n, wcov, wmean};
    let w = watch::Watch::none();
    // a system that is not square
    assert!(solve_n(&[vec![1.0, 2.0], vec![3.0]], &[1.0, 2.0]).is_none());
    assert!(solve_n(&[vec![1.0]], &[1.0, 2.0, 3.0]).is_none());
    assert!(solve_n(&[vec![], vec![]], &[1.0, 2.0]).is_none());
    assert!(solve_n(&[vec![1.0, 2.0, 3.0], vec![1.0, 5.0, 3.0]], &[1.0, 2.0]).is_none());
    assert_eq!(solve_n(&[vec![2.0, 0.0], vec![0.0, 4.0]], &[2.0, 4.0]), Some(vec![1.0, 1.0]));
    // weights past the points count for nothing
    assert_eq!(wmean(&w, &[[1.0, 2.0, 3.0]], &[1.0; 4], 1.0), [1.0, 2.0, 3.0]);
    assert_eq!(wcov(&w, &[[1.0, 2.0, 3.0]], &[1.0; 4], 1.0, [1.0, 2.0, 3.0]), [0.0; 6]);
    // bounds that are no range hold nothing; a range holds as clamp does
    assert!(clamped(1.0, 2.0, 1.0).is_nan() && clamped(1.0, f64::NAN, 2.0).is_nan() && clamped(1.0, 0.0, f64::NAN).is_nan());
    assert_eq!((clamped(0.5, 1.0, 2.0), clamped(1.5, 1.0, 2.0), clamped(9.0, 1.0, 2.0), clamped(3.0, 3.0, 3.0)), (1.0, 1.5, 2.0, 3.0));
    assert!(clamped(f64::NAN, 1.0, 2.0).is_nan());
    // a region numbered past any list
    let added = steps::Event::RegionAdded { region: usize::MAX, kind: surface::Kind::Plane, facets: vec![0, 9] };
    let merged = steps::Event::Merged { from: usize::MAX, into: usize::MAX - 1, refitted: None };
    assert_eq!(steps::owners(&[(0, added.clone())], 2), vec![usize::MAX, usize::MAX]);
    assert_eq!(steps::owners(&[(0, added), (1, merged)], 2), vec![usize::MAX - 1, usize::MAX]);
    // a line of more points than a count holds
    let flat = nurbs::Nurbs::new(
        [1, 1],
        [2, 2],
        vec![[0.0; 3], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
        [vec![0.0, 0.0, 1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]],
        &w,
    );
    assert!(flat.unwrap().iso(0, 0.5, usize::MAX, &w).is_empty());
}

/// A mesh's tolerance is its own fields (`diagonal`, `on_rel`), which a caller may write: with one that is no length
/// the flows still end, with an answer or a refusal.
#[test]
fn a_tolerance_that_is_no_length_ends_the_flows() {
    use pipeline::{Flow, Options, untessellate};
    use std::sync::atomic::{AtomicUsize, Ordering};
    type Change = fn(&mut mesh::Mesh);
    let changes: [Change; 5] = [|m| m.on_rel = -1.0, |m| m.on_rel = 0.0, |m| m.on_rel = f64::NAN, |m| m.diagonal = f64::NAN, |m| m.diagonal = -1.0];
    for change in changes {
        for flow in [Flow::Classic, Flow::Ng] {
            for tol in [None, Some(1e-3)] {
                let (mut mesh, _) = cylinder_mesh();
                change(&mut mesh);
                // a run that would go on for ever is stopped, and fails here
                let asks = AtomicUsize::new(0);
                let stop = || asks.fetch_add(1, Ordering::Relaxed) > 50_000_000;
                let got = untessellate(mesh, &Options { flow, tol, ..Options::default() }, &watch::Watch::new(&stop, &|_| {}));
                assert!(!matches!(got, Err(watch::Error::Cancelled)), "{flow:?}, tol {tol:?}: it did not end");
            }
        }
    }
}
