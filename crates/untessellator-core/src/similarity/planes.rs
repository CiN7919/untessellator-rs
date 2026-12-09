//! The planes among a region's facets, found by the facets alone ([`planes`]): from each facet no plane has, the
//! largest first, a plane grown over every facet beside it (in the region) that lies on it, its normal within
//! Settings::plane_angle of the plane's and each corner within the reach of it. The plane is its facets' area-weighted
//! mean normal through their area-weighted centroid, so it follows its facets and never bends. A plane of fewer than
//! Settings::plane_min facets is none (a flat band of a curve's facets, or the two halves of a quad) unless it stands
//! apart ([`stands_apart`]) and is a whole polygon ([`is_polygon`]); a single facet is no plane: k facets a polygon of k + 2
//! corners, none inside, its corners' angles all alike (two facets a rectangle, three a pentagon, four a hexagon).

use super::super::geom::{V3, dot, norm, normalize, sub};
use super::super::mesh::{Mesh, exact_key};
use super::super::watch::{Error, Watch, vec_bytes};
use super::Settings;
use super::similarity::{bend, score};

/// A plane: its facets (the first its seed) and the plane they lie on.
#[derive(Clone, Debug, PartialEq)]
pub struct Plane {
    pub facets: Vec<usize>,
    /// Its unit normal and a point on it (the facets' area-weighted centroid).
    pub normal: V3,
    pub point: V3,
}

/// A plane as it grows: its facets' area-weighted sums of normals and centroids.
struct Sums {
    n: V3,
    c: V3,
    a: f64,
}

impl Sums {
    fn of(mesh: &Mesh, t: usize) -> Sums {
        let mut s = Sums { n: [0.0; 3], c: [0.0; 3], a: 0.0 };
        s.add(mesh, t);
        s
    }
    fn add(&mut self, mesh: &Mesh, t: usize) {
        let a = mesh.areas[t];
        for k in 0..3 {
            self.n[k] += mesh.normals[t][k] * a;
            self.c[k] += mesh.centroids[t][k] * a;
        }
        self.a += a;
    }
    fn normal(&self) -> V3 {
        normalize(self.n)
    }
    fn point(&self) -> V3 {
        if self.a > 0.0 { [self.c[0] / self.a, self.c[1] / self.a, self.c[2] / self.a] } else { self.c }
    }
    /// Facet `t`'s farthest corner from the plane, None when its normal turns from the plane's by `angle` degrees or
    /// more or a corner lies past `reach`.
    fn holds(&self, mesh: &Mesh, t: usize, angle: f64, reach: f64) -> Option<f64> {
        let (n, c) = (self.normal(), self.point());
        if dot(n, mesh.normals[t]) < angle.to_radians().cos() {
            return None;
        }
        let far = (0..3).map(|k| {
            let p = mesh.corner(t, k);
            ((p[0] - c[0]) * n[0] + (p[1] - c[1]) * n[1] + (p[2] - c[2]) * n[2]).abs()
        });
        let far = far.fold(0.0, f64::max);
        (far <= reach).then_some(far)
    }
}

/// The planes among `facets` (a region of `mesh`), the largest seed first; facets of none, degenerate or off the mesh
/// are left out. Empty once the watch says to stop.
///
/// # Errors
/// Error::Cancelled once `watch` says so; Error::Refused past its memory quota.
pub fn planes(mesh: &Mesh, facets: &[usize], settings: &Settings, watch: &Watch) -> Result<Vec<Plane>, Error> {
    let reach = settings.reach(mesh);
    // each facet's plane: NONE outside the region, FREE in it and on none yet, REJECTED on a plane too small
    const NONE: usize = usize::MAX;
    const FREE: usize = usize::MAX - 1;
    const REJECTED: usize = usize::MAX - 2;
    let mut plane = vec![NONE; mesh.count];
    let mut held = watch.charge("similarity: the planes");
    for (i, &t) in watch.watched(facets.iter().enumerate()) {
        held.at(i, || vec_bytes(&plane));
        if t < mesh.count && !mesh.degenerate[t] && mesh.areas[t] > 0.0 {
            plane[t] = FREE;
        }
    }
    let mut order: Vec<usize> = watch.watched(facets).copied().filter(|&t| plane.get(t) == Some(&FREE)).collect();
    order.sort_unstable_by(|&a, &b| mesh.areas[b].total_cmp(&mesh.areas[a]).then(a.cmp(&b)));
    order.dedup();
    watch.check()?;
    let mut out: Vec<Plane> = Vec::new();
    for &seed in watch.watched(&order) {
        if plane[seed] != FREE {
            continue;
        }
        let id = out.len();
        plane[seed] = id;
        let mut sums = Sums::of(mesh, seed);
        let mut grown = vec![seed];
        let mut i = 0;
        while i < grown.len() {
            if watch.ticks(1) {
                break;
            }
            let t = grown[i];
            i += 1;
            for e in &mesh.adjacency[t] {
                let u = e.neighbor;
                if plane.get(u) == Some(&FREE) && sums.holds(mesh, u, settings.plane_angle, reach).is_some() {
                    plane[u] = id;
                    sums.add(mesh, u);
                    grown.push(u);
                }
            }
        }
        held.at(id, || vec_bytes(&plane) + out.iter().map(|p| vec_bytes(&p.facets)).sum::<usize>());
        if watch.stopped() {
            return Ok(Vec::new());
        }
        let small = grown.len() < settings.plane_min;
        if small && (grown.len() < 2 || !stands_apart(mesh, &grown, &plane, id, settings) || !is_polygon(mesh, &grown, settings.polygon_angle)) {
            for &t in &grown {
                plane[t] = REJECTED;
            }
            continue;
        }
        out.push(Plane { facets: grown, normal: sums.normal(), point: sums.point() });
    }
    watch.check()?;
    Ok(out)
}

/// The most facets a polygon may have ([`is_polygon`]).
pub const POLYGON_MOST: usize = 30;

/// Whether `facets` (a few, of one plane) make a whole polygon: their outline one loop of as many corners as facets
/// and two (so no corner inside it), each corner's angle within `tolerance` degrees of 180 x (k / (k + 2)) for k
/// facets (90 for two: a rectangle; 108 for three: a pentagon). Corners match by their exact position.
pub fn is_polygon(mesh: &Mesh, facets: &[usize], tolerance: f64) -> bool {
    // a polygon of a few facets: past POLYGON_MOST none (and no outline walked longer than that)
    if facets.len() > POLYGON_MOST {
        return false;
    }
    let key = |t: usize, k: usize| exact_key(mesh.corner(t, k));
    // the outline: each facet's sides (corner to next) that no other of the facets has (the other way along)
    let mut sides: Vec<([u64; 3], [u64; 3], V3, V3)> = Vec::new();
    for &t in facets {
        if t >= mesh.count {
            return false;
        }
        for k in 0..3 {
            let (a, b) = (key(t, k), key(t, (k + 1) % 3));
            let inner = facets.iter().any(|&u| u != t && u < mesh.count && (0..3).any(|j| key(u, j) == b && key(u, (j + 1) % 3) == a));
            if !inner {
                sides.push((a, b, mesh.corner(t, k), mesh.corner(t, (k + 1) % 3)));
            }
        }
    }
    let n = facets.len() + 2;
    if sides.len() != n {
        return false;
    }
    // one loop through them all, each corner's angle between the side in and the side out
    let want = 180.0 * facets.len() as f64 / n as f64;
    let mut at = 0;
    for _ in 0..n {
        let (_, b, pa, pb) = sides[at];
        let Some(next) = sides.iter().position(|s| s.0 == b) else { return false };
        let pc = sides[next].3;
        let (u, w) = (sub(pa, pb), sub(pc, pb));
        let (lu, lw) = (norm(u), norm(w));
        if lu <= 0.0 || lw <= 0.0 {
            return false;
        }
        let angle = (dot(u, w) / (lu * lw)).clamp(-1.0, 1.0).acos().to_degrees();
        if (angle - want).abs() > tolerance {
            return false;
        }
        at = next;
    }
    at == 0
}

/// Whether plane `id` (its `facets`; `plane` each facet's plane) stands apart: every side of its outline a wall (a
/// bend of Settings::wall or more, or no neighbour), or no facet beside it alike (its score against the facet it
/// borders below Settings::apart).
pub fn stands_apart(mesh: &Mesh, facets: &[usize], plane: &[usize], id: usize, settings: &Settings) -> bool {
    let (mut walled, mut unlike) = (true, true);
    for &t in facets {
        for e in &mesh.adjacency[t] {
            let u = e.neighbor;
            if plane.get(u) == Some(&id) {
                continue;
            }
            if bend(mesh, t, u) < settings.wall {
                walled = false;
            }
            if score(mesh, t, u) >= settings.apart {
                unlike = false;
            }
            if !walled && !unlike {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    // a unit cube, two facets a face
    fn cube() -> Mesh {
        let v = |i: usize| -> [f64; 3] { [(i & 1) as f64, ((i >> 1) & 1) as f64, ((i >> 2) & 1) as f64] };
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        let mut p = Vec::new();
        for q in quads {
            for tri in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                for i in tri {
                    p.extend_from_slice(&v(i));
                }
            }
        }
        Mesh::new(p).unwrap()
    }

    #[test]
    fn a_cubes_faces_are_planes_standing_apart() {
        let m = cube();
        let all: Vec<usize> = (0..m.count).collect();
        let found = planes(&m, &all, &Settings::default(), &Watch::none()).unwrap();
        assert_eq!(found.len(), 6);
        assert!(found.iter().all(|p| p.facets.len() == 2));
    }

    #[test]
    fn small_planes_need_to_stand_apart() {
        let m = cube();
        let all: Vec<usize> = (0..m.count).collect();
        // walls of 90 degrees no more: the faces' neighbours are alike, so none stands apart
        let s = Settings { wall: 120.0, ..Settings::default() };
        assert!(planes(&m, &all, &s, &Watch::none()).unwrap().is_empty());
        // a plane needs no more than two facets
        let s = Settings { wall: 120.0, plane_min: 2, ..Settings::default() };
        assert_eq!(planes(&m, &all, &s, &Watch::none()).unwrap().len(), 6);
    }

    #[test]
    fn only_the_regions_facets() {
        let m = cube();
        // a face's two facets a plane; facet 2 alone none: its other half, outside the region, is a neighbour on the
        // mesh all the same, coplanar and alike, so it does not stand apart
        let found = planes(&m, &[0, 1, 2, 99], &Settings::default(), &Watch::none()).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].facets.len(), 2);
    }

    // a regular polygon of `corners` corners as a fan from its first corner, z = 0; stretched along x by `stretch`
    fn fan(corners: usize, stretch: f64) -> Mesh {
        let at = |i: usize| {
            let a = std::f64::consts::TAU * i as f64 / corners as f64;
            [stretch * a.cos(), a.sin(), 0.0]
        };
        let mut p = Vec::new();
        for i in 1..corners - 1 {
            for c in [at(0), at(i), at(i + 1)] {
                p.extend_from_slice(&c);
            }
        }
        Mesh::new(p).unwrap()
    }

    #[test]
    fn whole_polygons() {
        for corners in 4..=7 {
            let m = fan(corners, 1.0);
            let all: Vec<usize> = (0..m.count).collect();
            assert!(is_polygon(&m, &all, 5.0), "{corners} corners");
            assert!(!is_polygon(&m, &all[1..], 5.0), "{corners} corners, a facet short");
        }
        // a rectangle of two facets is one, however long; a rhombus is none
        let m = fan(4, 1.0);
        let r = Mesh::new(vec![0.0, 0.0, 0.0, 5.0, 0.0, 0.0, 5.0, 1.0, 0.0, 0.0, 0.0, 0.0, 5.0, 1.0, 0.0, 0.0, 1.0, 0.0]).unwrap();
        assert!(is_polygon(&r, &[0, 1], 5.0));
        let rhombus = fan(4, 2.0);
        assert!(is_polygon(&m, &[0, 1], 5.0) && !is_polygon(&rhombus, &[0, 1], 5.0));
        // a pentagon stretched by a fifth: its corners off by more than five degrees
        assert!(!is_polygon(&fan(5, 1.2), &[0, 1, 2], 5.0));
    }

    #[test]
    fn two_flat_facets_of_a_fillet_are_no_plane() {
        use super::super::examples::{PATCH_1354, PATCH_1354_PAIR};
        let m = Mesh::new(PATCH_1354.to_vec()).unwrap();
        assert!(!is_polygon(&m, &PATCH_1354_PAIR, 5.0));
        // the two alone, a region (the facets beside them on the mesh all the same); the reach on the whole part
        let s = Settings { reach: Some(0.0174927), ..Settings::default() };
        assert!(planes(&m, &PATCH_1354_PAIR, &s, &Watch::none()).unwrap().is_empty());
        // without the polygon rule they are one: they stand apart, unlike every facet beside them
        let s = Settings { polygon_angle: 180.0, ..s };
        let found = planes(&m, &PATCH_1354_PAIR, &s, &Watch::none()).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].facets.len(), 2);
    }

    #[test]
    fn a_single_facet_is_no_plane() {
        // one facet, walled all round (no neighbour): standing apart, but alone
        let m = Mesh::new(vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]).unwrap();
        assert!(planes(&m, &[0], &Settings::default(), &Watch::none()).unwrap().is_empty());
    }
}
