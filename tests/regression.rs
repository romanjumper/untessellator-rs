//! The regression gate: every test part is painted and measured, and its numbers are compared with
//! ci/baseline.tsv. Anything worse fails; anything different (group or type counts) fails too, so a change in
//! behaviour is always seen. Also checks that what the CLI writes is well formed.
//!
//! After an intended change: `UPDATE_BASELINE=1 cargo test --release --test regression`, then review and commit the
//! baseline's diff with the change.

mod common;

use common::{read_truth, score, testdata};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::Path;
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
const COLUMNS: [&str; 18] = [
    "triangles",
    "groups",
    "plane",
    "cylinder",
    "cone",
    "sphere",
    "torus",
    "freeform",
    "unpainted",
    "worst_rel",
    "rms_rel",
    "on",
    "maybe",
    "off",
    "none",
    "clean",
    "typed",
    "whole",
];

/// Slack for float noise: shares in absolute terms, deviations as a factor (and a floor near STL precision).
const SHARE_SLACK: f64 = 1e-3;
const DEV_FACTOR: f64 = 2.0;
const DEV_FLOOR: f64 = 1e-7;

type Row = BTreeMap<&'static str, f64>;

fn measure(name: &str) -> (Row, Mesh, Painted, Deviation) {
    let mesh = Mesh::new(stl::load(&testdata().join(format!("{name}.stl"))).unwrap());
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
    row.insert("worst_rel", dev.worst_rel);
    row.insert("rms_rel", dev.rms_rel);
    for (i, k) in ["on", "maybe", "off", "none"].into_iter().enumerate() {
        row.insert(k, dev.share[i]);
    }
    // NaN: no labels for this part
    let (clean, typed, whole) = match read_truth(name) {
        Some(t) => {
            let s = score(&mesh, &painted, &t);
            (s.clean, s.typed, s.whole as f64)
        }
        None => (f64::NAN, f64::NAN, f64::NAN),
    };
    row.insert("clean", clean);
    row.insert("typed", typed);
    row.insert("whole", whole);
    (row, mesh, painted, dev)
}

/// What the CLI would write: the report is JSON-shaped and consistent, the GLB a valid glTF 2.0 container, the viewer
/// has every placeholder filled.
fn check_outputs(name: &str, mesh: &Mesh, painted: &Painted, dev: &Deviation) -> Vec<String> {
    let mut bad = Vec::new();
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

fn baseline_path() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("ci/baseline.tsv")
}

fn read_baseline() -> BTreeMap<String, Row> {
    let text = std::fs::read_to_string(baseline_path())
        .expect("ci/baseline.tsv (create it with UPDATE_BASELINE=1)");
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

fn write_baseline(rows: &[(String, Row)]) {
    let mut s = String::from(
        "# Regression baseline for tests/regression.rs: shares are of the part's area, deviations x its diagonal,\n\
         # clean/typed/whole from testdata/*.truth.json (NaN: no labels). Regenerate only for an intended change:\n\
         # UPDATE_BASELINE=1 cargo test --release --test regression\n",
    );
    let _ = writeln!(s, "part\t{}", COLUMNS.join("\t"));
    for (name, row) in rows {
        let cells: Vec<String> = COLUMNS.iter().map(|k| format!("{:e}", row[k])).collect();
        let _ = writeln!(s, "{name}\t{}", cells.join("\t"));
    }
    std::fs::write(baseline_path(), s).unwrap();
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
    if cur["whole"] < base["whole"] {
        flag("whole", "fewer faces found whole");
    }
    out
}

#[test]
fn no_regression_against_the_baseline() {
    let mut rows = Vec::new();
    let mut problems = Vec::new();
    // the parts are independent: each on its own thread, reported in order
    let measured: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = PARTS
            .map(|name| {
                scope.spawn(move || {
                    let started = std::time::Instant::now();
                    let (row, mesh, painted, dev) = measure(name);
                    let bad = check_outputs(name, &mesh, &painted, &dev);
                    (row, bad, started.elapsed().as_secs_f64())
                })
            })
            .into_iter()
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for (name, (row, bad, seconds)) in PARTS.into_iter().zip(measured) {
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
    if std::env::var_os("UPDATE_BASELINE").is_some() {
        assert!(
            problems.is_empty(),
            "outputs are malformed, not writing a baseline:\n{}",
            problems.join("\n")
        );
        write_baseline(&rows);
        println!("wrote {}", baseline_path().display());
        return;
    }
    let base = read_baseline();
    for (name, row) in &rows {
        match base.get(name) {
            Some(b) => problems.extend(compare(name, b, row)),
            None => problems.push(format!("{name}: not in the baseline")),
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
