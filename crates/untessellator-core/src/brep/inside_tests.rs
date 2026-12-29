//! A shell asked over its tree of facets tells what the sum over them all tells.

use super::*;
use std::f64::consts::TAU;

/// A torus of `n` x `m` cells, its tube waved so that it is nowhere flat.
fn waved_torus(n: usize, m: usize) -> (Vec<V3>, Vec<[u32; 3]>) {
    let mut verts = Vec::new();
    let mut tv = Vec::new();
    for i in 0..n {
        for j in 0..m {
            let (u, v) = (TAU * i as f64 / n as f64, TAU * j as f64 / m as f64);
            let r = 3.0 + 0.4 * (5.0 * u).sin() * (3.0 * v).cos();
            verts.push([(10.0 + r * v.cos()) * u.cos(), (10.0 + r * v.cos()) * u.sin(), r * v.sin()]);
            let at = |i: usize, j: usize| ((i % n) * m + j % m) as u32;
            let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
            tv.extend([[a, b, c], [a, c, d]]);
        }
    }
    (verts, tv)
}

/// Numbers from 0 to 1, the same every run.
fn numbers() -> impl FnMut() -> f64 {
    let mut s = 0x2545_f491_4f6c_dd1du64;
    move || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Closed; with holes, so that its winding number is any; and with facets given twice and turned over, so that some
/// edges are run several times: the tree's winding number is the sum's but for the rounding, and it finds a facet near a
/// point where there is one, for points far off, among the facets, by them and on them.
#[test]
fn the_tree_tells_what_the_sum_tells() {
    let watch = Watch::none();
    let (verts, whole) = waved_torus(60, 30);
    let mut next = numbers();
    let holed: Vec<[u32; 3]> = whole.iter().copied().filter(|_| next() > 0.1).collect();
    let mut folded = whole.clone();
    for t in 0..400 {
        let [a, b, c] = whole[t * 7];
        folded.push(if t % 2 == 0 { [a, b, c] } else { [a, c, b] });
    }
    for (name, tv) in [("whole", &whole), ("holed", &holed), ("folded", &folded)] {
        let tris: Vec<usize> = (0..tv.len()).collect();
        let tree = Wound::new(&verts, tv, &tris, &watch).unwrap();
        let (mut inside, mut close) = (0, 0);
        for i in 0..1500 {
            let mut p: V3 = std::array::from_fn(|_| 30.0 * next() - 15.0);
            if i % 3 == 0 {
                p[2] *= 0.2;
            }
            if i % 3 == 1 {
                // by a facet, or on it
                let [a, b, c] = tv[(next() * tv.len() as f64) as usize].map(|v| verts[v as usize]);
                let off = [0.0, 1e-9, 1e-4, 0.1][i % 4] * (2.0 * next() - 1.0);
                p = add(scale(add(add(a, b), c), 1.0 / 3.0), scale(normalize(cross(sub(b, a), sub(c, a))), off));
            }
            let (w, gap) = winding(&verts, tv, &tris, p, &watch);
            for tol in [1e-6, 1e-3, 0.5] {
                assert_eq!(tree.near(p, tol), gap <= tol, "{name}: {p:?}, {gap} from it, tolerance {tol}");
                close += usize::from(gap <= tol);
            }
            if gap > 1e-6 {
                assert!((tree.winding(p) - w).abs() < 1e-9, "{name}: {p:?} winds {} by the tree, {w} by the sum", tree.winding(p));
            }
            inside += usize::from((w - 1.0).abs() < 0.25);
        }
        assert!(inside > 100 && close > 100, "{name}: {inside} inside, {close} close");
    }
}

/// Asked about more points than it takes to make a tree, a shell answers as before it had one.
#[test]
fn a_shell_answers_the_same_once_it_has_a_tree() {
    let watch = Watch::none();
    let (verts, tv) = waved_torus(40, 20);
    let members = vec![(0..tv.len()).collect::<Vec<usize>>()];
    let mut asked = Shells::new(&verts, &tv, &members, 1e-3, &watch);
    let mut next = numbers();
    let points: Vec<V3> = (0..ASKED).map(|_| [26.0 * next() - 13.0, 26.0 * next() - 13.0, 4.0 * next() - 2.0]).collect();
    let before: Vec<Option<bool>> = points.iter().map(|&p| asked.holds(0, p)).collect();
    assert!(asked.trees[0].is_none());
    let after: Vec<Option<bool>> = points.iter().map(|&p| asked.holds(0, p)).collect();
    assert!(asked.trees[0].is_some());
    assert_eq!(before, after);
    assert!(before.contains(&Some(true)) && before.contains(&Some(false)));
}

/// A node's rim is short: it grows as the square root of its shell's facets, and all of them together as the facets.
#[test]
fn the_trees_rims_are_short() {
    let mut looks = Vec::new();
    for n in [40, 80, 160] {
        let watch = Watch::none();
        let (verts, tv) = waved_torus(2 * n, n);
        let tree = Wound::new(&verts, &tv, &(0..tv.len()).collect::<Vec<_>>(), &watch).unwrap();
        let widest = tree.nodes.iter().skip(1).map(|n| n.rim.1 - n.rim.0).max().unwrap();
        looks.push(widest as f64 / (tv.len() as f64).sqrt());
        assert_eq!(tree.nodes[0].rim, (tree.nodes[0].rim.0, tree.nodes[0].rim.0), "a closed shell has no rim");
        assert!(tree.rims.len() < 6 * tv.len(), "{} edges of {} facets", tree.rims.len(), tv.len());
    }
    assert!(looks.iter().all(|&l| l < 4.0), "{looks:?}");
}
