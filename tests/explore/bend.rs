//! The bend rule of the NG walk (painting/bend_ng.rs): a rogue facet put beside a primitive, over a random edge of its rim,
//! of a random size, lying along the surface or turned about that edge. One turned is so small that each of its corners
//! lies within the tolerance all the same: only how it bends tells it from the surface's own.
use super::shapes::{Rng, Soup, cone, cylinder, edge_key, plane, sphere, torus};
use super::*;
use untessellator::painting::ExplorerNg;

/// The tolerance the rogues hide in, x the diagonal: that of a roughly exported part.
const TOL: f64 = 1e-3;

/// The five primitives, finely faceted, with the projection onto each.
fn fine() -> Vec<Primitive> {
    let soups = [
        plane(4.0, 3.0, 5, 4),
        cylinder(5.0, 4.0, 3, 0.0, 90.0, 48),
        cone(2.0, 4.0, 3.0, 4, 0.0, 120.0, 48),
        sphere(5.0, -30.0, 30.0, 20, 0.0, 90.0, 32),
        torus(10.0, 2.0, -45.0, 45.0, 8, 0.0, 60.0, 24),
    ];
    primitives().into_iter().zip(soups).map(|((name, _, kind, onto), soup)| (name, soup, kind, onto)).collect()
}

/// A facet over an edge of `soup`'s rim, its corner on the surface (`onto`), then turned about the edge by `deg` degrees
/// (in or out); and how high it is, random, up to `most` (model units).
fn rogue(soup: &Soup, onto: &dyn Fn(V3) -> V3, r: &mut Rng, deg: f64, most: f64) -> ([V3; 3], f64) {
    let uses = soup.edge_uses();
    let rim: Vec<[V3; 3]> = soup
        .tris()
        .into_iter()
        .flat_map(|t| [[t[0], t[1], t[2]], [t[1], t[2], t[0]], [t[2], t[0], t[1]]])
        .filter(|[a, b, _]| uses[&edge_key(*a, *b)] == 1)
        .collect();
    let [a, b, c] = rim[(r.draw() % rim.len() as u64) as usize];
    let (along, n) = (normalize(sub(b, a)), normalize(cross(sub(b, a), sub(c, a))));
    let middle = scale(add(a, b), 0.5);
    // hardly higher than the edge sags it would stand up on the surface
    let least = 12.0 * norm(sub(onto(middle), middle));
    let height = r.range(least.max(0.5 * most), most.max(1.5 * least));
    let foot = add(a, scale(sub(b, a), r.range(0.1, 0.9)));
    let v = sub(onto(add(foot, scale(cross(along, n), height))), a);
    let (sin, cos) = deg.to_radians().sin_cos();
    let d = add(a, add(add(scale(v, cos), scale(cross(along, v), sin)), scale(along, dot(along, v) * (1.0 - cos))));
    ([b, a, d], height)
}

/// The walk from a random facet of `soup`, the `rogue` after it: whether it takes that too; None where it does not read `soup`
/// itself whole, as `kind`.
fn read_with(soup: &Soup, rogue: [V3; 3], kind: Kind, r: &mut Rng) -> Option<bool> {
    let mut m = soup.clone().and(&Soup(rogue.concat())).mesh();
    m.set_tolerance(TOL * m.diagonal).unwrap();
    let n = soup.count();
    let seed = (r.draw() % n as u64) as usize;
    let (read, facets) = explored_by(&ExplorerNg::default(), &m, seed);
    let own = facets.iter().filter(|&&t| t < n).count();
    ((read, own) == (kind, n)).then(|| facets.contains(&n))
}

/// [`read_with`], `soup` read whole.
fn taken(soup: &Soup, rogue: [V3; 3], kind: Kind, r: &mut Rng, what: &str) -> bool {
    read_with(soup, rogue, kind, r).unwrap_or_else(|| panic!("{what}: the primitive itself not read whole"))
}

/// Over any edge of the rim, of any size: along the surface it is taken.
#[test]
fn a_facet_beside_a_primitive_along_its_surface_is_taken() {
    for (name, soup, kind, onto) in fine() {
        let mut r = Rng::new(11);
        for k in 0..18 {
            let (facet, height) = rogue(&soup, &onto, &mut r, 0.0, [0.02, 0.1, 0.4][k % 3]);
            let what = format!("{name}, rogue {k}, {height:.3} high");
            assert!(taken(&soup, facet, kind, &mut r, &what), "{what}: left out");
        }
    }
}

/// Turned about its edge, either way, it is left out, though its corners all lie within the tolerance.
#[test]
fn a_small_facet_beside_a_primitive_turned_off_its_surface_is_left_out() {
    for (name, soup, kind, onto) in fine() {
        let (mut r, mut hidden) = (Rng::new(12), 0);
        for k in 0..24 {
            let deg = r.range(8.0, 28.0) * if k % 2 == 0 { 1.0 } else { -1.0 };
            let (facet, height) = rogue(&soup, &onto, &mut r, deg, 0.01);
            let off = norm(sub(facet[2], onto(facet[2])));
            hidden += usize::from(off < TOL * soup.mesh().diagonal);
            let what = format!("{name}, rogue {k}, {height:.3} high, turned by {deg:.1}, {off:.1e} off");
            assert!(!taken(&soup, facet, kind, &mut r, &what), "{what}: taken");
        }
        assert!(hidden >= 12, "{name}: {hidden} of 24 within the tolerance");
    }
}

/// Across a curved primitive, over an edge of its rim, its third corner farther along the same arc and off the surface by a
/// part of the tolerance: it stands up on the surface, though every corner is held.
#[test]
fn a_cap_across_a_curved_primitive_is_left_out() {
    for (name, soup, kind, onto) in fine().into_iter().filter(|p| p.2 != Kind::Plane) {
        let (mut r, mut tried) = (Rng::new(14), 0);
        for k in 0..400 {
            let deg = r.range(8.0, 28.0);
            let ([b, a, _], _) = rogue(&soup, &onto, &mut r, 0.0, 0.1);
            let third = soup.tris().into_iter().find(|t| t.contains(&a) && t.contains(&b)).unwrap();
            let c = third.into_iter().find(|&p| p != a && p != b).unwrap();
            let along = normalize(sub(b, a));
            let out = normalize(sub(scale(along, dot(sub(c, a), along)), sub(c, a)));
            let far = onto(add(a, scale(sub(b, a), r.range(2.0, 4.0))));
            let middle = scale(add(a, far), 0.5);
            let sag = norm(sub(onto(middle), middle));
            // an edge along a ruling has no sag to stand up by
            if sag < 1e-3 {
                continue;
            }
            // b lies off the chord by about what it sags by there: as high as that, it stands up by `deg`
            let l = norm(sub(far, a));
            let at = dot(sub(b, a), normalize(sub(far, a))) / l;
            let height = 4.0 * at * (1.0 - at) * sag / deg.to_radians().tan() / at;
            let on = onto(add(far, scale(out, height)));
            // off it, out or in, by a fifth of the tolerance
            let up = normalize(cross(along, out));
            let d = add(on, scale(up, 0.2 * TOL * soup.mesh().diagonal * if k % 2 == 0 { 1.0 } else { -1.0 }));
            let what = format!("{name}, cap {k}, {height:.3} high, standing up by {deg:.1}");
            assert!(!taken(&soup, [b, a, d], kind, &mut r, &what), "{what}: taken");
            tried += 1;
            if tried == 12 {
                break;
            }
        }
        assert!(tried == 12, "{name}: {tried} caps");
    }
}

/// On a rough face the noise it learns lets in a facet as rough as its own, not one turned by much more. The walk leaves a few
/// rough faces short, with a rogue beside them or not (a corner farther off than its hold limit): they say nothing of the bend.
#[test]
fn a_rough_primitive_takes_a_facet_as_rough_as_its_own() {
    for (name, soup, kind, onto) in fine() {
        let (mut r, mut read) = (Rng::new(13), 0);
        for k in 0..10 {
            let rough = soup.clone().noisy(k, 0.2 * TOL * soup.mesh().diagonal);
            // as high as its own facets, so as rough
            let (facet, height) = rogue(&rough, &onto, &mut r, 0.0, 0.3);
            let what = format!("{name}, rough {k}, {height:.3} high");
            let took = read_with(&rough, facet, kind, &mut r);
            assert!(took != Some(false), "{what}: left out");
            read += usize::from(took.is_some());
            let (facet, height) = rogue(&rough, &onto, &mut r, if k % 2 == 0 { 25.0 } else { -25.0 }, 0.01);
            let what = format!("{name}, rough {k}, {height:.3} high, turned");
            let took = read_with(&rough, facet, kind, &mut r);
            assert!(took != Some(true), "{what}: taken");
            read += usize::from(took.is_some());
        }
        assert!(read >= 17, "{name}: {read} of 20 read whole");
    }
}

/// Each primitive, finely and coarsely faceted, its corners as `make` gives them (from the primitive and its diagonal),
/// explored from 12 seeds at the mesh's own tolerance and at TOL x the diagonal: how many of these 240 walks read it
/// whole as its own kind, and for each shape read so short of 12, what it was read as.
fn readings(make: &dyn Fn(&Soup, f64) -> Soup) -> (usize, Vec<String>) {
    let (mut whole, mut short) = (0, Vec::new());
    for (name, soup, kind, _) in fine().into_iter().chain(primitives()) {
        let s = make(&soup, soup.mesh().diagonal);
        for tol in [None, Some(TOL)] {
            let mut m = s.mesh();
            if let Some(t) = tol {
                m.set_tolerance(t * m.diagonal).unwrap();
            }
            let n = m.count;
            let mut r = Rng::new(5);
            let mut got = std::collections::BTreeMap::new();
            for _ in 0..12 {
                let seed = (r.draw() % n as u64) as usize;
                let (read, facets) = explored_by(&ExplorerNg::default(), &m, seed);
                let what = format!("{read:?} {}", if facets.len() == n { "whole" } else { "part" });
                *got.entry(what).or_insert(0usize) += 1;
            }
            let ok = got.get(&format!("{kind:?} whole")).copied().unwrap_or(0);
            whole += ok;
            if ok < 12 {
                short.push(format!("    {name} ({n} facets), tolerance {tol:?}: {ok}/12 {got:?}"));
            }
        }
    }
    (whole, short)
}

/// The corners rounded to single precision, as an STL file stores them, after moving the primitive by `at` x its
/// diagonal.
fn single_precision(at: [f64; 3]) -> impl Fn(&Soup, f64) -> Soup {
    move |s, d| {
        let moved = if at == [0.0; 3] { s.clone() } else { s.clone().moved(at.map(|k| k * d)) };
        moved.map(|p| p.map(|c| f64::from(c as f32)))
    }
}

/// Each corner moved by noise of up to `most` x the diagonal.
fn noise(most: f64) -> impl Fn(&Soup, f64) -> Soup {
    move |s, d| s.clone().noisy(3, most * d)
}

/// [`readings`] of every walk whole, or which were not.
fn all_whole(make: &dyn Fn(&Soup, f64) -> Soup) {
    let (whole, short) = readings(make);
    assert!(whole == 240, "{whole}/240 read whole as their kind:\n{}", short.join("\n"));
}

/// Each primitive, finely and coarsely faceted, its corners rounded to single precision as an STL file stores them, at
/// the mesh's own tolerance and at a rough export's (TOL x the diagonal): read whole, as its own kind, from any seed.
/// Rounded, the surfaces a kind with more parameters fits as well lie off the corners by the rounding alone.
#[test]
fn each_primitive_its_corners_rounded_to_single_precision_is_read_whole_as_its_kind() {
    all_whole(&single_precision([0.0; 3]));
}

/// As there, the primitive 100 diagonals from the origin: rounded to single precision its corners lie off it by about
/// a millionth of the diagonal, up and down at random.
#[test]
fn each_primitive_rounded_to_single_precision_far_from_the_origin_is_read_whole_as_its_kind() {
    all_whole(&single_precision([100.0, -60.0, 80.0]));
}

/// As there, each corner moved off the primitive by noise of up to a millionth of the diagonal.
#[test]
fn each_primitive_its_corners_off_by_a_millionth_of_the_diagonal_is_read_whole_as_its_kind() {
    all_whole(&noise(1e-6));
}

/// As there, each corner moved off the primitive by noise of up to three millionths of the diagonal.
#[test]
fn each_primitive_its_corners_off_by_three_millionths_of_the_diagonal_is_read_whole_as_its_kind() {
    all_whole(&noise(3e-6));
}

/// How often each primitive, finely and coarsely faceted, is read whole as its own kind (from 12 seeds, at the mesh's own
/// tolerance and at TOL x the diagonal) when its corners are rounded to single precision near the origin and far from it,
/// or moved off it by noise of a few millionths of the diagonal: a table, of 240 walks for each input, with what each
/// shape read short of 12 was read as. A measurement, not a check: run it with
/// `cargo test --release --test explore readings_under_rounding_and_noise -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement: prints the table"]
fn readings_under_rounding_and_noise() {
    let inputs: [(&str, Box<dyn Fn(&Soup, f64) -> Soup>); 6] = [
        ("f32, at the origin", Box::new(single_precision([0.0; 3]))),
        ("f32, 100 diagonals from the origin", Box::new(single_precision([100.0, -60.0, 80.0]))),
        ("f32, 1000 diagonals from the origin", Box::new(single_precision([1000.0, -600.0, 800.0]))),
        ("noise up to 1e-6 x diagonal", Box::new(noise(1e-6))),
        ("noise up to 3e-6 x diagonal", Box::new(noise(3e-6))),
        ("noise up to 1e-5 x diagonal", Box::new(noise(1e-5))),
    ];
    let table: Vec<String> = inputs
        .iter()
        .map(|(input, make)| {
            let (whole, short) = readings(make.as_ref());
            format!("{input:<40} {whole:>3}/240\n{}", short.join("\n"))
        })
        .collect();
    println!("{}", table.join("\n"));
}
