//! Which faces of a solid built from its surfaces touch, and where (RFC 0006, 5.2): read from the faces' points alone,
//! never from how the mesh joins its facets across faces. Each face's points are its border as its own facets give it
//! (the sides no other facet of the face shares), sampled at most half a reach apart, so a long facet side is points
//! all along it and a hole or a stacked facet inside a face adds points inside it, which touch nothing.
//!
//! A point touches the other faces nearest it: those whose points lie within the reach, and within a step of the
//! nearest of them. Where three faces meet every point there touches the other two; along a narrow face lying between
//! two others the points of each touch the narrow face, not the face beyond it. A pair of faces that touch is a pair of
//! neighbours where their two surfaces meet near the points: the points both surfaces reach within the reach are its
//! contacts, moved onto both.

use super::super::geom::{V3, add, finite3, norm, scale, sub};
use super::super::hashing::HashMap;
use super::super::watch::{Charge, Watch, map_bytes, vec_bytes};
use super::{On, snap};

/// Points, each of a face, kept in cells of a given size for the points near a place.
pub(super) struct Cloud {
    pub(super) points: Vec<V3>,
    pub(super) face: Vec<u32>,
    /// The cells' size.
    pub(super) cell: f64,
    /// The points' indices, cell after cell.
    order: Vec<u32>,
    /// Each cell's run in `order`.
    cells: HashMap<[i64; 3], (u32, u32)>,
}

/// The cell a point lies in.
pub(super) fn cell_of(p: V3, cell: f64) -> [i64; 3] {
    p.map(|x| (x / cell).floor() as i64)
}

impl Cloud {
    /// The points put in cells of `cell` (points not finite are kept, in no cell). None when stopped.
    pub(super) fn new(points: Vec<V3>, face: Vec<u32>, cell: f64, watch: &Watch, held: &mut Charge) -> Option<Cloud> {
        let n = points.len().min(face.len());
        let mut keyed: Vec<([i64; 3], u32)> = Vec::with_capacity(n);
        for i in watch.indices(n) {
            if finite3(points[i]) {
                keyed.push((cell_of(points[i], cell), i as u32));
            }
        }
        if held.set(vec_bytes(&points) + vec_bytes(&face) + vec_bytes(&keyed)) || watch.stopped() {
            return None;
        }
        keyed.sort_unstable();
        let mut cells: HashMap<[i64; 3], (u32, u32)> = HashMap::default();
        let mut start = 0usize;
        for i in watch.indices(keyed.len()) {
            if i + 1 == keyed.len() || keyed[i + 1].0 != keyed[i].0 {
                cells.insert(keyed[i].0, (start as u32, (i + 1) as u32));
                start = i + 1;
            }
        }
        let order: Vec<u32> = watch.watched(&keyed).map(|k| k.1).collect();
        if held.set(vec_bytes(&points) + vec_bytes(&face) + vec_bytes(&order) + map_bytes(&cells)) || watch.stopped() {
            return None;
        }
        Some(Cloud { points, face, cell, order, cells })
    }

    /// The bytes it holds.
    pub(super) fn bytes(&self) -> usize {
        vec_bytes(&self.points) + vec_bytes(&self.face) + vec_bytes(&self.order) + map_bytes(&self.cells)
    }

    /// Each point in the cells within `rings` cells of the one `p` lies in (its index); stopped by `watch`, some.
    pub(super) fn around(&self, p: V3, rings: i64, watch: &Watch, mut each: impl FnMut(u32)) {
        if !finite3(p) {
            return;
        }
        let c = cell_of(p, self.cell);
        for dx in -rings..=rings {
            for dy in -rings..=rings {
                for dz in -rings..=rings {
                    if let Some(&(a, b)) = self.cells.get(&[c[0] + dx, c[1] + dy, c[2] + dz]) {
                        if watch.ticks((b - a) as usize) {
                            return;
                        }
                        for &i in self.order.get(a as usize..b as usize).unwrap_or(&[]) {
                            each(i);
                        }
                    }
                }
            }
        }
    }
}

/// Which faces touch and where: each pair's points (indices into the cloud), and each point touching two other faces
/// or more with its faces.
pub(super) struct Contacts {
    /// Each pair of faces that touch, the lower first, with its points (both faces').
    pub(super) pairs: Vec<([u32; 2], Vec<u32>)>,
    /// Each point touching two other faces or more: its index, and the faces (its own among them), ascending.
    pub(super) triples: Vec<(u32, Vec<u32>)>,
}

impl Contacts {
    pub(super) fn bytes(&self) -> usize {
        vec_bytes(&self.pairs)
            + self.pairs.iter().map(|p| vec_bytes(&p.1)).sum::<usize>()
            + vec_bytes(&self.triples)
            + self.triples.iter().map(|t| vec_bytes(&t.1)).sum::<usize>()
    }
}

/// The contacts of the cloud's faces: each point touches the faces of other points within the cloud's cell (the
/// reach), the nearest of them and any within `step` farther. None when stopped.
pub(super) fn contacts(cloud: &Cloud, step: f64, watch: &Watch, held: &mut Charge) -> Option<Contacts> {
    let reach = cloud.cell;
    let base = cloud.bytes();
    // (pair, point) for every point and each face it touches
    let mut touch: Vec<(u64, u32)> = Vec::new();
    let mut triples: Vec<(u32, Vec<u32>)> = Vec::new();
    let mut near: Vec<(u32, f64)> = Vec::new();
    let mut triple_bytes = 0usize;
    for i in watch.indices(cloud.points.len()) {
        let (p, a) = (cloud.points[i], cloud.face[i]);
        near.clear();
        cloud.around(p, 1, watch, |j| {
            let o = cloud.face[j as usize];
            if o == a {
                return;
            }
            let d = norm(sub(cloud.points[j as usize], p));
            if !(d <= reach) {
                return;
            }
            match near.iter_mut().find(|x| x.0 == o) {
                Some(x) => x.1 = x.1.min(d),
                None => near.push((o, d)),
            }
        });
        let least = near.iter().map(|x| x.1).fold(f64::INFINITY, f64::min);
        near.retain(|x| x.1 <= least + step);
        for &(o, _) in &near {
            let (lo, hi) = if a < o { (a, o) } else { (o, a) };
            touch.push(((u64::from(lo) << 32) | u64::from(hi), i as u32));
        }
        if near.len() >= 2 {
            let mut fs: Vec<u32> = near.iter().map(|x| x.0).collect();
            fs.push(a);
            fs.sort_unstable();
            triple_bytes += vec_bytes(&fs);
            triples.push((i as u32, fs));
        }
        if held.at(i, || base + vec_bytes(&touch) + vec_bytes(&triples) + triple_bytes) {
            return None;
        }
    }
    if held.set(base + vec_bytes(&touch) + vec_bytes(&triples) + triple_bytes) || watch.stopped() {
        return None;
    }
    touch.sort_unstable();
    let mut pairs: Vec<([u32; 2], Vec<u32>)> = Vec::new();
    for (k, &(key, i)) in watch.watched(touch.iter().enumerate()) {
        if k == 0 || touch[k - 1].0 != key {
            pairs.push(([(key >> 32) as u32, key as u32], Vec::new()));
        }
        if let Some(last) = pairs.last_mut() {
            last.1.push(i);
        }
    }
    let out = Contacts { pairs, triples };
    if held.set(base + vec_bytes(&touch) + out.bytes()) || watch.stopped() {
        return None;
    }
    Some(out)
}

/// A pair of neighbours: the faces (the lower first) and their contacts moved onto both surfaces.
pub(super) struct Met {
    pub(super) faces: [usize; 2],
    pub(super) points: Vec<V3>,
}

/// The pairs whose surfaces meet near their contacts: each contact both surfaces reach within the reach (`snap`, to
/// the wider of the two faces' tolerances), moved onto both; a pair `skip` says (one surface) left out. None when
/// stopped.
pub(super) fn met(
    cloud: &Cloud,
    contacts: &Contacts,
    (surfaces, tols): (&[On], &[f64]),
    skip: &dyn Fn(usize, usize) -> bool,
    watch: &Watch,
    held: &mut Charge,
) -> Option<Vec<Met>> {
    let mut out: Vec<Met> = Vec::new();
    let mut bytes = 0usize;
    for (k, ([a, b], pts)) in watch.watched(contacts.pairs.iter().enumerate()) {
        let (a, b) = (*a as usize, *b as usize);
        let (Some(&sa), Some(&sb), Some(&ta), Some(&tb)) = (surfaces.get(a), surfaces.get(b), tols.get(a), tols.get(b)) else { continue };
        if skip(a, b) {
            continue;
        }
        let tol = ta.max(tb);
        let on = [sa, sb];
        let moved: Vec<V3> = watch.watched(pts).filter_map(|&i| snap(cloud.points[i as usize], &on, tol, cloud.cell)).collect();
        if moved.is_empty() {
            continue;
        }
        bytes += vec_bytes(&moved);
        out.push(Met { faces: [a, b], points: moved });
        if held.at(k, || vec_bytes(&out) + bytes) {
            return None;
        }
    }
    if held.set(vec_bytes(&out) + bytes) || watch.stopped() {
        return None;
    }
    Some(out)
}

/// The mean of some points (the origin for none).
pub(super) fn mean(p: &[V3], watch: &Watch) -> V3 {
    if p.is_empty() {
        return [0.0; 3];
    }
    scale(watch.watched(p).fold([0.0; 3], |s, &q| add(s, q)), 1.0 / p.len() as f64)
}
