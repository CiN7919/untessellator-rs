//! Exploring, the classic walk ([`Classic`], an [`Explorer`]): from a seed facet, a region grown by the least step
//! and fitted at checkpoints, one result kept at a time. The seed is picked by the game (classic.rs), not here.

use super::*;

/// While exploring follows the curve, the region is fitted each time it reaches a multiple of this many facets, not
/// only when the walk stops: a surface found early takes over the growth (guided by the fit) before the walk drifts.
const EXPLORE_FIT_EVERY: usize = 12;

/// A kind too few to tell yet (Rejected::TooFew) keeps exploring growing past the last result, the region at most this
/// many times the last result's size: past it, the region shows enough of any kind it could be.
const EXPLORE_WAIT: usize = 2;
/// Exploring's soft barrier: a step (each of two facets' centres off the other's plane, the larger) more than this
/// times the walk's average step so far.
const EXPLORE_STEP_JUMP: f64 = 1.2;
/// Exploring's other soft barrier: two facets side by side less alike than this (similarity::score), a change in
/// the faceting, as where one face's mesh meets another's.
const EXPLORE_ALIKE: f64 = 0.7;

/// The clouds exploring keeps of its region (cloud.rs, [`Grown`]), each this many points, each a level once the region
/// has more than twice as many facets.
const EXPLORE_CLOUDS: [usize; 2] = [16, 32];

/// Why an exploring fit (fit_grown) came out as it did, on the level last fitted on (a cloud of EXPLORE_CLOUDS points, by
/// its points; none: the region's facets): `outcome` 0 held every level's facets, 1 too few to tell (Rejected::TooFew),
/// 2 off the level's own facets, 3 refuted otherwise (Rejected::Misfit: it cuts through a facet), 4 off another facet of
/// the region.
fn explore_fit_why(outcome: u8, cloud: Option<usize>) -> &'static str {
    match (outcome, cloud) {
        (0, Some(16)) => "held: fitted on the 16-point cloud, every level's facets on it",
        (0, Some(_)) => "held: fitted on the 32-point cloud, every level's facets on it",
        (0, None) => "held: fitted on the region's facets, all on it",
        (1, Some(16)) => "too few to tell on the 16-point cloud: none determined, or its shape not seen yet",
        (1, Some(_)) => "too few to tell on the 32-point cloud: none determined, or its shape not seen yet",
        (1, None) => "too few to tell on the region's facets: none determined, or its shape not seen yet",
        (2, Some(16)) => "misfit: off the 16-point cloud it was fitted on",
        (2, Some(_)) => "misfit: off the 32-point cloud it was fitted on",
        (2, None) => "misfit: off the region's facets it was fitted on",
        (4, _) => "misfit: it holds the cloud it was fitted on, not every facet of the region",
        (_, Some(16)) => "misfit: it cuts through a facet of the 16-point cloud",
        (_, Some(_)) => "misfit: it cuts through a facet of the 32-point cloud",
        (_, None) => "misfit: it cuts through a facet of the region",
    }
}

/// A region as exploring grows it: its facets in the order they joined, and its clouds as a mipmap (EXPLORE_CLOUDS),
/// each grown with it from its first facet: offered each facet as it joins (Cloud::offer_up_to), never sampled again.
#[derive(Default)]
struct Grown {
    facets: Vec<usize>,
    clouds: [Cloud; EXPLORE_CLOUDS.len()],
}

impl Grown {
    /// Facet `u` joined: in the region, and offered to each cloud.
    fn push(&mut self, u: usize, mesh: &Mesh) {
        self.facets.push(u);
        for (c, &most) in self.clouds.iter_mut().zip(&EXPLORE_CLOUDS) {
            c.offer_up_to(mesh, u, most);
        }
    }

    /// The levels a fit is made and checked on, coarsest first: each cloud, then the region's own facets while it has
    /// no more than twice the largest cloud's points. The last is the one a fit must hold.
    /// Each with whether it is a cloud (else the region's facets).
    fn levels(&self) -> Vec<(&[usize], bool)> {
        let n = self.facets.len();
        let mut levels: Vec<(&[usize], bool)> =
            self.clouds.iter().zip(&EXPLORE_CLOUDS).filter(|&(_, &most)| n > 2 * most).map(|(c, _)| (c.facets.as_slice(), true)).collect();
        if EXPLORE_CLOUDS.last().is_none_or(|&most| self.facets.len() <= 2 * most) {
            levels.push((&self.facets, false));
        }
        levels
    }
}

/// EXPLORING, the classic walk. From the seed facet, a region grown with no surface yet, the neighbour of the least step first: between a
/// facet and its neighbour, how far each one's centre lies off the other's plane, the larger of the two (as small
/// across an edge of one surface's faceting, a surface curving smoothly, as along it). The seed's neighbour of the
/// least step joins unchecked, its step the walk's first average; a step more than EXPLORE_STEP_JUMP times the walk's
/// average so far (never less than the mesh's tolerance) is a soft barrier, and so is a neighbour less alike than
/// EXPLORE_ALIKE (similarity::score), whatever its step. Across no edge bending more than
/// BEND_MAX, onto facets no region has (`owner`). By levels: each grown until only soft barriers are left; at its end
/// the region fitted (each kind in one run on its cloud mipmap: Grown, fit_grown), from two facets (every kind; a
/// plane only on fewer than CURVED_SEED, too few for a curved kind): the simplest kind holding all of it within
/// SHORT_REACH times the tolerance the result so far (promoted); a result grown guided by its surface (every open
/// neighbour of the border it holds joins, until none does), standing at that size (the checkpoint), and the walk
/// carried on from the facets joined; when nothing more joins, the next level the soft barrier crossed that the last
/// result holds, else the one of the least step; none holding it, back to the last result (reverted), and it stops
/// (on fewer than CURVED_SEED, it grows on). The pick: the last result, on the facets it was fitted on; none, a plane
/// on fewer facets, down to the facet's own. Returns the surface, the facets it was picked on and the
/// largest of its clouds (EXPLORE_CLOUDS) as it stood at the result picked ([`explore_cloud`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct Classic;

impl Explorer for Classic {
    fn explore(&self, seed: usize, mesh: &Mesh, owner: &[usize], face_tol: FaceTol, plane_tol: f64, watch: &Watch) -> Explored {
        if seed >= mesh.count {
            return Explored::none();
        }
        let (surface, facets, cloud) = explore_cloud(seed, mesh, owner, face_tol, plane_tol, watch);
        Explored { surface, facets, cloud }
    }
}

/// The walk ([`Classic`]), with the largest of its clouds (EXPLORE_CLOUDS) as it stood at the result picked, grown
/// with the region: a region seeded with the result starts with it (Fill::add_still), not built again on the facets. Empty
/// when the pick is not a result of exploring's (a plane on fewer facets).
fn explore_cloud(t: usize, mesh: &Mesh, owner: &[usize], face_tol: FaceTol, plane_tol: f64, watch: &Watch) -> (Surface, Vec<usize>, Cloud) {
    // the walk's own scale (the step barrier's floor) the point tolerance; a surface holds its facets within
    // SHORT_REACH x its kind's tolerance: a plane's `plane_tol` (the planes plane detection found), any other's the
    // mesh's
    let tol = mesh.exact();
    let kind_tol = |kind: Kind| if kind == Kind::Plane { plane_tol } else { tol };
    let reach = |kind: Kind| SHORT_REACH * kind_tol(kind);
    watch.record_coarse(|| Event::ExploreBegun { seed: t });
    let mut grown = Grown::default();
    grown.push(t, mesh);
    let mut inside: HashSet<usize> = [t].into_iter().collect();
    // the step between `f` in the region and its neighbour `u`: how far each one's centre lies off the other's plane,
    // the larger of the two
    let step = |f: usize, u: usize| {
        let d = sub(mesh.centroids[u], mesh.centroids[f]);
        dot(d, mesh.normals[f]).abs().max(dot(d, mesh.normals[u]).abs())
    };
    // whether neighbour `u` of `f` is alike it (EXPLORE_ALIKE): less alike, a soft barrier whatever its step
    let alike = |f: usize, u: usize| super::super::super::similarity::score(mesh, f, u) >= EXPLORE_ALIKE;
    // the walk's candidates, the least step first: (the step's bits, the facet, the one beside it in the region, the
    // edge's bend in degrees); a step is never negative, so its bits order as it does
    let mut frontier: std::collections::BinaryHeap<std::cmp::Reverse<(u64, usize, usize, u64)>> = std::collections::BinaryHeap::new();
    // the soft barriers met: the facet, the one beside it in the region, the edge's bend (degrees), how far past the
    // walk's limit its step was when last looked at
    let mut soft: Vec<(usize, usize, f64, f64)> = Vec::new();
    // the steps joined so far, their sum and count: the walk's average step (EXPLORE_STEP_JUMP)
    let mut steps = (0.0f64, 0usize);
    let join = |u: usize, _f: usize, grown: &mut Grown, inside: &mut HashSet<usize>| {
        if !inside.insert(u) {
            return false;
        }
        grown.push(u, mesh);
        watch.record_step(|| Event::ExploreJoined { facet: u, size: grown.facets.len() });
        true
    };
    // each kind's best fit on `tris` (enough_data asked before): (the fit, its farthest corner, its facets not facing
    // along); alive when it holds. None found: why the free fit was refused (TooFew where it gives none: none plausible)
    let fitted = |kind: Kind, tris: &[usize]| -> Result<(Surface, f64, usize), Rejected> {
        let free = fit_checked(kind, tris, mesh, watch);
        let rejected = free.as_ref().err().copied();
        free.into_iter()
            .map(|f| f.surface)
            .filter(|s| super::super::super::measurements::surface_plausible(s, mesh))
            .map(|s| {
                let far = watch.watched(tris).map(|&u| corner_dist(u, mesh, &s)).fold(0.0, f64::max);
                let away = watch.watched(tris).filter(|&&u| !lies_along(u, mesh, &s, reach(kind), face_tol)).count();
                (s, far, away)
            })
            .min_by(|a, b| a.2.cmp(&b.2).then(a.1.total_cmp(&b.1)))
            .ok_or(rejected.unwrap_or(Rejected::TooFew))
    };
    // exploring's own work between its fits, timed from `t0` and recorded as an attempt (steps.rs: on the timeline)
    let spent = |what: &'static str, why: &'static str, count: usize, t0: f64| {
        watch.record_coarse(|| Event::Tried {
            what,
            region: usize::MAX,
            other: None,
            ok: true,
            why,
            count,
            took: (watch.step_clock() - t0).max(0.0),
        });
    };
    // whether facet `u` holds surface `s` (as a fit must hold each of its region's facets)
    let holds = |u: usize, s: &Surface| {
        let reach = reach(s.kind());
        corner_dist(u, mesh, s) <= reach && lies_along(u, mesh, s, reach, face_tol)
    };
    // kind `kind` fitted on the region `grown`, in one run spending least on a kind that is refused: fitted on its
    // coarsest level (Grown::levels), and refused at once when the fitter finds none there or that fit does not hold
    // the level's own facets; held, checked on the finer levels' facets, coarsest first, each facet once, to the first
    // off it, and fitted again on that facet's level (the facets not checked yet checked against the new fit). The fit
    // holding every level's facets; recorded once (steps.rs)
    // the kinds from `from` on each level shows enough of (enough_data), level by level (Grown::levels)
    let enough_on = |from: Kind, grown: &Grown| -> Vec<Vec<Kind>> {
        let smallest = grown.clouds.first().map(|c| c.facets.as_ptr());
        grown
            .levels()
            .iter()
            .map(|&(level, cloud)| {
                let shown = match cloud {
                    false => Shown::Patch,
                    true if Some(level.as_ptr()) == smallest => Shown::SmallestCloud,
                    true => Shown::Cloud,
                };
                enough_data(from, level, shown, mesh, watch)
            })
            .collect()
    };
    // `enough`: enough_on(.., grown) for a kind no later than `kind`. A level showing too little of the kind is passed
    // over for the next finer one; none left, too few to tell
    let fit_grown = |kind: Kind, grown: &Grown, enough: &[Vec<Kind>]| -> Result<Surface, Rejected> {
        let all = grown.levels();
        let mut levels: Vec<(&[usize], bool)> = Vec::new();
        for (l, &level) in all.iter().enumerate() {
            if enough.get(l).is_some_and(|k| k.contains(&kind)) {
                levels.push(level);
            } else if !level.1 {
                // the region's own facets (the last level) too few: too few to tell there, as on no level
                levels.push(level);
            }
        }
        let t0 = watch.step_clock();
        let mut at = 0;
        let mut checked: Vec<usize> = Vec::new();
        let mut verdict: (Option<Surface>, f64, usize, usize) = (None, f64::INFINITY, 0, 0);
        // why it came out so: the outcome (explore_fit_why) and the cloud last fitted on (its index; none: the facets)
        let mut why: (u8, Option<usize>) = (1, None);
        'fit: while let Some(&(level, cloud)) = levels.get(at) {
            if watch.stopped() {
                break;
            }
            why.1 = cloud.then_some(level.len());
            if !cloud && !enough.get(all.len().saturating_sub(1)).is_some_and(|k| k.contains(&kind)) {
                too_few_data(kind, level, watch);
                verdict.3 = level.len();
                why.0 = 1;
                break;
            }
            let (s, far, away) = match fitted(kind, level) {
                Ok(f) => f,
                Err(r) => {
                    verdict.3 = level.len();
                    why.0 = if r == Rejected::TooFew { 1 } else { 3 };
                    break;
                }
            };
            verdict = (None, far, away, level.len());
            if far > reach(kind) || away > 0 {
                why.0 = 2;
                break;
            }
            checked.clear();
            checked.extend_from_slice(level);
            let mut farthest = far;
            for (l, &(finer, _)) in levels.iter().enumerate().skip(at + 1) {
                for &u in watch.watched(finer) {
                    if checked.contains(&u) {
                        continue;
                    }
                    if !holds(u, &s) {
                        at = l;
                        continue 'fit;
                    }
                    farthest = farthest.max(corner_dist(u, mesh, &s));
                    checked.push(u);
                }
            }
            // a region past the clouds' levels is held to every facet of it too, not to the clouds' points alone: some off
            // the fit, the kind fitted again on the cloud and the farthest of them, as many again (a few points may
            // leave a right surface a little off far from them), and refused where that does not hold them all either. By
            // their corners alone: a sliver with its corners on the surface may face any way, and tells nothing against it
            let mut off: Vec<(f64, usize)> = Vec::new();
            if cloud {
                let farthest_first = |off: &mut Vec<(f64, usize)>| {
                    off.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
                    off.truncate(level.len());
                };
                for (d, u) in watch.watched(&grown.facets).map(|&u| (corner_dist(u, mesh, &s), u)).filter(|o| o.0 > reach(kind)) {
                    off.push((d, u));
                    if off.len() >= 2 * level.len() {
                        farthest_first(&mut off);
                    }
                }
                farthest_first(&mut off);
            }
            let (s, farthest, on) = if off.is_empty() {
                (s, farthest, level.len())
            } else {
                let wider: Vec<usize> = level.iter().copied().chain(off.iter().map(|o| o.1)).collect();
                let again = fitted(kind, &wider).ok().filter(|(s, ..)| watch.watched(&grown.facets).all(|&u| corner_dist(u, mesh, s) <= reach(kind)));
                let Some((s, far, _)) = again else {
                    why.0 = 4;
                    verdict = (None, off.first().map_or(farthest, |o| o.0), off.len(), wider.len());
                    break;
                };
                (s, far, wider.len())
            };
            verdict = (Some(s), farthest, 0, on);
            why.0 = 0;
            break;
        }
        let (alive, far, away, on) = verdict;
        watch.record_coarse(|| Event::ExploreFit {
            kind,
            size: grown.facets.len(),
            on,
            far: far / kind_tol(kind).max(f64::MIN_POSITIVE),
            away,
            alive: alive.is_some(),
            why: explore_fit_why(why.0, why.1),
            took: (watch.step_clock() - t0).max(0.0),
        });
        alive.ok_or(if why.0 == 1 { Rejected::TooFew } else { Rejected::Misfit })
    };
    // the simplest kind holding all of the region (fit_grown); none, whether to grow on rather than go back to the last
    // result: too few facets for a curved kind, or a kind too few to tell yet (Rejected::TooFew, none refuting it all)
    // while `may_wait`
    // `small`: too few facets for a curved kind (`kinds` the plane alone)
    let fit_all = |grown: &Grown, kinds: &[Kind], small: bool, may_wait: bool| -> (Option<Surface>, bool) {
        let mut too_few = false;
        let enough = kinds.first().map_or_else(Vec::new, |&from| enough_on(from, grown));
        let alive = kinds.iter().find_map(|&kind| match fit_grown(kind, grown, &enough) {
            Ok(s) => Some(s),
            Err(r) => {
                too_few |= r == Rejected::TooFew && kind.curved();
                None
            }
        });
        let early = alive.is_none() && !small && too_few && may_wait;
        watch.record_step(|| Event::ExploreVerdict {
            size: grown.facets.len(),
            alive: alive.map(|s| s.kind()),
            why: match (alive.is_some(), small, early) {
                (true, ..) => "the simplest kind holding it all: the result so far, grown on",
                (false, true, _) => "too few for a curved kind, no plane holds it: grown on",
                (false, false, true) => "a curved kind too few to tell yet, none holding it: grown on, the last result kept",
                (false, false, false) => "no kind holds it all: back to the last result",
            },
        });
        (alive, small || early)
    };
    // the last fit that held: the surface, the region's size then and its largest cloud then
    let mut last: Option<(Surface, usize, Cloud)> = None;
    // of the region's facets, how many the guided growth has started from under the last fit's surface (none: a new
    // surface, every facet a start)
    let mut guided = 0usize;
    // whether a neighbour across edge `k` of `g` may join at all: no region's, not degenerate, no sharp bend
    let open = |g: usize, k: usize| {
        mesh.adjacency[g].get(k).is_some_and(|e| owner.get(e.neighbor) == Some(&usize::MAX) && !mesh.degenerate[e.neighbor] && e.angle <= BEND_MAX)
    };
    // `g`'s open neighbours offered to the walk, each with its step from `g` (a facet refused said why: steps.rs)
    let offer = |g: usize, inside: &HashSet<usize>, frontier: &mut std::collections::BinaryHeap<std::cmp::Reverse<(u64, usize, usize, u64)>>| {
        for e in &mesh.adjacency[g] {
            let u = e.neighbor;
            if inside.contains(&u) {
                continue;
            }
            let why = match owner.get(u).copied() {
                Some(o) if o != usize::MAX => Some(Refused::Taken(o)),
                None => Some(Refused::Taken(usize::MAX)),
                _ if mesh.degenerate[u] => Some(Refused::Degenerate),
                _ if e.angle > BEND_MAX => Some(Refused::Bend(e.angle)),
                _ => None,
            };
            if let Some(why) = why {
                watch.record_step(|| Event::ExploreRefused { facet: u, from: g, why });
                continue;
            }
            frontier.push(std::cmp::Reverse((step(g, u).to_bits(), u, g, e.angle.to_bits())));
        }
    };
    // the seed's neighbour of the least step joins unchecked: its step the walk's first average; the seed's other
    // neighbours wait among the candidates, judged as any
    offer(t, &inside, &mut frontier);
    if let Some(std::cmp::Reverse((_, u, f, angle))) = frontier.pop() {
        let angle = f64::from_bits(angle);
        watch.record_step(|| Event::ExploreReached { facet: u, from: f, bend: angle.max(0.0) });
        if join(u, f, &mut grown, &mut inside) {
            steps = (step(f, u), 1);
            offer(u, &inside, &mut frontier);
        }
    }
    // when the level's walk began (spent)
    let mut walked = watch.step_clock();
    // the size at which the walk next pauses for a fit (EXPLORE_FIT_EVERY), and whether it paused (the walk not done)
    let mut next_fit = EXPLORE_FIT_EVERY;
    loop {
        let mut paused = false;
        while let Some(std::cmp::Reverse((d, u, f, angle))) = frontier.pop() {
            if watch.ticks(1) {
                break;
            }
            if inside.contains(&u) {
                continue;
            }
            let (d, angle) = (f64::from_bits(d), f64::from_bits(angle));
            // past EXPLORE_STEP_JUMP times the average step (a step within the tolerance always taken: no bend shows),
            // or less alike than EXPLORE_ALIKE
            let over = d - (EXPLORE_STEP_JUMP * steps.0 / steps.1.max(1) as f64).max(tol);
            if (steps.1 > 0 && over > 0.0) || !alike(f, u) {
                watch.record_step(|| Event::ExploreRefused {
                    facet: u,
                    from: f,
                    why: Refused::Soft((over.max(0.0) + tol) / tol.max(f64::MIN_POSITIVE)),
                });
                soft.push((u, f, angle, over));
                continue;
            }
            watch.record_step(|| Event::ExploreReached { facet: u, from: f, bend: angle.max(0.0) });
            if join(u, f, &mut grown, &mut inside) {
                steps = (steps.0 + step(f, u), steps.1 + 1);
                offer(u, &inside, &mut frontier);
                if grown.facets.len() >= next_fit {
                    paused = true;
                    break;
                }
            }
        }
        // paused for a fit: the soft barriers left for the walk's end
        let mut crossed = false;
        for (u, f, angle, _) in if paused { Vec::new() } else { std::mem::take(&mut soft) } {
            if watch.ticks(1) {
                break;
            }
            if inside.contains(&u) {
                continue;
            }
            let over = step(f, u) - (EXPLORE_STEP_JUMP * steps.0 / steps.1.max(1) as f64).max(tol);
            if over <= 0.0 && alike(f, u) {
                watch.record_step(|| Event::ExploreReached { facet: u, from: f, bend: angle.max(0.0) });
                if join(u, f, &mut grown, &mut inside) {
                    steps = (steps.0 + step(f, u), steps.1 + 1);
                    offer(u, &inside, &mut frontier);
                    crossed = true;
                }
            } else {
                soft.push((u, f, angle, over));
            }
        }
        if crossed {
            continue;
        }
        // the level's end (nothing within the ranges left), or the walk paused at EXPLORE_FIT_EVERY: the region fitted,
        // from two facets; a kind holding it all the result so far (promoted), none, back to the last result (reverted)
        let size = grown.facets.len();
        next_fit = (size / EXPLORE_FIT_EVERY + 1) * EXPLORE_FIT_EVERY;
        watch.record_coarse(|| Event::ExploreLevel {
            size,
            soft: soft.len(),
            nearest: soft.iter().map(|b| b.3).fold(f64::INFINITY, f64::min) / tol.max(f64::MIN_POSITIVE),
            took: (watch.step_clock() - walked).max(0.0),
        });
        // the facets joined since the last fit, against its surface: all holding it, it stands at this size, no fit
        // (a kind holding them all holds the region; the simplest it was, no simpler holds more)
        let checked = watch.step_clock();
        let joined = last.as_ref().map_or(0, |l| size.saturating_sub(l.1));
        let off = last
            .as_ref()
            .and_then(|(s, n, _)| watch.watched(&grown.facets[(*n).min(size)..]).find(|&&u| !holds(u, s)).map(|&u| (u, corner_dist(u, mesh, s))));
        let kept = size >= 2 && last.as_ref().is_some_and(|l| l.1 != size) && off.is_none();
        if last.as_ref().is_some_and(|l| l.1 != size) {
            watch.record_coarse(|| Event::ExploreCheck {
                size,
                joined,
                off: off.map(|o| o.0),
                by: off.map_or(0.0, |o| o.1 / tol.max(f64::MIN_POSITIVE)),
                kept,
                took: (watch.step_clock() - checked).max(0.0),
            });
        }
        if kept && let Some(l) = last.as_mut() {
            l.1 = size;
            l.2 = grown.clouds.last().cloned().unwrap_or_default();
        } else if size >= 2 && last.as_ref().is_none_or(|l| l.1 != size) {
            guided = 0;
            // fewer than CURVED_SEED facets: a plane only (too few for a curved kind); none holding it, no revert while
            // too few to tell (fit_all)
            let small = size < CURVED_SEED;
            // every kind, by KINDS' order (the simplest holding is the one taken), but a plane once a curved kind held:
            // a simpler curved kind too few to tell on the smaller region (a cylinder on a patch a flat cone holds as
            // well) is tried again, never refuted there; a plane, refuted where a curve held, is not
            let from = if last.as_ref().is_some_and(|l| l.0.kind().curved()) { Kind::Cylinder } else { Kind::Plane };
            let kinds = enough_data(from, &grown.facets, Shown::Region, mesh, watch);
            // too few to tell: grown on (the last result kept) while the region is within EXPLORE_WAIT of the last
            // result's size, or of EXPLORE_FIT_EVERY with none
            let may_wait = size <= EXPLORE_WAIT * last.as_ref().map_or(EXPLORE_FIT_EVERY, |l| l.1.max(EXPLORE_FIT_EVERY));
            match fit_all(&grown, &kinds, small, may_wait) {
                (Some(s), _) => last = Some((s, size, grown.clouds.last().cloned().unwrap_or_default())),
                (None, true) => {}
                (None, false) => break,
            }
        }
        // guided by the fit: from the region's border, every open neighbour its surface holds joins, until none does;
        // then the same kind fitted again on the region grown (a surface on more of it, nearer the whole), and grown on
        // by that, until a fit again adds none: only then the result stands at that size (the checkpoint), and the walk
        // carries on from the facets joined, the least step first again
        if let Some(mut s) = last.as_ref().filter(|l| l.1 == grown.facets.len()).map(|l| l.0) {
            let start = grown.facets.len();
            loop {
                let t0 = watch.step_clock();
                let before = grown.facets.len();
                let mut at = guided.min(before);
                while let Some(&f) = grown.facets.get(at) {
                    at += 1;
                    if watch.ticks(1) {
                        break;
                    }
                    for (k, e) in mesh.adjacency[f].iter().enumerate() {
                        let u = e.neighbor;
                        if inside.contains(&u) || !open(f, k) || !holds(u, &s) {
                            continue;
                        }
                        watch.record_step(|| Event::ExploreReached { facet: u, from: f, bend: e.angle.max(0.0) });
                        join(u, f, &mut grown, &mut inside);
                    }
                }
                guided = grown.facets.len();
                let joined = grown.facets.len() - before;
                spent("exploring: guided by the fit", "every neighbour the surface holds joined, from the region's border", joined, t0);
                if watch.stopped() || joined == 0 {
                    break;
                }
                // the same kind again on the region grown: holding it, grown on from every facet by the new surface
                match fit_grown(s.kind(), &grown, &enough_on(s.kind(), &grown)) {
                    Ok(again) => {
                        s = again;
                        guided = 0;
                    }
                    Err(_) => break,
                }
            }
            if watch.stopped() {
                break;
            }
            if grown.facets.len() > start {
                last = Some((s, grown.facets.len(), grown.clouds.last().cloned().unwrap_or_default()));
                for k in start..grown.facets.len() {
                    if let Some(&g) = grown.facets.get(k) {
                        offer(g, &inside, &mut frontier);
                    }
                }
                walked = watch.step_clock();
                next_fit = (grown.facets.len() / EXPLORE_FIT_EVERY + 1) * EXPLORE_FIT_EVERY;
                continue;
            }
        }
        // paused for a fit, the walk not done: on with it
        if paused && !frontier.is_empty() {
            walked = watch.step_clock();
            continue;
        }
        // the next level: of the soft barriers, first those on the result so far (a facet its surface holds: the good
        // surface taken whole before any other), then the least step, crossed
        soft.retain(|b| !inside.contains(&b.0));
        soft.sort_unstable_by_key(|a| (a.0, a.1));
        soft.dedup_by(|a, b| (a.0, a.1) == (b.0, b.1));
        let on_last = |u: usize| last.as_ref().is_some_and(|(s, ..)| holds(u, s));
        // the next level: one on the last result first, then the least step
        let t0 = watch.step_clock();
        let best = watch.indices(soft.len()).min_by(|&a, &b| {
            let (ua, fa, ..) = soft[a];
            let (ub, fb, ..) = soft[b];
            (!on_last(ua)).cmp(&!on_last(ub)).then(step(fa, ua).total_cmp(&step(fb, ub))).then(a.cmp(&b))
        });
        spent("exploring: the next level", "of the soft barriers, one on the last result first, then the least step", soft.len(), t0);
        walked = watch.step_clock();
        if watch.stopped() {
            break;
        }
        let Some(k) = best else {
            break;
        };
        let (u, f, angle, _) = soft.swap_remove(k);
        watch.record_step(|| Event::ExploreReached { facet: u, from: f, bend: angle.max(0.0) });
        let d = step(f, u);
        if join(u, f, &mut grown, &mut inside) {
            steps = (steps.0 + d, steps.1 + 1);
            offer(u, &inside, &mut frontier);
        }
    }
    let region = grown.facets;
    let (alive, cloud) = match last {
        Some((s, n, c)) => (Some((s, region[..n].to_vec())), c),
        None => (None, Cloud::default()),
    };
    let (surface, seed) = alive.unwrap_or_else(|| {
        // too few facets, or nothing holding them all: a plane on fewer facets, down to the facet's own
        let own = (Surface::Plane { origin: mesh.centroids[t], normal: mesh.normals[t] }, vec![t]);
        let plane = (2..CURVED_SEED.min(region.len() + 1)).rev().find_map(|n| {
            let tris = &region[..n];
            let (s, far, away) = fitted(Kind::Plane, tris).ok()?;
            (far <= reach(Kind::Plane) && away == 0).then(|| (s, tris.to_vec()))
        });
        plane.unwrap_or(own)
    });
    let mut seed = seed;
    seed.sort_unstable();
    watch.record_coarse(|| Event::ExploreEnded { seed: t, kind: surface.kind(), facets: seed.len(), grown: region.len() });
    (surface, seed, cloud)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A quarter fillet of radius 10 round z (6 strips, facets 4 to 15) between two planes tangent to it (x from -20 to
    /// 0 at y = 10, facets 0 to 3; y from 0 to -20 at x = 10, facets 16 to 19), height 5, each quad split in half.
    fn fillet_between_planes() -> Mesh {
        let at = |deg: f64, z: f64| {
            let a = deg.to_radians();
            [10.0 * a.cos(), 10.0 * a.sin(), z]
        };
        let mut p = Vec::new();
        let mut quad = |a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]| {
            for q in [a, b, c, a, c, d] {
                p.extend(q);
            }
        };
        for x0 in [-20.0, -10.0] {
            quad([x0, 10.0, 0.0], [x0, 10.0, 5.0], [x0 + 10.0, 10.0, 5.0], [x0 + 10.0, 10.0, 0.0]);
        }
        for k in 0..6 {
            let (a0, a1) = (90.0 - 15.0 * k as f64, 75.0 - 15.0 * k as f64);
            quad(at(a0, 0.0), at(a0, 5.0), at(a1, 5.0), at(a1, 0.0));
        }
        for y0 in [0.0, -10.0] {
            quad([10.0, y0, 0.0], [10.0, y0, 5.0], [10.0, y0 - 10.0, 5.0], [10.0, y0 - 10.0, 0.0]);
        }
        Mesh::new(p).unwrap()
    }

    #[test]
    fn a_rejected_level_falls_back_and_the_rest_is_seeded_again() {
        let m = fillet_between_planes();
        let w = Watch::none();
        // from a plane's facet: the plane is the checkpoint, the fillet past it rejected; the plane returned alone
        let e = Classic.explore(0, &m, &vec![usize::MAX; m.count], FaceTol::Chord, m.exact(), &w);
        assert_eq!((e.surface.kind(), e.facets), (Kind::Plane, vec![0, 1, 2, 3]));
        // the game: each facet left unpainted seeded in turn, so the fillet and the other plane are found from theirs
        let mut game = Game::playing(&m, FaceTol::Chord, &Classic);
        let order: Vec<usize> = (0..m.count).collect();
        let mut charge = w.charge("test");
        let mut work = 0;
        game.seed_unpainted(&m, &order, f64::INFINITY, &mut work, &mut charge, false, &w);
        let mut regions: Vec<(Kind, Vec<usize>)> = game
            .fill
            .regions
            .iter()
            .enumerate()
            .map(|(i, v)| (v.surface.kind(), (0..m.count).filter(|&f| game.fill.owner[f] == i).collect::<Vec<_>>()))
            .filter(|r| !r.1.is_empty())
            .collect();
        regions.sort_by_key(|r| r.1[0]);
        assert_eq!(regions, vec![(Kind::Plane, (0..4).collect()), (Kind::Cylinder, (4..16).collect()), (Kind::Plane, (16..20).collect())],);
    }

    #[test]
    fn a_region_holds_every_facet_not_its_cloud_alone() {
        // a flat sheet of 20 x 20 squares, one vertex raised past the tolerance: few facets, among many
        let m = |raised: (usize, usize)| {
            let at = |i: usize, j: usize| [i as f64, j as f64, if (i, j) == raised { 0.05 } else { 0.0 }];
            let square = |i: usize, j: usize| [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j), at(i + 1, j + 1), at(i, j + 1)];
            let mut m = Mesh::new((0..400).flat_map(|k| square(k / 20, k % 20)).flatten().collect()).unwrap();
            m.on_rel = 0.01 / m.diagonal;
            m
        };
        for raised in [(5, 5), (10, 10), (13, 7), (16, 15)] {
            let m = m(raised);
            let e = Classic.explore(0, &m, &vec![usize::MAX; m.count], FaceTol::Chord, m.exact(), &Watch::none());
            let far = e.facets.iter().map(|&t| corner_dist(t, &m, &e.surface)).fold(0.0, f64::max);
            assert!(far <= SHORT_REACH * m.exact(), "{raised:?}: {} on {} facets, one {far} off", e.surface.kind().name(), e.facets.len());
            assert!(e.facets.len() > 100, "{raised:?}: {} facets", e.facets.len());
        }
    }
}
