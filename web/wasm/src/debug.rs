//! The debug build's step-by-step recording (the `steps` feature; web/build.sh builds it as
//! pkg/untessellator_web_debug.wasm, loaded only when the page debugs): the input painted as `paint` paints it, the
//! painting's decisions recorded (untessellator_core::steps) inside a window of their sequence numbers, the coarse ones
//! always. Its outputs:
//!
//! - `steps_ptr`/`steps_len`: the events kept, 40 bytes each, little-endian: the sequence number (u64), the event's
//!   code (u16, [`CODES`]), a small field (u16), four u32 (`a`, `b`, `c`, `d`) and two f32 (`x`, `y`), 4 bytes of
//!   padding; each code's fields in [`encode`].
//! - `step_lists_ptr`/`step_lists_len`: the facet lists some events name (u32 each), by offset and length; and a
//!   surface's numbers (`surfaced`: nine f64, each two u32 little-endian, low first).
//! - `step_times_ptr`/`step_times_len`: the clock's readings, two f64 each: the sequence number and the seconds.
//! - the info (JSON): the codes' names, the kinds', the reasons', the hypotheses' changes', the strings the events name
//!   by index (stages' numbers and names, verdicts), how many events there were and whether the window was cut short.

use super::{asked, esc, page_clock, run_with_watch, seam_pairs, state};
use untessellator_core::steps::{Among, By, ClearTest, CloudChange, Deciding, Event, Given, Missed, Refused, Steps, Window};
use untessellator_core::surface::{Kind, Surface};
use untessellator_core::watch::{Progress, Watch};

/// The events' names by code.
pub const CODES: [&str; 33] = [
    "stage",
    "fill_begun",
    "region_added",
    "reached",
    "not_reached",
    "given",
    "released",
    "merged",
    "refit",
    "cloud",
    "explore_begun",
    "explore_joined",
    "explore_reached",
    "explore_refused",
    "explore_fit",
    "explore_verdict",
    "explore_ended",
    "cloud_set",
    "phase",
    "fitted",
    "tried",
    "surfaced",
    "explore_level",
    "explore_check",
    "explore_checkpoint",
    "explore_hypothesis",
    "explore_bin",
    "explore_missed",
    "explore_tally",
    "explore_admitted",
    "worked",
    "explore_scouted",
    "explore_deciding",
];
const KINDS: [&str; 5] = ["plane", "cylinder", "cone", "sphere", "torus"];
const REFUSED: [&str; 7] = ["taken", "degenerate", "bend", "crease", "off", "soft", "barrier"];
/// A hypothesis's changes' names (steps::Change, in order: the `explore_hypothesis` event's change).
const CHANGES: [&str; 16] = [
    "born",
    "proven",
    "refitted",
    "refit refused",
    "finished",
    "fed",
    "dominated",
    "refuted",
    "pruned",
    "won",
    "extended",
    "deviated",
    "overtaken",
    "forked",
    "outgrown",
    "fork rejected",
];
const NONE: u32 = u32::MAX;

fn kind(k: Kind) -> u16 {
    match k {
        Kind::Plane => 0,
        Kind::Cylinder => 1,
        Kind::Cone => 2,
        Kind::Sphere => 3,
        Kind::Torus => 4,
    }
}

fn n32(x: usize) -> u32 {
    u32::try_from(x).unwrap_or(NONE)
}

/// A reason's code (`sub`), the region that has the facet (`d`; Taken) and its number (`x`: the bend, the distance).
fn refused(r: Refused) -> (u16, u32, f32) {
    match r {
        Refused::Taken(o) => (0, n32(o), 0.0),
        Refused::Degenerate => (1, NONE, 0.0),
        Refused::Bend(a) => (2, NONE, a as f32),
        Refused::Crease => (3, NONE, 0.0),
        Refused::Off(d) => (4, NONE, d as f32),
        Refused::Soft(d) => (5, NONE, d as f32),
        Refused::Barrier => (6, NONE, 0.0),
    }
}

/// A surface's numbers, eight (the unused ones 0), by kind: a plane's origin and normal; a cylinder's axis, a point on
/// it and its radius; a cone's axis, apex and half angle; a sphere's centre and radius; a torus's axis, centre, major
/// and minor radii.
fn numbers(s: &Surface) -> [f64; 8] {
    match *s {
        Surface::Plane { origin: o, normal: n } => [o[0], o[1], o[2], n[0], n[1], n[2], 0.0, 0.0],
        Surface::Cylinder { axis: a, point: p, radius } => [a[0], a[1], a[2], p[0], p[1], p[2], radius, 0.0],
        Surface::Cone { axis: a, apex: p, half_angle } => [a[0], a[1], a[2], p[0], p[1], p[2], half_angle, 0.0],
        Surface::Sphere { center: c, radius } => [c[0], c[1], c[2], radius, 0.0, 0.0, 0.0, 0.0],
        Surface::Torus { axis: a, center: c, major, minor } => [a[0], a[1], a[2], c[0], c[1], c[2], major, minor],
    }
}

/// One record's fields: the code, `sub`, `a`, `b`, `c`, `d`, `x`, `y`.
struct Rec(u16, u16, u32, u32, u32, u32, f32, f32);

/// Each event as its record: its facet lists into `lists`, its strings into `strings` (by index).
fn encode(e: &Event, lists: &mut Vec<u32>, strings: &mut Vec<String>) -> Rec {
    let mut list = |facets: &[usize]| {
        let at = n32(lists.len());
        lists.extend(facets.iter().map(|&t| n32(t)));
        (at, n32(facets.len()))
    };
    let mut string = |s: String| {
        let at = strings.iter().position(|x| *x == s).unwrap_or_else(|| {
            strings.push(s);
            strings.len() - 1
        });
        n32(at)
    };
    match e {
        // a: the stage's number, b: its name (strings)
        Event::Stage { number, name, begun } => Rec(0, u16::from(*begun), string(number.clone()), string((*name).to_string()), 0, 0, 0.0, 0.0),
        Event::FillBegun => Rec(1, 0, 0, 0, 0, 0, 0.0, 0.0),
        // a: the region, sub: its kind, b, c: its facets (lists)
        Event::RegionAdded { region, kind: k, facets } => {
            let (at, n) = list(facets);
            Rec(2, kind(*k), n32(*region), at, n, 0, 0.0, 0.0)
        }
        // a: the region, b: the facet, c: the facet beside it, x: the score
        Event::Reached { region, facet, from, score } => Rec(3, 0, n32(*region), n32(*facet), n32(*from), 0, *score as f32, 0.0),
        // .. sub: the reason, d: the region that has it, x: the bend or the distance
        Event::NotReached { region, facet, from, why } => {
            let (sub, d, x) = refused(*why);
            Rec(4, sub, n32(*region), n32(*facet), n32(*from), d, x, 0.0)
        }
        // a: the region, b: the facet, c: the region that had it, sub: 0 grown, 1 claimed, 2 moved by the borders
        Event::Given { region, facet, was, how } => {
            let sub = match how {
                Given::Grown => 0,
                Given::Claimed => 1,
                Given::Bordered => 2,
            };
            Rec(5, sub, n32(*region), n32(*facet), was.map_or(NONE, n32), 0, 0.0, 0.0)
        }
        Event::Released { region, facet } => Rec(6, 0, n32(*region), n32(*facet), 0, 0, 0.0, 0.0),
        // a: from, b: into, sub: the kind refitted + 1 (0: none)
        Event::Merged { from, into, refitted } => Rec(7, refitted.map_or(0, |k| kind(k) + 1), n32(*from), n32(*into), 0, 0, 0.0, 0.0),
        // a: the region, sub: its kind + 256 when held, b: the facets fitted on, c: those at its last fit, d: why
        // (strings), x: the worst corner, y: the seconds
        Event::Refit { region, kind: k, on, held, worst, took, why, since } => {
            Rec(8, kind(*k) | (u16::from(*held) << 8), n32(*region), n32(*on), n32(*since), string((*why).to_string()), *worst as f32, *took as f32)
        }
        // a: the region (none: the one explored), b: the facet, sub: 0 added, 1 replaced (c: the facet out), 2 dropped
        Event::Cloud { region, facet, change } => {
            let (sub, c) = match change {
                CloudChange::Added => (0, NONE),
                CloudChange::Replaced(old) => (1, n32(*old)),
                CloudChange::Dropped => (2, NONE),
            };
            Rec(9, sub, region.map_or(NONE, n32), n32(*facet), c, 0, 0.0, 0.0)
        }
        // a: the region, b, c: its cloud's facets (lists)
        Event::CloudSet { region, facets } => {
            let (at, n) = list(facets);
            Rec(17, 0, n32(*region), at, n, 0, 0.0, 0.0)
        }
        // a: the name (strings), sub: begun
        Event::Phase { name, begun } => Rec(18, u16::from(*begun), string((*name).to_string()), 0, 0, 0, 0.0, 0.0),
        // sub: the kind, a: the facets, b: why (strings), c: fitted, y: the seconds
        Event::Fitted { kind: k, on, ok, why, took } => Rec(19, kind(*k), n32(*on), string((*why).to_string()), u32::from(*ok), 0, 0.0, *took as f32),
        // sub: done, a: the region, b: the other (none: NONE), c: what (strings), d: why (strings), x: the facets, y: the seconds
        Event::Tried { what, region, other, ok, why, count, took } => Rec(
            20,
            u16::from(*ok),
            n32(*region),
            other.map_or(NONE, n32),
            string((*what).to_string()),
            string((*why).to_string()),
            *count as f32,
            *took as f32,
        ),
        // a: the facets, c: what (strings), y: the seconds
        Event::Worked { what, count, took } => Rec(30, 0, n32(*count), 0, string((*what).to_string()), 0, 0.0, *took as f32),
        // sub: the kind, a: the region (none: the facets set aside last), b: its numbers' offset in the lists (the
        // surface's eight, then `on`: nine f64)
        Event::Surfaced { region, surface, on } => {
            let at = n32(lists.len());
            for x in numbers(surface).into_iter().chain([*on]) {
                let bits = x.to_bits();
                lists.extend([(bits & 0xffff_ffff) as u32, (bits >> 32) as u32]);
            }
            Rec(21, kind(surface.kind()), region.map_or(NONE, n32), at, 0, 0, 0.0, 0.0)
        }
        Event::ExploreBegun { seed } => Rec(10, 0, 0, n32(*seed), 0, 0, 0.0, 0.0),
        // a: the size, b: the facet
        Event::ExploreJoined { facet, size } => Rec(11, 0, n32(*size), n32(*facet), 0, 0, 0.0, 0.0),
        // x: the bend of the edge crossed (degrees)
        Event::ExploreReached { facet, from, bend } => Rec(12, 0, 0, n32(*facet), n32(*from), 0, *bend as f32, 0.0),
        Event::ExploreRefused { facet, from, why } => {
            let (sub, d, x) = refused(*why);
            Rec(13, sub, 0, n32(*facet), n32(*from), d, x, 0.0)
        }
        // sub: the kind + 256 when alive, a: the size, b: the facets fitted on, c: those facing off, d: why (strings), x:
        // the farthest corner, y: the seconds
        Event::ExploreFit { kind: k, size, on, far, away, alive, why, took } => {
            Rec(14, kind(*k) | (u16::from(*alive) << 8), n32(*size), n32(*on), n32(*away), string((*why).to_string()), *far as f32, *took as f32)
        }
        // a: the size, sub: the kind alive + 1 (0: none), b: why (strings)
        Event::ExploreVerdict { size, alive, why } => {
            Rec(15, alive.map_or(0, |k| kind(k) + 1), n32(*size), string((*why).to_string()), 0, 0, 0.0, 0.0)
        }
        // a: the size, b: the soft barriers, x: the nearest's distance past the curve (tolerances), y: the seconds
        Event::ExploreLevel { size, soft, nearest, took } => Rec(22, 0, n32(*size), n32(*soft), 0, 0, *nearest as f32, *took as f32),
        // sub: kept, a: the size, b: the facets joined since the last fit, c: the first off it (none: NONE), x: how far
        // (tolerances), y: the seconds
        Event::ExploreCheck { size, joined, off, by, kept, took } => {
            Rec(23, u16::from(*kept), n32(*size), n32(*joined), off.map_or(NONE, n32), 0, *by as f32, *took as f32)
        }
        // b: the seed, sub: the kind picked, a: its facets, c: the facets grown over
        Event::ExploreEnded { seed, kind: k, facets, grown } => Rec(16, kind(*k), n32(*facets), n32(*seed), n32(*grown), 0, 0.0, 0.0),
        // a: the size, b: the hypotheses open, c: the orphans
        Event::ExploreCheckpoint { size, live, orphans } => Rec(24, 0, n32(*size), n32(*live), n32(*orphans), 0, 0.0, 0.0),
        // sub: the kind + 256 x the change (steps::Change, in order), a: the hypothesis, b: its bin, c: the size, d: the
        // one dominating it (none: NONE)
        Event::ExploreHypothesis { id, kind: k, change, other, bin, size } => {
            Rec(25, kind(*k) | ((*change as u16) << 8), n32(*id), n32(*bin), n32(*size), other.map_or(NONE, n32), 0.0, 0.0)
        }
        // sub: the kind + 256 proven + 512 starved + 1024 ended + 2048 x how likely it is (Certainty, 0 the least), a: the hypothesis, b, c: its bin
        // (lists), d: its numbers' offset in the lists (eight f64 as Surfaced's, then misses, followed, born_with,
        // fitted_at, the arc its places span (degrees), n_eff, the places, the deviation, the hold limit, the new facets
        // (ExploreBin::fresh), the taper (NaN: no cone), the facets' area, their noise (degrees), and their
        // centroids' distances from the surface: the standard deviation, the largest less the least, its perimeters'
        // roughness (degrees) and how many they are, as f64, and its score as hypotheses are compared)
        Event::ExploreBin {
            id,
            surface,
            proven,
            starved,
            ended,
            facets,
            misses,
            followed,
            born_with,
            fitted_at,
            certainty,
            arc,
            taper,
            n_eff,
            places,
            deviation,
            limit,
            fresh,
            area,
            noise,
            spread,
            span,
            rough,
            perimeters,
            score,
            base,
            face_avg,
            face_max,
        } => {
            let (at, n) = list(facets);
            let p = n32(lists.len());
            let counts = [
                *misses as f64,
                *followed as f64,
                *born_with as f64,
                *fitted_at as f64,
                *arc,
                *n_eff,
                *places as f64,
                *deviation,
                *limit,
                *fresh as f64,
                taper.unwrap_or(f64::NAN),
                *area,
                *noise,
                *spread,
                *span,
                *rough,
                *perimeters as f64,
                *score,
                *face_avg,
                *face_max,
                *base,
            ];
            for x in numbers(surface).into_iter().chain(counts) {
                let bits = x.to_bits();
                lists.extend([(bits & 0xffff_ffff) as u32, (bits >> 32) as u32]);
            }
            let sub = kind(surface.kind())
                | (u16::from(*proven) << 8)
                | (u16::from(*starved) << 9)
                | (u16::from(*ended) << 10)
                | ((*certainty as u16) << 11);
            Rec(26, sub, n32(*id), at, n, p, 0.0, 0.0)
        }
        // sub: why (0 a corner off, x in tolerances of the kind; 1 an edge's midpoint off, x in what the edge allows;
        // 2 facing off, x degrees past what its edges allow; 3 bent otherwise than the surface across an edge, x degrees, c the
        // most it may, in thousandths of one), a: the hypothesis, b: the facet, y: the hold limit
        // it was held to (tolerances of the kind), d: its numbers' offset in the lists (two f64: its centroid's distance from the
        // surface, with its side, and the kind's tolerance)
        Event::ExploreMissed { facet, id, why, limit, centroid, tol } => {
            let p = n32(lists.len());
            for x in [*centroid, *tol] {
                let bits = x.to_bits();
                lists.extend([(bits & 0xffff_ffff) as u32, (bits >> 32) as u32]);
            }
            let (sub, x, most) = match *why {
                Missed::Corner(d) => (0, d, 0.0),
                Missed::Edge(d) => (1, d, 0.0),
                Missed::Facing(d) => (2, d, 0.0),
                Missed::Bend { by, limit } => (3, by, limit),
                Missed::Side => (4, 0.0, 0.0),
            };
            Rec(27, sub, n32(*id), n32(*facet), (1e3 * most).round() as u32, p, x as f32, *limit as f32)
        }
        // sub: 1 joined its bin, a: the hypothesis, b: the facet, c: its new facets
        // (ExploreBin::fresh), d: its misses, x: its following, y: its area
        Event::ExploreTally { id, facet, joined, fresh, misses, followed, area } => {
            Rec(28, u16::from(*joined), n32(*id), n32(*facet), n32(*fresh), n32(*misses), *followed as f32, *area as f32)
        }
        // a: the hypothesis, b: the facet, c: the bin's facet beside it, d: its numbers' offset in the lists (sixteen f64:
        // the weight of their unlikeness, how alike the two facets are, its cost, the farthest corner off, the hold limit,
        // the kind's tolerance, the farthest edge off in what it allows, the lean past what its edges allow in degrees
        // (NaN: not asked), the centre off, the most an edge allows, how far it bends otherwise than the
        // surface, the most it may, the hypothesis's noise with it, in degrees; its centroids' distances' standard deviation and
        // span with it, and its own centroid's, with its side)
        Event::ExploreAdmitted { id, facet, from, weight, alike, cost, held } => {
            let p = n32(lists.len());
            let h = held;
            let numbers = [
                *weight,
                *alike,
                *cost,
                h.corner,
                h.limit,
                h.tol,
                h.edge,
                h.lean.unwrap_or(f64::NAN),
                h.centre,
                h.most,
                h.bend,
                h.bend_limit,
                h.noise,
                h.spread,
                h.span,
                h.centroid,
            ];
            for x in numbers {
                let bits = x.to_bits();
                lists.extend([(bits & 0xffff_ffff) as u32, (bits >> 32) as u32]);
            }
            Rec(29, 0, n32(*id), n32(*facet), n32(*from), p, 0.0, 0.0)
        }
        // a: the facets scouted, b: the neighbours waiting, d: its numbers' offset in the lists (f64: the most scouted,
        // the misfits that rule a kind out, the reach; the last facet scouted (NaN:
        // none), the one beside it, how alike they are, what it cost; then each kind's four: the
        // facets scouted when last tried, its misfits, 1 while still to be decided, its open hypothesis (NaN: none)), sub: the
        // kinds told, in KINDS' order
        Event::ExploreScouted { size, area, most, last, waiting, reach, tries, kinds } => {
            let p = n32(lists.len());
            let l = last.map_or([f64::NAN; 4], |l| [l.facet as f64, l.from as f64, l.alike, l.cost]);
            let mut told = [[0.0, 0.0, 0.0, f64::NAN]; KINDS.len()];
            for s in kinds {
                told[usize::from(kind(s.kind))] =
                    [s.at as f64, s.misfits as f64, f64::from(u8::from(s.pending)), s.by.map_or(f64::NAN, |id| id as f64)];
            }
            let head = [*most as f64, *tries as f64, *reach];
            for x in head.into_iter().chain(l).chain(told.into_iter().flatten()).chain([*area]) {
                let bits = x.to_bits();
                lists.extend([(bits & 0xffff_ffff) as u32, (bits >> 32) as u32]);
            }
            Rec(31, KINDS.len() as u16, n32(*size), n32(*waiting), 0, p, 0.0, 0.0)
        }
        Event::ExploreDeciding(step) => deciding(step, lists),
    }
}

/// A step of the choice among the hypotheses: sub: which (as listed here), a: the hypothesis (none: NONE), b, c: small
/// numbers, d: its six numbers' offset in the lists (f64), each step's as listed here.
fn deciding(step: &Deciding, lists: &mut Vec<u32>) -> Rec {
    let flag = |b: bool| u32::from(b);
    let (sub, a, b, c, numbers) = match *step {
        // b: the walk's end, c: those open; the round's limit
        Deciding::Begun { open, last, limit } => (0, NONE, flag(last), n32(open), [limit, 0.0, 0.0, 0.0, 0.0, 0.0]),
        // b: how likely + 4 when proven + 8 x its kind, c: its facets; its spread, the least it counts as, the score
        Deciding::Weighed { id, kind: k, certainty, proven, deviation, spread, face, least, facets, score, base } => {
            (1, n32(id), certainty as u32 + 4 * flag(proven) + 8 * u32::from(kind(k)), n32(facets), [spread, least, score, deviation, face, base])
        }
        Deciding::First { id } => (4, n32(id), 0, 0, [0.0; 6]),
        // b: the lead, c: 1 when it takes it + 2 x by what (score, simpler, earlier) + 8 x among which (planes, curves, both);
        // its score, the lead's (with the face distance between curves alone)
        Deciding::Against { id, score, lead, best, takes, by, among } => {
            let among = match among {
                Among::Planes => 0,
                Among::Curves => 1,
                Among::Both => 2,
            };
            let by = match by {
                By::Score => 0,
                By::Simpler => 1,
                By::Earlier => 2,
            };
            (5, n32(id), n32(lead), flag(takes) + 2 * by + 8 * among, [score, best, 0.0, 0.0, 0.0, 0.0])
        }
        Deciding::Best(id) => (6, id.map_or(NONE, n32), 0, 0, [0.0; 6]),
        // b: passed, c: the test (1 proven, 2 rivals, 3 scouted); rivals: the facets needed, the least; scouted: how
        // many, the first missing (NaN: none)
        Deciding::Tested { id, test, passed } => {
            let (which, x, y) = match test {
                ClearTest::Proven => (1, 0.0, 0.0),
                ClearTest::Rivals { needs, least } => (2, needs, least as f64),
                ClearTest::Scouted { of, missing } => (3, of as f64, missing.map_or(f64::NAN, |u| u as f64)),
            };
            (7, n32(id), flag(passed), which, [x, y, 0.0, 0.0, 0.0, 0.0])
        }
        // b: a clear winner; the next round's limit (NaN: none)
        Deciding::RoundOver { clear, next } => (8, NONE, flag(clear), 0, [next.unwrap_or(f64::NAN), 0.0, 0.0, 0.0, 0.0, 0.0]),
        // b: the fit taken
        Deciding::LastFit { id, taken } => (9, n32(id), flag(taken), 0, [0.0; 6]),
        // c: the plane's facets
        Deciding::NoWinner { facets } => (10, NONE, 0, n32(facets), [0.0; 6]),
        // b: past its chord's own sag; how far it strays, the face tolerance
        Deciding::FaceOff { id, most, limit, past_sag } => (11, n32(id), flag(past_sag), 0, [most, limit, 0.0, 0.0, 0.0, 0.0]),
        Deciding::Pointed { id } => (12, n32(id), 0, 0, [0.0; 6]),
    };
    let d = n32(lists.len());
    for x in numbers {
        let bits = x.to_bits();
        lists.extend([(bits & 0xffff_ffff) as u32, (bits >> 32) as u32]);
    }
    Rec(32, sub, a, b, c, d, 0.0, 0.0)
}

/// The recorded events as the page reads them: the records, the lists and the strings.
pub fn encoded(events: &[(u64, Event)]) -> (Vec<u8>, Vec<u8>, Vec<String>) {
    let (mut out, mut lists, mut strings) = (Vec::with_capacity(events.len() * 40), Vec::new(), Vec::new());
    for (seq, e) in events {
        let Rec(code, sub, a, b, c, d, x, y) = encode(e, &mut lists, &mut strings);
        out.extend(seq.to_le_bytes());
        out.extend(code.to_le_bytes());
        out.extend(sub.to_le_bytes());
        for v in [a, b, c, d] {
            out.extend(v.to_le_bytes());
        }
        out.extend(x.to_le_bytes());
        out.extend(y.to_le_bytes());
        out.extend([0u8; 4]);
    }
    (out, lists.iter().flat_map(|v| v.to_le_bytes()).collect(), strings)
}

/// The recording `recorded` kept for the page (steps, step_lists, step_times), and what it needs to read them: the
/// info's fields (JSON, no braces: the events counted and kept, the codes', kinds', refusals' and changes' names, the
/// strings).
pub(crate) fn kept(st: &mut super::State, recorded: &untessellator_core::steps::Recorded) -> String {
    let (events, lists, strings) = encoded(&recorded.events);
    st.steps = events;
    st.step_lists = lists;
    st.step_times = recorded.times.iter().flat_map(|&(s, t)| [(s as f64).to_le_bytes(), t.to_le_bytes()]).flatten().collect();
    let names = |xs: &[&str]| xs.iter().map(|s| format!("\"{s}\"")).collect::<Vec<_>>().join(",");
    format!(
        "\"count\":{},\"kept\":{},\"truncated\":{},\"codes\":[{}],\"kinds\":[{}],\"refused\":[{}],\"changes\":[{}],\"strings\":[{}]",
        recorded.count,
        recorded.events.len(),
        recorded.truncated,
        names(&CODES),
        names(&KINDS),
        names(&REFUSED),
        names(&CHANGES),
        strings.iter().map(|s| format!("\"{}\"", esc(s))).collect::<Vec<_>>().join(",")
    )
}

/// Paints the input recording its decisions: the fine ones numbered `from` to `to` (sequence numbers, as f64: the
/// page's numbers), the clock read every `sample` events, at most `most` events kept; `tol`, `face` and `flow` as `paint`'s,
/// and the seams given (`seams`) barriers to the NG flow's walks as there.
/// 0 when recorded (steps, step_lists, step_times and info set), 1 on an error (info: {"error": ...}).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn steps(tol: f64, face: f64, flow: u32, from: f64, to: f64, sample: f64, most: f64) -> u32 {
    let given = |x: f64| (x.is_finite() && x > 0.0).then_some(x);
    let count = |x: f64, or: u64| if x.is_finite() && x >= 0.0 { x as u64 } else { or };
    let (data, seams) = {
        let st = &mut state();
        (std::mem::take(&mut st.input), seam_pairs(st))
    };
    let recorder = Steps::new(Window { from: count(from, 0), to: count(to, u64::MAX) }, count(sample, 256), count(most, 5_000_000) as usize);
    let (never, told) = (|| false, |_: Progress<'_>| {});
    let watch = Watch::new(&never, &told).with_clock(&page_clock).with_steps(&recorder);
    // the mesh painted whole: what is recorded numbers the facets as the file does
    let options = untessellator_core::pipeline::Options { bodies: false, ..asked(given(tol), given(face), flow) };
    let out = run_with_watch(&data, &options, &seams, &watch);
    drop(watch);
    let recorded = recorder.into_recorded();
    let mut st = state();
    match out {
        Ok(facets) => {
            let fields = kept(&mut st, &recorded);
            st.info = format!("{{\"facets\":{facets},{fields}}}").into_bytes();
            0
        }
        Err(e) => {
            st.steps = Vec::new();
            st.step_lists = Vec::new();
            st.step_times = Vec::new();
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_the_sample_brackets_decisions() {
        let _alone = super::super::alone();
        let data = std::fs::read("../../testdata/SampleBracket.stl").expect("the sample");
        state().input = data;
        assert_eq!(steps(0.0, 0.0, 0, 0.0, f64::INFINITY, 256.0, 1e9), 0);
        let st = state();
        assert!(st.steps.len() >= 40 && st.steps.len().is_multiple_of(40));
        let info = String::from_utf8_lossy(&st.info).to_string();
        assert!(info.contains("\"truncated\":false") && info.contains("explore_fit"), "{info}");
        // the first event: a stage begun, numbered 0
        assert_eq!(st.steps[..8], 0u64.to_le_bytes());
        assert_eq!(st.steps[8..10], 0u16.to_le_bytes());
        assert!(info.contains("\"changes\":[\"born\","), "{info}");
    }

    #[test]
    fn every_change_named() {
        use untessellator_core::steps::Change::{self, *};
        let all = [
            Born,
            Proven,
            Refitted,
            RefitRefused,
            Starved,
            Fed,
            Dominated,
            Refuted,
            Pruned,
            Won,
            Extended,
            Deviated,
            Overtaken,
            Forked,
            Outgrown,
            ForkRejected,
        ];
        // no wildcard: a new change fails to compile here until it is in `all` (and so in CHANGES)
        let last = |c: Change| match c {
            Born | Proven | Refitted | RefitRefused | Starved | Fed | Dominated | Refuted | Pruned | Won | Extended | Deviated | Overtaken
            | Forked | Outgrown => false,
            ForkRejected => true,
        };
        assert!(all.iter().enumerate().all(|(i, &c)| c as usize == i && last(c) == (i + 1 == all.len())));
        assert_eq!(CHANGES.len(), all.len(), "a change without a name in CHANGES");
    }
}
