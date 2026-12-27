//! Whether a patch's vertices tell its surface between them. A fit is held within its tolerance at the vertices alone;
//! where its net is about as fine as they are, each pulls the surface onto itself and the fairing decides the rest, so how
//! near they lie says nothing of the surface between. The net fitted again to the same vertices with almost no fairing
//! does: where they tell the surface it stays where it was, and where they do not it moves.

use super::super::geom::*;
use super::super::mesh::Mesh;
use super::super::nurbs::Nurbs;
use super::super::watch::{Watch, vec_bytes};
use super::{DEGREE, FAIR, Points, Refused, fairing_of, fit_net, region, rows_of};

/// The fairing of the second fit, as a share of the fit's own ([`FAIR`]).
const LESS: f64 = 1.0 / 100.0;

/// A patch that moves between its vertices by more than this many of its tolerances ([`between`]) is unsure there. Of
/// fits of freeform faces whose true surface is known, those farther from it than five tolerances move so with hardly an
/// exception, and few of those within two.
pub const UNSURE: f64 = 2.0;

/// How far `surface`, a patch fitted to the facets `facets` of `mesh`, moves between their vertices, along its normal,
/// when it is fitted to them again on its own net with [`LESS`] of the fairing: the most, at the facets' middles. Infinite
/// where the vertices without the fairing leave the net unsolved. None for a surface that is no patch's (an extrusion,
/// another degree) and for facets no patch is fitted to.
///
/// # Errors
/// `Refused::Stopped` once the watch stopped.
pub fn between(mesh: &Mesh, facets: &[usize], surface: &Nurbs, watch: &Watch) -> Result<Option<f64>, Refused> {
    if surface.degree() != [DEGREE; 2] || surface.extrusion().is_some() {
        return Ok(None);
    }
    let r = match region(mesh, facets, watch) {
        Ok(r) => r,
        Err(Refused::Stopped(e)) => return Err(Refused::Stopped(e)),
        Err(_) => return Ok(None),
    };
    let mut held = watch.charge("a patch fitted again");
    let mut uv = Vec::with_capacity(r.points.len());
    if held.set(vec_bytes(&r.points) + vec_bytes(&r.tris) + r.points.len() * size_of::<[f64; 2]>()) {
        watch.check()?;
    }
    for &q in watch.watched(&r.points) {
        let Some(f) = surface.nearest(q, None) else { return Ok(None) };
        uv.push(f.uv);
    }
    watch.check()?;
    let free = rows_of(&uv, &r.tris, watch)?.map(|n| n < (DEGREE + 1) as f64);
    let (fair, _fair_held) = fairing_of(surface.knots(), free, watch)?;
    let control = match fit_net(surface.knots(), &uv, Points::of(&r.points), &fair, LESS * FAIR, watch) {
        Ok(c) => c,
        Err(Refused::Stopped(e)) => return Err(Refused::Stopped(e)),
        Err(_) => return Ok(Some(f64::INFINITY)),
    };
    let again = Nurbs::new([DEGREE; 2], surface.count(), control, surface.knots().clone(), watch);
    watch.check()?;
    let Some(again) = again else { return Ok(Some(f64::INFINITY)) };
    let mut most = 0.0_f64;
    for t in watch.watched(&r.tris) {
        let c = t.map(|v| uv.get(v as usize).copied().unwrap_or([0.0; 2]));
        let at = [0, 1].map(|k| (c[0][k] + c[1][k] + c[2][k]) / 3.0);
        if let Some(n) = surface.normal_at(at) {
            most = most.max(dot(n, sub(again.point(at), surface.point(at))).abs());
        }
    }
    watch.check()?;
    Ok(Some(most))
}
