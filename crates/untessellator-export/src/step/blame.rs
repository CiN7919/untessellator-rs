//! What the checks of a solid's STEP file blame (`blame`): for each defect that fails the file, the solid's faces on
//! surfaces it concerns, so that a builder may give them up (leave them as facets) and build again.
//!
//! A defect names records of the file: a face, an edge or a vertex, and sometimes another (the other face of a pair,
//! the face a vertex or edge lies off, the vertex a gap is at, the other vertex of two that coincide). The faces it
//! lies `at` are the faces it names as faces; where it names none, the faces at the edges and vertices it names.
//! Where it names faces and all of them are facet faces (a facet's loop against it, facets crossing), it is the
//! faces on surfaces beside them that put it there (the layout moves the facets' border vertices onto them): those
//! are `near`. Only faces on surfaces are blamed. What makes a file no solid apart from the checks' defects (not read
//! back, a body not closed, a gap past the tolerance, a part left out) names no record, and is blamed on nothing.

use super::checks::Defect;
use super::judge::{Verdict, judge};
use super::{Records, Written, write_mapped};
use std::cell::RefCell;
use std::collections::BTreeSet;
use untessellator_core::brep::{Blame, Brep, Checked, Demotion, Judged, Reason};

/// The judge a builder's check takes (`brep::Check`): each solid written ([`write_mapped`], its product named as
/// given), judged as its file reads back ([`judge`]) and blamed ([`blame`]); the first and the last file and verdict
/// kept, for the caller to write and report the solid the check returns without judging it again.
pub struct StepJudge {
    name: String,
    first: RefCell<Option<(Written, Verdict)>>,
    last: RefCell<Option<(Written, Verdict)>>,
}

impl StepJudge {
    /// A judge of files whose product is named `name`.
    pub fn new(name: &str) -> Self {
        StepJudge { name: name.to_string(), first: RefCell::new(None), last: RefCell::new(None) }
    }

    /// The solid judged: what it blames, and a line saying what the verdict found ("valid", or its reasons).
    pub fn judge(&self, brep: &Brep) -> Judged {
        let w = write_mapped(brep, &self.name);
        let v = judge(&w.text, &w.omitted);
        let blames = blame(&v, &w.records, brep);
        let valid = v.valid();
        let line = if v.valid() {
            "valid".to_string()
        } else {
            format!("{}; {} {} blamed", v.blockers.join("; "), blames.len(), if blames.len() == 1 { "defect" } else { "defects" })
        };
        let mut first = self.first.borrow_mut();
        if first.is_none() {
            *first = Some((w, v));
        } else {
            *self.last.borrow_mut() = Some((w, v));
        }
        Judged { valid, blames, line }
    }

    /// The file and verdict of the solid the check returned, taken: the last judged where it kept what it gave up
    /// (`kept`, `brep::Checked::kept`), else the first.
    pub fn take(&self, kept: bool) -> Option<(Written, Verdict)> {
        let last = self.last.borrow_mut().take();
        let first = self.first.borrow_mut().take();
        if kept { last.or(first) } else { first }
    }
}

/// Each defect of the `verdict` on the file of `brep` (written with `records`) that fails it, as a blame of the
/// solid's faces on surfaces, in the checks' order; empty where the file was not checked.
pub fn blame(verdict: &Verdict, records: &Records, brep: &Brep) -> Vec<Blame> {
    let Some(checks) = &verdict.checks else { return Vec::new() };
    let by_face = vertices_of(brep);
    checks.defects.iter().filter(|d| d.kind.fails()).map(|d| blamed(d, records, brep, &by_face)).collect()
}

/// Each face's vertices (by its loops' edges' ends).
fn vertices_of(brep: &Brep) -> Vec<BTreeSet<usize>> {
    brep.faces
        .iter()
        .map(|f| f.loops.iter().flatten().filter_map(|&(e, _)| brep.edges.get(e)).flat_map(|e| [e.start, e.end]).collect::<BTreeSet<usize>>())
        .collect()
}

/// One defect's blame.
fn blamed(d: &Defect, records: &Records, brep: &Brep, by_face: &[BTreeSet<usize>]) -> Blame {
    let on = |f: &usize| brep.faces.get(*f).is_some_and(|x| x.on_surface());
    let named: Vec<(&str, u64)> = std::iter::once((d.what, d.record)).chain(d.other).collect();
    let faces_named: BTreeSet<usize> = named.iter().filter(|(w, _)| *w == "face").flat_map(|&(_, r)| records.faces(r).iter().copied()).collect();
    let (at, near) = if faces_named.is_empty() {
        // named by edges and vertices: the faces at them
        let at: BTreeSet<usize> = named.iter().flat_map(|&(_, r)| records.faces(r).iter().copied()).filter(on).collect();
        (at, BTreeSet::new())
    } else {
        let at: BTreeSet<usize> = faces_named.iter().copied().filter(on).collect();
        // facet faces alone: the faces on surfaces sharing a vertex with them
        let near: BTreeSet<usize> = if at.is_empty() {
            let corners: BTreeSet<usize> = faces_named.iter().filter_map(|&f| by_face.get(f)).flatten().copied().collect();
            by_face.iter().enumerate().filter(|(f, vs)| on(f) && !vs.is_disjoint(&corners)).map(|(f, _)| f).collect()
        } else {
            BTreeSet::new()
        };
        (at, near)
    };
    Blame { kind: d.kind.name().to_string(), place: d.at, at: at.into_iter().collect(), near: near.into_iter().collect() }
}

#[cfg(test)]
#[path = "blame_tests.rs"]
mod tests;

/// The faces left as facets, by why (`brep::Reason`), for the solid's line: " (3 faces as facets: their neighbours'
/// surfaces miss their corners or edges; 1 faces as facets: the checks find faces-cross at them; 0.12% of the area
/// given up by the check)"; empty for none. `check`: what the B-rep check did, where it ran (what it gave up, kept
/// or gone back on). The command line's and the web page's words.
pub fn as_facets(demotions: &[Demotion], check: Option<Checked>) -> String {
    let mut by: Vec<(&Reason, usize)> = Vec::new();
    for d in demotions {
        match by.iter_mut().find(|(r, _)| *r == &d.reason) {
            Some((_, n)) => *n += 1,
            None => by.push((&d.reason, 1)),
        }
    }
    let mut parts: Vec<String> = by.iter().map(|(r, n)| format!("{n} faces as facets: {}", r.says())).collect();
    let by_check: usize = by.iter().filter(|(r, _)| matches!(r, Reason::Check(_))).map(|(_, n)| n).sum();
    match check {
        Some(c) if c.kept && by_check > 0 => parts.push(format!("{by_check} given up by the check, {:.2}% of the area", 100.0 * c.share())),
        Some(c) if !c.kept && c.given_up > 0 => parts.push(format!(
            "the check gave up {} faces, {:.2}% of the area, and did not repair the file: nothing kept",
            c.given_up,
            100.0 * c.share()
        )),
        _ => {}
    }
    if parts.is_empty() {
        return String::new();
    }
    format!(" ({})", parts.join("; "))
}
