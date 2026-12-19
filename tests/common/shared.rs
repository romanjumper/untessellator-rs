//! Helpers shared by the integration tests without the testdata: made-up meshes, and the baseline tables.

#![allow(dead_code)]

use std::collections::BTreeMap;
use untessellator::geom::*;

/// A (u, v) grid on `f`, two triangles per cell, as flat positions.
pub fn grid(nu: usize, nv: usize, f: impl Fn(f64, f64) -> V3) -> Vec<f64> {
    let mut p = Vec::new();
    for i in 0..nu {
        for j in 0..nv {
            let (u0, u1) = (i as f64 / nu as f64, (i + 1) as f64 / nu as f64);
            let (v0, v1) = (j as f64 / nv as f64, (j + 1) as f64 / nv as f64);
            let (a, b, c, d) = (f(u0, v0), f(u1, v0), f(u1, v1), f(u0, v1));
            for q in [a, b, c, a, c, d] {
                p.extend_from_slice(&q);
            }
        }
    }
    p
}

/// A rigid pose off the coordinate axes.
pub fn pose(q: V3) -> V3 {
    let (a, b) = (0.4f64, 0.7f64);
    let r1 = [q[0], q[1] * a.cos() - q[2] * a.sin(), q[1] * a.sin() + q[2] * a.cos()];
    let r2 = [r1[0] * b.cos() + r1[2] * b.sin(), r1[1], -r1[0] * b.sin() + r1[2] * b.cos()];
    add(r2, [3.0, -2.0, 5.0])
}

/// A baseline table: comment and blank lines skipped, its header checked against `columns` (`what` names it), and
/// each row's numbers by column.
/// A part's memory (bytes a triangle, the watch's ledger at its peak) fails past MEMORY_FACTOR x its baseline's +
/// MEMORY_SLACK bytes a triangle.
pub const MEMORY_FACTOR: f64 = 1.25;
pub const MEMORY_SLACK: f64 = 16.0;

/// Whether `cur` bytes a triangle is more memory than `base` allows (see MEMORY_FACTOR).
pub fn more_memory(base: f64, cur: f64) -> bool {
    cur > MEMORY_FACTOR * base + MEMORY_SLACK || cur.is_nan()
}

/// A baseline's rows by part. Its columns are `columns`, or the first of them: a baseline written before the last
/// columns were added (new columns go at the end) reads them as NaN, which no comparison counts as worse, until it is
/// regenerated.
pub fn parse_baseline(text: &str, columns: &[&'static str], what: &str) -> BTreeMap<String, BTreeMap<&'static str, f64>> {
    let mut lines = text.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty());
    let header: Vec<&str> = lines.next().unwrap_or("").split('\t').collect();
    let given = header.get(1..).unwrap_or(&[]);
    assert!(!given.is_empty() && columns.starts_with(given), "{what} columns: {given:?}, expected {columns:?} or the first of them");
    lines
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            let row = columns
                .iter()
                .enumerate()
                .map(|(i, k)| (*k, if i < given.len() { f.get(i + 1).map_or(f64::NAN, |v| v.parse::<f64>().unwrap()) } else { f64::NAN }))
                .collect();
            (f[0].to_string(), row)
        })
        .collect()
}

/// The borders' faults (brep::conflicts, as the CLI and the page warn of them), each a baseline column, lower is
/// better: border vertices off the intersection of their surfaces, those where the two surfaces do not meet, corners
/// whose surfaces do not meet, and neighbouring pairs the painter's merge test holds as one (one face painted as two).
pub const BORDER_COLUMNS: [&str; 4] = ["border_off", "border_open", "corners_open", "split_pairs"];

/// The part's borders judged (BORDER_COLUMNS, in order), by the face tolerance it was painted with.
pub fn border_faults(
    mesh: &untessellator::mesh::Mesh,
    painted: &untessellator::painting::Painted,
    face_tol: untessellator::measurements::FaceTol,
) -> [(&'static str, f64); 4] {
    let c = untessellator::brep::conflicts(mesh, painted, face_tol, &untessellator::watch::Watch::none()).unwrap_or_default();
    let n = [c.misplaced, c.unclosed, c.corners_unclosed, c.mergeable_faces];
    std::array::from_fn(|i| (BORDER_COLUMNS[i], n[i] as f64))
}

/// Each border fault column (BORDER_COLUMNS) where `cur` has more than `base` (worse), and where fewer (better).
pub fn border_changes(base: &BTreeMap<&'static str, f64>, cur: &BTreeMap<&'static str, f64>) -> (Vec<&'static str>, Vec<&'static str>) {
    let (mut worse, mut better) = (Vec::new(), Vec::new());
    for k in BORDER_COLUMNS {
        let (b, c) = (base.get(k).copied().unwrap_or(0.0), cur.get(k).copied().unwrap_or(0.0));
        if c > b {
            worse.push(k);
        } else if c < b {
            better.push(k);
        }
    }
    (worse, better)
}

/// Whether a part's error is a limit it ran into, its work budget (work.rs) or its memory quota (watch.rs), rather
/// than something wrong with its painting or its files.
pub fn over_a_limit(error: &str) -> bool {
    error.contains("over its work budget") || error.contains("over the memory quota")
}

/// A limit's error without its numbers (which move with the code and the machine), for a report kept in git:
/// "over its work budget" or "over the memory quota".
pub fn limit_kind(error: &str) -> &'static str {
    if error.contains("over its work budget") { "over its work budget" } else { "over the memory quota" }
}

/// The baseline row of a part a limit stopped (over_a_limit): its triangles, and every other column 0, groups
/// included: no part that paints has no group, so the row says the part did not paint (is_empty_row). Against it, a
/// part that still runs into its limit is not worse, and one that paints again is a note, not compared.
pub fn empty_row(columns: &[&'static str], triangles: f64) -> BTreeMap<&'static str, f64> {
    columns.iter().map(|&k| (k, if k == "triangles" { triangles } else { 0.0 })).collect()
}

/// Whether a baseline row is a part that did not paint (empty_row).
pub fn is_empty_row(row: &BTreeMap<&'static str, f64>) -> bool {
    row.get("groups") == Some(&0.0)
}
