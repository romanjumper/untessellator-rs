//! The solid (brep.rs): the exact test parts become solids of one face per group on its own surface, every edge an
//! exact line or circle; an open mesh is refused. Where SolidCraft is installed (solidcraft-cli on the PATH, or
//! $SOLIDCRAFT_CLI), it builds each and finds it closed, every face kept, its volume the mesh's.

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
