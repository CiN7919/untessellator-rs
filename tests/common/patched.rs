//! Solids with freeform faces, made here: a box over [0, SIDE] x [0, SIDE] whose top is the surface z = top(x, y)
//! and whose sides and bottom are planes, painted by hand: the sides and bottom on their planes, the top as one patch
//! or more (patch.rs), or partly left unpainted.

use untessellator::geom::*;
use untessellator::mesh::Mesh;
use untessellator::painting::{self, Painted, Patched, Region};
use untessellator::patch;
use untessellator::surface::Surface;
use untessellator::watch::Watch;

/// The box's width and depth.
pub const SIDE: f64 = 10.0;

/// The face of the box a facet lies on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Top,
    /// x = 0, x = SIDE, y = 0, y = SIDE.
    X0,
    X1,
    Y0,
    Y1,
    Bottom,
}

/// The box's mesh, each facet's side, and each facet's centroid.
pub struct Boxed {
    pub mesh: Mesh,
    pub side: Vec<Side>,
    pub centroid: Vec<V3>,
}

impl Boxed {
    /// The facets on `side` whose centroid `keep` takes.
    pub fn facets(&self, side: Side, keep: impl Fn(V3) -> bool) -> Vec<usize> {
        (0..self.mesh.count).filter(|&t| self.side[t] == side && keep(self.centroid[t])).collect()
    }
}

/// The box with the top `top`, n x n cells of two facets on the top and the bottom, n quads (two facets each, from
/// the bottom up to the top's border) along each side; every facet facing out.
pub fn waved(top: &dyn Fn(f64, f64) -> f64, n: usize) -> Boxed {
    let (soup, faces) = untessellator_shapes::topped_box(SIDE, n, top);
    let side = faces
        .iter()
        .map(|out| match out {
            [_, _, z] if *z > 0.0 => Side::Top,
            [_, _, z] if *z < 0.0 => Side::Bottom,
            [x, _, _] if *x < 0.0 => Side::X0,
            [x, _, _] if *x > 0.0 => Side::X1,
            [_, y, _] if *y < 0.0 => Side::Y0,
            _ => Side::Y1,
        })
        .collect();
    let mesh = Mesh::new(soup.0).expect("a mesh");
    let centroid = (0..mesh.count).map(|t| mesh.centroids[t]).collect();
    Boxed { mesh, side, centroid }
}

/// How a group of facets is painted.
pub enum Paint {
    /// On its plane, a region's.
    Plane,
    /// As a patch fitted to it at the mesh's tolerance.
    Patch,
    /// As a linear extrusion fitted to it at the mesh's tolerance.
    Extrusion,
}

/// The plane of a side of the box, its normal out of it.
pub fn plane(side: Side) -> Surface {
    let (origin, normal) = match side {
        Side::Top => ([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        Side::X0 => ([0.0; 3], [-1.0, 0.0, 0.0]),
        Side::X1 => ([SIDE, 0.0, 0.0], [1.0, 0.0, 0.0]),
        Side::Y0 => ([0.0; 3], [0.0, -1.0, 0.0]),
        Side::Y1 => ([0.0, SIDE, 0.0], [0.0, 1.0, 0.0]),
        Side::Bottom => ([0.0; 3], [0.0, 0.0, -1.0]),
    };
    Surface::Plane { origin, normal }
}

/// The painting of `mesh` with these groups: each its facets, how it is painted and its plane (for a plane's),
/// and the patches fitted, in the groups' order. A facet in no group is left unpainted.
pub fn painted(mesh: &Mesh, groups: &[(Vec<usize>, Paint, Surface)]) -> (Painted, Vec<patch::Patch>) {
    let w = Watch::none();
    let tol = mesh.exact();
    let mut regions = Vec::new();
    let mut given = Vec::new();
    let mut fitted = Vec::new();
    for (facets, paint, surface) in groups {
        match paint {
            Paint::Plane => regions.push(Region { surface: *surface, support: facets.clone(), tol, kept: false, cloud: facets.clone() }),
            Paint::Patch | Paint::Extrusion => {
                let fit = if matches!(paint, Paint::Patch) { patch::fit } else { patch::fit_extruded };
                let p = fit(mesh, facets, tol, &w).unwrap_or_else(|e| panic!("a patch: {}", e.why()));
                given.push(Patched { surface: p.surface.clone(), facets: facets.clone(), tol });
                fitted.push(p);
            }
        }
    }
    (painting::painted_with(mesh, &regions, &given, &w).expect("painted"), fitted)
}

/// The box's sides and bottom on their planes, and its top's facets in the groups `top` (each a patch or a plane,
/// with the plane), the rest of the top unpainted.
pub fn with_top(b: &Boxed, top: Vec<(Vec<usize>, Paint, Surface)>) -> (Painted, Vec<patch::Patch>) {
    let mut groups: Vec<(Vec<usize>, Paint, Surface)> =
        [Side::X0, Side::X1, Side::Y0, Side::Y1, Side::Bottom].into_iter().map(|s| (b.facets(s, |_| true), Paint::Plane, plane(s))).collect();
    groups.extend(top);
    painted(&b.mesh, &groups)
}

/// The box's sides and bottom on their planes and its whole top one patch, fitted with `guides` at the mesh's
/// tolerance (patch::fit_guided): the painting and the fit.
pub fn with_guided_top(b: &Boxed, guides: &[patch::Guide]) -> (Painted, patch::Guided) {
    let w = Watch::none();
    let tol = b.mesh.exact();
    let regions: Vec<Region> = [Side::X0, Side::X1, Side::Y0, Side::Y1, Side::Bottom]
        .into_iter()
        .map(|s| Region { surface: plane(s), support: b.facets(s, |_| true), tol, kept: false, cloud: b.facets(s, |_| true) })
        .collect();
    let facets = b.facets(Side::Top, |_| true);
    let g = patch::fit_guided(&b.mesh, &facets, tol, guides, &w).unwrap_or_else(|e| panic!("a guided patch: {}", e.why()));
    let given = [Patched { surface: g.patch.surface.clone(), facets, tol }];
    (painting::painted_with(&b.mesh, &regions, &given, &w).expect("painted"), g)
}

/// The waved top of the first solid.
pub use untessellator_shapes::wave;

/// A top flat for x <= SIDE / 2, rising from it for x past it, tangent to the flat half along x = SIDE / 2.
pub fn rising(x: f64, y: f64) -> f64 {
    let d = (x - 0.5 * SIDE).max(0.0);
    5.0 + 0.06 * d * d * (1.0 + 0.3 * (0.5 * y).sin())
}

/// The first solid: the waved top, one patch, on a grid of `n` x `n` cells.
pub fn waved_box(n: usize) -> (Boxed, Painted, Vec<patch::Patch>) {
    let b = waved(&wave, n);
    let (painted, fitted) = with_top(&b, vec![(b.facets(Side::Top, |_| true), Paint::Patch, plane(Side::Top))]);
    (b, painted, fitted)
}
