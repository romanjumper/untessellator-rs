//! What a fit's points show of its surface (fit_ng::seen_in, rfc/0003-fit-uncertainty.md): the places they take round the
//! curvature, their number, how evenly they are spread and the arc they span. What level that makes: certainty.rs's tests.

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
fn places_spread_evenly_each_count() {
    for places in [3, 4, 5, 7, 15, 30] {
        let got = of(&Z_CYLINDER, &even(places));
        assert_eq!(got.places().count, places, "{places} rulings");
        assert!((got.places().n_eff - places as f64).abs() < 1e-9, "{places} even places counted {}", got.places().n_eff);
        assert!((got.places().arc - 10.0 * (places - 1) as f64).abs() < 1e-6, "{places} places over {}", got.places().arc);
    }
}

#[test]
fn places_bunched_count_for_fewer() {
    // five rulings at 0, 10, 20, 30 and 60 degrees: cells 1, 1, 1, 2, 3 steps, n_eff 64 / 16
    let got = of(&Z_CYLINDER, &bent(even(5), |a| if a > 35.0 { 60.0 } else { a }));
    assert_eq!(got.places().count, 5);
    assert!((got.places().n_eff - 4.0).abs() < 1e-9, "n_eff {}", got.places().n_eff);
    // one ruling moved toward its neighbour step by step: they count for ever fewer as they bunch, down to four
    // at most once the two are within half a step (one place)
    let mut last = 5.0;
    for k in 1..=4 {
        let to = 30.0 - 2.0 * k as f64;
        let got = of(&Z_CYLINDER, &bent(even(5), |a| if (a - 30.0).abs() < 1.0 { to } else { a }));
        let n = got.places().n_eff;
        assert!(n < last || got.places().count == 4, "the ruling at {to} degrees: {n} after {last}");
        last = n;
    }
    assert!(last <= 4.0, "the ruling 2 degrees from its neighbour still apart");
}

#[test]
fn points_along_one_ruling_are_one_place() {
    // a strip one facet wide along the axis: two places, nothing fixed
    let strip = of(&Z_CYLINDER, &cylinder(5.0, 8.0, 6, 0.0, 10.0, 1));
    assert_eq!(strip.places().count, 2);
    // the same rulings in 1 to 6 rows: the same places
    let n: Vec<f64> = (1..=6).map(|rows| of(&Z_CYLINDER, &cylinder(5.0, 4.0, rows, 0.0, 60.0, 6)).places().n_eff).collect();
    assert!(n.iter().all(|&x| (x - n[0]).abs() < 1e-9), "{n:?}");
}

#[test]
fn a_whole_circle_has_no_ends() {
    let got = of(&Z_CYLINDER, &cylinder(5.0, 4.0, 2, 0.0, 360.0, 12));
    assert_eq!(got.places().count, 12);
    assert!((got.places().n_eff - 12.0).abs() < 1e-9, "n_eff {}", got.places().n_eff);
    assert_eq!(got.places().arc, 360.0);
}

#[test]
fn a_torus_shows_its_places_both_ways() {
    // far round its axis (19 places), across its tube on 4
    let s = Surface::Torus { axis: [0.0, 0.0, 1.0], center: [0.0, 0.0, 0.0], major: 10.0, minor: 2.0 };
    let Seen::Torus { axis, tube } = of(&s, &torus(10.0, 2.0, 0.0, 90.0, 3, 0.0, 180.0, 18)) else { panic!("not a torus's") };
    assert_eq!((axis.count, tube.count), (19, 4));
    assert!((axis.arc - 180.0).abs() < 1e-6 && (tube.arc - 90.0).abs() < 1e-6, "{axis:?}, {tube:?}");
    // told by the fewer: across it on 9
    let got = of(&s, &torus(10.0, 2.0, 0.0, 80.0, 8, 0.0, 180.0, 18));
    assert_eq!(got.places().count, 9);
}

#[test]
fn the_fit_carries_it_moved_turned_or_scaled_alike() {
    let base = even(9);
    let places = |soup: Soup| {
        let m = soup.mesh();
        let (never, told) = (|| false, |_: untessellator::watch::Progress<'_>| {});
        let watch = Watch::new(&never, &told);
        let all: Vec<usize> = (0..m.count).collect();
        fit_region_why(Kind::Cylinder, &all, &m, reach(&m), &watch).ok().map(|f| {
            let p = f.seen.places();
            (p.count, (p.n_eff * 1e6).round(), (p.arc * 1e4).round())
        })
    };
    let at = places(base.clone());
    assert_eq!(at, Some((9, 9e6, 80e4)));
    for (what, soup) in [("moved", base.clone().moved([3.0, -7.0, 2.0])), ("turned", base.clone().turned(37.0)), ("scaled", base.scaled(10.0))] {
        assert_eq!(places(soup), at, "{what}");
    }
}

/// A sphere's places along its patch's longest direction are its rows of facet corners across it (its meridians, or
/// its parallels, whichever way the patch runs longest), however the grid lies; corners of one row one place.
#[test]
fn a_spheres_places_are_its_rows_along_its_longest_direction() {
    let s = Surface::Sphere { center: [0.0, 0.0, 0.0], radius: 5.0 };
    let cases = [
        // longest round the axis: 60 degrees in 6 columns, 7 meridians (20 degrees across, 2 rows)
        ("a band round the axis", sphere(5.0, -10.0, 10.0, 2, 0.0, 60.0, 6), 7),
        // longest along the meridians: 60 degrees in 6 rows, 7 parallels (20 degrees round, 2 columns)
        ("a strip along the meridians", sphere(5.0, -30.0, 30.0, 6, 0.0, 20.0, 2), 7),
        // a walk's first birth: 12 facets, 2 rows by 3 columns (30 degrees round, 20 across): 4 meridians
        ("a dozen facets", sphere(5.0, -10.0, 10.0, 2, 0.0, 30.0, 3), 4),
    ];
    for (name, soup, places) in cases {
        for deg in [0.0, 37.0] {
            let got = of(&s, &soup.clone().turned(deg));
            assert_eq!(got.places().count, places, "{name}, turned {deg}: {got:?}");
            // each place at its corners' mean: a row a little off the direction measured along moves it a hair
            assert!((got.places().n_eff - places as f64).abs() < 0.01, "{name}, turned {deg}: {got:?}");
        }
    }
    // off the equator the longest direction is a great circle and the meridians converge: a meridian's corners at 30
    // and 50 degrees lie apart along it, the outer ones by more than half a step (so 7 to 9 places), however turned
    let band = sphere(5.0, 30.0, 50.0, 2, 0.0, 60.0, 6);
    let at = of(&s, &band);
    assert!((7..=9).contains(&at.places().count), "a band at 40 degrees: {at:?}");
    let turned = of(&s, &band.turned(37.0));
    assert_eq!(turned.places().count, at.places().count, "a band at 40 degrees, turned: {turned:?}");
    assert!((turned.places().n_eff - at.places().n_eff).abs() < 1e-5, "a band at 40 degrees, turned: {turned:?} against {at:?}");
}

/// A sphere's facets are one strip where every corner of theirs is on their outline: one row of them, whichever way it runs and
/// however long, not two.
#[test]
fn a_spheres_facets_are_one_strip_on_one_row() {
    let s = Surface::Sphere { center: [0.0, 0.0, 0.0], radius: 5.0 };
    let strip = |soup: &Soup| matches!(of(&s, soup), Seen::Sphere { strip: true, .. });
    for deg in [0.0, 37.0] {
        assert!(strip(&sphere(5.0, 30.0, 40.0, 1, 0.0, 360.0, 40).turned(deg)), "a ring's band, turned {deg}");
        assert!(strip(&sphere(5.0, -30.0, 30.0, 6, 0.0, 10.0, 1).turned(deg)), "along a meridian, turned {deg}");
        assert!(!strip(&sphere(5.0, 30.0, 50.0, 2, 0.0, 360.0, 40).turned(deg)), "two rows, turned {deg}");
        assert!(!strip(&sphere(5.0, -10.0, 10.0, 2, 0.0, 30.0, 3).turned(deg)), "a dozen facets, turned {deg}");
    }
}

/// The arc the places span is told, however many they are and however large the radius.
#[test]
fn the_arc_is_the_one_the_places_span() {
    let s = Surface::Cylinder { axis: [0.0, 0.0, 1.0], point: [0.0, 0.0, 0.0], radius: 500.0 };
    for arc in [0.8, 4.0, 8.0, 20.0] {
        for steps in [4, 14] {
            let got = of(&s, &cylinder(500.0, 4.0, 2, 0.0, arc, steps)).places();
            assert_eq!(got.count, steps + 1, "{arc} degrees: {got:?}");
            assert!((got.arc - arc).abs() < 1e-6, "{arc} degrees: {got:?}");
        }
    }
}

/// A plane shows its facets, whether one has a right-angled corner (a face's rectangle split in two), and whether a
/// corner lies off it past the diagonal's tolerance.
#[test]
fn a_plane_shows_its_facets_their_right_corners_and_how_flat() {
    let z = Surface::Plane { origin: [0.0, 0.0, 0.0], normal: [0.0, 0.0, 1.0] };
    let h = 3f64.sqrt() / 2.0;
    let equilateral = |x: f64| [x, 0.0, 0.0, x + 1.0, 0.0, 0.0, x + 0.5, h, 0.0];
    let shown = |soup: &Soup| match of(&z, soup) {
        Seen::Plane { facets, right, off } => (facets, right, off),
        other => panic!("not a plane's: {other:?}"),
    };
    assert_eq!(shown(&Soup(equilateral(0.0).to_vec())), (1, false, false), "one equilateral facet");
    assert_eq!(shown(&Soup(vec![0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 1.0, 0.0])), (1, true, false), "one right-angled facet");
    let three = Soup([equilateral(0.0), equilateral(2.0), equilateral(4.0)].concat());
    assert_eq!(shown(&three), (3, false, false), "three equilateral facets apart");
    let grid = plane(4.0, 3.0, 2, 2);
    assert_eq!(shown(&grid), (8, true, false), "a 2 x 2 grid of quads");
    // the same grid bent a little out of its plane (a corner 1e-3 off, past 1e-5 of the diagonal)
    let bent = grid.map(|[x, y, zz]| [x, y, zz + 1e-3 * (x / 4.0) * (x / 4.0)]);
    assert!(shown(&bent).2, "a bent grid");
}

/// A cone's taper: how much its radius changes over its facets, in how far they lie off it, the mesh's tolerance at least;
/// one fitted to a cylinder's facets shows next to none.
#[test]
fn a_cone_shows_how_much_its_radius_changes() {
    let soup = cylinder(5.0, 4.0, 2, 0.0, 90.0, 9);
    // the radius 5 at z = 0, `to` at z = 4
    let cone = |to: f64| {
        let half_angle = ((to - 5.0) / 4.0).atan();
        let s = Surface::Cone { axis: [0.0, 0.0, 1.0], apex: [0.0, 0.0, -5.0 / half_angle.tan()], half_angle };
        (
            s,
            soup.clone().map(|[x, y, z]| {
                let k = 1.0 + (to - 5.0) * z / 4.0 / 5.0;
                [x * k, y * k, z]
            }),
        )
    };
    let taper = |s: &Surface, soup: &Soup| match of(s, soup) {
        Seen::Cone { taper, .. } => taper,
        other => panic!("not a cone's: {other:?}"),
    };
    let (s, on) = cone(6.0);
    let want = 1.0 / on.mesh().exact();
    assert!((taper(&s, &on) / want - 1.0).abs() < 1e-6, "{} (expected {want})", taper(&s, &on));
    // the cylinder's own facets, off it by up to the whole change
    assert!(taper(&s, &soup) < 1.1, "{}", taper(&s, &soup));
}
