//! Walls: guides along the patch's outer border, where it meets the faces beside it. A wall marked U is to lie at one v,
//! a wall marked V at one u, so it is a straight side of the domain, the polygon or curve the border is laid on, along
//! that axis. The domain then follows from the walls alone: each lies on one side of a box (the bottom, the right, the
//! top, the left, in turn round the border: at most two U walls and two V walls, alternating where there are four), and
//! what is left of the border between them (a gap) on a convex curve from one wall's end to the next's:
//! - the box's width is the mean of what lies along its bottom and its top, its height of what lies along its right and
//!   its left: a wall's length there, with the cut its gaps to the walls beside it take off the box's corners (a
//!   quarter turn as long as the gap); two walls that share a corner of the border meet in the box's corner. A way no
//!   wall lies across is as wide as the gaps along it reach, laid on arcs by their share of the border;
//! - one wall alone is a chord of the unit circle, the rest of the border on the circle, all by length: the natural map's
//!   circle, one side of it straightened;
//! - with the border's own corners found (`Natural::corners`, three or more) a wall's side runs on to the border's corners
//!   either side of it, convex or not, as the natural map's polygon has it: a wall marked on part of a straight stretch
//!   does not bend the rest of it away. Two walls of one way on one stretch are then on one side;
//! - two walls of one way, one after the other, are on one side too where the border runs the same way along both (it has
//!   turned by less than an eighth from the one to the other): the side has a notch in it. On the convex curve the notch
//!   lies flat on the side between them; in the border's own shape it stays a notch;
//! - a gap lies on an arc that turns by its share of the border, as on the circle, but by no more than keeps the curve
//!   convex where it meets the walls. With the corners found the arc's points at the convex ones are joined by straight sides instead, as the natural map's polygon is.
//!
//! The curve is convex however the walls lie, so the mean-value map on it folds nowhere but where edges join vertices of
//! one side, which the fold check sees. A guide that crosses from border to border has its ends slid along the curve to
//! one level: on a wall along the wall, on a gap along its arc, never past a wall's end, a corner or another guide's end.

use super::super::geom::cmp_f64;
use super::super::painting::BEND_MAX;
use super::super::watch::{Watch, vec_bytes};
use super::guides::{GAP_FLOOR, Run, Use, Way};
use super::{NONE, Natural, Refused, Region, Shape};
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

/// An arc turning less than this is laid as its chord: its radius would be past what the numbers hold.
const STRAIGHT: f64 = 1e-6;

/// Two levels no farther apart than this (the domain is about 2 wide) are one: the rounding of the solves they come from.
const SAME: f64 = 1e-9;

/// A wall on its side of the box: its run (the first of two on one side), the places along the border it starts and ends at (the border's own turn), the
/// box's side (0 bottom, 1 right, 2 top, 3 left) and its length as a share of the border's, in radians of the circle.
struct Side {
    run: usize,
    from: usize,
    to: usize,
    side: usize,
    long: f64,
    /// The next wall round the border is in line with it, on the same side of the box: a notch between them.
    in_line: bool,
}

/// What a stretch of the border is laid on: a straight side, or an arc about `center` from angle `from` turning `sweep`.
#[derive(Clone, Copy)]
enum Laid {
    Straight([f64; 2], [f64; 2]),
    Arc { center: [f64; 2], radius: f64, from: f64, sweep: f64 },
}

impl Laid {
    /// The point at share t of the stretch's length.
    fn at(&self, t: f64) -> [f64; 2] {
        match *self {
            Laid::Straight(p, q) => [p[0] + t * (q[0] - p[0]), p[1] + t * (q[1] - p[1])],
            Laid::Arc { center, radius, from, sweep } => {
                let (s, c) = (from + t * sweep).sin_cos();
                [center[0] + radius * c, center[1] + radius * s]
            }
        }
    }

    /// The share t in [0, 1] nearest `near` whose point has coordinate `k` at `level`; none where no point has.
    fn meets(&self, k: usize, level: f64, near: f64) -> Option<f64> {
        let found = match *self {
            Laid::Straight(p, q) => {
                let d = q[k] - p[k];
                let t = if d.abs() > SAME {
                    (level - p[k]) / d
                } else if (level - p[k]).abs() <= SAME {
                    near
                } else {
                    return None;
                };
                [Some(t), None]
            }
            Laid::Arc { center, radius, from, sweep } => {
                let x = (level - center[k]) / radius;
                if !(x.abs() <= 1.0) {
                    return None;
                }
                let angles = if k == 0 { [x.acos(), -x.acos()] } else { [x.asin(), PI - x.asin()] };
                angles.map(|a| Some((a - from).rem_euclid(TAU) / sweep))
            }
        };
        let within = found.into_iter().flatten().filter(|t| (0.0..=1.0).contains(t));
        within.min_by(|a, b| cmp_f64((a - near).abs(), (b - near).abs()))
    }
}

/// A stretch of the border between two fixed places (walls' ends, corners): the places, what it is laid on, and the
/// guides' ends slid along it, in order: (the share of its length each was at, the share it is moved to).
struct Stretch {
    from: usize,
    to: usize,
    on: Laid,
    slid: Vec<(f64, f64)>,
}

/// A border laid between a rectangle and its own shape ([`square`]): how far towards its own shape (0 the rectangle, 1
/// its own), and whether the walls keep their shape too (each edge of a wall at the angle it runs at about the wall's
/// own direction, which lies along its side's axis) or are laid straight along their sides.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Squared {
    pub share: f64,
    pub bent: bool,
}

/// The outer border laid with the walls among the guides `live` (see the module): each border vertex's parameters, NaN
/// for the others. `Err((k, why))`: run `k` cannot be laid with the others.
pub(super) fn walled(
    r: &Region,
    s: &Shape,
    nat: &Natural,
    runs: &[Run],
    live: &[usize],
    squared: Option<Squared>,
    watch: &Watch,
) -> Result<Result<Vec<[f64; 2]>, (usize, Use)>, Refused> {
    let Some(outer) = s.loops.first() else { return Err(Refused::Closed) };
    let m = outer.len();
    let along = &nat.along;
    let total = along.get(m).copied().unwrap_or(0.0);
    if m < 3 || along.len() != m + 1 || !(total > 0.0 && total.is_finite()) {
        return Err(Refused::Tangled);
    }
    let mut held = watch.charge("a patch's walls laid");
    let mut place = vec![NONE; r.points.len()];
    for (i, &v) in watch.watched(outer.iter().enumerate()) {
        if let Some(p) = place.get_mut(v as usize) {
            *p = i as u32;
        }
    }
    let mut uv = vec![[f64::NAN; 2]; r.points.len()];
    if held.set(vec_bytes(&place) + vec_bytes(&uv)) {
        watch.check()?;
    }
    watch.check()?;
    let place_of = |v: Option<&u32>| v.and_then(|&v| place.get(v as usize)).filter(|&&p| p != NONE).map(|&p| p as usize);
    // a stretch's length from place a on to place b, as a share of the border in radians
    let long = |a: usize, b: usize| {
        let d = along[b] - along[a];
        TAU * (if b > a { d } else { total + d }) / total
    };
    // where the border turns at a corner, convex or not: a wall's side ends there (corners found)
    let turns: Vec<usize> = if nat.corners.len() >= 3 && squared.is_none() {
        let crease = BEND_MAX.to_radians();
        watch.indices(m).filter(|&i| (PI - s.angles.get(outer[i] as usize).copied().unwrap_or(PI)).abs() >= crease).collect()
    } else {
        Vec::new()
    };
    watch.check()?;
    // each edge's direction (edge i from place i on), and the whole turn
    let mut heading = vec![0.0; m + 1];
    for i in watch.indices(m) {
        heading[i + 1] = heading[i] + PI - s.angles.get(outer[(i + 1) % m] as usize).copied().unwrap_or(PI);
    }
    watch.check()?;
    if held.set(vec_bytes(&place) + vec_bytes(&uv) + vec_bytes(&heading)) {
        watch.check()?;
    }
    // the mean direction of the border from place a on to place b, by length
    let runs_at = |a: usize, b: usize| {
        let (mut sum, mut whole) = (0.0, 0.0);
        for k in watch.indices((b + m - a) % m) {
            let e = (a + k) % m;
            let l = along[e + 1] - along[e];
            sum += l * (heading[e] + if e < a { heading[m] } else { 0.0 });
            whole += l;
        }
        if whole > 0.0 { sum / whole } else { heading[a] }
    };
    let in_line = |a: &Side, b: &Side| {
        let on = if b.from < a.from { heading[m] } else { 0.0 };
        (runs_at(b.from, b.to) + on - runs_at(a.from, a.to)).abs() < FRAC_PI_4
    };
    let sides = match sides_of(runs, live, m, &turns, squared.is_none(), &in_line, &place_of, &long, watch)? {
        Ok(sides) => sides,
        Err(refused) => return Ok(Err(refused)),
    };
    let mut stretches: Vec<Stretch> = Vec::new();
    if let Some(how) = squared {
        match square(&sides, s, outer, along, how, watch)? {
            Some(laid) => stretches = laid,
            None => return Ok(Err((sides.first().map_or(0, |a| a.run), Use::Sides))),
        }
    }
    // the stretches round the border, from the first wall on: each wall, then the gap after it
    let ends = boxed(&sides, &long);
    let corners: &[usize] = if nat.corners.len() >= 3 { &nat.corners } else { &[] };
    let n = sides.len();
    for (i, (a, &[p, q])) in sides.iter().zip(&ends).enumerate() {
        if squared.is_some() {
            break;
        }
        stretches.push(Stretch { from: a.from, to: a.to, on: Laid::Straight(p, q), slid: Vec::new() });
        let (b, next) = (&sides[(i + 1) % n], ends[(i + 1) % n][0]);
        if a.to == b.from {
            continue;
        }
        let arc = gap(q, next, a.side, turn_between(&sides, i), long(a.to, b.from));
        if corners.is_empty() {
            stretches.push(Stretch { from: a.to, to: b.from, on: arc, slid: Vec::new() });
            continue;
        }
        // the border's own corners within the gap, in its order, on the arc by their length, joined by straight sides
        let width = (b.from + m - a.to) % m;
        let mut inner: Vec<usize> = watch.watched(corners).map(|&c| (c + m - a.to) % m).filter(|&d| d > 0 && d < width).collect();
        inner.sort_unstable();
        let (mut at, mut from) = (q, a.to);
        for &d in watch.watched(&inner) {
            let to = (a.to + d) % m;
            let next = arc.at(long(a.to, to) / long(a.to, b.from));
            stretches.push(Stretch { from, to, on: Laid::Straight(at, next), slid: Vec::new() });
            (at, from) = (next, to);
        }
        stretches.push(Stretch { from, to: b.from, on: Laid::Straight(at, next), slid: Vec::new() });
        watch.check()?;
    }
    if held.set(vec_bytes(&place) + vec_bytes(&uv) + vec_bytes(&heading) + vec_bytes(&turns) + vec_bytes(&stretches)) {
        watch.check()?;
    }
    if let Some(k) = slide(&mut stretches, runs, live, m, &place_of, &long, watch)? {
        return Ok(Err((k, Use::Unordered)));
    }
    // each border vertex by its share of its stretch, slid with the guides' ends either side of it
    for st in watch.watched(&stretches) {
        let count = (st.to + m - st.from) % m;
        let whole = long(st.from, st.to);
        for j in watch.indices(count) {
            let i = (st.from + j) % m;
            let t = if j == 0 || !(whole > 0.0) { 0.0 } else { long(st.from, i) / whole };
            if let Some(p) = uv.get_mut(outer[i] as usize) {
                *p = st.on.at(moved(&st.slid, t));
            }
        }
    }
    watch.check()?;
    Ok(Ok(uv))
}

/// Share `t` of a stretch moved with the guides' ends slid along it: interpolated between those either side (its own
/// ends stay).
fn moved(slid: &[(f64, f64)], t: f64) -> f64 {
    let at = slid.partition_point(|x| x.0 <= t);
    let (a, b) = (if at > 0 { slid[at - 1] } else { (0.0, 0.0) }, slid.get(at).copied().unwrap_or((1.0, 1.0)));
    if b.0 > a.0 { a.1 + (t - a.0) / (b.0 - a.0) * (b.1 - a.1) } else { a.1 }
}

/// The walls among the guides `live`, in order round the border, each on its side of the box: the first U wall at the
/// bottom, or the first V wall at the right, each after it the next side of its way. A U and a V wall alone: the V wall
/// at the right where the border runs the shorter way from the U wall's end to it, else at the left. A third wall of one
/// way, a fourth out of turn, one on the stretch of a wall of the other way or beside one of its own: refused (`Sides`). `turns`: the border's
/// corners, which a wall's side runs on to (none: it is the wall's own stretch). Walls `in_line` one after the other are
/// on one side; `merged`: given as one wall, from the first's start to the last's end.
#[allow(clippy::type_complexity, reason = "the walls, or the run refused with why; and the watch's stop")]
fn sides_of(
    runs: &[Run],
    live: &[usize],
    m: usize,
    turns: &[usize],
    merged: bool,
    in_line: &dyn Fn(&Side, &Side) -> bool,
    place_of: &dyn Fn(Option<&u32>) -> Option<usize>,
    long: &dyn Fn(usize, usize) -> f64,
    watch: &Watch,
) -> Result<Result<Vec<Side>, (usize, Use)>, Refused> {
    let mut sides: Vec<Side> = Vec::new();
    for &k in watch.watched(live) {
        let run = &runs[k];
        if !run.wall {
            continue;
        }
        let (Some(a), Some(b), Some(z)) = (place_of(run.verts.first()), place_of(run.verts.get(1)), place_of(run.verts.last())) else {
            return Ok(Err((k, Use::Outside)));
        };
        // the way the border turns
        let (from, to) = if b == (a + 1) % m { (a, z) } else { (z, a) };
        // the corners at or before its start and at or after its end (the border's places in turn, round its end)
        let (from, to) = match (turns.first(), turns.last()) {
            (Some(&first), Some(&last)) => {
                let before = turns.partition_point(|&t| t <= from);
                let after = turns.partition_point(|&t| t < to);
                (if before > 0 { turns[before - 1] } else { last }, turns.get(after).copied().unwrap_or(first))
            }
            _ => (from, to),
        };
        let way = |s: &Side| runs[s.run].way;
        if let Some(on) = sides.iter().find(|s| s.from == from) {
            if way(on) == run.way {
                continue;
            }
            return Ok(Err((k, Use::Sides)));
        }
        sides.push(Side { run: k, from, to, side: 0, long: long(from, to), in_line: false });
        sides.sort_by_key(|s| s.from);
        // (a wall in line with the one before it is on that one's side: no side of its own)
        let n = sides.len();
        for i in watch.indices(n) {
            let (a, b) = (&sides[i], &sides[(i + 1) % n]);
            let on = n > 1 && a.to != b.from && way(a) == way(b) && in_line(a, b);
            sides[i].in_line = on;
        }
        let own: Vec<Way> = watch.indices(n).filter(|&i| !sides[(i + n - 1) % n].in_line).map(|i| way(&sides[i])).collect();
        let same = own.iter().filter(|w| **w == run.way).count();
        let alternate = (0..own.len()).all(|i| own[i] != own[(i + 1) % own.len()]);
        // two of one way with nothing between them: no turn of the border between their two levels
        let beside = n > 1 && (0..n).any(|i| sides[i].to == sides[(i + 1) % n].from && way(&sides[i]) == way(&sides[(i + 1) % n]));
        if beside || same > 2 || (own.len() == 4 && !alternate) || own.len() > 4 {
            return Ok(Err((k, Use::Sides)));
        }
    }
    watch.check()?;
    // each group of walls in line on one side of the box, the first group beginning the list
    let n = sides.len();
    let before = |sides: &[Side], i: usize| n > 1 && sides[(i + n - 1) % n].in_line;
    if let Some(first) = watch.indices(n).find(|&i| !before(&sides, i)) {
        sides.rotate_left(first);
    }
    let starts: Vec<usize> = watch.indices(n).filter(|&i| !before(&sides, i)).collect();
    let end_of = |g: usize| starts.get(g + 1).copied().unwrap_or(n);
    let mut side = if sides.first().is_some_and(|s| runs[s.run].way == Way::U) { 0 } else { 1 };
    for (g, &at) in starts.iter().enumerate() {
        if g > 0 {
            side += if runs[sides[at].run].way == runs[sides[starts[g - 1]].run].way { 2 } else { 1 };
        }
        for s in &mut sides[at..end_of(g)] {
            s.side = side % 4;
        }
    }
    if let [a, b] = starts[..]
        && runs[sides[a].run].way != runs[sides[b].run].way
        && gap_long(sides[n - 1].to, sides[a].from, long) < gap_long(sides[b - 1].to, sides[b].from, long)
    {
        let left = (sides[a].side + 3) % 4;
        sides[b..].iter_mut().for_each(|s| s.side = left);
    }
    if merged {
        let one = |g: usize| {
            let (a, b) = (&sides[starts[g]], &sides[end_of(g) - 1]);
            Side { run: a.run, from: a.from, to: b.to, side: a.side, long: long(a.from, b.to), in_line: false }
        };
        return Ok(Ok(watch.indices(starts.len()).map(one).collect()));
    }
    Ok(Ok(sides))
}

/// A gap's length: none between two walls that share their corner.
fn gap_long(a: usize, b: usize, long: &dyn Fn(usize, usize) -> f64) -> f64 {
    if a == b { 0.0 } else { long(a, b) }
}

/// How far the curve turns from wall i to the next, in quarter turns (one wall alone: the whole way round).
fn turn_between(sides: &[Side], i: usize) -> usize {
    if sides[i].in_line {
        return 0;
    }
    let next = sides[(i + 1) % sides.len()].side;
    match (next + 4 - sides[i].side) % 4 {
        0 => 4,
        d => d,
    }
}

/// Each wall's two ends in the plane, in the border's order (see the module).
fn boxed(sides: &[Side], long: &dyn Fn(usize, usize) -> f64) -> Vec<[[f64; 2]; 2]> {
    let n = sides.len();
    if let [one] = sides {
        // a chord of the unit circle, at the bottom or at the right
        let (s, c) = (0.5 * one.long).sin_cos();
        return vec![if one.side == 0 { [[-s, -c], [s, -c]] } else { [[c, -s], [c, s]] }];
    }
    let gaps: Vec<f64> = (0..n).map(|i| gap_long(sides[i].to, sides[(i + 1) % n].from, long)).collect();
    // the corner a gap cuts off the box between two walls beside each other: a quarter turn as long as the gap
    let cut = |i: usize| if turn_between(sides, i) == 1 { gaps[i] / FRAC_PI_2 } else { 0.0 };
    let cuts: Vec<[f64; 2]> = (0..n).map(|i| [cut((i + n - 1) % n), cut(i)]).collect();
    let extent = |i: usize| cuts[i][0] + sides[i].long + cuts[i][1];
    // the box's size each way: of the walls along it, else of the gaps' reach along it on the circle
    let size = |way: usize| {
        let mean = |x: Vec<f64>| x.iter().sum::<f64>() / x.len().max(1) as f64;
        let of: Vec<f64> = (0..n).filter(|&i| sides[i].side % 2 == way).map(extent).collect();
        if of.is_empty() { mean(gaps.iter().map(|g| 2.0 * (0.5 * g).sin()).collect()) } else { mean(of) }
    };
    let whole = [size(0), size(1)];
    (0..n)
        .map(|i| {
            let (side, scale) = (sides[i].side, whole[sides[i].side % 2] / extent(i));
            let (t0, t1) = (cuts[i][0] * scale, whole[side % 2] - cuts[i][1] * scale);
            let [w, h] = whole;
            match side {
                0 => [[t0, 0.0], [t1, 0.0]],
                1 => [[w, t0], [w, t1]],
                2 => [[w - t0, h], [w - t1, h]],
                _ => [[0.0, h - t0], [0.0, h - t1]],
            }
        })
        .collect()
}

/// What a gap of length `long` (radians of the border) from p, a wall's end on side `side`, to q, the next wall's start
/// `quarters` quarter turns on, is laid on: the arc turning by its length, but by no more than the curve may turn at
/// either end and stay convex.
fn gap(p: [f64; 2], q: [f64; 2], side: usize, quarters: usize, long: f64) -> Laid {
    let d = [q[0] - p[0], q[1] - p[1]];
    let chord = d[0].hypot(d[1]);
    let way = d[1].atan2(d[0]);
    let whole = quarters as f64 * FRAC_PI_2;
    let leaving = (way - side as f64 * FRAC_PI_2).rem_euclid(TAU).min(whole);
    let half = (0.5 * long).min(leaving).min(whole - leaving);
    if !(half > STRAIGHT && chord > 0.0) {
        return Laid::Straight(p, q);
    }
    let radius = 0.5 * chord / half.sin();
    let from = way - half - FRAC_PI_2;
    let (s, c) = from.sin_cos();
    Laid::Arc { center: [p[0] - radius * c, p[1] - radius * s], radius, from, sweep: 2.0 * half }
}

/// Each guide of `live` crossing from border to border has its two ends slid to one level: both to the mean of theirs, or
/// to that of an end that stays (at a wall's end, a corner, or another guide's end). A run whose ends cannot be: that run.
fn slide(
    stretches: &mut [Stretch],
    runs: &[Run],
    live: &[usize],
    m: usize,
    place_of: &dyn Fn(Option<&u32>) -> Option<usize>,
    long: &dyn Fn(usize, usize) -> f64,
    watch: &Watch,
) -> Result<Option<usize>, Refused> {
    for &k in watch.watched(live) {
        let run = &runs[k];
        if run.wall {
            continue;
        }
        let (Some(a), Some(b)) = (place_of(run.verts.first()), place_of(run.verts.last())) else { continue };
        let held = run.way.held();
        // each end: its stretch, its share of it, its coordinate now, and whether it stays there
        let mut ends = [(0usize, 0.0, 0.0, false); 2];
        for (e, p) in ends.iter_mut().zip([a, b]) {
            let on = watch.indices(stretches.len()).find(|&i| {
                let st = &stretches[i];
                (p + m - st.from) % m < (st.to + m - st.from) % m
            });
            let Some(i) = on else { return Ok(Some(k)) };
            let st = &stretches[i];
            let t = if p == st.from { 0.0 } else { long(st.from, p) / long(st.from, st.to) };
            let taken = watch.watched(&st.slid).find(|x| x.0 == t).map(|x| x.1);
            *e = (i, t, st.on.at(taken.unwrap_or(t))[held], p == st.from || taken.is_some());
        }
        watch.check()?;
        let level = match (ends[0].3, ends[1].3) {
            (true, true) if (ends[0].2 - ends[1].2).abs() > SAME => return Ok(Some(k)),
            (true, _) => ends[0].2,
            (_, true) => ends[1].2,
            _ => 0.5 * (ends[0].2 + ends[1].2),
        };
        for (i, t, _, stays) in ends {
            if stays {
                continue;
            }
            let st = &mut stretches[i];
            let Some(to) = st.on.meets(held, level, t) else { return Ok(Some(k)) };
            let at = st.slid.partition_point(|x| x.0 < t);
            let before = if at > 0 { st.slid[at - 1] } else { (0.0, 0.0) };
            let after = st.slid.get(at).copied().unwrap_or((1.0, 1.0));
            // a gap to what lies either side keeps its floor's share, as between guides' ends on the natural border
            let kept = |a: (f64, f64), b: (f64, f64)| b.1 - a.1 >= GAP_FLOOR * (b.0 - a.0) && b.0 > a.0;
            if !(kept(before, (t, to)) && kept((t, to), after)) {
                return Ok(Some(k));
            }
            st.slid.insert(at, (t, to));
        }
    }
    watch.check()?;
    Ok(None)
}

/// What a border laid on a rectangle pays where it leaves a side for the next away from the even share of its gap, by
/// its length: small beside an edge laid across its side, so it only settles what the edges' directions leave open
/// (steps: half to each side).
const EVEN: f64 = 1e-3;

/// The border laid between a rectangle and its own shape about the walls, by `how.share` (0 the rectangle, 1 its own
/// shape; `fit_found` goes from the one towards the other). The rectangle: each wall on its side and every other edge
/// straight along the side it runs along, so nothing turns back and the map cannot twist, but a notch's or a step's
/// corner lies flat on its side. Its own shape: each wall straight along its side's axis, and every
/// other edge at the angle it runs at, its length kept. An edge's direction is how far the border has turned by it
/// within the surface; from one wall to the next that turn is spread so the next wall comes out along its own side (a
/// quarter turn on, or as many as lie between them), whatever the surface's curvature adds or takes. So what is left of
/// a side past a notch runs straight on with its wall, the notch stays a notch inside the domain, a corner cut in
/// stairs stays stairs and an arc an arc. The outline need not close: what runs to the right is scaled to match what
/// runs back to the left (both to their mean), and so up and down, which keeps the walls on their axes. The domain is
/// then no convex curve, and the map may fold where the border turns back far into the face: the fold check sees it.
/// With `how.bent` a wall is not laid straight either: each of its edges runs at its own angle about the wall's
/// direction (the one half its length runs to either side of), which lies along its side's axis. The whole border is then in its own
/// shape, the walls saying only which way it is turned: a flat face's is its outline as it is, and the map on it the
/// face's own plane.
/// The stretches: one a wall (one each of its edges where they are bent), one each edge between; none where the
/// border cannot be laid so.
fn square(sides: &[Side], s: &Shape, outer: &[u32], along: &[f64], how: Squared, watch: &Watch) -> Result<Option<Vec<Stretch>>, Refused> {
    let Squared { share, bent } = how;
    let m = outer.len();
    let n = sides.len();
    if n == 0 || along.len() != m + 1 || !(along[m] > 0.0) {
        return Ok(None);
    }
    let mut held = watch.charge("a patch's border squared");
    // each edge's direction (edge i from place i on), and the whole turn
    let mut heading = vec![0.0; m + 1];
    for i in watch.indices(m) {
        heading[i + 1] = heading[i] + PI - s.angles.get(outer[(i + 1) % m] as usize).copied().unwrap_or(PI);
    }
    let whole = heading[m];
    let length = |e: usize| TAU * (along[e + 1] - along[e]) / along[m];
    // each edge's step in the plane
    let mut step = vec![[0.0f64; 2]; m];
    // a gap's choices: for each of its edges and each side it may lie on, the side the edge before lay on
    let mut back: Vec<[u8; 5]> = Vec::new();
    // a wall's edges, each's direction and length (walls that keep their shape)
    let mut dirs: Vec<(f64, f64)> = Vec::new();
    if held.set(vec_bytes(&heading) + 2 * vec_bytes(&step)) {
        watch.check()?;
    }
    watch.check()?;
    for (i, a) in sides.iter().enumerate() {
        let b = &sides[(i + 1) % n];
        // directions from wall a on, once round
        let from_a = |e: usize| heading[e] + if e < a.from { whole } else { 0.0 };
        let mut mean = |w: &Side| {
            let count = (w.to + m - w.from) % m;
            let (mut sum, mut long) = (0.0, 0.0);
            let (sin, cos) = (w.side as f64 * FRAC_PI_2).sin_cos();
            for k in watch.indices(count) {
                let e = (w.from + k) % m;
                sum += length(e) * from_a(e);
                long += length(e);
                // exactly along its axis: the other coordinate none
                step[e] = if w.side.is_multiple_of(2) { [length(e) * cos.signum(), 0.0] } else { [0.0, length(e) * sin.signum()] };
            }
            if long > 0.0 { sum / long } else { from_a(w.from) }
        };
        // a wall that keeps its shape: the direction half its length runs to either side of, so a straight side that
        // runs on round the corners at its ends has its straight part's, and the sides of a flat face come out square
        // to each other as they are
        let mut middle = |w: &Side| {
            let count = (w.to + m - w.from) % m;
            dirs.clear();
            dirs.extend(watch.indices(count).map(|k| (from_a((w.from + k) % m), length((w.from + k) % m))));
            dirs.sort_by(|x, y| cmp_f64(x.0, y.0));
            let half = 0.5 * watch.watched(&dirs).map(|d| d.1).sum::<f64>();
            let mut run = 0.0;
            watch
                .watched(&dirs)
                .find(|d| {
                    run += d.1;
                    run >= half
                })
                .map_or(from_a(w.from), |d| d.0)
        };
        let ha = if bent { middle(a) } else { mean(a) };
        let hb = if n == 1 {
            ha + whole
        } else if bent {
            middle(b)
        } else {
            mean(b)
        };
        if bent {
            // the wall's edges between its side's axis and the angles they run at about its own direction, by `share`
            let axis = a.side as f64 * FRAC_PI_2;
            let (flat_sin, flat_cos) = axis.sin_cos();
            for k in watch.indices((a.to + m - a.from) % m) {
                let e = (a.from + k) % m;
                let (sin, cos) = (axis + from_a(e) - ha).sin_cos();
                step[e] = [length(e) * ((1.0 - share) * flat_cos + share * cos), length(e) * ((1.0 - share) * flat_sin + share * sin)];
            }
        }
        let quarters = turn_between(sides, i) as f64;
        let straight_on = a.in_line;
        if !(straight_on || hb > ha) {
            return Ok(None);
        }
        let count = if n == 1 { m - (a.to + m - a.from) % m } else { (b.from + m - a.to) % m };
        // the rectangle's side each edge of the gap lies on: the first wall's, then the sides between, then the next
        // wall's, each taking over where the least length of edges lies across its side
        let d = turn_between(sides, i);
        let angle = |e: usize| if straight_on { from_a(e) - ha } else { quarters * (from_a(e) - ha) / (hb - ha) * FRAC_PI_2 };
        let gap: f64 = watch.indices(count).map(|k| length((a.to + k) % m)).sum();
        let leave = |j: usize, p: f64| EVEN * (p - gap * (j + 1) as f64 / (d + 1) as f64).abs();
        let mut best = [f64::INFINITY; 5];
        best[0] = 0.0;
        back.clear();
        let mut p = 0.0;
        for k in watch.indices(count) {
            let e = (a.to + k) % m;
            let mut came = [0u8, 1, 2, 3, 4];
            for j in 0..d {
                if best[j] + leave(j, p) < best[j + 1] {
                    best[j + 1] = best[j] + leave(j, p);
                    came[j + 1] = came[j];
                }
            }
            for (j, x) in best.iter_mut().enumerate().take(d + 1) {
                *x += length(e) * (angle(e) - j as f64 * FRAC_PI_2).sin().abs();
            }
            back.push(came);
            p += length(e);
            if held.set(vec_bytes(&heading) + 2 * vec_bytes(&step) + vec_bytes(&back) + vec_bytes(&dirs)) {
                break;
            }
        }
        watch.check()?;
        let mut j = (0..=d).fold(d, |best_j, x| {
            let rest = |from: usize| (from..d).map(|y| leave(y, gap)).sum::<f64>();
            if best[x] + rest(x) < best[best_j] + rest(best_j) { x } else { best_j }
        });
        // each edge's step: between the rectangle's (along its side) and its own (at the angle it runs at), by `share`
        for k in watch.watched((0..count).rev()) {
            let e = (a.to + k) % m;
            let (flat_sin, flat_cos) = ((a.side + j) as f64 * FRAC_PI_2).sin_cos();
            let (sin, cos) = (a.side as f64 * FRAC_PI_2 + angle(e)).sin_cos();
            step[e] = [length(e) * ((1.0 - share) * flat_cos + share * cos), length(e) * ((1.0 - share) * flat_sin + share * sin)];
            j = back.get(k).map_or(j, |c| c[j] as usize);
        }
        watch.check()?;
    }
    // closed: each way's steps forward and back scaled to their mean
    for k in 0..2 {
        let (mut forward, mut back) = (0.0, 0.0);
        for d in watch.watched(&step) {
            if d[k] > 0.0 {
                forward += d[k];
            } else {
                back -= d[k];
            }
        }
        if !(forward > 0.0 && back > 0.0 && forward.is_finite() && back.is_finite()) {
            return Ok(None);
        }
        let mid = 0.5 * (forward + back);
        for d in watch.watched(step.iter_mut()) {
            d[k] *= mid / if d[k] > 0.0 { forward } else { back };
        }
    }
    watch.check()?;
    let mut at = vec![[0.0f64; 2]; m + 1];
    for e in watch.indices(m) {
        at[e + 1] = [at[e][0] + step[e][0], at[e][1] + step[e][1]];
    }
    let wall_start: Vec<usize> = sides.iter().map(|a| a.from).collect();
    let mut stretches: Vec<Stretch> = Vec::new();
    for (i, a) in sides.iter().enumerate() {
        if bent {
            for k in watch.indices((a.to + m - a.from) % m) {
                let e = (a.from + k) % m;
                stretches.push(Stretch { from: e, to: (e + 1) % m, on: Laid::Straight(at[e], at[(e + 1) % m]), slid: Vec::new() });
            }
        } else {
            stretches.push(Stretch { from: a.from, to: a.to, on: Laid::Straight(at[a.from], at[a.to % m]), slid: Vec::new() });
        }
        let end = if n == 1 { a.from } else { wall_start[(i + 1) % n] };
        let count = if n == 1 { m - (a.to + m - a.from) % m } else { (end + m - a.to) % m };
        for k in watch.indices(count) {
            let e = (a.to + k) % m;
            stretches.push(Stretch { from: e, to: (e + 1) % m, on: Laid::Straight(at[e], at[(e + 1) % m]), slid: Vec::new() });
        }
        if held.set(vec_bytes(&heading) + 2 * vec_bytes(&step) + vec_bytes(&stretches) + vec_bytes(&dirs)) {
            break;
        }
    }
    watch.check()?;
    Ok(Some(stretches))
}
