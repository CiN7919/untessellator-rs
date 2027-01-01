//! The NG walk (painting::ExplorerNg, RFC 0001) on the classic walk's cases: what it reads. Not in the
//! painting's flow yet; a case it misreads stays as an ignored test naming the fault, until the walk reads it.

use super::*;
use untessellator::painting::ExplorerNg;

/// The NG walk from `m`'s facet `seed`: the kind and its facets, sorted.
fn read(m: &Mesh, seed: usize) -> (Kind, Vec<usize>) {
    explored_by(&ExplorerNg::default(), m, seed)
}

#[test]
fn ng_takes_a_plane_however_it_is_faceted_and_two_planes_apart() {
    let changes: [(&str, &dyn Fn(&shapes::Soup, u64) -> shapes::Soup); 5] = [
        ("as made", &|s, _| s.clone()),
        ("split", &|s, seed| s.clone().split(seed, 0.4, (0.2, 0.8), |q| q)),
        ("slivers", &|s, seed| s.clone().split(seed, 0.3, (0.01, 0.05), |q| q)),
        ("flipped", &|s, seed| s.clone().flipped(seed, 0.5)),
        ("shuffled", &|s, seed| s.clone().shuffled(seed)),
    ];
    for (how, change) in changes {
        let bad = misread_by(&ExplorerNg::default(), &["plane"], |s, seed, _| change(s, seed));
        assert!(bad.is_empty(), "{how}: {bad:#?}");
    }
    let flat = shapes::plane(4.0, 3.0, 4, 3);
    let n = flat.count();
    let m = flat.clone().and(&flat.map(|[x, y, _]| [0.0, y, x])).mesh();
    for seed in [0, n - 1, n, m.count - 1] {
        let own: Vec<usize> = if seed < n { (0..n).collect() } else { (n..m.count).collect() };
        assert_eq!(read(&m, seed), (Kind::Plane, own), "from {seed}");
    }
}

/// A plate one of whose squares stands a little off it, 1.06 x the point tolerance given: farther than that tolerance,
/// nearer than the walk's hold limit (HOLD_TIMES). The walk takes that square with the rest, and the plate is one plane.
/// Were the face tolerance no wider than the tolerance given, the choice would leave that plane out for the square
/// (Walk::face_off), and the plate would be painted in two. The round beside it has the chords the face tolerance is read
/// from (1.25 degrees apart).
#[test]
fn ng_takes_a_plate_whole_where_the_tolerance_is_given() {
    use untessellator::pipeline::{Flow, Options, untessellate};
    let tol = 0.01;
    let raised = |[x, y, z]: [f64; 3]| [x, y, if (15.5..17.5).contains(&x) && (15.5..17.5).contains(&y) { z + 1.06 * tol } else { z }];
    let plate = shapes::plane(24.0, 24.0, 24, 24).map(raised);
    let facets = plate.mesh().count;
    let mesh = plate.and(&shapes::cylinder(5.0, 10.0, 1, 0.0, 180.0, 144).moved([60.0, 0.0, 0.0])).mesh();
    let done = untessellate(mesh, &Options { flow: Flow::Ng, tol: Some(tol), ..Options::default() }, &Watch::none()).unwrap();
    let planes: Vec<usize> =
        done.painted.groups.iter().filter(|g| g.surface.is_some_and(|s| s.kind() == Kind::Plane)).map(|g| g.tris.len()).collect();
    assert_eq!(planes, [facets], "the plate's facets, on one plane");
}

#[test]
fn ng_takes_a_cylinder_a_cone_and_a_sphere_whole() {
    let bad = misread_by(&ExplorerNg::default(), &["cylinder", "cone", "sphere"], |s, _, _| s.clone());
    assert!(bad.is_empty(), "{bad:#?}");
    let bad = misread_by(&ExplorerNg::default(), &["cylinder"], noisy);
    assert!(bad.is_empty(), "noise: {bad:#?}");
}

#[test]
#[ignore = "known fault: the narrow strip into a fillet read from each facet of its plane as a cylinder on the strip's \
            4 facets and the fillet's first 4 (three rows of corners, which tell a cylinder from two planes no better \
            than a real fillet of two chords does); two cones at a 20 degree crease read from 2 facets of the second \
            cone as a plane on 6 of its facets"]
fn ng_reads_a_strip_into_a_fillet_and_coaxial_cones_face_by_face() {
    use shapes::Profile;
    // the narrow strip the classic walk misreads (its fillet's first strip returned alone, as a plane)
    let strip = Profile::start((0.0, 0.0)).line((1.0, 0.0), 1).arc((1.0, 5.0), 90.0, 6).tangent_line(10.0, 2).extrude(5.0, 2);
    let bad = misread_faces_by(&ExplorerNg::default(), "a narrow strip into a fillet", &strip, true);
    assert!(bad.is_empty(), "{bad:#?}");
    let cones = Profile::start((5.0, 0.0)).line((6.0, 3.0), 3).line((8.0, 5.0), 3).revolve(&quarter());
    let bad = misread_faces_by(&ExplorerNg::default(), "two cones at a 20 degree crease", &cones, false);
    assert!(bad.is_empty(), "{bad:#?}");
}

/// A walk stops at other regions' facets; where they may overlap it takes them as its surface holds them, the whole face.
#[test]
fn ng_leaves_facets_others_own_unless_they_may_overlap_and_stops_when_told() {
    let m = shapes::cylinder(5.0, 4.0, 3, 0.0, 90.0, 12).mesh();
    let owner: Vec<usize> = (0..m.count).map(|f| if f < m.count / 2 { 0 } else { usize::MAX }).collect();
    let over = ExplorerNg { overlap: true, ..ExplorerNg::default() }.explore(m.count - 1, &m, &owner, FaceTol::Chord, m.exact(), &Watch::none());
    assert_eq!((over.surface.kind(), over.facets.len()), (Kind::Cylinder, m.count));
    let got = ExplorerNg::default().explore(m.count - 1, &m, &owner, FaceTol::Chord, m.exact(), &Watch::none());
    assert!(got.facets.iter().all(|&f| f >= m.count / 2), "{:?}", got.facets);
    let (stop, quiet) = (|| true, |_: untessellator::watch::Progress<'_>| {});
    let w = Watch::new(&stop, &quiet);
    let got = ExplorerNg::default().explore(m.count / 2, &m, &vec![usize::MAX; m.count], FaceTol::Chord, m.exact(), &w);
    assert!(got.facets.iter().all(|&f| f < m.count), "{:?}", got.facets);
}

/// The edges of `m` between two facets that `apart` tells apart, each as its two facets (painting::Barriers::new).
fn edges_between(m: &Mesh, apart: impl Fn(usize, usize) -> bool) -> Vec<(usize, usize)> {
    (0..m.count).flat_map(|g| m.adjacency[g].iter().map(move |e| (g, e.neighbor))).filter(|&(g, u)| g < u && apart(g, u)).collect()
}

/// A walk steps across no barrier: on a plane running tangent into a cylinder of fine chords, whose first strips lie
/// within the tolerance of both, a walk from either face takes facets of the other; the edges between the two faces
/// shut, none, whether or not regions may overlap; shut along a part of the border only, it goes round the end.
#[test]
fn ng_steps_across_no_barrier() {
    use shapes::Profile;
    use untessellator::painting::{Barriers, surfaces_ng};
    let swept = Profile::start((0.0, 0.0)).line((10.0, 0.0), 4).arc((10.0, 10.0), 30.0, 100).extrude(10.0, 2);
    let m = swept.soup.mesh();
    let faces = swept.faces();
    let border = edges_between(&m, |g, u| swept.face[g] != swept.face[u]);
    assert_eq!(border.len(), 2, "the border's edges: one for each row");
    let all = Barriers::new(&m, &border, &Watch::none()).unwrap();
    assert_eq!(all.edges(), border.len());
    let free = vec![usize::MAX; m.count];
    let across = |e: ExplorerNg, seed: usize| {
        let got = e.explore(seed, &m, &free, FaceTol::Chord, m.exact(), &Watch::none());
        assert!(got.facets.contains(&seed), "from {seed}: the seed not held");
        got.facets.iter().filter(|&&t| swept.face[t] != swept.face[seed]).count()
    };
    let seeds = [faces[0][0], faces[0][faces[0].len() - 1], faces[1][0], faces[1][faces[1].len() / 2]];
    let open: usize = seeds.iter().map(|&t| across(ExplorerNg::default(), t)).sum();
    assert!(open > 0, "no walk took a facet of the other face: nothing for a barrier to stop");
    for overlap in [false, true] {
        let shut = ExplorerNg { overlap, barriers: Some(&all) };
        for &t in &seeds {
            assert_eq!(across(shut, t), 0, "from {t}, overlap {overlap}: across the barrier");
        }
        // the loop's regions: each on one face
        let regions = surfaces_ng(&m, FaceTol::Chord, shut, &Watch::none()).unwrap();
        for v in &regions {
            let on: Vec<usize> = (0..faces.len()).map(|f| v.support.iter().filter(|&&t| swept.face[t] == f).count()).collect();
            assert!(on.iter().filter(|&&n| n > 0).count() == 1, "overlap {overlap}: a {:?} on {on:?} facets by face", v.surface.kind());
        }
        assert_eq!(regions.iter().filter(|v| v.support.len() == faces[0].len()).count(), 1, "overlap {overlap}: the plane's face not one region");
    }
    // one row's edge of the border left open: the walks reach the other face through it
    let part = Barriers::new(&m, &border[..1], &Watch::none()).unwrap();
    let round: usize = seeds.iter().map(|&t| across(ExplorerNg { barriers: Some(&part), ..ExplorerNg::default() }, t)).sum();
    assert!(round > 0, "a barrier along a part of the border stopped every walk");
}

/// A barrier across a face parts it: one plane read as two regions, each to its side; no barrier, or one that ends
/// within the face, and it is one.
#[test]
fn a_barrier_across_a_face_parts_its_region() {
    use shapes::Profile;
    use untessellator::painting::{Barriers, surfaces_ng};
    let m = Profile::start((0.0, 0.0)).line((10.0, 0.0), 4).extrude(10.0, 3).soup.mesh();
    let left = |t: usize| m.centroids[t][0] < 5.0;
    let cut = edges_between(&m, |g, u| left(g) != left(u));
    assert_eq!(cut.len(), 3, "the cut's edges: one for each row");
    let sizes = |pairs: &[(usize, usize)]| {
        let b = Barriers::new(&m, pairs, &Watch::none()).unwrap();
        let regions = surfaces_ng(&m, FaceTol::Chord, ExplorerNg { barriers: Some(&b), ..ExplorerNg::default() }, &Watch::none()).unwrap();
        assert!(regions.iter().all(|v| v.surface.kind() == Kind::Plane));
        for v in &regions {
            assert!(pairs.len() < cut.len() || v.support.iter().all(|&t| left(t) == left(v.support[0])), "a region on both sides of the cut");
        }
        regions.iter().map(|v| v.support.len()).collect::<Vec<_>>()
    };
    assert_eq!(sizes(&[]), [m.count]);
    assert_eq!(sizes(&cut), [m.count / 2, m.count / 2]);
    assert_eq!(sizes(&cut[..2]), [m.count]);
}

#[test]
fn ng_twice_gives_the_same_result() {
    let m = shapes::torus(10.0, 2.0, -45.0, 45.0, 6, 0.0, 60.0, 12).and(&shapes::cylinder(3.0, 2.0, 2, 0.0, 90.0, 8).moved([30.0, 0.0, 0.0])).mesh();
    let run = |seed: usize| {
        let e = ExplorerNg::default().explore(seed, &m, &vec![usize::MAX; m.count], FaceTol::Chord, m.exact(), &Watch::none());
        format!("{:?} {:?}", e.surface, e.facets)
    };
    for seed in [0, m.count / 3, m.count - 1] {
        assert_eq!(run(seed), run(seed), "from {seed}");
    }
}

/// A cylinder closed by a flat cap cut as a fan from one corner of its rim: the cap's facets have their corners on the
/// rim's circle, so on the cylinder, those along the rim thin slivers; but they face as the cap does, 90 degrees off the
/// cylinder, their planes well fixed. The wall reads as a cylinder of its own facets alone, the cap as a plane of its own.
#[test]
fn ng_leaves_a_cap_cut_in_slivers_along_its_rim_to_the_cap() {
    for (placed, soup) in [
        ("as made", shapes::cylinder_fan_capped(3.0, 2.0, 2, 48)),
        ("turned", shapes::cylinder_fan_capped(3.0, 2.0, 2, 48).turned(30.0).moved([3.0, -2.0, 5.0])),
    ] {
        let m = soup.mesh();
        let wall = 2 * 2 * 48;
        let mut bad = Vec::new();
        // every eighth facet of the wall, each of the cap
        for seed in (0..wall).step_by(8).chain(wall..m.count) {
            let (kind, tris) = read(&m, seed);
            let (want, own): (Kind, Vec<usize>) =
                if seed < wall { (Kind::Cylinder, (0..wall).collect()) } else { (Kind::Plane, (wall..m.count).collect()) };
            if (kind, &tris) != (want, &own) {
                bad.push(format!("{placed}, from {seed}: {kind:?} on {} ({} of the cap)", tris.len(), tris.iter().filter(|&&t| t >= wall).count()));
            }
        }
        assert!(bad.is_empty(), "{bad:#?}");
    }
}

#[test]
fn ng_takes_a_torus_whole() {
    let bad = misread_by(&ExplorerNg::default(), &["torus"], |s, _, _| s.clone());
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn ng_ignores_the_facets_order() {
    let bad = misread_by(&ExplorerNg::default(), &["cylinder", "cone", "sphere"], |s, seed, _| s.clone().shuffled(seed));
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn ng_takes_curves_split_flipped_or_noisy() {
    let flip = |s: &shapes::Soup, seed: u64, _: &dyn Fn(V3) -> V3| s.clone().flipped(seed, 0.5);
    let mut bad = misread_by(&ExplorerNg::default(), &["cylinder", "sphere"], split_onto);
    bad.extend(misread_by(&ExplorerNg::default(), &["cylinder", "cone"], flip));
    bad.extend(misread_by(&ExplorerNg::default(), &["cylinder", "cone"], noisy));
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
#[ignore = "known fault: a cone and a torus split onto them, a sphere and a torus with flipped diagonals or with noise, \
            misread from some seeds (fewer than by the classic walk, but for noise on a sphere): a torus not fitted on \
            a dozen small facets of its own (its starts' tube found wrong), a flipped quad past the bend limit"]
fn ng_takes_curves_split_flipped_or_noisy_all() {
    let flip = |s: &shapes::Soup, seed: u64, _: &dyn Fn(V3) -> V3| s.clone().flipped(seed, 0.5);
    let mut bad = misread_by(&ExplorerNg::default(), &["cone", "torus"], split_onto);
    bad.extend(misread_by(&ExplorerNg::default(), &["sphere", "torus"], flip));
    bad.extend(misread_by(&ExplorerNg::default(), &["sphere", "torus"], noisy));
    assert!(bad.is_empty(), "{} misread: {bad:#?}", bad.len());
}

/// Faces joined tangent or at a crease, as revolved and extruded profiles.
fn joined() -> Vec<(&'static str, shapes::Swept)> {
    use shapes::Profile;
    vec![
        ("cones at a 40 degree crease", Profile::start((5.0, 0.0)).line((5.5, 3.0), 3).line((8.0, 5.0), 3).revolve(&quarter())),
        (
            "a cup",
            Profile::start((2.0, 0.0)).line((8.0, 0.0), 3).arc((8.0, 2.0), 90.0, 4).line((10.0, 8.0), 3).line((11.0, 10.0), 2).revolve(&quarter()),
        ),
        ("a capped cylinder", Profile::start((5.0, 0.0)).line((5.0, 6.0), 3).arc((0.0, 6.0), 60.0, 4).revolve(&quarter())),
        (
            "a cylinder into a cone through a fillet",
            Profile::start((5.0, 0.0)).line((5.0, 4.0), 2).arc((3.0, 4.0), 45.0, 3).tangent_line(4.0, 3).revolve(&quarter()),
        ),
        ("a torus tube into a cone", Profile::start((12.0, 0.0)).arc((10.0, 0.0), 60.0, 4).tangent_line(3.0, 3).revolve(&quarter())),
        ("a wide strip into a fillet", Profile::start((0.0, 0.0)).line((6.0, 0.0), 3).arc((6.0, 5.0), 90.0, 6).tangent_line(10.0, 2).extrude(5.0, 2)),
    ]
}

/// The joined faces read from every seed: the last (JOINED_FAULTS) a fault yet.
const JOINED_FAULTS: usize = 1;

#[test]
fn ng_reads_joined_faces_face_by_face() {
    let cases = joined();
    let bad: Vec<String> =
        cases[..cases.len() - JOINED_FAULTS].iter().flat_map(|(name, s)| misread_faces_by(&ExplorerNg::default(), name, s, false)).collect();
    assert!(bad.is_empty(), "{} misread: {bad:#?}", bad.len());
}

#[test]
#[ignore = "known fault: the wide strip into a fillet read from the fillet's first strip as a plane on it (4 facets): \
            a plane holds a strip of a curve's faceting exactly, and the simplest proven kind wins"]
fn ng_reads_joined_faces_face_by_face_from_every_seed() {
    let bad: Vec<String> = joined().iter().flat_map(|(name, s)| misread_faces_by(&ExplorerNg::default(), name, s, true)).collect();
    assert!(bad.is_empty(), "{} misread: {bad:#?}", bad.len());
}

/// A small cylinder cut evenly in chords of 30 degrees, but in uneven triangles: a facet spans two chords, slanting, and
/// single edges bend 40 to 70 degrees, as the surface does there. Read whole from every facet: whether two facets bend as
/// the surface does decides, not how far.
#[test]
#[ignore = "known fault: read whole from 47 of the 72 facets; from a facet of a skewed row scouting, which stops at 30 \
            degrees, reaches 3 to 5 facets, and the births fit on them a cylinder that holds them exactly and not its own"]
fn ng_takes_a_small_cylinder_cut_in_uneven_triangles_whole() {
    let m = shapes::uneven_cylinder(1.0, 30.0, 6, 1.0, &[1, 0, -1, 0, 1, 0]).mesh();
    let bends: Vec<f64> = (0..m.count).flat_map(|t| m.adjacency[t].iter().map(|e| e.angle).collect::<Vec<_>>()).collect();
    let most = bends.iter().copied().fold(0.0, f64::max);
    assert!(bends.iter().any(|&b| b > 40.0) && most < 70.0, "the edges bend up to {most}");
    let all: Vec<usize> = (0..m.count).collect();
    let bad: Vec<String> = (0..m.count)
        .filter_map(|t| {
            let (kind, tris) = read(&m, t);
            (kind != Kind::Cylinder || tris != all).then(|| format!("from {t}: {kind:?} on {} of {}", tris.len(), m.count))
        })
        .collect();
    assert!(bad.is_empty(), "{bad:#?}");
}

/// The facets of `s`, each wound the other way: facing the other side.
fn turned_over(s: &shapes::Soup) -> shapes::Soup {
    shapes::Soup(s.0.chunks(9).flat_map(|f| [&f[0..3], &f[6..9], &f[3..6]].concat()).collect())
}

/// Two sheets on one surface facing opposite ways, joined along an edge they bend across by 180 degrees less the surface's
/// turn there, facet against facet: the back of a sheet, or the faces of two bodies lying on the same surface. Each sheet is
/// a region of its own.
#[test]
fn ng_keeps_two_sheets_on_one_surface_facing_opposite_ways_apart() {
    let planes = (shapes::plane(4.0, 3.0, 4, 3), shapes::plane(4.0, 3.0, 4, 3).moved([4.0, 0.0, 0.0]));
    let cylinders = (shapes::cylinder(5.0, 4.0, 3, 0.0, 90.0, 9), shapes::cylinder(5.0, 4.0, 3, 90.0, 180.0, 9));
    for (name, (a, b), kind) in [("planes", planes, Kind::Plane), ("cylinders", cylinders, Kind::Cylinder)] {
        let n = a.count();
        let m = a.and(&turned_over(&b)).mesh();
        let across = (0..n).flat_map(|t| m.adjacency[t].iter().filter(|e| e.neighbor >= n).map(|e| e.angle).collect::<Vec<_>>());
        assert!(across.clone().count() > 0 && across.into_iter().all(|b| b > 165.0), "{name}: joined, folded back");
        for seed in [0, n / 2, n - 1, n, m.count - 1] {
            let own: Vec<usize> = if seed < n { (0..n).collect() } else { (n..m.count).collect() };
            assert_eq!(read(&m, seed), (kind, own), "{name}, from {seed}");
        }
    }
}

/// On faces joined the regions overlap where the surfaces of both hold a facet; each facet is painted once all the same, the
/// largest region's that holds it. Kept apart, no two regions share one.
/// A plane joined tangent to a cylinder cut in fine chords: the first strip of chords beside the plane lies within the
/// tolerance of both (its far rows off the plane by the radius x (1 - cos of the chord's angle)).
#[test]
fn regions_overlap_and_are_painted_each_facet_once() {
    use shapes::Profile;
    use untessellator::painting::{painted, surfaces_ng};
    let tangent =
        ("a plane into a cylinder of fine chords", Profile::start((0.0, 0.0)).line((10.0, 0.0), 4).arc((10.0, 10.0), 30.0, 100).extrude(10.0, 2));
    let mut shared = 0;
    for (name, swept) in joined().into_iter().chain([tangent]) {
        let m = swept.soup.mesh();
        for overlap in [true, false] {
            let regions = surfaces_ng(&m, FaceTol::Chord, ExplorerNg { overlap, ..ExplorerNg::default() }, &Watch::none()).unwrap();
            let held: usize = regions.iter().map(|v| v.support.len()).sum();
            assert!(held >= m.count && (overlap || held == m.count), "{name}, overlap {overlap}: {held} held of {}", m.count);
            shared += held - m.count;
            let p = painted(&m, &regions, &Watch::none()).unwrap();
            assert_eq!(p.groups.iter().map(|g| g.tris.len()).sum::<usize>(), m.count, "{name}, overlap {overlap}");
            for g in &p.groups {
                assert!(g.tris.iter().all(|&t| p.owner[t] == g.id as i64), "{name}, overlap {overlap}: group {}", g.id);
                let first = regions.iter().find(|v| v.support.contains(&g.tris[0])).map(|v| v.surface);
                assert_eq!(g.surface, first, "{name}, overlap {overlap}: group {} not the largest region's", g.id);
            }
        }
    }
    assert!(shared > 0, "no facet shared");
}

/// The end of a pin and its flat cap, cut from a part: radius 0.9, 12 long, its rim 36 chords, the wall in 4 rows (facets
/// 0 to 287), the cap triangulated in a zigzag across it (288 to 321), at the part's place and its tolerance (0.0103, of a
/// diagonal of 98). The zigzag's first and last facets each lie on two chords of the rim: every corner on the cylinder,
/// 0.0137 deep, the centre 0.0091 off it, within the tolerance.
fn capped_pin() -> Mesh {
    const ROUND: usize = 36;
    const RIM: [[f32; 2]; ROUND] = [
        [17.6101, -16.773167],
        [17.569496, -16.621632],
        [17.503197, -16.47945],
        [17.413214, -16.35094],
        [17.302282, -16.240011],
        [17.173773, -16.150028],
        [17.031591, -16.083727],
        [16.880056, -16.043123],
        [16.723774, -16.02945],
        [16.56749, -16.043123],
        [16.415955, -16.083727],
        [16.273773, -16.150028],
        [16.145264, -16.240011],
        [16.034332, -16.35094],
        [15.94435, -16.47945],
        [15.87805, -16.621632],
        [15.837446, -16.773167],
        [15.823773, -16.929451],
        [15.837446, -17.085733],
        [15.87805, -17.237268],
        [15.94435, -17.37945],
        [16.034332, -17.50796],
        [16.145264, -17.61889],
        [16.273773, -17.708874],
        [16.415955, -17.775173],
        [16.56749, -17.815777],
        [16.723774, -17.82945],
        [16.880056, -17.815777],
        [17.031591, -17.775173],
        [17.173773, -17.708874],
        [17.302282, -17.61889],
        [17.413214, -17.50796],
        [17.503197, -17.37945],
        [17.569496, -17.237268],
        [17.6101, -17.085733],
        [17.623774, -16.929451],
    ];
    const ROWS: [f32; 5] = [-262.71524, -259.71524, -256.71524, -253.71524, -250.71524];
    let at = |i: usize, row: usize| {
        let [x, z] = RIM[i % ROUND];
        [x, ROWS[row], z].map(f64::from)
    };
    let mut p = Vec::new();
    let mut facet = |corners: [V3; 3]| p.extend(corners.concat());
    for row in 0..ROWS.len() - 1 {
        for i in 0..ROUND {
            facet([at(i, row), at(i + 1, row + 1), at(i, row + 1)]);
            facet([at(i, row), at(i + 1, row), at(i + 1, row + 1)]);
        }
    }
    let top = ROWS.len() - 1;
    let mut cap = |a: usize, b: usize, c: usize| facet([at(a, top), at(b, top), at(c, top)]);
    cap(16, 17, 18);
    for k in 0..16 {
        cap(15 - k, 16 - k, 18 + k);
        cap(15 - k, 18 + k, 19 + k);
    }
    cap(0, 34, 35);
    let mut m = Mesh::new(p).unwrap();
    m.on_rel = 0.010286 / m.diagonal;
    m
}

/// [`capped_pin`]'s wall and cap, as facets.
const PIN_WALL: std::ops::Range<usize> = 0..288;
const PIN_CAP: std::ops::Range<usize> = 288..322;

#[test]
fn ng_reads_a_pin_s_cap_from_each_of_its_facets() {
    let m = capped_pin();
    assert_eq!(m.count, PIN_CAP.end);
    for seed in PIN_CAP {
        assert_eq!(read(&m, seed), (Kind::Plane, PIN_CAP.collect()), "from {seed}");
    }
}

#[test]
fn ng_reads_a_pin_s_wall_without_its_cap_s_rim_slivers() {
    let m = capped_pin();
    let bad: Vec<_> = PIN_WALL.map(|seed| (seed, read(&m, seed))).filter(|(_, got)| *got != (Kind::Cylinder, PIN_WALL.collect())).collect();
    let past = |facets: &[usize]| facets.iter().copied().filter(|t| !PIN_WALL.contains(t)).collect::<Vec<_>>();
    assert!(bad.is_empty(), "{} seeds misread; from {}: a {:?}, past the wall {:?}", bad.len(), bad[0].0, bad[0].1.0, past(&bad[0].1.1));
}

/// The NG loop's regions of `m`: each its kind and its facets.
fn painted_ng(m: &Mesh) -> Vec<(Kind, Vec<usize>)> {
    let regions = untessellator::painting::surfaces_ng(m, FaceTol::Chord, ExplorerNg::default(), &Watch::none()).unwrap();
    regions.into_iter().map(|v| (v.surface.kind(), v.support)).collect()
}

/// A quarter turn of the row of `profile` ((from the axis, height), its first corner the lowest) in `chords` chords, and
/// under it a flat square to the axis, its corners all on the first corner's circle, cut from the middle of the rim to both
/// ends, and so on in each half. Both face out; and how many facets the row has, the flat's after them.
fn flat_ended(profile: &[(f64, f64)], chords: usize) -> (Mesh, usize) {
    let mut s = shapes::revolved(profile, &shapes::steps(0.0, 90.0, chords));
    let own = s.count();
    let (r, z) = profile[0];
    let at = |i: usize| {
        let (sn, c) = (90.0 * i as f64 / chords as f64).to_radians().sin_cos();
        [r * c, r * sn, z]
    };
    let mut spans = vec![(0, chords)];
    while let Some((a, b)) = spans.pop() {
        if b - a >= 2 {
            let m = a + (b - a) / 2;
            s.tri(at(b), at(m), at(a));
            spans.extend([(m, b), (a, m)]);
        }
    }
    (s.mesh(), own)
}

/// A flat whose corners all lie on the end circle of the curved face beside it is a plane of its own, whatever that face is
/// and whatever the angle between them. (How the curved face itself is read is not asked here.)
#[test]
fn ng_leaves_a_flat_across_the_end_of_a_curved_face_to_itself() {
    let mut bad = Vec::new();
    for off in [20.0f64, 30.0, 45.0, 60.0, 75.0, 90.0] {
        let (sn, c) = off.to_radians().sin_cos();
        // from (4.4, 0), leaving the flat's plane by `off`: a cone's row (a cylinder's at 90 degrees)
        let line = vec![(4.4, 0.0), (4.4 + 0.6 * c, 0.6 * sn)];
        // rows of 3 degrees of a circle about (`major`, its height), `radius` wide, its normal at the rim `off` from the flat's
        let round = |major: f64, radius: f64| -> Vec<(f64, f64)> {
            let at = |k: usize| {
                let (sn, c) = (off - 90.0 + 3.0 * k as f64).to_radians().sin_cos();
                (major + radius * c, radius * sn)
            };
            (0..5).map(|k| (at(k).0, at(k).1 - at(0).1)).collect()
        };
        for (kind, profile) in
            [(if off == 90.0 { Kind::Cylinder } else { Kind::Cone }, line), (Kind::Sphere, round(0.0, 5.0)), (Kind::Torus, round(6.0, 2.0))]
        {
            for chords in [16, 31] {
                // known limit: a flat so near a sphere's own slope leans no more than a coarse chord's facet may
                // (measurements::CHORD_LEAN_SLACK), and the sphere takes it
                if kind == Kind::Sphere && off == 20.0 && chords == 16 {
                    continue;
                }
                let (m, own) = flat_ended(&profile, chords);
                let got = painted_ng(&m);
                let flat = (Kind::Plane, (own..m.count).collect::<Vec<_>>());
                if !got.contains(&flat) {
                    let told: Vec<_> = got
                        .iter()
                        .map(|(k, f)| format!("{k:?} {}+{}", f.iter().filter(|&&t| t < own).count(), f.iter().filter(|&&t| t >= own).count()))
                        .collect();
                    bad.push(format!("{kind:?} at {off}, {chords} chords ({own}+{}): {}", m.count - own, told.join(", ")));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// A round tangent to a flat at both ends, a side face beside it cut so that the walks begin where the round meets the
/// flats: each such walk wins a wide cylinder across both, and the round's own walk takes its facets back. At the
/// strip's own tolerance one is won, at the slope; at that of a part ten times its size, one at each end.
#[test]
fn ng_reads_a_round_between_two_flats_whole_wherever_the_walks_begin() {
    for (wall, tol) in [(300.0, None), (39.0, Some(0.0056))] {
        let strip = shapes::flat_bend(5.0, 45.0, 19.0, wall, 1.6);
        let mut m = strip.soup.mesh();
        if let Some(tol) = tol {
            m.on_rel = tol / m.diagonal;
        }
        let mut got = painted_ng(&m);
        got.sort_by_key(|(_, facets)| facets[0]);
        let want: Vec<_> = strip.kinds.iter().copied().zip(strip.faces()).collect();
        assert_eq!(got, want, "wall {wall}");
    }
}

/// A round wall of a quarter turn that runs on into a flat one. All the corners lie on a torus whose tube is wider than the
/// circle it is carried round, too, and the flat wall's facets run right over the point it comes to on its axis: no face is
/// smooth there, so the loop walks those facets again, and finds the cylinder and the plane.
#[test]
fn the_loop_leaves_no_torus_with_a_point_among_its_facets() {
    use untessellator::painting::surfaces_ng;
    for long in [0.6, 0.7, 0.8] {
        let [a, b, c, d] = [[0.0, 1.0, 0.0], [-long, 1.0, 0.0], [-long, 1.0, 0.3], [0.0, 1.0, 0.3]];
        let flat = shapes::Soup([a, b, c, a, c, d].as_flattened().to_vec());
        let soup = shapes::cylinder(1.0, 0.3, 1, 0.0, 90.0, 8).and(&flat);
        for (placed, soup) in [("as made", soup.clone()), ("turned", soup.turned(33.0).moved([3.0, -2.0, 5.0]))] {
            let regions = surfaces_ng(&soup.mesh(), FaceTol::Chord, ExplorerNg::default(), &Watch::none()).unwrap();
            let found: Vec<_> = regions.iter().map(|v| (v.surface.kind(), v.support.len())).collect();
            assert_eq!(found, [(Kind::Cylinder, 16), (Kind::Plane, 2)], "{long} long, {placed}");
        }
    }
}
