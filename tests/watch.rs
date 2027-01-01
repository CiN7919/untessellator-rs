//! A watched reconstruction (watch.rs): unwatched it is reconstruct exactly; told to stop after any number of asks
//! it returns Cancelled; its progress never goes backwards. And a probe (ignored; `WATCH_PROBE=<stl>,<stl>`) of the
//! longest stretch between two asks, on one thread.

mod common;

use common::{shared_edge, testdata};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use untessellator::measurements::FaceTol;
use untessellator::watch::{Error, Progress, Stage, Watch};
use untessellator::{borders, brep, merged, mesh::Mesh, painting, reconstruct, reconstruct_watched, step, stl, waves};

/// A closed part as reconstruct's input, with its tolerance (1e-5 x its diagonal).
fn part(name: &str) -> (Vec<[f64; 3]>, Vec<[u32; 3]>, f64) {
    let flat = stl::load(&testdata().join(format!("{name}.stl"))).unwrap();
    let positions: Vec<[f64; 3]> = flat.as_chunks::<3>().0.to_vec();
    let triangles: Vec<[u32; 3]> = (0..positions.len() as u32 / 3).map(|t| [3 * t, 3 * t + 1, 3 * t + 2]).collect();
    let tol = 1e-5 * Mesh::new(flat).unwrap().diagonal;
    (positions, triangles, tol)
}

const PARTS: [&str; 3] = ["SampleBracket", "tangent-fillet", "countersunk-plate"];

/// The longest a run may go on once told to stop: a few spans of ASK_EVERY iterations, and the unwinding (generous,
/// for a loaded machine).
const STOPS_WITHIN: Duration = Duration::from_millis(250);

#[test]
fn unwatched_it_is_reconstruct() {
    for name in PARTS {
        let (p, t, tol) = part(name);
        let plain = reconstruct(&p, &t, tol).unwrap();
        let watched = reconstruct_watched(&p, &t, tol, &Watch::none()).unwrap();
        assert_eq!((plain.len(), watched.len()), (1, 1), "{name}");
        let (plain, watched) = (&plain[0], &watched[0]);
        assert_eq!(step::write(&plain.brep, name), step::write(&watched.brep, name), "{name}");
        assert_eq!((plain.tolerance, plain.checked), (watched.tolerance, watched.checked), "{name}");
    }
}

#[test]
fn stopped_after_any_number_of_asks_it_is_cancelled() {
    let (p, t, tol) = part("SampleBracket");
    // how many times an unstopped run asks
    let asks = AtomicUsize::new(0);
    let count = || {
        asks.fetch_add(1, Ordering::Relaxed);
        false
    };
    reconstruct_watched(&p, &t, tol, &Watch::new(&count, &|_| {})).unwrap();
    let total = asks.load(Ordering::Relaxed);
    assert!(total > 30, "only {total} asks");
    // stopped at the n-th ask, for n spread over the whole run: always Cancelled, and soon (STOPS_WITHIN of it)
    let mut n = 1;
    let mut slowest = Duration::ZERO;
    while n <= total {
        let asked = AtomicUsize::new(0);
        let when: Mutex<Option<Instant>> = Mutex::new(None);
        let stop = || {
            let yes = asked.fetch_add(1, Ordering::Relaxed) + 1 >= n;
            if yes {
                when.lock().unwrap().get_or_insert_with(Instant::now);
            }
            yes
        };
        let got = reconstruct_watched(&p, &t, tol, &Watch::new(&stop, &|_| {}));
        assert_eq!(got.err(), Some(Error::Cancelled), "stopped at ask {n} of {total}");
        let after = when.lock().unwrap().map_or(Duration::ZERO, |w| w.elapsed());
        slowest = slowest.max(after);
        assert!(after <= STOPS_WITHIN, "stopped at ask {n} of {total}: returned {after:?} after");
        n = if n < 50 { n + 1 } else { n * 3 / 2 };
    }
    println!("{total} asks; returned at most {slowest:?} after the stop");
    // a watch that says stop once and then not again still stops
    let asked = AtomicUsize::new(0);
    let once = || asked.fetch_add(1, Ordering::Relaxed) == total / 2;
    let got = reconstruct_watched(&p, &t, tol, &Watch::new(&once, &|_| {}));
    assert_eq!(got.err(), Some(Error::Cancelled));
    // a refused mesh is refused, not cancelled
    assert!(matches!(reconstruct_watched(&p, &[], tol, &Watch::none()), Err(Error::Refused(_))));
}

#[test]
fn progress_never_goes_backwards() {
    for name in PARTS {
        let (p, t, tol) = part(name);
        let told = Mutex::new(Vec::new());
        let tell = |p: Progress| {
            if let Progress::Done { stage, done, total } = p {
                told.lock().unwrap().push((stage, done, total));
            }
        };
        reconstruct_watched(&p, &t, tol, &Watch::new(&|| false, &tell)).unwrap();
        let told = told.into_inner().unwrap();
        for w in told.windows(2) {
            assert!((w[0].0, w[0].1) < (w[1].0, w[1].1), "{name}: {:?} then {:?}", w[0], w[1]);
        }
        for &(s, done, total) in &told {
            assert!(done <= total, "{name}: {s:?} {done} of {total}");
        }
        for s in [Stage::Painting, Stage::Grouping, Stage::Building] {
            let last = told.iter().rfind(|x| x.0 == s);
            assert!(last.is_some_and(|&(_, done, total)| done == total), "{name}: {s:?} not told done: {last:?}");
        }
    }
}

/// Of several bodies (three countersunk plates, one of them a tenth the size): stopped at any ask it is cancelled,
/// soon; its progress only goes forward, the building to done; and each body's step is told as it ends.
#[test]
fn of_several_bodies_it_stops_when_told_and_tells_each() {
    let (one, _, tol) = part("countersunk-plate");
    let placed = |s: f64, x: f64| one.iter().map(move |p| [s * p[0] + x, s * p[1], s * p[2]]);
    let p: Vec<[f64; 3]> = placed(1.0, 0.0).chain(placed(0.1, 200.0)).chain(placed(1.0, 400.0)).collect();
    let t: Vec<[u32; 3]> = (0..p.len() as u32 / 3).map(|t| [3 * t, 3 * t + 1, 3 * t + 2]).collect();
    let (asks, told, steps) = (AtomicUsize::new(0), Mutex::new(Vec::new()), Mutex::new(Vec::new()));
    let count = || {
        asks.fetch_add(1, Ordering::Relaxed);
        false
    };
    let tell = |p: Progress| match p {
        Progress::Done { stage, done, total } => told.lock().unwrap().push((stage, done, total)),
        Progress::Step(s) => steps.lock().unwrap().push(s.number.to_string()),
        _ => {}
    };
    assert_eq!(reconstruct_watched(&p, &t, tol, &Watch::new(&count, &tell)).unwrap().len(), 3);
    let (told, steps) = (told.into_inner().unwrap(), steps.into_inner().unwrap());
    assert!(told.windows(2).all(|w| (w[0].0, w[0].1) < (w[1].0, w[1].1)), "{told:?}");
    assert_eq!(told.last(), Some(&(Stage::Building, 12, 12)));
    for step in ["0", "0.1", "0.2", "0.3", "7", "8.1", "8.2", "8.3", "8"] {
        assert_eq!(steps.iter().filter(|s| *s == step).count(), 1, "step {step} of {steps:?}");
    }
    let total = asks.load(Ordering::Relaxed);
    let mut n = 1;
    while n <= total {
        let (asked, when) = (AtomicUsize::new(0), Mutex::new(None));
        let stop = || {
            let yes = asked.fetch_add(1, Ordering::Relaxed) + 1 >= n;
            if yes {
                when.lock().unwrap().get_or_insert_with(Instant::now);
            }
            yes
        };
        let got = reconstruct_watched(&p, &t, tol, &Watch::new(&stop, &|_| {}));
        assert_eq!(got.err(), Some(Error::Cancelled), "stopped at ask {n} of {total}");
        let after = when.lock().unwrap().map_or(Duration::ZERO, |w| w.elapsed());
        assert!(after <= STOPS_WITHIN, "stopped at ask {n} of {total}: returned {after:?} after");
        n = n * 2 + 1;
    }
}

/// The NG loop (painting::surfaces_ng): stopped at any ask it is cancelled, soon; its progress only goes forward, to done.
#[test]
fn the_ng_loop_stops_when_told_and_its_progress_goes_forward() {
    for name in PARTS {
        let m = Mesh::new(stl::load(&testdata().join(format!("{name}.stl"))).unwrap()).unwrap();
        let (asks, told) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
        let count = || {
            asks.fetch_add(1, Ordering::Relaxed);
            false
        };
        let tell = |p: Progress| {
            if let Progress::Done { done, total, .. } = p {
                told.lock().unwrap().push((done, total));
            }
        };
        let regions = painting::surfaces_ng(&m, FaceTol::Chord, painting::ExplorerNg::default(), &Watch::new(&count, &tell)).unwrap();
        // every facet in one region at least, in one only; and where they may overlap the same facets
        let over =
            painting::surfaces_ng(&m, FaceTol::Chord, painting::ExplorerNg { overlap: true, ..painting::ExplorerNg::default() }, &Watch::none())
                .unwrap();
        let facets = |regions: &[painting::Region]| {
            let mut held: Vec<usize> = regions.iter().flat_map(|v| v.support.iter().copied()).collect();
            held.sort_unstable();
            held
        };
        let (held, mut shared) = (facets(&regions), facets(&over));
        assert!(held.windows(2).all(|w| w[0] < w[1]), "{name}: a facet in two regions");
        shared.dedup();
        assert_eq!(held, shared, "{name}");
        assert_eq!(held, (0..m.count).filter(|&t| !m.degenerate[t]).collect::<Vec<_>>(), "{name}");
        let told = told.into_inner().unwrap();
        assert!(told.windows(2).all(|w| w[0].0 < w[1].0), "{name}: {told:?}");
        assert!(told.last().is_some_and(|&(done, total)| done == total && total == held.len()), "{name}: {:?}", told.last());
        let total = asks.load(Ordering::Relaxed);
        assert!(total > 30, "{name}: only {total} asks");
        for k in 0..24 {
            let n = 1 + k * (total - 1) / 23;
            let asked = AtomicUsize::new(0);
            let when: Mutex<Option<Instant>> = Mutex::new(None);
            let stop = || {
                let yes = asked.fetch_add(1, Ordering::Relaxed) + 1 >= n;
                if yes {
                    when.lock().unwrap().get_or_insert_with(Instant::now);
                }
                yes
            };
            let got = painting::surfaces_ng(&m, FaceTol::Chord, painting::ExplorerNg::default(), &Watch::new(&stop, &|_| {}));
            assert_eq!(got.err(), Some(Error::Cancelled), "{name}: stopped at ask {n} of {total}");
            let after = when.lock().unwrap().map_or(Duration::ZERO, |w| w.elapsed());
            assert!(after <= STOPS_WITHIN, "{name}: stopped at ask {n} of {total}: returned {after:?} after");
        }
        // the barriers a caller gives the loop (painting::Barriers), an edge of every facet: made, they stop when told too,
        // and the loop given them still paints every facet
        let pairs: Vec<(usize, usize)> = (0..m.count).filter_map(|g| m.adjacency[g].first().map(|e| (g, e.neighbor))).collect();
        let asks = AtomicUsize::new(0);
        let count = || {
            asks.fetch_add(1, Ordering::Relaxed);
            false
        };
        let barriers = painting::Barriers::new(&m, &pairs, &Watch::new(&count, &|_| {})).unwrap();
        let total = asks.load(Ordering::Relaxed);
        assert!(total > 0 && barriers.edges() > 0, "{name}: {total} asks, {} edges", barriers.edges());
        for n in 1..=total {
            let asked = AtomicUsize::new(0);
            let stop = || asked.fetch_add(1, Ordering::Relaxed) + 1 >= n;
            let got = painting::Barriers::new(&m, &pairs, &Watch::new(&stop, &|_| {}));
            assert_eq!(got.err(), Some(Error::Cancelled), "{name}: the barriers stopped at ask {n} of {total}");
        }
        let shut = painting::ExplorerNg { barriers: Some(&barriers), ..painting::ExplorerNg::default() };
        let regions = painting::surfaces_ng(&m, FaceTol::Chord, shut, &Watch::none()).unwrap();
        let mut painted = facets(&regions);
        painted.dedup();
        assert_eq!(painted, held, "{name}: with barriers");
    }
}

/// The border finder (borders::find, experimental): stopped at any ask it is cancelled, soon; unstopped it answers the same.
#[test]
fn the_border_finder_stops_when_told() {
    for name in PARTS {
        let m = Mesh::new(stl::load(&testdata().join(format!("{name}.stl"))).unwrap()).unwrap();
        let asks = AtomicUsize::new(0);
        let count = || {
            asks.fetch_add(1, Ordering::Relaxed);
            false
        };
        let plain = borders::find(&m, &Watch::none()).unwrap();
        let counted = borders::find(&m, &Watch::new(&count, &|_| {})).unwrap();
        assert_eq!(plain.chains.len(), counted.chains.len(), "{name}");
        assert!(plain.chains.iter().zip(&counted.chains).all(|(a, b)| a.edges == b.edges && a.class == b.class), "{name}");
        let total = asks.load(Ordering::Relaxed);
        assert!(total > 10, "{name}: only {total} asks");
        for k in 0..24 {
            let n = 1 + k * (total - 1) / 23;
            let asked = AtomicUsize::new(0);
            let when: Mutex<Option<Instant>> = Mutex::new(None);
            let stop = || {
                let yes = asked.fetch_add(1, Ordering::Relaxed) + 1 >= n;
                if yes {
                    when.lock().unwrap().get_or_insert_with(Instant::now);
                }
                yes
            };
            let got = borders::find(&m, &Watch::new(&stop, &|_| {}));
            assert_eq!(got.err(), Some(Error::Cancelled), "{name}: stopped at ask {n} of {total}");
            let after = when.lock().unwrap().map_or(Duration::ZERO, |w| w.elapsed());
            assert!(after <= STOPS_WITHIN, "{name}: stopped at ask {n} of {total}: returned {after:?} after");
        }
    }
}

/// Stopped at any ask (spread over all of them), `run` is cancelled, soon; it asks more than `least` times unstopped.
fn stops_at_any_ask<T: std::fmt::Debug>(name: &str, least: usize, run: &dyn Fn(&Watch) -> Result<T, Error>) {
    let asks = AtomicUsize::new(0);
    let count = || {
        asks.fetch_add(1, Ordering::Relaxed);
        false
    };
    // each run starts at the same count of the thread's iterations, which goes on from one watch to the next: it then asks
    // as often as the others
    Watch::none().ticks(usize::MAX);
    run(&Watch::new(&count, &|_| {})).unwrap();
    let total = asks.load(Ordering::Relaxed);
    assert!(total > least, "{name}: only {total} asks");
    for k in 0..24 {
        stops_at(name, 1 + k * (total - 1) / 23, run);
    }
}

/// Stopped at ask `n`, `run` is cancelled, soon.
fn stops_at<T: std::fmt::Debug>(name: &str, n: usize, run: &dyn Fn(&Watch) -> Result<T, Error>) {
    let asked = AtomicUsize::new(0);
    let when: Mutex<Option<Instant>> = Mutex::new(None);
    let stop = || {
        let yes = asked.fetch_add(1, Ordering::Relaxed) + 1 >= n;
        if yes {
            when.lock().unwrap().get_or_insert_with(Instant::now);
        }
        yes
    };
    // (each run starts at the same count of the thread's iterations)
    Watch::none().ticks(usize::MAX);
    let got = run(&Watch::new(&stop, &|_| {}));
    assert_eq!(got.err(), Some(Error::Cancelled), "{name}: stopped at ask {n}");
    let after = when.lock().unwrap().map_or(Duration::ZERO, |w| w.elapsed());
    assert!(after <= STOPS_WITHIN, "{name}: stopped at ask {n}: returned {after:?} after");
}

/// A mesh made of a file that gives every facet twice (mesh::once): stopped at any ask, there is none.
#[test]
fn a_mesh_with_repeats_stops_when_told() {
    let mut given = untessellator_shapes::saddle(60).0;
    given.extend_from_within(..);
    stops_at_any_ask("facets repeated", 20, &|w| Mesh::new_watched(given.clone(), w).map(|m| (m.count, m.repeated)));
}

/// Two surfaces' meeting (brep::meeting) along many points, a circle and a B-spline: stopped at any ask it says it
/// was stopped, never that it had too few points.
#[test]
fn a_meeting_stops_when_told() {
    use untessellator::surface::Surface;
    let z = [0.0, 0.0, 1.0];
    let cylinder = Surface::Cylinder { axis: z, point: [0.0; 3], radius: 5.0 };
    let n = 3000;
    let round = |f: &dyn Fn(f64) -> f64| -> Vec<[f64; 3]> {
        (0..=n).map(|k| std::f64::consts::TAU * k as f64 / n as f64).map(|a| [5.0 * a.cos(), 5.0 * a.sin(), f(a)]).collect()
    };
    let flat = Surface::Plane { origin: [0.0, 0.0, 2.0], normal: z };
    let s = 5f64.sqrt();
    let tilted = Surface::Plane { origin: [0.0, 0.0, 2.0], normal: [1.0 / s, 0.0, 2.0 / s] };
    let cases = [("a circle", flat, round(&|_| 2.0)), ("a B-spline", tilted, round(&|a| 2.0 - 2.5 * a.cos()))];
    for (name, plane, points) in &cases {
        let met = |w: &Watch| match brep::meeting(plane, &cylinder, points, 1e-4, 0.5, w) {
            Ok(m) => Ok(m.points.len()),
            Err(brep::Unmet::Stopped) => Err(Error::Cancelled),
            Err(e) => Err(Error::from(format!("{e:?}"))),
        };
        stops_at_any_ask(name, 3, &met);
    }
}

/// The borders located against the surfaces (brep::conflicts_located), the defects of a mesh that is no solid
/// located (brep::defects_located), the faults of a solid (Brep::faults) and the mesh's bodies told
/// (brep::bodies_watched, of the solid and of the open mesh): stopped at any ask they are cancelled, soon; unstopped,
/// the counts are conflicts'.
#[test]
fn the_located_faults_stop_when_told() {
    for name in PARTS {
        let m = Mesh::new(stl::load(&testdata().join(format!("{name}.stl"))).unwrap()).unwrap();
        let regions = painting::surfaces(&m, &Watch::none()).unwrap();
        let painted = painting::painted(&m, &regions, &Watch::none()).unwrap();
        let plain = brep::conflicts(&m, &painted, FaceTol::Chord, &Watch::none()).unwrap();
        let (counted, _) = brep::conflicts_located(&m, &painted, FaceTol::Chord, &Watch::none()).unwrap();
        assert_eq!(plain, counted, "{name}");
        stops_at_any_ask(name, 3, &|w| brep::conflicts_located(&m, &painted, FaceTol::Chord, w));
        // the solid's own check (Brep::faults): none on the solid built, and stopped when told
        let b = brep::build(&m, &painted).unwrap();
        assert_eq!(b.faults(&Watch::none()).unwrap(), vec![], "{name}");
        stops_at_any_ask(name, 2, &|w| b.faults(w));
        // nor is it off its mesh
        assert_eq!(b.off_mesh(&m, &Watch::none()).unwrap(), vec![], "{name}");
        stops_at_any_ask(name, 2, &|w| b.off_mesh(&m, w));
        // the part with its first facet left out: open
        let open = Mesh::new(stl::load(&testdata().join(format!("{name}.stl"))).unwrap()[9..].to_vec()).unwrap();
        assert_eq!(brep::defects_located(&open, &Watch::none()).unwrap().open.len(), 3, "{name}");
        stops_at_any_ask(name, 3, &|w| brep::defects_located(&open, w));
        // the bodies told before painting: the solid's one, and the open mesh's one piece
        assert_eq!(brep::bodies(&m).count, 1, "{name}");
        stops_at_any_ask(name, 3, &|w| brep::bodies_watched(&m, w));
        let pieces = brep::bodies(&open);
        assert!(pieces.count == 1 && pieces.refused.is_some(), "{name}: {} pieces, {:?}", pieces.count, pieces.refused);
        stops_at_any_ask(name, 3, &|w| brep::bodies_watched(&open, w));
    }
    // many shells within one, told inside it over a tree of its facets
    let m = common::gridded::boxes_in_a_box(40);
    assert_eq!(brep::bodies(&m).count, 65);
    stops_at_any_ask("boxes in a box", 3, &|w| brep::bodies_watched(&m, w));
}

/// Many bodies that share one edge, thin wedges each a little through the next, and many that share three edges and lie
/// in each other, which nothing tells apart (brep::bodies_watched): the work grows as the facets do, however many meet
/// at an edge (by the times it asks), and it asks all along.
#[test]
fn many_facets_round_an_edge_are_paired_in_as_many_steps() {
    for (name, many, apart) in [("wedges", shared_edge::wedges as fn(usize) -> Vec<f64>, true), ("lenses", shared_edge::lenses, false)] {
        let asks = |n: usize| {
            let m = Mesh::new(many(n)).unwrap();
            let (asks, last) = (AtomicUsize::new(0), Mutex::new((Instant::now(), Duration::ZERO)));
            let count = || {
                asks.fetch_add(1, Ordering::Relaxed);
                let mut last = last.lock().unwrap();
                *last = (Instant::now(), last.1.max(last.0.elapsed()));
                false
            };
            let told = brep::bodies_watched(&m, &Watch::new(&count, &|_| {})).unwrap();
            assert_eq!((told.refused.is_none(), told.count == n), (apart, apart), "{name}: {} bodies, {:?}", told.count, told.refused);
            let longest = last.lock().unwrap().1;
            assert!(longest <= STOPS_WITHIN, "{name}: {n} bodies, {longest:?} without asking");
            asks.load(Ordering::Relaxed)
        };
        let (few, more) = (asks(5_000), asks(40_000));
        assert!(more <= 10 * few, "{name}: {few} asks for 5000 bodies, {more} for 40000");
    }
}

/// The checks of a solid (solid::check), of curved faces, many flat ones, two bodies through each other and a freeform
/// one, the verdict on a solid in memory (solid::judge), and whether a mesh passes through itself (solid::mesh_crosses): stopped at any ask they are cancelled, soon.
#[test]
fn the_solids_checks_stop_when_told() {
    use untessellator::solid;
    for (name, m) in common::models::all() {
        let found = solid::check(&m, None, &Watch::none()).unwrap();
        assert!(found.valid(), "{name}: {:?}", found.defects);
        assert_eq!(found.defects.iter().any(|d| d.kind == solid::DefectKind::BodiesCross), name == "two bodies", "{name}");
        stops_at_any_ask(name, 3, &|w| solid::check(&m, None, w));
    }
    // a solid in memory judged: its seams, its model, its gaps and its checks
    for (name, b) in common::models::solids() {
        assert!(solid::judge::judge(&b, &Watch::none()).unwrap().valid, "{name}");
        stops_at_any_ask(name, 3, &|w| solid::judge::judge(&b, w));
        stops_at_any_ask(name, 1, &|w| solid::of_brep::of_brep(&b, w).map(|made| made.seams));
    }
    let m = common::gridded::strips(16, 3, 0.5);
    stops_at_any_ask("a mesh through itself", 1, &|w| {
        let crosses = solid::mesh_crosses(&m, [0.0; 3], 1e3, w);
        w.check().map(|()| crosses)
    });
}

/// A solid of unpainted facets with many vertices closer than its tolerance (a box crossed by narrow strips of
/// cells), merged as it is built: stopped at any ask it is cancelled, soon.
#[test]
fn a_solid_merging_its_facet_vertices_stops_when_told() {
    let m = common::gridded::strips(16, 3, 0.5);
    let painted = common::gridded::unpainted(&m);
    let b = brep::build(&m, &painted).unwrap();
    assert!(b.facet_faces() < m.count, "nothing merged");
    stops_at_any_ask("a solid merging its facet vertices", 10, &|w| brep::build_watched(&m, &painted, w).map(|s| s.faces.len()));
}

/// A solid checked as it is built (brep::build_checked), a judge blaming one face on a surface each round so that
/// faces are given up over several rounds: stopped at any ask it is cancelled, soon.
#[test]
fn a_checked_solid_stops_when_told() {
    let m = common::gridded::strips(16, 3, 0.5);
    let painted = common::gridded::all_but_the_top(&m);
    let judge = |b: &brep::Brep| brep::Judged {
        valid: !(0..b.faces.len()).any(|f| b.faces[f].on_surface()),
        blames: (0..b.faces.len())
            .filter(|&f| b.faces[f].on_surface())
            .take(1)
            .map(|f| brep::Blame { kind: "loop-direction".into(), place: [0.0; 3], at: vec![f], near: Vec::new() })
            .collect(),
        line: String::new(),
    };
    let check = brep::Check::by(&judge, 0.5, "8");
    let (_, c) = brep::build_checked(&m, &painted, &check, &Watch::none()).unwrap();
    assert!(c.rounds > 2 && c.given_up > 1, "{c:?}");
    stops_at_any_ask("a checked solid", 10, &|w| brep::build_checked(&m, &painted, &check, w).map(|(s, _)| s.faces.len()));
    // a loft whose faces leave the mesh, given up for that
    let (m, painted) = common::gridded::painted_loft(32, 10, 0.2, 1e-3);
    let judge = |_: &brep::Brep| brep::Judged { valid: true, ..Default::default() };
    let check = brep::Check::by(&judge, 0.5, "8");
    let (_, c) = brep::build_checked(&m, &painted, &check, &Watch::none()).unwrap();
    assert!(c.rounds > 2 && c.given_up > 1, "{c:?}");
    stops_at_any_ask("a solid brought onto its mesh", 10, &|w| brep::build_checked(&m, &painted, &check, w).map(|(s, _)| s.faces.len()));
}

/// Two test parts side by side, a solid of two bodies, painted body by body (pipeline::untessellate with
/// Options::bodies) by each flow: stopped at any ask it is cancelled, soon.
#[test]
fn painting_body_by_body_stops_when_told() {
    use untessellator::pipeline::{self, Flow, Options};
    let mut two = stl::load(&testdata().join("ball-seat.stl")).unwrap();
    let beside = stl::load(&testdata().join("countersunk-plate.stl")).unwrap();
    two.extend(beside.chunks(3).flat_map(|c| [c[0] + 1000.0, c[1], c[2]]));
    for flow in [Flow::Classic, Flow::Ng] {
        let options = Options { bodies: true, flow, ..Options::default() };
        let run = |w: &Watch| pipeline::untessellate(Mesh::new(two.clone()).unwrap(), &options, w).map(|u| u.bodies.len());
        assert_eq!(run(&Watch::none()).unwrap(), 2, "{flow:?}");
        stops_at_any_ask(&format!("two bodies ({flow:?})"), 12, &run);
        // and their solid, each body built on its own
        let done = pipeline::untessellate(Mesh::new(two.clone()).unwrap(), &options, &Watch::none()).unwrap();
        let build = |w: &Watch| pipeline::solid(&done.mesh, &done.painted, &done.bodies, w).map(|(b, _)| b.bodies);
        assert_eq!(build(&Watch::none()).unwrap(), 2, "{flow:?}");
        stops_at_any_ask(&format!("two bodies' solid ({flow:?})"), 12, &build);
        // one body painted anew, and one given a painting made elsewhere
        let painted = || pipeline::untessellate(Mesh::new(two.clone()).unwrap(), &options, &Watch::none()).unwrap();
        let again = |w: &Watch| pipeline::repaint(painted(), 1, &options, w).map(|u| u.painted.groups.len());
        assert_eq!(again(&Watch::none()).unwrap(), done.painted.groups.len(), "{flow:?}");
        stops_at_any_ask(&format!("a body of two painted anew ({flow:?})"), 12, &again);
        let given = |w: &Watch| {
            let (u, none) = (painted(), Watch::none());
            let b = &u.bodies[0];
            let regions: Vec<painting::Region> = u.regions[b.regions.clone()]
                .iter()
                .map(|r| painting::Region {
                    surface: r.surface,
                    support: b.own(&r.support, &none),
                    tol: r.tol,
                    kept: r.kept,
                    cloud: b.own(&r.cloud, &none),
                })
                .collect();
            let painted = painting::painted(&b.mesh, &regions, &none).unwrap();
            let deviation = untessellator::measurements::measure(&b.mesh, &painted, &none);
            pipeline::put(u, 0, pipeline::Piece { regions, painted, deviation }, w).map(|u| u.painted.groups.len())
        };
        assert_eq!(given(&Watch::none()).unwrap(), done.painted.groups.len(), "{flow:?}");
        stops_at_any_ask(&format!("a body of two given a painting ({flow:?})"), 3, &given);
        // the bodies told, nothing painted yet (pipeline::unpainted)
        let told = || done.bodies.iter().map(|b| pipeline::Told { facets: b.facets.clone(), on_rel: b.on_rel, settings: b.settings }).collect();
        let bare = |w: &Watch| pipeline::unpainted(Mesh::new(two.clone()).unwrap(), done.settings, told(), w).map(|u| u.bodies.len());
        assert_eq!(bare(&Watch::none()).unwrap(), 2, "{flow:?}");
        stops_at_any_ask(&format!("two bodies told ({flow:?})"), 3, &bare);
    }
}

/// The longest stretches between two asks of the watch, painting and building each part in `WATCH_PROBE` on one
/// thread, with the stage they followed.
#[test]
#[ignore]
fn probe_longest_stretch_between_asks() {
    let Ok(list) = std::env::var("WATCH_PROBE") else { return };
    for path in list.split(',') {
        let mesh = Mesh::new(stl::load(std::path::Path::new(path)).unwrap()).unwrap();
        let state = Mutex::new((Instant::now(), Vec::<(Duration, String)>::new(), String::from("start")));
        let ask = || {
            let mut s = state.lock().unwrap();
            let now = Instant::now();
            let gap = now - s.0;
            let at = s.2.clone();
            s.1.push((gap, at));
            s.0 = now;
            false
        };
        let tell = |p: Progress| {
            if let Progress::Done { stage, done, total } = p {
                state.lock().unwrap().2 = format!("{stage:?} {done}/{total}");
            }
        };
        let watch = Watch::new(&ask, &tell);
        let started = Instant::now();
        let regions = painting::surfaces(&mesh, &watch).unwrap();
        let painted = painting::painted(&mesh, &regions, &watch).unwrap();
        let _ = brep::build_watched(&mesh, &painted, &watch);
        let mut s = state.into_inner().unwrap();
        let end = s.0.elapsed();
        s.1.push((end, format!("{} (to the end)", s.2)));
        s.1.sort_by_key(|x| std::cmp::Reverse(x.0));
        println!("{path}: {} facets, {:.1} s, {} asks; longest stretches:", mesh.count, started.elapsed().as_secs_f64(), s.1.len());
        for (gap, at) in s.1.iter().take(6) {
            println!("  {:7.1} ms after {at}", gap.as_secs_f64() * 1e3);
        }
    }
}

/// The regions read by merging (merged::regions, experimental): stopped at any ask they are cancelled, soon; unstopped
/// they come out the same.
#[test]
fn the_merged_regions_stop_when_told() {
    for name in PARTS {
        let m = Mesh::new(stl::load(&testdata().join(format!("{name}.stl"))).unwrap()).unwrap();
        let asks = AtomicUsize::new(0);
        let count = || {
            asks.fetch_add(1, Ordering::Relaxed);
            false
        };
        let plain = merged::regions(&m, &Watch::none()).unwrap();
        let counted = merged::regions(&m, &Watch::new(&count, &|_| {})).unwrap();
        assert_eq!(plain.region, counted.region, "{name}");
        let total = asks.load(Ordering::Relaxed);
        assert!(total > 10, "{name}: only {total} asks");
        for k in 0..24 {
            let n = 1 + k * (total - 1) / 23;
            let asked = AtomicUsize::new(0);
            let when: Mutex<Option<Instant>> = Mutex::new(None);
            let stop = || {
                let yes = asked.fetch_add(1, Ordering::Relaxed) + 1 >= n;
                if yes {
                    when.lock().unwrap().get_or_insert_with(Instant::now);
                }
                yes
            };
            let got = merged::regions(&m, &Watch::new(&stop, &|_| {}));
            assert_eq!(got.err(), Some(Error::Cancelled), "{name}: stopped at ask {n} of {total}");
            let after = when.lock().unwrap().map_or(Duration::ZERO, |w| w.elapsed());
            assert!(after <= STOPS_WITHIN, "{name}: stopped at ask {n} of {total}: returned {after:?} after");
        }
    }
}

/// The borders read by fronts (waves::find, experimental): stopped at any ask they are cancelled, soon; unstopped
/// they come out the same.
#[test]
fn the_fronts_stop_when_told() {
    for name in PARTS {
        let m = Mesh::new(stl::load(&testdata().join(format!("{name}.stl"))).unwrap()).unwrap();
        let asks = AtomicUsize::new(0);
        let count = || {
            asks.fetch_add(1, Ordering::Relaxed);
            false
        };
        let plain = waves::find(&m, &Watch::none()).unwrap();
        let counted = waves::find(&m, &Watch::new(&count, &|_| {})).unwrap();
        assert_eq!(plain, counted, "{name}");
        let total = asks.load(Ordering::Relaxed);
        assert!(total > 10, "{name}: only {total} asks");
        for k in 0..24 {
            let n = 1 + k * (total - 1) / 23;
            let asked = AtomicUsize::new(0);
            let when: Mutex<Option<Instant>> = Mutex::new(None);
            let stop = || {
                let yes = asked.fetch_add(1, Ordering::Relaxed) + 1 >= n;
                if yes {
                    when.lock().unwrap().get_or_insert_with(Instant::now);
                }
                yes
            };
            let got = waves::find(&m, &Watch::new(&stop, &|_| {}));
            assert_eq!(got.err(), Some(Error::Cancelled), "{name}: stopped at ask {n} of {total}");
            let after = when.lock().unwrap().map_or(Duration::ZERO, |w| w.elapsed());
            assert!(after <= STOPS_WITHIN, "{name}: stopped at ask {n} of {total}: returned {after:?} after");
        }
    }
}

/// A patch's space (patch::space) and its fit (patch::fit: the region, the parameterisation's iteration, the fits'
/// solves and the parameter correction) on a saddle of 7200 facets: stopped at any ask they are cancelled, soon.
#[test]
fn a_patch_stops_when_told() {
    use untessellator::patch;
    let n = 60;
    let at = |i: usize, j: usize| {
        let (a, b) = (-5.0 + 10.0 * i as f64 / n as f64, -5.0 + 10.0 * j as f64 / n as f64);
        [a, b, (a * a - b * b) / 10.0]
    };
    let mut flat = Vec::new();
    for i in 0..n {
        for j in 0..n {
            for tri in [[at(i, j), at(i + 1, j), at(i, j + 1)], [at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)]] {
                flat.extend(tri.iter().flatten());
            }
        }
    }
    let m = Mesh::new(flat).unwrap();
    let all: Vec<usize> = (0..m.count).collect();
    stops_at_any_ask("a patch's space", 3, &|w| patch::space(&m, 0, None, None, w).map(|s| s.len()));
    stops_at_any_ask("a patch's fit", 10, &|w| match patch::fit(&m, &all, m.exact(), w) {
        Ok(p) => Ok(p.surface.control().len()),
        Err(patch::Refused::Stopped(e)) => Err(e),
        Err(e) => Err(Error::from(e.why())),
    });
    let made = patch::fit(&m, &all, m.exact(), &Watch::none()).unwrap_or_else(|e| panic!("{}", e.why())).surface;
    stops_at_any_ask("a patch fitted again", 5, &|w| match patch::between(&m, &all, &made, w) {
        Ok(d) => Ok(d.map(f64::to_bits)),
        Err(patch::Refused::Stopped(e)) => Err(e),
        Err(e) => Err(Error::from(e.why())),
    });
    // the same with an L of its facets left out: a hole its middle does not see all of, closed between its own vertices
    let holed: Vec<usize> = (0..m.count)
        .filter(|&t| {
            let (a, b) = (m.centroids[t][0], m.centroids[t][1]);
            !((-3.0..3.0).contains(&a) && (-3.0..-2.0).contains(&b) || (-3.0..-2.0).contains(&a) && (-3.0..3.0).contains(&b))
        })
        .collect();
    stops_at_any_ask("a patch's fit round a hole", 10, &|w| match patch::fit(&m, &holed, m.exact(), w) {
        Ok(p) => Ok(p.surface.control().len()),
        Err(patch::Refused::Stopped(e)) => Err(e),
        Err(e) => Err(Error::from(e.why())),
    });
    // with a U guide and a V guide crossing it, from border to border
    let guides = [
        patch::Guide { way: patch::Way::U, points: (0..=n).map(|i| at(i, 20)).collect(), jump: false, on: Vec::new() },
        patch::Guide { way: patch::Way::V, points: (0..=n).map(|j| at(30, j)).collect(), jump: false, on: Vec::new() },
    ];
    stops_at_any_ask("a patch's guided fit", 10, &|w| match patch::fit_guided(&m, &all, m.exact(), &guides, w) {
        Ok(p) => Ok(p.patch.surface.control().len()),
        Err(patch::Refused::Stopped(e)) => Err(e),
        Err(e) => Err(Error::from(e.why())),
    });
    // the two drawn over the facets, by no edges of theirs: the region cut along them
    let over = [over_facets(n, 20, patch::Way::U, false, &at), over_facets(n, 30, patch::Way::V, false, &at)];
    stops_at_any_ask("a patch's fit along curves over its facets", 10, &|w| match patch::fit_guided(&m, &all, m.exact(), &over, w) {
        Ok(p) if p.uses == [patch::Use::Used, patch::Use::Used] => Ok(p.patch.surface.control().len()),
        Ok(p) => panic!("not followed: {:?}", p.uses),
        Err(patch::Refused::Stopped(e)) => Err(e),
        Err(e) => Err(Error::from(e.why())),
    });
    // laid by the guides alone: three walls, and a V guide across from one U wall to the other
    let walls = [
        patch::Guide { way: patch::Way::U, points: (0..=n).map(|i| at(i, 0)).collect(), jump: false, on: Vec::new() },
        patch::Guide { way: patch::Way::V, points: (0..=n).map(|j| at(n, j)).collect(), jump: false, on: Vec::new() },
        patch::Guide { way: patch::Way::U, points: (0..=n).map(|i| at(i, n)).collect(), jump: false, on: Vec::new() },
        patch::Guide { way: patch::Way::V, points: (0..=n).map(|j| at(30, j)).collect(), jump: false, on: Vec::new() },
    ];
    stops_at_any_ask("a patch's fit laid by hand", 10, &|w| match patch::fit_drawn(&m, &all, m.exact(), &walls, w) {
        Ok(p) => Ok(p.patch.surface.control().len()),
        Err(patch::Refused::Stopped(e)) => Err(e),
        Err(e) => Err(Error::from(e.why())),
    });
    // the guides it finds itself: its four walls and an edge line each way
    stops_at_any_ask("a patch's guides found", 10, &|w| match patch::guides_found(&m, &all, 1, w) {
        Ok(g) => Ok(g.len()),
        Err(patch::Refused::Stopped(e)) => Err(e),
        Err(e) => Err(Error::from(e.why())),
    });
    stops_at_any_ask("a patch's fit with the guides found", 10, &|w| match patch::fit_found(&m, &all, m.exact(), 1, w) {
        Ok(p) => Ok(p.1.patch.surface.control().len()),
        Err(patch::Refused::Stopped(e)) => Err(e),
        Err(e) => Err(Error::from(e.why())),
    });
    // at a tolerance no net of these facets reaches: the nearest fit, with the two guides
    stops_at_any_ask("a patch's nearest fit", 10, &|w| match patch::fit_guided_near(&m, &all, 1e-3 * m.exact(), &guides, w) {
        Ok(p) => Ok(p.patch.surface.control().len()),
        Err(patch::Refused::Stopped(e)) => Err(e),
        Err(e) => Err(Error::from(e.why())),
    });
    stops_at_any_ask("a patch's facets unpinched", 3, &|w| patch::unpinched(&m, &all, w).map(|s| s.len()));
    // a painting with the patch, and its measurement against it
    let fitted = patch::fit(&m, &all, m.exact(), &Watch::none()).unwrap();
    let given = [untessellator::painting::Patched { surface: fitted.surface, facets: all.clone(), tol: m.exact() }];
    stops_at_any_ask("a painting with a patch", 3, &|w| {
        let p = untessellator::painting::painted_with(&m, &[], &given, w)?;
        let d = untessellator::measurements::measure(&m, &p, w);
        w.check()?;
        Ok(d.worst_rel)
    });
}

/// The freeform faces read from the facets (painting::patches: the flat pieces, the edges' readings, the tree, the pieces,
/// their joining, the fits) on a sheet of 3200 facets with a crease: stopped at any ask it is cancelled, soon.
#[test]
fn patches_read_stop_when_told() {
    let n = 40;
    let at = |i: usize, j: usize| {
        let (x, y) = (40.0 * i as f64 / n as f64, 30.0 * j as f64 / n as f64);
        [x, y, 5.0 * (0.05 * x).sin() * (0.07 * y + 0.2).sin() + 0.002 * x * y - 0.25 * (x - 20.0).max(0.0)].map(|x| f64::from(x as f32))
    };
    let mut flat = Vec::new();
    for i in 0..n {
        for j in 0..n {
            for tri in [[at(i, j), at(i + 1, j), at(i, j + 1)], [at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)]] {
                flat.extend(tri.iter().flatten());
            }
        }
    }
    stops_at_any_ask("patches read", 10, &|w| {
        // (a mesh keeps the fits made on it: a new one each time, so each run asks as often)
        let m = Mesh::new(flat.clone()).unwrap();
        painting::patches(&m, FaceTol::ChordAtLeast(5e-5 * m.diagonal), None, w).map(|e| {
            assert_eq!(e.iter().map(|p| p.facets.len()).collect::<Vec<_>>(), [m.count / 2; 2]);
        })
    });
}

/// A prism on a wavy outline: `n` segments of a curve no line or arc is, in `rows` rows, open at its ends.
fn wavy_wall(n: usize, rows: usize) -> Mesh {
    wall(n, rows, |i| {
        let t = 40.0 * i as f64 / n as f64;
        [t, 3.0 * (0.31 * t).sin() + 0.02 * t * t]
    })
}

/// A prism on an ellipse of `n` segments, in `rows` rows, closed all round and open at its ends.
fn oval_wall(n: usize, rows: usize) -> Mesh {
    wall(n, rows, |i| {
        let a = std::f64::consts::TAU * (i % n) as f64 / n as f64;
        [30.0 * a.cos(), 18.0 * a.sin()]
    })
}

/// A prism 25 high on the outline of the points `foot` (of 0..=n), in `rows` rows, open at its ends.
fn wall(n: usize, rows: usize, foot: impl Fn(usize) -> [f64; 2]) -> Mesh {
    let at = |i: usize, j: usize| {
        let [x, y] = foot(i);
        [x, y, 25.0 * j as f64 / rows as f64].map(|x| f64::from(x as f32))
    };
    let mut flat = Vec::new();
    for i in 0..n {
        for j in 0..rows {
            for tri in [[at(i, j), at(i + 1, j), at(i + 1, j + 1)], [at(i, j), at(i + 1, j + 1), at(i, j + 1)]] {
                flat.extend(tri.iter().flatten());
            }
        }
    }
    Mesh::new(flat).unwrap()
}

/// The extrusions read from the facets (painting::extrusions: the panels, the creases, the walls, the profiles, the fit):
/// stopped at any ask it is cancelled, soon.
#[test]
fn extrusions_read_stop_when_told() {
    let read = |m: &Mesh, w: &Watch| {
        painting::extrusions(m, None, w).map(|e| {
            assert_eq!(e.iter().map(|p| p.facets.len()).sum::<usize>(), m.count);
            e.len()
        })
    };
    let open = wavy_wall(120, 6);
    stops_at_any_ask("extrusions read", 10, &|w| read(&open, w));
    let closed = oval_wall(120, 6);
    stops_at_any_ask("extrusions read all round", 10, &|w| read(&closed, w));
    // the profile of a closed one is read thrice round, all of it at the asks these begin with
    for (n, rows) in [(120, 1), (120, 6), (1500, 1)] {
        let m = oval_wall(n, rows);
        for ask in 1..=100 {
            stops_at(&format!("extrusions read round {n} segments in {rows} rows"), ask, &|w| read(&m, w));
        }
    }
}

/// The faces standing in the walls (painting::standing: the same, and the stretches of the profiles) of a scalloped one, 60 arcs of
/// 8 chords, and of a bore in one arc of 1500 chords, read round and round: stopped at any ask it is cancelled, soon.
#[test]
fn standing_faces_read_stop_when_told() {
    let read = |m: &Mesh, w: &Watch| {
        painting::standing(m, None, w).map(|e| {
            assert_eq!(e.iter().map(|r| r.support.len()).sum::<usize>(), m.count);
            e.len()
        })
    };
    let scallops = |i: usize| {
        let (k, a) = ((i / 8) as f64, std::f64::consts::PI * (1.0 - (i % 8) as f64 / 8.0));
        [k + 0.5 + 0.5 * a.cos(), 0.5 * a.sin()]
    };
    let bore = |i: usize| {
        let a = std::f64::consts::TAU * (i % 1500) as f64 / 1500.0;
        [20.0 * a.cos(), 20.0 * a.sin()]
    };
    let wall = |n: usize, p: &dyn Fn(usize) -> [f64; 2]| {
        let at = |i: usize, z: f64| [p(i)[0], p(i)[1], z].map(|x| f64::from(x as f32));
        let quad = |i: usize| [at(i, 0.0), at(i + 1, 0.0), at(i + 1, 3.0), at(i, 0.0), at(i + 1, 3.0), at(i, 3.0)];
        Mesh::new((0..n).flat_map(quad).flatten().collect()).unwrap()
    };
    let (open, closed) = (wall(480, &scallops), wall(1500, &bore));
    stops_at_any_ask("standing faces read", 10, &|w| read(&open, w));
    stops_at_any_ask("standing faces read all round", 10, &|w| read(&closed, w));
}

/// A linear extrusion's fit (patch::fit_extruded: the region, the walk along its profile, the solves, the feet) on a
/// wave of 7200 facets skew to its grid: stopped at any ask it is cancelled, soon.
#[test]
fn an_extrusion_stops_when_told() {
    use untessellator::patch;
    let n = 60;
    let at = |i: usize, j: usize| {
        let (a, b) = (10.0 * i as f64 / n as f64, 10.0 * j as f64 / n as f64);
        [a, b, (0.9 * (a + 0.2 * b)).sin()]
    };
    let mut flat = Vec::new();
    for i in 0..n {
        for j in 0..n {
            for tri in [[at(i, j), at(i + 1, j), at(i, j + 1)], [at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)]] {
                flat.extend(tri.iter().flatten());
            }
        }
    }
    let m = Mesh::new(flat).unwrap();
    let all: Vec<usize> = (0..m.count).collect();
    stops_at_any_ask("an extrusion's fit", 10, &|w| match patch::fit_extruded(&m, &all, m.exact(), w) {
        Ok(p) => Ok(p.surface.control().len()),
        Err(patch::Refused::Stopped(e)) => Err(e),
        Err(e) => panic!("refused: {}", e.why()),
    });
    // one no extrusion holds (the wave grows along it): the nearest
    let mut flat = Vec::new();
    for t in 0..m.count {
        for k in 0..3 {
            let p = m.corner(t, k);
            flat.extend([p[0], p[1], p[2] * (1.0 + 0.03 * p[1])]);
        }
    }
    let m = Mesh::new(flat).unwrap();
    stops_at_any_ask("an extrusion's nearest fit", 10, &|w| match patch::fit_extruded_near(&m, &all, m.exact(), w) {
        Ok(p) if p.worst > m.exact() => Ok(p.surface.control().len()),
        Ok(p) => panic!("no draft: {}", p.worst),
        Err(patch::Refused::Stopped(e)) => Err(e),
        Err(e) => panic!("refused: {}", e.why()),
    });
    // with lines along the sweep, one of them a break: the wave square to its grid
    let spot = |i: usize, j: usize| {
        let (a, b) = (10.0 * i as f64 / n as f64, 10.0 * j as f64 / n as f64);
        [a, b, (0.9 * a).sin()]
    };
    let mut flat = Vec::new();
    for i in 0..n {
        for j in 0..n {
            for tri in [[spot(i, j), spot(i + 1, j), spot(i, j + 1)], [spot(i + 1, j), spot(i + 1, j + 1), spot(i, j + 1)]] {
                flat.extend(tri.iter().flatten());
            }
        }
    }
    let m = Mesh::new(flat).unwrap();
    let mut lines: Vec<patch::Guide> =
        [20, 40].map(|i| patch::Guide { way: patch::Way::V, points: (0..=n).map(|j| spot(i, j)).collect(), jump: i == 20, on: Vec::new() }).into();
    // and an end of the face, square to them
    lines.push(patch::Guide { way: patch::Way::U, points: (0..=n).map(|i| spot(i, 0)).collect(), jump: false, on: Vec::new() });
    let over: Vec<patch::Guide> = [20, 40].map(|i| over_facets(n, i, patch::Way::V, i == 20, &spot)).into();
    for (name, lines) in [("an extrusion's fit along lines", &lines), ("an extrusion's fit along lines over its facets", &over)] {
        stops_at_any_ask(name, 10, &|w| match patch::fit_extruded_along(&m, &all, m.exact(), lines, w) {
            Ok(g) if g.uses.iter().all(|u| *u == patch::Use::Used) => Ok(g.patch.surface.control().len()),
            Ok(g) => panic!("not followed: {:?}", g.uses),
            Err(patch::Refused::Stopped(e)) => Err(e),
            Err(e) => panic!("refused: {}", e.why()),
        });
    }
}

/// A solid with patches (a box whose top is two patches across a seam, the corners and edges placed on them, the
/// edges thinned), its faults (a patch's surface checked whole) and its borders judged against the patches
/// (brep::conflicts_located): stopped at any ask they are cancelled, soon.
#[test]
fn a_solid_with_patches_stops_when_told() {
    use common::patched::{self, Paint, SIDE, Side};
    let b = patched::waved(&patched::wave, 24);
    let half = 0.5 * SIDE;
    let top = vec![
        (b.facets(Side::Top, |c| c[0] < half), Paint::Patch, patched::plane(Side::Top)),
        (b.facets(Side::Top, |c| c[0] > half), Paint::Patch, patched::plane(Side::Top)),
    ];
    let (painted, _) = patched::with_top(&b, top);
    stops_at_any_ask("a solid with patches", 10, &|w| brep::build_watched(&b.mesh, &painted, w).map(|s| s.faces.len()));
    let solid = brep::build(&b.mesh, &painted).unwrap();
    assert_eq!(solid.faults(&Watch::none()).unwrap(), vec![]);
    stops_at_any_ask("its faults", 2, &|w| solid.faults(w));
    stops_at_any_ask("its borders judged", 3, &|w| brep::conflicts_located(&b.mesh, &painted, FaceTol::Chord, w));
}

/// A curve over a grid of `n` cells a side cut as the tests' sheets are (each cell's diagonal from its (i + 1, j) to its
/// (i, j + 1)), `k` and two fifths of a cell from its side: along the first way (U) or the second, by no vertex, each
/// edge it crosses in order. `at`: the grid's point (i, j).
fn over_facets(n: usize, k: usize, way: untessellator::patch::Way, jump: bool, at: &dyn Fn(usize, usize) -> [f64; 3]) -> untessellator::patch::Guide {
    use untessellator::patch::{Crossing, Way};
    let grid = |along: usize, across: usize| if way == Way::U { at(along, across) } else { at(across, along) };
    let mut on = Vec::new();
    for i in 0..=n {
        on.push(Crossing { ends: [grid(i, k), grid(i, k + 1)], share: 0.4 });
        if i < n {
            on.push(Crossing { ends: [grid(i + 1, k), grid(i, k + 1)], share: 0.4 });
        }
    }
    let points = on.iter().map(|x| [0, 1, 2].map(|q| x.ends[0][q] + x.share * (x.ends[1][q] - x.ends[0][q]))).collect();
    untessellator::patch::Guide { way, points, jump, on }
}
