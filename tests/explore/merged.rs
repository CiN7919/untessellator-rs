//! The regions read by merging (merged.rs) on shapes made, not stored: each region against the faces the shape was made
//! of, and the same regions whatever order the facets come in and however the part is turned.

use crate::borders::{cube, plate};
use crate::shapes::{self, Profile, Soup};
use untessellator::merged::{self, Regions};
use untessellator::mesh::Mesh;
use untessellator::watch::Watch;

fn read(soup: &Soup) -> Regions {
    merged::regions(&soup.mesh(), &Watch::none()).unwrap()
}

/// Whether the regions are the faces: each region on one face, each face one region.
fn are_the_faces(r: &Regions, face: &[usize]) -> bool {
    let mut of_region = std::collections::HashMap::new();
    let mut of_face = std::collections::HashMap::new();
    for (f, (&g, &k)) in r.region.iter().zip(face).enumerate() {
        if *of_region.entry(g).or_insert(k) != k || *of_face.entry(k).or_insert(g) != g {
            eprintln!("facet {f}: region {g}, face {k}");
            return false;
        }
    }
    true
}

/// An L bracket (legs 40 long, 5 thick, 20 deep) with a fillet of 8 chords in its inside corner (radius 5), each plane
/// cut from border to border (its sides one quad, its ends a fan from the outer corner); faces: the profile's
/// segments 0 to 6 (3 the fillet), 7 and 8 the ends.
fn bracket() -> (Soup, Vec<usize>) {
    let points: Vec<(f64, f64)> = {
        let mut p = vec![(0.0, 0.0), (40.0, 0.0), (40.0, 5.0), (10.0, 5.0)];
        p.extend((1..=8).map(|i| {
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
    for w in points[1..].windows(2) {
        let (a, b) = (w[0], w[1]);
        soup.tri([0.0, 0.0, 20.0], [a.0, a.1, 20.0], [b.0, b.1, 20.0]);
        soup.tri([0.0, 0.0, 0.0], [b.0, b.1, 0.0], [a.0, a.1, 0.0]);
        face.extend([7, 8]);
    }
    (soup.turned(35.0), face)
}

/// Two cones on one axis meeting at a crease of 20 degrees, rings and rulings in 3 x 36.
fn cones() -> (Soup, Vec<usize>) {
    let (a, b) = (30f64.to_radians(), 50f64.to_radians());
    let mid = (5.0 + 4.0 * a.sin(), 4.0 * a.cos());
    let p = Profile::start((5.0, 0.0)).line(mid, 3).line((mid.0 + 4.0 * b.sin(), mid.1 + 4.0 * b.cos()), 3);
    let swept = p.revolve(&shapes::steps(0.0, 360.0, 36));
    (swept.soup.clone().turned(40.0), swept.face.clone())
}

/// A prism whose roof is two planes meeting at `deg`, each cut in a grid; its ends fans from their middle.
fn roof(deg: f64) -> (Soup, Vec<usize>) {
    let half = 0.5 * deg.to_radians();
    let top = 5.0 + 15.0 * half.tan();
    let pts = [(0.0, 0.0), (30.0, 0.0), (30.0, 5.0), (15.0, top), (0.0, 5.0)];
    let profile = Profile::start(pts[0]).line(pts[1], 6).line(pts[2], 1).line(pts[3], 5).line(pts[4], 5).line(pts[0], 1);
    let swept = profile.extrude(20.0, 4);
    let (mut soup, mut face) = (swept.soup.clone(), swept.face.clone());
    let mut ring: Vec<(f64, f64)> = Vec::new();
    for (k, steps) in [(0usize, 6usize), (1, 1), (2, 5), (3, 5), (4, 1)] {
        let (p, q) = (pts[k], pts[(k + 1) % 5]);
        for s in 0..steps {
            let u = s as f64 / steps as f64;
            ring.push((p.0 + u * (q.0 - p.0), p.1 + u * (q.1 - p.1)));
        }
    }
    let c = (ring.iter().map(|p| p.0).sum::<f64>() / ring.len() as f64, ring.iter().map(|p| p.1).sum::<f64>() / ring.len() as f64);
    for k in 0..ring.len() {
        let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
        soup.tri([c.0, c.1, 20.0], [a.0, a.1, 20.0], [b.0, b.1, 20.0]);
        soup.tri([c.0, c.1, 0.0], [b.0, b.1, 0.0], [a.0, a.1, 0.0]);
        face.extend([10, 11]);
    }
    (soup.turned(25.0), face)
}

/// One plane made of two faces cut in different grids (an open sheet): x 0..10 in 5 columns, diagonals one way; x 10..20
/// in 2 columns, diagonals the other way; both in 4 rows of 3.
fn two_grids() -> (Soup, Vec<usize>) {
    let mut soup = Soup::default();
    let mut face = Vec::new();
    for (x0, x1, cols, fid, flip) in [(0.0, 10.0, 5usize, 0usize, false), (10.0, 20.0, 2, 1, true)] {
        for i in 0..cols {
            for j in 0..4 {
                let xa = x0 + (x1 - x0) * i as f64 / cols as f64;
                let xb = x0 + (x1 - x0) * (i + 1) as f64 / cols as f64;
                let (ya, yb) = (3.0 * j as f64, 3.0 * (j + 1) as f64);
                let (p, q, r, s) = ([xa, ya, 0.0], [xb, ya, 0.0], [xb, yb, 0.0], [xa, yb, 0.0]);
                if flip {
                    soup.tri(p, q, s);
                    soup.tri(q, r, s);
                } else {
                    soup.tri(p, q, r);
                    soup.tri(p, r, s);
                }
                face.extend([fid, fid]);
            }
        }
    }
    (soup.turned(20.0), face)
}

/// A plane running tangent into a quarter fillet in `chords`, and on into another plane.
fn fillet(chords: usize, spans: usize) -> (Soup, Vec<usize>) {
    let p = Profile::start((0.0, 0.0)).line((6.0, 0.0), spans).arc((6.0, 5.0), 90.0, chords).tangent_line(8.0, 2);
    let swept = p.extrude(5.0, 3);
    (swept.soup.clone().turned(15.0), swept.face.clone())
}

/// A cylinder capped at both ends, cut in rows; each cap's middle a fan of facets with no area.
fn capped() -> (Soup, Vec<usize>) {
    let p = Profile::start((0.0, 0.0)).line((6.0, 0.0), 2).line((6.0, 8.0), 4).line((0.0, 8.0), 2);
    let swept = p.revolve(&shapes::steps(0.0, 360.0, 24));
    (swept.soup.clone().turned(20.0), swept.face.clone())
}

/// A plate 100 x 60 x 5 whose hole (radius 10, 24 chords) has a 45 degree chamfer 2 deep at its top: the hole's wall
/// one row up to 3, the chamfer one row of quads from there to the top, each plane cut from border to border. Faces: 0
/// top, 1 bottom, 2 to 5 the sides, 6 the hole, 7 the chamfer.
fn chamfered() -> (Soup, Vec<usize>) {
    let (w, h, t, r, c, chords): (f64, f64, f64, f64, f64, usize) = (100.0, 60.0, 5.0, 10.0, 2.0, 24);
    let (cx, cy) = (0.5 * w, 0.5 * h);
    let corners = [(w, h), (0.0, h), (0.0, 0.0), (w, 0.0)];
    let mut at: Vec<f64> = corners.iter().map(|&(x, y)| (y - cy).atan2(x - cx).to_degrees()).collect();
    for k in 1..4 {
        while at[k] < at[k - 1] {
            at[k] += 360.0;
        }
    }
    let step = 360.0 / chords as f64;
    let hole_angle = |i: usize| at[0] + 0.5 * step + step * i as f64;
    let hole = |i: usize, rr: f64| {
        let a = hole_angle(i).to_radians();
        (cx + rr * a.cos(), cy + rr * a.sin())
    };
    let half = |j: usize| 0.5 * (at[j] + if j + 1 < 4 { at[j + 1] } else { at[0] + 360.0 });
    // the ring's facets: (a point of the hole or a corner, its number) x 3
    let mut ring: Vec<[(bool, usize); 3]> = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < chords || j < 4 {
        if j < 4 && (i == chords || half(j) < hole_angle(i + 1) - 0.5 * step) {
            ring.push([(true, i % chords), (false, j % 4), (false, (j + 1) % 4)]);
            j += 1;
        } else {
            ring.push([(true, (i + 1) % chords), (true, i % chords), (false, j % 4)]);
            i += 1;
        }
    }
    let point = |p: (bool, usize), rr: f64| if p.0 { hole(p.1, rr) } else { corners[p.1] };
    let mut soup = Soup::default();
    let mut face = Vec::new();
    for [a, b, cc] in &ring {
        let (a1, b1, c1) = (point(*a, r + c), point(*b, r + c), point(*cc, r + c));
        soup.tri([a1.0, a1.1, t], [b1.0, b1.1, t], [c1.0, c1.1, t]);
        face.push(0);
        let (a0, b0, c0) = (point(*a, r), point(*b, r), point(*cc, r));
        soup.tri([a0.0, a0.1, 0.0], [c0.0, c0.1, 0.0], [b0.0, b0.1, 0.0]);
        face.push(1);
    }
    for k in 0..4 {
        let ((x0, y0), (x1, y1)) = (corners[(k + 2) % 4], corners[(k + 3) % 4]);
        soup.quad([x0, y0, 0.0], [x1, y1, 0.0], [x1, y1, t], [x0, y0, t]);
        face.extend([2 + k; 2]);
    }
    for i in 0..chords {
        let (a, b) = (hole(i, r), hole((i + 1) % chords, r));
        soup.quad([a.0, a.1, 0.0], [a.0, a.1, t - c], [b.0, b.1, t - c], [b.0, b.1, 0.0]);
        face.extend([6; 2]);
        let (a2, b2) = (hole(i, r + c), hole((i + 1) % chords, r + c));
        soup.quad([a.0, a.1, t - c], [a2.0, a2.1, t], [b2.0, b2.1, t], [b.0, b.1, t - c]);
        face.extend([7; 2]);
    }
    (soup.turned(20.0), face)
}

/// A small cylinder cut in even chords of 30 degrees but in uneven triangles.
fn uneven() -> Soup {
    shapes::uneven_cylinder(1.0, 30.0, 6, 1.0, &[1, 0, -1, 0, 1, 0])
}

/// A box, each face one quad (two facets across its diagonal): each face a region, its edges creases.
#[test]
fn a_box_is_its_six_faces() {
    let (soup, face) = cube(10.0, 1);
    let r = read(&soup);
    assert!(r.count == 6 && are_the_faces(&r, &face), "{} regions", r.count);
}

/// A plate with a round hole, each plane cut from border to border: its seven faces. The planes' facets show no vertex
/// inside, but every border creases.
#[test]
fn a_plate_with_a_hole_is_its_seven_faces() {
    let (soup, face) = plate(100.0, 60.0, 5.0, 10.0, 24);
    let r = read(&soup);
    assert!(r.count == 7 && are_the_faces(&r, &face), "{} regions", r.count);
}

/// Two cones meeting at a crease of 20 degrees, under BEND_MAX: each cone's straight rulings show its turning, and the
/// join turns past it. Two regions.
#[test]
fn two_cones_at_twenty_degrees_are_two_regions() {
    let (soup, face) = cones();
    let r = read(&soup);
    assert!(r.count == 2 && are_the_faces(&r, &face), "{} regions", r.count);
}

/// A roof of two planes meeting at 12 degrees, each cut in a grid, on a prism: its seven faces (the planes' vertices
/// inside them show them flat, and the ridge turns past that).
#[test]
fn two_planes_at_twelve_degrees_are_two_regions() {
    let (soup, face) = roof(12.0);
    let r = read(&soup);
    assert!(r.count == 7 && are_the_faces(&r, &face), "{} regions", r.count);
}

/// A plane running tangent into a quarter fillet and on into another plane: three regions, with the fillet in 6 chords
/// and in 12.
#[test]
fn a_tangent_fillet_between_two_planes_is_three_regions() {
    for (chords, spans) in [(6, 3), (12, 4)] {
        let (soup, face) = fillet(chords, spans);
        let r = read(&soup);
        assert!(r.count == 3 && are_the_faces(&r, &face), "{chords} chords: {} regions", r.count);
    }
}

/// A cylinder capped at both ends, each cap's middle a fan of facets of no area: the caps' facets of area meet through
/// them coplanar and are one atom each. Three regions.
#[test]
fn a_capped_cylinder_is_three_regions() {
    let (soup, face) = capped();
    let r = read(&soup);
    assert!(r.count == 3 && are_the_faces(&r, &face), "{} regions", r.count);
}

/// An L bracket with a fillet of 8 chords, its planes cut from border to border: its nine faces. The fillet's chords are
/// flat pieces of one quad each, with no vertex inside: nothing reads between them, and their facets across each
/// chord are alike, so they merge; the planes' facets beside the fillet are not alike with the fillet's.
#[test]
fn an_l_bracket_with_a_fillet_is_its_nine_faces() {
    let (soup, face) = bracket();
    let r = read(&soup);
    assert!(r.count == 9 && are_the_faces(&r, &face), "{} regions", r.count);
}

/// One plane made of two faces cut in different grids: one region. Coplanar facets are one atom however the plane is
/// cut, and a border inside a plane bends by nothing: no reading can find it.
#[test]
fn one_plane_of_two_grids_is_one_region() {
    let (soup, _) = two_grids();
    assert_eq!(read(&soup).count, 1);
}

/// A plate whose hole has a 45 degree chamfer of one row: its eight faces. The chamfer's strips (each a trapezoid of two
/// unlike halves, no vertex inside) are alike as wholes, strip by strip.
#[test]
fn a_plate_with_a_chamfered_hole_is_its_eight_faces() {
    let (soup, face) = chamfered();
    let r = read(&soup);
    assert!(r.count == 8 && are_the_faces(&r, &face), "{} regions", r.count);
}

/// A small cylinder in even chords of 30 degrees cut in uneven triangles: single edges bend 40 to 70 degrees (creases,
/// whatever their length), and the facets differ from one another. A face cut this coarsely and unevenly is not read:
/// it falls into the pieces its creases and unlike facets leave, and how many hangs on the last bits of its corners (the
/// same shape stored in single precision falls into 37).
#[test]
fn an_uneven_cylinder_falls_apart() {
    let r = read(&uneven());
    assert_eq!(r.count, 43);
}

/// The regions of `soup`, as each facet of `soup` sees them, read from `other`: the same facets in another order and
/// turned. Each facet found by its corners as a set.
fn as_read_from(soup: &Soup, other: &Soup, turn: impl Fn([f64; 3]) -> [f64; 3]) -> Vec<u32> {
    let key = |s: &Soup, t: usize, turned: bool| {
        let mut c: Vec<[u64; 3]> = (0..3)
            .map(|k| {
                let p = [s.0[9 * t + 3 * k], s.0[9 * t + 3 * k + 1], s.0[9 * t + 3 * k + 2]];
                let p = if turned { turn(p) } else { p };
                p.map(f64::to_bits)
            })
            .collect();
        c.sort_unstable();
        c
    };
    let at: std::collections::HashMap<Vec<[u64; 3]>, usize> = (0..other.count()).map(|t| (key(other, t, false), t)).collect();
    let r = read(other);
    (0..soup.count()).map(|t| r.region[at[&key(soup, t, true)]]).collect()
}

/// Whether two numberings of the facets make the same regions.
fn same_regions(a: &[u32], b: &[u32]) -> bool {
    let mut ab = std::collections::HashMap::new();
    let mut ba = std::collections::HashMap::new();
    a.iter().zip(b).all(|(&x, &y)| *ab.entry(x).or_insert(y) == y && *ba.entry(y).or_insert(x) == x)
}

/// The same regions whatever order the facets come in (each one's corners turned round too) and with the part turned
/// (a third of a turn about the diagonal, x to y to z: every coordinate kept exactly).
#[test]
fn the_regions_do_not_hang_on_the_facets_order_or_the_parts_turn() {
    let turn = |[x, y, z]: [f64; 3]| [z, x, y];
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/SampleBracket.stl");
    let sample = Soup(untessellator::stl::load(&path).unwrap());
    let all = [
        cube(10.0, 1).0,
        plate(100.0, 60.0, 5.0, 10.0, 24).0,
        bracket().0,
        cones().0,
        roof(12.0).0,
        fillet(6, 3).0,
        capped().0,
        chamfered().0,
        uneven(),
        sample,
    ];
    for (i, soup) in all.iter().enumerate() {
        let plain = read(soup).region;
        for seed in [7, 31] {
            let other = soup.clone().shuffled(seed).map(turn);
            let got = as_read_from(soup, &other, turn);
            assert!(same_regions(&plain, &got), "shape {i}, seed {seed}");
        }
    }
}

/// Two bodies that own a wall keep their regions apart, each its own faces: two boxes on one base, and two tubes of
/// unlike length on one base, whose walls are both's up to the shorter one's top and go on as the longer one's. The
/// wall's facets are in the mesh once for each.
#[test]
fn a_wall_two_bodies_own_is_in_a_region_of_each() {
    let tube = |up: usize| {
        let z = 2.0 * up as f64;
        let p = Profile::start((4.0, 0.0)).line((6.0, 0.0), 2).line((6.0, z), up).line((4.0, z), 2).line((4.0, 0.0), up);
        let swept = p.revolve(&shapes::steps(0.0, 360.0, 24));
        // the corners after a whole turn those of none, to the bit
        (swept.soup.map(|p| p.map(|c| if c.abs() < 1e-9 { 0.0 } else { c })), swept.face)
    };
    let (one, face) = cube(10.0, 4);
    let high = one.clone().map(|[x, y, z]| [x, y, 1.7 * z]);
    for (name, (a, of_a), (b, of_b)) in [("boxes", (one, face.clone()), (high, face)), ("tubes", tube(4), tube(8))] {
        let faces = 1 + of_a.iter().max().unwrap();
        let soup = a.and(&b);
        let face: Vec<u32> = of_a.iter().copied().chain(of_b.iter().map(|f| f + faces)).map(|f| f as u32).collect();
        let (repeated, copies) = (soup.mesh().repeated, soup.mesh().copies.len());
        assert!(repeated == 0 && copies > 0, "{name}: {repeated} left out, {copies} there twice");
        // which copy of a facet is whose is nothing's to tell: each region by its facets' corners
        let regions = |soup: &Soup, of: &[u32]| {
            let mut all = std::collections::HashMap::<u32, Vec<Vec<[u64; 3]>>>::new();
            for (t, facet) in soup.mesh().positions.chunks(9).enumerate() {
                let mut corners: Vec<[u64; 3]> = facet.chunks(3).map(|p| [p[0], p[1], p[2]].map(f64::to_bits)).collect();
                corners.sort_unstable();
                all.entry(of[t]).or_default().push(corners);
            }
            let mut all: Vec<_> = all.into_values().collect();
            all.iter_mut().for_each(|r| r.sort_unstable());
            all.sort_unstable();
            all
        };
        let wanted = regions(&soup, &face);
        for m in [&soup, &soup.clone().shuffled(7)] {
            let r = read(m);
            assert!(regions(m, &r.region) == wanted, "{name}: {} regions of {}", r.count, wanted.len());
        }
    }
}

#[test]
fn a_mesh_with_no_facets_has_no_regions() {
    let mesh = Mesh::new(Vec::new());
    if let Ok(mesh) = mesh {
        assert_eq!(merged::regions(&mesh, &Watch::none()).unwrap().count, 0);
    }
}
