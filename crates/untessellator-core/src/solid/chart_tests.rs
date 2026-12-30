//! A loop's runs passed over change no count.

use super::*;

/// Loops of many steps, wavy round a point, back and forth like a comb, and winding round a surface that goes round one
/// way or both: each loop's count at points on their corners' lines, among them and off them, is the one all its
/// steps give, whichever step is left out.
#[test]
fn runs_passed_over_change_no_count() {
    let mut s = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s >> 11) as f64 / (1u64 << 53) as f64
    };
    let watch = Watch::none();
    let mut poly = |k: usize, wind: [i32; 2]| {
        let n = [40, 65, 200, 1000, 2049][k % 5];
        let at = [6.0 * next() - 3.0, 6.0 * next() - 3.0];
        let pts: Vec<[f64; 2]> = (0..n)
            .map(|i| {
                let x = i as f64 / n as f64;
                let wave = 0.3 * (TAU * 9.0 * x).sin() + 0.05 * next();
                match (wind, k % 2) {
                    ([0, 0], 0) => [at[0] + (2.0 + wave) * (TAU * x).cos(), at[1] + (2.0 + wave) * (TAU * x).sin()],
                    // the comb: out along u and back, a little higher each time
                    ([0, 0], _) => [at[0] + if i % 4 < 2 { 0.0 } else { 3.0 } + 0.1 * wave, at[1] + 3.0 * x],
                    _ => [at[0] + TAU * f64::from(wind[0]) * x + wave, at[1] + TAU * f64::from(wind[1]) * x + wave],
                }
            })
            .collect();
        let ends = |f: fn(f64, f64) -> f64| [0, 1].map(|c| pts.iter().map(|p| p[c]).reduce(f).unwrap());
        let (lo, hi, runs) = (ends(f64::min), ends(f64::max), runs(&pts, wind, &watch));
        assert_eq!(runs.len(), if n > 2 * RUN { n.div_ceil(RUN) } else { 0 });
        Poly { bound: 0, space: vec![[0.0; 3]; n], edge: vec![0; n], pts, wind, at: [0.0; 3], extent: 1.0, lo, hi, runs }
    };
    let mut charts = Vec::new();
    for (per, winds) in [
        ([false, false], vec![[0, 0]; 5]),
        ([true, false], vec![[0, 0], [0, 0], [1, 0], [-1, 0], [1, 0]]),
        ([true, true], vec![[0, 0], [1, 0], [0, 1], [1, 1], [-1, 0]]),
    ] {
        for from in 0..5 {
            let polys: Vec<Poly> = winds.iter().enumerate().map(|(k, &w)| poly(from + k, w)).collect();
            let map = Map::Plane { o: [0.0; 3], x: [1.0, 0.0, 0.0], y: [0.0, 1.0, 0.0] };
            charts.push(Chart { map, per, polys, inside: None });
        }
    }
    let mut other = 0;
    for ch in &mut charts {
        let asked: Vec<([f64; 2], Option<(usize, usize)>)> = (0..400)
            .map(|k| {
                let l = k % ch.polys.len();
                let i = (next() * ch.polys[l].pts.len() as f64) as usize;
                let q = ch.polys[l].pts[i];
                match k % 3 {
                    // over a corner, off by a turn at times; the middle of a step, that one left out; anywhere
                    0 => ([q[0] + if k % 2 == 0 && ch.per[0] { TAU } else { 0.0 }, q[1] + next() - 0.5], None),
                    1 => {
                        let b = Chart::next(&ch.polys[l], i);
                        ([0.5 * (q[0] + b[0]), 0.5 * (q[1] + b[1])], Some((l, i)))
                    }
                    _ => ([12.0 * next() - 6.0, 12.0 * next() - 6.0], None),
                }
            })
            .collect();
        let told: Vec<Vec<i32>> = asked.iter().map(|&(p, skip)| ch.winds(p, skip, &watch)).collect();
        ch.polys.iter_mut().for_each(|p| p.runs.clear());
        for (&(p, skip), told) in asked.iter().zip(&told) {
            assert_eq!(*told, ch.winds(p, skip, &watch), "{p:?} without {skip:?}, {:?}", ch.per);
            other += told.iter().filter(|&&c| c != 0).count();
        }
    }
    assert!(other > 3000, "{other} loops round a point");
}
