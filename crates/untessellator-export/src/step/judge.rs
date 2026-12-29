//! The verdict on a STEP file before it is handed on (`judge`): the file read back, measured and checked, and what
//! of that makes it no valid solid, each a reason in a line. The command line and the page both take it, so that
//! they cannot disagree on a file.
//!
//! A file is refused when it does not read back as a solid (no body, a body not closed), when its vertices or edges
//! lie off their curves or faces by more than the file's own tolerance, when the writer had to leave part of the
//! solid out, or when its checks find a defect that fails a solid. What is only noted is not held against it: faces
//! demoted to facets, the kinds of defect the checks note, a volume not measured, edges not measured against their
//! faces, loops not judged.

use super::Omitted;
use super::checks::{Checks, check};
use super::measure::{Measure, measure};
use super::read::{Model, read};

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
    if let Some(ms) = &measured {
        blockers.extend(measure_blockers(ms));
    }
    if !omitted.is_empty() {
        blockers.push(format!("the file leaves out {omitted}"));
    }
    if let Some(c) = &checks {
        let (defects, kinds) = c.failing();
        if defects > 0 {
            blockers.push(format!(
                "the checks find {defects} {} of {kinds} {}",
                if defects == 1 { "defect" } else { "defects" },
                if kinds == 1 { "kind" } else { "kinds" }
            ));
        }
    }
    Verdict { model, measure: measured, checks, blockers }
}

/// What the measure finds that makes the file no solid: no body, bodies not closed, the largest gap of a vertex from
/// its edge's curve and of an edge from its face's surface where past the tolerance.
fn measure_blockers(ms: &Measure) -> Vec<String> {
    let mut out = Vec::new();
    if ms.bodies.is_empty() {
        out.push("read back with no body".to_string());
        return out;
    }
    let open: Vec<_> = ms.bodies.iter().filter(|b| !b.closed).collect();
    if !open.is_empty() {
        let edges: usize = open.iter().map(|b| b.open_edges).sum();
        out.push(format!(
            "{} not closed ({edges} {} not used once each way)",
            match (open.len(), ms.bodies.len()) {
                (_, 1) => "the body is".to_string(),
                (1, all) => format!("1 of {all} bodies is"),
                (n, all) => format!("{n} of {all} bodies are"),
            },
            if edges == 1 { "edge" } else { "edges" }
        ));
    }
    let worst = |gap: fn(&super::measure::BodyMeasure) -> f64| ms.bodies.iter().map(gap).fold(0.0, f64::max);
    let (vertex, edge) = (worst(|b| b.vertex_gap), worst(|b| b.edge_gap));
    if vertex > ms.tolerance {
        out.push(format!("a vertex {vertex:.3e} mm from its edge's end, past the file's tolerance {:.1e} mm", ms.tolerance));
    }
    if edge > ms.tolerance {
        let at = ms.bodies.iter().find(|b| b.edge_gap == edge).and_then(|b| b.edge_gap_at);
        let at = at.map_or(String::new(), |(e, f, p)| {
            let e = e.map_or(String::new(), |e| format!("edge #{e} of "));
            format!(": {e}face #{f} at ({:.4}, {:.4}, {:.4})", p[0], p[1], p[2])
        });
        out.push(format!("an edge {edge:.3e} mm from its face's surface, past the file's tolerance {:.1e} mm{at}", ms.tolerance));
    }
    out
}
