//! The border finder (borders.rs) on shapes made, not stored: which chains it reads as creases, tangent joins, inside a
//! face or undecided, against the faces the shapes were made of.

use crate::shapes::{self, Profile, Soup};
use untessellator::borders::{self, Borders, Class};
use untessellator::watch::Watch;

/// The borders of `soup`.
fn read(soup: &Soup) -> Borders {
    borders::find(&soup.mesh(), &Watch::none()).unwrap()
}

/// Each chain that `face` (each facet's face) says is a border, or is not, whose class is not what `want` says it should
/// be: (whether a border, its class) -> right.
fn misread(name: &str, b: &Borders, face: &[usize], want: impl Fn(bool, Class) -> bool) -> Vec<String> {
    let mut bad = Vec::new();
    for (i, c) in b.chains.iter().enumerate() {
        let border = c.edges.iter().filter(|&&e| face[b.edges[e].facets[0]] != face[b.edges[e].facets[1]]).count();
        let is = border * 2 > c.edges.len();
        if !want(is, c.class) {
            let e = &b.edges[c.edges[0]];
            bad.push(format!(
                "{name}: chain {i} ({} edges, {border} on a border, length {:.3}{}) read {:?}: across {:.2}, sides {:?}, allowed {:.3?}, from {:.2?}",
                c.edges.len(),
                c.length,
                if c.closed { ", closed" } else { "" },
                c.class,
                c.across,
                c.sides.map(|s| s.map(|x| (x * 100.0).round() / 100.0)),
                c.allowance,
                e.ends[0]
            ));
        }
    }
    bad
}

/// The chains by class: (class, chains, edges) of each class there is.
fn tally(b: &Borders) -> Vec<(Class, usize, usize)> {
    Class::ALL
        .iter()
        .map(|&k| {
            let of: Vec<_> = b.chains.iter().filter(|c| c.class == k).collect();
            (k, of.len(), of.iter().map(|c| c.edges.len()).sum())
        })
        .filter(|x| x.1 > 0)
        .collect()
}

/// A box of side `side`, each face a plane cut in `cuts` x `cuts` quads (each in two facets), its facets facing out; and
/// each facet's face.
pub(crate) fn cube(side: f64, cuts: usize) -> (Soup, Vec<usize>) {
    let p = shapes::plane(side, side, cuts, cuts);
    let s = side;
    let faces: [Box<dyn Fn([f64; 3]) -> [f64; 3]>; 6] = [
        Box::new(move |[x, y, _]| [x, y, s]),
        Box::new(move |[x, y, _]| [x, s - y, 0.0]),
        Box::new(move |[u, v, _]| [s, u, v]),
        Box::new(move |[u, v, _]| [0.0, v, u]),
        Box::new(move |[u, v, _]| [v, s, u]),
        Box::new(move |[u, v, _]| [u, 0.0, v]),
    ];
    let mut soup = Soup::default();
    let mut face = Vec::new();
    for (i, f) in faces.iter().enumerate() {
        let one = p.clone().map(f);
        face.extend(std::iter::repeat_n(i, one.count()));
        soup = soup.and(&one);
    }
    (soup, face)
}

/// Border chains creases, the rest inside, as a test asks of shapes whose borders all bend past the limit.
fn creases_and_inside(border: bool, class: Class) -> bool {
    if border { class == Class::Crease } else { class == Class::Inside }
}

/// A box, each face cut in 1, 2, 3 and 7 quads a side (1: twelve facets, the face's diagonal its only inner edge): its
/// twelve edges creases, each a run of as many edges as the face is cut, and every edge inside a face inside (a face of
/// one quad shows no line of vertices beyond its diagonal: no side tells, and it bends by nothing).
#[test]
fn a_box_has_twelve_creases_and_nothing_else() {
    for cuts in [1, 2, 3, 7] {
        let (soup, face) = cube(10.0, cuts);
        let soup = soup.turned(25.0);
        let b = read(&soup);
        let bad = misread(&format!("box cut {cuts}"), &b, &face, creases_and_inside);
        assert!(bad.is_empty(), "{bad:#?}");
        let creases: Vec<_> = b.chains.iter().filter(|c| c.class == Class::Crease).collect();
        assert_eq!(creases.len(), 12, "box cut {cuts}: {:?}", tally(&b));
        assert!(creases.iter().all(|c| c.edges.len() == cuts && (c.length - 10.0).abs() < 1e-6));
        if cuts == 1 {
            let inside: Vec<_> = b.chains.iter().filter(|c| c.class == Class::Inside).collect();
            assert!(inside.len() == 6 && inside.iter().all(|c| c.edges.len() == 1), "{:?}", tally(&b));
        }
    }
}

/// Two boxes on one base, whose facets are each in the mesh twice, once for either: of unlike heights, and leaning
/// either way from it. Each box reads as it does alone, its base and the base's rim on its own facets, in whatever order
/// the facets come.
#[test]
fn a_wall_two_bodies_own_reads_as_any_other() {
    let (one, face) = cube(10.0, 4);
    let lean = |by: f64| one.clone().map(|[x, y, z]| [x + by * z, y, z]);
    let edges = |of: &Borders, k: Class| of.chains.iter().filter(|c| c.class == k).map(|c| c.edges.len()).sum::<usize>();
    for (name, a, b) in [("high", one.clone(), one.clone().map(|[x, y, z]| [x, y, 1.7 * z])), ("leaning", lean(0.4), lean(-0.4))] {
        let two = a.clone().and(&b);
        assert_eq!((two.mesh().repeated, two.mesh().copies.len()), (0, 32), "{name}");
        let found = read(&two);
        let bad = misread(name, &found, &[face.clone(), face.iter().map(|f| f + 6).collect()].concat(), creases_and_inside);
        assert!(bad.is_empty() && found.shared == 0, "{name}: {} shared, {bad:#?}", found.shared);
        for class in Class::ALL {
            let alone = edges(&read(&a), class) + edges(&read(&b), class);
            assert!([&two, &two.clone().shuffled(7)].into_iter().all(|m| edges(&read(m), class) == alone), "{name}: {class:?}");
        }
    }
}

/// The facets of a plate `w` x `h` x `t` with a round hole through its middle (radius `r`, in `chords`), each plane cut
/// from border to border (its top and bottom a ring of facets from the hole's rim to the outline, its four sides two
/// facets each, the hole's wall one row of quads); and each facet's face: 0 top, 1 bottom, 2 to 5 the sides, 6 the hole.
pub(crate) fn plate(w: f64, h: f64, t: f64, r: f64, chords: usize) -> (Soup, Vec<usize>) {
    let (cx, cy) = (0.5 * w, 0.5 * h);
    let corners = [(w, h), (0.0, h), (0.0, 0.0), (w, 0.0)];
    // the corners' angles about the hole's centre, rising from the first
    let mut at: Vec<f64> = corners.iter().map(|&(x, y)| (y - cy).atan2(x - cx).to_degrees()).collect();
    for k in 1..4 {
        while at[k] < at[k - 1] {
            at[k] += 360.0;
        }
    }
    let step = 360.0 / chords as f64;
    let hole_angle = |i: usize| at[0] + 0.5 * step + step * i as f64;
    let hole = |i: usize| {
        let a = hole_angle(i).to_radians();
        (cx + r * a.cos(), cy + r * a.sin())
    };
    let corner = |j: usize| corners[j % 4];
    // each corner faces the hole's points nearest it in angle: the ring turns to the next corner half way between
    let half = |j: usize| 0.5 * (at[j] + if j + 1 < 4 { at[j + 1] } else { at[0] + 360.0 });
    let mut ring: Vec<[(f64, f64); 3]> = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < chords || j < 4 {
        if j < 4 && (i == chords || half(j) < hole_angle(i + 1) - 0.5 * step) {
            ring.push([hole(i % chords), corner(j), corner(j + 1)]);
            j += 1;
        } else {
            ring.push([hole((i + 1) % chords), hole(i % chords), corner(j)]);
            i += 1;
        }
    }
    let mut soup = Soup::default();
    let mut face = Vec::new();
    let mut area = 0.0;
    for [a, b, c] in &ring {
        area += 0.5 * ((b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0));
        soup.tri([a.0, a.1, t], [b.0, b.1, t], [c.0, c.1, t]);
        face.push(0);
        soup.tri([a.0, a.1, 0.0], [c.0, c.1, 0.0], [b.0, b.1, 0.0]);
        face.push(1);
    }
    // the ring tiles the plate, each facet facing up
    let polygon = 0.5 * chords as f64 * r * r * step.to_radians().sin();
    assert!((area - (w * h - polygon)).abs() < 1e-6 * w * h, "ring {area} of {}", w * h - polygon);
    for k in 0..4 {
        let ((x0, y0), (x1, y1)) = (corners[(k + 2) % 4], corners[(k + 3) % 4]);
        soup.quad([x0, y0, 0.0], [x1, y1, 0.0], [x1, y1, t], [x0, y0, t]);
        face.extend([2 + k; 2]);
    }
    for i in 0..chords {
        let (a, b) = (hole(i), hole((i + 1) % chords));
        soup.quad([a.0, a.1, 0.0], [a.0, a.1, t], [b.0, b.1, t], [b.0, b.1, 0.0]);
        face.extend([6; 2]);
    }
    (soup, face)
}

/// A plate 100 x 60 x 5 with a hole of 24 chords through it, its planes cut from border to border: the outline and both
/// rims of the hole creases, the hole's rulings inside. The planes' inner edges run from border to border and show no
/// line of vertices beyond them: no side tells, they bend by nothing, and read inside too. Each rim reads as two runs:
/// at two of its points an edge of the plane running out to a corner continues the rim straighter than the next chord,
/// and the walk takes it; the cut at the crease limit leaves it inside, and the rim's chords crease.
#[test]
fn a_plate_with_a_hole_has_creased_rims_and_rulings_inside() {
    let (soup, face) = plate(100.0, 60.0, 5.0, 10.0, 24);
    let b = read(&soup.turned(20.0));
    assert_eq!((b.open, b.shared, b.degenerate), (0, 0, 0));
    let bad = misread("plate", &b, &face, creases_and_inside);
    assert!(bad.is_empty(), "{bad:#?}");
    // every edge: on a border, in a crease; else inside
    let on = |e: &borders::Edge| face[e.facets[0]] != face[e.facets[1]];
    let class = |e: &borders::Edge| b.chains[e.chain].class;
    assert!(b.edges.iter().all(|e| class(e) == if on(e) { Class::Crease } else { Class::Inside }), "{:?}", tally(&b));
    // the outline (4 edges round the top, 4 round the bottom, 4 upright) and the hole's two rims of 24
    let rim = |cap: usize| b.edges.iter().filter(|e| e.facets.map(|t| face[t]).contains(&6) && e.facets.map(|t| face[t]).contains(&cap)).count();
    assert_eq!(b.edges.iter().filter(|e| on(e)).count(), 12 + 2 * 24);
    assert_eq!((rim(0), rim(1)), (24, 24));
    // the hole's rulings: 24 upright edges, inside
    let rulings = b.edges.iter().filter(|e| face[e.facets[0]] == 6 && face[e.facets[1]] == 6 && (e.length - 5.0).abs() < 1e-9);
    assert!(rulings.clone().count() == 24 && rulings.clone().all(|e| class(e) == Class::Inside));
}

/// An L bracket (legs 40 long, 5 thick, 20 deep) with a fillet of 8 chords in its inside corner (radius 5), each plane
/// cut from border to border (its sides one quad, its ends a fan from the outer corner): the outline creases, the
/// fillet's rulings inside. Its two joins read undecided, not tangent: the plane beside each is one quad across, so the
/// side read there is the bend at the plane's far border (a crease of 90 degrees), and the join bends short of both its
/// sides; a tangent join wants a line of vertices inside the plane.
#[test]
fn an_l_bracket_with_a_fillet_has_creases_and_its_joins_undecided() {
    let points: Vec<(f64, f64)> = {
        let mut p = vec![(0.0, 0.0), (40.0, 0.0), (40.0, 5.0), (10.0, 5.0)];
        p.extend((1..=8).map(|i| {
            // as the profile's arc places them
            let a = (-5f64).atan2(0.0) + (-90.0 * i as f64 / 8.0).to_radians();
            (10.0 + 5.0 * a.cos(), 10.0 + 5.0 * a.sin())
        }));
        p.extend([(5.0, 40.0), (0.0, 40.0)]);
        p
    };
    let profile = Profile::start(points[0])
        .line(points[1], 1)
        .line(points[2], 1)
        .line(points[3], 1)
        .arc((10.0, 10.0), -90.0, 8)
        .line(points[12], 1)
        .line(points[13], 1)
        .line(points[0], 1);
    let swept = profile.extrude(20.0, 1);
    let (mut soup, mut face) = (swept.soup.clone(), swept.face.clone());
    // the ends: a fan from the outer corner (the profile is star-shaped about it), the far end facing up, the near down
    for w in points[1..].windows(2) {
        let (a, b) = (w[0], w[1]);
        soup.tri([0.0, 0.0, 20.0], [a.0, a.1, 20.0], [b.0, b.1, 20.0]);
        soup.tri([0.0, 0.0, 0.0], [b.0, b.1, 0.0], [a.0, a.1, 0.0]);
        face.extend([7, 8]);
    }
    let fillet = 3;
    let b = read(&soup.turned(35.0));
    assert_eq!((b.open, b.shared, b.degenerate), (0, 0, 0));
    let joins = |c: &borders::Chain| {
        c.edges.iter().all(|&e| {
            let f = b.edges[e].facets.map(|t| face[t]);
            f[0] != f[1] && f.contains(&fillet) && !f.contains(&7) && !f.contains(&8)
        })
    };
    let bad = misread("L bracket", &b, &face, |border, class| if border { class != Class::Inside } else { class == Class::Inside });
    assert!(bad.is_empty(), "{bad:#?}");
    let (join, other): (Vec<_>, Vec<_>) = b.chains.iter().partition(|c| joins(c));
    assert_eq!(join.len(), 2, "{:?}", tally(&b));
    assert!(join.iter().all(|c| c.class == Class::Undecided), "{:#?}", join.iter().map(|c| (c.class, c.across, c.sides)).collect::<Vec<_>>());
    assert!(other.iter().all(|c| {
        let border = c.edges.iter().any(|&e| face[b.edges[e].facets[0]] != face[b.edges[e].facets[1]]);
        if border { c.class == Class::Crease } else { c.class == Class::Inside }
    }));
}

/// A plane cut in a regular grid: every chain inside it.
#[test]
fn a_plane_cut_in_a_grid_is_all_inside() {
    let soup = shapes::plane(12.0, 9.0, 6, 5).turned(30.0).moved([3.0, -2.0, 1.0]);
    let b = read(&soup);
    assert!(b.chains.len() > 10, "{} chains", b.chains.len());
    let bad = misread("plane", &b, &vec![0; soup.count()], |_, class| class == Class::Inside);
    assert!(bad.is_empty(), "{bad:#?}");
}

/// A cylinder capped at both ends, cut in rows: its rulings and rows inside, its two rims creases (closed), the caps'
/// radii and rings inside; each cap's middle a fan of facets with no area.
#[test]
fn a_capped_cylinder_has_two_rims() {
    let p = Profile::start((0.0, 0.0)).line((6.0, 0.0), 2).line((6.0, 8.0), 4).line((0.0, 8.0), 2);
    let swept = p.revolve(&shapes::steps(0.0, 360.0, 24));
    let soup = swept.soup.clone().turned(20.0);
    let b = read(&soup);
    assert_eq!(b.degenerate, 2 * 24, "{}", b.degenerate);
    let bad = misread("capped cylinder", &b, &swept.face, |border, class| if border { class == Class::Crease } else { class == Class::Inside });
    assert!(bad.is_empty(), "{bad:#?}");
    let rims: Vec<_> = b.chains.iter().filter(|c| c.class == Class::Crease).collect();
    assert_eq!(rims.len(), 2, "{:?}", tally(&b));
    assert!(rims.iter().all(|c| c.closed && c.edges.len() == 24));
}

/// A plane running tangent into a quarter fillet (6 and 12 chords), and on into another plane: both joins tangent, the
/// fillet's rulings and the planes' lines inside.
#[test]
fn a_plane_into_a_tangent_fillet_is_joined_tangent() {
    for (chords, spans) in [(6, 3), (12, 4)] {
        let p = Profile::start((0.0, 0.0)).line((6.0, 0.0), spans).arc((6.0, 5.0), 90.0, chords).tangent_line(8.0, 2);
        let swept = p.extrude(5.0, 3);
        let soup = swept.soup.clone().turned(15.0);
        let b = read(&soup);
        let name = format!("fillet in {chords}, plane in {spans}");
        let bad = misread(&name, &b, &swept.face, |border, class| if border { class == Class::Tangent } else { class == Class::Inside });
        assert!(bad.is_empty(), "{bad:#?}");
        assert_eq!(b.chains.iter().filter(|c| c.class == Class::Tangent).count(), 2, "{name}: {:?}", tally(&b));
    }
}

/// Two cones on one axis meeting at a crease of 20 degrees: under the crease limit, so the bend alone does not make it a
/// crease. Its sides are the cones' straight rulings, bending by nothing, and it bends past both: neither inside nor a
/// tangent join, it reads undecided (a crease this shallow is told from a tangent join only by its sides, and a chain
/// bending past both under the limit is not called a crease). The rings and rulings inside.
#[test]
fn two_cones_at_twenty_degrees_meet_undecided() {
    let (a, b) = (30f64.to_radians(), 50f64.to_radians());
    let mid = (5.0 + 4.0 * a.sin(), 4.0 * a.cos());
    let p = Profile::start((5.0, 0.0)).line(mid, 3).line((mid.0 + 4.0 * b.sin(), mid.1 + 4.0 * b.cos()), 3);
    let swept = p.revolve(&shapes::steps(0.0, 360.0, 36));
    let soup = swept.soup.clone().turned(40.0);
    let found = read(&soup);
    let bad = misread("cones", &found, &swept.face, |border, class| if border { class == Class::Undecided } else { class == Class::Inside });
    assert!(bad.is_empty(), "{bad:#?}");
    let join: Vec<_> = found.chains.iter().filter(|c| c.class == Class::Undecided).collect();
    assert_eq!(join.len(), 1, "{:?}", tally(&found));
    assert!(join[0].closed && join[0].edges.len() == 36 && (join[0].across.abs() - 20.0).abs() < 0.5, "{:?}", join[0].across);
    assert!(join[0].sides.iter().all(|s| s.is_some_and(|s| s.abs() < 0.01)), "{:?}", join[0].sides);
}

/// A small cylinder cut in even chords of 30 degrees but in uneven triangles: a facet spans two chords, slanting, and
/// single edges bend 40 to 70 degrees. A face cut this coarsely shows single steep edges inside it, and each edge over the
/// crease limit is read as a crease (its runs are creases whatever their length); the edges under it are not borders.
#[test]
fn a_cylinder_in_uneven_triangles_reads_its_steep_edges_as_creases() {
    let soup = shapes::uneven_cylinder(1.0, 30.0, 6, 1.0, &[1, 0, -1, 0, 1, 0]);
    let b = read(&soup);
    let steep = b.edges.iter().filter(|e| e.bend.abs() > 40.0).count();
    assert!(steep > 0 && b.edges.iter().all(|e| e.bend.abs() < 70.0));
    for (i, e) in b.edges.iter().enumerate() {
        let class = b.chains[e.chain].class;
        if e.bend.abs() > 30.0 {
            assert_eq!(class, Class::Crease, "edge {i}, bending {:.2}", e.bend);
        } else {
            assert!(!class.border(), "edge {i}, bending {:.2}, read {class:?}", e.bend);
        }
    }
}

/// Every edge of two facets in exactly one chain, in order end to end; a closed chain's last edge meets its first.
#[test]
fn chains_hold_every_edge_once_end_to_end() {
    let p = Profile::start((0.0, 0.0)).line((6.0, 0.0), 2).line((6.0, 8.0), 4).line((0.0, 8.0), 2);
    let soup = p.revolve(&shapes::steps(0.0, 360.0, 24)).soup.and(&shapes::plane(4.0, 4.0, 3, 3).moved([20.0, 0.0, 0.0]));
    let b = read(&soup);
    let mut seen = vec![0; b.edges.len()];
    for (i, c) in b.chains.iter().enumerate() {
        for w in c.edges.windows(2) {
            assert_eq!(b.edges[w[0]].ends[1], b.edges[w[1]].ends[0], "chain {i}");
        }
        if c.closed {
            assert_eq!(b.edges[*c.edges.last().unwrap()].ends[1], b.edges[c.edges[0]].ends[0], "chain {i}");
        }
        for &e in &c.edges {
            seen[e] += 1;
            assert_eq!(b.edges[e].chain, i);
        }
        let length: f64 = c.edges.iter().map(|&e| b.edges[e].length).sum();
        assert!((length - c.length).abs() < 1e-9);
    }
    assert!(seen.iter().all(|&n| n == 1));
    // the plane's open rim: 12 edges of one facet each
    assert_eq!(b.open, 12);
}
