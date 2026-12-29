//! What the core's checks of a solid's bodies (`untessellator_core::solid`) find in a STEP file's model, told by its
//! records: each defect with the numbers of the records it is found at, for people and for `blame`.

use super::measure::record;
use super::read::Model;
use std::collections::BTreeMap;
use untessellator_core::geom::V3;
use untessellator_core::mesh::Mesh;
pub use untessellator_core::solid::DefectKind;
use untessellator_core::solid::{self, Part};
use untessellator_core::watch::Watch;

/// The most faces, edges and vertices named in one line of the summary.
const NAMED: usize = 1;

/// One defect: where it is and how large.
#[derive(Clone, Debug)]
pub struct Defect {
    pub kind: DefectKind,
    /// Its body's record.
    pub body: u64,
    /// What it is found at ("face", "edge" or "vertex") and that record's number.
    pub what: &'static str,
    pub record: u64,
    /// The other record concerned, where there is one: the other face of a pair, the face a vertex is off, the
    /// vertex a gap is at, the other edge or vertex of two that coincide.
    pub other: Option<(&'static str, u64)>,
    /// The kind of the surface concerned ("plane", ...; both of a pair), "" where none is.
    pub surface: String,
    pub at: V3,
    /// Its size, in millimetres: a distance, a depth, or the length of the loop or edge at fault.
    pub size: f64,
    /// What `size` is, and the rest.
    pub note: String,
}

/// What the checks found in a model's bodies.
#[derive(Clone, Debug)]
pub struct Checks {
    /// The distance everything is judged by: `measure`'s tolerance, or the one asked for.
    pub tolerance: f64,
    pub defects: Vec<Defect>,
    /// Faces whose loops were not judged, each with its record and why: a surface with no chart here (a B-spline, a
    /// swept one, a torus whose tube reaches its axis), a loop or an edge not read, a loop that crosses itself.
    pub unjudged: Vec<(u64, String)>,
    /// The vertex farthest from a surface that meets at it, whatever the tolerance: its record, where it is, the
    /// distance, and that face's record.
    pub corner: Option<(u64, V3, f64, u64)>,
    /// Pairs of an edge and a face near it that the search for faces meeting measured (its cost).
    pub pairs: usize,
}

impl Checks {
    /// No defect that fails a solid (those only noted may remain).
    pub fn valid(&self) -> bool {
        !self.defects.iter().any(|d| d.kind.fails())
    }

    /// How many of each kind.
    pub fn counts(&self) -> BTreeMap<DefectKind, usize> {
        solid::checks::counts(self.defects.iter().map(|d| d.kind))
    }

    /// Why the defects make it no valid solid, in a line; None where none of them fails one.
    pub fn blocker(&self) -> Option<String> {
        solid::checks::blocker(&self.counts())
    }

    /// The defects that fail a solid, and how many kinds of them (none: [`Checks::valid`]).
    pub fn failing(&self) -> (usize, usize) {
        let counts = self.counts();
        (counts.iter().filter(|(k, _)| k.fails()).map(|(_, n)| n).sum(), counts.keys().filter(|k| k.fails()).count())
    }

    /// The verdict in a line (valid, or how many defects of how many kinds), then a line for each kind found: how
    /// many, and its largest with its record, surface, place and size; then the kinds only noted, and the vertex
    /// farthest from its surfaces.
    pub fn summary(&self) -> String {
        let counts = self.counts();
        let (failing, kinds) = self.failing();
        let mut out = if failing == 0 {
            "valid".to_string()
        } else {
            format!(
                "NOT valid: {failing} {} of {kinds} {}",
                if failing == 1 { "defect" } else { "defects" },
                if kinds == 1 { "kind" } else { "kinds" }
            )
        };
        out.push_str(&format!(" (tolerance {:.1e} mm)", self.tolerance));
        for kind in DefectKind::ALL {
            let Some(&n) = counts.get(&kind) else { continue };
            let mut of: Vec<&Defect> = self.defects.iter().filter(|d| d.kind == kind).collect();
            of.sort_by(|a, b| b.size.total_cmp(&a.size));
            let named: Vec<String> = of.iter().take(NAMED).map(|d| d.says()).collect();
            out.push_str(&format!(
                "\n  {}{}: {}{}",
                if kind.fails() {
                    ""
                } else if kind.warns() {
                    "warning: a modeller may refuse it: "
                } else {
                    "noted: "
                },
                kind.says(n),
                if n > NAMED { "the largest " } else { "" },
                named.join("; ")
            ));
        }
        if let Some((f, why)) = self.unjudged.first() {
            let n = self.unjudged.len();
            out.push_str(&format!(
                "\n  {n} {} loops not judged: {}face #{f}: {why}",
                if n == 1 { "face's" } else { "faces'" },
                if n == 1 { "" } else { "the first " }
            ));
        }
        if let Some((v, p, d, f)) = self.corner {
            out.push_str(&format!("\n  the vertex farthest from a surface that meets at it: #{v} at {}, {d:.3e} mm off face #{f}", place(p)));
        }
        out
    }
}

impl Defect {
    /// The defect in words: its record, surface, place, size and note.
    pub fn says(&self) -> String {
        format!(
            "{} #{}{}{} at {}, {:.3e} mm{}",
            self.what,
            self.record,
            if self.surface.is_empty() { String::new() } else { format!(" ({})", self.surface) },
            self.other.map_or(String::new(), |(w, r)| format!(" and {w} #{r}")),
            place(self.at),
            self.size,
            if self.note.is_empty() { String::new() } else { format!(" ({})", self.note) }
        )
    }
}

fn place(p: V3) -> String {
    format!("({:.4}, {:.4}, {:.4})", p[0], p[1], p[2])
}

/// The defects of every body of the model, judged by `measure`'s tolerance.
pub fn check(m: &Model) -> Checks {
    check_at(m, None)
}

/// `check`, judged by another tolerance where one is given (in millimetres): what a reader holding the file to that
/// distance would find.
pub fn check_at(m: &Model, tol: Option<f64>) -> Checks {
    let c = solid::check(m, tol, &Watch::none()).expect("a watch that never says to stop");
    let named = |p: Part| match p {
        Part::Body(b) => ("body", b.map_or(0, |b| record(&m.body_records, b))),
        Part::Face(f) => ("face", record(&m.face_records, f)),
        Part::Edge(e) => ("edge", record(&m.edge_records, e)),
        Part::Vertex(v) => ("vertex", record(&m.vertex_records, v)),
    };
    let told = |d: solid::Defect| {
        let (what, at_record) = named(d.part);
        Defect {
            kind: d.kind,
            body: named(Part::Body(d.body)).1,
            what,
            record: at_record,
            other: d.other.map(named),
            surface: d.surface,
            at: d.at,
            size: d.size,
            note: d.note.words(|p| format!("#{}", named(p).1)),
        }
    };
    Checks {
        tolerance: c.tolerance,
        defects: c.defects.into_iter().map(told).collect(),
        unjudged: c.unjudged.into_iter().map(|(f, why)| (named(Part::Face(f)).1, why)).collect(),
        corner: c.corner.map(|(v, p, d, f)| (named(Part::Vertex(v)).1, p, d, named(Part::Face(f)).1)),
        pairs: c.pairs,
    }
}

/// The core's `mesh_crosses`, unwatched.
pub fn mesh_crosses(mesh: &Mesh, p: V3, r: f64) -> bool {
    solid::mesh_crosses(mesh, p, r, &Watch::none())
}

#[cfg(test)]
#[path = "checks_tests.rs"]
mod tests;
