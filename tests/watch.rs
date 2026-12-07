//! A watched reconstruction (watch.rs): unwatched it is reconstruct exactly; told to stop after any number of asks
//! it returns Cancelled; its progress never goes backwards. And a probe (ignored; `WATCH_PROBE=<stl>,<stl>`) of the
//! longest stretch between two asks, on one thread.

mod common;

use common::testdata;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use untessellator::watch::{Error, Progress, Stage, Watch};
use untessellator::{brep, mesh::Mesh, painting, reconstruct, reconstruct_watched, step, stl};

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
        assert_eq!(step::write(&plain.brep, name), step::write(&watched.brep, name), "{name}");
        assert_eq!(plain.tolerance, watched.tolerance, "{name}");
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

/// The longest stretches between two asks of the watch, painting and building each part in `WATCH_PROBE` on one
/// thread, with the stage they followed.
#[test]
#[ignore]
fn probe_longest_stretch_between_asks() {
    let Ok(list) = std::env::var("WATCH_PROBE") else { return };
    let pool = rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap();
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
        pool.install(|| {
            let regions = painting::surfaces(&mesh, &watch).unwrap();
            let painted = painting::painted(&mesh, &regions, &watch).unwrap();
            let _ = brep::build_watched(&mesh, &painted, &watch);
        });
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
