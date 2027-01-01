//! The tree of a mesh's facets finds what holding a point against every facet finds.

use super::*;

/// Facets of a waved sheet given to faces in patches, some to none, some faces without any: the nearest facet of two
/// faces is as near as the nearest of them all taken one by one, and the very one found when no box is passed over
/// for holding none of theirs; and a point is told past the reach where the nearest facet is, with its distance.
#[test]
fn the_tree_finds_what_every_facet_does() {
    let mut s = 0x2545_f491_4f6c_dd1du64;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s >> 11) as f64 / (1u64 << 53) as f64
    };
    let watch = Watch::none();
    let n = 40;
    let at = |i: usize, j: usize| {
        let (x, y) = (i as f64 / n as f64, j as f64 / n as f64);
        [10.0 * x, 10.0 * y, (7.0 * x).sin() * (5.0 * y).cos()]
    };
    let faces = 12;
    let (mut positions, mut facet_face) = (Vec::new(), Vec::new());
    for i in 0..n {
        for j in 0..n {
            for p in [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j), at(i + 1, j + 1), at(i, j + 1)] {
                positions.extend(p);
            }
            // face 10 gets no facet, 11 a few far apart, and the last patches are in no face
            let f = if (i * n + j) % 397 == 0 { 11 } else { i / 10 * 4 + j / 10 };
            facet_face.extend([if f == 10 || f > 11 { NONE } else { f }; 2]);
        }
    }
    let mesh = Mesh::new(positions).unwrap();
    assert_eq!(mesh.count, facet_face.len());
    let boxes = Boxes::of(&mesh, &watch).unwrap();
    let places = Places::of(&boxes, &facet_face, faces, &watch);
    let gap = |p: V3, t: usize| norm(nearest_on_triangle([0, 1, 2].map(|c| sub(mesh.corner(t, c), p))));
    let (mut past, mut by) = (0, 0);
    for k in 0..3000 {
        // on a corner, near the sheet, and far off
        let mut p = at((next() * n as f64) as usize, (next() * n as f64) as usize);
        let off = [0.0, 0.1, 1.0, 30.0][k % 4];
        p = p.map(|x| x + off * (next() - 0.5));
        let pick = |x: f64| if x > 0.9 { NONE } else { (x / 0.9 * faces as f64) as usize };
        let of = [pick(next()), pick(next())];
        let own = |t: usize| of.contains(&facet_face[t]);
        let found = boxes.nearest_of(p, of, &places, &watch);
        assert_eq!(found, boxes.search(p, own, |_| true, f64::NEG_INFINITY, &watch), "{p:?} of {of:?}");
        assert_eq!(found.0, (0..mesh.count).filter(|&t| own(t)).map(|t| gap(p, t)).fold(f64::INFINITY, f64::min));
        let nearest = (0..mesh.count).map(|t| gap(p, t)).fold(f64::INFINITY, f64::min);
        let reach = 0.02;
        let told = boxes.past(p, reach, &watch);
        if nearest > reach {
            assert_eq!(told, nearest, "{p:?}");
            past += 1;
        } else {
            assert!(told <= reach, "{p:?}: {told}");
            // and a point beside it, asked by the facet this one was found by first, as it would be alone
            let beside = p.map(|x| x + 0.05 * (next() - 0.5));
            let nearest = (0..mesh.count).map(|t| gap(beside, t)).fold(f64::INFINITY, f64::min);
            let told = boxes.past(beside, reach, &watch);
            assert!(if nearest > reach { told == nearest } else { told <= reach }, "{beside:?} beside {p:?}: {told}, not {nearest}");
            by += 1;
        }
    }
    assert!(past > 500 && by > 500, "{past} past, {by} by");
}
