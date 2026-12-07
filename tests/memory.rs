//! The memory ledger (watch.rs): the same on any pool; under any quota below its peak the painting stops with
//! OverQuota, and at its peak it paints as with no quota; and it follows the memory the painting really holds (a
//! counting allocator: this test binary's own).

mod common;

use common::testdata;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use untessellator::watch::{Error, Watch, default_quota};
use untessellator::{mesh::Mesh, paint::Painted, painting, stl};

/// The heap now and at its peak (since last reset), as allocated through this binary.
struct Counting;
static NOW: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

fn grew(by: usize) {
    let now = NOW.fetch_add(by, Relaxed) + by;
    PEAK.fetch_max(now, Relaxed);
}

// SAFETY: every call goes to System with the same arguments; the counters only count.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        grew(l.size());
        // SAFETY: as System::alloc
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        NOW.fetch_sub(l.size(), Relaxed);
        // SAFETY: as System::dealloc
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        if size > l.size() {
            grew(size - l.size());
        } else {
            NOW.fetch_sub(l.size() - size, Relaxed);
        }
        // SAFETY: as System::realloc
        unsafe { System.realloc(p, l, size) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// Held by each test: the counters are this binary's, so its tests run one at a time.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn alone() -> std::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

const PARTS: [&str; 3] = ["SampleBracket", "ball-seat", "countersunk-plate"];

fn mesh(name: &str) -> Mesh {
    Mesh::new(stl::load(&testdata().join(format!("{name}.stl"))).unwrap()).unwrap()
}

/// The painting under `watch`.
fn paint(mesh: &Mesh, watch: &Watch) -> Result<Painted, Error> {
    let regions = painting::surfaces(mesh, watch)?;
    painting::painted(mesh, &regions, watch)
}

/// The ledger's peak painting `name` on a pool of `threads`.
fn peak_on(name: &str, threads: usize) -> usize {
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
    pool.install(|| {
        let m = mesh(name);
        let watch = Watch::none();
        paint(&m, &watch).unwrap();
        watch.peak()
    })
}

#[test]
fn the_ledger_is_the_same_on_any_pool() {
    let _alone = alone();
    for name in PARTS {
        assert_eq!(peak_on(name, 1), peak_on(name, 4), "{name}");
    }
}

#[test]
fn below_its_peak_it_stops_over_the_quota() {
    let _alone = alone();
    for name in PARTS {
        let m = mesh(name);
        let free = Watch::none();
        let plain = paint(&m, &free).unwrap();
        let peak = free.peak();
        assert!(peak > 0 && peak < default_quota(m.count), "{name}: peak {peak} of {}", default_quota(m.count));
        // at its peak: as with no quota
        let at = Watch::none().with_quota(peak);
        let same = paint(&mesh(name), &at).unwrap();
        assert_eq!(same.owner, plain.owner, "{name}");
        // below it, anywhere from a few bytes to most of it: OverQuota, holding more than the quota
        for share in [0.0, 0.1, 0.5, 0.9, 0.999] {
            let quota = (peak as f64 * share) as usize;
            match paint(&mesh(name), &Watch::none().with_quota(quota)) {
                Err(Error::OverQuota { used, quota: q, .. }) => {
                    assert!(used > q && q == quota, "{name}: {used} held, quota {q}");
                }
                other => panic!("{name}: quota {quota} of a peak {peak}: {:?}", other.map(|p| p.groups.len())),
            }
        }
    }
}

#[test]
fn the_ledger_follows_the_heap() {
    // the heap counted is this test's alone: the others wait (alone), and it paints on a pool of one
    let _alone = alone();
    for name in ["ball-seat", "countersunk-plate"] {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap();
        let start = NOW.load(Relaxed);
        let m = mesh(name);
        // the peak from here: the mesh as built, not what building it took (that is the caller's, before the watch)
        PEAK.store(NOW.load(Relaxed), Relaxed);
        let watch = Watch::none();
        pool.install(|| paint(&m, &watch).unwrap());
        // the heap at the painting's peak, the mesh it was given included
        let real = PEAK.load(Relaxed) - start;
        let ledger = watch.peak();
        let ratio = real as f64 / ledger as f64;
        println!("{name}: heap {real} bytes, ledger {ledger}: {ratio:.2}");
        assert!((0.5..=2.0).contains(&ratio), "{name}: the heap's peak {real} is {ratio:.2} x the ledger's {ledger}");
    }
}
