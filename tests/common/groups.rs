//! The parts' size groups, so a CI run can take the small parts alone, then the medium, then the large
//! (`ci/check.sh --group`). A part's group is its mesh's triangle count: small up to SMALL, medium up to MEDIUM,
//! large above. The same on every machine.
//!
//! - `UNTESSELLATOR_GROUPS`: the groups a test runs, a comma-separated list of `small`, `medium`, `large` or `all`;
//!   unset, all of them (a plain `cargo test`).
//! - Of the parts with an original STEP (the gallery, the annotated set), only those whose faces are all analytic
//!   (plane, cylinder, cone, sphere, torus) run: no freeform surface is fitted, so a part with a B-spline or other
//!   freeform face (a surface of revolution, an extrusion, an offset) is left out. `UNTESSELLATOR_FREEFORM=1` takes
//!   them too.
//!
//! A test that runs some of its parts compares those with its baseline and, updating, rewrites their rows only: the
//! others' stay as they were (`kept`).
//!
//! ci/check.sh's CLI step sorts the test parts with the same limits (its `group_of`): keep the two the same.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::Path;

/// The largest small part, in triangles.
pub const SMALL: u64 = 20_000;
/// The largest medium part, in triangles.
pub const MEDIUM: u64 = 100_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Small,
    Medium,
    Large,
}

impl Group {
    pub const ALL: [Group; 3] = [Group::Small, Group::Medium, Group::Large];

    pub fn of(triangles: u64) -> Group {
        if triangles <= SMALL {
            Group::Small
        } else if triangles <= MEDIUM {
            Group::Medium
        } else {
            Group::Large
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Group::Small => "small",
            Group::Medium => "medium",
            Group::Large => "large",
        }
    }
}

/// The groups this run takes (UNTESSELLATOR_GROUPS); every one when unset. A word that is no group panics.
pub fn selected() -> Vec<Group> {
    let Ok(v) = std::env::var("UNTESSELLATOR_GROUPS") else { return Group::ALL.to_vec() };
    let mut out = Vec::new();
    for w in v.split(',').map(str::trim).filter(|w| !w.is_empty()) {
        match w {
            "all" => out.extend(Group::ALL),
            _ => out.push(
                *Group::ALL
                    .iter()
                    .find(|g| g.name() == w)
                    .unwrap_or_else(|| panic!("UNTESSELLATOR_GROUPS: {w:?} is not a group (small, medium, large, all)")),
            ),
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Whether this run takes only the analytic parts: unless UNTESSELLATOR_FREEFORM=1.
pub fn analytic_only() -> bool {
    std::env::var("UNTESSELLATOR_FREEFORM").map_or(true, |v| v != "1")
}

/// Whether this run takes only some parts: some groups, or the analytic parts (the default).
pub fn subset() -> bool {
    selected().len() < Group::ALL.len() || analytic_only()
}

/// What this run takes, for a set's messages: " (small, medium)", " (all, with freeform)".
pub fn label() -> String {
    let names: Vec<&str> = selected().iter().map(|g| g.name()).collect();
    let names = if names.len() == Group::ALL.len() { "all".to_string() } else { names.join(", ") };
    format!(" ({names}{})", if analytic_only() { "" } else { ", with freeform" })
}

/// What this run takes, for a file's name: "small", "small-medium", "all-freeform".
pub fn file_label() -> String {
    let names: Vec<&str> = selected().iter().map(|g| g.name()).collect();
    let names = if names.len() == Group::ALL.len() { "all".to_string() } else { names.join("-") };
    format!("{names}{}", if analytic_only() { "" } else { "-freeform" })
}

/// Whether a part of `triangles` is in a group this run takes.
pub fn takes(triangles: u64) -> bool {
    selected().contains(&Group::of(triangles))
}

/// A mesh file's triangles, from its header (a binary STL's count, checked against the file's size; an OpenCTM
/// file's), else by reading it (an ASCII STL). None when it cannot be read.
pub fn triangles(path: &Path) -> Option<u64> {
    use std::io::Read;
    let mut head = [0u8; 84];
    let mut f = std::fs::File::open(path).ok()?;
    let size = f.metadata().ok()?.len();
    let n = f.read(&mut head).ok()?;
    let u32_at = |o: usize| u64::from(u32::from_le_bytes([head[o], head[o + 1], head[o + 2], head[o + 3]]));
    if n >= 20 && head.starts_with(b"OCTM") {
        return Some(u32_at(16));
    }
    if n == 84 && size == 84 + 50 * u32_at(80) {
        return Some(u32_at(80));
    }
    Some(untessellator::stl::load(path).ok()?.len() as u64 / 9)
}

/// Whether the part at `mesh` is in a group this run takes; a mesh that cannot be read is (its test reports it).
pub fn takes_file(mesh: &Path) -> bool {
    triangles(mesh).is_none_or(takes)
}

/// Whether a STEP's face types (step::Step::face_types, readably) are all analytic.
pub fn all_analytic<'a>(face_types: impl IntoIterator<Item = &'a String>) -> bool {
    face_types.into_iter().all(|t| matches!(t.as_str(), "plane" | "cylinder" | "cone" | "sphere" | "torus"))
}

/// The rows of `old` (a baseline or the times) an update keeps besides those it rewrites: each part this run did
/// not paint that `exists` (its file is still in the set, and no hint skips it).
pub fn kept<T: Clone>(old: &BTreeMap<String, T>, ran: impl Fn(&str) -> bool, exists: impl Fn(&str) -> bool) -> Vec<(String, T)> {
    old.iter().filter(|(n, _)| !ran(n) && exists(n)).map(|(n, r)| (n.clone(), r.clone())).collect()
}
