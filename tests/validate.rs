//! The validator (validate.rs): a clean part has no bugs, and two touching groups of one supergroup are one.

use std::path::Path;
use untessellator::supergroup::SuperGroup;
use untessellator::validate::{validate, Severity};
use untessellator::{deviation, mesh::Mesh, paint, stl};

fn part(name: &str) -> (Mesh, paint::Painted) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("testdata/{name}.stl"));
    let mesh = Mesh::new(stl::load(&path).unwrap());
    let painted = paint::auto_paint(&mesh, &mut |_, _| {});
    (mesh, painted)
}

#[test]
fn clean_part_has_no_bugs() {
    let (mesh, painted) = part("strip-fillet-A");
    let dev = deviation::measure(&mesh, &painted);
    let bugs: Vec<_> = validate(&mesh, &painted, &dev)
        .into_iter()
        .filter(|i| i.severity == Severity::Bug)
        .collect();
    assert!(bugs.is_empty(), "{bugs:?}");
}

#[test]
fn touching_members_of_one_supergroup_are_a_bug() {
    let (mesh, mut painted) = part("strip-fillet-A");
    // two groups that share an edge, put on one supergroup
    let (a, b) = (0..mesh.count)
        .flat_map(|t| mesh.adjacency[t].iter().map(move |e| (t, e.neighbor)))
        .map(|(t, n)| (painted.owner[t] as usize, painted.owner[n] as usize))
        .find(|(a, b)| a != b)
        .expect("touching groups");
    let surface = painted.groups[a].fit.expect("a fit").surface;
    for g in painted.groups.iter_mut() {
        g.supergroup = None;
    }
    painted.groups[a].supergroup = Some(0);
    painted.groups[b].supergroup = Some(0);
    painted.supergroups = vec![SuperGroup {
        id: 0,
        surface,
        max_deviation: 0.0,
        members: vec![a.min(b), a.max(b)],
    }];
    let dev = deviation::measure(&mesh, &painted);
    let issues = validate(&mesh, &painted, &dev);
    assert!(
        issues.iter().any(|i| i.severity == Severity::Bug
            && i.check == "same-surface-edge"
            && i.groups == vec![a.min(b), a.max(b)]),
        "{issues:?}"
    );
}
