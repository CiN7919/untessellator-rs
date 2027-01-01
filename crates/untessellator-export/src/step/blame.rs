//! The faces on surfaces a solid gives up, in words.

use untessellator_core::brep::{Checked, Demotion, Reason};

/// The faces left as facets, or as an edge, by why (`brep::Reason`), for the solid's line: " (3 faces as facets: their
/// neighbours' surfaces miss their corners or edges; 1 faces as facets: the checks find faces-cross at them; 1 given up by
/// the check, 0.12% of the area)"; empty for none. `check`: what the B-rep check did, where it ran (what it gave up, kept
/// or gone back on). The command line's and the web page's words.
pub fn as_facets(demotions: &[Demotion], check: Option<Checked>) -> String {
    let mut by: Vec<(&Reason, usize)> = Vec::new();
    for d in demotions {
        match by.iter_mut().find(|(r, _)| *r == &d.reason) {
            Some((_, n)) => *n += 1,
            None => by.push((&d.reason, 1)),
        }
    }
    let now = |r: &Reason| if *r == Reason::Narrow { "edges" } else { "facets" };
    let mut parts: Vec<String> = by.iter().map(|(r, n)| format!("{n} faces as {}: {}", now(r), r.says())).collect();
    let by_check: usize = by.iter().filter(|(r, _)| **r != Reason::Missed).map(|(_, n)| n).sum();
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
