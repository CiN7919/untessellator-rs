//! A patch's net evened: its lines straightened within the surface. The fit asks where the surface lies, not where on
//! it a parameter falls, so whatever turn or stretch the map gave the vertices (uneven facets, a hole) stays in the net
//! though the surface hardly tells it: the points slid along the surface are fitted as well. So the vertices are let
//! slide: a surface fitted under a fairing strong enough to draw its lines straight, each vertex moved to its foot on
//! it, and so on, and then the surface fitted to the vertices where they came to lie as any fit is.

use super::super::geom::*;
use super::super::nurbs::Nurbs;
use super::super::watch::{Watch, vec_bytes};
use super::guides::Line;
use super::{DEGREE, FAIR, Fitted, Points, Refused, domain_of, fairing_of, fit_corrected, fit_net, measure, worst_of};

/// The fairing the vertices slide under, beside the data as [`FAIR`] is: as heavy as the data.
const SLIDING: f64 = 1e4 * FAIR;

/// How many times farther off the farthest point may end, within the tolerance, for a net's lines straight along a way
/// its points do not decide: what the zigzag won is mostly the mesh's own rounding.
const LOOSER: f64 = 3.0;

/// The share by which an evened surface's bend may be greater, the lines being laid otherwise on the same shape. Waves
/// between the points are far more.
const WAVE: f64 = 0.01;

/// The rounds of sliding: a vertex moves a part of its way in each. Half as many leave the net of a bent strip of
/// long leaning facets no more even than it was.
const SLIDES: usize = 10;

/// The fit `f` of the points `x`, asked for within `tol`, with its net evened, where that leaves the farthest point no
/// farther off and the surface waving no more between the points (its [`bend`] no more than [`WAVE`] greater); else `f`
/// as it was. The net's knots are the same, and the parameters' box, which the fairing would draw in. A fit with a
/// curvature break is left alone: its points lie on a knot's level.
///
/// Along a way with fewer rows of facets than the net has control points the points leave a zigzag of the net free: the
/// last fit turns the lines by whatever brings the points nearer by next to nothing. There the last fit is under the
/// heaviest fairing (from [`SLIDING`] down, a tenth each time) that leaves the farthest point within `tol` and
/// [`LOOSER`] times as far off as it was: the fairing holds that way alone, the bend along the other left to the
/// points ([`fit_net`]).
///
/// # Errors
/// `Refused::Stopped` once the watch stopped.
pub(super) fn evened(x: Points, lines: &[Line], f: Fitted, tol: f64, watch: &Watch) -> Result<Fitted, Refused> {
    if lines.iter().any(|l| l.start().is_some()) {
        return Ok(f);
    }
    // the parameters slid and their feet
    let mut held = watch.charge("a patch's net evened");
    if held.set(2 * vec_bytes(&f.uv)) {
        watch.check()?;
    }
    let uv = match slid(x, lines, &f, watch) {
        Ok(uv) => uv,
        Err(Refused::Stopped(e)) => return Err(Refused::Stopped(e)),
        Err(_) => {
            watch.check()?;
            return Ok(f);
        }
    };
    let free = f.rows.iter().any(|&r| r < (DEGREE + 1) as f64);
    let loose = f.worst.max(tol.min(LOOSER * f.worst));
    let bent = (1.0 + WAVE) * bend(&f.surface, watch);
    let mut fairing = if free { SLIDING } else { FAIR };
    loop {
        // (the last: as any fit is)
        let last = fairing < 2.0 * FAIR;
        let (fairs, most) = if last { (FAIR, f.worst) } else { (fairing, loose) };
        match fit_corrected(&f.knots, x, f.rows, &uv, lines, 0.0, fairs, watch) {
            Ok((surface, d, uv, levels)) => {
                let (worst, at) = worst_of(&d, watch);
                let better = worst <= most && bend(&surface, watch) <= bent;
                watch.check()?;
                if better {
                    return Ok(Fitted { surface, d, uv, worst, at, levels, knots: f.knots, rows: f.rows });
                }
            }
            Err(Refused::Stopped(e)) => return Err(Refused::Stopped(e)),
            Err(_) => watch.check()?,
        }
        if last {
            return Ok(f);
        }
        fairing /= 10.0;
    }
}

/// The parameters of the points `x`, from the fit `f`'s, slid ([`SLIDES`] rounds) under the strong fairing: both ways,
/// also along one with as few rows of facets as the net has control points, which a fit's corrections leave alone
/// ([`measure`]): there the fairing, not the fit's error, says where they go.
fn slid(x: Points, lines: &[Line], f: &Fitted, watch: &Watch) -> Result<Vec<[f64; 2]>, Refused> {
    let count = [f.knots[0].len() - DEGREE - 1, f.knots[1].len() - DEGREE - 1];
    let free = f.rows.map(|r| r < (DEGREE + 1) as f64);
    // (the box with its margins: the same share of the width each way, so a box is laid on another by them)
    let (lo, hi) = domain_of(&f.uv, watch)?;
    let mut uv = f.uv.clone();
    let mut tail = x.tail.to_vec();
    let (fair, _fair_held) = fairing_of(&f.knots, free, watch)?;
    for _ in 0..SLIDES {
        let control = fit_net(&f.knots, &uv, Points { own: x.own, tail: &tail }, &fair, SLIDING, watch)?;
        let s = Nurbs::new([DEGREE; 2], count, control, f.knots.clone(), watch).ok_or(Refused::Unsolved)?;
        (_, uv, _, tail) = measure(&s, x, &uv, [false; 2], lines, watch)?;
        let (l, h) = domain_of(&uv, watch)?;
        for p in watch.watched(uv.iter_mut()) {
            for k in 0..2 {
                p[k] = lo[k] + (p[k] - l[k]) * (hi[k] - lo[k]) / (h[k] - l[k]);
            }
        }
        watch.check()?;
    }
    Ok(uv)
}

/// How far the surface `s` is from flat in its parameters: the thin plate's energy (|Suu|^2 + 2 |Suv|^2 + |Svv|^2, each
/// derivative taken as over a domain one wide each way, so that the domain's own size does not count), summed over
/// each span's middle and the middles of its quarters. Nothing for a surface whose points are placed evenly over
/// its domain (a plane laid without stretch, its lines of one parameter straight and evenly apart); the more the
/// lines crowd, spread and turn, the more. Infinite once stopped.
pub(super) fn bend(s: &Nurbs, watch: &Watch) -> f64 {
    let breaks = [s.breaks(0, watch), s.breaks(1, watch)];
    let dom = s.domain();
    let wide = [dom[0][1] - dom[0][0], dom[1][1] - dom[1][0]];
    let spans = [breaks[0].len().saturating_sub(1), breaks[1].len().saturating_sub(1)];
    let mut sum = 0.0;
    for q in watch.indices(spans[0] * spans[1]) {
        let (i, j) = (q / spans[1], q % spans[1]);
        let (Some(u), Some(v)) = (breaks[0].get(i..i + 2), breaks[1].get(j..j + 2)) else { continue };
        let share = (u[1] - u[0]) * (v[1] - v[0]) / (wide[0] * wide[1]);
        for (a, b) in [(0.5, 0.5), (0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
            let d = s.derivs([u[0] + a * (u[1] - u[0]), v[0] + b * (v[1] - v[0])]);
            let (uu, uv, vv) = (scale(d.duu, wide[0] * wide[0]), scale(d.duv, wide[0] * wide[1]), scale(d.dvv, wide[1] * wide[1]));
            sum += 0.2 * share * (dot(uu, uu) + 2.0 * dot(uv, uv) + dot(vv, vv));
        }
    }
    if watch.stopped() || !sum.is_finite() { f64::INFINITY } else { sum }
}
