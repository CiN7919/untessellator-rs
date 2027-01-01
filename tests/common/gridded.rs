//! Boxes gridded by lines given along each axis, as solids made in the tests (untessellator-shapes' gridded_box): lines closer than the solid's
//! tolerance give facet vertices that close (brep.rs merges them). And a loft whose solids leave its mesh.

use untessellator::{mesh::Mesh, painting, watch::Watch};
use untessellator_shapes::{gridded_box, lines};

/// The mesh with no facet painted.
pub fn unpainted(mesh: &Mesh) -> painting::Painted {
    painting::Painted { owner: vec![-1; mesh.count], unpainted: mesh.count, ..Default::default() }
}

/// A box of `n` x `n` x `n` unit cells with a strip of cells `share` x its tolerance wide after each `every`-th line of
/// each axis: unpainted, a mesh of many facet vertices that close.
pub fn strips(n: usize, every: usize, share: f64) -> Mesh {
    let plain = lines(n, &[]);
    let width = share * Mesh::new(gridded_box([&plain, &plain, &plain])).unwrap().exact();
    let extra: Vec<f64> = (1..n).filter(|i| i % every == 0).map(|i| i as f64 + width).collect();
    let l = lines(n, &extra);
    Mesh::new(gridded_box([&l, &l, &l])).unwrap()
}

/// A box mesh's sides painted each a group on its plane, but the top's facets (the highest along z), left unpainted.
pub fn all_but_the_top(mesh: &Mesh) -> painting::Painted {
    sides(mesh, false)
}

/// A box mesh's six sides painted each a group on its plane (the groups: -x, +x, -y, +y, -z, +z).
pub fn all_sides(mesh: &Mesh) -> painting::Painted {
    sides(mesh, true)
}

/// A box mesh's sides painted each a group on its plane, the top too where `top`.
fn sides(mesh: &Mesh, top: bool) -> painting::Painted {
    let lo =
        (0..3).map(|k| (0..mesh.count).flat_map(|t| (0..3).map(move |c| (t, c))).map(|(t, c)| mesh.corner(t, c)[k]).fold(f64::INFINITY, f64::min));
    let lo: Vec<f64> = lo.collect();
    let hi: Vec<f64> = (0..3)
        .map(|k| (0..mesh.count).flat_map(|t| (0..3).map(move |c| (t, c))).map(|(t, c)| mesh.corner(t, c)[k]).fold(f64::NEG_INFINITY, f64::max))
        .collect();
    let mut owner = vec![-1i64; mesh.count];
    let mut groups = Vec::new();
    for k in 0..3 {
        for high in [false, true] {
            if k == 2 && high && !top {
                continue;
            }
            let at = if high { hi[k] } else { lo[k] };
            let tris: Vec<usize> = (0..mesh.count).filter(|&t| (0..3).all(|c| mesh.corner(t, c)[k] == at)).collect();
            let mut normal = [0.0; 3];
            normal[k] = if high { 1.0 } else { -1.0 };
            let mut origin = [0.0; 3];
            origin[k] = at;
            for &t in &tris {
                owner[t] = groups.len() as i64;
            }
            let surface = Some(untessellator::surface::Surface::Plane { origin, normal });
            groups.push(painting::Group { id: groups.len(), tris, surface, patch: None, max_deviation: 0.0, tol: None });
        }
    }
    let unpainted = owner.iter().filter(|&&o| o < 0).count();
    painting::Painted { owner, groups, unpainted, ..Default::default() }
}

/// A circle of radius 15 drawn over 20 mm into a square of 18 turned by `turn`: `around` points to a ring and `up`
/// rows of facets, the ends closed round their middles (the shape CiN7919 found solids leaving their mesh with).
pub fn round_to_square(around: usize, up: usize, turn: f64) -> Mesh {
    let mut positions: Vec<[f64; 3]> = Vec::new();
    for row in 0..=up {
        let s = row as f64 / up as f64;
        for i in 0..around {
            let a = std::f64::consts::TAU * i as f64 / around as f64;
            let half = 9.0 / a.cos().abs().max(a.sin().abs());
            let (round, square) = ([15.0 * a.cos(), 15.0 * a.sin()], [half * (a + turn).cos(), half * (a + turn).sin()]);
            positions.push([round[0] + (square[0] - round[0]) * s, round[1] + (square[1] - round[1]) * s, 20.0 * s]);
        }
    }
    let at = |row: usize, i: usize| (row * around + i % around) as u32;
    let mut triangles = Vec::new();
    for (row, i) in (0..up).flat_map(|row| (0..around).map(move |i| (row, i))) {
        triangles.push([at(row, i), at(row, i + 1), at(row + 1, i + 1)]);
        triangles.push([at(row, i), at(row + 1, i + 1), at(row + 1, i)]);
    }
    let (bottom, top) = (positions.len() as u32, positions.len() as u32 + 1);
    positions.extend([[0.0; 3], [0.0, 0.0, 20.0]]);
    for i in 0..around {
        triangles.push([bottom, at(0, i + 1), at(0, i)]);
        triangles.push([top, at(up, i), at(up, i + 1)]);
    }
    Mesh::new(triangles.iter().flatten().flat_map(|&i| positions[i as usize]).collect()).unwrap()
}

/// The loft painted at `rel` of its diagonal.
pub fn painted_loft(around: usize, up: usize, turn: f64, rel: f64) -> (Mesh, painting::Painted) {
    let mut m = round_to_square(around, up, turn);
    m.set_tolerance(rel * m.diagonal).unwrap();
    let regions = painting::surfaces(&m, &Watch::none()).unwrap();
    let painted = painting::painted(&m, &regions, &Watch::none()).unwrap();
    (m, painted)
}

/// A box of `cells` cells a side on each face, with 64 small boxes inside it that touch nothing: so many points asked
/// about that whether they are inside it is told over a tree of its facets.
pub fn boxes_in_a_box(cells: usize) -> Mesh {
    let mut soup = gridded_box([&lines(cells, &[]), &lines(cells, &[]), &lines(cells, &[])]);
    let small = gridded_box([&lines(1, &[]), &lines(1, &[]), &lines(1, &[])]);
    let side = cells as f64;
    for i in 0..64 {
        let o = [i % 4, i / 4 % 4, i / 16].map(|k| side * (0.15 + 0.2 * k as f64));
        soup.extend(small.iter().enumerate().map(|(k, x)| o[k % 3] + 0.05 * side * x));
    }
    Mesh::new(soup).unwrap()
}

/// A box crossed by strips of cells with open sheets: a saddle beside it, and its own top given once more the other way
/// round and reaching no further, so that every edge of the top has three facets or four.
pub fn sheets_beside() -> [(&'static str, Mesh); 2] {
    let solid = strips(16, 3, 0.5);
    let corners: Vec<f64> = (0..solid.count * 3).flat_map(|c| solid.corner(c / 3, c % 3)).collect();
    let high = corners.iter().skip(2).step_by(3).copied().fold(f64::MIN, f64::max);
    let saddle = untessellator_shapes::saddle(40).0.as_chunks::<3>().0.iter().flat_map(|p| [p[0] + 1e3, p[1], p[2]]).collect();
    let top = corners.as_chunks::<9>().0.iter().filter(|t| t[2] == high && t[5] == high && t[8] == high);
    let over = top.flat_map(|t| [&t[..3], &t[6..], &t[3..6]].concat()).collect();
    [("a saddle beside a box", saddle), ("a sheet on a box", over)]
        .map(|(name, sheet): (_, Vec<f64>)| (name, Mesh::new([corners.clone(), sheet].concat()).unwrap()))
}

/// Every triangle of `n` points, wound by no rule: no solid, and as many facets at every edge as there are points, so that
/// the search for the facets to leave out goes on to its limit.
pub fn every_triangle(n: usize) -> Mesh {
    let at = |i: usize| [5, 7, 11].map(|k| ((i * i * k + 13 * i * k) % 997) as f64);
    let mut positions = Vec::new();
    for (i, j, k) in (0..n).flat_map(|i| (0..i).flat_map(move |j| (0..j).map(move |k| (i, j, k)))) {
        let (j, k) = if (i * 31 + j * 17 + k * 7) % 5 < 2 { (k, j) } else { (j, k) };
        positions.extend([at(i), at(j), at(k)].concat());
    }
    Mesh::new(positions).unwrap()
}
