//! Work checks for the painting tests: a part's work is the user-space instructions its painting thread runs (a
//! hardware counter opened on that thread with perf_event_open), not its time. Time moves with whatever else the
//! machine runs (other gates, builds); the count does not, so the checks hold on a shared machine.
//!
//! - The reference ("before") is a record of each part's count, kept outside any clone, in the work cache
//!   (`${UNTESSELLATOR_CACHE:-~/.cache/untessellator}/work/<key>/<set>.tsv`). The key is the content that decides the
//!   work (the sources the tests are built from, the hints and baselines, the test data's checksums), the toolchain
//!   and the CPU (ci/work.sh), so clones with the same content share it and a doc edit leaves it. ci/check.sh passes
//!   the records of this content and of its nearest first-parent ancestors (UNTESSELLATOR_WORK_BEFORE); each part
//!   is compared with the nearest that has it. With none, the run records itself and compares nothing.
//! - A set fails when its total is above SET_LIMIT x its reference's (over the parts both have); a part fails above
//!   PART_LIMIT x its own reference and is noted above PART_NOTE. No slack: these are ratios of counts.
//! - A run of the whole set that fails nothing records its parts under its own key (UNTESSELLATOR_WORK_RECORD),
//!   keeping the parts it did not run; with UPDATE_BASELINE or UPDATE_WORK it records whatever the limits say.
//!   Several gates may record at once: a record is merged under a lock and written whole, then renamed.
//! - Parts run fewest instructions first (by their reference; parts without one by size, after them).
//! - A budget stops a part, not the run: past BUDGET_SMALL, _MEDIUM or _LARGE instructions by its group (groups.rs)
//!   its painting is cancelled through its watch (watch.rs) and the part fails "over its work budget", the run going
//!   on. Fixed, from no record. UNTESSELLATOR_CPU_BUDGET=off lifts it (a run that looks at a slow part on purpose).
//! - The watchdog stops the whole run (exit code 124, a `TIMEOUT:` line) when a part's thread has done no work for
//!   STALL seconds (asleep or deadlocked: load slows a thread, it never stops it) or has done HANG x its budget (a
//!   loop that never asks its watch, so the budget cannot stop it).
//! - Without a counter (not Linux, no permission, a CI runner (CI set) or UNTESSELLATOR_WORK=off) no work is checked
//!   or recorded, and the run says so; the budgets are the CPU seconds BUDGET_*_SECONDS of the part's thread, and
//!   the watchdog watches that thread's CPU clock.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// A set fails above SET_LIMIT x its reference's total.
pub const SET_LIMIT: f64 = 1.02;
/// A part fails above PART_LIMIT x its reference, and is noted above PART_NOTE.
pub const PART_LIMIT: f64 = 2.0;
pub const PART_NOTE: f64 = 1.25;
/// The watchdog: no work for STALL seconds of the wall clock, or HANG x the part's budget, stops the run.
pub const STALL: f64 = 120.0;
pub const HANG: f64 = 3.0;
/// The watchdog's ceiling for a painting no budget stops and no reference sizes yet (a first run on an empty cache),
/// in large budgets: generous, as the regions' heaviest part already needs most of 3.
pub const UNSIZED: f64 = 10.0;

/// A part's budget by its group, in user-space instructions: 10, 20 and 60 CPU-seconds at the rate measured when they
/// were set (5.8e9 instructions per CPU-second over the sets' parts, the gate's own runs on an idle machine), rounded
/// up to two significant figures (one would have given the medium parts 72% more, enough for a part stopped at 20 s
/// to paint).
pub const BUDGET_SMALL: u64 = 58_000_000_000;
pub const BUDGET_MEDIUM: u64 = 120_000_000_000;
pub const BUDGET_LARGE: u64 = 350_000_000_000;
/// The same budgets where no counter exists: CPU seconds of the part's thread.
pub const BUDGET_SMALL_SECONDS: f64 = 10.0;
pub const BUDGET_MEDIUM_SECONDS: f64 = 20.0;
pub const BUDGET_LARGE_SECONDS: f64 = 60.0;

// ---- the counter ---------------------------------------------------------------------------------------------------

#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
mod counter {
    use std::fs::File;
    use std::io::Read;
    use std::os::fd::FromRawFd;

    /// perf_event_attr as of its first version (PERF_ATTR_SIZE_VER0, 64 bytes), which every kernel takes.
    #[repr(C)]
    struct Attr {
        kind: u32,
        size: u32,
        config: u64,
        sample_period: u64,
        sample_type: u64,
        read_format: u64,
        flags: u64,
        wakeup_events: u32,
        bp_type: u32,
        config1: u64,
    }
    const HARDWARE: u32 = 0;
    const INSTRUCTIONS: u64 = 1;
    const TOTAL_TIME_ENABLED: u64 = 1;
    const TOTAL_TIME_RUNNING: u64 = 2;
    const EXCLUDE_KERNEL: u64 = 1 << 5;
    const EXCLUDE_HV: u64 = 1 << 6;
    const FD_CLOEXEC: u64 = 8;
    #[cfg(target_arch = "x86_64")]
    const PERF_EVENT_OPEN: i64 = 298;
    #[cfg(target_arch = "aarch64")]
    const PERF_EVENT_OPEN: i64 = 241;

    unsafe extern "C" {
        fn syscall(number: i64, ...) -> i64;
    }

    /// A counter of the calling thread's user-space instructions, from now on (not inherited by threads it starts).
    pub fn open() -> Option<File> {
        let attr = Attr {
            kind: HARDWARE,
            size: size_of::<Attr>() as u32,
            config: INSTRUCTIONS,
            sample_period: 0,
            sample_type: 0,
            read_format: TOTAL_TIME_ENABLED | TOTAL_TIME_RUNNING,
            flags: EXCLUDE_KERNEL | EXCLUDE_HV,
            wakeup_events: 0,
            bp_type: 0,
            config1: 0,
        };
        // SAFETY: perf_event_open(attr, pid 0 = this thread, cpu -1 = any, group -1 = none, flags) reads `attr`,
        // which outlives the call, and returns a new file descriptor or -1
        let fd = unsafe { syscall(PERF_EVENT_OPEN, &attr as *const Attr, 0i32, -1i32, -1i32, FD_CLOEXEC) };
        // SAFETY: a descriptor the kernel just opened for us, owned by nothing else
        (fd >= 0).then(|| unsafe { File::from_raw_fd(fd as i32) })
    }

    /// The count so far, scaled up by perf's enabled over running times when the counter had to share the hardware;
    /// and the nanoseconds it was enabled but not counting (0 while it never shared).
    pub fn read(f: &File) -> Option<(u64, u64)> {
        let mut b = [0u8; 24];
        (&mut &*f).read_exact(&mut b).ok()?;
        let word = |i: usize| u64::from_ne_bytes(b[8 * i..8 * i + 8].try_into().unwrap());
        let (value, enabled, running) = (word(0), word(1), word(2));
        if running == 0 {
            return (enabled == 0).then_some((value, 0));
        }
        Some(((value as u128 * enabled as u128 / running as u128) as u64, enabled.saturating_sub(running)))
    }
}

#[cfg(not(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]
mod counter {
    pub fn open() -> Option<std::fs::File> {
        None
    }
    pub fn read(_: &std::fs::File) -> Option<(u64, u64)> {
        None
    }
}

thread_local! {
    // each thread's own counter, opened at its first use
    static COUNTER: Option<File> = if wanted() { counter::open() } else { None };
}

/// Whether work is to be counted at all: not on a CI runner (CI set) nor with UNTESSELLATOR_WORK=off.
fn wanted() -> bool {
    std::env::var_os("CI").is_none() && std::env::var("UNTESSELLATOR_WORK").map_or(true, |v| v != "off")
}

/// The user-space instructions the calling thread has run since its counter opened; None without a counter.
pub fn thread_work() -> Option<u64> {
    reading().map(|r| r.0)
}

/// The thread's count and the nanoseconds its counter was enabled but not counting (counter::read).
fn reading() -> Option<(u64, u64)> {
    COUNTER.with(|c| c.as_ref().and_then(counter::read))
}

/// Whether this thread counts its work (and so the checks run).
pub fn counted() -> bool {
    thread_work().is_some()
}

/// What a part cost: its painting thread's instructions (None without a counter) and CPU seconds.
#[derive(Clone, Copy, Debug)]
pub struct Spent {
    pub instructions: Option<u64>,
    pub seconds: f64,
    /// The counter shared the hardware while the part ran: its count is perf's estimate (scaled by its enabled over
    /// running times), not a count.
    pub scaled: bool,
}

impl Spent {
    /// For a part's line: "1.23e9 instr, 0.4 s" (the seconds this run's, for a reader only)
    pub fn show(&self) -> String {
        match self.instructions {
            Some(i) => format!("{:.2e} instr{}, {:.1} s", i as f64, if self.scaled { " (scaled)" } else { "" }, self.seconds),
            None => format!("{:.1} s", self.seconds),
        }
    }
}

/// Runs `f` (the painting runs on the thread it is called on) and returns its result with what it cost.
pub fn on_one_thread<T>(f: impl FnOnce() -> T) -> (T, Spent) {
    let (i0, t0) = (reading(), thread_cpu());
    let r = f();
    let (i1, t1) = (reading(), thread_cpu());
    let (instructions, scaled) = match (i0, i1) {
        (Some(a), Some(b)) => (Some(b.0.saturating_sub(a.0)), b.1 > a.1),
        _ => (None, false),
    };
    (r, Spent { instructions, seconds: t1 - t0, scaled })
}

/// The calling thread's CPU time, in seconds (CLOCK_THREAD_CPUTIME_ID); elsewhere than Linux, the wall clock.
#[cfg(target_os = "linux")]
pub fn thread_cpu() -> f64 {
    cpu_clock(CLOCK_THREAD_CPUTIME_ID).unwrap_or(0.0)
}

#[cfg(target_os = "linux")]
const CLOCK_THREAD_CPUTIME_ID: i32 = 3;

#[cfg(target_os = "linux")]
fn cpu_clock(clock: i32) -> Option<f64> {
    #[repr(C)]
    struct Timespec {
        sec: i64,
        nsec: i64,
    }
    unsafe extern "C" {
        fn clock_gettime(clock: i32, ts: *mut Timespec) -> i32;
    }
    let mut ts = Timespec { sec: 0, nsec: 0 };
    // SAFETY: clock_gettime writes one timespec (two 64-bit fields on 64-bit Linux) into `ts`
    let ok = unsafe { clock_gettime(clock, &mut ts) } == 0;
    ok.then_some(ts.sec as f64 + ts.nsec as f64 * 1e-9)
}

/// The calling thread's CPU clock, readable from another thread (pthread_getcpuclockid).
#[cfg(target_os = "linux")]
fn this_threads_clock() -> Option<i32> {
    unsafe extern "C" {
        fn pthread_self() -> usize;
        fn pthread_getcpuclockid(thread: usize, clock: *mut i32) -> i32;
    }
    let mut clock = 0i32;
    // SAFETY: pthread_self names the calling thread; pthread_getcpuclockid writes one clockid_t (an int)
    (unsafe { pthread_getcpuclockid(pthread_self(), &mut clock) } == 0).then_some(clock)
}

#[cfg(not(target_os = "linux"))]
pub fn thread_cpu() -> f64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

// ---- budgets ---------------------------------------------------------------------------------------------------------

/// A part's budget: instructions where the thread counts them, else CPU seconds.
#[derive(Clone, Copy, Debug)]
pub enum Limit {
    Instructions(u64),
    Seconds(f64),
}

impl Limit {
    pub fn show(&self) -> String {
        match self {
            Limit::Instructions(i) => format!("{:.1e} instructions", *i as f64),
            Limit::Seconds(s) => format!("{s:.0} s of CPU"),
        }
    }
}

/// The budget of a part of `triangles` by its group; None when lifted (UNTESSELLATOR_CPU_BUDGET=off). Asked on the
/// thread the part paints on.
pub fn budget(triangles: usize) -> Option<Limit> {
    if std::env::var("UNTESSELLATOR_CPU_BUDGET").is_ok_and(|v| v == "off") {
        return None;
    }
    let g = super::groups::Group::of(triangles as u64);
    Some(if counted() {
        Limit::Instructions(match g {
            super::groups::Group::Small => BUDGET_SMALL,
            super::groups::Group::Medium => BUDGET_MEDIUM,
            super::groups::Group::Large => BUDGET_LARGE,
        })
    } else {
        Limit::Seconds(match g {
            super::groups::Group::Small => BUDGET_SMALL_SECONDS,
            super::groups::Group::Medium => BUDGET_MEDIUM_SECONDS,
            super::groups::Group::Large => BUDGET_LARGE_SECONDS,
        })
    })
}

/// A budget for work on the calling thread: started where the work starts, and asked (as a watch's `cancelled`)
/// on the same thread, as on_one_thread runs a part. Reading the counter is a system call, so it is read every
/// READ_EVERY asks: the watch asks within every 1000 iterations, the counter a few times a millisecond at most.
pub struct Budget {
    limit: Limit,
    start: f64,
    asks: AtomicU32,
    over: AtomicBool,
}

const READ_EVERY: u32 = 64;

impl Budget {
    pub fn start(limit: Limit) -> Budget {
        let start = match limit {
            Limit::Instructions(_) => thread_work().unwrap_or(0) as f64,
            Limit::Seconds(_) => thread_cpu(),
        };
        Budget { limit, start, asks: AtomicU32::new(0), over: AtomicBool::new(false) }
    }

    /// Whether the work has spent its budget (once true, always).
    pub fn spent(&self) -> bool {
        if self.over.load(Ordering::Relaxed) {
            return true;
        }
        if !self.asks.fetch_add(1, Ordering::Relaxed).is_multiple_of(READ_EVERY) {
            return false;
        }
        let over = match self.limit {
            Limit::Instructions(i) => self.used() > i as f64,
            Limit::Seconds(s) => self.used() > s,
        };
        if over {
            self.over.store(true, Ordering::Relaxed);
        }
        over
    }

    /// What was spent so far: instructions, or CPU seconds, as the limit is.
    pub fn used(&self) -> f64 {
        match self.limit {
            Limit::Instructions(_) => thread_work().unwrap_or(0) as f64 - self.start,
            Limit::Seconds(_) => thread_cpu() - self.start,
        }
    }

    /// "over its work budget: ..." (common::shared::over_a_limit knows the words)
    pub fn why(&self, triangles: usize) -> String {
        match self.limit {
            Limit::Instructions(i) => format!(
                "over its work budget: {:.2e} instructions, past the {:.1e} a part of {triangles} triangles has \
                 (tests/common/work.rs)",
                self.used(),
                i as f64
            ),
            Limit::Seconds(s) => format!(
                "over its work budget: {:.1} s of CPU, past the {s:.0} s a part of {triangles} triangles has with no \
                 instruction counter (tests/common/work.rs)",
                self.used()
            ),
        }
    }
}

// ---- the watchdog -------------------------------------------------------------------------------------------------

/// Stops the run when the part painting on the thread that started it hangs: no work for STALL seconds, or work past
/// its ceiling (`budgeted` or `unbudgeted`). Started and dropped on that thread, around the painting.
pub struct Watchdog {
    done: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// Without a counter or a thread clock (not Linux): the wall clock alone, this long.
pub const UNKNOWN: f64 = 1800.0;

/// `limit` times `x`.
fn times(limit: Limit, x: f64) -> Limit {
    match limit {
        Limit::Instructions(i) => Limit::Instructions((i as f64 * x) as u64),
        Limit::Seconds(s) => Limit::Seconds(s * x),
    }
}

/// The ceiling of a painting its budget stops: HANG x its budget.
pub fn budgeted(triangles: u64) -> Option<Limit> {
    Some(times(budget(triangles as usize)?, HANG))
}

/// The ceiling of a painting no budget stops (the regions'): HANG x its reference's work, or x the large parts' budget
/// if that is more; with no reference (a first run), UNSIZED x the large parts' budget.
pub fn unbudgeted(reference: Option<u64>) -> Option<Limit> {
    let large = budget(usize::MAX)?;
    Some(match (large, reference) {
        (Limit::Instructions(i), Some(r)) => times(Limit::Instructions(i.max(r)), HANG),
        (Limit::Seconds(_), Some(_)) => times(large, HANG),
        (_, None) => times(large, UNSIZED),
    })
}

impl Watchdog {
    pub fn start(name: &str, ceiling: Option<Limit>) -> Watchdog {
        let done = Arc::new(AtomicBool::new(false));
        let flag = done.clone();
        let name = name.to_string();
        let limit = ceiling;
        // the painting thread's progress, readable from the watchdog's: its counter (a copy of the descriptor), or
        // its CPU clock
        let counter = COUNTER.with(|c| c.as_ref().and_then(|f| f.try_clone().ok()));
        #[cfg(target_os = "linux")]
        let clock = this_threads_clock();
        #[cfg(not(target_os = "linux"))]
        let clock: Option<i32> = None;
        let thread = std::thread::spawn(move || {
            let progress = || -> Option<f64> {
                if let Some(c) = &counter {
                    return counter::read(c).map(|v| v.0 as f64);
                }
                #[cfg(target_os = "linux")]
                if let Some(k) = clock {
                    return cpu_clock(k);
                }
                None
            };
            let started = Instant::now();
            let first = progress();
            let (mut last, mut since) = (first, Instant::now());
            while !flag.load(Ordering::Relaxed) {
                std::thread::park_timeout(Duration::from_millis(500));
                if flag.load(Ordering::Relaxed) {
                    break;
                }
                let now = progress();
                let stop = |why: String| {
                    eprintln!("\nTIMEOUT: {name} {why}: stopping the run (tests/common/work.rs)");
                    std::process::exit(124);
                };
                match (first, now) {
                    (Some(f), Some(n)) => {
                        let ceiling = match (limit, &counter) {
                            (Some(Limit::Instructions(i)), Some(_)) => Some(i as f64),
                            (Some(Limit::Seconds(s)), None) => Some(s),
                            _ => None,
                        };
                        if let Some(h) = ceiling.filter(|h| n - f > *h) {
                            stop(format!("still painting past its ceiling ({:.2e} of {h:.2e}): a loop that never asks its watch", n - f));
                        }
                        if last.is_some_and(|l| n > l) {
                            (last, since) = (Some(n), Instant::now());
                        } else if since.elapsed().as_secs_f64() > STALL {
                            stop(format!("has done no work for {STALL:.0} s (asleep or deadlocked)"));
                        }
                    }
                    _ if started.elapsed().as_secs_f64() > UNKNOWN => stop(format!("still painting after {UNKNOWN:.0} s")),
                    _ => {}
                }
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

// ---- the records ----------------------------------------------------------------------------------------------------

/// The ancestors' records to compare with: (folder, the commit it is from), nearest first (UNTESSELLATOR_WORK_BEFORE).
fn before() -> Vec<(PathBuf, String)> {
    let Ok(v) = std::env::var("UNTESSELLATOR_WORK_BEFORE") else { return Vec::new() };
    v.split(';').filter(|x| !x.is_empty()).filter_map(|x| x.split_once('|')).map(|(d, f)| (PathBuf::from(d), f.to_string())).collect()
}

/// A part's entry in a record: its instructions, and whether they were accepted (UPDATE_WORK: a slowdown the user
/// approved).
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub instructions: u64,
    pub accepted: bool,
}

/// Each part's entry in a record (part, instructions, then 1 when accepted; tab-separated); empty when there is none.
pub fn read_record(path: &Path) -> BTreeMap<String, Entry> {
    let Ok(text) = std::fs::read_to_string(path) else { return BTreeMap::new() };
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.starts_with("part\t"))
        .filter_map(|l| {
            let mut f = l.split('\t');
            let name = f.next()?;
            let instructions = f.next()?.trim().parse().ok()?;
            Some((name.to_string(), Entry { instructions, accepted: f.next().is_some_and(|a| a.trim() == "1") }))
        })
        .collect()
}

/// A set's reference, the "before": each part's count from the record of the nearest first-parent ancestor that has
/// it. This content's own record (UNTESSELLATOR_WORK_RECORD) counts for a part only when it was accepted
/// (UPDATE_WORK), or when no ancestor has the part: a rerun is compared with what came before, not with itself.
pub struct Reference {
    /// Each part's count, and the index into `from` of where it came from.
    pub parts: BTreeMap<String, (u64, usize)>,
    pub from: Vec<String>,
    pub given: bool,
}

impl Reference {
    pub fn load(set: &str) -> Reference {
        let records = before();
        let file = format!("{set}.tsv");
        let own = record_dir().map(|d| read_record(&d.join(&file))).unwrap_or_default();
        let this = std::env::var("UNTESSELLATOR_WORK_FROM").unwrap_or_else(|_| "this content".into());
        let mut from: Vec<String> = records.iter().map(|r| r.1.clone()).collect();
        let (accepted, itself) = (from.len(), from.len() + 1);
        from.push(format!("{this}, accepted"));
        from.push(format!("{this} itself, which no ancestor has"));
        let mut parts = BTreeMap::new();
        for (n, e) in own.iter().filter(|(_, e)| e.accepted) {
            parts.insert(n.clone(), (e.instructions, accepted));
        }
        for (k, (dir, _)) in records.iter().enumerate() {
            for (n, e) in read_record(&dir.join(&file)) {
                parts.entry(n).or_insert((e.instructions, k));
            }
        }
        for (n, e) in own {
            parts.entry(n).or_insert((e.instructions, itself));
        }
        let given = std::env::var_os("UNTESSELLATOR_WORK_BEFORE").is_some() || record_dir().is_some();
        Reference { parts, from, given }
    }

    pub fn get(&self, name: &str) -> Option<u64> {
        self.parts.get(name).map(|p| p.0)
    }

    /// The order to run parts in: fewest instructions in the reference first; parts without one by size, after.
    pub fn fewest_first(&self, parts: &mut [(u64, String)]) {
        parts.sort_by(|a, b| {
            match (self.get(&a.1), self.get(&b.1)) {
                (Some(x), Some(y)) => x.cmp(&y),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => a.0.cmp(&b.0),
            }
            .then(a.1.cmp(&b.1))
        });
    }
}

/// Whether work over a limit is accepted and recorded, marked accepted: UPDATE_WORK set (ci/check.sh --update-work),
/// for a slowdown the user approved. UPDATE_BASELINE (--update) writes baselines, never work over a limit.
pub fn accepting() -> bool {
    std::env::var_os("UPDATE_WORK").is_some()
}

/// What an update of the test parts or the extended set says of its work: it paints without the recorded tolerances
/// (hints::paint plays the tolerance game), so its work is not a run's; it is neither compared nor recorded, and the
/// run after the update checks it.
pub const NOT_IN_AN_UPDATE: &str = "not checked nor recorded: an update paints without the recorded tolerances (the \
     tolerance game, hints::paint), so its work is not a run's; the next run checks it";

/// The message of an update refused for its work (`slow`: compare's failures).
pub fn refused(slow: &[String]) -> String {
    format!(
        "work over its limits, nothing written:\n  {}\n--update writes baselines, not work: for a slowdown the user \
         approved, add --update-work (UPDATE_WORK=1)",
        slow.join("\n  ")
    )
}

/// The work problems (failures) and notes of a run of `set` against its reference. `whole`: the run took every part
/// of the set its groups take (not GALLERY_ONLY), so its total is compared too.
pub fn compare(set: &str, reference: &Reference, run: &BTreeMap<String, Spent>, whole: bool) -> (Vec<String>, Vec<String>) {
    let (mut worse, mut notes) = (Vec::new(), Vec::new());
    let counts: BTreeMap<&String, u64> = run.iter().filter_map(|(n, s)| s.instructions.map(|i| (n, i))).collect();
    if counts.is_empty() {
        notes.push(format!(
            "{set}: work not checked: no instruction counter here (a CI runner, another OS, no permission, or \
             UNTESSELLATOR_WORK=off); the budgets are CPU seconds"
        ));
        return (worse, notes);
    }
    let scaled = run.values().filter(|s| s.scaled).count();
    if scaled > 0 {
        notes.push(format!(
            "{set}: {scaled} part(s) counted while the counter shared the hardware with others (perf scaled their \
             counts by its enabled over running times)"
        ));
    }
    if !reference.given {
        notes.push(format!("{set}: work not checked: no reference given (ci/check.sh gives it, from the work cache)"));
        return (worse, notes);
    }
    if !counts.keys().any(|n| reference.parts.contains_key(n.as_str())) {
        notes.push(format!("{set}: no reference recorded for this content or its ancestors: this run records itself, compares nothing"));
        return (worse, notes);
    }
    let (mut base_total, mut total, mut moved, mut without) = (0u128, 0u128, Vec::new(), 0);
    for (name, &w) in &counts {
        let Some(b) = reference.get(name) else {
            without += 1;
            continue;
        };
        base_total += b as u128;
        total += w as u128;
        let r = w as f64 / b.max(1) as f64;
        moved.push((r, name.to_string()));
        if r > PART_LIMIT {
            worse.push(format!("{name}: work {r:.2} x its reference ({:.2e} -> {:.2e} instructions; above {PART_LIMIT})", b as f64, w as f64));
        } else if r > PART_NOTE {
            notes.push(format!("{name}: work {r:.2} x its reference ({:.2e} -> {:.2e} instructions)", b as f64, w as f64));
        }
    }
    let used: Vec<usize> = {
        let mut k: Vec<usize> = counts.keys().filter_map(|n| reference.parts.get(n.as_str()).map(|p| p.1)).collect();
        k.sort_unstable();
        k.dedup();
        k
    };
    let from = used.iter().map(|&k| reference.from[k].clone()).collect::<Vec<_>>().join("; ");
    moved.sort_by(|a, b| (b.0 - 1.0).abs().total_cmp(&(a.0 - 1.0).abs()));
    let most = moved.iter().take(5).map(|(r, n)| format!("{n} {:+.2}%", 100.0 * (r - 1.0))).collect::<Vec<_>>().join(", ");
    let ratio = total as f64 / base_total.max(1) as f64;
    let line = format!(
        "{set}: work {ratio:.4} x its reference ({} parts, the reference from {from}{}); moved most: {most}",
        moved.len(),
        if without > 0 { format!("; {without} parts without one") } else { String::new() }
    );
    if whole && ratio > SET_LIMIT {
        worse.push(format!("{line} (above {SET_LIMIT})"));
    } else {
        notes.push(line);
    }
    // a slowdown the user approved: shown, recorded as accepted, failing nothing
    if accepting() && !worse.is_empty() {
        notes.extend(worse.drain(..).map(|w| format!("accepted (UPDATE_WORK): {w}")));
    }
    (worse, notes)
}

/// The folder this run records into (UNTESSELLATOR_WORK_RECORD).
fn record_dir() -> Option<PathBuf> {
    std::env::var_os("UNTESSELLATOR_WORK_RECORD").map(PathBuf::from)
}

/// Records the run's counts of `set` under its own key, keeping the parts it did not run (`keep`: whether a part
/// still in the set but not in this run is kept). `accepted` (UPDATE_WORK) marks the parts recorded; a part marked
/// before keeps its mark. Merged under a lock, written whole and renamed into place, so gates recording at once
/// never lose or tear one another's parts. Nothing without a counter or a folder.
pub fn record(set: &str, run: &BTreeMap<String, Spent>, keep: impl Fn(&str) -> bool, accepted: bool) -> Option<PathBuf> {
    let dir = record_dir()?;
    let counts: BTreeMap<String, u64> = run.iter().filter_map(|(n, s)| s.instructions.map(|i| (n.clone(), i))).collect();
    if counts.is_empty() {
        return None;
    }
    std::fs::create_dir_all(&dir).ok()?;
    let lock = File::create(dir.join(format!("{set}.lock"))).ok()?;
    lock.lock().ok()?;
    let path = dir.join(format!("{set}.tsv"));
    let old = read_record(&path);
    let mut all: BTreeMap<String, Entry> = old.iter().filter(|(n, _)| !counts.contains_key(*n) && keep(n)).map(|(n, e)| (n.clone(), *e)).collect();
    for (n, i) in counts {
        let mark = accepted || old.get(&n).is_some_and(|e| e.accepted);
        all.insert(n, Entry { instructions: i, accepted: mark });
    }
    let mut text = String::from("part\tinstructions\taccepted\n");
    for (n, e) in &all {
        text.push_str(&format!("{n}\t{}\t{}\n", e.instructions, u8::from(e.accepted)));
    }
    let tmp = dir.join(format!("{set}.tsv.{}", std::process::id()));
    let mut f = File::create(&tmp).ok()?;
    f.write_all(text.as_bytes()).ok()?;
    f.sync_all().ok()?;
    std::fs::rename(&tmp, &path).ok()?;
    if let Ok(from) = std::env::var("UNTESSELLATOR_WORK_FROM") {
        let _ = std::fs::write(dir.join("from"), from + "\n");
    }
    drop(lock);
    Some(path)
}

/// Reads a whole file, for tests of this module.
fn slurp(p: &Path) -> String {
    let mut s = String::new();
    let _ = File::open(p).and_then(|mut f| f.read_to_string(&mut s));
    s
}

/// The counts of a run of `set`, of its parts that painted, to target/<set>-work.tsv, for ci/regress.sh to compare with
/// another commit's: a line each, "scaled" after one perf estimated. None counted (no counter here): no line.
pub fn write_counts(set: &str, run: &BTreeMap<String, Spent>, painted: impl Fn(&str) -> bool) {
    let mut s = String::from("part\tinstructions\n");
    for (n, w) in run.iter().filter(|(n, _)| painted(n)) {
        if let Some(i) = w.instructions {
            s += &format!("{n}\t{i}{}\n", if w.scaled { "\tscaled" } else { "" });
        }
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("target/{set}-work.tsv"));
    std::fs::write(&path, s).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
}

/// The counts `write_counts` wrote.
pub fn read_counts(text: &str) -> BTreeMap<String, Spent> {
    text.lines()
        .skip(1)
        .filter_map(|l| {
            let mut f = l.split('\t');
            let (name, n) = (f.next()?, f.next()?.parse().ok()?);
            Some((name.to_string(), Spent { instructions: Some(n), seconds: 0.0, scaled: f.next() == Some("scaled") }))
        })
        .collect()
}
