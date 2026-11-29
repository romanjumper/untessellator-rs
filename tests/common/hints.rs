//! Per-part hints for the test sets (ci/hints.tsv): `skip` leaves a part out of its set, `tol=<mm>` paints it with
//! that tolerance (Mesh::set_tolerance, as `untessellator --tol`), `freeform=<kinds>` lets it fit those freeform
//! forms (Mesh::freeform, as `untessellator --freeform`; none without one). A part may have several, separated by
//! spaces. Parts are named as in their baseline: a test part by its file stem, a gear as `gears/<stem>`, a gallery
//! part by its id.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::Path;
use untessellator::freeform::FreeformKinds;
use untessellator::mesh::Mesh;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hint {
    pub skip: bool,
    pub tol: Option<f64>,
    pub freeform: Option<FreeformKinds>,
}

/// The hints by part; a malformed line panics, naming it.
pub fn read(path: &Path) -> BTreeMap<String, Hint> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    let mut out: BTreeMap<String, Hint> = BTreeMap::new();
    for l in text
        .lines()
        .map(|l| l.split('#').next().unwrap().trim())
        .filter(|l| !l.is_empty() && !l.starts_with("part\t"))
    {
        let mut words = l.split_whitespace();
        let name = words.next().unwrap();
        let hint = out.entry(name.to_string()).or_default();
        let mut any = false;
        for w in words {
            any = true;
            if w == "skip" {
                hint.skip = true;
            } else if let Some(v) = w.strip_prefix("tol=") {
                match v.parse::<f64>() {
                    Ok(v) if v > 0.0 => hint.tol = Some(v),
                    _ => panic!("{}: bad tolerance {w:?} for {name}", path.display()),
                }
            } else if let Some(v) = w.strip_prefix("freeform=") {
                let k = FreeformKinds::parse(v)
                    .unwrap_or_else(|e| panic!("{}, {name}: {e}", path.display()));
                hint.freeform = Some(k);
            } else {
                panic!(
                    "{}: unknown hint {w:?} for {name} (skip, tol=<mm>, freeform=<kinds>)",
                    path.display()
                );
            }
        }
        if !any {
            panic!("{}: no hint in {l:?}", path.display());
        }
    }
    out
}

pub fn skipped(hints: &BTreeMap<String, Hint>, name: &str) -> bool {
    hints.get(name).is_some_and(|h| h.skip)
}

/// Applies a part's tolerance and freeform hints to its mesh, before painting.
pub fn apply(hints: &BTreeMap<String, Hint>, name: &str, mesh: &mut Mesh) {
    let Some(h) = hints.get(name) else { return };
    if let Some(t) = h.tol {
        mesh.set_tolerance(t)
            .unwrap_or_else(|e| panic!("ci/hints.tsv, {name}: {e}"));
    }
    if let Some(k) = h.freeform {
        mesh.freeform = k;
    }
}
