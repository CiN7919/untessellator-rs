//! Guides: lines a person draws on a patch's facets, each to be an iso-parameter line of its surface. A U guide runs
//! along u (one v all along it), a V guide along v (one u). The fit's map is parametric (each vertex's parameters
//! fixed before the net is fitted), so its net is only as small as the map's axes suit the surface; guides let a
//! person lay the axes and the knot lines along the surface's own features.
//!
//! With guides the natural map (the mean-value map, `natural`) is changed in four ways:
//! 1. turned so the guides' chords lie along their axes (the length-weighted circular mean of their misalignments,
//!    angles doubled, as a chord has no sign), not so the polygon's longest side lies along u;
//! 2. the outer border laid again so each guide crossing from border to border has its ends at one level: a U guide's
//!    ends at angles with θp + θq ≡ π (mod 2π) on the unit circle (the same v), a V guide's with θp + θq ≡ 0 (the same
//!    u), both ends moved by the same δ (half the wrapped residual), every other border vertex by δ interpolated
//!    along the border between the ends either side of it: the ends become corners of the convex polygon;
//! 3. in the mean-value system of the coordinate a guide holds, its vertices one unknown (their rows summed, so the
//!    level is the weighted mean of their neighbours outside it), or known where the guide reaches the border; the
//!    other coordinate solved as before. The two coordinates are now two systems, each of its own unknowns;
//! 4. through the fit each guide is held as a line ([`Line`], [`held_on`]): after each fit its level is the mean of its
//!    vertices' feet along the parameter it holds, and each of its vertices is measured from (and its parameter
//!    corrected to) its foot on the iso-parameter line at that level, not its free foot. The guides hold their
//!    vertices' parameters on their lines, so the others settle about them more slowly than in a fit without guides:
//!    the corrections run on while the worst distance falls, up to GUIDED_CORRECTIONS rounds (patch.rs). The spans
//!    are halved at their middles, as without guides (cutting them at the guides' levels pinned knot lines where the
//!    fit's own halvings would not put them, and the nets came out finer).
//!
//! A guide may be marked a curvature break ([`Guide::jump`]): the surface's curvature may jump across it, as where a
//! flat runs tangent into a fillet. Its level is then the map's (step 3: one value for all its vertices) and a knot of
//! multiplicity two from the first fit on: a cubic is only C1 there, its curvature free to jump, and the spans either
//! side need not be fine to follow the jump.
//!
//! Positive weights and convex combinations keep the maximum principle, but no theorem keeps the map from folding
//! once vertices are tied: each map is checked, and a guide that cannot be honoured is dropped, with its reason
//! ([`Use`]), never followed into a bad fit. So is one no surface under the net's cap follows within the tolerance
//! (the fit refused as loose with it): the last such first, the fit made again without it.
//!
//! A guide along the outer border is a wall ([`Run::wall`]): the border is then laid by the walls instead of steps 1 and
//! 2, each wall a straight side of the domain along its axis (patch/walls.rs), and a wall is held through the fit as
//! any guide is.
//!
//! What the map lays by itself (the border's corners it finds, their polygon, and with no guide used the turn by its
//! longest side) can be left out ([`fit_drawn`]): the border then lies on the circle by its length, but for what the
//! guides lay.
//!
//! A guide need not run along the mesh's edges: drawn as a curve over the facets ([`Guide::on`]), the region is cut
//! along it for the map (patch/cut.rs), and the points it is cut at are held on its line as a guide's vertices are, but
//! along the surface only: they lie off it by the facets' sag ([`Points`]).
//!
//! What guides cost: a guide turns the map's axes, and a region whose sides lay along the natural axes then sits skew
//! in the domain's box (the parameters' box: the net's), the box's corners holding no vertex and the fairing deciding
//! the surface there; the net then comes out finer, not coarser. Guides pay where the region fills its box either way
//! (a smooth border, as a disc's) and the natural axes lie skew to the way the surface bends, and breaks where the
//! curvature jumps.

use super::super::geom::*;
use super::super::hashing::HashMap;
use super::super::mesh::Mesh;
use super::super::nurbs::Nurbs;
use super::super::painting::BEND_MAX;
use super::super::watch::{Watch, map_bytes, vec_bytes};
use super::cut::{Crossing, cut};
use super::{
    Fitted, MAX_UNKNOWNS, NONE, Natural, Patch, Points, Refused, Region, Rows, SOLVER_STEPS, Shape, bicgstab, cap, even, finished, fit, halved, key,
    natural, region, region_held, seen, shape, stopped, tightened, turned, walls, worst_of,
};
use std::f64::consts::{PI, TAU};

/// The least share of its natural gap (along the border, as an angle) a gap between two guides' ends on the border
/// keeps once they are moved to their levels: closer, the border between them is crowded into a sliver of the
/// polygon and its vertices' map all but folds; such a guide is not used (`Use::Unordered`).
pub(super) const GAP_FLOOR: f64 = 0.25;

/// A facet folds where its signed area in the map, against the majority's turn, is no more than this share of its
/// longest side (in the map) squared: rounding in numbers near 1 is about 1e-16, so a facet flatter than this is
/// turned over, or collapsed onto a line, as far as the fit can tell.
const FLAT: f64 = 1e-12;

/// Newton's steps along an iso-parameter line for a guide vertex's foot, and the halvings of each: a line's search
/// starts at the vertex's own parameter, a step or two from its foot.
const LINE_STEPS: usize = 24;
const LINE_HALVINGS: usize = 30;

/// Which way a guide runs: a U guide along u (it holds v), a V guide along v (it holds u).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    U,
    V,
}

impl Way {
    /// The parameter a guide of this way holds: 1 (v) for a U guide, 0 (u) for a V guide.
    pub(super) fn held(self) -> usize {
        match self {
            Way::U => 1,
            Way::V => 0,
        }
    }

    fn slot(self) -> usize {
        1 - self.held()
    }
}

/// A guide: a chain of mesh vertices (their positions, in order along the line) that is to be an iso-parameter line;
/// `jump`: a curvature break, the surface's curvature free to jump across it (its level a double knot). `on`: empty, or
/// for a guide drawn as a curve over the facets where it crosses their edges, a crossing for each of `points` (which are
/// then the curve's own places there, not the mesh's vertices), any two in a row on one facet.
#[derive(Clone, Debug, PartialEq)]
pub struct Guide {
    pub way: Way,
    pub points: Vec<V3>,
    pub jump: bool,
    pub on: Vec<Crossing>,
}

/// What became of a guide given: used, or why not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Use {
    Used,
    /// It runs along no edge of the patch.
    Outside,
    /// It runs along a hole's border (a wall is a stretch of the outer border).
    Hole,
    /// It is a wall marked a curvature break: the patch ends there.
    Edge,
    /// It is a wall going round a corner of the border, where no smooth line of the surface goes.
    Corner,
    /// It is a third wall of its way, or out of turn round the border: beside a wall of its own way, or on the side of
    /// one of the other.
    Sides,
    /// It meets an earlier guide of its own way at a vertex (two lines of one parameter never meet).
    SameWay,
    /// It meets an earlier guide of the other way at more than one vertex (two such lines cross once).
    Overlaps,
    /// Its ends on the border cannot both be laid at one level without crowding past another guide's ends.
    Unordered,
    /// With it the map folds: a facet turned over or collapsed.
    Folds,
    /// With it the map's system did not converge.
    Unsolved,
    /// With it no surface under the net's cap holds the vertices within the tolerance, though one does without it.
    Loose,
    /// A linear extrusion's only: a U guide on no section square to the sweep, with the lines before it, within the
    /// tolerance.
    Section,
    /// A linear extrusion's only: it does not run straight along the direction (its own best, or one with the
    /// lines before it) within the tolerance.
    Bent,
}

impl Use {
    /// The sentence the page says.
    pub fn why(&self) -> String {
        String::from(match self {
            Use::Used => "used",
            Use::Outside => "it runs along no edge of the patch",
            Use::Hole => "it runs along a hole's border: a wall is a stretch of the patch's outer border",
            Use::Edge => "it is a wall marked a curvature break, and the patch ends at its walls: mark it smooth",
            Use::Corner => "it is a wall that goes round a corner of the border: a wall is one side, from corner to corner at most",
            Use::Sides => {
                "the patch has two sides along U and two along V, in turn round its border: this wall is a third of its way, or out of turn (beside a wall of its own way, or on the side of one of the other)"
            }
            Use::SameWay => "it meets an earlier curve of its own way, and two curves of one way never meet",
            Use::Overlaps => "it meets an earlier curve of the other way more than once, and two such curves cross once",
            Use::Unordered => "its ends on the border cannot be put at one level without crowding past another curve's ends or a corner",
            Use::Folds => "with it the parameters fold: a curve that turns back on itself, or curves too close together",
            Use::Unsolved => "with it the parameters could not be solved",
            Use::Loose => "no surface within the tolerance follows it: the patch is fitted without it",
            Use::Section => "it lies on no section square to the sweep, with the lines before it, within the tolerance: a slanted end is none",
            Use::Bent => {
                "it does not run straight along one direction with the lines before it, within the tolerance, or it runs along the bend and not across it"
            }
        })
    }
}

/// A patch fitted with guides: the patch, what became of each guide (in the order given), and each guide's level on
/// the surface (its v for a U guide, its u for a V guide; none for one not used).
#[derive(Clone, Debug, PartialEq)]
pub struct Guided {
    pub patch: Patch,
    pub uses: Vec<Use>,
    pub levels: Vec<Option<f64>>,
}

/// One surface fitted to the facets `facets` of `mesh` as [`fit`] fits it, with `guides` iso-parameter lines of it
/// (see the module). No guides, or none used: exactly what [`fit`] gives.
///
/// With a wall among them the border is laid on its convex curve and, about the walls, half way to its own shape and in
/// it ([`SHAPES`]): a border that turns into the face (a round notch in a side) is squeezed flat on a convex curve, and
/// the net beside it twists. The fit that follows the most guides is kept; of those the smallest net; of equal nets
/// another than the convex curve's only for a surface flatter in its parameters by more than [`FLATTER`]. The map of the
/// face as it is seen (patch/seen.rs) is tried last.
///
/// # Errors
/// What [`Refused`] says, with `Refused::Stopped` once the watch stopped. A guide that cannot be honoured is no error:
/// it is left out, and `uses` says why.
pub fn fit_guided(mesh: &Mesh, facets: &[usize], tol: f64, guides: &[Guide], watch: &Watch) -> Result<Guided, Refused> {
    if guides.is_empty() {
        return Ok(Guided { patch: fit(mesh, facets, tol, watch)?, uses: Vec::new(), levels: Vec::new() });
    }
    laid_best(mesh, facets, tol, false, guides, watch)?.closed(true, watch)
}

/// [`fit_guided`]'s fit before it is finished: the best of the ways its border is laid. With `near`, where no net holds
/// the vertices, each way's finest net ([`nearest`]): of those that follow the most guides the one whose farthest vertex
/// lies nearest, another than the convex curve's only where nearer by more than [`FLATTER`].
fn laid_best(mesh: &Mesh, facets: &[usize], tol: f64, near: bool, guides: &[Guide], watch: &Watch) -> Result<Loose, Refused> {
    let laid = |guides: &[Guide], layout: Layout, beat: Option<usize>| {
        guided_loose(mesh, facets, tol, near, guides, layout, SOLVER_STEPS, MAX_UNKNOWNS, beat, watch)
    };
    let mut held = watch.charge("a patch's fits compared");
    let mut best = laid(guides, Layout::Found, None);
    watch.check()?;
    // a wall out of turn stays so: a side runs on to the border's corners on the convex curve alone, and about the walls
    // two on sides beside each other would pass for sides across
    let turned = |k: usize| best.as_ref().is_ok_and(|b| b.uses.get(k) == Some(&Use::Sides));
    let walled: Vec<usize> = watch.indices(guides.len()).filter(|&k| !turned(k)).collect();
    watch.check()?;
    for layout in SHAPES {
        held.set(best.as_ref().map_or(0, Loose::bytes));
        let most = best.as_ref().map_or(0, Loose::follows);
        // the face as it is seen lays no guide, so it says nothing of whether one can be: it is given those the best fit
        // follows, all where no other layout holds the vertices
        let given: Vec<usize> = match &best {
            Ok(b) if layout == Layout::Seen => watch.indices(guides.len()).filter(|&k| b.uses.get(k) == Some(&Use::Used)).collect(),
            _ => walled.clone(),
        };
        watch.check()?;
        if given.is_empty() {
            continue;
        }
        let some: Vec<Guide> = watch.watched(&given).filter_map(|&k| guides.get(k).cloned()).collect();
        // the net to beat, where the best follows any guide (else any that follows one is better)
        let beat = best.as_ref().ok().filter(|_| most > 0).map_or(usize::MAX, Loose::net);
        // (a draft's net is the finest reached: none to beat)
        let fitted = laid(&some, layout, (!near).then_some(beat));
        watch.check()?;
        let Ok(mut fit) = fitted else { continue };
        // its guides numbered as given, the others as the best fit has them
        let mut uses = match &best {
            Ok(b) if layout == Layout::Seen => b.uses.clone(),
            _ => vec![Use::Sides; guides.len()],
        };
        for (&k, u) in watch.watched(given.iter().zip(&fit.uses)) {
            uses[k] = u.clone();
        }
        fit.uses = uses;
        for k in watch.watched(fit.ids.iter_mut()) {
            *k = given[*k];
        }
        watch.check()?;
        let better = match &best {
            _ if !fit.followed() => false,
            Err(_) => true,
            Ok(_) if fit.follows() != most => fit.follows() > most,
            Ok(b) if near => fit.f.worst < (1.0 - FLATTER) * b.f.worst,
            Ok(b) if fit.net() != b.net() => fit.net() < b.net(),
            Ok(_) if layout == Layout::Seen => false,
            Ok(b) => fit.bend(watch) < (1.0 - FLATTER) * b.bend(watch),
        };
        watch.check()?;
        if better {
            best = Ok(fit);
        }
    }
    best
}

/// What [`fit_guided`] lays beside the border's convex curve: with walls, the border half way from a rectangle to its
/// own shape and in it ([`Layout::Shaped`]); and the face as it is seen, kept for more guides or a smaller net alone.
const SHAPES: [Layout; 3] = [Layout::Shaped(2), Layout::Shaped(4), Layout::Seen];

/// The share by which a surface laid in one of [`SHAPES`] must be flatter in its parameters to be kept for another of as
/// many guides and as small a net.
const FLATTER: f64 = 1e-3;

/// As [`fit_guided`], but where that is refused as loose (no net under the cap holds every vertex within `tol`) the
/// answer is the nearest fit: every guide the map can lay followed, on the finest net reached, made as tight as that
/// net holds the vertices, the border laid as [`fit_guided`] lays it, whichever way follows the most guides and then lies
/// nearest. Its `worst` is then past `tol`, which is how a caller tells: a draft to mend (more guides,
/// seams, a larger tolerance), not a face within its tolerance.
///
/// # Errors
/// As [`fit_guided`], but for `Refused::Loose`.
pub fn fit_guided_near(mesh: &Mesh, facets: &[usize], tol: f64, guides: &[Guide], watch: &Watch) -> Result<Guided, Refused> {
    match fit_guided(mesh, facets, tol, guides, watch) {
        Err(Refused::Loose { .. }) => laid_best(mesh, facets, tol, true, guides, watch)?.closed(true, watch),
        fitted => fitted,
    }
}

/// As [`fit_drawn`], with the nearest fit where that is refused as loose (see [`fit_guided_near`]).
///
/// # Errors
/// As [`fit_drawn`], but for `Refused::Loose`.
pub fn fit_drawn_near(mesh: &Mesh, facets: &[usize], tol: f64, guides: &[Guide], watch: &Watch) -> Result<Guided, Refused> {
    match fit_drawn(mesh, facets, tol, guides, watch) {
        Err(Refused::Loose { .. }) => nearest(mesh, facets, tol, guides, Layout::Drawn, watch),
        fitted => fitted,
    }
}

/// The nearest fit of `facets` with `guides` laid by `layout`: no guide is let go for being loose, and the finest net
/// reached is the answer.
pub(super) fn nearest(mesh: &Mesh, facets: &[usize], tol: f64, guides: &[Guide], layout: Layout, watch: &Watch) -> Result<Guided, Refused> {
    guided_loose(mesh, facets, tol, true, guides, layout, SOLVER_STEPS, MAX_UNKNOWNS, None, watch)?.closed(true, watch)
}

/// As [`fit_guided`], but laid by the guides alone: no corners of the border found, no side of them laid along u. The
/// border lies on the unit circle by its length, but for the walls among the guides (their sides straight along their
/// axes) and the guides crossing from border to border (their ends at one level); the map is turned by the walls, else
/// by the guides' chords. No guides, or none used: the plain map, the circle by length, its first border vertex at u's
/// end, not turned.
///
/// # Errors
/// As [`fit_guided`].
pub fn fit_drawn(mesh: &Mesh, facets: &[usize], tol: f64, guides: &[Guide], watch: &Watch) -> Result<Guided, Refused> {
    guided_stepped(mesh, facets, tol, guides, Layout::Drawn, true, SOLVER_STEPS, MAX_UNKNOWNS, watch)
}

/// How the border is laid: with its corners found and a wall's side run on to them ([`fit_guided`]); by the guides
/// alone, the rest on arcs ([`fit_drawn`]); or between a rectangle and the border's own shape about the walls
/// (`fit_found`, patch/found.rs, and [`fit_guided`]; patch/walls.rs, `square`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Layout {
    Found,
    Drawn,
    /// Between a rectangle (0) and the border's own shape about the walls (4), in quarters.
    Shaped(u8),
    /// The border in its own shape about the walls, and that is all the walls do: none is held on a line of one
    /// parameter through the fit. The walls straight along their sides as `Shaped(4)` lays them, or with `bent` in
    /// their own shape too (patch/walls.rs, `Squared::bent`), each wall's direction along its side. A wall that is
    /// not straight (a side that runs on round a blend) still says which way the face lies, and a flat face laid with
    /// its walls bent is its own plane in its parameters, the lines of one parameter straight along its sides.
    Own {
        bent: bool,
    },
    /// No border laid: the map is the face as it is seen (patch/seen.rs), turned so the guides lie the way they run, and
    /// the guides are lines of one parameter by the fit alone.
    Seen,
}

/// A guide on the region: its way, its vertices (the region's, in order), whether it is a wall (its edges the outer
/// border's, not inner ones) and its place among the guides given.
pub(super) struct Run {
    pub(super) way: Way,
    pub(super) verts: Vec<u32>,
    pub(super) wall: bool,
    pub(super) guide: usize,
}

/// A guide as the fit holds it: the parameter it holds (0 u, 1 v), its vertices, and for a curvature break its level
/// (fixed: a double knot from the first fit on).
pub(super) struct Line {
    held: usize,
    verts: Vec<u32>,
    knot: Option<f64>,
}

impl Line {
    /// The double knot a break starts the fit with: (the parameter it holds, its level).
    pub(super) fn start(&self) -> Option<(usize, f64)> {
        self.knot.map(|k| (self.held, k))
    }
}

/// A fit within its tolerance, not finished yet (`guided_loose`): its region, the fit as the halvings left it, the
/// guides held through it (each line's place among the guides given), and what became of each guide.
pub(super) struct Loose {
    r: Region,
    /// The points of the guides drawn over the facets ([`Points`]), after the region's own.
    tail: Vec<V3>,
    f: Fitted,
    lines: Vec<Line>,
    ids: Vec<usize>,
    uses: Vec<Use>,
    /// The tolerance it was fitted to.
    tol: f64,
}

impl Loose {
    /// Its net's control points.
    pub(super) fn net(&self) -> usize {
        self.f.surface.control().len()
    }

    /// Whether any guide is followed.
    pub(super) fn followed(&self) -> bool {
        self.uses.contains(&Use::Used)
    }

    /// How many guides are followed.
    pub(super) fn follows(&self) -> usize {
        self.uses.iter().filter(|u| **u == Use::Used).count()
    }

    /// What tells it from another fit of the same facets: its surface and what became of each guide.
    pub(super) fn mark(&self) -> (Nurbs, Vec<Use>) {
        (self.f.surface.clone(), self.uses.clone())
    }

    /// How far its surface is from flat in its parameters ([`even::bend`]).
    pub(super) fn bend(&self, watch: &Watch) -> f64 {
        even::bend(&self.f.surface, watch)
    }

    /// The bytes it holds of the region's size.
    pub(super) fn bytes(&self) -> usize {
        vec_bytes(&self.r.points) + vec_bytes(&self.r.tris) + vec_bytes(&self.tail) + vec_bytes(&self.f.d) + vec_bytes(&self.f.uv)
    }

    /// The fit finished: made as tight as its net holds the vertices and its net evened (`tight`; `tightened`,
    /// [`even::evened`]), turned the way the facets
    /// face, each guide's level said.
    pub(super) fn closed(self, tight: bool, watch: &Watch) -> Result<Guided, Refused> {
        let Loose { r, tail, f, lines, ids, uses, tol } = self;
        let mut f = if tight {
            tightened(Points { own: &r.points, tail: &tail }, &r.tris, &lines, f, watch)
                .and_then(|f| even::evened(Points { own: &r.points, tail: &tail }, &lines, f, tol, watch))?
        } else {
            f
        };
        if !tail.is_empty() {
            // the patch's numbers are its vertices'
            f.d.truncate(r.points.len());
            f.uv.truncate(r.points.len());
            (f.worst, f.at) = worst_of(&f.d, watch);
        }
        let (patch, flipped) = finished(f.surface, &r, &f.d, &f.uv, f.worst, f.at, watch)?;
        // each guide's level, v mirrored where the surface was turned over (as `Nurbs::flipped` mirrors its knots)
        let [lo, hi] = patch.surface.domain()[1];
        let mut out = vec![None; uses.len()];
        for (&guide, (line, &level)) in watch.watched(ids.iter().zip(lines.iter().zip(&f.levels))) {
            let level = if flipped && line.held == 1 { lo + hi - level } else { level };
            if let Some(o) = out.get_mut(guide) {
                *o = Some(level);
            }
        }
        watch.check()?;
        Ok(Guided { patch, uses, levels: out })
    }
}

/// [`fit_guided`], [`fit_drawn`] or the fit on a rectangle, by `layout` ([`Layout`]), made as tight as its net holds
/// the vertices or not (`tight`), its solver's steps and its cap given.
#[allow(clippy::too_many_arguments, reason = "the two fits' arguments and the solver's bounds, for the tests to set")]
pub(super) fn guided_stepped(
    mesh: &Mesh,
    facets: &[usize],
    tol: f64,
    guides: &[Guide],
    layout: Layout,
    tight: bool,
    steps: usize,
    most: usize,
    watch: &Watch,
) -> Result<Guided, Refused> {
    guided_loose(mesh, facets, tol, false, guides, layout, steps, most, None, watch)?.closed(tight, watch)
}

/// [`guided_stepped`]'s fit before it is finished ([`Loose::closed`]): several are compared by their nets before one
/// is kept and made tight. With `near`, the finest net reached where none holds the vertices within `tol` (`halved`),
/// so no guide is let go as loose. With `beat`, the control points of the best fit so far (usize::MAX: none yet), a fit
/// that could not be better is refused as soon as that is known: one of a larger net where no guide is left to let go,
/// or one that follows no guide.
#[allow(clippy::too_many_arguments, reason = "the two fits' arguments and the solver's bounds, for the tests to set")]
pub(super) fn guided_loose(
    mesh: &Mesh,
    facets: &[usize],
    tol: f64,
    near: bool,
    guides: &[Guide],
    layout: Layout,
    steps: usize,
    most: usize,
    beat: Option<usize>,
    watch: &Watch,
) -> Result<Loose, Refused> {
    if !(tol > 0.0 && tol.is_finite()) {
        return Err(Refused::NoTolerance);
    }
    let r = region(mesh, facets, watch)?;
    // with guides drawn over the facets, the map is of the region cut along them; the fit is to the region's own vertices
    let along = cut(mesh, &r, guides, tol, watch)?;
    let mut cut_held = watch.charge("a patch's cut region");
    if along.as_ref().is_some_and(|c| cut_held.set(c.bytes())) {
        watch.check()?;
    }
    let laid_on = along.as_ref().map_or(&r, |c| &c.region);
    let s = shape(laid_on, watch)?;
    let _kept = region_held(laid_on, &s, watch)?;
    let mut uses = vec![Use::Used; guides.len()];
    let runs = runs_of(mesh, laid_on, &s, guides, along.as_ref().map(|c| &c.chains[..]), &mut uses, watch)?;
    // (a shape is about the walls: with none it says nothing)
    if matches!(layout, Layout::Shaped(_)) && !runs.iter().any(|run| run.wall) {
        return Err(Refused::Unsolved);
    }
    let found = layout != Layout::Drawn;
    let mut seen_held = watch.charge("a patch's map as it is seen");
    let seen = if layout == Layout::Seen {
        let Some(uv) = seen::seen(laid_on, &r.tris, watch)? else { return Err(Refused::Unsolved) };
        if seen_held.set(vec_bytes(&uv)) {
            watch.check()?;
        }
        Some(uv)
    } else {
        None
    };
    let nat = natural(laid_on, &s, found, steps, watch)?;
    let (cap, whole) = cap(r.points.len(), most);
    // each round fits with the guides still used; one the surface cannot follow within the tolerance (the fit refused
    // as loose) is let go, the last first as a fold's is, and the fit made again without it: at most once a guide
    // laid by the guides alone, a refusal in the end says how far off the fit with the most of them was, not the plain
    // circle's with none
    let mut nearest: Option<Refused> = None;
    loop {
        watch.check()?;
        let map = if let Some(uv) = &seen {
            if guides.is_empty() {
                let cap = beat.map_or(cap, |b| cap.min(b));
                let f = halved(Points::of(&r.points), &r.tris, uv.clone(), &[], tol, near, cap, whole, watch)?;
                return Ok(Loose { r, tail: Vec::new(), f, lines: Vec::new(), ids: Vec::new(), uses, tol });
            }
            seen_with(uv, &runs, &mut uses, watch)?
        } else {
            guided_map(
                laid_on,
                &r.tris,
                &s,
                &nat,
                &runs,
                &mut uses,
                match layout {
                    Layout::Shaped(q) => Some(walls::Squared { share: 0.25 * f64::from(q.min(4)), bent: false }),
                    Layout::Own { bent } => Some(walls::Squared { share: 1.0, bent }),
                    _ => None,
                },
                steps,
                watch,
            )?
        };
        let Some(uv) = map else {
            // (compared with a fit without guides, which this would be again)
            if beat.is_some() {
                return Err(Refused::Unsolved);
            }
            // none used: the natural map turned as ever, the fit as `fit` makes it (of the region uncut)
            if along.is_some() {
                return match guided_loose(mesh, facets, tol, near, &[], layout, steps, most, None, watch) {
                    Err(e @ Refused::Loose { .. }) => Err(nearest.unwrap_or(e)),
                    l => Ok(Loose { uses, ..l? }),
                };
            }
            let uv = turned(&nat.uv, nat.turn, watch)?;
            let f = match halved(Points::of(&r.points), &r.tris, uv, &[], tol, near, cap, whole, watch) {
                Err(e @ Refused::Loose { .. }) => return Err(nearest.unwrap_or(e)),
                f => f?,
            };
            return Ok(Loose { r, tail: Vec::new(), f, lines: Vec::new(), ids: Vec::new(), uses, tol });
        };
        // the walls lay the border and no more: the fit is the plain one on this map, loose or not
        if matches!(layout, Layout::Own { .. }) {
            let mut uv = uv;
            uv.truncate(r.points.len());
            let cap = beat.map_or(cap, |b| cap.min(b));
            let f = halved(Points::of(&r.points), &r.tris, uv, &[], tol, near, cap, whole, watch)?;
            return Ok(Loose { r, tail: Vec::new(), f, lines: Vec::new(), ids: Vec::new(), uses, tol });
        }
        // the guides used, held through the fit
        let used: Vec<&Run> = watch.watched(&runs).filter(|run| uses.get(run.guide) == Some(&Use::Used)).collect();
        // a break's level the map's: its vertices tied to one value (or the border's, where it reaches the border)
        let mut lines: Vec<Line> = watch.map(&used, |run| {
            let jump = guides.get(run.guide).is_some_and(|g| g.jump);
            // (one drawn over the facets may not be tied, nor any on the face as it is seen: its middle level)
            let level = if along.is_some() || seen.is_some() {
                let sum: f64 = watch.watched(&run.verts).filter_map(|&v| uv.get(v as usize)).map(|p| p[run.way.held()]).sum();
                Some(sum / run.verts.len().max(1) as f64)
            } else {
                run.verts.first().and_then(|&v| uv.get(v as usize)).map(|p| p[run.way.held()])
            };
            Line { held: run.way.held(), verts: run.verts.clone(), knot: if jump { level } else { None } }
        });
        watch.check()?;
        let (uv, tail) = if along.is_some() { tail_of(laid_on, r.points.len(), uv, &mut lines, watch)? } else { (uv, Vec::new()) };
        // the last guide: past the best net it is a larger one, or let go and nothing followed. With more of them, the fit
        // without one may still be the best
        let cap = beat.filter(|_| used.len() == 1).map_or(cap, |b| cap.min(b));
        let f = match halved(Points { own: &r.points, tail: &tail }, &r.tris, uv, &lines, tol, near, cap, whole, watch) {
            Ok(f) => f,
            Err(e @ Refused::Loose { .. }) => {
                if !found {
                    nearest.get_or_insert(e);
                }
                let last = used.iter().map(|run| run.guide).max();
                match last.and_then(|g| uses.get_mut(g)) {
                    Some(u) => *u = Use::Loose,
                    None => return Err(Refused::Unsolved),
                }
                continue;
            }
            Err(e) => return Err(e),
        };
        let ids = used.iter().map(|run| run.guide).collect();
        return Ok(Loose { r, tail, f, lines, ids, uses, tol });
    }
}

/// Of the region `cut` along its guides and its map `uv`, what the fit takes: the parameters of the region's own `own`
/// vertices, then those of the points added that a line of `lines` runs by, and those points; the lines' vertices
/// numbered so.
fn tail_of(cut: &Region, own: usize, mut uv: Vec<[f64; 2]>, lines: &mut [Line], watch: &Watch) -> Result<(Vec<[f64; 2]>, Vec<V3>), Refused> {
    let mut held = watch.charge("a patch's points on its curves");
    let mut place = vec![NONE; cut.points.len().saturating_sub(own)];
    let mut tail = Vec::new();
    let mut at = Vec::new();
    if held.set(vec_bytes(&place) + place.len() * (size_of::<V3>() + size_of::<[f64; 2]>())) {
        watch.check()?;
    }
    for line in watch.watched(lines.iter_mut()) {
        for v in watch.watched(line.verts.iter_mut()) {
            let k = *v as usize;
            let Some(slot) = k.checked_sub(own).and_then(|k| place.get_mut(k)) else { continue };
            if *slot == NONE
                && let (Some(&p), Some(&q)) = (cut.points.get(k), uv.get(k))
            {
                *slot = (own + tail.len()) as u32;
                tail.push(p);
                at.push(q);
            }
            *v = *slot;
        }
    }
    watch.check()?;
    uv.truncate(own);
    uv.extend(at);
    Ok((uv, tail))
}

/// Each guide's level (see [`Line`]: a break's fixed level, else the mean of its vertices' feet along the parameter
/// it holds), then each guide vertex's foot on the iso-parameter line at its guide's level (two guides' crossing: the
/// point at both levels) and its distance from that line ([`on_line`]), in place of its free foot's: the levels. So
/// the guides are iso-parameter lines whatever the corrections do, and a vertex of one held within the tolerance lies
/// within it of its line.
pub(super) fn held_on(s: &Nurbs, x: Points, lines: &[Line], d: &mut [f64], feet: &mut [[f64; 2]], watch: &Watch) -> Result<Vec<f64>, Refused> {
    let dom = s.domain();
    let levels: Vec<f64> = watch.map(lines, |l| {
        l.knot.unwrap_or_else(|| {
            let sum: f64 = l.verts.iter().filter_map(|&v| feet.get(v as usize)).map(|f| f[l.held]).sum();
            sum / l.verts.len().max(1) as f64
        })
    });
    let mut held = watch.charge("a patch's guides held");
    let mut at = vec![[f64::NAN; 2]; x.len()];
    if held.set(vec_bytes(&at) + vec_bytes(&levels)) {
        watch.check()?;
    }
    for (line, &level) in watch.watched(lines.iter().zip(&levels)) {
        for &v in watch.watched(&line.verts) {
            if let Some(p) = at.get_mut(v as usize) {
                p[line.held] = level;
            }
        }
    }
    watch.check()?;
    for (v, h) in watch.watched(at.iter().enumerate()) {
        if !(h[0].is_finite() || h[1].is_finite()) {
            continue;
        }
        let (Some(q), Some(foot)) = (x.get(v), feet.get(v).copied()) else { continue };
        let (dist, p) = on_line(s, q, foot, *h);
        if let Some(e) = d.get_mut(v) {
            *e = dist;
        }
        if let Some(f) = feet.get_mut(v) {
            *f = [p[0].clamp(dom[0][0], dom[0][1]), p[1].clamp(dom[1][0], dom[1][1])];
        }
    }
    watch.check()?;
    Ok(levels)
}

/// The longest run of consecutive edges `takes` along the chain `verts` (vertices NONE where it left the region), a run
/// ending before it would visit a vertex again and at a vertex that `ends` it: its first vertex's place and its edges.
/// `stamp`: a number a vertex, `id` the last given.
fn longest(
    verts: &[u32],
    takes: &dyn Fn(u32, u32) -> bool,
    ends: &dyn Fn(u32) -> bool,
    stamp: &mut [usize],
    id: &mut usize,
    watch: &Watch,
) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    let (mut start, mut len) = (0usize, 0usize);
    for i in watch.indices(verts.len().saturating_sub(1)) {
        let (a, b) = (verts[i], verts[i + 1]);
        if a == NONE || b == NONE || a == b || !takes(a, b) {
            len = 0;
            continue;
        }
        let goes_on = len > 0 && !ends(a) && stamp[b as usize] != *id;
        if !goes_on {
            *id += 1;
            start = i;
            len = 0;
            stamp[a as usize] = *id;
        }
        stamp[b as usize] = *id;
        len += 1;
        if best.is_none_or(|(_, l)| len > l) {
            best = Some((start, len));
        }
    }
    best
}

/// A point as the vertices are welded: its place on a grid of 1e-6 of the mesh's diagonal (as `region` welds them).
pub(super) fn weld_of(mesh: &Mesh) -> impl Fn(V3) -> [i64; 3] + use<> {
    let quant = if mesh.diagonal > 0.0 && mesh.diagonal.is_finite() { 1e6 / mesh.diagonal } else { 1e4 };
    move |p: V3| [0, 1, 2].map(|k| (p[k] * quant + 0.5).floor() as i64)
}

/// Each guide on the region (see the module's first step): its points matched to the region's vertices (welded as
/// `region` welds them), and its longest run of consecutive edges between two of the region's facets, a run ending
/// where the chain leaves the region or reaches the outer border (a border vertex is a run's end, never inside one)
/// and before it would visit a vertex again; or, where that is longer, its longest run of the outer border's edges: a
/// wall (one marked a curvature break: `Edge`; one round a corner of the border: `Corner`). Neither: `Outside`, or `Hole` where it runs along a hole's border. A run meeting an earlier one of its own way at a vertex
/// is not used (`SameWay`), nor one meeting an earlier one of the other way at more than one (`Overlaps`). `chains`:
/// each guide's vertices, where the region was cut along them (patch/cut.rs).
pub(super) fn runs_of(
    mesh: &Mesh,
    r: &Region,
    s: &Shape,
    guides: &[Guide],
    chains: Option<&[Vec<u32>]>,
    uses: &mut [Use],
    watch: &Watch,
) -> Result<Vec<Run>, Refused> {
    let nv = r.points.len();
    let weld = weld_of(mesh);
    let mut held = watch.charge("a patch's guides");
    let mut ids: HashMap<[i64; 3], u32> = HashMap::default();
    for (i, &p) in watch.watched(r.points.iter().enumerate()) {
        if held.at(i, || map_bytes(&ids)) {
            break;
        }
        ids.entry(weld(p)).or_insert(i as u32);
    }
    watch.check()?;
    // each edge's facets in the region
    let mut edges: HashMap<(u32, u32), u32> = HashMap::default();
    for (t, tri) in watch.watched(r.tris.iter().enumerate()) {
        if held.at(t, || map_bytes(&ids) + map_bytes(&edges)) {
            break;
        }
        for k in 0..3 {
            let c = edges.entry(key(tri[k], tri[(k + 1) % 3])).or_insert(0);
            *c = c.saturating_add(1);
        }
    }
    watch.check()?;
    let mut outer = vec![false; nv];
    for &v in watch.watched(s.loops.first().map_or(&[][..], |l| &l[..])) {
        if let Some(o) = outer.get_mut(v as usize) {
            *o = true;
        }
    }
    let mut stamp = vec![0usize; nv];
    let mut run_id = 0usize;
    // the vertices of the guides taken, by way (U, V): which guide holds each
    let mut on: [HashMap<u32, usize>; 2] = [HashMap::default(), HashMap::default()];
    let mut out: Vec<Run> = Vec::new();
    let fixed_bytes = map_bytes(&ids) + map_bytes(&edges) + vec_bytes(&outer) + vec_bytes(&stamp);
    for (g, guide) in watch.watched(guides.iter().enumerate()) {
        let verts: Vec<u32> = match chains.and_then(|c| c.get(g)) {
            Some(c) => c.clone(),
            None => watch.map(&guide.points, |&p| if finite3(p) { ids.get(&weld(p)).copied().unwrap_or(NONE) } else { NONE }),
        };
        let taken: usize = out.iter().map(|x| vec_bytes(&x.verts)).sum();
        if held.set(fixed_bytes + map_bytes(&on[0]) + map_bytes(&on[1]) + vec_bytes(&verts) + taken) {
            break;
        }
        let count = |a: u32, b: u32| edges.get(&key(a, b)).copied().unwrap_or(0);
        let on_outer = |v: u32| outer.get(v as usize) == Some(&true);
        let inner = longest(&verts, &|a, b| count(a, b) == 2, &on_outer, &mut stamp, &mut run_id, watch);
        // an edge of one facet with an end on the outer border is that border's: two loops share no vertex
        let border = longest(&verts, &|a, b| count(a, b) == 1 && on_outer(a), &|_| false, &mut stamp, &mut run_id, watch);
        watch.check()?;
        let wall = border.map_or(0, |b| b.1) > inner.map_or(0, |b| b.1);
        let Some((from, edges_in)) = (if wall { border } else { inner }) else {
            let hole = watch.watched(verts.windows(2)).any(|w| w[0] != NONE && w[1] != NONE && count(w[0], w[1]) == 1);
            uses[g] = if hole { Use::Hole } else { Use::Outside };
            continue;
        };
        let run: Vec<u32> = verts[from..=from + edges_in].to_vec();
        if wall {
            // a line of one parameter is smooth: at a corner of the border (convex or not) it could only stand still
            let turns = |&v: &u32| (PI - s.angles.get(v as usize).copied().unwrap_or(PI)).abs() >= BEND_MAX.to_radians();
            let round = watch.watched(run.get(1..run.len() - 1).unwrap_or(&[])).any(turns);
            if guide.jump || round {
                uses[g] = if guide.jump { Use::Edge } else { Use::Corner };
                continue;
            }
        }
        let w = guide.way.slot();
        if watch.watched(&run).any(|v| on[w].contains_key(v)) {
            uses[g] = Use::SameWay;
            continue;
        }
        let mut shared: HashMap<usize, usize> = HashMap::default();
        for v in watch.watched(&run) {
            if let Some(&o) = on[1 - w].get(v) {
                *shared.entry(o).or_insert(0) += 1;
            }
        }
        watch.check()?;
        if shared.values().any(|&c| c > 1) {
            uses[g] = Use::Overlaps;
            continue;
        }
        for &v in watch.watched(&run) {
            on[w].insert(v, g);
        }
        out.push(Run { way: guide.way, verts: run, wall, guide: g });
    }
    watch.check()?;
    Ok(out)
}

/// The map with the guides still used (steps 1 to 3 of the module; each round drops at most one guide, so there are
/// at most as many rounds as guides): None once none is left. `whole`: the facets it may not fold ([`folds`]).
pub(super) fn guided_map(
    r: &Region,
    whole: &[[u32; 3]],
    s: &Shape,
    nat: &Natural,
    runs: &[Run],
    uses: &mut [Use],
    squared: Option<walls::Squared>,
    steps: usize,
    watch: &Watch,
) -> Result<Option<Vec<[f64; 2]>>, Refused> {
    loop {
        if watch.ticks(1) {
            return Err(stopped(watch));
        }
        let live: Vec<usize> = (0..runs.len()).filter(|&k| uses.get(runs[k].guide) == Some(&Use::Used)).collect();
        let Some(&last) = live.last() else { return Ok(None) };
        let border = if live.iter().any(|&k| runs[k].wall) {
            walls::walled(r, s, nat, runs, &live, squared, watch)?
        } else {
            laid(r, s, nat, runs, &live, turn_of(nat, runs, &live), watch)?.map_err(|k| (k, Use::Unordered))
        };
        let border = match border {
            Ok(b) => b,
            Err((k, why)) => {
                uses[runs[k].guide] = why;
                continue;
            }
        };
        // walls that keep their shape lay the border and no more: no vertex of theirs is tied to a level in the map
        let tie: &[usize] = if squared.is_some_and(|q| q.bent) { &[] } else { &live };
        let uv = match tied(r, s, &border, runs, tie, steps, watch) {
            Ok(uv) => uv,
            Err(Refused::Unsolved) => {
                uses[runs[last].guide] = Use::Unsolved;
                continue;
            }
            Err(e) => return Err(e),
        };
        if folds(r, whole, &uv, runs, tie, watch)? {
            // among the irregular facets a curve drawn over them runs through, ties alone may turn one over: the map with
            // the border laid but nothing tied does not fold (its border convex), and the fit holds each guide on its
            // line from wherever it starts
            if whole.len() < r.tris.len() {
                let free = tied(r, s, &border, runs, &[], steps, watch)?;
                if !folds(r, whole, &free, runs, &[], watch)? {
                    return Ok(Some(free));
                }
            }
            uses[runs[last].guide] = Use::Folds;
            continue;
        }
        return Ok(Some(uv));
    }
}

/// The map `uv` of the face as it is seen, turned a quarter where that lays the guides still used nearer their ways (its u
/// is the way the face is longest, whatever the guides call that). A guide that turns back along its way there is let go
/// (`Use::Folds`): one line of one parameter through it would double the surface. None where no guide is left.
fn seen_with(uv: &[[f64; 2]], runs: &[Run], uses: &mut [Use], watch: &Watch) -> Result<Option<Vec<[f64; 2]>>, Refused> {
    let place = |v: &u32| uv.get(*v as usize).copied().unwrap_or([f64::NAN; 2]);
    let mut off = 0.0;
    for run in watch.watched(runs).filter(|run| uses.get(run.guide) == Some(&Use::Used)) {
        if let (Some(p), Some(q)) = (run.verts.first().map(place), run.verts.last().map(place)) {
            let k = run.way.held();
            off += (q[k] - p[k]).abs() - (q[1 - k] - p[1 - k]).abs();
        }
    }
    let quarter = off > 0.0;
    let mut any = false;
    for run in watch.watched(runs) {
        let Some(u) = uses.get_mut(run.guide).filter(|u| **u == Use::Used) else { continue };
        // (turned a quarter, the way it runs is the other of the map's)
        let k = if quarter { run.way.held() } else { 1 - run.way.held() };
        let (mut on, mut back) = (false, false);
        for (a, b) in watch.watched(run.verts.iter().zip(run.verts.iter().skip(1))) {
            let d = place(b)[k] - place(a)[k];
            on |= d > 0.0;
            back |= !(d > 0.0);
        }
        if on && back {
            *u = Use::Folds;
        } else {
            any = true;
        }
    }
    let turned = watch.map(uv, |p| if quarter { [-p[1], p[0]] } else { *p });
    watch.check()?;
    Ok(any.then_some(turned))
}

/// The turn that lays the guides `live` along their axes: each one's chord (first vertex to last) in the natural map
/// has an angle, a U guide's goal 0 and a V guide's pi/2, both modulo pi; their misalignments' mean, weighted by the
/// chords' lengths, angles doubled (a chord has no sign).
fn turn_of(nat: &Natural, runs: &[Run], live: &[usize]) -> f64 {
    let (mut x, mut y) = (0.0, 0.0);
    for &k in live {
        let run = &runs[k];
        let (Some(&a), Some(&b)) = (run.verts.first(), run.verts.last()) else { continue };
        let (Some(p), Some(q)) = (nat.uv.get(a as usize), nat.uv.get(b as usize)) else { continue };
        let d = [q[0] - p[0], q[1] - p[1]];
        let len = d[0].hypot(d[1]);
        let goal = if run.way == Way::U { 0.0 } else { 0.5 * PI };
        let off = goal - d[1].atan2(d[0]);
        if len.is_finite() && off.is_finite() {
            x += len * (2.0 * off).cos();
            y += len * (2.0 * off).sin();
        }
    }
    if x.hypot(y) > 0.0 { 0.5 * y.atan2(x) } else { 0.0 }
}

/// An angle wrapped into (-pi, pi].
fn wrapped(a: f64) -> f64 {
    let w = a - TAU * ((a + PI) / TAU).floor();
    if w <= -PI {
        w + TAU
    } else if w > PI {
        w - TAU
    } else {
        w
    }
}

/// The outer border laid with the guides `live` (step 2 of the module): each border vertex's parameters, NaN for the
/// others. Each border vertex starts where the natural map turned by `turn` puts it (P); a guide crossing from border
/// to border needs its chord horizontal (a U guide) or vertical (a V guide): both its ends (anchors) turned about the
/// origin by δ, its chord's misalignment modulo pi, so the two stay where they were against each other. Every other
/// border vertex is turned by δ interpolated by length between the anchors either side of it. With three or more
/// crease corners the polygon's corners are those corners and the anchors so turned, the other vertices on its sides
/// by their share of the border's length (no anchors: the natural polygon turned); with fewer, each vertex is turned
/// (the circle's points move along it). `Err(k)`: guide run `k`'s ends would break the anchors' order round the border
/// (two ends at one vertex, or a gap, as an angle about the origin, shrunk past GAP_FLOOR of its natural size).
fn laid(
    r: &Region,
    s: &Shape,
    nat: &Natural,
    runs: &[Run],
    live: &[usize],
    turn: f64,
    watch: &Watch,
) -> Result<Result<Vec<[f64; 2]>, usize>, Refused> {
    let nv = r.points.len();
    let Some(outer) = s.loops.first() else { return Err(Refused::Closed) };
    let m = outer.len();
    let along = &nat.along;
    let total = along.get(m).copied().unwrap_or(0.0);
    if m == 0 || along.len() != m + 1 || !(total > 0.0 && total.is_finite()) {
        return Err(Refused::Tangled);
    }
    let mut held = watch.charge("a patch's border laid");
    let mut place = vec![NONE; nv];
    for (i, &v) in watch.watched(outer.iter().enumerate()) {
        if let Some(p) = place.get_mut(v as usize) {
            *p = i as u32;
        }
    }
    watch.check()?;
    // the natural border turned: P, and its polar angle
    let (sin, cos) = turn.sin_cos();
    let natural: Vec<[f64; 2]> = watch.map(outer, |&v| {
        let p = nat.uv.get(v as usize).copied().unwrap_or([f64::NAN; 2]);
        [p[0] * cos - p[1] * sin, p[0] * sin + p[1] * cos]
    });
    if held.set(vec_bytes(&place) + 2 * vec_bytes(&natural) + 2 * m * 8) {
        watch.check()?;
    }
    let polar: Vec<f64> = watch.map(&natural, |p| p[1].atan2(p[0]));
    watch.check()?;
    // the gap along the border from place a on to place b (the whole way round for b at a), and about the origin
    let gap = |a: usize, b: usize| if b > a { along[b] - along[a] } else { total - along[a] + along[b] };
    let swept = |a: usize, b: usize| {
        let g = wrapped(polar[b] - polar[a]);
        if g > 0.0 { g } else { g + TAU }
    };
    // the anchors, by place: (place, its δ)
    let mut anchors: Vec<(usize, f64)> = Vec::new();
    for &k in watch.watched(live) {
        let run = &runs[k];
        let (Some(&a), Some(&b)) = (run.verts.first(), run.verts.last()) else { continue };
        let (pa, pb) = (place.get(a as usize).copied().unwrap_or(NONE), place.get(b as usize).copied().unwrap_or(NONE));
        if pa == NONE || pb == NONE {
            continue;
        }
        let (pa, pb) = (pa as usize, pb as usize);
        let (p, q) = (natural[pa], natural[pb]);
        let goal = if run.way == Way::U { 0.0 } else { 0.5 * PI };
        // the chord's misalignment, modulo pi: within a quarter turn either way
        let delta = 0.5 * wrapped(2.0 * (goal - (q[1] - p[1]).atan2(q[0] - p[0])));
        let mut trial = anchors.clone();
        trial.extend([(pa, delta), (pb, delta)]);
        trial.sort_by_key(|x| x.0);
        let n = trial.len();
        let ordered = (0..n).all(|i| {
            let (a, b) = (trial[i], trial[(i + 1) % n]);
            let g = swept(a.0, b.0);
            a.0 != b.0 && g + b.1 - a.1 >= GAP_FLOOR * g
        });
        if !ordered || !delta.is_finite() {
            return Ok(Err(k));
        }
        anchors = trial;
    }
    // each border vertex's δ: interpolated by length between the anchors either side
    let n = anchors.len();
    let delta = |i: usize| -> f64 {
        if n == 0 {
            return 0.0;
        }
        let at = anchors.partition_point(|x| x.0 <= i);
        let (a, b) = (anchors[(at + n - 1) % n], anchors[at % n]);
        let span = gap(a.0, b.0);
        let from = if i >= a.0 { along[i] - along[a.0] } else { total - along[a.0] + along[i] };
        let t = if span > 0.0 { (from / span).clamp(0.0, 1.0) } else { 0.0 };
        a.1 + t * (b.1 - a.1)
    };
    let moved: Vec<[f64; 2]> = watch.map_indices(m, |i| {
        let (s, c) = delta(i).sin_cos();
        let p = natural[i];
        [p[0] * c - p[1] * s, p[0] * s + p[1] * c]
    });
    watch.check()?;
    let mut uv = vec![[f64::NAN; 2]; nv];
    if nat.corners.len() >= 3 {
        // the polygon's corners: the crease corners and the anchors; the vertices between on its sides by length
        let mut poly: Vec<usize> = nat.corners.iter().copied().chain(anchors.iter().map(|x| x.0)).filter(|&i| i < m).collect();
        poly.sort_unstable();
        poly.dedup();
        let c = poly.len();
        for k in watch.indices(c) {
            let (i0, i1) = (poly[k], poly[(k + 1) % c]);
            let (p0, p1) = (moved[i0], moved[i1]);
            let side = [p1[0] - p0[0], p1[1] - p0[1]];
            let len = gap(i0, i1);
            let count = (i1 + m - i0) % m;
            let count = if count == 0 { m } else { count };
            for j in 0..count {
                let i = (i0 + j) % m;
                let si = if i >= i0 { along[i] - along[i0] } else { total - along[i0] + along[i] };
                let f = if len > 0.0 { si / len } else { 0.0 };
                if let Some(p) = uv.get_mut(outer[i] as usize) {
                    *p = [p0[0] + f * side[0], p0[1] + f * side[1]];
                }
            }
            if watch.ticks(count) {
                break;
            }
        }
    } else {
        for i in watch.indices(m) {
            if let Some(p) = uv.get_mut(outer[i] as usize) {
                *p = moved[i];
            }
        }
    }
    watch.check()?;
    Ok(Ok(uv))
}

/// The inner vertices' parameters, each coordinate its own mean-value system (step 3 of the module): in the system of
/// the coordinate a guide holds, its vertices one unknown, or known at a border vertex's where it reaches the border.
fn tied(r: &Region, s: &Shape, border: &[[f64; 2]], runs: &[Run], live: &[usize], steps: usize, watch: &Watch) -> Result<Vec<[f64; 2]>, Refused> {
    let nv = r.points.len();
    let mut uv = border.to_vec();
    let outer = |v: u32| border.get(v as usize).is_some_and(|p| p[0].is_finite());
    let mut held = watch.charge("a patch's guided classes");
    for k in 0..2 {
        // the middles of the holes (`Shape::weights`) are unknowns of their own, after the region's vertices
        let mut value: Vec<f64> = watch.map(border, |p| p[k]);
        value.resize(value.len() + s.fills, f64::NAN);
        let mut class = vec![NONE; nv + s.fills];
        if held.set(vec_bytes(&value) + vec_bytes(&class) + vec_bytes(&uv)) {
            watch.check()?;
        }
        let mut n = 0u32;
        for &q in watch.watched(live) {
            let run = &runs[q];
            if run.way.held() != k {
                continue;
            }
            match run.verts.iter().copied().find(|&v| outer(v)) {
                Some(b) => {
                    let level = value.get(b as usize).copied().unwrap_or(f64::NAN);
                    for &v in watch.watched(&run.verts) {
                        if let Some(x) = value.get_mut(v as usize) {
                            *x = level;
                        }
                    }
                }
                None => {
                    for &v in watch.watched(&run.verts) {
                        if let Some(c) = class.get_mut(v as usize) {
                            *c = n;
                        }
                    }
                    n += 1;
                }
            }
        }
        watch.check()?;
        for v in watch.indices(class.len().min(value.len())) {
            if value[v].is_nan() && class[v] == NONE {
                class[v] = n;
                n += 1;
            }
        }
        watch.check()?;
        let x = if n > 0 { solve_tied(s, &value, &class, n as usize, steps, watch)? } else { Vec::new() };
        for v in watch.indices(nv) {
            let (Some(&c), Some(&known), Some(p)) = (class.get(v), value.get(v), uv.get_mut(v)) else { continue };
            p[k] = if c == NONE { known } else { x.get(c as usize).copied().unwrap_or(f64::NAN) };
        }
        watch.check()?;
    }
    if !watch.watched(&uv).all(|p| p[0].is_finite() && p[1].is_finite()) || watch.stopped() {
        watch.check()?;
        return Err(Refused::Unsolved);
    }
    Ok(uv)
}

/// One coordinate's mean-value system over the classes `class` (NONE: known at `value`): each class's row the sum of
/// its vertices' normalised rows, its own members' terms left out, normalised again so the diagonal is one; solved by
/// BiCGSTAB as the natural map is.
fn solve_tied(s: &Shape, value: &[f64], class: &[u32], n: usize, steps: usize, watch: &Watch) -> Result<Vec<f64>, Refused> {
    let mut held = watch.charge("a patch's guided parameterisation");
    let w = &s.weights;
    let mut entries: Vec<(u32, u32, f64)> = Vec::new();
    let mut rhs = vec![0.0; n];
    let mut total = vec![0.0; n];
    let mut at = 0usize;
    for span in watch.spans(w.len()) {
        if held.set(vec_bytes(&entries) + 2 * n * 8) {
            break;
        }
        // a span's start may fall inside a vertex's run: the runs are read whole from `at`
        while at < span.end {
            let i = w[at].0;
            let end = at + w[at..].partition_point(|e| e.0 == i);
            let row = class.get(i as usize).copied().unwrap_or(NONE);
            if row != NONE {
                let sum: f64 = w[at..end].iter().map(|e| e.2).sum();
                if !(sum > 0.0 && sum.is_finite()) {
                    return Err(Refused::Unsolved);
                }
                let r = row as usize;
                let mut k = at;
                while k < end {
                    let j = w[k].1;
                    let kend = k + w[k..end].partition_point(|e| e.1 == j);
                    let wj: f64 = w[k..kend].iter().map(|e| e.2).sum::<f64>() / sum;
                    match class.get(j as usize).copied().unwrap_or(NONE) {
                        c if c == row => {}
                        NONE => {
                            total[r] += wj;
                            rhs[r] += wj * value.get(j as usize).copied().unwrap_or(0.0);
                        }
                        c => {
                            total[r] += wj;
                            entries.push((row, c, wj));
                        }
                    }
                    k = kend;
                }
            }
            at = end;
        }
    }
    watch.check()?;
    if !watch.watched(&total).all(|&t| t > 0.0 && t.is_finite()) {
        watch.check()?;
        return Err(Refused::Unsolved);
    }
    entries.sort_by_key(|e| (e.0, e.1));
    watch.check()?;
    let mut rows = Rows { start: vec![0; n + 1], col: Vec::new(), val: Vec::new(), rhs: [Vec::new(), Vec::new()] };
    let mut last: Option<(u32, u32)> = None;
    for (i, &(row, col, v)) in watch.watched(entries.iter().enumerate()) {
        if held.at(i, || vec_bytes(&entries) + vec_bytes(&rows.col) + vec_bytes(&rows.val) + (4 + 8 * 2) * n * 8) {
            break;
        }
        let v = v / total[row as usize];
        // one neighbour class met twice in a row (two members' neighbours, or one's on both sides): one entry
        match rows.val.last_mut() {
            Some(e) if last == Some((row, col)) => *e += v,
            _ => {
                rows.col.push(col);
                rows.val.push(v);
            }
        }
        last = Some((row, col));
        rows.start[row as usize + 1] = rows.col.len();
    }
    watch.check()?;
    // the rows' starts: a row with no unknown neighbours keeps the one before's end
    for r in watch.indices(n) {
        rows.start[r + 1] = rows.start[r + 1].max(rows.start[r]);
    }
    for r in watch.indices(n) {
        rhs[r] /= total[r];
    }
    watch.check()?;
    bicgstab(&rows, &rhs, steps, watch)
}

/// Whether the map `uv` folds anywhere (step 4 of the module's checks): a facet whose signed area, against the turn
/// most facets have, is no more than FLAT of its longest side squared. A facet whose three corners follow each other
/// along one guide lies along it at one level: its zero area is the guide's, not a fold. `whole`: the facets judged,
/// the region's own where `r` is it cut along its guides: the fit takes none of the pieces, and a sliver among them
/// turned over by a guide's tie says nothing of the facet it is of.
pub(super) fn folds(r: &Region, whole: &[[u32; 3]], uv: &[[f64; 2]], runs: &[Run], live: &[usize], watch: &Watch) -> Result<bool, Refused> {
    let nv = r.points.len();
    // each vertex's guide of each way and its place along it
    let mut pos = [vec![(NONE, 0u32); nv], vec![(NONE, 0u32); nv]];
    let mut held = watch.charge("a patch's fold check");
    if held.set(2 * nv * 8 + whole.len() * 16) {
        watch.check()?;
    }
    for &k in watch.watched(live) {
        let run = &runs[k];
        let w = run.way.slot();
        for (i, &v) in watch.watched(run.verts.iter().enumerate()) {
            if let Some(p) = pos[w].get_mut(v as usize) {
                *p = (k as u32, i as u32);
            }
        }
    }
    let at = |v: u32| uv.get(v as usize).copied().unwrap_or([f64::NAN; 2]);
    let area = |t: &[u32; 3]| {
        let (a, b, c) = (at(t[0]), at(t[1]), at(t[2]));
        let (e1, e2, e3) = ([b[0] - a[0], b[1] - a[1]], [c[0] - a[0], c[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
        let longest = [e1, e2, e3].iter().map(|e| e[0] * e[0] + e[1] * e[1]).fold(0.0, f64::max);
        (e1[0] * e2[1] - e1[1] * e2[0], longest)
    };
    let areas: Vec<(f64, f64)> = watch.map(whole, area);
    watch.check()?;
    let positive = watch.watched(&areas).filter(|a| a.0 > 0.0).count();
    let turn = if 2 * positive >= areas.len() { 1.0 } else { -1.0 };
    let along_one = |t: &[u32; 3]| {
        (0..2).any(|w| {
            let p = t.map(|v| pos[w].get(v as usize).copied().unwrap_or((NONE, 0)));
            let (lo, hi) = (p.iter().map(|x| x.1).min().unwrap_or(0), p.iter().map(|x| x.1).max().unwrap_or(0));
            p[0].0 != NONE && p.iter().all(|x| x.0 == p[0].0) && hi - lo <= 2
        })
    };
    for (t, &(a, longest)) in watch.watched(areas.iter().enumerate()) {
        if !(a * turn > FLAT * longest) && !whole.get(t).is_some_and(along_one) {
            return Ok(true);
        }
    }
    watch.check()?;
    Ok(false)
}

/// The distance from `q` to the iso-parameter line of `s` through `f` (the parameter `f` holds finite; both: that one
/// point), and the point's parameters: Newton along the line from `start`'s free parameter, each step halved until it
/// comes nearer, within the domain. Bounded, so it needs no watch.
pub(super) fn on_line(s: &Nurbs, q: V3, start: [f64; 2], f: [f64; 2]) -> (f64, [f64; 2]) {
    let dist2 = |p: V3| {
        let d = sub(p, q);
        dot(d, d)
    };
    if f[0].is_finite() && f[1].is_finite() {
        return (dist2(s.point(f)).sqrt(), f);
    }
    let dom = s.domain();
    let k = if f[0].is_finite() { 1 } else { 0 };
    let [lo, hi] = dom[k];
    let mut at = f;
    at[k] = if start[k].is_finite() { start[k].clamp(lo, hi) } else { 0.5 * (lo + hi) };
    let mut d = s.derivs(at);
    let mut best = dist2(d.point);
    for _ in 0..LINE_STEPS {
        let r = sub(d.point, q);
        let (t, tt) = if k == 0 { (d.du, d.duu) } else { (d.dv, d.dvv) };
        let (g, j) = (dot(t, r), dot(t, t));
        let h = j + dot(tt, r);
        let step = if h > 0.0 {
            g / h
        } else if j > 0.0 {
            g / j
        } else {
            break;
        };
        if !step.is_finite() {
            break;
        }
        let mut a = 1.0;
        let mut next = None;
        for _ in 0..LINE_HALVINGS {
            let mut to = at;
            to[k] = (at[k] - a * step).clamp(lo, hi);
            let fp = dist2(s.point(to));
            if fp < best {
                next = Some((to, fp));
                break;
            }
            // the step no longer moves the point: nor does a shorter one
            if to == at {
                break;
            }
            a *= 0.5;
        }
        let Some((to, fp)) = next else { break };
        let small = (to[k] - at[k]).abs() <= 1e-14 * (hi - lo);
        at = to;
        best = fp;
        d = s.derivs(at);
        if small || fp == 0.0 {
            break;
        }
    }
    (best.sqrt(), at)
}
