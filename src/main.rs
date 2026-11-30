//! untessellator: auto-paint an STL into face groups and fit each an analytic surface.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;
use untessellator::{deviation, export, mesh::Mesh, paint, stl};

const USAGE: &str = "\
Usage: untessellator <input.stl> [-o <dir>] [--tol <mm>] [--freeform <kinds>] [--solid] [--no-html] [-q]

Auto-paints the mesh into face groups (planes, cylinders, cones, spheres, tori; the rest freeform) and writes:
  <dir>/<name>.glb    the part, one coloured node per face group (any glTF viewer)
  <dir>/<name>.json   every group's type, surface parameters and fit quality
  <dir>/<name>.html   a self-contained viewer of both (open it in a browser)

Options:
  -o, --out <dir>   where to write (default: the input's directory)
  --tol <mm>        how far a vertex may be from its surface for the group to be exact (on its surface); default
                    1e-5 x the part's diagonal. Raise it for a part whose mesh is known to be that coarse: groups
                    within it join, and are counted on their surface. At most 1e-2 x the diagonal; past 1e-3
                    (a scan, a very coarse mesh) a group is likely wrong only past twice the tolerance.
  --freeform <kinds>
                    the freeform forms a face no primitive holds may take, comma-separated: extrusion (a profile
                    swept along a direction), revolution, ruled (lines between two curves), patch (a B-spline
                    surface), or all. Default none: every face is a primitive or has no surface, so freeform
                    surfaces never stand in for primitives on a part that has none.
  --solid           also write <dir>/<name>.step, the part as a solid: each group on its surface a face, its edges
                    where the surfaces meet (facets with no trusted surface stay planar facets), and, when
                    solidcraft-cli is found (on the PATH, or $SOLIDCRAFT_CLI), build it there into <dir>/<name>.sc
                    and report the solid
  --no-html         skip the HTML viewer
  -q, --quiet       no progress or summary on stderr
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mut input, mut out_dir, mut html, mut quiet, mut solid) =
        (None::<PathBuf>, None::<PathBuf>, true, false, false);
    let mut tol: Option<f64> = None;
    let mut freeform = untessellator::freeform::FreeformKinds::NONE;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "-o" | "--out" => {
                i += 1;
                let Some(d) = args.get(i) else {
                    eprint!("-o needs a directory\n\n{USAGE}");
                    return ExitCode::from(2);
                };
                out_dir = Some(PathBuf::from(d));
            }
            "--tol" => {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<f64>().ok()) {
                    Some(v) if v > 0.0 => tol = Some(v),
                    _ => {
                        eprint!("--tol needs a positive length in model units\n\n{USAGE}");
                        return ExitCode::from(2);
                    }
                }
            }
            "--freeform" => {
                i += 1;
                match args
                    .get(i)
                    .ok_or_else(|| "--freeform needs a list of kinds".to_string())
                    .and_then(|v| untessellator::freeform::FreeformKinds::parse(v))
                {
                    Ok(k) => freeform = k,
                    Err(e) => {
                        eprint!("{e}\n\n{USAGE}");
                        return ExitCode::from(2);
                    }
                }
            }
            "--no-html" => html = false,
            "--solid" => solid = true,
            "-q" | "--quiet" => quiet = true,
            a if a.starts_with('-') => {
                eprint!("unknown option {a}\n\n{USAGE}");
                return ExitCode::from(2);
            }
            a => {
                if input.is_some() {
                    eprint!("one input file only\n\n{USAGE}");
                    return ExitCode::from(2);
                }
                input = Some(PathBuf::from(a));
            }
        }
        i += 1;
    }
    let Some(input) = input else {
        eprint!("{USAGE}");
        return ExitCode::from(2);
    };
    match run(
        &input,
        out_dir.as_deref(),
        tol,
        freeform,
        html,
        solid,
        quiet,
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(
    input: &Path,
    out_dir: Option<&Path>,
    tol: Option<f64>,
    freeform: untessellator::freeform::FreeformKinds,
    html: bool,
    solid: bool,
    quiet: bool,
) -> Result<(), String> {
    let started = Instant::now();
    let positions = stl::load(input)?;
    if positions.is_empty() {
        return Err(format!("{}: no triangles", input.display()));
    }
    let mut mesh = Mesh::new(positions);
    if let Some(t) = tol {
        mesh.set_tolerance(t)?;
    }
    mesh.freeform = freeform;
    if !quiet {
        eprintln!(
            "{}: {} triangles, tolerance {:.3e} ({:.1e} x the diagonal), freeform {}",
            input.display(),
            mesh.count,
            mesh.exact(),
            mesh.on_rel,
            mesh.freeform
        );
    }
    let mut last = Instant::now();
    let tty = std::io::IsTerminal::is_terminal(&std::io::stderr());
    let painted = paint::auto_paint(&mesh, &mut |done, of| {
        if !quiet && tty && last.elapsed().as_millis() > 500 {
            eprint!(
                "\rauto-paint: {:>5.1}% painted",
                100.0 * done as f64 / of.max(1) as f64
            );
            last = Instant::now();
        }
    });
    let secs = started.elapsed().as_secs_f64();
    if !quiet && tty {
        eprint!("\r\x1b[K");
    }

    let stem = input.file_stem().and_then(|s| s.to_str()).unwrap_or("part");
    let name = input.file_name().and_then(|s| s.to_str()).unwrap_or("part");
    let dir = out_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(|| input.parent().map(Path::to_path_buf).unwrap_or_default());
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let dev = deviation::measure(&mesh, &painted);
    let report = export::report_json(name, &mesh, &painted, &dev, secs);
    let glb = export::glb(&mesh, &painted, &dev);
    let write = |ext: &str, data: &[u8]| {
        let p = dir.join(format!("{stem}.{ext}"));
        std::fs::write(&p, data).map_err(|e| format!("{}: {e}", p.display()))?;
        Ok::<PathBuf, String>(p)
    };
    let mut written = vec![write("glb", &glb)?, write("json", report.as_bytes())?];
    if html {
        written.push(write(
            "html",
            export::viewer_html(name, &glb, &report, &painted).as_bytes(),
        )?);
    }
    // the solid: an error (an open mesh) is reported after the rest is written, and fails the run
    let mut built = None;
    let mut failed = None;
    if solid {
        match untessellator::brep::build(&mesh, &painted, stem) {
            Ok(b) => {
                let step = write("step", b.step.as_bytes())?;
                built = Some((b, solidcraft(&step, &dir.join(format!("{stem}.sc")))));
                written.push(step);
            }
            Err(e) => failed = Some(format!("no solid: {e}")),
        }
    }

    if !quiet {
        let mut counts = [0usize; 6];
        for g in &painted.groups {
            counts[g.kind.map_or(5, |k| k.rank())] += 1;
        }
        eprintln!(
            "{} groups in {:.2} s: {} planes, {} cylinders, {} cones, {} spheres, {} tori, {} freeform ({}){}",
            painted.groups.len(),
            secs,
            counts[0],
            counts[1],
            counts[2],
            counts[3],
            counts[4],
            counts[5],
            {
                let f = untessellator::freeform::kind_counts(&painted.groups);
                format!("{} extrusions, {} revolutions, {} ruled, {} patches", f[0], f[1], f[2], f[3])
            },
            if painted.unpainted > 0 { format!("; {} triangles unpainted", painted.unpainted) } else { String::new() }
        );
        eprintln!(
            "{} supergroups: {} groups on {} shared surfaces",
            painted.supergroups.len(),
            painted
                .supergroups
                .iter()
                .map(|s| s.members.len())
                .sum::<usize>(),
            painted.supergroups.len()
        );
        eprintln!(
            "deviation (x diagonal): worst {:.1e}, RMS {:.1e}; area on its surface {:.1}%, doubtful {:.1}%, likely wrong {:.1}%, no surface {:.1}%",
            dev.worst_rel,
            dev.rms_rel,
            100.0 * dev.share[0],
            100.0 * dev.share[1],
            100.0 * dev.share[2],
            100.0 * dev.share[3]
        );
        let o = untessellator::smooth::outline(&mesh, &painted.owner);
        eprintln!(
            "outline: {:.2} turns, perimeter {:.1} (lower is better)",
            o.turns, o.length
        );
        if let Some((b, sc)) = built {
            eprintln!(
                "solid: {}, {} faces on surfaces and {} facets{}, {} edges ({} lines, {} circles, {} B-splines)",
                bodies(b.bodies),
                b.surface_faces,
                b.facet_faces,
                if b.demoted > 0 {
                    format!(" ({} faces as facets: their neighbours' surfaces miss their corners or edges)", b.demoted)
                } else {
                    String::new()
                },
                b.edges,
                b.curves[0],
                b.curves[1],
                b.curves[2]
            );
            match sc {
                Ok((p, summary)) => {
                    eprintln!("solidcraft: {summary}");
                    written.push(p);
                }
                Err(e) => eprintln!("solidcraft: {e}"),
            }
        }
        for p in written {
            eprintln!("wrote {}", p.display());
        }
    }
    failed.map_or(Ok(()), Err)
}

fn bodies(n: usize) -> String {
    format!("{n} {}", if n == 1 { "body" } else { "bodies" })
}

/// Builds the STEP solid in SolidCraft (solidcraft-cli, or $SOLIDCRAFT_CLI) and saves it as a design: the design's
/// path and SolidCraft's measure of it (bodies, closed, faces by type, volume).
fn solidcraft(step: &Path, sc: &Path) -> Result<(PathBuf, String), String> {
    use std::process::Command;
    let cli = std::env::var("SOLIDCRAFT_CLI").unwrap_or_else(|_| "solidcraft-cli".into());
    let out = Command::new(&cli)
        .arg("run")
        .arg(step)
        .arg("--save")
        .arg(sc)
        .arg("--quiet")
        .output()
        .map_err(|e| format!("{cli} not run ({e}); the STEP is written"))?;
    if !out.status.success() {
        return Err(format!(
            "{cli} could not build it: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let out = Command::new(&cli)
        .arg("eval")
        .arg(sc)
        .output()
        .map_err(|e| format!("{cli} eval: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{cli} could not measure {}: {}",
            sc.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let json = String::from_utf8_lossy(&out.stdout);
    // the few numbers worth a line, read without a JSON parser: every body's values of a key (before the totals)
    let json = json.split("\"total\":").next().unwrap_or_default();
    let values = |key: &str| -> Vec<&str> {
        json.match_indices(&format!("\"{key}\":"))
            .map(|(i, m)| {
                let rest = json[i + m.len()..].trim_start();
                let end = if rest.starts_with('{') {
                    rest.find('}').map_or(rest.len(), |e| e + 1)
                } else if rest.starts_with('"') {
                    // a string: to its closing quote, past escaped ones
                    let mut esc = false;
                    rest.char_indices()
                        .skip(1)
                        .find(|&(_, c)| {
                            let close = c == '"' && !esc;
                            esc = c == '\\' && !esc;
                            close
                        })
                        .map_or(rest.len(), |(e, _)| e + 1)
                } else {
                    rest.find([',', '}', '\n']).unwrap_or(rest.len())
                };
                rest[..end].trim()
            })
            .collect()
    };
    let closed = values("closed");
    // what SolidCraft says of the solid it read (seams it added, edges off their faces, a kernel check it fails)
    let warnings: Vec<String> = values("warning")
        .iter()
        .filter(|w| w.starts_with('"'))
        .map(|w| w.trim_matches('"').replace("\\\"", "\""))
        .collect();
    let volumes = values("volume_mm3");
    let volume = match volumes
        .iter()
        .map(|v| v.parse::<f64>())
        .collect::<Result<Vec<_>, _>>()
    {
        Ok(v) if !v.is_empty() => format!("{:.3}", v.iter().sum::<f64>()),
        _ => "?".into(),
    };
    // faces by type, over every body
    let mut types: std::collections::BTreeMap<String, u64> = Default::default();
    for obj in values("face_types") {
        for pair in obj.trim_matches(['{', '}']).split(',') {
            if let Some((k, v)) = pair.split_once(':') {
                *types
                    .entry(k.trim().trim_matches('"').to_string())
                    .or_default() += v.trim().parse().unwrap_or(0);
            }
        }
    }
    let faces: u64 = types.values().sum();
    let types: Vec<String> = types.iter().map(|(k, v)| format!("{v} {k}")).collect();
    Ok((
        sc.to_path_buf(),
        format!(
            "{}, {}, {faces} faces ({}), volume {volume} mm3{}",
            bodies(closed.len()),
            if !closed.is_empty() && closed.iter().all(|c| *c == "true") {
                "closed"
            } else {
                "NOT closed"
            },
            types.join(", "),
            if warnings.is_empty() {
                String::new()
            } else {
                format!("\n  SolidCraft: {}", warnings.join("; "))
            }
        ),
    ))
}
