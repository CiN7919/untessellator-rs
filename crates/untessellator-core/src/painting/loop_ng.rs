//! THE NG LOOP: the regions of the NG flow (pipeline::Flow::Ng; rfc/0001-explorer-ng.md). The facets are grouped
//! by likeness first (likeness_ng.rs), and taken from the best group down, each group's in the classic flow's seeding order, the
//! most curved first; each no region has yet is explored from by the NG walk ([`ExplorerNg`]),
//! and what the walk wins is a region as it stands: no planes found first, no passes, nothing merged, claimed or fitted
//! again after. The regions may overlap if asked ([`ExplorerNg::overlap`]): a walk is still seeded only where nothing is painted,
//! but takes what its surface holds, painted or not. Once a walk's region is added, facets on its border
//! go to the region beside them whose surface curves more, where it is clearly theirs (claim_ng.rs; not where the regions
//! may overlap: there a walk takes them itself). Before that, a region that fits its surface many times
//! closer than one beside it takes back the facets of its own that one has, and what is left of it is walked again (retake_ng.rs). No walk steps across an edge the caller shut
//! ([`ExplorerNg::barriers`], barrier_ng.rs). Last, a region another holds every facet of is dropped (cover_ng.rs). The painting gives a facet of several to one of them (painting::painted).
//!
//! The loop may start from facets painted already ([`surfaces_ng_over`]): no seed is taken on them, and no region it
//! makes holds one.

use super::claim_ng::claims;
use super::cover_ng::uncovered;
use super::likeness_ng::best_first;
use super::retake_ng::retake;
use super::*;

/// What `owner` says of a facet painted before the loop began (surfaces_ng_over): above every region's
/// number the loop gives (fewer than the facets), and not usize::MAX, which the walks read as open.
const HELD: usize = usize::MAX - 1;

/// The tolerance region `v` holds its facets within, as the classic flow's regions': a little past its farthest corner. The
/// measurement counts a facet farther off than this as off its surface, however wide the walk's own limit was.
pub fn region_tol(v: &Region, mesh: &Mesh, watch: &Watch) -> f64 {
    tol_of(worst_distance(&v.support, mesh, &v.surface, f64::INFINITY, watch), mesh)
}

/// The tolerance of a region whose farthest corner lies `worst` off its surface (region_tol).
pub(super) fn tol_of(worst: f64, mesh: &Mesh) -> f64 {
    clamped(WIDEN_MARGIN * worst, mesh.exact(), SHORT_REACH * mesh.exact())
}

/// The regions of `mesh` as `explorer` walks them, the largest first, every facet but the degenerate ones in one (at least,
/// where they may overlap). Each one's tolerance is a little past its farthest corner (WIDEN_MARGIN), at least the mesh's and at most SHORT_REACH x it.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota.
pub fn surfaces_ng(mesh: &Mesh, face_tol: FaceTol, explorer: ExplorerNg, watch: &Watch) -> Result<Vec<Region>, Error> {
    regions_ng(mesh, face_tol, explorer, None, watch)
}

/// The regions of the facets `held` leaves (one number a facet; facet t is painted already where `held[t]` is not
/// usize::MAX), as [`surfaces_ng`] walks them, the largest first: no seed is taken on a facet held, and none is in a
/// region. A facet held stops every walk as another region's does; where the walks overlap ([`ExplorerNg::overlap`])
/// one may cross it to read its surface, but takes it into no region. The seeds' order and the likeness are read on
/// the whole mesh, as they are with nothing held; the progress counts the seeds not held.
///
/// # Errors
/// Error::Refused when `held` is not one number a facet; Error::Cancelled once `watch` says so; Error::OverQuota past
/// its memory quota.
pub fn surfaces_ng_over(mesh: &Mesh, face_tol: FaceTol, explorer: ExplorerNg, held: &[usize], watch: &Watch) -> Result<Vec<Region>, Error> {
    if held.len() != mesh.count {
        return Err(Error::Refused(format!("{} facets held of a mesh of {}: one a facet is needed", held.len(), mesh.count)));
    }
    regions_ng(mesh, face_tol, explorer, Some(held), watch)
}

/// The facets `held` leaves (as [`surfaces_ng_over`] takes them) painted as a painting paints them: first the planes and
/// cylinders the walls' profiles tell ([`standing`]), those with no facet held, then the loop's regions of the rest. The
/// largest first.
///
/// # Errors
/// As [`surfaces_ng_over`].
pub fn regions_over(mesh: &Mesh, face_tol: FaceTol, explorer: ExplorerNg, mut held: Vec<usize>, watch: &Watch) -> Result<Vec<Region>, Error> {
    if held.len() != mesh.count {
        return Err(Error::Refused(format!("{} facets held of a mesh of {}: one a facet is needed", held.len(), mesh.count)));
    }
    let mut kept = watch.charge("the faces standing in walls");
    let step = watch.begin("4.0", "faces standing in walls");
    let mut faces = standing(mesh, explorer.barriers, watch)?;
    faces.retain(|r| watch.watched(&r.support).all(|&t| held[t] == usize::MAX));
    let facets = watch.watched(&faces).map(|r| r.support.len()).sum::<usize>();
    kept.set((mesh.count + facets) * size_of::<usize>() + faces.len() * size_of::<Region>());
    watch.check()?;
    watch.watched(&faces).flat_map(|r| &r.support).for_each(|&t| held[t] = HELD);
    watch.check()?;
    step.done(|| format!("{} planes and cylinders of {facets} facets", faces.len()));
    let mut regions = surfaces_ng_over(mesh, face_tol, explorer, &held, watch)?;
    if !faces.is_empty() {
        regions.extend(faces);
        regions.sort_by(by_size);
    }
    Ok(regions)
}

/// The loop of [`surfaces_ng`], from the facets painted `before` it (surfaces_ng_over's `held`; none: nothing painted).
fn regions_ng(mesh: &Mesh, face_tol: FaceTol, explorer: ExplorerNg, before: Option<&[usize]>, watch: &Watch) -> Result<Vec<Region>, Error> {
    // the barriers the walks are given are counted with the mesh they are of
    watch.hold(Holder::Mesh, mesh.bytes() + explorer.barriers.map_or(0, Barriers::bytes))?;
    let step = watch.begin("4.1", "the facets grouped by likeness");
    let like = likeness(mesh, watch)?;
    step.done(|| match like.groups.first() {
        Some(g) => format!(
            "{} groups; the best: {} facets, {:.2} alike, its outline's roughness {:.1} degrees a corner",
            like.groups.len(),
            g.facets,
            g.alike,
            g.rough
        ),
        None => "no facets".to_string(),
    });

    let step = watch.begin("4.2", "the seeds, the best group first, in each the most curved facet");
    let order = best_first(&seeds_curved_first(mesh, watch)?, &like, watch)?;
    drop(like);
    step.done(|| format!("{} facets", order.len()));

    let step = watch.begin("4.3", "the loop: a walk from each facet no region has");
    let mut charge = watch.charge("the NG loop: each facet's region");
    charge.set(mesh.count * (std::mem::size_of::<usize>() + 1));
    watch.check()?;
    // the region each facet is painted by first: no seed is taken on it, and the walks stop at it unless they overlap
    let mut owner = vec![usize::MAX; mesh.count];
    // the seeds to walk from: those not painted before
    let mut seeds = order.len();
    if let Some(before) = before {
        for span in watch.spans(mesh.count) {
            for t in span {
                if before.get(t).is_some_and(|&r| r != usize::MAX) {
                    owner[t] = HELD;
                }
            }
        }
        watch.check()?;
        seeds = watch.watched(&order).filter(|&&t| owner.get(t) == Some(&usize::MAX)).count();
        watch.check()?;
    }
    let mut regions: Vec<Region> = Vec::new();
    // the facets painted, and the regions' facets in all: more, where they overlap
    let (mut done, mut held) = (0, 0);
    // the facets that went to a region beside theirs
    let mut claimed = 0;
    // how closely each region fits, as its walk won it, and the facets that went back to one fitting closer
    let (mut fits, mut retaken): (Vec<f64>, usize) = (Vec::new(), 0);
    // the facets opened again once, what a region had left; none where the walks overlap
    let mut opened = vec![false; if explorer.overlap { 0 } else { mesh.count }];
    let mut again = true;
    let mut shown = 0;
    watch.record_coarse(|| Event::FillBegun);
    // over the seeds again while a walk opened any again
    while std::mem::take(&mut again) {
        for &seed in watch.watched(&order) {
            if owner.get(seed) != Some(&usize::MAX) {
                continue;
            }
            // facets opened again are told as painted: it only goes forward
            shown = shown.max(done);
            watch.progress(Stage::Painting, shown, seeds);
            let Explored { surface, facets, .. } = explorer.explore(seed, mesh, &owner, face_tol, mesh.exact(), watch);
            // a walk stopped: its result is none
            watch.check()?;
            let region = regions.len();
            // a facet painted before the loop is in no region, even where the walks overlap
            let mut support: Vec<usize> =
                watch.watched(facets).filter(|&t| owner.get(t).is_some_and(|&o| o != HELD && (explorer.overlap || o == usize::MAX))).collect();
            // a walk holds its seed; were one not to, the seed on its own plane, so the loop ends
            let surface = if support.contains(&seed) {
                surface
            } else {
                support = vec![seed];
                Surface::Plane { origin: mesh.centroids[seed], normal: mesh.normals[seed] }
            };
            support.sort_unstable();
            for &t in watch.watched(&support) {
                if owner[t] == usize::MAX {
                    owner[t] = region;
                    done += 1;
                }
            }
            held += support.len();
            let mut v = Region { surface, support, tol: 0.0, kept: false, cloud: Vec::new() };
            let worst = worst_distance(&v.support, mesh, &v.surface, f64::INFINITY, watch);
            v.tol = tol_of(worst, mesh);
            watch.record_coarse(|| Event::RegionAdded { region, kind: v.surface.kind(), facets: v.support.clone() });
            surfaced(watch, Some(region), &v, mesh);
            // nearer than the mesh's rounding nothing is known
            fits.push(worst.max(mesh.rounding));
            regions.push(v);
            if !explorer.overlap {
                let back = retake(region, &mut regions, &fits, &mut owner, &mut opened, explorer.barriers, mesh, face_tol, watch)?;
                retaken += back.went;
                done -= back.opened;
                again |= back.opened > 0;
                claimed += claims(region, &mut regions, &mut owner, explorer.barriers, mesh, watch)?.len();
            }
            // the ledger: the facets' regions and the regions' facets
            charge.set(
                mesh.count
                    + (mesh.count + held) * std::mem::size_of::<usize>()
                    + regions.len() * (std::mem::size_of::<Region>() + std::mem::size_of::<f64>()),
            );
            watch.check()?;
        }
    }
    watch.check()?;
    watch.progress(Stage::Painting, seeds, seeds);
    let held_before = before.map_or(String::new(), |_| format!(" over the {seeds} facets not painted before"));
    // those the claims left nothing of
    regions.retain(|v| !v.support.is_empty());
    let held_before = format!("{held_before}, {retaken} facets retaken by a region that fits closer, {claimed} claimed by one beside theirs");
    step.done(|| match explorer.barriers {
        Some(b) => {
            format!("{} regions{held_before}; {} barrier edge{} shut to the walks", regions.len(), b.edges(), if b.edges() == 1 { "" } else { "s" })
        }
        None => format!("{} regions{held_before}", regions.len()),
    });
    drop(charge);

    let step = watch.begin("4.4", "the cleanup: a region another holds every facet of dropped");
    let found = regions.len();
    let mut regions = uncovered(regions, mesh.count, watch)?;
    step.done(|| format!("{} of {found} regions dropped, {} left", found - regions.len(), regions.len()));
    regions.sort_by(by_size);
    Ok(regions)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unit cube, each side `n` x `n` squares of two facets each.
    fn cube(n: usize) -> Mesh {
        let s = 1.0 / n as f64;
        let mut p = Vec::new();
        // each side: its corner, its two directions along it (the facets face out)
        let sides: [([f64; 3], [f64; 3], [f64; 3]); 6] = [
            ([0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]),
            ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            ([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            ([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
            ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        ];
        for (o, u, v) in sides {
            let at = |i: usize, j: usize| [0, 1, 2].map(|k| o[k] + s * (i as f64 * u[k] + j as f64 * v[k]));
            for i in 0..n {
                for j in 0..n {
                    for t in [[at(i, j), at(i + 1, j), at(i + 1, j + 1)], [at(i, j), at(i + 1, j + 1), at(i, j + 1)]] {
                        for c in t {
                            p.extend(c);
                        }
                    }
                }
            }
        }
        Mesh::new(p).unwrap()
    }

    /// Each facet's region (usize::MAX: none), the regions' facets apart.
    fn owners(m: &Mesh, regions: &[Region]) -> Vec<usize> {
        let mut owner = vec![usize::MAX; m.count];
        for (r, v) in regions.iter().enumerate() {
            for &t in &v.support {
                assert_eq!(owner[t], usize::MAX, "facet {t} in two regions");
                owner[t] = r;
            }
        }
        owner
    }

    #[test]
    fn nothing_held_is_the_whole_loop() {
        let m = cube(3);
        let shown = |r: &[Region]| r.iter().map(|v| format!("{:?} {:?} {}", v.surface, v.support, v.tol)).collect::<Vec<_>>();
        let whole = surfaces_ng(&m, FaceTol::Chord, ExplorerNg::default(), &Watch::none()).unwrap();
        let over = surfaces_ng_over(&m, FaceTol::Chord, ExplorerNg::default(), &vec![usize::MAX; m.count], &Watch::none()).unwrap();
        assert_eq!(whole.len(), 6);
        assert_eq!(shown(&whole), shown(&over));
    }

    #[test]
    fn the_facets_held_are_in_no_region_and_the_rest_are_painted() {
        let m = cube(3);
        // a whole side held (its 18 facets), and half of the next: what is left of that one is painted on its own plane
        let mut held = vec![usize::MAX; m.count];
        for h in &mut held[..27] {
            *h = 7;
        }
        for overlap in [false, true] {
            let regions = surfaces_ng_over(&m, FaceTol::Chord, ExplorerNg { overlap, ..ExplorerNg::default() }, &held, &Watch::none()).unwrap();
            let owner = owners(&m, &regions);
            for t in 0..m.count {
                assert_eq!(owner[t] == usize::MAX, held[t] != usize::MAX, "facet {t}, overlap {overlap}");
            }
            assert!(regions.iter().all(|v| v.surface.kind() == Kind::Plane), "overlap {overlap}");
            assert_eq!(regions.len(), 5, "overlap {overlap}");
        }
    }

    #[test]
    fn everything_held_paints_nothing_and_a_wrong_length_is_refused() {
        let m = cube(2);
        let all = surfaces_ng_over(&m, FaceTol::Chord, ExplorerNg::default(), &vec![0; m.count], &Watch::none()).unwrap();
        assert!(all.is_empty());
        let short = surfaces_ng_over(&m, FaceTol::Chord, ExplorerNg::default(), &vec![usize::MAX; m.count - 1], &Watch::none());
        assert!(matches!(short, Err(Error::Refused(_))));
    }
}
