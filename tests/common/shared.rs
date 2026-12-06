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

pub fn parse_baseline(text: &str, columns: &[&'static str], what: &str) -> BTreeMap<String, BTreeMap<&'static str, f64>> {
    let mut lines = text.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty());
    let header: Vec<&str> = lines.next().unwrap_or("").split('\t').collect();
    assert_eq!(header.get(1..), Some(columns), "{what} columns");
    lines
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            let row = columns.iter().zip(&f[1..]).map(|(k, v)| (*k, v.parse::<f64>().unwrap())).collect();
            (f[0].to_string(), row)
        })
        .collect()
}

/// Whether a part's error is a limit it ran into, its CPU budget (timing.rs) or its memory quota (watch.rs), rather
/// than something wrong with its painting or its files.
pub fn over_a_limit(error: &str) -> bool {
    error.contains("over its CPU budget") || error.contains("over the memory quota")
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
