//! THE CLAIMS OF THE NG LOOP (painting::surfaces_ng, as each walk's region is added): a facet goes from a region to one
//! beside it whose surface curves more, where that surface is clearly the one it was cut from. Whichever walk comes first
//! takes what lies within the tolerance: a plane the first strips of the round it runs into, a cylinder those of the
//! sphere that ends it. The walks after see the facets where the claims left them.
//!
//! Curving more only lets a region claim (order_of: a plane, then a cylinder or a cone, then a sphere or a torus): a
//! surface with more freedom holds a strip of its neighbour as well. The facets nearer it are taken together, evened
//! out into whole strips (evened), and must all in all clearly be its own, or where the outlines are smoother for it, no farther from it than a fraction of the tolerance (theirs): on a noisy mesh, where the two
//! surfaces touch, one facet alone lies nearer the wrong one as often as not. A plane's own strip beside a round tangent
//! to it lies on the plane and faces as it does, so it stays. A region of too few facets to tell a surface by, a facet
//! alone above all, fits them perfectly whatever they are of: any region that tells its own may claim them, a plane too,
//! where they bend from it as its surface does (told). They go in connected parts, each only where the two regions'
//! outlines are together no rougher for it and the region it leaves stays in as many pieces. A facet only
//! ever goes to a surface that curves more, so the claims end. None goes to a torus that would come to a point on it
//! (pointed_ng.rs).

use super::super::geom::{norm, sub};
use super::super::hashing::HashSet;
use super::super::measurements::{corner_dist, face_angle};
use super::super::mesh::Mesh;
use super::super::steps::{Event, Given};
use super::super::surface::Kind;
use super::super::watch::{Error, Watch};
use super::bend_ng::{bend, side, turned_by_rounding};
use super::loop_ng::region_tol;
use super::outline_ng::roughness;
use super::pointed_ng::pointed_on;
use super::spread_ng::free_parameters;
use super::{BEND_MAX, Barriers, Region};

/// How many times as near facets must lie, on average, to the surface that claims them as to the one that has them: where
/// neither surface suits them, one a little better is no reason to move them.
const CLEARLY: f64 = 2.0;

/// How much farther from the surface that claims them facets may lie, on average, than from the one that has them, x the
/// mesh's tolerance, where the outlines are smoother for it.
const SLIGHTLY: f64 = 0.25;

/// How much rougher (of it, squared) two outlines may read for the arithmetic alone.
const ROUNDED: f64 = 1e-6;

/// Whether region `v` has the facets to tell its surface by: more than the numbers that fix one of its kind. One of fewer
/// (a facet alone, a plane) fits them whatever they were cut from, and how near they lie to it says nothing.
pub fn told(v: &Region) -> bool {
    v.support.len() > free_parameters(v.surface.kind())
}

/// How many ways region `v` is known to curve, and one more; 0: its facets do not tell (told). Only a region of a higher
/// order claims another's facets.
fn order_of(v: &Region) -> u8 {
    match v.surface.kind() {
        _ if !told(v) => 0,
        Kind::Plane => 1,
        Kind::Cylinder | Kind::Cone => 2,
        Kind::Sphere | Kind::Torus => 3,
    }
}

/// A facet that may change hands: the region that claims it, the one that has it, and the claimer's facet beside it.
#[derive(Clone, Copy, Debug)]
struct Asked {
    claimer: usize,
    was: usize,
    facet: usize,
    from: usize,
}

/// Which facets are asked for: those nearer the claimer, or all it may hold (of a region whose facets do not tell its
/// surface, those that bend as the claimer does: of_surface).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asks {
    Nearer,
    Held,
}

/// Whether region `claimer` may hold facet `t` beside its facet `from`: on its surface to its tolerance, on the side
/// `from` lies on, and the surface smooth there (pointed_on).
fn may_hold(t: usize, from: usize, claimer: &Region, mesh: &Mesh) -> bool {
    corner_dist(t, mesh, &claimer.surface) <= claimer.tol
        && side(t, mesh, &claimer.surface) * side(from, mesh, &claimer.surface) >= 0
        && !pointed_on(&claimer.surface, t, mesh)
}

/// Whether facet `t`, of a region that does not tell its surface (told), is of `claimer`'s: on it to the mesh's own
/// tolerance, on the side the claimer's facet `from` lies on, and bent from that as it is, or, `sides` of its own two or
/// more on the claimer's facets, a notch in it, bent smoothly. A needle's facing says nothing (needle): it may stand up on
/// the surface or lie folded over. The surface is smooth there, too (pointed_on).
fn of_surface(t: usize, from: usize, sides: usize, claimer: &Region, mesh: &Mesh) -> bool {
    let smooth = || mesh.adjacency[t].iter().any(|e| e.neighbor == from && e.angle <= BEND_MAX);
    corner_dist(t, mesh, &claimer.surface) <= mesh.exact()
        && !pointed_on(&claimer.surface, t, mesh)
        && (needle(t, mesh) || (smooth() && may_hold(t, from, claimer, mesh) && (sides >= 2 || bend(from, t, mesh, &claimer.surface).as_surface())))
}

/// Whether facet `t` is no higher than the mesh's tolerance, its corners as good as on a line: within it they may turn the
/// facet any way.
fn needle(t: usize, mesh: &Mesh) -> bool {
    let longest = (0..3).map(|k| norm(sub(mesh.corner(t, (k + 1) % 3), mesh.corner(t, k)))).fold(0.0, f64::max);
    2.0 * mesh.areas[t] <= longest * mesh.exact()
}

/// Whether facet `t` lies nearer `claimer` than `was`, by more than the mesh's rounding.
fn nearer(t: usize, claimer: &Region, was: &Region, mesh: &Mesh) -> bool {
    corner_dist(t, mesh, &claimer.surface) + mesh.rounding < corner_dist(t, mesh, &was.surface)
}

/// Whether the facets `part` are `claimer`'s rather than `was`'s, all taken together, as noise has some lie nearer the wrong
/// one of two surfaces that touch. On average CLEARLY nearer it by more than the mesh's rounding, and facing as it does
/// better, or as well as that rounding tells (a needle's facing says nothing, where its corners lie does). Where the
/// outlines are `smoother` for it, a smooth outline outranking a fraction of the tolerance, only not against it: no
/// farther from it than SLIGHTLY, and facing no worse than the rounding may turn them. From a region whose facets do not
/// tell its surface (told) all it asked for: they bend as its own surface does.
fn theirs(part: &[usize], claimer: &Region, was: &Region, smoother: bool, mesh: &Mesh, watch: &Watch) -> bool {
    if !told(was) {
        return true;
    }
    let mean = |of: &dyn Fn(usize) -> f64| watch.watched(part).map(|&t| of(t)).sum::<f64>() / part.len().max(1) as f64;
    let off = |v: &Region| mean(&|t| corner_dist(t, mesh, &v.surface));
    let faces = |v: &Region| mean(&|t| face_angle(t, mesh, &v.surface));
    let turned = mean(&|t| turned_by_rounding(t, mesh));
    if smoother {
        off(claimer) <= off(was) + SLIGHTLY * mesh.exact() && faces(claimer) <= faces(was) + turned
    } else {
        CLEARLY * off(claimer) + mesh.rounding < off(was) && faces(claimer) <= faces(was).max(turned)
    }
}

/// The facets `asked` of one region evened out, so that they go in whole strips: first those standing out alone into what
/// it keeps dropped (two sides on it), then what it keeps between them taken where the claimer may hold it (two sides on
/// them or the claimer's), then those standing out dropped again. Each facet is taken and dropped once at most in each.
fn evened(asked: &[usize], claimer: usize, was: usize, regions: &[Region], owner: &[usize], mesh: &Mesh, watch: &Watch) -> Vec<usize> {
    let mut going: HashSet<usize> = watch.watched(asked).copied().collect();
    let beside = |t: usize| mesh.adjacency[t].iter().filter(|e| e.angle <= BEND_MAX).map(|e| e.neighbor);
    let kept = |t: usize, going: &HashSet<usize>| beside(t).filter(|n| owner.get(*n) == Some(&was) && !going.contains(n)).count();
    let drop_teeth = |going: &mut HashSet<usize>, from: &[usize]| {
        let mut next = from.to_vec();
        while let Some(t) = next.pop() {
            if watch.ticks(1) {
                return;
            }
            if going.contains(&t) && kept(t, going) >= 2 {
                going.remove(&t);
                next.extend(beside(t).filter(|n| going.contains(n)));
            }
        }
    };
    drop_teeth(&mut going, asked);
    let mut all: Vec<usize> = watch.watched(asked).copied().filter(|t| going.contains(t)).collect();
    let mut next: Vec<usize> = watch.watched(&all).flat_map(|&t| beside(t)).collect();
    while let Some(t) = next.pop() {
        if watch.ticks(1) {
            break;
        }
        if owner.get(t) != Some(&was) || going.contains(&t) {
            continue;
        }
        let inside = |n: &usize| going.contains(n) || owner.get(*n) == Some(&claimer);
        let from = beside(t).find(inside);
        if beside(t).filter(inside).count() >= 2 && from.is_some_and(|from| may_hold(t, from, &regions[claimer], mesh)) {
            going.insert(t);
            all.push(t);
            next.extend(beside(t));
        }
    }
    drop_teeth(&mut going, &all);
    all.retain(|t| going.contains(t));
    all
}

/// A facet that changed hands: the region that claimed it and the one that had it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Claim {
    pub facet: usize,
    pub claimer: usize,
    pub was: usize,
}

/// The claims region `new`, just added, brings about: of it on the regions beside it that curve less, and on it of those
/// that curve more. `owner`: each facet's region, a number past the regions' for none; no facet in two regions. The
/// supports, the owners and the tolerances follow; a region left with no facet stays, empty. Returns the facets that went.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota.
pub fn claims(
    new: usize,
    regions: &mut [Region],
    owner: &mut [usize],
    barriers: Option<&Barriers>,
    mesh: &Mesh,
    watch: &Watch,
) -> Result<Vec<Claim>, Error> {
    let mut charge = watch.charge("the NG claims: the facets asked for, and the region they leave");
    let mut went: Vec<Claim> = Vec::new();
    // each facet goes once at most, so this ends
    let mut gone: HashSet<usize> = HashSet::default();
    // the facets whose edges are looked across: the new region's, then those claimed, which may lead on to more
    let mut next = vec![(new, regions.get(new).map_or(Vec::new(), |v| v.support.clone()))];
    while let Some((region, from)) = next.pop() {
        // those nearer the claimer first; then all it may hold beside them, where noise put a few among them nearer the other
        for asks in [Asks::Nearer, Asks::Held] {
            let mut wanted = wanted(region, &from, asks, regions, owner, barriers, mesh, watch);
            wanted.retain(|a| !gone.contains(&a.facet));
            let asked = (3 * wanted.len() + 2 * went.len()) * std::mem::size_of::<Asked>() + from.len() * std::mem::size_of::<usize>();
            charge.set(asked);
            watch.check()?;
            wanted.sort_unstable_by_key(|a| (a.claimer, a.was, a.facet));
            for pair in wanted.chunk_by(|a, b| (a.claimer, a.was) == (b.claimer, b.was)) {
                let Some(&Asked { claimer, was, .. }) = pair.first() else { continue };
                // those another has not claimed since
                let facets: Vec<usize> = watch.watched(pair).map(|a| a.facet).filter(|&t| owner.get(t) == Some(&was)).collect();
                let facets = evened(&facets, claimer, was, regions, owner, mesh, watch);
                for part in mesh.parts(&facets, watch) {
                    // the part's facets and those round its corners in their sets; the region's, and its pieces, told twice
                    charge.set(asked + (16 * part.len() + 6 * regions[was].support.len()) * std::mem::size_of::<usize>());
                    watch.check()?;
                    if !goes(&part, claimer, was, regions, owner, mesh, watch) {
                        continue;
                    }
                    watch.check()?;
                    for &t in watch.watched(&part) {
                        owner[t] = claimer;
                        gone.insert(t);
                        watch.record_step(|| Event::Given { region: claimer, facet: t, was: Some(was), how: Given::Claimed });
                    }
                    went.extend(watch.watched(&part).map(|&facet| Claim { facet, claimer, was }));
                    regions[was].support.retain(|&t| owner[t] == was);
                    regions[claimer].support.extend(&part);
                    regions[claimer].support.sort_unstable();
                    for r in [claimer, was] {
                        regions[r].tol = region_tol(&regions[r], mesh, watch);
                        super::surfaced(watch, Some(r), &regions[r], mesh);
                    }
                    next.push((claimer, part));
                }
            }
        }
    }
    watch.check()?;
    Ok(went)
}

/// The facets asked for across the edges of facets `from` of region `region`, by it and of it, each once by a region: from
/// those edges on, facet by facet, through the region that has them.
#[allow(clippy::too_many_arguments, reason = "the regions' state, asked of as it is")]
fn wanted(
    region: usize,
    from: &[usize],
    asks: Asks,
    regions: &[Region],
    owner: &[usize],
    barriers: Option<&Barriers>,
    mesh: &Mesh,
    watch: &Watch,
) -> Vec<Asked> {
    let order = |r: usize| regions.get(r).map(order_of);
    let shut = |t: usize, k: usize| barriers.is_some_and(|b| b.shut(t, k));
    let mut asked: Vec<Asked> = Vec::new();
    let ours = order(region);
    for &f in watch.watched(from).filter(|&&f| owner.get(f) == Some(&region)) {
        for (k, e) in mesh.adjacency[f].iter().enumerate() {
            let n = e.neighbor;
            let Some(&other) = owner.get(n).filter(|_| !shut(f, k)) else { continue };
            match order(other).cmp(&ours) {
                _ if other >= regions.len() => {}
                std::cmp::Ordering::Less => asked.push(Asked { claimer: region, was: other, facet: n, from: f }),
                std::cmp::Ordering::Greater => asked.push(Asked { claimer: other, was: region, facet: f, from: n }),
                std::cmp::Ordering::Equal => {}
            }
        }
    }
    // each by a region once; several may ask for one
    let mut taken: HashSet<(usize, usize)> = HashSet::default();
    let mut found = Vec::new();
    // the border's first, then those they lead to: `asked` grows as it is read, a facet at most once from each neighbour
    let mut at = 0;
    while let Some(&a) = asked.get(at) {
        if watch.ticks(1) {
            break;
        }
        at += 1;
        if taken.contains(&(a.facet, a.claimer)) {
            continue;
        }
        let (claimer, was) = (&regions[a.claimer], &regions[a.was]);
        let theirs = if told(was) {
            let smooth = mesh.adjacency[a.facet].iter().any(|e| e.neighbor == a.from && e.angle <= BEND_MAX);
            smooth && may_hold(a.facet, a.from, claimer, mesh) && (asks == Asks::Held || nearer(a.facet, claimer, was, mesh))
        } else {
            let sides = mesh.adjacency[a.facet].iter().map(|e| e.neighbor);
            let sides = sides.filter(|&n| owner.get(n) == Some(&a.claimer) || taken.contains(&(n, a.claimer))).count();
            of_surface(a.facet, a.from, sides, claimer, mesh)
        };
        if !theirs {
            continue;
        }
        taken.insert((a.facet, a.claimer));
        found.push(a);
        for (k, e) in mesh.adjacency[a.facet].iter().enumerate() {
            if !shut(a.facet, k) && owner.get(e.neighbor) == Some(&a.was) && !taken.contains(&(e.neighbor, a.claimer)) {
                asked.push(Asked { facet: e.neighbor, from: a.facet, ..a });
            }
        }
    }
    found
}

/// Whether `part`, connected facets of region `was`, goes to region `claimer`: the outlines of the two together no rougher
/// for it (outline_ng.rs: a strip that goes whole leaves them as they were, half of one zigzags), what is left of `was` in
/// no more pieces, and the part the claimer's: clearly, or where the outlines are smoother for it, not against it (theirs).
fn goes(part: &[usize], claimer: usize, was: usize, regions: &[Region], owner: &[usize], mesh: &Mesh, watch: &Watch) -> bool {
    let going: HashSet<usize> = watch.watched(part).copied().collect();
    // the outlines turn otherwise at the part's own corners alone: of the regions' facets those round them tell the
    // difference, the others' turns, and those where these are cut from the rest, the same before and after
    let round = round_corners(part, mesh, watch);
    let of = |r: usize| watch.watched(&round).copied().filter(move |&t| owner.get(t) == Some(&r));
    let rough = |tris: Vec<usize>| roughness(mesh, &tris, watch).degrees.powi(2);
    let before = rough(of(claimer).collect()) + rough(of(was).collect());
    let after = rough(of(claimer).chain(part.iter().copied()).collect()) + rough(of(was).filter(|t| !going.contains(t)).collect());
    let rounded = ROUNDED * before.max(1.0);
    let smoother = after < before - rounded;
    if after > before + rounded || !theirs(part, &regions[claimer], &regions[was], smoother, mesh, watch) {
        return false;
    }
    let had = &regions[was].support;
    let left: Vec<usize> = watch.watched(had).copied().filter(|t| !going.contains(t)).collect();
    left.is_empty() || mesh.parts(&left, watch).len() <= mesh.parts(had, watch).len()
}

/// The facets that meet the corners of `part`, its own among them, each once: round each corner from facet to facet.
fn round_corners(part: &[usize], mesh: &Mesh, watch: &Watch) -> Vec<usize> {
    let mut found: HashSet<usize> = HashSet::default();
    let mut round = Vec::new();
    // the facets' corners reached (3 x a facet + which), each once however many of the part's facets meet there
    let mut reached: HashSet<usize> = HashSet::default();
    let mut next: Vec<usize> = Vec::new();
    for first in watch.watched(part).flat_map(|&t| 3 * t..3 * t + 3) {
        next.push(first);
        while let Some(c) = next.pop() {
            if watch.ticks(1) {
                return round;
            }
            if !reached.insert(c) {
                continue;
            }
            let (t, at) = (c / 3, mesh.corner(c / 3, c % 3));
            if found.insert(t) {
                round.push(t);
            }
            for e in &mesh.adjacency[t] {
                next.extend((0..3).filter(|&k| mesh.corner(e.neighbor, k) == at).map(|k| 3 * e.neighbor + k));
            }
        }
    }
    round
}

#[cfg(test)]
mod tests {
    use super::super::super::geom::V3;
    use super::super::super::surface::Surface;
    use super::*;

    const CYLINDER: Surface = Surface::Cylinder { point: [0.0, 0.0, 10.0], axis: [0.0, 1.0, 0.0], radius: 10.0 };
    const PLANE: Surface = Surface::Plane { origin: [0.0; 3], normal: [0.0, 0.0, 1.0] };
    /// The plane's strips and the round's, two facets each, and the angle of a chord (degrees).
    const FLAT: usize = 4;
    const ROUND: usize = 12;
    const CHORD: f64 = 3.0;

    /// A plane running into a round tangent to it, the plane's strips as wide as the round's chords.
    fn mesh() -> Mesh {
        let at = |k: usize| {
            let k = k as f64 - FLAT as f64;
            if k <= 0.0 {
                (k * 10.0 * CHORD.to_radians(), 0.0)
            } else {
                let a = (k * CHORD).to_radians();
                (10.0 * a.sin(), 10.0 - 10.0 * a.cos())
            }
        };
        let mut soup: Vec<[V3; 3]> = Vec::new();
        for k in 0..FLAT + ROUND {
            let ((x, z), (u, w)) = (at(k), at(k + 1));
            let [a, b, c, d] = [[x, 0.0, z], [u, 0.0, w], [u, 8.0, w], [x, 8.0, z]];
            soup.push([a, b, c]);
            soup.push([a, c, d]);
        }
        Mesh::new(soup.concat().concat()).unwrap()
    }

    /// The plane's region of the first `held` facets and the round's of the rest.
    fn two(held: usize, m: &Mesh) -> [Region; 2] {
        let region = |surface, support| Region { surface, support, tol: 0.2, kept: false, cloud: Vec::new() };
        [region(PLANE, (0..held).collect()), region(CYLINDER, (held..m.count).collect())]
    }

    /// The claims with the first `held` strips the plane's and the rest the round's, the last of them (`new`) just added:
    /// the plane's facets and the round's after.
    fn after(held: usize, new: usize) -> [Vec<usize>; 2] {
        let m = mesh();
        let mut regions = two(2 * held, &m);
        let mut owner: Vec<usize> = (0..m.count).map(|t| usize::from(t >= 2 * held)).collect();
        let went = claims(new, &mut regions, &mut owner, None, &m, &Watch::none()).unwrap();
        assert_eq!(went.len(), regions[1].support.len() + 2 * held - m.count);
        for (r, v) in regions.iter().enumerate() {
            assert!(v.support.is_sorted() && v.support.iter().all(|&t| owner[t] == r), "region {r}");
        }
        regions.map(|v| v.support)
    }

    /// The strips of a round a plane took go back to it, whichever of the two came last; the plane keeps its own.
    #[test]
    fn a_round_claims_its_strips_from_the_plane_beside_it() {
        let own = [(0..2 * FLAT).collect::<Vec<_>>(), (2 * FLAT..2 * (FLAT + ROUND)).collect()];
        for new in [0, 1] {
            for held in FLAT..FLAT + 4 {
                assert_eq!(after(held, new), own, "{held} strips the plane's, {new} last");
            }
        }
    }

    /// Noise leaves holes in what lies nearer the claimer, and single facets beyond it: the strips go whole.
    #[test]
    fn what_goes_is_evened_out_into_strips() {
        let m = mesh();
        let held = 2 * FLAT + 6;
        let owner: Vec<usize> = (0..m.count).map(|t| usize::from(t >= held)).collect();
        let regions = two(held, &m);
        let even = |asked: &[usize]| {
            let mut all = evened(asked, 1, 0, &regions, &owner, &m, &Watch::none());
            all.sort_unstable();
            all
        };
        let strips: Vec<usize> = (2 * FLAT..held).collect();
        assert_eq!(even(&strips), strips);
        // in the first strip there is no hole: the mesh is a strip wide, so its facets lie along the plane's own
        for hole in &strips[2..] {
            let asked: Vec<usize> = strips.iter().copied().filter(|t| t != hole).collect();
            assert_eq!(even(&asked), strips, "without {hole}");
        }
        // one alone, among the plane's
        assert_eq!(even(&[2]), Vec::<usize>::new());
    }

    /// Half a strip, one facet of its two, does not go: the border would run along its diagonal, zigzag.
    #[test]
    fn half_a_strip_stays() {
        let m = mesh();
        let held = 2 * FLAT + 4;
        let owner: Vec<usize> = (0..m.count).map(|t| usize::from(t >= held)).collect();
        let regions = two(held, &m);
        let goes = |part: &[usize]| goes(part, 1, 0, &regions, &owner, &m, &Watch::none());
        assert!(goes(&[held - 2, held - 1]));
        for t in [held - 2, held - 1] {
            assert!(!goes(&[t]), "facet {t} alone");
        }
    }

    /// A facet of a round's painted alone, a plane it lies on perfectly, goes to the round; one standing up from it stays.
    #[test]
    fn a_facet_alone_goes_to_the_surface_it_bends_as() {
        let m = mesh();
        let alone = 2 * FLAT + 9;
        let own = |v: &[usize]| Region {
            surface: Surface::Plane { origin: m.centroids[v[0]], normal: m.normals[v[0]] },
            support: v.to_vec(),
            tol: m.exact(),
            kept: false,
            cloud: Vec::new(),
        };
        let [plane, mut round] = two(2 * FLAT, &m);
        round.support.retain(|&t| t != alone);
        for new in 0..3 {
            let mut regions = [plane.clone(), round.clone(), own(&[alone])];
            let mut owner: Vec<usize> = (0..m.count).map(|t| if t == alone { 2 } else { usize::from(t >= 2 * FLAT) }).collect();
            claims(new, &mut regions, &mut owner, None, &m, &Watch::none()).unwrap();
            assert_eq!(regions[2].support.is_empty(), new != 0, "{new} last");
        }
    }

    /// Facets each painted alone, one beyond the other: each leads the round on to the next.
    #[test]
    fn facets_alone_go_one_after_another() {
        let m = mesh();
        let from = m.count - 6;
        let [plane, mut round] = two(2 * FLAT, &m);
        round.support.retain(|&t| t < from);
        let mut regions = vec![plane, round];
        let mut owner: Vec<usize> = (0..m.count).map(|t| usize::from(t >= 2 * FLAT)).collect();
        for t in from..m.count {
            owner[t] = regions.len();
            let surface = Surface::Plane { origin: m.centroids[t], normal: m.normals[t] };
            regions.push(Region { surface, support: vec![t], tol: m.exact(), kept: false, cloud: Vec::new() });
        }
        let went = claims(1, &mut regions, &mut owner, None, &m, &Watch::none()).unwrap();
        assert_eq!((went.len(), regions[1].support.len()), (6, m.count - 2 * FLAT));
    }

    /// A facet standing up on a plane is its own, unless it is no higher than the tolerance: then its facing says nothing.
    #[test]
    fn a_needle_goes_however_it_stands() {
        for (high, goes) in [(1e-5, true), (1.0, false)] {
            let corners: [[V3; 3]; 2] = [[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [5.0, 8.0, 0.0]], [[10.0, 0.0, 0.0], [0.0, 0.0, 0.0], [5.0, 0.0, high]]];
            let m = Mesh::new(corners.concat().concat()).unwrap();
            let plane = Region { surface: PLANE, support: vec![0], tol: m.exact(), kept: false, cloud: Vec::new() };
            assert_eq!((needle(1, &m), of_surface(1, 0, 1, &plane, &m)), (goes, goes), "{high} high");
        }
    }

    /// A plane's strips the round took stay with it: only the surface that curves more claims.
    #[test]
    fn a_plane_claims_nothing() {
        assert_eq!(after(FLAT - 1, 0)[0].len(), 2 * (FLAT - 1));
    }
}
