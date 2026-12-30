//! Freeform faces read from the facets (painting::patches), on parts made here, where it is known of each facet which face
//! it is on: each face bent both ways is found in one piece, and nothing is where elementary surfaces hold the part.

use untessellator::geom::{cross, dot};
use untessellator::measurements;
use untessellator::mesh::Mesh;
use untessellator::painting::{self, Patched};
use untessellator::watch::Watch;
use untessellator::{pipeline, pipeline::Options, step};
use untessellator_shapes::catalogue::{CHANGES, SHAPES, made};
use untessellator_shapes::{Soup, revolved};

fn shape(id: &str) -> Soup {
    let i = SHAPES.iter().position(|s| s.id == id).unwrap_or_else(|| panic!("no shape {id}"));
    let values: Vec<f64> = SHAPES[i].params.iter().chain(CHANGES).map(|p| p.default).collect();
    made(i, &values).unwrap()
}

/// The mesh as an STL file holds it, in single precision.
fn filed(soup: &Soup) -> Mesh {
    Mesh::new(soup.0.iter().map(|&x| f64::from(x as f32)).collect()).unwrap()
}

/// The patches of a mesh whose surface waves by `wave`, each facet in one at the most and every corner within the patch's own
/// tolerance, no wider than any region's (2.5 of the mesh's).
fn read(mesh: &Mesh, wave: f64) -> Vec<Patched> {
    let all = painting::patches(mesh, measurements::FaceTol::ChordAtLeast(wave), None, &Watch::none()).unwrap();
    let mut taken = vec![false; mesh.count];
    for p in &all {
        assert!(p.tol <= 2.5 * mesh.exact(), "a patch at {:.2e}, the mesh known to {:.2e}", p.tol, mesh.exact());
        for &t in &p.facets {
            assert!(!std::mem::replace(&mut taken[t], true), "facet {t} is in two patches");
            for c in 0..3 {
                let off = p.surface.distance(mesh.corner(t, c)).abs();
                assert!(off <= p.tol * (1.0 + 1e-9), "facet {t} is {off:.2e} off its patch, tolerance {:.2e}", p.tol);
            }
        }
    }
    all
}

/// A box, its top bent both ways: `top` over 40 x 30, cut into `n` x `n` pieces at `at` of the way (0 to 1); and of each
/// facet whether it is on the top.
fn pillow(n: usize, at: impl Fn(usize) -> f64, top: impl Fn(f64, f64) -> f64) -> (Soup, Vec<bool>) {
    let (mut soup, mut on) = (Soup::default(), Vec::new());
    let p = |i: usize, j: usize| {
        let (x, y) = (40.0 * at(i), 30.0 * at(j));
        [x, y, top(x, y)]
    };
    let low = |q: [f64; 3]| [q[0], q[1], 0.0];
    for i in 0..n {
        for j in 0..n {
            let [a, b, c, d] = [p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1)];
            soup.quad(a, b, c, d);
            on.extend([true; 2]);
            soup.quad(low(d), low(c), low(b), low(a));
            on.extend([false; 2]);
        }
        for (a, b) in [(p(i, 0), p(i + 1, 0)), (p(i + 1, n), p(i, n)), (p(0, i + 1), p(0, i)), (p(n, i), p(n, i + 1))] {
            soup.quad(low(a), low(b), b, a);
            on.extend([false; 2]);
        }
    }
    (soup, on)
}

fn bulge(x: f64, y: f64) -> f64 {
    12.0 + 5.0 * (0.05 * x).sin() * (0.07 * y + 0.2).sin() + 0.002 * x * y
}

/// The top is found whole, in one patch, and nothing else is.
fn whole(name: &str, soup: &Soup, on: &[bool]) {
    let mesh = filed(soup);
    let all = read(&mesh, 5e-5 * mesh.diagonal);
    let sizes: Vec<usize> = all.iter().map(|p| p.facets.len()).collect();
    assert_eq!(sizes, [on.iter().filter(|&&o| o).count()], "{name}: the patches' facets");
    assert!(all[0].facets.iter().all(|&t| on[t]), "{name}: a patch with facets off the top");
}

#[test]
fn a_bulged_top_is_one_patch_however_it_is_meshed() {
    let even = |n: usize| move |i: usize| i as f64 / n as f64;
    for n in [16, 40, 80] {
        let (soup, on) = pillow(n, even(n), bulge);
        whole(&format!("{n} x {n}"), &soup, &on);
    }
    // its pieces up to three times as long at one end as at the other
    let (soup, on) = pillow(40, |i| (i as f64 / 40.0 + (i as f64 / 40.0).powi(2)) / 2.0, bulge);
    whole("uneven", &soup, &on);
    let (soup, on) = pillow(40, even(40), bulge);
    whole("turned", &soup.clone().rotated([31.0, 47.0, 113.0]), &on);
    whole("moved", &soup.clone().moved([300.0, -200.0, 150.0]), &on);
    for k in [0.05, 20.0] {
        whole(&format!("times {k}"), &soup.clone().scaled(k), &on);
    }
}

/// The face tolerance says how far the surface may wave between the corners, not how far they may be off it: a hundred times the
/// mesh's own brings no corner farther off (`read` holds each to its patch's). Set as a distance it holds for the middles of
/// the edges too: below their sag there is no patch.
#[test]
fn a_wide_face_tolerance_does_not_let_the_corners_go() {
    let (soup, on) = pillow(24, |i| i as f64 / 24.0, bulge);
    let mut mesh = filed(&soup);
    mesh.set_tolerance(1e-3).unwrap();
    for wide in [0.01, 0.1] {
        let all = read(&mesh, wide);
        assert_eq!(all.iter().map(|p| p.facets.len()).collect::<Vec<_>>(), [on.iter().filter(|&&o| o).count()], "at {wide}");
    }
    let within = |d: f64| painting::patches(&mesh, measurements::FaceTol::Within(d), None, &Watch::none()).unwrap();
    let sag = |p: &Patched| {
        let middle = |t: usize, k: usize| [0, 1, 2].map(|i| 0.5 * (mesh.corner(t, k)[i] + mesh.corner(t, (k + 1) % 3)[i]));
        p.facets.iter().flat_map(|&t| [0, 1, 2].map(|k| p.surface.distance(middle(t, k)).abs())).fold(0.0, f64::max)
    };
    let all = within(0.05);
    assert_eq!(all.len(), 1);
    let most = sag(&all[0]);
    assert!(most > 5e-3 && most <= 0.05, "the edges' middles are {most:.2e} off");
    assert!(within(4e-3).iter().all(|p| sag(p) <= 4e-3));
}

/// A top that is flat over its first half and bends both ways past it: the flat facets are a plane's, and in no patch, though
/// the patch's surface goes on flat over them.
#[test]
fn a_flat_piece_beside_a_patch_stays_the_painters() {
    let past = |x: f64| (x - 20.0).max(0.0);
    let (soup, on) = pillow(40, |i| i as f64 / 40.0, |x, y| 12.0 + 1e-3 * past(x).powi(3) * (1.0 + 0.5 * (0.1 * y).sin()));
    let mesh = filed(&soup);
    let all = read(&mesh, 5e-5 * mesh.diagonal);
    let flat = |t: usize| (0..3).all(|k| mesh.corner(t, k)[0] <= 20.0);
    let bent = (0..mesh.count).filter(|&t| on[t] && !flat(t)).count();
    let facets: Vec<usize> = all.iter().flat_map(|p| p.facets.iter().copied()).collect();
    assert_eq!(facets.iter().filter(|&&t| flat(t)).count(), 0, "flat facets in a patch");
    assert!(facets.len() * 10 >= bent * 9, "{} of the {bent} facets past the flat half in patches", facets.len());
}

/// Two bulges that meet in a crease are two patches, neither with a facet of the other's.
#[test]
fn a_crease_parts_two_patches() {
    let (soup, on) = pillow(40, |i| i as f64 / 40.0, |x, y| bulge(x, y) - 0.25 * (x - 20.0).max(0.0));
    let mesh = filed(&soup);
    let all = read(&mesh, 5e-5 * mesh.diagonal);
    assert_eq!(all.iter().map(|p| p.facets.len()).collect::<Vec<_>>(), [1600, 1600]);
    for p in &all {
        let left = mesh.centroids[p.facets[0]][0] < 20.0;
        assert!(p.facets.iter().all(|&t| on[t] && (mesh.centroids[t][0] < 20.0) == left));
    }
}

/// A bent strip, a few long facets: one patch goes through every corner and swings out between the far ones, where a
/// corner's nearest point is then found on another stretch of it. The facets there are the painter's: `read` asks for each
/// corner the way the report does.
#[test]
fn a_patch_lets_go_of_the_corners_it_is_not_found_at() {
    let i = SHAPES.iter().position(|s| s.id == "bend").unwrap();
    let mut values: Vec<f64> = SHAPES[i].params.iter().chain(CHANGES).map(|p| p.default).collect();
    values[1] *= 1.6;
    let mesh = filed(&made(i, &values).unwrap());
    read(&mesh, 2e-4 * mesh.diagonal);
}

/// An edge drawn as a border is not crossed.
#[test]
fn a_border_drawn_on_it_parts_a_patch() {
    let (soup, on) = pillow(24, |i| i as f64 / 24.0, bulge);
    let mesh = filed(&soup);
    let left = |t: usize| mesh.centroids[t][0] < 20.0;
    let pairs: Vec<(usize, usize)> = (0..mesh.count)
        .filter(|&t| on[t] && left(t))
        .flat_map(|t| mesh.edges(t).iter().map(move |e| (t, e.neighbor)))
        .filter(|&(_, u)| on[u] && !left(u))
        .collect();
    assert_eq!(pairs.len(), 24);
    let barriers = painting::Barriers::new(&mesh, &pairs, &Watch::none()).unwrap();
    let found = painting::patches(&mesh, measurements::FaceTol::ChordAtLeast(5e-5 * mesh.diagonal), Some(&barriers), &Watch::none()).unwrap();
    assert_eq!(found.iter().map(|p| p.facets.len()).collect::<Vec<_>>(), [576, 576]);
    assert!(found.iter().all(|p| p.facets.iter().all(|&t| left(t) == left(p.facets[0]))));
}

/// Nothing is a patch in the shapes made of planes, cylinders, cones, spheres and tori, nor where a face bends one way only.
#[test]
fn where_elementary_surfaces_hold_the_part_there_is_none() {
    let plain = [
        "plane",
        "cylinder",
        "capped",
        "uneven",
        "cone",
        "flat-ended",
        "sphere",
        "torus",
        "box",
        "fillet",
        "cones",
        "cup",
        "dome",
        "neck",
        "tube",
        "gear",
        "cam",
    ];
    for id in plain {
        let mesh = filed(&shape(id));
        let sizes: Vec<usize> = read(&mesh, 5e-5 * mesh.diagonal).iter().map(|p| p.facets.len()).collect();
        assert!(sizes.is_empty(), "{id}: patches of {sizes:?} facets of {}", mesh.count);
    }
}

/// A pipe of bellows: arcs that go over into each other without an edge, bent outwards and inwards by turns, each a torus of
/// a sixth of the pipe. One patch holds them all within the tolerance, but each lies on its torus as exactly as the file
/// can say, and that is what the part was drawn as.
#[test]
fn many_small_elementary_faces_are_no_patch() {
    const ARCS: usize = 6;
    let (radius, bend) = (6.0, 5f64.to_radians());
    let mut profile = vec![(20.0, 0.0)];
    let half = radius * bend.sin();
    for k in 0..ARCS {
        let (middle, side) = ((2 * k + 1) as f64 * half, if k % 2 == 0 { 1.0 } else { -1.0 });
        profile.extend((1..=16).map(|i| {
            let a = bend * (f64::from(i) / 8.0 - 1.0);
            (20.0 + side * radius * (a.cos() - bend.cos()), middle + radius * a.sin())
        }));
    }
    let round: Vec<f64> = (0..=96).map(|i| f64::from(i % 96) * 3.75).collect();
    let mesh = filed(&revolved(&profile, &round));
    let sizes: Vec<usize> = read(&mesh, 5e-5 * mesh.diagonal).iter().map(|p| p.facets.len()).collect();
    assert!(sizes.is_empty(), "patches of {sizes:?} facets of {}", mesh.count);
}

fn painted(soup: &Soup, patches: bool) -> pipeline::Untessellated {
    let options = Options { flow: pipeline::Flow::Ng, patches, ..Options::default() };
    pipeline::untessellate(filed(soup), &options, &Watch::none()).unwrap()
}

/// The shapes bent both ways come out in a third of the groups at the most, the whole of each on its surfaces.
#[test]
fn freeform_shapes_are_painted_in_fewer_groups() {
    for id in ["saddle", "ellipsoid-six", "loft", "sweep", "vase", "quad"] {
        let [without, with] = [false, true].map(|p| painted(&shape(id), p));
        let [a, b] = [&without, &with].map(|u| u.painted.groups.len());
        println!("{id}: {a} groups, {b} with patches");
        assert!(3 * b <= a + 8, "{id}: {b} groups with patches, {a} without");
        assert!(with.deviation.worst_rel <= 2.0 * with.mesh.on_rel.max(without.deviation.worst_rel), "{id}: {:.1e} off", with.deviation.worst_rel);
        assert_eq!(with.painted.unpainted, 0, "{id}");
    }
}

/// The whole flow with it asked for: the painting has the top as one group, and the solid built from it is closed, has it as
/// one face, and the mesh's volume; by default the painting is as it was.
#[test]
fn the_painting_and_the_solid_have_the_face() {
    let (soup, _) = pillow(24, |i| i as f64 / 24.0, bulge);
    let with = painted(&soup, true);
    let count = |u: &pipeline::Untessellated| (u.painted.groups.len(), painting::patch_count(&u.painted.groups));
    assert_eq!(count(&with), (6, 1), "a top, four sides, a bottom");
    let without = painted(&soup, false);
    assert!(count(&without).0 > 12 && count(&without).1 == 0, "{:?}", count(&without));
    let volume: f64 = soup.tris().iter().map(|t| dot(t[0], cross(t[1], t[2])) / 6.0).sum();
    let watch = Watch::none();
    let (solid, refused) = pipeline::solid(&with.mesh, &with.painted, &with.bodies, &watch).unwrap();
    assert!(refused.is_none(), "{refused:?}");
    assert!(solid.faults(&watch).unwrap().is_empty());
    let written = step::measure(&step::read(&step::write(&solid, "pillow")).unwrap());
    let [body] = &written.bodies[..] else { panic!("{} bodies", written.bodies.len()) };
    assert!(body.closed && body.faces.values().sum::<usize>() == 6, "{body:?}");
    let own = *body.volume.as_ref().unwrap();
    // (the top bulges past its facets, by less than a thousandth of the whole)
    assert!((own - volume).abs() < 1e-3 * volume, "{own} mm3, the mesh {volume}");
}
