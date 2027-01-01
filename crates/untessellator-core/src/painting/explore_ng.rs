//[allow(dead_code)]
//! Exploring with several hypotheses at once ([`ExplorerNg`], an [`Explorer`]; rfc/0001-explorer-ng.md): facets scouted
//! round a seed, a candidate surface of each kind born on them, each grown along its own surface over a region of its
//! own, the best of them the answer. The NG loop's walk ([`surfaces_ng`]); not the classic flow's (no [`Exploring`]
//! picks it). Every decision is recorded (Event::ExploreCheckpoint, Event::ExploreHypothesis),
//! so its order can be checked.

use super::super::certainty::{Certainty, Evidence, certainty, unlike_weight};
use super::super::fit_ng::{Rejected, Seen, fit_region_why, refit_region_why, seen_in};
use super::super::measurements::{CHORD_LEAN_SLACK, CHORD_SAG_MARGIN, chord_sag, face_distances};
use super::super::steps::{Among, By, Change, ClearTest, Deciding, Held, Missed, Scouted, Sought};
use super::bend_ng::{Autonoise, Bend, Lean, faces_along, faces_off, side, turned_by_rounding};
use super::outline_ng::{Roughness, roughness};
use super::pointed_ng::pointed;
use super::proof_ng::{Shown, along, along_miss, arcs_seen, enough_for, profile_seen, uncut};
use super::spread_ng::{Spread, free_parameters};
use super::*;
use std::cell::Cell;
use std::cmp::Ordering;

/// The passes of the facets scouted: how many of the first of them births are tried on, pass by pass. Each twice the last: a kind with
/// more to fix (a torus) is told on more facets, and the few a small face has are tried first.
const PASSES: [usize; 4] = [12, 24, 48, 96];
/// The most facets scouted: past them a kind not born yet is none of the seed's face.
const SCOUT_MOST: usize = PASSES[PASSES.len() - 1];
/// A kind found this many times to hold none of the facets scouted is not tried again: a misfit at every pass.
const BIRTH_TRIES: usize = PASSES.len();
/// A birth no surface of its kind holds is tried on this share of its facets next.
const BIRTH_SHRINK: f64 = 0.7;
/// Scouting takes a facet wholly unlike the one beside it (similarity::score 0) as if it lay this many times as far from the
/// seed, one half alike the square root of it: a little unlike (noise, uneven rows) hardly waits, another face's does.
const UNLIKE_FARTHER: f64 = 100.0;
/// The most facets a fit is made on directly (all those scouted, for a birth); past it, on a cloud of points sampled over
/// them.
const FIT_ON_FACETS: usize = SCOUT_MOST;
/// A hypothesis is fitted again each time its bin has grown this many times: a surface its few facets barely fix would
/// take in the faces beside its own before its next fit.
const REFIT_GROWTH: f64 = 2.0;
/// How many times its fit's deviation a hypothesis holds a facet off it: hardly more than its own lie, so that it takes the
/// few that nearly fit and is fitted again before it goes farther.
pub(crate) const HOLD_TIMES: f64 = 1.1;
/// A facet facing off a surface by no more than this many times what the region's middle facet does, and CHORD_LEAN_SLACK past
/// it (what a chord's facet may lean by), is one the region is surely of (Walk::outliers).
const FACING_TIMES: f64 = 3.0;
/// A facet facing a surface's normal at one of its corners within this (degrees) faces along it, whatever its bin: within
/// CHORD_LEAN_SLACK of the nearest normal between them.
const SURELY_ALONG: f64 = 0.9 * CHORD_LEAN_SLACK;
/// The kinds in the order the walk tries and grows them, the cheapest to fit first (a torus's fit costs some forty times a
/// plane's). Each has its turn whatever the others hold: the order decides no winner.
const CHEAPEST: [Kind; KINDS.len()] = [Kind::Plane, Kind::Sphere, Kind::Cylinder, Kind::Cone, Kind::Torus];
/// The widest a hold limit may be in the first round, x the kind's tolerance, and how many times wider in each round after.
const ROUND_WIDER: f64 = 10.0;
/// The clear winner holds this many facets scouted first, every one of them: fewer may be a patch of another kind's
/// face, which a simpler kind holds as well.
const CLEAR_FACETS: usize = 48;
/// How much a hypothesis's spread counts in its score against its deviation, as a power (Candidate::score): doubling it
/// lowers the score by 2^SPREAD_WEIGHT, a tenth as much as doubling the deviation does on a log scale.
const SPREAD_WEIGHT: f64 = 0.1;
/// A hypothesis with nothing left beside it within its hold limit is finished, and a fork of it goes on with a limit
/// this many times as wide, while the round lets it be wider.
const FORK_WIDER: f64 = 2.0;
/// What a hypothesis's bin shows of its surface is measured again, on its bin and its surface as they are, each time its bin has grown this
/// many times since it last was: on few facets with every one, on many ever more rarely, so the measuring stays a
/// small multiple of the bin.
const MEASURE_GROWTH: f64 = 1.125;
/// The widest a hold limit may be, x the diagonal's tolerance (PREFLIGHT_DEV x the diagonal), however likely the surface: past
/// it an unsure hypothesis takes in the faces beside its own. No fit deviates more either: one is taken only with every
/// facet within the limit. SHORT_REACH x the kind's tolerance, where that is more, is the limit then.
const LIMIT_DIAG: f64 = 30.0;
/// The phases of a round, in their order, each recorded as it begins and ends (Event::Phase): the births one for each pass
/// each kind needs, the following one for each kind.
pub const PHASES: [&str; 3] = ["exploring: births", "exploring: following", "exploring: the clear winner"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Live,
    /// Done growing: nothing left beside its bin it holds.
    Starved,
    Ended,
}

/// A candidate surface and the region it grew: its bin.
struct Hypothesis {
    id: usize,
    surface: Surface,
    /// What its bin shows of it: whether it is proven, and (RFC 0003) its places on it, measured as the bin grows
    /// (Walk::measure), not only by its fits. With its deviation, its hold limit follows from it.
    evidence: Evidence,
    /// The facets it holds, in the order they joined it: one piece, the seed first.
    bin: Vec<usize>,
    inside: HashSet<usize>,
    /// The area of the facets it holds (model units squared): told to the recorder, nothing decided by it.
    area: f64,
    /// How far its facets stray from how its surface bends, learned from their edges (bend_ng).
    noise: Autonoise,
    /// How its facets' centroids lie off its surface (spread_ng): the hypotheses are
    /// compared by it (Candidate::score).
    spread: Spread,
    fitted_at: usize,
    /// Its bin's size when its last turn of following ended (as it was born, at first).
    turn_at: usize,
    checked_at: usize,
    born_with: usize,
    /// Its bin's size when its places were last measured.
    measured_at: usize,
    /// Its bin's size when its outliers were last looked for on its surface as it is (Walk::shed); none yet: 0.
    shed_at: usize,
    /// The first facets of its bin seen to face along its surface as it is (bend_ng::faces_along): none of them an outlier.
    faced: usize,
    /// Its last fit's deviation: the farthest corner of its bin's facets off it as fitted, every one of them, not only
    /// those it was fitted on (a cloud sampled over them past FIT_ON_FACETS).
    dev: f64,
    /// The most its hold limit may be: the least it has been (at birth none, infinite). A limit that followed the
    /// deviation up would feed itself: the facets it lets in, farther off, raise the deviation.
    cap: f64,
    /// How many times wider than its fit gives its hold limit is: FORK_WIDER for each fork it comes from.
    wider: f64,
    /// Facets its own following joined.
    followed: usize,
    /// The facets beside its bin its surface does not hold.
    failed: HashSet<usize>,
    /// The first facet of its bin that faces a side of its surface (bend_ng::side): the side the region lies on, asked of
    /// that facet against the surface as it is now (a refit may turn a plane's normal round). None while each faces neither.
    facing: Option<usize>,
    /// Facets its bin gained since it was last refitted (or such a fit refused), finished or forked: told to the recorder,
    /// nothing decided by it (whether its surface saw all of its bin: fitted_at).
    fresh: usize,
    /// A fork of it was rejected (Walk::outweighed): it is forked no more.
    unforked: bool,
    state: State,
    /// How its bin lies off its surface, as far as it was read.
    lies: Cell<Lies>,
}

/// How the facets of a hypothesis's bin lie off its surface (model units), read facet by facet in the order they joined: a
/// bin that has grown is read on from where it was, one whose surface was fitted again from the start.
#[derive(Clone, Copy, Debug, Default)]
struct Lies {
    /// The facets read, the first of the bin.
    facets: usize,
    /// The farthest corner.
    corner: f64,
    /// Their face distances (measurements::face_distance: a facet's farthest corner or edge midpoint): their sum and the largest.
    faces: f64,
    face: f64,
    /// The farthest an edge's midpoint lies past its chord's own sag (Walk::face_off); told only where it is past the face
    /// tolerance.
    past_sag: f64,
}

/// A fit the walk takes (Walk::try_fit): its surface, what its facets show of it (RFC 0003) and its deviation
/// (the farthest corner of its facets, every one, not only those it was fitted on; model units).
#[derive(Clone, Copy, Debug)]
struct Fitted {
    surface: Surface,
    evidence: Evidence,
    dev: f64,
}

/// A surface as the facets it was fitted on give it, whatever limit they are then held to (Walk::shaped): how far off it
/// the farthest corner of all the facets given lies (`off`, model units).
#[derive(Clone, Copy, Debug)]
struct Shaped {
    surface: Surface,
    seen: Seen,
    off: f64,
}

impl Fitted {
    /// How likely it is.
    fn certainty(&self) -> Certainty {
        certainty(self.surface.kind(), &self.evidence)
    }
}

impl Hypothesis {
    fn kind(&self) -> Kind {
        self.surface.kind()
    }

    /// How likely it is now.
    fn certainty(&self) -> Certainty {
        certainty(self.kind(), &self.evidence)
    }

    fn open(&self) -> bool {
        self.state != State::Ended
    }
}

/// EXPLORING WITH SEVERAL HYPOTHESES (RFC 0001, 4.13). Scouting grows a region of its own from the seed, with no surface:
/// the open neighbour nearest the seed first, its centre's distance from the seed's the longer the less alike it is the
/// facet beside it (scout_cost); across no edge bending past BEND_MAX, nor onto another region's facets unless they may overlap (ExplorerNg::overlap); SCOUT_MOST at most.
///
/// The seed's own plane is the first hypothesis, on the seed alone (born_flat). Scouting comes next, all of it, before any
/// other surface is tried. Then rounds: in each every kind is settled, the cheapest to
/// fit first (CHEAPEST), and only then is any grown. A kind is settled by trying it on the facets scouted, more of them at
/// each of PASSES, until one of it is likely or it was a misfit BIRTH_TRIES times (on fewer than show enough of it, it only
/// waits). The hypothesis born, on the most facets from the seed on that its surface holds, then grows a region of its
/// own, its bin: by following alone, whatever scouting and the other hypotheses took. A facet joins within its hold
/// limit (its fit's deviation x HOLD_TIMES, twice as much for each fork); each time its bin doubles
/// (REFIT_GROWTH), or nothing is left beside it within the limit, it is fitted again. With nothing joined since, it is finished, and a fork of it goes
/// on with a wider one (FORK_WIDER). Both stay open, to be compared, but for a fork whose area grew less than its deviation: it
/// is rejected, the last of its line. A bin is one piece, the seed in it.
///
/// No limit is wider than the round's: ROUND_WIDER x the tolerance, then as many times wider in each round, up to
/// LIMIT_DIAG. Once every kind had its turn in a round the best may be the clear winner (Walk::clear), and the walk ends: the
/// wider rounds are only for a seed no surface near its facets explains. Never sooner: a kind not tried, or not grown, may
/// hold the same facets as near, or more. In a wider round each hypothesis goes on from where it was, and the kinds with
/// none are tried again, held to the wider limit.
///
/// The winner: of all the open ones, however likely (Certainty), forks and forked alike,
/// the one holding the most facets for how far off it they lie, and a tenth as much how unevenly (the highest score)
/// (Candidate::score); fitted once more on them. None: a plane on fewer facets, as the classic walk's. No cloud
/// returned: a region seeded with it builds its own.
#[derive(Clone, Copy, Debug, Default)]
pub struct ExplorerNg<'a> {
    /// Whether a walk takes the facets other regions hold as it finds them: what is painted says nothing of the surface
    /// beside it, and a walk kept off it reads its own on what is left. Off, the default: it stops at them, as the classic walk.
    pub overlap: bool,
    /// Edges of the mesh no walk steps across (barrier_ng.rs), whatever lies beyond; None, the default: every edge is
    /// open. Made for the mesh walked ([`Barriers::new`]).
    pub barriers: Option<&'a Barriers>,
}

impl Explorer for ExplorerNg<'_> {
    fn explore(&self, seed: usize, mesh: &Mesh, owner: &[usize], face_tol: FaceTol, plane_tol: f64, watch: &Watch) -> Explored {
        if seed >= mesh.count {
            return Explored::none();
        }
        let mut walk = Walk::new(seed, mesh, (!self.overlap).then_some(owner), self.barriers, face_tol, plane_tol, watch);
        let (surface, facets) = walk.run();
        Explored { surface, facets, cloud: Cloud::default() }
    }
}

impl ExplorerNg<'_> {
    /// [`Explorer::explore`], where no torus that comes to a point on its own facets ([`pointed`]) competes.
    pub(super) fn explore_smooth(&self, seed: usize, mesh: &Mesh, owner: &[usize], face_tol: FaceTol, watch: &Watch) -> Explored {
        if seed >= mesh.count {
            return Explored::none();
        }
        let mut walk = Walk::new(seed, mesh, (!self.overlap).then_some(owner), self.barriers, face_tol, mesh.exact(), watch);
        walk.smooth = true;
        let (surface, facets) = walk.run();
        Explored { surface, facets, cloud: Cloud::default() }
    }

    /// The cylinder or sphere that holds every one of `tris`, as closely as a walk asks it of the facets a surface begins
    /// on, and as it asks it of the surfaces it compares (Walk::face_off): the one that lies nearer to them, the cylinder
    /// where both lie as near. None: neither does.
    pub(super) fn smooth_over(&self, tris: &[usize], mesh: &Mesh, owner: &[usize], face_tol: FaceTol, watch: &Watch) -> Option<Surface> {
        let walk = Walk::new(*tris.first()?, mesh, Some(owner), self.barriers, face_tol, mesh.exact(), watch);
        let strays = |f: &Fitted| walk.face_off(&walk.lie_on(Lies::default(), &f.surface, tris)).is_some_and(|(most, limit, _)| most > limit);
        let fits = [Kind::Cylinder, Kind::Sphere].into_iter().filter_map(|kind| walk.try_fit(kind, tris, None)).filter(|f| !strays(f));
        // nearer than the mesh's rounding nothing is known
        fits.min_by(|a, b| a.dev.max(mesh.rounding).total_cmp(&b.dev.max(mesh.rounding))).map(|f| f.surface)
    }
}

/// A candidate of following: an open neighbour of a bin its surface holds.
#[derive(Clone, Copy, Debug)]
struct Near {
    facet: usize,
    /// The bin's facet beside it, and how alike the two are (similarity::score, 0 to 1).
    from: usize,
    alike: f64,
    /// Its farthest corner off the surface.
    off: f64,
    /// How the two bend against the surface.
    bend: Bend,
}

/// Candidates by their cost (bits) as it was when they were put there, the least first; then by facet.
type ByCost = std::collections::BinaryHeap<std::cmp::Reverse<(u64, usize, usize)>>;

/// The candidates of one hypothesis's following.
#[derive(Default)]
struct Candidates {
    all: Vec<Near>,
    /// Each by its cost: (cost, facet, its place in `all`).
    order: ByCost,
}

/// The facets scouted: a region no hypothesis's surface has a say in.
#[derive(Default)]
struct Scout {
    /// In join order, the seed first.
    region: Vec<usize>,
    inside: HashSet<usize>,
    /// The region's area (model units squared), as a hypothesis's.
    area: f64,
    /// The open neighbours: the cost (scout_cost, bits), the facet, the region's facet beside it, the bend
    /// between them (bits).
    frontier: std::collections::BinaryHeap<std::cmp::Reverse<(u64, usize, usize, u64)>>,
}

/// What scouting still has to find out of a kind.
#[derive(Clone, Copy, Debug, Default)]
struct Trial {
    /// The facets scouted when it was last tried.
    at: usize,
    /// How many times it was found a misfit.
    misfits: usize,
}

/// The walk's state (see [`ExplorerNg`]).
struct Walk<'a, 'w, 'b> {
    seed: usize,
    mesh: &'a Mesh,
    /// Each facet's region, where the walk stops at another's; None: it takes them.
    owner: Option<&'a [usize]>,
    /// The edges it steps across in no phase (ExplorerNg::barriers); None: it may any.
    barriers: Option<&'a Barriers>,
    face_tol: FaceTol,
    plane_tol: f64,
    watch: &'w Watch<'b>,
    scout: Scout,
    /// Each kind's births (KINDS' order).
    trials: [Trial; KINDS.len()],
    /// The surfaces each kind's births found (KINDS' order), or why none, each by how many of the first facets scouted it was
    /// fitted on: a few for each of PASSES, kept for the wider rounds (Walk::try_birth).
    births: [Vec<(usize, Result<Shaped, Rejected>)>; KINDS.len()],
    hyps: Vec<Hypothesis>,
    /// The widest any hold limit may be in this round, x the kind's tolerance (ROUND_WIDER).
    round_cap: f64,
    /// Whether a torus that comes to a point on its own facets ([`pointed`]) competes not.
    smooth: bool,
}

impl<'a, 'w, 'b> Walk<'a, 'w, 'b> {
    fn new(
        seed: usize,
        mesh: &'a Mesh,
        owner: Option<&'a [usize]>,
        barriers: Option<&'a Barriers>,
        face_tol: FaceTol,
        plane_tol: f64,
        watch: &'w Watch<'b>,
    ) -> Self {
        let (scout, trials, births, hyps) = (Scout::default(), Default::default(), Default::default(), Vec::new());
        Walk { seed, mesh, owner, barriers, face_tol, plane_tol, watch, scout, trials, births, hyps, round_cap: ROUND_WIDER, smooth: false }
    }

    fn tol(&self, kind: Kind) -> f64 {
        if kind == Kind::Plane { self.plane_tol } else { self.mesh.exact() }
    }

    /// How near two points along a surface of `kind` are one place (fit_ng::seen_in): its holds limit when fixed.
    fn base_limit(&self, kind: Kind) -> f64 {
        SHORT_REACH * self.tol(kind)
    }

    /// Why surface `s` does not hold facet `u` within `reach` (model units): its farthest corner off it, in the kind's
    /// tolerances, or how it does not lie along it; None: it holds it.
    /// `corner`: how far off it its farthest corner lies (measurements::corner_dist).
    fn miss(&self, u: usize, s: &Surface, corner: f64, reach: f64) -> Option<Missed> {
        if !(corner <= reach) {
            return Some(Missed::Corner(corner / self.tol(s.kind())));
        }
        along_miss(u, self.mesh, s, reach, self.face_tol)
    }

    /// Hypothesis `i`'s hold limit (RFC 0003, model units): HOLD_TIMES its fit's deviation, twice as much for each fork,
    /// at most the round's; never wider than it has been (Hypothesis::cap).
    fn hold_limit(&self, i: usize) -> f64 {
        let h = &self.hyps[i];
        self.hold_limit_of(h.kind(), h.dev, h.wider).min(h.cap)
    }

    /// The hold limit of a fit of `kind` with deviation `dev`, `wider` for its forks (hold_limit). Nearer than the kind's
    /// tolerance a deviation is the mesh's rounding, no measure of what it may hold: that tolerance then.
    fn hold_limit_of(&self, kind: Kind, dev: f64, wider: f64) -> f64 {
        (HOLD_TIMES * wider * dev.max(self.tol(kind))).min(self.most_limit(kind))
    }

    /// The widest any hold limit may be in any round (LIMIT_DIAG, model units).
    fn widest(&self) -> f64 {
        LIMIT_DIAG * super::super::measurements::PREFLIGHT_DEV * self.mesh.diagonal
    }

    /// The widest any hold limit of `kind` may be in this round.
    fn most_limit(&self, kind: Kind) -> f64 {
        let tol = self.tol(kind);
        self.widest().min(self.round_cap * tol).max(SHORT_REACH * tol)
    }

    /// Hypothesis `i`'s hold limit in tolerances of its kind, as the trace gives it.
    fn hold_limit_tols(&self, i: usize) -> f64 {
        self.hold_limit(i) / self.tol(self.hyps[i].kind())
    }

    /// How far facet `u`'s centre lies from the seed's: scouting takes the nearest first.
    fn seed_distance(&self, u: usize) -> f64 {
        let m = self.mesh;
        norm(sub(m.centroids[u], m.centroids[self.seed]))
    }

    /// Scouting's cost of facet `u` from `f` beside it, the least taken first: its distance from the seed, the longer the less
    /// alike the two are (UNLIKE_FARTHER).
    fn scout_cost(&self, f: usize, u: usize) -> f64 {
        self.seed_distance(u) * UNLIKE_FARTHER.powf(1.0 - super::super::similarity::score(self.mesh, f, u))
    }

    /// The region facet `t` is shut to the walk by (usize::MAX: it is no facet); None: it is open.
    fn taken(&self, t: usize) -> Option<usize> {
        match self.owner.map(|o| o.get(t).copied()) {
            None | Some(Some(usize::MAX)) => None,
            Some(o) => Some(o.unwrap_or(usize::MAX)),
        }
    }

    /// Whether the edge from `g` to its `k`-th neighbour is a barrier (ExplorerNg::barriers): no step is taken across it.
    fn barred(&self, g: usize, k: usize) -> bool {
        self.barriers.is_some_and(|b| b.shut(g, k))
    }

    /// Whether the neighbour across edge `k` of `g` may join at all: not shut by another region or a barrier, not degenerate, no sharp bend.
    fn open_edge(&self, g: usize, k: usize) -> bool {
        self.mesh.adjacency[g].get(k).is_some_and(|e| e.angle <= BEND_MAX) && self.open_to(g, k)
    }

    /// Whether the neighbour across edge `k` of `g` may be held by a surface: not shut by another region or a barrier, not degenerate.
    /// How sharply the edge bends is the surface's to judge (Walk::bent), not the two facets' alone: on a curve cut in
    /// uneven triangles an edge bends as far as its surface does there.
    fn open_to(&self, g: usize, k: usize) -> bool {
        let m = self.mesh;
        m.adjacency[g].get(k).is_some_and(|e| self.taken(e.neighbor).is_none() && !m.degenerate[e.neighbor]) && !self.barred(g, k)
    }

    fn record(&self, i: usize, change: Change, other: Option<usize>) {
        let h = &self.hyps[i];
        let (id, kind, bin, size) = (h.id, h.kind(), h.bin.len(), self.scout.region.len());
        self.watch.record_coarse(|| Event::ExploreHypothesis { id, kind, change, other, bin, size });
        self.record_bin(i);
        self.record_scout(None);
    }

    /// Scouting as it is now, for a full recording; `last`: the facet just scouted and the region's beside it.
    fn record_scout(&self, last: Option<(usize, usize)>) {
        self.watch.record_step(|| {
            let s = &self.scout;
            let waiting: HashSet<usize> = self.watch.watched(&s.frontier).map(|n| n.0.1).filter(|u| !s.inside.contains(u)).collect();
            Event::ExploreScouted {
                size: s.region.len(),
                area: s.area,
                most: SCOUT_MOST,
                last: last.map(|(facet, from)| Scouted {
                    facet,
                    from,
                    alike: super::super::similarity::score(self.mesh, from, facet),
                    cost: self.scout_cost(from, facet),
                }),
                waiting: waiting.len(),
                reach: self.watch.watched(&s.region).map(|&u| self.seed_distance(u)).fold(0.0, f64::max),
                tries: BIRTH_TRIES,
                kinds: KINDS
                    .iter()
                    .zip(&self.trials)
                    .enumerate()
                    .map(|(k, (&kind, t))| Sought {
                        kind,
                        at: t.at,
                        misfits: t.misfits,
                        pending: self.pending(k),
                        by: self.hyps.iter().find(|h| h.open() && h.kind() == kind).map(|h| h.id),
                    })
                    .collect(),
            }
        });
    }

    /// Hypothesis `i` as it is now, for a full recording (its bin's facets copied only when one is made).
    fn record_bin(&self, i: usize) {
        let Some(h) = self.hyps.get(i) else { return };
        self.watch.record_step(|| {
            let Roughness { degrees: rough, perimeters } = roughness(self.mesh, &h.bin, self.watch);
            let (score, base) = (self.candidate(i).score(), self.candidate(i).base());
            let (face_avg, face_max) = self.faces_of(i);
            Event::ExploreBin {
                id: h.id,
                surface: h.surface,
                proven: h.evidence.proven,
                starved: h.state == State::Starved,
                ended: h.state == State::Ended,
                facets: h.bin.clone(),
                area: h.area,
                noise: h.noise.degrees(),
                spread: h.spread.deviation(),
                span: h.spread.span(),
                rough,
                perimeters,
                score,
                base,
                face_avg,
                face_max,
                misses: h.failed.len(),
                followed: h.followed,
                born_with: h.born_with,
                fitted_at: h.fitted_at,
                certainty: h.certainty(),
                arc: h.evidence.seen.places().arc,
                taper: match h.evidence.seen {
                    Seen::Cone { taper, .. } => Some(taper),
                    _ => None,
                },
                n_eff: h.evidence.seen.places().n_eff,
                places: h.evidence.seen.places().count,
                deviation: h.dev,
                limit: self.hold_limit(i),
                fresh: h.fresh,
            }
        });
    }

    /// Why facet `n` joins hypothesis `i`'s bin, for a full recording: its cost, the least of the candidates', and its
    /// hold test's measures.
    fn admitted(&self, i: usize, n: &Near) {
        self.watch.record_step(|| {
            let bend = &n.bend;
            let h = &self.hyps[i];
            let u = n.facet;
            let (limit, tol) = (self.hold_limit(i), self.tol(h.kind()));
            let a = along(u, self.mesh, &h.surface, limit, self.face_tol);
            let mut noise = h.noise;
            noise.take(bend);
            let spread = h.spread.with(u, self.mesh, &h.surface);
            let held = Held {
                corner: corner_dist(u, self.mesh, &h.surface),
                limit,
                tol,
                edge: a.edge,
                lean: a.lean_past,
                centre: a.centre,
                centroid: h.surface.distance(self.mesh.centroids[u]),
                most: a.most,
                bend: bend.excess,
                bend_limit: h.noise.limit(bend),
                noise: noise.degrees(),
                spread: spread.deviation(),
                span: spread.span(),
            };
            Event::ExploreAdmitted {
                id: h.id,
                facet: u,
                from: n.from,
                weight: unlike_weight(h.certainty()),
                alike: n.alike,
                cost: self.cost(i, n),
                held,
            }
        });
    }

    /// Facet `n` joins hypothesis `i`'s bin.
    fn join(&mut self, i: usize, n: &Near) {
        self.admitted(i, n);
        let u = n.facet;
        let faces = self.hyps[i].facing.is_none() && side(u, self.mesh, &self.hyps[i].surface) != 0;
        let h = &mut self.hyps[i];
        if faces {
            h.facing = Some(u);
        }
        h.inside.insert(u);
        h.bin.push(u);
        h.area += self.mesh.areas[u];
        h.noise.take(&n.bend);
        h.spread = h.spread.with(u, self.mesh, &h.surface);
        h.fresh += 1;
        h.followed += 1;
        let measured = self.measure(i);
        let h = &self.hyps[i];
        let (id, fresh, misses, followed, area) = (h.id, h.fresh, h.failed.len(), h.followed, h.area);
        self.watch.record_step(|| Event::ExploreTally { id, facet: u, joined: true, fresh, misses, followed, area });
        if measured {
            self.record_bin(i);
        }
    }

    /// What hypothesis `i`'s bin shows of it (RFC 0003) measured on its bin and its surface as they are, its bin grown MEASURE_GROWTH times
    /// since it last was: no fit, the surface staying. Its hold limit follows, tighter or as it was. One highly
    /// likely can be no likelier, and is measured no more. Whether it
    /// was measured.
    fn measure(&mut self, i: usize) -> bool {
        let h = &self.hyps[i];
        let n = h.bin.len();
        let fixed = h.certainty() == Certainty::HighlyLikely;
        if fixed || (n as f64) < MEASURE_GROWTH * h.measured_at as f64 {
            return false;
        }
        self.measure_now(i);
        true
    }

    fn measure_now(&mut self, i: usize) {
        let h = &self.hyps[i];
        let (t0, n) = (self.watch.step_clock(), h.bin.len());
        let (now, cap) = (seen_in(&h.surface, &h.bin, self.mesh, self.base_limit(h.kind()), self.watch), self.hold_limit(i));
        self.watch.worked("what a grown bin shows of its surface measured", n, t0);
        let h = &mut self.hyps[i];
        (h.evidence.seen, h.measured_at, h.cap) = (now, n, cap);
    }

    /// Facet `u` joins the region scouted, its open neighbours offered to it.
    fn scouted(&mut self, u: usize) {
        self.scout.inside.insert(u);
        self.scout.region.push(u);
        self.scout.area += self.mesh.areas[u];
        for k in 0..self.mesh.adjacency[u].len() {
            let e = &self.mesh.adjacency[u][k];
            let v = e.neighbor;
            if self.scout.inside.contains(&v) {
                continue;
            }
            if !self.open_edge(u, k) {
                let why = match self.taken(v) {
                    Some(o) => Refused::Taken(o),
                    _ if self.mesh.degenerate[v] => Refused::Degenerate,
                    _ if self.barred(u, k) => Refused::Barrier,
                    _ => Refused::Bend(e.angle),
                };
                self.watch.record_step(|| Event::ExploreRefused { facet: v, from: u, why });
                continue;
            }
            self.scout.frontier.push(std::cmp::Reverse((self.scout_cost(u, v).to_bits(), v, u, e.angle.to_bits())));
        }
    }

    /// Whether kind `k` (KINDS' index) is still to be settled: not a misfit too many times, and no open hypothesis of it
    /// likely. One born on too few facets to tell its surface is tried again on more: a surer one takes its place (birth).
    fn pending(&self, k: usize) -> bool {
        self.trials[k].misfits < BIRTH_TRIES && !self.hyps.iter().any(|h| h.open() && h.kind() == KINDS[k] && h.certainty() >= Certainty::Likely)
    }

    /// Scouting: facets taken until `until` are scouted, or none is left.
    fn scouting(&mut self, until: usize) {
        let before = self.scout.region.len();
        if before >= until {
            return;
        }
        let t0 = self.watch.step_clock();
        while self.scout.region.len() < until && !self.watch.ticks(1) {
            let Some(std::cmp::Reverse((_, u, f, bend))) = self.scout.frontier.pop() else { break };
            if self.scout.inside.contains(&u) {
                continue;
            }
            self.watch.record_step(|| Event::ExploreReached { facet: u, from: f, bend: f64::from_bits(bend).max(0.0) });
            self.scouted(u);
            let size = self.scout.region.len();
            self.watch.record_step(|| Event::ExploreJoined { facet: u, size });
            self.record_scout(Some((u, f)));
        }
        let n = self.scout.region.len() - before;
        self.watch.worked("facets scouted, the nearest the seed and the most alike first", n, t0);
    }

    /// The facets a fit on `tris` is made on: themselves up to FIT_ON_FACETS, else a cloud sampled over them.
    fn fit_on(&self, tris: &[usize]) -> Vec<usize> {
        if tris.len() <= FIT_ON_FACETS {
            tris.to_vec()
        } else {
            let most = if tris.len() > 512 { 64 } else { 32 };
            Cloud::sample(self.mesh, tris, most, self.watch).facets
        }
    }

    /// Kind `kind` fitted on `tris` (on those fit_on gives, its starts searched for): the surface, whether it is proven
    /// (its profile and its largest arc seen), what the facets show of it and its deviation (both on every facet given,
    /// not only on those fitted on), when the facets show enough of the kind, it is plausible, it cuts no facet (shaped)
    /// and holds every facet (held): within the base reach (SHORT_REACH x the tolerance), or for a bin fitted again
    /// (`again`: its hypothesis's hold limit now) within the new fit's own hold limit, no wider than that (a bin takes
    /// its facets within its hypothesis's limit, past the base reach where it is not likely: held to the base reach its
    /// refit would never be taken).
    fn try_fit(&self, kind: Kind, tris: &[usize], again: Option<(f64, f64)>) -> Option<Fitted> {
        self.fit_tried(kind, tris, again, None, &|_| true)
    }

    /// try_fit, and for a bin grown round a surface `from` (its hypothesis's) that surface refined first, no search for
    /// starts: the bin's facets lie near it, and a search may settle on another surface than the one they grew on. The
    /// starts are searched for only where the refined surface does not hold the bin, or `keeps` refuses it. What does not
    /// depend on the surface (the facets fitted on, what they show of the kind) is found once for both.
    fn fit_tried(
        &self,
        kind: Kind,
        tris: &[usize],
        again: Option<(f64, f64)>,
        from: Option<&Surface>,
        keeps: &dyn Fn(&Fitted) -> bool,
    ) -> Option<Fitted> {
        let t0 = self.watch.step_clock();
        let on = self.fit_on(tris);
        if !self.enough(kind, tris) {
            return self.held(kind, tris, on.len(), Err(Rejected::TooFew), again, false, t0);
        }
        if let Some(s) = from {
            let refined = self.held(kind, tris, on.len(), self.shaped(kind, tris, &on, Some(s)), again, true, t0).filter(|f| keeps(f));
            if refined.is_some() || self.watch.stopped() {
                return refined;
            }
        }
        let t1 = self.watch.step_clock();
        self.held(kind, tris, on.len(), self.shaped(kind, tris, &on, None), again, false, t1).filter(|f| keeps(f))
    }

    /// Whether the facets `tris` show enough of `kind` to tell it, whatever surface of it is fitted; on all of them: a
    /// cloud sampled over them (past FIT_ON_FACETS) is scattered facets sharing no corner, no patch, and shows none of
    /// any curved kind's.
    fn enough(&self, kind: Kind, tris: &[usize]) -> bool {
        let t0 = self.watch.step_clock();
        let enough = enough_for(kind, tris, Shown::Patch, self.mesh, self.watch);
        self.watch.worked("what the facets show of the kind", tris.len(), t0);
        enough
    }

    /// try_fit for a birth, of kind `k` (KINDS' index) on the first `n` facets scouted. A wider round asks for the same
    /// again, the facets scouted being the same: its surface is found once (Walk::births), only held to the limit anew.
    fn try_birth(&mut self, k: usize, kind: Kind, n: usize, again: Option<(f64, f64)>) -> Option<Fitted> {
        let t0 = self.watch.step_clock();
        let tris = &self.scout.region[..n];
        let known = self.births.get(k).and_then(|b| b.iter().find(|b| b.0 == n)).map(|b| b.1);
        // all of them fitted on: no more are scouted than a fit is made on (FIT_ON_FACETS)
        let shaped = known.unwrap_or_else(|| if self.enough(kind, tris) { self.shaped(kind, tris, tris, None) } else { Err(Rejected::TooFew) });
        let fitted = self.held(kind, tris, n, shaped, again, false, t0);
        if let (None, Some(births)) = (known, self.births.get_mut(k)) {
            births.push((n, shaped));
        }
        fitted
    }

    /// The surface of `kind` the facets `tris` give by themselves, fitted on those of them in `on` (refined from `from`
    /// alone when given, fit_tried), whatever limit they are then held to; or why none is taken. The facets show enough
    /// of the kind (Walk::enough, asked first).
    fn shaped(&self, kind: Kind, tris: &[usize], on: &[usize], from: Option<&Surface>) -> Result<Shaped, Rejected> {
        let reach = self.base_limit(kind);
        // what is seen of it on every facet given, not only on those fitted on (a cloud of them past FIT_ON_FACETS)
        let begun = self.watch.step_clock();
        let fitted = match from {
            Some(s) => refit_region_why(kind, on, self.mesh, reach, s, self.watch),
            None => fit_region_why(kind, on, self.mesh, reach, self.watch),
        };
        let (ok, why) = match (&fitted, from.is_some()) {
            (Ok(_), false) => (true, "fitted"),
            (Ok(_), true) => (true, "refined from its surface"),
            (Err(r), false) => (false, r.why()),
            (Err(r), true) => (false, r.why_refined()),
        };
        self.watch.record_coarse(|| Event::Fitted { kind, on: on.len(), ok, why, took: (self.watch.step_clock() - begun).max(0.0) });
        let f = fitted?;
        let checked = self.watch.step_clock();
        let seen = if on.len() == tris.len() { f.seen } else { seen_in(&f.surface, tris, self.mesh, reach, self.watch) };
        let shaped = if !super::super::measurements::surface_plausible(&f.surface, self.mesh) {
            Err(Rejected::TooLarge)
        } else if !uncut(&f.surface, tris, self.mesh, self.watch) {
            Err(Rejected::CutsFacet)
        } else {
            // on every facet given, not only on those fitted on: the hold test (Walk::held) asks all of them to lie
            // within a few times this, which a cloud's deviation would understate
            let off = self.watch.watched(tris).map(|&u| corner_dist(u, self.mesh, &f.surface)).fold(0.0, f64::max);
            Ok(Shaped { surface: f.surface, seen, off })
        };
        self.watch.worked("the fit checked on its facets", tris.len(), checked);
        shaped
    }

    /// The surface `shaped` of the facets `tris` (fitted on `on` of them) as the walk takes it, when it holds every one of
    /// them (try_fit, `again` as there); `refined` from its hypothesis's surface (fit_tried), as its record tells; begun
    /// at `t0`.
    fn held(
        &self,
        kind: Kind,
        tris: &[usize],
        on: usize,
        shaped: Result<Shaped, Rejected>,
        again: Option<(f64, f64)>,
        refined: bool,
        t0: f64,
    ) -> Option<Fitted> {
        let out = shaped.and_then(|Shaped { surface, seen, off }| {
            let checked = self.watch.step_clock();
            // a plane's deviation at least the diagonal's tolerance (PREFLIGHT_DEV x the diagonal): an exact plane's
            // facets lie on it to their rounding, a zero deviation no measure of what it may hold (its limit, x
            // HOLD_TIMES, from that bar, not from nothing)
            let dev = if kind == Kind::Plane { off.max(super::super::measurements::PREFLIGHT_DEV * self.mesh.diagonal) } else { off };
            let reach = again.map_or(self.base_limit(kind), |(limit, wider)| self.hold_limit_of(kind, dev, wider).min(limit));
            // the farthest corner of them all lies `off`
            let holds = off <= reach && self.watch.watched(tris).all(|&u| along_miss(u, self.mesh, &surface, reach, self.face_tol).is_none());
            let fitted = if holds {
                Ok(Fitted { surface, evidence: Evidence { seen, proven: self.proven(&surface, tris) }, dev })
            } else {
                Err(Rejected::OffFacet)
            };
            self.watch.worked("the fit held to its limit on its facets", tris.len(), checked);
            fitted
        });
        let size = self.scout.region.len();
        self.watch.record_coarse(|| Event::ExploreFit {
            kind,
            size,
            on,
            far: shaped.map_or(0.0, |s| s.off / self.tol(kind)),
            away: 0,
            alive: out.is_ok(),
            why: match (&out, refined) {
                (Ok(f), false) if f.evidence.proven => "held, proven",
                (Ok(_), false) => "held, not proven",
                (Ok(f), true) if f.evidence.proven => "refined from its surface: held, proven",
                (Ok(_), true) => "refined from its surface: held, not proven",
                (Err(r), false) => r.why(),
                (Err(r), true) => r.why_refined(),
            },
            took: (self.watch.step_clock() - t0).max(0.0),
        });
        out.ok()
    }

    /// Whether `s`'s shape shows in `tris`: its profile circle and its largest arc (a plane always).
    fn proven(&self, s: &Surface, tris: &[usize]) -> bool {
        s.kind() == Kind::Plane || (profile_seen(s, tris, self.mesh, self.watch) && arcs_seen(s, tris, self.mesh, self.watch))
    }

    fn open_count(&self) -> usize {
        self.hyps.iter().filter(|h| h.open()).count()
    }

    fn end(&mut self, i: usize, change: Change, other: Option<usize>) {
        // ended first: its snapshot says so
        self.hyps[i].state = State::Ended;
        self.record(i, change, other);
        // another of its kind may be born on more facets scouted, unless a better surface took its facets
        let kind = self.hyps[i].kind();
        if let Some(trial) = KINDS.iter().position(|&k| k == kind).and_then(|k| self.trials.get_mut(k)) {
            trial.misfits = if change == Change::Dominated { BIRTH_TRIES } else { trial.misfits + 1 };
        }
        self.record_scout(None);
    }

    /// How the centroids of the facets `bin` lie off `s`.
    fn spread_of(&self, s: &Surface, bin: &[usize]) -> Spread {
        self.watch.watched(bin).fold(Spread::default(), |all, &t| all.with(t, self.mesh, s))
    }

    /// The noise of the facets `bin` on `s`.
    fn noise_of(&self, s: &Surface, bin: &[usize]) -> Autonoise {
        let mut charge = self.watch.charge("how a bin's facets lean off its surface");
        let leans = self.leans(s, bin);
        charge.set(super::super::watch::map_bytes(&leans));
        self.noise_by(bin, &leans)
    }

    /// How each of the facets `bin` leans off `s`.
    fn leans(&self, s: &Surface, bin: &[usize]) -> HashMap<usize, Lean> {
        self.watch.watched(bin).map(|&t| (t, Lean::of(t, self.mesh, s))).collect()
    }

    /// The noise of the facets `bin`, over every edge between two of them, as they lean off their surface.
    fn noise_by(&self, bin: &[usize], leans: &HashMap<usize, Lean>) -> Autonoise {
        let mut noise = Autonoise::new();
        for &f in self.watch.watched(bin) {
            let Some(own) = leans.get(&f) else { continue };
            for beside in self.mesh.adjacency[f].iter().filter(|e| e.neighbor > f).filter_map(|e| leans.get(&e.neighbor)) {
                noise.take(&own.bend(beside));
            }
        }
        noise
    }

    /// Of the facets `tris`, the seed first, a surface `s` was fitted on for a birth, those the seed reaches over edges that bend as
    /// it does (none of them a barrier), in their order, and their noise; None where that is less than half of them: no surface of the seed's.
    fn unbent(&self, s: &Surface, tris: &[usize]) -> Option<(Vec<usize>, Autonoise)> {
        // of the first facets scouted, a few hundred at most
        let mut leans = self.leans(s, tris);
        let noise = self.noise_by(tris, &leans);
        let (mut reached, mut next) = ([self.seed].into_iter().collect::<HashSet<_>>(), vec![self.seed]);
        while let Some(f) = next.pop().filter(|_| !self.watch.ticks(1)) {
            let Some(own) = leans.get(&f) else { continue };
            for (k, e) in self.mesh.adjacency[f].iter().enumerate() {
                let u = e.neighbor;
                let Some(beside) = leans.get(&u).filter(|_| !reached.contains(&u)) else { continue };
                if !self.barred(f, k) && noise.holds(&own.bend(beside)) {
                    reached.insert(u);
                    next.push(u);
                }
            }
        }
        if 2 * reached.len() < tris.len() {
            return None;
        }
        if reached.len() == tris.len() {
            return Some((tris.to_vec(), noise));
        }
        let bin: Vec<usize> = self.watch.watched(tris).copied().filter(|t| reached.contains(t)).collect();
        leans.retain(|t, _| reached.contains(t));
        let noise = self.noise_by(&bin, &leans);
        Some((bin, noise))
    }

    /// A hypothesis born of `fitted` on `bin`, its noise `noise`.
    fn born(&mut self, fitted: Fitted, bin: Vec<usize>, noise: Autonoise) {
        let Fitted { surface, evidence, dev } = fitted;
        let (id, n) = (self.hyps.len(), bin.len());
        self.hyps.push(Hypothesis {
            id,
            surface,
            evidence,
            inside: self.watch.watched(&bin).copied().collect(),
            facing: self.watch.watched(&bin).copied().find(|&u| side(u, self.mesh, &surface) != 0),
            area: self.watch.watched(&bin).map(|&u| self.mesh.areas[u]).sum(),
            noise,
            spread: self.spread_of(&surface, &bin),
            bin,
            fitted_at: n,
            turn_at: n,
            checked_at: n,
            born_with: n,
            measured_at: n,
            shed_at: 0,
            faced: 0,
            dev,
            cap: f64::INFINITY,
            wider: 1.0,
            followed: 0,
            failed: HashSet::default(),
            fresh: 0,
            unforked: false,
            state: State::Live,
            lies: Cell::default(),
        });
        self.record(id, Change::Born, None);
        if evidence.proven {
            self.record(id, Change::Proven, None);
        }
    }

    /// The first hypothesis: the seed's own plane, on the seed alone, whatever scouting finds. Exact with nothing to fit, it
    /// grows as any other does, over the seed's face where that is flat, however few its facets; only possible on
    /// the seed alone, and a likelier plane born of the facets scouted takes its place (birth).
    fn born_flat(&mut self) {
        phase(self.watch, PHASES[0], true);
        let (surface, bin) = (self.own_plane(), vec![self.seed]);
        let seen = seen_in(&surface, &bin, self.mesh, self.base_limit(Kind::Plane), self.watch);
        let dev = super::super::measurements::PREFLIGHT_DEV * self.mesh.diagonal;
        self.born(Fitted { surface, evidence: Evidence { seen, proven: true }, dev }, bin, Autonoise::new());
        phase(self.watch, PHASES[0], false);
    }

    /// Kind `k` (KINDS' index) settled: tried (birth) on the first facets scouted, more of them at each pass, until one of it is
    /// likely, or it is a misfit BIRTH_TRIES times, or it was tried on all of them.
    fn settle(&mut self, k: usize) {
        for pass in PASSES {
            if !self.pending(k) {
                return;
            }
            let size = self.scout.region.len().min(pass);
            if self.watch.stopped() || self.trials[k].at >= size {
                return;
            }
            phase(self.watch, PHASES[0], true);
            self.birth(k, size);
            self.record_scout(None);
            phase(self.watch, PHASES[0], false);
        }
    }

    /// Kind `k` tried on the first `size` facets scouted: on all of them, then on fewer from the seed on (those past an
    /// edge of its face let no surface hold them all), down to the fewest that show enough of it, CURVED_SEED at least
    /// (a plane too: a curve's facets are flat by twos, a plane on two of them no rival of it), or to as many as it was
    /// last tried on. With too few for it, it waits for more; holding none of them, it is a misfit once more. In the
    /// first round it is held to the base reach, in a wider one to its fit's own hold limit: a rough face's facets lie
    /// past the base reach however few they are.
    fn birth(&mut self, k: usize, size: usize) {
        let Some(&kind) = KINDS.get(k) else { return };
        let before = std::mem::replace(&mut self.trials[k].at, size);
        let again = (self.round_cap > ROUND_WIDER).then(|| (self.most_limit(kind), 1.0));
        let least = CURVED_SEED;
        let (mut n, mut enough, mut found) = (size, false, None);
        while n >= least.min(size) && n > 0 && !self.watch.ticks(1) {
            let tris = self.scout.region[..n].to_vec();
            if !enough_for(kind, &tris, Shown::Patch, self.mesh, self.watch) {
                break;
            }
            enough = true;
            found = self.try_birth(k, kind, n, again).map(|f| (f, tris));
            if found.is_some() || n <= least {
                break;
            }
            n = ((n as f64 * BIRTH_SHRINK) as usize).max(least);
            if n <= before {
                break;
            }
        }
        // one of its kind open and unsure: the new one in its place when likelier
        let old = self.hyps.iter().position(|h| h.open() && h.kind() == kind);
        let likelier = |f: &Fitted| old.and_then(|i| self.hyps.get(i)).is_none_or(|h| f.certainty() > h.certainty());
        match found.filter(|(f, _)| likelier(f)).and_then(|(f, tris)| self.unbent(&f.surface, &tris).map(|(bin, noise)| (f, bin, noise))) {
            Some((fitted, bin, noise)) => {
                self.born(fitted, bin, noise);
                if let (Some(i), Some(id)) = (old, self.hyps.last().map(|h| h.id)) {
                    self.end(i, Change::Dominated, Some(id));
                    self.trials[k].misfits = 0;
                }
            }
            None if enough => self.trials[k].misfits += 1,
            None => {}
        }
    }

    /// An unproven hypothesis whose bin changed since it was last checked, checked again on its bin.
    fn prove(&mut self, i: usize) {
        let h = &self.hyps[i];
        if h.evidence.proven || !h.open() || h.checked_at == h.bin.len() {
            return;
        }
        let t0 = self.watch.step_clock();
        let proven = self.proven(&h.surface, &h.bin);
        self.watch.worked("a hypothesis's proof looked for in its bin", h.bin.len(), t0);
        let h = &mut self.hyps[i];
        h.checked_at = h.bin.len();
        if proven {
            h.evidence.proven = true;
            self.record(i, Change::Proven, None);
        }
    }

    /// Hypothesis `i` fitted again on its bin, its hold limit at most `limit` and `wider` times what the fit gives: None where
    /// no surface holds the bin, or it was proven and is no longer. Refined from its surface first, its bin grown round
    /// it; searched afresh only where that is not taken (fit_tried).
    fn refitted(&self, i: usize, limit: f64, wider: f64) -> Option<Fitted> {
        let h = &self.hyps[i];
        let keeps = |f: &Fitted| f.evidence.proven || !h.evidence.proven;
        self.fit_tried(h.kind(), &h.bin, Some((limit, wider)), Some(&h.surface), &keeps)
    }

    /// Hypothesis `i`, grown and with facets left to take, fitted again in place, its limit tighter or as it was; no such
    /// fit, it goes on as it is.
    fn refit(&mut self, i: usize) {
        let (cap, wider) = (self.hold_limit(i), self.hyps[i].wider);
        let fitted = self.refitted(i, cap, wider);
        if self.watch.stopped() {
            return;
        }
        let Some(f) = fitted else {
            self.hyps[i].fresh = 0;
            self.record(i, Change::RefitRefused, None);
            return;
        };
        let noise = self.noise_of(&f.surface, &self.hyps[i].bin);
        let spread = self.spread_of(&f.surface, &self.hyps[i].bin);
        let h = &mut self.hyps[i];
        (h.noise, h.spread) = (noise, spread);
        let (n, was_proven) = (h.bin.len(), h.evidence.proven);
        (h.surface, h.evidence, h.dev, h.cap) = (f.surface, f.evidence, f.dev, cap);
        (h.measured_at, h.fitted_at, h.checked_at, h.shed_at, h.faced, h.fresh) = (n, n, n, 0, 0, 0);
        h.failed.clear();
        h.lies.take();
        self.record(i, Change::Refitted, None);
        if f.evidence.proven && !was_proven {
            self.record(i, Change::Proven, None);
        }
    }

    /// A fork of hypothesis `i`, finished: on its bin, its hold limit FORK_WIDER times as wide, its surface fitted on all of
    /// the bin (as it was where no such fit is taken). Its index.
    fn fork(&mut self, i: usize) -> usize {
        let wider = FORK_WIDER * self.hyps[i].wider;
        let cap = (FORK_WIDER * self.hold_limit(i)).min(self.most_limit(self.hyps[i].kind()));
        // nothing joined since its fit: the same again
        let fitted = if self.hyps[i].fitted_at < self.hyps[i].bin.len() { self.refitted(i, cap, wider) } else { None };
        let (id, h) = (self.hyps.len(), &self.hyps[i]);
        let (n, was_proven) = (h.bin.len(), h.evidence.proven);
        let f = fitted.unwrap_or(Fitted { surface: h.surface, evidence: h.evidence, dev: h.dev });
        let next = Hypothesis {
            id,
            surface: f.surface,
            evidence: f.evidence,
            inside: h.inside.clone(),
            facing: h.facing,
            bin: h.bin.clone(),
            area: h.area,
            noise: if fitted.is_some() { self.noise_of(&f.surface, &h.bin) } else { h.noise },
            spread: if fitted.is_some() { self.spread_of(&f.surface, &h.bin) } else { h.spread },
            fitted_at: if fitted.is_some() { n } else { h.fitted_at },
            turn_at: n,
            checked_at: n,
            born_with: h.born_with,
            measured_at: n,
            shed_at: 0,
            faced: 0,
            dev: f.dev,
            cap,
            wider,
            followed: h.followed,
            failed: HashSet::default(),
            fresh: 0,
            unforked: false,
            state: State::Live,
            lies: if fitted.is_some() { Cell::default() } else { h.lies.clone() },
        };
        self.hyps.push(next);
        self.record(id, Change::Forked, Some(i));
        if f.evidence.proven && !was_proven {
            self.record(id, Change::Proven, None);
        }
        id
    }

    /// Whether fork `i`, finished, gained less than it gave up against `parent`, which it was forked from: its area grown by a
    /// smaller factor than how far off it lies (Walk::off). Its wider limit then let in faces beside its own, or bent it.
    fn outweighed(&self, i: usize, parent: usize) -> bool {
        self.hyps[i].area * self.off(parent) < self.hyps[parent].area * self.off(i)
    }

    /// How far hypothesis `i`'s farthest corner lies off its surface (model units), at least its kind's tolerance: nearer is
    /// the mesh's rounding.
    fn off(&self, i: usize) -> f64 {
        let h = &self.hyps[i];
        self.tol(h.kind()).max(self.lies(h).corner)
    }

    /// How hypothesis `h`'s bin lies off its surface, the facets that joined since it was last asked read now.
    fn lies(&self, h: &Hypothesis) -> Lies {
        let l = self.lie_on(h.lies.get(), &h.surface, &h.bin);
        // stopped: read in part, and the walk's result is none
        if !self.watch.stopped() {
            h.lies.set(l);
        }
        l
    }

    /// How the facets `tris` lie off `s`, read on from `l`, those of them read before.
    fn lie_on(&self, mut l: Lies, s: &Surface, tris: &[usize]) -> Lies {
        for &u in self.watch.watched(tris.get(l.facets..).unwrap_or(&[])) {
            let d = face_distances(u, self.mesh, s);
            let corner = d[0].max(d[2]).max(d[4]);
            let face = d.into_iter().fold(0.0, f64::max);
            (l.corner, l.face, l.faces) = (l.corner.max(corner), l.face.max(face), l.faces + face);
            if let FaceTol::ChordAtLeast(f) = self.face_tol {
                for k in 0..3 {
                    // a sag only takes off: no farther than the farthest, or than it may lie, without
                    let mid = d[2 * k + 1];
                    if mid > l.past_sag.max(f) {
                        let (a, b) = (self.mesh.corner(u, k), self.mesh.corner(u, (k + 1) % 3));
                        l.past_sag = l.past_sag.max(mid - chord_sag(s, a, b, self.mesh.rounding));
                    }
                }
            }
            l.facets += 1;
        }
        l
    }

    /// The least the spread of `facets` facets on a surface of `kind` counts as (model units): what single-precision corners are
    /// rounded by (Walk::rounding), so that an exact surface is told from one merely within the tolerance. No more
    /// facets than the kind has free parameters tell nothing of it, one of them passing evenly by almost any: the tolerance,
    /// never less than the rounding (no measure from the corners is known closer, and corners far from the origin are
    /// rounded by more than the tolerance).
    fn least_spread(&self, kind: Kind, facets: usize) -> f64 {
        if facets > free_parameters(kind) { self.rounding() } else { self.tol(kind).max(self.rounding()) }
    }

    /// How closely a corner is known (model units, Mesh::rounding): f32::EPSILON of the largest coordinate. No distance
    /// measured from the corners is known closer.
    fn rounding(&self) -> f64 {
        self.mesh.rounding
    }

    /// The face distances (measurements::face_distance: each facet's farthest corner or edge midpoint) of hypothesis `i`'s
    /// facets from its surface: their average and the largest (model units; none held: nothing).
    fn faces_of(&self, i: usize) -> (f64, f64) {
        let Some(h) = self.hyps.get(i) else { return (0.0, 0.0) };
        let l = self.lies(h);
        (l.faces / h.bin.len().max(1) as f64, l.face)
    }

    /// How far facets that lie off a surface as `l` says stray from it past what the face tolerance lets a chord sag, and
    /// that tolerance (painting::Settings::face_tol): with one given, a facet's farthest point
    /// (measurements::face_distance) against it, at least the point tolerance; with the least read from the bends, an
    /// edge's midpoint past its chord's own sag on the surface (measurements::chord_sag: a curve cut coarsely sags far,
    /// as it should) against that least (`true`: so). None where each chord is held to its own sag alone.
    fn face_off(&self, l: &Lies) -> Option<(f64, f64, bool)> {
        match self.face_tol {
            FaceTol::Within(f) => Some((l.face, f.max(self.mesh.exact()), false)),
            FaceTol::ChordAtLeast(f) => Some((l.past_sag, f, true)),
            FaceTol::Chord => None,
        }
    }

    /// Hypothesis `i` as it is compared with others.
    fn candidate(&self, i: usize) -> Candidate {
        let h = &self.hyps[i];
        let least = self.least_spread(h.kind(), h.bin.len());
        // how far off it the farthest corner of the facets it holds now lies: its fit's deviation was measured on those it
        // was fitted on, and a plane's is never less than the diagonal's tolerance
        let far = self.lies(h).corner;
        let (spread, deviation, face) = (h.spread.deviation().max(least), far.max(least), self.faces_of(i).0.max(least));
        let (kind, facets, unit) = (h.kind(), h.bin.len(), self.mesh.exact());
        let rounding = self.rounding();
        Candidate { id: h.id, kind, proven: h.evidence.proven, certainty: h.certainty(), deviation, spread, face, facets, unit, rounding }
    }

    /// The hypothesis of `kind` followed along its surface: grown on it as it is (grow), then fitted again in place, until
    /// nothing is left within its hold limit; then a fork of it goes on with a wider one, while the round lets it be wider,
    /// until one is rejected, its area grown less than how far off it lies (outweighed): the one before it stands.
    /// One finished in the round before goes on as a fork too.
    fn follow(&mut self, kind: Kind) {
        let Some(mut i) = self.hyps.iter().rposition(|h| h.open() && h.kind() == kind) else { return };
        let mut charge = self.watch.charge("following's bins");
        let mut from = None;
        while !self.watch.ticks(1) {
            if self.hyps[i].state != State::Live {
                // a fork finished: kept only where it was worth its wider limit
                if let Some(parent) = from.filter(|&p| self.outweighed(i, p)) {
                    self.hyps[parent].unforked = true;
                    self.hyps[i].state = State::Ended;
                    self.record(i, Change::ForkRejected, Some(parent));
                    return;
                }
                if self.hyps[i].unforked || !(self.hold_limit(i) < self.most_limit(kind)) {
                    return;
                }
                (from, i) = (Some(i), self.fork(i));
            }
            let (t0, size) = (self.watch.step_clock(), self.hyps[i].bin.len());
            let bins: usize = self.hyps.iter().map(|h| h.bin.len() + h.failed.len()).sum();
            self.grow(i, &mut |n| charge.set((2 * bins + n) * (std::mem::size_of::<Near>() + 3 * std::mem::size_of::<usize>())));
            self.watch.worked("a hypothesis grown by its surface", self.hyps[i].bin.len() - size, t0);
            if self.watch.stopped() {
                return;
            }
            if self.hyps[i].state == State::Live {
                self.refit(i);
            }
        }
    }

    /// Hypothesis `i` grown on its surface as it is, no fit: of the open neighbours of its bin it holds, the one costing
    /// least first (Walk::cost), its own open neighbours then offered as well, until none is left (starved: done growing on
    /// it) or its bin is REFIT_GROWTH x what it was as its last turn ended. The costs change with how likely it is as the bin grows: reckoned again each time it is
    /// measured. `held`: told how many candidates are held, true to stop.
    fn grow(&mut self, i: usize, held: &mut dyn FnMut(usize) -> bool) {
        let mut near = self.near_of(i);
        let most = (REFIT_GROWTH * self.hyps[i].turn_at.max(1) as f64).ceil() as usize;
        loop {
            let h = &self.hyps[i];
            if self.watch.ticks(1) || held(near.all.len()) {
                return;
            }
            if h.bin.len() >= most {
                self.hyps[i].turn_at = h.bin.len();
                return;
            }
            let Some(next) = near.order.pop().and_then(|n| near.all.get(n.0.2).copied()) else {
                // grown since its last turn: fitted again first, its surface on the whole bin may hold more
                if h.bin.len() > h.turn_at {
                    self.hyps[i].turn_at = h.bin.len();
                    return;
                }
                // what its whole bin shows of it, as it is compared
                if h.measured_at != h.bin.len() {
                    self.measure_now(i);
                }
                (self.hyps[i].state, self.hyps[i].fresh) = (State::Starved, 0);
                self.record(i, Change::Starved, None);
                return;
            };
            if h.inside.contains(&next.facet) {
                continue;
            }
            let measured = h.measured_at;
            // asked again: the noise has moved since it was offered, the surface has not
            if self.bent(i, next.facet, &next.bend) {
                continue;
            }
            self.join(i, &next);
            self.near_of_into(i, next.facet, &mut near);
            if self.hyps[i].measured_at != measured {
                self.reckon(i, &mut near);
            }
        }
    }

    /// What candidate `n` costs hypothesis `i`: how far off its surface it lies, in its hold limit, and how unlike the
    /// bin's facet beside it it is, the more the less likely the surface (unlike_weight): a surface barely fixed is no reason
    /// alone to step onto another faceting first, a certain one is. It orders them only: whether one joins is its hold
    /// test's to say.
    fn cost(&self, i: usize, n: &Near) -> f64 {
        n.off / self.hold_limit(i) + unlike_weight(self.hyps[i].certainty()) * (1.0 - n.alike)
    }

    fn offer(&self, i: usize, n: Near, near: &mut Candidates) {
        near.order.push(std::cmp::Reverse((self.cost(i, &n).max(0.0).to_bits(), n.facet, near.all.len())));
        near.all.push(n);
    }

    /// The candidates' costs reckoned again for hypothesis `i` as it is now: those joined since dropped, and those its
    /// limit, tighter, no longer takes.
    fn reckon(&mut self, i: usize, near: &mut Candidates) {
        let was = std::mem::take(near);
        for n in self.watch.watched(was.all) {
            if !self.hyps[i].inside.contains(&n.facet) && !self.hyps[i].failed.contains(&n.facet) && !self.missed(i, n.facet, n.off) {
                self.offer(i, n, near);
            }
        }
    }

    /// The candidates of hypothesis `i`'s following: the open neighbours of its bin its surface holds.
    fn near_of(&mut self, i: usize) -> Candidates {
        let mut near = Candidates::default();
        let t0 = self.watch.step_clock();
        let n = self.hyps[i].bin.len();
        for k in self.watch.indices(n) {
            let f = self.hyps[i].bin[k];
            self.near_of_into(i, f, &mut near);
        }
        self.watch.worked("the neighbours of a bin its surface holds gathered", n, t0);
        near
    }

    /// Facet `f`'s open neighbours hypothesis `i`'s surface holds, onto `near`; those it does not, tested once for each
    /// surface it takes (Hypothesis::failed). However sharply the edge bends, facet against facet: on a curve cut in uneven
    /// triangles an edge bends as far as its surface does there, so whether the two bend as the surface does decides
    /// (Walk::bent). Only a neighbour facing no other side of the surface than the region lies on (Hypothesis::facing): one
    /// facing the other way bends across their edge as the surface does, folded back onto it, and is the back of a sheet or the
    /// face of another body lying on it. The region's side, not `f`'s: a facet standing across the surface faces neither, and
    /// would let a facet of either through.
    fn near_of_into(&mut self, i: usize, f: usize, near: &mut Candidates) {
        // how `f` leans off the surface, and the side the region lies on: asked once for all its neighbours, if for any
        let (mut leaning, mut region_side) = (None, None);
        for k in 0..self.mesh.adjacency[f].len() {
            let u = self.mesh.adjacency[f][k].neighbor;
            let h = &self.hyps[i];
            if h.inside.contains(&u) || h.failed.contains(&u) || !self.open_to(f, k) {
                continue;
            }
            let off = corner_dist(u, self.mesh, &h.surface);
            if self.missed(i, u, off) {
                continue;
            }
            // across this edge only: it may join from another
            let (m, s) = (self.mesh, &self.hyps[i].surface);
            let beside = Lean::of(u, m, s);
            let bend = leaning.get_or_insert_with(|| Lean::of(f, m, s)).bend(&beside);
            if self.bent(i, u, &bend) {
                continue;
            }
            // asked last, of what the surface holds alone
            let h = &self.hyps[i];
            if *region_side.get_or_insert_with(|| h.facing.map_or(0, |a| side(a, m, &h.surface))) * beside.side() < 0 {
                self.told_missed(i, u, Missed::Side);
                continue;
            }
            let alike = super::super::similarity::score(self.mesh, f, u).clamp(0.0, 1.0);
            self.offer(i, Near { facet: u, from: f, alike, off, bend }, near);
        }
    }

    /// Whether facet `u` bends otherwise than hypothesis `i`'s surface against a facet of its bin (`bend`) by more than its noise
    /// allows now: told why.
    fn bent(&self, i: usize, u: usize, bend: &Bend) -> bool {
        let h = &self.hyps[i];
        if h.noise.holds(bend) {
            return false;
        }
        let why = Missed::Bend { by: bend.excess, limit: h.noise.limit(bend) };
        self.told_missed(i, u, why);
        true
    }

    /// Whether hypothesis `i`'s surface does not hold facet `u`, beside its bin, within its hold limit: told why, and
    /// remembered until it takes another surface (Hypothesis::failed; its limit only tightens).
    /// `corner`: how far its farthest corner lies off it.
    fn missed(&mut self, i: usize, u: usize, corner: f64) -> bool {
        let Some(why) = self.miss(u, &self.hyps[i].surface, corner, self.hold_limit(i)) else { return false };
        self.told_missed(i, u, why);
        self.hyps[i].failed.insert(u);
        true
    }

    /// Told to the recorder: facet `u` is not held by hypothesis `i`, and why.
    fn told_missed(&self, i: usize, u: usize, why: Missed) {
        self.watch.record_step(|| {
            let h = &self.hyps[i];
            let centroid = h.surface.distance(self.mesh.centroids[u]);
            Event::ExploreMissed { facet: u, id: h.id, why, limit: self.hold_limit_tols(i), centroid, tol: self.tol(h.kind()) }
        });
    }

    /// Told to the recorder: a step of the choice among the hypotheses.
    fn deciding(&self, step: impl FnOnce() -> Deciding) {
        self.watch.record_step(|| Event::ExploreDeciding(step()));
    }

    /// The facets of hypothesis `i`'s bin that are none of its surface's though their corners lie on it, a flat's across the
    /// end of a curve above all. The bin itself says what its own are like: those facing the surface about as closely as its
    /// middle facet does are surely its own (FACING_TIMES), and the farthest of them off it by the face distance
    /// (measurements::face_distance) is how far off any of its facets lies. One facing off it more than those, by more than
    /// the mesh's rounding may turn it, and lying clearly farther off (CHORD_SAG_MARGIN), is an outlier, and so is one beside an outlier facing off as much,
    /// however near: the thinnest facets of a flat, along its rim, lie as near as the surface's own. Not asked of a plane.
    fn outliers(&self, i: usize) -> Vec<usize> {
        let h = &self.hyps[i];
        let mut charge = self.watch.charge("a hypothesis's outliers");
        charge.set(2 * h.bin.len() * std::mem::size_of::<f64>());
        let off: Vec<f64> = self.watch.watched(&h.bin).map(|&u| faces_off(u, self.mesh, &h.surface)).collect();
        if self.watch.stopped() {
            return Vec::new();
        }
        let mut order = off.clone();
        let (_, &mut middle, _) = order.select_nth_unstable_by(off.len() / 2, f64::total_cmp);
        let most = FACING_TIMES * middle + CHORD_LEAN_SLACK;
        let far = |u: usize| face_distance(u, self.mesh, &h.surface);
        let own = |&(&u, &off): &(&usize, &f64)| off <= most + turned_by_rounding(u, self.mesh);
        let reach = self.watch.watched(h.bin.iter().zip(&off)).filter(own).map(|(&u, _)| far(u)).fold(self.mesh.rounding, f64::max);
        let mut doubted: HashSet<usize> = self.watch.watched(h.bin.iter().zip(&off)).filter(|f| !own(f)).map(|(&u, _)| u).collect();
        let mut out: Vec<usize> =
            self.watch.watched(&h.bin).copied().filter(|&u| doubted.contains(&u) && far(u) > CHORD_SAG_MARGIN * reach).collect();
        for u in self.watch.watched(&out) {
            doubted.remove(u);
        }
        let mut next = out.clone();
        while let Some(f) = next.pop().filter(|_| !self.watch.ticks(1)) {
            for e in &self.mesh.adjacency[f] {
                if doubted.remove(&e.neighbor) {
                    out.push(e.neighbor);
                    next.push(e.neighbor);
                }
            }
        }
        out
    }

    /// Hypothesis `i` rid of its outliers, and of what the seed no longer reaches without them; ended where the seed is one.
    fn shed(&mut self, i: usize) {
        if self.hyps[i].shed_at == self.hyps[i].bin.len() {
            return;
        }
        let n = self.hyps[i].bin.len();
        self.hyps[i].shed_at = n;
        // most bins hold no doubtful facet: told from those that joined since, at a corner of each
        let h = &self.hyps[i];
        if h.kind() == Kind::Plane || self.watch.watched(&h.bin[h.faced.min(n)..]).all(|&u| faces_along(u, self.mesh, &h.surface, SURELY_ALONG)) {
            self.hyps[i].faced = n;
            return;
        }
        let out = self.outliers(i);
        if out.is_empty() || self.watch.stopped() {
            return;
        }
        if out.contains(&self.seed) {
            self.end(i, Change::Refuted, None);
            return;
        }
        let mut left = std::mem::take(&mut self.hyps[i].inside);
        for u in self.watch.watched(&out) {
            left.remove(u);
        }
        let (mut reached, mut next) = ([self.seed].into_iter().collect::<HashSet<_>>(), vec![self.seed]);
        while let Some(f) = next.pop().filter(|_| !self.watch.ticks(1)) {
            for (k, e) in self.mesh.adjacency[f].iter().enumerate() {
                if left.contains(&e.neighbor) && !self.barred(f, k) && reached.insert(e.neighbor) {
                    next.push(e.neighbor);
                }
            }
        }
        let bin: Vec<usize> = self.watch.watched(&self.hyps[i].bin).copied().filter(|u| reached.contains(u)).collect();
        let surface = self.hyps[i].surface;
        let (noise, spread) = (self.noise_of(&surface, &bin), self.spread_of(&surface, &bin));
        let area = self.watch.watched(&bin).map(|&u| self.mesh.areas[u]).sum();
        let facing = self.watch.watched(&bin).copied().find(|&u| side(u, self.mesh, &surface) != 0);
        let n = bin.len();
        let h = &mut self.hyps[i];
        (h.bin, h.inside, h.noise, h.spread, h.area, h.facing) = (bin, reached, noise, spread, area, facing);
        (h.turn_at, h.fitted_at, h.shed_at, h.faced) = (h.turn_at.min(n), h.fitted_at.min(n), n, 0);
        h.failed.extend(out);
        // read facet by facet, those shed among them
        h.lies.take();
        self.measure_now(i);
    }

    /// The hypotheses open as they are compared, the unproven looked at again; `last`: at the walk's end.
    fn candidates(&mut self, last: bool) -> Vec<Candidate> {
        self.deciding(|| Deciding::Begun { open: self.open_count(), last, limit: self.round_cap * self.mesh.exact() });
        let mut cands = Vec::new();
        for i in 0..self.hyps.len() {
            if self.hyps[i].open() {
                self.shed(i);
            }
            self.prove(i);
            if self.hyps[i].open() {
                let c = self.candidate(i);
                let (least, score, base) = (self.least_spread(c.kind, c.facets), c.score(), c.base());
                let Candidate { id, kind, proven, certainty, deviation, spread, face, facets, .. } = c;
                self.deciding(|| Deciding::Weighed { id, kind, certainty, proven, deviation, spread, face, least, facets, score, base });
                // a facet straying farther off it than the face tolerance lets it anywhere: no competitor
                if let Some((most, limit, past_sag)) = self.face_off(&self.lies(&self.hyps[i])).filter(|&(most, limit, _)| most > limit) {
                    self.deciding(|| Deciding::FaceOff { id, most, limit, past_sag });
                    continue;
                }
                // nor, where asked for, one that comes to a point among them
                if self.smooth && pointed(&self.hyps[i].surface, &self.hyps[i].bin, self.mesh, self.watch) {
                    self.deciding(|| Deciding::Pointed { id });
                    continue;
                }
                cands.push(c);
            }
        }
        cands
    }

    /// Whether the best hypothesis, every kind having had its turn, is the clear winner, those of the next round lying at
    /// least `least` off their facets (model units): proven, every one of the first CLEAR_FACETS facets scouted
    /// in its bin, and one so far off needing that many facets to lie as near for each (Walk::off: how evenly its facets would
    /// lie is not known of a surface not found yet, how far off they would is).
    fn clear(&mut self, least: f64) -> bool {
        phase(self.watch, PHASES[2], true);
        let cands = self.candidates(false);
        let clear = best_candidate(&cands, self.watch).and_then(|k| cands.get(k)).is_some_and(|c| {
            let first = || self.scout.region.iter().take(CLEAR_FACETS);
            let missing = || first().copied().find(|u| !self.hyps.get(c.id).is_some_and(|h| h.inside.contains(u)));
            let tests: [&dyn Fn() -> ClearTest; 3] =
                [&|| ClearTest::Proven, &|| ClearTest::Rivals { needs: least * c.facets as f64 / self.off(c.id), least: CLEAR_FACETS }, &|| {
                    ClearTest::Scouted { of: first().count(), missing: missing() }
                }];
            tests.into_iter().all(|test| {
                let test = test();
                let passed = c.passes(&test);
                self.deciding(|| Deciding::Tested { id: c.id, test, passed });
                passed
            })
        });
        phase(self.watch, PHASES[2], false);
        clear
    }

    /// `kind` settled in a round, on the facets scouted. `again`: a round after the first, where a kind with none open is
    /// tried afresh.
    fn births(&mut self, kind: Kind, again: bool) {
        self.watch.record_coarse(|| {
            let held = |u: &usize| self.hyps.iter().any(|h| h.open() && h.inside.contains(u));
            let orphans = self.scout.region.iter().filter(|u| !held(u)).count();
            Event::ExploreCheckpoint { size: self.scout.region.len(), live: self.open_count(), orphans }
        });
        // each open hypothesis as it is since the last one
        for i in 0..self.hyps.len() {
            if self.hyps[i].open() {
                self.record_bin(i);
            }
        }
        let Some(k) = KINDS.iter().position(|&x| x == kind) else { return };
        // the seed's own plane, still unsure, is none of those born of the facets scouted
        let counts = |h: &Hypothesis| h.born_with > 1 || h.certainty() >= Certainty::Likely;
        if again && !self.hyps.iter().any(|h| h.open() && h.kind() == kind && counts(h)) {
            self.trials[k] = Trial::default();
        }
        self.settle(k);
    }

    /// The memory the hypotheses and scouting hold, in bytes: a facet in a list, in a set, and the frontiers' steps.
    fn held_bytes(&self) -> usize {
        let held = self.scout.region.len() + self.hyps.iter().map(|h| h.bin.len() + h.failed.len()).sum::<usize>();
        held * 3 * std::mem::size_of::<usize>() + self.scout.frontier.len() * 4 * std::mem::size_of::<usize>()
    }

    /// The rounds: in each every kind is settled, then every one followed, the cheapest first, with no hold limit past the
    /// round's (ROUND_WIDER x the tolerance in the first, as many times wider in each after, up to the widest); until there
    /// is a clear winner, those of the next round lying farther off than this one's limit.
    fn rounds(&mut self) {
        let tol = self.mesh.exact();
        let mut charge = self.watch.charge("exploring's hypotheses");
        let mut again = false;
        while !self.watch.ticks(1) {
            for kind in CHEAPEST {
                self.births(kind, again);
                if charge.set(self.held_bytes()) || self.watch.stopped() {
                    return;
                }
            }
            for kind in CHEAPEST {
                phase(self.watch, PHASES[1], true);
                self.follow(kind);
                phase(self.watch, PHASES[1], false);
                if charge.set(self.held_bytes()) || self.watch.stopped() {
                    return;
                }
            }
            let least = self.round_cap * tol;
            // a limit that is no length (the tolerance none, or not a number) grows no wider round by round: the last round
            let widest = !(least > 0.0 && least < self.widest());
            let clear = !widest && self.clear(least);
            let wider = ROUND_WIDER * self.round_cap;
            self.deciding(|| Deciding::RoundOver { clear, next: (!widest && !clear).then(|| (wider * tol).min(self.widest())) });
            if widest || clear {
                return;
            }
            (self.round_cap, again) = (wider, true);
        }
    }

    /// The walk, then its winner's surface and facets.
    fn run(&mut self) -> (Surface, Vec<usize>) {
        let t = self.seed;
        self.watch.record_coarse(|| Event::ExploreBegun { seed: t });
        self.scouted(t);
        self.record_scout(None);
        self.born_flat();
        self.scouting(SCOUT_MOST);
        self.rounds();
        let (surface, facets) = if self.watch.stopped() { (self.own_plane(), vec![t]) } else { self.winner() };
        let grown = self.scout.region.len();
        self.watch.record_coarse(|| Event::ExploreEnded { seed: t, kind: surface.kind(), facets: facets.len(), grown });
        (surface, facets)
    }

    fn own_plane(&self) -> Surface {
        let t = self.seed;
        Surface::Plane { origin: self.mesh.centroids[t], normal: self.mesh.normals[t] }
    }

    /// Hypothesis `i` fitted once more on its bin, as it won. Its starts are searched for anew, so its surface may come to
    /// a point among the facets where the hypothesis's own does not: None then too, where none such may win.
    fn last_fit(&self, i: usize) -> Option<Fitted> {
        let h = self.hyps.get(i)?;
        self.try_fit(h.kind(), &h.bin, None).filter(|f| !self.smooth || !pointed(&f.surface, &h.bin, self.mesh, self.watch))
    }

    /// The winner (see [`ExplorerNg`]): its surface, fitted once more on its bin, and its bin, sorted. None
    /// won: a plane on the first facets scouted.
    fn winner(&mut self) -> (Surface, Vec<usize>) {
        let t0 = self.watch.step_clock();
        let cands = self.candidates(true);
        let best = best_candidate(&cands, self.watch).and_then(|k| cands.get(k));
        self.watch.worked("the hypotheses open at the end compared", cands.len(), t0);
        if let Some(&Candidate { id: i, .. }) = best {
            let fitted = self.last_fit(i);
            let mut facets = self.hyps[i].bin.clone();
            self.deciding(|| Deciding::LastFit { id: i, taken: fitted.is_some() });
            let surface = fitted.map_or(self.hyps[i].surface, |f| f.surface);
            self.record(i, Change::Won, None);
            facets.sort_unstable();
            return (surface, facets);
        }
        // none: a plane on fewer facets, down to the facet's own
        let n = CURVED_SEED.min(self.scout.region.len());
        for n in (2..=n).rev() {
            let tris: Vec<usize> = self.scout.region[..n].to_vec();
            if let Some(f) = self.try_fit(Kind::Plane, &tris, None) {
                self.deciding(|| Deciding::NoWinner { facets: n });
                let mut facets = tris;
                facets.sort_unstable();
                return (f.surface, facets);
            }
        }
        self.deciding(|| Deciding::NoWinner { facets: 1 });
        (self.own_plane(), vec![self.seed])
    }
}

/// A hypothesis open at the walk's end, as the winner is chosen among them: its kind, whether it is proven (or proves
/// on its bin), how likely it is, how unevenly its bin's facets lie off it and how many they are.
#[derive(Clone, Copy, Debug)]
struct Candidate {
    /// The hypothesis's number, its index.
    id: usize,
    kind: Kind,
    proven: bool,
    certainty: Certainty,
    /// How far off it the farthest corner of the facets it holds lies, at least Walk::least_spread.
    deviation: f64,
    /// The standard deviation of its facets' centroids' distances from its surface (spread_ng), at least Walk::least_spread.
    spread: f64,
    /// The average of its facets' face distances from its surface (Walk::faces_of), at least Walk::least_spread.
    face: f64,
    facets: usize,
    /// What both are measured in for the score: the mesh's tolerance, the same for every kind.
    unit: f64,
    /// How closely its measures are known: the corners' rounding (Walk::rounding, model units).
    rounding: f64,
}

impl Candidate {
    /// Its score among curves, the highest wins: the facets it holds over its deviation, over the average face distance of its
    /// facets, and over its spread to the power SPREAD_WEIGHT, all in the mesh's tolerance (never nothing: Walk::least_spread). So of two as even, the one twice as far off wins only on
    /// more than twice the facets; a spread a million times as wide costs about four times the facets. Neither measured: nothing.
    fn score(&self) -> f64 {
        self.base() * self.unit / self.face / (self.spread / self.unit).powf(SPREAD_WEIGHT)
    }

    /// Its score against planes, and of planes among themselves: the facets it holds over its deviation (in the mesh's
    /// tolerance) alone; the face distance (on a curved surface at least its chords' sag, where a plane's flat facets lie on
    /// it) and the spread count only between curves.
    fn base(&self) -> f64 {
        let score = self.facets as f64 / (self.deviation / self.unit);
        if score.is_finite() { score } else { 0.0 }
    }

    /// Its score among `among`: with the face distance between curves alone.
    fn score_in(&self, among: Among) -> f64 {
        let s = if among == Among::Curves { self.score() } else { self.base() };
        if s.is_finite() { s } else { 0.0 }
    }

    /// Whether it passes `test`, one of a clear winner's.
    fn passes(&self, test: &ClearTest) -> bool {
        match *test {
            ClearTest::Proven => self.proven,
            ClearTest::Rivals { needs, least } => needs >= least as f64,
            ClearTest::Scouted { missing, .. } => missing.is_none(),
        }
    }

    /// Whether it is as good as `other` among `among`: the same score there, or on as many facets each measure the score
    /// counts there (the deviation; between curves the face distance and the spread too) within the noise of the other's.
    /// The noise: how far the facets lie off even the nearer of the two surfaces (the smaller deviation), at least the
    /// corners' rounding, as no distance from them is known closer. Measures that near tell the two surfaces apart no
    /// better than the facets' own scatter does: a surface with more parameters to follow the scatter comes that much
    /// nearer without being the surface the facets were made on.
    fn as_good(&self, other: &Candidate, among: Among) -> bool {
        let noise = self.deviation.min(other.deviation).max(self.rounding).max(other.rounding);
        let near = |a: f64, b: f64| (a - b).abs() <= noise;
        self.score_in(among).total_cmp(&other.score_in(among)) == Ordering::Equal
            || (self.facets == other.facets
                && near(self.deviation, other.deviation)
                && (among != Among::Curves || (near(self.face, other.face) && near(self.spread, other.spread))))
    }
}

/// The best of `group` (indices into `cands`, in their order) among `among`, whatever that order: of those as good as the
/// highest score (Candidate::as_good with any of that score), the simplest kind, then the one there first. With each
/// other one of the group, what it lost by.
fn best_of(cands: &[Candidate], group: &[usize], among: Among) -> Option<(usize, Vec<(usize, By)>)> {
    let score = |k: usize| cands[k].score_in(among);
    let high = group.iter().map(|&k| score(k)).max_by(f64::total_cmp)?;
    let tops: Vec<usize> = group.iter().copied().filter(|&k| score(k).total_cmp(&high) == Ordering::Equal).collect();
    let as_good = |k: usize| tops.iter().any(|&t| cands[k].as_good(&cands[t], among));
    let best = group.iter().copied().filter(|&k| as_good(k)).min_by_key(|&k| (cands[k].kind as u8, k))?;
    let lost = group
        .iter()
        .filter(|&&k| k != best)
        .map(|&k| {
            (
                k,
                if !as_good(k) {
                    By::Score
                } else if cands[k].kind != cands[best].kind {
                    By::Simpler
                } else {
                    By::Earlier
                },
            )
        })
        .collect();
    Some((best, lost))
}

/// The winner among `cands`, however likely each is: the best plane (by their score without the face distance) against the
/// best curve (by their score with it), by the score without it (best_of each time). None: there are none.
/// Each step told to the recorder.
fn best_candidate(cands: &[Candidate], watch: &Watch) -> Option<usize> {
    let told = |step: Deciding| watch.record_step(|| Event::ExploreDeciding(step));
    let against = |k: usize, lead: usize, takes: bool, by: By, among: Among| {
        let (c, l) = (&cands[k], &cands[lead]);
        told(Deciding::Against { id: c.id, score: c.score_in(among), lead: l.id, best: l.score_in(among), takes, by, among });
    };
    // the planes' best and the curves'
    let mut leads: [Option<usize>; 2] = [None, None];
    for (group, among) in [(0, Among::Planes), (1, Among::Curves)] {
        let members: Vec<usize> = (0..cands.len()).filter(|&k| usize::from(cands[k].kind.curved()) == group).collect();
        if let Some((best, lost)) = best_of(cands, &members, among) {
            told(Deciding::First { id: cands[best].id });
            for (k, by) in lost {
                against(k, best, false, by, among);
            }
            leads[group] = Some(best);
        }
    }
    // the two against each other, the later against the one there first
    let best = match leads {
        [Some(p), Some(q)] => {
            let (first, then) = (p.min(q), p.max(q));
            let (best, lost) = best_of(cands, &[first, then], Among::Both).unwrap_or((first, vec![(then, By::Score)]));
            let by = lost.first().map_or(By::Score, |l| l.1);
            against(then, first, best == then, by, Among::Both);
            Some(best)
        }
        [p, q] => p.or(q),
    };
    told(Deciding::Best(best.and_then(|k| cands.get(k)).map(|c| c.id)));
    best
}

#[cfg(test)]
mod tests {
    use super::super::pointed_ng::{pointed, tests::end_over_the_point};
    use super::{Autonoise, Candidate, Certainty, Certainty::*, Evidence, FaceTol, Fitted, Kind, Walk, Watch, seen_in};

    fn best_candidate(cands: &[Candidate]) -> Option<usize> {
        super::best_candidate(cands, &Watch::none())
    }

    /// How closely the candidates' measures are known in these tests (Candidate::rounding).
    const ROUNDING: f64 = 1e-6;

    /// A candidate whose `facets` facets lie as far as `deviation` off it, as evenly as any.
    fn c(kind: Kind, certainty: Certainty, deviation: f64, facets: usize) -> Candidate {
        Candidate { id: 0, kind, proven: true, certainty, deviation, spread: 1.0, face: 1.0, facets, unit: 1.0, rounding: ROUNDING }
    }

    /// One farther off wins only where it holds more facets by a larger factor, whatever the kinds and the order; as far for
    /// each facet, the simpler kind.
    #[test]
    fn the_most_facets_for_how_far_they_lie_win() {
        let a = c(Kind::Cylinder, Likely, 0.01, 50);
        for (facets, b_wins) in [(105, true), (101, true), (100, false), (99, false), (50, false), (20, false)] {
            let b = c(Kind::Torus, Likely, 0.02, facets);
            assert_eq!(best_candidate(&[a, b]), Some(usize::from(b_wins)), "{facets} facets, twice as far");
            assert_eq!(best_candidate(&[b, a]), Some(usize::from(!b_wins)), "{facets} facets, twice as far, first");
        }
        // a plane on a strip, its few facets as even as a cone's many: the cone, no longer the simpler kind
        assert_eq!(best_candidate(&[c(Kind::Plane, Likely, 1.0, 5), c(Kind::Cone, Likely, 1.0, 48)]), Some(1));
        // both on the same facets, as even: the simpler
        assert_eq!(best_candidate(&[c(Kind::Torus, Likely, 1.0, 48), c(Kind::Sphere, Likely, 1.0, 48)]), Some(1));
    }

    /// The last fit of a walk's winner comes to a point among the facets where their corners lie on such a torus; where none
    /// such may win it is not taken, and the winner keeps its own surface.
    #[test]
    fn the_last_fit_comes_to_no_point_where_none_such_may_win() {
        let (surface, mesh, _) = end_over_the_point();
        let (all, none, limit) = ((0..mesh.count).collect::<Vec<_>>(), Watch::none(), mesh.exact());
        for smooth in [false, true] {
            let mut walk = Walk::new(0, &mesh, None, None, FaceTol::Within(0.1), limit, &none);
            walk.smooth = smooth;
            let evidence = Evidence { seen: seen_in(&surface, &all, &mesh, limit, &none), proven: true };
            walk.born(Fitted { surface, evidence, dev: 0.0 }, all.clone(), Autonoise::new());
            let comes = walk.last_fit(0).map(|f| pointed(&f.surface, &all, &mesh, &none));
            assert_eq!(comes, (!smooth).then_some(true), "none such may win: {smooth}");
        }
    }

    /// However likely each is, the score alone decides; alone, one very unlikely wins.
    #[test]
    fn how_likely_they_are_decides_nothing() {
        let levels = [VeryUnlikely, Possible, Likely, HighlyLikely];
        for (a, b) in levels.into_iter().flat_map(|a| levels.map(|b| (a, b))) {
            assert_eq!(best_candidate(&[c(Kind::Sphere, a, 1.0, 100), c(Kind::Cylinder, b, 1.0, 10)]), Some(0), "{a:?}, {b:?}");
            assert_eq!(best_candidate(&[c(Kind::Plane, a, 1.0, 10), c(Kind::Torus, b, 1.0, 20)]), Some(1), "{a:?}, {b:?}");
        }
        assert_eq!(best_candidate(&[c(Kind::Torus, VeryUnlikely, 1.0, 900)]), Some(0));
        assert_eq!(best_candidate(&[]), None);
    }

    /// Between curves the spread counts a tenth as much as the deviation on a log scale: a million times as wide, as far off,
    /// wins only on about four times the facets (10^0.6). Against a plane, and among planes, it counts for nothing.
    #[test]
    fn the_spread_counts_a_tenth_as_much_between_curves_alone() {
        let even = c(Kind::Cone, Likely, 1.0, 100);
        for (facets, uneven_wins) in [(390, false), (400, true)] {
            let uneven = Candidate { spread: 1e6, ..c(Kind::Cylinder, Likely, 1.0, facets) };
            assert_eq!(best_candidate(&[even, uneven]), Some(usize::from(uneven_wins)), "{facets} facets");
        }
        assert!((even.score() / Candidate { spread: 1e6, ..even }.score() - 10f64.powf(0.6)).abs() < 1e-9);
        let plane = c(Kind::Plane, Likely, 1.0, 100);
        assert_eq!(best_candidate(&[plane, Candidate { spread: 1e6, ..c(Kind::Cylinder, Likely, 1.0, 101) }]), Some(1));
        assert_eq!(best_candidate(&[Candidate { spread: 1e6, ..plane }, c(Kind::Plane, Likely, 1.0, 99)]), Some(0));
    }

    /// Between curves the average face distance counts as the deviation does: twice as far, the score halves.
    #[test]
    fn twice_the_face_distance_halves_a_curve_s_score() {
        let near = c(Kind::Cone, Likely, 1.0, 100);
        assert!((near.score() / Candidate { face: 2.0, ..near }.score() - 2.0).abs() < 1e-12);
        assert_eq!(best_candidate(&[Candidate { face: 2.0, ..near }, c(Kind::Cone, Likely, 1.0, 60)]), Some(1));
        assert_eq!(best_candidate(&[Candidate { face: 2.0, ..near }, c(Kind::Torus, Likely, 1.0, 60)]), Some(1));
    }

    /// Against a plane, and among planes, the face distance counts for nothing: a curve whose chords lie far off by their sag
    /// still beats a plane on fewer facets, however the two are listed; the curve the face distance chose among the curves is the
    /// one that meets the plane.
    #[test]
    fn against_planes_the_face_distance_counts_for_nothing() {
        let curve = Candidate { face: 1e4, ..c(Kind::Cylinder, Likely, 1.0, 24) };
        let plane = c(Kind::Plane, Likely, 1.0, 4);
        assert_eq!(best_candidate(&[plane, curve]), Some(1));
        assert_eq!(best_candidate(&[curve, plane]), Some(0));
        assert_eq!(best_candidate(&[Candidate { face: 1e4, ..plane }, c(Kind::Plane, Likely, 1.0, 3)]), Some(0));
        // among the curves the nearer chords win; that one, on fewer facets than the plane, then loses to it
        let near = c(Kind::Sphere, Likely, 1.0, 10);
        assert_eq!(best_candidate(&[curve, near, Candidate { facets: 20, ..plane }]), Some(2));
        assert_eq!(best_candidate(&[curve, near]), Some(1));
    }

    /// On exact input (the facets' farthest corner within the rounding of both surfaces): two whose measures differ by no
    /// more than the rounding are as good, the simpler kind's whatever the order, however their scores differ by it; a
    /// measure 1% apart still decides by score; as near on a facet more, the more facets.
    #[test]
    fn on_exact_input_as_good_as_the_corners_tell_goes_to_the_simpler_kind() {
        let exact = |kind: Kind, facets: usize| c(kind, HighlyLikely, ROUNDING, facets);
        let sphere = exact(Kind::Sphere, 1000);
        for off in [1e-13, 1e-9, 0.5 * ROUNDING, 0.99 * ROUNDING] {
            for torus in [
                Candidate { face: 1.0 - off, ..exact(Kind::Torus, 1000) },
                Candidate { spread: 1.0 - off, ..exact(Kind::Torus, 1000) },
                Candidate { deviation: ROUNDING * (1.0 - off), ..exact(Kind::Torus, 1000) },
            ] {
                assert!(torus.score() > sphere.score(), "{off:e}: the torus higher, by the rounding");
                assert_eq!(best_candidate(&[sphere, torus]), Some(0), "{off:e}, the sphere first: {torus:?}");
                assert_eq!(best_candidate(&[torus, sphere]), Some(1), "{off:e}, the torus first: {torus:?}");
            }
        }
        for face in [0.99, 1.01] {
            let torus = Candidate { face, ..exact(Kind::Torus, 1000) };
            let torus_wins = face < 1.0;
            assert_eq!(best_candidate(&[sphere, torus]), Some(usize::from(torus_wins)), "face {face}, the sphere first");
            assert_eq!(best_candidate(&[torus, sphere]), Some(usize::from(!torus_wins)), "face {face}, the torus first");
        }
        let more = exact(Kind::Torus, 1001);
        assert_eq!(best_candidate(&[sphere, more]), Some(1));
        assert_eq!(best_candidate(&[more, sphere]), Some(0));
    }

    /// Under noise (the facets as far off the nearer surface as its deviation): a torus a little nearer than a sphere, in
    /// each measure, is as good, the sphere's in either order; past the noise in one measure the torus wins by score; a
    /// cylinder five times nearer than a plane on the same facets still wins by score.
    #[test]
    fn under_noise_a_little_nearer_is_as_good() {
        let sphere = Candidate { face: 2.0, spread: 0.5, ..c(Kind::Sphere, Likely, 1.0, 400) };
        for torus in [
            Candidate { deviation: 0.9, ..sphere },
            Candidate { face: 1.6, ..sphere },
            Candidate { spread: 0.4, ..sphere },
            Candidate { deviation: 0.9, face: 1.4, spread: 0.3, ..sphere },
        ] {
            let torus = Candidate { kind: Kind::Torus, ..torus };
            assert!(torus.score() > sphere.score(), "{torus:?}");
            assert_eq!(best_candidate(&[sphere, torus]), Some(0), "the sphere first: {torus:?}");
            assert_eq!(best_candidate(&[torus, sphere]), Some(1), "the torus first: {torus:?}");
        }
        let far = Candidate { kind: Kind::Torus, face: 0.9, ..sphere };
        assert_eq!(best_candidate(&[sphere, far]), Some(1));
        assert_eq!(best_candidate(&[far, sphere]), Some(0));
        let (plane, cylinder) = (c(Kind::Plane, Likely, 5.0, 300), c(Kind::Cylinder, Likely, 1.0, 300));
        assert_eq!(best_candidate(&[plane, cylinder]), Some(1));
        assert_eq!(best_candidate(&[cylinder, plane]), Some(0));
    }

    /// On exact input (the deviations at the rounding), three in a chain, each as good as the next but the ends not as good as each other: the simplest of those as good as
    /// the highest score, whatever their order; the simplest of all, not as good as the highest, loses.
    #[test]
    fn the_choice_is_the_same_in_every_order() {
        // the torus the highest score; the sphere within the rounding of it, the cylinder within the rounding of the sphere
        let chain = [
            Candidate { id: 0, face: 1.0, ..c(Kind::Cylinder, Likely, ROUNDING, 500) },
            Candidate { id: 1, face: 1.0 - 0.8 * ROUNDING, ..c(Kind::Sphere, Likely, ROUNDING, 500) },
            Candidate { id: 2, face: 1.0 - 1.6 * ROUNDING, ..c(Kind::Torus, Likely, ROUNDING, 500) },
        ];
        assert!(chain[0].score() < chain[1].score() && chain[1].score() < chain[2].score());
        for order in [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
            let cands = order.map(|k| chain[k]);
            let best = best_candidate(&cands).map(|k| cands[k].id);
            assert_eq!(best, Some(1), "{order:?}");
        }
        // as good and of one kind: the first given
        let twin = [c(Kind::Cone, Likely, ROUNDING, 50), Candidate { id: 1, face: 1.0 - 0.5 * ROUNDING, ..c(Kind::Cone, Likely, ROUNDING, 50) }];
        assert_eq!(best_candidate(&twin), Some(0));
        assert_eq!(best_candidate(&[twin[1], twin[0]]), Some(0));
    }

    /// Their facets as even, the one holding the most wins, though simpler kinds hold fewer.
    #[test]
    fn as_even_the_most_facets_win_whatever_the_kind() {
        let cands = [c(Kind::Cone, Likely, 1.0, 90), c(Kind::Cylinder, Likely, 1.0, 40), c(Kind::Cylinder, Likely, 1.0, 60)];
        assert_eq!(best_candidate(&cands), Some(0));
    }

    /// A bin whose hypothesis's surface is given far off it: refined from that surface alone, the fit does not hold the
    /// bin; the starts are searched for then, and the surface the facets lie on is taken.
    #[test]
    fn the_search_is_taken_where_the_refinement_does_not_hold() {
        use super::super::super::geom::{normalize, sub};
        use super::super::super::mesh::Mesh;
        use super::super::super::surface::Surface;
        use super::{FaceTol, Walk};
        // a quarter cylinder about z, radius 5, height 4: 8 x 8 cells, each split in two
        let at = |i: usize, j: usize| {
            let a = (90.0 * i as f64 / 8.0).to_radians();
            [5.0 * a.cos(), 5.0 * a.sin(), 4.0 * j as f64 / 8.0]
        };
        let mut p = Vec::new();
        for i in 0..8 {
            for j in 0..8 {
                let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
                p.extend([a, b, c, a, c, d].iter().flatten());
            }
        }
        let m = Mesh::new(p).unwrap();
        let tris: Vec<usize> = (0..m.count).collect();
        let watch = Watch::none();
        let walk = Walk::new(0, &m, None, None, FaceTol::Chord, m.exact(), &watch);
        // its axis across the cylinder's, ten times as wide
        let far = Surface::Cylinder { axis: normalize([1.0, 0.0, 0.2]), point: [0.0, -40.0, 2.0], radius: 50.0 };
        let refined = walk.shaped(Kind::Cylinder, &tris, &tris, Some(&far));
        let t0 = watch.step_clock();
        assert!(walk.held(Kind::Cylinder, &tris, tris.len(), refined, None, true, t0).is_none(), "refined from far off, it holds the bin");
        let fit = walk.fit_tried(Kind::Cylinder, &tris, None, Some(&far), &|_| true).expect("the search's fit taken");
        let Surface::Cylinder { axis, point, radius } = fit.surface else { panic!("{:?}", fit.surface) };
        assert!((radius - 5.0).abs() < 1e-6 && axis[2].abs() > 1.0 - 1e-9, "{:?}", fit.surface);
        assert!(sub(point, [0.0, 0.0, point[2]]).iter().all(|c| c.abs() < 1e-6), "{:?}", fit.surface);
    }
}
