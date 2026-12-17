//! The solid (brep.rs): the exact test parts become solids of one face per group on its own surface, every edge an
//! exact line or circle; an open mesh is refused. Where SolidCraft is installed (solidcraft-cli on the PATH, or
//! $SOLIDCRAFT_CLI), it builds each and finds it closed, every face kept, its volume the mesh's, and no edge off its
//! faces or its vertices. Meshes made here: bodies touching along an edge, the right way out or not, come apart; a
//! sliver filling a T-junction is absorbed; a mesh with no area or no volume is refused; `brep::check` refuses a
//! mesh that is no solid before any painting, counting its defects.

mod common;

use common::testdata;
use untessellator::{brep, geom::*, mesh::Mesh, painting, solidcraft, step, stl};

const EXACT: [&str; 5] = ["ball-seat", "cone-sweep", "countersunk-plate", "SampleBracket", "tangent-fillet"];

fn painted(name: &str) -> (Mesh, painting::Painted) {
    let mesh = Mesh::new(stl::load(&testdata().join(format!("{name}.stl"))).unwrap()).unwrap();
    let painted = common::hints::painted(&mesh);
    (mesh, painted)
}

fn volume(mesh: &Mesh) -> f64 {
    (0..mesh.count).map(|t| dot(mesh.corner(t, 0), cross(mesh.corner(t, 1), mesh.corner(t, 2))) / 6.0).sum::<f64>().abs()
}

#[test]
fn exact_parts_become_exact_solids() {
    let available = solidcraft::available();
    if !available {
        println!("{} not found: the solids are not built in SolidCraft", solidcraft::cli());
    }
    let dir = std::env::temp_dir().join(format!("untessellator-brep-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let results: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = EXACT
            .map(|name| {
                let dir = &dir;
                scope.spawn(move || {
                    let (mesh, painted) = painted(name);
                    let b = brep::build(&mesh, &painted).unwrap();
                    let text = step::write(&b, name);
                    assert_eq!(b.bodies, 1, "{name}");
                    assert_eq!(b.surface_faces(), painted.groups.len(), "{name}: one face per group");
                    assert_eq!((b.facet_faces(), b.demoted), (0, 0), "{name}: no facets");
                    assert_eq!(b.curve_counts()[2], 0, "{name}: every edge a line or a circle");
                    assert!(text.starts_with("ISO-10303-21;") && text.ends_with("END-ISO-10303-21;\n"));
                    if !available {
                        return (name, b.surface_faces(), None);
                    }
                    let path = dir.join(format!("{name}.step"));
                    std::fs::write(&path, &text).unwrap();
                    let json = solidcraft::eval(&path).unwrap().replace([' ', '\n'], "");
                    assert!(json.contains("\"closed\":true"), "{name}: SolidCraft finds it open: {json}");
                    assert!(
                        json.contains(&format!("\"faces\":{},", b.surface_faces())),
                        "{name}: SolidCraft kept other than {} faces: {json}",
                        b.surface_faces()
                    );
                    let v: f64 = json
                        .split("\"volume_mm3\":")
                        .nth(1)
                        .and_then(|r| r.split([',', '}']).next())
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(f64::NAN);
                    // gaps between an edge and its vertices or faces are ours (SolidCraft's own conversions it
                    // may still find fault with)
                    for ours in ["Bad Gap", "lie off their faces"] {
                        assert!(!json.contains(ours), "{name}: SolidCraft finds {ours}: {json}");
                    }
                    let mv = volume(&mesh);
                    assert!((v - mv).abs() <= 5e-3 * mv, "{name}: volume {v}, the mesh's {mv}");
                    (name, b.surface_faces(), Some((v, mv)))
                })
            })
            .into_iter()
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let _ = std::fs::remove_dir_all(&dir);
    for (name, faces, v) in results {
        match v {
            Some((v, mv)) => println!("{name:<20} {faces:>3} faces, volume {v:.3} (mesh {mv:.3})"),
            None => println!("{name:<20} {faces:>3} faces"),
        }
    }
}

#[test]
fn an_open_mesh_is_refused() {
    let (mesh, painted) = painted("strip-fillet-A");
    let err = brep::build(&mesh, &painted).err().expect("open");
    assert!(err.contains("not closed"), "{err}");
}

/// A unit cube's 12 facets, outward, at `o`; turned inside out when `inward`.
fn cube(o: V3, inward: bool) -> Vec<f64> {
    let quads = [
        [[0, 0, 0], [0, 1, 0], [1, 1, 0], [1, 0, 0]],
        [[0, 0, 1], [1, 0, 1], [1, 1, 1], [0, 1, 1]],
        [[0, 0, 0], [1, 0, 0], [1, 0, 1], [0, 0, 1]],
        [[0, 1, 0], [0, 1, 1], [1, 1, 1], [1, 1, 0]],
        [[0, 0, 0], [0, 0, 1], [0, 1, 1], [0, 1, 0]],
        [[1, 0, 0], [1, 1, 0], [1, 1, 1], [1, 0, 1]],
    ];
    let mut out = Vec::new();
    for q in quads {
        for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
            let t = if inward { [t[0], t[2], t[1]] } else { t };
            for v in t {
                for k in 0..3 {
                    out.push(o[k] + v[k] as f64);
                }
            }
        }
    }
    out
}

fn solid(positions: Vec<f64>) -> Result<brep::Brep, String> {
    let mesh = Mesh::new(positions).unwrap();
    let painted = common::hints::painted(&mesh);
    brep::build(&mesh, &painted)
}

#[test]
fn bodies_touching_along_an_edge_come_apart() {
    for inward in [false, true] {
        let mut p = cube([0.0; 3], inward);
        p.extend(cube([1.0, 1.0, 0.0], inward));
        let b = solid(p).unwrap();
        assert_eq!((b.bodies, b.surface_faces()), (2, 12), "inward {inward}");
    }
}

#[test]
fn a_sliver_filling_a_t_junction_is_absorbed() {
    // the top's edge from (0,1,1) to (1,1,1) split at its middle on the side face, the sliver closing the top
    let mut p = cube([0.0; 3], false);
    // the side y = 1's first facet, (0,1,0),(0,1,1),(1,1,1), as two through (0.5,1,1), and the sliver
    let s = 9 * 6;
    let m = [0.5, 1.0, 1.0];
    let tri = [[0.0, 1.0, 0.0], [0.0, 1.0, 1.0], m, [0.0, 1.0, 0.0], m, [1.0, 1.0, 1.0]];
    p.splice(s..s + 9, tri.iter().flatten().copied());
    p.extend([0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.5, 1.0, 1.0]);
    let b = solid(p).unwrap();
    assert_eq!((b.bodies, b.surface_faces(), b.facet_faces()), (1, 6, 0));
}

#[test]
fn no_area_or_no_volume_is_refused() {
    let none = solid(vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 2.0, 0.0, 0.0]).err().unwrap();
    assert!(none.contains("no facets with area"), "{none}");
    let t = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let flat = [t, [0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0]].concat();
    let err = solid(flat).err().unwrap();
    assert!(err.contains("no volume"), "{err}");
}

#[test]
fn the_check_refuses_before_painting_what_build_refuses() {
    // a cube, and two touching along an edge: solids
    let check = |p: Vec<f64>| brep::check(&Mesh::new(p).unwrap());
    assert_eq!(check(cube([0.0; 3], false)), Ok(brep::Solidity { bodies: 1 }));
    let mut two = cube([0.0; 3], false);
    two.extend(cube([1.0, 1.0, 0.0], false));
    assert_eq!(check(two), Ok(brep::Solidity { bodies: 2 }));

    // a sheet on the cube's top: its two facets laid again on it, once the same way round and once the other
    let mut sheet = cube([0.0; 3], false);
    let top = sheet[18..36].to_vec();
    sheet.extend(&top[..9]);
    sheet.extend([&top[9..12], &top[15..18], &top[12..15]].concat());
    let err = check(sheet.clone()).unwrap_err();
    assert!(err.contains("not manifold"), "{err}");
    assert!(err.contains("2 facets lying on another (1 the same way round)"), "{err}");
    assert!(err.contains("edges of more than two facets"), "{err}");
    // build refuses it the same way
    assert_eq!(solid(sheet.clone()).err().map(|e| e.split(';').next().map(String::from)), Some(err.split(';').next().map(String::from)));

    // an open mesh: its open edges counted
    let mut open = cube([0.0; 3], false);
    open.truncate(9 * 11);
    let err = check(open).unwrap_err();
    assert!(err.contains("not closed") && err.contains("3 open edges (one facet)"), "{err}");

    // reconstruct refuses the sheet before it paints: no painting progress reported
    let stages = std::sync::Mutex::new(Vec::new());
    let (no, progress) = (
        || false,
        |p: untessellator::watch::Progress| {
            if let untessellator::watch::Progress::Done { stage, .. } = p {
                stages.lock().unwrap().push(stage);
            }
        },
    );
    let watch = untessellator::watch::Watch::new(&no, &progress);
    let points: Vec<[f64; 3]> = sheet.chunks(3).map(|c| [c[0], c[1], c[2]]).collect();
    let tris: Vec<[u32; 3]> = (0..points.len() as u32 / 3).map(|t| [3 * t, 3 * t + 1, 3 * t + 2]).collect();
    let err = untessellator::reconstruct_watched(&points, &tris, 1e-4, &watch).err().map(|e| e.to_string()).unwrap();
    assert!(err.contains("not manifold"), "{err}");
    assert!(stages.lock().unwrap().is_empty(), "painted first: {:?}", stages.lock().unwrap());
}

#[test]
fn a_thin_face_of_a_real_solid_is_not_split() {
    // a tetrahedron whose face (0,0,0),(1,0,0),(0.5,1e-7,0) is a sliver by its shape, but each of its vertices is
    // already joined to the apex: splitting it would lay facets on the faces there (the whole of it is within 1e-7
    // of one plane, so painting may join its faces)
    let [a, b, c, d] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.5, 1e-7, 0.0], [0.0, 0.0, 1.0]];
    let tris = [[a, c, b], [a, b, d], [b, c, d], [c, a, d]];
    let p: Vec<f64> = tris.iter().flatten().flatten().copied().collect();
    // (split, it was refused: two facets laid on two others make the mesh not manifold)
    let b = solid(p).expect("a closed solid, not split");
    assert_eq!(b.bodies, 1);
}

/// Every pair of kinds placed to cross, along points guessed off it by a little: the curve lies on both surfaces to the
/// tolerance all along, through the points moved onto it.
#[test]
fn two_surfaces_meet_along_the_points_given() {
    use untessellator::{brep::EdgeCurve, surface::Surface, watch::Watch};
    let unit = |v: V3| normalize(v);
    let z = [0.0, 0.0, 1.0];
    let cylinder = Surface::Cylinder { axis: z, point: [0.0; 3], radius: 5.0 };
    let plane = |normal: V3| Surface::Plane { origin: [0.0, 0.0, 2.0], normal: unit(normal) };
    let round = |r: f64, n: usize, f: &dyn Fn(f64) -> f64| -> Vec<V3> {
        (0..=n).map(|k| 360.0 * k as f64 / n as f64).map(|a| [r * a.to_radians().cos(), r * a.to_radians().sin(), f(a)]).collect()
    };
    let cases: Vec<(&str, Surface, Surface, Vec<V3>, &str)> = vec![
        ("a plane across a cylinder", plane(z), cylinder, round(5.01, 12, &|_| 2.01), "circle"),
        ("a plane tilted on a cylinder", plane([1.0, 0.0, 2.0]), cylinder, round(5.0, 24, &|a| 2.0 - 2.5 * a.to_radians().cos()), "spline"),
        (
            "a plane along a cylinder",
            Surface::Plane { origin: [3.0, 0.0, 0.0], normal: [1.0, 0.0, 0.0] },
            cylinder,
            vec![[3.01, 4.01, 0.0], [2.99, 4.0, 7.0]],
            "line",
        ),
        ("two planes", plane(z), plane([1.0, 0.0, 0.0]), vec![[0.01, 0.0, 2.0], [0.0, 3.0, 2.01]], "line"),
        ("a sphere on a cylinder's axis", Surface::Sphere { center: [0.0; 3], radius: 6.0 }, cylinder, round(5.0, 12, &|_| 3.3), "circle"),
        (
            "a sphere off it",
            Surface::Sphere { center: [1.0, 0.0, 0.0], radius: 6.5 },
            cylinder,
            round(5.0, 24, &|a| (42.25 - 26.0 + 10.0 * a.to_radians().cos()).sqrt()),
            "spline",
        ),
        (
            "a torus tangent to a cylinder",
            Surface::Torus { axis: z, center: [0.0; 3], major: 7.0, minor: 2.0 },
            cylinder,
            round(5.0, 12, &|_| 0.0),
            "circle",
        ),
        ("a cone across a cylinder", Surface::Cone { axis: z, apex: [0.0; 3], half_angle: 0.6 }, cylinder, round(5.0, 12, &|_| 7.3), "circle"),
    ];
    let tol = 1e-4;
    for (name, a, b, points, want) in &cases {
        let m = brep::meeting(a, b, points, tol, 0.5, &Watch::none()).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let got = match m.curve {
            EdgeCurve::Line { .. } => "line",
            EdgeCurve::Circle { .. } => "circle",
            EdgeCurve::BSpline { .. } => "spline",
        };
        assert_eq!(got, *want, "{name}");
        let path = m.curve.drawn(m.points[m.points.len() - 1], &Watch::none());
        assert!(path.len() >= 2, "{name}");
        for q in &path {
            assert!(
                a.distance(*q).abs() < 2.0 * tol && b.distance(*q).abs() < 2.0 * tol,
                "{name}: {q:?} off by {}, {}",
                a.distance(*q),
                b.distance(*q)
            );
        }
        // from the first point to the last
        assert!(norm(sub(path[0], m.points[0])) < 2.0 * tol && norm(sub(path[path.len() - 1], m.points[m.points.len() - 1])) < 2.0 * tol, "{name}");
    }
    // a quarter of the circle, not the rest of it
    let quarter = brep::meeting(&cases[0].1, &cases[0].2, &cases[0].3[..4], tol, 0.5, &Watch::none()).unwrap();
    let path = quarter.curve.drawn(quarter.points[3], &Watch::none());
    assert!(path.iter().all(|q| q[0] > -0.01 && q[1] > -0.01), "{path:?}");
    // one point: the whole circle, but no tilted curve and no line
    let one = |k: usize| brep::meeting(&cases[k].1, &cases[k].2, &cases[k].3[..1], tol, 0.5, &Watch::none());
    let whole = one(0).unwrap();
    assert!(whole.curve.drawn(whole.points[0], &Watch::none()).iter().any(|q| q[0] < -4.9));
    assert_eq!(one(1).err(), Some(brep::Unmet::TooFew));
    assert_eq!(one(2).err(), Some(brep::Unmet::TooFew));
    // too far from where they meet; nothing given
    let far = brep::meeting(&cases[0].1, &cases[0].2, &[[5.0, 0.0, 2.0], [0.0, 5.0, 9.0]], tol, 0.5, &Watch::none());
    assert_eq!(far.err(), Some(brep::Unmet::Apart(1)));
    assert_eq!(brep::meeting(&cases[0].1, &cases[0].2, &[], tol, 0.5, &Watch::none()).err(), Some(brep::Unmet::TooFew));
}
