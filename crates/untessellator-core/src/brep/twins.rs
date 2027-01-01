//! Each half-edge's twin: the facet across each edge, in the same shell. Where bodies touch along an edge, or face to
//! face, or pass through each other, more than two facets meet there, and which of them belong together is told by the
//! material between them where that is clear, else by the shells the other edges make.

use super::super::geom::*;
use super::super::hashing::HashMap;
use super::super::union_find::{find, join};
use super::super::watch::{Watch, map_bytes, vec_bytes};
use super::{NONE, edge_map, square_to};
use std::collections::{VecDeque, hash_map::Entry};

/// One of an edge's facets, as it stands round the edge.
#[derive(Clone, Copy)]
struct Side {
    /// Its half-edge.
    half: usize,
    /// Whether its material begins there, turning round the edge the way the angles grow (else it ends there).
    begins: bool,
    /// Which of the edge's angles it stands at ([`ONE_ANGLE`]).
    at: usize,
    /// Its angle round the edge, as measured.
    angle: f64,
}

/// Two facets round an edge within this angle of each other (1 degree) stand at one, as far as what lies between them
/// goes: two bodies laid on each other and meshed apart stand a little through each other or a little off, where a body
/// that thin at an edge is hardly one anybody made.
const ONE_ANGLE: f64 = std::f64::consts::PI / 180.0;

/// Each half-edge's twin (half-edge t * 3 + k runs from corner k to k + 1), for a closed mesh. Where more than two
/// facets share an edge, those that bound one wedge of material pair ([`wedges`]), so touching bodies come apart; but
/// shells of two bodies never do ([`by_shell`]; `outside` tells which are of one: for a void's facets, a facet of the
/// shell just outside it, empty while that is not known). Where the wedges do not tell, the shells do ([`Shells`]).
/// Refused is a mesh with a facet on another the same way round: a body given twice, or two with a wall in one place.
pub(super) fn twins(verts: &[V3], tv: &[[u32; 3]], outside: &[usize], tol: f64, watch: &Watch) -> Result<Vec<usize>, String> {
    let mut held = watch.charge("the solid's edges");
    let by_edge = edge_map(tv, &mut held, watch);
    let edges = map_bytes(&by_edge) + 2 * by_edge.len() * size_of::<usize>() + tv.len() * 3 * size_of::<usize>();
    let mut twin = vec![NONE; tv.len() * 3];
    let (mut open, mut stacked) = (0, false);
    // the edges of more than two facets, as the wedges tell them and as they do not
    let (mut clear, mut unclear, mut sides): (Vec<Vec<Side>>, Vec<Vec<Side>>, usize) = (Vec::new(), Vec::new(), 0);
    for (&(a, b), hs) in watch.watched(&by_edge) {
        if watch.ticks(hs.len()) {
            break;
        }
        let ahead = hs.iter().filter(|&&h| tv[h / 3][h % 3] == a).count();
        match hs[..] {
            [_] => open += 1,
            _ if 2 * ahead != hs.len() => {
                return Err("the mesh is not manifold or not consistently oriented (an edge is used twice the same way)".into());
            }
            [h, g] => pair(&mut twin, h, g),
            _ => {
                let (round, told) = wedges(verts, tv, [a, b], hs, tol);
                sides += round.capacity();
                if told {
                    clear.push(round);
                } else {
                    stacked |= on_another(tv, &round);
                    unclear.push(round);
                }
                let n = clear.len() + unclear.len();
                held.at(n, || edges + vec_bytes(&clear) + vec_bytes(&unclear) + sides * size_of::<Side>());
            }
        }
    }
    drop(by_edge);
    if open > 0 {
        return Err(format!("the mesh is not closed: {open} edges have one facet (holes, or T-junctions where facets meet mid-edge)"));
    }
    if stacked {
        return Err("the mesh is not manifold (two bodies have facets in one place)".into());
    }
    // the facets' shells as well while the clear edges are paired
    held.set(vec_bytes(&twin) + vec_bytes(&clear) + vec_bytes(&unclear) + sides * size_of::<Side>() + tv.len() * size_of::<u32>());
    let doubted = by_shell(&mut twin, clear, watch);
    if !unclear.is_empty() {
        // in the facets' order, whichever the edges were told apart in
        unclear.sort_unstable_by_key(|e| e.iter().map(|s| s.half).min());
        drop(held);
        let mut held = watch.charge("the solid's shells told apart");
        let mut shells = Shells::new(&twin, &unclear, watch);
        // an edge left is kept at every shell it is of, one a facet of it at most, and tells a pair of two facets at most
        // at a time; the facets of one edge are held six times over while they are paired by their order
        let most = watch.watched(&unclear).map(Vec::len).max().unwrap_or(0);
        let kept = vec_bytes(&shells.up) + vec_bytes(&shells.rest) + map_bytes(&shells.own) + map_bytes(&shells.at) + 6 * most * size_of::<Side>();
        let doubted = vec_bytes(&doubted) + watch.watched(&doubted).map(vec_bytes).sum::<usize>();
        held.set(
            doubted
                + vec_bytes(&twin)
                + vec_bytes(&unclear)
                + sides * (size_of::<Side>() + 2 * size_of::<usize>() + size_of::<(usize, [usize; 2])>())
                + kept,
        );
        shells.settle(&unclear, &mut twin, watch);
        let overlap = watch.watched(&shells.rest).filter(|rest| rest.many != [0, 0]).count();
        if overlap > 0 {
            return Err(format!("the mesh is not manifold ({overlap} edges where bodies overlap, and nothing tells which facets are whose)"));
        }
    }
    by_body(&mut twin, &doubted, outside, watch);
    Ok(twin)
}

/// Whether one of the facets `round` an edge lies on another of them the same way round: the same third corner, and the
/// material on the same side. ([`wedges`] never tells such two apart.)
fn on_another(tv: &[[u32; 3]], round: &[Side]) -> bool {
    let mut at: Vec<(u32, bool)> = round.iter().map(|s| (tv[s.half / 3][(s.half % 3 + 2) % 3], s.begins)).collect();
    at.sort_unstable();
    at.windows(2).any(|w| w[0] == w[1])
}

/// Each facet's shell ([`find`]), so far as `twin` joins them ([`NONE`]: not yet).
fn joined(twin: &[usize], watch: &Watch) -> Vec<u32> {
    let mut up: Vec<u32> = watch.indices(twin.len() / 3).map(|t| t as u32).collect();
    for (h, &g) in watch.watched(twin.iter().enumerate()).filter(|(h, g)| **g != NONE && h < *g) {
        join(&mut up, (h / 3) as u32, (g / 3) as u32);
    }
    up
}

/// Pairs the facets of the edges `clear` by their wedges; but where that would join two of the shells that the edges of
/// two facets make, and each of these has facets of its own there to go on with, by the shells. For the wedges are the
/// same whether a shell given inside out is a cavity of the one it shares the edge with or a body that reaches out
/// through the far side of it, and where a body fills another's notch and more. Returns the pairs by the wedges of each
/// edge the shells paired, for [`by_body`].
fn by_shell(twin: &mut [usize], clear: Vec<Vec<Side>>, watch: &Watch) -> Vec<Vec<[usize; 2]>> {
    if clear.is_empty() {
        return Vec::new();
    }
    let mut up = joined(twin, watch);
    let mut doubted = Vec::new();
    for round in watch.watched(clear) {
        if watch.ticks(round.len()) {
            break;
        }
        let wedges: Vec<[usize; 2]> = round.as_chunks::<2>().0.iter().map(|w| w.map(|s| s.half)).collect();
        let mut of: Vec<(u32, Side)> = round.iter().map(|s| (find(&mut up, (s.half / 3) as u32), *s)).collect();
        let crossed = of.as_chunks::<2>().0.iter().any(|[p, q]| p.0 != q.0);
        // (in the order round the edge still, each shell's)
        of.sort_by_key(|s| s.0);
        let own = |one: &[(u32, Side)]| by_order(&one.iter().map(|s| s.1).collect::<Vec<Side>>());
        let pairs: Vec<[usize; 2]> = if crossed { of.chunk_by(|p, q| p.0 == q.0).flat_map(own).collect() } else { Vec::new() };
        if pairs.len() == wedges.len() {
            pairs.iter().for_each(|&[h, g]| pair(twin, h, g));
            doubted.push(wedges);
        } else {
            wedges.iter().for_each(|&[h, g]| pair(twin, h, g));
        }
    }
    doubted
}

/// The edges `doubted` ([`by_shell`]) paired by their wedges after all where these join facets of one body: a shell that
/// other edges make one, or a void and the shell outside it, one skin then.
fn by_body(twin: &mut [usize], doubted: &[Vec<[usize; 2]>], outside: &[usize], watch: &Watch) {
    if doubted.is_empty() {
        return;
    }
    let mut held = watch.charge("the solid's bodies told apart");
    held.set(size_of_val(twin) + twin.len() / 3 * size_of::<u32>());
    let mut up = joined(twin, watch);
    let mut body = |h: usize| find(&mut up, outside.get(h / 3).copied().filter(|&o| o != NONE).unwrap_or(h / 3) as u32);
    for wedges in watch.watched(doubted) {
        if watch.ticks(wedges.len()) {
            return;
        }
        if wedges.iter().all(|&[h, g]| body(h) == body(g)) {
            wedges.iter().for_each(|&[h, g]| pair(twin, h, g));
        }
    }
}

fn pair(twin: &mut [usize], h: usize, g: usize) {
    twin[h] = g;
    twin[g] = h;
}

/// The facets round the edge `a`-`b` of more than two, by their angle; and whether they bound wedges of material apart
/// from each other, each facet that begins one followed by the one that ends it. They do not where a wedge begins inside
/// another (bodies overlapping, or face to face and meshed apart, a rounding through each other), nor where one is
/// thinner than `tol` as far as its two facets reach: it is then as likely the overlap of two bodies that fill the whole
/// turn. Of those at one angle ([`ONE_ANGLE`], or within `tol` as far as they reach) the ones that end material then
/// come first, as those of two bodies face to face.
fn wedges(verts: &[V3], tv: &[[u32; 3]], [a, b]: [u32; 2], hs: &[usize], tol: f64) -> (Vec<Side>, bool) {
    let (pa, pb) = (verts[a as usize], verts[b as usize]);
    let e = normalize(sub(pb, pa));
    let (x, y) = square_to(e);
    // each facet: its half-edge, whether material begins there (it is behind the facet, and a facet running the edge
    // ahead faces the way the angles grow), its angle round the edge, and how far it reaches from it
    let mut fan: Vec<(usize, bool, f64, f64)> = hs
        .iter()
        .map(|&h| {
            let w = sub(verts[tv[h / 3][(h % 3 + 2) % 3] as usize], pa);
            let w = sub(w, scale(e, dot(w, e)));
            (h, tv[h / 3][h % 3] != a, dot(w, y).atan2(dot(w, x)), norm(w))
        })
        .collect();
    // of two at one angle the one that ends material first: two bodies face to face
    fan.sort_unstable_by(|p, q| p.2.total_cmp(&q.2).then(p.1.cmp(&q.1)).then(p.0.cmp(&q.0)));
    // how much material each leaves behind it, counted from the first; the turn begun after the one that leaves least
    let mut depth = 0i64;
    let (mut least, mut start) = (0i64, 0);
    for (i, f) in fan.iter().enumerate() {
        depth += if f.1 { 1 } else { -1 };
        if depth < least {
            (least, start) = (depth, i + 1);
        }
    }
    fan.rotate_left(start);
    let side = |f: &(usize, bool, f64, f64), at: usize| Side { half: f.0, begins: f.1, at, angle: f.2 };
    let wedge = |p: &(usize, bool, f64, f64), q: &(usize, bool, f64, f64)| (q.2 - p.2).rem_euclid(std::f64::consts::TAU);
    let within = |p: &(usize, bool, f64, f64), q: &(usize, bool, f64, f64)| wedge(p, q) * p.3.min(q.3) <= tol;
    if fan.as_chunks::<2>().0.iter().all(|[p, q]| p.1 && !q.1 && !within(p, q)) {
        return (fan.iter().enumerate().map(|(i, f)| side(f, i)).collect(), true);
    }
    let one = |p: &_, q: &_| wedge(p, q) <= ONE_ANGLE || within(p, q);
    // from where two stand apart, so that those at one angle stand together: at that of the first of them
    let apart = (1..fan.len()).find(|&i| !one(&fan[i - 1], &fan[i])).unwrap_or(0);
    fan.rotate_left(apart);
    let (mut first, mut at) = (0, 0);
    let stand = |(i, f): (usize, &(usize, bool, f64, f64))| {
        if !one(&fan[first], f) {
            (first, at) = (i, at + 1);
        }
        side(f, at)
    };
    let mut round: Vec<Side> = fan.iter().enumerate().map(stand).collect();
    round.sort_by_key(|s| (s.at, s.begins));
    (round, false)
}

/// The facets `round` an edge that their order alone pairs, each pair the one that begins material first. Of two wedges
/// that begin before either ends, each may end as it began, the first first (two bodies through each other), or one lie
/// inside the other. Two facets at one angle are hardly each other's: nobody makes a body that is nothing there, or all
/// round but for a cut with no width. So of the facets from where material begins to where none is left, it is the way
/// that pairs fewer of those; and where the two differ in nothing but which of the facets at one angle is whose, each
/// wedge ends as it began by the angles as measured: a facet beside a sliver lower than the tolerance counts as at one
/// angle with it however far round it stands, and so the two sides of the sliver, in a wall two bodies have in common,
/// might as well be each other's. Else the order does not tell, and they are left out.
fn by_order(round: &[Side]) -> Vec<[usize; 2]> {
    let mut told = Vec::with_capacity(round.len() / 2);
    let (mut begun, mut ended, mut open): (Vec<Side>, Vec<Side>, Vec<Side>) = Default::default();
    let mut inside: Vec<[Side; 2]> = Vec::new();
    for s in from_least(round) {
        if s.begins {
            begun.push(s);
            open.push(s);
            continue;
        }
        ended.push(s);
        inside.extend(open.pop().map(|b| [b, s]));
        if !open.is_empty() {
            continue;
        }
        let through: Vec<[Side; 2]> = begun.drain(..).zip(ended.drain(..)).map(|(b, e)| [b, e]).collect();
        let angles = |pairs: &[[Side; 2]]| {
            let mut at: Vec<[usize; 2]> = pairs.iter().map(|p| p.map(|s| s.at)).collect();
            at.sort_unstable();
            (at.iter().filter(|[b, e]| b == e).count(), at)
        };
        let ((none, at), (none_inside, at_inside)) = (angles(&through), angles(&inside));
        if none < none_inside {
            told.extend(through.iter().map(|p| p.map(|s| s.half)));
        } else if none > none_inside {
            told.extend(inside.iter().map(|p| p.map(|s| s.half)));
        } else if at == at_inside {
            let mut measured: Vec<Side> = through.into_iter().flatten().collect();
            measured.sort_by(|p, q| p.angle.total_cmp(&q.angle).then(p.begins.cmp(&q.begins)));
            let of = |begins: bool| from_least(&measured).filter(move |s| s.begins == begins).map(|s| s.half);
            told.extend(of(true).zip(of(false)).map(|(b, e)| [b, e]));
        }
        inside.clear();
    }
    told
}

/// The facets `round` an edge, the turn begun where the least material is left behind.
fn from_least(round: &[Side]) -> impl Iterator<Item = Side> {
    let (mut depth, mut least, mut start) = (0i64, 0i64, 0);
    for (i, s) in round.iter().enumerate() {
        depth += if s.begins { 1 } else { -1 };
        if depth < least {
            (least, start) = (depth, i + 1);
        }
    }
    round[start..].iter().chain(&round[..start]).copied()
}

/// What is not yet paired of an edge's facets, of them all or of one shell's: how many begin material there and how many
/// end it, and the half-edges of each, one over the other (by exclusive or): where there is one, its own.
#[derive(Clone, Copy, Default)]
struct Rest {
    many: [u32; 2],
    which: [usize; 2],
}

impl Rest {
    /// With `side` as well.
    fn with(mut self, s: Side) -> Self {
        self.many[usize::from(!s.begins)] += 1;
        self.which[usize::from(!s.begins)] ^= s.half;
        self
    }

    /// Without the two of a pair, the one that begins material first; of a shell that has but one of them, `of` says which.
    fn without(mut self, two: [usize; 2], of: [bool; 2]) -> Self {
        for k in (0..2).filter(|&k| of[k]) {
            self.many[k] = self.many[k].saturating_sub(1);
            self.which[k] ^= two[k];
        }
        self
    }

    /// Two shells' together.
    fn and(self, o: Self) -> Self {
        Rest { many: [0, 1].map(|k| self.many[k] + o.many[k]), which: [0, 1].map(|k| self.which[k] ^ o.which[k]) }
    }

    /// The one that begins material and the one that ends it, where no more are left.
    fn two(&self) -> Option<[usize; 2]> {
        (self.many == [1, 1]).then_some(self.which)
    }
}

/// The shells so far, joined across the edges that are clear, and what the edges left tell of them. Each facet left is
/// counted at its shell, and of two shells joined the one at fewer edges is counted anew at the other: so none more than
/// log n times, however many facets share one edge.
struct Shells {
    /// Each facet's way up to the one that stands for its shell ([`find`]).
    up: Vec<u32>,
    /// What is left of each edge.
    rest: Vec<Rest>,
    /// What is left of each shell at each edge.
    own: HashMap<(u32, usize), Rest>,
    /// The edges left at each shell.
    at: HashMap<u32, Vec<usize>>,
    /// The pairs told and not yet made, each by its edge.
    told: VecDeque<(usize, [usize; 2])>,
}

impl Shells {
    fn new(twin: &[usize], left: &[Vec<Side>], watch: &Watch) -> Shells {
        let up = joined(twin, watch);
        let mut shells = Shells { up, rest: Vec::with_capacity(left.len()), own: HashMap::default(), at: HashMap::default(), told: VecDeque::new() };
        for (i, round) in watch.watched(left.iter().enumerate()) {
            if watch.ticks(round.len()) {
                break;
            }
            shells.rest.push(round.iter().fold(Rest::default(), |rest, &s| rest.with(s)));
            for &s in round {
                let shell = find(&mut shells.up, (s.half / 3) as u32);
                let own = shells.own.entry((shell, i)).or_insert_with(|| {
                    shells.at.entry(shell).or_default().push(i);
                    Rest::default()
                });
                *own = own.with(s);
            }
            for &s in round {
                let shell = find(&mut shells.up, (s.half / 3) as u32);
                // (told once: by the facet that begins)
                if let Some(two) = shells.own.get(&(shell, i)).and_then(Rest::two).filter(|two| two[0] == s.half) {
                    shells.told.push_back((i, two));
                }
            }
        }
        shells
    }

    /// Pairs the facets of the edges `left`, as far as anything tells how. A shell with one facet beginning material at
    /// an edge and one ending it has them across from each other: a shell is closed, and it goes on there. So are the
    /// last two left of an edge. What is left when no shell tells more is paired by the order round the edge
    /// ([`by_order`]), one edge at a time; and after each pair, what the shells it joined tell comes first. An edge whose
    /// order does not tell is left to the others, and asked once more after them.
    fn settle(&mut self, left: &[Vec<Side>], twin: &mut [usize], watch: &Watch) {
        for (i, round) in watch.watched(left.iter().enumerate().chain(left.iter().enumerate())) {
            let mut rest = round.clone();
            loop {
                self.tell(twin, watch);
                if watch.ticks(1 + rest.len()) {
                    return;
                }
                rest.retain(|s| twin[s.half] == NONE);
                for two in by_order(&rest) {
                    self.tell(twin, watch);
                    self.pair(i, two, twin, watch);
                }
                // a pair told meanwhile takes a facet of two of these at most, whose others are asked again: as long as
                // half of them go each time, so that an edge costs what it has facets
                if 2 * rest.iter().filter(|s| twin[s.half] == NONE).count() > rest.len() || rest.is_empty() {
                    break;
                }
            }
        }
        self.tell(twin, watch);
    }

    /// Makes the pairs told, and those they tell.
    fn tell(&mut self, twin: &mut [usize], watch: &Watch) {
        while let Some((i, two)) = self.told.pop_front() {
            if watch.ticks(1) {
                return;
            }
            self.pair(i, two, twin, watch);
        }
    }

    /// The facets `two` at edge `i` paired, the one that begins material first, unless one of them is: their shells are
    /// one, and what that tells is noted.
    fn pair(&mut self, i: usize, two: [usize; 2], twin: &mut [usize], watch: &Watch) {
        if two.iter().any(|&h| twin[h] != NONE) {
            return;
        }
        (twin[two[0]], twin[two[1]]) = (two[1], two[0]);
        self.rest[i] = self.rest[i].without(two, [true; 2]);
        self.told.extend(self.rest[i].two().map(|t| (i, t)));
        let [a, b] = two.map(|h| find(&mut self.up, (h / 3) as u32));
        for shell in [a, b].into_iter().take(if a == b { 1 } else { 2 }) {
            if let Some(own) = self.own.get_mut(&(shell, i)) {
                *own = own.without(two, [shell == a, shell == b]);
                self.told.extend(own.two().map(|t| (i, t)));
            }
        }
        if a == b {
            return;
        }
        let edges = |s: u32| self.at.get(&s).map_or(0, Vec::len);
        let (few, many) = if edges(a) < edges(b) { (a, b) } else { (b, a) };
        self.up[few as usize] = many;
        let moved = self.at.remove(&few).unwrap_or_default();
        let to = self.at.entry(many).or_default();
        for j in watch.watched(moved) {
            let Some(own) = self.own.remove(&(few, j)).filter(|own| own.many != [0, 0]) else { continue };
            match self.own.entry((many, j)) {
                Entry::Vacant(e) => {
                    e.insert(own);
                    to.push(j);
                }
                Entry::Occupied(mut e) => {
                    e.insert(e.get().and(own));
                    self.told.extend(e.get().two().map(|t| (j, t)));
                }
            }
        }
    }
}
