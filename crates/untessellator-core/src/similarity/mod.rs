//! Facets read by their likeness: how alike two facets side by side are in size and shape ([`similarity`]), the
//! planes among a region's facets ([`planes`]), and the facets no plane holds painted into fills of alike facets
//! ([`pocket`]). Each works on a region: the facets it is given, on its mesh.

pub mod planes;
pub mod pocket;
#[allow(clippy::module_inception)] // reason: the module's own score, named as the folder is (similarity::similarity)
pub mod similarity;

/// What the three read by (the viewer's Similar game's defaults).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Two facets bending apart by this much or more (degrees) are walled: no fill or plane crosses between them.
    pub wall: f64,
    /// A facet is on a plane while its normal turns from the plane's by less than this (degrees).
    pub plane_angle: f64,
    /// How far a corner may lie off a plane (mm); None: the mesh's tolerance x SHORT_REACH.
    pub reach: Option<f64>,
    /// The fewest facets a plane needs, unless it stands apart (planes::stands_apart).
    pub plane_min: usize,
    /// A smaller plane stands apart when no facet beside it is this alike or more (or when walled all round).
    pub apart: f64,
    /// A small plane's corners may differ from a whole polygon's by this much (degrees): k facets k + 2 corners, each
    /// of 180 x k / (k + 2) degrees.
    pub polygon_angle: f64,
    /// A fill takes no facet less alike than this.
    pub stop: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { wall: 30.0, plane_angle: 1.0, reach: None, plane_min: 10, apart: 0.05, polygon_angle: 5.0, stop: 0.7 }
    }
}

impl Settings {
    /// How far a corner may lie off a plane on `mesh` (mm).
    pub fn reach(&self, mesh: &super::mesh::Mesh) -> f64 {
        self.reach.filter(|r| r.is_finite() && *r > 0.0).unwrap_or(super::painting::SHORT_REACH * mesh.exact())
    }
}

#[cfg(test)]
mod examples;
