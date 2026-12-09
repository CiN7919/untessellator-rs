//! Facets read by their likeness: how alike two facets side by side are in size and shape ([`similarity`]), the
//! planes among a region's facets ([`planes`]), and the facets no plane holds painted into fills of alike facets
//! ([`pocket`]). Each works on a region: the facets it is given, on its mesh. Whether a mesh was remeshed (its facets
//! made alike all over, so their likeness tells no surface from another) is read by [`remeshed`].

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

/// The smallest angle (degrees) a facet's corners all reach for it to count as near equilateral ([`remeshed`]).
pub const REMESHED_ANGLE: f64 = 30.0;
/// The share of the facets near equilateral that makes a mesh remeshed ([`remeshed`]).
pub const REMESHED_SHARE: f64 = 0.85;

/// Whether `mesh` was remeshed: REMESHED_SHARE of its facets (degenerate ones aside) or more near equilateral, every
/// corner REMESHED_ANGLE degrees or more. A remesher makes its triangles near equilateral and near one size over every
/// surface, flat or curved, so alike facets tell nothing of where a surface ends; a tessellation from the surfaces
/// spans a flat face with long thin triangles and slices a curve into strips along it, few of them near equilateral.
/// False for a mesh of no facets, or once the watch says to stop.
pub fn remeshed(mesh: &super::mesh::Mesh, watch: &super::watch::Watch) -> bool {
    let cos_most = REMESHED_ANGLE.to_radians().cos();
    let (mut fat, mut all) = (0usize, 0usize);
    for t in watch.indices(mesh.count) {
        if mesh.degenerate[t] {
            continue;
        }
        all += 1;
        // every corner's angle REMESHED_ANGLE or more: its cosine (of the sides from it) at most cos_most
        let c = [mesh.corner(t, 0), mesh.corner(t, 1), mesh.corner(t, 2)];
        let wide = (0..3).all(|k| {
            let (a, b, o) = (c[(k + 1) % 3], c[(k + 2) % 3], c[k]);
            let (u, w) = (super::geom::sub(a, o), super::geom::sub(b, o));
            let (lu, lw) = (super::geom::norm(u), super::geom::norm(w));
            lu > 0.0 && lw > 0.0 && super::geom::dot(u, w) / (lu * lw) <= cos_most
        });
        if wide {
            fat += 1;
        }
    }
    !watch.stopped() && all > 0 && fat as f64 >= REMESHED_SHARE * all as f64
}

#[cfg(test)]
mod tests {
    use super::super::mesh::Mesh;
    use super::super::watch::Watch;
    use super::remeshed;

    // a grid of n x n squares, each halved: right triangles (45 degrees their smallest corners), or, sheared to
    // equilateral ones (rows offset by half a square, height sqrt(3)/2), near equilateral
    fn grid(n: usize, equilateral: bool) -> Mesh {
        let h = if equilateral { 3f64.sqrt() / 2.0 } else { 1.0 };
        let p = |i: usize, j: usize| -> [f64; 3] { [i as f64 + if equilateral { 0.5 * j as f64 } else { 0.0 }, j as f64 * h, 0.0] };
        let mut v = Vec::new();
        for i in 0..n {
            for j in 0..n {
                for c in [p(i, j), p(i + 1, j), p(i, j + 1), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1)] {
                    v.extend_from_slice(&c);
                }
            }
        }
        Mesh::new(v).unwrap()
    }

    #[test]
    fn near_equilateral_facets_are_a_remeshed_mesh() {
        assert!(remeshed(&grid(4, true), &Watch::none()));
        assert!(remeshed(&grid(4, false), &Watch::none()));
    }

    #[test]
    fn long_thin_facets_are_no_remeshed_mesh() {
        // a fan of thin triangles, as a tessellation spans a flat disc with
        let mut v = Vec::new();
        for k in 0..24 {
            let a = |k: usize| (k as f64) * std::f64::consts::TAU / 24.0;
            v.extend_from_slice(&[0.0, 0.0, 0.0, a(k).cos(), a(k).sin(), 0.0, a(k + 1).cos(), a(k + 1).sin(), 0.0]);
        }
        assert!(!remeshed(&Mesh::new(v).unwrap(), &Watch::none()));
    }
}

#[cfg(test)]
mod examples;
