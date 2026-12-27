//! Guides a patch finds by itself, for [`fit_guided`](super::fit_guided) or [`fit_drawn`](super::fit_drawn) to
//! follow as they follow a person's:
//! 1. **the border's shape, the major guides.** A border need not be four neat sides: it may have many corners, notches,
//!    or none. So the walls are the four biggest curves of it that lie about at right angles in turn. Each edge of the
//!    outer border has a direction: how far the border has turned by it, within the surface, as a share of its whole
//!    turn. A curve is a stretch with no corner inside (a turn of the crease angle or more, either way) that runs within
//!    SPREAD of one of four directions a quarter turn apart: the bottom's, the right's, the top's, the left's. A
//!    stretch from corner to corner that turns by no more than a quarter turn is one curve, by its mean direction, however
//!    it bends; one that turns farther (a border with no corner, an arc of half a turn) is cut where its edges leave a
//!    direction. Of each of the four the longest curve is its wall (none shorter than LEAST of the border), U for the
//!    bottom's and the top's, V for the others; the four directions are turned to where the walls together are longest.
//!    Where the border has no such curve for a side (three sides, a side all notches) there are fewer walls, and the
//!    fit lays the border between them on a made-up curve (patch/walls.rs: an arc by its length). The longest first;
//! 2. **edge lines parallel to the walls, the minor guides.** With the walls laying the map, a chain of the facets'
//!    edges is followed from each vertex of a wall into the face, at every vertex on along the edge that turns least
//!    within the surface. A chain is a line of the mesh's own (a tessellation lays its vertices along the lines of the
//!    surface it was made from) where it turns nowhere by more than STRAIGHT_MAX, reaches the border again off its
//!    wall and off the walls of its own way, and keeps to one level of the map all along (PARALLEL: it runs beside the
//!    walls of its way). Of those, the ones nearest the levels that split the face evenly (`minor` of each way) are the
//!    minor guides: U from a V wall, V from a U wall.

use super::super::geom::*;
use super::super::mesh::Mesh;
use super::super::painting::BEND_MAX;
use super::super::watch::{Watch, vec_bytes};
use super::guides::{Guide, Guided, Layout, Loose, Use, Way, guided_loose, guided_map, nearest, runs_of};
use super::walls::Squared;
use super::{MAX_UNKNOWNS, NONE, Refused, Region, SOLVER_STEPS, Shape, natural, region, region_held, shape};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

/// The most an edge line turns at a vertex, within the surface, in degrees: half the crease angle. The rows of a
/// tessellation turn by a few degrees where the surface's own lines curve; edges picked across its rows turn by tens.
const STRAIGHT_MAX: f64 = 0.5 * BEND_MAX;

/// The most an edge line's level in the walls' map strays from its mean, as a share of the map's extent that way:
/// farther, it does not run beside the walls of its way.
const PARALLEL: f64 = 0.1;

/// How far a wall's edges may run from its side's direction, in degrees: the crease angle, so two walls next to each
/// other lie between a third and two thirds of a half turn apart.
const SPREAD: f64 = BEND_MAX;

/// The shortest wall, as a share of the border's length: a shorter curve is a notch's side, not the face's.
const LEAST: f64 = 1.0 / 50.0;

/// The turns of the four directions tried, over a quarter turn.
const PHASES: usize = 18;

/// A wall found: the places along the border it starts and ends at (the border's own turn), its length and its side
/// (0 the bottom, then round: even ones U).
#[derive(Clone, Copy)]
struct Side {
    from: usize,
    to: usize,
    long: f64,
    side: usize,
}

/// An edge line found: its way, its mean level in the walls' map, and its vertices.
struct Chain {
    way: Way,
    level: f64,
    verts: Vec<u32>,
}

/// Two fits' bends (`Loose::bend`) closer than this share of the larger are one: the rounding of their solves, and no
/// reason to prefer the later.
const SAME_BEND: f64 = 1e-6;

/// One surface fitted to the facets `facets` of `mesh` with the guides they have of their own ([`guides_found`], `minor`
/// edge lines of each way). No one way of laying the border about the walls suits every face, so several fits are made
/// and the one of the smallest net kept (of equal nets the flattest in its parameters, `Loose::bend`; of those the
/// first): without guides ([`fit`](super::fit)); with the border's corners found and the rest of it on arcs
/// ([`fit_guided`](super::fit_guided)); with the border laid from a rectangle towards its own shape about the walls, a
/// quarter of the way at a time (patch/walls.rs, `square`); and with the border in its own shape and none of the walls
/// held as a line, the walls straight or in their own shape too (`Layout::Own`); and from the face as it is seen
/// (patch/seen.rs), kept for a smaller net alone. The guides and the fit; none where a fit that holds no guide is kept.
///
/// # Errors
/// As [`fit`](super::fit): what it says where no fit is made.
pub fn fit_found(mesh: &Mesh, facets: &[usize], tol: f64, minor: usize, watch: &Watch) -> Result<(Vec<Guide>, Guided), Refused> {
    let guides = guides_found(mesh, facets, minor, watch)?;
    if guides.is_empty() {
        return super::fit(mesh, facets, tol, watch).map(|patch| (guides, Guided { patch, uses: Vec::new(), levels: Vec::new() }));
    }
    let laid = |with: &[Guide], layout: Layout, beat: Option<usize>| {
        guided_loose(mesh, facets, tol, false, with, layout, SOLVER_STEPS, MAX_UNKNOWNS, beat, watch)
    };
    // the net a fit has to beat (or equal, the flatter one kept)
    let net = |b: &(Result<Loose, Refused>, bool)| Some(b.0.as_ref().map_or(usize::MAX, Loose::net));
    // the fits are compared before any is finished, so each is left as its halvings end (`Loose`) and only the one
    // kept is made as tight as its net holds the vertices. The best so far is held while the next is fitted
    let mut held = watch.charge("a patch's fits compared");
    let mut count = |best: &Result<Loose, Refused>| {
        held.set(best.as_ref().map_or(0, Loose::bytes));
    };
    // the best so far, whether it follows the guides, and how far from flat it is in its parameters (once asked)
    let mut best = (laid(&[], Layout::Found, None), false);
    let mut bend: Option<f64> = None;
    count(&best.0);
    watch.check()?;
    // a fit is better for a smaller net; of equal nets, for a surface flatter in its parameters (`Loose::bend`: its
    // lines of one parameter straighter and more evenly apart, which is also what a person then sees and steers)
    let mut offer = |fit: Loose, with: bool, best: &mut (Result<Loose, Refused>, bool)| {
        let better = match &best.0 {
            Err(_) => true,
            Ok(b) if fit.net() != b.net() => fit.net() < b.net(),
            Ok(b) => {
                let (mine, theirs) = (fit.bend(watch), *bend.get_or_insert_with(|| b.bend(watch)));
                if mine < theirs * (1.0 - SAME_BEND) {
                    bend = Some(mine);
                    true
                } else {
                    false
                }
            }
        };
        if better {
            if fit.net() != best.0.as_ref().map_or(0, Loose::net) {
                bend = None;
            }
            *best = (Ok(fit), with);
            count(&best.0);
        }
    };
    if let Ok(arcs) = laid(&guides, Layout::Found, net(&best)) {
        watch.check()?;
        if arcs.followed() {
            offer(arcs, true, &mut best);
        }
    }
    watch.check()?;
    // from the rectangle towards the border's own shape, a quarter of the way at a time. The map may fold at either
    // end (flat corners on the rectangle, a border turning back into the face in its own shape) and the net is
    // smallest anywhere between, so every step is fitted, those whose walls are let go passed over; a step that
    // changes nothing (the walls are the whole border) ends it
    let mut before = None;
    for quarter in 0..=4u8 {
        let fitted = laid(&guides, Layout::Shaped(quarter), net(&best));
        watch.check()?;
        let Ok(fit) = fitted else { continue };
        if !fit.followed() {
            continue;
        }
        let mark = fit.mark();
        if before.as_ref() == Some(&mark) {
            break;
        }
        before = Some(mark);
        offer(fit, true, &mut best);
        watch.check()?;
    }
    // the border in its own shape about the walls and none held, the walls straight and then in their own shape too:
    // what the walls found are worth where the surface cannot follow them as lines (they are not straight), and the
    // fit of a flat face along its sides. Its guides are none: it follows none
    for bent in [false, true] {
        if let Ok(own) = laid(&guides, Layout::Own { bent }, net(&best)) {
            watch.check()?;
            if own.followed() {
                offer(own, false, &mut best);
            }
        }
        watch.check()?;
    }
    // and the face as it is seen, for a smaller net alone: a border with a notch keeps it there
    if let Ok(seen) = laid(&[], Layout::Seen, net(&best)) {
        watch.check()?;
        if best.0.as_ref().map_or(true, |b| seen.net() < b.net()) {
            offer(seen, false, &mut best);
        }
    }
    watch.check()?;
    let (kept, with) = best;
    let guided = kept?.closed(true, watch)?;
    Ok(if with { (guides, guided) } else { (Vec::new(), Guided { uses: Vec::new(), levels: Vec::new(), ..guided }) })
}

/// As [`fit_found`], but where that is refused as loose (no net under the cap holds every vertex within `tol`, however
/// the border is laid) the answer is the nearest fit without guides: the finest net reached, made as tight as it holds
/// the vertices. Its `worst` is then past `tol`, which is how a caller tells (see
/// [`fit_guided_near`](super::fit_guided_near)).
///
/// # Errors
/// As [`fit_found`], but for `Refused::Loose`.
pub fn fit_found_near(mesh: &Mesh, facets: &[usize], tol: f64, minor: usize, watch: &Watch) -> Result<(Vec<Guide>, Guided), Refused> {
    match fit_found(mesh, facets, tol, minor, watch) {
        Err(Refused::Loose { .. }) => nearest(mesh, facets, tol, &[], Layout::Found, watch).map(|g| (Vec::new(), g)),
        fitted => fitted,
    }
}

/// The guides the facets `facets` of `mesh` have of their own (see the module): the walls first, the longest first,
/// then up to `minor` edge lines of each way, U and V in turn. None where the border has no curve to be a wall.
///
/// # Errors
/// What [`Refused`] says of the facets (they are no face a patch fits), with `Refused::Stopped` once the watch stopped.
pub fn guides_found(mesh: &Mesh, facets: &[usize], minor: usize, watch: &Watch) -> Result<Vec<Guide>, Refused> {
    let r = region(mesh, facets, watch)?;
    let s = shape(&r, watch)?;
    let _kept = region_held(&r, &s, watch)?;
    let Some(outer) = s.loops.first() else { return Err(Refused::Closed) };
    let m = outer.len();
    let nat = natural(&r, &s, true, SOLVER_STEPS, watch)?;
    let total = nat.along.get(m).copied().unwrap_or(0.0);
    if m < 3 || nat.along.len() != m + 1 || !(total > 0.0 && total.is_finite()) {
        return Err(Refused::Tangled);
    }
    let mut held = watch.charge("a patch's guides found");
    let crease = BEND_MAX.to_radians();
    let outside = |i: usize| PI - s.angles.get(outer[i] as usize).copied().unwrap_or(PI);
    // each edge's direction (edge i from place i on): the border's turn up to its start, the whole a full turn
    let mut heading = vec![0.0; m + 1];
    for i in watch.indices(m) {
        heading[i + 1] = heading[i] + outside((i + 1) % m);
    }
    watch.check()?;
    let whole = heading[m];
    if !(whole > 0.0 && whole.is_finite()) {
        return Ok(Vec::new());
    }
    for h in watch.watched(heading.iter_mut()) {
        *h *= TAU / whole;
    }
    let corner: Vec<bool> = watch.indices(m).map(|i| outside(i).abs() >= crease).collect();
    // a stretch from corner to corner that turns by no more than a quarter turn is one curve, whatever its bends: its
    // edges all take its mean direction
    if let Some(first) = watch.indices(m).find(|&i| corner[i]) {
        let mut from = 0usize;
        while from < m {
            let count = 1 + watch.indices(m - from - 1).take_while(|&k| !corner[(first + from + k + 1) % m]).count();
            let at = |k: usize| {
                let e = (first + from + k) % m;
                (e, heading[e] + if e < first { TAU } else { 0.0 }, nat.along[e + 1] - nat.along[e])
            };
            let (mut lo, mut hi, mut sum, mut length) = (f64::INFINITY, f64::NEG_INFINITY, 0.0, 0.0);
            for k in watch.indices(count) {
                let (_, h, l) = at(k);
                (lo, hi, sum, length) = (lo.min(h), hi.max(h), sum + l * h, length + l);
            }
            if hi - lo <= FRAC_PI_2 && length > 0.0 {
                for k in watch.indices(count) {
                    heading[(first + from + k) % m] = sum / length;
                }
            }
            from += count;
        }
    }
    if held.set(vec_bytes(&heading) + vec_bytes(&corner)) {
        watch.check()?;
    }
    watch.check()?;
    let long = |from: usize, count: usize| {
        let to = from + count;
        if to <= m { nat.along[to] - nat.along[from] } else { total - nat.along[from] + nat.along[to - m] }
    };
    // the side edge i runs along with the four directions turned by `phase`: none where it runs between two
    let spread = SPREAD.to_radians();
    let side_of = |i: usize, phase: f64| {
        let q = ((heading[i] - phase) / FRAC_PI_2).round();
        ((heading[i] - phase - q * FRAC_PI_2).abs() <= spread).then(|| q.rem_euclid(4.0) as usize)
    };
    // the longest curve of each side, for each turn of the directions: the turn whose walls are longest together
    let mut best: (f64, [Option<Side>; 4]) = (0.0, [None; 4]);
    for p in 0..PHASES {
        let phase = FRAC_PI_2 * p as f64 / PHASES as f64;
        let mut walls: [Option<Side>; 4] = [None; 4];
        // from an edge that starts a curve (the one before it of another side, or a corner between them), once round
        let starts = |i: usize| corner[i] || side_of(i, phase) != side_of((i + m - 1) % m, phase);
        let Some(first) = watch.indices(m).find(|&i| starts(i)) else { continue };
        let mut from = first;
        let mut count = 0usize;
        for d in watch.indices(m) {
            let i = (first + d) % m;
            count += 1;
            let next = (i + 1) % m;
            if d + 1 < m && !starts(next) {
                continue;
            }
            if let Some(q) = side_of(from, phase) {
                let length = long(from, count);
                if length >= LEAST * total && walls[q].is_none_or(|w| length > w.long) {
                    walls[q] = Some(Side { from, to: (from + count) % m, long: length, side: q });
                }
            }
            (from, count) = (next, 0);
        }
        watch.check()?;
        let sum: f64 = walls.iter().flatten().map(|w| w.long).sum();
        if sum > best.0 {
            best = (sum, walls);
        }
    }
    let mut walls: Vec<Side> = best.1.into_iter().flatten().collect();
    walls.sort_by(|a, b| cmp_f64(b.long, a.long).then(a.from.cmp(&b.from)));
    let point = |v: u32| r.points.get(v as usize).copied().unwrap_or_default();
    let way_of = |w: &Side| if w.side.is_multiple_of(2) { Way::U } else { Way::V };
    let mut guides: Vec<Guide> = Vec::new();
    for w in &walls {
        let count = (w.to + m - w.from) % m;
        let points: Vec<V3> = watch.indices(count + 1).map(|d| point(outer[(w.from + d) % m])).collect();
        guides.push(Guide { way: way_of(w), points, jump: false, on: Vec::new() });
        if held.set(vec_bytes(&heading) + vec_bytes(&corner) + guides.iter().map(|g| vec_bytes(&g.points)).sum::<usize>()) {
            break;
        }
    }
    watch.check()?;
    if minor == 0 || guides.is_empty() {
        return Ok(guides);
    }
    // the walls' map
    let mut uses = vec![Use::Used; guides.len()];
    let runs = runs_of(mesh, &r, &s, &guides, None, &mut uses, watch)?;
    let Some(uv) = guided_map(&r, &r.tris, &s, &nat, &runs, &mut uses, Some(Squared { share: 1.0, bent: false }), SOLVER_STEPS, watch)? else {
        return Ok(guides);
    };
    // the walls the map took
    let taken_walls: Vec<Side> = walls.iter().zip(&uses).filter(|x| *x.1 == Use::Used).map(|x| *x.0).collect();
    let chains = lines(&r, &s, &uv, &taken_walls, watch)?;
    // of each way, the lines nearest the levels that split the map evenly, no two sharing a vertex
    let mut taken = [vec![false; r.points.len()], vec![false; r.points.len()]];
    let mut span = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
    for p in watch.watched(&uv) {
        for k in 0..2 {
            span[k] = [span[k][0].min(p[k]), span[k][1].max(p[k])];
        }
    }
    if held.set(vec_bytes(&heading) + vec_bytes(&corner) + vec_bytes(&taken[0]) * 2 + chains.iter().map(|x| vec_bytes(&x.verts)).sum::<usize>()) {
        watch.check()?;
    }
    watch.check()?;
    for i in 1..=minor {
        for way in [Way::U, Way::V] {
            let h = way.held();
            let [lo, hi] = span[h];
            let step = (hi - lo) / (minor + 1) as f64;
            let target = lo + step * i as f64;
            let free = |x: &&Chain| {
                x.way == way && (x.level - target).abs() < 0.5 * step && !x.verts.iter().any(|&v| taken[h].get(v as usize) == Some(&true))
            };
            let best = watch.watched(&chains).filter(free).min_by(|a, b| cmp_f64((a.level - target).abs(), (b.level - target).abs()));
            let Some(best) = best else { continue };
            for &v in watch.watched(&best.verts) {
                if let Some(t) = taken[h].get_mut(v as usize) {
                    *t = true;
                }
            }
            guides.push(Guide { way, points: watch.map(&best.verts, |&v| point(v)), jump: false, on: Vec::new() });
        }
    }
    watch.check()?;
    Ok(guides)
}

/// The edge lines of the region that run from a wall to the border again beside the walls of their way (see the
/// module), in the map `uv` the walls `walls` lay.
fn lines(r: &Region, s: &Shape, uv: &[[f64; 2]], walls: &[Side], watch: &Watch) -> Result<Vec<Chain>, Refused> {
    let nv = r.points.len();
    let Some(outer) = s.loops.first() else { return Err(Refused::Closed) };
    let m = outer.len();
    let walled: Vec<Option<Way>> = walls.iter().map(|w| Some(if w.side.is_multiple_of(2) { Way::U } else { Way::V })).collect();
    let mut held = watch.charge("a patch's edge lines");
    // each vertex's place on the outer border, its wall there (none at a wall's ends), and whether it is on a hole's
    let mut place = vec![NONE; nv];
    let mut side = vec![NONE; nv];
    let mut hole = vec![false; nv];
    for (i, &v) in watch.watched(outer.iter().enumerate()) {
        if let Some(p) = place.get_mut(v as usize) {
            *p = i as u32;
        }
    }
    for (k, w) in walls.iter().enumerate() {
        for d in watch.indices((w.to + m - w.from) % m).skip(1) {
            if let Some(x) = side.get_mut(outer[(w.from + d) % m] as usize) {
                *x = k as u32;
            }
        }
    }
    for lp in watch.watched(s.loops.iter().skip(1)) {
        for &v in watch.watched(lp) {
            if let Some(x) = hole.get_mut(v as usize) {
                *x = true;
            }
        }
    }
    watch.check()?;
    // each vertex's neighbours (the weights are sorted by vertex, then neighbour: each edge once a facet), and its normal
    let mut first = vec![0usize; nv + 1];
    let mut next: Vec<u32> = Vec::new();
    for &(i, j, _) in watch.watched(&s.weights) {
        // a hole's middle is no vertex of the region
        if i as usize >= nv || j as usize >= nv {
            continue;
        }
        if next.last() != Some(&j) || first.get(i as usize + 1) == Some(&0) {
            next.push(j);
        }
        if let Some(f) = first.get_mut(i as usize + 1) {
            *f = next.len();
        }
    }
    for i in watch.indices(nv) {
        first[i + 1] = first[i + 1].max(first[i]);
    }
    let mut normal = vec![[0.0; 3]; nv];
    for tri in watch.watched(&r.tris) {
        let [a, b, d] = tri.map(|v| r.points.get(v as usize).copied().unwrap_or_default());
        let n = cross(sub(b, a), sub(d, a));
        for &v in tri {
            if let Some(x) = normal.get_mut(v as usize) {
                *x = add(*x, n);
            }
        }
    }
    let mut stamp = vec![0usize; nv];
    let fixed = vec_bytes(&place) * 2 + vec_bytes(&hole) + vec_bytes(&first) + vec_bytes(&next) + vec_bytes(&normal) + vec_bytes(&stamp);
    if held.set(fixed) {
        watch.check()?;
    }
    watch.check()?;
    let mut span = [[f64::INFINITY, f64::NEG_INFINITY]; 2];
    for p in watch.watched(uv) {
        for k in 0..2 {
            span[k] = [span[k][0].min(p[k]), span[k][1].max(p[k])];
        }
    }
    // the turn from edge a-b on to edge b-d, within the surface at b
    let turn = |a: u32, b: u32, d: u32| {
        let n = normalize(normal[b as usize]);
        let flat = |x: V3| sub(x, scale(n, dot(x, n)));
        let (p, q) = (flat(sub(v_of(r, b), v_of(r, a))), flat(sub(v_of(r, d), v_of(r, b))));
        norm(cross(p, q)).atan2(dot(p, q))
    };
    let straight = STRAIGHT_MAX.to_radians();
    let mut out: Vec<Chain> = Vec::new();
    let mut id = 0usize;
    let mut bytes = 0usize;
    for (i, &start) in watch.watched(outer.iter().enumerate()) {
        let from = side[start as usize];
        // a line starts on a wall, and is of the other way
        let Some(Some(wall)) = walled.get(from as usize) else { continue };
        let way = if *wall == Way::U { Way::V } else { Way::U };
        let h = way.held();
        let around = |v: u32| next.get(first[v as usize]..first[v as usize + 1]).unwrap_or(&[]);
        // its first edge: the one most along its way in the map, not the border's own
        let beside = [outer[(i + 1) % m], outer[(i + m - 1) % m]];
        let slope = |v: u32| {
            let (p, q) = (uv[start as usize], uv[v as usize]);
            (q[h] - p[h]).abs() / (q[0] - p[0]).hypot(q[1] - p[1]).max(f64::MIN_POSITIVE)
        };
        let Some(&second) = around(start).iter().filter(|v| !beside.contains(v)).min_by(|&&a, &&b| cmp_f64(slope(a), slope(b))) else { continue };
        id += 1;
        stamp[start as usize] = id;
        let mut verts = vec![start, second];
        let (mut a, mut b) = (start, second);
        let mut ok = true;
        // on to the border: at each vertex the edge that turns least
        while place[b as usize] == NONE {
            if watch.ticks(1) {
                return Err(super::stopped(watch));
            }
            stamp[b as usize] = id;
            let best = around(b).iter().filter(|&&d| stamp[d as usize] != id).map(|&d| (turn(a, b, d), d)).min_by(|x, y| cmp_f64(x.0, y.0));
            match best {
                Some((t, d)) if t <= straight && !hole[b as usize] => {
                    verts.push(d);
                    (a, b) = (b, d);
                }
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        // it ends off its own wall, and off the walls of its own way
        let to = side[b as usize];
        if !ok || to == from || walled.get(to as usize) == Some(&Some(way)) {
            continue;
        }
        let level = verts.iter().map(|&v| uv[v as usize][h]).sum::<f64>() / verts.len() as f64;
        let stray = verts.iter().map(|&v| (uv[v as usize][h] - level).abs()).fold(0.0, f64::max);
        if !(stray <= PARALLEL * (span[h][1] - span[h][0])) {
            continue;
        }
        bytes += vec_bytes(&verts);
        out.push(Chain { way, level, verts });
        if held.set(fixed + bytes) {
            break;
        }
    }
    watch.check()?;
    Ok(out)
}

/// Vertex `v`'s point.
fn v_of(r: &Region, v: u32) -> V3 {
    r.points.get(v as usize).copied().unwrap_or_default()
}
