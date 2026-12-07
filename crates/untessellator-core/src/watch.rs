//! Watching a long reconstruction: the caller's way to stop it and to see how far it has got (std only).
//!
//! A [`Watch`] holds two callbacks the caller owns: `cancelled`, asked often, and `progress`, told each stage's count
//! of done out of total, and the work's notes (what each pass of a stage did: [`Progress::Note`]), for a log. Both may be called from the threads of the pool the work runs in, so both are `Sync`. Once `cancelled`
//! has said yes the work stops at its next ask and returns [`Error::Cancelled`], whatever `cancelled` says after.
//! Progress never goes backwards (the notes aside): stages come in order (painting, fitting, joining, building) and within one the
//! count only rises; a report behind the furthest one is dropped, so reports from several threads arrive in order.
//! The work reads no clock: how often to ask, and when to give up, are the caller's.
//!
//! How often it asks: a loop whose length grows with the input (facets, vertices, edges, groups, votes, points of an
//! outline) runs in spans of at most [`ASK_EVERY`] iterations ([`Watch::spans`], or [`Watch::ticks`] for the
//! iterations it is about to run), and each thread counts the iterations it runs, nested loops' together: it asks
//! `cancelled` whenever its count passes ASK_EVERY. Once stopped, every span and tick says so at once: the loops end,
//! a fit returns none (and is not kept), and the stage's [`Watch::check`] returns the error. A loop whose length is a
//! constant under ASK_EVERY (a facet's corners, a surface's parameters, the kinds) needs no span.
//!
//! It keeps a ledger of the memory the work holds: its large structures (the mesh, the sketch, the votes, the
//! competition's tables, the painting), each as the bytes its lengths take, set by the stage holding it
//! ([`Watch::hold`]), and the arrays a loop fills while it runs ([`Watch::charge`]: set as the loop grows them, at its
//! spans, and let go when the loop ends): the sum now, and its peak. Counted from lengths, the ledger is the same on
//! any machine; on a pool of one thread, the same on every run (on more, arrays filled at once on several threads
//! may add up differently). With a quota ([`Watch::with_quota`]; [`default_quota`] for a mesh's size) the first
//! holding past it stops the work with [`Error::OverQuota`], as a cancel would (`cancelled` says yes from then on,
//! and `check` returns that error): the caller may try again with a larger quota, or a smaller mesh.

use std::cell::Cell;
use std::ops::Range;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// The most iterations a thread runs between two asks of `cancelled` (see the module).
pub const ASK_EVERY: usize = 1000;

thread_local! {
    /// The iterations this thread has run since it last asked.
    static SINCE_ASKED: Cell<usize> = const { Cell::new(0) };
}

/// What the work is doing, in the order it does it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stage {
    /// Facets seeding votes (vote.rs), of the mesh's facets.
    Painting,
    /// The votes' competition and the passes after it, of all those passes.
    Fitting,
    /// The votes made groups and their outlines smoothed, of those steps.
    Joining,
    /// The steps building the solid's faces, edges and vertices, of all the steps.
    Building,
}

/// What holds memory: each a line of the ledger (see the module).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Holder {
    /// The mesh: its facets' corners, normals, areas and neighbours.
    Mesh,
    /// The first pass's planes, axes, profiles and fillets (sketch.rs).
    Sketch,
    /// The votes' facets.
    Votes,
    /// The competition's and the passes' tables over the facets.
    Competition,
    /// The groups painted.
    Painting,
    /// The mesh's vertices and edges, while the outlines are smoothed (smooth.rs).
    Outlines,
}

impl Holder {
    const ALL: [Holder; 6] = [Holder::Mesh, Holder::Sketch, Holder::Votes, Holder::Competition, Holder::Painting, Holder::Outlines];

    pub fn name(self) -> &'static str {
        match self {
            Holder::Mesh => "the mesh",
            Holder::Sketch => "the sketch",
            Holder::Votes => "the votes",
            Holder::Competition => "the competition",
            Holder::Painting => "the painting",
            Holder::Outlines => "the outlines",
        }
    }
}

/// Why watched work returned no result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The watch's `cancelled` said yes.
    Cancelled,
    /// The input cannot be reconstructed: what is wrong with it.
    Refused(String),
    /// The memory held passed the watch's quota (bytes), when `what` came to hold what it did: the mesh is too large
    /// for the quota.
    OverQuota { what: &'static str, used: usize, quota: usize },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Cancelled => f.write_str("cancelled"),
            Error::Refused(why) => f.write_str(why),
            Error::OverQuota { what, used, quota } => {
                write!(f, "over the memory quota: {:.1} MB held, past {:.1} MB, as {what} grew", *used as f64 / 1e6, *quota as f64 / 1e6)
            }
        }
    }
}

/// The memory quota for a mesh of `triangles` (bytes): QUOTA_BASE and QUOTA_PER_TRIANGLE each.
pub fn default_quota(triangles: usize) -> usize {
    QUOTA_BASE.saturating_add(QUOTA_PER_TRIANGLE.saturating_mul(triangles))
}

/// See [`default_quota`]: what any mesh may hold, and what each triangle may add.
const QUOTA_BASE: usize = 64 << 20;
const QUOTA_PER_TRIANGLE: usize = 16 << 10;

/// The memory each holder holds now, the sum of those and the charges, and the peak of that sum (bytes).
#[derive(Default)]
struct Ledger {
    held: [AtomicUsize; Holder::ALL.len()],
    used: AtomicUsize,
    peak: AtomicUsize,
}

/// An array a loop fills, in the ledger while it lives ([`Watch::charge`]): set its bytes as it grows; dropped, it
/// lets them go.
pub struct Charge<'w, 'a> {
    watch: &'w Watch<'a>,
    what: &'static str,
    bytes: usize,
}

impl Charge<'_, '_> {
    /// The array now holds `bytes`: true when that passes the quota (the work is to stop, as at a cancel).
    pub fn set(&mut self, bytes: usize) -> bool {
        let old = std::mem::replace(&mut self.bytes, bytes);
        self.watch.account(old, bytes, self.what)
    }

    /// At iteration `i` of the loop filling the array: every ASK_EVERY iterations (the first included), set to what
    /// it now holds, `bytes()`; true when that passes the quota. The loop's own span ends it then.
    pub fn at(&mut self, i: usize, bytes: impl FnOnce() -> usize) -> bool {
        i.is_multiple_of(ASK_EVERY) && self.set(bytes())
    }
}

/// The bytes a vector's room takes.
pub fn vec_bytes<T>(v: &Vec<T>) -> usize {
    v.capacity().saturating_mul(size_of::<T>())
}

/// The bytes a hash map's room takes: its entries and a control byte each (the lists an entry owns are not counted).
pub fn map_bytes<K, V, S>(m: &std::collections::HashMap<K, V, S>) -> usize {
    m.capacity().saturating_mul(size_of::<(K, V)>() + 1)
}

impl Drop for Charge<'_, '_> {
    fn drop(&mut self) {
        self.watch.account(self.bytes, 0, self.what);
    }
}

/// An iterator whose items are counted to the thread's iterations, ASK_EVERY at most at a time ([`Watch::watched`]):
/// it ends once the work is to stop.
pub struct Watched<'w, 'a, I> {
    watch: &'w Watch<'a>,
    inner: I,
    /// Items left of the iterations counted.
    left: usize,
}

impl<I: Iterator> Iterator for Watched<'_, '_, I> {
    type Item = I::Item;
    #[inline]
    fn next(&mut self) -> Option<I::Item> {
        if self.left == 0 {
            let n = self.inner.size_hint().0.clamp(1, ASK_EVERY);
            if self.watch.ticks(n) {
                return None;
            }
            self.left = n;
        }
        self.left -= 1;
        self.inner.next()
    }
    /// A span at a time: each counted once, then folded by the inner iterator's own loop (no check per item), in
    /// order. Sums, maxima and for_each come here.
    #[inline]
    fn fold<B, F: FnMut(B, I::Item) -> B>(mut self, init: B, mut f: F) -> B {
        let mut acc = init;
        // the items counted already
        while self.left > 0 {
            self.left -= 1;
            match self.inner.next() {
                Some(x) => acc = f(acc, x),
                None => return acc,
            }
        }
        loop {
            let n = self.inner.size_hint().0.clamp(1, ASK_EVERY);
            if self.watch.ticks(n) {
                return acc;
            }
            let mut taken = 0;
            acc = self.inner.by_ref().take(n).fold(acc, |a, x| {
                taken += 1;
                f(a, x)
            });
            if taken < n {
                return acc;
            }
        }
    }

    /// The inner iterator's: a collect makes its room at once. Once stopped it yields fewer than that (allowed of
    /// an iterator, and only the room of a stopped run's arrays, which nothing uses).
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

/// Spans of at most ASK_EVERY of a range, each counted to the thread's iterations first ([`Watch::spans`]): none
/// once the work is to stop.
pub struct Spans<'w, 'a> {
    watch: &'w Watch<'a>,
    at: usize,
    end: usize,
}

impl Iterator for Spans<'_, '_> {
    type Item = Range<usize>;
    fn next(&mut self) -> Option<Range<usize>> {
        if self.at >= self.end {
            return None;
        }
        let to = self.end.min(self.at.saturating_add(ASK_EVERY));
        if self.watch.ticks(to - self.at) {
            self.at = self.end;
            return None;
        }
        let span = self.at..to;
        self.at = to;
        Some(span)
    }
}

impl std::error::Error for Error {}

impl From<String> for Error {
    fn from(why: String) -> Self {
        Error::Refused(why)
    }
}

/// What `progress` is told (see the module).
#[derive(Clone, Copy, Debug)]
pub enum Progress<'s> {
    /// `done` of `total` of `stage` are done.
    Done { stage: Stage, done: usize, total: usize },
    /// A note on what the work did (what each pass of a stage changed), for a log.
    Note(&'s str),
}

/// The caller's cancel and progress callbacks (see the module).
pub struct Watch<'a> {
    cancelled: &'a (dyn Fn() -> bool + Sync),
    progress: &'a (dyn Fn(Progress<'_>) + Sync),
    /// `cancelled` has said yes.
    stopped: AtomicBool,
    /// The furthest progress reported.
    furthest: Mutex<Option<(Stage, usize)>>,
    /// The memory held (see the module), and the most it may be (none: no limit).
    ledger: Ledger,
    quota: Option<usize>,
    /// The quota was passed: the error the work stops with.
    over: Mutex<Option<Error>>,
}

/// Never cancelled, told nothing.
fn never() -> bool {
    false
}

/// Told nothing.
fn untold(_: Progress<'_>) {}

impl<'a> Watch<'a> {
    /// A watch asking `cancelled` whether to stop and telling `progress` how far it is and what it did.
    pub fn new(cancelled: &'a (dyn Fn() -> bool + Sync), progress: &'a (dyn Fn(Progress<'_>) + Sync)) -> Self {
        Watch {
            cancelled,
            progress,
            stopped: AtomicBool::new(false),
            furthest: Mutex::new(None),
            ledger: Ledger::default(),
            quota: None,
            over: Mutex::new(None),
        }
    }

    /// Tells `progress` a note on what the work did ([`Progress::Note`]).
    pub fn note(&self, note: impl FnOnce() -> String) {
        (self.progress)(Progress::Note(&note()));
    }

    /// This watch, stopping the work with Error::OverQuota once the memory held passes `bytes`.
    pub fn with_quota(mut self, bytes: usize) -> Self {
        self.quota = Some(bytes);
        self
    }

    /// The quota, if any.
    pub fn quota(&self) -> Option<usize> {
        self.quota
    }

    /// `holder` now holds `bytes` (0: it let go): Err(OverQuota) when the sum passes the quota.
    pub fn hold(&self, holder: Holder, bytes: usize) -> Result<(), Error> {
        let Some(slot) = Holder::ALL.iter().position(|&h| h == holder).and_then(|at| self.ledger.held.get(at)) else { return Ok(()) };
        let old = slot.swap(bytes, Ordering::Relaxed);
        if self.account(old, bytes, holder.name()) { self.check() } else { Ok(()) }
    }

    /// An array of `what` a loop fills, holding nothing yet (see [`Charge`]).
    pub fn charge(&self, what: &'static str) -> Charge<'_, 'a> {
        Charge { watch: self, what, bytes: 0 }
    }

    /// Something holding `old` bytes now holds `new`: true when the sum passes the quota (then stopped).
    fn account(&self, old: usize, new: usize, what: &'static str) -> bool {
        let ledger = &self.ledger;
        let used = if new >= old {
            ledger.used.fetch_add(new - old, Ordering::Relaxed).saturating_add(new - old)
        } else {
            ledger.used.fetch_sub(old - new, Ordering::Relaxed).saturating_sub(old - new)
        };
        ledger.peak.fetch_max(used, Ordering::Relaxed);
        match self.quota {
            Some(quota) if used > quota => {
                self.over.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert(Error::OverQuota { what, used, quota });
                self.stopped.store(true, Ordering::Relaxed);
                true
            }
            _ => false,
        }
    }

    /// The most memory held at once so far (bytes).
    pub fn peak(&self) -> usize {
        self.ledger.peak.load(Ordering::Relaxed)
    }

    /// The thread is about to run `n` more iterations: true when the work is to stop (see the module). Asks
    /// `cancelled` when the thread's count since it last asked passes ASK_EVERY.
    pub fn ticks(&self, n: usize) -> bool {
        if self.stopped.load(Ordering::Relaxed) {
            return true;
        }
        let ask = SINCE_ASKED.with(|c| {
            let since = c.get().saturating_add(n);
            let ask = since > ASK_EVERY;
            c.set(if ask { n } else { since });
            ask
        });
        ask && self.cancelled()
    }

    /// `iter`, its items counted to the thread's iterations (see the module): it ends once the work is to stop.
    pub fn watched<I: IntoIterator>(&self, iter: I) -> Watched<'_, 'a, I::IntoIter> {
        Watched { watch: self, inner: iter.into_iter(), left: 0 }
    }

    /// 0..n, counted to the thread's iterations: it ends once the work is to stop.
    pub fn indices(&self, n: usize) -> Watched<'_, 'a, Range<usize>> {
        self.watched(0..n)
    }

    /// `f` of each of `items`, collected a span at a time (each span a plain map: the vector made at once and filled
    /// without a check per item). Once stopped, those of the spans before.
    pub fn map<T, U>(&self, items: &[T], mut f: impl FnMut(&T) -> U) -> Vec<U> {
        let mut out = Vec::with_capacity(items.len());
        for span in self.spans(items.len()) {
            let Some(part) = items.get(span) else { break };
            out.extend(part.iter().map(&mut f));
        }
        out
    }

    /// `f` of each of 0..n, collected a span at a time (as [`Watch::map`]).
    pub fn map_indices<U>(&self, n: usize, mut f: impl FnMut(usize) -> U) -> Vec<U> {
        let mut out = Vec::with_capacity(n);
        for span in self.spans(n) {
            out.extend(span.map(&mut f));
        }
        out
    }

    /// 0..n in spans of at most ASK_EVERY, for a loop over them (see the module): none once the work is to stop.
    pub fn spans(&self, n: usize) -> Spans<'_, 'a> {
        Spans { watch: self, at: 0, end: n }
    }

    /// Whether the work is to stop (cancelled or over the quota), without asking `cancelled`.
    pub fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    /// A watch that never cancels and is told nothing: the work as if unwatched.
    pub fn none() -> Watch<'static> {
        Watch::new(&never, &untold)
    }

    /// Whether to stop: `cancelled` has said yes, now or before.
    pub fn cancelled(&self) -> bool {
        if self.stopped.load(Ordering::Relaxed) {
            return true;
        }
        let stop = (self.cancelled)();
        if stop {
            self.stopped.store(true, Ordering::Relaxed);
        }
        stop
    }

    /// Err when to stop: OverQuota once the quota was passed, else Cancelled.
    pub fn check(&self) -> Result<(), Error> {
        if !self.cancelled() {
            return Ok(());
        }
        Err(self.over.lock().unwrap_or_else(PoisonError::into_inner).clone().unwrap_or(Error::Cancelled))
    }

    /// Tells `progress` that `done` of `total` of `stage` are done, unless a report as far or further was made.
    pub fn progress(&self, stage: Stage, done: usize, total: usize) {
        let mut furthest = self.furthest.lock().unwrap_or_else(PoisonError::into_inner);
        if furthest.is_some_and(|f| f >= (stage, done)) {
            return;
        }
        *furthest = Some((stage, done));
        (self.progress)(Progress::Done { stage, done, total });
    }
}
