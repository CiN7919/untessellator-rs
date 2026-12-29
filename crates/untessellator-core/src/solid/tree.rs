//! Boxes in a tree, to find those near another ([`Tree`]).

use super::super::geom::V3;
use super::super::watch::{Charge, Watch};

/// A leaf of the edges' tree holds at most this many.
const LEAF: usize = 8;

/// Boxes in a tree, halved along their longest side down to `LEAF`: `query` gives those that may meet a box, in time
/// that grows with how many do.
pub(super) struct Tree<'a> {
    lo: Vec<V3>,
    hi: Vec<V3>,
    /// Each node's children (none: a leaf), and its stretch of `order`.
    kids: Vec<Option<(usize, usize)>>,
    span: Vec<(usize, usize)>,
    order: Vec<usize>,
    watch: &'a Watch<'a>,
    _held: Charge<'a, 'a>,
}

impl<'a> Tree<'a> {
    /// None once the watch says to stop.
    pub(super) fn new(boxes: &[(V3, V3)], watch: &'a Watch<'a>) -> Option<Tree<'a>> {
        // halved down to LEAF, a leaf holds half that at least, and there are fewer nodes above the leaves than leaves
        let nodes = (boxes.len() / (LEAF / 2)).saturating_mul(2) + 1;
        let node = size_of::<(V3, V3)>() + size_of::<Option<(usize, usize)>>() + size_of::<(usize, usize)>();
        let mut held = watch.charge("a tree of boxes");
        if held.set(nodes.saturating_mul(node).saturating_add(boxes.len().saturating_mul(size_of::<usize>()))) {
            return None;
        }
        let order = watch.map_indices(boxes.len(), |i| i);
        let mut t = Tree { lo: Vec::new(), hi: Vec::new(), kids: Vec::new(), span: Vec::new(), order, watch, _held: held };
        if !boxes.is_empty() && !watch.stopped() {
            t.split(boxes, 0, boxes.len());
        }
        (!watch.stopped()).then_some(t)
    }

    fn split(&mut self, boxes: &[(V3, V3)], start: usize, end: usize) -> usize {
        let me = self.lo.len();
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for &i in self.watch.watched(&self.order[start..end]) {
            for k in 0..3 {
                lo[k] = lo[k].min(boxes[i].0[k]);
                hi[k] = hi[k].max(boxes[i].1[k]);
            }
        }
        self.lo.push(lo);
        self.hi.push(hi);
        self.kids.push(None);
        self.span.push((start, end));
        if end - start > LEAF && !self.watch.stopped() {
            let axis = (0..3).max_by(|&a, &b| (hi[a] - lo[a]).total_cmp(&(hi[b] - lo[b]))).unwrap_or(0);
            let mid = (start + end) / 2;
            let centre = |i: usize| boxes[i].0[axis] + boxes[i].1[axis];
            self.order[start..end].select_nth_unstable_by(mid - start, |&a, &b| centre(a).total_cmp(&centre(b)));
            let left = self.split(boxes, start, mid);
            let right = self.split(boxes, mid, end);
            self.kids[me] = Some((left, right));
        }
        me
    }

    /// The boxes of the leaves that meet the box lo..hi, into `out`.
    pub(super) fn query(&self, lo: V3, hi: V3, out: &mut Vec<usize>) {
        if self.lo.is_empty() {
            return;
        }
        let mut stack = vec![0];
        while let Some(n) = stack.pop() {
            if self.watch.ticks(1) {
                return;
            }
            if (0..3).any(|k| self.lo[n][k] > hi[k] || self.hi[n][k] < lo[k]) {
                continue;
            }
            match self.kids[n] {
                Some((l, r)) => {
                    stack.push(l);
                    stack.push(r);
                }
                None => out.extend_from_slice(&self.order[self.span[n].0..self.span[n].1]),
            }
        }
    }
}
