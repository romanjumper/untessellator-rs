//! The NG walk (painting::ExplorerNg, RFC 0001) on the classic walk's cases: what it reads. Not in the
//! painting's flow yet; a case it misreads stays as an ignored test naming the fault, until the walk reads it.

use super::*;
use untessellator::painting::ExplorerNg;

/// The NG walk from `m`'s facet `seed`: the kind and its facets, sorted.
fn read(m: &Mesh, seed: usize) -> (Kind, Vec<usize>) {
    explored_by(&ExplorerNg::default(), m, seed)
}

#[test]
fn ng_takes_a_plane_however_it_is_faceted_and_two_planes_apart() {
    let changes: [(&str, &dyn Fn(&shapes::Soup, u64) -> shapes::Soup); 5] = [
        ("as made", &|s, _| s.clone()),
        ("split", &|s, seed| s.clone().split(seed, 0.4, (0.2, 0.8), |q| q)),
        ("slivers", &|s, seed| s.clone().split(seed, 0.3, (0.01, 0.05), |q| q)),
        ("flipped", &|s, seed| s.clone().flipped(seed, 0.5)),
        ("shuffled", &|s, seed| s.clone().shuffled(seed)),
    ];
    for (how, change) in changes {
        let bad = misread_by(&ExplorerNg::default(), &["plane"], |s, seed, _| change(s, seed));
        assert!(bad.is_empty(), "{how}: {bad:#?}");
    }
    let flat = shapes::plane(4.0, 3.0, 4, 3);
    let n = flat.count();
    let m = flat.clone().and(&flat.map(|[x, y, _]| [0.0, y, x])).mesh();
    for seed in [0, n - 1, n, m.count - 1] {
        let own: Vec<usize> = if seed < n { (0..n).collect() } else { (n..m.count).collect() };
        assert_eq!(read(&m, seed), (Kind::Plane, own), "from {seed}");
    }
}

#[test]
fn ng_takes_a_cylinder_a_cone_and_a_sphere_whole() {
    let bad = misread_by(&ExplorerNg::default(), &["cylinder", "cone", "sphere"], |s, _, _| s.clone());
    assert!(bad.is_empty(), "{bad:#?}");
    let bad = misread_by(&ExplorerNg::default(), &["cylinder"], noisy);
    assert!(bad.is_empty(), "noise: {bad:#?}");
}

#[test]
#[ignore = "known fault: the narrow strip into a fillet read from each facet of its plane as a cylinder on the strip's \
            4 facets and the fillet's first 4 (three rows of corners, which tell a cylinder from two planes no better \
            than a real fillet of two chords does); two cones at a 20 degree crease read from 2 facets of the second \
            cone as a plane on 6 of its facets"]
fn ng_reads_a_strip_into_a_fillet_and_coaxial_cones_face_by_face() {
    use shapes::Profile;
    // the narrow strip the classic walk misreads (its fillet's first strip returned alone, as a plane)
    let strip = Profile::start((0.0, 0.0)).line((1.0, 0.0), 1).arc((1.0, 5.0), 90.0, 6).tangent_line(10.0, 2).extrude(5.0, 2);
    let bad = misread_faces_by(&ExplorerNg::default(), "a narrow strip into a fillet", &strip, true);
    assert!(bad.is_empty(), "{bad:#?}");
    let cones = Profile::start((5.0, 0.0)).line((6.0, 3.0), 3).line((8.0, 5.0), 3).revolve(&quarter());
    let bad = misread_faces_by(&ExplorerNg::default(), "two cones at a 20 degree crease", &cones, false);
    assert!(bad.is_empty(), "{bad:#?}");
}

/// A walk stops at other regions' facets; where they may overlap it takes them as its surface holds them, the whole face.
#[test]
fn ng_leaves_facets_others_own_unless_they_may_overlap_and_stops_when_told() {
    let m = shapes::cylinder(5.0, 4.0, 3, 0.0, 90.0, 12).mesh();
    let owner: Vec<usize> = (0..m.count).map(|f| if f < m.count / 2 { 0 } else { usize::MAX }).collect();
    let over = ExplorerNg { overlap: true, ..ExplorerNg::default() }.explore(m.count - 1, &m, &owner, FaceTol::Chord, m.exact(), &Watch::none());
    assert_eq!((over.surface.kind(), over.facets.len()), (Kind::Cylinder, m.count));
    let got = ExplorerNg::default().explore(m.count - 1, &m, &owner, FaceTol::Chord, m.exact(), &Watch::none());
    assert!(got.facets.iter().all(|&f| f >= m.count / 2), "{:?}", got.facets);
    let (stop, quiet) = (|| true, |_: untessellator::watch::Progress<'_>| {});
    let w = Watch::new(&stop, &quiet);
    let got = ExplorerNg::default().explore(m.count / 2, &m, &vec![usize::MAX; m.count], FaceTol::Chord, m.exact(), &w);
    assert!(got.facets.iter().all(|&f| f < m.count), "{:?}", got.facets);
}

#[test]
fn ng_twice_gives_the_same_result() {
    let m = shapes::torus(10.0, 2.0, -45.0, 45.0, 6, 0.0, 60.0, 12).and(&shapes::cylinder(3.0, 2.0, 2, 0.0, 90.0, 8).moved([30.0, 0.0, 0.0])).mesh();
    let run = |seed: usize| {
        let e = ExplorerNg::default().explore(seed, &m, &vec![usize::MAX; m.count], FaceTol::Chord, m.exact(), &Watch::none());
        format!("{:?} {:?}", e.surface, e.facets)
    };
    for seed in [0, m.count / 3, m.count - 1] {
        assert_eq!(run(seed), run(seed), "from {seed}");
    }
}

/// A cylinder closed by a flat cap cut as a fan from one corner of its rim: the cap's facets have their corners on the
/// rim's circle, so on the cylinder, those along the rim thin slivers; but they face as the cap does, 90 degrees off the
/// cylinder, their planes well fixed. The wall reads as a cylinder of its own facets alone, the cap as a plane of its own.
#[test]
fn ng_leaves_a_cap_cut_in_slivers_along_its_rim_to_the_cap() {
    for (placed, soup) in [
        ("as made", shapes::cylinder_fan_capped(3.0, 2.0, 2, 48)),
        ("turned", shapes::cylinder_fan_capped(3.0, 2.0, 2, 48).turned(30.0).moved([3.0, -2.0, 5.0])),
    ] {
        let m = soup.mesh();
        let wall = 2 * 2 * 48;
        let mut bad = Vec::new();
        // every eighth facet of the wall, each of the cap
        for seed in (0..wall).step_by(8).chain(wall..m.count) {
            let (kind, tris) = read(&m, seed);
            let (want, own): (Kind, Vec<usize>) =
                if seed < wall { (Kind::Cylinder, (0..wall).collect()) } else { (Kind::Plane, (wall..m.count).collect()) };
            if (kind, &tris) != (want, &own) {
                bad.push(format!("{placed}, from {seed}: {kind:?} on {} ({} of the cap)", tris.len(), tris.iter().filter(|&&t| t >= wall).count()));
            }
        }
        assert!(bad.is_empty(), "{bad:#?}");
    }
}

#[test]
fn ng_takes_a_torus_whole() {
    let bad = misread_by(&ExplorerNg::default(), &["torus"], |s, _, _| s.clone());
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn ng_ignores_the_facets_order() {
    let bad = misread_by(&ExplorerNg::default(), &["cylinder", "cone", "sphere"], |s, seed, _| s.clone().shuffled(seed));
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn ng_takes_curves_split_flipped_or_noisy() {
    let flip = |s: &shapes::Soup, seed: u64, _: &dyn Fn(V3) -> V3| s.clone().flipped(seed, 0.5);
    let mut bad = misread_by(&ExplorerNg::default(), &["cylinder", "sphere"], split_onto);
    bad.extend(misread_by(&ExplorerNg::default(), &["cylinder", "cone"], flip));
    bad.extend(misread_by(&ExplorerNg::default(), &["cylinder", "cone"], noisy));
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
#[ignore = "known fault: a cone and a torus split onto them, a sphere and a torus with flipped diagonals or with noise, \
            misread from some seeds (fewer than by the classic walk, but for noise on a sphere): a torus not fitted on \
            a dozen small facets of its own (its starts' tube found wrong), a flipped quad past the bend limit"]
fn ng_takes_curves_split_flipped_or_noisy_all() {
    let flip = |s: &shapes::Soup, seed: u64, _: &dyn Fn(V3) -> V3| s.clone().flipped(seed, 0.5);
    let mut bad = misread_by(&ExplorerNg::default(), &["cone", "torus"], split_onto);
    bad.extend(misread_by(&ExplorerNg::default(), &["sphere", "torus"], flip));
    bad.extend(misread_by(&ExplorerNg::default(), &["sphere", "torus"], noisy));
    assert!(bad.is_empty(), "{} misread: {bad:#?}", bad.len());
}

/// Faces joined tangent or at a crease, as revolved and extruded profiles.
fn joined() -> Vec<(&'static str, shapes::Swept)> {
    use shapes::Profile;
    vec![
        ("cones at a 40 degree crease", Profile::start((5.0, 0.0)).line((5.5, 3.0), 3).line((8.0, 5.0), 3).revolve(&quarter())),
        (
            "a cup",
            Profile::start((2.0, 0.0)).line((8.0, 0.0), 3).arc((8.0, 2.0), 90.0, 4).line((10.0, 8.0), 3).line((11.0, 10.0), 2).revolve(&quarter()),
        ),
        ("a capped cylinder", Profile::start((5.0, 0.0)).line((5.0, 6.0), 3).arc((0.0, 6.0), 60.0, 4).revolve(&quarter())),
        (
            "a cylinder into a cone through a fillet",
            Profile::start((5.0, 0.0)).line((5.0, 4.0), 2).arc((3.0, 4.0), 45.0, 3).tangent_line(4.0, 3).revolve(&quarter()),
        ),
        ("a torus tube into a cone", Profile::start((12.0, 0.0)).arc((10.0, 0.0), 60.0, 4).tangent_line(3.0, 3).revolve(&quarter())),
        ("a wide strip into a fillet", Profile::start((0.0, 0.0)).line((6.0, 0.0), 3).arc((6.0, 5.0), 90.0, 6).tangent_line(10.0, 2).extrude(5.0, 2)),
    ]
}

/// The joined faces read from every seed: the last (JOINED_FAULTS) a fault yet.
const JOINED_FAULTS: usize = 1;

#[test]
fn ng_reads_joined_faces_face_by_face() {
    let cases = joined();
    let bad: Vec<String> =
        cases[..cases.len() - JOINED_FAULTS].iter().flat_map(|(name, s)| misread_faces_by(&ExplorerNg::default(), name, s, false)).collect();
    assert!(bad.is_empty(), "{} misread: {bad:#?}", bad.len());
}

#[test]
#[ignore = "known fault: the wide strip into a fillet read from the fillet's first strip as a plane on it (4 facets): \
            a plane holds a strip of a curve's faceting exactly, and the simplest proven kind wins"]
fn ng_reads_joined_faces_face_by_face_from_every_seed() {
    let bad: Vec<String> = joined().iter().flat_map(|(name, s)| misread_faces_by(&ExplorerNg::default(), name, s, true)).collect();
    assert!(bad.is_empty(), "{} misread: {bad:#?}", bad.len());
}

/// A small cylinder cut evenly in chords of 30 degrees, but in uneven triangles: a facet spans two chords, slanting, and
/// single edges bend 40 to 70 degrees, as the surface does there. Read whole from every facet: whether two facets bend as
/// the surface does decides, not how far.
#[test]
#[ignore = "known fault: read whole from 47 of the 72 facets; from a facet of a skewed row scouting, which stops at 30 \
            degrees, reaches 3 to 5 facets, and the births fit on them a cylinder that holds them exactly and not its own"]
fn ng_takes_a_small_cylinder_cut_in_uneven_triangles_whole() {
    let m = shapes::uneven_cylinder(1.0, 30.0, 6, 1.0, &[1, 0, -1, 0, 1, 0]).mesh();
    let bends: Vec<f64> = (0..m.count).flat_map(|t| m.adjacency[t].iter().map(|e| e.angle).collect::<Vec<_>>()).collect();
    let most = bends.iter().copied().fold(0.0, f64::max);
    assert!(bends.iter().any(|&b| b > 40.0) && most < 70.0, "the edges bend up to {most}");
    let all: Vec<usize> = (0..m.count).collect();
    let bad: Vec<String> = (0..m.count)
        .filter_map(|t| {
            let (kind, tris) = read(&m, t);
            (kind != Kind::Cylinder || tris != all).then(|| format!("from {t}: {kind:?} on {} of {}", tris.len(), m.count))
        })
        .collect();
    assert!(bad.is_empty(), "{bad:#?}");
}

/// The facets of `s`, each wound the other way: facing the other side.
fn turned_over(s: &shapes::Soup) -> shapes::Soup {
    shapes::Soup(s.0.chunks(9).flat_map(|f| [&f[0..3], &f[6..9], &f[3..6]].concat()).collect())
}

/// Two sheets on one surface facing opposite ways, joined along an edge they bend across by 180 degrees less the surface's
/// turn there, facet against facet: the back of a sheet, or the faces of two bodies lying on the same surface. Each sheet is
/// a region of its own.
#[test]
fn ng_keeps_two_sheets_on_one_surface_facing_opposite_ways_apart() {
    let planes = (shapes::plane(4.0, 3.0, 4, 3), shapes::plane(4.0, 3.0, 4, 3).moved([4.0, 0.0, 0.0]));
    let cylinders = (shapes::cylinder(5.0, 4.0, 3, 0.0, 90.0, 9), shapes::cylinder(5.0, 4.0, 3, 90.0, 180.0, 9));
    for (name, (a, b), kind) in [("planes", planes, Kind::Plane), ("cylinders", cylinders, Kind::Cylinder)] {
        let n = a.count();
        let m = a.and(&turned_over(&b)).mesh();
        let across = (0..n).flat_map(|t| m.adjacency[t].iter().filter(|e| e.neighbor >= n).map(|e| e.angle).collect::<Vec<_>>());
        assert!(across.clone().count() > 0 && across.into_iter().all(|b| b > 165.0), "{name}: joined, folded back");
        for seed in [0, n / 2, n - 1, n, m.count - 1] {
            let own: Vec<usize> = if seed < n { (0..n).collect() } else { (n..m.count).collect() };
            assert_eq!(read(&m, seed), (kind, own), "{name}, from {seed}");
        }
    }
}

/// On faces joined the regions overlap where the surfaces of both hold a facet; each facet is painted once all the same, the
/// largest region's that holds it. Kept apart, no two regions share one but where one is weak (a later walk may take its facets).
/// A plane joined tangent to a cylinder cut in fine chords: the first strip of chords beside the plane lies within the
/// tolerance of both (its far rows off the plane by the radius x (1 - cos of the chord's angle)).
#[test]
fn regions_overlap_and_are_painted_each_facet_once() {
    use shapes::Profile;
    use untessellator::painting::{painted, surfaces_ng};
    let tangent =
        ("a plane into a cylinder of fine chords", Profile::start((0.0, 0.0)).line((10.0, 0.0), 4).arc((10.0, 10.0), 30.0, 100).extrude(10.0, 2));
    let mut shared = 0;
    for (name, swept) in joined().into_iter().chain([tangent]) {
        let m = swept.soup.mesh();
        for overlap in [true, false] {
            let regions = surfaces_ng(&m, FaceTol::Chord, ExplorerNg { overlap, ..ExplorerNg::default() }, &Watch::none()).unwrap();
            let held: usize = regions.iter().map(|v| v.support.len()).sum();
            let strong: usize = regions.iter().filter(|v| !v.weak).map(|v| v.support.len()).sum();
            assert!(held >= m.count && (overlap || strong <= m.count), "{name}, overlap {overlap}: {held} held of {}", m.count);
            shared += held - m.count;
            let p = painted(&m, &regions, &Watch::none()).unwrap();
            assert_eq!(p.groups.iter().map(|g| g.tris.len()).sum::<usize>(), m.count, "{name}, overlap {overlap}");
            for g in &p.groups {
                assert!(g.tris.iter().all(|&t| p.owner[t] == g.id as i64), "{name}, overlap {overlap}: group {}", g.id);
                let first = regions.iter().find(|v| v.support.contains(&g.tris[0])).map(|v| v.surface);
                assert_eq!(g.surface, first, "{name}, overlap {overlap}: group {} not the largest region's", g.id);
            }
        }
    }
    assert!(shared > 0, "no facet shared");
}
