//! The command line's STEP gate: with --solid a file its checks refuse is not written (exit code 4) unless
//! --allow-invalid is given; a valid one is written as before; --allow-invalid alone is a bad argument.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A directory of its own for one test's outputs, fresh for each run (under target/, never the system's temp).
fn fresh(name: &str) -> PathBuf {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("step-gate-tests");
    let mut k = 0;
    loop {
        let dir = base.join(format!("{name}-{}-{k}", std::process::id()));
        if !dir.exists() {
            std::fs::create_dir_all(&dir).unwrap();
            return dir;
        }
        k += 1;
    }
}

fn run(part: &str, args: &[&str], out: &Path) -> Output {
    let input = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata").join(part);
    Command::new(env!("CARGO_BIN_EXE_untessellator")).arg(&input).args(args).arg("-o").arg(out).output().unwrap()
}

fn written(out: &Path, stem: &str, ext: &str) -> bool {
    out.join(format!("{stem}.{ext}")).is_file()
}

const INVALID: &str = "obj_1_Galaxy_Watch_Stand.step.stl";
const INVALID_STEM: &str = "obj_1_Galaxy_Watch_Stand.step";

#[test]
fn an_invalid_solid_is_not_written() {
    let out = fresh("invalid");
    let o = run(INVALID, &["--solid", "-q"], &out);
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(4), "{err}");
    assert!(written(&out, INVALID_STEM, "glb") && written(&out, INVALID_STEM, "json"), "{err}");
    assert!(!written(&out, INVALID_STEM, "step"), "{err}");
    assert!(err.contains("not written") && err.contains("--allow-invalid"), "{err}");
}

#[test]
fn an_invalid_solid_is_written_when_allowed() {
    let out = fresh("allowed");
    let o = run(INVALID, &["--solid", "-q", "--allow-invalid"], &out);
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(0), "{err}");
    assert!(written(&out, INVALID_STEM, "step") && written(&out, INVALID_STEM, "glb"), "{err}");
    // told, the reasons come as a warning
    let out = fresh("allowed-told");
    let o = run(INVALID, &["--solid", "--allow-invalid"], &out);
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(0), "{err}");
    assert!(written(&out, INVALID_STEM, "step"), "{err}");
    assert!(err.lines().any(|l| l.starts_with("warning: ") && l.contains("no valid solid")), "{err}");
}

#[test]
fn a_valid_solid_is_written() {
    let out = fresh("valid");
    let o = run("SampleBracket.stl", &["--solid", "-q"], &out);
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(0), "{err}");
    assert!(written(&out, "SampleBracket", "step"), "{err}");
    assert!(err.is_empty(), "{err}");
}

#[test]
fn allow_invalid_needs_solid() {
    let out = fresh("bad-argument");
    let o = run("SampleBracket.stl", &["--allow-invalid", "-q"], &out);
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(2), "{err}");
    assert!(err.contains("--allow-invalid needs --solid"), "{err}");
    assert!(!written(&out, "SampleBracket", "glb"), "{err}");
}
