//! The superposition walk (painting::Superposition, RFC 0001) on the classic walk's cases: what it reads. Not in the
//! painting's flow yet; a case it misreads stays as an ignored test naming the fault, until the walk reads it.

use super::*;
use untessellator::painting::Superposition;

/// The superposition walk from `m`'s facet `seed`: the kind and its facets, sorted.
fn read(m: &Mesh, seed: usize) -> (Kind, Vec<usize>) {
    explored_by(&Superposition, m, seed)
}

#[test]
fn superposition_takes_a_plane_however_it_is_faceted_and_two_planes_apart() {
    let changes: [(&str, &dyn Fn(&shapes::Soup, u64) -> shapes::Soup); 5] = [
        ("as made", &|s, _| s.clone()),
        ("split", &|s, seed| s.clone().split(seed, 0.4, (0.2, 0.8), |q| q)),
        ("slivers", &|s, seed| s.clone().split(seed, 0.3, (0.01, 0.05), |q| q)),
        ("flipped", &|s, seed| s.clone().flipped(seed, 0.5)),
        ("shuffled", &|s, seed| s.clone().shuffled(seed)),
    ];
    for (how, change) in changes {
        let bad = misread_by(&Superposition, &["plane"], |s, seed, _| change(s, seed));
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
fn superposition_takes_a_cylinder_a_cone_and_a_sphere_whole() {
    let bad = misread_by(&Superposition, &["cylinder", "cone", "sphere"], |s, _, _| s.clone());
    assert!(bad.is_empty(), "{bad:#?}");
    let bad = misread_by(&Superposition, &["cylinder"], noisy);
    assert!(bad.is_empty(), "noise: {bad:#?}");
}

#[test]
fn superposition_reads_a_strip_into_a_fillet_and_coaxial_cones_face_by_face() {
    use shapes::Profile;
    // the narrow strip the classic walk misreads (its fillet's first strip returned alone, as a plane)
    let strip = Profile::start((0.0, 0.0)).line((1.0, 0.0), 1).arc((1.0, 5.0), 90.0, 6).tangent_line(10.0, 2).extrude(5.0, 2);
    let bad = misread_faces_by(&Superposition, "a narrow strip into a fillet", &strip, true);
    assert!(bad.is_empty(), "{bad:#?}");
    let cones = Profile::start((5.0, 0.0)).line((6.0, 3.0), 3).line((8.0, 5.0), 3).revolve(&quarter());
    let bad = misread_faces_by(&Superposition, "two cones at a 20 degree crease", &cones, false);
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn superposition_leaves_facets_others_own_and_stops_when_told() {
    let m = shapes::cylinder(5.0, 4.0, 3, 0.0, 90.0, 12).mesh();
    let owner: Vec<usize> = (0..m.count).map(|f| if f < m.count / 2 { 0 } else { usize::MAX }).collect();
    let got = Superposition.explore(m.count - 1, &m, &owner, FaceTol::Chord, m.exact(), &Watch::none());
    assert!(got.facets.iter().all(|&f| f >= m.count / 2), "{:?}", got.facets);
    let (stop, quiet) = (|| true, |_: untessellator::watch::Progress<'_>| {});
    let w = Watch::new(&stop, &quiet);
    let got = Superposition.explore(m.count / 2, &m, &vec![usize::MAX; m.count], FaceTol::Chord, m.exact(), &w);
    assert!(got.facets.iter().all(|&f| f < m.count), "{:?}", got.facets);
}

#[test]
fn superposition_twice_gives_the_same_result() {
    let m = shapes::torus(10.0, 2.0, -45.0, 45.0, 6, 0.0, 60.0, 12).and(&shapes::cylinder(3.0, 2.0, 2, 0.0, 90.0, 8).moved([30.0, 0.0, 0.0])).mesh();
    let run = |seed: usize| {
        let e = Superposition.explore(seed, &m, &vec![usize::MAX; m.count], FaceTol::Chord, m.exact(), &Watch::none());
        format!("{:?} {:?}", e.surface, e.facets)
    };
    for seed in [0, m.count / 3, m.count - 1] {
        assert_eq!(run(seed), run(seed), "from {seed}");
    }
}

#[test]
fn superposition_takes_a_torus_whole() {
    let bad = misread_by(&Superposition, &["torus"], |s, _, _| s.clone());
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn superposition_ignores_the_facets_order() {
    let bad = misread_by(&Superposition, &["cylinder", "cone", "sphere"], |s, seed, _| s.clone().shuffled(seed));
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn superposition_takes_curves_split_flipped_or_noisy() {
    let flip = |s: &shapes::Soup, seed: u64, _: &dyn Fn(V3) -> V3| s.clone().flipped(seed, 0.5);
    let mut bad = misread_by(&Superposition, &["cylinder", "sphere"], split_onto);
    bad.extend(misread_by(&Superposition, &["cylinder", "cone"], flip));
    bad.extend(misread_by(&Superposition, &["cylinder", "cone"], noisy));
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
#[ignore = "known fault: a cone and a torus split onto them, a sphere and a torus with flipped diagonals or with noise, \
            misread from some seeds (fewer than by the classic walk, but for noise on a sphere): a torus not fitted on \
            a dozen small facets of its own (its starts' tube found wrong), a flipped quad past the bend limit"]
fn superposition_takes_curves_split_flipped_or_noisy_all() {
    let flip = |s: &shapes::Soup, seed: u64, _: &dyn Fn(V3) -> V3| s.clone().flipped(seed, 0.5);
    let mut bad = misread_by(&Superposition, &["cone", "torus"], split_onto);
    bad.extend(misread_by(&Superposition, &["sphere", "torus"], flip));
    bad.extend(misread_by(&Superposition, &["sphere", "torus"], noisy));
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
fn superposition_reads_joined_faces_face_by_face() {
    let cases = joined();
    let bad: Vec<String> =
        cases[..cases.len() - JOINED_FAULTS].iter().flat_map(|(name, s)| misread_faces_by(&Superposition, name, s, false)).collect();
    assert!(bad.is_empty(), "{} misread: {bad:#?}", bad.len());
}

#[test]
#[ignore = "known fault: the wide strip into a fillet read from the fillet's first strip as a plane on it (4 facets): \
            a plane holds a strip of a curve's faceting exactly, and the simplest proven kind wins"]
fn superposition_reads_joined_faces_face_by_face_from_every_seed() {
    let bad: Vec<String> = joined().iter().flat_map(|(name, s)| misread_faces_by(&Superposition, name, s, true)).collect();
    assert!(bad.is_empty(), "{} misread: {bad:#?}", bad.len());
}
