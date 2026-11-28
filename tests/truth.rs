//! Auto-paint against the labelled test meshes (testdata/*.truth.json: the true face of every triangle and each
//! face's type). Run with `cargo test --release -- --nocapture` to see the table.

mod common;

use common::{read_truth, score, testdata};
use untessellator::{mesh::Mesh, paint, stl};

#[test]
fn auto_paint_matches_the_truth() {
    let parts = [
        "tangent-fillet",
        "ball-seat",
        "cone-sweep",
        "countersunk-plate",
        "strip-fillet-A",
        "strip-fillet-C",
    ];
    println!(
        "{:<20} {:>6} {:>6} {:>8} {:>8} {:>10} {:>7}",
        "part", "faces", "groups", "clean", "typed", "whole", "secs"
    );
    let mut worst = 1.0f64;
    // the parts are independent: each on its own thread, reported in order
    let painted: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = parts
            .map(|name| {
                scope.spawn(move || {
                    let started = std::time::Instant::now();
                    let mesh =
                        Mesh::new(stl::load(&testdata().join(format!("{name}.stl"))).unwrap());
                    let painted = paint::auto_paint(&mesh, &mut |_, _| {});
                    let seconds = started.elapsed().as_secs_f64();
                    let s = score(&mesh, &painted, &read_truth(name).expect("labelled"));
                    (painted.groups.len(), s, seconds)
                })
            })
            .into_iter()
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for (name, (groups, s, seconds)) in parts.into_iter().zip(painted) {
        println!(
            "{:<20} {:>6} {:>6} {:>7.1}% {:>7.1}% {:>5}/{:<4} {:>7.2}",
            name,
            s.faces,
            groups,
            100.0 * s.clean,
            100.0 * s.typed,
            s.whole,
            s.faces,
            seconds
        );
        worst = worst.min(s.clean.min(s.typed));
        assert_eq!(s.whole, s.faces, "{name}: every face found whole");
    }
    // every labelled part is painted face for face with the right types (2026-11-28: all 100%)
    assert!(worst >= 0.99, "worst clean or typed share {worst}");
}
