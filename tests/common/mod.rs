//! Shared by the integration tests: the labelled test meshes and how a painting is scored against them.

#![allow(dead_code)]

pub mod filed;
pub mod gridded;
pub mod groups;
pub mod hints;
pub mod models;
pub mod patched;
pub mod regress;
pub mod shared;
pub mod shared_edge;
pub mod work;

// fixed hashing, as the core: a part's work (work.rs) repeats from run to run
use std::path::{Path, PathBuf};
use untessellator::hashing::HashMap;
use untessellator::{mesh::Mesh, painting::Painted};

pub fn testdata() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata")
}

pub struct Truth {
    pub types: Vec<String>,
    pub seg_of: Vec<usize>,
}

/// The two fields needed, read without a JSON library: `truth[].type` and `segOf`. None when the part has no labels.
pub fn read_truth(name: &str) -> Option<Truth> {
    let text = std::fs::read_to_string(testdata().join(format!("{name}.truth.json"))).ok()?;
    let truth_part = &text[text.find("\"truth\"")?..text.find("\"segOf\"")?];
    let types = truth_part
        .match_indices("\"type\"")
        .map(|(i, _)| {
            let rest = &truth_part[i + 6..];
            let a = rest.find('"').unwrap() + 1;
            let b = a + rest[a..].find('"').unwrap();
            rest[a..b].to_string()
        })
        .collect();
    let seg = &text[text.find("\"segOf\"")?..];
    let (a, b) = (seg.find('[')? + 1, seg.find(']')?);
    let seg_of = seg[a..b].split(',').map(|s| s.trim().parse().unwrap()).collect();
    Some(Truth { types, seg_of })
}

pub struct Score {
    pub faces: usize,
    /// Area share of groups that are one true face (90%+) and typed as it.
    pub clean: f64,
    /// Area share whose group has the right type.
    pub typed: f64,
    /// Faces covered by one group to 90%+.
    pub whole: usize,
}

pub fn score(mesh: &Mesh, painted: &Painted, truth: &Truth) -> Score {
    assert_eq!(truth.seg_of.len(), mesh.count, "truth labels every triangle");
    let total: f64 = mesh.areas.iter().sum();
    let (mut clean, mut typed) = (0.0, 0.0);
    let mut best_cover: HashMap<usize, f64> = HashMap::default();
    let mut face_area: HashMap<usize, f64> = HashMap::default();
    for t in 0..mesh.count {
        *face_area.entry(truth.seg_of[t]).or_default() += mesh.areas[t];
    }
    for g in &painted.groups {
        let mut by_face: HashMap<usize, f64> = HashMap::default();
        let mut area = 0.0;
        for &t in &g.tris {
            *by_face.entry(truth.seg_of[t]).or_default() += mesh.areas[t];
            area += mesh.areas[t];
        }
        let (&face, &own) = by_face.iter().max_by(|a, b| a.1.partial_cmp(b.1).unwrap()).unwrap();
        if g.kind().map(|k| k.name()) == Some(truth.types[face].as_str()) {
            typed += area;
            if own / area >= 0.9 {
                clean += area;
            }
        }
        let cover = best_cover.entry(face).or_default();
        *cover = cover.max(own / face_area[&face]);
    }
    let whole = best_cover.values().filter(|c| **c >= 0.9).count();
    Score { faces: face_area.len(), clean: clean / total, typed: typed / total, whole }
}
