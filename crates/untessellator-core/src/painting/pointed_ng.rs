//! THE TORI THAT COME TO A POINT, in the NG loop (painting::surfaces_ng), once every facet has a region. A torus whose tube
//! is wider than the circle it is carried round runs through itself on its axis. Where a round wall runs on into a flat
//! one, the corners of both may lie on such a torus, and its axis then runs right through the flat wall's facets: no face
//! is smooth there. During the loop one may win a walk all the same, as another region often takes its facets later. One
//! that still has facets round its point at the end is no face, and from then on none wins a walk; none takes such a facet
//! from another region, ever (retake_ng, claim_ng).
//!
//! A face that does come to a point, a nose turned from an arc or a dimple, has its facets run out from a corner there, the
//! edges as steep as the torus is: that is no such facet. One meshed with no corner at its point, a facet across it, reads
//! as these do, as nothing tells the two apart there.
//!
//! Where one cylinder or one sphere holds every facet of it, that is their surface. They are not walked again then: a walk
//! begun anew might take facets of the regions beside, which are right as they are. Only those that lie on it far closer
//! than on their own region's surface go to it, as to any region just added (retake_ng). Where none holds them all, they
//! are open again, and the walks from them let no such torus compete.
//!
//! One that runs through itself and holds no facet over its point may be a face, a ring of a dimple. Where it stops short
//! of such a facet right beside its own, it may also be a round wall that could not take that one. Where one cylinder or
//! one sphere holds every facet of it about as closely as it does, and that one too, that is their surface, and takes back
//! what it lost; else it stays: the round corner of three fillets ends there, and the facet beside is a fillet's.

use super::super::geom::{V3, cross, dot, norm, perp, sub};
use super::super::measurements::{corner_dist, worst_distance};
use super::super::mesh::{Edge, Mesh};
use super::super::steps::Event;
use super::super::surface::Surface;
use super::super::watch::{Error, Watch};
use super::claim_ng::told;
use super::explore_ng::ExplorerNg;
use super::loop_ng::tol_of;
use super::proof_ng::along_miss;
use super::retake_ng::{AS_CLOSE, retake};
use super::{BEND_MAX, FaceTol, Region};

/// What became of the tori that came to a point among their facets, or stopped short of it on a round wall: how many there
/// were, how many of them were read as a cylinder or a sphere, the facets that went to one of these from a region that fits
/// looser, and the facets open again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Smoothed {
    pub found: usize,
    pub read: usize,
    pub went: usize,
    pub opened: usize,
}

/// Whether `s` runs through itself: a torus whose tube is wider than the circle it is carried round, on its axis.
fn through_itself(s: &Surface) -> bool {
    matches!(*s, Surface::Torus { major, minor, .. } if minor > major)
}

/// Whether `s` comes to a point on one of the facets `tris` ([`pointed_on`]).
pub(super) fn pointed(s: &Surface, tris: &[usize], mesh: &Mesh, watch: &Watch) -> bool {
    watch.watched(tris).any(|&t| pointed_on(s, t, mesh))
}

/// Whether `s` comes to a point on facet `t`, which does not: a torus whose tube is wider than the circle it is carried
/// round runs through itself on its axis, and the axis runs through the facet. No face is smooth there: the facet is of
/// another surface, a sphere or a flat end, that the torus lies near all round the point. Unless it has a corner at the
/// point and its edges run out from there about as steeply as the torus does ([`runs_out`]).
pub(super) fn pointed_on(s: &Surface, t: usize, mesh: &Mesh) -> bool {
    let Surface::Torus { axis, center, major, minor } = *s else { return false };
    if minor <= major {
        return false;
    }
    let x = perp(axis);
    let y = cross(axis, x);
    let [a, b, c] = [0, 1, 2].map(|k| {
        let d = sub(mesh.corner(t, k), center);
        [dot(d, x), dot(d, y)]
    });
    let turn = |p: [f64; 2], q: [f64; 2]| p[0] * q[1] - p[1] * q[0];
    let round = [turn(a, b), turn(b, c), turn(c, a)];
    // on a line through the axis as it is seen: it holds no point of the axis inside
    let over = round.iter().any(|&v| v != 0.0) && (round.iter().all(|&v| v >= 0.0) || round.iter().all(|&v| v <= 0.0));
    let at_point = || [a, b, c].iter().position(|p| p[0].hypot(p[1]) <= mesh.exact());
    over && !at_point().is_some_and(|k| runs_out(t, k, axis, major / minor, mesh))
}

/// Whether both edges of facet `t` from its corner `k`, at the point of a torus round `axis`, run out from there to one
/// side about as steeply as the torus does, `steep` the sine of how steep that is: each nearer that than to a flat end,
/// which has no slope, and no more than as far past it. Round the pole of a sphere that a torus lies near they slope by
/// their chords alone, far more than it does at its point, all but flat. On a round wall one runs along it, with no slope,
/// though the facet itself leans as its chord does.
fn runs_out(t: usize, k: usize, axis: V3, steep: f64, mesh: &Mesh) -> bool {
    let steep = steep.clamp(0.0, 1.0).asin();
    let [one, other] = [1, 2].map(|j| {
        let edge = sub(mesh.corner(t, (k + j) % 3), mesh.corner(t, k));
        dot(edge, axis).atan2(norm(cross(edge, axis)))
    });
    let as_steep = |slope: f64| (slope.abs() - steep).abs() < 0.5 * steep;
    as_steep(one) && as_steep(other) && one.is_sign_positive() == other.is_sign_positive()
}

/// The regions that are tori with a point among their own facets read as the surface that holds them, or opened again, and
/// those that stop right beside it read as the surface that holds them as closely (the top of this file). The supports, the
/// owners, the tolerances and `fits` follow; a region left with no facet stays, empty. `fits` and `opened`: as [`retake`]
/// asks for them.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::OverQuota past its memory quota.
#[allow(clippy::too_many_arguments, reason = "the loop's state, changed as it is")]
pub(super) fn smoothed(
    regions: &mut [Region],
    fits: &mut [f64],
    owner: &mut [usize],
    opened: &mut [bool],
    explorer: &ExplorerNg,
    mesh: &Mesh,
    face_tol: FaceTol,
    watch: &Watch,
) -> Result<Smoothed, Error> {
    let mut all = Smoothed::default();
    for r in 0..regions.len() {
        let Some(v) = regions.get_mut(r).filter(|v| through_itself(&v.surface)) else { continue };
        let over = pointed(&v.surface, &v.support, mesh, watch);
        // the facets right beside its own that it would come to a point on
        let over_one = |e: &&Edge| e.neighbor < mesh.count && e.angle <= BEND_MAX && pointed_on(&v.surface, e.neighbor, mesh);
        let missed = || watch.watched(&v.support).flat_map(|&f| mesh.adjacency[f].iter().filter(over_one)).map(|e| e.neighbor);
        if !over && missed().next().is_none() {
            continue;
        }
        let farthest = |s: &Surface| worst_distance(&v.support, mesh, s, f64::INFINITY, watch);
        // (nearer than the mesh's rounding nothing is known)
        let as_close = |s: &Surface| {
            let near = AS_CLOSE * farthest(&v.surface).max(mesh.rounding);
            farthest(s) <= near && missed().any(|t| corner_dist(t, mesh, s) <= near)
        };
        let read = explorer.smooth_over(&v.support, mesh, owner, face_tol, watch).filter(|s| over || as_close(s));
        watch.check()?;
        all.found += usize::from(over || read.is_some());
        let Some(surface) = read else {
            if !over {
                continue;
            }
            all.opened += v.support.len();
            for t in watch.watched(std::mem::take(&mut v.support)) {
                owner[t] = usize::MAX;
                watch.record_step(|| Event::Released { region: r, facet: t });
            }
            continue;
        };
        all.read += 1;
        let worst = worst_distance(&v.support, mesh, &surface, f64::INFINITY, watch);
        (v.surface, v.tol) = (surface, tol_of(worst, mesh));
        super::surfaced(watch, Some(r), v, mesh);
        // nearer than the mesh's rounding nothing is known
        let fit = worst.max(mesh.rounding);
        if let Some(f) = fits.get_mut(r) {
            *f = fit;
        }
        if halved(r, regions, fit, owner, explorer, mesh, face_tol, watch) {
            continue;
        }
        let back = retake(r, regions, fits, owner, opened, explorer.barriers, mesh, face_tol, watch)?;
        all.went += back.went;
        all.opened += back.opened;
    }
    watch.check()?;
    Ok(all)
}

/// Whether a region beside region `r` has its very surface: of the same kind, its facets smoothly beside theirs, and holding
/// every one of them about as closely as their own surface does (`fit`, its farthest corner). The two are parts of one
/// face, and what one took of the other would only move the cut between them.
#[allow(clippy::too_many_arguments, reason = "the loop's state, as it is")]
fn halved(r: usize, regions: &[Region], fit: f64, owner: &[usize], explorer: &ExplorerNg, mesh: &Mesh, face_tol: FaceTol, watch: &Watch) -> bool {
    let Some(v) = regions.get(r) else { return false };
    let mut beside: Vec<usize> = Vec::new();
    for &f in watch.watched(&v.support) {
        for (k, e) in mesh.adjacency[f].iter().enumerate() {
            let Some(&n) = owner.get(e.neighbor) else { continue };
            let alike = || regions.get(n).is_some_and(|n| n.surface.kind() == v.surface.kind() && told(n));
            if n != r && e.angle <= BEND_MAX && alike() && !explorer.barriers.is_some_and(|b| b.shut(f, k)) {
                beside.push(n);
            }
        }
    }
    beside.sort_unstable();
    beside.dedup();
    let mut charge = watch.charge("the NG loop's tori with a point: the regions beside one");
    charge.set(beside.capacity() * size_of::<usize>());
    beside.into_iter().any(|n| {
        let s = &regions[n].surface;
        watch.watched(&v.support).all(|&t| corner_dist(t, mesh, s) <= AS_CLOSE * fit && along_miss(t, mesh, s, mesh.exact(), face_tol).is_none())
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::super::surface::Kind;
    use super::super::claim_ng::claims;
    use super::*;

    /// The corners round a ring of [`end_over_the_point`].
    const AROUND: usize = 23;

    /// A torus that comes to a point, and a mesh with every corner on it: a flat end across the point, its rim as high as
    /// that, and rings on from there. With it how many facets the end has, the first ones.
    pub(in super::super) fn end_over_the_point() -> (Surface, Mesh, usize) {
        let torus = Surface::Torus { axis: [0.0, 0.0, 1.0], center: [0.0; 3], major: 0.5, minor: 10.0 };
        let at = |ring: usize, k: usize| {
            let (out, up) = ((0.05f64).asin() + (3.0 * ring as f64).to_radians()).sin_cos();
            let (y, x) = (std::f64::consts::TAU * (k % AROUND) as f64 / AROUND as f64).sin_cos();
            let r = 0.5 + 10.0 * out;
            [r * x, r * y, 10.0 * up]
        };
        let mut soup: Vec<[V3; 3]> = (1..AROUND - 1).map(|k| [at(0, 0), at(0, k), at(0, k + 1)]).collect();
        let end = soup.len();
        for ring in 0..6 {
            for k in 0..AROUND {
                soup.push([at(ring, k), at(ring + 1, k), at(ring + 1, k + 1)]);
                soup.push([at(ring, k), at(ring + 1, k + 1), at(ring, k + 1)]);
            }
        }
        (torus, Mesh::new(soup.concat().concat()).expect("a mesh"), end)
    }

    /// A torus whose tube is wider than its circle comes to a point where the axis runs through its facets, either way
    /// round, and where it meets a corner of theirs; not on facets beside the axis, and a ring never.
    #[test]
    fn a_torus_through_itself_is_pointed_on_its_axis() {
        // facets a little above the point, round the axis: one over it, one with a corner on it, one beside it
        let over = [[-1.0, -1.0, 3.0], [1.0, -1.0, 3.0], [0.0, 1.0, 3.0]];
        let at = [[0.0, 0.0, 3.0], [1.0, -1.0, 3.0], [1.0, 1.0, 3.0]];
        let beside = [[1.0, -1.0, 3.0], [3.0, 0.0, 3.0], [1.0, 1.0, 3.0]];
        let back = [over[0], over[2], over[1]];
        let mesh = Mesh::new([over, at, beside, back].as_flattened().as_flattened().to_vec()).expect("a mesh");
        let torus = |major: f64| Surface::Torus { axis: [0.0, 0.0, 1.0], center: [0.0; 3], major, minor: 3.0 };
        let on = |s: &Surface, tris: &[usize]| pointed(s, tris, &mesh, &Watch::none());
        for major in [0.1, 2.0] {
            for (tris, is) in [(vec![0], true), (vec![1], true), (vec![2], false), (vec![3], true), (vec![2, 0], true), (vec![], false)] {
                assert_eq!(on(&torus(major), &tris), is, "{major}, {tris:?}");
            }
        }
        assert!(!on(&torus(4.0), &[0, 1, 2, 3]));
        assert!(!on(&Surface::Sphere { center: [0.0; 3], radius: 3.0 }, &[0]));
    }

    /// A torus comes to a point on the one facet of a flat end that its axis runs through, though every corner lies on it:
    /// as it takes the round beside from a region that fits looser, and as it claims the end from a plane that lies worse on
    /// it, that facet stays. A retaking and a claim ask so whenever they come, after the tori with a point are read again too.
    #[test]
    fn no_torus_takes_the_facet_it_comes_to_a_point_on() {
        let (torus, mesh, end) = end_over_the_point();
        let over = (0..mesh.count).filter(|&t| pointed_on(&torus, t, &mesh)).collect::<Vec<_>>();
        assert!(over.len() == 1 && over[0] < end, "{over:?}");
        let loose = Surface::Sphere { center: [0.0, 0.0, 0.3], radius: 9.7 };
        let (y, z) = (0.07f64).sin_cos();
        let flat = Surface::Plane { origin: [0.0, 0.0, mesh.corner(0, 0)[2] - 0.02], normal: [0.0, y, z] };
        // the loose region holds the end and the ring beside it, the plane the end alone
        for (other, held, fit) in [(loose, end + 2 * AROUND, 0.1), (flat, end, 1e-9)] {
            for new in [0, 1] {
                let region = |surface, support| Region { surface, support, tol: 0.1, kept: false, cloud: Vec::new() };
                let mut regions = [region(torus, (held..mesh.count).collect()), region(other, (0..held).collect())];
                let mut owner: Vec<usize> = (0..mesh.count).map(|t| usize::from(t < held)).collect();
                let none = Watch::none();
                let went = if other.kind() == Kind::Sphere {
                    // (opened before, so what is left stays; the end's long edges cut across where the torus sinks)
                    let (mut opened, face_tol) = (vec![true; mesh.count], FaceTol::Within(0.1));
                    retake(new, &mut regions, &[1e-9, fit], &mut owner, &mut opened, None, &mesh, face_tol, &none).expect("not stopped").went
                } else {
                    claims(new, &mut regions, &mut owner, None, &mesh, &none).expect("not stopped").len()
                };
                // (of the end, which its plane tells by itself, none goes: a hole left for that facet alone has a rough outline)
                let left = if other.kind() == Kind::Sphere { over.clone() } else { (0..held).collect() };
                assert_eq!((went, regions[1].support.clone()), (held - left.len(), left), "{:?}, {new} last", other.kind());
            }
        }
    }

    /// A nose turned from an arc comes to a real point, its edges run out from a corner there as steeply as the torus does:
    /// that is no such facet. Those round the pole of a sphere the torus lies near are, and those round a corner of a round
    /// wall, though each of these leans as steeply as it does.
    #[test]
    fn a_torus_is_not_pointed_on_a_face_that_comes_to_its_point() {
        const AROUND: usize = 24;
        for (major, step) in [(2.0, 5.0), (6.0, 5.0), (9.0, 5.0), (2.0, 8.0)] {
            let s = Surface::Torus { axis: [0.0, 0.0, 1.0], center: [0.0; 3], major, minor: 10.0 };
            // from the point on, outward and up over the tube (a dimple), and inward and down (a nose)
            for turn in [step, -step] {
                let at = |ring: usize, k: usize| {
                    let (out, up) = ((-major / 10.0).asin() + (turn * ring as f64).to_radians()).sin_cos();
                    let (y, x) = (std::f64::consts::TAU * k as f64 / AROUND as f64).sin_cos();
                    let r = if ring == 0 { 0.0 } else { major + 10.0 * out };
                    [r * x, r * y, 10.0 * up]
                };
                let fan = |on: &dyn Fn(usize, usize) -> V3| {
                    let facets = (0..AROUND).flat_map(|k| [on(0, 0), on(1, k), on(1, k + 1)]);
                    Mesh::new(facets.collect::<Vec<_>>().concat()).expect("a mesh")
                };
                let all: Vec<usize> = (0..AROUND).collect();
                let point = fan(&at);
                assert!(!pointed(&s, &all, &point, &Watch::none()), "{major}, {turn}");
                // the same rim round the pole of a sphere that touches the flat there, a hundredth as steep
                let pole = fan(&|ring, k| {
                    let p = at(ring, k);
                    [p[0], p[1], at(0, 0)[2] + 0.01 * (p[2] - at(0, 0)[2])]
                });
                assert!(pointed(&s, &all, &pole, &Watch::none()), "{major}, {turn}");
            }
            // a strip of a round wall, a corner at the point: it leans as the torus does there, its edge along the wall not
            let down = -(major / 10.0).asin().tan();
            let strip = Mesh::new([[0.0; 3], [1.0, 0.0, down], [0.0, 3.0, 0.0]].concat()).expect("a mesh");
            assert!(pointed(&s, &[0], &strip, &Watch::none()), "{major}");
        }
    }

    /// The strips of a round wall of radius 10, two facets each and 3 degrees wide, and the flat one it runs on into.
    const ROUND: usize = 16;
    const FLAT: usize = 4;
    const WALL: Surface = Surface::Cylinder { point: [0.0; 3], axis: [0.0, 1.0, 0.0], radius: 10.0 };
    /// A wall beside it that fits looser: on the strips it holds, but for 0.01.
    const LOOSE: Surface = Surface::Cylinder { point: [0.0, 0.0, 0.01], axis: [0.0, 1.0, 0.0], radius: 10.0 };

    /// A chord there sags 0.0034, which a fit holds at the tolerance set here (SHORT_REACH times that): only a face tolerance
    /// given tells it is too far.
    fn walls() -> Mesh {
        let at = |k: usize| {
            let a = (3.0 * k.min(ROUND) as f64).to_radians();
            let on = 10.0 * 3f64.to_radians() * k.saturating_sub(ROUND) as f64;
            (10.0 * a.sin() + on * a.cos(), 10.0 * a.cos() - on * a.sin())
        };
        let mut soup = Vec::new();
        for k in 0..ROUND + FLAT {
            let ((x, z), (u, w)) = (at(k), at(k + 1));
            let [a, b, c, d] = [[x, 0.0, z], [u, 0.0, w], [u, 4.0, w], [x, 4.0, z]];
            soup.extend([a, b, c, a, c, d]);
        }
        let mut mesh = Mesh::new(soup.concat()).expect("a mesh");
        mesh.set_tolerance(0.0015).expect("a tolerance");
        mesh
    }

    /// What becomes of strips `from` to `to`, held by a torus whose axis runs through one of them, with the strips before
    /// them in a region of `beside` and no others in any: the two regions, and what was told.
    fn after(beside: Surface, from: usize, to: usize, face_tol: FaceTol) -> ([Region; 2], Smoothed) {
        after_short(beside, (from, to), 0, face_tol)
    }

    /// [`after`], the facet the axis runs through with the strips before, and those less than `short` on from it.
    fn after_short(beside: Surface, (from, to): (usize, usize), short: usize, face_tol: FaceTol) -> ([Region; 2], Smoothed) {
        let mesh = walls();
        // the axis through the middle of a facet of the strip halfway
        let through = mesh.centroids[from + to];
        let out = [through[0], 0.0, through[2]];
        let axis = out.map(|v| v / out[0].hypot(out[2]));
        let torus = Surface::Torus { axis, center: [0.0, through[1], 0.0], major: 0.001, minor: 10.0 };
        let region = |surface, support: Vec<usize>| Region { surface, support, tol: 0.1, kept: false, cloud: Vec::new() };
        let (before, held) = (0..2 * to).partition(|&t| t < 2 * from || t.abs_diff(from + to) < short);
        let mut regions = [region(beside, before), region(torus, held)];
        let mut owner = vec![usize::MAX; mesh.count];
        for (r, v) in regions.iter().enumerate() {
            v.support.iter().for_each(|&t| owner[t] = r);
        }
        let (mut fits, mut opened) = ([0.01, 0.01], vec![false; mesh.count]);
        let (explorer, none) = (ExplorerNg::default(), Watch::none());
        let told = smoothed(&mut regions, &mut fits, &mut owner, &mut opened, &explorer, &mesh, face_tol, &none).expect("not stopped");
        for (r, v) in regions.iter().enumerate() {
            assert!(v.support.is_sorted() && v.support.iter().all(|&t| owner[t] == r), "region {r}");
        }
        let held: usize = regions.iter().map(|v| v.support.len()).sum();
        assert_eq!(owner.iter().filter(|&&r| r != usize::MAX).count(), held);
        (regions, told)
    }

    /// Facets all on one cylinder are read as that, and stay one region; the part of the same wall beside them loses
    /// none, however loosely its region fits. Not where their chords sag farther off it than a face tolerance given allows:
    /// no walk reads that surface there either.
    #[test]
    fn a_torus_on_a_round_wall_alone_is_the_wall() {
        let (_, told) = after(WALL, 8, ROUND, FaceTol::Within(0.003));
        assert_eq!(told, Smoothed { found: 1, read: 0, went: 0, opened: 16 });
        let (_, told) = after(WALL, 8, ROUND, FaceTol::Within(0.004));
        assert_eq!(told, Smoothed { found: 1, read: 1, went: 0, opened: 0 });
        let ([beside, wall], told) = after(WALL, 8, ROUND, FaceTol::Chord);
        assert_eq!(told, Smoothed { found: 1, read: 1, went: 0, opened: 0 });
        assert_eq!((beside.support.len(), wall.support.len()), (16, 16));
        let Surface::Cylinder { axis, radius, .. } = wall.surface else { panic!("{:?}", wall.surface) };
        assert!(axis[1].abs() > 1.0 - 1e-9 && (radius - 10.0).abs() < 1e-6, "{axis:?}, {radius}");
    }

    /// The wall found takes the facets that lie on it of a region beside that fits them looser.
    #[test]
    fn the_wall_found_takes_what_lies_on_it_from_a_looser_region() {
        let ([beside, wall], told) = after(LOOSE, 2, ROUND, FaceTol::Chord);
        assert_eq!(told, Smoothed { found: 1, read: 1, went: 4, opened: 0 });
        assert_eq!((beside.support.len(), wall.support.len()), (0, 2 * ROUND));
    }

    /// A torus that stops short of its point on a round wall, the facet there with a looser region, is the wall too, and it
    /// takes that facet with the others. Where no cylinder and no sphere holds its facets, or none of them lies beside that
    /// facet, it may be a face: it stays.
    #[test]
    fn a_torus_that_stops_short_of_its_point_on_a_round_wall_is_the_wall() {
        let ([beside, wall], told) = after_short(LOOSE, (2, ROUND), 1, FaceTol::Chord);
        assert_eq!(told, Smoothed { found: 1, read: 1, went: 5, opened: 0 });
        assert_eq!((beside.support.len(), wall.support.len(), wall.surface.kind()), (0, 2 * ROUND, Kind::Cylinder));
        for (beside, from, to, short) in [(WALL, 4, ROUND + FLAT, 1), (LOOSE, 2, ROUND, 4)] {
            let ([beside, torus], told) = after_short(beside, (from, to), short, FaceTol::Chord);
            assert_eq!(told, Smoothed::default());
            let lost = 2 * short - 1;
            assert_eq!((beside.support.len(), torus.support.len(), torus.surface.kind()), (2 * from + lost, 2 * (to - from) - lost, Kind::Torus));
        }
    }

    /// Nor is one a sphere that holds its facets within the tolerance, but not as closely as it does.
    #[test]
    fn a_torus_that_stops_short_of_its_point_stays_where_it_holds_closer() {
        let (torus, mut mesh, end) = end_over_the_point();
        mesh.set_tolerance(0.05).expect("a tolerance");
        let (explorer, none, rings) = (ExplorerNg::default(), Watch::none(), (end..mesh.count).collect::<Vec<_>>());
        let mut owner: Vec<usize> = (0..mesh.count).map(|t| if t < end { usize::MAX } else { 0 }).collect();
        let sphere = explorer.smooth_over(&rings, &mesh, &owner, FaceTol::Chord, &none).expect("a sphere holds them");
        assert_eq!(sphere.kind(), Kind::Sphere);
        let mut regions = [Region { surface: torus, support: rings, tol: 0.05, kept: false, cloud: Vec::new() }];
        let (mut fits, mut opened) = ([1e-9], vec![false; mesh.count]);
        let told = smoothed(&mut regions, &mut fits, &mut owner, &mut opened, &explorer, &mesh, FaceTol::Chord, &none).expect("not stopped");
        assert_eq!((told, regions[0].surface.kind()), (Smoothed::default(), Kind::Torus));
    }

    /// Nor is one the sphere that holds its facets as closely, where the facet beside is none of the sphere's: a round corner
    /// that ends at the rim of a round wall, the axis through the wall's first facets, took all there is of it.
    #[test]
    fn a_torus_that_stops_short_of_its_point_stays_where_its_face_ends() {
        const ACROSS: usize = 16;
        const DOWN: usize = 6;
        // rows of the ball of radius 10 down from its rim, each `ACROSS` wide, then one of the wall up from there
        let at = |row: usize, k: usize| {
            let (down, across) = ((3.0 * row as f64).to_radians(), (3.0 * (k as f64 - 0.5 * ACROSS as f64)).to_radians());
            let out = 10.0 * down.cos();
            [out * across.sin(), -10.0 * down.sin(), out * across.cos()]
        };
        let up = |k: usize| [at(0, k)[0], 4.0, at(0, k)[2]];
        let mut soup = Vec::new();
        for (row, k) in (0..DOWN).flat_map(|row| (0..ACROSS).map(move |k| (row, k))) {
            let [a, b, c, d] = [at(row + 1, k), at(row + 1, k + 1), at(row, k + 1), at(row, k)];
            soup.extend([a, b, c, a, c, d]);
        }
        let ball = soup.len() / 3;
        for k in 0..ACROSS {
            let [a, b, c, d] = [at(0, k), at(0, k + 1), up(k + 1), up(k)];
            soup.extend([a, b, c, a, c, d]);
        }
        let mesh = Mesh::new(soup.concat()).expect("a mesh");
        // the axis through the wall, just above the rim
        let (y, (x, z)) = (3f64.to_radians().sin(), 2f64.to_radians().sin_cos());
        let out = (1.0 - y * y).sqrt();
        let torus = Surface::Torus { axis: [out * x, y, out * z], center: [0.0; 3], major: 0.002, minor: 10.0 };
        let over: Vec<usize> = (0..mesh.count).filter(|&t| pointed_on(&torus, t, &mesh)).collect();
        assert!(over.len() == 1 && over[0] >= ball && mesh.adjacency[over[0]].iter().any(|e| e.neighbor < ball), "{over:?}");
        let (explorer, none, held) = (ExplorerNg::default(), Watch::none(), (0..ball).collect::<Vec<_>>());
        let mut owner: Vec<usize> = (0..mesh.count).map(|t| if t < ball { 0 } else { usize::MAX }).collect();
        let sphere = explorer.smooth_over(&held, &mesh, &owner, FaceTol::Chord, &none).expect("a sphere holds them");
        assert_eq!(sphere.kind(), Kind::Sphere);
        let mut regions = [Region { surface: torus, support: held, tol: 0.01, kept: false, cloud: Vec::new() }];
        let (mut fits, mut opened) = ([0.002], vec![false; mesh.count]);
        let told = smoothed(&mut regions, &mut fits, &mut owner, &mut opened, &explorer, &mesh, FaceTol::Chord, &none).expect("not stopped");
        assert_eq!((told, regions[0].surface.kind()), (Smoothed::default(), Kind::Torus));
    }

    /// Facets of the round wall and of the flat one: no cylinder and no sphere holds them, so they are open again.
    #[test]
    fn a_torus_over_two_walls_gives_its_facets_back() {
        let ([beside, left], told) = after(WALL, 4, ROUND + FLAT, FaceTol::Chord);
        assert_eq!(told, Smoothed { found: 1, read: 0, went: 0, opened: 2 * (ROUND + FLAT - 4) });
        assert_eq!((beside.support.len(), left.support.len()), (8, 0));
    }
}
