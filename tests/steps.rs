//! The painting's decisions recorded step by step (untessellator-core's steps.rs; the `steps` feature) tell every
//! change of a facet's region: played back, they give each region exactly the facets and the surface the painting gave it. Only with
//! the feature (ci/check.sh runs it so).
#![cfg(feature = "steps")]

use std::collections::BTreeSet;
use std::path::Path;
use untessellator_core::mesh::Mesh;
use untessellator_core::pipeline::{Flow, Options, untessellate};
use untessellator_core::steps::{Event, Steps, Window, owners};
use untessellator_core::surface::Surface;
use untessellator_core::watch::{Progress, Watch};

fn played_back(part: &str) -> std::collections::BTreeMap<&'static str, usize> {
    let positions = untessellator_export::stl::load(Path::new(part)).expect("read");
    let mesh = Mesh::new(positions).expect("mesh");
    let count = mesh.count;
    let steps = Steps::new(Window::ALL, 256, usize::MAX);
    let (never, told, clock) = (|| false, |_: Progress<'_>| {}, || 0.0);
    let watch = Watch::new(&never, &told).with_clock(&clock).with_steps(&steps);
    let done = untessellate(mesh, &Options { flow: Flow::Classic, ..Options::default() }, &watch).expect("painted");
    drop(watch);
    let recorded = steps.into_recorded();
    assert!(!recorded.truncated);
    assert_eq!(recorded.count as usize, recorded.events.len(), "{part}: every event kept in a window of all");
    // the regions the events tell: the fill's, by each facet's region at the end
    let owner = owners(&recorded.events, count);
    let mut told: BTreeSet<Vec<usize>> = BTreeSet::new();
    let regions = owner.iter().filter(|&&o| o != usize::MAX).copied().max().map_or(0, |m| m + 1);
    let mut by: Vec<Vec<usize>> = vec![Vec::new(); regions];
    for (t, &o) in owner.iter().enumerate() {
        if o != usize::MAX {
            by[o].push(t);
        }
    }
    told.extend(by.into_iter().filter(|f| !f.is_empty()));
    let painted: BTreeSet<Vec<usize>> = done.regions.iter().map(|v| v.support.clone()).collect();
    assert_eq!(told, painted, "{part}: the regions played back from the events");
    // and their surfaces: the last told of each, from the fill's last start
    let mut fill: Vec<Option<Surface>> = Vec::new();
    let from = recorded.events.iter().rposition(|(_, e)| matches!(e, Event::FillBegun)).map_or(0, |i| i + 1);
    for (k, (_, e)) in recorded.events.iter().enumerate() {
        match e {
            Event::Surfaced { region: Some(r), surface, .. } if k >= from => {
                if fill.len() <= *r {
                    fill.resize(*r + 1, None);
                }
                fill[*r] = Some(*surface);
            }
            _ => {}
        }
    }
    let mut surfaces: std::collections::BTreeMap<Vec<usize>, Option<Surface>> = std::collections::BTreeMap::new();
    let mut on: Vec<Vec<usize>> = vec![Vec::new(); fill.len().max(regions)];
    for (t, &o) in owner.iter().enumerate() {
        if o != usize::MAX {
            on[o].push(t);
        }
    }
    for (o, f) in on.into_iter().enumerate() {
        if !f.is_empty() {
            surfaces.insert(f, fill.get(o).copied().flatten());
        }
    }
    for v in &done.regions {
        assert_eq!(surfaces.get(&v.support).copied().flatten(), Some(v.surface), "{part}: a region's surface played back");
    }
    // the clock read along the way, the stages begun and ended in pairs
    assert!(!recorded.times.is_empty());
    let begun = recorded.events.iter().filter(|(_, e)| matches!(e, Event::Stage { begun: true, .. })).count();
    let ended = recorded.events.iter().filter(|(_, e)| matches!(e, Event::Stage { begun: false, .. })).count();
    assert!(begun > 0 && begun == ended, "{begun} stages begun, {ended} ended");
    // how many of each kind of event
    let mut kinds = std::collections::BTreeMap::new();
    for (_, e) in &recorded.events {
        let name = format!("{e:?}");
        let name: &'static str = match name.split([' ', '{', '(']).next().unwrap_or("") {
            "Stage" => "Stage",
            "FillBegun" => "FillBegun",
            "RegionAdded" => "RegionAdded",
            "Reached" => "Reached",
            "NotReached" => "NotReached",
            "Given" => "Given",
            "Released" => "Released",
            "Merged" => "Merged",
            "Refit" => "Refit",
            "Cloud" => "Cloud",
            "ExploreBegun" => "ExploreBegun",
            "ExploreJoined" => "ExploreJoined",
            "ExploreReached" => "ExploreReached",
            "ExploreRefused" => "ExploreRefused",
            "ExploreFit" => "ExploreFit",
            "ExploreVerdict" => "ExploreVerdict",
            "ExploreEnded" => "ExploreEnded",
            "ExploreLevel" => "ExploreLevel",
            "ExploreCheck" => "ExploreCheck",
            "CloudSet" => "CloudSet",
            "Phase" => "Phase",
            "Fitted" => "Fitted",
            "Tried" => "Tried",
            "Surfaced" => "Surfaced",
            "Worked" => "Worked",
            _ => "other",
        };
        *kinds.entry(name).or_insert(0) += 1;
    }
    kinds
}

#[test]
fn the_events_played_back_give_every_region_its_facets() {
    let mut all = std::collections::BTreeMap::new();
    for part in [
        "testdata/SampleBracket.stl",
        "testdata/ball-seat.stl",
        "testdata/cone-sweep.stl",
        "testdata/countersunk-plate.stl",
        "testdata/strip-fillet-A.stl",
        "testdata/strip-fillet-C.stl",
        "testdata/tangent-fillet.stl",
        // the one large enough that its regions are fitted again as they grow (Refit)
        "testdata/obj_1_Galaxy_Watch_Stand.step.stl",
    ] {
        for (k, n) in played_back(part) {
            *all.entry(k).or_insert(0) += n;
        }
    }
    println!("events: {all:?}");
    // every decision of the fill, its clouds and exploring told somewhere in them
    for k in [
        "RegionAdded",
        "Reached",
        "NotReached",
        "Given",
        "Refit",
        "Cloud",
        "ExploreBegun",
        "ExploreJoined",
        "ExploreReached",
        "ExploreRefused",
        "ExploreFit",
        "ExploreVerdict",
        "ExploreEnded",
        "ExploreLevel",
        "ExploreCheck",
        "CloudSet",
        "Phase",
        "Fitted",
        "Tried",
        "Surfaced",
        "Worked",
    ] {
        assert!(all.get(k).is_some_and(|&n| n > 0), "no {k} event");
    }
    assert!(!all.contains_key("other"), "an event the test does not name");
    // the phases and stages each begun and ended (counted in pairs)
    for k in ["Phase", "Stage"] {
        assert_eq!(all.get(k).copied().unwrap_or(0) % 2, 0, "{k}: begun and ended in pairs");
    }
}

#[test]
fn an_index_keeps_only_the_coarse_events_and_numbers_them_as_a_full_recording() {
    let positions = untessellator_export::stl::load(Path::new("testdata/SampleBracket.stl")).expect("read");
    let record = |window: Window| {
        let steps = Steps::new(window, 256, usize::MAX);
        let (never, told) = (|| false, |_: Progress<'_>| {});
        let watch = Watch::new(&never, &told).with_steps(&steps);
        untessellate(Mesh::new(positions.clone()).expect("mesh"), &Options { flow: Flow::Classic, ..Options::default() }, &watch).expect("painted");
        drop(watch);
        steps.into_recorded()
    };
    let (index, all) = (record(Window::NONE), record(Window::ALL));
    assert_eq!(index.count, all.count);
    assert!(index.events.iter().all(|(_, e)| e.coarse()));
    let coarse: Vec<&(u64, Event)> = all.events.iter().filter(|(_, e)| e.coarse()).collect();
    assert_eq!(index.events.iter().collect::<Vec<_>>(), coarse, "the same coarse events, the same numbers");
}
