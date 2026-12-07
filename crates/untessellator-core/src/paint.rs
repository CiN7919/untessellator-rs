//! A painting: the mesh's facets in face groups, each with its surface (painting.rs paints it).

use super::fit::Fit;
use super::surface::Kind;

/// A face group: its facets and, once typed, its surface.
pub struct Group {
    pub id: usize,
    pub tris: Vec<usize>,
    /// The type it was painted as (None: freeform).
    pub painted: Option<Kind>,
    /// The type it exports as, and its fit.
    pub kind: Option<Kind>,
    pub fit: Option<Fit>,
    /// Largest distance of its vertices from its surface.
    pub max_deviation: f64,
    pub typed_by: &'static str,
    /// The tolerance (model units) its surface holds it within when it has one of its own (a region's, painting.rs), else
    /// None: the mesh's. The deviation verdicts judge it against this.
    pub tol: Option<f64>,
}

#[derive(Default)]
pub struct Painted {
    pub groups: Vec<Group>,
    pub owner: Vec<i64>,
    pub fills: usize,
    pub unpainted: usize,
}

/// A group's name as the report and the viewer show it: its kind, numbered from 1.
pub fn group_name(g: &Group) -> String {
    // the kind's name, capitalised
    let mut name = g.kind.map_or("freeform", Kind::name).chars();
    let t: String = name.next().map(|c| c.to_ascii_uppercase()).into_iter().chain(name).collect();
    format!("{t} {}", g.id + 1)
}

/// How many groups of each type: plane, cylinder, cone, sphere, torus, then untyped.
pub fn type_counts(groups: &[Group]) -> [usize; 6] {
    let mut counts = [0usize; 6];
    for g in groups {
        counts[g.kind.map_or(5, |k| k.rank())] += 1;
    }
    counts
}
