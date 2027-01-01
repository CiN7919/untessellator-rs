//! Step-by-step recording of the painting's decisions, for a debugger that plays them back (the web page's debug
//! build). Only with the `steps` feature: without it nothing records, and the code building the events is compiled
//! out (every [`Watch::record_step`](super::watch::Watch::record_step) is an empty call), so the CLI, the release
//! builds and the tests pay nothing. With it, a watch records only when given a recorder
//! ([`Watch::with_steps`](super::watch::Watch::with_steps)).
//!
//! Every decision is an event, numbered in the order the work makes them (its sequence number): the same numbers on
//! every run, the work being deterministic, recorded from its sequential parts only. A recorder keeps the coarse
//! events (stages, regions, explorations begun and ended) always, and the fine ones (each facet, each fit) only inside
//! its window of sequence numbers, so a long painting is first recorded coarse (its index) and then any stretch of it
//! again in full.
//!
//! Times: a clock read at every event would cost more than the decisions it times (a call out of WebAssembly each),
//! so the recorder reads the watch's clock (the caller's) at each coarse event and every `sample_every` events, as
//! (sequence number, seconds) pairs; an event's time is interpolated between the readings round it. Timed operations
//! (fits) read it themselves at their start and end, their duration in their event.

#![cfg_attr(
    not(feature = "steps"),
    allow(dead_code, reason = "only the steps feature records; without it the types stay, the recording is compiled out")
)]

use super::certainty::Certainty;
use super::surface::{Kind, Surface};
use std::sync::{Mutex, PoisonError};

/// Why a facet beside a region (or a region being explored) did not join it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refused {
    /// Another region has it (that region).
    Taken(usize),
    /// Degenerate: no area.
    Degenerate,
    /// The edge between the two bends more than exploring crosses (degrees).
    Bend(f64),
    /// The edge between the two is a barrier the caller gave (painting::Barriers).
    Barrier,
    /// The two facets' sizes differ too much across a curved surface (a size crease).
    Crease,
    /// The region's surface does not hold it: its farthest corner, in tolerances of the region.
    Off(f64),
    /// Exploring's soft barrier: the facet's far corner this far (in tolerances of the mesh) off the curve the region's
    /// bends show across the edge.
    Soft(f64),
}

/// Why a facet of the region explored is not in a hypothesis's bin (the NG walk).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Missed {
    /// A corner off the surface: the farthest, in tolerances of the hypothesis's kind (a bin holds up to SHORT_REACH).
    Corner(f64),
    /// An edge's midpoint off the surface: the first off, in what that edge allows (a bin holds up to 1).
    Edge(f64),
    /// It faces off the surface, its centre off it too: how far it leans past what its edges allow (degrees).
    Facing(f64),
    /// It bends otherwise than the surface across the edge it was tested at: by how much, and the most it may (degrees).
    Bend { by: f64, limit: f64 },
    /// It faces the other side of the surface than a facet of the bin beside it: the back of a sheet, or the face of another
    /// body lying on the same surface.
    Side,
}

/// A step of the NG walk's choice among its open hypotheses, in the order it takes them: at a round's end (is there a
/// clear winner, or another round to go?) and at the walk's (which wins). Distances in model units; a score: the
/// facets held over its deviation, their average face distance and the tenth power of the standard deviation of the distances of their centroids from it,
/// both in the mesh's tolerance, the highest the best.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Deciding {
    /// It begins, on `open` hypotheses, the round's hold limit at most `limit`; `last`: the walk is over.
    Begun { open: usize, last: bool, limit: f64 },
    /// Hypothesis `id` as it is compared: its `deviation` (how far off it the farthest corner of its facets lies) and the `spread` of its facets' centroids' distances from it
    /// (their standard deviation), each at least `least` (the mesh's rounding, or the tolerance on no more facets than its kind
    /// has free parameters), on `facets` facets, which make its `score`.
    /// `face`: its facets' average face distance from it (measurements::face_distance), at least `least` too.
    Weighed {
        id: usize,
        kind: Kind,
        certainty: Certainty,
        proven: bool,
        deviation: f64,
        spread: f64,
        face: f64,
        least: f64,
        facets: usize,
        score: f64,
        /// Its score without the face distance: against planes, and a plane's among planes.
        base: f64,
    },
    /// Hypothesis `id` is the best of its group (the planes, or the curves): of those as good as the highest score, the
    /// simplest kind, then the first; each other one of the group is told against it next.
    First { id: usize },
    /// Hypothesis `id` (its `score`) against the `lead` (its score `best`): it `takes` the lead or not, and by what.
    /// Within a group it never takes it (the lead is its best, First); the planes' best and the curves' are compared
    /// the later against the one there first. `among`: which they are, and so which score: with the face distance
    /// between curves alone.
    Against { id: usize, score: f64, lead: usize, best: f64, takes: bool, by: By, among: Among },
    /// The best of them; None: none competed.
    Best(Option<usize>),
    /// A round's end: whether the best, `id`, is clear of what the next round could find, a test at a time up to the first
    /// not `passed`.
    Tested { id: usize, test: ClearTest, passed: bool },
    /// The round is over: a `clear` winner, or none and the hold limit at most `next` in another (None: it was the widest).
    RoundOver { clear: bool, next: Option<f64> },
    /// The winner `id` fitted a last time on its bin: `taken`, or its surface stays as it was.
    LastFit { id: usize, taken: bool },
    /// No winner: a plane on the first `facets` facets scouted (1: the seed on its own).
    NoWinner { facets: usize },
    /// Hypothesis `id`, weighed, competes not: a facet of it strays `most` off it, past the face tolerance, `limit`. By
    /// its farthest point (measurements::face_distance), or (`past_sag`) by an edge's midpoint past its chord's own sag.
    FaceOff { id: usize, most: f64, limit: f64, past_sag: bool },
    /// Hypothesis `id`, weighed, competes not: a torus that comes to a point on one of its own facets.
    Pointed { id: usize },
}

/// Which two hypotheses are compared, and so by which score (painting::explore_ng's Candidate::score_in).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Among {
    /// Two planes: the score without the face distance.
    Planes,
    /// Two curved surfaces: the score with the face distance.
    Curves,
    /// The planes' best against the curves': without it.
    Both,
}

/// What tells two hypotheses apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    /// The higher score: the one not as good as the highest.
    Score,
    /// As good as the highest (the same score, or each measure within the noise: the smaller deviation of the two, at least
    /// the corners' rounding): the simpler kind.
    Simpler,
    /// And the same kind: the one there first.
    Earlier,
}

/// What a clear winner passes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ClearTest {
    /// It is proven.
    Proven,
    /// A surface the next round would find, lying past this round's limit, would need `needs` facets to lie as near
    /// for each (the farthest corner, not the score): `least` or more.
    Rivals { needs: f64, least: usize },
    /// It holds the first `of` facets scouted; `missing`: the first it does not.
    Scouted { of: usize, missing: Option<usize> },
}

/// A facet's measures against a hypothesis's surface, as its test took them (model units unless said).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Held {
    /// Its farthest corner off the surface.
    pub corner: f64,
    /// The hypothesis's hold limit: a corner farther off fails.
    pub limit: f64,
    /// The tolerance of the hypothesis's kind.
    pub tol: f64,
    /// Its edges' midpoints: the farthest off, in what each allows (more than 1 fails).
    pub edge: f64,
    /// How far it leans past what its edges allow (degrees, 0 or less within); None: not asked.
    pub lean: Option<f64>,
    /// Its centre off the surface; a facet leaning past passes with its centre within `most`.
    pub centre: f64,
    /// Its centroid's distance from the surface, with its side (negative: inside a curved one): what the spread is of.
    pub centroid: f64,
    /// The most any of its edges allows.
    pub most: f64,
    /// How far it bends otherwise than the surface against the bin's facet beside it, and the most it may (degrees).
    pub bend: f64,
    pub bend_limit: f64,
    /// The hypothesis's noise, this edge counted in (degrees).
    pub noise: f64,
    /// How its facets' centroids lie off its surface, this one's counted in: the standard deviation of their distances, with
    /// their side, and the largest less the least.
    pub spread: f64,
    pub span: f64,
}

/// A facet as scouting took it: beside the region's `from`, how alike the two are, and what it cost
/// (the least first: its distance from the seed, the longer the less alike the two).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scouted {
    pub facet: usize,
    pub from: usize,
    pub alike: f64,
    pub cost: f64,
}

/// What scouting knows of a kind: the facets scouted when its birth was last tried (`at`, 0: never), how many times it
/// was found a misfit, whether it is still to be decided (`pending`), and the open hypothesis of it (`by`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sought {
    pub kind: Kind,
    pub at: usize,
    pub misfits: usize,
    pub pending: bool,
    pub by: Option<usize>,
}

/// How a facet came to a region.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Given {
    /// The fill: the best-scored facet on the border.
    Grown,
    /// An overfill's claim (from another region, or none).
    Claimed,
    /// The borders (4.3): moved onto the neighbouring surface holding it, past where the two meet.
    Bordered,
}

/// What became of a region's cloud as a facet joined or left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CloudChange {
    /// The facet added.
    Added,
    /// The facet took the place of this one (a point of the closest pair).
    Replaced(usize),
    /// The facet left the cloud.
    Dropped,
}

/// What became of a hypothesis while exploring kept several (painting::ExplorerNg; RFC 0001).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Fitted on facets scouted round the seed, and holding every one it was fitted on.
    Born,
    /// Its shape seen in its facets (its profile and its largest arc): it may win.
    Proven,
    /// Fitted again on its bin grown, the new surface holding every facet of it.
    Refitted,
    /// Fitted again, the new surface not taken (off a facet of its bin, or no longer proven): kept as it was.
    RefitRefused,
    /// Finished: no facet left beside its bin its surface holds within its hold limit.
    Starved,
    /// Fitted again after it starved: followed again (none now: a fork goes on from it).
    Fed,
    /// A larger proven one (`other`) holds most of its bin, or a surer one of its kind took its place: ended.
    Dominated,
    /// Unproven, and fitted again its surface held its own bin no longer: ended.
    Refuted,
    /// Past the most kept at once, the least of them: ended (none now: one open of each kind at most).
    Pruned,
    /// The walk's result, on its bin.
    Won,
    /// Fitted again on its bin and a piece of facets beside it no hypothesis held, the new surface holding both: the
    /// piece joins its bin (none now: a bin grows by following alone).
    Extended,
    /// Fitted again, its fit's deviation past the most any is let have: ended (none now: its hold limit's most keeps every
    /// fit within it).
    Deviated,
    /// Another (`other`) was done following first, sure and holding most of the facets: ended, not followed on.
    Overtaken,
    /// Forked from another (`other`), finished: on its bin, its surface fitted on all of it, its hold limit wider.
    Forked,
    /// Another of its line (`other`: the one it was forked from, or a fork) stands for it: ended.
    Outgrown,
    /// A fork, finished, its area grown by a smaller factor than its deviation since the one it was forked from (`other`):
    /// ended, that one forked no more.
    ForkRejected,
}

/// One decision of the painting. Facets and regions by their numbers in the whole mesh and in the game's fill.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A step of the flow begun (`begun`) or ended: its number ("4.2") and name.
    Stage { number: String, name: &'static str, begun: bool },
    /// The game's fill begun: regions numbered from 0 again.
    FillBegun,
    /// A region joined the fill, on these facets no region had.
    RegionAdded { region: usize, kind: Kind, facets: Vec<usize> },
    /// Facet `facet` (beside `from`, the region's) put on the region's border, with its score.
    Reached { region: usize, facet: usize, from: usize, score: f64 },
    /// Facet `facet` beside `from` (the region's) not put on its border, and why.
    NotReached { region: usize, facet: usize, from: usize, why: Refused },
    /// Facet `facet` is region `region`'s now, from `was` (None: no region's), and how.
    Given { region: usize, facet: usize, was: Option<usize>, how: Given },
    /// Facet `facet` given up by region `region` (no region's now).
    Released { region: usize, facet: usize },
    /// Region `from`'s facets all went to `into`, on a surface fitted on both (`refitted`: its kind) or `into`'s own.
    Merged { from: usize, into: usize, refitted: Option<Kind> },
    /// Region `region` fitted again as its kind on `on` facets (its cloud's, or all), held by every facet or not; the
    /// fit's worst corner (in tolerances of the region) and how long it took (seconds; 0 without a clock); `why` it
    /// was fitted again, `since` the facets it had at its last fit.
    Refit { region: usize, kind: Kind, on: usize, held: bool, worst: f64, took: f64, why: &'static str, since: usize },
    /// Region `region`'s cloud (None: the region being explored) as facet `facet` joined or left.
    Cloud { region: Option<usize>, facet: usize, change: CloudChange },
    /// Region `region`'s cloud picked whole (its first, or a merge's from the two): these facets.
    CloudSet { region: usize, facets: Vec<usize> },
    /// Exploring begun from facet `seed`.
    ExploreBegun { seed: usize },
    /// A facet joined the region explored (of `size` facets now).
    ExploreJoined { facet: usize, size: usize },
    /// A facet beside `from` put on the explored region's border, with the bend of the edge between them (degrees).
    ExploreReached { facet: usize, from: usize, bend: f64 },
    /// A facet beside `from` not put on the explored region's border, and why.
    ExploreRefused { facet: usize, from: usize, why: Refused },
    /// Kind `kind` fitted on `on` facets of the explored region (of `size`): its farthest corner (in tolerances of
    /// the mesh), its facets not facing along, alive or not, `why` (held, or where and how it was refused), and how
    /// long the fit took (seconds).
    ExploreFit { kind: Kind, size: usize, on: usize, far: f64, away: usize, alive: bool, why: &'static str, took: f64 },
    /// A level of exploring ended: the region of `size` facets walked until it met `soft` soft barriers, the nearest
    /// `nearest` tolerances (of the mesh) past what the curve allows (infinite: none); `took` the walk's seconds.
    ExploreLevel { size: usize, soft: usize, nearest: f64, took: f64 },
    /// At a level's end, the `joined` facets joined since the last fit checked against its surface: all held by it
    /// (`kept`: it stands, no fit), else `off` the first off it, `by` tolerances (of the mesh) from it; `took` seconds.
    ExploreCheck { size: usize, joined: usize, off: Option<usize>, by: f64, kept: bool, took: f64 },
    /// What the explored region's size decided: the kind alive (none: `why` the region grows on or stops).
    ExploreVerdict { size: usize, alive: Option<Kind>, why: &'static str },
    /// Exploring ended: the kind picked, on `facets` facets of the `grown` the region grew to.
    ExploreEnded { seed: usize, kind: Kind, facets: usize, grown: usize },
    /// Exploring with several hypotheses: a checkpoint begun with `size` facets scouted, `live` hypotheses and
    /// `orphans` of those facets in no bin.
    ExploreCheckpoint { size: usize, live: usize, orphans: usize },
    /// Exploring with several hypotheses: hypothesis `id` (numbered by birth) of `kind` changed (`change`; `other` the
    /// one dominating it), its bin `bin` facets (a region of its own), `size` facets scouted.
    ExploreHypothesis { id: usize, kind: Kind, change: Change, other: Option<usize>, bin: usize, size: usize },
    /// Exploring with several hypotheses: hypothesis `id` as it is now (after each change, each measuring of what its
    /// bin shows of it, and at each checkpoint while open): its surface, whether it is proven, starved or ended, its bin's facets in the order they joined it,
    /// the facets beside its bin its surface does not hold (`misses`), those its following joined (`followed`), and
    /// its bin's size when it was born (`born_with`) and last fitted (`fitted_at`);
    /// how likely it is now (`certainty`); what its bin shows of it now (RFC 0003: `n_eff` effective places of `places` along its curvature, a
    /// torus's where they are fewer, spanning `arc` degrees; a plane's facets, no arc) and its
    /// last fit's `deviation` (the farthest corner of its bin's facets, every one, not only those it was fitted on), the hold limit a facet joining it is
    /// held to (`limit`, model units).
    /// Fine-grained: in a full recording only.
    ExploreBin {
        id: usize,
        surface: Surface,
        proven: bool,
        starved: bool,
        ended: bool,
        facets: Vec<usize>,
        /// Their area, model units squared.
        area: f64,
        /// How far its facets stray from how its surface bends, learned from their edges (degrees).
        noise: f64,
        /// Their centroids' distances from its surface, with their side: the standard deviation, and the largest less the least
        /// (model units).
        spread: f64,
        span: f64,
        /// How rough its facets' closed perimeters are (painting::outline_ng): the root of the sum of the squares of their turns at
        /// every corner, as the facets lie (degrees); and how many there are.
        rough: f64,
        perimeters: usize,
        /// Its score as hypotheses are compared (the highest wins): its facets over its deviation and the tenth power of its
        /// spread, in the mesh's tolerance, each at least the least its kind may claim on that many facets (Walk::least_spread).
        score: f64,
        /// Its score without the face distance (against planes, and a plane's among planes).
        base: f64,
        /// Its facets' face distances from its surface (measurements::face_distance): their average and the largest (model units).
        face_avg: f64,
        face_max: f64,
        misses: usize,
        followed: usize,
        born_with: usize,
        fitted_at: usize,
        certainty: Certainty,
        arc: f64,
        /// A cone's taper (fit_ng::Seen::Cone); None: another kind's.
        taper: Option<f64>,
        n_eff: f64,
        places: usize,
        deviation: f64,
        limit: f64,
        /// Facets its bin gained since it was last refitted (or such a fit refused), finished or forked.
        fresh: usize,
    },
    /// Exploring with several hypotheses: facet `facet`, beside hypothesis `id`'s bin, not held by its
    /// surface (tested once for each surface it takes), and why. Fine-grained:
    /// in a full recording only. `limit`: the hypothesis's hold limit it was held to, in tolerances of the kind
    /// (RFC 0003); `centroid`: its centroid's distance from the surface, with its side (negative: inside a curved one), and
    /// `tol` the kind's tolerance (model units).
    ExploreMissed { facet: usize, id: usize, why: Missed, limit: f64, centroid: f64, tol: f64 },
    /// Exploring with several hypotheses: hypothesis `id`'s counters as facet `facet` joined its bin
    /// (`joined`), between its snapshots (ExploreBin): the facets gained (ExploreBin's `fresh`), its misses, its following, its bin's area. Fine-grained: in a full recording only.
    ExploreTally { id: usize, facet: usize, joined: bool, fresh: usize, misses: usize, followed: usize, area: f64 },
    /// Exploring with several hypotheses: facet `facet`, beside the bin's `from`, joins hypothesis `id`'s bin, and why: its
    /// `cost`, the least of the bin's open neighbours held (its corner off in the hold limit, and how unlike `from` it is,
    /// 1 less `alike`, x `weight`, by how likely the hypothesis is), and its test's measures (`held`). Fine-grained: in a full
    /// recording only.
    ExploreAdmitted { id: usize, facet: usize, from: usize, weight: f64, alike: f64, cost: f64, held: Held },
    /// Exploring with several hypotheses: scouting as it is now (after each facet scouted, each change of a hypothesis and
    /// each kind's births): the facets scouted (`size`, `most` at most) and their area, the last of them as it joined (`last`; None: no
    /// facet joined since the last one told), the open neighbours not taken yet (`waiting`), the farthest facet's
    /// distance from the seed (`reach`, between centres, model units), and what is known of each kind (`kinds`; one is ruled out at `tries` misfits).
    /// Fine-grained: in a full recording only.
    ExploreScouted { size: usize, area: f64, most: usize, last: Option<Scouted>, waiting: usize, reach: f64, tries: usize, kinds: Vec<Sought> },
    /// Exploring with several hypotheses: a step of the choice among them. Fine-grained: in a full recording only.
    ExploreDeciding(Deciding),
    /// A phase of a stage begun or ended (a pass's merges, its seeding, its scoring): finer than the stages, told to
    /// the recorder only.
    Phase { name: &'static str, begun: bool },
    /// A surface of `kind` fitted on `on` facets (every fit of a region's facets as a kind goes through one place):
    /// `why` it came out (fitted, or why none), in `took` seconds. Recorded as it ends.
    Fitted { kind: Kind, on: usize, ok: bool, why: &'static str, took: f64 },
    /// An attempt (`what`: a merge of `region` with `other`, a region's simpler kind, ...) and its outcome: done or
    /// not (`ok`), `why`, on `count` facets, in `took` seconds (its fits inside it). Recorded as it ends.
    Tried { what: &'static str, region: usize, other: Option<usize>, ok: bool, why: &'static str, count: usize, took: f64 },
    /// Work that decides nothing by itself but takes time (`what`: facets tested against a surface, pieces found, a
    /// score measured, ...), over `count` facets (or what it names), in `took` seconds: so no stretch of the
    /// recording passes with nothing told. Recorded as it ends, the work inside it before it.
    Worked { what: &'static str, count: usize, took: f64 },
    /// Region `region`'s surface (None: that of the facets set aside last) is `surface` now: as it joined, merged,
    /// was fitted again or retyped. `on`: the distance its facets' corners are on it within (its tolerance, at least
    /// the mesh's), in model units.
    Surfaced { region: Option<usize>, surface: Surface, on: f64 },
}

impl Event {
    /// Whether it is kept outside the recorder's window (stages, regions, explorations begun and ended).
    pub fn coarse(&self) -> bool {
        matches!(
            self,
            Event::Stage { .. }
                | Event::FillBegun
                | Event::RegionAdded { .. }
                | Event::Merged { .. }
                | Event::ExploreBegun { .. }
                | Event::ExploreEnded { .. }
                | Event::ExploreCheckpoint { .. }
                | Event::ExploreHypothesis { .. }
                | Event::Phase { .. }
                // the timed ones: kept in an index with the clock read at their ends, so their spans are exact
                | Event::Refit { .. }
                | Event::ExploreFit { .. }
                | Event::ExploreLevel { .. }
                | Event::ExploreCheck { .. }
                | Event::Fitted { .. }
                | Event::Tried { .. }
                | Event::Worked { .. }
        )
    }
}

/// The sequence numbers whose fine events a recorder keeps (from inclusive, to exclusive).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub from: u64,
    pub to: u64,
}

impl Window {
    /// Every event.
    pub const ALL: Window = Window { from: 0, to: u64::MAX };
    /// None but the coarse ones (an index).
    pub const NONE: Window = Window { from: 0, to: 0 };
}

/// What a recorder recorded.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recorded {
    /// The events kept, each with its sequence number, in order.
    pub events: Vec<(u64, Event)>,
    /// The clock's readings: (sequence number, seconds), in order (none without a clock).
    pub times: Vec<(u64, f64)>,
    /// How many events there were in all (kept or not).
    pub count: u64,
    /// The events past `most` were not kept (the window too wide for the memory given).
    pub truncated: bool,
}

#[derive(Default)]
struct State {
    recorded: Recorded,
    /// Events since the clock was last read.
    since: u64,
}

/// A recorder of the painting's decisions (see the module).
pub struct Steps {
    window: Window,
    sample_every: u64,
    most: usize,
    state: Mutex<State>,
}

impl Steps {
    /// A recorder keeping the fine events inside `window`, reading the clock every `sample_every` events (and at
    /// each coarse one), keeping at most `most` events.
    pub fn new(window: Window, sample_every: u64, most: usize) -> Steps {
        Steps { window, sample_every: sample_every.max(1), most, state: Mutex::new(State::default()) }
    }

    /// Records the event `make` builds (called only when kept), numbered next; reads `clock` when due.
    pub(crate) fn record(&self, coarse: bool, make: impl FnOnce() -> Event, clock: Option<&(dyn Fn() -> f64 + Sync)>) {
        let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let seq = st.recorded.count;
        st.recorded.count += 1;
        st.since += 1;
        if let Some(clock) = clock
            && (coarse || st.since >= self.sample_every)
        {
            st.since = 0;
            st.recorded.times.push((seq, clock()));
        }
        if !(coarse || (self.window.from..self.window.to).contains(&seq)) {
            return;
        }
        if st.recorded.events.len() >= self.most {
            st.recorded.truncated = true;
            return;
        }
        let event = make();
        st.recorded.events.push((seq, event));
    }

    /// Everything recorded.
    pub fn into_recorded(self) -> Recorded {
        self.state.into_inner().unwrap_or_else(PoisonError::into_inner).recorded
    }
}

/// Each facet's region (usize::MAX: none) after `events`, played from the last [`Event::FillBegun`] on, over a mesh
/// of `count` facets: what the fill's facets' owners were (a check that the events tell every change of owner).
pub fn owners(events: &[(u64, Event)], count: usize) -> Vec<usize> {
    let mut owner = vec![usize::MAX; count];
    let from = events.iter().rposition(|(_, e)| matches!(e, Event::FillBegun)).map_or(0, |i| i + 1);
    fn set(owner: &mut [usize], t: usize, r: usize) {
        if let Some(o) = owner.get_mut(t) {
            *o = r;
        }
    }
    // each region's facets, by the number the events give it (any number: looked up, never a place in a list)
    let mut members: super::hashing::HashMap<usize, Vec<usize>> = Default::default();
    for (_, e) in events.get(from..).unwrap_or(&[]) {
        match e {
            Event::RegionAdded { region, facets, .. } => {
                for &t in facets {
                    set(&mut owner, t, *region);
                }
                members.entry(*region).or_default().extend(facets);
            }
            Event::Given { region, facet, .. } => {
                set(&mut owner, *facet, *region);
                members.entry(*region).or_default().push(*facet);
            }
            Event::Released { facet, .. } => set(&mut owner, *facet, usize::MAX),
            Event::Merged { from, into, .. } => {
                let moved = members.remove(from).unwrap_or_default();
                for &t in &moved {
                    if owner.get(t) == Some(from) {
                        set(&mut owner, t, *into);
                    }
                }
                members.entry(*into).or_default().extend(moved);
            }
            _ => {}
        }
    }
    owner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_keeps_fine_events_inside_it_and_coarse_ones_always() {
        let s = Steps::new(Window { from: 2, to: 4 }, 1000, 100);
        for k in 0..6 {
            s.record(false, || Event::ExploreJoined { facet: k, size: k }, None);
        }
        s.record(true, || Event::FillBegun, None);
        let r = s.into_recorded();
        assert_eq!(r.count, 7);
        let seqs: Vec<u64> = r.events.iter().map(|e| e.0).collect();
        assert_eq!(seqs, vec![2, 3, 6]);
    }

    #[test]
    fn the_clock_is_read_every_so_many_events_and_at_each_coarse_one() {
        let s = Steps::new(Window::ALL, 3, 100);
        let clock = || 1.5;
        for k in 0..7 {
            s.record(k == 4, || Event::FillBegun, Some(&clock));
        }
        let r = s.into_recorded();
        let at: Vec<u64> = r.times.iter().map(|t| t.0).collect();
        // the 3rd event (2), the coarse one (4), which starts the count again; then none 3 on from it
        assert_eq!(at, vec![2, 4]);
    }

    #[test]
    fn playing_back_follows_every_change_of_owner() {
        let ev = |e| (0u64, e);
        let events = vec![
            ev(Event::FillBegun),
            ev(Event::RegionAdded { region: 0, kind: Kind::Plane, facets: vec![0, 1] }),
            ev(Event::RegionAdded { region: 1, kind: Kind::Plane, facets: vec![2] }),
            ev(Event::Given { region: 1, facet: 3, was: None, how: Given::Grown }),
            ev(Event::Released { region: 0, facet: 1 }),
            ev(Event::Merged { from: 1, into: 0, refitted: None }),
        ];
        assert_eq!(owners(&events, 5), vec![0, usize::MAX, 0, 0, usize::MAX]);
    }
}
