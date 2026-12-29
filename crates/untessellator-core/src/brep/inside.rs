//! Whether points lie inside a closed shell of facets ([`Shells`]): by its winding number round each, summed over its
//! facets, and for a shell asked about often over a tree of them ([`Wound`]).

use super::super::geom::*;
use super::super::watch::{Charge, Watch, vec_bytes};
use super::nearest_on_triangle;

/// A shell asked about this many points gets a tree: making it takes about as long as summing over it so many times.
const ASKED: usize = 32;
/// A shell of fewer facets than this is summed over, however often asked.
const FEW: usize = 256;
/// A leaf of the tree holds at most this many facets.
const LEAF: usize = 8;
/// How near the winding number the tree gives may come to one that decides otherwise before the shell is summed over:
/// far more than the two sums' rounding parts them by.
const DOUBT: f64 = 1e-6;

/// The solid angle of a facet seen from the origin (Van Oosterom and Strackee's formula).
fn solid_angle([a, b, c]: [V3; 3]) -> f64 {
    let (la, lb, lc) = (norm(a), norm(b), norm(c));
    let den = la * lb * lc + dot(a, b) * lc + dot(a, c) * lb + dot(b, c) * la;
    2.0 * dot(a, cross(b, c)).atan2(den)
}

/// The number of times the closed facets `tris` wind round `p` (their solid angles seen from it over 4 pi), and how near
/// p comes to them.
pub(super) fn winding(verts: &[V3], tv: &[[u32; 3]], tris: &[usize], p: V3, watch: &Watch) -> (f64, f64) {
    let (angle, gap) = watch.watched(tris).fold((0.0, f64::INFINITY), |(angle, gap), &t| {
        let abc = tv[t].map(|i| sub(verts[i as usize], p));
        (angle + solid_angle(abc), gap.min(norm(nearest_on_triangle(abc))))
    });
    (angle / (4.0 * std::f64::consts::PI), gap)
}

/// What a winding number tells of a point off the shell: whether it is inside, None where the number is far from whole.
fn told(w: f64) -> Option<bool> {
    ((w - w.round()).abs() <= 0.25).then(|| (w - 1.0).abs() <= 0.25)
}

/// The shells `members` of the facets `tv`, asked whether points are inside them.
pub(super) struct Shells<'a> {
    verts: &'a [V3],
    tv: &'a [[u32; 3]],
    members: &'a [Vec<usize>],
    tol: f64,
    watch: &'a Watch<'a>,
    /// How many points each was asked about, and its tree once made.
    asked: Vec<usize>,
    trees: Vec<Option<Wound<'a>>>,
    _held: Charge<'a, 'a>,
}

impl<'a> Shells<'a> {
    pub(super) fn new(verts: &'a [V3], tv: &'a [[u32; 3]], members: &'a [Vec<usize>], tol: f64, watch: &'a Watch<'a>) -> Self {
        let mut held = watch.charge("the shells asked about");
        let asked = vec![0; members.len()];
        let trees: Vec<Option<Wound>> = watch.watched(members).map(|_| None).collect();
        held.set(vec_bytes(&asked) + vec_bytes(&trees));
        Shells { verts, tv, members, tol, watch, asked, trees, _held: held }
    }

    /// Whether `p` is inside the closed, outward shell `outer`: None on it (within the tolerance), where the number is no
    /// whole one, or once the watch says to stop.
    fn holds(&mut self, outer: usize, p: V3) -> Option<bool> {
        let tris = self.members.get(outer)?;
        let (asked, tree) = (self.asked.get_mut(outer)?, self.trees.get_mut(outer)?);
        *asked += 1;
        if tree.is_none() && *asked > ASKED && tris.len() >= FEW {
            *tree = Wound::new(self.verts, self.tv, tris, self.watch);
        }
        if let Some(tree) = tree {
            if tree.near(p, self.tol) {
                return None;
            }
            let w = tree.winding(p);
            // a quarter off a whole number is where the answer changes
            if self.watch.stopped() || ((w - w.round()).abs() - 0.25).abs() > DOUBT {
                return if self.watch.stopped() { None } else { told(w) };
            }
        }
        let (w, gap) = winding(self.verts, self.tv, tris, p, self.watch);
        if self.watch.stopped() || gap <= self.tol { None } else { told(w) }
    }

    /// At each of the points spread over the shell `inner` (some of its facets' centres), whether it is inside `outer`.
    fn told(&mut self, inner: usize, outer: usize) -> impl Iterator<Item = Option<bool>> + '_ {
        const POINTS: usize = 16;
        let tris = self.members.get(inner).map_or(&[][..], |m| &m[..]);
        tris.iter().step_by((tris.len() / POINTS).max(1)).take(POINTS + 1).map(move |&t| {
            let [a, b, c] = self.tv[t].map(|i| self.verts[i as usize]);
            self.holds(outer, scale(add(add(a, b), c), 1.0 / 3.0))
        })
    }

    /// Whether the closed shell `inner` is inside the closed, outward shell `outer`. Closed shells that do not cross lie
    /// each wholly on one side of the other but where they touch, so one point of `inner` off `outer` tells: farther
    /// than the tolerance from it, `outer`'s winding number there is whole, 1 inside and 0 outside. A point on `outer`
    /// (where the shells touch) winds by any fraction (a half on a face, less or more on an edge or at a corner) and
    /// tells nothing: then the next of some points spread over `inner` (facets' centres) is taken. Not inside when
    /// none tells.
    pub(super) fn within(&mut self, inner: usize, outer: usize) -> bool {
        self.told(inner, outer).find_map(|w| w).unwrap_or(false)
    }

    /// Whether any of the points [`Shells::within`] spreads over `inner` lies inside `outer`, and whether any lies
    /// outside: both where the two shells cross.
    pub(super) fn sides(&mut self, inner: usize, outer: usize) -> (bool, bool) {
        self.told(inner, outer).flatten().fold((false, false), |(i, o), w| (i || w, o || !w))
    }
}

/// Some of a shell's facets: the box round them, their stretch of the tree's order, the two halves they were parted into
/// (none: a leaf), and their rim's stretch of the tree's.
struct Node {
    lo: V3,
    hi: V3,
    span: (usize, usize),
    kids: Option<(usize, usize)>,
    rim: (usize, usize),
}

/// A shell's facets in a tree, halved along the longest side of their centres' box. Facets seen from a point that is off
/// the box round them fill the same solid angle as any others with the same rim that stay in that box: so they count by
/// a fan over their rim, the edges of theirs run once, which are far fewer than they are. Only where the point is in
/// their box, or by it, are the halves asked.
struct Wound<'a> {
    verts: &'a [V3],
    tv: &'a [[u32; 3]],
    order: Vec<usize>,
    nodes: Vec<Node>,
    /// Every node's rim, each edge as its facet runs it.
    rims: Vec<[u32; 2]>,
    watch: &'a Watch<'a>,
    _held: Charge<'a, 'a>,
}

/// The edges run one way more than the other, so many times each: the rim of the facets whose edges they all are.
fn uncancelled(edges: &mut Vec<[u32; 2]>, watch: &Watch) {
    let key = |e: &[u32; 2]| (e[0].min(e[1]), e[0].max(e[1]), e[0] > e[1]);
    edges.sort_unstable_by_key(key);
    let (mut kept, mut i) = (0, 0);
    while i < edges.len() && !watch.ticks(1) {
        let (lo, hi, _) = key(&edges[i]);
        let same = watch.watched(&edges[i..]).take_while(|e| (key(e).0, key(e).1) == (lo, hi));
        let (n, up) = same.fold((0usize, 0usize), |(n, up), e| (n + 1, up + usize::from(e[0] < e[1])));
        let (down, end) = (n - up, i + n);
        let edge = if up > down { [lo, hi] } else { [hi, lo] };
        for _ in watch.indices(up.abs_diff(down)) {
            edges[kept] = edge;
            kept += 1;
        }
        // (nothing after a stop is used)
        i = end.max(i + 1);
    }
    edges.truncate(kept);
}

impl<'a> Wound<'a> {
    /// None once the watch says to stop.
    fn new(verts: &'a [V3], tv: &'a [[u32; 3]], tris: &[usize], watch: &'a Watch<'a>) -> Option<Self> {
        let mut held = watch.charge("a shell's facets in a tree");
        let mut order: Vec<usize> = watch.watched(tris).copied().collect();
        // (three times each centre: only their order counts)
        let centre = |t: usize, k: usize| tv[t].iter().map(|&i| verts[i as usize][k]).sum::<f64>();
        let around = |ps: &mut dyn Iterator<Item = V3>| {
            ps.fold(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]), |(lo, hi): (V3, V3), p| {
                (std::array::from_fn(|k| lo[k].min(p[k])), std::array::from_fn(|k| hi[k].max(p[k])))
            })
        };
        // from the top down: a node's halves come after it
        let mut nodes = vec![Node { lo: [0.0; 3], hi: [0.0; 3], span: (0, order.len()), kids: None, rim: (0, 0) }];
        let mut n = 0;
        while n < nodes.len() {
            let (start, end) = nodes[n].span;
            if watch.ticks(end - start + 1) || held.set(vec_bytes(&order) + vec_bytes(&nodes)) {
                return None;
            }
            let part = order.get_mut(start..end)?;
            if part.len() > LEAF {
                let (lo, hi) = around(&mut watch.watched(&*part).map(|&t| [0, 1, 2].map(|k| centre(t, k))));
                let k = (0..3).max_by(|&p, &q| (hi[p] - lo[p]).total_cmp(&(hi[q] - lo[q]))).unwrap_or(0);
                let half = part.len() / 2;
                part.select_nth_unstable_by(half, |&p, &q| centre(p, k).total_cmp(&centre(q, k)).then(p.cmp(&q)));
                nodes[n].kids = Some((nodes.len(), nodes.len() + 1));
                for span in [(start, start + half), (start + half, end)] {
                    nodes.push(Node { lo: [0.0; 3], hi: [0.0; 3], span, kids: None, rim: (0, 0) });
                }
            }
            n += 1;
        }
        // from the bottom up: each node's box and rim of its halves'
        let mut rims: Vec<[u32; 2]> = Vec::new();
        let mut edges: Vec<[u32; 2]> = Vec::new();
        for n in (0..nodes.len()).rev() {
            edges.clear();
            let (lo, hi) = match nodes[n].kids {
                Some((a, b)) => {
                    let (a, b) = (&nodes[a], &nodes[b]);
                    for rim in [a.rim, b.rim] {
                        edges.extend_from_slice(rims.get(rim.0..rim.1)?);
                    }
                    (std::array::from_fn(|k| a.lo[k].min(b.lo[k])), std::array::from_fn(|k| a.hi[k].max(b.hi[k])))
                }
                None => {
                    let (start, end) = nodes[n].span;
                    let part = order.get(start..end)?;
                    edges.extend(part.iter().flat_map(|&t| [[tv[t][0], tv[t][1]], [tv[t][1], tv[t][2]], [tv[t][2], tv[t][0]]]));
                    around(&mut part.iter().flat_map(|&t| tv[t].map(|i| verts[i as usize])))
                }
            };
            if watch.ticks(edges.len() + 1) {
                return None;
            }
            uncancelled(&mut edges, watch);
            let start = rims.len();
            rims.extend_from_slice(&edges);
            let node = &mut nodes[n];
            (node.lo, node.hi, node.rim) = (lo, hi, (start, rims.len()));
            if held.set(vec_bytes(&order) + vec_bytes(&nodes) + vec_bytes(&rims) + vec_bytes(&edges)) {
                return None;
            }
        }
        (!watch.stopped()).then_some(Wound { verts, tv, order, nodes, rims, watch, _held: held })
    }

    /// Whether a facet comes within `tol` of `p`.
    fn near(&self, p: V3, tol: f64) -> bool {
        let mut left = vec![0];
        while let Some(n) = left.pop() {
            let Node { lo, hi, span, kids, .. } = &self.nodes[n];
            let off: V3 = std::array::from_fn(|k| (lo[k] - p[k]).max(p[k] - hi[k]).max(0.0));
            // (the rounding of the distance to a facet, which is told by the same coordinates)
            let slack = 1e-9 * (tol + norm(p) + norm(sub(*hi, *lo)));
            if norm(off) > tol + slack || self.watch.ticks(1) {
                continue;
            }
            match kids {
                Some((a, b)) => left.extend([*a, *b]),
                None => {
                    let close = |&t: &usize| norm(nearest_on_triangle(self.tv[t].map(|i| sub(self.verts[i as usize], p)))) <= tol;
                    if self.order[span.0..span.1].iter().any(close) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// The shell's winding number round `p`, as [`winding`] sums it but for the rounding.
    fn winding(&self, p: V3) -> f64 {
        let mut angle = 0.0;
        let mut left = vec![0];
        while let Some(n) = left.pop() {
            if self.watch.ticks(1) {
                break;
            }
            let Node { lo, hi, span, kids, rim } = &self.nodes[n];
            // off the box by enough that no facet of the fan, which may lie in a side of it, is seen edge on from the
            // wrong side
            let clear = 1e-6 * (norm(sub(*hi, *lo)) + 1e-3 * norm(p));
            let off = (0..3).any(|k| p[k] < lo[k] - clear || p[k] > hi[k] + clear);
            if off && rim.1 - rim.0 < span.1 - span.0 {
                let edges = &self.rims[rim.0..rim.1];
                let Some(&[first, _]) = edges.first() else { continue };
                let at = |i: u32| sub(self.verts[i as usize], p);
                let fan = self.watch.watched(edges).filter(|[a, b]| *a != first && *b != first);
                angle += fan.map(|&[a, b]| solid_angle([at(first), at(a), at(b)])).sum::<f64>();
            } else if let Some((a, b)) = kids {
                left.extend([*a, *b]);
            } else {
                let facets = self.order[span.0..span.1].iter();
                angle += facets.map(|&t| solid_angle(self.tv[t].map(|i| sub(self.verts[i as usize], p)))).sum::<f64>();
            }
        }
        angle / (4.0 * std::f64::consts::PI)
    }
}

#[cfg(test)]
#[path = "inside_tests.rs"]
mod tests;
