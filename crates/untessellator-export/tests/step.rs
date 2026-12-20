//! The STEP writer on solids made by hand: a face that is the whole of its closed surface (no loop in the model) is
//! bounded all the same, a sphere by a vertex loop at its pole, a torus by its two seams; a body with a cavity is a
//! BREP_WITH_VOIDS.

use untessellator_core::brep::{Brep, Face, FaceSurface, Frame, Shell};
use untessellator_export::step;

/// A solid of one body, one shell and the one face on `surface` with no loop.
fn whole(surface: FaceSurface) -> Brep {
    Brep {
        tolerance: 1e-5,
        bodies: 1,
        shells: vec![Shell { body: 0, void: false }],
        vertices: vec![],
        edges: vec![],
        faces: vec![Face { surface, same_sense: true, loops: vec![], body: 0, shell: 0, fit: None }],
        demoted: 0,
        demotions: Vec::new(),
        mesh_volume: 0.0,
        facet_face: Vec::new(),
    }
}

/// The entities of `text` of the type `kind`, each its parameters' text.
fn entities<'a>(text: &'a str, kind: &str) -> Vec<&'a str> {
    let tag = format!("={kind}(");
    text.lines().filter_map(|l| l.split_once(&tag).map(|(_, rest)| rest.trim_end_matches(");"))).collect()
}

fn frame() -> Frame {
    Frame { origin: [1.0, 2.0, 3.0], axis: [0.0, 0.0, 1.0], ref_dir: [1.0, 0.0, 0.0] }
}

/// A whole sphere: one face bounded by a vertex loop, its vertex at the pole on the frame's axis.
#[test]
fn a_whole_sphere_is_bounded_by_a_vertex_loop_at_its_pole() {
    let text = step::write(&whole(FaceSurface::Sphere { frame: frame(), radius: 10.0 }), "sphere");
    assert_eq!(entities(&text, "ADVANCED_FACE").len(), 1);
    assert_eq!(entities(&text, "SPHERICAL_SURFACE").len(), 1);
    assert_eq!(entities(&text, "VERTEX_LOOP").len(), 1);
    assert_eq!(entities(&text, "EDGE_CURVE").len(), 0);
    assert_eq!(entities(&text, "VERTEX_POINT").len(), 1);
    assert!(text.contains("CARTESIAN_POINT('',(1.000000000000000E0,2.000000000000000E0,1.300000000000000E1))"), "the pole: {text}");
    assert_eq!(entities(&text, "MANIFOLD_SOLID_BREP").len(), 1);
}

/// A whole torus: one face bounded by one loop of its two seams, the outer parallel and a meridian, each run both
/// ways from their one vertex on the outer equator.
#[test]
fn a_whole_torus_is_bounded_by_its_seams() {
    let text = step::write(&whole(FaceSurface::Torus { frame: frame(), major: 10.0, minor: 3.0 }), "torus");
    assert_eq!(entities(&text, "ADVANCED_FACE").len(), 1);
    assert_eq!(entities(&text, "TOROIDAL_SURFACE").len(), 1);
    assert_eq!(entities(&text, "VERTEX_POINT").len(), 1);
    assert!(text.contains("CARTESIAN_POINT('',(1.400000000000000E1,2.000000000000000E0,3.000000000000000E0))"), "the vertex: {text}");
    let circles = entities(&text, "CIRCLE");
    assert_eq!(circles.len(), 2);
    assert!(
        circles.iter().any(|c| c.ends_with(",1.300000000000000E1")) && circles.iter().any(|c| c.ends_with(",3.000000000000000E0")),
        "{circles:?}"
    );
    assert_eq!(entities(&text, "EDGE_CURVE").len(), 2);
    let loops = entities(&text, "EDGE_LOOP");
    assert_eq!(loops.len(), 1);
    assert_eq!(loops[0].matches('#').count(), 4, "each seam both ways: {}", loops[0]);
    let oriented = entities(&text, "ORIENTED_EDGE");
    assert_eq!((oriented.iter().filter(|o| o.ends_with(".T.")).count(), oriented.iter().filter(|o| o.ends_with(".F.")).count()), (2, 2));
}

/// Two nested boxes' worth of faces, the inner a void: written as one BREP_WITH_VOIDS whose void is an
/// ORIENTED_CLOSED_SHELL turned round, its faces written facing out of the cavity (sense and bounds reversed).
#[test]
fn a_body_with_a_void_is_a_brep_with_voids() {
    let plane = |z: f64| FaceSurface::Plane { frame: Frame { origin: [0.0, 0.0, z], axis: [0.0, 0.0, 1.0], ref_dir: [1.0, 0.0, 0.0] } };
    let face = |z: f64, shell: usize| Face { surface: plane(z), same_sense: true, loops: vec![], body: 0, shell, fit: None };
    let b = Brep {
        tolerance: 1e-5,
        bodies: 1,
        shells: vec![Shell { body: 0, void: false }, Shell { body: 0, void: true }],
        vertices: vec![],
        edges: vec![],
        faces: vec![face(0.0, 0), face(1.0, 1)],
        demoted: 0,
        demotions: Vec::new(),
        mesh_volume: 0.0,
        facet_face: Vec::new(),
    };
    let text = step::write(&b, "hollow");
    assert_eq!(entities(&text, "MANIFOLD_SOLID_BREP").len(), 0);
    let solids = entities(&text, "BREP_WITH_VOIDS");
    assert_eq!(solids.len(), 1);
    let voids = entities(&text, "ORIENTED_CLOSED_SHELL");
    assert_eq!(voids.len(), 1);
    assert!(voids[0].ends_with(",.F."), "turned round: {}", voids[0]);
    let faces = entities(&text, "ADVANCED_FACE");
    assert_eq!((faces[0].ends_with(",.T."), faces[1].ends_with(",.F.")), (true, true), "the void's face reversed: {faces:?}");
}
