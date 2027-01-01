//! The NG walk's order of operations (RFC 0001), read from its recorded events (the `steps` feature):
//! each hypothesis's life, the checkpoint's phases in order, the region's growth, the winner. Built only with the
//! feature (`cargo test --features steps --test explore`).

use super::*;
use std::collections::{HashMap, HashSet};
use untessellator::certainty::Certainty;
use untessellator::measurements::face_distance;
use untessellator::painting::{EXPLORER_NG_PHASES, ExplorerNg};
use untessellator::steps::{Among, By, Change, Deciding, Event, Steps, Window};
use untessellator::watch::Progress;

/// The events of exploring `m` from `seed` with the NG walk, in order.
/// The walk's decisions from `seed`: its whole recording but the hypotheses' snapshots (Event::ExploreBin, states
/// rather than decisions; checked by `each_hypothesis_is_snapshot_after_each_change_and_at_each_checkpoint`), the
/// scouting's (Event::ExploreScouted) and the facets missing a bin (Event::ExploreMissed, the why of a bin's test).
fn trace(m: &Mesh, seed: usize) -> Vec<Event> {
    recording(m, seed)
        .into_iter()
        .filter(|e| !matches!(e, Event::ExploreBin { .. } | Event::ExploreMissed { .. } | Event::ExploreScouted { .. }))
        .collect()
}

fn recording(m: &Mesh, seed: usize) -> Vec<Event> {
    let recorder = Steps::new(Window::ALL, 1 << 20, 1 << 24);
    let (never, told) = (|| false, |_: Progress<'_>| {});
    let watch = Watch::new(&never, &told).with_steps(&recorder);
    ExplorerNg::default().explore(seed, m, &vec![usize::MAX; m.count], FaceTol::Chord, m.exact(), &watch);
    drop(watch);
    let recorded = recorder.into_recorded();
    assert!(!recorded.truncated);
    recorded.events.into_iter().map(|(_, e)| e).collect()
}

/// The meshes the order is checked on, each with its seeds: primitives, faces joined tangent and at creases.
fn cases() -> Vec<(&'static str, Mesh, Vec<usize>)> {
    use shapes::{Profile, cylinder, plane, sphere, torus};
    let flat = plane(4.0, 3.0, 4, 3);
    let swept = [
        (
            "a plane strip into a fillet",
            Profile::start((0.0, 0.0)).line((6.0, 0.0), 3).arc((6.0, 5.0), 90.0, 6).tangent_line(10.0, 2).extrude(5.0, 2),
        ),
        ("two cones at a crease", Profile::start((5.0, 0.0)).line((6.0, 3.0), 3).line((8.0, 5.0), 3).revolve(&quarter())),
        (
            "a cup",
            Profile::start((2.0, 0.0)).line((8.0, 0.0), 3).arc((8.0, 2.0), 90.0, 4).line((10.0, 8.0), 3).line((11.0, 10.0), 2).revolve(&quarter()),
        ),
    ];
    let mut out: Vec<(&str, Mesh, Vec<usize>)> = vec![
        ("a plane patch", flat.mesh(), vec![0, 11]),
        ("two planes at a crease", flat.clone().and(&flat.map(|[x, y, _]| [0.0, y, x])).mesh(), vec![0, 47]),
        ("a quarter cylinder", cylinder(5.0, 4.0, 3, 0.0, 90.0, 12).mesh(), vec![0, 36]),
        ("a torus's outer quarter", torus(10.0, 2.0, -45.0, 45.0, 6, 0.0, 60.0, 12).mesh(), vec![0, 72]),
        ("a sphere's band", sphere(5.0, -40.0, 40.0, 6, 0.0, 90.0, 12).mesh(), vec![0, 35, 70, 105]),
    ];
    for (name, s) in swept {
        let seeds = s.faces().iter().map(|f| f[f.len() / 2]).collect();
        out.push((name, s.soup.mesh(), seeds));
    }
    out
}

/// Every trace of every case and seed, named.
fn traces() -> Vec<(String, Vec<Event>)> {
    cases().into_iter().flat_map(|(name, m, seeds)| seeds.into_iter().map(move |t| (format!("{name}, from {t}"), trace(&m, t)))).collect()
}

/// The hypothesis events of a trace: (id, change, other, bin, size).
fn changes(events: &[Event]) -> Vec<(usize, Change, Option<usize>, usize, usize)> {
    events
        .iter()
        .filter_map(|e| match *e {
            Event::ExploreHypothesis { id, change, other, bin, size, .. } => Some((id, change, other, bin, size)),
            _ => None,
        })
        .collect()
}

/// Each hypothesis's kind.
fn kinds_of(events: &[Event]) -> HashMap<usize, Kind> {
    let born = events.iter().filter_map(|e| if let Event::ExploreHypothesis { id, kind, .. } = *e { Some((id, kind)) } else { None });
    born.collect()
}

fn ends(c: Change) -> bool {
    matches!(c, Change::Dominated | Change::Refuted | Change::Pruned | Change::Deviated | Change::Overtaken | Change::Outgrown | Change::ForkRejected)
}

#[test]
fn a_walk_begins_first_ends_last_and_wins_once_just_before_it_ends() {
    for (name, events) in traces() {
        let explore: Vec<&Event> = events.iter().filter(|e| matches!(e, Event::ExploreBegun { .. } | Event::ExploreEnded { .. })).collect();
        assert!(matches!(events.first(), Some(Event::ExploreBegun { .. })), "{name}: begins with {:?}", events.first());
        assert!(matches!(events.last(), Some(Event::ExploreEnded { .. })), "{name}: ends with {:?}", events.last());
        assert_eq!(explore.len(), 2, "{name}: one walk");
        let won: Vec<usize> =
            events.iter().enumerate().filter(|(_, e)| matches!(e, Event::ExploreHypothesis { change: Change::Won, .. })).map(|(k, _)| k).collect();
        assert!(won.len() <= 1, "{name}: won {} times", won.len());
        if let Some(&k) = won.first() {
            // after the last checkpoint and the last facet joined; only its last fit (ExploreFit) between it and the end
            let last_checkpoint = events.iter().rposition(|e| matches!(e, Event::ExploreCheckpoint { .. }));
            let last_join = events.iter().rposition(|e| matches!(e, Event::ExploreJoined { .. }));
            assert!(last_checkpoint.is_none_or(|c| c < k) && last_join.is_none_or(|j| j < k), "{name}: won before the walk was done");
            assert!(events[k + 1..events.len() - 1].iter().all(|e| matches!(e, Event::ExploreFit { .. })), "{name}: more after the win");
            // the kind ended with is the winner's
            let (Event::ExploreHypothesis { kind, .. }, Some(Event::ExploreEnded { kind: ended, .. })) = (&events[k], events.last()) else {
                unreachable!()
            };
            assert_eq!(kind, ended, "{name}");
        }
    }
}

#[test]
fn each_hypothesis_is_born_first_numbered_in_birth_order_and_nothing_follows_its_end() {
    for (name, events) in traces() {
        let mut born = 0;
        let mut ended: HashMap<usize, Change> = HashMap::new();
        let mut proven: HashMap<usize, usize> = HashMap::new();
        let kinds = kinds_of(&events);
        for (id, change, other, _, _) in changes(&events) {
            if matches!(change, Change::Born | Change::Forked) {
                assert_eq!(id, born, "{name}: born out of order");
                born += 1;
                continue;
            }
            assert!(id < born, "{name}: hypothesis {id} {change:?} before it was born");
            assert!(!ended.contains_key(&id), "{name}: hypothesis {id} {change:?} after it {:?}", ended[&id]);
            if change == Change::Proven {
                *proven.entry(id).or_insert(0) += 1;
                assert_eq!(proven[&id], 1, "{name}: hypothesis {id} proven twice");
            }
            if change == Change::Dominated {
                let by = other.expect("a domination names who dominates");
                assert!(by < born && by != id && !ended.contains_key(&by), "{name}: {id} dominated by {by}, not open");
                assert!(kinds[&by] == kinds[&id], "{name}: {id} dominated by {by}, of another kind");
            }
            if ends(change) {
                ended.insert(id, change);
            }
        }
    }
}

/// The phases each change may be made in (EXPLORER_NG_PHASES' indices); none: outside them.
fn made_in(c: Change) -> &'static [usize] {
    match c {
        Change::Proven => &[0, 1, 2],
        // the surer one of a kind ends the other as it is born
        Change::Born | Change::Dominated => &[0],
        Change::Starved | Change::Forked | Change::ForkRejected => &[1],
        Change::Refitted | Change::RefitRefused => &[1],
        Change::Won => &[],
        // made by no NG walk
        Change::Fed | Change::Refuted | Change::Deviated | Change::Pruned | Change::Extended | Change::Overtaken | Change::Outgrown => &[],
    }
}

#[test]
fn a_round_has_every_births_then_follows_each_then_looks_for_a_clear_winner() {
    for (name, events) in traces() {
        // the phases begun since the round's first checkpoint (one for each kind), and the one open
        let (mut seen, mut open, mut kinds): (Vec<usize>, Option<usize>, usize) = (Vec::new(), None, 0);
        // any births, each kind followed once, compared once (the last round of all: not)
        let whole = |seen: &[usize]| {
            let births = seen.iter().take_while(|&&k| k == 0).count();
            matches!(seen[births..], [1, 1, 1, 1, 1] | [1, 1, 1, 1, 1, 2])
        };
        for e in &events {
            match *e {
                Event::ExploreCheckpoint { .. } => {
                    assert_eq!(open, None, "{name}: a checkpoint inside a phase");
                    if kinds % 5 == 0 {
                        assert!(kinds == 0 || whole(&seen), "{name}: a round's phases {seen:?}");
                        seen.clear();
                    }
                    kinds += 1;
                }
                Event::Phase { name: p, begun } => {
                    let k = EXPLORER_NG_PHASES.iter().position(|&q| q == p).unwrap_or_else(|| panic!("{name}: phase {p}"));
                    if begun {
                        assert_eq!(open, None, "{name}: {p} begun inside another");
                        seen.push(k);
                        open = Some(k);
                    } else {
                        assert_eq!(open, Some(k), "{name}: {p} ended, not begun");
                        open = None;
                    }
                }
                Event::ExploreHypothesis { change, id, .. } => {
                    let may = made_in(change);
                    // the winner told, or an unproven one's proof as the open ones are compared at the end: outside them
                    let right = if may.is_empty() { change == Change::Won && open.is_none() } else { open.is_none_or(|k| may.contains(&k)) };
                    assert!(right, "{name}: hypothesis {id} {change:?} in phase {open:?}");
                }
                Event::ExploreJoined { .. } => assert!(open.is_none(), "{name}: a facet scouted in phase {open:?}"),
                _ => {}
            }
        }
        assert!(kinds > 0 && kinds % 5 == 0 && whole(&seen), "{name}: the last round's phases {seen:?}");
    }
}

/// Scouting is done before any surface is tried, every kind is tried before any hypothesis grows, and the walk ends only
/// after a whole round, whatever the first of them holds: no kind wins for the others not having been tried.
#[test]
fn every_kind_is_tried_and_grown_before_one_wins() {
    let (mut wider, mut planes) = (0, 0);
    for (name, m, seeds) in cases() {
        for seed in seeds {
            let (mut turns, mut followed, mut tried, mut winner) = (0, 0, HashSet::new(), None);
            for e in recording(&m, seed) {
                match e {
                    Event::ExploreCheckpoint { .. } => {
                        assert_eq!(followed % 5, 0, "{name}, from {seed}: births of a round before the last one's following is done");
                        turns += 1;
                    }
                    Event::ExploreJoined { .. } => assert_eq!(turns, 0, "{name}, from {seed}: a facet scouted after a surface was tried"),
                    Event::ExploreFit { kind, .. } if turns <= 5 && followed == 0 => _ = tried.insert(kind),
                    Event::Phase { name: "exploring: following", begun: true, .. } => {
                        assert_eq!(turns % 5, 0, "{name}, from {seed}: one grown with kinds not tried yet");
                        followed += 1;
                    }
                    Event::ExploreHypothesis { change, kind, .. } => match change {
                        Change::Forked => wider += usize::from(turns > 5),
                        Change::Won => winner = Some(kind),
                        _ => {}
                    },
                    _ => {}
                }
            }
            assert_eq!((turns % 5, followed), (0, turns), "{name}, from {seed}: ended within a round");
            if winner == Some(Kind::Plane) && m.count >= 96 {
                planes += 1;
                assert!(tried.len() > 1, "{name}, from {seed}: a plane won, only {tried:?} tried");
            }
        }
    }
    assert!(planes > 0 && wider > 0, "{planes} planes won, {wider} forks in a wider round");
}

#[test]
fn births_happen_only_in_their_phase_and_the_live_count_matches_them() {
    for (name, events) in traces() {
        let (mut open, mut forks, mut in_births) = (0usize, 0, false);
        for e in &events {
            match *e {
                Event::ExploreCheckpoint { live, .. } => {
                    assert_eq!(live, open, "{name}: the checkpoint counts {live} open, the events {open}");
                    assert!(open <= 5 + forks, "{name}: {open} open, more than one of a kind and its {forks} forks");
                }
                Event::Phase { name: p, begun } if p == EXPLORER_NG_PHASES[0] => in_births = begun,
                Event::ExploreHypothesis { change: Change::Born, .. } => {
                    assert!(in_births, "{name}: a birth outside its phase");
                    open += 1;
                }
                // beside the one it is forked from
                Event::ExploreHypothesis { change: Change::Forked, .. } => (open, forks) = (open + 1, forks + 1),
                Event::ExploreHypothesis { change, .. } if ends(change) => open -= 1,
                _ => {}
            }
        }
    }
}

#[test]
fn scouting_grows_one_facet_at_a_time_and_every_event_names_its_size() {
    for (name, events) in traces() {
        let mut size = 1;
        for e in &events {
            match *e {
                Event::ExploreJoined { size: s, .. } => {
                    assert_eq!(s, size + 1, "{name}: joined at {s} after {size}");
                    size = s;
                }
                Event::ExploreHypothesis { size: s, .. } | Event::ExploreCheckpoint { size: s, .. } => {
                    assert_eq!(s, size, "{name}: {e:?} at a region of {size}");
                }
                Event::ExploreEnded { grown, .. } => assert_eq!(grown, size, "{name}"),
                _ => {}
            }
        }
    }
}

#[test]
fn the_same_walk_twice_records_the_same_decisions() {
    // the timed events aside (their seconds differ): the joins, checkpoints and hypotheses
    let decisions = |events: Vec<Event>| -> Vec<Event> {
        events
            .into_iter()
            .filter(|e| {
                matches!(
                    e,
                    Event::ExploreJoined { .. } | Event::ExploreCheckpoint { .. } | Event::ExploreHypothesis { .. } | Event::ExploreEnded { .. }
                )
            })
            .collect()
    };
    for (name, m, seeds) in cases() {
        for t in seeds {
            assert_eq!(decisions(trace(&m, t)), decisions(trace(&m, t)), "{name}, from {t}");
        }
    }
}

#[test]
#[ignore = "known fault: from the strip's first facet the walk ends with a cylinder on 8 facets (the strip and the \
            fillet's first), not its plane: a cylinder passes exactly through their three rows of corners, and three \
            rows tell a cylinder from two planes no better than a real fillet of two chords does"]
fn a_plane_strip_into_a_fillet_holds_the_plane_and_the_fillet_apart() {
    use shapes::Profile;
    let s = Profile::start((0.0, 0.0)).line((1.0, 0.0), 1).arc((1.0, 5.0), 90.0, 6).tangent_line(10.0, 2).extrude(5.0, 2);
    let m = s.soup.mesh();
    let faces = s.faces();
    // from the fillet's middle: a cylinder born and winning; a plane, if born, never winning
    let events = trace(&m, faces[1][faces[1].len() / 2]);
    let c = changes(&events);
    let kinds: HashMap<usize, Kind> = events
        .iter()
        .filter_map(|e| match *e {
            Event::ExploreHypothesis { id, kind, change: Change::Born | Change::Forked, .. } => Some((id, kind)),
            _ => None,
        })
        .collect();
    let won = c.iter().find(|h| h.1 == Change::Won).map(|h| h.0);
    assert_eq!(won.map(|w| kinds[&w]), Some(Kind::Cylinder), "{c:?}");
    // from the strip, fewer facets than any kind is born on: no curve takes it, its plane the answer
    let events = trace(&m, faces[0][0]);
    assert!(matches!(events.last(), Some(Event::ExploreEnded { kind: Kind::Plane, .. })), "{:?}", events.last());
}

/// Each hypothesis grows a region of its own: one piece holding the seed, whatever was scouted or another holds; some
/// facets in two bins, and some past the facets scouted.
#[test]
fn each_bin_is_one_piece_holding_the_seed_apart_from_scouting() {
    let (mut past, mut shared) = (0, 0);
    for (name, m, seeds) in cases() {
        for seed in seeds {
            let mut scouted = HashSet::from([seed]);
            let mut bins: HashMap<usize, HashSet<usize>> = HashMap::new();
            for e in recording(&m, seed) {
                match e {
                    Event::ExploreJoined { facet, .. } => {
                        scouted.insert(facet);
                    }
                    Event::ExploreBin { id, facets, .. } => {
                        let bin: HashSet<usize> = facets.iter().copied().collect();
                        assert_eq!(bin.len(), facets.len(), "{name}, from {seed}: hypothesis {id} holds a facet twice");
                        let (mut seen, mut at) = (HashSet::from([seed]), vec![seed]);
                        while let Some(f) = at.pop() {
                            at.extend(m.adjacency[f].iter().map(|e| e.neighbor).filter(|u| bin.contains(u) && seen.insert(*u)));
                        }
                        assert_eq!(seen, bin, "{name}, from {seed}: hypothesis {id}'s bin in pieces, or without the seed");
                        past += usize::from(!bin.is_subset(&scouted));
                        shared += usize::from(bins.iter().any(|(&other, b)| other != id && !b.is_disjoint(&bin)));
                        bins.insert(id, bin);
                    }
                    _ => {}
                }
            }
        }
    }
    assert!(past > 0 && shared > 0, "no bin past the facets scouted ({past}), or none sharing facets ({shared})");
}

/// The changes the cases above make, so the order tests see them.
#[test]
fn the_cases_exercise_births_proofs_refits_starving_domination_and_wins() {
    let mut seen: Vec<Change> = traces().iter().flat_map(|(_, e)| changes(e)).map(|c| c.1).collect();
    seen.sort_by_key(|c| *c as u8);
    seen.dedup();
    for c in [Change::Born, Change::Proven, Change::Refitted, Change::Starved, Change::Forked, Change::Won] {
        assert!(seen.contains(&c), "no {c:?} in {seen:?}");
    }
}

#[test]
fn each_hypothesis_is_snapshot_after_each_change_and_at_each_checkpoint() {
    for (name, m, seeds) in cases() {
        for t in seeds {
            let events = recording(&m, t);
            // the hypotheses open: (bin) as their last change said
            let mut open: HashMap<usize, usize> = HashMap::new();
            for (k, e) in events.iter().enumerate() {
                match *e {
                    Event::ExploreHypothesis { id, change, bin, .. } => {
                        // its snapshot next: the same bin, ended once its change ends it
                        let Some(Event::ExploreBin { id: s, facets, ended, .. }) = events.get(k + 1) else {
                            panic!("{name}, from {t}: hypothesis {id}'s {change:?} not followed by its snapshot")
                        };
                        assert_eq!((*s, facets.len()), (id, bin), "{name}, from {t}: {change:?}");
                        assert_eq!(*ended, ends(change), "{name}, from {t}: hypothesis {id}'s {change:?}");
                        if ends(change) {
                            open.remove(&id);
                        } else {
                            open.insert(id, bin);
                        }
                    }
                    Event::ExploreCheckpoint { .. } => {
                        // every open one, each once, its bin from the region's facets
                        let mut seen: Vec<usize> = events[k + 1..]
                            .iter()
                            .map_while(|e| match e {
                                Event::ExploreBin { id, facets, .. } => {
                                    assert!(facets.iter().all(|&f| f < m.count), "{name}, from {t}");
                                    Some(*id)
                                }
                                _ => None,
                            })
                            .collect();
                        seen.sort_unstable();
                        let mut want: Vec<usize> = open.keys().copied().collect();
                        want.sort_unstable();
                        assert_eq!(seen, want, "{name}, from {t}: a checkpoint's snapshots");
                    }
                    _ => {}
                }
            }
        }
    }
}

/// A flat rectangle: 6 x 6 unit cells inside, each halved, and round them one row of cells 3 wide (those beside the
/// inner ones 1 x 3, the corners 3 x 3), halved too, listed first (so by index the walk would take them first). Alike
/// facets inside, long ones round them unlike them, every step 0. The ring's facets and the inner ones.
fn ringed_rectangle() -> (Mesh, Vec<usize>, Vec<usize>) {
    let mut soup = shapes::Soup::default();
    let at = [0.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 12.0];
    let p = |i: usize, j: usize| [at[i], at[j], 0.0];
    let inside = |i: usize, j: usize| (1..7).contains(&i) && (1..7).contains(&j);
    let (mut ring, mut inner) = (Vec::new(), Vec::new());
    for pass in [false, true] {
        for (i, j) in (0..8).flat_map(|i| (0..8).map(move |j| (i, j))).filter(|&(i, j)| inside(i, j) == pass) {
            (if pass { &mut inner } else { &mut ring }).extend([soup.count(), soup.count() + 1]);
            soup.quad(p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1));
        }
    }
    (soup.mesh(), ring, inner)
}

/// The facets in the order they were scouted.
fn joined_order(events: &[Event]) -> Vec<usize> {
    events.iter().filter_map(|e| if let Event::ExploreJoined { facet, .. } = *e { Some(facet) } else { None }).collect()
}

#[test]
fn scouting_and_following_take_alike_facets_before_unlike_ones() {
    // only likeness holds the ring (numbered first) back
    use untessellator::similarity::score;
    let (m, ring, inner) = ringed_rectangle();
    assert_eq!(m.count, ring.len() + inner.len());
    // the mesh as meant: the inner facets alike, the ring's unlike them (0.7 between them)
    let in_ring: HashSet<usize> = ring.iter().copied().collect();
    let (mut within, mut across) = (f64::INFINITY, 0f64);
    for &f in &inner {
        for e in &m.adjacency[f] {
            let s = score(&m, f, e.neighbor);
            if in_ring.contains(&e.neighbor) { across = across.max(s) } else { within = within.min(s) }
        }
    }
    assert!(within >= 0.7 && across < 0.7, "alike within {within}, across {across}");
    let mut waited = 0;
    for seed in [inner[0], inner[inner.len() / 2], inner[inner.len() - 1]] {
        let events = recording(&m, seed);
        // scouted: no unlike facet while an alike one as near the seed or nearer is open beside the region
        let order = joined_order(&events);
        assert!(!order.is_empty(), "from {seed}: nothing scouted");
        let far = |u: usize| (0..3).map(|k| (m.centroids[u][k] - m.centroids[seed][k]).powi(2)).sum::<f64>().sqrt();
        let mut region = HashSet::from([seed]);
        for &u in &order {
            let open: HashSet<usize> =
                region.iter().flat_map(|&f| m.adjacency[f].iter().map(|e| e.neighbor)).filter(|v| !region.contains(v)).collect();
            for &v in open.iter().filter(|&&v| !in_ring.contains(&v)) {
                assert!(!in_ring.contains(&u) || far(v) > far(u), "from {seed}: unlike facet {u} scouted before {v}, alike and no farther");
            }
            // an alike one taken though an unlike one nearer is open
            waited += usize::from(!in_ring.contains(&u) && open.iter().any(|v| in_ring.contains(v) && far(*v) < far(u)));
            region.insert(u);
        }
        // followed, every facet on the plane: no unlike one before every alike one is in the bin
        let mut bin: HashSet<usize> = HashSet::new();
        for e in &events {
            match e {
                Event::ExploreBin { id: 0, facets, .. } => bin.extend(facets),
                Event::ExploreAdmitted { id: 0, facet, .. } => {
                    let left = inner.iter().filter(|f| !bin.contains(f)).count();
                    assert!(left == 0 || !in_ring.contains(facet), "from {seed}: unlike facet {facet} joined, {left} alike ones left");
                    bin.insert(*facet);
                }
                _ => {}
            }
        }
        // one plane holding all
        let Some(Event::ExploreEnded { kind, facets, .. }) = events.last() else { panic!("from {seed}: no end") };
        assert_eq!((*kind, *facets), (Kind::Plane, m.count), "from {seed}");
    }
    assert!(waited > 0, "no unlike facet ever waited for an alike one farther off");
}

#[test]
fn a_facet_left_out_of_a_bin_is_told_why_with_how_far_past_the_test() {
    use untessellator::steps::Missed;
    let mut corners = 0;
    for (name, m, seeds) in cases() {
        for seed in seeds {
            // each hypothesis's bin as its last snapshot and the tallies since make it
            let mut bins: HashMap<usize, HashSet<usize>> = HashMap::new();
            for e in recording(&m, seed) {
                match e {
                    Event::ExploreBin { id, facets, .. } => {
                        bins.insert(id, facets.into_iter().collect());
                    }
                    Event::ExploreTally { id, facet, joined: true, .. } => {
                        bins.entry(id).or_default().insert(facet);
                    }
                    Event::ExploreMissed { facet, id, why, limit, .. } => {
                        let bin = bins.get(&id).unwrap_or_else(|| panic!("{name}, from {seed}: hypothesis {id} missed before it was born"));
                        assert!(!bin.contains(&facet), "{name}, from {seed}: facet {facet} missed, in {id}'s bin");
                        let beside = m.adjacency[facet].iter().any(|e| bin.contains(&e.neighbor));
                        assert!(beside, "{name}, from {seed}: facet {facet} missed, not beside {id}'s bin");
                        // the hypothesis's hold limit: never under HOLD_TIMES (1.1) tolerances, to rounding
                        assert!(limit >= 1.1 - 1e-9 && limit.is_finite(), "{name}, from {seed}: facet {facet} held to {limit} tolerances");
                        // each test's number past its limit: a corner past the limit, an edge past what it allows, a
                        // facing past its edges' lean
                        let past = match why {
                            Missed::Corner(d) => d > limit,
                            Missed::Edge(d) => d > 1.0,
                            Missed::Facing(d) => d > 0.0,
                            Missed::Bend { by, limit } => by > limit,
                            Missed::Side => true,
                        };
                        assert!(past, "{name}, from {seed}: facet {facet} out of hypothesis {id}'s bin by {why:?}, within its test");
                        corners += usize::from(matches!(why, Missed::Corner(_)));
                    }
                    _ => {}
                }
            }
        }
    }
    // the creases' far faces lie off the near faces' surfaces
    assert!(corners > 0, "no facet ever left out of a bin for a corner off it");
}

/// Between a hypothesis's snapshots, its tallies carry it as the walk holds it: the facets they say joined its bin,
/// appended to the last snapshot's, are the bin wherever its next snapshot finds it unchanged by a refit (a refit,
/// extension or end rebuilds it, and snapshots it), and the counters they carry are the next snapshot's.
#[test]
fn the_tallies_carry_each_bin_and_its_counters_between_its_snapshots() {
    let mut checked = 0;
    for (name, m, seeds) in cases() {
        for seed in seeds {
            // per hypothesis: the bin as the last snapshot and the tallies since make it, and the counters
            let mut held: HashMap<usize, (Vec<usize>, usize, usize, usize)> = HashMap::new();
            let mut rebuilt: HashSet<usize> = HashSet::new();
            for e in recording(&m, seed) {
                match e {
                    Event::ExploreTally { id, facet, joined, fresh, misses, followed, .. } => {
                        if let Some(h) = held.get_mut(&id) {
                            if joined {
                                h.0.push(facet);
                            }
                            (h.1, h.2, h.3) = (fresh, misses, followed);
                        }
                    }
                    Event::ExploreHypothesis { id, .. } => {
                        rebuilt.insert(id);
                    }
                    Event::ExploreBin { id, facets, fresh, misses, followed, area, .. } => {
                        let want: f64 = facets.iter().map(|&t| m.areas[t]).sum();
                        assert!((area - want).abs() <= 1e-9 * want, "{name}, from {seed}: hypothesis {id}'s area {area}, its facets' {want}");
                        if let Some(h) = held.get(&id).filter(|_| !rebuilt.contains(&id)) {
                            assert_eq!(h.0, facets, "{name}, from {seed}: hypothesis {id}'s bin");
                            assert_eq!((h.1, h.2, h.3), (fresh, misses, followed), "{name}, from {seed}: hypothesis {id}'s counters");
                            checked += 1;
                        }
                        rebuilt.remove(&id);
                        held.insert(id, (facets, fresh, misses, followed));
                    }
                    _ => {}
                }
            }
        }
    }
    assert!(checked > 0, "no snapshot followed tallies unchanged");
}

/// Every facet the walk takes into a bin is told why just before (ExploreAdmitted), and the measures it gives pass
/// the test: its farthest corner within the limit, its edges within what they allow, its facing within what its edges
/// allow or its centre within the most they allow, its bend within what the hypothesis's noise allows.
#[test]
fn a_facet_joining_a_bin_is_told_why_with_measures_that_pass() {
    let mut told = 0;
    for (name, m, seeds) in cases() {
        for seed in seeds {
            let (mut last, mut noises) = (None, HashMap::new());
            for e in recording(&m, seed) {
                match e {
                    Event::ExploreBin { id, noise, facets, .. } => {
                        assert!(noise >= 0.0 && noise.is_finite(), "{name}, from {seed}: hypothesis {id}'s noise {noise}");
                        // the seed alone has shown no edge yet
                        assert!(facets.len() > 1 || noise == 5.0, "{name}, from {seed}: hypothesis {id} begins at {noise}");
                        noises.insert(id, noise);
                    }
                    Event::ExploreAdmitted { id, facet, weight, alike, cost, held, .. } => {
                        let h = held;
                        assert!(h.corner <= h.limit, "{name}, from {seed}: facet {facet} into {id}: corner {} past {}", h.corner, h.limit);
                        assert!(h.edge <= 1.0, "{name}, from {seed}: facet {facet} into {id}: edge {}", h.edge);
                        assert!(h.lean.is_none_or(|l| l <= 0.0 || h.centre <= h.most), "{name}, from {seed}: facet {facet} into {id}: {h:?}");
                        assert!(h.bend <= h.bend_limit, "{name}, from {seed}: facet {facet} into {id}: {h:?}");
                        // the mean moves towards the edge taken, never past it
                        let was = noises.insert(id, h.noise).unwrap_or(5.0);
                        assert!(h.noise <= was.max(h.bend) + 1e-12, "{name}, from {seed}: facet {facet} into {id}: noise {was}, then {h:?}");
                        assert!((0.0..=1.0).contains(&alike), "{name}, from {seed}: facet {facet}'s likeness {alike}");
                        let want = h.corner / h.limit + weight * (1.0 - alike);
                        assert!((cost - want).abs() < 1e-9, "{name}, from {seed}: facet {facet} into {id} costs {cost}, not {want}");
                        last = Some((id, facet));
                    }
                    Event::ExploreTally { id, facet, joined: true, .. } => {
                        let (lid, lf) = last.take().unwrap_or_else(|| panic!("{name}, from {seed}: facet {facet} into {id} untold"));
                        assert_eq!((lid, lf), (id, facet), "{name}, from {seed}: told of another join");
                        told += 1;
                    }
                    _ => {}
                }
            }
        }
    }
    assert!(told > 0, "no join told");
}

/// A hypothesis's spread is its facets' centroids' distances from its surface, as counted anew at each snapshot, however many
/// facets joined one by one since its fit; and the last facet's join told the same. Each facet tested is told with its own.
#[test]
fn a_hypothesis_s_spread_is_that_of_its_facets_centroids() {
    let (mut counted, mut followed, mut missed) = (0, 0, 0);
    for (name, m, seeds) in cases() {
        for seed in seeds {
            // what the last facet to join was told with, until a change of the hypothesis's surface
            let mut joined: HashMap<usize, (Surface, f64, f64)> = HashMap::new();
            let mut surfaces: HashMap<usize, Surface> = HashMap::new();
            for e in recording(&m, seed) {
                match e {
                    Event::ExploreMissed { facet, id, centroid, .. } => {
                        assert_eq!(centroid, surfaces[&id].distance(m.centroids[facet]), "{name}, from {seed}: {facet} off {id}");
                        missed += 1;
                    }
                    Event::ExploreAdmitted { id, facet, held, .. } => {
                        assert_eq!(held.centroid, surfaces[&id].distance(m.centroids[facet]), "{name}, from {seed}: {facet} into {id}");
                        joined.insert(id, (surfaces[&id], held.spread, held.span));
                    }
                    Event::ExploreBin { id, surface, facets, spread, span, score, base, face_avg, face_max, .. } => {
                        let off: Vec<f64> = facets.iter().map(|&t| surface.distance(m.centroids[t])).collect();
                        let mean = off.iter().sum::<f64>() / off.len() as f64;
                        let want = (off.iter().map(|d| (d - mean).powi(2)).sum::<f64>() / off.len() as f64).sqrt();
                        let wide = off.iter().copied().fold(f64::MIN, f64::max) - off.iter().copied().fold(f64::MAX, f64::min);
                        let near = 1e-9 * m.diagonal;
                        assert!((spread - want).abs() < near, "{name}, from {seed}: {id}'s spread {spread}, not {want}");
                        assert!((span - wide).abs() < near, "{name}, from {seed}: {id}'s span {span}, not {wide}");
                        // its score: its facets over its farthest corner off and the tenth power of the spread, in the mesh's tolerance; past
                        // its kind's free parameters each at least the mesh's rounding (Mesh::rounding)
                        let n = facets.len() as f64;
                        if facets.len() > 7 {
                            let least = m.rounding;
                            let far = facets
                                .iter()
                                .flat_map(|&f| (0..3).map(|k| surface.distance(m.corner(f, k)).abs()).collect::<Vec<_>>())
                                .fold(0.0, f64::max);
                            let faces: Vec<f64> = facets.iter().map(|&f| face_distance(f, &m, &surface)).collect();
                            let avg = faces.iter().sum::<f64>() / n;
                            assert!(
                                face_avg == avg && face_max == faces.iter().copied().fold(0.0, f64::max),
                                "{name}, from {seed}: {id}'s face distances"
                            );
                            let want = n / ((far.max(least) / m.exact()) * (avg.max(least) / m.exact()) * (spread.max(least) / m.exact()).powf(0.1));
                            let without = n / (far.max(least) / m.exact());
                            assert!(
                                (base - without).abs() <= 1e-12 * without,
                                "{name}, from {seed}: {id}'s score without the face distance {base}, not {without}"
                            );
                            assert!((score - want).abs() <= 1e-12 * want, "{name}, from {seed}: {id}'s score {score}, not {want}");
                        }
                        if let Some((_, s, w)) = joined.remove(&id).filter(|(s, ..)| *s == surface) {
                            assert_eq!((s, w), (spread, span), "{name}, from {seed}: {id}'s last facet told otherwise");
                            followed += 1;
                        }
                        surfaces.insert(id, surface);
                        counted += 1;
                    }
                    _ => {}
                }
            }
        }
    }
    assert!(counted > 0 && followed > 0 && missed > 0, "{counted} counted, {followed} after a facet joined, {missed} not held");
}

/// A hypothesis grows likelier as its bin grows by following, with no fit between: its surface the same from one
/// snapshot to the next, its places more. (Fitted again on the same bin it may come out likelier too, its bin then no larger.)
#[test]
fn a_hypothesis_grows_likelier_as_it_is_followed_without_a_fit() {
    let mut rose = 0;
    for (name, m, seeds) in cases() {
        for seed in seeds {
            let mut last: HashMap<usize, (untessellator::surface::Surface, usize, Certainty)> = HashMap::new();
            for e in recording(&m, seed) {
                let Event::ExploreBin { id, surface, certainty, facets, .. } = e else { continue };
                let Some((s, n, u)) = last.insert(id, (surface, facets.len(), certainty)) else { continue };
                if s == surface && certainty > u {
                    assert!(facets.len() >= n, "{name}, from {seed}: hypothesis {id} likelier, its bin smaller");
                    rose += usize::from(facets.len() > n);
                }
            }
        }
    }
    assert!(rose > 0, "none likelier without a fit");
}

/// A hypothesis's own hold limit never widens (a fork of it goes on with a wider one): its deviation is measured on the facets its limit let in, so a limit
/// following it up lets in facets farther off, and those raise it again.
#[test]
fn a_hypothesis_s_hold_limit_never_widens() {
    let (mut tightened, mut widened) = (0, Vec::new());
    for (name, m, seeds) in cases() {
        for seed in seeds {
            // each hypothesis's limit, level and deviation as its last snapshot gave them
            let mut last: HashMap<usize, (f64, Certainty, f64)> = HashMap::new();
            for e in recording(&m, seed) {
                let Event::ExploreBin { id, surface, certainty, deviation, limit, facets, .. } = e else { continue };
                if let Some((was, u, dev)) = last.insert(id, (limit, certainty, deviation)) {
                    tightened += usize::from(limit < was);
                    if limit > was {
                        widened.push(format!(
                                "{name}, from {seed}: hypothesis {id} ({:?}) on {} facets: {was:.3e} -> {limit:.3e} (x {:.1}; {u:?} -> {certainty:?}, deviation {dev:.2e} -> {deviation:.2e})",
                                surface.kind(),
                                facets.len(),
                                limit / was
                            ));
                    }
                }
            }
        }
    }
    assert!(widened.is_empty(), "{} widened: {widened:#?}", widened.len());
    assert!(tightened > 0, "no limit ever tightened");
}

/// The scouting is told as it goes: its size and last facet with each facet scouted, and a kind decided by the hypothesis open of it.
#[test]
fn the_scouting_is_told_with_each_facet_and_each_kind() {
    for (name, m, seeds) in cases() {
        for seed in seeds {
            let (mut size, mut ended) = (1, HashSet::new());
            let (mut joined, mut told) = (None, 0);
            for e in recording(&m, seed) {
                match e {
                    Event::ExploreJoined { facet, size: n } => (joined, size) = (Some(facet), n),
                    Event::ExploreHypothesis { id, change: Change::Dominated | Change::Refuted | Change::Deviated | Change::Overtaken, .. } => {
                        ended.insert(id);
                    }
                    Event::ExploreScouted { size: n, most, last, reach, tries, kinds, .. } => {
                        told += 1;
                        assert_eq!(n, size, "{name}, from {seed}");
                        assert!(n <= most && reach.is_finite() && kinds.len() == 5, "{name}, from {seed}");
                        assert_eq!(last.map(|l| l.facet), joined.take(), "{name}, from {seed}: the last facet scouted");
                        assert!(last.is_none_or(|l| l.cost.is_finite() && l.cost >= 0.0), "{name}, from {seed}: {last:?}");
                        for k in kinds {
                            assert!(k.by.is_none_or(|id| !ended.contains(&id)), "{name}, from {seed}: {k:?} by one ended");
                            assert!(k.pending || k.by.is_some() || k.misfits >= tries, "{name}, from {seed}: {k:?} decided by nothing");
                        }
                    }
                    _ => {}
                }
            }
            assert!(told > 0 && joined.is_none(), "{name}, from {seed}: {told} told");
        }
    }
}

/// No hypothesis is followed while its own kind is still to be settled and scouting may go on for it.
#[test]
fn no_hypothesis_is_followed_before_its_kind_is_settled() {
    let mut followed = 0;
    for (name, m, seeds) in cases() {
        for seed in seeds {
            let (mut open, mut following): (Vec<Kind>, bool) = (Vec::new(), false);
            for e in recording(&m, seed) {
                match e {
                    Event::ExploreScouted { size, most, waiting, kinds, .. } if !following => {
                        let may = size < most && waiting > 0;
                        open = kinds.into_iter().filter(|k| may && k.pending).map(|k| k.kind).collect();
                    }
                    Event::Phase { name: p, begun } if p == EXPLORER_NG_PHASES[1] => following = begun,
                    Event::ExploreHypothesis { id, kind, .. } if following => {
                        followed += 1;
                        assert!(!open.contains(&kind), "{name}, from {seed}: {id}, a {kind:?}, followed with its kind unsettled");
                    }
                    _ => {}
                }
            }
        }
    }
    assert!(followed > 0, "none followed");
}

/// No hold limit past 30 x the diagonal's tolerance, or 2.5 x the kind's where that is more, nor past its round's: 10 x the
/// tolerance in the first (each round five turns), ten times wider in each after; and no fit deviating past it.
#[test]
fn no_hold_limit_or_deviation_is_past_the_most() {
    for (name, m, seeds) in cases() {
        for seed in seeds {
            let mut turns: i32 = 0;
            for e in recording(&m, seed) {
                let round = 10f64.powi((turns.max(1) - 1) / 5 + 1) * m.exact();
                let most = (30.0 * 1e-5 * m.diagonal).min(round).max(2.5 * m.exact()) * (1.0 + 1e-9);
                match e {
                    Event::ExploreCheckpoint { .. } => turns += 1,
                    Event::ExploreBin { id, limit, deviation, .. } => {
                        assert!(limit <= most && deviation <= most, "{name}, from {seed}: {id}'s limit {limit}, deviation {deviation} past {most}");
                    }
                    Event::ExploreHypothesis { change, .. } => assert_ne!(change, Change::Deviated, "{name}, from {seed}"),
                    _ => {}
                }
            }
        }
    }
}

/// A fork begins on the bin of one finished, with a hold limit twice as wide at most.
#[test]
fn a_fork_goes_on_from_one_finished_with_a_limit_twice_as_wide_at_most() {
    let mut forks = 0;
    for (name, m, seeds) in cases() {
        for seed in seeds {
            // each one's limit, bin and whether it is starved, as last told; those just forked
            let mut now: HashMap<usize, (f64, usize, bool)> = HashMap::new();
            let mut from: HashMap<usize, usize> = HashMap::new();
            for e in recording(&m, seed) {
                match e {
                    Event::ExploreHypothesis { id, change: Change::Forked, other, .. } => {
                        let of = other.expect("a fork names the one it is of");
                        assert!(now[&of].2, "{name}, from {seed}: {id} forked from {of}, not finished");
                        from.insert(id, of);
                        forks += 1;
                    }
                    Event::ExploreBin { id, limit, facets, starved, .. } => {
                        if let Some(of) = from.remove(&id) {
                            let (was, n, _) = now[&of];
                            assert_eq!(facets.len(), n, "{name}, from {seed}: {id}'s bin, forked from {of}'s");
                            assert!(limit <= 2.0 * was * (1.0 + 1e-9), "{name}, from {seed}: {id}'s limit {limit}, forked from {was}");
                        }
                        now.insert(id, (limit, facets.len(), starved));
                    }
                    _ => {}
                }
            }
        }
    }
    assert!(forks > 0, "none forked");
}

/// A seed sharp bends fence in, fewer facets round it than any birth takes: a walk all the same, on those facets.
#[test]
fn a_seed_fenced_in_by_sharp_bends_is_explored() {
    let strip = shapes::plane(1.0, 1.0, 1, 1);
    let m = strip.clone().and(&strip.map(|[x, y, _]| [0.0, y, x])).mesh();
    for seed in 0..m.count {
        let got = ExplorerNg::default().explore(seed, &m, &vec![usize::MAX; m.count], FaceTol::Chord, m.exact(), &Watch::none());
        assert!(got.facets.contains(&seed) && got.facets.len() <= 2, "from {seed}: {:?}", got.facets);
    }
}

/// The winner is, of the hypotheses open at the end, however likely, the best plane (by the score without the face distance) or
/// the best curve (with it), whichever scores higher without it: the facets it holds over
/// how far off it its farthest corner lies and the tenth power of the spread of their centroids' distances from it, in the mesh's tolerance (each
/// at least the mesh's rounding, or on no more facets than its kind has free parameters the tolerance): the forks and those
/// they began from all count.
#[test]
fn the_winner_scores_highest_of_every_generation() {
    let (mut compared, mut older) = (0, 0);
    for (name, m, seeds) in cases() {
        for seed in seeds {
            // the open ones as last told: the surface and the bin; and those forked from
            let mut now: HashMap<usize, (untessellator::surface::Surface, Vec<usize>)> = HashMap::new();
            let (mut won, mut parents) = (None, HashSet::new());
            for e in recording(&m, seed) {
                match e {
                    Event::ExploreBin { id, ended: true, .. } => {
                        now.remove(&id);
                    }
                    Event::ExploreBin { id, surface, facets, .. } => {
                        now.insert(id, (surface, facets));
                    }
                    Event::ExploreHypothesis { change: Change::Forked, other, .. } => parents.extend(other),
                    Event::ExploreHypothesis { id, change: Change::Won, .. } => won = Some(id),
                    _ => {}
                }
            }
            let Some(won) = won else { continue };
            // its score with the face distance and without
            let scores = |id: usize| {
                let (s, facets) = &now[&id];
                let dev = facets.iter().flat_map(|&f| (0..3).map(|k| s.distance(m.corner(f, k)).abs()).collect::<Vec<_>>()).fold(0.0, f64::max);
                let n = facets.len() as f64;
                let off: Vec<f64> = facets.iter().map(|&f| s.distance(m.centroids[f])).collect();
                let mean = off.iter().sum::<f64>() / n;
                let free = match s.kind() {
                    Kind::Plane => 3,
                    Kind::Sphere => 4,
                    Kind::Cylinder => 5,
                    Kind::Cone => 6,
                    Kind::Torus => 7,
                };
                let least = if facets.len() > free { m.rounding } else { m.exact().max(m.rounding) };
                let spread = (off.iter().map(|d| (d - mean).powi(2)).sum::<f64>() / n).sqrt().max(least);
                let face = (facets.iter().map(|&f| face_distance(f, &m, s)).sum::<f64>() / n).max(least);
                let base = n / (dev.max(least) / m.exact());
                (base * m.exact() / face / (spread / m.exact()).powf(0.1), base, s.kind() != Kind::Plane)
            };
            older += usize::from(parents.contains(&won));
            // the best of its own kind by its own score (curves with the face distance, planes without), and the best of the
            // others' too without it
            let (score, base, curved) = scores(won);
            let near = |a: f64, b: f64| a >= b * (1.0 - 2e-9);
            let others_lead = now.keys().copied().filter(|&id| scores(id).2 != curved).max_by(|&a, &b| {
                let (x, y) = (scores(a), scores(b));
                if curved { x.1.total_cmp(&y.1) } else { x.0.total_cmp(&y.0) }
            });
            for &id in now.keys() {
                compared += 1;
                let (s, b, c) = scores(id);
                if c == curved {
                    let (mine, theirs) = if curved { (score, s) } else { (base, b) };
                    assert!(near(mine, theirs), "{name}, from {seed}: {won} won at {mine:.3e}, {id} of its sort at {theirs:.3e}");
                }
            }
            if let Some(o) = others_lead {
                // a curve against the best plane, or a plane against the best curve (the curves' best by theirs): without
                let theirs =
                    if curved { now.keys().copied().filter(|&id| !scores(id).2).map(|id| scores(id).1).fold(0.0, f64::max) } else { scores(o).1 };
                assert!(
                    near(base, theirs),
                    "{name}, from {seed}: {won} won at {base:.3e} without the face distance, the others' best at {theirs:.3e}"
                );
            }
        }
    }
    assert!(compared > 0 && older > 0, "{compared} compared, {older} won by one it was forked from");
}

/// A hypothesis as it was weighed: its scores (with the face distance, without), kind, whether curved, and the measures
/// the scores are made of (deviation, face distance, spread, facets).
#[derive(Clone, Copy)]
struct Weighed {
    score: f64,
    base: f64,
    kind: u8,
    curved: bool,
    measures: [f64; 3],
    facets: usize,
}

/// The best of `group` (ids, in the order weighed) among `among`, as the walk chooses it: of those as good as the highest
/// score, the simplest kind, then the first; as good: the same score, or on as many facets each measure the score counts
/// there within the noise of the other's (the smaller deviation, at least `rounding`, the corners' f32 rounding). With
/// what each other one lost by.
fn best_of(weighed: &HashMap<usize, Weighed>, group: &[usize], among: Among, rounding: f64) -> (usize, HashMap<usize, By>) {
    let score = |id: usize| if among == Among::Curves { weighed[&id].score } else { weighed[&id].base };
    let high = group.iter().map(|&id| score(id)).fold(f64::NEG_INFINITY, f64::max);
    let as_good_as = |a: usize, b: usize| {
        let (x, y) = (weighed[&a], weighed[&b]);
        let counted = if among == Among::Curves { 3 } else { 1 };
        let noise = x.measures[0].min(y.measures[0]).max(rounding);
        score(a) == score(b) || (x.facets == y.facets && (0..counted).all(|k| (x.measures[k] - y.measures[k]).abs() <= noise))
    };
    let as_good = |id: usize| group.iter().any(|&t| score(t) == high && as_good_as(id, t));
    let best = *group.iter().filter(|&&id| as_good(id)).min_by_key(|&&id| weighed[&id].kind).unwrap();
    let by = |id: usize| {
        if !as_good(id) {
            By::Score
        } else if weighed[&id].kind != weighed[&best].kind {
            By::Simpler
        } else {
            By::Earlier
        }
    };
    (best, group.iter().filter(|&&id| id != best).map(|&id| (id, by(id))).collect())
}

/// The choice of the winner is told step by step, and the steps make it: each hypothesis weighed, however likely, those a
/// facet of which lies past the face tolerance left out; the planes' best by the score without the face distance, the
/// curves' by the score with it (of those as good as the highest, measures within the noise, the simplest
/// kind, then the one there first), each other one of its group told against it; then the two compared without it; the
/// one left the one that won.
#[test]
fn the_choice_of_the_winner_is_told_step_by_step_and_its_steps_make_it() {
    let (mut choices, mut passed_on, mut clear) = (0, 0, 0);
    for (name, m, seeds) in cases() {
        let rounding = m.rounding;
        for seed in seeds {
            // each one as weighed, in the order weighed; each group's best and what each other one lost by
            let (mut weighed, mut order): (HashMap<usize, Weighed>, Vec<usize>) = (HashMap::new(), Vec::new());
            let mut chosen: [Option<(usize, HashMap<usize, By>)>; 2] = [None, None];
            let (mut leads, mut best, mut last, mut over, mut won) = ([None, None], None, false, None, None);
            let mut overall = None;
            for e in recording(&m, seed) {
                let step = match e {
                    Event::ExploreDeciding(step) => step,
                    Event::ExploreHypothesis { id, change: Change::Won, .. } => {
                        won = Some(id);
                        continue;
                    }
                    _ => continue,
                };
                match step {
                    Deciding::Begun { last: l, .. } => {
                        assert!(!last, "{name}, from {seed}: a choice after the last");
                        (leads, overall, best, last) = ([None, None], None, None, l);
                        (chosen, order) = ([None, None], Vec::new());
                        weighed.clear();
                        choices += 1;
                    }
                    Deciding::Weighed { id, kind, deviation, spread, face, least, facets, score, base, .. } => {
                        let without = facets as f64 / (deviation / m.exact());
                        let want = without * m.exact() / face / (spread / m.exact()).powf(0.1);
                        assert!(spread >= least && deviation >= least && face >= least, "{name}, from {seed}: {step:?}");
                        assert!(base == without && (score - want).abs() <= 1e-12 * want, "{name}, from {seed}: {step:?}");
                        let w = Weighed { score, base, kind: kind as u8, curved: kind != Kind::Plane, measures: [deviation, face, spread], facets };
                        weighed.insert(id, w);
                        order.push(id);
                    }
                    // weighed, then left out: past the face tolerance at a facet's farthest point; it competes no more
                    Deciding::FaceOff { id, most, limit, .. } => {
                        assert!(most > limit && weighed.remove(&id).is_some(), "{name}, from {seed}: {step:?}");
                        order.retain(|&k| k != id);
                    }
                    // weighed, then left out: it comes to a point among its facets
                    Deciding::Pointed { id } => {
                        assert!(weighed.remove(&id).is_some(), "{name}, from {seed}: {step:?}");
                        order.retain(|&k| k != id);
                    }
                    Deciding::First { id } => {
                        let g = usize::from(weighed[&id].curved);
                        assert!(leads[g].is_none(), "{name}, from {seed}: {step:?}");
                        let group: Vec<usize> = order.iter().copied().filter(|k| usize::from(weighed[k].curved) == g).collect();
                        let among = if g == 1 { Among::Curves } else { Among::Planes };
                        let (want, lost) = best_of(&weighed, &group, among, rounding);
                        assert_eq!(id, want, "{name}, from {seed}: the best of {group:?}");
                        passed_on += usize::from(group.first() != Some(&id));
                        leads[g] = Some(id);
                        chosen[g] = Some((id, lost));
                    }
                    Deciding::Against { id, score, lead: of, best, takes, by, among } => {
                        let (a, b) = (weighed[&id], weighed[&of]);
                        let scores = |w: Weighed| if among == Among::Curves { w.score } else { w.base };
                        assert_eq!((score, best), (scores(a), scores(b)), "{name}, from {seed}: {step:?}");
                        match among {
                            Among::Curves | Among::Planes => {
                                let g = usize::from(among == Among::Curves);
                                assert!(a.curved == (g == 1) && b.curved == (g == 1), "{name}, from {seed}: {step:?}");
                                let (lead, lost) = chosen[g].as_ref().expect("the group's best told first");
                                assert!(*lead == of && !takes && lost.get(&id) == Some(&by), "{name}, from {seed}: {step:?}, {lost:?}");
                            }
                            Among::Both => {
                                assert!(
                                    a.curved != b.curved && leads.contains(&Some(id)) && leads.contains(&Some(of)),
                                    "{name}, from {seed}: {step:?}"
                                );
                                let (want, lost) = best_of(&weighed, &[of, id], Among::Both, rounding);
                                assert_eq!(takes, want == id, "{name}, from {seed}: {step:?}");
                                assert_eq!(by, lost.values().next().copied().unwrap_or(By::Score), "{name}, from {seed}: {step:?}");
                                overall = Some(want);
                            }
                        }
                    }
                    Deciding::Best(id) => {
                        let want = overall.or(leads[0]).or(leads[1]);
                        assert!(overall.is_some() || leads.iter().flatten().count() < 2, "{name}, from {seed}: two leads never compared");
                        assert_eq!(id, want, "{name}, from {seed}");
                        best = id;
                    }
                    Deciding::Tested { id, passed, .. } => {
                        assert!(Some(id) == best && !last, "{name}, from {seed}: {step:?}");
                        over = Some(passed);
                    }
                    Deciding::RoundOver { clear: c, next } => {
                        assert!(!c || (over == Some(true) && next.is_none()), "{name}, from {seed}: {step:?}");
                        clear += usize::from(c);
                    }
                    Deciding::LastFit { id, .. } => assert!(last && Some(id) == best, "{name}, from {seed}: {step:?}"),
                    Deciding::NoWinner { .. } => assert!(last && best.is_none(), "{name}, from {seed}: {step:?}"),
                }
            }
            assert!(last && won == best, "{name}, from {seed}: {won:?} won, the steps make {best:?}");
        }
    }
    assert!(choices > 0 && passed_on > 0 && clear > 0, "{choices} choices, a group's best not its first {passed_on} times, {clear} clear winners");
}

/// A fork is rejected where its area grew by a smaller factor than how far off it lies, against the one it was forked from as
/// both finished, and nowhere else; that one is forked no more.
#[test]
fn a_fork_whose_area_grew_less_than_its_deviation_is_rejected() {
    let (mut rejected, mut kept) = (0, 0);
    for (name, m, seeds) in cases() {
        for seed in seeds {
            // each hypothesis's area and how far off its farthest corner lies, at least the tolerance, as last told
            let mut last: HashMap<usize, (f64, f64)> = HashMap::new();
            let (mut parent, mut spent, mut thrown) = (HashMap::new(), HashSet::new(), HashSet::new());
            let mut finished = HashSet::new();
            for e in recording(&m, seed) {
                match e {
                    Event::ExploreHypothesis { id, change: Change::Forked, other: Some(from), .. } => {
                        assert!(!spent.contains(&from), "{name}, from {seed}: {from} forked again, a fork of it rejected");
                        parent.insert(id, from);
                    }
                    Event::ExploreHypothesis { id, change: Change::Starved, .. } => {
                        finished.insert(id);
                    }
                    Event::ExploreHypothesis { id, change: Change::ForkRejected, other, .. } => {
                        assert_eq!(other, parent.get(&id).copied(), "{name}, from {seed}: {id} rejected against another");
                        spent.extend(other);
                        thrown.insert(id);
                    }
                    Event::ExploreBin { id, surface, facets, area, .. } => {
                        let corners = facets.iter().flat_map(|&t| (0..3).map(move |k| (t, k)));
                        let off = corners.map(|(t, k)| surface.distance(m.corner(t, k)).abs()).fold(m.exact(), f64::max);
                        last.insert(id, (area, off));
                    }
                    _ => {}
                }
            }
            for (id, from) in parent.into_iter().filter(|(id, _)| finished.contains(id)) {
                let ((area, off), (was, near)) = (last[&id], last[&from]);
                let less = area / was - off / near;
                if thrown.contains(&id) {
                    assert!(less < 1e-9, "{name}, from {seed}: {id} rejected, its area x {}, its deviation x {}", area / was, off / near);
                    rejected += 1;
                } else {
                    assert!(less > -1e-9, "{name}, from {seed}: {id} kept, its area x {}, its deviation x {}", area / was, off / near);
                    kept += 1;
                }
            }
        }
    }
    assert!(rejected > 0 && kept > 0, "{rejected} forks rejected, {kept} kept");
}

/// A rough cylinder, its corners off it by more than the tolerance (a wave along its axis, up to 1.2 times it) and one
/// corner near the seed farther still (1.6 times): a hypothesis grown past the facets a fit is made on all of (a cloud
/// sampled over them beyond) is fitted again however far its farthest corner lies from the cloud's. Its deviation is
/// that corner's, not the cloud's alone: a hold limit from the cloud's would refuse the facet the bin already holds.
#[test]
fn a_rough_bin_past_the_fitted_facets_is_fitted_again() {
    let s = shapes::cylinder(5.0, 4.0, 8, 0.0, 180.0, 96);
    let m0 = s.mesh();
    let tol = m0.exact();
    let seed = m0.count / 2 + 7;
    let c = m0.centroids[seed];
    // the corner nearest the point three segments round from the seed
    let a = c[1].atan2(c[0]) + 3.0 * std::f64::consts::PI / 96.0;
    let target = [5.0 * a.cos(), 5.0 * a.sin(), c[2]];
    let corners = m0.positions.as_chunks::<3>().0.iter();
    let high = *corners.min_by(|p, q| norm(sub(**p, target)).total_cmp(&norm(sub(**q, target)))).unwrap();
    let m = s
        .map(|p| {
            let off = if p == high { 1.6 } else { 1.2 * (std::f64::consts::PI * p[2]).cos() };
            add(p, scale(normalize([p[0], p[1], 0.0]), off * tol))
        })
        .mesh();
    let events = recording(&m, seed);
    let kinds = kinds_of(&events);
    let past: Vec<(usize, Change, usize)> = changes(&events)
        .into_iter()
        .filter(|&(id, change, _, bin, _)| kinds[&id] == Kind::Cylinder && bin > 96 && matches!(change, Change::Refitted | Change::RefitRefused))
        .map(|(id, change, _, bin, _)| (id, change, bin))
        .collect();
    assert!(past.iter().any(|&(_, change, _)| change == Change::Refitted), "no cylinder fitted again past 96 facets: {past:?}");
    assert!(past.iter().all(|&(_, change, _)| change == Change::Refitted), "a cylinder's fit past 96 facets refused: {past:?}");
}
