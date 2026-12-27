//! What of a patch's fit only the core reaches: the net's cap, what is refused and at which net, the map laid by hand, a
//! layout alone. The rest is tested from outside, on more faces: the root's tests/patch.

use super::*;
use std::f64::consts::PI;

/// A triangulated sheet: the points `g(a, b)` over a grid of `n` cells on [a0, a1] x [b0, b1], each cell two facets
/// (its lower one (i, j) (i + 1, j) (i, j + 1), its upper one (i + 1, j) (i + 1, j + 1) (i, j + 1)), those whose
/// parameters' centroid `keep` refuses left out. With each facet, the true surface's point at that centroid: a
/// point between the vertices.
struct Sheet {
    mesh: Mesh,
    between: Vec<V3>,
}

fn sheet(g: &dyn Fn(f64, f64) -> V3, a: [f64; 2], b: [f64; 2], n: [usize; 2], keep: &dyn Fn(f64, f64) -> bool) -> Sheet {
    let at = |i: usize, j: usize| [a[0] + (a[1] - a[0]) * i as f64 / n[0] as f64, b[0] + (b[1] - b[0]) * j as f64 / n[1] as f64];
    let mut flat = Vec::new();
    let mut between = Vec::new();
    for i in 0..n[0] {
        for j in 0..n[1] {
            for tri in [[at(i, j), at(i + 1, j), at(i, j + 1)], [at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)]] {
                let c = [(tri[0][0] + tri[1][0] + tri[2][0]) / 3.0, (tri[0][1] + tri[1][1] + tri[2][1]) / 3.0];
                if !keep(c[0], c[1]) {
                    continue;
                }
                for p in tri {
                    flat.extend(g(p[0], p[1]));
                }
                between.push(g(c[0], c[1]));
            }
        }
    }
    Sheet { mesh: Mesh::new(flat).unwrap(), between }
}

fn all(mesh: &Mesh) -> Vec<usize> {
    (0..mesh.count).collect()
}

/// Whether the long tests are left out: on GitHub's runners (GITHUB_ACTIONS set), where they alone take most of the
/// CPU the gate's guard gives the unit tests (ci/guard.sh). They run wherever else the gate runs; said when skipped.
fn long_tests_skipped(name: &str) -> bool {
    let skipped = std::env::var_os("GITHUB_ACTIONS").is_some();
    if skipped {
        println!("{name}: skipped on GitHub's runners (GITHUB_ACTIONS set); it runs in the gate elsewhere");
    }
    skipped
}

/// How far `q` lies from the surface `n`: by its own search (Nurbs::distance), and where that says farther than
/// `near`, also by a search started from the nearest point of a grid over the domain (GRID values each way), the
/// nearer of the two. The surface's own search starts from a few seeds and may end on a point that is not the nearest
/// (seen along a double knot of a guided fit: 19 tolerances said for a point 0.6 of one from the surface); how far a
/// fit lies from the true surface is not to be judged by that.
fn distance_checked(n: &Nurbs, q: V3, near: f64) -> f64 {
    const GRID: usize = 200;
    let d = n.distance(q).abs();
    if d <= near {
        return d;
    }
    let dom = n.domain();
    let at = |k: usize, i: usize| dom[k][0] + (dom[k][1] - dom[k][0]) * i as f64 / GRID as f64;
    let mut best = (f64::INFINITY, [0.0; 2]);
    for i in 0..=GRID {
        for j in 0..=GRID {
            let uv = [at(0, i), at(1, j)];
            let e = norm(sub(n.point(uv), q));
            if e < best.0 {
                best = (e, uv);
            }
        }
    }
    n.nearest(q, Some(best.1)).map_or(d, |f| f.distance.abs().min(d))
}

/// The farthest of the mesh's corners from the surface, and of the points between them (the latter checked from a
/// grid where they seem far: `distance_checked`, past three times the fit's own farthest vertex).
fn distances(s: &Sheet, p: &Patch) -> (f64, f64) {
    let corners = (0..s.mesh.count * 3).map(|c| s.mesh.corner(c / 3, c % 3));
    let on = corners.map(|q| distance_checked(&p.surface, q, 3.0 * p.worst)).fold(0.0, f64::max);
    let off = s.between.iter().map(|&q| distance_checked(&p.surface, q, 3.0 * p.worst)).fold(0.0, f64::max);
    (on, off)
}

/// Between the vertices the fitted surface lies within this many tolerances of the true one. Each vertex is within one
/// tolerance; a smooth surface through them that does not wave between them strays from the true one there by about
/// as much again (the two smooth surfaces' difference, bounded at the vertices, varies smoothly between them), so
/// twice the tolerance holds for a fair fit and a wave of any size beside the tolerance fails.
const BETWEEN: f64 = 2.0;

/// How far, in tolerances, any fit accepted may lie from the true surface between the vertices (at the facets' points
/// between their corners: Sheet::between). It is measured against the true surface, not the facets, because the
/// facets themselves lie off it by their chord sag, which the facets alone do not tell apart from a surface folded or
/// bulging between them: on the five, whose fits lie within one tolerance of the true surface between the vertices,
/// the facets' edge middles lie up to 7.5 tolerances from the fit past a sag estimated from their normals. BETWEEN
/// holds where each span holds several rows of vertices; the error between the vertices is the spline's, bounded by
/// the tolerance at them and growing between them with fewer rows to a span (a net near its rows' limit, a guided fit
/// whose guides crowd the knots), so this bound is looser. The surfaces it guards against, folded or bulging between
/// rows the fit left free (strips one or two facets wide, faces of long slivers), lay 9 to 407 tolerances off.
const FACETS_BETWEEN: f64 = 5.0;

/// The saddle, the half turn, the plate with a hole, the L and the three-sided cap: each fitted within the
/// tolerance at every vertex, within BETWEEN tolerances between them, with at most the net given, its normal the way
/// the facets face.
/// The five test surfaces: a saddle over a square, a half turn, a plate with a hole, an L and a three-sided cap.
fn five() -> Vec<(&'static str, Sheet)> {
    let curved = |a: f64, b: f64| [a, b, 0.05 * (a * a + a * b) + (b / 3.0).sin()];
    vec![
        ("a saddle over a square", sheet(&|a, b| [a, b, (a * a - b * b) / 10.0], [-5.0, 5.0], [-5.0, 5.0], [40, 40], &|_, _| true)),
        ("a half turn", sheet(&|a, b| [5.0 * a.cos(), b, 5.0 * a.sin()], [0.0, PI], [0.0, 20.0], [60, 40], &|_, _| true)),
        ("a plate with a hole", sheet(&curved, [-5.0, 5.0], [-5.0, 5.0], [40, 40], &|a, b| a.abs() > 2.0 || b.abs() > 2.0)),
        ("an L", sheet(&|a, b| [a, b, 2.0 * (a / 4.0).sin() * (b / 5.0).cos()], [0.0, 10.0], [0.0, 10.0], [40, 40], &|a, b| a < 5.0 || b < 5.0)),
        ("a three-sided cap", sheet(&|a, b| [a, b, (144.0 - a * a - b * b).sqrt()], [0.0, 8.0], [0.0, 8.0], [32, 32], &|a, b| a + b < 8.0)),
    ]
}

/// The most unknowns is the lesser of half the vertices (16 at least) and MAX_UNKNOWNS; a fit stopped by the latter
/// says so.
#[test]
fn the_net_has_a_cap_whatever_the_vertices() {
    assert_eq!(cap(10, MAX_UNKNOWNS), (16, false));
    assert_eq!(cap(1000, MAX_UNKNOWNS), (500, false));
    assert_eq!(cap(50_000, MAX_UNKNOWNS), (MAX_UNKNOWNS, true));
    let s = sheet(&|a, b| [a, b, (a * a - b * b) / 10.0], [-5.0, 5.0], [-5.0, 5.0], [20, 20], &|_, _| true);
    match fit_stepped(&s.mesh, &all(&s.mesh), s.mesh.exact(), false, true, SOLVER_STEPS, 25, &Watch::none()) {
        Err(e @ Refused::Loose { whole: true, net, .. }) => {
            assert!(net[0] * net[1] <= 25, "{e:?}");
            assert!(e.why().contains("the most a patch may have"), "{}", e.why());
        }
        other => panic!("{other:?}"),
    }
}

/// Three facets on one edge: two in a plane, one standing up from their edge.
fn fin() -> Mesh {
    let p: [[V3; 3]; 3] = [
        [[-1.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        [[0.0, 0.0, 0.0], [1.0, 0.5, 0.0], [0.0, 1.0, 0.0]],
        [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.5, 1.0]],
    ];
    Mesh::new(p.iter().flatten().flatten().copied().collect()).unwrap()
}

/// A tube of 24 x 10 cells, open at both ends, all round its axis.
fn tube() -> Sheet {
    sheet(&|a, b| [5.0 * a.cos(), 5.0 * a.sin(), b], [0.0, 2.0 * PI], [0.0, 10.0], [24, 10], &|_, _| true)
}

/// What is refused, each with its reason.
#[test]
fn refusals_say_why() {
    let w = Watch::none();
    let saddle = sheet(&|a, b| [a, b, (a * a - b * b) / 10.0], [-5.0, 5.0], [-5.0, 5.0], [20, 20], &|_, _| true);
    let tol = saddle.mesh.exact();
    let refused = |m: &Mesh, f: &[usize], tol: f64| fit(m, f, tol, &w).err();
    assert_eq!(refused(&saddle.mesh, &[], tol), Some(Refused::Empty));
    assert_eq!(refused(&saddle.mesh, &[1_000_000], tol), Some(Refused::Empty));
    assert_eq!(refused(&saddle.mesh, &[0], 0.0), Some(Refused::NoTolerance));
    assert_eq!(refused(&saddle.mesh, &[0], f64::NAN), Some(Refused::NoTolerance));
    // two corners of the square, apart
    assert_eq!(refused(&saddle.mesh, &[0, 1, saddle.mesh.count - 1], tol), Some(Refused::Apart));
    // closed all round: an octahedron
    let o = |x: f64, y: f64, z: f64| [x, y, z];
    let mut flat = Vec::new();
    for (sx, sy, sz) in [
        (1.0, 1.0, 1.0),
        (-1.0, 1.0, 1.0),
        (1.0, -1.0, 1.0),
        (-1.0, -1.0, 1.0),
        (1.0, 1.0, -1.0),
        (-1.0, 1.0, -1.0),
        (1.0, -1.0, -1.0),
        (-1.0, -1.0, -1.0),
    ] {
        let (a, b, c) = (o(sx, 0.0, 0.0), o(0.0, sy, 0.0), o(0.0, 0.0, sz));
        // outward: turned by the octant's sign
        let tri = if sx * sy * sz > 0.0 { [a, b, c] } else { [a, c, b] };
        flat.extend(tri.iter().flatten());
    }
    let octahedron = Mesh::new(flat).unwrap();
    let closed = refused(&octahedron, &all(&octahedron), 1e-3).unwrap();
    assert_eq!(closed, Refused::Closed);
    assert!(closed.why().contains("seam"));
    // all round a tube
    let t = tube();
    let round = refused(&t.mesh, &all(&t.mesh), t.mesh.exact()).unwrap();
    assert_eq!(round, Refused::Round);
    assert!(round.why().contains("seam"));
    // an edge of three facets
    let f = fin();
    assert_eq!(refused(&f, &all(&f), 1e-3), Some(Refused::Tangled));
    // the parameterisation not converged in its steps
    assert_eq!(fit_stepped(&saddle.mesh, &all(&saddle.mesh), tol, false, true, 1, MAX_UNKNOWNS, &w).err(), Some(Refused::Unsolved));
    // a cap too small: 3 x 3 cells of a sphere (16 vertices: 4 x 4 control points at most) held to a nanometre
    let cap = sheet(&|a, b| [a, b, (144.0 - a * a - b * b).sqrt()], [0.0, 6.0], [0.0, 6.0], [3, 3], &|_, _| true);
    match refused(&cap.mesh, &all(&cap.mesh), 1e-9) {
        Some(e @ Refused::Loose { worst, net, whole, .. }) => {
            assert!(worst > 1e-9 && net == [4, 4] && !whole, "{e:?}");
            assert!(e.why().contains("the most these facets allow"), "{}", e.why());
            assert!(e.why().contains("4 x 4") && e.why().contains("seams"), "{}", e.why());
        }
        other => panic!("a cap too small: {other:?}"),
    }
}

/// The check between the vertices catches a surface that holds every vertex but waves between them: one fitted to the
/// saddle's vertices and to its facets' centroids lifted 5 tolerances (a fine net, the true parameters) holds the
/// vertices within the tolerance and fails BETWEEN.
#[test]
fn a_surface_waving_between_the_vertices_fails_the_check() {
    let f = |a: f64, b: f64| [a, b, (a * a - b * b) / 10.0];
    let s = sheet(&f, [-5.0, 5.0], [-5.0, 5.0], [10, 10], &|_, _| true);
    let tol = s.mesh.exact();
    let w = Watch::none();
    let (mut uv, mut x) = (Vec::new(), Vec::new());
    for i in 0..=10 {
        for j in 0..=10 {
            let (a, b) = (-5.0 + i as f64, -5.0 + j as f64);
            uv.push([a, b]);
            x.push(f(a, b));
        }
    }
    for q in &s.between {
        uv.push([q[0], q[1]]);
        x.push(add(*q, [0.0, 0.0, 5.0 * tol]));
    }
    let inner: Vec<f64> = (1..60).map(|k| -5.5 + 11.0 * k as f64 / 60.0).collect();
    let knots = [clamped(-5.5, 5.5, &inner), clamped(-5.5, 5.5, &inner)];
    let (fair, _held) = super::fairing_of(&knots, [false; 2], &w).unwrap();
    let control = fit_net(&knots, &uv, Points::of(&x), &fair, super::FAIR, &w).unwrap();
    let surface = Nurbs::new([3, 3], [63, 63], control, knots, &w).unwrap();
    let wave = Patch { surface, worst: 0.0, at: [0.0; 3], rms: 0.0, vertices: 121 };
    let (on, off) = distances(&s, &wave);
    assert!(on <= tol, "the vertices held: {on} against {tol}");
    assert!(off > BETWEEN * tol, "the wave seen: {off} against {}", BETWEEN * tol);
}

// ── guides ────────────────────────────────────────────────────────────────────────────────────────────────────────────

/// The point of grid vertex (i, j) of a sheet made by `sheet(g, a, b, n, ..)`.
fn grid(g: &dyn Fn(f64, f64) -> V3, a: [f64; 2], b: [f64; 2], n: [usize; 2], i: usize, j: usize) -> V3 {
    g(a[0] + (a[1] - a[0]) * i as f64 / n[0] as f64, b[0] + (b[1] - b[0]) * j as f64 / n[1] as f64)
}

/// A guide of `way` through the grid vertices `cells`, in order.
fn guide_on(g: &dyn Fn(f64, f64) -> V3, a: [f64; 2], b: [f64; 2], n: [usize; 2], way: Way, cells: &[(usize, usize)]) -> Guide {
    Guide { way, points: cells.iter().map(|&(i, j)| grid(g, a, b, n, i, j)).collect(), jump: false, on: Vec::new() }
}

/// Grid vertices from (i0, j0) by steps (di, dj), `count` steps.
fn walk(i0: usize, j0: usize, di: isize, dj: isize, count: usize) -> Vec<(usize, usize)> {
    (0..=count).map(|k| ((i0 as isize + di * k as isize) as usize, (j0 as isize + dj * k as isize) as usize)).collect()
}

/// How far `q` lies from the iso-parameter line of `s` a guide of `way` at `level` follows: the nearest of 2000 points
/// along it, then Newton along the line from there (guides::on_line).
fn off_line(s: &Nurbs, way: Way, level: f64, q: V3) -> f64 {
    let dom = s.domain();
    let k = if way == Way::U { 0 } else { 1 };
    let at = |t: f64| if way == Way::U { [t, level] } else { [level, t] };
    let best = (0..=2000)
        .map(|i| dom[k][0] + (dom[k][1] - dom[k][0]) * i as f64 / 2000.0)
        .min_by(|x, y| norm(sub(s.point(at(*x)), q)).total_cmp(&norm(sub(s.point(at(*y)), q))))
        .unwrap();
    let held = if way == Way::U { [f64::NAN, level] } else { [level, f64::NAN] };
    super::guides::on_line(s, q, at(best), held).0
}

/// Each guide used lies on its iso-parameter line within the tolerance (every vertex given that the patch holds); a
/// curvature break's level is a knot of its way twice.
fn guides_followed(name: &str, got: &Guided, guides: &[Guide], tol: f64) {
    let s = &got.patch.surface;
    for (k, g) in guides.iter().enumerate() {
        let Some(level) = got.levels[k] else { continue };
        let way = if g.way == Way::U { 1 } else { 0 };
        if g.jump {
            assert_eq!(s.knots()[way].iter().filter(|&&x| x == level).count(), 2, "{name}: break {k}'s level {level} not a double knot");
        }
        let worst = g.points.iter().map(|&q| off_line(s, g.way, level, q)).fold(0.0, f64::max);
        assert!(worst <= tol * (1.0 + 1e-6), "{name}: guide {k} lies {worst} off its line, tol {tol}");
    }
}

/// The saddle over a square of 40 x 40 cells, as the guides' tests draw on it.
const SQ: [f64; 2] = [-5.0, 5.0];

const N40: [usize; 2] = [40, 40];

fn saddle_z(a: f64, b: f64) -> V3 {
    [a, b, (a * a - b * b) / 10.0 + 0.3 * (a / 2.0).sin()]
}

/// A disc of `rings` rings by `spokes` spokes, radius `rho`, lifted by `g` from its plane: its border a smooth circle
/// (no crease corners), so the natural map lays it on the unit circle with u through the border vertex its loop starts
/// at (spoke 0's: the outer ring's facets come first), whatever way the surface bends.
fn disc(g: &dyn Fn(f64, f64) -> V3, rho: f64, rings: usize, spokes: usize) -> Sheet {
    let at = |k: usize, j: usize| {
        let (r, a) = (rho * k as f64 / rings as f64, std::f64::consts::TAU * (j % spokes) as f64 / spokes as f64);
        g(r * a.cos(), r * a.sin())
    };
    let mut flat = Vec::new();
    for k in (0..rings).rev() {
        for j in 0..spokes {
            let tris: Vec<[V3; 3]> = if k == 0 {
                vec![[at(0, 0), at(1, j), at(1, j + 1)]]
            } else {
                vec![[at(k, j), at(k + 1, j), at(k + 1, j + 1)], [at(k, j), at(k + 1, j + 1), at(k, j + 1)]]
            };
            for t in tris {
                flat.extend(t.iter().flatten());
            }
        }
    }
    Sheet { mesh: Mesh::new(flat).unwrap(), between: Vec::new() }
}

/// Laid by the guides alone: with none (or none used) a square's border lies on the unit circle by its length, its
/// corners not found; a U guide drawn inside turns it, and one across is a line of one v; the fits hold their vertices.
#[test]
fn a_map_laid_by_hand_finds_nothing_itself() {
    let w = Watch::none();
    let s = sheet(&saddle_z, SQ, SQ, N40, &|_, _| true);
    let r = region(&s.mesh, &all(&s.mesh), &w).unwrap();
    let sh = shape(&r, &w).unwrap();
    let nat = natural(&r, &sh, false, SOLVER_STEPS, &w).unwrap();
    assert!(nat.corners.is_empty() && nat.turn == 0.0);
    assert!(sh.loops[0].iter().all(|&v| (nat.uv[v as usize][0].hypot(nat.uv[v as usize][1]) - 1.0).abs() < 1e-12));
    let tol = 1e-3 * s.mesh.diagonal;
    let every = all(&s.mesh);
    let plain = fit_drawn(&s.mesh, &every, tol, &[], &w).unwrap();
    assert!(plain.uses.is_empty() && plain.patch.worst <= tol && plain.patch != fit(&s.mesh, &every, tol, &w).unwrap());
    let off = Guide { way: Way::U, points: vec![[90.0; 3], [91.0; 3]], jump: false, on: Vec::new() };
    let none = fit_drawn(&s.mesh, &every, tol, &[off], &w).unwrap();
    assert!(none.uses == vec![Use::Outside] && none.patch == plain.patch);
    for cells in [walk(8, 28, 1, 0, 24), walk(0, 13, 1, 0, 40)] {
        let g = [guide_on(&saddle_z, SQ, SQ, N40, Way::U, &cells)];
        let got = fit_drawn(&s.mesh, &every, tol, &g, &w).unwrap();
        assert!(got.uses == vec![Use::Used] && got.patch.worst <= tol);
        guides_followed("by hand", &got, &g, tol);
    }
}

/// Stretches of the border picked at random as walls, U and V, one to five, on a disc and the five surfaces: whatever is
/// marked, a fit or a refusal, every vertex held, every wall used on its line, and every fit within FACETS_BETWEEN of the
/// true surface between the vertices, laid with the corners found or by hand alone.
#[test]
fn walls_anywhere_on_the_border() {
    if long_tests_skipped("walls_anywhere_on_the_border") {
        return;
    }
    let w = Watch::none();
    let mut seed = 0x1357_9bdf_u64;
    let mut pick = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 20) as usize % n
    };
    let dome = |x: f64, y: f64| [x, y, 0.02 * (x * x + 2.0 * y * y) + (x / 4.0).sin()];
    let mut round = disc(&dome, 6.0, 10, 40);
    round.between = round.mesh.centroids.iter().map(|c| dome(c[0], c[1])).collect();
    let mut faces = vec![("a disc", round)];
    faces.extend(five());
    let mut fits = 0;
    for (name, s) in &faces {
        let r = region(&s.mesh, &all(&s.mesh), &w).unwrap();
        let sh = shape(&r, &w).unwrap();
        let border: Vec<V3> = sh.loops[0].iter().map(|&v| r.points[v as usize]).collect();
        let m = border.len();
        let tol = 1e-3 * s.mesh.diagonal;
        for _ in 0..15 {
            let guides: Vec<Guide> = (0..1 + pick(5))
                .map(|_| {
                    let (a, n) = (pick(m), 1 + pick(m / 2));
                    let points = (0..=n).map(|d| border[(a + d) % m]).collect();
                    Guide { way: if pick(2) == 0 { Way::U } else { Way::V }, points, jump: pick(12) == 0, on: Vec::new() }
                })
                .collect();
            let both = [fit_guided(&s.mesh, &all(&s.mesh), tol, &guides, &w), fit_drawn(&s.mesh, &all(&s.mesh), tol, &guides, &w)];
            for (k, got) in both.into_iter().enumerate() {
                let Ok(g) = got else { continue };
                fits += 1;
                assert!(g.patch.worst <= tol, "{name}");
                guides_followed(name, &g, &guides, tol);
                let off = distances(s, &g.patch).1 / tol;
                assert!(off <= FACETS_BETWEEN, "{name}, {}: {off:.2} tolerances off between the vertices; {:?}", ["found", "by hand"][k], g.uses);
            }
        }
    }
    assert!(fits > 150, "{fits} fits");
}

/// A fit told the net to beat (`guided_loose`'s `beat`, as `fit_found` tells it) is the fit without one wherever that
/// follows a guide on a net no larger, and never one that follows none.
#[test]
fn a_net_to_beat_changes_no_fit_that_could_be_kept() {
    use super::guides::{Layout, Loose, guided_loose};
    let w = Watch::none();
    let mut same = 0;
    // a loft between two bent rails, and a doubly curved plate with a hole
    let loft = |a: f64, b: f64| {
        let t = b / 8.0;
        [a, b + 1.2 * t * (a / 4.0).sin(), 2.0 * (1.0 - t) * (a / 3.0).sin() + 0.12 * t * (a - 6.0) * (a - 6.0)]
    };
    let curved = |a: f64, b: f64| [a, b, 0.05 * (a * a + a * b) + (b / 3.0).sin()];
    let faces = [
        ("a loft", sheet(&loft, [0.0, 12.0], [0.0, 8.0], [30, 16], &|_, _| true)),
        ("a plate with a hole", sheet(&curved, [-5.0, 5.0], [-5.0, 5.0], [20, 20], &|a, b| a.abs() > 2.0 || b.abs() > 2.0)),
    ];
    for (name, Sheet { mesh, .. }) in faces {
        let facets: Vec<usize> = (0..mesh.count).collect();
        let tol = 1e-4 * mesh.diagonal;
        let guides = guides_found(&mesh, &facets, 0, &w).unwrap();
        assert!(!guides.is_empty(), "{}", name);
        for layout in [Layout::Found, Layout::Shaped(0), Layout::Shaped(4), Layout::Own { bent: true }] {
            let fit = |beat: Option<usize>| guided_loose(&mesh, &facets, tol, false, &guides, layout, SOLVER_STEPS, MAX_UNKNOWNS, beat, &w);
            let Some(plain) = fit(None).ok().filter(Loose::followed) else {
                assert!(!fit(Some(usize::MAX)).is_ok_and(|f| f.followed()), "{}", name);
                continue;
            };
            for beat in [plain.net(), usize::MAX] {
                let Ok(f) = fit(Some(beat)) else { panic!("{}: a fit of {} refused at {beat}", name, plain.net()) };
                assert!(f.mark() == plain.mark(), "{}: another fit at {beat}", name);
                same += 1;
            }
        }
    }
    assert!(same > 0);
}

/// Where no net under the cap holds the vertices, the nearest fit is the finest net reached: what the refusal names,
/// its farthest vertex past the tolerance and no farther than the refusal said (made tight on that net). Where a fit
/// holds them it is that fit, bit for bit. With guides, every one the map lays is followed.
#[test]
fn the_nearest_fit_is_the_finest_net_reached() {
    let w = Watch::none();
    let s = sheet(&|a, b| [a, b, (a * a - b * b) / 10.0], [-5.0, 5.0], [-5.0, 5.0], [20, 20], &|_, _| true);
    let every = all(&s.mesh);
    let tol = s.mesh.exact();
    let Err(Refused::Loose { worst, net, .. }) = fit_stepped(&s.mesh, &every, tol, false, true, SOLVER_STEPS, 25, &w) else { panic!("held") };
    let near = fit_stepped(&s.mesh, &every, tol, true, true, SOLVER_STEPS, 25, &w).unwrap();
    assert!(near.worst > tol && near.worst <= worst && near.surface.count() == net, "{} of {worst} on {:?}", near.worst, near.surface.count());
    // held: the fit itself
    assert_eq!(fit_found_near(&s.mesh, &every, tol, 0, &w), fit_found(&s.mesh, &every, tol, 0, &w));
    // a tolerance no net of these vertices reaches: refused, and its nearest fit
    let fine = 1e-9 * tol;
    assert!(matches!(fit_found(&s.mesh, &every, fine, 0, &w), Err(Refused::Loose { .. })));
    let (guides, found) = fit_found_near(&s.mesh, &every, fine, 0, &w).unwrap();
    assert!(guides.is_empty() && found.uses.is_empty() && found.patch.worst > fine && found.patch.worst < tol, "{}", found.patch.worst);
    let n = [20, 20];
    let g = &|a: f64, b: f64| [a, b, (a * a - b * b) / 10.0];
    let lines = vec![
        guide_on(g, [-5.0, 5.0], [-5.0, 5.0], n, Way::U, &walk(0, 10, 1, 0, 20)),
        guide_on(g, [-5.0, 5.0], [-5.0, 5.0], n, Way::V, &walk(10, 0, 0, 1, 20)),
    ];
    for fit in [fit_guided_near, fit_drawn_near] {
        let got = fit(&s.mesh, &every, fine, &lines, &w).unwrap();
        assert!(got.patch.worst > fine && got.patch.worst < 10.0 * tol && got.uses == [Use::Used, Use::Used], "{} {:?}", got.patch.worst, got.uses);
        assert!(got.levels.iter().all(Option::is_some));
    }
    assert!(matches!(fit_guided(&s.mesh, &every, fine, &lines, &w), Err(Refused::Loose { .. })));
    // what is refused for another reason stays refused
    assert_eq!(fit_found_near(&s.mesh, &[], tol, 0, &w).err(), Some(Refused::Empty));
    assert_eq!(fit_guided_near(&s.mesh, &every, 0.0, &lines, &w).err(), Some(Refused::NoTolerance));
}
