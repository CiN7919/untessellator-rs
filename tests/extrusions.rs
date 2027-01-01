//! Linear extrusions read from the facets (painting::extrusions, rfc/0007-linear-extrusions.md, 8), on parts made here,
//! where it is known of each facet which face it is on: prisms on outlines of splines, spirals, ellipses, arcs and lines,
//! straight and askew, their ends slanted, their facets even and uneven, in a file's own precision. Every such face is
//! found, whole and in one piece, and nothing else is: no arc, no line, no face that only looks like one. And the planes and
//! cylinders read from the same walls (painting::standing; 9 there), each a whole face.

use std::collections::BTreeSet;
use std::f64::consts::{PI, TAU};
use untessellator::geom::{V3, cross, dot, norm, normalize, sub};
use untessellator::mesh::Mesh;
use untessellator::painting::{self, Patched};
use untessellator::surface::Surface;
use untessellator::watch::Watch;
use untessellator::{pipeline, pipeline::Options, step};
use untessellator_shapes::catalogue::{CHANGES, SHAPES, made};
use untessellator_shapes::{Rng, Soup};

type P2 = [f64; 2];

#[derive(Clone, Copy, Debug, PartialEq)]
enum On {
    Line,
    Arc,
    /// Neither: an extrusion's.
    Free,
    Cap,
}

/// One face of an outline: its curve over 0..1, and the outline's points on it, at these parameters.
struct Piece {
    on: On,
    at: Box<dyn Fn(f64) -> P2>,
    ts: Vec<f64>,
}

fn even(n: usize) -> Vec<f64> {
    (0..=n).map(|i| i as f64 / n as f64).collect()
}

/// `n` steps, each up to a third longer or shorter than the even one.
fn uneven(n: usize, seed: u64) -> Vec<f64> {
    let mut r = Rng::new(seed);
    (0..=n).map(|i| if i == 0 || i == n { i as f64 / n as f64 } else { (i as f64 + r.range(-0.16, 0.16)) / n as f64 }).collect()
}

fn free(ts: Vec<f64>, at: impl Fn(f64) -> P2 + 'static) -> Piece {
    Piece { on: On::Free, at: Box::new(at), ts }
}

fn line(a: P2, b: P2) -> Piece {
    Piece { on: On::Line, at: Box::new(move |t| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]), ts: even(1) }
}

/// The arc about `c` of radius `r`, from `a0` to `a1` (radians).
fn arc(c: P2, r: f64, a0: f64, a1: f64, n: usize) -> Piece {
    Piece {
        on: On::Arc,
        at: Box::new(move |t| {
            let a = a0 + (a1 - a0) * t;
            [c[0] + r * a.cos(), c[1] + r * a.sin()]
        }),
        ts: even(n),
    }
}

fn bezier(n: usize, p: [P2; 4]) -> Piece {
    free(even(n), move |t| {
        let u = 1.0 - t;
        let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        [0, 1].map(|k| (0..4).map(|i| w[i] * p[i][k]).sum())
    })
}

/// A part, and of each facet the face it is on (`faces`' index).
struct Part {
    soup: Soup,
    of: Vec<usize>,
    faces: Vec<On>,
    /// The way the prism goes, and the outline's true curves with it, to hold the found surfaces to.
    along: V3,
}

fn turn(a: P2, b: P2, c: P2) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// The outline cut into triangles, an ear at a time (its points anticlockwise).
fn ears(points: &[P2]) -> Vec<[usize; 3]> {
    let mut left: Vec<usize> = (0..points.len()).collect();
    let mut out = Vec::new();
    while left.len() > 3 {
        let n = left.len();
        let ear = |i: usize| {
            let [a, b, c] = [left[(i + n - 1) % n], left[i], left[(i + 1) % n]];
            let [p, q, r] = [points[a], points[b], points[c]];
            turn(p, q, r) > 0.0
                && left.iter().all(|&k| {
                    let x = points[k];
                    [a, b, c].contains(&k) || turn(p, q, x) < 0.0 || turn(q, r, x) < 0.0 || turn(r, p, x) < 0.0
                })
        };
        let i = (0..n).find(|&i| ear(i)).expect("an outline that does not cross itself has an ear");
        out.push([left[(i + n - 1) % n], left[i], left[(i + 1) % n]]);
        left.remove(i);
    }
    out.push([left[0], left[1], left[2]]);
    out
}

/// The prism on a closed outline (anticlockwise) going `along`, from `ends(p)[0]` to `ends(p)[1]` of it at the outline's
/// point `p`, each wall in `rows` rows.
fn prism(outline: &[Piece], along: V3, rows: usize, ends: impl Fn(P2) -> [f64; 2]) -> Part {
    let mut points: Vec<P2> = Vec::new();
    let mut side: Vec<usize> = Vec::new();
    for (i, piece) in outline.iter().enumerate() {
        for &t in &piece.ts[..piece.ts.len() - 1] {
            points.push((piece.at)(t));
            side.push(i);
        }
    }
    let n = points.len();
    let at = |i: usize, share: f64| {
        let (p, [lo, hi]) = (points[i % n], ends(points[i % n]));
        let h = lo + (hi - lo) * share;
        [p[0] + along[0] * h, p[1] + along[1] * h, along[2] * h]
    };
    let (mut soup, mut of) = (Soup::default(), Vec::new());
    for (i, &face) in side.iter().enumerate() {
        for r in 0..rows {
            let (a, b) = (r as f64 / rows as f64, (r + 1) as f64 / rows as f64);
            soup.quad(at(i, a), at(i + 1, a), at(i + 1, b), at(i, b));
            of.extend([face; 2]);
        }
    }
    let mut faces: Vec<On> = outline.iter().map(|p| p.on).collect();
    for [a, b, c] in ears(&points) {
        soup.tri(at(a, 1.0), at(b, 1.0), at(c, 1.0));
        soup.tri(at(c, 0.0), at(b, 0.0), at(a, 0.0));
        of.extend([faces.len(); 2]);
    }
    faces.push(On::Cap);
    Part { soup, of, faces, along: normalize(along) }
}

/// The mesh as an STL file holds it, in single precision.
fn filed(soup: &Soup) -> Mesh {
    Mesh::new(soup.0.iter().map(|&x| f64::from(x as f32)).collect()).unwrap()
}

/// What reading a part found.
struct Found {
    mesh: Mesh,
    all: Vec<Patched>,
}

fn read(soup: &Soup) -> Found {
    let mesh = filed(soup);
    let all = painting::extrusions(&mesh, None, &Watch::none()).unwrap();
    let mut taken = vec![false; mesh.count];
    for p in &all {
        let way = p.surface.extrusion().expect("an extrusion goes one way");
        assert!(norm(way) > 0.0);
        for &t in &p.facets {
            assert!(!std::mem::replace(&mut taken[t], true), "facet {t} is in two extrusions");
            for c in 0..3 {
                let off = p.surface.distance(mesh.corner(t, c));
                assert!(off <= mesh.exact(), "facet {t} is {off:.2e} off its extrusion, tolerance {:.2e}", mesh.exact());
            }
        }
    }
    Found { mesh, all }
}

/// Every free face of the part is found whole, in `pieces` extrusions in all, each on one face alone, going the prism's way.
fn whole(name: &str, part: &Part, pieces: usize) {
    let found = read(&part.soup);
    let mut covered = vec![0; part.faces.len()];
    for p in &found.all {
        let face = part.of[p.facets[0]];
        assert!(p.facets.iter().all(|&t| part.of[t] == face), "{name}: an extrusion of facets of several faces");
        assert_eq!(part.faces[face], On::Free, "{name}: an extrusion of {} facets on a {:?}", p.facets.len(), part.faces[face]);
        covered[face] += p.facets.len();
        let way = normalize(p.surface.extrusion().unwrap());
        assert!(norm(cross(way, part.along)) < 1e-3, "{name}: an extrusion along {way:?}, not {:?}", part.along);
    }
    for (f, &on) in part.faces.iter().enumerate().filter(|&(_, &on)| on == On::Free) {
        let own = part.of.iter().filter(|&&x| x == f).count();
        assert_eq!(covered[f], own, "{name}: face {f} ({on:?}), {} of its {own} facets found", covered[f]);
    }
    assert_eq!(found.all.len(), pieces, "{name}: found in {} pieces", found.all.len());
}

/// Nothing is found.
fn none(name: &str, soup: &Soup) {
    let found = read(soup);
    let sizes: Vec<usize> = found.all.iter().map(|p| p.facets.len()).collect();
    assert!(sizes.is_empty(), "{name}: {sizes:?} facets of {} taken for extrusions", found.mesh.count);
}

fn upright(outline: &[Piece], height: f64, rows: usize) -> Part {
    prism(outline, [0.0, 0.0, 1.0], rows, move |_| [0.0, height])
}

/// A plate 40 wide whose upper side is an S-shaped curve.
fn ogee(ts: Vec<f64>) -> Vec<Piece> {
    let s = |t: f64| [40.0 - 40.0 * t, 12.0 + 4.0 * (1.5 * PI * t).cos() + 3.0 * t * t];
    let (a, b) = (s(0.0), s(1.0));
    vec![line([0.0, 0.0], [40.0, 0.0]), line([40.0, 0.0], a), free(ts, s), line(b, [0.0, 0.0])]
}

fn ellipse(c: P2, r: P2, from: f64, to: f64, ts: Vec<f64>) -> Piece {
    free(ts, move |t| {
        let a = from + (to - from) * t;
        [c[0] + r[0] * a.cos(), c[1] + r[1] * a.sin()]
    })
}

#[test]
fn a_moulding_is_one_face_however_it_is_meshed() {
    whole("even", &upright(&ogee(even(40)), 25.0, 1), 1);
    whole("in rows", &upright(&ogee(even(40)), 25.0, 7), 1);
    whole("uneven", &upright(&ogee(uneven(40, 3)), 25.0, 2), 1);
    whole("coarse", &upright(&ogee(even(20)), 25.0, 1), 1);
    whole("fine", &upright(&ogee(even(200)), 25.0, 1), 1);
}

#[test]
fn a_moulding_with_slanted_ends_and_askew_is_one_face() {
    whole("slanted ends", &prism(&ogee(even(40)), [0.0, 0.0, 1.0], 1, |p| [0.2 * p[0], 30.0 - 0.3 * p[1]]), 1);
    whole("slanted ends, in rows", &prism(&ogee(even(40)), [0.0, 0.0, 1.0], 3, |p| [0.2 * p[0], 30.0 - 0.3 * p[1]]), 1);
    whole("askew", &prism(&ogee(even(40)), [0.3, 0.5, 1.0], 2, |_| [0.0, 20.0]), 1);
}

#[test]
fn a_part_is_read_the_same_turned_moved_and_scaled() {
    let part = upright(&ogee(even(40)), 25.0, 2);
    let placed = |soup: Soup, along: V3| Part { soup, of: part.of.clone(), faces: part.faces.clone(), along: normalize(along) };
    let turned = part.soup.clone().rotated([31.0, 47.0, 113.0]);
    // the way the walls go: from the first quad's first corner to its last
    let way = |s: &Soup| sub([s.0[15], s.0[16], s.0[17]], [s.0[0], s.0[1], s.0[2]]);
    whole("turned", &placed(turned.clone(), way(&turned)), 1);
    whole("far off", &placed(part.soup.clone().moved([900.0, -700.0, 400.0]), [0.0, 0.0, 1.0]), 1);
    for k in [0.001, 0.05, 1000.0] {
        whole(&format!("times {k}"), &placed(turned.clone().scaled(k), way(&turned)), 1);
    }
}

/// An ellipse's quarters bend like no circle: a prism on one is two extrusions, each going half round.
#[test]
fn an_elliptical_bore_and_boss_are_two_halves() {
    let all = |n: usize| vec![ellipse([0.0, 0.0], [12.0, 7.0], 0.0, TAU, even(n))];
    whole("boss", &upright(&all(72), 10.0, 1), 2);
    whole("slender", &upright(&[ellipse([0.0, 0.0], [30.0, 4.0], 0.0, TAU, even(120))], 10.0, 1), 2);
    let inside = Soup(upright(&all(64), 10.0, 1).soup.tris().iter().take(128).flat_map(|t| [t[0], t[2], t[1]].into_iter().flatten()).collect());
    let found = read(&inside);
    assert_eq!(found.all.iter().map(|p| p.facets.len()).sum::<usize>(), 128, "the bore's facets");
    assert_eq!(found.all.len(), 2);
}

/// Curves that meet in corners, or smoothly in arcs and lines: each is a face of its own, the arcs and lines the painter's.
#[test]
fn each_curve_of_an_outline_is_a_face_of_its_own() {
    // a leaf: two curves meeting in two corners
    let leaf = [bezier(30, [[0.0, 0.0], [10.0, -9.0], [25.0, -6.0], [34.0, 3.0]]), bezier(30, [[34.0, 3.0], [22.0, 12.0], [6.0, 11.0], [0.0, 0.0]])];
    whole("leaf", &upright(&leaf, 8.0, 1), 2);
    // a spiral that eases a line into an arc, as a road's bend: curvature rising evenly from none
    let eased = |t: f64| {
        let (len, bend) = (20.0 * t, 1.0 / (2.0 * 20.0 * 15.0));
        let m = 400;
        let mut p = [30.0, 0.0];
        for i in 0..m {
            let s = len * (i as f64 + 0.5) / m as f64;
            p[0] += len / m as f64 * (bend * s * s).cos();
            p[1] += len / m as f64 * (bend * s * s).sin();
        }
        p
    };
    let (end, a) = (eased(1.0), 20.0 / 30.0);
    let c = [end[0] - 15.0 * f64::sin(a), end[1] + 15.0 * f64::cos(a)];
    let top = [c[0], c[1] + 15.0];
    let road = [
        line([0.0, 0.0], [30.0, 0.0]),
        free(even(24), eased),
        arc(c, 15.0, a - PI / 2.0, PI / 2.0, 30),
        line(top, [0.0, top[1]]),
        line([0.0, top[1]], [0.0, 0.0]),
    ];
    whole("line, spiral, arc", &upright(&road, 12.0, 1), 1);
    // ellipses' halves joined by arcs: a slot with elliptical ends
    let slot = [
        line([-20.0, -6.0], [20.0, -6.0]),
        ellipse([20.0, 0.0], [10.0, 6.0], -PI / 2.0, PI / 2.0, even(28)),
        line([20.0, 6.0], [-20.0, 6.0]),
        ellipse([-20.0, 0.0], [10.0, 6.0], PI / 2.0, 1.5 * PI, even(28)),
    ];
    whole("slot", &upright(&slot, 9.0, 1), 2);
}

/// A wing's section: its points crowd at the nose, where it bends the most.
#[test]
fn a_wing_section_is_found_whole() {
    let thick = |x: f64| 0.6 * (0.2969 * x.sqrt() - 0.126 * x - 0.3516 * x * x + 0.2843 * x * x * x - 0.1036 * x.powi(4));
    let side = move |s: f64| {
        free(even(36), move |t| {
            let x = if s > 0.0 { 0.5 + 0.5 * (PI * t).cos() } else { 0.5 - 0.5 * (PI * t).cos() };
            [100.0 * x, s * 100.0 * thick(x)]
        })
    };
    let part = upright(&[side(1.0), side(-1.0)], 60.0, 1);
    let found = read(&part.soup);
    let facets: usize = found.all.iter().map(|p| p.facets.len()).sum();
    // (the two sides go smoothly one into the other at the nose, so where they part is free)
    assert!(found.all.iter().all(|p| p.facets.iter().all(|&t| part.faces[part.of[t]] == On::Free)));
    assert_eq!(facets, 144, "the wing's facets found");
    assert!(found.all.len() <= 3, "found in {} pieces", found.all.len());
}

/// A sheet folded to and fro in one curve: walls near each other, inside and outside, each its own.
#[test]
fn a_corrugated_sheet_is_two_faces() {
    let wave = |x: f64| 5.0 * (TAU * x / 30.0).sin();
    let sheet = [
        free(even(120), move |t| [90.0 * t, wave(90.0 * t)]),
        line([90.0, wave(90.0)], [90.0, wave(90.0) + 1.0]),
        free(even(120), move |t| [90.0 - 90.0 * t, wave(90.0 - 90.0 * t) + 1.0]),
        line([0.0, 1.0], [0.0, 0.0]),
    ];
    whole("corrugated", &upright(&sheet, 40.0, 1), 2);
}

/// The same however finely the wave is cut, down to where a file's rounding shows in how it bends.
#[test]
fn a_finely_cut_wave_is_not_split() {
    for n in [240, 400, 600, 900] {
        let wave = |x: f64| 5.0 * (TAU * x / 30.0).sin();
        let sheet = [
            free(even(n), move |t| [90.0 * t, wave(90.0 * t)]),
            line([90.0, wave(90.0)], [90.0, 20.0]),
            line([90.0, 20.0], [0.0, 20.0]),
            line([0.0, 20.0], [0.0, 0.0]),
        ];
        whole(&format!("in {n}"), &upright(&sheet, 40.0, 1), 1);
    }
}

/// A solid of rings of `n` points on an ellipse, each at a height, so far inside it, and turned by a share of a step; and how
/// many facets lie between two rings.
fn ringed(n: usize, rings: &[(f64, f64, f64)]) -> (Soup, usize) {
    let at = |r: usize, k: usize| {
        let (z, inside, turned) = rings[r];
        let a = TAU * ((k % n) as f64 + turned) / n as f64;
        let normal = normalize([7.0 * a.cos(), 12.0 * a.sin(), 0.0]);
        [12.0 * a.cos() - inside * normal[0], 7.0 * a.sin() - inside * normal[1], z]
    };
    let mut soup = Soup::default();
    let last = rings.len() - 1;
    for k in 0..n {
        for r in 0..last {
            soup.tri(at(r, k), at(r, k + 1), at(r + 1, k));
            soup.tri(at(r, k + 1), at(r + 1, k + 1), at(r + 1, k));
        }
        soup.tri([0.0, 0.0, rings[0].0], at(0, k + 1), at(0, k));
        soup.tri([0.0, 0.0, rings[last].0], at(last, k), at(last, k + 1));
    }
    (soup, 2 * n)
}

/// The middle of a barrel, between two rings alike, is straight; the bands above and below, whose facets lie askew and are in no
/// wall, go on smoothly from it and are as high: it is a slice of a face bent both ways. A straight wall whose two edges are
/// rounded goes on as smoothly, into low facets: it is a face.
#[test]
fn a_barrels_middle_is_none_and_a_wall_rounded_at_both_ends_is_one() {
    let barrel: Vec<(f64, f64, f64)> = (-4..4)
        .map(|r| (2.0 * f64::from(r) + 1.0, 0.03 * f64::from((2 * r + 1i32).pow(2) - 1) / 2.0, if r == -1 || r == 0 { 0.0 } else { 0.5 }))
        .collect();
    none("barrel", &ringed(60, &barrel).0);
    let round = |i: usize| (0.25 * PI / 6.0 * 2.0 * i as f64).sin_cos();
    let mut wall: Vec<(f64, f64, f64)> = (0..=6).map(|i| round(6 - i)).map(|(s, c)| (1.0 - s, 1.0 - c, 0.0)).collect();
    wall.extend((0..=6).map(round).map(|(s, c)| (20.0 + s, 1.0 - c, 0.0)));
    let (soup, own) = ringed(60, &wall);
    let found = read(&soup);
    let sizes: Vec<usize> = found.all.iter().map(|p| p.facets.len()).collect();
    assert_eq!((sizes.len(), sizes.iter().sum::<usize>()), (2, own), "{sizes:?}");
    let within = |t: usize| (0..3).all(|k| (0.99..20.01).contains(&found.mesh.corner(t, k)[2]));
    assert!(found.all.iter().all(|p| p.facets.iter().all(|&t| within(t))));
}

/// A gear's flanks: small faces, many of them, each between an arc and a round.
#[test]
fn a_gears_flanks_are_found() {
    let gear = SHAPES.iter().position(|s| s.id == "gear").unwrap();
    let values: Vec<f64> = SHAPES[gear].params.iter().chain(CHANGES).map(|p| p.default).collect();
    let soup = made(gear, &values).unwrap();
    let found = read(&soup);
    let facets: usize = found.all.iter().map(|p| p.facets.len()).sum();
    assert_eq!((found.all.len(), facets), (36, 720), "two flanks a tooth of 18");
    let sizes: Vec<usize> = found.all.iter().map(|p| p.facets.len()).collect();
    assert!(sizes.iter().all(|&n| n == sizes[0]), "{sizes:?}");
}

/// The facets' order says nothing: shuffled, the same face.
#[test]
fn a_mesh_shuffled_is_read_the_same() {
    let part = upright(&ogee(even(40)), 25.0, 2);
    let area = |s: &Soup| {
        let found = read(s);
        assert_eq!(found.all.len(), 1);
        found.all[0].facets.iter().map(|&t| found.mesh.areas[t]).sum::<f64>()
    };
    let (own, shuffled) = (area(&part.soup), area(&part.soup.clone().shuffled(5)));
    assert!((own - shuffled).abs() < 1e-9 * own, "{shuffled} mm2, not {own}");
}

/// An egg: an arc of `n` segments at each end, a smooth curve on either side between them, tangent to both.
fn egg(n: usize) -> Part {
    let (r, s, h) = (5.0, 8.0, PI / 3.0);
    let (a, b) = ([10.0 + r * h.cos(), r * h.sin()], [-10.0 - s * h.cos(), s * h.sin()]);
    let (k, sin, cos) = (7.0, h.sin(), h.cos());
    let top = [a, [a[0] - k * sin, a[1] + k * cos], [b[0] + k * sin, b[1] + k * cos], b];
    let low = [top[3], top[2], top[1], top[0]].map(|[x, y]| [x, -y]);
    let ends = [arc([10.0, 0.0], r, -h, h, n), arc([-10.0, 0.0], s, 2.0 * h, 4.0 * h, n)];
    let [right, left] = ends;
    upright(&[right, bezier(30, top), left, bezier(30, low)], 9.0, 1)
}

/// The facets of each extrusion found, each facet by its corners: the same however the facets come.
fn facets_of(soup: &Soup) -> BTreeSet<Vec<[[u64; 3]; 3]>> {
    let found = read(soup);
    let facet = |&t: &usize| {
        let c = [0, 1, 2].map(|k| found.mesh.corner(t, k).map(f64::to_bits));
        [[c[0], c[1], c[2]], [c[1], c[2], c[0]], [c[2], c[0], c[1]]].into_iter().min().unwrap()
    };
    let sorted = |p: &Patched| {
        let mut all: Vec<_> = p.facets.iter().map(facet).collect();
        all.sort_unstable();
        all
    };
    found.all.iter().map(sorted).collect()
}

/// A profile closed all round has no first point: the arcs in it, short or long, and the two halves of one that is a curve all
/// round are the same wherever the facets' order has it begin.
#[test]
fn a_closed_profile_is_read_the_same_wherever_it_begins() {
    whole("egg", &egg(7), 2);
    let bore = upright(&[ellipse([0.0, 0.0], [20.0, 13.0], 0.0, 2.0 * PI, uneven(60, 3))], 10.0, 1);
    let blade = upright(&[line([-20.0, 0.0], [20.0, 0.0]), ellipse([0.0, 0.0], [20.0, 13.0], 0.0, PI, uneven(40, 5))], 10.0, 2);
    for (name, part) in [("egg", egg(7)), ("coarse egg", egg(4)), ("fine egg", egg(24)), ("bore", bore), ("blade", blade)] {
        let own = facets_of(&part.soup);
        assert!(!own.is_empty(), "{name}: nothing found");
        for seed in 0..20 {
            let other = facets_of(&part.soup.clone().shuffled(seed));
            let sizes = |s: &BTreeSet<Vec<_>>| s.iter().map(Vec::len).collect::<Vec<_>>();
            assert!(own == other, "{name}, order {seed}: {:?} facets, not {:?}", sizes(&other), sizes(&own));
        }
    }
}

/// Two arcs and the short lines between them, closed all round: planes and cylinders, wherever the reading begins. The point
/// farthest from the middle is within an arc, and four points about a line as short as two chords are on a circle too.
#[test]
fn a_closed_profile_of_arcs_and_lines_is_the_painters() {
    for (n, chords) in [(16, 1.0), (24, 2.0), (40, 2.0), (62, 2.0), (62, 3.0)] {
        let s = chords * 5.0 * (PI / n as f64).sin() * 0.5;
        let ends = [arc([s, 0.0], 5.0, -0.5 * PI, 0.5 * PI, n), arc([-s, 0.0], 5.0, 0.5 * PI, 1.5 * PI, n)];
        let [right, left] = ends;
        let part = upright(&[right, line([s, 5.0], [-s, 5.0]), left, line([-s, -5.0], [s, -5.0])], 9.0, 1);
        for seed in 0..6 {
            let found = read(&part.soup.clone().shuffled(seed)).all;
            assert!(found.is_empty(), "arcs of {n}, lines of {chords} chords: {:?} facets", found.iter().map(|p| p.facets.len()).collect::<Vec<_>>());
        }
    }
}

/// A file may write one corner a little differently in each facet that has it: those the mesh welds are one here as well.
#[test]
fn corners_a_digit_apart_are_one() {
    let mut read = 0;
    for seed in 0..12 {
        let mut part = egg(24);
        let mut r = Rng::new(seed);
        for _ in 0..25 {
            // (across the profile: x or y)
            let at = 3 * (r.draw() % (part.soup.0.len() / 3) as u64) as usize + (r.draw() % 2) as usize;
            part.soup.0[at] = f64::from((part.soup.0[at] as f32).next_up());
        }
        // (the few corners the mesh itself does not weld, on either side of a step of its grid, leave it open)
        let mesh = filed(&part.soup);
        if (0..mesh.count).all(|t| mesh.edges(t).len() == 3) {
            whole("egg", &part, 2);
            read += 1;
        }
    }
    assert!(read > 3, "{read} of the meshes are closed");
}

/// Nothing is an extrusion in the shapes made of planes, cylinders, cones, spheres and tori, nor in those bent both ways.
#[test]
fn no_other_shape_has_one() {
    for (i, shape) in SHAPES.iter().enumerate().filter(|(_, s)| !["gear", "cam"].contains(&s.id)) {
        let values: Vec<f64> = shape.params.iter().chain(CHANGES).map(|p| p.default).collect();
        none(shape.id, &made(i, &values).unwrap());
    }
}

/// Walls that lean, turn or shrink on their way, a turned face of the same outline, and points off the face: none is one.
#[test]
fn a_face_that_only_looks_like_one_is_none() {
    let part = |rows: usize| upright(&ogee(even(40)), 25.0, rows).soup;
    // drawn half a degree in, twisted, bent along its length
    none("tapered", &part(4).map(|[x, y, z]| [20.0 + (x - 20.0) * (1.0 - 0.0087 * z / 20.0), y * (1.0 - 0.0087 * z / 20.0), z]));
    none(
        "twisted",
        &part(8).map(|[x, y, z]| {
            let (s, c) = (0.004 * z).sin_cos();
            [c * x - s * y, s * x + c * y, z]
        }),
    );
    none("bent", &part(16).map(|[x, y, z]| [x, y + 0.002 * z * z, z]));
    none("noisy", &part(1).noisy(11, 0.02));
    none(
        "a cone on an ellipse",
        &upright(&[ellipse([0.0, 0.0], [12.0, 7.0], 0.0, TAU, even(60))], 10.0, 1)
            .soup
            .map(|[x, y, z]| [x * (1.0 - 0.05 * z), y * (1.0 - 0.05 * z), z]),
    );
}

/// An edge drawn as a border is not crossed.
#[test]
fn a_border_drawn_on_it_parts_an_extrusion() {
    let part = upright(&ogee(even(40)), 25.0, 1);
    let mesh = filed(&part.soup);
    // the edge between the curve's 20th segment and the next: the wall's facets come first, two a segment, after two sides'
    let (a, b) = (2 * (2 + 19), 2 * (2 + 20));
    let pairs = [(a, b), (a, b + 1), (a + 1, b), (a + 1, b + 1)];
    let barriers = painting::Barriers::new(&mesh, &pairs, &Watch::none()).unwrap();
    let found = painting::extrusions(&mesh, Some(&barriers), &Watch::none()).unwrap();
    let sizes: Vec<usize> = found.iter().map(|p| p.facets.len()).collect();
    assert_eq!(sizes.len(), 2, "{sizes:?}");
    assert_eq!(sizes.iter().sum::<usize>(), 80, "{sizes:?}");
}

/// A clip 0.06 mm wide, an ellipse all round but for a slot narrower than a thousandth of a millimetre: the face's two ends lie
/// nearer each other than the edges are followed by, and the check of the solid must not take one for the other, whichever
/// way round the edges are laid (the facets' order says). The solid is as valid as the one built without it.
#[test]
fn an_almost_closed_profile_is_a_valid_solid() {
    let (r, a) = ([0.03, 0.02], 0.012);
    let (from, to) = ([r[0] * f64::cos(a), r[1] * f64::sin(a)], [r[0] * f64::cos(a), -r[1] * f64::sin(a)]);
    let (inner, outer) = ([0.02, to[1]], [0.02, from[1]]);
    let clip = [ellipse([0.0, 0.0], r, a, TAU - a, even(120)), line(to, inner), line(inner, outer), line(outer, from)];
    let part = upright(&clip, 0.01, 1);
    whole("clip", &part, 1);
    let watch = Watch::none();
    for (seed, extrusions) in [(0, false), (0, true), (1, true), (2, true), (3, true)] {
        let options = Options { solid: true, flow: pipeline::Flow::Ng, extrusions, ..Options::default() };
        let u = pipeline::untessellate(filed(&part.soup.clone().shuffled(seed)), &options, &watch).unwrap();
        assert_eq!(painting::extrusion_count(&u.painted.groups), usize::from(extrusions));
        let (_, refused, checked) = pipeline::solid_checked(&u.mesh, &u.painted, &u.bodies, 15.0, &watch).unwrap();
        assert!(refused.is_none(), "{refused:?}");
        assert_eq!(checked.ended, untessellator::brep::Ended::Clean, "in order {seed}, extrusions {extrusions}");
        assert!(!extrusions || checked.given_up == 0, "{} faces given up", checked.given_up);
    }
}

/// The whole flow with it asked for: the painting holds the faces, each one group, and the solid built from it is closed,
/// has them as its faces, and the prism's volume; by default the painting is as it was.
#[test]
fn the_painting_and_the_solid_have_the_faces() {
    let outline =
        [bezier(30, [[0.0, 0.0], [10.0, -9.0], [25.0, -6.0], [34.0, 3.0]]), bezier(30, [[34.0, 3.0], [22.0, 12.0], [6.0, 11.0], [0.0, 0.0]])];
    let part = upright(&outline, 8.0, 1);
    let options = |extrusions: bool| Options { solid: true, flow: pipeline::Flow::Ng, extrusions, ..Options::default() };
    let watch = Watch::none();
    let with = pipeline::untessellate(filed(&part.soup), &options(true), &watch).unwrap();
    let count = |u: &pipeline::Untessellated| (u.painted.groups.len(), painting::extrusion_count(&u.painted.groups));
    assert_eq!(count(&with), (4, 2), "two walls, two ends");
    assert_eq!(with.painted.unpainted, 0);
    let both = pipeline::untessellate(filed(&part.soup), &Options { patches: true, ..options(true) }, &watch).unwrap();
    assert_eq!(count(&both), (4, 2), "with the freeform faces asked for as well");
    let without = pipeline::untessellate(filed(&part.soup), &options(false), &watch).unwrap();
    assert!(count(&without).0 > 8 && count(&without).1 == 0, "{:?}", count(&without));
    let volume: f64 = part.soup.tris().iter().map(|t| dot(t[0], cross(t[1], t[2])) / 6.0).sum();
    let (solid, refused) = pipeline::solid(&with.mesh, &with.painted, &with.bodies, &watch).unwrap();
    assert!(refused.is_none(), "{refused:?}");
    assert!(solid.faults(&watch).unwrap().is_empty());
    let written = step::measure(&step::read(&step::write(&solid, "leaf")).unwrap());
    let [body] = &written.bodies[..] else { panic!("{} bodies", written.bodies.len()) };
    assert!(body.closed && body.faces.values().sum::<usize>() == 4, "{body:?}");
    let own = *body.volume.as_ref().unwrap();
    // (the curves bulge past their chords, by less than a thousandth of the whole)
    assert!((own - volume).abs() < 2e-3 * volume, "{own} mm3, the mesh {volume}");
}

/// The arc from where `from` leaves off, going on in its direction: of radius `r` about a point on its left, by `turn`
/// (radians; to the right where negative), in `n` chords.
fn on(at: P2, heading: f64, r: f64, turn: f64, n: usize) -> (Piece, P2, f64) {
    let way = turn.signum();
    let c = [at[0] - way * r * heading.sin(), at[1] + way * r * heading.cos()];
    let a = heading - way * 0.5 * PI;
    let piece = arc(c, r, a, a + turn, n);
    let to = (piece.at)(1.0);
    (piece, to, heading + turn)
}

/// A plate 60 by 40 and `high` thick whose upper edge is cut like a row of engraved letters: short arcs going on into each
/// other and into short lines, each in chords of its own length.
fn lettered(letters: usize, high: f64) -> Part {
    let mut outline = vec![line([0.0, 0.0], [60.0, 0.0]), line([60.0, 0.0], [60.0, 40.0])];
    let mut at = [60.0, 40.0];
    for _ in 0..letters {
        let to = [at[0] - 1.0, at[1]];
        outline.push(line(at, to));
        // down a stem, round its foot, narrower, and back the other way (its first chord in one line with the last before it)
        let down = [to[0], to[1] - 1.5];
        outline.push(line(to, down));
        let mut heading = -0.5 * PI;
        at = down;
        for (r, turn, n) in [(0.9, -0.5 * PI, 9), (0.35, -0.3 * PI, 6), (0.8, 0.3 * PI, 6), (0.5, -0.5 * PI, 8)] {
            let (piece, to, next) = on(at, heading, r, turn, n);
            outline.push(piece);
            (at, heading) = (to, next);
        }
        let up = [at[0], 40.0];
        outline.push(line(at, up));
        at = up;
    }
    outline.push(line(at, [0.0, 40.0]));
    outline.push(line([0.0, 40.0], [0.0, 0.0]));
    upright(&outline, high, 1)
}

/// The faces read from the walls of a part as its file holds it: each on one of its faces, all of it, and of its kind. How many.
fn stands(name: &str, part: &Part) -> usize {
    let mesh = filed(&part.soup);
    let all = painting::standing(&mesh, None, &Watch::none()).unwrap();
    for r in &all {
        let face = part.of[r.support[0]];
        assert!(r.support.iter().all(|&t| part.of[t] == face), "{name}: one face read of facets of several");
        let kind = match r.surface {
            Surface::Cylinder { .. } => On::Arc,
            _ => On::Line,
        };
        assert_eq!(kind, part.faces[face], "{name}: {} facets of face {face}", r.support.len());
        assert_eq!(r.support.len(), part.of.iter().filter(|&&f| f == face).count(), "{name}: face {face} in part");
        for &t in &r.support {
            for c in 0..3 {
                let off = r.surface.distance(mesh.corner(t, c));
                assert!(off <= 8.0 * mesh.rounding, "{name}: facet {t} is {off:.1e} off its face, the file's rounding {:.1e}", mesh.rounding);
            }
        }
    }
    all.len()
}

/// Every arc and every short wall of a row of letters is a face of its own, read from the walls and so painted: within the
/// tolerance alone a cone or a torus holds several of them, a facet high as they are.
#[test]
fn engraved_letters_are_their_arcs_and_lines() {
    let part = lettered(12, 0.3);
    let walls = part.faces.iter().filter(|&&f| f != On::Cap).count();
    for seed in 0..3 {
        // (the outline's four sides meet at corners no wall goes round)
        let (soup, of) = shuffled(&part, seed);
        let part = Part { soup, of, faces: part.faces.clone(), along: part.along };
        let read = stands("letters", &part);
        assert!(read >= walls - 4 - 2 * 12, "{read} of {walls} walls read");
        let mesh = filed(&part.soup);
        let options = Options { flow: pipeline::Flow::Ng, ..Options::default() };
        let u = pipeline::untessellate(mesh, &options, &Watch::none()).unwrap();
        for (f, &kind) in part.faces.iter().enumerate().filter(|&(_, &f)| f != On::Cap) {
            let own: Vec<usize> = (0..part.of.len()).filter(|&t| part.of[t] == f).collect();
            let g = u.painted.owner[own[0]];
            assert!(own.iter().all(|&t| u.painted.owner[t] == g), "face {f}, {kind:?} of {} facets, is in several groups", own.len());
            let surface = &u.painted.groups[usize::try_from(g).expect("painted")].surface;
            let cylinder = matches!(surface, Some(Surface::Cylinder { .. }));
            assert_eq!(cylinder, kind == On::Arc, "face {f}, {kind:?} of {} facets: {surface:?}", own.len());
        }
    }
}

/// The part's facets in another order, and the face of each.
fn shuffled(part: &Part, seed: u64) -> (Soup, Vec<usize>) {
    let mut order: Vec<usize> = (0..part.of.len()).collect();
    let mut r = Rng::new(seed);
    for i in (1..order.len()).rev() {
        order.swap(i, (r.draw() % (i as u64 + 1)) as usize);
    }
    (Soup(order.iter().flat_map(|&t| part.soup.0[9 * t..9 * t + 9].to_vec()).collect()), order.iter().map(|&t| part.of[t]).collect())
}

/// A bore one of whose corners the mesher set a little off its place along the circle is one cylinder, and no plane is read of
/// the chord that is longer for it. Nor is one of an arc in chords of every length, which says nothing of its ends.
#[test]
fn a_chord_longer_than_the_others_is_no_plane() {
    for at in [0, 1, 20, 62] {
        let mut ts = even(63);
        ts[at + usize::from(at == 0)] += 0.004;
        let round = Piece { ts, ..arc([0.0, 0.0], 8.0, 0.0, TAU, 1) };
        let part = upright(&[round], 5.0, 1);
        assert_eq!(stands("a corner off its place", &part), 1, "the corner {at}");
    }
    let bow = Piece { ts: uneven(24, 3), ..arc([0.0, 0.0], 8.0, 0.0, PI, 1) };
    let part = upright(&[bow, line([-8.0, 0.0], [8.0, 0.0])], 5.0, 1);
    assert_eq!(stands("chords of every length", &part), 0);
}

/// The outline seen from its other side: a profile of it runs the other way round.
fn mirrored(outline: Vec<Piece>) -> Vec<Piece> {
    let one = |Piece { on, at, ts }: Piece| {
        let back = move |t: f64| {
            let p = at(1.0 - t);
            [-p[0], p[1]]
        };
        Piece { on, at: Box::new(back), ts: ts.iter().rev().map(|t| 1.0 - t).collect() }
    };
    outline.into_iter().rev().map(one).collect()
}

/// An arc may be in chords of two lengths, as a mesher cuts its two halves, and the last of them in one line with the first of an
/// arc bending the other way: that line is parted by the chord beside it, not by the arc's first, and no plane is read of it.
#[test]
fn an_arc_in_two_chord_lengths_goes_on_into_another() {
    for (first, second, other_way) in [(3, 9, false), (3, 9, true), (8, 9, false), (8, 9, true)] {
        // (both arcs turn as far at their chords beside the line, so that those two are in it)
        let (one, to, heading) = on([0.0, 0.0], 0.5 * PI, 6.0, 0.25 * PI, first);
        let (two, to, heading) = on(to, heading, 6.0, 0.5 * PI, second);
        let (back, to, _) = on(to, heading, 4.0, -6.0 * 0.5 * PI / second as f64, 6);
        let far = [to[0], -30.0];
        let outline = vec![one, two, back, line(to, far), line(far, [0.0, -30.0]), line([0.0, -30.0], [0.0, 0.0])];
        let mut part = upright(&if other_way { mirrored(outline) } else { outline }, 2.0, 1);
        // the arc's two halves are one face
        let half = if other_way { 5 } else { 1 };
        part.of.iter_mut().for_each(|f| *f -= usize::from(*f >= half));
        part.faces.remove(half);
        // (read are the two arcs and the wall the first begins at)
        assert_eq!(stands("an arc in two chord lengths", &part), 3, "{first} and {second} chords, the other way {other_way}");
    }
}

/// Nothing goes on past the end of an open profile: an arc at its one end is no neighbour of the curve at the other, whose end chord
/// is no plane.
#[test]
fn an_open_profiles_ends_are_no_neighbours() {
    for other_way in [false, true] {
        // four chords of a curve that is no arc (its last ends at an edge as a plane does), a wall, and an arc of finer chords
        let (mut at, mut heading) = ([0.0, 0.0], 0.25 * PI);
        let mut outline = Vec::new();
        for (long, turn) in [(1.3, 3.1), (1.2, 3.1), (1.0, 2.4), (0.6, 20.0), (5.0, 0.0)] {
            let to = [at[0] + long * f64::cos(heading), at[1] + long * f64::sin(heading)];
            outline.push(line(at, to));
            (at, heading) = (to, heading + f64::to_radians(turn));
        }
        let (round, to, _) = on(at, heading, 30.0, PI / 3.0, 28);
        outline.extend([round, line(to, [-40.0, to[1]]), line([-40.0, to[1]], [-40.0, 0.0]), line([-40.0, 0.0], [0.0, 0.0])]);
        let pieces = outline.len();
        let part = upright(&if other_way { mirrored(outline) } else { outline }, 3.0, 1);
        // (stands() takes a plane on one chord for right, as the chord is a line of the outline)
        let read = painting::standing(&filed(&part.soup), None, &Watch::none()).unwrap();
        assert!(read.iter().any(|r| matches!(r.surface, Surface::Cylinder { .. })), "the arc is read");
        for r in &read {
            let face = part.of[r.support[0]];
            let along = if other_way { pieces - 1 - face } else { face };
            assert!(along >= 3, "the other way {other_way}: chord {along} of the curve is read as {:?}", r.surface);
        }
    }
}

/// A wall bowed by less than its narrow strips' own directions are known to is joined into one panel, and no plane is read of it: its
/// middle is far off one for the file's rounding.
#[test]
fn a_wall_bowed_a_little_is_no_plane() {
    for bow in [0.0, 30.0, 50.0] {
        let (long, r) = (50.0, 10.0);
        // (a slot, one of its sides `bow` times the rounding out in its middle)
        let slot = |bow: f64| {
            let bent = move |t: f64| [long * t, -4.0 * bow * t * (1.0 - t)];
            let side = Piece { ts: even(100), at: Box::new(bent), on: On::Line };
            let ends = [(long, -0.5 * PI), (0.0, 0.5 * PI)].map(|(x, from)| arc([x, r], r, from, from + PI, 24));
            let [right, left] = ends;
            upright(&[side, right, line([long, 2.0 * r], [0.0, 2.0 * r]), left], 2.0, 1)
        };
        let rounding = filed(&slot(0.0).soup).rounding;
        assert_eq!(stands("a slot", &slot(bow * rounding)), if bow > 0.0 { 3 } else { 4 }, "{bow} roundings out");
    }
}

/// Two planes of one width meeting at a bend wider than the file's arcs turn are two planes, and no cylinder; and a curve that is no
/// arc has no face read of it, in a file with arcs and in one without.
#[test]
fn planes_and_curves_are_no_arcs() {
    let bent = |turn: f64| {
        let (round, to, heading) = on([0.0, 0.0], 0.5 * PI, 6.0, 0.25 * PI, 20);
        let step = |p: P2, a: f64| [p[0] + 2.0 * a.cos(), p[1] + 2.0 * a.sin()];
        let (a, b) = (step(to, heading + turn), step(step(to, heading + turn), heading + 2.0 * turn));
        let far = [-40.0, 10.0];
        upright(&[round, line(to, a), line(a, b), line(b, far), line(far, [-40.0, 0.0]), line([-40.0, 0.0], [0.0, 0.0])], 3.0, 1)
    };
    let part = bent(0.2);
    assert_eq!(stands("a bevel in two", &part), 4);
    for n in [20, 41, 80] {
        assert_eq!(stands("an ogee", &upright(&ogee(even(n)), 5.0, 1)), 0, "{n} chords");
    }
    assert_eq!(stands("an ellipse", &upright(&[ellipse([0.0, 0.0], [20.0, 12.0], 0.0, TAU, even(90))], 5.0, 1)), 0);
}

/// A wide arc in two chords is a cylinder standing with its wall. All its corners are on one lying along the wall too, half
/// as thick as the plate, out of which the wall bulges not at all.
#[test]
fn a_wide_arc_of_two_chords_stands() {
    let (round, to, heading) = on([0.0, 0.0], 0.5 * PI, 20.0, 0.25 * PI, 5);
    let (wide, end, _) = on(to, heading + 0.3, 200.0, 0.03, 2);
    let far = [-40.0, 30.0];
    let part = upright(&[round, wide, line(end, far), line(far, [-40.0, 0.0]), line([-40.0, 0.0], [0.0, 0.0])], 2.5, 1);
    stands("a wide arc", &part);
    let mesh = filed(&part.soup);
    let read = painting::standing(&mesh, None, &Watch::none()).unwrap();
    let it = read.iter().find(|r| part.of[r.support[0]] == 1).expect("the wide arc is read");
    let Surface::Cylinder { axis, radius, .. } = it.surface else { panic!("{:?}", it.surface) };
    let along: f64 = axis.iter().zip(part.along).map(|(a, b)| a * b).sum();
    assert!(along.abs() > 1.0 - 1e-9 && (radius - 200.0).abs() < 0.1, "{:?}", it.surface);
}

/// A round face is one where its chords change along it, also where rounding tells the circle of one half less well at the other's end.
#[test]
fn a_round_face_cut_in_chords_of_two_lengths_is_one() {
    for (r, a, n, m) in [(4.0, 0.5, 8, 13), (4.0, 0.5, 24, 22), (4.0, 0.52, 24, 19), (4.0, 0.45, 24, 27)] {
        let (from, turn) = (-0.5 * PI, PI);
        let outline = [
            line([90.0, 50.0], [100.0, 50.0]),
            arc([100.0, 50.0 + r], r, from, from + a * turn, n),
            arc([100.0, 50.0 + r], r, from + a * turn, from + turn, m),
            line([100.0, 50.0 + 2.0 * r], [90.0, 50.0 + 2.0 * r]),
            line([90.0, 50.0 + 2.0 * r], [90.0, 50.0]),
        ];
        let mut part = upright(&outline, 6.0, 1);
        // the two arcs are one face
        part.of.iter_mut().for_each(|f| *f -= usize::from(*f >= 2));
        part.faces.remove(2);
        assert_eq!(stands("a round end", &part), 3, "radius {r}, {n} and {m} chords");
    }
}

/// A mesher ends a fillet in a needle of the wall it touches: the needle's corners are on the fillet's cylinder to the file's
/// rounding too, and it is the wall's, as the plane it lies in goes on off the cylinder. (Read are the fillet and two walls.)
#[test]
fn a_needle_of_the_wall_a_fillet_touches_is_the_walls() {
    for wide in [0.004, 0.008, 0.012] {
        let r = 4.0;
        let outline = [
            line([60.0, 50.0], [100.0, 50.0]),
            arc([100.0, 50.0 + r], r, -0.5 * PI, 0.0, 12),
            line([100.0 + r, 50.0 + r], [100.0 + r, 50.0 + r + wide]),
            line([100.0 + r, 50.0 + r + wide], [100.0 + r, 90.0]),
            line([100.0 + r, 90.0], [60.0, 90.0]),
            line([60.0, 90.0], [60.0, 50.0]),
        ];
        let mut part = upright(&outline, 6.0, 1);
        // the needle and the rest of its wall are one face
        part.of.iter_mut().for_each(|f| *f -= usize::from(*f >= 3));
        part.faces.remove(3);
        assert_eq!(stands("a fillet and its walls", &part), 3, "a needle {wide} wide");
    }
}

/// The ring of `sides` chords of a circle of radius `r` about `c`, each a face of its own.
fn polygon(c: P2, r: f64, sides: usize) -> Vec<Piece> {
    let at = |k: usize| {
        let a = TAU * (k % sides) as f64 / sides as f64;
        [c[0] + r * a.cos(), c[1] + r * a.sin()]
    };
    (0..sides).map(|k| line(at(k), at(k + 1))).collect()
}

/// The sides of a prism lie on a circle as chords do. Beside a smaller arc cut finely they are none of an arc, which would be cut
/// as finely: no cylinder is read of them, and they are left to the walks. (Read are the two pins.)
#[test]
fn a_polygon_beside_finer_arcs_is_no_cylinder() {
    for sides in [13, 14, 15] {
        let round = [0.0, 1.0].map(|k| arc([-40.0 + 80.0 * k, 0.0], 4.0, 0.0, TAU, 48));
        let mut part = upright(&round[..1], 5.0, 1);
        for more in [upright(&round[1..], 5.0, 1), upright(&polygon([0.0, 0.0], 12.0, sides), 5.0, 1)] {
            let faces = part.faces.len();
            part.soup.0.extend(&more.soup.0);
            part.of.extend(more.of.iter().map(|f| f + faces));
            part.faces.extend(more.faces);
        }
        assert_eq!(stands("a prism beside two pins", &part), 2, "{sides} sides");
    }
}

/// Flats cut into a round leave its arcs on one circle, and the flats' corners are on it too: each flat is a plane, each arc
/// between two a cylinder.
#[test]
fn flats_cut_into_a_round_are_planes() {
    for (flats, n) in [(4, 12), (6, 4), (5, 9)] {
        let step = TAU / flats as f64;
        let wide = 0.5 * step;
        let at = |a: f64| [8.0 * a.cos(), 8.0 * a.sin()];
        let outline: Vec<Piece> = (0..flats)
            .flat_map(|k| {
                let a = k as f64 * step;
                [arc([0.0, 0.0], 8.0, a, a + step - wide, n), line(at(a + step - wide), at(a + step))]
            })
            .collect();
        assert_eq!(stands("a round with flats", &upright(&outline, 6.0, 1)), 2 * flats, "{flats} flats, arcs of {n} chords");
    }
}

/// The few chords of a gear's flank, unlike each other and turning the same way by a few degrees, are of one curve and no planes,
/// in a file whose arcs turn less from chord to chord.
#[test]
fn the_chords_of_a_flank_are_no_planes() {
    let (mut at, mut heading) = ([0.0, 0.0], 0.25 * PI);
    let mut outline = Vec::new();
    for (long, turn) in [(1.3, 3.1), (1.2, 3.1), (1.0, 2.4), (0.6, 0.0)] {
        let to = [at[0] + long * f64::cos(heading), at[1] + long * f64::sin(heading)];
        outline.push(line(at, to));
        (at, heading) = (to, heading + f64::to_radians(turn));
    }
    let chords = outline.len();
    let far = [at[0] - 30.0, at[1]];
    outline.extend([line(at, far), line(far, [far[0], 0.0]), line([far[0], 0.0], [0.0, 0.0])]);
    let mut part = upright(&outline, 3.0, 1);
    let faces = part.faces.len();
    let pin = upright(&[arc([40.0, 0.0], 30.0, 0.0, TAU, 167)], 3.0, 1);
    part.soup.0.extend(&pin.soup.0);
    part.of.extend(pin.of.iter().map(|f| f + faces));
    part.faces.extend(pin.faces);
    // (stands() takes a plane on one chord for right, as the chord is a line of the outline)
    let mesh = filed(&part.soup);
    let read = painting::standing(&mesh, None, &Watch::none()).unwrap();
    assert!(read.iter().any(|r| matches!(r.surface, Surface::Cylinder { .. })), "the pin is read");
    for r in &read {
        assert!(part.of[r.support[0]] >= chords, "a chord of the flank is read as {:?}", r.surface);
    }
}
