//! Open sheets: the facets of a mesh that are no closed body's. A mesh may hold surfaces beside its solids, some apart
//! from them, some lying on them edge to edge. They are parted from the solids ([`sheets`]), and each is laid out as
//! the shells of the solids are, closed by a back of its own that is no face ([`Sheets::laid`]), its border turned to
//! edges where it goes from one curve to the next ([`bends`]).

use super::super::geom::*;
use super::super::hashing::{HashMap, HashSet};
use super::super::union_find::{find, join};
use super::super::watch::{Error, Watch, map_bytes, vec_bytes};
use super::merge::Facets;
use super::nearest::{self, Nearest};
use super::{NONE, Sheet, Shell, edge_map, round, straight, weld_key};

/// The open sheets beside a mesh's closed bodies: their facets, each the way the mesh gives it, and how they join.
pub(super) struct Sheets {
    pub(super) tv: Vec<[u32; 3]>,
    /// Each facet's mesh facet.
    pub(super) src: Vec<usize>,
    /// Each half-edge's twin; NONE along the border.
    pub(super) twin: Vec<usize>,
    /// Each facet's sheet.
    pub(super) of: Vec<usize>,
    pub(super) count: usize,
}

impl Sheets {
    /// The sheets the facets `tv` make: joined where just two meet, one running the edge each way; any other edge is
    /// border to all its facets. They are numbered by their first facet. Stopped by `watch`, they are partial.
    pub(super) fn of(tv: Vec<[u32; 3]>, src: Vec<usize>, watch: &Watch) -> Sheets {
        let mut held = watch.charge("the sheets' edges");
        let mut twin = vec![NONE; tv.len() * 3];
        let mut up: Vec<u32> = watch.indices(tv.len()).map(|t| t as u32).collect();
        for hs in watch.watched(edge_map(&tv, &mut held, watch).values()) {
            if let [h, g] = hs[..]
                && ahead(&tv, h) != ahead(&tv, g)
            {
                (twin[h], twin[g]) = (g, h);
                join(&mut up, (h / 3) as u32, (g / 3) as u32);
            }
        }
        let (of, count) = numbered(&mut up, watch);
        Sheets { tv, src, twin, of, count }
    }

    /// The bytes its arrays take.
    pub(super) fn bytes(&self) -> usize {
        vec_bytes(&self.tv) + vec_bytes(&self.src) + vec_bytes(&self.twin) + vec_bytes(&self.of)
    }

    /// Each sheet's facets and border, counted and measured.
    pub(super) fn measured(&self, verts: &[V3], watch: &Watch) -> Vec<Sheet> {
        let mut of = vec![Sheet { facets: 0, area: 0.0, sides: 0, border: 0.0 }; self.count];
        for (t, v) in watch.watched(self.tv.iter().enumerate()) {
            let Some(sheet) = of.get_mut(self.of[t]) else { continue };
            let p = v.map(|i| verts[i as usize]);
            sheet.facets += 1;
            sheet.area += 0.5 * norm(cross(sub(p[1], p[0]), sub(p[2], p[0])));
            for k in (0..3).filter(|k| self.twin[t * 3 + k] == NONE) {
                sheet.sides += 1;
                sheet.border += norm(sub(p[(k + 1) % 3], p[k]));
            }
        }
        of
    }

    /// Whether one of them is no surface but a body with cracks, which is no solid: each piece of its border runs out
    /// and back beside itself, the area between its two ways less than [`THIN`] of the square of its length and of the
    /// sheet's. Where it runs round more than that seen from some side, there is no more to ask. One that runs round
    /// nothing from any may still be a surface's that goes all the way round (the two ends of a slit sleeve, the sides of a
    /// strip wound once round): how far apart its two ways are tells ([`between`]).
    ///
    /// # Errors
    /// What `watch` stops it for.
    pub(super) fn cracked(&self, verts: &[V3], watch: &Watch) -> Result<bool, Error> {
        let mut held = watch.charge("the sheets' borders");
        let side = |h: usize| [self.tv[h / 3][h % 3], self.tv[h / 3][(h % 3 + 1) % 3]];
        let border = || watch.indices(self.twin.len()).filter(|&h| self.twin[h] == NONE);
        // the pieces: its vertices joined along it
        let mut up: Vec<u32> = watch.indices(verts.len()).map(|v| v as u32).collect();
        for [a, b] in border().map(side) {
            join(&mut up, a, b);
        }
        // each piece of each sheet: its length, and the area it runs round, seen from its first point
        let mut pieces: HashMap<(usize, u32), (V3, f64, V3)> = HashMap::default();
        for h in border() {
            let [a, b] = side(h);
            let (p, q) = (verts[a as usize], verts[b as usize]);
            let (o, length, round) = pieces.entry((self.of[h / 3], find(&mut up, a))).or_insert((p, 0.0, [0.0; 3]));
            *length += norm(sub(q, p));
            *round = add(*round, scale(cross(sub(p, *o), sub(q, *o)), 0.5));
        }
        held.set(vec_bytes(&up) + map_bytes(&pieces));
        let mut area = vec![0.0; self.count];
        for (v, &k) in watch.watched(self.tv.iter().zip(&self.of)) {
            let [a, b, c] = v.map(|i| verts[i as usize]);
            area[k] += 0.5 * norm(cross(sub(b, a), sub(c, a)));
        }
        let most = |k: usize, length: f64| THIN * (length * length).min(area[k]);
        let mut wide = vec![false; self.count];
        for ((k, _), (_, length, round)) in watch.watched(&pieces) {
            wide[*k] |= norm(*round) > most(*k, *length);
        }
        watch.check()?;
        if wide.iter().all(|wide| *wide) {
            return Ok(false);
        }
        // the sides of each piece of the others, piece by piece
        let mut sides: Vec<((usize, u32), [V3; 2])> = Vec::new();
        for h in border().filter(|h| !wide[self.of[h / 3]]) {
            let ends = side(h);
            sides.push(((self.of[h / 3], find(&mut up, ends[0])), ends.map(|v| verts[v as usize])));
        }
        held.set(vec_bytes(&up) + map_bytes(&pieces) + vec_bytes(&sides));
        watch.check()?;
        sides.sort_by_key(|(piece, _)| *piece);
        for piece in watch.watched(sides.chunk_by(|a, b| a.0 == b.0)) {
            let Some(&(of, _)) = piece.first() else { continue };
            let Some(&(_, length, _)) = pieces.get(&of) else { continue };
            if !wide[of.0] {
                wide[of.0] = between(piece.len(), |i| piece[i].1, most(of.0, length), watch)?;
            }
        }
        Ok(wide.iter().any(|wide| !wide))
    }

    /// Whether one of them is open where facets left out as repeats ([`super::super::mesh::once`]) end: its border runs
    /// along a side that those run more one way than the other. `twice` are the facets they repeated, ascending, each as
    /// often as it was left out; `given` and `src` the mesh's facets. The hole is then none of the file's: two bodies had
    /// those facets in common, or a body and the sheet, and one of them lost them. A whole body left out ends nowhere.
    pub(super) fn torn(&self, given: &[[u32; 3]], src: &[usize], twice: &[usize], watch: &Watch) -> bool {
        if twice.is_empty() {
            return false;
        }
        let mut held = watch.charge("the repeated facets' sides");
        let side = |v: &[u32; 3], k: usize| (v[k].min(v[(k + 1) % 3]), v[k].max(v[(k + 1) % 3]));
        // of each side: how many more of the facets left out run it ahead than back
        let mut rim: HashMap<(u32, u32), i64> = HashMap::default();
        for (v, t) in watch.watched(given.iter().zip(src)) {
            let from = twice.partition_point(|a| a < t);
            let often = twice.partition_point(|a| a <= t) - from;
            for k in (0..3).filter(|_| often > 0) {
                *rim.entry(side(v, k)).or_default() += if v[k] < v[(k + 1) % 3] { often as i64 } else { -(often as i64) };
            }
        }
        held.set(map_bytes(&rim));
        let border = watch.indices(self.twin.len()).filter(|&h| self.twin[h] == NONE);
        border.map(|h| side(&self.tv[h / 3], h % 3)).any(|e| rim.get(&e).is_some_and(|more| *more != 0))
    }

    /// Whether these, the facets of one sheet of a mesh welded by cells of `grid` and now welded finer, are that sheet no
    /// more: several, or open where the facets were joined there. (A closed body that comes apart so is refused for its
    /// open edges; of a sheet nothing else would tell.)
    pub(super) fn apart(&self, verts: &[V3], grid: f64, watch: &Watch) -> bool {
        if self.count != 1 {
            return true;
        }
        let mut held = watch.charge("the sheet as it was told");
        let mut ids: HashMap<[i64; 3], u32> = HashMap::default();
        let mut cells = Vec::new();
        for (i, p) in watch.watched(verts.iter().enumerate()) {
            held.at(i, || map_bytes(&ids) + vec_bytes(&cells));
            let next = ids.len() as u32;
            cells.push(*ids.entry(weld_key(*p, grid)).or_insert(next));
        }
        // a facet with two corners in one cell was none of the sheet's
        let there = watch.watched(self.tv.iter().enumerate()).map(|(t, v)| (v.map(|i| cells.get(i as usize).copied().unwrap_or(u32::MAX)), t));
        let (tv, src) = there.filter(|([a, b, c], _)| a != b && b != c && c != a).unzip();
        let told = Sheets::of(tv, src, watch);
        held.set(map_bytes(&ids) + vec_bytes(&cells) + told.bytes());
        watch.indices(told.twin.len()).any(|h| told.twin[h] != NONE && self.twin[told.src[h / 3] * 3 + h % 3] == NONE)
    }

    /// Its facets to be laid out as closed shells are, and its shells: each sheet with its back, the same facets turned
    /// over, sewn to it along the border. The back's facets have no mesh facet (`src` NONE): they make no face.
    pub(super) fn laid(self, verts: &[V3], watch: &Watch) -> (Facets, Vec<Shell>) {
        let measured = self.measured(verts, watch);
        let Sheets { mut tv, mut src, mut twin, of: mut shell, .. } = self;
        let n = tv.len();
        // half-edge h of a facet, the other way round on its back
        let back = |h: usize| 3 * n + h / 3 * 3 + (2 - h % 3);
        let mut other = vec![NONE; 3 * n];
        for h in watch.indices(3 * n) {
            let there = twin[h];
            if there == NONE {
                twin[h] = back(h);
            }
            other[back(h) - 3 * n] = if there == NONE { h } else { back(there) };
        }
        twin.extend(other);
        for t in watch.indices(n) {
            let [a, b, c] = tv[t];
            tv.push([a, c, b]);
            src.push(NONE);
            shell.push(shell[t]);
        }
        let shells = watch.watched(measured.into_iter().enumerate()).map(|(k, s)| Shell { body: k, void: false, open: Some(s) }).collect();
        (Facets { tv, src, body: shell.clone(), shell, twin }, shells)
    }
}

/// Whether half-edge `h` runs its edge from the lower vertex to the higher.
fn ahead(tv: &[[u32; 3]], h: usize) -> bool {
    tv[h / 3][h % 3] < tv[h / 3][(h % 3 + 1) % 3]
}

/// The sets of the union-find `up`, numbered by their first member: each one's number, and how many.
fn numbered(up: &mut [u32], watch: &Watch) -> (Vec<usize>, usize) {
    let mut of = vec![NONE; up.len()];
    let mut count = 0;
    for t in watch.indices(up.len()) {
        // the lowest stands for its set, so it comes first
        let root = find(up, t as u32) as usize;
        if root == t {
            of[t] = count;
            count += 1;
        } else {
            of[t] = of[root];
        }
    }
    (of, count)
}

/// The facets of `tv` that are open sheets beside closed bodies: the least area to be left out so that every edge has
/// as many facets running it one way as the other, as round closed bodies it has. An edge of one facet is a sheet's for
/// certain; where a sheet's border lies on a body there are two facets one way and one the other, and which of the two
/// is the sheet's is told by what would have to go with it. Nothing is left out that bodies need, so a mesh that is no
/// more than one body with a hole in it goes as a whole. None where the mesh has no such edge, where just two facets meet
/// at an edge and run it the same way (that is no border but a facet wound wrong, and leaving out both sides of it would
/// take a body for sheets), where nothing balances before all is gone, where the least is not found within
/// [`PARTING_LOOKS`], or where `watch` stopped it.
pub(super) fn sheets(verts: &[V3], tv: &[[u32; 3]], watch: &Watch) -> Option<Vec<bool>> {
    let mut held = watch.charge("the sheets' edges");
    let by_edge = edge_map(tv, &mut held, watch);
    // the facets joined across edges of two, which run it either way, go together: a patch
    let mut up: Vec<u32> = watch.indices(tv.len()).map(|t| t as u32).collect();
    let plain = |hs: &[usize]| hs.len() == 2;
    for hs in watch.watched(by_edge.values()).filter(|hs| plain(hs)) {
        if ahead(tv, hs[0]) == ahead(tv, hs[1]) {
            return None;
        }
        join(&mut up, (hs[0] / 3) as u32, (hs[1] / 3) as u32);
    }
    let (of, count) = numbered(&mut up, watch);
    let mut area = vec![0.0; count];
    for (t, &p) in watch.watched(of.iter().enumerate()) {
        let [a, b, c] = tv[t].map(|i| verts[i as usize]);
        area[p] += 0.5 * norm(cross(sub(b, a), sub(c, a)));
    }
    // the other edges: how many more of each patch's facets run it ahead than back
    let mut edges: Vec<Vec<(u32, i32)>> = Vec::new();
    for hs in watch.watched(by_edge.values()).filter(|hs| !plain(hs)) {
        let mut sides: Vec<(u32, i32)> = hs.iter().map(|&h| (of[h / 3] as u32, if ahead(tv, h) { 1 } else { -1 })).collect();
        sides.sort_unstable();
        let mut edge: Vec<(u32, i32)> = sides.chunk_by(|p, q| p.0 == q.0).map(|s| (s[0].0, s.iter().map(|x| x.1).sum())).collect();
        edge.retain(|s| s.1 != 0);
        // an edge either way round asks the same
        if edge.first().is_some_and(|s| s.1 < 0) {
            edge.iter_mut().for_each(|s| s.1 = -s.1);
        }
        if !edge.is_empty() {
            edges.push(edge);
        }
    }
    edges.sort_unstable();
    edges.dedup();
    let sides: usize = edges.iter().map(Vec::len).sum();
    let listed = 3 * sides * size_of::<(u32, i32)>() + 2 * edges.len() * size_of::<usize>() + 2 * count * size_of::<[usize; 4]>();
    held.set(map_bytes(&by_edge) + by_edge.len() * 2 * size_of::<usize>() + tv.len() * 3 * size_of::<usize>() + listed);
    if watch.stopped() || edges.iter().all(|e| e.iter().map(|s| s.1).sum::<i32>() == 0) {
        return None;
    }
    // patches that no such edge joins are parted each on its own
    let mut up: Vec<u32> = watch.indices(count).map(|p| p as u32).collect();
    for edge in watch.watched(&edges) {
        for side in edge.iter().skip(1) {
            join(&mut up, edge[0].0, side.0);
        }
    }
    let (near, groups) = numbered(&mut up, watch);
    let mut own: Vec<Vec<u32>> = vec![Vec::new(); groups];
    for (e, edge) in watch.watched(edges.iter().enumerate()) {
        own[near[edge[0].0 as usize]].push(e as u32);
    }
    let mut out = vec![false; count];
    let mut parting = Parting::new(&area, &edges, watch);
    for own in watch.watched(own.iter().filter(|own| !own.is_empty())) {
        for p in parting.least(own)? {
            out[p as usize] = true;
        }
    }
    // some of it must be left
    if out.iter().all(|out| *out) {
        return None;
    }
    let sheet = watch.map(&of, |&p| out[p]);
    (!watch.stopped()).then_some(sheet)
}

/// The work the search for the least area takes at most, in facets' sides at uneven edges looked at and at patches moved: a
/// mesh that takes more is refused, as it is no solid. (The collection's take 18 million at most.)
const PARTING_LOOKS: usize = 50_000_000;

/// The search for the patches to leave out ([`sheets`]): patch by patch off the heavier side of an edge that does not
/// balance, the smallest first, and back from wherever it has cost as much as the best found.
struct Parting<'a> {
    area: &'a [f64],
    edges: &'a [Vec<(u32, i32)>],
    /// Each patch's edges, and how many more of its facets run them ahead.
    at: Vec<Vec<(u32, i32)>>,
    /// Each patch's like: the next smaller one with the very same edges, run alike (NONE: none). Of two such, a facet
    /// given twice, either may go, so the smaller goes first.
    like: Vec<usize>,
    /// Of each edge, how many more of the facets still in run it ahead than back.
    more: Vec<i32>,
    /// The edges where that is not 0, and each edge's place among them (NONE: it is 0).
    uneven: Vec<u32>,
    place: Vec<usize>,
    /// Each patch: still open to either, out, or in for good (till the search goes back past that).
    fate: Vec<Fate>,
    /// The patches decided, in the order they were.
    trail: Vec<u32>,
    /// The sides looked at so far ([`PARTING_LOOKS`]).
    looks: usize,
    watch: &'a Watch<'a>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fate {
    Free,
    Out,
    In,
}

/// What settling the edges left comes to.
enum Settled {
    /// Every edge balances.
    Even,
    /// It cannot be, or not for less than the best.
    Not,
    /// One of these patches must go.
    One(Vec<u32>),
}

impl<'a> Parting<'a> {
    fn new(area: &'a [f64], edges: &'a [Vec<(u32, i32)>], watch: &'a Watch<'a>) -> Parting<'a> {
        let mut at = vec![Vec::new(); area.len()];
        let mut more = Vec::with_capacity(edges.len());
        for (e, sides) in watch.watched(edges.iter().enumerate()) {
            for &(p, n) in sides {
                at[p as usize].push((e as u32, n));
            }
            more.push(sides.iter().map(|s| s.1).sum());
        }
        let mut alike: Vec<usize> = watch.indices(area.len()).filter(|&p| !at[p].is_empty()).collect();
        alike.sort_by(|&p, &q| at[p].cmp(&at[q]).then(area[p].total_cmp(&area[q])).then(p.cmp(&q)));
        let mut like = vec![NONE; area.len()];
        for pair in watch.watched(alike.windows(2)).filter(|pair| at[pair[0]] == at[pair[1]]) {
            like[pair[1]] = pair[0];
        }
        let (place, fate) = (vec![NONE; edges.len()], vec![Fate::Free; area.len()]);
        Parting { area, edges, at, like, more, uneven: Vec::new(), place, fate, trail: Vec::new(), looks: 0, watch }
    }

    /// Edge `e` put among the uneven ones, or taken from them.
    fn told(&mut self, e: usize) {
        let at = self.place[e];
        if self.more[e] != 0 && at == NONE {
            self.place[e] = self.uneven.len();
            self.uneven.push(e as u32);
        } else if self.more[e] == 0 && at != NONE {
            self.uneven.swap_remove(at);
            self.place[e] = NONE;
            if let Some(&moved) = self.uneven.get(at) {
                self.place[moved as usize] = at;
            }
        }
    }

    /// Patch `p` out (`back`: in again).
    fn move_out(&mut self, p: u32, back: bool) {
        self.looks += self.at[p as usize].len();
        for i in 0..self.at[p as usize].len() {
            if self.watch.ticks(1) {
                return;
            }
            let (e, n) = self.at[p as usize][i];
            self.more[e as usize] += if back { n } else { -n };
            self.told(e as usize);
        }
    }

    fn decide(&mut self, p: u32, fate: Fate) {
        self.fate[p as usize] = fate;
        self.trail.push(p);
        if fate == Fate::Out {
            self.move_out(p, false);
        }
    }

    /// Back to where `len` patches were decided.
    fn undo(&mut self, len: usize) {
        while self.trail.len() > len
            && let Some(p) = self.trail.pop()
        {
            if std::mem::replace(&mut self.fate[p as usize], Fate::Free) == Fate::Out {
                self.move_out(p, true);
            }
        }
    }

    /// The patches that may go to make edge `e` balance: the free ones on its heavier side.
    fn ways(&self, e: u32) -> impl Iterator<Item = u32> + '_ {
        let heavy = self.more[e as usize].signum();
        let may = move |p: usize| self.fate[p] == Fate::Free && self.fate.get(self.like[p]).is_none_or(|like| *like == Fate::Out);
        self.edges[e as usize].iter().filter(move |(p, n)| n.signum() == heavy && may(*p as usize)).map(|s| s.0)
    }

    /// The edges left settled one after another while one way is left at some of them, `cost` the area that goes.
    fn settle(&mut self, cost: &mut f64, most: f64) -> Settled {
        loop {
            if *cost >= most || self.looks > PARTING_LOOKS || self.watch.ticks(1) {
                return Settled::Not;
            }
            // the edge with the fewest ways on, the last made uneven of those
            let mut fewest: Option<(usize, u32)> = None;
            for &e in self.watch.watched(self.uneven.iter().rev()) {
                // (an edge may have as many sides as the mesh has facets)
                let sides = self.edges[e as usize].len();
                self.looks += sides;
                if self.watch.ticks(sides) {
                    return Settled::Not;
                }
                let ways = self.ways(e).count();
                if fewest.is_none_or(|f| ways < f.0) {
                    fewest = Some((ways, e));
                }
                if ways < 2 {
                    break;
                }
            }
            let Some((_, e)) = fewest else { return Settled::Even };
            let ways: Vec<u32> = self.ways(e).collect();
            match ways[..] {
                [] => return Settled::Not,
                [p] => {
                    *cost += self.area[p as usize];
                    self.decide(p, Fate::Out);
                }
                _ => return Settled::One(ways),
            }
        }
    }

    /// The patches to go, the least area in all, to make the edges `own` balance, which share no patch with the others;
    /// None where that is not found in time. None is decided before or after.
    fn least(&mut self, own: &[u32]) -> Option<Vec<u32>> {
        struct Choice {
            decided: usize,
            cost: f64,
            ways: Vec<u32>,
            next: usize,
        }
        let mut choices: Vec<Choice> = Vec::new();
        let (mut best, mut most) = (None, f64::INFINITY);
        let mut cost = 0.0;
        for &e in self.watch.watched(own) {
            self.told(e as usize);
        }
        loop {
            match self.settle(&mut cost, most) {
                Settled::Even => {
                    most = cost;
                    best = Some(self.trail.iter().copied().filter(|p| self.fate[*p as usize] == Fate::Out).collect());
                }
                Settled::One(mut ways) => {
                    ways.sort_by(|&p, &q| self.area[p as usize].total_cmp(&self.area[q as usize]).then(p.cmp(&q)));
                    choices.push(Choice { decided: self.trail.len(), cost, ways, next: 0 });
                }
                Settled::Not => {}
            }
            if self.looks > PARTING_LOOKS || self.watch.stopped() {
                return None;
            }
            // on with the last choice that has a way left, the one tried before it in for good with those before
            let way = loop {
                let Some(c) = choices.last_mut() else { break None };
                self.undo(c.decided);
                if let Some(&p) = c.ways.get(c.next) {
                    if let Some(&tried) = c.next.checked_sub(1).and_then(|k| c.ways.get(k)) {
                        self.decide(tried, Fate::In);
                        c.decided += 1;
                    }
                    cost = c.cost + self.area[p as usize];
                    c.next += 1;
                    break Some(p);
                }
                choices.pop();
            };
            let Some(p) = way else { break };
            self.decide(p, Fate::Out);
        }
        self.undo(0);
        for e in std::mem::take(&mut self.uneven) {
            self.place[e as usize] = NONE;
        }
        best
    }
}

/// The share of the square of its length, and of its sheet's area, below which what lies between a border's two ways is a
/// crack.
const THIN: f64 = 1e-3;

/// Whether more than `most` area lies between the two ways the closed border of the `count` sides `side` runs: of each side,
/// its length times how far its middle is from the nearest side that runs the other way, half of that as each of the two
/// has it. The other way is back along the axis the side runs along the most; as the border is closed, there is one.
fn between(count: usize, side: impl Fn(usize) -> [V3; 2], most: f64, watch: &Watch) -> Result<bool, Error> {
    let along = |[a, b]: [V3; 2]| sub(b, a);
    // the way a side runs along an axis: up, down, or neither
    let way = |d: V3, k: usize| if d[k] == 0.0 { None } else { Some(2 * k + usize::from(d[k] < 0.0)) };
    let boxes = Nearest::of(count, |i| nearest::round(&side(i)), "a border's boxes", watch)?;
    // how many of the sides up to each place in the tree's order run each way along each axis
    let mut held = watch.charge("a border's ways");
    if held.set((count + 1) * size_of::<[u32; 6]>()) {
        watch.check()?;
    }
    let mut to = Vec::with_capacity(count + 1);
    let mut so_far = [0u32; 6];
    to.push(so_far);
    for i in watch.watched(boxes.order()) {
        (0..3).filter_map(|k| way(along(side(i)), k)).for_each(|w| so_far[w] += 1);
        to.push(so_far);
    }
    watch.check()?;
    let mut area = 0.0;
    for i in watch.indices(count) {
        let (ends, d) = (side(i), along(side(i)));
        let axis = (0..3).max_by(|&a, &b| d[a].abs().total_cmp(&d[b].abs())).unwrap_or(0);
        let back = way(d.map(|x| -x), axis);
        let middle = scale(add(ends[0], ends[1]), 0.5);
        let runs_back = |j: usize| back.is_some() && way(along(side(j)), axis) == back;
        let at = |place: usize| back.and_then(|w| Some(to.get(place.min(count))?[w])).unwrap_or(0);
        let (gap, _) = boxes.search(middle, |j| to_side(middle, side(j)), runs_back, |run| at(run.end) > at(run.start), f64::NEG_INFINITY, watch);
        area += 0.5 * norm(d) * gap;
        if area > most {
            return Ok(true);
        }
    }
    watch.check()?;
    Ok(false)
}

/// The distance from `p` to the line from `a` to `b`.
fn to_side(p: V3, [a, b]: [V3; 2]) -> f64 {
    let (d, q) = (sub(b, a), sub(p, a));
    norm(sub(q, scale(d, (dot(q, d) / dot(d, d)).clamp(0.0, 1.0))))
}

/// The cosine of the turn past which a border has a corner, whatever curve its points would lie on.
const SHARP: f64 = 0.642_787_609_686_539_3; // 50 degrees

/// The cosine of the turn past which two chords are no stretch of one freeform curve.
const SMOOTH: f64 = 0.866_025_403_784_438_6; // 30 degrees

/// How many times longer than the chord beside it a chord is that is no part of the same curve.
const LONGER: f64 = 2.0;

/// The chords of an arc at the least: any fewer lie on some circle whatever they are.
const ARC: usize = 3;

/// The lines and arcs a stretch of border is read as at the most: one that takes more is one freeform curve.
const PIECES: usize = 8;

/// The fans round the vertices of `f` (sheets with their backs, [`Sheets::laid`]; each by its first half-edge, `fan`) at
/// which a sheet's border goes from one curve to the next. A border has no second surface to tell its edges, so its own
/// points do: it is read as lines and arcs through them within `tol`, and as freeform curves where it is neither. Empty
/// for solids. Stopped by `watch`, some are missing.
pub(super) fn bends(verts: &[V3], f: &Facets, fan: &[usize], tol: f64, watch: &Watch) -> Vec<bool> {
    let front = |h: usize| f.src.get(h / 3).is_some_and(|&t| t != NONE);
    if watch.watched(&f.src).all(|&t| t != NONE) {
        return Vec::new();
    }
    let mut held = watch.charge("the sheets' borders");
    let mut at = vec![false; fan.len()];
    let mut seen = vec![false; fan.len()];
    let border = |h: usize| front(h) && f.twin.get(h).is_some_and(|&g| !front(g));
    let (mut run, mut points) = (Vec::new(), Vec::new());
    for h0 in watch.indices(fan.len()) {
        if seen[h0] || !border(h0) {
            continue;
        }
        // the border from there round to there: on at each vertex through the facets round it
        run.clear();
        let mut h = h0;
        while !watch.ticks(1) && !std::mem::replace(&mut seen[h], true) {
            run.push(h);
            let mut g = h / 3 * 3 + (h % 3 + 1) % 3;
            while !border(g) && !watch.ticks(1) {
                let t = f.twin[g];
                g = t / 3 * 3 + (t % 3 + 1) % 3;
            }
            h = g;
        }
        points.clear();
        points.extend(run.iter().map(|&h| verts[f.tv[h / 3][h % 3] as usize]));
        held.set(vec_bytes(&at) + vec_bytes(&seen) + vec_bytes(&run) + vec_bytes(&points));
        for i in watch.watched(turns(&points, tol, watch)) {
            if let Some(r) = run.get(i).and_then(|&h| fan.get(h)).filter(|r| **r != NONE) {
                at[*r] = true;
            }
        }
    }
    at
}

/// Where the closed polygon `p` goes from one curve to the next, by its points: none for a circle, or one freeform
/// curve closed on itself.
fn turns(p: &[V3], tol: f64, watch: &Watch) -> Vec<usize> {
    let n = p.len();
    if n < 3 {
        return (0..n).collect();
    }
    let chord = |i: usize| sub(p[(i + 1) % n], p[i % n]);
    // a corner: it turns sharply there, or bends where a long chord and a short one meet (a line and an arc)
    let sharp = |i: usize| {
        let (a, b) = (chord(i + n - 1), chord(i));
        let (la, lb) = (norm(a), norm(b));
        let bend = norm(cross(a, b)) / (la + lb).max(f64::MIN_POSITIVE);
        dot(a, b) < SHARP * la * lb || (la.max(lb) > LONGER * la.min(lb) && bend > tol)
    };
    let corners: Vec<usize> = watch.indices(n).filter(|&i| sharp(i)).collect();
    // a stretch's points from i on, `chords` chords of it
    let stretch = |i: usize, chords: usize| -> Vec<V3> { watch.watched(0..=chords).map(|k| p[(i + k) % n]).collect() };
    let Some(&first) = corners.first() else {
        let whole = stretch(0, n);
        if round(&whole, None, tol, watch).is_some() {
            return Vec::new();
        }
        // begun where a piece of it begins: where the first from anywhere ends
        let Some(&from) = pieces(&whole, tol, watch).first() else { return Vec::new() };
        let inner = pieces(&stretch(from, n), tol, watch);
        return if inner.is_empty() { inner } else { std::iter::once(from).chain(inner.into_iter().map(|k| (from + k) % n)).collect() };
    };
    let mut out = Vec::with_capacity(corners.len());
    for (k, &i) in watch.watched(corners.iter().enumerate()) {
        let to = corners.get(k + 1).map_or(first + n, |&j| j);
        out.push(i);
        out.extend(pieces(&stretch(i, to - i), tol, watch).into_iter().map(|k| (i + k) % n));
    }
    out
}

/// The connected parts of the facets `tris` by the twins of `f`, each ascending: where a sheet lies on a body the mesh's
/// own neighbours may be of the other one, and a part of both, taken apart by its shells, falls into single facets.
pub(super) fn parts(tris: &[usize], f: &Facets, watch: &Watch) -> Vec<Vec<usize>> {
    let mut left: HashSet<usize> = watch.watched(tris).copied().collect();
    let mut held = watch.charge("the faces' parts beside sheets");
    held.set(tris.len() * 2 * size_of::<usize>());
    let mut parts = Vec::new();
    for s in watch.watched(tris) {
        if !left.remove(s) {
            continue;
        }
        let mut part = vec![*s];
        let mut i = 0;
        while let Some(&t) = part.get(i)
            && !watch.ticks(1)
        {
            let beside = f.twin.get(3 * t..3 * t + 3).unwrap_or_default();
            part.extend(beside.iter().filter(|h| **h != NONE).map(|h| h / 3).filter(|o| left.remove(o)));
            i += 1;
        }
        part.sort_unstable();
        parts.push(part);
    }
    parts
}

/// The points of the stretch `p` at which it goes from one line or arc to the next, or to a freeform curve between
/// them: each line and arc as long as it goes, from the first point on.
fn pieces(p: &[V3], tol: f64, watch: &Watch) -> Vec<usize> {
    let last = p.len().saturating_sub(1);
    // (and whether it bends there past what one curve does)
    let mut ends: Vec<(usize, bool)> = Vec::new();
    // chords on neither till here, and where they began
    let mut free = false;
    let mut at = 0;
    let mut count = 0;
    while at < last && !watch.ticks(1) {
        let line = reach(&p[at..], 1, |q| straight(q, tol, watch).is_some());
        let arc = if last - at >= ARC { reach(&p[at..], ARC, |q| round(q, None, tol, watch).is_some()) } else { 0 };
        let on = line.max(arc);
        let single = on < 2;
        let bent = at > 0 && {
            let (a, b) = (sub(p[at], p[at - 1]), sub(p[at + 1], p[at]));
            dot(a, b) < SMOOTH * norm(a) * norm(b)
        };
        // a chord goes on with the chord before it in one freeform curve: no corner there
        if bent || !(single && free) {
            count += 1;
            if at > 0 {
                ends.push((at, bent));
            }
        }
        free = single;
        at += on.max(1);
    }
    ends.into_iter().filter(|e| e.1 || count <= PIECES).map(|e| e.0).collect()
}

/// How many chords from the first point of `p` on `fits` holds: `least` at the least (else 0), found by doubling
/// and halving, each asked of whole runs of points.
fn reach(p: &[V3], least: usize, fits: impl Fn(&[V3]) -> bool) -> usize {
    let last = p.len().saturating_sub(1);
    let holds = |k: usize| p.get(..=k).is_some_and(&fits);
    if last < least || !holds(least) {
        return 0;
    }
    let (mut good, mut bad) = (least, last + 1);
    while good < last {
        let k = (2 * good).min(last);
        if holds(k) {
            good = k;
        } else {
            bad = k;
            break;
        }
    }
    while bad.saturating_sub(good) > 1 && good < last {
        let k = good.midpoint(bad);
        if holds(k) {
            good = k;
        } else {
            bad = k;
        }
    }
    good
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An edge may have as many sides as the mesh has facets, so the search's limit is one on the sides looked at, not on the
    /// edges: else a mesh of some 160,000 facets among 100 points is searched for 25 seconds before it is refused.
    #[test]
    fn the_search_for_the_sheets_counts_each_side_it_looks_at() {
        let watch = Watch::none();
        let patches = 1000;
        let area: Vec<f64> = (0..patches).map(|p| 1.0 + p as f64).collect();
        // one edge all of them run ahead, and edges that tell each from the others, in balance as it is
        let mut edges = vec![(0..patches as u32).map(|p| (p, 1)).collect::<Vec<_>>()];
        edges.extend((1..patches as u32).map(|p| vec![(p - 1, 1), (p, -1)]));
        let mut parting = Parting::new(&area, &edges, &watch);
        parting.told(0);
        assert!(matches!(parting.settle(&mut 0.0, f64::INFINITY), Settled::One(ways) if ways.len() == patches));
        assert_eq!(parting.looks, patches);
        // and what moving a patch costs
        parting.decide(1, Fate::Out);
        assert_eq!(parting.looks, patches + 3);
        // past the limit there is no answer, whatever is left to look at
        parting.looks = PARTING_LOOKS + 1;
        assert!(matches!(parting.settle(&mut 0.0, f64::INFINITY), Settled::Not));
    }
}
