//! The verdict on a STEP file before it is handed on (`judge`): the file read back, measured and checked, and what
//! of that makes it no valid solid, each a reason in a line. The command line and the page both take it, so that
//! they cannot disagree on a file.
//!
//! A file is refused when it does not read back as a solid (no body, a body not closed that is no open sheet), when its
//! vertices or edges lie off their curves or faces by more than the file's own tolerance, when the writer had to leave
//! part of the solid out, or when its checks find a defect that fails a solid. What is only noted is not held against it: faces
//! demoted to facets, the kinds of defect the checks note, a volume not measured, edges not measured against their
//! faces, loops not judged.

use super::Omitted;
use super::checks::{Checks, check};
use super::measure::{Measure, measure, record};
use super::read::{Model, read};
use untessellator_core::solid::Part;

/// A STEP file as read back, measured and checked, and why it is no valid solid.
#[derive(Clone, Debug)]
pub struct Verdict {
    /// The model the text reads back as, or why it does not read.
    pub model: Result<Model, String>,
    /// Its measure, where it reads back.
    pub measure: Option<Measure>,
    /// Its checks, where it reads back.
    pub checks: Option<Checks>,
    /// What makes it no valid solid, a line each; none for a file to hand on.
    pub blockers: Vec<String>,
}

impl Verdict {
    /// Nothing makes the file no valid solid.
    pub fn valid(&self) -> bool {
        self.blockers.is_empty()
    }
}

/// The verdict on the STEP `text`, written with `omitted` left out of its solid ([`super::write_reported`]).
pub fn judge(text: &str, omitted: &Omitted) -> Verdict {
    let model = read(text);
    let mut blockers = Vec::new();
    let (measured, checks) = match &model {
        Err(e) => {
            blockers.push(format!("not read back: {e}"));
            (None, None)
        }
        Ok(m) => (Some(measure(m)), Some(check(m))),
    };
    if let (Some(ms), Ok(m)) = (&measured, &model) {
        blockers.extend(ms.gaps.blockers(|part| match part {
            Part::Edge(e) => format!("edge #{}", record(&m.edge_records, e)),
            Part::Face(f) => format!("face #{}", record(&m.face_records, f)),
            Part::Vertex(v) => format!("vertex #{}", record(&m.vertex_records, v)),
            Part::Body(b) => format!("body #{}", b.map_or(0, |b| record(&m.body_records, b))),
        }));
    }
    if !omitted.is_empty() {
        blockers.push(format!("the file leaves out {omitted}"));
    }
    if let Some(c) = &checks {
        blockers.extend(c.blocker());
    }
    Verdict { model, measure: measured, checks, blockers }
}
