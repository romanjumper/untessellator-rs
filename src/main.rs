//! untessellator: auto-paint an STL into face groups and fit each an analytic surface.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;
use untessellator::solidcraft::bodies;
use untessellator::watch::{Error, Stage, Watch};
use untessellator::{deviation, export, mesh::Mesh, paint, precision, solidcraft, stl};

/// SIGINT, SIGTERM and SIGHUP received: the first cancels the painting (it stops at its next check and the run ends
/// with CANCELLED), a second ends the process at once.
static SIGNALS: AtomicUsize = AtomicUsize::new(0);
const CANCELLED: u8 = 130;

const USAGE: &str = "\
Usage: untessellator <input.stl> [-o <dir>] [--tol <mm>|auto] [--freeform <kinds>] [--solid] [--threads <n>] [--no-html]
                     [-q]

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
                    auto: paint, then again at the precision the mesh's slivers show (small groups lying a few
                    micrometres off a neighbour's surface, as a coarse mesher leaves them), keeping that paint only
                    when its outline is better; costs a second pass on a part that has such slivers.
  --freeform <kinds>
                    the freeform forms a face no primitive holds may take, comma-separated: extrusion (a profile
                    swept along a direction), revolution, ruled (lines between two curves), patch (a B-spline
                    surface), or all. Default none: every face is a primitive or has no surface, so freeform
                    surfaces never stand in for primitives on a part that has none.
  --solid           also write <dir>/<name>.step, the part as a solid: each group on its surface a face, its edges
                    where the surfaces meet (facets with no trusted surface stay planar facets), and, when
                    solidcraft-cli is found (on the PATH, or $SOLIDCRAFT_CLI), build it there into <dir>/<name>.sc
                    and report the solid
  --threads <n>     paint on n threads (default: $RAYON_NUM_THREADS, else every core); the result is the same
  --no-html         skip the HTML viewer
  -q, --quiet       no progress or summary on stderr
";

fn main() -> ExitCode {
    // --opt=value as --opt value
    let args: Vec<String> = std::env::args()
        .skip(1)
        .flat_map(|a| match a.strip_prefix("--").and_then(|r| r.split_once('=')) {
            Some((k, v)) => vec![format!("--{k}"), v.to_string()],
            None => vec![a],
        })
        .collect();
    let (mut input, mut out_dir, mut html, mut quiet, mut solid) = (None::<PathBuf>, None::<PathBuf>, true, false, false);
    let (mut tol, mut auto_tol): (Option<f64>, bool) = (None, false);
    let mut threads: Option<usize> = None;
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
                match args.get(i).map(|v| (v.as_str(), v.parse::<f64>().ok())) {
                    Some(("auto", _)) => auto_tol = true,
                    Some((_, Some(v))) if v > 0.0 => tol = Some(v),
                    _ => {
                        eprint!("--tol needs a positive length in model units, or auto\n\n{USAGE}");
                        return ExitCode::from(2);
                    }
                }
            }
            "--threads" => {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<usize>().ok()) {
                    Some(n) if n > 0 => threads = Some(n),
                    _ => {
                        eprint!("--threads needs a positive whole number\n\n{USAGE}");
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
    // a signal cancels; a second one ends the process (a handler that cannot be set leaves the default: ending)
    #[cfg(not(target_family = "wasm"))]
    let _ = ctrlc::set_handler(|| {
        if SIGNALS.fetch_add(1, Ordering::SeqCst) == 0 {
            eprintln!("\ncancelling (signal again to end at once)");
        } else {
            eprintln!("\nended");
            std::process::exit(i32::from(CANCELLED));
        }
    });
    let work = || run(&input, out_dir.as_deref(), tol, auto_tol, freeform, html, solid, quiet);
    // the painting runs on the pool it is called in: one of --threads threads, else rayon's global pool
    let result = match threads {
        Some(n) => match rayon::ThreadPoolBuilder::new().num_threads(n).build() {
            Ok(pool) => pool.install(work),
            Err(e) => Err(format!("--threads {n}: {e}")),
        },
        None => work(),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) if SIGNALS.load(Ordering::SeqCst) > 0 => {
            eprintln!("cancelled");
            ExitCode::from(CANCELLED)
        }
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
    auto_tol: bool,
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
    let mut mesh = Mesh::new(positions).map_err(|e| format!("{}: {e}", input.display()))?;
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
    // the watch: cancelled by a signal; its progress, by stage, on a terminal at most twice a second
    let last = Mutex::new(Instant::now());
    let tty = std::io::IsTerminal::is_terminal(&std::io::stderr());
    let cancelled = || SIGNALS.load(Ordering::SeqCst) > 0;
    let progress = |stage: Stage, done: usize, of: usize| {
        let mut last = last.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !quiet && tty && (last.elapsed().as_millis() > 500 || done == of) {
            let what = match stage {
                Stage::Painting => "painting",
                Stage::Fitting => "fitting",
                Stage::Joining => "joining",
                Stage::Building => "building the solid",
            };
            eprint!("\r\x1b[Kauto-paint: {what} {:>5.1}% ({done} of {of})", 100.0 * done as f64 / of.max(1) as f64);
            *last = Instant::now();
        }
    };
    let watch = Watch::new(&cancelled, &progress);
    let why = |e: Error| e.to_string();
    let (painted, raised) = if auto_tol {
        precision::auto_paint_calibrated_watched(&mut mesh, &watch).map_err(why)?
    } else {
        (paint::auto_paint_watched(&mesh, &watch).map_err(why)?, None)
    };
    let secs = started.elapsed().as_secs_f64();
    if !quiet && tty {
        eprint!("\r\x1b[K");
    }
    // --tol auto: the tolerance it painted with, always (also with -q: it is what was asked for)
    if auto_tol {
        let why = if raised.is_some() { "raised: the mesh's slivers show it is that coarse" } else { "kept: no slivers call for more" };
        eprintln!("{}: tolerance {:.3e} ({:.2e} x the diagonal), {why}", input.display(), mesh.exact(), mesh.on_rel);
    }

    let stem = input.file_stem().and_then(|s| s.to_str()).unwrap_or("part");
    let name = input.file_name().and_then(|s| s.to_str()).unwrap_or("part");
    let dir = out_dir.map(Path::to_path_buf).unwrap_or_else(|| input.parent().map(Path::to_path_buf).unwrap_or_default());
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
        written.push(write("html", export::viewer_html(name, &glb, &report).as_bytes())?);
    }
    // the solid: an error (an open mesh) is reported after the rest is written, and fails the run
    let mut built = None;
    let mut failed = None;
    if solid {
        match untessellator::brep::build_watched(&mesh, &painted, &watch) {
            Err(Error::Cancelled) => return Err(Error::Cancelled.to_string()),
            Ok(b) => {
                let step = write("step", untessellator::step::write(&b, stem).as_bytes())?;
                let sc = dir.join(format!("{stem}.sc"));
                built = Some((b, solidcraft::build(&step, &sc).map(|s| (sc, s))));
                written.push(step);
            }
            Err(e) => failed = Some(format!("no solid: {e}")),
        }
    }
    if solid && !quiet && tty {
        eprint!("\r\x1b[K");
    }

    if !quiet {
        let counts = untessellator::paint::type_counts(&painted.groups);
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
            painted.supergroups.iter().map(|s| s.members.len()).sum::<usize>(),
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
        eprintln!("outline: {:.2} turns, perimeter {:.1} (lower is better)", o.turns, o.length);
        if let Some((b, sc)) = built {
            let curves = b.curve_counts();
            eprintln!(
                "solid: {}, {} faces on surfaces and {} facets{}, {} edges ({} lines, {} circles, {} B-splines)",
                bodies(b.bodies),
                b.surface_faces(),
                b.facet_faces(),
                if b.demoted > 0 {
                    format!(" ({} faces as facets: their neighbours' surfaces miss their corners or edges)", b.demoted)
                } else {
                    String::new()
                },
                b.edges.len(),
                curves[0],
                curves[1],
                curves[2]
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
