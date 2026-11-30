//! The solid (brep.rs): the exact test parts become solids of one face per group on its own surface, every edge an
//! exact line or circle; an open mesh is refused. Where SolidCraft is installed (solidcraft-cli on the PATH, or
//! $SOLIDCRAFT_CLI), it builds each and finds it closed, every face kept, its volume the mesh's, and no edge off its
//! faces or its vertices. Meshes made here: bodies touching along an edge, the right way out or not, come apart; a
//! sliver filling a T-junction is absorbed; a mesh with no area or no volume is refused.

mod common;

use common::testdata;
use untessellator::{brep, geom::*, mesh::Mesh, paint, stl};

const EXACT: [&str; 5] = [
    "ball-seat",
    "cone-sweep",
    "countersunk-plate",
    "SampleBracket",
    "tangent-fillet",
];

fn painted(name: &str) -> (Mesh, paint::Painted) {
    let mesh = Mesh::new(stl::load(&testdata().join(format!("{name}.stl"))).unwrap());
    let painted = paint::auto_paint(&mesh, &mut |_, _| {});
    (mesh, painted)
}

fn volume(mesh: &Mesh) -> f64 {
    (0..mesh.count)
        .map(|t| {
            dot(
                mesh.corner(t, 0),
                cross(mesh.corner(t, 1), mesh.corner(t, 2)),
            ) / 6.0
        })
        .sum::<f64>()
        .abs()
}

#[test]
fn exact_parts_become_exact_solids() {
    let cli = std::env::var("SOLIDCRAFT_CLI").unwrap_or_else(|_| "solidcraft-cli".into());
    let solidcraft = std::process::Command::new(&cli)
        .arg("--help")
        .output()
        .is_ok();
    if !solidcraft {
        println!("{cli} not found: the solids are not built in SolidCraft");
    }
    let dir = std::env::temp_dir().join(format!("untessellator-brep-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let results: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = EXACT
            .map(|name| {
                let (cli, dir) = (&cli, &dir);
                scope.spawn(move || {
                    let (mesh, painted) = painted(name);
                    let b = brep::build(&mesh, &painted, name).unwrap();
                    assert_eq!(b.bodies, 1, "{name}");
                    assert_eq!(
                        b.surface_faces,
                        painted.groups.len(),
                        "{name}: one face per group"
                    );
                    assert_eq!((b.facet_faces, b.demoted), (0, 0), "{name}: no facets");
                    assert_eq!(b.curves[2], 0, "{name}: every edge a line or a circle");
                    assert!(
                        b.step.starts_with("ISO-10303-21;")
                            && b.step.ends_with("END-ISO-10303-21;\n")
                    );
                    if !solidcraft {
                        return (name, b.surface_faces, None);
                    }
                    let path = dir.join(format!("{name}.step"));
                    std::fs::write(&path, &b.step).unwrap();
                    let out = std::process::Command::new(cli)
                        .arg("eval")
                        .arg(&path)
                        .output()
                        .unwrap();
                    let json = String::from_utf8_lossy(&out.stdout).replace([' ', '\n'], "");
                    assert!(
                        json.contains("\"closed\":true"),
                        "{name}: SolidCraft finds it open: {json}"
                    );
                    assert!(
                        json.contains(&format!("\"faces\":{},", b.surface_faces)),
                        "{name}: SolidCraft kept other than {} faces: {json}",
                        b.surface_faces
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
                        assert!(
                            !json.contains(ours),
                            "{name}: SolidCraft finds {ours}: {json}"
                        );
                    }
                    let mv = volume(&mesh);
                    assert!(
                        (v - mv).abs() <= 5e-3 * mv,
                        "{name}: volume {v}, the mesh's {mv}"
                    );
                    (name, b.surface_faces, Some((v, mv)))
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
    let err = brep::build(&mesh, &painted, "strip-fillet-A")
        .err()
        .expect("open");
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
    let mesh = Mesh::new(positions);
    let painted = paint::auto_paint(&mesh, &mut |_, _| {});
    brep::build(&mesh, &painted, "made")
}

#[test]
fn bodies_touching_along_an_edge_come_apart() {
    for inward in [false, true] {
        let mut p = cube([0.0; 3], inward);
        p.extend(cube([1.0, 1.0, 0.0], inward));
        let b = solid(p).unwrap();
        assert_eq!((b.bodies, b.surface_faces), (2, 12), "inward {inward}");
    }
}

#[test]
fn a_sliver_filling_a_t_junction_is_absorbed() {
    // the top's edge from (0,1,1) to (1,1,1) split at its middle on the side face, the sliver closing the top
    let mut p = cube([0.0; 3], false);
    // the side y = 1's first facet, (0,1,0),(0,1,1),(1,1,1), as two through (0.5,1,1), and the sliver
    let s = 9 * 6;
    let m = [0.5, 1.0, 1.0];
    let tri = [
        [0.0, 1.0, 0.0],
        [0.0, 1.0, 1.0],
        m,
        [0.0, 1.0, 0.0],
        m,
        [1.0, 1.0, 1.0],
    ];
    p.splice(s..s + 9, tri.iter().flatten().copied());
    p.extend([0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.5, 1.0, 1.0]);
    let b = solid(p).unwrap();
    assert_eq!((b.bodies, b.surface_faces, b.facet_faces), (1, 6, 0));
}

#[test]
fn no_area_or_no_volume_is_refused() {
    let none = solid(vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 2.0, 0.0, 0.0])
        .err()
        .unwrap();
    assert!(none.contains("no facets with area"), "{none}");
    let t = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let flat = [t, [0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0]].concat();
    let err = solid(flat).err().unwrap();
    assert!(err.contains("no volume"), "{err}");
}

#[test]
fn a_thin_face_of_a_real_solid_is_not_split() {
    // a tetrahedron whose face (0,0,0),(1,0,0),(0.5,1e-7,0) is a sliver by its shape, but each of its vertices is
    // already joined to the apex: splitting it would lay facets on the faces there (the whole of it is within 1e-7
    // of one plane, so painting may join its faces)
    let [a, b, c, d] = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.5, 1e-7, 0.0],
        [0.0, 0.0, 1.0],
    ];
    let tris = [[a, c, b], [a, b, d], [b, c, d], [c, a, d]];
    let p: Vec<f64> = tris.iter().flatten().flatten().copied().collect();
    // (split, it was refused: two facets laid on two others make the mesh not manifold)
    let b = solid(p).expect("a closed solid, not split");
    assert_eq!(b.bodies, 1);
}
