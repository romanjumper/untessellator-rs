//! A painting with patches (painted_with): each patch's connected parts its groups, its facets taken from the regions
//! that held them, measured against the patch.

use super::super::measurements::{NO_LEVEL, Verdict, measure};
use super::super::patch::{Patch, fit};
use super::*;

/// A saddle z = (x² - y²)/10 over [-5, 5]², n x n cells of two facets each (cell (i, j)'s facets 2(i n + j) and the
/// next).
fn saddle(n: usize) -> Mesh {
    let g = |i: usize, j: usize| {
        let (x, y) = (-5.0 + 10.0 * i as f64 / n as f64, -5.0 + 10.0 * j as f64 / n as f64);
        [x, y, (x * x - y * y) / 10.0]
    };
    let mut flat = Vec::new();
    for i in 0..n {
        for j in 0..n {
            for tri in [[g(i, j), g(i + 1, j), g(i, j + 1)], [g(i + 1, j), g(i + 1, j + 1), g(i, j + 1)]] {
                for p in tri {
                    flat.extend(p);
                }
            }
        }
    }
    Mesh::new(flat).unwrap()
}

/// The facets of the cells with i in `rows`.
fn cells(n: usize, rows: std::ops::Range<usize>) -> Vec<usize> {
    rows.flat_map(|i| (0..n).flat_map(move |j| [2 * (i * n + j), 2 * (i * n + j) + 1])).collect()
}

/// A region holding every facet, on the plane z = 0 (a painter's region the patch takes facets from).
fn flat_region(mesh: &Mesh) -> Region {
    let all: Vec<usize> = (0..mesh.count).collect();
    Region {
        surface: Surface::Plane { origin: [0.0; 3], normal: [0.0, 0.0, 1.0] },
        support: all.clone(),
        tol: 1.0,
        kept: false,
        cloud: all,
        weak: false,
    }
}

fn patched(mesh: &Mesh, facets: &[usize]) -> (Patch, Patched) {
    let tol = mesh.exact();
    let p = fit(mesh, facets, tol, &Watch::none()).unwrap_or_else(|e| panic!("{}", e.why()));
    let given = Patched { surface: p.surface.clone(), facets: facets.to_vec(), tol };
    (p, given)
}

/// A patch over half the facets takes them from the region that held them all: one group on the patch, named Patch,
/// judged by its tolerance, measured against it as the fit measured it; the region keeps the rest.
#[test]
fn a_patch_takes_its_facets_and_is_measured_against_its_surface() {
    let n = 20;
    let mesh = saddle(n);
    let half = cells(n, 0..10);
    let (p, given) = patched(&mesh, &half);
    let w = Watch::none();
    let painted = painted_with(&mesh, &[flat_region(&mesh)], std::slice::from_ref(&given), &w).unwrap();
    assert_eq!(painted.groups.len(), 2);
    let (region, patch) = (&painted.groups[0], &painted.groups[1]);
    assert_eq!((region.surface.is_some(), region.patch.is_none(), region.tris.len()), (true, true, mesh.count - half.len()));
    assert_eq!((patch.surface, patch.patch.as_ref(), patch.tol, patch.kind()), (None, Some(&p.surface), Some(given.tol), None));
    let mut tris = patch.tris.clone();
    tris.sort_unstable();
    assert_eq!(tris, half);
    assert!(half.iter().all(|&t| painted.owner[t] == 1) && painted.unpainted == 0);
    assert_eq!((group_name(patch), group_name(region)), ("Patch 2".to_string(), "Plane 1".to_string()));
    assert_eq!((type_counts(&painted.groups), patch_count(&painted.groups)), ([1, 0, 0, 0, 0, 0], 1));
    // measured against the patch as its fit measured it: each corner from its foot on it
    let dev = measure(&mesh, &painted, &w);
    let d = dev.groups[1];
    assert!((patch.max_deviation - p.worst).abs() <= 1e-3 * given.tol, "{} against {}", patch.max_deviation, p.worst);
    assert!((d.max - p.worst).abs() <= 1e-3 * given.tol, "{} against {}", d.max, p.worst);
    assert_eq!(d.verdict, Verdict::On);
    // every corner of the patch's facets has its level, off none
    assert!(half.iter().all(|&t| (0..3).all(|k| dev.levels[3 * t + k] > NO_LEVEL as f32)));
}

/// A patch over two pieces apart is two groups on the one surface; with no patch, painted_with paints as painted.
#[test]
fn a_patch_in_two_pieces_is_two_groups_on_one_surface() {
    let n = 20;
    let mesh = saddle(n);
    let (_, whole) = patched(&mesh, &cells(n, 0..n));
    let mut two = cells(n, 0..5);
    two.extend(cells(n, 12..n));
    let given = Patched { facets: two, ..whole };
    let w = Watch::none();
    let both = painted_with(&mesh, &[flat_region(&mesh)], std::slice::from_ref(&given), &w).unwrap();
    let on: Vec<&Group> = both.groups.iter().filter(|g| g.patch.is_some()).collect();
    assert_eq!(on.len(), 2);
    assert!(on.iter().all(|g| g.patch.as_ref() == Some(&given.surface)));
    assert_eq!(on.iter().map(|g| g.tris.len()).sum::<usize>(), given.facets.len());
    assert_eq!(both.groups.iter().filter(|g| g.surface.is_some()).count(), 1);
    // no patch: as painted
    let plain = painted(&mesh, &[flat_region(&mesh)], &w).unwrap();
    let with = painted_with(&mesh, &[flat_region(&mesh)], &[], &w).unwrap();
    let seen = |p: &Painted| p.groups.iter().map(|g| (g.id, g.tris.clone(), g.surface, g.patch.is_some(), g.tol)).collect::<Vec<_>>();
    assert_eq!((seen(&plain), &plain.owner), (seen(&with), &with.owner));
}
