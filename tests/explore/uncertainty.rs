//! The fit's uncertainty along its curvature (fit_ng::uncertainty_of, rfc/0003-fit-uncertainty.md): from the places
//! its points take round the curvature, their number and how evenly they are spread.

use super::shapes::{Soup, cylinder, plane, sphere, torus};
use super::*;
use untessellator::fit_ng::{Seen, fit_region_why, seen_in};

/// The points' merge reach the walk gives: SHORT_REACH (2.5) x the mesh's tolerance.
fn reach(m: &Mesh) -> f64 {
    2.5 * m.exact()
}

fn of(s: &Surface, soup: &Soup) -> Seen {
    let m = soup.mesh();
    let (never, told) = (|| false, |_: untessellator::watch::Progress<'_>| {});
    let watch = Watch::new(&never, &told);
    let all: Vec<usize> = (0..m.count).collect();
    seen_in(s, &all, &m, reach(&m), &watch)
}

const Z_CYLINDER: Surface = Surface::Cylinder { axis: [0.0, 0.0, 1.0], point: [0.0, 0.0, 0.0], radius: 5.0 };

/// A cylinder patch on `places` rulings 10 degrees apart.
fn even(places: usize) -> Soup {
    cylinder(5.0, 4.0, 2, 0.0, 10.0 * (places - 1) as f64, places - 1)
}

/// `soup` with each point's angle round z put through `f` (degrees), its radius and height kept.
fn bent(soup: Soup, f: impl Fn(f64) -> f64) -> Soup {
    soup.map(|[x, y, z]| {
        let (r, a) = (x.hypot(y), f(y.atan2(x).to_degrees()).to_radians());
        [r * a.cos(), r * a.sin(), z]
    })
}

#[test]
fn places_spread_evenly_halve_the_uncertainty_as_their_checks_double() {
    for (places, u) in [(3, 1.0), (4, 1.0), (5, 0.5), (7, 0.25), (15, 1.0 / 12.0), (30, 1.0 / 27.0)] {
        let got = of(&Z_CYLINDER, &even(places));
        assert_eq!(got.places().count, places, "{places} rulings");
        assert!((got.places().n_eff - places as f64).abs() < 1e-9, "{places} even places counted {}", got.places().n_eff);
        assert!((got.u() - u).abs() < 1e-9, "{places} places: U {} (expected {u})", got.u());
    }
}

#[test]
fn places_bunched_count_for_fewer() {
    // five rulings at 0, 10, 20, 30 and 60 degrees: cells 1, 1, 1, 2, 3 steps, n_eff 64 / 16
    let got = of(&Z_CYLINDER, &bent(even(5), |a| if a > 35.0 { 60.0 } else { a }));
    assert_eq!(got.places().count, 5);
    assert!((got.places().n_eff - 4.0).abs() < 1e-9, "n_eff {}", got.places().n_eff);
    assert_eq!(got.u(), 1.0);
    // one ruling moved toward its neighbour step by step: the uncertainty rises from 0.5 as the places bunch, then
    // is 1 once the two are within half a step (one place: four left, none past the circle's three)
    let mut last = 0.5;
    for k in 1..=4 {
        let to = 30.0 - 2.0 * k as f64;
        let got = of(&Z_CYLINDER, &bent(even(5), |a| if (a - 30.0).abs() < 1.0 { to } else { a }));
        assert!(got.u() > last || (got.u() == 1.0 && last == 1.0), "the ruling at {to} degrees: U {} after {last}", got.u());
        last = got.u();
    }
    assert_eq!(last, 1.0, "the ruling 2 degrees from its neighbour still apart");
}

#[test]
fn points_along_one_ruling_are_one_place() {
    // a strip one facet wide along the axis: two places, nothing fixed
    let strip = of(&Z_CYLINDER, &cylinder(5.0, 8.0, 6, 0.0, 10.0, 1));
    assert_eq!((strip.places().count, strip.u()), (2, 1.0));
    // the same rulings in 1 to 6 rows: the same places
    let u: Vec<f64> = (1..=6).map(|rows| of(&Z_CYLINDER, &cylinder(5.0, 4.0, rows, 0.0, 60.0, 6)).u()).collect();
    assert!(u.iter().all(|&x| (x - u[0]).abs() < 1e-12), "{u:?}");
}

#[test]
fn a_whole_circle_has_no_ends() {
    let got = of(&Z_CYLINDER, &cylinder(5.0, 4.0, 2, 0.0, 360.0, 12));
    assert_eq!(got.places().count, 12);
    assert!((got.places().n_eff - 12.0).abs() < 1e-9, "n_eff {}", got.places().n_eff);
}

#[test]
fn a_torus_is_as_unsure_as_its_tube() {
    // far round its axis (19 places), across its tube on 4: the tube's count
    let s = Surface::Torus { axis: [0.0, 0.0, 1.0], center: [0.0, 0.0, 0.0], major: 10.0, minor: 2.0 };
    let got = of(&s, &torus(10.0, 2.0, 0.0, 90.0, 3, 0.0, 180.0, 18));
    assert_eq!((got.places().count, got.u()), (4, 1.0));
    // across it on 9: fixed better, though not as well as round its axis
    let got = of(&s, &torus(10.0, 2.0, 0.0, 80.0, 8, 0.0, 180.0, 18));
    assert_eq!(got.places().count, 9);
    assert!((got.u() - 1.0 / 6.0).abs() < 1e-9, "U {}", got.u());
}

#[test]
fn the_fit_carries_it_moved_turned_or_scaled_alike() {
    let base = even(9);
    let u = |soup: Soup| {
        let m = soup.mesh();
        let (never, told) = (|| false, |_: untessellator::watch::Progress<'_>| {});
        let watch = Watch::new(&never, &told);
        let all: Vec<usize> = (0..m.count).collect();
        fit_region_why(Kind::Cylinder, &all, &m, reach(&m), &watch).map(|f| (f.seen.places().count, f.seen.u())).ok()
    };
    let at = u(base.clone()).map(|(p, x)| (p, (x * 1e9).round()));
    assert_eq!(at, Some((9, (1e9 / 6.0f64).round())));
    for (what, soup) in [("moved", base.clone().moved([3.0, -7.0, 2.0])), ("turned", base.clone().turned(37.0)), ("scaled", base.scaled(10.0))] {
        let got = u(soup).map(|(p, x)| (p, (x * 1e9).round()));
        assert_eq!(got, at, "{what}");
    }
}

/// A sphere's places along its patch's longest direction are its rows of facet corners across it (its meridians, or
/// its parallels, whichever way the patch runs longest), however the grid lies; corners of one row one place.
#[test]
fn a_spheres_places_are_its_rows_along_its_longest_direction() {
    let s = Surface::Sphere { center: [0.0, 0.0, 0.0], radius: 5.0 };
    let cases = [
        // longest round the axis: 60 degrees in 6 columns, 7 meridians (20 degrees across, 2 rows)
        ("a band round the axis", sphere(5.0, -10.0, 10.0, 2, 0.0, 60.0, 6), 7, 0.25),
        // longest along the meridians: 60 degrees in 6 rows, 7 parallels (20 degrees round, 2 columns)
        ("a strip along the meridians", sphere(5.0, -30.0, 30.0, 6, 0.0, 20.0, 2), 7, 0.25),
        // a walk's first birth: 12 facets, 2 rows by 3 columns (30 degrees round, 20 across): 4 meridians, nothing
        // fixed
        ("a dozen facets", sphere(5.0, -10.0, 10.0, 2, 0.0, 30.0, 3), 4, 1.0),
    ];
    for (name, soup, places, u) in cases {
        for deg in [0.0, 37.0] {
            let got = of(&s, &soup.clone().turned(deg));
            assert_eq!(got.places().count, places, "{name}, turned {deg}: {got:?}");
            // each place at its corners' mean: a row a little off the direction measured along moves it a hair
            assert!((got.u() - u).abs() < 1e-3, "{name}, turned {deg}: U {} (expected {u}), {got:?}", got.u());
        }
    }
    // off the equator the longest direction is a great circle and the meridians converge: a meridian's corners at 30
    // and 50 degrees lie apart along it, the outer ones by more than half a step (so 7 to 9 places), however turned
    let band = sphere(5.0, 30.0, 50.0, 2, 0.0, 60.0, 6);
    let at = of(&s, &band);
    assert!((7..=9).contains(&at.places().count), "a band at 40 degrees: {at:?}");
    let turned = of(&s, &band.turned(37.0));
    assert_eq!(turned.places().count, at.places().count, "a band at 40 degrees, turned: {turned:?}");
    assert!((turned.u() - at.u()).abs() < 1e-6, "a band at 40 degrees, turned: {turned:?} against {at:?}");
}

/// Points along a short arc fix its radius poorly however many: 15 rulings evenly spread (U 1/12 by their count)
/// floored at 0.6 under 1 degree, 0.4 under 5, 0.2 under 10, by their count from 10 on; a whole circle is no arc.
#[test]
fn a_short_arc_floors_the_uncertainty() {
    let s = Surface::Cylinder { axis: [0.0, 0.0, 1.0], point: [0.0, 0.0, 0.0], radius: 500.0 };
    for (arc, u) in [(0.8, 0.6), (4.0, 0.4), (8.0, 0.2), (20.0, 1.0 / 12.0)] {
        let got = of(&s, &cylinder(500.0, 4.0, 2, 0.0, arc, 14));
        assert_eq!(got.places().count, 15, "{arc} degrees: {got:?}");
        assert!((got.u() - u).abs() < 1e-9, "{arc} degrees: U {} (expected {u}), {got:?}", got.u());
    }
    // the floor goes by the arc, not the places: 5 rulings over 4 degrees keep their own 0.5
    let five = of(&s, &cylinder(500.0, 4.0, 2, 0.0, 4.0, 4));
    assert!((five.u() - 0.5).abs() < 1e-9, "{five:?}");
}

/// A plane's uncertainty: 1 on one facet, 0.5 on one with a right-angled corner (a face's rectangle split in two),
/// that over the facets' number; 0.4 once a corner lies off it past the diagonal's tolerance, however many.
#[test]
fn a_planes_uncertainty_goes_by_its_facets_their_right_corners_and_how_flat() {
    let z = Surface::Plane { origin: [0.0, 0.0, 0.0], normal: [0.0, 0.0, 1.0] };
    let h = 3f64.sqrt() / 2.0;
    let equilateral = |x: f64| [x, 0.0, 0.0, x + 1.0, 0.0, 0.0, x + 0.5, h, 0.0];
    let one = Soup(equilateral(0.0).to_vec());
    assert_eq!(of(&z, &one).u(), 1.0, "one equilateral facet");
    let right = Soup(vec![0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    assert_eq!(of(&z, &right).u(), 0.5, "one right-angled facet");
    // three equilateral facets apart (no corner square): 1/3
    let three = Soup([equilateral(0.0), equilateral(2.0), equilateral(4.0)].concat());
    assert!((of(&z, &three).u() - 1.0 / 3.0).abs() < 1e-12, "{:?}", of(&z, &three));
    // a 2 x 2 grid of quads, 8 right-angled facets: 0.5 / 8
    let grid = plane(4.0, 3.0, 2, 2);
    let got = of(&z, &grid);
    assert_eq!(got.places().count, 8, "{got:?}");
    assert!((got.u() - 0.5 / 8.0).abs() < 1e-12, "{got:?}");
    // the same grid bent a little out of its plane (a corner 1e-3 off, past 1e-5 of the diagonal): 0.4
    let bent = grid.map(|[x, y, zz]| [x, y, zz + 1e-3 * (x / 4.0) * (x / 4.0)]);
    assert_eq!(of(&z, &bent).u(), 0.4, "a bent grid");
}
