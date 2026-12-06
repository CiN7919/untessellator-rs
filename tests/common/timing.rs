//! Time budgets for the painting tests: each part's painting time against the time recorded for it (ci/timing.tsv,
//! ci/extended-timing.tsv, ci/gallery-timing.tsv, ci/private-timing.tsv), so a change that makes processing much slower fails like one
//! that makes it worse, and a part that hangs stops the run instead of stalling it.
//!
//! - A part fails when it takes more than SLOWER x its recorded time + SLACK seconds, and a set fails when its
//!   total takes more than TOTAL x its recorded total + TOTAL_SLACK.
//! - A watchdog stops the whole run (exit code 124, a `TIMEOUT:` line) when a part runs past HANG x its recorded
//!   time + HANG_SLACK, or UNKNOWN seconds for a part with no recorded time.
//! - Parts run shortest first (by recorded time, else by file size), so a problem shows up early.
//! - A part's time is CPU time (on_one_thread): it paints on a thread of its own and is charged that thread's CPU
//!   clock, so what else the machine runs (another build, the other parts) does not count. The watchdog alone keeps
//!   to the wall clock, to stop a part that hangs without working.
//!
//! - A CPU budget stops a part, not the run: past BUDGET_SMALL, BUDGET_MEDIUM or BUDGET_LARGE seconds of its own
//!   thread's CPU time, by its group (groups.rs), its painting is cancelled through its watch (watch.rs) and the
//!   part fails ("over its CPU budget"), the rest of the run going on. Fixed, not from the recorded times, so it
//!   holds on any machine and on a CI runner too; UNTESSELLATOR_CPU_BUDGET=off lifts it (a run that looks at a
//!   slow part on purpose).
//!
//! The times are this machine's and stay on it (the files are not in git): record them with UPDATE_TIMING=1 before
//! testing on a machine, and they are rewritten with the baselines (UPDATE_BASELINE=1, ci/check.sh --update).
//! With none recorded, nothing is failed for time. A CI runner (CI set) or UNTESSELLATOR_TIMING=off checks no time:
//! only the watchdog's UNKNOWN limit stops a part that hangs.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// A part fails beyond SLOWER x its time + SLACK seconds.
pub const SLOWER: f64 = 2.0;
pub const SLACK: f64 = 2.0;
/// A set fails beyond TOTAL x its total + TOTAL_SLACK seconds.
pub const TOTAL: f64 = 1.25;
pub const TOTAL_SLACK: f64 = 5.0;
/// Noted (not failed) beyond NOTE x the time + SLACK.
pub const NOTE: f64 = 1.25;
/// The watchdog stops the run beyond HANG x the time + HANG_SLACK seconds, or UNKNOWN seconds with no time.
pub const HANG: f64 = 5.0;
pub const HANG_SLACK: f64 = 30.0;
pub const UNKNOWN: f64 = 1800.0;

/// A part's CPU budget, by its group: seconds of its painting thread's CPU time.
pub const BUDGET_SMALL: f64 = 10.0;
pub const BUDGET_MEDIUM: f64 = 20.0;
pub const BUDGET_LARGE: f64 = 60.0;

/// The CPU budget of a part of `triangles` (BUDGET_SMALL, _MEDIUM or _LARGE by its group); None when lifted
/// (UNTESSELLATOR_CPU_BUDGET=off).
pub fn budget(triangles: usize) -> Option<f64> {
    if std::env::var("UNTESSELLATOR_CPU_BUDGET").is_ok_and(|v| v == "off") {
        return None;
    }
    Some(match super::groups::Group::of(triangles as u64) {
        super::groups::Group::Small => BUDGET_SMALL,
        super::groups::Group::Medium => BUDGET_MEDIUM,
        super::groups::Group::Large => BUDGET_LARGE,
    })
}

/// A CPU budget for work on the calling thread: started where the work starts, and asked (as a watch's
/// `cancelled`) on the same thread, as on_one_thread runs a part. The clock is a system call, so it is read every
/// CLOCK_EVERY asks: the watch asks within every 1000 iterations, the clock a few times a millisecond at most.
pub struct CpuBudget {
    limit: f64,
    start: f64,
    asks: std::sync::atomic::AtomicU32,
    over: AtomicBool,
}

const CLOCK_EVERY: u32 = 64;

impl CpuBudget {
    pub fn start(limit: f64) -> CpuBudget {
        CpuBudget { limit, start: thread_cpu(), asks: Default::default(), over: AtomicBool::new(false) }
    }

    /// Whether the work has spent its budget (once true, always).
    pub fn spent(&self) -> bool {
        if self.over.load(Ordering::Relaxed) {
            return true;
        }
        if !self.asks.fetch_add(1, Ordering::Relaxed).is_multiple_of(CLOCK_EVERY) {
            return false;
        }
        let over = self.used() > self.limit;
        if over {
            self.over.store(true, Ordering::Relaxed);
        }
        over
    }

    /// The CPU seconds spent so far.
    pub fn used(&self) -> f64 {
        thread_cpu() - self.start
    }

    pub fn limit(&self) -> f64 {
        self.limit
    }
}

/// Runs `f` on a rayon pool of one thread, so all of it (the painting's par_map included: serial on one thread)
/// runs on that thread, and returns its result with the CPU time that thread spent on it, in seconds.
pub fn on_one_thread<T: Send>(f: impl FnOnce() -> T + Send) -> (T, f64) {
    let pool = rayon::ThreadPoolBuilder::new().num_threads(1).build().expect("a pool of one thread");
    pool.install(|| {
        let started = thread_cpu();
        let r = f();
        (r, thread_cpu() - started)
    })
}

/// The calling thread's CPU time, in seconds (CLOCK_THREAD_CPUTIME_ID); elsewhere than Linux, the wall clock.
#[cfg(target_os = "linux")]
fn thread_cpu() -> f64 {
    #[repr(C)]
    struct Timespec {
        sec: i64,
        nsec: i64,
    }
    unsafe extern "C" {
        fn clock_gettime(clock: i32, ts: *mut Timespec) -> i32;
    }
    const CLOCK_THREAD_CPUTIME_ID: i32 = 3;
    let mut ts = Timespec { sec: 0, nsec: 0 };
    // SAFETY: clock_gettime writes one timespec (two 64-bit fields on 64-bit Linux) into `ts`
    let ok = unsafe { clock_gettime(CLOCK_THREAD_CPUTIME_ID, &mut ts) } == 0;
    assert!(ok, "clock_gettime(CLOCK_THREAD_CPUTIME_ID)");
    ts.sec as f64 + ts.nsec as f64 * 1e-9
}

#[cfg(not(target_os = "linux"))]
fn thread_cpu() -> f64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// Recorded seconds per part; empty when the file does not exist yet.
pub fn read(path: &Path) -> BTreeMap<String, f64> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty() && !l.starts_with("part\t"))
        .filter_map(|l| {
            let (name, s) = l.split_once('\t')?;
            Some((name.to_string(), s.trim().parse().ok()?))
        })
        .collect()
}

/// Whether times are checked: not on a CI runner (CI set) nor with UNTESSELLATOR_TIMING=off.
pub fn checked() -> bool {
    std::env::var_os("CI").is_none() && std::env::var("UNTESSELLATOR_TIMING").map_or(true, |v| v != "off")
}

/// Whether to rewrite the times: UPDATE_BASELINE or UPDATE_TIMING set.
pub fn updating() -> bool {
    std::env::var_os("UPDATE_BASELINE").is_some() || std::env::var_os("UPDATE_TIMING").is_some()
}

pub fn write(path: &Path, times: &BTreeMap<String, f64>) {
    let mut s = String::from(
        "# Painting time per part in seconds on this machine, not in git (see tests/common/timing.rs). Rewritten\n\
         # with the baseline, or alone with UPDATE_TIMING=1.\npart\tseconds\n",
    );
    for (name, t) in times {
        s.push_str(&format!("{name}\t{t:.2}\n"));
    }
    std::fs::write(path, s).unwrap();
}

/// The order to run parts in: shortest recorded time first; parts without one by size, after those with one.
pub fn shortest_first(parts: &mut [(u64, String)], recorded: &BTreeMap<String, f64>) {
    parts.sort_by(|a, b| {
        let (ta, tb) = (recorded.get(&a.1), recorded.get(&b.1));
        match (ta, tb) {
            (Some(x), Some(y)) => x.total_cmp(y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a.0.cmp(&b.0),
        }
        .then(a.1.cmp(&b.1))
    });
}

/// Stops the run if dropped too late: the part named runs past its hang limit.
pub struct Watchdog {
    done: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Watchdog {
    pub fn start(name: &str, recorded: Option<f64>) -> Watchdog {
        let limit = recorded.filter(|_| checked()).map_or(UNKNOWN, |t| HANG * t + HANG_SLACK);
        let done = Arc::new(AtomicBool::new(false));
        let flag = done.clone();
        let name = name.to_string();
        let thread = std::thread::spawn(move || {
            let started = Instant::now();
            let deadline = Duration::from_secs_f64(limit);
            while !flag.load(Ordering::Relaxed) {
                let elapsed = started.elapsed();
                if elapsed >= deadline {
                    eprintln!(
                        "\nTIMEOUT: {name} still painting after {:.0} s (recorded {}): stopping the run. A change \
                         that slows processing this much needs another solution (see AGENTS.md).",
                        elapsed.as_secs_f64(),
                        recorded.map_or("none".to_string(), |t| format!("{t:.1} s"))
                    );
                    std::process::exit(124);
                }
                std::thread::park_timeout((deadline - elapsed).min(Duration::from_millis(200)));
            }
        });
        Watchdog { done, thread: Some(thread) }
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}

/// The time problems (failures) and notes of a run against the recorded times. Parts with no recorded time are
/// noted, not failed.
pub fn compare(set: &str, recorded: &BTreeMap<String, f64>, times: &BTreeMap<String, f64>) -> (Vec<String>, Vec<String>) {
    let (mut worse, mut notes) = (Vec::new(), Vec::new());
    if !checked() {
        notes.push(format!("{set}: times not checked (CI, or UNTESSELLATOR_TIMING=off)"));
        return (worse, notes);
    }
    if recorded.is_empty() {
        notes.push(format!("{set}: no times recorded on this machine, none checked: record them with UPDATE_TIMING=1 (see AGENTS.md)"));
        return (worse, notes);
    }
    let (mut base_total, mut total) = (0.0, 0.0);
    for (name, &t) in times {
        let Some(&b) = recorded.get(name) else {
            notes.push(format!("{name}: {t:.1} s, no recorded time"));
            continue;
        };
        base_total += b;
        total += t;
        if t > SLOWER * b + SLACK {
            worse.push(format!("{name}: {b:.1} s -> {t:.1} s (slower)"));
        } else if t > NOTE * b + SLACK {
            notes.push(format!("{name}: {b:.1} s -> {t:.1} s (slower, within the budget)"));
        }
    }
    if total > TOTAL * base_total + TOTAL_SLACK {
        worse.push(format!("{set}: total {base_total:.0} s -> {total:.0} s (slower by {:.0}%)", 100.0 * (total / base_total - 1.0)));
    } else if base_total > 0.0 {
        notes.push(format!("{set}: total {base_total:.0} s -> {total:.0} s ({:+.0}%)", 100.0 * (total / base_total - 1.0)));
    }
    (worse, notes)
}
