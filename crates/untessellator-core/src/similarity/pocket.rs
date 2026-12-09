//! The facets of a region no plane holds, painted into fills of alike facets ([`paint`]): from the largest facet left,
//! a fill takes the facets beside it (left, in the region), the most alike first (its score against the facet it is
//! reached from), across no wall (a bend of Settings::wall or more), and none less alike than Settings::stop; then the
//! next fill from the largest facet still left, until every one is in a fill. A sliver (a facet narrower than the
//! reach: a seam of no width, where a quad was split unevenly) is stepped over: it is scored by how alike the facets
//! beyond it are to the facet the fill reached it from, and the facets beyond scored against that facet, not it.
//! Last, pass after pass until one takes none, a pocket (fills joined across sides that are no wall, of any size,
//! each facet beside the fill or a wall) that one larger fill and walls close all round joins that fill, however alike
//! its facets are ([`absorb_pockets`]): a single facet the fill surrounds, a few at the fill's end where it meets a
//! crease, or a band between the two.

use super::super::mesh::Mesh;
use super::super::watch::{Error, Watch, vec_bytes};
use super::Settings;
use super::planes::Plane;
use super::similarity::{bend, score};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// A fill: its facets in the order taken (the first its seed) and each one's score (the seed's 1).
#[derive(Clone, Debug, PartialEq)]
pub struct Fill {
    pub facets: Vec<usize>,
    pub scores: Vec<f64>,
}

/// The facets of `facets` (a region of `mesh`) on none of `planes`, painted into fills; degenerate facets and those
/// off the mesh left out. Empty once the watch says to stop.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::Refused past its memory quota.
pub fn paint(mesh: &Mesh, facets: &[usize], planes: &[Plane], settings: &Settings, watch: &Watch) -> Result<Vec<Fill>, Error> {
    // each facet: left (in the region, on no plane, in no fill yet) or not
    let mut left = vec![false; mesh.count];
    let mut held = watch.charge("similarity: the pocket fills");
    for (i, &t) in watch.watched(facets.iter().enumerate()) {
        held.at(i, || vec_bytes(&left));
        if t < mesh.count && !mesh.degenerate[t] {
            left[t] = true;
        }
    }
    for p in watch.watched(planes) {
        for &t in watch.watched(&p.facets) {
            if let Some(x) = left.get_mut(t) {
                *x = false;
            }
        }
    }
    let mut order: Vec<usize> = watch.watched(facets).copied().filter(|&t| left.get(t) == Some(&true)).collect();
    order.sort_unstable_by(|&a, &b| mesh.areas[b].total_cmp(&mesh.areas[a]).then(a.cmp(&b)));
    order.dedup();
    watch.check()?;
    let mut fills: Vec<Fill> = Vec::new();
    // each facet taken stands for itself; a sliver for the facet the fill reached it from (as that one stands)
    let reach = settings.reach(mesh);
    let sliver = |t: usize| is_sliver(mesh, t, reach);
    let mut proxy = vec![usize::MAX; mesh.count];
    held.at(0, || vec_bytes(&left) + vec_bytes(&proxy));
    // the border: (score, first reached first, facet, the facet it is scored against); scores are 0 to 1, so their
    // bits order as they do
    let mut border: BinaryHeap<(u64, Reverse<u64>, usize, usize)> = BinaryHeap::new();
    let mut reached = 0u64;
    for &seed in watch.watched(&order) {
        if !left[seed] {
            continue;
        }
        left[seed] = false;
        proxy[seed] = seed;
        let mut fill = Fill { facets: vec![seed], scores: vec![1.0] };
        border.clear();
        let mut offer = |t: usize, p: usize, border: &mut BinaryHeap<(u64, Reverse<u64>, usize, usize)>, left: &[bool]| {
            for e in &mesh.adjacency[t] {
                let u = e.neighbor;
                if left.get(u) != Some(&true) || bend(mesh, t, u) >= settings.wall {
                    continue;
                }
                // a sliver: as alike as the best facet beyond it (left, no sliver, no wall) is to the facet `p`
                let s = if sliver(u) {
                    let beyond = mesh.adjacency[u].iter().map(|e| e.neighbor);
                    let beyond = beyond.filter(|&v| v != t && left.get(v) == Some(&true) && !sliver(v) && bend(mesh, u, v) < settings.wall);
                    beyond.map(|v| score(mesh, p, v)).fold(0.0, f64::max)
                } else {
                    score(mesh, p, u)
                };
                border.push((s.to_bits(), Reverse(reached), u, p));
                reached += 1;
            }
        };
        offer(seed, seed, &mut border, &left);
        while let Some((bits, _, u, p)) = border.pop() {
            if watch.ticks(1) {
                break;
            }
            let s = f64::from_bits(bits);
            if !left[u] || s < settings.stop {
                continue;
            }
            left[u] = false;
            proxy[u] = if sliver(u) { p } else { u };
            fill.facets.push(u);
            fill.scores.push(s);
            offer(u, proxy[u], &mut border, &left);
        }
        held.at(fills.len(), || vec_bytes(&left) + fills.iter().map(|f| vec_bytes(&f.facets) * 2).sum::<usize>());
        if watch.stopped() {
            return Ok(Vec::new());
        }
        fills.push(fill);
    }
    watch.check()?;
    // pockets taken until a pass takes none (a pocket taken may close another)
    while absorb_pockets(mesh, &mut fills, settings, watch) > 0 {
        watch.check()?;
    }
    watch.check()?;
    Ok(fills.into_iter().filter(|f| !f.facets.is_empty()).collect())
}

/// Whether facet `t` is a sliver: narrower than `reach` (twice its area over its longest side), with some length.
pub fn is_sliver(mesh: &Mesh, t: usize, reach: f64) -> bool {
    let long = super::similarity::sides(mesh, t)[2];
    long > reach && mesh.areas.get(t).is_some_and(|&a| 2.0 * a / long < reach)
}

/// Each pocket moved into the fill that closes it, however large. A pocket: fills joined across sides that are no
/// wall (a bend below Settings::wall), whose every other side is a wall or borders one fill, the closer, larger than
/// each of them (and one side at least does), and a band: each of its facets with a side into the closer or across
/// a wall. Found from each fill, the smallest first: while the fills beside it
/// (across sides that are no wall) are more than one, the smallest of them joins it, as long as it is smaller than
/// the largest; none is a pocket on a tie, beside a facet of no fill (a plane's, or outside the region) or on the
/// mesh's edge (a facet of fewer than three neighbours). Each facet moved is scored by its best likeness to the
/// closer's facets beside it (0 beside none). The fills a pocket leaves are left empty. Returns how many facets moved
/// (0 once the watch says to stop).
pub fn absorb_pockets(mesh: &Mesh, fills: &mut [Fill], settings: &Settings, watch: &Watch) -> usize {
    const NONE: usize = usize::MAX;
    let mut fill_of = vec![NONE; mesh.count];
    let mut held = watch.charge("similarity: the pockets");
    for (i, f) in watch.watched(fills.iter().enumerate()) {
        held.at(i, || vec_bytes(&fill_of) + fills.len() * 2);
        for &t in &f.facets {
            if let Some(x) = fill_of.get_mut(t) {
                *x = i;
            }
        }
    }
    let size = |fills: &[Fill], i: usize| fills.get(i).map_or(0, |f| f.facets.len());
    let mut order: Vec<usize> = watch.indices(fills.len()).filter(|&i| !fills[i].facets.is_empty()).collect();
    order.sort_unstable_by_key(|&i| (fills[i].facets.len(), i));
    // per fill: in the pocket being grown, beside it
    let (mut inside, mut beside) = (vec![false; fills.len()], vec![false; fills.len()]);
    let (mut pocket, mut border): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
    let mut moved = 0;
    for &start in watch.watched(&order) {
        if fills[start].facets.is_empty() {
            continue;
        }
        for &j in &pocket {
            inside[j] = false;
        }
        for &j in &border {
            beside[j] = false;
        }
        pocket.clear();
        border.clear();
        // fill `j` joins the pocket: the fills beside its facets join the border; false on no pocket
        let join = |j: usize, inside: &mut [bool], beside: &mut [bool], pocket: &mut Vec<usize>, border: &mut Vec<usize>| -> bool {
            inside[j] = true;
            pocket.push(j);
            for &t in &fills[j].facets {
                if mesh.adjacency[t].len() < 3 {
                    return false;
                }
                for e in &mesh.adjacency[t] {
                    let u = e.neighbor;
                    if bend(mesh, t, u) >= settings.wall {
                        continue;
                    }
                    let Some(&k) = fill_of.get(u) else { return false };
                    if k == NONE {
                        return false;
                    }
                    if !inside[k] && !beside[k] {
                        beside[k] = true;
                        border.push(k);
                    }
                }
            }
            true
        };
        let mut closed = join(start, &mut inside, &mut beside, &mut pocket, &mut border);
        let mut closer = NONE;
        while closed {
            if watch.ticks(1) {
                return 0;
            }
            border.retain(|&k| !inside[k]);
            let largest_in = pocket.iter().map(|&j| size(fills, j)).max().unwrap_or(0);
            let (Some(&small), Some(&large)) =
                (border.iter().min_by_key(|&&k| (size(fills, k), k)), border.iter().max_by_key(|&&k| (size(fills, k), k)))
            else {
                closed = false;
                break;
            };
            if border.len() == 1 {
                closed = size(fills, large) > largest_in;
                closer = large;
                break;
            }
            if size(fills, small) >= size(fills, large) {
                closed = false;
                break;
            }
            beside[small] = false;
            closed = join(small, &mut inside, &mut beside, &mut pocket, &mut border);
        }
        if !closed || closer == NONE {
            continue;
        }
        // a band: each facet of the pocket beside the closer or a wall (a side into it or across one), so no open
        // surface away from both joins
        let banded =
            |t: usize| mesh.adjacency[t].iter().any(|e| fill_of.get(e.neighbor) == Some(&closer) || bend(mesh, t, e.neighbor) >= settings.wall);
        if !pocket.iter().all(|&j| fills[j].facets.iter().all(|&t| banded(t))) {
            continue;
        }
        for &j in &pocket {
            let facets = std::mem::take(&mut fills[j].facets);
            fills[j].scores.clear();
            for &t in &facets {
                let best = mesh.adjacency[t].iter().filter(|e| fill_of.get(e.neighbor) == Some(&closer)).map(|e| score(mesh, t, e.neighbor));
                let best = best.fold(0.0, f64::max);
                if let Some(f) = fills.get_mut(closer) {
                    f.facets.push(t);
                    f.scores.push(best);
                }
            }
            for &t in &facets {
                fill_of[t] = closer;
            }
            moved += facets.len();
        }
    }
    if watch.stopped() { 0 } else { moved }
}

#[cfg(test)]
mod tests {
    use super::*;

    // a strip of four unit squares along x (eight facets), then a large facet beside its end, in the same plane
    fn strip() -> Mesh {
        let mut p = Vec::new();
        for i in 0..4 {
            let x = i as f64;
            p.extend_from_slice(&[x, 0.0, 0.0, x + 1.0, 0.0, 0.0, x + 1.0, 1.0, 0.0]);
            p.extend_from_slice(&[x, 0.0, 0.0, x + 1.0, 1.0, 0.0, x, 1.0, 0.0]);
        }
        p.extend_from_slice(&[4.0, 0.0, 0.0, 9.0, 0.5, 0.0, 4.0, 1.0, 0.0]);
        Mesh::new(p).unwrap()
    }

    #[test]
    fn alike_facets_fill_together() {
        let m = strip();
        let all: Vec<usize> = (0..m.count).collect();
        let fills = paint(&m, &all, &[], &Settings::default(), &Watch::none()).unwrap();
        // the large facet alone (it seeds first), the strip's eight in one fill
        assert_eq!(fills.len(), 2);
        assert_eq!(fills[0].facets, vec![8]);
        assert_eq!(fills[1].facets.len(), 8);
        assert!(fills[1].scores.iter().all(|&s| s >= 0.7));
    }

    #[test]
    fn a_planes_facets_are_left_out() {
        let m = strip();
        let all: Vec<usize> = (0..m.count).collect();
        let plane = Plane { facets: vec![0, 1, 2, 3], normal: [0.0, 0.0, 1.0], point: [0.0; 3] };
        let fills = paint(&m, &all, &[plane], &Settings::default(), &Watch::none()).unwrap();
        assert_eq!(fills.iter().map(|f| f.facets.len()).sum::<usize>(), 5);
    }
}

#[cfg(test)]
mod examples {
    use super::super::examples::{PATCH_2577, PATCH_2577_FACET};
    use super::*;

    /// The fill holding facet `t`.
    fn fill_of(fills: &[Fill], t: usize) -> Option<usize> {
        fills.iter().position(|f| f.facets.contains(&t))
    }

    /// Facet 2577 of 1.stl and its three neighbours, all in one fill.
    fn with_its_neighbours(settings: &Settings) {
        let m = Mesh::new(PATCH_2577.to_vec()).unwrap();
        let all: Vec<usize> = (0..m.count).collect();
        let fills = paint(&m, &all, &[], settings, &Watch::none()).unwrap();
        let t = PATCH_2577_FACET;
        let home = fill_of(&fills, t);
        assert!(home.is_some());
        assert_eq!(m.adjacency[t].len(), 3);
        for e in &m.adjacency[t] {
            assert_eq!(fill_of(&fills, e.neighbor), home, "facet {t}'s neighbour {} in another fill", e.neighbor);
        }
    }

    #[test]
    fn a_facet_the_fill_surrounds_is_in_it() {
        // taken by likeness: one neighbour scores 0.79, past the stop
        with_its_neighbours(&Settings::default());
    }

    #[test]
    fn a_single_facet_the_fill_surrounds_joins_it() {
        // facet 2577 alone in a fill of its own, its neighbours in another: it joins theirs, scored by its best
        // likeness to them (0.79)
        let m = Mesh::new(PATCH_2577.to_vec()).unwrap();
        let all: Vec<usize> = (0..m.count).collect();
        let mut fills = paint(&m, &all, &[], &Settings::default(), &Watch::none()).unwrap();
        let t = PATCH_2577_FACET;
        let home = fill_of(&fills, t).unwrap();
        let at = fills[home].facets.iter().position(|&u| u == t).unwrap();
        fills[home].facets.remove(at);
        fills[home].scores.remove(at);
        fills.push(Fill { facets: vec![t], scores: vec![1.0] });
        absorb_pockets(&m, &mut fills, &Settings::default(), &Watch::none());
        assert_eq!(fill_of(&fills, t), Some(home));
        assert!(fills.last().is_some_and(|f| f.facets.is_empty()));
        let s = fills[home].scores[fills[home].facets.len() - 1];
        assert!((s - 0.788).abs() < 1e-3, "{s}");
    }

    #[test]
    fn a_facet_on_the_edge_is_surrounded_by_nothing() {
        // a fan's facet with a side on the mesh's edge stays alone
        let m = Mesh::new(PATCH_2577.to_vec()).unwrap();
        let edge = (0..m.count).find(|&t| m.adjacency[t].len() < 3).unwrap();
        let rest: Vec<usize> = (0..m.count).filter(|&u| u != edge).collect();
        let mut fills = vec![Fill { facets: rest.clone(), scores: vec![1.0; rest.len()] }, Fill { facets: vec![edge], scores: vec![1.0] }];
        absorb_pockets(&m, &mut fills, &Settings::default(), &Watch::none());
        assert_eq!(fills[1].facets, vec![edge]);
    }
}

#[cfg(test)]
mod pockets {
    use super::super::examples::{PATCH_1602, PATCH_1602_FILL, PATCH_1602_POCKET};
    use super::*;

    #[test]
    fn a_pocket_the_fill_and_a_crease_close_joins_the_fill() {
        // three facets at a fillet's end, unlike the fill's (0) and walled from the plane by a crease of 50 degrees
        let m = Mesh::new(PATCH_1602.to_vec()).unwrap();
        let all: Vec<usize> = (0..m.count).collect();
        let fills = paint(&m, &all, &[], &Settings::default(), &Watch::none()).unwrap();
        let of = |t: usize| fills.iter().position(|f| f.facets.contains(&t));
        let home = of(PATCH_1602_FILL[0]);
        assert!(home.is_some());
        assert_eq!(of(PATCH_1602_FILL[1]), home);
        for t in PATCH_1602_POCKET {
            assert_eq!(of(t), home, "the pocket's facet {t} in another fill");
        }
        assert!(fills.iter().all(|f| !f.facets.is_empty()));
    }

    #[test]
    fn a_pocket_joined_only_across_a_wall_stays() {
        // a strip of three unit squares in z = 0, a fourth folded up by 90 degrees off its end: the folded square's two
        // facets are walled from the strip on every side but their own, so no fill takes them
        let mut p = Vec::new();
        for i in 0..3 {
            let x = i as f64;
            p.extend_from_slice(&[x, 0.0, 0.0, x + 1.0, 0.0, 0.0, x + 1.0, 1.0, 0.0]);
            p.extend_from_slice(&[x, 0.0, 0.0, x + 1.0, 1.0, 0.0, x, 1.0, 0.0]);
        }
        p.extend_from_slice(&[3.0, 0.0, 0.0, 3.0, 0.0, 1.0, 3.0, 1.0, 1.0]);
        p.extend_from_slice(&[3.0, 0.0, 0.0, 3.0, 1.0, 1.0, 3.0, 1.0, 0.0]);
        let m = Mesh::new(p).unwrap();
        let all: Vec<usize> = (0..m.count).collect();
        let fills = paint(&m, &all, &[], &Settings::default(), &Watch::none()).unwrap();
        let of = |t: usize| fills.iter().position(|f| f.facets.contains(&t));
        assert_ne!(of(6), of(0));
        assert_ne!(of(7), of(0));
        assert_eq!(of(6), of(7));
    }
}

#[cfg(test)]
mod slivers {
    use super::super::examples::{PATCH_17651, PATCH_17651_REACH, PATCH_17651_SIDES, PATCH_17651_SLIVER};
    use super::*;

    #[test]
    fn a_fill_steps_over_a_sliver() {
        // the reach on the whole part (its tolerance by its diagonal), not on the patch cut from it
        let m = Mesh::new(PATCH_17651.to_vec()).unwrap();
        let s = Settings { reach: Some(PATCH_17651_REACH), ..Settings::default() };
        let [a, b] = PATCH_17651_SIDES;
        assert!(is_sliver(&m, PATCH_17651_SLIVER, s.reach(&m)));
        assert!(!is_sliver(&m, a, s.reach(&m)) && !is_sliver(&m, b, s.reach(&m)));
        assert!(score(&m, a, PATCH_17651_SLIVER) < s.stop && score(&m, a, b) > 0.9);
        let all: Vec<usize> = (0..m.count).collect();
        let fills = paint(&m, &all, &[], &s, &Watch::none()).unwrap();
        let of = |t: usize| fills.iter().position(|f| f.facets.contains(&t));
        assert!(of(a).is_some());
        assert_eq!(of(PATCH_17651_SLIVER), of(a));
        assert_eq!(of(b), of(a));
    }

    #[test]
    fn no_sliver_at_the_patchs_own_reach() {
        // narrower than the part's reach, wider than the patch's: no sliver there, and the fill stops at it
        let m = Mesh::new(PATCH_17651.to_vec()).unwrap();
        let s = Settings::default();
        assert!(!is_sliver(&m, PATCH_17651_SLIVER, s.reach(&m)));
        let all: Vec<usize> = (0..m.count).collect();
        let fills = paint(&m, &all, &[], &s, &Watch::none()).unwrap();
        let of = |t: usize| fills.iter().position(|f| f.facets.contains(&t));
        let [a, b] = PATCH_17651_SIDES;
        assert_ne!(of(b), of(a));
    }
}
#[cfg(test)]
mod bands {
    use super::super::examples::{PATCH_1567, PATCH_1567_FILL, PATCH_1567_ROW};
    use super::*;

    #[test]
    fn a_band_the_fill_and_a_crease_close_joins_the_fill() {
        // nine facets in a row, more than a few, unlike the fill and mostly each other, between it and a crease
        let m = Mesh::new(PATCH_1567.to_vec()).unwrap();
        let all: Vec<usize> = (0..m.count).collect();
        let s = Settings { reach: Some(0.0174927), ..Settings::default() };
        let fills = paint(&m, &all, &[], &s, &Watch::none()).unwrap();
        let of = |t: usize| fills.iter().position(|f| f.facets.contains(&t));
        let home = of(PATCH_1567_FILL);
        assert!(home.is_some());
        for t in PATCH_1567_ROW {
            assert_eq!(of(t), home, "the row's facet {t} in another fill");
        }
    }
}

#[cfg(test)]
mod open {
    use super::*;

    // a grid of unit squares in z = 0 (two facets each), `n` along x and `k` along y: its outer ring one fill, each
    // square inside one of its own; how many facets the pocket pass moves
    fn ring_and_middle(n: usize, k: usize) -> usize {
        let mut p = Vec::new();
        for i in 0..n {
            for j in 0..k {
                let (x, y) = (i as f64, j as f64);
                p.extend_from_slice(&[x, y, 0.0, x + 1.0, y, 0.0, x + 1.0, y + 1.0, 0.0]);
                p.extend_from_slice(&[x, y, 0.0, x + 1.0, y + 1.0, 0.0, x, y + 1.0, 0.0]);
            }
        }
        let m = Mesh::new(p).unwrap();
        let at = |i: usize, j: usize| [2 * (i * k + j), 2 * (i * k + j) + 1];
        let mut ring = Vec::new();
        let mut fills = Vec::new();
        for i in 0..n {
            for j in 0..k {
                if i == 0 || j == 0 || i == n - 1 || j == k - 1 {
                    ring.extend(at(i, j));
                } else {
                    fills.push(Fill { facets: at(i, j).to_vec(), scores: vec![1.0; 2] });
                }
            }
        }
        fills.push(Fill { scores: vec![1.0; ring.len()], facets: ring });
        absorb_pockets(&m, &mut fills, &Settings::default(), &Watch::none())
    }

    #[test]
    fn a_band_inside_the_ring_joins_it() {
        // 6 x 3: the middle row of four squares (8 facets), each facet with a side on the ring
        assert_eq!(ring_and_middle(6, 3), 8);
    }

    #[test]
    fn an_open_surface_is_no_pocket() {
        // 6 x 6: the middle 4 x 4 is closed by the ring, but its inner squares touch neither it nor a wall
        assert_eq!(ring_and_middle(6, 6), 0);
    }
}
