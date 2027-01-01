//! The Edit state's editor (the page's edit.js): a painting made or changed by hand, then applied as the painting kept.
//! Opened from the painting kept (`edit_from_painting`: each group on a surface or a patch a region, its surface or
//! patch, its tolerance, its facets; the facets of the groups with neither unpainted; info adds `tol`, the mesh's) or
//! from the input (`edit_open(tol, face)`: the mesh at the flow's tolerances, as manual painting opens it, nothing
//! painted). Then,
//! each one step to undo:
//! - `edit_bucket(facet)`: one NG walk from an unpainted facet over the unpainted facets (painting::ExplorerNg, as
//!   manual painting's walk), its facets a new region on the walk's surface; the seams the page drew (`seams`) are
//!   barriers it steps across nowhere (painting::Barriers); then it and the regions beside it claim facets of one
//!   another as in a painting (painting::claims), a patch's excepted;
//! - `edit_paint_rest()`: the unpainted facets painted as a whole painting paints them, the regions there left as they
//!   are (none fitted again, no facet of theirs taken): the faces standing in walls and the NG loop over the facets no
//!   region holds (painting::regions_over, its walks the bucket's, stopped at the seams drawn; the NG flow whatever the page
//!   asks for, as the classic flow's game and passes would change the regions there), each region found a new one;
//! - `edit_paint_extrusions()` and `edit_paint_patches()`: of the unpainted facets, only the linear extrusions
//!   (painting::extrusions) or the freeform faces (painting::patches) read among them, each a new region on its own
//!   surface; the other facets left unpainted, the regions there as they are, the seams drawn and the painted regions'
//!   borders crossed nowhere;
//! - `edit_brush(facet, x, y, z, radius, target)` while the button is held: the facets round the point hit (their
//!   centroids within `radius` of it, reached from the facet hit across its edges) painted into region `target` (-1: a
//!   new one, made at the stroke's first call; -2: unpainted, the eraser), the facets other regions hold taken too;
//!   `edit_stroke_end(kind, tol)` once released: each region that gained or lost facets fitted again as its own kind
//!   from its surface (fit_ng::refit_region_why, else the search fit_ng::fit_region_why; both refused: its surface
//!   kept; a patch fitted again as a patch, [`patch_on`] at its tolerance, refused: its patch kept, why said), a region
//!   left with none gone; a new region fitted as `kind` (refused: the stroke undone), a new patch at `tol` (mm; 0, less
//!   or not a number: the mesh's), or as the kind the NG walk reads on the stroke's facets alone (`kind` 0, Auto; that
//!   fit refused: the walk's own surface; Auto never makes a patch);
//! - `edit_patch_space(facet)`: the space a patch would take round the facet (patch::space: reached across the
//!   mesh's edges, never across a crease, a seam drawn (`seams`), an edge of more than two facets or a painted region's
//!   border: over unpainted facets, or within the region the facet is in): nothing changed, no step; the answer's facets are the space's, the info's `space` their count;
//! - `edit_patch(facet, tol)`: that space fitted as a patch ([`patch_on`] at `tol`, mm; 0, less or not a number: the
//!   mesh's), a new region on it holding its facets, its own tolerance `tol`, taken from the regions that held them
//!   (each fitted again as its kind, one left with none gone); refused: why said (info `refused` and `tol`), nothing
//!   changed. Info adds `patch`: `region`, `degree`, `net`, `worst` and `rms` (mm), `vertices`, `facets`, `tol`.
//!   `edit_extrusion(facet, tol)`: the same, the space fitted as one linear extrusion ([`extruded_on`]; one on a plane
//!   refused);
//!   Every fit of a patch here is [`patch_on`]'s, which refuses none for its tolerance alone: where no net holds every
//!   vertex within it the nearest fit is the region's patch (patch::fit_found_near and its like), its `worst` past its
//!   `tol` and said so: a draft, to mend with curves, seams, a finer net or a larger tolerance (applied as it is, its
//!   group's deviation is past its tolerance, and the verdicts say so). And where the facets' border touches itself,
//!   or they are in more than one piece, the patch is fitted without the facets that make it so (patch::unpinched),
//!   which are unpainted in the same step (of `edit_patch`'s space: left as they were), and counted in what is said.
//!   Still refused: facets closed all round or round as a tube, a handle, an edge of three facets, a fit not solved;
//! - `edit_patch_step(region, finer)`: patch region `region`'s net one step finer (`finer` not 0) or coarser: fitted
//!   again with its guides at tolerances a step apart until its net has more control points (fewer), its own tolerance
//!   from then on what that net holds its vertices within (found, not asked); one step to undo; no such net: why said
//!   (info `refused`), nothing changed. The info adds `patch` as `edit_patch_tol`'s.
//! - `edit_patch_tol(region, tol)`: patch region `region` fitted again at `tol` (as `edit_patch` reads it), with its
//!   guides (patch::fit_guided), `tol` its own tolerance from then on (one no net reaches: a draft at it): one step to
//!   undo; refused (not a patch region, at it already, or no patch fitted): why said (info `refused` for the last),
//!   nothing changed. Info
//!   adds `patch` as `edit_patch_guides` does, with `tol`. A patch region's own tolerance is the one its refits use
//!   (a stroke's end, its guides set, a retype back to a patch), kept through undo and redo, and applied as its group's
//!   (painting::Patched's `tol`: the group's tolerance, which the deviation's verdict and the solid's judge it by), so
//!   the regions opened from that painting have it again;
//! - `edit_patch_guides(region)`: patch region `region`'s guides (its U and V curves, the page's Patch mode) set to
//!   those the page wrote in `edit_guides(words)`'s buffer, its patch fitted again to follow them (patch::fit_guided
//!   at its tolerance: each curve an iso-parameter line of it). The buffer, little-endian u32 words: the curves'
//!   count, then each curve's way (0 U: one v all along it; 1 V: one u; plus 2 where the curve is marked a curvature
//!   break, the surface's curvature free to jump across it: patch::Guide's `jump`, its level a double knot), its base
//!   edges' count b and its edges' count e, then its b base edges (each the two facets it lies between and its stop flag, 0 or 1) and its e edges in order
//!   along it (each the two facets it lies between: the line the page tracked from the base edges, as seams are). A
//!   curve fitted through vertices instead (RFC 0008) has 4 more in its way, and then: the count p of the vertices
//!   clicked and the count c of its crossings of the mesh's edges, the tolerance it was fitted at (mm, f32 bits), its p
//!   vertices (each a facet and its corner, 0..2) and its c crossings in order along it (each a facet, its side k from
//!   corner k to the next, the share of the way along it, and the curve's place there, x y z: f32 bits). One
//!   step to undo; not a patch region: why said, nothing changed; no patch fitted with them: why said (info
//!   `unfitted`), and the curves are the region's all the same, none followed yet (their `use` null), its patch the one
//!   it had, one step: the region's next fit takes them. Info
//!   adds `patch` as `edit_patch` does, with `guides` ([`Curve`]: each its `way`, `jump` (a curvature break),
//!   `bases`, `edges` count, `use` and `why`; a fitted one its `points`, each [facet, corner], and `tol` too). A patch region keeps its guides through its refits (a stroke's end, a retype back to a patch), undo and
//!   redo, and an edit applied (lib.rs's `patch_guides`, by group: the regions opened from that painting have them
//!   again); a region's info lists them (`guides`);
//!   A curve may run along the patch's outer border instead of inside it: a wall, that side of the domain then along
//!   its axis (each edge between a facet of the patch and one of the face beside it, or, where the mesh ends there, the
//!   facet and u32::MAX - 2 + k, k the facet's side; patch::fit_guided says which walls it cannot lay, and why);
//! - `edit_patch_auto(region, auto)`: whether patch region `region`'s map lays by itself what no curve lays (the
//!   border's corners it finds, the turn by its longest side): 1, as every patch begins, or 0, the curves alone
//!   (patch::fit_drawn), its patch fitted again so. One step to undo; refused, or so already: why said, nothing
//!   changed. Kept as the guides are; a region's info has it (`auto`), and info adds `patch` as `edit_patch_guides`;
//! - `edit_patch_drawn(region)`: patch region `region`'s patch drawn as `patch(group)` draws a group's (patches.rs:
//!   the info, headed `region`, and `patch_control`, `patch_grid`, `patch_lines`); nothing changed, no step;
//! - `edit_remove(region)`, `edit_retype(region, kind, seed, tol)` (a region made a patch fitted at `tol`, 0: its own; refused: nothing changed, why said), `edit_clear()`,
//!   `edit_discard()` (back to the painting as it was opened), `edit_undo()`, `edit_redo()`;
//! - on several regions at once, their numbers written by the page in `edit_list(words)`'s buffer (u32 each; one that
//!   is no region: an error, nothing changed), each call one step to undo: `edit_merge(seed)` (two or more made one:
//!   all their facets the region of facet `seed`, or of their first facet where `seed` is not theirs, the others gone,
//!   fitted by Auto, the kind the NG walk reads on them from `seed`, held within the loosest of their tolerances; a
//!   hand's region from then on, with no group and no guides; its farthest corner past that tolerance is said, the
//!   merge kept), `edit_remove_listed()` (each removed, its facets unpainted), `edit_retype_listed(kind, tol)` (each
//!   fitted as `kind` as `edit_retype` fits one, from its first facet; the ones refused left as they were, and said);
//! - `edit_remove_demoted()`: the faces the solid of the painting opened demoted to facets (brep's demotions: faces
//!   on a surface whose neighbours' surfaces do not meet near the mesh) unpainted, as the eraser unpaints them, each
//!   region that lost facets fitted again, one left with none gone. Only a face whose facets are all still in the
//!   region that held them when the painting was opened, that region still on the surface it had then: a face whose
//!   region changed since is left, and said. Refused when no solid was built of the painting opened (lib.rs's
//!   `solid()`, while it is kept), or the editor was opened from the input. Info adds `demoted`: `faces` (the solid's
//!   demoted), `unpainted` (faces), `facets` (unpainted), `left` (faces whose region changed), `already` (faces with
//!   no facet painted).
//!
//! The kinds by number in the calls: 0 Auto, 1 plane, 2 cylinder, 3 cone, 4 sphere, 5 torus, 6 a patch, 7 a linear
//! extrusion (patch::fit_extruded_near: a patch straight along one direction, `kind` "extrusion"; fitted again as one when
//! its facets change; `edit_patch_step`, `edit_patch_tol`, `edit_patch_drawn` and `edit_patch_guides` take it as a patch
//! (its V curves lines along the sweep, which fix its direction, one marked a break a double knot of its profile:
//! patch::fit_extruded_along; a U curve is not followed), `edit_patch_auto` does not; a stroke and a retype to it take `tol` as a patch's do, and where no extrusion holds every
//! vertex within it the nearest is the region's, a draft; facets on one plane are refused).
//!
//! A region a hand made holds its facets within the mesh's tolerance, a patch within the one asked for it (the mesh's
//! unless given); one taken from the painting keeps
//! its own, and one `edit_paint_rest` made has the loop's own for it, as a painting's regions do. `edit_apply()` makes the regions a painting (painting::painted_with: each region's connected parts a group
//! on its surface, each patch region's on its patch, the facets no region holds groups with none; of bodies painted
//! apart, each body's own), measured and judged as a painting's (lib.rs,
//! painting_output), which replaces the painting kept, its info's `edited` saying what the hand changed; the editor
//! goes. `edit_close()` lets it go with nothing applied.
//!
//! Each call answers 0 (done) or 1 (an error: info {"error": ...}). Its info (JSON): `said` (what it did, or why it did
//! nothing), `regions` (each region changed: `region` its number, `kind` (null while a new region's stroke is open;
//! "patch" for a patch), `p` its surface's numbers (manual.rs's; empty for a patch), `surface` (for a patch: its
//! `degree`, `net` and `domain`), `tol`, `facets`, `worst` its farthest corner from its surface,
//! `group` the painting's group it was opened from, or null), `gone` (the regions no more), `count` (regions),
//! `unpainted` (facets), `undo` and `redo` (steps), `changed` (whether the painting differs from the one opened; not
//! said by a brush's call: null), and for a brush call `region` (the region it paints, -1 for the eraser). And
//! `edit_ptr`/`edit_len`: the facets it changed, each its number and its region now (two little-endian u32;
//! u32::MAX unpainted); opened, every facet a region holds. And `edit_dist_ptr`/`edit_dist_len`: for every facet of
//! each patch region the info lists, what the page colours it by (Deviation, Face distance), as it works out from `p`
//! for the other kinds: 28 bytes a facet, little-endian: its number (u32), then the signed distances from the patch
//! (mm, positive on the side its normal points, toward the facets' outside) of its corners 0, 1, 2 and of the middles
//! of its sides 0-1, 1-2, 2-0 (six f32; NaN where no nearest point was found); empty when the info lists no patch
//! region, and for a brush's call (it changes no surface: the stroke's end fits them, and says them).

pub mod save;

use super::manual::{Opened, num, numbers, opened, surface_json};
use super::{Basis, Kept, State, esc, painting_output, state};
use std::sync::Arc;
use untessellator_core::brep::Brep;
use untessellator_core::cloud::Cloud;
use untessellator_core::fit_ng::{fit_region_why, refit_region_why};
use untessellator_core::geom::{V3, normalize};
use untessellator_core::measurements::{self, FaceTol};
use untessellator_core::mesh::Mesh;
use untessellator_core::nurbs::Nurbs;
use untessellator_core::painting::{self, Explorer, ExplorerNg, patch_kind};
use untessellator_core::patch;
use untessellator_core::pipeline;
use untessellator_core::surface::{Kind, Surface};
use untessellator_core::watch::Watch;

/// No region: a facet unpainted.
const NONE: usize = usize::MAX;
/// How far a region's facets may lie from its surface for a fit to see them on it, x its tolerance: the walks' own reach
/// (painting::SHORT_REACH).
const REACH: f64 = 2.5;
/// The kinds by their numbers in the calls (0: Auto).
const KINDS: [Kind; 5] = [Kind::Plane, Kind::Cylinder, Kind::Cone, Kind::Sphere, Kind::Torus];
/// A patch's number in the calls, after the five kinds (Auto never chooses it).
const PATCH: u32 = 6;
/// A linear extrusion's number in the calls (Auto never chooses it).
const EXTRUSION: u32 = 7;

/// A region being edited: its surface or its patch (neither while the stroke that makes it is open), the tolerance it
/// holds its facets within, its farthest corner from its surface, the painting's group it was opened from, and a
/// patch's guides with what its last fit made of each.
#[derive(Clone, Debug, PartialEq)]
struct Region {
    surface: Option<Surface>,
    /// A patch's surface (`surface` none then); shared, as the steps to undo hold copies of the region.
    patch: Option<Arc<Nurbs>>,
    tol: f64,
    worst: f64,
    group: Option<usize>,
    /// Its guides (kept whatever its kind, followed while it is a patch), and what the fit made of each (empty: not
    /// fitted with them yet).
    guides: Vec<Curve>,
    uses: Vec<patch::Use>,
    /// Its map laid by its guides alone (patch::fit_drawn), nothing found by itself.
    by_hand: bool,
}

/// A side k of a facet with none beside it, as the second facet of an edge: OPEN + k.
const OPEN: u32 = u32::MAX - 2;

/// A guide of a patch region as the page draws it (Patch mode's U and V curves, tracked as seams are, or along the
/// patch's border: a wall): its way, whether it is marked a curvature break, its base edges (each the two facets it
/// lies between, or a facet and OPEN + its side where the mesh ends, and its stop flag), and its edges in order along
/// it (each as a base edge's two). Or `fit`, with no edges: a curve fitted through vertices.
#[derive(Clone, Debug, PartialEq)]
pub struct Curve {
    way: patch::Way,
    jump: bool,
    bases: Vec<(u32, u32, bool)>,
    edges: Vec<(u32, u32)>,
    fit: Option<Fitted>,
}

/// A curve the page fitted through vertices, over the facets where no edges run along it (web/curve.js).
#[derive(Clone, Debug, PartialEq)]
struct Fitted {
    /// The tolerance it was fitted at (mm).
    tol: f32,
    /// The vertices clicked, each a facet and its corner.
    points: Vec<(u32, u32)>,
    /// Where it crosses the mesh's edges, in order.
    on: Vec<Crossed>,
}

/// A curve's crossing of side `side` of facet `facet`, `share` of the way along it; `place`: the curve's own point there.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Crossed {
    facet: u32,
    side: u32,
    share: f32,
    place: [f32; 3],
}

impl Curve {
    /// It as patch::Guide takes it. A crossing on a facet that is not there is a gap in it.
    fn guide(&self, mesh: &Mesh) -> patch::Guide {
        let Some(fit) = &self.fit else {
            return patch::Guide { way: self.way, points: self.points(mesh), jump: self.jump, on: Vec::new() };
        };
        let corner = |f: u32, k: u32| if (f as usize) < mesh.count { mesh.corner(f as usize, k as usize % 3) } else { [f64::NAN; 3] };
        patch::Guide {
            way: self.way,
            jump: self.jump,
            points: fit.on.iter().map(|x| x.place.map(f64::from)).collect(),
            on: fit
                .on
                .iter()
                .map(|x| patch::Crossing { ends: [corner(x.facet, x.side), corner(x.facet, x.side + 1)], share: f64::from(x.share) })
                .collect(),
        }
    }

    /// It in the words [`curves_read`] reads, after those in `w`.
    fn words(&self, w: &mut Vec<u32>) -> Result<(), String> {
        let count = |x: usize| u32::try_from(x).map_err(|_| "too many curves to save".to_string());
        let way = u32::from(self.way == patch::Way::V) + 2 * u32::from(self.jump);
        if let Some(fit) = &self.fit {
            w.extend([way + 4, count(fit.points.len())?, count(fit.on.len())?, fit.tol.to_bits()]);
            w.extend(fit.points.iter().flat_map(|&(f, k)| [f, k]));
            for x in &fit.on {
                w.extend([x.facet, x.side, x.share.to_bits()]);
                w.extend(x.place.map(f32::to_bits));
            }
            return Ok(());
        }
        w.extend([way, count(self.bases.len())?, count(self.edges.len())?]);
        w.extend(self.bases.iter().flat_map(|&(a, b, stop)| [a, b, u32::from(stop)]));
        w.extend(self.edges.iter().flat_map(|&(a, b)| [a, b]));
        Ok(())
    }

    /// Its vertices along it on `mesh` (each edge's two corners its facets share, edge after edge, the corner two
    /// edges share once), as patch::Guide takes them. An edge whose facets share no side is left out.
    fn points(&self, mesh: &Mesh) -> Vec<V3> {
        let side = |(a, b): (u32, u32)| -> Option<[V3; 2]> {
            let (a, open) = (a as usize, b.checked_sub(OPEN));
            if let Some(k) = open.filter(|_| a < mesh.count) {
                return Some([mesh.corner(a, k as usize), mesh.corner(a, (k as usize + 1) % 3)]);
            }
            let b = b as usize;
            if a >= mesh.count || b >= mesh.count {
                return None;
            }
            let ca = [mesh.corner(a, 0), mesh.corner(a, 1), mesh.corner(a, 2)];
            let cb = [mesh.corner(b, 0), mesh.corner(b, 1), mesh.corner(b, 2)];
            let shared: Vec<V3> = ca.into_iter().filter(|p| cb.contains(p)).collect();
            if let [p, q] = shared[..] { Some([p, q]) } else { None }
        };
        let sides: Vec<[V3; 2]> = self.edges.iter().filter_map(|&e| side(e)).collect();
        let mut out: Vec<V3> = Vec::with_capacity(sides.len() + 1);
        for (i, &[p, q]) in sides.iter().enumerate() {
            // each side laid from the corner the line came by (the first: away from the next side)
            let [p, q] = match out.last() {
                Some(&last) if last == q => [q, p],
                Some(_) => [p, q],
                None => match sides.get(i + 1) {
                    Some(next) if next.contains(&p) && !next.contains(&q) => [q, p],
                    _ => [p, q],
                },
            };
            if out.last() != Some(&p) {
                out.push(p);
            }
            out.push(q);
        }
        out
    }

    /// As the info says it: its way, whether it is a break, its base edges, its edges' count, and what the fit made of
    /// it (`uses`).
    fn json(&self, used: Option<&patch::Use>) -> String {
        let bases: Vec<String> = self.bases.iter().map(|&(a, b, stop)| format!("[{a},{b},{}]", u32::from(stop))).collect();
        let (name, why) = match used {
            Some(u) => (format!("\"{}\"", use_named(u)), format!("\"{}\"", esc(&u.why()))),
            None => ("null".to_string(), "null".to_string()),
        };
        let fit = self.fit.as_ref().map_or(String::new(), |f| {
            let points: Vec<String> = f.points.iter().map(|&(t, k)| format!("[{t},{k}]")).collect();
            format!("\"points\":[{}],\"tol\":{},", points.join(","), f.tol)
        });
        format!(
            "{{\"way\":\"{}\",\"jump\":{},{fit}\"bases\":[{}],\"edges\":{},\"use\":{name},\"why\":{why}}}",
            if self.way == patch::Way::U { "u" } else { "v" },
            self.jump,
            bases.join(","),
            self.edges.len()
        )
    }
}

/// A guide's use as the info names it.
fn use_named(u: &patch::Use) -> &'static str {
    match u {
        patch::Use::Used => "used",
        patch::Use::Outside => "outside",
        patch::Use::Hole => "hole",
        patch::Use::Edge => "edge",
        patch::Use::Corner => "corner",
        patch::Use::Sides => "sides",
        patch::Use::SameWay => "sameWay",
        patch::Use::Overlaps => "overlaps",
        patch::Use::Unordered => "unordered",
        patch::Use::Folds => "folds",
        patch::Use::Unsolved => "unsolved",
        patch::Use::Loose => "loose",
        patch::Use::Section => "section",
        patch::Use::Bent => "bent",
    }
}

/// The curves in the page's buffer (see the module's `edit_patch_guides`). Malformed: why.
fn curves_read(words: &[u32]) -> Result<Vec<Curve>, String> {
    let mut at = 0usize;
    let mut next = || -> Result<u32, String> {
        let w = words.get(at).copied().ok_or_else(|| format!("the guides' buffer ends at word {at}"))?;
        at += 1;
        Ok(w)
    };
    let n = next()? as usize;
    // a curve takes three words at least
    if n > words.len() / 3 {
        return Err(format!("{n} curves in {} words", words.len()));
    }
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let w = next()?;
        if w > 7 {
            return Err(format!("no way {w}: 0 (U) or 1 (V), plus 2 for a curvature break, plus 4 for one fitted"));
        }
        let (way, jump) = (if w & 1 == 0 { patch::Way::U } else { patch::Way::V }, w & 2 != 0);
        let (b, e) = (next()? as usize, next()? as usize);
        if w & 4 != 0 {
            let fit = fitted_read(b, e, words.len(), &mut next)?;
            out.push(Curve { way, jump, bases: Vec::new(), edges: Vec::new(), fit: Some(fit) });
            continue;
        }
        if b == 0 || 3 * b + 2 * e > words.len() {
            return Err(format!("a curve of {b} base edges and {e} edges in {} words", words.len()));
        }
        let mut bases = Vec::with_capacity(b);
        for _ in 0..b {
            bases.push((next()?, next()?, next()? != 0));
        }
        let mut edges = Vec::with_capacity(e);
        for _ in 0..e {
            edges.push((next()?, next()?));
        }
        out.push(Curve { way, jump, bases, edges, fit: None });
    }
    if at != words.len() {
        return Err(format!("{} words after the curves", words.len() - at));
    }
    Ok(out)
}

/// A fitted curve of `p` vertices and `c` crossings out of a buffer of `len` words, from its tolerance on.
fn fitted_read(p: usize, c: usize, len: usize, next: &mut impl FnMut() -> Result<u32, String>) -> Result<Fitted, String> {
    if p < 2 || c < 2 || p > len / 2 || c > len / 6 {
        return Err(format!("a fitted curve of {p} vertices and {c} crossings in {len} words"));
    }
    let tol = f32::from_bits(next()?);
    if !(tol > 0.0 && tol.is_finite()) {
        return Err(format!("a fitted curve's tolerance of {tol}"));
    }
    let corner = |next: &mut dyn FnMut() -> Result<u32, String>| -> Result<(u32, u32), String> {
        let (f, k) = (next()?, next()?);
        if k < 3 { Ok((f, k)) } else { Err(format!("a facet's corner {k}")) }
    };
    let mut points = Vec::with_capacity(p);
    for _ in 0..p {
        points.push(corner(next)?);
    }
    let mut on = Vec::with_capacity(c);
    for _ in 0..c {
        let (facet, side) = corner(next)?;
        let mut num = || next().map(f32::from_bits);
        let (share, place) = (num()?, [num()?, num()?, num()?]);
        if !((0.0..=1.0).contains(&share) && place.iter().all(|x| x.is_finite())) {
            return Err("a fitted curve's crossing off its edge".into());
        }
        on.push(Crossed { facet, side, share, place });
    }
    Ok(Fitted { tol, points, on })
}

/// The curves as the fits take them.
fn guides_of(mesh: &Mesh, curves: &[Curve]) -> Vec<patch::Guide> {
    curves.iter().map(|c| c.guide(mesh)).collect()
}

/// A patch fitted for a region's facets: the fit, and those of the facets it was fitted without (ascending), where
/// their border touched itself (patch::unpinched).
struct Laid {
    fit: patch::Guided,
    gone: Vec<usize>,
}

/// The facets `tris` (ascending) fitted as one patch at `tol` with the curves `curves`, its map laid by them alone
/// (`by_hand`) or with what it finds itself (with no curve: its border's walls, RFC 0006, 8.5). Where no net holds
/// every vertex within `tol` the nearest fit is the answer (the `_near` fits: its farthest vertex past `tol`, a draft
/// to mend); where the facets' border touches itself, or they are not in one piece, the fit of those left without the
/// facets that make it so (`Laid::gone`). Refused: why.
fn patch_on(mesh: &Mesh, tris: &[usize], tol: f64, curves: &[Curve], by_hand: bool) -> Result<Laid, patch::Refused> {
    let guides = guides_of(mesh, curves);
    let fit = |tris: &[usize]| -> Result<patch::Guided, patch::Refused> {
        // no curve drawn and the layout its own: the patch finds its walls (patch::fit_found: the smallest net of the
        // layouts, never larger than the fit without guides); the walls found are not the region's curves
        if !by_hand && guides.is_empty() {
            return patch::fit_found_near(mesh, tris, tol, 0, &Watch::none()).map(|(_, g)| patch::Guided {
                uses: Vec::new(),
                levels: Vec::new(),
                ..g
            });
        }
        let fit = if by_hand { patch::fit_drawn_near } else { patch::fit_guided_near };
        fit(mesh, tris, tol, &guides, &Watch::none())
    };
    laid(mesh, tris, fit)
}

/// The facets `tris` (ascending) fitted as one linear extrusion at `tol` (patch::fit_extruded_along_near: its V curves
/// lines along the sweep, which fix its direction), as [`patch_on`]
/// where none holds every vertex within it (the nearest: a draft), and where their border touches itself or they are not
/// in one piece. Refused: why.
fn extruded_on(mesh: &Mesh, tris: &[usize], tol: f64, curves: &[Curve]) -> Result<Laid, patch::Refused> {
    let guides = guides_of(mesh, curves);
    laid(mesh, tris, |tris| patch::fit_extruded_along_near(mesh, tris, tol, &guides, &Watch::none()))
}

/// The facets `tris` (ascending) of region `v`, on a patch or an extrusion, fitted again at `tol` as what it is: an
/// extrusion as one with its lines, a patch with its curves and its layout.
fn again_on(mesh: &Mesh, tris: &[usize], tol: f64, v: &Region) -> Result<Laid, patch::Refused> {
    if v.extruded() { extruded_on(mesh, tris, tol, &v.guides) } else { patch_on(mesh, tris, tol, &v.guides, v.by_hand) }
}

/// `tris` fitted by `fit`, or those left of them once their border no more touches itself and they are in one piece.
fn laid(mesh: &Mesh, tris: &[usize], fit: impl Fn(&[usize]) -> Result<patch::Guided, patch::Refused>) -> Result<Laid, patch::Refused> {
    match fit(tris) {
        Ok(fit) => Ok(Laid { fit, gone: Vec::new() }),
        Err(why @ (patch::Refused::Tangled | patch::Refused::Apart)) => {
            let Ok(left) = patch::unpinched(mesh, tris, &Watch::none()) else { return Err(why) };
            let gone: Vec<usize> = tris.iter().copied().filter(|t| left.binary_search(t).is_err()).collect();
            if left.is_empty() || gone.is_empty() {
                return Err(why);
            }
            Ok(Laid { fit: fit(&left)?, gone })
        }
        Err(why) => Err(why),
    }
}

/// The facets a patch was fitted without (`Laid::gone`) unpainted in `step`, and what is said of them (nothing of none).
fn let_go(ed: &mut Editor, gone: &[usize], step: &mut Step) -> String {
    for &t in gone {
        ed.set_owner(t, NONE, step);
    }
    if gone.is_empty() { String::new() } else { format!("; {} left unpainted where its border touched itself", counted(gone.len(), "facet")) }
}

/// What is said of a patch or an extrusion (`swept`) whose farthest vertex lies past its tolerance
/// (a nearest fit), nothing of one within it.
fn past(worst: f64, tol: f64, swept: bool) -> String {
    if worst > tol {
        let curves = if swept { "sweep lines" } else { "curves" };
        format!(", past its tolerance of {tol:.3e} mm: a draft, to mend with {curves}, seams, a finer net or a larger tolerance")
    } else {
        String::new()
    }
}

impl Region {
    /// Its kind's name ("plane" .. "torus", "patch"); none while its stroke is open.
    fn kind_name(&self) -> Option<&'static str> {
        self.patch.as_deref().map(patch_kind).or_else(|| self.surface.map(|s| kind_named(s.kind())))
    }

    /// Whether it lies on a surface or a patch (not a new region whose stroke is open).
    fn surfaced(&self) -> bool {
        self.surface.is_some() || self.patch.is_some()
    }

    /// Whether it is on a linear extrusion.
    fn extruded(&self) -> bool {
        self.patch.as_deref().is_some_and(|n| n.extrusion().is_some())
    }

    /// What a curve drawn on it is called (an extrusion's, with one across the sweep among them: a guide).
    fn line_word(&self) -> &'static str {
        match (self.extruded(), self.guides.iter().any(|c| c.way == patch::Way::U)) {
            (true, true) => "guide",
            (true, false) => "sweep line",
            (false, _) => "curve",
        }
    }

    /// Whether it is on a patch that has a layout: any but a linear extrusion.
    fn freeform(&self) -> bool {
        self.patch.is_some() && !self.extruded()
    }
}

/// One step to undo: each facet's region before and after (in the order changed), each region's before and after.
#[derive(Default, Debug)]
struct Step {
    facets: Vec<(usize, usize, usize)>,
    regions: Vec<(usize, Option<Region>, Option<Region>)>,
}

/// A brush stroke under way: its changes so far, the region it made (if any) and the first facet painted into it, the
/// regions it touched.
#[derive(Default)]
struct Stroke {
    step: Step,
    made: Option<usize>,
    first: Option<usize>,
    touched: Vec<usize>,
}

/// The editing (see the module): each facet's region, the regions (by number; a region gone stays a None, so the
/// numbers hold through undo), how many facets each holds, the state opened, the steps to undo and redo.
pub struct Editor {
    /// The mesh opened from the input; none when opened from the painting kept (its mesh is the kept one's).
    own: Option<Mesh>,
    from_input: bool,
    face: FaceTol,
    /// The info and report's settings of a painting applied from the input.
    basis: Basis,
    owner: Vec<usize>,
    regions: Vec<Option<Region>>,
    counts: Vec<usize>,
    unpainted: usize,
    opened: (Vec<usize>, Vec<Option<Region>>),
    undo: Vec<Step>,
    redo: Vec<Step>,
    stroke: Option<Stroke>,
    /// The painting kept it was opened from (lib.rs's count of paintings kept); none from the input.
    serial: Option<u64>,
    // the brush's facets seen, by the call's stamp
    seen: Vec<u32>,
    stamp: u32,
}

/// The faces a solid demoted to facets (Brep::demotions), each as the mesh's facets it lies on (ascending), and which
/// painting kept the solid was built from (lib.rs's count of paintings kept; none: not known, so never used).
#[derive(Debug, Default)]
pub struct Demoted {
    pub(crate) serial: Option<u64>,
    faces: Vec<Vec<usize>>,
}

impl Demoted {
    /// None: no solid built.
    pub const fn empty() -> Demoted {
        Demoted { serial: None, faces: Vec::new() }
    }

    /// The faces `b` demoted, each as the facets of its mesh whose face (Brep::facet_face) is one of the facet faces
    /// it became; the painting it was built from not known yet.
    pub fn of(b: &Brep) -> Demoted {
        let mut which = vec![NONE; b.faces.len()];
        for (k, d) in b.demotions.iter().enumerate() {
            for &f in &d.faces {
                if let Some(w) = which.get_mut(f) {
                    *w = k;
                }
            }
        }
        let mut faces = vec![Vec::new(); b.demotions.len()];
        for (t, &f) in b.facet_face.iter().enumerate() {
            if let Some(&k) = which.get(f)
                && let Some(list) = faces.get_mut(k)
            {
                list.push(t);
            }
        }
        Demoted { serial: None, faces }
    }
}

/// What an operation did: its changes and what it says; `listed`, facets the answer gives instead of those changed
/// (the space of `edit_patch_space`, which changes nothing).
struct Done {
    step: Step,
    said: String,
    extra: String,
    changed: bool,
    listed: Option<Vec<usize>>,
}

impl Done {
    fn said(said: impl Into<String>) -> Done {
        Done { step: Step::default(), said: said.into(), extra: String::new(), changed: true, listed: None }
    }
}

impl Editor {
    fn new(own: Option<Mesh>, count: usize, face: FaceTol, basis: Basis) -> Editor {
        Editor {
            from_input: own.is_some(),
            own,
            face,
            basis,
            owner: vec![NONE; count],
            regions: Vec::new(),
            counts: Vec::new(),
            unpainted: count,
            opened: (Vec::new(), Vec::new()),
            undo: Vec::new(),
            redo: Vec::new(),
            stroke: None,
            serial: None,
            seen: vec![0; count],
            stamp: 0,
        }
    }

    /// Facet `t` into region `to` (NONE: unpainted), the change kept in `step`.
    fn set_owner(&mut self, t: usize, to: usize, step: &mut Step) {
        let from = self.owner[t];
        if from == to {
            return;
        }
        self.put_owner(t, to);
        step.facets.push((t, from, to));
    }

    fn put_owner(&mut self, t: usize, to: usize) {
        let from = self.owner[t];
        if from == NONE {
            self.unpainted -= 1;
        } else if let Some(c) = self.counts.get_mut(from) {
            *c = c.saturating_sub(1);
        }
        if to == NONE {
            self.unpainted += 1;
        } else if let Some(c) = self.counts.get_mut(to) {
            *c += 1;
        }
        self.owner[t] = to;
    }

    /// Region `r` set to `to`, the change kept in `step`.
    fn set_region(&mut self, r: usize, to: Option<Region>, step: &mut Step) {
        let from = self.regions[r].clone();
        if from == to {
            return;
        }
        self.regions[r] = to.clone();
        step.regions.push((r, from, to));
    }

    /// A new region's number (its region set by the caller).
    fn add_region(&mut self) -> usize {
        self.regions.push(None);
        self.counts.push(0);
        self.regions.len() - 1
    }

    /// `step` undone (`back`) or done again.
    fn replay(&mut self, step: &Step, back: bool) {
        if back {
            for &(t, from, _) in step.facets.iter().rev() {
                self.put_owner(t, from);
            }
            for (r, from, _) in step.regions.iter().rev() {
                self.regions[*r] = from.clone();
            }
        } else {
            for &(t, _, to) in &step.facets {
                self.put_owner(t, to);
            }
            for (r, _, to) in &step.regions {
                self.regions[*r] = to.clone();
            }
        }
    }

    /// Region `r`'s facets, ascending.
    fn facets_of(&self, r: usize) -> Vec<usize> {
        (0..self.owner.len()).filter(|&t| self.owner[t] == r).collect()
    }

    /// Whether the painting differs from the one opened.
    fn changed(&self) -> bool {
        let (owner, regions) = &self.opened;
        self.owner != *owner || self.regions.iter().enumerate().any(|(r, v)| regions.get(r).map_or(v.is_some(), |w| w != v))
    }

    /// How many regions differ from the painting opened (made, gone, refitted, or holding other facets).
    fn regions_changed(&self) -> usize {
        let (owner, regions) = &self.opened;
        let mut differs = vec![false; self.regions.len()];
        for (r, v) in self.regions.iter().enumerate() {
            differs[r] = regions.get(r).map_or(v.is_some(), |w| w != v);
        }
        for (&now, &was) in self.owner.iter().zip(owner) {
            if now != was {
                for r in [now, was] {
                    if let Some(d) = differs.get_mut(r) {
                        *d = true;
                    }
                }
            }
        }
        differs.iter().filter(|&&d| d).count()
    }

    /// The painting as it is now the one opened, to compare with and discard back to.
    fn seal(&mut self) {
        self.opened = (self.owner.clone(), self.regions.clone());
    }

    /// The regions alive.
    fn alive(&self) -> usize {
        self.regions.iter().filter(|v| v.is_some()).count()
    }
}

/// The farthest corner of `tris` from `s` (0 for none).
fn worst_of(mesh: &Mesh, tris: &[usize], s: &Surface) -> f64 {
    let mut worst = 0.0f64;
    for &t in tris {
        for k in 0..3 {
            worst = worst.max(s.distance(mesh.corner(t, k)).abs());
        }
    }
    worst
}

fn kind_named(k: Kind) -> &'static str {
    k.name()
}

/// The kind asked by its number (1 plane .. 5 torus; else none: Auto).
fn kind_asked(kind: u32) -> Option<Kind> {
    usize::try_from(kind).ok().and_then(|k| k.checked_sub(1)).and_then(|k| KINDS.get(k).copied())
}

/// What a region is asked to be fitted as, by its number in the calls (0 Auto, 1 plane .. 5 torus, 6 a patch; any
/// other: Auto), 7 a linear extrusion.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Asked {
    Auto,
    Kind(Kind),
    Patch,
    Extrusion,
}

impl Asked {
    fn of(kind: u32) -> Asked {
        match kind {
            PATCH => Asked::Patch,
            EXTRUSION => Asked::Extrusion,
            _ => kind_asked(kind).map_or(Asked::Auto, Asked::Kind),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Asked::Auto => "auto",
            Asked::Kind(k) => kind_named(k),
            Asked::Patch => "patch",
            Asked::Extrusion => "extrusion",
        }
    }
}

/// The farthest corner of `tris` from the patch `n` (0 for none).
fn worst_on(mesh: &Mesh, tris: &[usize], n: &Nurbs) -> f64 {
    let mut worst = 0.0f64;
    for &t in tris {
        for k in 0..3 {
            worst = worst.max(n.distance(mesh.corner(t, k)).abs());
        }
    }
    worst
}

/// A region's surface, its patch (one of the two), and their farthest corner from it.
type OnFitted = (Option<Surface>, Option<Arc<Nurbs>>, f64, Vec<usize>);

/// What `tris` lie on, fitted as `asked` and held within `tol`: an analytic surface ([`fit_as`]) or a patch
/// ([`patch_on`] with no curves: maybe a draft past `tol`), their farthest corner from it, and the facets a patch was
/// fitted without. Refused: why.
fn fitted(mesh: &Mesh, tris: &[usize], asked: Asked, seed: usize, tol: f64, face: FaceTol) -> Result<OnFitted, String> {
    match asked {
        Asked::Patch => {
            patch_on(mesh, tris, tol, &[], false).map(|l| (None, Some(Arc::new(l.fit.patch.surface)), l.fit.patch.worst, l.gone)).map_err(|r| r.why())
        }
        Asked::Extrusion => {
            extruded_on(mesh, tris, tol, &[]).map(|l| (None, Some(Arc::new(l.fit.patch.surface)), l.fit.patch.worst, l.gone)).map_err(|r| r.why())
        }
        Asked::Kind(k) => fit_as(mesh, tris, Some(k), seed, tol, face).map(|s| (Some(s), None, worst_of(mesh, tris, &s), Vec::new())),
        Asked::Auto => fit_as(mesh, tris, None, seed, tol, face).map(|s| (Some(s), None, worst_of(mesh, tris, &s), Vec::new())),
    }
}

/// The kind the NG walk reads from `seed` walking `tris` alone (every other facet fenced), and its surface.
fn walked(mesh: &Mesh, tris: &[usize], seed: usize, face: FaceTol) -> Surface {
    let mut walls = vec![0usize; mesh.count];
    for &t in tris {
        walls[t] = NONE;
    }
    // what was painted by hand is one region whatever seams cross it: no barriers
    let explorer = ExplorerNg { overlap: false, barriers: None };
    explorer.explore(seed, mesh, &walls, face, mesh.exact(), &Watch::none()).surface
}

/// `tris` fitted as `kind` (none: the kind the NG walk reads on them from `seed`, its fit as that kind, else the walk's
/// own surface), held within `tol`. Refused: why.
fn fit_as(mesh: &Mesh, tris: &[usize], kind: Option<Kind>, seed: usize, tol: f64, face: FaceTol) -> Result<Surface, String> {
    let reach = REACH * tol;
    match kind {
        Some(k) => fit_region_why(k, tris, mesh, reach, &Watch::none()).map(|f| f.surface).map_err(|r| r.why().to_string()),
        None => {
            let w = walked(mesh, tris, seed, face);
            Ok(fit_region_why(w.kind(), tris, mesh, reach, &Watch::none()).map_or(w, |f| f.surface))
        }
    }
}

/// "a", or "an" before a vowel.
fn article(name: &str) -> &'static str {
    if name.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" }
}

/// A region's name as the page shows it: its kind, numbered from 1 (a new one's before its kind is known: Region).
fn name_of(r: usize, v: Option<&Region>) -> String {
    let kind = v.and_then(Region::kind_name).unwrap_or("region");
    let mut c = kind.chars();
    let head: String = c.next().map(|c| c.to_ascii_uppercase()).into_iter().chain(c).collect();
    format!("{head} {}", r + 1)
}

/// Region `r` as the info says it.
fn region_json(ed: &Editor, r: usize) -> String {
    let Some(Some(v)) = ed.regions.get(r) else { return String::new() };
    let (kind, p, surface) = match (&v.surface, &v.patch) {
        (_, Some(n)) => (format!("\"{}\"", patch_kind(n)), String::new(), patch_json(n)),
        (Some(s), None) => {
            (format!("\"{}\"", kind_named(s.kind())), numbers(s).iter().map(|&x| num(x)).collect::<Vec<_>>().join(","), surface_json(s))
        }
        (None, None) => ("null".into(), String::new(), "null".into()),
    };
    format!(
        "{{\"region\":{r},\"kind\":{kind},\"p\":[{p}],\"surface\":{surface},\"tol\":{},\"facets\":{},\"worst\":{},\"group\":{},\"auto\":{},\"guides\":[{}]}}",
        num(v.tol),
        ed.counts.get(r).copied().unwrap_or(0),
        num(v.worst),
        v.group.map_or("null".into(), |g| g.to_string()),
        !v.by_hand,
        guides_json(v)
    )
}

/// A region's guides as the info lists them, each with its use in the last fit.
fn guides_json(v: &Region) -> String {
    v.guides.iter().enumerate().map(|(k, c)| c.json(v.uses.get(k))).collect::<Vec<_>>().join(",")
}

/// A patch as a region's `surface` says it: its degrees, its net's size and its domain; an extrusion's direction too.
fn patch_json(n: &Nurbs) -> String {
    let (d, c, dom) = (n.degree(), n.count(), n.domain());
    let direction = n.extrusion().map_or(String::new(), |d| {
        let d = normalize(d);
        format!("\"direction\":[{},{},{}],", num(d[0]), num(d[1]), num(d[2]))
    });
    format!(
        "{{{direction}\"degree\":[{},{}],\"net\":[{},{}],\"domain\":[[{},{}],[{},{}]]}}",
        d[0],
        d[1],
        c[0],
        c[1],
        num(dom[0][0]),
        num(dom[0][1]),
        num(dom[1][0]),
        num(dom[1][1])
    )
}

/// The signed distances from the patch `n` of facet `t`'s corners and its sides' middles: corners 0, 1, 2, then the
/// middles of sides 0-1, 1-2, 2-0 (Nurbs::nearest, each point's search started from the one before's foot).
fn patch_distances(mesh: &Mesh, t: usize, n: &Nurbs) -> [f64; 6] {
    let c = [mesh.corner(t, 0), mesh.corner(t, 1), mesh.corner(t, 2)];
    let mid = |a: [f64; 3], b: [f64; 3]| [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1]), 0.5 * (a[2] + b[2])];
    let at = [c[0], c[1], c[2], mid(c[0], c[1]), mid(c[1], c[2]), mid(c[2], c[0])];
    let mut out = [f64::NAN; 6];
    let mut start = None;
    for (k, q) in at.into_iter().enumerate() {
        if let Some(f) = n.nearest(q, start) {
            out[k] = f.distance;
            start = Some(f.uv);
        }
    }
    out
}

/// The distances the page colours a patch's facets by (Deviation, Face distance), for every facet of each patch region
/// of `regions`: 28 bytes a facet, little-endian: its number (u32), then six f32 ([`patch_distances`]).
fn distances_of(mesh: &Mesh, ed: &Editor, regions: &[usize]) -> Vec<u8> {
    let patches: Vec<(usize, &Nurbs)> =
        regions.iter().filter_map(|&r| ed.regions.get(r).and_then(Option::as_ref).and_then(|v| v.patch.as_deref()).map(|n| (r, n))).collect();
    let mut out = Vec::new();
    if patches.is_empty() {
        return out;
    }
    for (t, &r) in ed.owner.iter().enumerate() {
        let Some(&(_, n)) = patches.iter().find(|(p, _)| *p == r) else { continue };
        out.extend(u32::try_from(t).unwrap_or(u32::MAX).to_le_bytes());
        for d in patch_distances(mesh, t, n) {
            out.extend((d as f32).to_le_bytes());
        }
    }
    out
}

/// The page's answer to an operation `done` on `ed`: the facets changed (each with its region now; `done.listed`'s
/// instead where it has some), the info, and the distances of the facets of each patch region the info lists
/// ([`distances_of`]; none for a brush's call).
fn answer(mesh: &Mesh, ed: &Editor, done: &Done, all: bool) -> (Vec<u8>, String, Vec<u8>) {
    let mut out = Vec::new();
    let put = |out: &mut Vec<u8>, t: usize, r: usize| {
        out.extend(u32::try_from(t).unwrap_or(u32::MAX).to_le_bytes());
        out.extend(u32::try_from(r).unwrap_or(u32::MAX).to_le_bytes());
    };
    let mut regions: Vec<usize> = done.step.regions.iter().map(|(r, ..)| *r).collect();
    if all {
        for (t, &r) in ed.owner.iter().enumerate() {
            if r != NONE {
                put(&mut out, t, r);
            }
        }
        regions = (0..ed.regions.len()).collect();
    } else if let Some(listed) = &done.listed {
        for &t in listed {
            put(&mut out, t, ed.owner.get(t).copied().unwrap_or(NONE));
        }
    } else {
        // each facet changed once, as it is now; the regions it left or joined (their counts changed)
        let mut listed = Vec::with_capacity(done.step.facets.len());
        for &(t, from, to) in &done.step.facets {
            listed.push(t);
            regions.extend([from, to].into_iter().filter(|&r| r != NONE));
        }
        listed.sort_unstable();
        listed.dedup();
        for t in listed {
            put(&mut out, t, ed.owner[t]);
        }
    }
    regions.sort_unstable();
    regions.dedup();
    let (alive, gone): (Vec<usize>, Vec<usize>) = regions.into_iter().partition(|&r| ed.regions.get(r).is_some_and(Option::is_some));
    let list: Vec<String> = alive.iter().map(|&r| region_json(ed, r)).collect();
    let gone: Vec<String> = if all { Vec::new() } else { gone.iter().map(|r| r.to_string()).collect() };
    let info = format!(
        "{{\"said\":\"{}\",\"regions\":[{}],\"gone\":[{}],\"count\":{},\"unpainted\":{},\"undo\":{},\"redo\":{},\"changed\":{}{}}}",
        esc(&done.said),
        list.join(","),
        gone.join(","),
        ed.alive(),
        ed.unpainted,
        ed.undo.len(),
        ed.redo.len(),
        if done.changed { ed.changed().to_string() } else { "null".into() },
        done.extra
    );
    // a brush's call changes no surface (the stroke's end fits them): no distances, which would be measured again
    // for every facet of a patch the brush crosses, each call
    let dist = if done.changed { distances_of(mesh, ed, &alive) } else { Vec::new() };
    (out, info, dist)
}

/// Runs `op` on the editor and its mesh, its answer set (0), or its error said (1).
fn with_editor(op: impl FnOnce(&Mesh, &mut Editor) -> Result<Done, String>) -> u32 {
    let mut guard = state();
    let st: &mut State = &mut guard;
    let out = match st.edit.as_mut() {
        None => Err("nothing opened to edit".to_string()),
        Some(ed) => {
            let mesh = match (ed.own.take(), &st.kept) {
                (Some(m), _) => Ok(Some(m)),
                (None, Some(_)) => Ok(None),
                (None, None) => Err("no mesh to edit: the painting kept was let go".to_string()),
            };
            match mesh {
                Err(e) => Err(e),
                Ok(own) => {
                    let result = match (&own, &st.kept) {
                        (Some(m), _) => op(m, ed).map(|done| answer(m, ed, &done, false)),
                        (None, Some(k)) => op(&k.mesh, ed).map(|done| answer(&k.mesh, ed, &done, false)),
                        (None, None) => Err("no mesh".into()),
                    };
                    ed.own = own;
                    result
                }
            }
        }
    };
    match out {
        Ok((changes, info, dist)) => {
            st.edit_changes = changes;
            st.edit_dist = dist;
            st.info = info.into_bytes();
            0
        }
        Err(e) => {
            st.edit_changes = Vec::new();
            st.edit_dist = Vec::new();
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

/// The editor opened (`ed`), its answer set: every region and every facet painted.
fn opened_answer(st: &mut State, mut ed: Editor, said: String) -> u32 {
    ed.seal();
    let done = Done { step: Step::default(), said, extra: String::new(), changed: true, listed: None };
    let answered = match (&ed.own, &st.kept) {
        (Some(m), _) => answer(m, &ed, &done, true),
        (None, Some(k)) => answer(&k.mesh, &ed, &done, true),
        (None, None) => (Vec::new(), String::new(), Vec::new()),
    };
    let (changes, info, dist) = answered;
    st.edit_dist = dist;
    st.edit_changes = changes;
    st.info = info.into_bytes();
    st.edit = Some(ed);
    0
}

/// Opens the painting kept for editing: each group on a surface a region (its surface, tolerance and facets), the
/// facets of the groups with none unpainted. 1 when no painting is kept.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_from_painting() -> u32 {
    let mut st = state();
    let Some(k) = st.kept.as_ref() else {
        st.info = "{\"error\":\"no painting kept: paint again\"}".as_bytes().to_vec();
        return 1;
    };
    let mut ed = from_painting(k);
    guides_given(&mut ed, &st.patch_guides);
    ed.serial = Some(st.kept_serial);
    let said = format!("{} regions from the painting, {} facets unpainted", ed.alive(), ed.unpainted);
    let exact = k.mesh.exact();
    let r = opened_answer(&mut st, ed, said);
    if r == 0 {
        let info = String::from_utf8_lossy(&st.info).to_string();
        st.info = format!("{},\"tol\":{}}}", info.strip_suffix('}').unwrap_or(&info), num(exact)).into_bytes();
    }
    r
}

/// A patch region's guides, what its fit made of each, and whether they alone lay its map, as kept beside the painting
/// applied (lib.rs's `patch_guides`, by group).
pub type Guides = (Vec<Curve>, Vec<patch::Use>, bool);

/// The guides kept by group (lib.rs's `patch_guides`, as [`guides_kept`] gave them) given to the regions opened from
/// those groups: their patch is the one fitted with them, so what the fit made of each holds too.
fn guides_given(ed: &mut Editor, kept: &[(usize, Guides)]) {
    for r in ed.regions.iter_mut().flatten() {
        if let Some((_, (g, u, by_hand))) = r.group.and_then(|id| kept.iter().find(|(g, _)| *g == id)) {
            r.guides = g.clone();
            r.uses = u.clone();
            r.by_hand = *by_hand;
        }
    }
}

fn from_painting(k: &Kept) -> Editor {
    let mesh = &k.mesh;
    let mut ed = Editor::new(None, mesh.count, k.face_tol, k.basis.clone());
    for g in &k.painted.groups {
        // a group on a surface, or on a patch (its surface none)
        let (surface, patch) = match (g.surface, &g.patch) {
            (Some(s), _) => (Some(s), None),
            (None, Some(n)) => (None, Some(Arc::new(n.clone()))),
            (None, None) => continue,
        };
        let r = ed.add_region();
        let worst = match (g.max_deviation.is_finite(), &surface, &patch) {
            (true, ..) => g.max_deviation,
            (false, Some(s), _) => worst_of(mesh, &g.tris, s),
            (false, None, Some(n)) => worst_on(mesh, &g.tris, n),
            (false, None, None) => f64::NAN,
        };
        ed.regions[r] = Some(Region {
            surface,
            patch,
            tol: g.tol.unwrap_or(mesh.exact()),
            worst,
            group: Some(g.id),
            guides: Vec::new(),
            uses: Vec::new(),
            by_hand: false,
        });
        for &t in &g.tris {
            if t < mesh.count {
                ed.put_owner(t, r);
            }
        }
    }
    ed
}

/// Opens the input (its bytes in the input buffer) for painting by hand, nothing painted: the mesh at the tolerances
/// given (mm; 0 or less: found as the flow's steps 1 and 2 find them), as manual painting opens it. Any painting kept
/// is let go. Info adds `facets`, `tol` and `tolerances` (said).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_open(tol: f64, face: f64) -> u32 {
    let given = |x: f64| (x.is_finite() && x > 0.0).then_some(x);
    let data = {
        let mut st = state();
        st.forget();
        std::mem::take(&mut st.input)
    };
    let out = opened(&data, given(tol), given(face));
    let mut st = state();
    match out {
        Ok(Opened { mesh, settings, said, from_bends }) => {
            let basis = Basis {
                tol_given: given(tol).is_some(),
                face_tol: settings.face_tol,
                face_floor: settings.face_floor,
                from_bends,
                steps: String::new(),
                memory: (0, None),
                barriers: None,
            };
            let (count, exact) = (mesh.count, mesh.exact());
            let ed = Editor::new(Some(mesh), count, settings.face_tol(), basis);
            let r = opened_answer(&mut st, ed, format!("{count} facets opened; tolerances: {said}"));
            let info = String::from_utf8_lossy(&st.info).to_string();
            let more = format!(",\"facets\":{count},\"tol\":{},\"tolerances\":\"{}\"}}", num(exact), esc(&said));
            st.info = format!("{}{more}", info.strip_suffix('}').unwrap_or(&info)).into_bytes();
            r
        }
        Err(e) => {
            st.edit = None;
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

/// The facet number the page gives (a number; anything else: none).
fn facet_at(x: f64, count: usize) -> Result<usize, String> {
    let t = if x.is_finite() && x >= 0.0 { x as usize } else { usize::MAX };
    if t < count { Ok(t) } else { Err(format!("no facet {x}")) }
}

/// The region number the page gives, a region alive.
fn region_at(ed: &Editor, x: f64) -> Result<usize, String> {
    let r = if x.is_finite() && x >= 0.0 { x as usize } else { usize::MAX };
    match ed.regions.get(r) {
        Some(Some(_)) => Ok(r),
        _ => Err(format!("no region {x}")),
    }
}

/// A step done: kept to undo (when it changed anything), the steps undone forgotten.
fn record(ed: &mut Editor, step: Step) -> Step {
    if step.facets.is_empty() && step.regions.is_empty() {
        return step;
    }
    ed.redo.clear();
    // the answer is the step's: a copy kept to undo
    let copy = Step { facets: step.facets.clone(), regions: step.regions.clone() };
    ed.undo.push(copy);
    step
}

fn no_stroke(ed: &Editor) -> Result<(), String> {
    if ed.stroke.is_some() { Err("a brush stroke is open: end it first".into()) } else { Ok(()) }
}

/// One NG walk from unpainted facet `facet` over the unpainted facets, its facets a new region on the walk's surface
/// (the mesh's tolerance), then the claims between it and those beside it (bucket_claims). On a painted facet: whose it is said, nothing changed.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_bucket(facet: f64) -> u32 {
    let seams = super::seam_pairs(&state());
    with_editor(|m, ed| bucket(m, ed, facet, &seams))
}

/// The bucket: the edges `seams` (each the two facets it lies between) barriers to its walk.
fn bucket(mesh: &Mesh, ed: &mut Editor, facet: f64, seams: &[(usize, usize)]) -> Result<Done, String> {
    no_stroke(ed)?;
    let seed = facet_at(facet, mesh.count)?;
    let held = ed.owner[seed];
    if held != NONE {
        return Ok(Done::said(format!("facet {seed} is {}'s: nothing changed", name_of(held, ed.regions[held].as_ref()))));
    }
    let barriers = super::barriers_of(mesh, seams, &Watch::none())?;
    let explorer = ExplorerNg { overlap: false, barriers: barriers.as_ref() };
    let got = explorer.explore(seed, mesh, &ed.owner, ed.face, mesh.exact(), &Watch::none());
    let tris: Vec<usize> = got.facets.iter().copied().filter(|&t| t < mesh.count && ed.owner[t] == NONE).collect();
    if tris.is_empty() {
        return Ok(Done::said(format!("the walk from facet {seed} took no facet")));
    }
    let mut step = Step::default();
    let r = ed.add_region();
    let worst = worst_of(mesh, &tris, &got.surface);
    ed.set_region(
        r,
        Some(Region {
            surface: Some(got.surface),
            patch: None,
            tol: mesh.exact(),
            worst,
            group: None,
            guides: Vec::new(),
            uses: Vec::new(),
            by_hand: false,
        }),
        &mut step,
    );
    for &t in &tris {
        ed.set_owner(t, r, &mut step);
    }
    let name = name_of(r, ed.regions[r].as_ref());
    let claimed = bucket_claims(mesh, ed, r, barriers.as_ref(), &mut step);
    let shut = barriers.map_or(String::new(), |b| format!("; {} shut to the walk by the seams drawn", counted(b.edges(), "edge")));
    let said = format!("{name} from facet {seed}: {} facets{claimed}{shut}", tris.len());
    Ok(Done { step: record(ed, step), said, extra: String::new(), changed: true, listed: None })
}

/// The claims region `new`, the bucket's just made, brings about (manual.rs's `claim`, as the NG flow's), in the same
/// `step`: the facets go with no surface fitted again, a region left with none is gone. A patch's facets stay its own.
/// What is said of them (nothing of none).
fn bucket_claims(mesh: &Mesh, ed: &mut Editor, new: usize, barriers: Option<&painting::Barriers>, step: &mut Step) -> String {
    // the regions with a surface, numbered apart; a patch's facets are another's, but of no region the claims see
    const PATCHED: usize = NONE - 1;
    let mut at = vec![PATCHED; ed.regions.len()];
    let mut numbers = Vec::new();
    let mut regions: Vec<painting::Region> = Vec::new();
    for (r, v) in ed.regions.iter().enumerate() {
        if let Some((v, surface)) = v.as_ref().and_then(|v| Some((v, v.surface.filter(|_| v.patch.is_none())?))) {
            at[r] = regions.len();
            numbers.push(r);
            regions.push(painting::Region { surface, support: Vec::new(), tol: v.tol, kept: false, cloud: Vec::new() });
        }
    }
    let mut owner: Vec<usize> = ed.owner.iter().map(|&r| if r == NONE { NONE } else { at[r] }).collect();
    for (t, &r) in owner.iter().enumerate() {
        if let Some(v) = regions.get_mut(r) {
            v.support.push(t);
        }
    }
    let went = super::manual::claim(mesh, ed.face, &mut regions, &mut owner, barriers, at[new]);
    let (mut gained, mut lost) = (0, 0);
    let mut touched = Vec::new();
    for (t, to, was) in went {
        touched.extend([Some(to), was].into_iter().flatten());
        gained += usize::from(to == at[new]);
        lost += usize::from(was == Some(at[new]));
        ed.set_owner(t, numbers[to], step);
    }
    touched.sort_unstable();
    touched.dedup();
    let mut gone = 0;
    for i in touched {
        let (r, v) = (numbers[i], &regions[i]);
        let to = ed.regions[r].clone().filter(|_| !v.support.is_empty());
        gone += usize::from(to.is_none());
        // its own tolerance kept, unless a facet it claimed asks for more
        let to = to.map(|was| Region { tol: was.tol.max(v.tol), worst: worst_of(mesh, &v.support, &v.surface), ..was });
        ed.set_region(r, to, step);
    }
    let mut said = String::new();
    if gained > 0 {
        said += &format!("; {} claimed beside it", counted(gained, "facet"));
    }
    if lost > 0 {
        said += &format!("; {} claimed from it", counted(lost, "facet"));
    }
    if gone > 0 {
        said += &format!("; {} left with no facets: gone", counted(gone, "region"));
    }
    said
}

/// The facets no region holds painted as a whole painting paints them (painting::regions_over: the faces standing in walls,
/// then the NG loop, its walks the bucket's, whatever flow the page asks for), the regions there are kept as they are: none
/// fitted again, no facet of theirs taken. Each region found a new one on its surface, at its own tolerance; all one step to
/// undo. Nothing unpainted: said, nothing changed.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_paint_rest() -> u32 {
    let seams = super::seam_pairs(&state());
    with_editor(|m, ed| paint_rest(m, ed, &seams))
}

/// The rest painted: the edges `seams` (each the two facets it lies between) barriers to its walks, as the bucket's.
fn paint_rest(mesh: &Mesh, ed: &mut Editor, seams: &[(usize, usize)]) -> Result<Done, String> {
    no_stroke(ed)?;
    let left = ed.unpainted;
    if left == 0 {
        return Ok(Done::said("nothing is unpainted: nothing changed"));
    }
    let watch = Watch::none();
    let barriers = super::barriers_of(mesh, seams, &watch)?;
    let explorer = ExplorerNg { overlap: false, barriers: barriers.as_ref() };
    let found = painting::regions_over(mesh, ed.face, explorer, ed.owner.clone(), &watch).map_err(|e| e.to_string())?;
    let mut step = Step::default();
    let mut made = 0;
    for v in found {
        // only facets still unpainted: the loop takes none another region holds, nor one an earlier region took
        let tris: Vec<usize> = v.support.iter().copied().filter(|&t| t < mesh.count && ed.owner[t] == NONE).collect();
        if tris.is_empty() {
            continue;
        }
        let r = ed.add_region();
        let worst = worst_of(mesh, &tris, &v.surface);
        ed.set_region(
            r,
            Some(Region {
                surface: Some(v.surface),
                patch: None,
                tol: v.tol,
                worst,
                group: None,
                guides: Vec::new(),
                uses: Vec::new(),
                by_hand: false,
            }),
            &mut step,
        );
        for &t in &tris {
            ed.set_owner(t, r, &mut step);
        }
        made += 1;
    }
    let shut = barriers.map_or(String::new(), |b| format!("; {} shut to the walks by the seams drawn", counted(b.edges(), "edge")));
    let said = format!("{} painted on the {} left; {} still unpainted{shut}", counted(made, "region"), counted(left, "facet"), ed.unpainted);
    Ok(Done { step: record(ed, step), said, extra: String::new(), changed: true, listed: None })
}

/// Of the facets no region holds, the faces that are linear extrusions painted (painting::extrusions), each a new region,
/// the rest left unpainted; all one step to undo. None there: said, nothing changed.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_paint_extrusions() -> u32 {
    let seams = super::seam_pairs(&state());
    with_editor(|m, ed| paint_read(m, ed, &seams, true))
}

/// As [`edit_paint_extrusions`], the freeform faces (painting::patches), each on a B-spline surface.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_paint_patches() -> u32 {
    let seams = super::seam_pairs(&state());
    with_editor(|m, ed| paint_read(m, ed, &seams, false))
}

/// The linear extrusions (`swept`) or the freeform faces among the unpainted facets, each made a region. They are read
/// from the whole mesh, the edges `seams` and those between an unpainted facet and a painted one shut: so no face
/// reaches from the one side to the other, and those on painted facets are passed over.
fn paint_read(mesh: &Mesh, ed: &mut Editor, seams: &[(usize, usize)], swept: bool) -> Result<Done, String> {
    no_stroke(ed)?;
    let left = ed.unpainted;
    if left == 0 {
        return Ok(Done::said("nothing is unpainted: nothing changed"));
    }
    let free = |t: usize| ed.owner.get(t) == Some(&NONE);
    let borders = mesh.adjacency.iter().enumerate().filter(|&(t, _)| free(t));
    let borders = borders.flat_map(|(t, near)| near.iter().map(move |e| (t, e.neighbor))).filter(|&(_, n)| !free(n));
    let shut: Vec<(usize, usize)> = seams.iter().copied().chain(borders).collect();
    let watch = Watch::none();
    let barriers = super::barriers_of(mesh, &shut, &watch)?;
    let found =
        if swept { painting::extrusions(mesh, barriers.as_ref(), &watch) } else { painting::patches(mesh, ed.face, barriers.as_ref(), &watch) };
    let (mut step, mut made, mut facets) = (Step::default(), 0, 0);
    for p in found.map_err(|e| e.to_string())? {
        if p.facets.is_empty() || p.facets.iter().any(|&t| ed.owner.get(t) != Some(&NONE)) {
            continue;
        }
        let r = ed.add_region();
        let region = Region {
            surface: None,
            worst: worst_on(mesh, &p.facets, &p.surface),
            patch: Some(Arc::new(p.surface)),
            tol: p.tol,
            group: None,
            guides: Vec::new(),
            uses: Vec::new(),
            by_hand: false,
        };
        ed.set_region(r, Some(region), &mut step);
        for &t in &p.facets {
            ed.set_owner(t, r, &mut step);
        }
        made += 1;
        facets += p.facets.len();
    }
    let what = if swept { "extrusion" } else { "patch" };
    if made == 0 {
        return Ok(Done::said(format!("no {what} found among the {} unpainted: nothing changed", counted(left, "facet"))));
    }
    let many = if made == 1 {
        what
    } else if swept {
        "extrusions"
    } else {
        "patches"
    };
    let said = format!("{made} {many} painted on {}; {} still unpainted", counted(facets, "facet"), ed.unpainted);
    Ok(Done { step: record(ed, step), said, extra: String::new(), changed: true, listed: None })
}

/// The space a patch would take round facet `facet` (patch::space: the facets reached from it across the mesh's edges,
/// never across a crease, an edge the seams given (`seams`) shut, one of more than two facets, or a painted region's
/// border: from an unpainted facet over unpainted ones alone, from a painted one within its region).
/// It changes nothing and is no step to undo: the answer's facets (`edit_ptr`/`edit_len`) are the space's, each with
/// its region now. Info adds `space`: their count.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_patch_space(facet: f64) -> u32 {
    let seams = super::seam_pairs(&state());
    with_editor(|m, ed| patch_space(m, ed, facet, &seams))
}

/// The space round `facet` (see [`edit_patch_space`]).
fn space_of(mesh: &Mesh, ed: &Editor, facet: f64, seams: &[(usize, usize)]) -> Result<Vec<usize>, String> {
    let seed = facet_at(facet, mesh.count)?;
    let watch = Watch::none();
    let barriers = super::barriers_of(mesh, seams, &watch)?;
    patch::space(mesh, seed, barriers.as_ref(), Some(&ed.owner), &watch).map_err(|e| e.to_string())
}

fn patch_space(mesh: &Mesh, ed: &mut Editor, facet: f64, seams: &[(usize, usize)]) -> Result<Done, String> {
    no_stroke(ed)?;
    let space = space_of(mesh, ed, facet, seams)?;
    let n = space.len();
    let said = format!("the space round facet {facet}: {}", counted(n, "facet"));
    Ok(Done { step: Step::default(), said, extra: format!(",\"space\":{n}"), changed: true, listed: Some(space) })
}

/// The space round facet `facet` ([`edit_patch_space`]) fitted as a patch at the tolerance `tol` (mm; 0, less or not
/// a number: the mesh's), patch::fit: a new region on it holding the space's facets, its tolerance `tol`, taken from
/// the regions that held them (each fitted again as its kind, one left with none gone), one step to undo. Refused (no
/// patch fits): why said, nothing changed. Info adds `patch`: `region`, `degree`, `net`, `worst` and `rms` (the
/// vertices' distances from it, mm), `vertices`, `facets`, `tol`; or `refused`: why.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_patch(facet: f64, tol: f64) -> u32 {
    let seams = super::seam_pairs(&state());
    with_editor(|m, ed| make_patch(m, ed, facet, &seams, tol, false))
}

/// As [`edit_patch`], the space fitted as one linear extrusion, its direction found (facets on one plane refused).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_extrusion(facet: f64, tol: f64) -> u32 {
    let seams = super::seam_pairs(&state());
    with_editor(|m, ed| make_patch(m, ed, facet, &seams, tol, true))
}

/// The space round `facet` made a new region on a patch, or on a linear extrusion (`swept`).
fn make_patch(mesh: &Mesh, ed: &mut Editor, facet: f64, seams: &[(usize, usize)], tol: f64, swept: bool) -> Result<Done, String> {
    no_stroke(ed)?;
    let space = space_of(mesh, ed, facet, seams)?;
    let tol = asked_tol(mesh, tol);
    let laid = if swept { extruded_on(mesh, &space, tol, &[]) } else { patch_on(mesh, &space, tol, &[], false) };
    let (fit, gone) = match laid {
        Ok(l) => (l.fit.patch, l.gone),
        Err(why) => {
            let why = why.why();
            let extra = format!(",\"refused\":\"{}\",\"tol\":{}", esc(&why), num(tol));
            let said = if swept {
                format!("no extrusion here at {tol:.3e} mm: {why} Nothing changed.")
            } else {
                format!("no patch here at {tol:.3e} mm: {why} Nothing changed; the tolerance of a new patch is Edit's Patch tolerance.")
            };
            return Ok(Done { step: Step::default(), said, extra, changed: true, listed: None });
        }
    };
    // the space's facets into a new region on the patch, as a brush stroke paints them, then the stroke ended: the
    // regions that lost facets fitted again, one left with none gone; the whole one step
    let mut stroke = Stroke::default();
    let r = ed.add_region();
    let (degree, net) = (fit.surface.degree(), fit.surface.count());
    let region = Region {
        surface: None,
        patch: Some(Arc::new(fit.surface)),
        tol,
        worst: fit.worst,
        group: None,
        guides: Vec::new(),
        uses: Vec::new(),
        by_hand: false,
    };
    ed.set_region(r, Some(region), &mut stroke.step);
    // the facets it was fitted without stay as they were
    let space: Vec<usize> = space.into_iter().filter(|t| gone.binary_search(t).is_err()).collect();
    for &t in &space {
        let from = ed.owner[t];
        ed.set_owner(t, r, &mut stroke.step);
        if from != NONE && !stroke.touched.contains(&from) {
            stroke.touched.push(from);
        }
    }
    ed.stroke = Some(stroke);
    let done = stroke_end(mesh, ed, 0, 0.0)?;
    let name = name_of(r, ed.regions[r].as_ref());
    let mut said = format!(
        "{name}: a {} x {} net over {}, the vertices within {:.3e} mm{}",
        net[0],
        net[1],
        counted(space.len(), "facet"),
        fit.worst,
        if fit.worst > tol { past(fit.worst, tol, swept) } else { format!(" (its tolerance {tol:.3e} mm)") }
    );
    if !gone.is_empty() {
        said.push_str(&format!("; {} left as they were where its border touched itself", counted(gone.len(), "facet")));
    }
    if done.said != "the stroke changed nothing" {
        said.push_str("; ");
        said.push_str(&condensed(&done.said));
    }
    let extra = format!(
        ",\"patch\":{{\"region\":{r},\"degree\":[{},{}],\"net\":[{},{}],\"worst\":{},\"rms\":{},\"vertices\":{},\"facets\":{},\"tol\":{}}}",
        degree[0],
        degree[1],
        net[0],
        net[1],
        num(fit.worst),
        num(fit.rms),
        fit.vertices,
        space.len(),
        num(tol)
    );
    Ok(Done { step: done.step, said, extra, changed: true, listed: None })
}

/// The facets the brush reaches: those whose centroids lie within `radius` of `at`, reached from facet `hit` across
/// shared edges through such facets (so never the far side of a thin wall), `hit` always.
fn reached(mesh: &Mesh, ed: &mut Editor, hit: usize, at: [f64; 3], radius: f64) -> Vec<usize> {
    ed.stamp = ed.stamp.wrapping_add(1);
    if ed.stamp == 0 {
        ed.seen.fill(0);
        ed.stamp = 1;
    }
    let stamp = ed.stamp;
    let within = |t: usize| {
        let c = mesh.centroids[t];
        let d = [c[0] - at[0], c[1] - at[1], c[2] - at[2]];
        d[0] * d[0] + d[1] * d[1] + d[2] * d[2] <= radius * radius
    };
    let mut out = vec![hit];
    ed.seen[hit] = stamp;
    let mut i = 0;
    while i < out.len() {
        let t = out[i];
        i += 1;
        for e in &mesh.adjacency[t] {
            let u = e.neighbor;
            if u < mesh.count && ed.seen[u] != stamp {
                ed.seen[u] = stamp;
                if within(u) {
                    out.push(u);
                }
            }
        }
    }
    out
}

/// The brush at the point `x, y, z` on facet `facet`: the facets within `radius` (see [`reached`]) painted into region
/// `target` (-1: a new region, made at the stroke's first call and painted into for the rest of it; -2: unpainted, the
/// eraser), taken from any region holding them. Opens a stroke when none is: `edit_stroke_end` closes it. Info adds
/// `region`: the region painted into (-1 erasing).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_brush(facet: f64, x: f64, y: f64, z: f64, radius: f64, target: f64) -> u32 {
    with_editor(|m, ed| brush(m, ed, facet, x, y, z, radius, target))
}

#[allow(clippy::too_many_arguments, reason = "the brush's point, its facet, radius and target, as the page gives them")]
fn brush(mesh: &Mesh, ed: &mut Editor, facet: f64, x: f64, y: f64, z: f64, radius: f64, target: f64) -> Result<Done, String> {
    let hit = facet_at(facet, mesh.count)?;
    if ![x, y, z, radius].iter().all(|v| v.is_finite()) || radius < 0.0 {
        return Err("the brush's point or radius is not a number".into());
    }
    let mut stroke = ed.stroke.take().unwrap_or_default();
    let to = if target <= -1.5 {
        NONE
    } else if target < 0.0 {
        match stroke.made {
            Some(r) => r,
            None => {
                let r = ed.add_region();
                ed.set_region(
                    r,
                    Some(Region {
                        surface: None,
                        patch: None,
                        tol: mesh.exact(),
                        worst: f64::NAN,
                        group: None,
                        guides: Vec::new(),
                        uses: Vec::new(),
                        by_hand: false,
                    }),
                    &mut stroke.step,
                );
                stroke.made = Some(r);
                stroke.first = Some(hit);
                r
            }
        }
    } else {
        match region_at(ed, target) {
            Ok(r) => r,
            Err(e) => {
                ed.stroke = Some(stroke);
                return Err(e);
            }
        }
    };
    let tris = reached(mesh, ed, hit, [x, y, z], radius);
    let mut step = Step::default();
    for t in tris {
        let from = ed.owner[t];
        if from != to {
            ed.set_owner(t, to, &mut step);
            for r in [from, to] {
                if r != NONE && !stroke.touched.contains(&r) {
                    stroke.touched.push(r);
                }
            }
        }
    }
    // the region made is in this call's answer when made by it
    if stroke.made == Some(to) && stroke.step.facets.is_empty() {
        step.regions.clone_from(&stroke.step.regions);
    }
    stroke.step.facets.extend(step.facets.iter().copied());
    ed.stroke = Some(stroke);
    let region = if to == NONE { -1 } else { i64::try_from(to).unwrap_or(-1) };
    Ok(Done { step, said: String::new(), extra: format!(",\"region\":{region}"), changed: false, listed: None })
}

/// Ends the brush stroke open: each region it changed fitted again (see the module), a new region it made fitted as
/// `kind` (1 plane .. 5 torus; 0 Auto), the stroke one step to undo. A new region whose kind is refused: the stroke
/// undone, why said. Info adds `undone` (whether the stroke was undone).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_stroke_end(kind: u32, tol: f64) -> u32 {
    with_editor(|m, ed| stroke_end(m, ed, kind, tol))
}

/// The tolerance a patch is asked at (mm): `tol` when it is a positive number, else the mesh's.
fn asked_tol(mesh: &Mesh, tol: f64) -> f64 {
    if tol.is_finite() && tol > 0.0 { tol } else { mesh.exact() }
}

fn stroke_end(mesh: &Mesh, ed: &mut Editor, kind: u32, tol: f64) -> Result<Done, String> {
    let Some(stroke) = ed.stroke.take() else { return Ok(Done::said("no stroke open")) };
    let Stroke { mut step, made, first, touched } = stroke;
    let mut said = Vec::new();
    // the facets of each region touched, in one pass
    let mut of: Vec<Vec<usize>> = vec![Vec::new(); touched.len()];
    let mut slot = vec![NONE; ed.regions.len()];
    for (i, &r) in touched.iter().enumerate() {
        slot[r] = i;
    }
    for (t, &r) in ed.owner.iter().enumerate() {
        if r != NONE && slot[r] != NONE {
            of[slot[r]].push(t);
        }
    }
    // the new region first: its kind refused undoes the whole stroke
    if let Some(r) = made {
        let tris = if slot[r] == NONE { Vec::new() } else { std::mem::take(&mut of[slot[r]]) };
        if tris.is_empty() {
            ed.set_region(r, None, &mut step);
        } else {
            let seed = first.filter(|t| tris.binary_search(t).is_ok()).unwrap_or(tris[0]);
            let asked = Asked::of(kind);
            // a new patch at the tolerance asked for it, a surface at the mesh's
            let tol = if matches!(asked, Asked::Patch | Asked::Extrusion) { asked_tol(mesh, tol) } else { mesh.exact() };
            match fitted(mesh, &tris, asked, seed, tol, ed.face) {
                Ok((surface, patch, worst, gone)) => {
                    let draft = if patch.is_some() { past(worst, tol, asked == Asked::Extrusion) } else { String::new() };
                    ed.set_region(
                        r,
                        Some(Region { surface, patch, tol, worst, group: None, guides: Vec::new(), uses: Vec::new(), by_hand: false }),
                        &mut step,
                    );
                    let unpainted = let_go(ed, &gone, &mut step);
                    said.push(format!("{}: {} facets{draft}{unpainted}", name_of(r, ed.regions[r].as_ref()), tris.len() - gone.len()));
                }
                Err(why) => {
                    ed.replay(&step, true);
                    let name = asked.name();
                    let said = format!("not {} {name}: {why}; the stroke undone", article(name));
                    return Ok(Done { step, said, extra: ",\"undone\":true".into(), changed: true, listed: None });
                }
            }
        }
    }
    for (i, &r) in touched.iter().enumerate() {
        if Some(r) == made {
            continue;
        }
        let Some(Some(v)) = ed.regions.get(r).cloned() else { continue };
        let tris = std::mem::take(&mut of[i]);
        let name = name_of(r, Some(&v));
        if tris.is_empty() {
            ed.set_region(r, None, &mut step);
            said.push(format!("{name} left with no facets: gone"));
            continue;
        }
        let watch = Watch::none();
        // a patch fitted again as a patch, an extrusion as an extrusion, at its tolerance
        if let Some(n) = v.patch.clone() {
            match again_on(mesh, &tris, v.tol, &v) {
                Ok(Laid { fit: g, gone }) => {
                    let p = g.patch;
                    let draft = past(p.worst, v.tol, v.extruded());
                    ed.set_region(r, Some(Region { patch: Some(Arc::new(p.surface)), worst: p.worst, uses: g.uses, ..v }), &mut step);
                    let unpainted = let_go(ed, &gone, &mut step);
                    said.push(format!("{name} fitted again on {} facets{draft}{unpainted}", tris.len() - gone.len()));
                }
                Err(why) => {
                    let worst = worst_on(mesh, &tris, &n);
                    ed.set_region(r, Some(Region { worst, ..v }), &mut step);
                    said.push(format!("{name} kept its surface ({})", why.why()));
                }
            }
            continue;
        }
        let Some(s) = v.surface else { continue };
        let reach = REACH * v.tol;
        let fit = refit_region_why(s.kind(), &tris, mesh, reach, &s, &watch).or_else(|_| fit_region_why(s.kind(), &tris, mesh, reach, &watch));
        match fit {
            Ok(f) => {
                let worst = worst_of(mesh, &tris, &f.surface);
                ed.set_region(r, Some(Region { surface: Some(f.surface), worst, ..v }), &mut step);
                said.push(format!("{name} fitted again on {} facets", tris.len()));
            }
            Err(why) => {
                let worst = worst_of(mesh, &tris, &s);
                ed.set_region(r, Some(Region { worst, ..v }), &mut step);
                said.push(format!("{name} kept its surface ({})", why.why()));
            }
        }
    }
    let said = if said.is_empty() { "the stroke changed nothing".to_string() } else { said.join("; ") };
    Ok(Done { step: record(ed, step), said, extra: ",\"undone\":false".into(), changed: true, listed: None })
}

/// A buffer of `words` u32 for a patch region's guides (see the module's `edit_patch_guides`): its address in the
/// module's memory (the page writes them there).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_guides(words: usize) -> usize {
    let mut st = state();
    st.edit_guides = vec![0; words];
    st.edit_guides.as_mut_ptr() as usize
}

/// Patch region `region`'s guides set to those in `edit_guides`'s buffer, its patch fitted again to follow them (see
/// the module).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_patch_guides(region: f64) -> u32 {
    let words = std::mem::take(&mut state().edit_guides);
    with_editor(|m, ed| patch_guides(m, ed, region, &words))
}

fn patch_guides(mesh: &Mesh, ed: &mut Editor, region: f64, words: &[u32]) -> Result<Done, String> {
    no_stroke(ed)?;
    let r = region_at(ed, region)?;
    let Some(v) = ed.regions[r].clone() else { return Err(format!("no region {region}")) };
    let name = name_of(r, Some(&v));
    if v.patch.is_none() {
        return Ok(Done::said(format!("{name} is no patch: it takes no curves; nothing changed")));
    }
    let curves = curves_read(words)?;
    let tris = ed.facets_of(r);
    let v = Region { guides: curves, uses: Vec::new(), ..v };
    match again_on(mesh, &tris, v.tol, &v) {
        Ok(got) => Ok(refitted(ed, r, &name, tris.len(), v, got)),
        Err(why) => Ok(curves_kept(ed, r, &name, v, &why)),
    }
}

/// Patch region `r`'s curves set though no patch was fitted with them: `v` (the curves, none of them followed yet; its
/// surface the one it had) its region, one step, and why said (info `unfitted`). The next fit of the region takes them.
fn curves_kept(ed: &mut Editor, r: usize, name: &str, v: Region, why: &patch::Refused) -> Done {
    let why = why.why();
    let mut step = Step::default();
    ed.set_region(r, Some(v.clone()), &mut step);
    let said = format!(
        "{name} not fitted to the {}s: {why} It keeps its surface, and {}, not followed yet: change them, or the region, and it is fitted again",
        v.line_word(),
        counted(v.guides.len(), v.line_word())
    );
    let extra = format!(",\"unfitted\":\"{}\",\"patch\":{{\"region\":{r},\"guides\":[{}]}}", esc(&why), guides_json(&v));
    Done { step: record(ed, step), said, extra, changed: true, listed: None }
}

/// A patch not fitted (`what` says which and to what): why said, nothing changed.
fn not_fitted(what: &str, why: &patch::Refused) -> Done {
    let why = why.why();
    let extra = format!(",\"refused\":\"{}\"", esc(&why));
    Done { step: Step::default(), said: format!("{what}: {why} Nothing changed."), extra, changed: true, listed: None }
}

/// Patch region `r` (named `name`, of `facets` facets) set to `v` on the patch `got` fitted for it: one step, and what
/// the info adds of it.
fn refitted(ed: &mut Editor, r: usize, name: &str, facets: usize, v: Region, got: Laid) -> Done {
    let Laid { fit: got, gone } = got;
    let facets = facets - gone.len();
    let p = got.patch;
    let (degree, net) = (p.surface.degree(), p.surface.count());
    let used = got.uses.iter().filter(|u| **u == patch::Use::Used).count();
    let mut step = Step::default();
    let v = Region { patch: Some(Arc::new(p.surface)), worst: p.worst, uses: got.uses, ..v };
    ed.set_region(r, Some(v.clone()), &mut step);
    let unpainted = let_go(ed, &gone, &mut step);
    let said = format!(
        "{name}: a {} x {} net, {} of {} followed, the vertices within {:.3e} mm{}{unpainted}",
        net[0],
        net[1],
        used,
        counted(v.guides.len(), v.line_word()),
        p.worst,
        past(p.worst, v.tol, v.extruded())
    );
    let extra = format!(
        ",\"patch\":{{\"region\":{r},\"degree\":[{},{}],\"net\":[{},{}],\"worst\":{},\"rms\":{},\"vertices\":{},\"facets\":{},\"guides\":[{}]}}",
        degree[0],
        degree[1],
        net[0],
        net[1],
        num(p.worst),
        num(p.rms),
        p.vertices,
        facets,
        guides_json(&v)
    );
    Done { step: record(ed, step), said, extra, changed: true, listed: None }
}

/// Whether patch region `region`'s map lays by itself what its curves do not (`auto` not 0), or the curves alone do (0),
/// its patch fitted again so (see the module).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_patch_auto(region: f64, auto: u32) -> u32 {
    with_editor(|m, ed| patch_auto(m, ed, region, auto != 0))
}

fn patch_auto(mesh: &Mesh, ed: &mut Editor, region: f64, auto: bool) -> Result<Done, String> {
    no_stroke(ed)?;
    let r = region_at(ed, region)?;
    let Some(v) = ed.regions[r].clone() else { return Err(format!("no region {region}")) };
    let name = name_of(r, Some(&v));
    if !v.freeform() {
        return Ok(Done::said(format!("{name} is no patch: it has no parameters to lay; nothing changed")));
    }
    let laid = if auto { "with the automatic layout" } else { "laid by its curves alone" };
    if v.by_hand != auto {
        return Ok(Done::said(format!("{name} is {laid} already; nothing changed")));
    }
    let tris = ed.facets_of(r);
    let got = match patch_on(mesh, &tris, v.tol, &v.guides, !auto) {
        Ok(g) => g,
        Err(why) => return Ok(not_fitted(&format!("{name} not fitted {laid}"), &why)),
    };
    Ok(refitted(ed, r, &format!("{name} {laid}"), tris.len(), Region { by_hand: !auto, ..v }, got))
}

/// Patch region `region` fitted again at the tolerance `tol` (see the module), with its guides.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_patch_tol(region: f64, tol: f64) -> u32 {
    with_editor(|m, ed| patch_tol(m, ed, region, tol))
}

fn patch_tol(mesh: &Mesh, ed: &mut Editor, region: f64, tol: f64) -> Result<Done, String> {
    no_stroke(ed)?;
    let r = region_at(ed, region)?;
    let Some(v) = ed.regions[r].clone() else { return Err(format!("no region {region}")) };
    let name = name_of(r, Some(&v));
    if v.patch.is_none() {
        return Ok(Done::said(format!("{name} is no patch: its tolerance is set as its type is; nothing changed")));
    }
    let tol = asked_tol(mesh, tol);
    if tol.total_cmp(&v.tol).is_eq() {
        return Ok(Done::said(format!("{name} is at {tol:.3e} mm already; nothing changed")));
    }
    let tris = ed.facets_of(r);
    let got = match again_on(mesh, &tris, tol, &v) {
        Ok(g) => g,
        Err(why) => {
            let why = why.why();
            let extra = format!(",\"refused\":\"{}\",\"tol\":{}", esc(&why), num(tol));
            let said = format!("{name} not fitted at {tol:.3e} mm: {why} Nothing changed: it keeps {:.3e} mm.", v.tol);
            return Ok(Done { step: Step::default(), said, extra, changed: true, listed: None });
        }
    };
    let said = format!("{name} at {tol:.3e} mm");
    Ok(retoled(ed, r, &said, tris.len(), v, tol, got))
}

/// Patch region `r` (of `facets` facets) set to `v` at the tolerance `tol` on the patch `got` fitted for it: one step,
/// said after `head`, and what the info adds of it.
fn retoled(ed: &mut Editor, r: usize, head: &str, facets: usize, v: Region, tol: f64, got: Laid) -> Done {
    let Laid { fit: got, gone } = got;
    let facets = facets - gone.len();
    let p = got.patch;
    let (degree, net) = (p.surface.degree(), p.surface.count());
    let mut step = Step::default();
    let v = Region { patch: Some(Arc::new(p.surface)), worst: p.worst, uses: got.uses, tol, ..v };
    ed.set_region(r, Some(v.clone()), &mut step);
    let unpainted = let_go(ed, &gone, &mut step);
    let said =
        format!("{head}: a {} x {} net, the vertices within {:.3e} mm{}{unpainted}", net[0], net[1], p.worst, past(p.worst, tol, v.extruded()));
    let extra = format!(
        ",\"patch\":{{\"region\":{r},\"degree\":[{},{}],\"net\":[{},{}],\"worst\":{},\"rms\":{},\"vertices\":{},\"facets\":{},\"tol\":{},\"guides\":[{}]}}",
        degree[0],
        degree[1],
        net[0],
        net[1],
        num(p.worst),
        num(p.rms),
        p.vertices,
        facets,
        num(tol),
        guides_json(&v)
    );
    Done { step: record(ed, step), said, extra, changed: true, listed: None }
}

/// How a patch's next net is looked for: the tolerance tried changes by this each try, for this many tries (a net
/// some 650 times finer or coarser in tolerance at the most).
const STEP_BY: f64 = 1.5;
const STEP_TRIES: usize = 16;

/// Patch region `region`'s net made one step finer (`finer` not 0) or coarser (0), its tolerance found, not asked (see
/// [`patch_step`]).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_patch_step(region: f64, finer: u32) -> u32 {
    with_editor(|m, ed| patch_step(m, ed, region, finer != 0))
}

/// The next net of patch region `region`, finer or coarser: the patch is fitted again (with its guides) at tolerances
/// a step apart, tighter from how far its vertices lie now or looser from its tolerance, the mesh's own tried on the
/// way past it, until its net has more control points (fewer); its tolerance from then on is what that net holds its
/// vertices within (the mesh's for the fit at the mesh's), so it is found, not asked. One step to undo. No such net
/// (the facets hold no finer one, or it is the coarsest a cubic has, or none within the tries): why said, nothing
/// changed.
fn patch_step(mesh: &Mesh, ed: &mut Editor, region: f64, finer: bool) -> Result<Done, String> {
    no_stroke(ed)?;
    let r = region_at(ed, region)?;
    let Some(v) = ed.regions[r].clone() else { return Err(format!("no region {region}")) };
    let name = name_of(r, Some(&v));
    let Some(now) = v.patch.as_deref().map(Nurbs::count) else {
        return Ok(Done::said(format!("{name} is no patch: it has no net; nothing changed")));
    };
    let way = if finer { "finer" } else { "coarser" };
    let kept = |why: &str| {
        let extra = format!(",\"refused\":\"{}\"", esc(why));
        Done { step: Step::default(), said: format!("{name} not made {way}: {why} Nothing changed."), extra, changed: true, listed: None }
    };
    if !finer && now == [4, if v.extruded() { 2 } else { 4 }] {
        return Ok(kept(&format!(
            "a {} x {} net is the coarsest {} has.",
            now[0],
            now[1],
            if v.extruded() { "an extrusion" } else { "a cubic surface" }
        )));
    }
    let exact = mesh.exact();
    let mut t = if finer { v.worst.min(v.tol) } else { v.tol };
    if !(t > 0.0 && t.is_finite()) {
        return Ok(kept("its vertices lie on it already."));
    }
    let tris = ed.facets_of(r);
    for _ in 0..STEP_TRIES {
        let next = if finer { t / STEP_BY } else { t * STEP_BY };
        t = if (t > exact && next < exact) || (t < exact && next > exact) { exact } else { next };
        match again_on(mesh, &tris, t, &v) {
            Ok(g) => {
                let (net, worst) = (g.fit.patch.surface.count(), g.fit.patch.worst);
                if (net[0] * net[1]).cmp(&(now[0] * now[1])) == if finer { std::cmp::Ordering::Greater } else { std::cmp::Ordering::Less } {
                    // the tolerance found: what this net holds its vertices within (the mesh's for a fit within it)
                    let tol = if worst > 0.0 && (t.total_cmp(&exact).is_ne() || worst > t) { worst } else { t };
                    let said = format!("{name} {way}, {} x {} before", now[0], now[1]);
                    return Ok(retoled(ed, r, &said, tris.len(), v, tol, g));
                }
                // the nearest fit, on a net no finer than its own: the facets hold none finer, however tight
                if finer && worst > t {
                    // (an extrusion's nearest may have a coarser net than it has now: a finer one is no nearer)
                    if v.extruded() {
                        return Ok(kept("no finer profile brings it nearer its facets."));
                    }
                    return Ok(kept(&format!("no finer net holds its facets: {} x {} is the finest they allow.", net[0], net[1])));
                }
            }
            // tighter still is refused the more; looser may yet be fitted
            Err(why) if finer => return Ok(kept(&format!("no finer net holds its facets: {}", why.why()))),
            Err(_) => {}
        }
    }
    Ok(kept(&format!("no {way} net found {} {t:.3e} mm.", if finer { "down to" } else { "up to" })))
}

/// Patch region `region`'s patch drawn as `patch(group)` draws a group's (patches.rs; see the module): 0 when given,
/// 1 on an error (info: {"error": ...}; no editor, no such region, or not a patch), the buffers emptied.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_patch_drawn(region: f64) -> u32 {
    let mut guard = state();
    let st: &mut State = &mut guard;
    let out = match (st.edit.as_ref(), st.kept.as_ref()) {
        (None, _) => Err("nothing opened to edit".to_string()),
        (Some(ed), kept) => match ed.own.as_ref().or(kept.map(|k| &k.mesh)) {
            None => Err("no mesh to edit: the painting kept was let go".to_string()),
            Some(mesh) => patch_drawn(mesh, ed, region),
        },
    };
    match out {
        Ok(d) => {
            st.info = d.info.into_bytes();
            st.patch_control = d.control;
            st.patch_grid = d.grid;
            st.patch_lines = d.lines;
            0
        }
        Err(e) => {
            st.patch_control = Vec::new();
            st.patch_grid = Vec::new();
            st.patch_lines = Vec::new();
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

fn patch_drawn(mesh: &Mesh, ed: &Editor, region: f64) -> Result<super::patches::Drawn, String> {
    let r = region_at(ed, region)?;
    let Some(Some(v)) = ed.regions.get(r) else { return Err(format!("no region {region}")) };
    let Some(n) = v.patch.as_deref() else { return Err(format!("{} is no patch", name_of(r, Some(v)))) };
    Ok(super::patches::drawn_on(mesh, &ed.facets_of(r), n, Some(v.tol), &format!("\"region\":{r}")))
}

/// Region `region` removed, its facets unpainted.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_remove(region: f64) -> u32 {
    with_editor(|m, ed| remove(m, ed, region))
}

fn remove(_mesh: &Mesh, ed: &mut Editor, region: f64) -> Result<Done, String> {
    no_stroke(ed)?;
    let r = region_at(ed, region)?;
    let name = name_of(r, ed.regions[r].as_ref());
    let mut step = Step::default();
    for t in ed.facets_of(r) {
        ed.set_owner(t, NONE, &mut step);
    }
    ed.set_region(r, None, &mut step);
    Ok(Done { step: record(ed, step), said: format!("{name} removed"), extra: String::new(), changed: true, listed: None })
}

/// Region `region`'s facets fitted as `kind` (1 plane .. 5 torus; 0 Auto: the kind the NG walk reads on them from
/// facet `seed`, or their first facet where `seed` is not theirs). A region made a patch is fitted at `tol` (mm) and
/// keeps it; with 0 or no positive number, and for every other kind, at the region's own. Refused: why said, nothing
/// changed.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_retype(region: f64, kind: u32, seed: f64, tol: f64) -> u32 {
    with_editor(|m, ed| retype(m, ed, region, kind, seed, tol))
}

fn retype(mesh: &Mesh, ed: &mut Editor, region: f64, kind: u32, seed: f64, tol: f64) -> Result<Done, String> {
    no_stroke(ed)?;
    let r = region_at(ed, region)?;
    let tris = ed.facets_of(r);
    let Some(&head) = tris.first() else { return Err("the region has no facets".into()) };
    let seed = facet_at(seed, mesh.count).ok().filter(|&t| ed.owner[t] == r).unwrap_or(head);
    let mut step = Step::default();
    match retyped(mesh, ed, r, &tris, Asked::of(kind), seed, tol, &mut step) {
        (true, said) => Ok(Done { step: record(ed, step), said, extra: String::new(), changed: true, listed: None }),
        (false, why) => Ok(Done::said(format!("{why}; nothing changed"))),
    }
}

/// Region `r`, holding `tris`, fitted as `asked` from `seed` (see [`retype`]), its change kept in `step`: whether it
/// was, and what is said of it (refused: why, the region as it was).
#[allow(clippy::too_many_arguments, reason = "a region, its facets and what it is asked to be, as retype has them")]
fn retyped(mesh: &Mesh, ed: &mut Editor, r: usize, tris: &[usize], asked: Asked, seed: usize, tol: f64, step: &mut Step) -> (bool, String) {
    let Some(Some(v)) = ed.regions.get(r).cloned() else { return (false, format!("no region {r}")) };
    let name = name_of(r, Some(&v));
    // a surface made a patch or an extrusion takes the tolerance asked; one of the two already keeps its own
    let own = !matches!(asked, Asked::Patch | Asked::Extrusion) || v.patch.is_some();
    let tol = if !own && tol.is_finite() && tol > 0.0 { tol } else { v.tol };
    let got = match asked {
        Asked::Patch if !v.guides.is_empty() || v.by_hand => patch_on(mesh, tris, tol, &v.guides, v.by_hand)
            .map(|l| (None, Some(Arc::new(l.fit.patch.surface)), l.fit.patch.worst, l.fit.uses, l.gone))
            .map_err(|r| r.why()),
        Asked::Extrusion if !v.guides.is_empty() => extruded_on(mesh, tris, tol, &v.guides)
            .map(|l| (None, Some(Arc::new(l.fit.patch.surface)), l.fit.patch.worst, l.fit.uses, l.gone))
            .map_err(|r| r.why()),
        _ => fitted(mesh, tris, asked, seed, tol, ed.face).map(|(s, p, w, gone)| (s, p, w, Vec::new(), gone)),
    };
    match got {
        Ok((surface, patch, worst, uses, gone)) => {
            let is_patch = patch.is_some();
            ed.set_region(r, Some(Region { surface, patch, worst, uses, tol, ..v }), step);
            let unpainted = let_go(ed, &gone, step);
            let now = name_of(r, ed.regions[r].as_ref());
            let said = if !is_patch {
                format!("{name} now {now}")
            } else if worst > tol {
                format!("{name} now {now}, the vertices within {worst:.3e} mm{}{unpainted}", past(worst, tol, asked == Asked::Extrusion))
            } else {
                format!("{name} now {now}, the vertices within {worst:.3e} mm (its tolerance {tol:.3e} mm){unpainted}")
            };
            (true, said)
        }
        Err(why) if matches!(asked, Asked::Patch | Asked::Extrusion) => (false, format!("{name} is no {} at {tol:.3e} mm: {why}", asked.name())),
        Err(why) => (false, format!("{name} is no {}: {why}", asked.name())),
    }
}

/// A buffer of `words` u32 for the regions `edit_merge`, `edit_remove_listed` and `edit_retype_listed` take (see the
/// module): its address in the module's memory (the page writes their numbers there). The call takes it.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_list(words: usize) -> usize {
    let mut st = state();
    st.edit_list = vec![0; words];
    st.edit_list.as_mut_ptr() as usize
}

/// The regions the page listed (`edit_list`'s buffer), each once, in the order given. One that is no region: an error.
fn listed(ed: &Editor, list: &[u32]) -> Result<Vec<usize>, String> {
    let mut seen = vec![false; ed.regions.len()];
    let mut out = Vec::with_capacity(list.len().min(ed.regions.len()));
    for &x in list {
        let r = region_at(ed, f64::from(x))?;
        if !std::mem::replace(&mut seen[r], true) {
            out.push(r);
        }
    }
    Ok(out)
}

/// Regions by their names: the first three, and how many more.
fn named(ed: &Editor, regions: &[usize]) -> String {
    let mut parts: Vec<String> = regions.iter().take(3).map(|&r| name_of(r, ed.regions.get(r).and_then(Option::as_ref))).collect();
    if regions.len() > 3 {
        parts.push(format!("{} more", regions.len() - 3));
    }
    parts.join(", ")
}

/// Which regions are among `regions`, by number.
fn among(ed: &Editor, regions: &[usize]) -> Vec<bool> {
    let mut member = vec![false; ed.regions.len()];
    for &r in regions {
        member[r] = true;
    }
    member
}

/// The regions listed made one, fitted by Auto (see the module): one step.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_merge(seed: f64) -> u32 {
    let list = std::mem::take(&mut state().edit_list);
    with_editor(|m, ed| merge(m, ed, &list, seed))
}

fn merge(mesh: &Mesh, ed: &mut Editor, list: &[u32], seed: f64) -> Result<Done, String> {
    no_stroke(ed)?;
    let regions = listed(ed, list)?;
    if regions.len() < 2 {
        return Ok(Done::said("a merge takes two regions or more; nothing changed"));
    }
    let member = among(ed, &regions);
    let tris: Vec<usize> = (0..ed.owner.len()).filter(|&t| member.get(ed.owner[t]).copied().unwrap_or(false)).collect();
    let Some(&head) = tris.first() else { return Err("the regions have no facets".into()) };
    let seed = facet_at(seed, mesh.count).ok().filter(|t| tris.binary_search(t).is_ok()).unwrap_or(head);
    // the region that stays is the seed's; held within the loosest of their tolerances
    let into = ed.owner[seed];
    let tol = regions.iter().filter_map(|&r| ed.regions[r].as_ref()).map(|v| v.tol).fold(0.0, f64::max);
    let tol = if tol > 0.0 { tol } else { mesh.exact() };
    let were = named(ed, &regions);
    let surface = fit_as(mesh, &tris, None, seed, tol, ed.face)?;
    let worst = worst_of(mesh, &tris, &surface);
    let mut step = Step::default();
    for &t in &tris {
        ed.set_owner(t, into, &mut step);
    }
    for &r in &regions {
        if r != into {
            ed.set_region(r, None, &mut step);
        }
    }
    let one = Region { surface: Some(surface), patch: None, tol, worst, group: None, guides: Vec::new(), uses: Vec::new(), by_hand: false };
    ed.set_region(into, Some(one), &mut step);
    let far = if worst > tol { format!(", past its tolerance of {tol:.3e} mm: no one surface found holds them all") } else { String::new() };
    let said = format!(
        "{} regions ({were}) merged into {}: {} facets, worst deviation {worst:.3e} mm{far}",
        regions.len(),
        name_of(into, ed.regions[into].as_ref()),
        tris.len()
    );
    Ok(Done { step: record(ed, step), said, extra: String::new(), changed: true, listed: None })
}

/// The regions listed removed, their facets unpainted: one step.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_remove_listed() -> u32 {
    let list = std::mem::take(&mut state().edit_list);
    with_editor(|_, ed| remove_listed(ed, &list))
}

fn remove_listed(ed: &mut Editor, list: &[u32]) -> Result<Done, String> {
    no_stroke(ed)?;
    let regions = listed(ed, list)?;
    if regions.is_empty() {
        return Ok(Done::said("no region listed; nothing changed"));
    }
    let member = among(ed, &regions);
    let were = named(ed, &regions);
    let mut step = Step::default();
    for t in 0..ed.owner.len() {
        if member.get(ed.owner[t]).copied().unwrap_or(false) {
            ed.set_owner(t, NONE, &mut step);
        }
    }
    for &r in &regions {
        ed.set_region(r, None, &mut step);
    }
    let said = if regions.len() == 1 { format!("{were} removed") } else { format!("{} regions removed ({were})", regions.len()) };
    Ok(Done { step: record(ed, step), said, extra: String::new(), changed: true, listed: None })
}

/// Each region listed fitted as `kind` (as `edit_retype` fits one, from its first facet; `tol` a new patch's, 0: the
/// region's own), those refused left as they were and said: one step.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_retype_listed(kind: u32, tol: f64) -> u32 {
    let list = std::mem::take(&mut state().edit_list);
    with_editor(|m, ed| retype_listed(m, ed, &list, kind, tol))
}

fn retype_listed(mesh: &Mesh, ed: &mut Editor, list: &[u32], kind: u32, tol: f64) -> Result<Done, String> {
    no_stroke(ed)?;
    let regions = listed(ed, list)?;
    if regions.is_empty() {
        return Ok(Done::said("no region listed; nothing changed"));
    }
    // each region's facets, in one pass
    let mut slot = vec![NONE; ed.regions.len()];
    for (i, &r) in regions.iter().enumerate() {
        slot[r] = i;
    }
    let mut of: Vec<Vec<usize>> = vec![Vec::new(); regions.len()];
    for (t, &r) in ed.owner.iter().enumerate() {
        if let Some(&i) = slot.get(r).filter(|&&i| i != NONE) {
            of[i].push(t);
        }
    }
    let asked = Asked::of(kind);
    let mut step = Step::default();
    let (mut done, mut last, mut refused) = (0usize, String::new(), Vec::new());
    for (i, &r) in regions.iter().enumerate() {
        let Some(&head) = of[i].first() else {
            refused.push(format!("{} has no facets", name_of(r, ed.regions[r].as_ref())));
            continue;
        };
        match retyped(mesh, ed, r, &of[i], asked, head, tol, &mut step) {
            (true, said) => {
                done += 1;
                last = said;
            }
            (false, why) => refused.push(why),
        }
    }
    let n = regions.len();
    let mut said = match (n, done) {
        (1, 1) => last,
        (1, _) => String::new(),
        _ if done == n => format!("{n} regions fitted as {}", asked.name()),
        _ => format!("{done} of {n} regions fitted as {}", asked.name()),
    };
    let more = refused.len().saturating_sub(3);
    for why in refused.into_iter().take(3) {
        if !said.is_empty() {
            said.push_str("; ");
        }
        said.push_str(&why);
    }
    if more > 0 {
        said.push_str(&format!("; {more} more refused"));
    }
    if done == 0 {
        said.push_str("; nothing changed");
    }
    Ok(Done { step: record(ed, step), said, extra: String::new(), changed: true, listed: None })
}

/// Every region removed, every facet unpainted (one step).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_clear() -> u32 {
    with_editor(clear)
}

fn clear(_mesh: &Mesh, ed: &mut Editor) -> Result<Done, String> {
    no_stroke(ed)?;
    let mut step = Step::default();
    for t in 0..ed.owner.len() {
        ed.set_owner(t, NONE, &mut step);
    }
    for r in 0..ed.regions.len() {
        ed.set_region(r, None, &mut step);
    }
    Ok(Done { step: record(ed, step), said: "every region removed".into(), extra: String::new(), changed: true, listed: None })
}

/// Back to the painting as it was opened (one step, undone as any other).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_discard() -> u32 {
    with_editor(discard)
}

fn discard(_mesh: &Mesh, ed: &mut Editor) -> Result<Done, String> {
    no_stroke(ed)?;
    let (owner, regions) = std::mem::take(&mut ed.opened);
    let mut step = Step::default();
    for (t, &r) in owner.iter().enumerate() {
        ed.set_owner(t, r, &mut step);
    }
    for r in 0..ed.regions.len() {
        ed.set_region(r, regions.get(r).cloned().flatten(), &mut step);
    }
    ed.opened = (owner, regions);
    Ok(Done { step: record(ed, step), said: "the edits discarded".into(), extra: String::new(), changed: true, listed: None })
}

/// The faces the solid of the painting opened demoted to facets, unpainted (see the module): one step.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_remove_demoted() -> u32 {
    // the solid's list taken out for the call (the editor's call takes the state), put back after
    let demoted = std::mem::take(&mut state().solid.demoted);
    let out = with_editor(|m, ed| remove_demoted(m, ed, &demoted));
    state().solid.demoted = demoted;
    out
}

/// `n` and `one`, or its plural with an s.
fn counted(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

fn remove_demoted(mesh: &Mesh, ed: &mut Editor, demoted: &Demoted) -> Result<Done, String> {
    no_stroke(ed)?;
    if ed.from_input || ed.serial.is_none() {
        return Err("painted from nothing: there is no solid, so no face demoted".into());
    }
    if demoted.serial != ed.serial {
        return Err("no solid built of the painting opened: build it first".into());
    }
    let n = demoted.faces.len();
    let tally = |unpainted: usize, facets: usize, left: usize, already: usize| {
        format!(",\"demoted\":{{\"faces\":{n},\"unpainted\":{unpainted},\"facets\":{facets},\"left\":{left},\"already\":{already}}}")
    };
    if n == 0 {
        return Ok(Done {
            step: Step::default(),
            said: "the solid demoted no face: nothing changed".into(),
            extra: tally(0, 0, 0, 0),
            changed: true,
            listed: None,
        });
    }
    // each face's facets painted now, all still in the region that held them when opened, on the surface it had then;
    // else the face is left (its region changed since), or has none painted (already unpainted)
    let (owner, regions) = &ed.opened;
    let unchanged = |r: usize| match (regions.get(r), ed.regions.get(r)) {
        (Some(Some(then)), Some(Some(now))) => then.surfaced() && then.surface == now.surface && then.patch == now.patch && then.tol == now.tol,
        _ => false,
    };
    let mut taken: Vec<usize> = Vec::new();
    let (mut faces, mut left, mut already) = (0, 0, 0);
    for tris in &demoted.faces {
        let painted: Vec<usize> = tris.iter().copied().filter(|&t| ed.owner.get(t).is_some_and(|&r| r != NONE)).collect();
        if tris.iter().any(|&t| t >= ed.owner.len()) {
            return Err("the solid's facets are not the mesh's: build it again".into());
        }
        if painted.is_empty() {
            already += 1;
        } else if painted.iter().all(|&t| ed.owner[t] == owner.get(t).copied().unwrap_or(NONE) && unchanged(ed.owner[t])) {
            faces += 1;
            taken.extend(painted);
        } else {
            left += 1;
        }
    }
    let mut rest = Vec::new();
    if left > 0 {
        rest.push(format!("{left} left, {} changed since", if left == 1 { "its region" } else { "their regions" }));
    }
    if already > 0 {
        rest.push(format!("{already} already unpainted"));
    }
    if taken.is_empty() {
        let said = format!("no demoted face to unpaint: {}; nothing changed", rest.join("; "));
        return Ok(Done { step: Step::default(), said, extra: tally(0, 0, left, already), changed: true, listed: None });
    }
    // unpainted as the eraser's stroke does it, then the stroke ended: the regions that lost facets fitted again, one
    // left with none gone, the whole one step
    let mut stroke = Stroke::default();
    for &t in &taken {
        let from = ed.owner[t];
        ed.set_owner(t, NONE, &mut stroke.step);
        if !stroke.touched.contains(&from) {
            stroke.touched.push(from);
        }
    }
    ed.stroke = Some(stroke);
    let done = stroke_end(mesh, ed, 0, 0.0)?;
    let mut said = format!("{} unpainted: {} ({})", counted(faces, "demoted face"), counted(taken.len(), "facet"), condensed(&done.said));
    for r in rest {
        said.push_str("; ");
        said.push_str(&r);
    }
    Ok(Done { step: done.step, said, extra: tally(faces, taken.len(), left, already), changed: true, listed: None })
}

/// What a stroke's end said (its parts joined by "; "): the regions refitted each said, those gone counted when they
/// are many.
fn condensed(said: &str) -> String {
    const GONE: &str = " left with no facets: gone";
    let (gone, refit): (Vec<&str>, Vec<&str>) = said.split("; ").partition(|p| p.ends_with(GONE));
    let mut parts: Vec<String> = refit.iter().map(|p| p.to_string()).collect();
    if gone.len() > 3 {
        parts.push(format!("{} regions{GONE}", gone.len()));
    } else {
        parts.extend(gone.iter().map(|p| p.to_string()));
    }
    parts.join("; ")
}

/// The last step undone (`back`) or the last undone done again.
fn undo_redo(ed: &mut Editor, back: bool) -> Result<Done, String> {
    no_stroke(ed)?;
    let popped = if back { ed.undo.pop() } else { ed.redo.pop() };
    let Some(step) = popped else { return Ok(Done::said(if back { "nothing to undo" } else { "nothing to redo" })) };
    ed.replay(&step, back);
    let copy = Step { facets: step.facets.clone(), regions: step.regions.clone() };
    if back {
        ed.redo.push(copy)
    } else {
        ed.undo.push(copy)
    }
    Ok(Done { step, said: if back { "undone".into() } else { "done again".into() }, extra: String::new(), changed: true, listed: None })
}

/// The last step undone.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_undo() -> u32 {
    with_editor(|_, ed| undo_redo(ed, true))
}

/// The last step undone done again.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_redo() -> u32 {
    with_editor(|_, ed| undo_redo(ed, false))
}

/// The editor let go, nothing applied.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_close() {
    let mut st = state();
    st.edit = None;
    st.edit_changes = Vec::new();
    st.edit_dist = Vec::new();
}

/// The edits applied: the regions made a painting, measured and judged as a painting is, its outputs set as `paint`
/// sets them (glb, report, info with `edited`, clouds; lib.rs) and kept for its solid in place of the painting kept;
/// the editor goes. 0 when applied, 1 on an error (info: {"error": ...}): with a stroke open, the editor and the
/// painting kept left as they were; a painting that could not be made leaves none kept (paint again).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn edit_apply() -> u32 {
    let mut st = state();
    let Some(mut ed) = st.edit.take() else {
        st.info = "{\"error\":\"nothing opened to edit\"}".as_bytes().to_vec();
        return 1;
    };
    if ed.stroke.is_some() {
        st.edit = Some(ed);
        st.info = "{\"error\":\"a brush stroke is open: end it first\"}".as_bytes().to_vec();
        return 1;
    }
    let out = match ed.own.take() {
        Some(m) => applied(m, &ed, ed.basis.clone()),
        None => match st.kept.take() {
            Some(k) => applied_to(k, &ed),
            None => {
                st.info = "{\"error\":\"no mesh to edit: the painting kept was let go\"}".as_bytes().to_vec();
                return 1;
            }
        },
    };
    st.forget();
    let shown = super::shown(&mut st, out);
    st.patch_guides = guides_kept(&ed, st.kept.as_ref());
    shown
}

/// The guides of `ed`'s patch regions by the groups of the painting `kept` made of them: each group on a patch, the
/// guides of the region holding its facets.
fn guides_kept(ed: &Editor, kept: Option<&Kept>) -> Vec<(usize, Guides)> {
    let Some(k) = kept else { return Vec::new() };
    let mut out = Vec::new();
    for g in k.painted.groups.iter().filter(|g| g.patch.is_some()) {
        let held = g.tris.first().and_then(|&t| ed.owner.get(t)).and_then(|&r| ed.regions.get(r)).and_then(Option::as_ref);
        if let Some(v) = held.filter(|v| !v.guides.is_empty() || v.by_hand) {
            out.push((g.id, (v.guides.clone(), v.uses.clone(), v.by_hand)));
        }
    }
    out
}

/// The painting of `ed`'s regions on the mesh of the painting `kept` it was opened from ([`applied`]). Of bodies
/// painted apart it stays one: each body's painting made of the regions' facets on it, of its own mesh and measured by
/// its own tolerance (a region that lies on several bodies is one on each), and laid in place of the one the body had
/// (pipeline::put), so the bodies keep their tolerances and each one's solid is still built on its own.
fn applied_to(kept: Kept, ed: &Editor) -> Result<super::Output, String> {
    let (mut u, _, basis) = match kept.into_flow() {
        Ok(flow) => flow,
        Err(kept) => return applied(kept.mesh, ed, kept.basis),
    };
    let watch = Watch::none();
    for k in 0..u.bodies.len() {
        let Some(b) = u.bodies.get(k) else { break };
        // the regions' facets on this body, as it numbers them, the regions in their order
        let mut support: std::collections::BTreeMap<usize, Vec<usize>> = std::collections::BTreeMap::new();
        for (own, &t) in b.facets.iter().enumerate() {
            if let Some(&r) = ed.owner.get(t).filter(|&&r| r < ed.regions.len()) {
                support.entry(r).or_default().push(own);
            }
        }
        let (regions, patches) = regions_and_patches(&b.mesh, ed, support.into_iter(), &watch);
        let painted = painting::painted_with(&b.mesh, &regions, &patches, &watch).map_err(|e| e.to_string())?;
        let deviation = measurements::measure(&b.mesh, &painted, &watch);
        u = pipeline::put(u, k, pipeline::Piece { regions, painted, deviation }, &watch).map_err(|e| e.to_string())?;
    }
    painting_output(u, ed.face, basis, Some(&ed.edited()), &watch)
}

/// The painting of `ed`'s regions on `mesh` ([`Editor`]), as lib.rs's painting_output gives it, `edited` in its info.
fn applied(mesh: Mesh, ed: &Editor, basis: Basis) -> Result<super::Output, String> {
    let watch = Watch::none();
    let mut support: Vec<Vec<usize>> = vec![Vec::new(); ed.regions.len()];
    for (t, &r) in ed.owner.iter().enumerate() {
        if let Some(s) = support.get_mut(r) {
            s.push(t);
        }
    }
    let (regions, patches) = regions_and_patches(&mesh, ed, support.into_iter().enumerate().filter(|(_, s)| !s.is_empty()), &watch);
    let painted = painting::painted_with(&mesh, &regions, &patches, &watch).map_err(|e| e.to_string())?;
    let deviation = measurements::measure(&mesh, &painted, &watch);
    let u = pipeline::Untessellated {
        mesh,
        settings: painting::Settings::default(),
        bends: None,
        no_chords: false,
        regions,
        painted,
        deviation,
        bodies: Vec::new(),
    };
    painting_output(u, ed.face, basis, Some(&ed.edited()), &watch)
}

/// `ed`'s regions on `mesh`, each given as its number and its facets (as `mesh` numbers them): those on a surface the
/// painting's regions (each with its sparse cloud for the Points view, as a region filled has one), those on a patch
/// its patches (painting::Patched), in the regions' order.
fn regions_and_patches(
    mesh: &Mesh,
    ed: &Editor,
    support: impl Iterator<Item = (usize, Vec<usize>)>,
    watch: &Watch,
) -> (Vec<painting::Region>, Vec<painting::Patched>) {
    let (mut regions, mut patches) = (Vec::new(), Vec::new());
    for (r, support) in support {
        let Some(Some(v)) = ed.regions.get(r) else { continue };
        match (v.surface, &v.patch) {
            (_, Some(n)) => patches.push(painting::Patched { surface: Nurbs::clone(n), facets: support, tol: v.tol }),
            (Some(surface), None) => {
                let cloud = Cloud::build(mesh, &support, watch).facets;
                regions.push(painting::Region { surface, support, tol: v.tol, kept: false, cloud });
            }
            (None, None) => {}
        }
    }
    (regions, patches)
}

impl Editor {
    /// What the hand changed, for the info's `edited`.
    fn edited(&self) -> String {
        format!(
            "{{\"regions\":{},\"unpainted\":{},\"from\":\"{}\"}}",
            self.regions_changed(),
            self.unpainted,
            if self.from_input { "input" } else { "painting" }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sample painted by the NG flow, as the page paints it.
    fn sample() -> super::super::Output {
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        super::super::run(data, &super::super::asked(None, None, 1), None, &|_: &str| {}).expect("painted")
    }

    fn opened_on(k: &Kept) -> Editor {
        let mut ed = from_painting(k);
        ed.seal();
        ed
    }

    type Snapshot = (Vec<usize>, Vec<Option<Region>>, Vec<usize>, usize);
    /// The facets' regions, the regions (those made and gone again at the end left out: their numbers are not
    /// taken again), their facets, the facets unpainted.
    fn snapshot(ed: &Editor) -> Snapshot {
        let mut regions = ed.regions.clone();
        while regions.last().is_some_and(Option::is_none) {
            regions.pop();
        }
        let counts = ed.counts[..regions.len()].to_vec();
        assert!(ed.counts[regions.len()..].iter().all(|&c| c == 0));
        (ed.owner.clone(), regions, counts, ed.unpainted)
    }

    /// The facets' regions and the regions' surfaces as they were before the last step, once it is undone; as after
    /// it, once done again; left undone.
    fn undoes(ed: &mut Editor, before: &Snapshot) {
        let after = snapshot(ed);
        undo_redo(ed, true).expect("undone");
        assert!(snapshot(ed) == *before, "undo restores the regions and surfaces exactly");
        undo_redo(ed, false).expect("done again");
        assert!(snapshot(ed) == after, "redo restores the step");
        undo_redo(ed, true).expect("undone");
        assert!(snapshot(ed) == *before);
    }

    /// The largest region of `kind`.
    fn largest(ed: &Editor, kind: Kind) -> usize {
        (0..ed.regions.len())
            .filter(|&r| ed.regions[r].as_ref().and_then(|v| v.surface).is_some_and(|s| s.kind() == kind))
            .max_by_key(|&r| ed.counts[r])
            .expect("a region of the kind")
    }

    fn kind_of(ed: &Editor, r: usize) -> Option<Kind> {
        ed.regions.get(r)?.as_ref()?.surface.map(|s| s.kind())
    }

    /// Two cubes painted body by body, opened and applied: unchanged, the same painting and report, the bodies and
    /// their tolerances kept; with one face of the small cube removed, still two bodies at their tolerances, that body
    /// with a group on no surface, the other's groups as they were, and the solid each body's built on its own.
    #[test]
    fn an_edit_applied_to_bodies_painted_apart_keeps_them() {
        let data = super::super::cubes_stl(&[([0.0; 3], 100.0), ([200.0, 0.0, 0.0], 1.0)]);
        let paint = || super::super::run(&data, &super::super::asked(None, None, 1), None, &|_: &str| {}).expect("painted");
        let (first, again) = (paint(), paint());
        let tols: Vec<f64> = first.kept.bodies().iter().map(|b| b.tol).collect();
        assert!(tols.len() == 2 && tols[1] < 0.02 * tols[0], "{tols:?}");
        let ed = opened_on(&again.kept);
        assert!(ed.alive() == 12 && !ed.changed());
        let same = applied_to(again.kept, &ed).expect("applied");
        assert_eq!(same.kept.bodies().iter().map(|b| b.tol).collect::<Vec<_>>(), tols);
        assert_eq!((&same.kept.painted.owner, &same.bodies), (&first.kept.painted.owner, &first.bodies));
        for (g, h) in first.kept.painted.groups.iter().zip(&same.kept.painted.groups) {
            assert_eq!((g.id, &g.tris, g.surface, g.tol), (h.id, &h.tris, h.surface, h.tol));
        }
        assert_eq!(first.report, same.report);
        assert!(same.info.contains("\"bodies\":2,") && same.info.contains("\"edited\":{\"regions\":0,"), "{}", same.info);

        let mut ed = opened_on(&same.kept);
        let face = ed.owner[23];
        remove(&same.kept.mesh, &mut ed, face as f64).expect("removed");
        let cut = applied_to(same.kept, &ed).expect("applied");
        assert_eq!(cut.kept.bodies().iter().map(|b| b.tol).collect::<Vec<_>>(), tols);
        assert!(cut.info.contains("\"bodies\":2,") && cut.info.contains("\"edited\":{\"regions\":1,\"unpainted\":2,"), "{}", cut.info);
        let [big, small] = cut.kept.bodies() else { panic!("{} bodies", cut.kept.bodies().len()) };
        assert_eq!((big.groups.clone(), small.groups.start), (0..6, 6));
        let groups = &cut.kept.painted.groups;
        assert!(
            groups[..6].iter().zip(&first.kept.painted.groups).all(|(g, h)| (g.id, &g.tris, g.surface, g.tol) == (h.id, &h.tris, h.surface, h.tol))
        );
        let own = &groups[small.groups.clone()];
        assert_eq!(own.iter().filter(|g| g.surface.is_some()).count(), 5);
        assert!(own.iter().all(|g| g.tris.iter().all(|&t| t >= 12)) && own.iter().any(|g| g.surface.is_none() && g.tris.contains(&23)));
        assert!(cut.report.contains("\"name\":\"Body 2\"") && cut.report.contains("\"plane\":5,"), "{}", cut.report);
        let solid = super::super::solid_of(Some(&cut.kept), b"cubes", None).expect("a solid").info;
        assert!(solid.contains("\"bodies\":2,\"surfaceFaces\":11,\"facetFaces\":2,") && solid.contains("\"apart\":true,"), "{solid}");
    }

    #[test]
    fn opens_the_painting_and_applies_it_unchanged() {
        let first = sample();
        let again = sample();
        let ed = opened_on(&again.kept);
        // every group on a surface a region, in the groups' order
        let surfaced = first.kept.painted.groups.iter().filter(|g| g.surface.is_some()).count();
        assert_eq!(ed.alive(), surfaced);
        assert_eq!(ed.unpainted, first.kept.painted.groups.iter().filter(|g| g.surface.is_none()).map(|g| g.tris.len()).sum::<usize>());
        assert!(!ed.changed());
        let k = again.kept;
        let out = applied(k.mesh, &ed, k.basis).expect("applied");
        let (a, b) = (&first.kept.painted, &out.kept.painted);
        assert_eq!(a.groups.len(), b.groups.len());
        for (g, h) in a.groups.iter().zip(&b.groups) {
            assert_eq!((g.id, &g.tris, g.surface, g.tol), (h.id, &h.tris, h.surface, h.tol));
            assert!(g.max_deviation == h.max_deviation || (g.max_deviation.is_nan() && h.max_deviation.is_nan()));
        }
        assert_eq!(a.owner, b.owner);
        // the same report
        assert_eq!(first.report, out.report);
        // the same solid, byte for byte
        let one = super::super::solid_of(Some(&first.kept), b"SampleBracket", None).expect("a solid").text;
        let two = super::super::solid_of(Some(&out.kept), b"SampleBracket", None).expect("a solid").text;
        assert!(one == two, "the STEP text of the painting applied unchanged is the painting's");
        assert!(out.info.contains("\"edited\":{\"regions\":0,"), "{}", out.info);
    }

    #[test]
    fn each_operation_undoes_exactly() {
        let out = sample();
        let k = &out.kept;
        let mesh = &k.mesh;
        let mut ed = opened_on(k);
        // remove a cylinder, then fill it again from its first facet: a cylinder again
        let cyl = largest(&ed, Kind::Cylinder);
        let seed = ed.facets_of(cyl)[0];
        let before = snapshot(&ed);
        remove(mesh, &mut ed, cyl as f64).expect("removed");
        assert!(ed.regions[cyl].is_none() && ed.owner[seed] == NONE);
        undoes(&mut ed, &before);
        remove(mesh, &mut ed, cyl as f64).expect("removed");
        let before = snapshot(&ed);
        let done = bucket(mesh, &mut ed, seed as f64, &[]).expect("filled");
        let made = ed.owner[seed];
        assert!(made != NONE && made != cyl, "{}", done.said);
        assert_eq!(kind_of(&ed, made), Some(Kind::Cylinder), "{}", done.said);
        undoes(&mut ed, &before);
        // the bucket on a painted facet: nothing changes
        let before = snapshot(&ed);
        let painted = ed.facets_of(largest(&ed, Kind::Plane))[0];
        let done = bucket(mesh, &mut ed, painted as f64, &[]).expect("said");
        assert!(done.said.contains("nothing changed") && snapshot(&ed) == before, "{}", done.said);
        undo_redo(&mut ed, true).expect("the removal undone");
        assert!(!ed.changed());
        // a stroke of the brush making a new region, a plane chosen, on the largest plane: a plane, the facets it took
        // fitted again in the region it took them from
        let plane = largest(&ed, Kind::Plane);
        let hit = ed.facets_of(plane)[ed.counts[plane] / 2];
        let at = mesh.centroids[hit];
        let before = snapshot(&ed);
        brush(mesh, &mut ed, hit as f64, at[0], at[1], at[2], 0.05 * mesh.diagonal, -1.0).expect("brushed");
        let made = ed.owner[hit];
        assert!(made != plane && kind_of(&ed, made).is_none());
        let done = stroke_end(mesh, &mut ed, 1, 0.0).expect("ended");
        assert_eq!(kind_of(&ed, made), Some(Kind::Plane), "{}", done.said);
        assert!(ed.counts[made] > 1 && ed.counts[plane] > 0, "{}", done.said);
        undoes(&mut ed, &before);
        // the same stroke with a cylinder asked: refused on a plane's facets, the stroke undone
        let before = snapshot(&ed);
        brush(mesh, &mut ed, hit as f64, at[0], at[1], at[2], 0.05 * mesh.diagonal, -1.0).expect("brushed");
        let done = stroke_end(mesh, &mut ed, 2, 0.0).expect("ended");
        println!("a cylinder on a plane's facets: {}", done.said);
        assert!(done.said.contains("the stroke undone") && snapshot(&ed) == before, "{}", done.said);
        // Auto: the walk's kind on the stroke's facets, a plane here
        let before = snapshot(&ed);
        brush(mesh, &mut ed, hit as f64, at[0], at[1], at[2], 0.05 * mesh.diagonal, -1.0).expect("brushed");
        let done = stroke_end(mesh, &mut ed, 0, 0.0).expect("ended");
        assert_eq!(kind_of(&ed, ed.owner[hit]), Some(Kind::Plane), "{}", done.said);
        undoes(&mut ed, &before);
        // the brush extending a region over its neighbours, and the eraser, then their strokes ended: refitted
        let before = snapshot(&ed);
        brush(mesh, &mut ed, hit as f64, at[0], at[1], at[2], 0.1 * mesh.diagonal, plane as f64).expect("brushed");
        brush(mesh, &mut ed, hit as f64, at[0], at[1], at[2], 0.02 * mesh.diagonal, -2.0).expect("erased");
        assert!(ed.owner[hit] == NONE);
        let done = stroke_end(mesh, &mut ed, 0, 0.0).expect("ended");
        assert!(done.said.contains("fitted again") || done.said.contains("kept its surface"), "{}", done.said);
        undoes(&mut ed, &before);
        // a cylinder retyped as a plane: fitted, then undone; as a torus refused or fitted
        let before = snapshot(&ed);
        let done = retype(mesh, &mut ed, cyl as f64, 1, -1.0, 0.0).expect("retyped");
        assert_eq!(kind_of(&ed, cyl), Some(Kind::Plane), "{}", done.said);
        undoes(&mut ed, &before);
        let done = retype(mesh, &mut ed, cyl as f64, 0, seed as f64, 0.0).expect("retyped");
        assert_eq!(kind_of(&ed, cyl), Some(Kind::Cylinder), "{}", done.said);
        // clear, then discard: back to the painting opened
        let before = snapshot(&ed);
        clear(mesh, &mut ed).expect("cleared");
        assert!(ed.alive() == 0 && ed.unpainted == mesh.count);
        undoes(&mut ed, &before);
        assert!(ed.changed());
        discard(mesh, &mut ed).expect("discarded");
        assert!(!ed.changed());
        // the answer of the stroke: each facet changed once, as it is now
        let hit2 = ed.facets_of(cyl)[0];
        let c = mesh.centroids[hit2];
        let done = brush(mesh, &mut ed, hit2 as f64, c[0], c[1], c[2], 0.03 * mesh.diagonal, -2.0).expect("erased");
        let (bytes, info, _) = answer(mesh, &ed, &done, false);
        assert!(!bytes.is_empty() && bytes.chunks(8).all(|r| r[4..] == [0xff; 4]), "{info}");
        assert!(info.contains("\"region\":-1") && info.contains("\"changed\":null"), "{info}");
        stroke_end(mesh, &mut ed, 0, 0.0).expect("ended");
    }

    /// Each region of the sample removed, then filled from its first facet: the kind it had, for the largest of each
    /// kind (and how many of all, said).
    #[test]
    fn a_region_removed_and_filled_again_is_of_its_kind() {
        let out = sample();
        let k = &out.kept;
        let mut ed = opened_on(k);
        let (mut same, mut all) = (0, 0);
        let kinds: Vec<Kind> = KINDS.iter().copied().filter(|&kind| (0..ed.regions.len()).any(|r| kind_of(&ed, r) == Some(kind))).collect();
        let largest: Vec<usize> = kinds.iter().map(|&kind| largest(&ed, kind)).collect();
        for r in 0..ed.regions.len() {
            let was = kind_of(&ed, r);
            let seed = ed.facets_of(r)[0];
            remove(&k.mesh, &mut ed, r as f64).expect("removed");
            bucket(&k.mesh, &mut ed, seed as f64, &[]).expect("filled");
            let now = kind_of(&ed, ed.owner[seed]);
            all += 1;
            same += usize::from(now == was);
            if largest.contains(&r) {
                assert_eq!(now, was, "region {r}");
            }
            undo_redo(&mut ed, true).expect("undone");
            undo_redo(&mut ed, true).expect("undone");
        }
        assert!(!ed.changed());
        println!("{same} of {all} regions filled again as their kind");
    }

    #[test]
    fn a_painting_edited_builds_its_solid() {
        let out = sample();
        let k = out.kept;
        let mut ed = opened_on(&k);
        let cyl = largest(&ed, Kind::Cylinder);
        let removed = ed.counts[cyl];
        remove(&k.mesh, &mut ed, cyl as f64).expect("removed");
        let applied = applied(k.mesh, &ed, k.basis).expect("applied");
        assert!(applied.info.contains(&format!("\"edited\":{{\"regions\":1,\"unpainted\":{removed},\"from\":\"painting\"}}")), "{}", applied.info);
        assert_eq!(applied.kept.painted.unpainted, 0);
        // the facets unpainted a group with no surface: facet faces in the solid
        assert!(applied.kept.painted.groups.iter().any(|g| g.surface.is_none() && g.tris.len() == removed));
        match super::super::solid_of(Some(&applied.kept), b"edited", None) {
            Ok(b) => assert!(b.info.contains(&format!("\"facetFaces\":{removed}")) || b.info.contains("\"facetFaces\":"), "{}", b.info),
            Err(e) => panic!("no solid: {}", e.why),
        }
    }

    /// The bucket's region claims facets of the one filled before it, the fill and its claims one step to undo; a patch's
    /// facets stay its own.
    #[test]
    fn a_bucket_s_region_claims_from_those_beside_it() {
        let stl = super::super::manual::tests::fine_chords();
        let Opened { mesh, settings, .. } = opened(&stl, None, None).expect("opened");
        let n = mesh.count;
        let fresh = || {
            let mut ed = Editor::new(None, n, settings.face_tol(), Basis::default());
            ed.seal();
            ed
        };
        // the plane's first facet, then the round's last
        let mut ed = fresh();
        bucket(&mesh, &mut ed, 0.0, &[]).expect("filled");
        let plane = ed.counts[0];
        assert!(plane > 8, "the plane takes none of the round's: {plane}");
        let before = snapshot(&ed);
        let mut patched = ed.regions[0].clone();
        let done = bucket(&mesh, &mut ed, (n - 1) as f64, &[]).expect("filled");
        assert!(done.said.contains("claimed beside it") && ed.counts[0] < plane, "{}", done.said);
        for r in 0..2 {
            assert_eq!(ed.counts[r], ed.owner.iter().filter(|&&o| o == r).count(), "region {r}");
            let v = ed.regions[r].as_ref().expect("there");
            assert!(v.worst <= v.tol, "region {r}: {} past {}", v.worst, v.tol);
        }
        undoes(&mut ed, &before);
        // the same facets a patch's: none goes
        let tris: Vec<usize> = (0..n).filter(|&t| ed.owner[t] == 0).collect();
        let laid = patch_on(&mesh, &tris, mesh.exact(), &[], false).expect("a patch");
        if let Some(v) = &mut patched {
            v.surface = None;
            v.patch = Some(Arc::new(laid.fit.patch.surface));
        }
        ed.regions[0] = patched;
        bucket(&mesh, &mut ed, (n - 1) as f64, &[]).expect("filled");
        assert_eq!(ed.counts[0], plane, "a patch's facets went");
    }

    #[test]
    fn paints_from_scratch() {
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        let Opened { mesh, settings, .. } = opened(data, None, None).expect("opened");
        let n = mesh.count;
        let mut ed = Editor::new(None, n, settings.face_tol(), Basis::default());
        ed.seal();
        // bucket from a facet after another, until every facet is painted or none more is taken
        let mut regions = 0;
        for t in 0..n {
            if ed.owner[t] == NONE {
                bucket(&mesh, &mut ed, t as f64, &[]).expect("filled");
                regions += 1;
            }
        }
        assert!(ed.alive() == regions && ed.unpainted == 0 && ed.changed());
        let out = applied(mesh, &ed, Basis::default()).expect("applied");
        assert!(out.info.contains("\"edited\":"), "{}", out.info);
        let solid = super::super::solid_of(Some(&out.kept), b"scratch", None);
        assert!(solid.is_ok(), "{:?}", solid.err());
    }

    /// The rest painted on a painting with regions removed: the regions there and their facets exactly as they were,
    /// the facets left painted by new regions on surfaces, one step that undoes exactly.
    #[test]
    fn the_rest_painted_keeps_the_regions_there_and_undoes_exactly() {
        let out = sample();
        let k = &out.kept;
        let mesh = &k.mesh;
        let mut ed = opened_on(k);
        for kind in [Kind::Cylinder, Kind::Plane] {
            let r = largest(&ed, kind);
            remove(mesh, &mut ed, r as f64).expect("removed");
        }
        let left = ed.unpainted;
        assert!(left > 0);
        let before = snapshot(&ed);
        let (owner, regions, undo) = (ed.owner.clone(), ed.regions.clone(), ed.undo.len());
        let done = paint_rest(mesh, &mut ed, &[]).expect("painted");
        assert_eq!(ed.undo.len(), undo + 1, "one step: {}", done.said);
        for (t, &o) in owner.iter().enumerate() {
            if o != NONE {
                assert_eq!(ed.owner[t], o, "facet {t} moved from its region");
            }
        }
        assert!(ed.regions[..regions.len()] == regions[..], "a region there changed");
        let made: Vec<usize> = (regions.len()..ed.regions.len()).collect();
        assert!(!made.is_empty() && ed.unpainted < left, "{}", done.said);
        for &r in &made {
            let v = ed.regions[r].as_ref().expect("made");
            assert!(v.surface.is_some() && v.patch.is_none() && v.group.is_none() && ed.counts[r] > 0);
            // the loop's own tolerance for it, as a painting's region has
            assert!(
                v.tol >= mesh.exact() && v.tol <= REACH * mesh.exact() && v.worst.is_finite(),
                "{}: worst {} at {}",
                name_of(r, Some(v)),
                v.worst,
                v.tol
            );
        }
        assert!(done.said.contains(&format!("on the {left} facets left")), "{}", done.said);
        let (_, info, _) = answer(mesh, &ed, &done, false);
        assert!(info.contains(&format!("\"unpainted\":{}", ed.unpainted)) && info.contains("\"changed\":true"), "{info}");
        undoes(&mut ed, &before);
    }

    /// The rest painted from nothing: the NG loop's regions of the whole mesh, every facet painted; applied, a solid.
    /// Nothing left: nothing changed.
    #[test]
    fn the_rest_painted_from_nothing_is_the_whole_painting() {
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        let Opened { mesh, settings, .. } = opened(data, None, None).expect("opened");
        let mut ed = Editor::new(None, mesh.count, settings.face_tol(), Basis::default());
        ed.seal();
        let done = paint_rest(&mesh, &mut ed, &[]).expect("painted");
        let whole = painting::surfaces_ng(&mesh, settings.face_tol(), ExplorerNg::default(), &Watch::none()).expect("painted");
        assert!(ed.alive() == whole.len() && ed.unpainted == 0 && ed.undo.len() == 1, "{}", done.said);
        let before = snapshot(&ed);
        let again = paint_rest(&mesh, &mut ed, &[]).expect("said");
        assert!(again.said.contains("nothing changed") && snapshot(&ed) == before && ed.undo.len() == 1, "{}", again.said);
        let out = applied(mesh, &ed, Basis::default()).expect("applied");
        let solid = super::super::solid_of(Some(&out.kept), b"rest", None);
        assert!(solid.is_ok(), "{:?}", solid.err());
    }

    /// A gear, whose flanks' arcs are faces standing in its walls: painted from nothing, the same facets are together as in the
    /// whole painting; and those cleared of it and painted again are as they were.
    #[test]
    fn the_rest_painted_has_the_faces_standing_in_walls() {
        use untessellator_shapes::catalogue::{CHANGES, SHAPES, made};
        let i = SHAPES.iter().position(|s| s.id == "gear").expect("a shape");
        let values: Vec<f64> = SHAPES[i].params.iter().chain(CHANGES).map(|p| p.default).collect();
        let data = made(i, &values).expect("made").stl();
        let out = super::super::run(&data, &super::super::asked(None, None, 1), None, &|_: &str| {}).expect("painted");
        let mesh = &out.kept.mesh;
        let standing = painting::standing(mesh, None, &Watch::none()).expect("read");
        assert!(standing.len() > 10, "{}", standing.len());
        // each facet by the first one of its region
        let together = |ed: &Editor| {
            let mut first = vec![NONE; ed.regions.len()];
            (0..mesh.count)
                .map(|t| {
                    first.get_mut(ed.owner[t]).map_or(NONE, |f| {
                        if *f == NONE {
                            *f = t;
                            t
                        } else {
                            *f
                        }
                    })
                })
                .collect::<Vec<_>>()
        };
        let whole = opened_on(&out.kept);
        let mut ed = Editor::new(None, mesh.count, out.kept.face_tol, Basis::default());
        ed.seal();
        paint_rest(mesh, &mut ed, &[]).expect("painted");
        assert!(together(&ed) == together(&whole), "{} regions from nothing, {} in the whole painting", ed.alive(), whole.alive());
        let mut ed = opened_on(&out.kept);
        for r in &standing {
            let of = ed.owner[r.support[0]];
            remove(mesh, &mut ed, of as f64).expect("removed");
        }
        assert!(ed.unpainted > 0);
        paint_rest(mesh, &mut ed, &[]).expect("painted");
        assert!(together(&ed) == together(&whole), "{} regions painted again, {} before", ed.alive(), whole.alive());
    }

    /// The extrusions, or the patches, read among the unpainted facets alone: the regions there kept, the rest left
    /// unpainted, one step that undoes exactly; none of the other kind, and nothing changed by asking again.
    #[test]
    fn extrusions_and_patches_are_painted_on_the_unpainted_facets_alone() {
        use untessellator_shapes::catalogue::{CHANGES, SHAPES, made};
        for (id, swept) in [("cam", true), ("saddle", false)] {
            let i = SHAPES.iter().position(|s| s.id == id).expect("a shape");
            let values: Vec<f64> = SHAPES[i].params.iter().chain(CHANGES).map(|p| p.default).collect();
            let data = made(i, &values).expect("made").stl();
            let Opened { mesh, settings, .. } = opened(&data, None, None).expect("opened");
            let fresh = || {
                let mut ed = Editor::new(None, mesh.count, settings.face_tol(), Basis::default());
                ed.seal();
                ed
            };
            let mut ed = fresh();
            let before = snapshot(&ed);
            let done = paint_read(&mesh, &mut ed, &[], swept).expect("painted");
            assert!(ed.alive() > 0 && ed.undo.len() == 1, "{id}: {}", done.said);
            for v in ed.regions.iter().flatten() {
                let n = v.patch.as_ref().expect("a patch");
                assert!(n.extrusion().is_some() == swept && v.surface.is_none() && v.worst <= v.tol, "{id}: {} at {}", v.worst, v.tol);
            }
            let (owner, regions, face) = (ed.owner.clone(), ed.regions.clone(), ed.facets_of(0));
            undoes(&mut ed, &before);
            // one of its facets painted beforehand stays where it is, and no face found holds a painted facet
            let mut ed = fresh();
            bucket(&mesh, &mut ed, face[0] as f64, &[]).expect("filled");
            let held = ed.owner.clone();
            paint_read(&mesh, &mut ed, &[], swept).expect("painted");
            assert!(held.iter().zip(&ed.owner).all(|(&a, &b)| a == NONE || a == b), "{id}: a painted facet moved");
            // the rest painted after it: what it painted is kept, and asked again there is nothing left
            let mut ed = fresh();
            paint_read(&mesh, &mut ed, &[], swept).expect("painted");
            paint_rest(&mesh, &mut ed, &[]).expect("painted");
            assert!(owner.iter().zip(&ed.owner).all(|(&a, &b)| a == NONE || a == b) && ed.regions[..regions.len()] == regions[..], "{id}");
            assert_eq!(ed.unpainted, 0, "{id}");
            let steps = ed.undo.len();
            let again = paint_read(&mesh, &mut ed, &[], swept).expect("said");
            assert!(again.said.contains("nothing changed") && ed.undo.len() == steps, "{}", again.said);
        }
        // a part of planes and cylinders has neither
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        let Opened { mesh, settings, .. } = opened(data, None, None).expect("opened");
        let mut ed = Editor::new(None, mesh.count, settings.face_tol(), Basis::default());
        ed.seal();
        for swept in [true, false] {
            let none = paint_read(&mesh, &mut ed, &[], swept).expect("said");
            assert!(none.said.contains("nothing changed") && ed.alive() == 0 && ed.undo.is_empty(), "{}", none.said);
        }
    }

    /// The rest painted steps across no seam: no region it makes holds facets of a face on both sides of a seam cut
    /// across it.
    #[test]
    fn the_rest_painted_stops_at_the_seams() {
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        let Opened { mesh, settings, .. } = opened(data, None, None).expect("opened");
        let fresh = || {
            let mut ed = Editor::new(None, mesh.count, settings.face_tol(), Basis::default());
            ed.seal();
            ed
        };
        let face = (0..mesh.count)
            .step_by(mesh.count / 12)
            .map(|t| {
                let mut ed = fresh();
                bucket(&mesh, &mut ed, t as f64, &[]).expect("filled");
                ed.facets_of(0)
            })
            .max_by_key(Vec::len)
            .expect("a face");
        let (pairs, first) = super::super::cut_of(&mesh, &face);
        assert!(pairs.len() > 2);
        let mut ed = fresh();
        let done = paint_rest(&mesh, &mut ed, &pairs).expect("painted");
        assert!(done.said.contains(&format!("{} edges shut", pairs.len())), "{}", done.said);
        let mut sides = vec![[false; 2]; ed.regions.len()];
        for &t in &face {
            if let Some(s) = sides.get_mut(ed.owner[t]) {
                s[usize::from(first(t))] = true;
            }
        }
        assert!(sides.iter().all(|s| !(s[0] && s[1])), "a region crossed the seam");
        assert!(sides.iter().filter(|s| s[0] || s[1]).count() >= 2);
    }

    /// The bucket's walk steps across no seam: a face it fills whole is filled to the seed's side of a seam cut across it.
    #[test]
    fn the_bucket_stops_at_the_seams() {
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        let Opened { mesh, settings, .. } = opened(data, None, None).expect("opened");
        let fresh = || {
            let mut ed = Editor::new(None, mesh.count, settings.face_tol(), Basis::default());
            ed.seal();
            ed
        };
        // the largest face a bucket fills from any of a few facets
        let (seed, face) = (0..mesh.count)
            .step_by(mesh.count / 12)
            .map(|t| {
                let mut ed = fresh();
                bucket(&mesh, &mut ed, t as f64, &[]).expect("filled");
                (t, ed.facets_of(0))
            })
            .max_by_key(|(_, f)| f.len())
            .expect("a face");
        let (pairs, first) = super::super::cut_of(&mesh, &face);
        assert!(pairs.len() > 2 && face.contains(&seed));
        let mut ed = fresh();
        let done = bucket(&mesh, &mut ed, seed as f64, &pairs).expect("filled");
        let got = ed.facets_of(0);
        assert!(done.said.contains(&format!("{} edges shut", pairs.len())), "{}", done.said);
        assert!(!got.is_empty() && got.len() < face.len(), "{} of {} facets", got.len(), face.len());
        assert!(got.iter().all(|&t| first(t) == first(seed)), "the bucket crossed the seam");
        // the other side, filled from a facet of it: the rest of the face
        let other = *face.iter().find(|&&t| first(t) != first(seed)).expect("a facet beyond the seam");
        bucket(&mesh, &mut ed, other as f64, &pairs).expect("filled");
        let rest = ed.facets_of(1);
        assert!(
            rest.iter().all(|&t| first(t) != first(seed)) && got.len() + rest.len() == face.len(),
            "{} and {} of {}",
            got.len(),
            rest.len(),
            face.len()
        );
    }

    /// A unit cube, two facets a side (top, bottom, y = 0, y = 1, x = 0, x = 1), painted by hand on the sides' planes,
    /// the top's lifted `lift` x the mesh's tolerance: kept as a painting is.
    fn cube_kept(lift: f64) -> Kept {
        use untessellator_core::painting::{Group, Painted};
        let c = |i: usize| [if i & 1 == 0 { 0.0 } else { 1.0 }, if i & 2 == 0 { 0.0 } else { 1.0 }, if i & 4 == 0 { 0.0 } else { 1.0 }];
        // each side's corners, counter-clockwise seen from outside
        let sides = [[4, 5, 7, 6], [0, 2, 3, 1], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        let p: Vec<f64> = sides.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).flat_map(|t| t.map(c).concat()).collect();
        let mesh = Mesh::new(p).expect("a cube");
        let top = 1.0 + lift * mesh.exact();
        let plane = |origin: [f64; 3], normal: [f64; 3]| Surface::Plane { origin, normal };
        let surfaces = [
            plane([0.0, 0.0, top], [0.0, 0.0, 1.0]),
            plane([0.0; 3], [0.0, 0.0, -1.0]),
            plane([0.0; 3], [0.0, -1.0, 0.0]),
            plane([0.0, 1.0, 0.0], [0.0, 1.0, 0.0]),
            plane([0.0; 3], [-1.0, 0.0, 0.0]),
            plane([1.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
        ];
        let groups: Vec<Group> = surfaces
            .iter()
            .enumerate()
            .map(|(id, s)| Group { id, tris: vec![2 * id, 2 * id + 1], surface: Some(*s), patch: None, max_deviation: 0.0, tol: None })
            .collect();
        let painted = Painted { fills: 6, owner: (0..12).map(|t| t / 2).collect(), groups, unpainted: 0 };
        Kept { mesh, painted, face_tol: FaceTol::Chord, basis: Basis::default(), apart: None }
    }

    /// The faces demoted in the solid of `k`, as built for the page, said to be of painting `serial`.
    fn demoted_of(k: &Kept, serial: u64) -> Demoted {
        let built = super::super::solid_of(Some(k), b"cube", None).expect("a solid");
        let mut d = built.solid.demoted;
        d.serial = Some(serial);
        d
    }

    fn opened_as(k: &Kept, serial: u64) -> Editor {
        let mut ed = opened_on(k);
        ed.serial = Some(serial);
        ed
    }

    #[test]
    fn the_faces_demoted_are_unpainted_and_only_they() {
        // the top's plane a thousand tolerances above its facets: the top demoted, alone
        let k = cube_kept(1000.0);
        let demoted = demoted_of(&k, 7);
        assert_eq!(demoted.faces, vec![vec![0, 1]]);
        let mut ed = opened_as(&k, 7);
        let before = snapshot(&ed);
        let done = remove_demoted(&k.mesh, &mut ed, &demoted).expect("done");
        assert!(done.said.starts_with("1 demoted face unpainted: 2 facets (Plane 1 left with no facets: gone)"), "{}", done.said);
        // the top's facets unpainted, its region gone, nothing else changed
        assert!((0..12).all(|t| (ed.owner[t] == NONE) == (t < 2) && (t < 2 || ed.owner[t] == before.0[t])));
        assert!(ed.regions[0].is_none() && ed.regions[1..] == before.1[1..]);
        assert_eq!((ed.unpainted, ed.undo.len()), (2, 1));
        let (bytes, info, _) = answer(&k.mesh, &ed, &done, false);
        assert!(bytes.len() == 16 && info.contains("\"gone\":[0]"), "{info}");
        assert!(info.contains("\"demoted\":{\"faces\":1,\"unpainted\":1,\"facets\":2,\"left\":0,\"already\":0}"), "{info}");
        // one step: undone exactly, done again
        undoes(&mut ed, &before);
        // once undone, again: and a second time nothing is left
        remove_demoted(&k.mesh, &mut ed, &demoted).expect("done");
        let again = remove_demoted(&k.mesh, &mut ed, &demoted).expect("said");
        assert!(again.said == "no demoted face to unpaint: 1 already unpainted; nothing changed" && ed.undo.len() == 1, "{}", again.said);
    }

    #[test]
    fn a_demoted_face_whose_region_changed_is_left() {
        let k = cube_kept(1000.0);
        let demoted = demoted_of(&k, 3);
        let mut ed = opened_as(&k, 3);
        // the top refitted on its own facets first: on another plane now
        retype(&k.mesh, &mut ed, 0.0, 1, -1.0, 0.0).expect("retyped");
        assert!(ed.regions[0] != ed.opened.1[0]);
        let before = snapshot(&ed);
        let undo = ed.undo.len();
        let done = remove_demoted(&k.mesh, &mut ed, &demoted).expect("said");
        assert_eq!(done.said, "no demoted face to unpaint: 1 left, its region changed since; nothing changed");
        assert!(snapshot(&ed) == before && ed.undo.len() == undo && done.step.facets.is_empty());
        // undone: the region as opened, the face unpainted again
        undo_redo(&mut ed, true).expect("undone");
        let done = remove_demoted(&k.mesh, &mut ed, &demoted).expect("done");
        assert!(done.said.starts_with("1 demoted face unpainted"), "{}", done.said);
    }

    #[test]
    fn a_face_demoted_within_a_region_leaves_the_rest_fitted_again() {
        let k = cube_kept(0.0);
        let mut ed = opened_as(&k, 1);
        // a demoted face of one facet in the side y = 0 (and the top's, whose region the side's refit leaves as it
        // was), as a solid could list them
        let demoted = Demoted { serial: Some(1), faces: vec![vec![4], vec![0, 1]] };
        let before = snapshot(&ed);
        let done = remove_demoted(&k.mesh, &mut ed, &demoted).expect("done");
        assert!(done.said.starts_with("2 demoted faces unpainted: 3 facets ("), "{}", done.said);
        assert!(done.said.contains("Plane 3 fitted again on 1 facets") || done.said.contains("Plane 3 kept its surface"), "{}", done.said);
        assert!(ed.owner[4] == NONE && ed.owner[5] == 2 && ed.regions[2].is_some() && ed.unpainted == 3);
        undoes(&mut ed, &before);
        // many regions gone: counted, not each said
        let many = Demoted { serial: Some(1), faces: vec![vec![0, 1], vec![2, 3], vec![6, 7], vec![8, 9]] };
        let done = remove_demoted(&k.mesh, &mut ed, &many).expect("done");
        assert_eq!(done.said, "4 demoted faces unpainted: 8 facets (4 regions left with no facets: gone)");
        undoes(&mut ed, &before);
    }

    #[test]
    fn no_demotion_changes_nothing_and_a_stale_list_is_refused() {
        // the cube's planes on its facets: nothing demoted
        let k = cube_kept(0.0);
        let demoted = demoted_of(&k, 5);
        assert!(demoted.faces.is_empty());
        let mut ed = opened_as(&k, 5);
        let before = snapshot(&ed);
        let done = remove_demoted(&k.mesh, &mut ed, &demoted).expect("said");
        assert!(done.said == "the solid demoted no face: nothing changed" && snapshot(&ed) == before && ed.undo.is_empty(), "{}", done.said);
        // the list of another painting's solid, of none, or an editor opened from the input: refused
        let other = demoted_of(&cube_kept(1000.0), 6);
        assert!(remove_demoted(&k.mesh, &mut ed, &other).is_err());
        assert!(remove_demoted(&k.mesh, &mut ed, &Demoted::empty()).is_err());
        let mut input = Editor::new(None, 12, FaceTol::Chord, Basis::default());
        assert!(remove_demoted(&k.mesh, &mut input, &Demoted { serial: None, faces: vec![vec![0]] }).is_err());
        assert!(snapshot(&ed) == before);
    }

    // ── patches ─────────────────────────────────────────────────────────────

    /// The waved box (lib.rs's `waved_stl`, `n` x `n` cells a side) opened from the input as `edit_open` opens it: the
    /// mesh and an editor with nothing painted.
    fn waved_open(n: usize) -> (Mesh, Editor) {
        waved_at(n, None)
    }

    /// [`waved_open`] at the point tolerance `tol` (mm; none: found from the bends).
    fn waved_at(n: usize, tol: Option<f64>) -> (Mesh, Editor) {
        let data = super::super::waved_stl(&[[0.0; 3]], n);
        let Opened { mesh, settings, .. } = opened(&data, tol, None).expect("opened");
        let mut ed = Editor::new(None, mesh.count, settings.face_tol(), Basis::default());
        ed.seal();
        (mesh, ed)
    }

    /// The facets of the waved tops of `mesh`: facing up, above the bottom.
    fn tops(mesh: &Mesh) -> Vec<usize> {
        (0..mesh.count).filter(|&t| mesh.centroids[t][2] > 1.0 && mesh.normals[t][2] > 0.5).collect()
    }

    fn patch_of(ed: &Editor, r: usize) -> Option<&Nurbs> {
        ed.regions.get(r)?.as_ref()?.patch.as_deref()
    }

    /// The space of a top facet: the whole top (its border creases all round); across a seam cut over it, the seed's
    /// side alone; with a side painted, the seed's alone too. Nothing changes, no step to undo; the answer lists the space's facets.
    #[test]
    fn the_space_is_the_face_and_changes_nothing() {
        let (mesh, mut ed) = waved_open(12);
        let top = tops(&mesh);
        assert_eq!(top.len(), 2 * 12 * 12);
        let seed = top[top.len() / 2];
        let before = snapshot(&ed);
        let done = patch_space(&mesh, &mut ed, seed as f64, &[]).expect("the space");
        let mut got = done.listed.clone().expect("listed");
        got.sort_unstable();
        assert_eq!(got, top, "{}", done.said);
        assert!(snapshot(&ed) == before && ed.undo.is_empty() && done.extra == format!(",\"space\":{}", top.len()));
        let (bytes, info, dist) = answer(&mesh, &ed, &done, false);
        assert!(bytes.len() == 8 * top.len() && dist.is_empty() && info.contains("\"space\":288"), "{info}");
        // a seam across the top: the seed's side alone
        let (pairs, first) = super::super::cut_of(&mesh, &top);
        let done = patch_space(&mesh, &mut ed, seed as f64, &pairs).expect("the space");
        let half = done.listed.expect("listed");
        assert!(!half.is_empty() && half.len() < top.len() && half.iter().all(|&t| first(t) == first(seed)), "{}", half.len());
        assert!(snapshot(&ed) == before && ed.undo.is_empty());
        // that side made a patch: with no seam any more, the space of either side is its own, and a patch on the other
        // leaves the first as it is
        make_patch(&mesh, &mut ed, seed as f64, &pairs, 0.0, false).expect("a patch");
        let (r, other) = (ed.owner[seed], *top.iter().find(|&&t| first(t) != first(seed)).expect("the other side"));
        assert!(half.iter().all(|&t| ed.owner[t] == r));
        assert_eq!(patch_space(&mesh, &mut ed, seed as f64, &[]).expect("the space").listed.expect("listed").len(), half.len());
        let rest = patch_space(&mesh, &mut ed, other as f64, &[]).expect("the space").listed.expect("listed");
        assert!(rest.len() == top.len() - half.len() && rest.iter().all(|&t| ed.owner[t] == NONE), "{}", rest.len());
        let kept = patch_of(&ed, r).expect("a patch").clone();
        make_patch(&mesh, &mut ed, other as f64, &[], 0.0, false).expect("a second patch");
        assert!(ed.owner[other] != r && ed.counts[r] == half.len() && patch_of(&ed, r) == Some(&kept));
    }

    /// A patch made on the top: one step, undone and done again exactly; its info and the distances of its facets.
    #[test]
    fn a_patch_is_made_and_undone_exactly() {
        let (mesh, mut ed) = waved_open(24);
        let top = tops(&mesh);
        let before = snapshot(&ed);
        let clock = std::time::Instant::now();
        let done = make_patch(&mesh, &mut ed, top[7] as f64, &[], 0.0, false).expect("a patch");
        println!("a patch on the waved top ({} facets): {:?}; {}", top.len(), clock.elapsed(), done.said);
        let r = ed.owner[top[7]];
        let n = patch_of(&ed, r).expect("a patch region").clone();
        assert!(top.iter().all(|&t| ed.owner[t] == r) && ed.counts[r] == top.len() && ed.undo.len() == 1, "{}", done.said);
        let v = ed.regions[r].clone().expect("alive");
        assert!(v.tol == mesh.exact() && v.worst <= mesh.exact() && v.surface.is_none() && v.group.is_none());
        assert!(
            done.extra.contains(&format!("\"net\":[{},{}]", n.count()[0], n.count()[1])) && done.extra.contains("\"vertices\":"),
            "{}",
            done.extra
        );
        let (bytes, info, dist) = answer(&mesh, &ed, &done, false);
        assert!(bytes.len() == 8 * top.len() && info.contains("\"kind\":\"patch\"") && info.contains("\"net\":["), "{info}");
        // the distances: a record a facet of the patch, each within the tolerance at the corners
        assert_eq!(dist.len(), 28 * top.len());
        for rec in dist.chunks(28) {
            let t = u32::from_le_bytes([rec[0], rec[1], rec[2], rec[3]]) as usize;
            assert_eq!(ed.owner[t], r);
            let d: Vec<f32> = rec[4..].chunks(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
            assert!(d[..3].iter().all(|x| f64::from(x.abs()) <= 1.001 * mesh.exact()), "{d:?}");
            assert!((f64::from(d[0]) - n.distance(mesh.corner(t, 0))).abs() < 1e-6);
        }
        undoes(&mut ed, &before);
        // a second time the same patch
        make_patch(&mesh, &mut ed, top[7] as f64, &[], 0.0, false).expect("again");
        assert_eq!(patch_of(&ed, ed.owner[top[7]]), Some(&n));
    }

    /// The top bucketed into regions first: a patch from a facet of one takes that region's facets alone, the region
    /// gone, every other one untouched; undone exactly.
    #[test]
    fn a_patch_on_a_region_takes_that_region_alone() {
        let (mesh, mut ed) = waved_open(12);
        let top = tops(&mesh);
        for &t in &top {
            if ed.owner[t] == NONE {
                bucket(&mesh, &mut ed, t as f64, &[]).expect("filled");
            }
        }
        let side = (0..mesh.count).find(|&t| mesh.normals[t][0] < -0.9).expect("a side facet");
        bucket(&mesh, &mut ed, side as f64, &[]).expect("filled");
        let held: Vec<usize> = (0..ed.regions.len()).filter(|&r| top.iter().any(|&t| ed.owner[t] == r)).collect();
        let side_region = (ed.owner[side], ed.regions[ed.owner[side]].clone());
        let (owner, was) = (ed.owner.clone(), ed.owner[top[0]]);
        let others: Vec<_> = held.iter().filter(|&&h| h != was).map(|&h| (h, ed.regions[h].clone())).collect();
        assert!(!others.is_empty());
        let before = snapshot(&ed);
        let done = make_patch(&mesh, &mut ed, top[0] as f64, &[], 0.0, false).expect("a patch");
        println!("{} regions held the top: {}", held.len(), done.said);
        let r = ed.owner[top[0]];
        assert!(patch_of(&ed, r).is_some() && ed.regions[was].is_none(), "{}", done.said);
        assert!((0..mesh.count).all(|t| ed.owner[t] == if owner[t] == was { r } else { owner[t] }));
        assert!(others.iter().all(|(h, v)| ed.regions[*h] == *v));
        assert_eq!((ed.owner[side], ed.regions[side_region.0].clone()), side_region);
        undoes(&mut ed, &before);
    }

    /// A refused fit (an open tube, which goes all round): nothing changes, and why is said.
    #[test]
    fn a_refused_patch_changes_nothing() {
        let (n, m) = (24, 6);
        let at = |i: usize, j: usize| {
            let a = std::f64::consts::TAU * (i % n) as f64 / n as f64;
            [5.0 * a.cos(), 5.0 * a.sin(), 2.0 * j as f64]
        };
        let mut flat = Vec::new();
        for i in 0..n {
            for j in 0..m {
                for tri in [[at(i, j), at(i + 1, j), at(i + 1, j + 1)], [at(i, j), at(i + 1, j + 1), at(i, j + 1)]] {
                    flat.extend(tri.iter().flatten());
                }
            }
        }
        let mesh = Mesh::new(flat).expect("a tube");
        let mut ed = Editor::new(None, mesh.count, FaceTol::Chord, Basis::default());
        ed.seal();
        let before = snapshot(&ed);
        let done = make_patch(&mesh, &mut ed, 0.0, &[], 0.0, false).expect("said");
        assert!(done.said.starts_with("no patch here at ") && done.said.contains("tube") && done.extra.contains("\"refused\":"), "{}", done.said);
        assert!(snapshot(&ed) == before && ed.undo.is_empty());
    }

    /// A region made a patch from its menu is fitted at the tolerance asked and keeps it; a refusal names the tolerance.
    #[test]
    fn a_region_made_a_patch_takes_the_tolerance_asked() {
        let (mesh, mut ed) = waved_open(12);
        let side = (0..mesh.count).find(|&t| mesh.normals[t][0] < -0.9).expect("a side facet");
        bucket(&mesh, &mut ed, side as f64, &[]).expect("filled");
        let r = ed.owner[side];
        let own = ed.regions[r].as_ref().map(|v| v.tol).expect("a region");
        let done = retype(&mesh, &mut ed, r as f64, PATCH, -1.0, 3.0 * own).expect("retyped");
        assert!(patch_of(&ed, r).is_some(), "{}", done.said);
        assert_eq!(ed.regions[r].as_ref().map(|v| v.tol), Some(3.0 * own));
        undo_redo(&mut ed, true).expect("undone");
        assert_eq!(ed.regions[r].as_ref().map(|v| v.tol), Some(own));
        let done = retype(&mesh, &mut ed, r as f64, PATCH, -1.0, f64::NAN).expect("retyped");
        assert!(patch_of(&ed, r).is_some(), "{}", done.said);
        assert_eq!(ed.regions[r].as_ref().map(|v| v.tol), Some(own));
    }

    /// Every facet of the waved box painted by the bucket, then the top made a patch: the regions.
    fn waved_painted(n: usize) -> (Mesh, Editor, usize) {
        let (mesh, mut ed) = waved_open(n);
        let top = tops(&mesh);
        for t in 0..mesh.count {
            if ed.owner[t] == NONE && !top.contains(&t) {
                bucket(&mesh, &mut ed, t as f64, &[]).expect("filled");
            }
        }
        make_patch(&mesh, &mut ed, top[0] as f64, &[], 0.0, false).expect("a patch");
        let r = ed.owner[top[0]];
        (mesh, ed, r)
    }

    /// Applied: the painting has the patch's group, measured; its solid builds with the patch's face on a B-spline
    /// surface, its STEP holds one; `patch(group)` gives the patch; `gaps()` measures its face; opened again from that
    /// painting, the region is the same patch.
    #[test]
    fn a_patch_applied_is_a_face_of_the_solid() {
        let (mesh, ed, r) = waved_painted(16);
        let n = patch_of(&ed, r).expect("a patch").clone();
        let facets = ed.facets_of(r);
        let out = applied(mesh, &ed, Basis::default()).expect("applied");
        let k = &out.kept;
        let g = k.painted.groups.iter().find(|g| g.patch.is_some()).expect("the patch's group");
        assert!(g.surface.is_none() && g.patch.as_ref() == Some(&n) && g.tris == facets && g.max_deviation <= k.mesh.exact(), "{}", g.max_deviation);
        assert_eq!(k.painted.groups.iter().filter(|g| g.patch.is_some()).count(), 1);
        assert!(out.report.contains("\"type\":\"patch\""), "the report names it");
        let built = super::super::solid_of(Some(k), b"waved", None).unwrap_or_else(|e| panic!("no solid: {}", e.why));
        println!("{}", built.info);
        assert!(built.info.contains("\"patchFaces\":1,") && built.info.contains("\"demoted\":0,"), "{}", built.info);
        assert!(built.text.contains("B_SPLINE_SURFACE_WITH_KNOTS"));
        // patch(group): the info and the buffers' sizes agree with the surface; an error for a group with none
        let d = super::super::patches::drawn(&k.mesh, &k.painted.groups, g.id as f64).expect("drawn");
        let [nu, nv] = n.count();
        assert_eq!(d.control.len(), 12 * nu * nv);
        assert!(d.info.contains(&format!("\"net\":[{nu},{nv}]")) && d.info.contains(&format!("\"facets\":{}", facets.len())), "{}", d.info);
        let grid: Vec<usize> = {
            let at = d.info.find("\"grid\":[").expect("grid") + 8;
            d.info[at..].split(']').next().expect("grid").split(',').map(|x| x.parse().expect("a number")).collect()
        };
        assert_eq!(d.grid.len(), 24 * grid[0] * grid[1]);
        assert!(grid.iter().all(|&g| (9..=129).contains(&g)), "{grid:?}");
        assert!(!d.lines.is_empty() && d.lines.len().is_multiple_of(28));
        let breaks = [n.breaks(0, &Watch::none()).len(), n.breaks(1, &Watch::none()).len()];
        assert_eq!(d.lines.len() / 28, breaks[0] * (grid[1] - 1) + breaks[1] * (grid[0] - 1));
        let plain = k.painted.groups.iter().find(|g| g.surface.is_some()).expect("a plane");
        assert!(super::super::patches::drawn(&k.mesh, &k.painted.groups, plain.id as f64).is_err());
        assert!(super::super::patches::drawn(&k.mesh, &k.painted.groups, 1e6).is_err());
        // meet(tol, reach): the patch, by its group's id, and a plane beside it, along the border's vertices on both
        let beside = k.painted.groups.iter().filter_map(|g| g.surface).find_map(|s| {
            let mut on: Vec<V3> =
                facets.iter().flat_map(|&t| [0, 1, 2].map(|c| k.mesh.corner(t, c))).filter(|&p| s.distance(p).abs() < 1e-6).collect();
            on.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
            on.dedup();
            (on.len() > 4).then_some((s, on))
        });
        let (plane, border) = beside.expect("a plane beside the patch");
        let request = |id: f64| -> Vec<u8> {
            let mut x = vec![5.0, id, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
            // (a plane's kind)
            x.push(0.0);
            x.extend(super::super::manual::numbers(&plane));
            x.extend(border.iter().flatten());
            x.iter().flat_map(|v| v.to_le_bytes()).collect()
        };
        let met = super::super::meet::met(&request(g.id as f64), &k.painted.groups, 1e-3, 0.1).expect("they meet");
        // (the wave is level there: a line, as long as the box)
        assert!(met.starts_with("{\"curve\":\"line\",\"length\":9.99") || met.starts_with("{\"curve\":\"line\",\"length\":10"), "{met}");
        assert!(super::super::meet::met(&request(plain.id as f64), &k.painted.groups, 1e-3, 0.1).is_err(), "a group on no patch");
        // gaps(): the patch's face measured, its gaps small
        let (_, _, info) = super::super::gap::gaps_of(&k.mesh, &built.solid.gaps).expect("gaps");
        assert!(info.contains("\"kind\":\"patch\",\"curved\":true,\"facets\":"), "{info}");
        // opened again: the region the same patch, on the same facets
        let again = opened_on(k);
        let back = again.owner[facets[0]];
        assert_eq!(patch_of(&again, back), Some(&n));
        assert_eq!(again.facets_of(back), facets);
        assert_eq!(again.regions[back].as_ref().map(|v| (v.tol, v.group)), Some((k.mesh.exact(), Some(g.id))));
    }

    /// A plane made a patch and back; a patch brushed larger fitted again as a patch.
    #[test]
    fn to_a_patch_and_back_and_brushed_larger() {
        let (mesh, mut ed) = waved_open(12);
        let side = (0..mesh.count).find(|&t| mesh.normals[t][0] < -0.9).expect("a side facet");
        bucket(&mesh, &mut ed, side as f64, &[]).expect("filled");
        let r = ed.owner[side];
        assert_eq!(kind_of(&ed, r), Some(Kind::Plane));
        let before = snapshot(&ed);
        let done = retype(&mesh, &mut ed, r as f64, PATCH, -1.0, 0.0).expect("retyped");
        assert!(patch_of(&ed, r).is_some() && ed.regions[r].as_ref().is_some_and(|v| v.surface.is_none()), "{}", done.said);
        assert!(done.said.contains(&format!("now Patch {}, ", r + 1)), "{}", done.said);
        let back = retype(&mesh, &mut ed, r as f64, 1, -1.0, 0.0).expect("retyped");
        assert!(kind_of(&ed, r) == Some(Kind::Plane) && patch_of(&ed, r).is_none(), "{}", back.said);
        undo_redo(&mut ed, true).expect("undone");
        undoes(&mut ed, &before);
        // a patch on half the top (a seam across it), brushed over the other half: fitted again, larger
        let top = tops(&mesh);
        let (pairs, first) = super::super::cut_of(&mesh, &top);
        make_patch(&mesh, &mut ed, top[0] as f64, &pairs, 0.0, false).expect("half");
        let p = ed.owner[top[0]];
        let small = patch_of(&ed, p).expect("a patch").clone();
        // the other half's facet nearest the top's middle (beside the seam), brushed within the top's border
        let near = |t: usize| (mesh.centroids[t][0] - 5.0).hypot(mesh.centroids[t][1] - 5.0);
        let other = *top.iter().filter(|&&t| first(t) != first(top[0])).min_by(|&&a, &&b| near(a).total_cmp(&near(b))).expect("the other half");
        let c = mesh.centroids[other];
        let brushed = brush(&mesh, &mut ed, other as f64, c[0], c[1], c[2], 2.0, p as f64).expect("brushed");
        // the brush's call measures nothing; the stroke's end gives the patch's facets their distances
        assert!(answer(&mesh, &ed, &brushed, false).2.is_empty());
        let done = stroke_end(&mesh, &mut ed, 0, 0.0).expect("ended");
        assert_eq!(answer(&mesh, &ed, &done, false).2.len(), 28 * ed.counts[p]);
        assert!(done.said.contains(&format!("Patch {} fitted again", p + 1)), "{}", done.said);
        assert!(patch_of(&ed, p).is_some_and(|n| *n != small) && ed.owner[other] == p);
    }

    /// A box whose top is a wave swept along a direction skew to its sides, opened from the input: its STL, the mesh, the
    /// editor with the top painted as one region of kind `kind`, and that region.
    pub(super) fn swept_painted(kind: u32) -> (Vec<u8>, Mesh, Editor, usize) {
        topped_painted(kind, &|x, y| 5.0 + 0.8 * (0.7 * (x + 0.3 * y)).sin() + 0.1 * y)
    }

    /// A box of the top `wave`, its facets painted, the top a region asked for as `kind`.
    fn topped_painted(kind: u32, wave: &dyn Fn(f64, f64) -> f64) -> (Vec<u8>, Mesh, Editor, usize) {
        let data = super::super::topped_stl(&[[0.0; 3]], 32, wave);
        let Opened { mesh, settings, .. } = opened(&data, Some(1e-3), None).expect("opened");
        let mut ed = Editor::new(None, mesh.count, settings.face_tol(), Basis::default());
        ed.seal();
        paint_rest(&mesh, &mut ed, &[]).expect("painted");
        let tops = tops(&mesh);
        // a stroke over the whole top alone: the other faces stop it
        let mut stroke = Stroke::default();
        let r = ed.add_region();
        ed.set_region(r, Some(Region { tol: mesh.exact(), ..blank() }), &mut stroke.step);
        for &t in &tops {
            let from = ed.owner[t];
            ed.set_owner(t, r, &mut stroke.step);
            if from != NONE && !stroke.touched.contains(&from) {
                stroke.touched.push(from);
            }
        }
        (stroke.made, stroke.first) = (Some(r), Some(tops[0]));
        stroke.touched.push(r);
        ed.stroke = Some(stroke);
        let done = stroke_end(&mesh, &mut ed, kind, 0.0).expect("ended");
        assert!(done.extra.contains("\"undone\":false"), "{}", done.said);
        (data, mesh, ed, r)
    }

    fn blank() -> Region {
        Region { surface: None, patch: None, tol: 0.0, worst: 0.0, group: None, guides: Vec::new(), uses: Vec::new(), by_hand: false }
    }

    /// A new region asked for as an extrusion is one, said so, its direction in the info; it takes no layout of
    /// a patch's, but its own tolerance and net steps, an extrusion still, and is drawn; made a patch and back it is one again; with facets erased it is fitted again
    /// as one; every step undoes exactly.
    #[test]
    fn an_extrusion_is_painted_kept_and_undone() {
        let (_, mesh, mut ed, r) = swept_painted(EXTRUSION);
        let along = patch_of(&ed, r).and_then(Nurbs::extrusion).expect("an extrusion");
        let want = [-0.3, 1.0, 0.1];
        let turn = (0..3).map(|k| along[k] * want[k]).sum::<f64>().abs() / (along.iter().map(|x| x * x).sum::<f64>() * 1.1).sqrt();
        assert!(turn > 1.0 - 1e-6, "{along:?}");
        let info = region_json(&ed, r);
        assert!(info.contains("\"kind\":\"extrusion\"") && info.contains("\"direction\":["), "{info}");
        assert_eq!(name_of(r, ed.regions[r].as_ref()), format!("Extrusion {}", r + 1));
        let before = snapshot(&ed);
        let steps = ed.undo.len();
        let done = patch_auto(&mesh, &mut ed, r as f64, false).expect("said");
        assert!(done.said.contains("is no patch"), "{}", done.said);
        assert!(snapshot(&ed) == before && ed.undo.len() == steps);
        // looser: fewer control points; back at the mesh's, the same again
        let net = patch_of(&ed, r).expect("a net").count();
        let done = patch_tol(&mesh, &mut ed, r as f64, 100.0 * mesh.exact()).expect("fitted");
        assert!(patch_of(&ed, r).is_some_and(|n| n.extrusion().is_some() && n.count()[0] < net[0]), "{}", done.said);
        let loose = snapshot(&ed);
        patch_tol(&mesh, &mut ed, r as f64, 0.0).expect("fitted");
        assert!(patch_of(&ed, r).is_some_and(|n| n.extrusion().is_some() && n.count() == net));
        undoes(&mut ed, &loose);
        undo_redo(&mut ed, true).expect("undone");
        assert!(snapshot(&ed) == before);
        // coarser step by step down to the coarsest that runs as the facets do, each an extrusion and one step to undo;
        // then finer again
        let mut last = net[0];
        loop {
            let held = snapshot(&ed);
            let done = patch_step(&mesh, &mut ed, r as f64, false).expect("stepped");
            let now = patch_of(&ed, r).filter(|n| n.extrusion().is_some()).map(Nurbs::count).expect("an extrusion");
            println!("{}", done.said);
            if done.said.contains("not made coarser") {
                assert!(snapshot(&ed) == held && now[0] == last);
                break;
            }
            assert!(now[0] < last && now[1] == 2, "{}", done.said);
            last = now[0];
            undoes(&mut ed, &held);
            undo_redo(&mut ed, false).expect("done again");
        }
        assert!(last < net[0] / 2, "{last}");
        let done = patch_step(&mesh, &mut ed, r as f64, true).expect("stepped");
        assert!(patch_of(&ed, r).is_some_and(|n| n.extrusion().is_some() && n.count()[0] > last), "{}", done.said);
        assert!(patch_drawn(&mesh, &ed, r as f64).expect("drawn").info.contains("\"net\":["));
        while snapshot(&ed) != before {
            undo_redo(&mut ed, true).expect("undone");
        }
        // a patch, and an extrusion again
        retype(&mesh, &mut ed, r as f64, PATCH, -1.0, 0.0).expect("retyped");
        assert!(ed.regions[r].as_ref().is_some_and(Region::freeform));
        let patched = snapshot(&ed);
        retype(&mesh, &mut ed, r as f64, EXTRUSION, -1.0, 0.0).expect("retyped");
        assert!(ed.regions[r].as_ref().is_some_and(Region::extruded));
        undoes(&mut ed, &patched);
        undo_redo(&mut ed, true).expect("undone");
        assert!(snapshot(&ed) == before);
        // a corner erased
        let top = tops(&mesh);
        let c = mesh.centroids[top[0]];
        brush(&mesh, &mut ed, top[0] as f64, c[0], c[1], c[2], 1.0, -2.0).expect("erased");
        let done = stroke_end(&mesh, &mut ed, 0, 0.0).expect("ended");
        assert!(done.said.contains(&format!("Extrusion {} fitted again", r + 1)), "{}", done.said);
        assert!(ed.regions[r].as_ref().is_some_and(Region::extruded) && ed.owner[top[0]] == NONE);
        undoes(&mut ed, &before);
    }

    /// An extrusion made on the space round a facet: a new region on the whole top, its direction found, one step undone
    /// exactly; made in a region's place it takes that region's facets; on a flat side it is refused, nothing changed.
    #[test]
    fn an_extrusion_is_made_on_a_space() {
        let (_, mesh, mut ed, r) = swept_painted(PATCH);
        let top = tops(&mesh);
        let painted = snapshot(&ed);
        make_patch(&mesh, &mut ed, top[7] as f64, &[], 0.0, true).expect("in the patch's place");
        assert!(ed.regions[r].is_none() && ed.regions[ed.owner[top[7]]].as_ref().is_some_and(Region::extruded));
        undoes(&mut ed, &painted);
        remove(&mesh, &mut ed, r as f64).expect("unpainted");
        let before = snapshot(&ed);
        let done = make_patch(&mesh, &mut ed, top[7] as f64, &[], 0.0, true).expect("an extrusion");
        let r = ed.owner[top[7]];
        assert!(top.iter().all(|&t| ed.owner[t] == r) && ed.counts[r] == top.len(), "{}", done.said);
        let v = ed.regions[r].as_ref().expect("alive");
        assert!(v.extruded() && v.worst <= v.tol && v.tol == mesh.exact(), "{}", done.said);
        assert!(done.said.starts_with(&format!("Extrusion {}", r + 1)) && done.extra.contains("\"patch\":{"), "{}", done.said);
        undoes(&mut ed, &before);
        let side = (0..mesh.count).find(|&t| mesh.normals[t][0] < -0.9).expect("a side facet");
        let done = make_patch(&mesh, &mut ed, side as f64, &[], 0.0, true).expect("said");
        assert!(done.said.contains("no extrusion here") && done.extra.contains("\"refused\":"), "{}", done.said);
        assert!(snapshot(&ed) == before);
    }

    /// A line along the sweep is followed and fixes the direction, one marked a break is a double knot of the profile, a
    /// U curve is not followed; one step each to undo. The lines are kept through a net step, a patch and back, and
    /// applied, where the solid holds the face still; opened again they are the region's.
    #[test]
    fn an_extrusion_follows_its_sweep_lines() {
        // a flat running tangent into an arc, climbing along y
        let wave = |x: f64, y: f64| 5.0 + 0.1 * y + if x > 5.0 { 7.0 - (49.0 - (x - 5.0) * (x - 5.0)).sqrt() } else { 0.0 };
        let (_, mesh, mut ed, r) = topped_painted(EXTRUSION, &wave);
        let top = tops(&mesh);
        let before = snapshot(&ed);
        let net = patch_of(&ed, r).expect("a net").count()[0];
        let line = curve(patch::Way::V, top_line(&mesh, &top, 0, 5.0));
        let across = curve(patch::Way::U, top_line(&mesh, &top, 1, 5.0));
        let send = |ed: &mut Editor, curves: &[Curve]| patch_guides(&mesh, ed, r as f64, &words_of(curves)).expect("sent");
        let done = send(&mut ed, &[line.clone(), across]);
        assert!(done.said.contains("1 of 2 guides followed"), "{}", done.said);
        assert_eq!(ed.regions[r].as_ref().expect("it").uses, [patch::Use::Used, patch::Use::Section]);
        let d = patch_of(&ed, r).and_then(Nurbs::extrusion).expect("an extrusion");
        assert!((d[2] / d[1] - 0.1).abs() < 1e-6 && (d[0] / d[1]).abs() < 1e-6, "{d:?}");
        undoes(&mut ed, &before);
        // the border: a side along the sweep set as a V guide; an end set as a U one, which the climbing face's is not
        // square to, and says so, the direction as without it
        let side = |k: usize, c: f64| curve(patch::Way::V, border_line(&mesh, &top, k, c));
        let done = send(&mut ed, &[side(0, 0.0)]);
        assert_eq!(ed.regions[r].as_ref().expect("it").uses, [patch::Use::Used], "{}", done.said);
        undoes(&mut ed, &before);
        let done = send(&mut ed, &[Curve { way: patch::Way::U, ..side(1, 0.0) }]);
        assert_eq!(ed.regions[r].as_ref().expect("it").uses, [patch::Use::Section], "{}", done.said);
        undoes(&mut ed, &before);
        let done = send(&mut ed, &[Curve { jump: true, ..line }]);
        println!("{} for {net}", done.said);
        let doubled = |ed: &Editor| {
            let k = &patch_of(ed, r).expect("a net").knots()[0];
            k.get(4..k.len() - 4).is_some_and(|k| k.windows(2).any(|w| w[1] - w[0] < 1e-12))
        };
        assert!(doubled(&ed) && patch_of(&ed, r).is_some_and(|n| n.count()[0] <= net), "{}", done.said);
        undoes(&mut ed, &before);
        undo_redo(&mut ed, false).expect("done again");
        // through a step finer, a patch and back
        patch_step(&mesh, &mut ed, r as f64, true).expect("stepped");
        assert!(doubled(&ed));
        retype(&mesh, &mut ed, r as f64, PATCH, -1.0, 0.0).expect("retyped");
        retype(&mesh, &mut ed, r as f64, EXTRUSION, -1.0, 0.0).expect("retyped");
        assert!(doubled(&ed) && ed.regions[r].as_ref().is_some_and(|v| v.extruded() && v.uses == [patch::Use::Used]));
        // applied: a face of the solid still, its lines the region's when it is opened again
        let facets = ed.facets_of(r);
        let out = applied(mesh, &ed, Basis::default()).expect("applied");
        let k = &out.kept;
        let built = super::super::solid_of(Some(k), b"swept", None).unwrap_or_else(|e| panic!("no solid: {}", e.why));
        assert!(built.info.contains("\"patchFaces\":1,") && built.info.contains("\"demoted\":0,"), "{}", built.info);
        assert!(built.text.contains("SURFACE_OF_LINEAR_EXTRUSION"));
        let mut again = opened_on(k);
        guides_given(&mut again, &guides_kept(&ed, Some(k)));
        let back = again.regions[again.owner[facets[0]]].as_ref().expect("the region");
        assert_eq!(Some(&back.guides), ed.regions[r].as_ref().map(|v| &v.guides));
    }

    /// A plane is refused and changes nothing; a wave that bends both ways is refused so too, or the nearest extrusion,
    /// said to be a draft past its tolerance (no curves offered to mend it), one step to undo.
    #[test]
    fn an_extrusion_refused_or_a_draft_is_said() {
        let (_, mesh, mut ed, _) = swept_painted(EXTRUSION);
        let side = (0..mesh.count).find(|&t| mesh.normals[t][0] < -0.9).expect("a side facet");
        let before = snapshot(&ed);
        let flat = ed.owner[side];
        let done = retype(&mesh, &mut ed, flat as f64, EXTRUSION, -1.0, 0.0).expect("said");
        assert!(done.said.contains("is no extrusion") && done.said.contains("flat") && snapshot(&ed) == before, "{}", done.said);
        let (mesh, mut ed, r) = waved_painted(16);
        let before = snapshot(&ed);
        let done = retype(&mesh, &mut ed, r as f64, EXTRUSION, -1.0, 0.0).expect("said");
        println!("{}", done.said);
        if ed.regions[r].as_ref().is_some_and(Region::extruded) {
            assert!(ed.regions[r].as_ref().is_some_and(|v| v.worst > v.tol));
            assert!(done.said.contains("a draft, to mend with sweep lines, seams"), "{}", done.said);
            undoes(&mut ed, &before);
        } else {
            assert!(done.said.contains("is no extrusion") && snapshot(&ed) == before, "{}", done.said);
        }
    }

    /// Applied, an extrusion is its group's, named and counted so, a face of the solid written as a
    /// SURFACE_OF_LINEAR_EXTRUSION; opened again from the painting it is an extrusion still.
    #[test]
    fn an_extrusion_applied_is_a_face_of_the_solid() {
        let (_, mesh, ed, r) = swept_painted(EXTRUSION);
        let n = patch_of(&ed, r).expect("a net").clone();
        let facets = ed.facets_of(r);
        let out = applied(mesh, &ed, Basis::default()).expect("applied");
        assert!(out.report.contains("\"type\":\"extrusion\"") && out.report.contains("\"extrusion\":1}"), "the report names and counts it");
        assert!(!out.report.contains("\"patch\""), "and no patch");
        let k = &out.kept;
        let built = super::super::solid_of(Some(k), b"swept", None).unwrap_or_else(|e| panic!("no solid: {}", e.why));
        println!("{}", built.info);
        assert!(built.info.contains("\"patchFaces\":1,") && built.info.contains("\"demoted\":0,"), "{}", built.info);
        assert!(built.text.contains("SURFACE_OF_LINEAR_EXTRUSION") && !built.text.contains("B_SPLINE_SURFACE"));
        let (_, _, info) = super::super::gap::gaps_of(&k.mesh, &built.solid.gaps).expect("gaps");
        assert!(info.contains("\"kind\":\"extrusion\",\"curved\":true"), "{info}");
        let again = opened_on(k);
        let back = again.owner[facets[0]];
        assert!(patch_of(&again, back) == Some(&n) && again.regions[back].as_ref().is_some_and(Region::extruded));
    }

    /// Two waved boxes painted body by body: a patch on the second's top, applied, keeps the bodies; its solid each
    /// body's on its own, the patch's face on a B-spline.
    #[test]
    fn a_patch_on_one_body_of_two_keeps_the_bodies() {
        let data = super::super::waved_stl(&[[0.0; 3], [30.0, 0.0, 0.0]], 12);
        let out = super::super::run(&data, &super::super::asked(None, None, 1), None, &|_: &str| {}).expect("painted");
        assert_eq!(out.kept.bodies().len(), 2);
        let tols: Vec<f64> = out.kept.bodies().iter().map(|b| b.tol).collect();
        let mesh = &out.kept.mesh;
        let mut ed = opened_on(&out.kept);
        let seed = tops(mesh).into_iter().find(|&t| mesh.centroids[t][0] > 25.0).expect("the second's top");
        let done = make_patch(mesh, &mut ed, seed as f64, &[], 0.0, false).expect("a patch");
        assert!(patch_of(&ed, ed.owner[seed]).is_some(), "{}", done.said);
        let cut = applied_to(out.kept, &ed).expect("applied");
        assert_eq!(cut.kept.bodies().iter().map(|b| b.tol).collect::<Vec<_>>(), tols);
        assert!(cut.info.contains("\"bodies\":2,"), "{}", cut.info);
        let [_, second] = cut.kept.bodies() else { panic!("{} bodies", cut.kept.bodies().len()) };
        let own = &cut.kept.painted.groups[second.groups.clone()];
        assert_eq!(own.iter().filter(|g| g.patch.is_some()).count(), 1);
        assert!(cut.kept.painted.groups[..second.groups.start].iter().all(|g| g.patch.is_none()));
        let built = super::super::solid_of(Some(&cut.kept), b"two", None).unwrap_or_else(|e| panic!("no solid: {}", e.why));
        assert!(built.info.contains("\"apart\":true,") && built.info.contains("\"patchFaces\":1,"), "{}", built.info);
    }

    /// The edges along the grid line of coordinate `k` at `c` over the waved top's facets `top`, in order along it,
    /// each as the two facets it lies between.
    fn top_line(mesh: &Mesh, top: &[usize], k: usize, c: f64) -> Vec<(u32, u32)> {
        let among: std::collections::HashSet<usize> = top.iter().copied().collect();
        let mut edges: Vec<(f64, (u32, u32))> = Vec::new();
        for &g in top {
            for e in &mesh.adjacency[g] {
                let u = e.neighbor;
                if g >= u || !among.contains(&u) {
                    continue;
                }
                let cu = [mesh.corner(u, 0), mesh.corner(u, 1), mesh.corner(u, 2)];
                let shared: Vec<[f64; 3]> = (0..3).map(|q| mesh.corner(g, q)).filter(|p| cu.contains(p)).collect();
                if shared.len() == 2 && shared.iter().all(|p| (p[k] - c).abs() < 1e-9) {
                    edges.push((shared[0][1 - k] + shared[1][1 - k], (g as u32, u as u32)));
                }
            }
        }
        edges.sort_by(|a, b| a.0.total_cmp(&b.0));
        edges.into_iter().map(|(_, e)| e).collect()
    }

    /// The waved top's border along coordinate `k` at `c`, in order along it, each edge as its facet of `top` and the one
    /// beside it.
    fn border_line(mesh: &Mesh, top: &[usize], k: usize, c: f64) -> Vec<(u32, u32)> {
        let mut edges: Vec<(f64, (u32, u32))> = Vec::new();
        for &g in top {
            for u in mesh.adjacency[g].iter().map(|e| e.neighbor).filter(|u| !top.contains(u)) {
                let cu = [0, 1, 2].map(|q| mesh.corner(u, q));
                let shared: Vec<[f64; 3]> = (0..3).map(|q| mesh.corner(g, q)).filter(|p| cu.contains(p)).collect();
                if shared.len() == 2 && shared.iter().all(|p| (p[k] - c).abs() < 1e-9) {
                    edges.push((shared[0][1 - k] + shared[1][1 - k], (g as u32, u as u32)));
                }
            }
        }
        edges.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert!(!edges.is_empty(), "no border at {c}");
        edges.into_iter().map(|e| e.1).collect()
    }

    /// A curve along `edges`, its first edge its base edge.
    fn curve(way: patch::Way, edges: Vec<(u32, u32)>) -> Curve {
        Curve { way, jump: false, bases: vec![(edges[0].0, edges[0].1, false)], edges, fit: None }
    }

    /// The curves as the page writes them (see the module's `edit_patch_guides`).
    fn words_of(curves: &[Curve]) -> Vec<u32> {
        let mut w = vec![curves.len() as u32];
        curves.iter().for_each(|c| c.words(&mut w).expect("few"));
        w
    }

    /// The waved top made a patch, and a U curve and a V curve across it (grid lines of one y and of one x).
    fn guided_top() -> (Mesh, Editor, usize, Vec<Curve>) {
        let (mesh, ed, r) = waved_painted(16);
        let top = tops(&mesh);
        let curves = vec![curve(patch::Way::U, top_line(&mesh, &top, 1, 5.0)), curve(patch::Way::V, top_line(&mesh, &top, 0, 2.5))];
        assert!(curves.iter().all(|c| c.edges.len() == 16), "{:?}", curves.iter().map(|c| c.edges.len()).collect::<Vec<_>>());
        (mesh, ed, r, curves)
    }

    /// A patch's curves set: one step, the patch fitted again to follow them (each used); the info lists them; undone
    /// and done again exactly; none given again, the patch as it was.
    #[test]
    fn guides_are_set_and_undone_exactly() {
        let (mesh, mut ed, r, curves) = guided_top();
        assert_eq!(curves[0].points(&mesh).len(), 17);
        let before = snapshot(&ed);
        let steps = ed.undo.len();
        let plain = patch_of(&ed, r).expect("a patch").clone();
        let done = patch_guides(&mesh, &mut ed, r as f64, &words_of(&curves)).expect("set");
        println!("{}", done.said);
        let v = ed.regions[r].clone().expect("alive");
        assert_eq!(v.guides, curves);
        assert_eq!(v.uses, vec![patch::Use::Used, patch::Use::Used], "{}", done.said);
        assert!(v.patch.as_deref().is_some_and(|n| *n != plain) && v.worst <= v.tol && ed.undo.len() == steps + 1);
        assert!(
            done.extra.contains("\"guides\":[{\"way\":\"u\",\"jump\":false,\"bases\":[[") && done.extra.contains("\"use\":\"used\""),
            "{}",
            done.extra
        );
        let (_, info, dist) = answer(&mesh, &ed, &done, false);
        assert!(info.contains("\"edges\":16,\"use\":\"used\"") && dist.len() == 28 * ed.counts[r], "{info}");
        undoes(&mut ed, &before);
        patch_guides(&mesh, &mut ed, r as f64, &words_of(&curves)).expect("set");
        patch_guides(&mesh, &mut ed, r as f64, &words_of(&[])).expect("none");
        assert!(ed.regions[r].as_ref().is_some_and(|v| v.guides.is_empty() && v.uses.is_empty()) && patch_of(&ed, r) == Some(&plain));
    }

    /// A curve marked a curvature break (way word plus 2): read back marked, the info saying so, and the patch's knots
    /// along the parameter it holds doubled at its level; a way word past 3 refused.
    #[test]
    fn a_curve_marked_a_break_is_a_double_knot() {
        let (mesh, mut ed, r, mut curves) = guided_top();
        curves[1].jump = true;
        let words = words_of(&curves);
        assert_eq!(curves_read(&words).expect("read"), curves);
        let done = patch_guides(&mesh, &mut ed, r as f64, &words).expect("set");
        let v = ed.regions[r].clone().expect("alive");
        assert_eq!(v.uses, vec![patch::Use::Used, patch::Use::Used], "{}", done.said);
        assert!(done.extra.contains("\"way\":\"v\",\"jump\":true,") && done.extra.contains("\"way\":\"u\",\"jump\":false,"), "{}", done.extra);
        // a V curve holds u: the u knots
        let n = v.patch.as_deref().expect("a patch");
        let ku = &n.knots()[0];
        assert!(ku.windows(2).enumerate().any(|(i, w)| w[0] == w[1] && i > n.degree()[0] && i + 1 < n.count()[0]), "no inner double knot in {ku:?}");
        let mut bad = words.clone();
        bad[1] = 8;
        assert!(curves_read(&bad).is_err());
    }

    /// The line of one y (`c`, between two grid lines of the waved top's facets `top`) as the page gives a fitted curve.
    fn over_line(mesh: &Mesh, top: &[usize], c: f64) -> Curve {
        let mut met: Vec<(f64, Crossed)> = Vec::new();
        for &t in top {
            for side in 0..3 {
                let (p, q) = (mesh.corner(t, side), mesh.corner(t, (side + 1) % 3));
                let share = (c - p[1]) / (q[1] - p[1]);
                if (0.0..=1.0).contains(&share) {
                    let at = [0, 1, 2].map(|k| p[k] + share * (q[k] - p[k]));
                    met.push((at[0], Crossed { facet: t as u32, side: side as u32, share: share as f32, place: at.map(|x| x as f32) }));
                }
            }
        }
        met.sort_by(|a, b| a.0.total_cmp(&b.0));
        met.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-9);
        let on: Vec<Crossed> = met.into_iter().map(|m| m.1).collect();
        let points = vec![(on[0].facet, 0), (on[on.len() - 1].facet, 1)];
        Curve { way: patch::Way::U, jump: false, bases: Vec::new(), edges: Vec::new(), fit: Some(Fitted { tol: 0.25, points, on }) }
    }

    /// A curve fitted over the facets beside one along edges: read as written, both followed, the info listing its
    /// vertices and tolerance; undone exactly. One off the mesh whole is
    /// not followed, the patch fitted all the same; words that are no curve are refused, wherever they are cut.
    #[test]
    fn a_fitted_curve_is_followed() {
        let (mesh, mut ed, r, mut curves) = guided_top();
        curves[0] = over_line(&mesh, &tops(&mesh), 5.2);
        let words = words_of(&curves);
        assert_eq!(curves_read(&words).expect("read"), curves);
        for n in 0..words.len() {
            assert!(curves_read(&words[..n]).is_err(), "cut at {n}");
        }
        for (at, bad) in [(1, 8), (2, 1), (3, u32::MAX), (4, 0), (6, 3), (11, 2.0f32.to_bits()), (12, f32::NAN.to_bits())] {
            let mut w = words.clone();
            w[at] = bad;
            assert!(curves_read(&w).is_err(), "word {at}");
        }
        let before = snapshot(&ed);
        let done = patch_guides(&mesh, &mut ed, r as f64, &words).expect("set");
        let v = ed.regions[r].clone().expect("alive");
        assert_eq!(v.uses, vec![patch::Use::Used, patch::Use::Used], "{}", done.said);
        assert!(v.guides == curves && v.worst <= v.tol, "{}", done.said);
        assert!(done.extra.contains("\"points\":[[") && done.extra.contains("]],\"tol\":0.25,\"bases\":[],"), "{}", done.extra);
        undoes(&mut ed, &before);
        let Some(fit) = &mut curves[0].fit else { panic!("a fitted curve") };
        fit.on.iter_mut().for_each(|x| x.facet = mesh.count as u32);
        let done = patch_guides(&mesh, &mut ed, r as f64, &words_of(&curves)).expect("set");
        assert_eq!(ed.regions[r].as_ref().expect("alive").uses, vec![patch::Use::Outside, patch::Use::Used], "{}", done.said);
    }

    /// A buffer the module cannot read, curves on a region that is no patch, and a patch no surface holds at its
    /// tolerance: each changes nothing.
    #[test]
    fn guides_refused_change_nothing() {
        let (mesh, mut ed, r, curves) = guided_top();
        let before = snapshot(&ed);
        let mut words = words_of(&curves);
        words.push(7);
        assert!(patch_guides(&mesh, &mut ed, r as f64, &words).is_err());
        assert!(patch_guides(&mesh, &mut ed, r as f64, &words[..5]).is_err());
        assert!(patch_guides(&mesh, &mut ed, r as f64, &[1, 4, 1, 0, 0, 0, 0]).is_err());
        let plane = (0..ed.regions.len()).find(|&p| kind_of(&ed, p).is_some()).expect("a plane");
        let done = patch_guides(&mesh, &mut ed, plane as f64, &words_of(&curves)).expect("said");
        assert!(done.said.contains("is no patch"), "{}", done.said);
        assert!(snapshot(&ed) == before);
        // a tolerance no surface holds: the nearest fit with the curves, a draft past it, one step
        let mut tight = ed.regions[r].clone().expect("alive");
        tight.tol = 1e-9;
        ed.regions[r] = Some(tight);
        let before = snapshot(&ed);
        let steps = ed.undo.len();
        let done = patch_guides(&mesh, &mut ed, r as f64, &words_of(&curves)).expect("said");
        let v = ed.regions[r].clone().expect("alive");
        assert!(!done.extra.contains("\"refused\":") && done.said.contains("past its tolerance"), "{}", done.said);
        assert!(v.worst > v.tol && v.guides == curves && v.uses == [patch::Use::Used, patch::Use::Used] && ed.undo.len() == steps + 1);
        undoes(&mut ed, &before);
        // no patch fitted with them (a tolerance that is none): the curves are the region's all the same, none
        // followed yet, its surface the one it had; one step, undone exactly
        let mut none = ed.regions[r].clone().expect("alive");
        none.tol = 0.0;
        ed.regions[r] = Some(none);
        let (before, had) = (snapshot(&ed), patch_of(&ed, r).cloned());
        let done = patch_guides(&mesh, &mut ed, r as f64, &words_of(&curves)).expect("said");
        let v = ed.regions[r].clone().expect("alive");
        assert!(done.extra.contains("\"unfitted\":") && done.said.contains("keeps its surface"), "{}", done.said);
        assert!(v.guides == curves && v.uses.is_empty() && patch_of(&ed, r).cloned() == had && ed.undo.len() == steps + 1);
        undoes(&mut ed, &before);
    }

    /// A patch with curves brushed smaller (a corner of the top erased): fitted again with its curves, which it keeps;
    /// a retype to a plane and back to a patch keeps them too.
    #[test]
    fn a_brushed_patch_keeps_its_guides() {
        let (mesh, mut ed, r, curves) = guided_top();
        patch_guides(&mesh, &mut ed, r as f64, &words_of(&curves)).expect("set");
        let guided = patch_of(&ed, r).expect("a patch").clone();
        let top = tops(&mesh);
        let sum = |t: usize| mesh.centroids[t][0] + mesh.centroids[t][1];
        let corner = *top.iter().min_by(|&&a, &&b| sum(a).total_cmp(&sum(b))).expect("a corner");
        let c = mesh.centroids[corner];
        brush(&mesh, &mut ed, corner as f64, c[0], c[1], c[2], 1.0, -2.0).expect("erased");
        let done = stroke_end(&mesh, &mut ed, 0, 0.0).expect("ended");
        assert!(done.said.contains(&format!("Patch {} fitted again", r + 1)), "{}", done.said);
        let v = ed.regions[r].clone().expect("alive");
        assert!(v.guides == curves && v.uses == vec![patch::Use::Used, patch::Use::Used], "{:?}", v.uses);
        assert!(v.patch.as_deref().is_some_and(|n| *n != guided) && ed.owner[corner] == NONE);
        retype(&mesh, &mut ed, r as f64, 1, -1.0, 0.0).expect("retyped");
        retype(&mesh, &mut ed, r as f64, PATCH, -1.0, 0.0).expect("retyped");
        let v = ed.regions[r].clone().expect("alive");
        assert!(v.guides == curves && v.uses.len() == 2 && v.patch.is_some(), "{:?}", v.uses);
    }

    /// Applied: the patch's group keeps the curves (lib.rs's `patch_guides`), and the region opened from it has them
    /// again; `edit_patch_drawn`'s buffers and numbers are those `patch(group)` gives of the group applied.
    #[test]
    fn guides_survive_an_edit_applied_and_the_drawing_is_the_groups() {
        let (mesh, mut ed, r, curves) = guided_top();
        patch_guides(&mesh, &mut ed, r as f64, &words_of(&curves)).expect("set");
        let facets = ed.facets_of(r);
        let mine = patch_drawn(&mesh, &ed, r as f64).expect("drawn");
        assert!(patch_drawn(&mesh, &ed, 1e6).is_err());
        let out = applied(mesh, &ed, Basis::default()).expect("applied");
        let kept = guides_kept(&ed, Some(&out.kept));
        let g = out.kept.painted.groups.iter().find(|g| g.patch.is_some()).expect("the patch's group");
        assert_eq!(kept, vec![(g.id, (curves.clone(), vec![patch::Use::Used, patch::Use::Used], false))]);
        let theirs = super::super::patches::drawn(&out.kept.mesh, &out.kept.painted.groups, g.id as f64).expect("drawn");
        assert_eq!((&mine.control, &mine.grid, &mine.lines), (&theirs.control, &theirs.grid, &theirs.lines));
        assert_eq!(mine.info.replacen(&format!("\"region\":{r}"), "", 1), theirs.info.replacen(&format!("\"group\":{}", g.id), "", 1));
        let mut again = from_painting(&out.kept);
        guides_given(&mut again, &kept);
        let back = again.owner[facets[0]];
        assert_eq!(again.regions[back].as_ref().map(|v| (&v.guides, v.uses.len())), Some((&curves, 2)));
    }

    /// The waved top's border as curves: each side between corners, in order round it, its edges between a facet of the
    /// top and one of the side beside it.
    fn top_walls(mesh: &Mesh, top: &[usize]) -> Vec<Vec<(u32, u32)>> {
        let among: std::collections::HashSet<usize> = top.iter().copied().collect();
        let mut walls: Vec<Vec<(f64, (u32, u32))>> = vec![Vec::new(); 4];
        let span = |k: usize| {
            let x = top.iter().flat_map(|&t| (0..3).map(move |q| (t, q))).map(|(t, q)| mesh.corner(t, q)[k]);
            x.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| (a.min(x), b.max(x)))
        };
        let spans = [span(0), span(1)];
        for &g in top {
            for e in mesh.adjacency[g].iter().filter(|e| !among.contains(&e.neighbor)) {
                let cu = [0, 1, 2].map(|q| mesh.corner(e.neighbor, q));
                let on: Vec<V3> = (0..3).map(|q| mesh.corner(g, q)).filter(|p| cu.contains(p)).collect();
                // the side: along x at the least y, along y at the most x, and those across from them
                for (w, (k, c)) in [(1, spans[1].0), (0, spans[0].1), (1, spans[1].1), (0, spans[0].0)].into_iter().enumerate() {
                    if on.len() == 2 && on.iter().all(|p| (p[k] - c).abs() < 1e-9) {
                        walls[w].push((on[0][1 - k] + on[1][1 - k], (g as u32, e.neighbor as u32)));
                    }
                }
            }
        }
        for w in &mut walls {
            w.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        walls.into_iter().map(|w| w.into_iter().map(|(_, e)| e).collect()).collect()
    }

    /// Walls as curves and the switch: four walls set (each followed), the automatic layout let go and taken back, each
    /// one step undone and done again exactly; both kept through a tolerance, a brush's refit, a retype and back, an
    /// edit applied and the regions opened from it; refused or the same already, nothing changed.
    #[test]
    fn walls_and_the_switch_are_kept() {
        let (mesh, mut ed, r) = waved_painted(16);
        let top = tops(&mesh);
        let sides = top_walls(&mesh, &top);
        assert!(sides.iter().all(|s| s.len() == 16), "{:?}", sides.iter().map(Vec::len).collect::<Vec<_>>());
        let ways = [patch::Way::U, patch::Way::V];
        let curves: Vec<Curve> = sides.iter().enumerate().map(|(k, e)| curve(ways[k % 2], e.clone())).collect();
        let used = vec![patch::Use::Used; 4];
        let state = |ed: &Editor| ed.regions[r].as_ref().map(|v| (v.guides.clone(), v.uses.clone(), v.by_hand));
        let plain = patch_of(&ed, r).cloned();
        // the switch with no curve: the plain circle's fit, another patch than the automatic one
        let before = snapshot(&ed);
        let done = patch_auto(&mesh, &mut ed, r as f64, false).expect("by hand");
        assert!(patch_of(&ed, r).cloned() != plain && state(&ed) == Some((Vec::new(), Vec::new(), true)), "{}", done.said);
        let (_, info, _) = answer(&mesh, &ed, &done, false);
        assert!(info.contains("\"auto\":false,\"guides\":[]"), "{info}");
        undoes(&mut ed, &before);
        // the walls, then the switch: all the domain's sides laid, the map finds nothing more, the patch is the same
        let steps = ed.undo.len();
        let done = patch_guides(&mesh, &mut ed, r as f64, &words_of(&curves)).expect("set");
        assert_eq!(state(&ed), Some((curves.clone(), used.clone(), false)), "{}", done.said);
        let walled = patch_of(&ed, r).cloned();
        let before = snapshot(&ed);
        let done = patch_auto(&mesh, &mut ed, r as f64, false).expect("by hand");
        assert!(patch_of(&ed, r).cloned() == walled && ed.undo.len() == steps + 2, "{}", done.said);
        undoes(&mut ed, &before);
        undo_redo(&mut ed, false).expect("done again");
        assert_eq!(state(&ed), Some((curves.clone(), used.clone(), true)));
        let now = snapshot(&ed);
        assert!(patch_auto(&mesh, &mut ed, r as f64, false).expect("said").said.contains("already") && snapshot(&ed) == now);
        assert!(patch_auto(&mesh, &mut ed, 1e6, true).is_err());
        // through a tolerance, an erased corner, a plane and back
        patch_tol(&mesh, &mut ed, r as f64, 4.0 * mesh.exact()).expect("changed");
        assert_eq!(state(&ed), Some((curves.clone(), used.clone(), true)));
        let sum = |t: usize| mesh.centroids[t][0] + mesh.centroids[t][1];
        let corner = *top.iter().min_by(|&&a, &&b| sum(a).total_cmp(&sum(b))).expect("a corner");
        let c = mesh.centroids[corner];
        brush(&mesh, &mut ed, corner as f64, c[0], c[1], c[2], 1.0, -2.0).expect("erased");
        stroke_end(&mesh, &mut ed, 0, 0.0).expect("ended");
        let v = ed.regions[r].clone().expect("alive");
        assert!(ed.owner[corner] == NONE && v.guides == curves && v.by_hand && v.uses.contains(&patch::Use::Used), "{:?}", v.uses);
        undo_redo(&mut ed, true).expect("undone");
        retype(&mesh, &mut ed, r as f64, 1, -1.0, 0.0).expect("a plane");
        assert!(patch_auto(&mesh, &mut ed, r as f64, true).expect("said").said.contains("is no patch"));
        retype(&mesh, &mut ed, r as f64, PATCH, -1.0, 0.0).expect("a patch again");
        assert_eq!(state(&ed), Some((curves.clone(), used.clone(), true)));
        // a tolerance that is none: the switch refused, nothing changed
        let mut tight = ed.regions[r].clone().expect("alive");
        tight.tol = 0.0;
        let was = ed.regions[r].replace(tight);
        let now = snapshot(&ed);
        let done = patch_auto(&mesh, &mut ed, r as f64, true).expect("said");
        assert!(done.extra.contains("\"refused\":") && snapshot(&ed) == now, "{}", done.said);
        ed.regions[r] = was;
        // applied, and opened again
        let facets = ed.facets_of(r);
        let out = applied(mesh, &ed, Basis::default()).expect("applied");
        let mut again = from_painting(&out.kept);
        guides_given(&mut again, &guides_kept(&ed, Some(&out.kept)));
        let back = again.owner[facets[0]];
        assert_eq!(again.regions[back].as_ref().map(|v| (v.guides.clone(), v.uses.clone(), v.by_hand)), Some((curves, used, true)));
    }

    /// Walls that cannot be: each kept with its reason, the patch fitted without it; edges past the mesh or on an open
    /// side read without a panic.
    #[test]
    fn walls_refused_say_why() {
        let (mesh, mut ed, r) = waved_painted(16);
        let sides = top_walls(&mesh, &tops(&mesh));
        let plain = patch_of(&ed, r).cloned();
        let set = |ed: &mut Editor, curves: &[Curve]| {
            patch_guides(&mesh, ed, r as f64, &words_of(curves)).expect("set");
            ed.regions[r].as_ref().map(|v| v.uses.clone()).unwrap_or_default()
        };
        let broken = Curve { jump: true, ..curve(patch::Way::U, sides[0].clone()) };
        assert_eq!(set(&mut ed, &[broken]), vec![patch::Use::Edge]);
        let two = [curve(patch::Way::U, sides[0].clone()), curve(patch::Way::U, sides[1].clone())];
        assert_eq!(set(&mut ed, &two), vec![patch::Use::Used, patch::Use::SameWay]);
        let lost = curve(patch::Way::U, vec![(u32::MAX, u32::MAX), (7, u32::MAX - 3), (u32::MAX - 1, 3)]);
        assert_eq!(set(&mut ed, &[lost]), vec![patch::Use::Outside]);
        // the fit without guides, not the one the patch found for itself when it was made
        let bare = patch::fit(&mesh, &ed.facets_of(r), mesh.exact(), &Watch::none()).ok().map(|p| p.surface);
        assert_eq!(patch_of(&ed, r).cloned(), bare);
        assert!(plain.is_some());
        // an edge where the mesh ends: the facet's own side
        for k in 0..3 {
            assert_eq!(
                curve(patch::Way::U, vec![(5, OPEN + k)]).points(&mesh),
                vec![mesh.corner(5, k as usize), mesh.corner(5, (k as usize + 1) % 3)]
            );
        }
    }

    /// A patch's own tolerance: asked for when it is made, changed after (one step, undone exactly; refused, or the
    /// same, nothing changed; zero, less or not a number: the mesh's), kept through its curves set, a brush's refit,
    /// a retype back to a patch, an edit applied (its group's tolerance, the deviation's verdict by it) and the regions
    /// opened from that painting.
    #[test]
    fn a_patch_keeps_its_own_tolerance() {
        let (mesh, mut ed, r, curves) = guided_top();
        let exact = mesh.exact();
        let tol_of = |ed: &Editor, r: usize| ed.regions[r].as_ref().map(|v| v.tol);
        assert_eq!(tol_of(&ed, r), Some(exact));
        let plain = patch_of(&ed, r).expect("a patch").clone();
        // changed: one step, fitted again at it, undone and done again exactly
        let before = snapshot(&ed);
        let steps = ed.undo.len();
        let done = patch_tol(&mesh, &mut ed, r as f64, 4.0 * exact).expect("changed");
        println!("{}", done.said);
        let v = ed.regions[r].clone().expect("alive");
        assert!(v.tol == 4.0 * exact && v.worst <= v.tol && ed.undo.len() == steps + 1, "{}", done.said);
        assert!(v.patch.as_deref().is_some_and(|n| n.count()[0] * n.count()[1] <= plain.count()[0] * plain.count()[1]));
        assert!(done.extra.contains(&format!("\"tol\":{}", num(4.0 * exact))), "{}", done.extra);
        undoes(&mut ed, &before);
        undo_redo(&mut ed, false).expect("done again");
        // the same again: nothing changed
        let now = snapshot(&ed);
        let done = patch_tol(&mesh, &mut ed, r as f64, 4.0 * exact).expect("said");
        assert!(snapshot(&ed) == now && ed.undo.len() == steps + 1 && done.said.contains("already"), "{}", done.said);
        // one no surface holds: the nearest fit at it, a draft past it, one step
        let done = patch_tol(&mesh, &mut ed, r as f64, 1e-9).expect("a draft");
        let v = ed.regions[r].clone().expect("alive");
        assert!(v.tol == 1e-9 && v.worst > v.tol && ed.undo.len() == steps + 2 && done.said.contains("past its tolerance"), "{}", done.said);
        assert!(!done.extra.contains("\"refused\":"));
        undoes(&mut ed, &now);
        // its curves set and a corner brushed away: fitted again at its own
        patch_guides(&mesh, &mut ed, r as f64, &words_of(&curves)).expect("set");
        assert_eq!(tol_of(&ed, r), Some(4.0 * exact));
        let top = tops(&mesh);
        let sum = |t: usize| mesh.centroids[t][0] + mesh.centroids[t][1];
        let corner = *top.iter().min_by(|&&a, &&b| sum(a).total_cmp(&sum(b))).expect("a corner");
        let c = mesh.centroids[corner];
        brush(&mesh, &mut ed, corner as f64, c[0], c[1], c[2], 1.0, -2.0).expect("erased");
        stroke_end(&mesh, &mut ed, 0, 0.0).expect("ended");
        let v = ed.regions[r].clone().expect("alive");
        assert!(v.tol == 4.0 * exact && v.worst <= v.tol && v.guides == curves);
        retype(&mesh, &mut ed, r as f64, 1, -1.0, 0.0).expect("a plane");
        retype(&mesh, &mut ed, r as f64, PATCH, -1.0, 0.0).expect("a patch again");
        assert_eq!(tol_of(&ed, r), Some(4.0 * exact));
        // zero, less or not a number: the mesh's
        for asked in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(asked_tol(&mesh, asked), exact);
        }
        patch_tol(&mesh, &mut ed, r as f64, f64::NAN).expect("back");
        assert_eq!(tol_of(&ed, r), Some(exact));
        undo_redo(&mut ed, true).expect("undone");
        assert_eq!(tol_of(&ed, r), Some(4.0 * exact));
        // applied: its group's tolerance, and the region opened from the painting has it again
        let facets = ed.facets_of(r);
        let out = applied(mesh, &ed, Basis::default()).expect("applied");
        let g = out.kept.painted.groups.iter().find(|g| g.patch.is_some()).expect("the patch's group");
        assert_eq!(g.tol, Some(4.0 * exact));
        let again = opened_on(&out.kept);
        assert_eq!(tol_of(&again, again.owner[facets[0]]), Some(4.0 * exact));
        // asked for when made, and when brushed as a new patch
        let (mesh, mut ed) = waved_open(16);
        let top = tops(&mesh);
        let done = make_patch(&mesh, &mut ed, top[0] as f64, &[], 3.0 * mesh.exact(), false).expect("a patch");
        let r = ed.owner[top[0]];
        assert!(tol_of(&ed, r) == Some(3.0 * mesh.exact()) && done.extra.contains("\"tol\":"), "{}", done.extra);
        undo_redo(&mut ed, true).expect("undone");
        let c = mesh.centroids[top[0]];
        brush(&mesh, &mut ed, top[0] as f64, c[0], c[1], c[2], 2.0, -1.0).expect("brushed");
        stroke_end(&mesh, &mut ed, PATCH, 3.0 * mesh.exact()).expect("ended");
        assert_eq!(tol_of(&ed, ed.owner[top[0]]), Some(3.0 * mesh.exact()));
    }

    /// A patch's net stepped finer and coarser: each a step with a net of more (fewer) control points, its tolerance
    /// what the net holds (the mesh's again on the way back), undone exactly; the coarsest net is said, nothing changed.
    #[test]
    fn a_patch_steps_finer_and_coarser() {
        let (mesh, mut ed, r, _) = guided_top();
        let exact = mesh.exact();
        let size = |ed: &Editor| patch_of(ed, r).map(|n| n.count()[0] * n.count()[1]).expect("a patch");
        let state = |ed: &Editor| ed.regions[r].as_ref().map(|v| (v.tol, v.worst)).expect("alive");
        let (first, before, steps) = (size(&ed), snapshot(&ed), ed.undo.len());
        let done = patch_step(&mesh, &mut ed, r as f64, true).expect("finer");
        println!("{}", done.said);
        let (tol, worst) = state(&ed);
        assert!(size(&ed) > first && tol < exact && worst <= tol && ed.undo.len() == steps + 1, "{}", done.said);
        assert!(done.extra.contains(&format!("\"tol\":{}", num(tol))), "{}", done.extra);
        undoes(&mut ed, &before);
        undo_redo(&mut ed, false).expect("done again");
        // coarser and coarser: each a smaller net holding its vertices within its tolerance, the first net met again
        // on the way, until none is found and nothing changes
        let (mut last, mut met) = (size(&ed), false);
        for _ in 0..40 {
            let now = snapshot(&ed);
            let done = patch_step(&mesh, &mut ed, r as f64, false).expect("said");
            println!("{}", done.said);
            if done.extra.contains("\"refused\":") {
                assert!(snapshot(&ed) == now, "{}", done.said);
                last = 0;
                break;
            }
            let (tol, worst) = state(&ed);
            assert!(size(&ed) < last && worst <= tol, "{}", done.said);
            met |= size(&ed) == first;
            last = size(&ed);
        }
        assert!(last == 0 && met, "no coarsest net said, or the first net not met again");
        // no patch: said, nothing changed
        retype(&mesh, &mut ed, r as f64, 1, -1.0, 0.0).expect("a plane");
        let now = snapshot(&ed);
        patch_step(&mesh, &mut ed, r as f64, true).expect("said");
        assert!(snapshot(&ed) == now);
    }

    /// A patch beside unpainted facets of the waved top, which the solid gives up (their planes meet it away from
    /// the mesh): the solid's info says which group the face demoted was, and that it was a patch.
    #[test]
    fn a_patch_given_up_is_named_in_the_solid() {
        // a tolerance below the facets' sag off the wave
        let (mesh, mut ed) = waved_at(24, Some(2e-4));
        let top = tops(&mesh);
        for t in 0..mesh.count {
            if ed.owner[t] == NONE && !top.contains(&t) {
                bucket(&mesh, &mut ed, t as f64, &[]).expect("filled");
            }
        }
        let (pairs, _) = super::super::cut_of(&mesh, &top);
        make_patch(&mesh, &mut ed, top[0] as f64, &pairs, 0.0, false).expect("half the top");
        let r = ed.owner[top[0]];
        assert!(patch_of(&ed, r).is_some());
        let out = applied(mesh, &ed, Basis::default()).expect("applied");
        let g = out.kept.painted.groups.iter().find(|g| g.patch.is_some()).expect("the patch's group").id;
        let built = super::super::solid_of(Some(&out.kept), b"half", None).unwrap_or_else(|e| panic!("no solid: {}", e.why));
        println!("{}", built.info);
        assert!(built.info.contains(&format!("\"demotions\":[{{\"group\":{g},\"kind\":\"patch\",\"facets\":")), "{}", built.info);
        assert!(built.info.contains("\"patchFaces\":0,"), "{}", built.info);
        assert_eq!(ed.regions[r].as_ref().map(|v| v.tol), Some(2e-4));
    }

    /// Several regions at once: the two largest planes and the largest cylinder merged are one region holding all their
    /// facets, the others gone; removed together, all their facets unpainted; fitted as planes together, the planes
    /// planes still. Each one step to undo. A region gone in the list is an error and changes nothing.
    #[test]
    fn several_regions_are_merged_removed_and_retyped_in_one_step() {
        let out = sample();
        let k = &out.kept;
        let mut ed = opened_on(k);
        let cyl = largest(&ed, Kind::Cylinder);
        let plane = largest(&ed, Kind::Plane);
        let other = (0..ed.regions.len())
            .filter(|&r| r != plane && kind_of(&ed, r) == Some(Kind::Plane))
            .max_by_key(|&r| ed.counts[r])
            .expect("a second plane");
        let list = [plane as u32, cyl as u32, other as u32, cyl as u32];
        let all = ed.counts[plane] + ed.counts[cyl] + ed.counts[other];
        let (alive, unpainted) = (ed.alive(), ed.unpainted);
        let before = snapshot(&ed);

        let seed = ed.facets_of(cyl)[0];
        let done = merge(&k.mesh, &mut ed, &list, seed as f64).expect("merged");
        assert!(done.said.starts_with("3 regions (") && done.said.contains(&format!("{all} facets")), "{}", done.said);
        assert_eq!((ed.counts[cyl], ed.counts[plane], ed.counts[other]), (all, 0, 0));
        assert!(ed.regions[plane].is_none() && ed.regions[other].is_none());
        let v = ed.regions[cyl].as_ref().expect("the merged region");
        assert!(v.surface.is_some() && v.group.is_none() && v.worst.is_finite());
        assert_eq!((ed.alive(), ed.unpainted, ed.undo.len()), (alive - 2, unpainted, 1));
        undoes(&mut ed, &before);

        // one region is no merge; a region gone is an error
        let done = merge(&k.mesh, &mut ed, &[cyl as u32, cyl as u32], -1.0).expect("said");
        assert!(done.said.ends_with("nothing changed") && snapshot(&ed) == before, "{}", done.said);
        assert!(merge(&k.mesh, &mut ed, &[cyl as u32, u32::MAX], -1.0).is_err() && snapshot(&ed) == before);

        let done = remove_listed(&mut ed, &list).expect("removed");
        assert!(done.said.starts_with("3 regions removed"), "{}", done.said);
        assert_eq!((ed.alive(), ed.unpainted), (alive - 3, unpainted + all));
        assert!(list.iter().all(|&r| ed.regions[r as usize].is_none() && ed.counts[r as usize] == 0));
        assert!(remove_listed(&mut ed, &list).is_err(), "they are gone");
        undoes(&mut ed, &before);

        // as planes: the planes stay planes, the cylinder is one or is refused and kept; one step either way
        let done = retype_listed(&k.mesh, &mut ed, &list, 1, 0.0).expect("retyped");
        assert!(done.said.contains("regions fitted as plane"), "{}", done.said);
        assert_eq!((kind_of(&ed, plane), kind_of(&ed, other)), (Some(Kind::Plane), Some(Kind::Plane)));
        assert!(matches!(kind_of(&ed, cyl), Some(Kind::Plane | Kind::Cylinder)));
        assert_eq!((ed.alive(), ed.unpainted), (alive, unpainted));
        if kind_of(&ed, cyl) == Some(Kind::Plane) {
            assert_eq!(ed.undo.len(), 1);
            undoes(&mut ed, &before);
        }
        // one listed is said as edit_retype says it
        let done = retype_listed(&k.mesh, &mut ed, &[plane as u32], 1, 0.0).expect("retyped");
        assert!(done.said.contains(" now Plane "), "{}", done.said);
    }
}
