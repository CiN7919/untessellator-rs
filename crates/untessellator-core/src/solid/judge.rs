//! The verdict on a solid in memory ([`judge`]): the model its file would read back as ([`super::of_brep`]), its gaps
//! ([`super::gaps`]) and its checks ([`super::check`]), what of those makes it no valid solid, and the solid's faces on
//! surfaces each defect is blamed on ([`blame`]), so that the builder may give them up (leave them as facets) and build
//! again.
//!
//! A defect names parts of the model: a face, an edge or a vertex, and sometimes another (the other face of a pair,
//! the face a vertex or edge lies off, the vertex a gap is at, the other vertex of two that coincide). The faces it
//! lies `at` are the faces it names as faces; where it names none, the faces at the edges and vertices it names.
//! Where it names faces and all of them are facet faces (a facet's loop against it, facets crossing), it is the
//! faces on surfaces beside them that put it there (the layout moves the facets' border vertices onto them): those
//! are `near`. Only faces on surfaces are blamed. What makes a solid none apart from the checks' defects (a body not
//! closed, a vertex off its edge, a part left out) is blamed on nothing; an edge off its face's surface on that face, once
//! no defect is left.

use super::super::brep::{Blame, Brep, Judged};
use super::super::geom::V3;
use super::super::hashing::HashSet;
use super::super::watch::{Error, Watch, vec_bytes};
use super::gaps::{Followed, Gaps, gaps};
use super::of_brep::{Made, of_brep};
use super::{Checks, Defect, DefectKind, Part, check};

/// The solid judged: what it blames, and a line saying what the verdict found ("valid", or its reasons).
///
/// # Errors
/// The watch said to stop, or what this holds passed its quota.
pub fn judge(brep: &Brep, watch: &Watch) -> Result<Judged, Error> {
    judged(brep, true, watch)
}

/// [`judge`]; where nobody asks for its `blames`, a solid its gaps refuse already is not checked any further, and
/// nothing is blamed.
pub(in super::super) fn judged(brep: &Brep, blames: bool, watch: &Watch) -> Result<Judged, Error> {
    let made = of_brep(brep, watch)?;
    let mut held = watch.charge("a solid judged");
    held.set(made.bytes(watch));
    watch.check()?;
    let measured = {
        let along = Followed::of(&made.model, watch)?;
        gaps(&made.model, &along, watch)?
    };
    let mut blockers = measured.blockers(named);
    if !made.omitted.is_empty() {
        blockers.push(format!("the file leaves out {}", made.omitted));
    }
    if !blames && !blockers.is_empty() {
        return Ok(Judged { valid: false, blames: Vec::new(), line: format!("{}; not checked further", blockers.join("; ")) });
    }
    let checks = check(&made.model, None, watch)?;
    blockers.extend(checks.blocker());
    let mut blames = blame(&checks, &made, brep, watch);
    if blames.is_empty() {
        blames = blame_gaps(&measured, &made, brep, watch);
    }
    watch.check()?;
    let valid = blockers.is_empty();
    let line = if valid {
        "valid".to_string()
    } else {
        format!("{}; {} {} blamed", blockers.join("; "), blames.len(), if blames.len() == 1 { "defect" } else { "defects" })
    };
    Ok(Judged { valid, blames, line })
}

/// A part by its index.
fn named(part: Part) -> String {
    match part {
        Part::Body(b) => b.map_or("no body".to_string(), |b| format!("body {b}")),
        Part::Face(f) => format!("face {f}"),
        Part::Edge(e) => format!("edge {e}"),
        Part::Vertex(v) => format!("vertex {v}"),
    }
}

/// Each defect that fails the solid `brep`, found in the model `made` of it, as a blame of its faces on surfaces, in
/// the checks' order.
pub fn blame(checks: &Checks, made: &Made, brep: &Brep, watch: &Watch) -> Vec<Blame> {
    watch.watched(&checks.defects).filter(|d| d.kind.fails()).map(|d| blamed(d, made, brep, watch)).collect()
}

/// Each body's largest gap of an edge from its face's surface, where past the tolerance, as a blame of that face: the
/// checks follow the edges at other points, and may find no defect where such a gap alone fails the solid.
pub fn blame_gaps(gaps: &Gaps, made: &Made, brep: &Brep, watch: &Watch) -> Vec<Blame> {
    let wide = watch.watched(&gaps.bodies).filter(|b| b.edge_gap > gaps.tolerance).filter_map(|b| b.edge_gap_at);
    let blames = wide.map(|(_, f, place)| blamed_at(DefectKind::EdgeOff, place, &[Part::Face(f)], made, brep, watch));
    blames.filter(|b| !(b.at.is_empty() && b.near.is_empty())).collect()
}

/// One defect's blame.
fn blamed(d: &Defect, made: &Made, brep: &Brep, watch: &Watch) -> Blame {
    let parts: Vec<Part> = std::iter::once(d.part).chain(d.other).collect();
    blamed_at(d.kind, d.at, &parts, made, brep, watch)
}

/// The blame of a defect of this `kind` at `place` that names `parts`.
fn blamed_at(kind: DefectKind, place: V3, parts: &[Part], made: &Made, brep: &Brep, watch: &Watch) -> Blame {
    let on = |f: &usize| brep.faces.get(*f).is_some_and(|x| x.on_surface());
    let sorted = |mut fs: Vec<usize>| {
        fs.sort_unstable();
        fs.dedup();
        fs
    };
    let faces: Vec<usize> = parts.iter().filter(|p| matches!(p, Part::Face(_))).flat_map(|&p| made.faces_at(p)).copied().collect();
    let (at, near) = if faces.is_empty() {
        // named by edges and vertices: the faces at them
        (watch.watched(parts.iter().flat_map(|&p| made.faces_at(p))).copied().filter(on).collect(), Vec::new())
    } else {
        let at: Vec<usize> = faces.iter().copied().filter(on).collect();
        // facet faces alone: the faces on surfaces sharing a vertex with them
        let near = if at.is_empty() { beside(brep, &faces, watch) } else { Vec::new() };
        (at, near)
    };
    Blame { kind: kind.name().to_string(), place, at: sorted(at), near: sorted(near) }
}

/// The faces on surfaces that share a vertex with one of `faces`.
fn beside(brep: &Brep, faces: &[usize], watch: &Watch) -> Vec<usize> {
    let ends = |f: usize| {
        let uses = brep.faces.get(f).map_or(&[][..], |f| f.loops.as_slice());
        watch.watched(uses.iter().flatten()).filter_map(|&(e, _)| brep.edges.get(e)).flat_map(|e| [e.start, e.end])
    };
    let corners: HashSet<usize> = faces.iter().flat_map(|&f| ends(f)).collect();
    let on = |f: &usize| brep.faces.get(*f).is_some_and(|x| x.on_surface());
    watch.indices(brep.faces.len()).filter(on).filter(|&f| ends(f).any(|v| corners.contains(&v))).collect()
}

impl Made {
    /// The bytes the model and its parts' faces hold.
    fn bytes(&self, watch: &Watch) -> usize {
        let m = &self.model;
        let bounds = |f: &super::Face| {
            let loops = f.bounds.iter().map(|b| if let super::Loop::Edges(es) = &b.lp { vec_bytes(es) } else { 0 });
            vec_bytes(&f.bounds) + watch.watched(loops).sum::<usize>()
        };
        let shells = |b: &super::Body| vec_bytes(&b.shells) + watch.watched(&b.shells).map(|s| vec_bytes(&s.faces)).sum::<usize>();
        vec_bytes(&m.vertices)
            + vec_bytes(&m.edges)
            + vec_bytes(&m.faces)
            + watch.watched(&m.edges).map(|e| e.curve.bytes()).sum::<usize>()
            + watch.watched(&m.faces).map(|f| f.surface.bytes() + bounds(f)).sum::<usize>()
            + watch.watched(&m.bodies).map(shells).sum::<usize>()
            + self.faces_bytes(watch)
    }
}

#[cfg(test)]
#[path = "judge_tests.rs"]
mod tests;
