//! The regression gate: every test part is painted and measured, and its numbers are compared with
//! ci/baseline.tsv. Anything worse fails; anything different (group or type counts) fails too, so a change in
//! behaviour is always seen. Also checks that what the CLI writes is well formed.
//!
//! After an intended change: `UPDATE_BASELINE=1 cargo test --release --test regression`, then review and commit the
//! baseline's diff with the change.

mod common;

use common::{hints, read_truth, score, testdata, timing};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use untessellator::deviation::{self, Deviation};
use untessellator::export;
use untessellator::mesh::Mesh;
use untessellator::paint::{self, Painted};
use untessellator::stl;

const PARTS: [&str; 8] = [
    "tangent-fillet",
    "ball-seat",
    "cone-sweep",
    "countersunk-plate",
    "strip-fillet-A",
    "strip-fillet-C",
    "SampleBracket",
    "obj_1_Galaxy_Watch_Stand.step",
];

/// Columns of ci/baseline.tsv after the part name.
const COLUMNS: [&str; 23] = [
    "triangles",
    "groups",
    "plane",
    "cylinder",
    "cone",
    "sphere",
    "torus",
    "freeform",
    "unpainted",
    "supergroups",
    "worst_rel",
    "rms_rel",
    "on",
    "maybe",
    "off",
    "none",
    "clean",
    "typed",
    "whole",
    "turns",
    "turns_truth",
    "perimeter",
    "perimeter_truth",
];

/// Slack for float noise: shares in absolute terms, deviations as a factor (and a floor near STL precision).
const SHARE_SLACK: f64 = 1e-3;
const DEV_FACTOR: f64 = 2.0;
const DEV_FLOOR: f64 = 1e-7;

type Row = BTreeMap<&'static str, f64>;

/// Paint and measure the part at `path` (with its hint, ci/hints.tsv); `name` finds its labels in testdata/ (none: NaN scores).
fn measure(name: &str, path: &Path) -> (Row, Mesh, Painted, Deviation) {
    let mut mesh = Mesh::new(stl::load(path).unwrap());
    hints::apply(&hints::read(&root().join("ci/hints.tsv")), name, &mut mesh);
    let painted = paint::auto_paint(&mesh, &mut |_, _| {});
    let dev = deviation::measure(&mesh, &painted);
    let mut counts = [0usize; 6];
    for g in &painted.groups {
        counts[g.kind.map_or(5, |k| k.rank())] += 1;
    }
    let mut row = Row::new();
    row.insert("triangles", mesh.count as f64);
    row.insert("groups", painted.groups.len() as f64);
    for (i, k) in ["plane", "cylinder", "cone", "sphere", "torus", "freeform"]
        .into_iter()
        .enumerate()
    {
        row.insert(k, counts[i] as f64);
    }
    row.insert("unpainted", painted.unpainted as f64);
    row.insert("supergroups", painted.supergroups.len() as f64);
    row.insert("worst_rel", dev.worst_rel);
    row.insert("rms_rel", dev.rms_rel);
    for (i, k) in ["on", "maybe", "off", "none"].into_iter().enumerate() {
        row.insert(k, dev.share[i]);
    }
    // NaN: no labels for this part
    let (clean, typed, whole, truth_outline) = match read_truth(name) {
        Some(t) => {
            let s = score(&mesh, &painted, &t);
            let owner: Vec<i64> = t.seg_of.iter().map(|&f| f as i64).collect();
            let truth = untessellator::smooth::outline(&mesh, &owner);
            (
                s.clean,
                s.typed,
                s.whole as f64,
                [truth.turns, truth.length],
            )
        }
        None => (f64::NAN, f64::NAN, f64::NAN, [f64::NAN; 2]),
    };
    // how smooth (in turns) and short the outlines are, lower is better; and the true faces' for comparison
    let o = untessellator::smooth::outline(&mesh, &painted.owner);
    row.insert("turns", o.turns);
    row.insert("turns_truth", truth_outline[0]);
    row.insert("perimeter", o.length);
    row.insert("perimeter_truth", truth_outline[1]);
    row.insert("clean", clean);
    row.insert("typed", typed);
    row.insert("whole", whole);
    (row, mesh, painted, dev)
}

/// No validator bugs, and what the CLI would write: the report is JSON-shaped and consistent, the GLB a valid glTF 2.0 container, the viewer
/// has every placeholder filled.
fn check_outputs(name: &str, mesh: &Mesh, painted: &Painted, dev: &Deviation) -> Vec<String> {
    // the validator's bugs: the painting contradicts itself (validate.rs)
    let mut bad: Vec<String> = untessellator::validate::validate(mesh, painted, dev)
        .into_iter()
        .filter(|i| i.severity == untessellator::validate::Severity::Bug)
        .map(|i| format!("{name}: bug ({}): {}", i.check, i.message))
        .collect();
    let report = export::report_json(name, mesh, painted, dev, 0.0);
    let (open, close) = (
        report.matches(['{', '[']).count(),
        report.matches(['}', ']']).count(),
    );
    if open != close
        || !report.trim_start().starts_with('{')
        || report.contains("NaN")
        || report.contains("inf")
    {
        bad.push(format!("{name}: report is not well-formed JSON"));
    }
    let painted_tris: usize = painted.groups.iter().map(|g| g.tris.len()).sum();
    if painted_tris + painted.unpainted != mesh.count {
        bad.push(format!(
            "{name}: groups hold {painted_tris} + {} unpainted of {} triangles",
            painted.unpainted, mesh.count
        ));
    }
    let mut owned = vec![0u8; mesh.count];
    for g in &painted.groups {
        for &t in &g.tris {
            owned[t] += 1;
        }
    }
    if owned.iter().any(|&c| c > 1) {
        bad.push(format!("{name}: a triangle is in two groups"));
    }
    let mut in_super = vec![None; painted.groups.len()];
    for (i, s) in painted.supergroups.iter().enumerate() {
        if s.id != i || s.members.len() < 2 || !s.members.windows(2).all(|w| w[0] < w[1]) {
            bad.push(format!("{name}: supergroup {i} is malformed"));
        }
        for &m in &s.members {
            if m >= painted.groups.len() || in_super[m].replace(i).is_some() {
                bad.push(format!(
                    "{name}: supergroup {i} member {m} is missing or shared"
                ));
                continue;
            }
            // the shared surface holds every member's vertices
            let tol = s.max_deviation * (1.0 + 1e-9) + 1e-12 * mesh.diagonal;
            let tris = &painted.groups[m].tris;
            if tris
                .iter()
                .any(|&t| (0..3).any(|k| s.surface.distance(mesh.corner(t, k)).abs() > tol))
            {
                bad.push(format!("{name}: supergroup {i} does not hold member {m}"));
            }
        }
    }
    if painted
        .groups
        .iter()
        .zip(&in_super)
        .any(|(g, s)| g.supergroup != *s)
    {
        bad.push(format!(
            "{name}: groups' supergroups disagree with the supergroups"
        ));
    }
    if dev.levels.len() != mesh.count * 3 || dev.groups.len() != painted.groups.len() {
        bad.push(format!("{name}: deviation sizes do not match the mesh"));
    }
    let glb = export::glb(mesh, painted, dev);
    let u32_at = |o: usize| u32::from_le_bytes(glb[o..o + 4].try_into().unwrap()) as usize;
    if glb.len() < 20 || &glb[0..4] != b"glTF" || u32_at(4) != 2 || u32_at(8) != glb.len() {
        bad.push(format!("{name}: GLB header is wrong"));
    } else {
        let json_len = u32_at(12);
        let json = std::str::from_utf8(&glb[20..20 + json_len]).unwrap_or("");
        if &glb[16..20] != b"JSON"
            || !json.contains("\"version\":\"2.0\"")
            || json.matches("\"POSITION\"").count() == 0
        {
            bad.push(format!("{name}: GLB JSON chunk is wrong"));
        }
        let bin = 20 + json_len;
        if glb.len() < bin + 8
            || &glb[bin + 4..bin + 8] != b"BIN\0"
            || bin + 8 + u32_at(bin) != glb.len()
        {
            bad.push(format!("{name}: GLB BIN chunk is wrong"));
        }
    }
    let html = export::viewer_html(name, &glb, &report, painted);
    if html.contains("__TITLE__")
        || html.contains("__GLB__")
        || html.contains("__REPORT__")
        || html.contains("__TYPECOLORS__")
    {
        bad.push(format!("{name}: viewer has an unfilled placeholder"));
    }
    bad
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn baseline_path() -> PathBuf {
    root().join("ci/baseline.tsv")
}

fn read_baseline(path: &Path) -> BTreeMap<String, Row> {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|_| panic!("{} (create it with UPDATE_BASELINE=1)", path.display()));
    let mut lines = text
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty());
    let header: Vec<&str> = lines.next().unwrap().split('\t').collect();
    assert_eq!(&header[1..], &COLUMNS[..], "baseline columns");
    lines
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            let row = COLUMNS
                .iter()
                .zip(&f[1..])
                .map(|(k, v)| (*k, v.parse::<f64>().unwrap()))
                .collect();
            (f[0].to_string(), row)
        })
        .collect()
}

const BASELINE_HEADER: &str =
    "# Regression baseline for tests/regression.rs: shares are of the part's area, deviations x its diagonal,\n\
     # clean/typed/whole from testdata/*.truth.json (NaN: no labels). Regenerate only for an intended change:\n\
     # UPDATE_BASELINE=1 cargo test --release --test regression\n";

fn write_baseline(path: &Path, header: &str, rows: &[(String, Row)]) {
    let mut s = String::from(header);
    let _ = writeln!(s, "part\t{}", COLUMNS.join("\t"));
    for (name, row) in rows {
        let cells: Vec<String> = COLUMNS.iter().map(|k| format!("{:e}", row[k])).collect();
        let _ = writeln!(s, "{name}\t{}", cells.join("\t"));
    }
    std::fs::write(path, s).unwrap();
}

/// Each way `cur` is worse than (or, for counts, different from) `base`.
fn compare(name: &str, base: &Row, cur: &Row) -> Vec<String> {
    let mut out = Vec::new();
    let mut flag =
        |k: &str, why: &str| out.push(format!("{name}: {k} {} -> {} ({why})", base[k], cur[k]));
    for k in [
        "triangles",
        "groups",
        "plane",
        "cylinder",
        "cone",
        "sphere",
        "torus",
        "freeform",
        "unpainted",
    ] {
        if base[k] != cur[k] {
            flag(k, "changed");
        }
    }
    for k in ["worst_rel", "rms_rel"] {
        if cur[k] > (base[k] * DEV_FACTOR).max(DEV_FLOOR) || cur[k].is_nan() != base[k].is_nan() {
            flag(k, "further from the surfaces");
        }
    }
    for k in ["on", "clean", "typed"] {
        if base[k].is_nan() != cur[k].is_nan() || cur[k] < base[k] - SHARE_SLACK {
            flag(k, "lower");
        }
    }
    for k in ["maybe", "off", "none"] {
        if cur[k] > base[k] + SHARE_SLACK {
            flag(k, "higher");
        }
    }
    // smoother outlines are better: more turning is worse (a little slack for float noise)
    if cur["turns"] > base["turns"] * (1.0 + 1e-9) + 1e-9 || cur["turns"].is_nan() {
        flag("turns", "outlines less smooth");
    }
    if cur["perimeter"] > base["perimeter"] * (1.0 + 1e-9) + 1e-9 || cur["perimeter"].is_nan() {
        flag("perimeter", "outlines longer");
    }
    for k in ["turns_truth", "perimeter_truth"] {
        if base[k].to_bits() != cur[k].to_bits()
            && (base[k] - cur[k]).abs() > 1e-9 * (1.0 + base[k].abs())
        {
            flag(k, "the truth changed");
        }
    }
    // more sets of groups found on one surface is better
    if cur["supergroups"] < base["supergroups"] {
        flag("supergroups", "fewer supergroups");
    }
    if cur["whole"] < base["whole"] {
        flag("whole", "fewer faces found whole");
    }
    out
}

#[test]
fn no_regression_against_the_baseline() {
    let mut rows = Vec::new();
    let mut problems = Vec::new();
    let timing_path = root().join("ci/timing.tsv");
    let recorded = timing::read(&timing_path);
    let base = if std::env::var_os("UPDATE_BASELINE").is_some() {
        BTreeMap::new()
    } else {
        read_baseline(&baseline_path())
    };
    // one part at a time (each paints on every core), shortest first, so a problem shows up early: a part's
    // regressions are printed as soon as it is done, and the watchdog stops a part that hangs
    let hints = hints::read(&root().join("ci/hints.tsv"));
    let mut order: Vec<(u64, String)> = PARTS
        .iter()
        .filter(|n| !hints::skipped(&hints, n))
        .map(|n| (0, n.to_string()))
        .collect();
    timing::shortest_first(&mut order, &recorded);
    let mut times = BTreeMap::new();
    for (_, name) in &order {
        let name = name.as_str();
        let watchdog = timing::Watchdog::start(name, recorded.get(name).copied());
        let started = std::time::Instant::now();
        let path = testdata().join(format!("{name}.stl"));
        let (row, mesh, painted, dev) = measure(name, &path);
        let seconds = started.elapsed().as_secs_f64();
        drop(watchdog);
        times.insert(name.to_string(), seconds);
        let mut bad = check_outputs(name, &mesh, &painted, &dev);
        if let Some(b) = base.get(name) {
            bad.extend(compare(name, b, &row));
        }
        for b in &bad {
            println!("  REGRESSION {b}");
        }
        problems.extend(bad);
        println!(
            "{name:<32} {:>4} groups  worst {:.1e}  rms {:.1e}  on {:5.1}%  clean {:5.1}%  {:.1} s",
            row["groups"],
            row["worst_rel"],
            row["rms_rel"],
            100.0 * row["on"],
            100.0 * row["clean"],
            seconds
        );
        rows.push((name.to_string(), row));
    }
    rows.sort_by_key(|r| PARTS.iter().position(|p| *p == r.0));
    if timing::updating() {
        timing::write(&timing_path, &times);
        println!("wrote {}", timing_path.display());
    } else {
        let (slow, notes) = timing::compare("testdata", &recorded, &times);
        for n in notes {
            println!("  time: {n}");
        }
        problems.extend(slow);
    }
    if std::env::var_os("UPDATE_BASELINE").is_some() {
        assert!(
            problems.is_empty(),
            "outputs are malformed, not writing a baseline:\n{}",
            problems.join("\n")
        );
        write_baseline(&baseline_path(), BASELINE_HEADER, &rows);
        println!("wrote {}", baseline_path().display());
        return;
    }
    for (name, _) in &rows {
        if !base.contains_key(name) {
            problems.push(format!("{name}: not in the baseline"));
        }
    }
    assert!(
        problems.is_empty(),
        "\n{} regression(s) against ci/baseline.tsv:\n  {}\nIf the change is intended, regenerate with \
         UPDATE_BASELINE=1 cargo test --release --test regression and commit the baseline diff.\n",
        problems.len(),
        problems.join("\n  ")
    );
}

/// The extended set: parts with no labels, measured like SampleBracket, from stls_collection/unannotated/ (a
/// submodule) and, where it is checked out, stls_collection_private/unannotated/ (an optional private one, its parts
/// named private/<set>/<stem>; without it they are neither checked nor dropped from the baseline). Slow, so ignored
/// by a plain `cargo test`; ci/deep-check.sh runs it. Baseline: ci/extended-baseline.tsv, same rules as
/// ci/baseline.tsv.
#[test]
#[ignore = "deep CI: run ci/deep-check.sh"]
fn extended_against_the_baseline() {
    let dir = root().join("stls_collection/unannotated");
    let private_dir = root().join("stls_collection_private/unannotated");
    let private = private_dir.is_dir();
    if !private {
        println!("  note: stls_collection_private/ is not checked out: its parts are skipped");
    }
    let mut parts: Vec<(u64, String)> = Vec::new();
    // each part's file
    let mut files_of: BTreeMap<String, std::path::PathBuf> = BTreeMap::new();
    let roots: Vec<(&Path, &str)> = std::iter::once((dir.as_path(), ""))
        .chain(private.then_some((private_dir.as_path(), "private/")))
        .collect();
    std::fs::read_dir(&dir)
        .expect("stls_collection/unannotated/ (git submodule update --init stls_collection)");
    for (top, prefix) in roots {
        for set in std::fs::read_dir(top).into_iter().flatten().flatten() {
            let Ok(files) = std::fs::read_dir(set.path()) else {
                continue;
            };
            for f in files.flatten() {
                let p = f.path();
                if p.extension().is_some_and(|e| e == "stl") {
                    let rel = p.strip_prefix(top).unwrap().with_extension("");
                    let name = format!("{prefix}{}", rel.to_string_lossy());
                    let size = f.metadata().map_or(0, |m| m.len());
                    parts.push((size, name.clone()));
                    files_of.insert(name, p);
                }
            }
        }
    }
    let hints = hints::read(&root().join("ci/hints.tsv"));
    parts.retain(|(_, n)| !hints::skipped(&hints, n));
    assert!(
        !parts.is_empty(),
        "no parts in stls_collection/unannotated/"
    );
    let timing_path = root().join("ci/extended-timing.tsv");
    let recorded = timing::read(&timing_path);
    let path = root().join("ci/extended-baseline.tsv");
    let base = if std::env::var_os("UPDATE_BASELINE").is_some() {
        BTreeMap::new()
    } else {
        read_baseline(&path)
    };
    // shortest first, so a problem shows up early; each part's regressions are printed when it is done
    timing::shortest_first(&mut parts, &recorded);
    let workers = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(parts.len());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let measured = std::sync::Mutex::new(BTreeMap::new());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some((_, name)) = parts.get(i) else { break };
                let watchdog = timing::Watchdog::start(name, recorded.get(name).copied());
                let started = std::time::Instant::now();
                let (row, mesh, painted, dev) = measure(name, &files_of[name]);
                let seconds = started.elapsed().as_secs_f64();
                drop(watchdog);
                let mut bad = check_outputs(name, &mesh, &painted, &dev);
                if let Some(b) = base.get(name.as_str()) {
                    bad.extend(compare(name, b, &row));
                }
                for b in &bad {
                    println!("  REGRESSION {b}");
                }
                println!(
                    "{name:<40} {:>6} tris {:>5} groups  worst {:.1e}  rms {:.1e}  on {:5.1}%  {:.1} s",
                    row["triangles"],
                    row["groups"],
                    row["worst_rel"],
                    row["rms_rel"],
                    100.0 * row["on"],
                    seconds
                );
                measured
                    .lock()
                    .unwrap()
                    .insert(name.clone(), (row, bad, seconds));
            });
        }
    });
    let measured = measured.into_inner().unwrap();
    let mut problems: Vec<String> = measured.values().flat_map(|(_, b, _)| b.clone()).collect();
    let times: BTreeMap<String, f64> = measured
        .iter()
        .map(|(n, (_, _, t))| (n.clone(), *t))
        .collect();
    let rows: Vec<(String, Row)> = measured.into_iter().map(|(n, (r, _, _))| (n, r)).collect();
    if timing::updating() {
        timing::write(&timing_path, &times);
        println!("wrote {}", timing_path.display());
    } else {
        let (slow, notes) = timing::compare("extended", &recorded, &times);
        for n in notes {
            println!("  time: {n}");
        }
        problems.extend(slow);
    }
    if std::env::var_os("UPDATE_BASELINE").is_some() {
        assert!(
            problems.is_empty(),
            "outputs are malformed, not writing a baseline:\n{}",
            problems.join("\n")
        );
        // without the private parts, their rows stay as they were
        let mut rows = rows;
        if !private {
            rows.extend(
                read_baseline(&path)
                    .into_iter()
                    .filter(|(n, _)| n.starts_with("private/")),
            );
            rows.sort_by(|a, b| a.0.cmp(&b.0));
        }
        write_baseline(
            &path,
            "# Extended baseline for tests/regression.rs (stls_collection/unannotated/, and as private/... the optional\n\
             # stls_collection_private/unannotated/; no labels): shares are of the part's area, deviations x its diagonal.\n\
             # Regenerate only for an intended change: ci/deep-check.sh --update\n",
            &rows,
        );
        println!("wrote {}", path.display());
        return;
    }
    for (name, _) in &rows {
        if !base.contains_key(name) {
            problems.push(format!("{name}: not in the baseline"));
        }
    }
    for name in base.keys().filter(|n| {
        !rows.iter().any(|(r, _)| r == *n)
            && !hints::skipped(&hints, n)
            && (private || !n.starts_with("private/"))
    }) {
        problems.push(format!(
            "{name}: in the baseline but not in the extended set's files"
        ));
    }
    assert!(
        problems.is_empty(),
        "\n{} regression(s) against ci/extended-baseline.tsv:\n  {}\nIf the change is intended, regenerate with \
         ci/deep-check.sh --update and commit the baseline diff.\n",
        problems.len(),
        problems.join("\n  ")
    );
}
