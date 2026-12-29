//! THE BORDERS A MESH SHOWS, read by fronts spreading over it (experimental: no flow uses it).
//!
//! borders.rs reads each chain of edges by the two rows beside it, merged.rs merges whole groups. This lets a short
//! FRONT spread from every facet, each carrying the curvature it has met, and asks at every edge it reaches whether the
//! surface goes on bending as it did. An edge is a border where the fronts reaching it from a side are stopped.
//!
//! What it is FOR. A plane or a cylinder is told by its shape, and its outline follows from the fit. An extrusion or a patch
//! has no such rule: where it ends, only its border tells.
//!
//! What a front CARRIES. Distance over a surface does not change as the surface is folded, so a front that only measures
//! its way runs over a crease unawares. It carries the curvature: a symmetric 2 x 2 tensor K in a frame lying in the
//! surface, the bend across an edge being d n'Kn, n the direction across the edge in that frame and d the step between
//! the two facets. The frame is turned with the surface from facet to facet (`carried`), so on a plane, a cylinder and a
//! sphere K is the same all over, on a cone its direction is, and along a torus or a freeform face it changes slowly:
//! hence the fronts are short. A tensor fixed in space would do for a cylinder too, but its rulings, each across another
//! direction of space, would tell little of each other. K is fitted as the front spreads, one edge at a time (recursive
//! least squares from a wide prior), so how well it is known in each direction is known too.
//!
//! An edge is READ in one of two ways (`Reading::parts`). Between flat strips (a cylinder's chords) the bend is the
//! curvature across the edge over the step from the middle of one strip to the middle of the other. A flat quad's
//! diagonal says nothing (its facets are one piece) and is crossed freely. Between other triangles no step is known, but
//! their four corners lie on the surface, and make one relation between the bend and K that holds, to second order,
//! whatever the triangles' shapes. The corners alone cannot tell a cylinder in rows one deep from a barrel; that an edge
//! is long does (`State::take`): the mesher would have cut it, did the surface curve along it.
//! No facet's half of a step counts for more than WIDER times the front's usual one.
//!
//! A front first LOOKS round its seed, through every edge but a crease, and fits K to what most readings there share
//! (`learned`): one begun beside a border would else take the border's bend for the surface's. It goes through no edge that
//! would sag far more than those it has met (SAG), were it one face's: round a fillet's corner lies the next run, whose
//! long strips met end to end would show a curvature of their own. Then it spreads anew.
//!
//! At each edge the bend is compared with the bend foretold, in standard deviations (the mesh's rounding, a share of the
//! bend for the mesher's unevenness, how well K is known there, all times the front's own scatter). The front goes on
//! weakened by the mismatch, and stops where little is left. A bend past BEND_MAX stops every front. So does a bend in a
//! direction the front has seen no curvature in, though it is no vote: past the short end of a fillet's strip lies any
//! face at all, and a front let through would learn that face's curvature for its own.
//!
//! The VOTES are cast once a front has ended, by the curvature it ended with, each edge judged with its own reading taken
//! out of the fit. A vote weighs as much as the front is sure: nothing where K is known in the edge's direction from no
//! more than one other reading (a front begun beside a border has met the border's bend alone), and
//! little from a front whose own readings scatter (it lies over a border itself). An edge's score on a side is the share
//! of the weight arriving there that was stopped; the edge's is that of the side more weight arrived from: a flat strip
//! beside a fillet shows no curvature of its own, and the fillet alone tells.
//!
//! The two sides MEET: at a border between two faces that join smoothly the bend is what each side's own curvature turns
//! over its own half of the step (a plane and a fillet: half a chord), so a stop counts only as far as that explains the
//! bend (`joined`), where both sides are known: an unknown side may curve by anything. Chords cut unevenly by a trim stop fronts too, but bend as neither one face nor two do. What is left
//! unexplained is an angle between the faces: steady along a chain whose fronts are stopped it is a crease, however
//! shallow (`steady`).
//!
//! Then the fronts are sent AGAIN, the borders found walls to them: one begun on a plane with no edge inside it no longer
//! learns the fillet's curvature past its border, and one that the first round's false border stopped finds it passes.
//!
//! The FILTER: an edge between two facets of one plane is no border, unless both sides know their surface well and both
//! stop there (two opposite curves meet so, their last chords in one plane). The other scores are smoothed along the chains of borders.rs, and a border is a stretch scoring STAYS or more that somewhere scores STARTS.
//!
//! Where it cannot tell: a face cut in one or two chords holds no step inside it, so no front learns its curvature.

use super::borders::{self, Borders};
use super::geom::{V3, add, cross, dot, norm, normalize, scale, sub};
use super::mesh::Mesh;
use super::painting::BEND_MAX;
use super::watch::{Charge, Error, Watch, vec_bytes};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// No edge.
const NONE: u32 = u32::MAX;

/// A facet's half of a step counts for no more than this many times the front's usual half (the median, over its first
/// look, of each edge's smaller): a wide flat facet beside a fillet turns no more than a chord of it does, and tells as
/// much at a chord's width, while its whole width would make that one reading outweigh all the others of the fit. Not
/// against the facet across: a face's last chord may be a sliver, and the chord beside it is still whole.
const WIDER: f64 = 2.0;

/// Two facets are one flat piece where they turn by no more than this many times what the rounding makes of them.
const FLAT: f64 = 3.0;

/// The weight of votes that tells an edge's side well.
const WELL: f64 = 3.0;

/// An angle is steady along a chain where it is this many times what it may be off, and what it scatters by.
const STEADY: f64 = 3.0;

/// A first look takes an edge for another face's where its sag, the bend times the step, is this many times what the look
/// has met on the whole. Well over what one face shows: a thin fillet round a wide hole, cut by equal angles, sags along the
/// hole by as many times what it does across as the hole's radius is the fillet's.
const SAG: f64 = 100.0;

/// How many times a front's first readings are weighed again by how well they agree.
const ROUNDS: usize = 4;

/// How the fronts spread and what makes a border. The defaults are the detector's; a study may vary them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// The facets a front looks at first, going through every edge but a crease, to learn its curvature.
    pub first: usize,
    /// The most facets it takes then.
    pub reach: usize,
    /// The share of a bend two readings of one curvature may differ by (one standard deviation): the mesher's chords are
    /// not all of one width.
    pub uneven: f64,
    /// The same for what the twist and the curvature along an edge bend there, where they are read (`Reading::parts`).
    pub loose: f64,
    /// The mismatch, in standard deviations, that lets half a front through.
    pub half: f64,
    /// The least strength a front goes on with.
    pub least: f64,
    /// The least weight of votes that tells anything of an edge's side.
    pub told: f64,
    /// A border scores this much all along, and this much somewhere.
    pub stays: f64,
    pub starts: f64,
    /// Whether a stop counts only as far as the two sides' own curvatures explain the bend between them (`joined`).
    pub join: bool,
    /// Whether an angle steady along a chain is a crease however shallow (`steady`).
    pub steady: bool,
    /// How many times the fronts are sent, the borders found shut to them the next time.
    pub rounds: usize,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            first: 12,
            reach: 48,
            uneven: 0.1,
            loose: 0.03,
            half: 3.0,
            least: 0.3,
            told: 1.0,
            stays: 0.5,
            starts: 0.7,
            join: true,
            steady: true,
            rounds: 2,
        }
    }
}

/// What an edge is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// The fronts pass.
    Inside,
    /// It bends past BEND_MAX.
    Crease,
    /// Under BEND_MAX, the fronts are stopped.
    Stopped,
    /// No front that knew anything reached it.
    Untold,
}

impl Class {
    /// Whether it says a border is there.
    pub fn border(self) -> bool {
        matches!(self, Class::Crease | Class::Stopped)
    }
}

/// An edge of the mesh and the votes of the fronts that reached it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub facets: [usize; 2],
    pub ends: [V3; 2],
    pub length: f64,
    /// Degrees, + where the surface is convex.
    pub bend: f64,
    /// The weight of the votes arriving from each facet's side, and of those the weight stopped.
    pub arrived: [f64; 2],
    pub stopped: [f64; 2],
    /// The angle neither side's curvature explains (degrees), and how far it may be off; None where a side is unknown.
    pub angle: Option<[f64; 2]>,
    /// Its score smoothed along its chain (0 to 1); None where nothing told.
    pub score: Option<f64>,
    pub class: Class,
}

/// The edges of a mesh, in borders::find's order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Waves {
    pub edges: Vec<Edge>,
    /// The fronts sent.
    pub fronts: usize,
}

type Row = [f64; 3];
/// An edge's three rows in a front's frame: the curvature across it, the twist, the curvature along it.
type Seen = [Row; 3];

/// What an edge tells a front.
#[derive(Clone, Copy)]
struct Reading {
    /// The edge's direction, and its facets' halves of the step across it.
    along: V3,
    halves: [f64; 2],
    /// The edge's length, and each facet's far corner: how far along the edge from its start.
    length: f64,
    feet: [f64; 2],
    /// Whether it is a flat piece's diagonal.
    diagonal: bool,
    /// Whether both facets are flat strips': the step across alone reads the bend.
    strips: bool,
    bend: f64,
    /// The variance of the bend the mesh's rounding makes.
    rounding: f64,
    /// Whether its two facets are one flat piece: no border runs there.
    flat: bool,
    kind: Told,
}

impl Reading {
    /// The edge's rows, seen from a facet of normal `normal` whose frame's first direction is `frame`: K's three entries
    /// make by them the curvature across the edge (towards its first facet), the twist and the curvature along it.
    fn seen(&self, normal: V3, frame: V3) -> Seen {
        let across = cross(normal, self.along);
        let (c, s) = (dot(across, frame), dot(across, cross(normal, frame)));
        [[c * c, s * s, 2.0 * c * s], [c * s, -c * s, s * s - c * c], [s * s, c * c, -2.0 * c * s]]
    }
    /// How much of each of the three the bend is made of.
    ///
    /// The four corners of the two facets lie on the surface: near the edge z = -p'Kp / 2, so the bend, which their
    /// heights make (each far corner's over its distance h from the edge, less what the edge's ends give), is by
    /// second order (h0 + h1) / 2 across, y0 - y1 of twist and (y0 (y0 - L) / h0 + y1 (y1 - L) / h1) / 2 along, with y
    /// the far corners' places along the edge and L its length. It holds whatever the triangles' shapes. A facet
    /// wider than twice `cap` is read at that distance.
    fn parts(&self, cap: f64) -> Row {
        if self.strips {
            return [self.step(cap), 0.0, 0.0];
        }
        let far = |k: usize| {
            let (h, l) = (2.0 * self.halves[k], self.length);
            let near = h.min(2.0 * cap);
            let y = 0.5 * l + (self.feet[k] - 0.5 * l) * near / h;
            (near, y, y * (y - l) / near)
        };
        let (a, b) = (far(0), far(1));
        [0.5 * (a.0 + b.0), a.1 - b.1, 0.5 * (a.2 + b.2)]
    }
    /// The edge's row of the fit: the bend is it . K (degrees).
    fn row(&self, seen: &Seen, cap: f64) -> Row {
        let parts = self.parts(cap);
        std::array::from_fn(|i| (0..3).map(|k| parts[k] * seen[k][i]).sum())
    }
    /// The step across it, neither half more than `cap`.
    fn step(&self, cap: f64) -> f64 {
        self.halves[0].min(cap) + self.halves[1].min(cap)
    }
}

/// `frame`, a direction in the facet of normal `from`, turned about the edge along `along` into the facet of normal `to`.
fn carried(frame: V3, along: V3, from: V3, to: V3) -> V3 {
    add(scale(along, dot(frame, along)), scale(cross(to, along), dot(frame, cross(from, along))))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Told {
    /// It bends past BEND_MAX.
    Wall,
    /// A flat piece's own diagonal, or an edge with no step.
    Free,
    Bend,
}

fn bytes_of(b: &Borders) -> usize {
    vec_bytes(&b.edges) + vec_bytes(&b.chains) + b.chains.iter().map(|c| vec_bytes(&c.edges)).sum::<usize>()
}

/// How far the corners' rounding may turn two facets from each other (degrees): as the file stores the corners
/// (Mesh::rounding), not the looser bar borders.rs reads by, under which a fine fillet's every bend is lost. A mesh
/// less precise than its file shows it in the fronts' own scatter.
fn turned(mesh: &Mesh, facets: [usize; 2]) -> f64 {
    let [a, b] = facets.map(|t| {
        let side = |k: usize| norm(sub(mesh.corner(t, (k + 1) % 3), mesh.corner(t, k)));
        let height = 2.0 * mesh.areas.get(t).copied().unwrap_or(0.0) / side(0).max(side(1)).max(side(2));
        mesh.rounding.atan2(height).to_degrees()
    });
    a.hypot(b)
}

/// Every edge's reading.
fn readings(mesh: &Mesh, found: &Borders, sides: &[[u32; 3]], watch: &Watch) -> Vec<Reading> {
    // an edge inside a flat piece: its facets turn no more than the rounding may turn them
    let flat = |e: u32| found.edges.get(e as usize).is_some_and(|e| e.bend.abs() <= FLAT * turned(mesh, e.facets));
    watch.map_indices(found.edges.len(), |i| {
        let e = &found.edges[i];
        let mut r = Reading {
            along: [0.0; 3],
            halves: [0.0; 2],
            length: e.length,
            feet: [0.0; 2],
            diagonal: false,
            strips: true,
            bend: e.bend,
            rounding: turned(mesh, e.facets).powi(2),
            flat: flat(i as u32),
            kind: Told::Free,
        };
        if e.bend.abs() > BEND_MAX {
            r.kind = Told::Wall;
            return r;
        }
        let inside = r.flat;
        let along = sub(e.ends[1], e.ends[0]);
        let (mut halves, mut longest) = ([0.0f64; 2], false);
        for k in 0..2 {
            let (f, s) = (e.facets[k], usize::from(e.sides[k]));
            let others = sides.get(f).map_or([NONE; 2], |x| [x[(s + 1) % 3], x[(s + 2) % 3]]);
            let strip = inside || others.iter().any(|&o| flat(o));
            r.strips &= strip;
            let far = mesh.corner(f, (s + 2) % 3);
            longest |= e.ends.iter().all(|&x| norm(sub(far, x)) < e.length);
            // half its height: half a strip's width
            halves[k] = 0.5 * norm(cross(sub(e.ends[0], far), sub(e.ends[1], far))) / e.length;
            r.feet[k] = dot(sub(far, e.ends[0]), along) / e.length;
        }
        let step = halves[0] + halves[1];
        r.diagonal = inside && longest;
        if r.diagonal || !(step.is_finite() && halves[0] > 0.0 && halves[1] > 0.0 && e.length > 0.0) {
            return r;
        }
        (r.along, r.halves) = (scale(along, 1.0 / e.length), halves);
        r.kind = Told::Bend;
        r
    })
}

fn dot3(a: &Row, b: &Row) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// The curvature a front carries: K, a root of its covariance (root x its transpose; with a reading's own variance as the unit of scatter), and the
/// readings' scatter so far.
struct State {
    k: Row,
    root: [Row; 3],
    misses: f64,
    sure: f64,
    /// The curvature its readings show on the whole (degrees per length): what their unevenness is a share of.
    typical: f64,
    /// The most a facet's half of a step counts for.
    cap: f64,
    /// The least variance a curvature is read with: far less than what is not known at first, yet not lost beside it.
    least: f64,
}
/// `State::least`'s share of the variance at first.
const LEAST: f64 = 1e-9;

/// What a front makes of an edge.
struct Judged {
    /// The mismatch (standard deviations), squared.
    miss: f64,
    /// The bend foretold.
    told: f64,
    /// How well the bend was foretold: 1 where K is known, 0 where nothing is known of it.
    sure: f64,
}

impl State {
    /// Nothing known: K may be anything that bends an edge of `step` by up to BEND_MAX.
    fn new(step: f64, typical: f64, cap: f64) -> State {
        let wide = BEND_MAX / step;
        let root = std::array::from_fn(|i| std::array::from_fn(|j| if i == j { wide } else { 0.0 }));
        State { k: [0.0; 3], root, misses: 0.0, sure: 0.0, typical, cap, least: LEAST * wide * wide }
    }
    /// The front's own scatter against what its readings allow (a variance's factor, at least 1).
    fn scatter(&self) -> f64 {
        if self.sure > 0.0 { (self.misses / self.sure).max(1.0) } else { 1.0 }
    }
    fn spread(&self, row: &Row) -> Row {
        let seen: Row = std::array::from_fn(|j| (0..3).map(|i| self.root[i][j] * row[i]).sum());
        std::array::from_fn(|i| dot3(&self.root[i], &seen))
    }
    /// A reading's own variance. Its unevenness is a share of what the front's curvature bends over its step, never of
    /// its own bend: by its own, the edge that bends least, a border's, would be the most trusted of all.
    fn variance(&self, r: &Reading, set: &Settings) -> f64 {
        let uneven = if !r.strips {
            let [across, twist, along] = r.parts(self.cap);
            // along an edge longer than a chord is wide the surface curves the less (`take`)
            let long = (self.cap / r.length).min(1.0);
            self.typical * (set.uneven * across).hypot(set.loose * (twist.abs() * long + along.abs() * long * long))
        } else {
            set.uneven * self.typical * r.step(self.cap)
        };
        // a floor: a thousandth of a degree
        r.rounding + uneven * uneven + 1e-6
    }
    /// `r` against K, `held` the weight K was fitted to it with (its own part is taken out; 0: it was not).
    fn judge(&self, r: &Reading, seen: &Seen, held: f64, set: &Settings) -> Judged {
        let row = &r.row(seen, self.cap);
        let told = dot3(row, &self.k);
        let known = dot3(row, &self.spread(row)).max(0.0);
        let miss = (r.bend - told).powi(2);
        let own = self.variance(r, set);
        if held > 0.0 {
            // K without it foretells told - (bend - told) x part / (1 - part)
            let part = (held * known / own).clamp(0.0, 1.0 - 1e-6);
            let known = known / (1.0 - part);
            let told = told - (r.bend - told) * part / (1.0 - part);
            let miss = miss / ((1.0 - part) * (1.0 - part));
            return Judged { told, miss: miss / ((own + known) * self.scatter()), sure: own / (own + known) };
        }
        Judged { told, miss: miss / ((own + known) * self.scatter()), sure: own / (own + known) }
    }
    /// The curvature across an edge and what the twist and the curvature along it bend there, by K with the edge's own part
    /// taken out (`held` as in `judge`).
    fn curves(&self, r: &Reading, seen: &Seen, held: f64, set: &Settings) -> [f64; 2] {
        let row = r.row(seen, self.cap);
        let mut k = self.k;
        if held > 0.0 {
            let gain = self.spread(&row);
            let own = self.variance(r, set);
            let part = (held * dot3(&row, &gain) / own).clamp(0.0, 1.0 - 1e-6);
            let miss = r.bend - dot3(&row, &self.k);
            for i in 0..3 {
                k[i] -= gain[i] * held / own * miss / (1.0 - part);
            }
        }
        let parts = r.parts(f64::INFINITY);
        [dot3(&seen[0], &k), parts[1] * dot3(&seen[1], &k) + parts[2] * dot3(&seen[2], &k)]
    }
    /// `r` taken into the fit, by `weight` (above 0).
    fn take(&mut self, r: &Reading, seen: &Seen, weight: f64, set: &Settings) {
        let row = &r.row(seen, self.cap);
        self.fit(row, r.bend, self.variance(r, set) / weight, true);
        if !r.strips {
            // the mesher cuts an edge the surface sags off by more than it does off a chord (its width, `cap`): along an
            // edge as long as this one the surface curves by no more than that. The corners alone cannot tell: those of a
            // cylinder in strips one deep lie on a barrel too
            let most = self.typical * (self.cap / r.length).powi(2);
            self.fit(&seen[2], 0.0, (most * most + self.least) / weight, false);
        }
    }
    /// A reading `is` of variance `own`, its row of the fit `row`; `told`: it counts towards the front's scatter.
    fn fit(&mut self, row: &Row, is: f64, own: f64, told: bool) {
        let gain = self.spread(row);
        let all = own + dot3(row, &gain).max(0.0);
        let miss = is - dot3(row, &self.k);
        if told {
            self.misses += own / all * miss * miss / all;
            self.sure += own / all;
        }
        if all <= 0.0 {
            return;
        }
        // the root's own update (Potter's), root root' staying a sum of squares: the covariance less the part explained
        // would lose its sign to rounding beside all that was not known at first
        let seen: Row = std::array::from_fn(|j| (0..3).map(|i| self.root[i][j] * row[i]).sum());
        let share = 1.0 / (all * (1.0 + (own / all).sqrt()));
        for i in 0..3 {
            self.k[i] += gain[i] * miss / all;
            for j in 0..3 {
                self.root[i][j] -= share * gain[i] * seen[j];
            }
        }
    }
}

/// The share of a front a mismatch (squared) lets through.
fn passes(miss: f64, set: &Settings) -> f64 {
    let x = miss / (set.half * set.half);
    1.0 / (1.0 + x * x)
}

/// How far what is foretold is borne out by more than one reading: one alone (sure: a half) by nothing.
fn borne_out(sure: f64) -> f64 {
    (2.0 * sure - 1.0).max(0.0)
}

/// An edge a front met: from which side, how strong the front was, and the weight its reading was taken in with (0:
/// left out).
struct Met {
    edge: u32,
    side: usize,
    strength: f64,
    held: f64,
    seen: Seen,
}

/// An edge ahead of a front, nearest first: how far, which, from which side, and the front's strength behind it (the
/// two lengths as bits: neither is negative, so their bits order as they do).
type Ahead = BinaryHeap<Reverse<(u64, u32, u8, u64)>>;

/// The curvature most of `met`'s readings share: fitted to all, then again with each weighed by how well the others
/// foretell it (ROUNDS times). Leaves each reading's weight in `held`.
fn learned(start: f64, met: &mut [Met], read: &[Reading], set: &Settings, misses: &mut Vec<f64>) -> State {
    misses.clear();
    misses.extend(met.iter().map(|m| read[m.edge as usize].halves).map(|h| h[0].min(h[1])));
    misses.sort_by(f64::total_cmp);
    let usual = misses.get(misses.len() / 2).copied().filter(|&x| x > 0.0);
    let cap = WIDER * usual.unwrap_or(start);
    let shown = |m: &Met| read[m.edge as usize].bend.abs() / read[m.edge as usize].step(cap);
    let sides = met.iter().filter(|m| !read[m.edge as usize].diagonal);
    let typical = sides.clone().map(shown).sum::<f64>() / sides.count().max(1) as f64;
    let fit = |met: &[Met]| {
        let mut state = State::new(start, typical, cap);
        for m in met.iter().filter(|m| m.held > 0.0) {
            state.take(&read[m.edge as usize], &m.seen, m.held, set);
        }
        // the readings' scatter is judged below, the outliers aside
        (state.misses, state.sure) = (0.0, 0.0);
        state
    };
    let mut state = fit(met);
    for _ in 0..ROUNDS {
        misses.clear();
        misses.extend(met.iter().map(|m| state.judge(&read[m.edge as usize], &m.seen, m.held, set).miss));
        let mut sorted = misses.clone();
        sorted.sort_by(f64::total_cmp);
        let middle = sorted.get(sorted.len() / 2).copied().unwrap_or(1.0).max(1.0);
        for (m, miss) in met.iter_mut().zip(misses.iter()) {
            let w = passes(miss / middle, set);
            m.held = if w >= 0.1 { w } else { 0.0 };
        }
        state = fit(met);
    }
    for m in met.iter().filter(|m| m.held > 0.0) {
        let j = state.judge(&read[m.edge as usize], &m.seen, m.held, set);
        state.misses += m.held * j.sure * j.miss;
        state.sure += m.held * j.sure;
    }
    state
}

/// The borders of `mesh`, by fronts from every facet (see the module). Empty once `watch` stops (with its error).
///
/// # Errors
/// [`Error::Cancelled`] or [`Error::OverQuota`] when the watch says to stop.
pub fn find(mesh: &Mesh, watch: &Watch) -> Result<Waves, Error> {
    find_with(mesh, &Settings::default(), watch)
}

/// [`find`], by other settings.
///
/// # Errors
/// As [`find`].
pub fn find_with(mesh: &Mesh, set: &Settings, watch: &Watch) -> Result<Waves, Error> {
    let found = borders::find(mesh, watch)?;
    let mut charge = watch.charge("the fronts");
    let base = bytes_of(&found);
    // each facet's edges
    let mut sides = vec![[NONE; 3]; mesh.count];
    for (i, e) in watch.watched(found.edges.iter()).enumerate() {
        for k in 0..2 {
            if let Some(slot) = sides.get_mut(e.facets[k]).and_then(|s| s.get_mut(usize::from(e.sides[k]))) {
                *slot = i as u32;
            }
        }
    }
    watch.check()?;
    let read = readings(mesh, &found, &sides, watch);
    watch.check()?;
    charge.set(base + vec_bytes(&sides) + vec_bytes(&read));
    let flat = watch.map(&read, |r| r.flat);
    watch.check()?;
    let mut walls: Vec<bool> = Vec::new();
    let mut round = 1;
    loop {
        let (arrived, stopped, curved, fronts) = votes(mesh, &found, &sides, &read, &walls, set, watch, &mut charge)?;
        let angle = watch.map_indices(read.len(), |i| joined(&read[i], arrived[i], curved[i], set));
        watch.check()?;
        drop(curved);
        let out = filtered(&found, &flat, &arrived, &stopped, &angle, fronts, set, watch, &mut charge)?;
        if round >= set.rounds {
            return Ok(out);
        }
        // the borders found are walls to the next round's fronts: one begun on a plane learns no fillet's curvature then
        round += 1;
        walls = watch.map(&out.edges, |e| e.class == Class::Stopped);
        watch.check()?;
    }
}

type Votes = Vec<[f64; 2]>;
/// The curvature the fronts foretold across each edge, by side: its sum and its square's, and the sum of what the twist and the
/// curvature along the edge bend there, by the votes' weights.
type Curved = Vec<[[f64; 3]; 2]>;

/// The fronts' votes on every edge, by side: the weight arriving, and stopped. No front crosses an edge of `walls`, nor
/// learns from it, but those reaching it still vote.
#[allow(clippy::too_many_arguments)] // the mesh's edges and what is known of each, each an array of its own
fn votes(
    mesh: &Mesh,
    found: &Borders,
    sides: &[[u32; 3]],
    read: &[Reading],
    walls: &[bool],
    set: &Settings,
    watch: &Watch,
    charge: &mut Charge,
) -> Result<(Votes, Votes, Curved, usize), Error> {
    let (n, ne) = (mesh.count, read.len());
    let mut arrived = vec![[0.0f64; 2]; ne];
    let mut stopped = vec![[0.0f64; 2]; ne];
    let mut curved = vec![[[0.0f64; 3]; 2]; ne];
    // the pass (two a front) that last took each facet and met each edge, and where the first pass put the edge
    let mut of_facet = vec![NONE; n];
    let mut of_edge = vec![NONE; ne];
    let mut at_first = vec![0u32; ne];
    // the frame's first direction on each facet the pass took
    let mut frames = vec![[0.0f64; 3]; n];
    let normal = |f: usize| mesh.normals.get(f).copied().unwrap_or([0.0; 3]);
    charge.set(
        bytes_of(found)
            + std::mem::size_of_val(sides)
            + std::mem::size_of_val(read)
            + vec_bytes(&arrived)
            + vec_bytes(&stopped)
            + vec_bytes(&curved)
            + vec_bytes(&of_facet)
            + vec_bytes(&of_edge)
            + vec_bytes(&at_first)
            + vec_bytes(&frames),
    );
    watch.check()?;
    let mut ahead: Ahead = BinaryHeap::new();
    let (mut first, mut met, mut misses): (Vec<Met>, Vec<Met>, Vec<f64>) = (Vec::new(), Vec::new(), Vec::new());
    let mut fronts = 0;
    // the edges of facet `f` the pass has not met, ahead of it
    let push = |f: usize, pass: u32, far: f64, strength: f64, ahead: &mut Ahead, of_edge: &[u32]| {
        for &e in sides.get(f).into_iter().flatten() {
            let Some(edge) = found.edges.get(e as usize) else { continue };
            if of_edge.get(e as usize).is_none_or(|&x| x == pass) {
                continue;
            }
            let side = u8::from(edge.facets[0] != f);
            let (Some(&a), Some(&b)) = (mesh.centroids.get(edge.facets[0]), mesh.centroids.get(edge.facets[1])) else { continue };
            ahead.push(Reverse(((far + norm(sub(a, b))).to_bits(), e, side, strength.to_bits())));
        }
    };
    let edge_along = |e: u32| found.edges.get(e as usize).map_or([0.0; 3], |e| normalize(sub(e.ends[1], e.ends[0])));
    for seed in watch.indices(n) {
        if mesh.degenerate.get(seed).copied().unwrap_or(true) {
            continue;
        }
        let near = sides[seed].iter().filter_map(|&e| read.get(e as usize)).filter(|r| r.kind == Told::Bend);
        let step = near.map(|r| r.step(f64::INFINITY)).fold(f64::INFINITY, f64::min);
        let step = if step.is_finite() { step } else { mesh.median_size.max(f64::MIN_POSITIVE) };
        fronts += 1;
        // any direction in the facet
        frames[seed] = normalize(sub(mesh.corner(seed, 1), mesh.corner(seed, 0)));
        // the first look: every edge but the creases gone through
        let pass = 2 * seed as u32;
        ahead.clear();
        first.clear();
        let mut taken = 1;
        // the sags of the edges it learns from: their logarithms' sum, and how many
        let mut sags = (0.0, 0.0);
        of_facet[seed] = pass;
        push(seed, pass, 0.0, 1.0, &mut ahead, &of_edge);
        while let Some(Reverse((far, e, side, _))) = ahead.pop() {
            let (i, side) = (e as usize, usize::from(side));
            if of_edge[i] == pass {
                continue;
            }
            of_edge[i] = pass;
            let from = found.edges[i].facets[side];
            if read[i].kind == Told::Wall || walls.get(i) == Some(&true) {
                continue;
            }
            if read[i].kind == Told::Bend && !read[i].flat {
                // a facet as long as this one is wide, on a face that bends so, would stand off it far more than its fellows
                // do: the mesher would have cut it. It is another face's, and its bend no curvature of this one
                let sag = (read[i].step(f64::INFINITY) * read[i].bend.abs()).ln();
                if sags.1 > 0.0 && sag > sags.0 / sags.1 + SAG.ln() {
                    of_edge[i] = NONE;
                    continue;
                }
                sags = (sags.0 + sag, sags.1 + 1.0);
            }
            if read[i].kind == Told::Bend {
                at_first[i] = first.len() as u32;
                let seen = read[i].seen(normal(from), frames[from]);
                first.push(Met { edge: e, side, strength: 1.0, held: 1.0, seen });
            }
            let next = found.edges[i].facets[1 - side];
            if taken < set.first && of_facet.get(next).is_some_and(|&x| x != pass) {
                of_facet[next] = pass;
                frames[next] = carried(frames[from], edge_along(e), normal(from), normal(next));
                taken += 1;
                push(next, pass, f64::from_bits(far), 1.0, &mut ahead, &of_edge);
            }
        }
        let mut state = learned(step, &mut first, read, set, &mut misses);
        // then the front, stopped where what it knows is not borne out
        let pass = pass + 1;
        ahead.clear();
        met.clear();
        let mut taken = 1;
        of_facet[seed] = pass;
        push(seed, pass, 0.0, 1.0, &mut ahead, &of_edge);
        while let Some(Reverse((far, e, side, strength))) = ahead.pop() {
            let (i, side) = (e as usize, usize::from(side));
            if of_edge[i] == pass {
                continue;
            }
            let looked = of_edge[i] == pass - 1;
            of_edge[i] = pass;
            let (r, strength) = (&read[i], f64::from_bits(strength));
            let from = found.edges[i].facets[side];
            let left = match r.kind {
                Told::Wall => continue,
                Told::Free => strength,
                Told::Bend => {
                    // an edge the first look read is seen in that look's frame
                    let before = first.get(at_first[i] as usize).filter(|_| looked);
                    let (held, seen) = before.map_or_else(|| (0.0, r.seen(normal(from), frames[from])), |m| (m.held, m.seen));
                    let j = state.judge(r, &seen, held, set);
                    let through = if walls.get(i) == Some(&true) {
                        0.0
                    } else if r.flat {
                        // one flat piece parts no faces
                        1.0
                    } else if borne_out(j.sure) <= 0.0 {
                        // it saw nothing of how the surface bends this way: past a strip's end lies any face at all
                        0.0
                    } else {
                        1.0 - (1.0 - passes(j.miss, set)) * borne_out(j.sure)
                    };
                    let left = strength * through;
                    let held = if !looked && left >= set.least {
                        state.take(r, &seen, through, set);
                        through
                    } else {
                        held
                    };
                    met.push(Met { edge: e, side, strength, held, seen });
                    left
                }
            };
            let next = found.edges[i].facets[1 - side];
            if left >= set.least && taken < set.reach && of_facet.get(next).is_some_and(|&x| x != pass) {
                of_facet[next] = pass;
                frames[next] = carried(frames[from], edge_along(e), normal(from), normal(next));
                taken += 1;
                push(next, pass, f64::from_bits(far), left, &mut ahead, &of_edge);
            }
        }
        let clean = 1.0 / state.scatter();
        for m in &met {
            let i = m.edge as usize;
            let j = state.judge(&read[i], &m.seen, m.held, set);
            let weight = m.strength * borne_out(j.sure) * clean;
            if weight.is_finite() && j.miss.is_finite() {
                arrived[i][m.side] += weight;
                stopped[i][m.side] += weight * (1.0 - passes(j.miss, set));
                let [k, rest] = if !read[i].strips { state.curves(&read[i], &m.seen, m.held, set) } else { [j.told / read[i].step(state.cap), 0.0] };
                let sum = &mut curved[i][m.side];
                *sum = [sum[0] + weight * k, sum[1] + weight * k * k, sum[2] + weight * rest];
            }
        }
        // a pass meets at most three edges a facet
        if watch.ticks(first.len() + met.len()) {
            break;
        }
    }
    watch.check()?;
    Ok((arrived, stopped, curved, fronts))
}

/// The angle between the two faces at an edge, were it a border: its bend less what each side's own curvature turns over
/// its own half of the step (none where they meet smoothly), and how far that may be off. A facet far wider than the
/// other may be a plane's, whatever curvature the fronts from it brought (begun on a plane with no edge inside it, they
/// know only what lies past its borders): of the two readings, flat or curved, the one that explains the bend better.
/// Any other side no front knew is unknown.
fn joined(r: &Reading, arrived: [f64; 2], curved: [[f64; 3]; 2], set: &Settings) -> Option<[f64; 2]> {
    if r.kind != Told::Bend {
        return None;
    }
    let share = set.uneven;
    // each side's turn over its half, and its variance
    let side = |k: usize| -> [Option<(f64, f64)>; 2] {
        let known = (arrived[k] >= set.told).then(|| {
            let mean = curved[k][0] / arrived[k];
            let spread = (curved[k][1] / arrived[k] - mean * mean).max(0.0);
            (mean * r.halves[k], ((share * mean).powi(2) + spread) * r.halves[k] * r.halves[k])
        });
        [known, (r.halves[k] >= WIDER * r.halves[1 - k]).then_some((0.0, 0.0))]
    };
    // two faces that meet smoothly bend and twist alike along the line they meet in: that part is the better informed side's
    let better = usize::from(arrived[1] > arrived[0]);
    let rest = if arrived[better] >= set.told { curved[better][2] / arrived[better] } else { 0.0 };
    let mut best: Option<[f64; 2]> = None;
    for a in side(0).into_iter().flatten() {
        for b in side(1).into_iter().flatten() {
            let x = [r.bend - rest - a.0 - b.0, (r.rounding + 1e-6 + a.1 + b.1).sqrt()];
            if x.iter().all(|x| x.is_finite()) && best.is_none_or(|y| (x[0] / x[1]).abs() < (y[0] / y[1]).abs()) {
                best = Some(x);
            }
        }
    }
    best
}

/// Whether an angle runs steadily along a chain's `edges`: past what it may be off, and scattering little beside itself.
fn steady(angles: &mut [(f64, f64)]) -> bool {
    if angles.len() < borders::LEAST_EDGES {
        return false;
    }
    angles.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (middle, low, high) = (angles[angles.len() / 2].0, angles[angles.len() / 4].0, angles[angles.len() * 3 / 4].0);
    let mut off: Vec<f64> = angles.iter().map(|a| a.1).collect();
    off.sort_by(f64::total_cmp);
    middle.abs() > STEADY * off[off.len() / 2] && middle.abs() > STEADY * (high - low)
}

/// The edges with their votes, smoothed along the chains and told borders or not (see the module).
#[allow(clippy::too_many_arguments)] // the fronts' votes and what they were cast on, each an array of its own
fn filtered(
    found: &Borders,
    flat: &[bool],
    arrived: &[[f64; 2]],
    stopped: &[[f64; 2]],
    angle: &[Option<[f64; 2]>],
    fronts: usize,
    set: &Settings,
    watch: &Watch,
    charge: &mut Charge,
) -> Result<Waves, Error> {
    let mut edges: Vec<Edge> = watch
        .watched(found.edges.iter().enumerate())
        .map(|(i, e)| Edge {
            facets: e.facets,
            ends: e.ends,
            length: e.length,
            bend: e.bend,
            arrived: arrived[i],
            stopped: stopped[i],
            angle: angle.get(i).copied().flatten(),
            score: None,
            class: match flat.get(i) {
                _ if e.bend.abs() > BEND_MAX => Class::Crease,
                Some(true) => Class::Inside,
                _ => Class::Untold,
            },
        })
        .collect();
    charge.set(bytes_of(found) + 2 * std::mem::size_of_val(arrived) + vec_bytes(&edges));
    watch.check()?;
    // the share stopped: the side the more weight arrived from tells, the better informed
    let stops = |e: &Edge| {
        let k = usize::from(e.arrived[1] > e.arrived[0]);
        (e.arrived[k] >= set.told).then(|| e.stopped[k] / e.arrived[k])
    };
    // both sides know their surface well, and both say it ends
    let shut = |e: &Edge| (0..2).all(|k| e.arrived[k] >= WELL && e.stopped[k] >= set.starts * e.arrived[k]);
    let own = |e: &Edge| {
        // a bend neither one face nor a smooth join explains
        // where a side is unknown its facet may curve by anything: the angle left is no evidence against a border
        let knows = e.arrived.iter().all(|&x| x >= set.told);
        let odd = e.angle.filter(|_| set.join && knows).map_or(1.0, |[a, off]| passes((a / off).powi(2), set));
        Some(stops(e)? * odd)
    };
    for c in watch.watched(found.chains.iter()) {
        let list = &c.edges;
        if set.steady {
            // the angles where the fronts were stopped from every side that knew anything: a cylinder cut in slanting
            // triangles bends off its mean curvature as steadily as a crease does, and its fronts, which know it, pass
            let mut angles: Vec<(f64, f64)> = Vec::with_capacity(list.len());
            angles.extend(watch.watched(list).filter_map(|&i| {
                let e = edges.get(i)?;
                let share = |k: usize| (e.arrived[k] >= set.told).then(|| e.stopped[k] / e.arrived[k]);
                let sides = [share(0), share(1)];
                let shut = sides.iter().flatten().all(|&x| x >= set.starts) && sides.iter().any(Option::is_some);
                e.angle.filter(|_| shut).map(|[a, off]| (a, off))
            }));
            if 2 * angles.len() > list.len() && steady(&mut angles) {
                for &i in watch.watched(list) {
                    if let Some(e) = edges.get_mut(i).filter(|e| e.class != Class::Crease) {
                        (e.class, e.score) = (Class::Stopped, Some(1.0));
                    }
                }
                continue;
            }
        }
        // each edge's score, by length with its neighbours' along the chain
        for (at, &i) in watch.watched(list.iter()).enumerate() {
            let (mut sum, mut long) = (0.0, 0.0);
            for &j in &list[at.saturating_sub(1)..(at + 2).min(list.len())] {
                if let Some(x) = edges.get(j).and_then(own) {
                    sum += x * edges[j].length;
                    long += edges[j].length;
                }
            }
            if let Some(e) = edges.get_mut(i)
                && e.class != Class::Crease
                && long > 0.0
            {
                e.score = Some(if flat.get(i) == Some(&true) && !shut(e) { 0.0 } else { sum / long });
                e.class = Class::Inside;
            }
        }
        if watch.stopped() {
            break;
        }
        // the stretches scoring STAYS all along, borders where they reach STARTS
        let mut from = 0;
        while from < list.len() {
            let score = |at: usize| list.get(at).and_then(|&i| edges.get(i)).and_then(|e| e.score).unwrap_or(0.0);
            let mut to = from;
            let mut most = 0.0f64;
            while to < list.len() && score(to) >= set.stays {
                most = most.max(score(to));
                to += 1;
            }
            if watch.ticks(to - from + 1) {
                break;
            }
            if most >= set.starts {
                for &i in &list[from..to] {
                    if let Some(e) = edges.get_mut(i) {
                        e.class = Class::Stopped;
                    }
                }
            }
            from = to + 1;
        }
    }
    watch.check()?;
    Ok(Waves { edges, fronts })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sheet of strips one deep: a plane `wide`, a quarter fillet of radius 5 in `chords`, a plane; and each join's x, z.
    fn sheet(wide: f64, chords: usize) -> (Mesh, [[f64; 2]; 2]) {
        let mut line = vec![[-wide, 0.0], [0.0, 0.0]];
        line.extend((1..=chords).map(|i| {
            let a = std::f64::consts::FRAC_PI_2 * i as f64 / chords as f64;
            [5.0 * a.sin(), 5.0 - 5.0 * a.cos()]
        }));
        line.push([5.0, 5.0 + wide]);
        let mut flat = Vec::new();
        for w in line.windows(2) {
            let [a, b] = [w[0], w[1]];
            let p = |q: [f64; 2], y: f64| [q[0], y, q[1]];
            for tri in [[p(a, 0.0), p(b, 0.0), p(b, 20.0)], [p(a, 0.0), p(b, 20.0), p(a, 20.0)]] {
                flat.extend(tri.into_iter().flatten());
            }
        }
        (Mesh::new(flat).unwrap(), [[0.0, 0.0], [5.0, 5.0]])
    }

    #[test]
    fn the_joins_of_a_fillet_stop_the_fronts_and_nothing_else_does() {
        for wide in [3.0, 30.0] {
            for chords in [6, 8, 16, 32] {
                let (m, joins) = sheet(wide, chords);
                for e in find(&m, &Watch::none()).unwrap().edges {
                    let at = |j: [f64; 2]| e.ends.iter().all(|p| (p[0] - j[0]).hypot(p[2] - j[1]) < 1e-6);
                    let join = joins.into_iter().any(at);
                    assert_eq!(e.class == Class::Stopped, join, "{chords} chords beside {wide}: {e:?}");
                }
            }
        }
    }

    /// Strips one deep in `rows`, each point of `line` (x, z) the start of the next.
    fn strips(line: &[[f64; 2]], rows: usize) -> Mesh {
        let mut flat = Vec::new();
        for w in line.windows(2) {
            for j in 0..rows {
                let (a, b) = (3.0 * j as f64, 3.0 * (j + 1) as f64);
                let p = |k: usize, y: f64| [w[k][0], y, w[k][1]];
                for tri in [[p(0, a), p(1, a), p(1, b)], [p(0, a), p(1, b), p(0, b)]] {
                    flat.extend(tri.into_iter().flatten());
                }
            }
        }
        Mesh::new(flat).unwrap()
    }

    #[test]
    fn a_steady_angle_is_a_crease_only_where_the_fronts_stop() {
        // a cylinder in staggered rows, no quad of it flat: no border
        for (slant, tall) in [(0.2, 3.0), (0.3, 3.0), (0.4, 3.0), (0.3, 1.0), (0.4, 1.0), (0.3, 9.0), (0.4, 9.0)] {
            let mut flat = Vec::new();
            let p = |i: f64, j: usize| {
                let a = (4.0 * (i + slant * j as f64)).to_radians();
                [10.0 * a.cos(), tall * j as f64, 10.0 * a.sin()]
            };
            for j in 0..12 {
                for i in 0..40 {
                    let (a, b) = (f64::from(i), f64::from(i + 1));
                    for tri in [[p(a, j), p(b, j), p(a, j + 1)], [p(b, j), p(b, j + 1), p(a, j + 1)]] {
                        flat.extend(tri.into_iter().flatten());
                    }
                }
            }
            let found = find(&Mesh::new(flat).unwrap(), &Watch::none()).unwrap();
            let wrong = found.edges.iter().filter(|e| e.class == Class::Stopped).count();
            assert_eq!(wrong, 0, "of {} edges, slant {slant}, rows {tall} tall", found.edges.len());
        }
        // two of the cylinder's arcs meeting at 12 degrees more than a chord's 4: a crease there alone
        let (mut p, mut to, mut line) = ([0.0f64, 0.0], 0.0f64, vec![[0.0, 0.0]]);
        for i in 0..24 {
            to += if i == 12 { 16.0f64 } else { 4.0 }.to_radians();
            p = [p[0] + to.cos(), p[1] + to.sin()];
            line.push(p);
        }
        let at = line[12];
        for e in find(&strips(&line, 5), &Watch::none()).unwrap().edges {
            let there = e.ends.iter().all(|q| (q[0] - at[0]).hypot(q[2] - at[1]) < 1e-9);
            assert_eq!(e.class == Class::Stopped, there, "{e:?}");
        }
    }

    #[test]
    fn a_cylinders_narrow_chord_is_no_border() {
        // chords of 5 degrees, one of them cut in two at a fifth of its width
        let mut angles: Vec<f64> = (0..=24).map(|i| 5.0 * f64::from(i)).collect();
        angles.insert(13, 61.0);
        let mut flat = Vec::new();
        for w in angles.windows(2) {
            let p = |a: f64, y: f64| [10.0 * a.to_radians().cos(), y, 10.0 * a.to_radians().sin()];
            for tri in [[p(w[0], 0.0), p(w[1], 0.0), p(w[1], 20.0)], [p(w[0], 0.0), p(w[1], 20.0), p(w[0], 20.0)]] {
                flat.extend(tri.into_iter().flatten());
            }
        }
        let m = Mesh::new(flat).unwrap();
        for e in find(&m, &Watch::none()).unwrap().edges {
            assert_eq!(e.class, Class::Inside, "{e:?}");
        }
    }

    #[test]
    fn four_corners_read_the_curvature_whatever_the_triangles() {
        // a cylinder of radius 10 round y: K is 1/10 across, 0 along; two facets of any shape on it
        let on = |a: f64, y: f64| [10.0 * a.sin(), y, 10.0 * a.cos()];
        for (a, b, c, d) in [
            ([0.0, 0.0], [0.02, 1.0], [-0.03, 0.7], [0.05, 0.1]),
            ([0.01, 0.0], [-0.03, 0.4], [-0.05, -0.3], [0.04, 0.5]),
            ([0.0, 0.0], [0.05, 0.3], [0.01, 0.6], [0.04, -0.4]),
        ] {
            let [a, b, c, d] = [a, b, c, d].map(|p: [f64; 2]| on(p[0], p[1]));
            let m = Mesh::new([b, a, d, c, a, b].into_iter().flatten().collect()).unwrap();
            let found = borders::find(&m, &Watch::none()).unwrap();
            let mut sides = vec![[NONE; 3]; 2];
            for k in 0..2 {
                sides[found.edges[0].facets[k]][usize::from(found.edges[0].sides[k])] = 0;
            }
            let r = readings(&m, &found, &sides, &Watch::none())[0];
            assert!(!r.strips);
            let normal = m.normals[found.edges[0].facets[0]];
            // the frame's second direction along the axis: K is its first entry
            let row = r.row(&r.seen(normal, normalize(cross([0.0, 1.0, 0.0], normal))), f64::INFINITY);
            let told = row[0] * 0.1f64.to_degrees();
            assert!((told - r.bend).abs() < 0.01 * r.bend.abs(), "told {told}, bends {}", r.bend);
        }
    }

    /// A reading of an edge between slanting facets: its length, its facets' heights, where their far corners lie.
    fn slanting(length: f64, heights: [f64; 2], feet: [f64; 2]) -> Reading {
        Reading {
            along: [0.0, 1.0, 0.0],
            halves: heights.map(|h| 0.5 * h),
            length,
            feet,
            diagonal: false,
            strips: false,
            bend: 0.0,
            rounding: 0.0,
            flat: false,
            kind: Told::Bend,
        }
    }

    #[test]
    fn a_long_edge_beside_a_narrow_chord_still_surprises() {
        // chords 1 wide and 1000 long beside a plane 100 wide; a front that knows them bends 3 degrees a chord
        let state = State::new(1.0, 3.0, 1.0);
        let r = slanting(1000.0, [1.0, 100.0], [1000.0, 0.0]);
        let off = state.variance(&r, &Settings::default()).sqrt();
        assert!(off < 1.5, "may be off by {off} degrees");
    }

    #[test]
    fn a_front_on_flat_ground_stays_finite() {
        // no curvature seen, then long edges beside narrow facets, whose bends hang on the curvature along them
        let set = Settings::default();
        let mut state = State::new(1e-5, 0.0, 1e-3);
        for i in 0..40 {
            let r = slanting(0.65, [1e-5, 1e-2], [0.65 * f64::from(i % 3) / 2.0, 0.3]);
            let turn = 0.3 * f64::from(i);
            let seen = r.seen([0.0, 0.0, 1.0], [turn.cos(), turn.sin(), 0.0]);
            state.take(&r, &seen, 1.0, &set);
            assert!(state.root.iter().flatten().all(|x| x.is_finite()), "after {i}: {:?}", state.root);
            assert!(state.k.iter().all(|k| k.abs() < 1.0), "after {i}: {:?}", state.k);
        }
    }

    /// A plane, a quarter round of radius 1 in `chords` and a plane down, run `long` along, round a mitred corner of `angle`
    /// degrees and on for as long, two facets a strip; and its strips. Past each chord's far end lies another face, met over
    /// an edge as short as the chord is wide.
    fn mitred(chords: usize, angle: f64, long: f64) -> (Mesh, usize) {
        let mut profile = vec![[-40.0, 0.0]];
        profile.extend((0..=chords).map(|k| (k as f64 / chords as f64 * std::f64::consts::FRAC_PI_2).sin_cos()).map(|(s, c)| [s, c - 1.0]));
        profile.push([1.0, -40.0]);
        let turn = angle.to_radians();
        let half = 0.5 * turn;
        // each row's middle, and the way across it (longer at the mitre)
        let rows =
            [([0.0, -long], [1.0, 0.0]), ([0.0, 0.0], [1.0, -half.tan()]), ([long * turn.sin(), long * turn.cos()], [turn.cos(), -turn.sin()])];
        let at = |r: usize, k: usize| {
            let ((c, across), [u, z]) = (rows[r], profile[k]);
            [c[0] + u * across[0], c[1] + u * across[1], z]
        };
        let mut corners = Vec::new();
        for r in 0..2 {
            for k in 0..profile.len() - 1 {
                let [a, b, c, d] = [at(r, k), at(r, k + 1), at(r + 1, k + 1), at(r + 1, k)];
                corners.extend([a, b, c, a, c, d].into_iter().flatten());
            }
        }
        (Mesh::new(corners).unwrap(), profile.len() - 1)
    }

    #[test]
    fn the_joins_of_a_fillet_are_found_round_a_corner() {
        for chords in [16, 32] {
            for angle in [15.0, 25.0, 45.0] {
                let (m, strips) = mitred(chords, angle, 300.0);
                let found = find(&m, &Watch::none()).unwrap();
                let mut joins = 0;
                for e in found.edges.iter().filter(|e| e.length > 270.0) {
                    // facets come two a strip, the planes the first strip and the last
                    let [f, g] = e.facets.map(|f| f / 2 % strips);
                    let border = f.abs_diff(g) == 1 && [f, g].iter().any(|&x| x == 0 || x == strips - 1);
                    assert_eq!(e.class.border(), border, "{chords} chords, {angle} degrees, strips {f} and {g}: {e:?}");
                    joins += usize::from(border);
                }
                assert_eq!(joins, 4);
            }
        }
    }

    /// A line of points in x and z drawn along y by `long`, two facets a strip.
    fn drawn(line: &[[f64; 2]], long: f64) -> Mesh {
        let at = |k: usize, y: f64| [line[k][0], y, line[k][1]];
        let strip = |k: usize| {
            let [a, b, c, d] = [at(k, 0.0), at(k + 1, 0.0), at(k + 1, long), at(k, long)];
            [a, b, c, a, c, d]
        };
        Mesh::new((0..line.len() - 1).flat_map(strip).flatten().collect()).unwrap()
    }

    /// Chords of length 1 set off one after another, each turning from the one before by the next of `turns` (degrees).
    fn chords(turns: &[f64]) -> Vec<[f64; 2]> {
        let (mut line, mut way) = (vec![[0.0, 0.0], [1.0, 0.0]], 0.0f64);
        for t in turns {
            way += t.to_radians();
            let [x, z] = line[line.len() - 1];
            line.push([x + way.cos(), z - way.sin()]);
        }
        line
    }

    #[test]
    fn opposite_curves_that_meet_in_one_plane_part_there() {
        // twelve chords of one curve, then twelve turning the other way: the last of the one and the first of the other lie
        // in one plane
        let mut turns = vec![4.0; 11];
        turns.push(0.0);
        turns.extend([-4.0; 11]);
        let m = drawn(&chords(&turns), 30.0);
        let found = find(&m, &Watch::none()).unwrap();
        for e in found.edges.iter().filter(|e| e.facets[0] / 2 != e.facets[1] / 2) {
            let strip = e.facets[0].min(e.facets[1]) / 2;
            assert_eq!(e.class.border(), strip == 11, "after strip {strip}: {e:?}");
        }
    }

    #[test]
    fn an_empty_mesh_has_no_borders() {
        assert!(find(&Mesh::new(Vec::new()).unwrap(), &Watch::none()).unwrap().edges.is_empty());
    }
}
