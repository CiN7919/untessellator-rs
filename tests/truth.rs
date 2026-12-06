//! Auto-paint against the labelled test meshes (testdata/*.truth.json: the true face of every triangle and each
//! face's type). Run with `cargo test --release -- --nocapture` to see the table.

mod common;

use common::{groups, read_truth, score, testdata};
use untessellator::{mesh::Mesh, stl};

#[test]
fn painting_matches_the_truth() {
    let parts: Vec<&str> = ["tangent-fillet", "ball-seat", "cone-sweep", "countersunk-plate", "strip-fillet-A", "strip-fillet-C"]
        .into_iter()
        .filter(|n| groups::takes_file(&testdata().join(format!("{n}.stl"))))
        .collect();
    if parts.is_empty() {
        println!("no labelled part in this run's groups{}", groups::label());
        return;
    }
    println!("{:<10}{:<20} {:>6} {:>6} {:>8} {:>8} {:>10} {:>7}", "", "part", "faces", "groups", "clean", "typed", "whole", "secs");
    let mut worst = 1.0f64;
    // the parts are independent: each on its own thread, reported in order
    let painted: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = parts
            .iter()
            .map(|&name| {
                scope.spawn(move || {
                    let started = std::time::Instant::now();
                    let mesh = Mesh::new(stl::load(&testdata().join(format!("{name}.stl"))).unwrap()).unwrap();
                    let painted = common::hints::painted(&mesh);
                    let seconds = started.elapsed().as_secs_f64();
                    let s = score(&mesh, &painted, &read_truth(name).expect("labelled"));
                    (painted.groups.len(), s, seconds)
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for (i, (name, (groups, s, seconds))) in parts.iter().zip(painted).enumerate() {
        println!(
            "{:<10}{:<20} {:>6} {:>6} {:>7.1}% {:>7.1}% {:>5}/{:<4} {:>7.2}",
            format!("[{:>3}/{}]", i + 1, parts.len()),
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
