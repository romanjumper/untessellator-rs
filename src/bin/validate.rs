//! untessellator-validate: paints each part and checks it for what is wrong besides deviation (validate.rs).

use std::path::Path;
use std::process::ExitCode;
use untessellator::validate::{counts, validate, Severity};
use untessellator::{deviation, mesh::Mesh, paint, stl};

const USAGE: &str = "\
Usage: untessellator-validate [-q] [--tol <mm>] [--freeform <kinds>] <input.stl>...

Auto-paints each part and lists what is wrong besides deviation: bugs (the painting contradicts itself, such as two
groups of one supergroup sharing an edge) and warnings (slivers, groups in pieces, likely-wrong groups, ...).
Exits 1 when any part has a bug.

  -q, --quiet   one line per part: its bug and warning counts
  --tol <mm>    the painting tolerance, as untessellator --tol (default 1e-5 x each part's diagonal)
  --freeform <kinds>
                the freeform forms allowed, as untessellator --freeform (default none)
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{USAGE}");
        return if args.is_empty() {
            ExitCode::from(2)
        } else {
            ExitCode::SUCCESS
        };
    }
    let quiet = args.iter().any(|a| a == "-q" || a == "--quiet");
    let tol_at = args.iter().position(|a| a == "--tol");
    let tol = match tol_at.map(|i| args.get(i + 1).and_then(|v| v.parse::<f64>().ok())) {
        None => None,
        Some(Some(v)) if v > 0.0 => Some(v),
        Some(_) => {
            eprint!("--tol needs a positive length in model units\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let freeform_at = args.iter().position(|a| a == "--freeform");
    let freeform = match freeform_at.map(|i| {
        args.get(i + 1)
            .ok_or_else(|| "--freeform needs a list of kinds".to_string())
            .and_then(|v| untessellator::freeform::FreeformKinds::parse(v))
    }) {
        None => untessellator::freeform::FreeformKinds::NONE,
        Some(Ok(k)) => k,
        Some(Err(e)) => {
            eprint!("{e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let mut any_bug = false;
    let value_of = |i: usize| [tol_at, freeform_at].iter().flatten().any(|&o| i == o + 1);
    let files = args
        .iter()
        .enumerate()
        .filter(|&(i, a)| !a.starts_with('-') && !value_of(i))
        .map(|(_, a)| a);
    for a in files {
        let positions = match stl::load(Path::new(a)) {
            Ok(p) if !p.is_empty() => p,
            Ok(_) => {
                eprintln!("{a}: no triangles");
                return ExitCode::FAILURE;
            }
            Err(e) => {
                eprintln!("{a}: {e}");
                return ExitCode::FAILURE;
            }
        };
        let mut mesh = Mesh::new(positions);
        if let Some(t) = tol {
            if let Err(e) = mesh.set_tolerance(t) {
                eprintln!("{a}: {e}");
                return ExitCode::FAILURE;
            }
        }
        mesh.freeform = freeform;
        let painted = paint::auto_paint(&mesh, &mut |_, _| {});
        let dev = deviation::measure(&mesh, &painted);
        let issues = validate(&mesh, &painted, &dev);
        let (bugs, warnings) = counts(&issues);
        any_bug |= bugs > 0;
        println!(
            "{a}: {} groups, {bugs} bugs, {warnings} warnings",
            painted.groups.len()
        );
        if !quiet {
            for i in &issues {
                let tag = if i.severity == Severity::Bug {
                    "BUG "
                } else {
                    "warn"
                };
                println!("  {tag} {:<24} {}", i.check, i.message);
            }
        }
    }
    if any_bug {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
