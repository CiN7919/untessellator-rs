//! Things in a tree of boxes, to find the one nearest a point ([`Nearest`]).

use std::ops::Range;

use super::super::geom::{V3, finite3};
use super::super::watch::{Charge, Error, Watch};
use super::NONE;

/// The things in a leaf of the tree, and the bits of a place along each axis its order is made of.
const LEAF: usize = 4;
const BITS: u32 = 21;

/// A box: its lowest corner and its highest.
pub(super) type Bounds = [V3; 2];

const EMPTY: Bounds = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];

fn hold([lo, hi]: Bounds, [l, h]: Bounds) -> Bounds {
    [[0, 1, 2].map(|k| lo[k].min(l[k])), [0, 1, 2].map(|k| hi[k].max(h[k]))]
}

/// The box round `points`; None where one is not finite.
pub(super) fn round(points: &[V3]) -> Option<Bounds> {
    points.iter().all(|&p| finite3(p)).then(|| points.iter().fold(EMPTY, |b, &p| hold(b, [p, p])))
}

/// The square of the distance from `p` to the box (infinite to an empty one).
fn to_box(p: V3, [lo, hi]: Bounds) -> f64 {
    (0..3).map(|k| (lo[k] - p[k]).max(p[k] - hi[k]).max(0.0).powi(2)).sum()
}

/// Things, by their numbers, in a tree of boxes: in the order of their boxes' middles along a curve that keeps near ones
/// near (each coordinate's bits interleaved), the leaves runs of LEAF of them, each box above holding the two below it.
pub(super) struct Nearest<'a> {
    order: Vec<(u64, usize)>,
    /// The leaves' boxes from `leaves` on, box k's two at 2k and 2k + 1, the root at 1.
    boxes: Vec<Bounds>,
    leaves: usize,
    _held: Charge<'a, 'a>,
}

impl<'a> Nearest<'a> {
    /// The tree of `count` things, `bounds` each one's box (None: it is not in the tree). `what`: its name in the ledger.
    pub(super) fn of(count: usize, bounds: impl Fn(usize) -> Option<Bounds>, what: &'static str, watch: &'a Watch<'a>) -> Result<Nearest<'a>, Error> {
        let whole = watch.indices(count).filter_map(&bounds).fold(EMPTY, hold);
        let size = (0..3).map(|k| whole[1][k] - whole[0][k]).fold(0.0, f64::max).max(f64::MIN_POSITIVE);
        let spread = |x: f64| (0..BITS).fold(0u64, |s, b| s | ((((x * f64::from(1u32 << BITS)) as u64).min((1 << BITS) - 1) >> b & 1) << (3 * b)));
        let mut held = watch.charge(what);
        let leaves = count.div_ceil(LEAF).max(1).next_power_of_two();
        if held.set(count * size_of::<(u64, usize)>() + 2 * leaves * size_of::<Bounds>()) {
            watch.check()?;
        }
        let mut order = Vec::with_capacity(count);
        order.extend(watch.indices(count).filter_map(|t| {
            let [lo, hi] = bounds(t)?;
            let place = (0..3).fold(0, |s, k| s | (spread((0.5 * (lo[k] + hi[k]) - whole[0][k]) / size) << k));
            Some((place, t))
        }));
        watch.check()?;
        order.sort_unstable();
        let mut boxes = vec![EMPTY; 2 * leaves];
        for (i, run) in watch.watched(order.chunks(LEAF).enumerate()) {
            if let Some(b) = boxes.get_mut(leaves + i) {
                *b = run.iter().filter_map(|&(_, t)| bounds(t)).fold(EMPTY, hold);
            }
        }
        for k in watch.indices(leaves.saturating_sub(1)).map(|i| leaves - 1 - i) {
            boxes[k] = hold(boxes[2 * k], boxes[2 * k + 1]);
        }
        watch.check()?;
        Ok(Nearest { order, boxes, leaves, _held: held })
    }

    /// The things in the tree's order.
    pub(super) fn order(&self) -> impl ExactSizeIterator<Item = usize> + '_ {
        self.order.iter().map(|&(_, t)| t)
    }

    /// The places in the tree's order that box `k` holds (some past its end, in the last ones).
    fn run(&self, k: usize) -> Range<usize> {
        let level = k.checked_ilog2().unwrap_or(0);
        let wide = (self.leaves >> level) * LEAF;
        let from = (k - (1 << level)) * wide;
        from..from + wide
    }

    /// The nearest to `p` `of` those asked for, or the first come upon no farther than `enough`, and how far it is, by
    /// `gap` (never less than to its box); infinite and NONE for none. `holds`: whether some of those asked for may be at the
    /// places told: a box without any is passed over, however near.
    pub(super) fn search(
        &self,
        p: V3,
        gap: impl Fn(usize) -> f64,
        of: impl Fn(usize) -> bool,
        holds: impl Fn(Range<usize>) -> bool,
        enough: f64,
        watch: &Watch,
    ) -> (f64, usize) {
        let mut best = (f64::INFINITY, NONE);
        let far = |k: usize| self.boxes.get(k).map_or(f64::INFINITY, |&b| to_box(p, b));
        // the boxes still to look in, each with the square of its distance: two a level at most
        let mut todo = vec![(far(1), 1)];
        while let Some((d, k)) = todo.pop() {
            if watch.ticks(1) {
                break;
            }
            if !(d < best.0 * best.0) || !holds(self.run(k)) {
                continue;
            }
            if k >= self.leaves {
                let from = (k - self.leaves) * LEAF;
                for &(_, t) in self.order.iter().skip(from).take(LEAF).filter(|&&(_, t)| of(t)) {
                    let d = gap(t);
                    if d < best.0 {
                        best = (d, t);
                    }
                }
                if best.0 <= enough {
                    break;
                }
                continue;
            }
            let (a, b) = ((far(2 * k), 2 * k), (far(2 * k + 1), 2 * k + 1));
            // the nearer one looked in first
            todo.extend(if a.0 <= b.0 { [b, a] } else { [a, b] });
        }
        best
    }
}
