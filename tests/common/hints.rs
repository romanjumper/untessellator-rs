//! Per-part hints for the test sets (ci/hints.tsv): `skip` leaves a part out of its set, `tol=<mm>` paints it with
//! that tolerance (Mesh::set_tolerance, as `untessellator --tol`). Parts are named as in their baseline: a test part
//! by its file stem, a gear as `gears/<stem>`, a gallery part by its id.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::Path;
use untessellator::mesh::Mesh;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hint {
    Skip,
    Tol(f64),
}

/// The hints by part; a malformed line panics, naming it.
pub fn read(path: &Path) -> BTreeMap<String, Hint> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    text.lines()
        .map(|l| l.split('#').next().unwrap().trim())
        .filter(|l| !l.is_empty() && !l.starts_with("part\t"))
        .map(|l| {
            let (name, hint) = l
                .split_once(char::is_whitespace)
                .unwrap_or_else(|| panic!("{}: no hint in {l:?}", path.display()));
            let hint = match hint.trim() {
                "skip" => Hint::Skip,
                h => match h.strip_prefix("tol=").and_then(|v| v.parse::<f64>().ok()) {
                    Some(v) if v > 0.0 => Hint::Tol(v),
                    _ => panic!(
                        "{}: unknown hint {h:?} for {name} (skip, tol=<mm>)",
                        path.display()
                    ),
                },
            };
            (name.to_string(), hint)
        })
        .collect()
}

pub fn skipped(hints: &BTreeMap<String, Hint>, name: &str) -> bool {
    hints.get(name) == Some(&Hint::Skip)
}

/// Applies a part's tolerance hint to its mesh, before painting.
pub fn apply(hints: &BTreeMap<String, Hint>, name: &str, mesh: &mut Mesh) {
    if let Some(Hint::Tol(t)) = hints.get(name) {
        mesh.set_tolerance(*t)
            .unwrap_or_else(|e| panic!("ci/hints.tsv, {name}: {e}"));
    }
}
