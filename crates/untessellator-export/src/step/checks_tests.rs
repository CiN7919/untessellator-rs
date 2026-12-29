//! Each kind of defect `check` names, on a small hand-made STEP text: one model that has it, one that does not.

use super::super::read::read;
use super::{Checks, DefectKind, check_at};
use std::collections::HashMap;
use untessellator_core::geom::{V3, add, cross, normalize, scale, sub};

/// STEP text written a record at a time.
#[derive(Default)]
struct W {
    s: String,
    n: u64,
}

impl W {
    fn rec(&mut self, body: String) -> u64 {
        self.n += 1;
        self.s += &format!("#{}={};\n", self.n, body);
        self.n
    }

    fn point(&mut self, p: V3) -> u64 {
        self.rec(format!("CARTESIAN_POINT('',({:.12},{:.12},{:.12}))", p[0], p[1], p[2]))
    }

    fn dir(&mut self, d: V3) -> u64 {
        let d = normalize(d);
        self.rec(format!("DIRECTION('',({:.15},{:.15},{:.15}))", d[0], d[1], d[2]))
    }

    fn frame(&mut self, o: V3, z: V3, x: V3) -> u64 {
        let (o, z, x) = (self.point(o), self.dir(z), self.dir(x));
        self.rec(format!("AXIS2_PLACEMENT_3D('',#{o},#{z},#{x})"))
    }

    fn vertex(&mut self, p: V3) -> u64 {
        let p = self.point(p);
        self.rec(format!("VERTEX_POINT('',#{p})"))
    }

    /// A straight edge from vertex `a` at `pa` to `b` at `pb`.
    fn line(&mut self, a: u64, pa: V3, b: u64, pb: V3) -> u64 {
        let (o, d) = (self.point(pa), self.dir(sub(pb, pa)));
        let v = self.rec(format!("VECTOR('',#{d},1.)"));
        let l = self.rec(format!("LINE('',#{o},#{v})"));
        self.rec(format!("EDGE_CURVE('',#{a},#{b},#{l},.T.)"))
    }

    /// An edge from `a` to `b` anticlockwise round `z` on the circle of radius `r` about `o` (from `a` back to it:
    /// the whole circle).
    fn arc(&mut self, a: u64, b: u64, o: V3, z: V3, x: V3, r: f64) -> u64 {
        let f = self.frame(o, z, x);
        let c = self.rec(format!("CIRCLE('',#{f},{r:.12})"));
        self.rec(format!("EDGE_CURVE('',#{a},#{b},#{c},.T.)"))
    }

    /// An edge from `a` to `b` on the cubic Bézier curve of four control points.
    fn bezier(&mut self, a: u64, b: u64, cps: [V3; 4]) -> u64 {
        let ids: Vec<String> = cps.iter().map(|&p| format!("#{}", self.point(p))).collect();
        let c = self.rec(format!("B_SPLINE_CURVE_WITH_KNOTS('',3,({}),.UNSPECIFIED.,.F.,.F.,(4,4),(0.,1.),.UNSPECIFIED.)", ids.join(",")));
        self.rec(format!("EDGE_CURVE('',#{a},#{b},#{c},.T.)"))
    }

    fn plane(&mut self, o: V3, z: V3, x: V3) -> u64 {
        let f = self.frame(o, z, x);
        self.rec(format!("PLANE('',#{f})"))
    }

    /// A loop of edges, each forward or not, as a bound that keeps the loop's direction or turns it.
    fn bound(&mut self, uses: &[(u64, bool)], keep: bool) -> u64 {
        let ids: Vec<String> = uses
            .iter()
            .map(|&(e, fwd)| format!("#{}", self.rec(format!("ORIENTED_EDGE('',*,*,#{e},{})", if fwd { ".T." } else { ".F." }))))
            .collect();
        let l = self.rec(format!("EDGE_LOOP('',({}))", ids.join(",")));
        self.rec(format!("FACE_BOUND('',#{l},{})", if keep { ".T." } else { ".F." }))
    }

    fn vertex_bound(&mut self, v: u64) -> u64 {
        let l = self.rec(format!("VERTEX_LOOP('',#{v})"));
        self.rec(format!("FACE_BOUND('',#{l},.T.)"))
    }

    fn face(&mut self, surface: u64, bounds: &[u64], same: bool) -> u64 {
        let ids: Vec<String> = bounds.iter().map(|b| format!("#{b}")).collect();
        self.rec(format!("ADVANCED_FACE('',({}),#{surface},{})", ids.join(","), if same { ".T." } else { ".F." }))
    }

    /// The faces as one solid's one shell, and the whole file.
    fn solid(self, faces: &[u64]) -> String {
        self.solids(&[faces.to_vec()])
    }

    /// Each list of faces as a solid of its own, of one shell, and the whole file.
    fn solids(mut self, bodies: &[Vec<u64>]) -> String {
        for faces in bodies {
            let ids: Vec<String> = faces.iter().map(|f| format!("#{f}")).collect();
            let sh = self.rec(format!("CLOSED_SHELL('',({}))", ids.join(",")));
            self.rec(format!("MANIFOLD_SOLID_BREP('',#{sh})"));
        }
        format!("ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n{}ENDSEC;\nEND-ISO-10303-21;\n", self.s)
    }
}

/// What a solid of flat faces is changed by, from the sound one.
#[derive(Default)]
struct Odd {
    /// Where the vertices are written, where not at the points the planes go through.
    moved: Vec<(usize, V3)>,
    /// A face whose bound is turned round.
    turned: Option<usize>,
    /// A face left out.
    dropped: Option<usize>,
    /// An edge (between two points) given as a record for each face that uses it.
    doubled: Option<(usize, usize)>,
    /// An edge given as a Bézier curve, its two inner control points at these shares of the way along it.
    bezier: Option<((usize, usize), [f64; 2])>,
    /// A face whose plane is moved along its normal.
    shifted: Option<(usize, f64)>,
    /// An edge given a second record, which the faces from this one on use.
    second: Option<((usize, usize), usize)>,
}

/// A solid of flat faces into `w`: `pts`, and each face as its points in turn, anticlockwise seen from outside (the
/// first three not in a line: its plane is theirs). The faces' records.
fn flat(w: &mut W, pts: &[V3], faces: &[&[usize]], odd: &Odd) -> Vec<u64> {
    let at = |i: usize| odd.moved.iter().find(|m| m.0 == i).map_or(pts[i], |m| m.1);
    let vs: Vec<u64> = (0..pts.len()).map(|i| w.vertex(at(i))).collect();
    let mut edges: HashMap<(usize, usize, bool), u64> = HashMap::new();
    let mut out = Vec::new();
    for (fi, f) in faces.iter().enumerate() {
        if odd.dropped == Some(fi) {
            continue;
        }
        let mut uses = Vec::new();
        for k in 0..f.len() {
            let (a, b) = (f[k], f[(k + 1) % f.len()]);
            let key = (a.min(b), a.max(b));
            let make = |w: &mut W| match odd.bezier {
                Some((e, [s, t])) if e == key => {
                    let (p, q) = (at(key.0), at(key.1));
                    let on = |x: f64| add(p, scale(sub(q, p), x));
                    w.bezier(vs[key.0], vs[key.1], [p, on(s), on(t), q])
                }
                _ => w.line(vs[key.0], at(key.0), vs[key.1], at(key.1)),
            };
            let again = odd.second.is_some_and(|(e, from)| e == key && fi >= from);
            let e = if odd.doubled == Some(key) { make(w) } else { *edges.entry((key.0, key.1, again)).or_insert_with(|| make(w)) };
            uses.push((e, a < b));
        }
        let n = normalize(cross(sub(pts[f[1]], pts[f[0]]), sub(pts[f[2]], pts[f[0]])));
        let o = add(pts[f[0]], scale(n, odd.shifted.filter(|s| s.0 == fi).map_or(0.0, |s| s.1)));
        let s = w.plane(o, n, sub(pts[f[1]], pts[f[0]]));
        let b = w.bound(&uses, odd.turned != Some(fi));
        out.push(w.face(s, &[b], true));
    }
    out
}

/// The box from `lo` to `hi`: its corners and faces.
fn corners(lo: V3, hi: V3) -> Vec<V3> {
    (0..8).map(|i| [if i & 1 == 0 { lo[0] } else { hi[0] }, if i & 2 == 0 { lo[1] } else { hi[1] }, if i & 4 == 0 { lo[2] } else { hi[2] }]).collect()
}

const BOX: [&[usize]; 6] = [&[0, 2, 3, 1], &[4, 5, 7, 6], &[0, 1, 5, 4], &[2, 6, 7, 3], &[0, 4, 6, 2], &[1, 3, 7, 5]];

fn boxed(lo: V3, hi: V3, odd: &Odd) -> String {
    let mut w = W::default();
    let faces = flat(&mut w, &corners(lo, hi), &BOX, odd);
    w.solid(&faces)
}

fn cube(odd: &Odd) -> String {
    boxed([0.0; 3], [10.0; 3], odd)
}

/// A cube with a point more on the edge from corner 0 to corner 1, `along` it from corner 0 and `off` it (out of
/// both faces).
fn notched(along: f64, off: f64) -> String {
    let mut pts = corners([0.0; 3], [10.0; 3]);
    pts.push([along, 0.0, 0.0]);
    let faces: [&[usize]; 6] = [&[2, 3, 1, 8, 0], &[4, 5, 7, 6], &[1, 5, 4, 0, 8], &[2, 6, 7, 3], &[0, 4, 6, 2], &[1, 3, 7, 5]];
    let mut w = W::default();
    let faces = flat(&mut w, &pts, &faces, &Odd { moved: vec![(8, [along, -off, -off])], ..Odd::default() });
    w.solid(&faces)
}

/// A cube with a fin: two flat faces on each other, out from its edge between corners 0 and 1, which they have a
/// record of their own of.
fn finned() -> String {
    let mut pts = corners([0.0; 3], [10.0; 3]);
    pts.push([5.0, -5.0, 0.0]);
    let faces: [&[usize]; 8] = [&[0, 2, 3, 1], &[4, 5, 7, 6], &[0, 1, 5, 4], &[2, 6, 7, 3], &[0, 4, 6, 2], &[1, 3, 7, 5], &[0, 1, 8], &[1, 0, 8]];
    let mut w = W::default();
    let faces = flat(&mut w, &pts, &faces, &Odd { second: Some(((0, 1), 6)), ..Odd::default() });
    w.solid(&faces)
}

/// A pyramid on a square, four planes meeting at its tip; one of them moved out by `shift`.
fn pyramid(shift: f64) -> String {
    let pts = [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 10.0, 0.0], [0.0, 10.0, 0.0], [5.0, 5.0, 8.0]];
    let faces: [&[usize]; 5] = [&[0, 3, 2, 1], &[0, 1, 4], &[1, 2, 4], &[2, 3, 4], &[3, 0, 4]];
    let mut w = W::default();
    let faces = flat(&mut w, &pts, &faces, &Odd { shifted: (shift != 0.0).then_some((1, shift)), ..Odd::default() });
    w.solid(&faces)
}

const Z: V3 = [0.0, 0.0, 1.0];
const X: V3 = [1.0, 0.0, 0.0];

/// A cylinder of radius 5 and height 10 round z, its side one face between its two circles (no seam). `rim`: the
/// radius of the lower circle's curve; `open`: the side is given its lower circle only.
fn cylinder(rim: f64, open: bool) -> String {
    let mut w = W::default();
    let (vb, vt) = (w.vertex([rim, 0.0, 0.0]), w.vertex([5.0, 0.0, 10.0]));
    let (cb, ct) = (w.arc(vb, vb, [0.0; 3], Z, X, rim), w.arc(vt, vt, [0.0, 0.0, 10.0], Z, X, 5.0));
    let (below, above) = (w.plane([0.0; 3], [0.0, 0.0, -1.0], X), w.plane([0.0, 0.0, 10.0], Z, X));
    let f = w.frame([0.0; 3], Z, X);
    let side = w.rec(format!("CYLINDRICAL_SURFACE('',#{f},5.)"));
    let (b0, b1) = (w.bound(&[(cb, false)], true), w.bound(&[(ct, true)], true));
    let (s0, s1) = (w.bound(&[(cb, true)], true), w.bound(&[(ct, false)], true));
    let sides = if open { vec![s0] } else { vec![s0, s1] };
    let faces = [w.face(below, &[b0], true), w.face(above, &[b1], true), w.face(side, &sides, true)];
    w.solid(&faces)
}

/// The same cylinder, its side two faces that meet along two straight edges.
fn halved() -> String {
    let mut w = W::default();
    let p = [[5.0, 0.0, 0.0], [-5.0, 0.0, 0.0], [5.0, 0.0, 10.0], [-5.0, 0.0, 10.0]];
    let v: Vec<u64> = p.iter().map(|&q| w.vertex(q)).collect();
    let top = [0.0, 0.0, 10.0];
    let (b01, b10) = (w.arc(v[0], v[1], [0.0; 3], Z, X, 5.0), w.arc(v[1], v[0], [0.0; 3], Z, X, 5.0));
    let (t01, t10) = (w.arc(v[2], v[3], top, Z, X, 5.0), w.arc(v[3], v[2], top, Z, X, 5.0));
    let (r0, r1) = (w.line(v[0], p[0], v[2], p[2]), w.line(v[1], p[1], v[3], p[3]));
    let (below, above) = (w.plane([0.0; 3], [0.0, 0.0, -1.0], X), w.plane(top, Z, X));
    let f = w.frame([0.0; 3], Z, X);
    let side = w.rec(format!("CYLINDRICAL_SURFACE('',#{f},5.)"));
    let bounds = [
        w.bound(&[(b10, false), (b01, false)], true),
        w.bound(&[(t01, true), (t10, true)], true),
        w.bound(&[(b01, true), (r1, true), (t01, false), (r0, false)], true),
        w.bound(&[(b10, true), (r0, true), (t10, false), (r1, false)], true),
    ];
    let faces = [
        w.face(below, &bounds[0..1], true),
        w.face(above, &bounds[1..2], true),
        w.face(side, &bounds[2..3], true),
        w.face(side, &bounds[3..4], true),
    ];
    w.solid(&faces)
}

/// A cone standing on its tip at the origin, 45 degrees round z up to its rim of radius 10; its side one face with a
/// seam from the rim to a vertex `short` of the tip along the seam (negative: past it). None: no seam, the tip a
/// vertex loop.
fn cone(short: Option<f64>) -> String {
    let mut w = W::default();
    let rim = [10.0, 0.0, 10.0];
    let vr = w.vertex(rim);
    let c = w.arc(vr, vr, [0.0, 0.0, 10.0], Z, X, 10.0);
    let above = w.plane([0.0, 0.0, 10.0], Z, X);
    let f = w.frame([0.0, 0.0, 10.0], Z, X);
    let side = w.rec(format!("CONICAL_SURFACE('',#{f},10.,{:.15})", std::f64::consts::FRAC_PI_4));
    let cap = w.bound(&[(c, true)], true);
    let bounds = match short {
        Some(d) => {
            let tip = scale(normalize([1.0, 0.0, 1.0]), d);
            let vt = w.vertex(tip);
            let seam = w.line(vt, tip, vr, rim);
            vec![w.bound(&[(c, false), (seam, false), (seam, true)], true)]
        }
        None => {
            let vt = w.vertex([0.0; 3]);
            vec![w.bound(&[(c, false)], true), w.vertex_bound(vt)]
        }
    };
    let faces = [w.face(above, &[cap], true), w.face(side, &bounds, true)];
    w.solid(&faces)
}

/// A quarter of that cone, between the planes y = 0 and x = 0; its tip's vertex `up` the axis from the cone's.
fn quarter(up: f64) -> String {
    let mut w = W::default();
    let p = [[0.0, 0.0, up], [10.0, 0.0, 10.0], [0.0, 10.0, 10.0], [0.0, 0.0, 10.0]];
    let v: Vec<u64> = p.iter().map(|&q| w.vertex(q)).collect();
    let (ta, tb, tc) = (w.line(v[0], p[0], v[1], p[1]), w.line(v[0], p[0], v[2], p[2]), w.line(v[0], p[0], v[3], p[3]));
    let (ca, cb) = (w.line(v[3], p[3], v[1], p[1]), w.line(v[3], p[3], v[2], p[2]));
    let ab = w.arc(v[1], v[2], p[3], Z, X, 10.0);
    let f = w.frame(p[3], Z, X);
    let side = w.rec(format!("CONICAL_SURFACE('',#{f},10.,{:.15})", std::f64::consts::FRAC_PI_4));
    let (front, left, above) = (w.plane([0.0; 3], [0.0, -1.0, 0.0], X), w.plane([0.0; 3], [-1.0, 0.0, 0.0], Z), w.plane(p[3], Z, X));
    let bounds = [
        w.bound(&[(ab, false), (ta, false), (tb, true)], true),
        w.bound(&[(ta, true), (ca, false), (tc, false)], true),
        w.bound(&[(tc, true), (cb, true), (tb, false)], true),
        w.bound(&[(ca, true), (ab, true), (cb, false)], true),
    ];
    let faces = [
        w.face(side, &bounds[0..1], true),
        w.face(front, &bounds[1..2], true),
        w.face(left, &bounds[2..3], true),
        w.face(above, &bounds[3..4], true),
    ];
    w.solid(&faces)
}

/// Two boxes as one shell.
fn two(lo: V3, hi: V3) -> String {
    let mut w = W::default();
    let mut faces = flat(&mut w, &corners([0.0; 3], [10.0; 3]), &BOX, &Odd::default());
    faces.extend(flat(&mut w, &corners(lo, hi), &BOX, &Odd::default()));
    w.solid(&faces)
}

fn checked(text: &str, tol: f64) -> Checks {
    check_at(&read(text).unwrap(), Some(tol))
}

fn count(c: &Checks, kind: DefectKind) -> usize {
    c.counts().get(&kind).copied().unwrap_or(0)
}

/// `with` has the kind (`n` of it, where given) and `without` has none; every defect is placed: a record, a point
/// and a size that are numbers.
fn told(kind: DefectKind, with: &Checks, n: Option<usize>, without: &Checks) {
    let found = count(with, kind);
    assert!(found > 0 && n.is_none_or(|n| n == found), "{kind:?}: {found} found\n{}", with.summary());
    assert_eq!(count(without, kind), 0, "{kind:?} where there is none\n{}", without.summary());
    assert!(!(kind.fails() && with.valid()), "{}", with.summary());
    for d in with.defects.iter().chain(&without.defects) {
        assert!(d.record > 0 && d.size.is_finite() && d.size >= 0.0 && d.at.iter().all(|x| x.is_finite()), "{d:?}");
    }
    // the summary names the kind's largest by its record
    let most = with.defects.iter().filter(|d| d.kind == kind).map(|d| d.size).fold(0.0, f64::max);
    let largest = with.defects.iter().find(|d| d.kind == kind && d.size == most).unwrap();
    assert!(with.summary().contains(&format!("#{}", largest.record)), "{}", with.summary());
}

#[test]
fn sound_solids_are_valid() {
    for (name, text) in
        [("cube", cube(&Odd::default())), ("pyramid", pyramid(0.0)), ("cylinder", cylinder(5.0, false)), ("halved", halved()), ("cone", cone(None))]
    {
        let c = checked(&text, 1e-3);
        assert!(c.valid(), "{name}: {}", c.summary());
        assert!(c.unjudged.is_empty(), "{name}: {:?}", c.unjudged);
        assert!(c.corner.is_some_and(|x| x.2 < 1e-9), "{name}: {:?}", c.corner);
    }
    let c = checked(&cube(&Odd::default()), 1e-3);
    assert!(c.defects.is_empty() && c.summary().starts_with("valid"), "{}", c.summary());
}

#[test]
fn edge_use() {
    let with = checked(&cube(&Odd { dropped: Some(1), ..Odd::default() }), 1e-3);
    told(DefectKind::EdgeUse, &with, Some(4), &checked(&cube(&Odd::default()), 1e-3));
}

#[test]
fn edge_doubled() {
    // a fin on a cube's edge, with its own record of that edge: every record used once each way, four faces along
    // the one edge, the fin's two leaving it the same way
    let with = checked(&finned(), 1e-3);
    told(DefectKind::EdgeDoubled, &with, Some(1), &checked(&cube(&Odd::default()), 1e-3));
    assert_eq!(count(&with, DefectKind::EdgeUse), 0, "{}", with.summary());
    // two boxes that meet along an edge, each with its own record of it: the four faces pair off, two solids
    let meeting = checked(&two([10.0, 10.0, 0.0], [20.0, 20.0, 10.0]), 1e-3);
    assert_eq!((count(&meeting, DefectKind::EdgeDoubled), count(&meeting, DefectKind::EdgeUse)), (0, 0), "{}", meeting.summary());
    // an edge with a record for each of its two faces: one edge of two faces, though neither record is used twice
    let twice = checked(&cube(&Odd { doubled: Some((0, 1)), ..Odd::default() }), 1e-3);
    assert_eq!((count(&twice, DefectKind::EdgeDoubled), count(&twice, DefectKind::EdgeUse)), (0, 2), "{}", twice.summary());
    // two arcs of one circle between the same two vertices are two edges
    assert_eq!(count(&checked(&halved(), 1e-3), DefectKind::EdgeDoubled), 0);
}

#[test]
fn loop_direction() {
    let with = checked(&cube(&Odd { turned: Some(2), ..Odd::default() }), 1e-3);
    told(DefectKind::LoopDirection, &with, Some(1), &checked(&cube(&Odd::default()), 1e-3));
}

#[test]
fn loop_open_and_unseamed() {
    let (open, whole) = (checked(&cylinder(5.0, true), 1e-3), checked(&cylinder(5.0, false), 1e-3));
    told(DefectKind::LoopOpen, &open, Some(1), &whole);
    told(DefectKind::Unseamed, &whole, Some(1), &checked(&halved(), 1e-3));
    // a cone's loop round its tip closes on the tip given as a vertex loop
    let tipped = checked(&cone(None), 1e-3);
    assert_eq!((count(&tipped, DefectKind::LoopOpen), count(&tipped, DefectKind::Unseamed)), (0, 1), "{}", tipped.summary());
}

#[test]
fn cone_apex_and_pole() {
    // a seam to the tip: on it, short of it and past it; short of it the loop comes and goes along the one seam
    let (on, beside, past) = (checked(&cone(Some(0.0)), 1e-3), checked(&cone(Some(1e-4)), 1e-3), checked(&cone(Some(-1e-4)), 1e-3));
    assert!(on.valid() && beside.valid(), "{}\n{}", on.summary(), beside.summary());
    told(DefectKind::ConeApex, &past, Some(1), &on);
    assert_eq!(count(&past, DefectKind::LoopOnPole), 0);
    // a quarter of the cone: its loop turns a quarter round at the tip
    let (on, beside, past) = (checked(&quarter(0.0), 1e-3), checked(&quarter(1e-4), 1e-3), checked(&quarter(-1e-4), 1e-3));
    assert!(on.valid(), "{}", on.summary());
    told(DefectKind::LoopOnPole, &beside, Some(1), &on);
    told(DefectKind::ConeApex, &past, Some(1), &on);
    let d = beside.defects.iter().find(|d| d.kind == DefectKind::LoopOnPole).unwrap();
    assert!((d.size - 1e-4).abs() < 1e-9 && d.surface == "cone", "{d:?}");
}

#[test]
fn corner_off_and_open() {
    let sound = checked(&cube(&Odd::default()), 1e-3);
    // a corner moved off its three planes: they still meet in a point
    let moved = checked(&cube(&Odd { moved: vec![(7, [10.1, 10.1, 10.1])], ..Odd::default() }), 1e-3);
    told(DefectKind::CornerOff, &moved, Some(1), &sound);
    assert_eq!(count(&moved, DefectKind::CornerOpen), 0);
    assert!(moved.corner.is_some_and(|c| (c.2 - 0.1).abs() < 1e-9));
    // four planes at a pyramid's tip, one moved: no point is on all four
    let shifted = checked(&pyramid(0.1), 1e-3);
    told(DefectKind::CornerOpen, &shifted, Some(1), &checked(&pyramid(0.0), 1e-3));
    // within the tolerance it is no defect
    assert!(checked(&pyramid(0.1), 0.2).valid());
}

#[test]
fn edge_off() {
    let with = checked(&cylinder(5.01, false), 1e-3);
    told(DefectKind::EdgeOff, &with, Some(1), &checked(&cylinder(5.0, false), 1e-3));
    let d = with.defects.iter().find(|d| d.kind == DefectKind::EdgeOff).unwrap();
    assert!((d.size - 0.01).abs() < 1e-9 && d.other.is_some_and(|o| o.0 == "face"), "{d:?}");
}

#[test]
fn gap_past_edge_and_vertices_coincide() {
    // a vertex 0.001 off its faces at the end of an edge 0.003 long: within the tolerance, too far for the edge
    let (gap, none) = (checked(&notched(0.003, 0.001), 0.002), checked(&notched(0.003, 0.0), 0.002));
    told(DefectKind::GapPastEdge, &gap, Some(1), &none);
    // the same gap at the end of an edge 1 long is none
    assert_eq!(count(&checked(&notched(1.0, 0.001), 0.002), DefectKind::GapPastEdge), 0);
    // the two ends of the short edge within the tolerance of each other
    told(DefectKind::VerticesCoincide, &checked(&notched(0.003, 0.0), 0.01), Some(1), &none);
}

#[test]
fn edge_turns_back() {
    let with = checked(&cube(&Odd { bezier: Some(((0, 1), [1.5, -0.5])), ..Odd::default() }), 1e-3);
    let without = checked(&cube(&Odd { bezier: Some(((0, 1), [1.0 / 3.0, 2.0 / 3.0])), ..Odd::default() }), 1e-3);
    told(DefectKind::EdgeTurnsBack, &with, Some(1), &without);
    assert!(without.valid(), "{}", without.summary());
}

#[test]
fn faces_cross_and_touch() {
    let apart = checked(&two([20.0; 3], [30.0; 3]), 1e-3);
    assert!(apart.valid() && apart.defects.is_empty(), "{}", apart.summary());
    // a box through the cube's corner: each of three faces of one through three of the other
    let through = checked(&two([5.0; 3], [15.0; 3]), 1e-3);
    told(DefectKind::FacesCross, &through, None, &apart);
    let d = through.defects.iter().find(|d| d.kind == DefectKind::FacesCross).unwrap();
    assert!((d.size - 5.0).abs() < 1e-6 && d.other.is_some_and(|o| o.0 == "face") && d.surface == "plane, plane", "{d:?}");
    // a box standing on the cube's face, inside its outline
    let on = checked(&two([10.0, 2.0, 2.0], [20.0, 8.0, 8.0]), 1e-3);
    told(DefectKind::FacesTouch, &on, None, &apart);
    assert_eq!(count(&on, DefectKind::FacesCross), 0, "{}", on.summary());
    // sunk into it by less than the tolerance it still touches, by more it passes through
    assert_eq!(count(&checked(&two([9.9995, 2.0, 2.0], [20.0, 8.0, 8.0]), 1e-3), DefectKind::FacesCross), 0);
    assert!(count(&checked(&two([9.9, 2.0, 2.0], [20.0, 8.0, 8.0]), 1e-3), DefectKind::FacesCross) > 0);
}

/// A torus whose tube reaches its axis has two sheets, the outer one and the inner one closed round the axis: the
/// side told of a point changes through each sheet and nowhere else, so that a line through neither is not read
/// as passing through the surface (the nearer sheet alone changes side midway between the two).
/// The cube and the box from `lo` to `hi`, each a solid of its own in one file.
fn two_bodies(lo: V3, hi: V3) -> String {
    let mut w = W::default();
    let cube = flat(&mut w, &corners([0.0; 3], [10.0; 3]), &BOX, &Odd::default());
    let other = flat(&mut w, &corners(lo, hi), &BOX, &Odd::default());
    w.solids(&[cube, other])
}

/// Two bodies in one file, each a sound solid: where faces of one pass through faces of the other it is noted
/// (bodies-cross), with the faces, the place and how far, and the file stays valid; bodies apart, bodies that touch
/// (one standing on the other's face, or sunk into it by less than the tolerance) and one wholly inside the other
/// are not.
#[test]
fn bodies_cross() {
    let apart = checked(&two_bodies([20.0; 3], [30.0; 3]), 1e-3);
    assert!(apart.valid() && apart.defects.is_empty(), "{}", apart.summary());
    // a box through the cube's corner: each of three faces of one through three of the other
    let through = checked(&two_bodies([5.0; 3], [15.0; 3]), 1e-3);
    told(DefectKind::BodiesCross, &through, None, &apart);
    assert!(through.valid() && count(&through, DefectKind::FacesCross) == 0, "{}", through.summary());
    assert!(through.summary().contains("of two bodies pass through each other"), "{}", through.summary());
    let d = through.defects.iter().find(|d| d.kind == DefectKind::BodiesCross).unwrap();
    assert!((d.size - 5.0).abs() < 1e-6 && d.other.is_some_and(|o| o.0 == "face") && d.surface == "plane, plane", "{d:?}");
    assert!(d.note.contains("of the other body") && d.at.iter().all(|c| (5.0..=10.0).contains(c)), "{d:?}");
    // each pair of faces once: an edge of either through a face of the other
    let pairs: Vec<(u64, Option<(&str, u64)>)> =
        through.defects.iter().filter(|d| d.kind == DefectKind::BodiesCross).map(|d| (d.record, d.other)).collect();
    assert!(pairs.iter().enumerate().all(|(i, p)| !pairs[..i].contains(p)), "{pairs:?}");
    // a box standing on the cube's face: they touch, nothing passes through; sunk in by less than the tolerance too
    for lo in [10.0, 9.9995] {
        let on = checked(&two_bodies([lo, 2.0, 2.0], [20.0, 8.0, 8.0]), 1e-3);
        assert!(on.valid() && count(&on, DefectKind::BodiesCross) == 0, "{lo}: {}", on.summary());
    }
    // sunk in by more it passes through
    let sunk = checked(&two_bodies([9.9, 2.0, 2.0], [20.0, 8.0, 8.0]), 1e-3);
    assert!(sunk.valid() && count(&sunk, DefectKind::BodiesCross) > 0, "{}", sunk.summary());
    // one wholly inside the other: no face through another, not found
    let inside = checked(&two_bodies([2.0; 3], [8.0; 3]), 1e-3);
    assert!(inside.valid() && count(&inside, DefectKind::BodiesCross) == 0, "{}", inside.summary());
    // a bar through a plate's cutout that it fills (the plate a frame round it, of four bodies' worth of faces as
    // one solid with a hole would be: here the bar beside a block it runs along): its edges run through the other's
    // outline, along its side, not through its material
    let along = checked(&two_bodies([10.0, 0.0, -5.0], [12.0, 10.0, 15.0]), 1e-3);
    assert!(along.valid() && count(&along, DefectKind::BodiesCross) == 0, "{}", along.summary());
    // the same two boxes as one body are that body's own faces passing through each other
    assert!(count(&checked(&two([5.0; 3], [15.0; 3]), 1e-3), DefectKind::BodiesCross) == 0);
}

#[test]
fn a_torus_reaching_its_axis_has_two_sheets() {
    use super::super::read::Surface;
    use untessellator_core::brep::Frame;
    let frame = Frame { origin: [0.0; 3], axis: [0.0, 0.0, 1.0], ref_dir: [1.0, 0.0, 0.0] };
    let s = Surface::Torus { frame, major: 3.0, minor: 5.0 };
    // along a radius at the middle height the sheets are at 2 (the inner one) and 8 (the outer one)
    let side = |rho: f64, z: f64| untessellator_core::solid::surfaces::off(&s, [rho, 0.0, z]).map(|x| x.0).unwrap();
    for (rho, inside) in [(0.5, false), (1.9, false), (2.1, true), (4.9, true), (5.1, true), (7.9, true), (8.1, false), (20.0, false)] {
        assert_eq!(side(rho, 0.0) < 0.0, inside, "at {rho}: {}", side(rho, 0.0));
    }
    // its size is the distance from the nearer sheet
    assert!((side(2.5, 0.0).abs() - 0.5).abs() < 1e-12 && (side(7.0, 0.0).abs() - 1.0).abs() < 1e-12 && (side(9.0, 0.0) - 1.0).abs() < 1e-12);
    // the axis meets both sheets at once, where they join (4 from the middle): no change of side along it
    for (z, inside) in [(0.0, false), (3.9, false), (4.1, false), (9.0, false), (-3.9, false)] {
        assert_eq!(side(0.0, z) < 0.0, inside, "on the axis at {z}: {}", side(0.0, z));
    }
    // a ring torus has one sheet
    let ring = Surface::Torus { frame, major: 5.0, minor: 3.0 };
    let side = |rho: f64| untessellator_core::solid::surfaces::off(&ring, [rho, 0.0, 0.0]).map(|x| x.0).unwrap();
    assert!(side(1.0) > 0.0 && side(3.0) < 0.0 && side(7.0) < 0.0 && side(9.0) > 0.0);
}

#[test]
fn loop_thin_and_tangent_edge() {
    let sound = checked(&cube(&Odd::default()), 1e-3);
    // a plate thinner than the tolerance: its four sides
    let plate = checked(&boxed([0.0; 3], [10.0, 10.0, 0.0005], &Odd::default()), 1e-3);
    told(DefectKind::LoopThin, &plate, Some(4), &sound);
    // a cylinder's side in two faces: tangent along the two straight edges between them
    told(DefectKind::TangentEdge, &checked(&halved(), 1e-3), Some(2), &sound);
}

/// Two edges of a face along each other: a plate thinner than the tolerance (each side's two long edges), a sliver of
/// a triangle; not the edges of a sound box, nor a plate's four tolerances thick.
#[test]
fn edges_overlap() {
    let sound = checked(&boxed([0.0; 3], [10.0, 10.0, 0.004], &Odd::default()), 1e-3);
    let plate = checked(&boxed([0.0; 3], [10.0, 10.0, 0.0005], &Odd::default()), 1e-3);
    told(DefectKind::EdgesOverlap, &plate, Some(4), &sound);
    assert!(plate.defects.iter().filter(|d| d.kind == DefectKind::EdgesOverlap).all(|d| d.what == "face" && (d.size - 10.0).abs() < 1e-9));
}

/// A sheet over x 0 to 10 and y 0 to 10 that, `folded`, runs out along x to 10, back to 5 a little higher and out
/// again; else flat. Its one face's edges are its four sides, the one along y = 0 straight.
fn sheet(folded: bool) -> String {
    let mut w = W::default();
    let xs = if folded { [0.0, 20.0, -10.0, 10.0] } else { [0.0, 10.0 / 3.0, 20.0 / 3.0, 10.0] };
    let zs = if folded { [0.0, 0.0, 1e-4, 1e-4] } else { [0.0; 4] };
    let net: Vec<String> = (0..4)
        .map(|i| {
            let row: Vec<String> = [0.0, 10.0].iter().map(|&y| format!("#{}", w.point([xs[i], y, zs[i]]))).collect();
            format!("({})", row.join(","))
        })
        .collect();
    let s =
        w.rec(format!("B_SPLINE_SURFACE_WITH_KNOTS('',3,1,({}),.UNSPECIFIED.,.F.,.F.,.F.,(4,4),(2,2),(0.,1.),(0.,1.),.UNSPECIFIED.)", net.join(",")));
    let p = [[0.0; 3], [10.0, 0.0, zs[3]], [10.0, 10.0, zs[3]], [0.0, 10.0, 0.0]];
    let v = p.map(|p| w.vertex(p));
    let es: Vec<(u64, bool)> = (0..4).map(|k| (w.line(v[k], p[k], v[(k + 1) % 4], p[(k + 1) % 4]), true)).collect();
    let b = w.bound(&es, true);
    let f = w.face(s, &[b], true);
    w.solid(&[f])
}

/// An edge along a surface that folds back on itself, each sheet within the tolerance of it: every point of the edge
/// near the surface, but its feet jump between the sheets.
#[test]
fn edge_jumps() {
    let (folded, flat) = (checked(&sheet(true), 1e-3), checked(&sheet(false), 1e-3));
    told(DefectKind::EdgeJumps, &folded, None, &flat);
    let d = folded.defects.iter().find(|d| d.kind == DefectKind::EdgeJumps).unwrap();
    assert!(d.what == "face" && d.other.is_some_and(|o| o.0 == "edge") && d.size > 1e-2, "{d:?}");
    // a warning, not a failure
    assert!(!d.kind.fails() && folded.summary().contains("\n  warning: a modeller may refuse it: "), "{}", folded.summary());
}

/// A box's twelve facets, outward.
fn facets(lo: V3, hi: V3) -> Vec<f64> {
    let v = |i: usize| [if i & 1 == 0 { lo[0] } else { hi[0] }, if i & 2 == 0 { lo[1] } else { hi[1] }, if i & 4 == 0 { lo[2] } else { hi[2] }];
    let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [1, 3, 7, 5], [3, 2, 6, 7], [2, 0, 4, 6]];
    quads.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).flatten().flat_map(v).collect()
}

/// The mesh passes through itself where a facet's edge runs through the inside of a facet it shares no corner
/// with, and is told so only within the reach asked of; facets that only meet along an edge do not.
#[test]
fn a_mesh_passing_through_itself_is_told_where() {
    let mut through = facets([0.0; 3], [10.0; 3]);
    through.extend(facets([5.0, 3.0, 5.0], [15.0, 13.0, 15.0]));
    let mesh = untessellator_core::mesh::Mesh::new(through).unwrap();
    // the second box's upright edge at (5, 3) leaves the first through its top, at (5, 3, 10)
    assert!(super::mesh_crosses(&mesh, [5.0, 3.0, 10.0], 0.1));
    assert!(super::mesh_crosses(&mesh, [5.2, 3.0, 10.0], 0.5));
    // nowhere near the first box's far corner, nor in the middle of a face of it that nothing meets
    assert!(!super::mesh_crosses(&mesh, [0.0; 3], 0.1));
    assert!(!super::mesh_crosses(&mesh, [5.0, 5.0, 0.0], 3.0));
    // two boxes apart, and two standing against each other (facets in one plane, edges on facets, none through)
    let mut apart = facets([0.0; 3], [10.0; 3]);
    apart.extend(facets([20.0; 3], [30.0; 3]));
    assert!(!super::mesh_crosses(&untessellator_core::mesh::Mesh::new(apart).unwrap(), [10.0, 10.0, 10.0], 30.0));
    let mut on = facets([0.0; 3], [10.0; 3]);
    on.extend(facets([10.0, 2.0, 2.0], [20.0, 8.0, 8.0]));
    assert!(!super::mesh_crosses(&untessellator_core::mesh::Mesh::new(on).unwrap(), [10.0, 5.0, 5.0], 30.0));
}

/// Text that is no solid at all, and a model whose records point nowhere: an answer, never a panic.
#[test]
fn broken_models_are_checked_without_panic() {
    let head = "ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n";
    for s in [
        "#1=MANIFOLD_SOLID_BREP('',#2);#2=CLOSED_SHELL('',(#3));#3=ADVANCED_FACE('',(#4),#9,.T.);#4=FACE_BOUND('',#5,.T.);#5=EDGE_LOOP('',(#6));#6=ORIENTED_EDGE('',*,*,#6,.T.);",
        "#1=MANIFOLD_SOLID_BREP('',#2);#2=CLOSED_SHELL('',());",
        "#1=MANIFOLD_SOLID_BREP('',#2);#2=CLOSED_SHELL('',(#3));#3=ADVANCED_FACE('',(#4),#10,.T.);#4=FACE_OUTER_BOUND('',#5,.T.);#5=VERTEX_LOOP('',#6);#6=VERTEX_POINT('',#7);#7=CARTESIAN_POINT('',(0.,0.,1.));#10=SPHERICAL_SURFACE('',#11,1.);#11=AXIS2_PLACEMENT_3D('',#12,#13,#14);#12=CARTESIAN_POINT('',(0.,0.,0.));#13=DIRECTION('',(0.,0.,1.));#14=DIRECTION('',(1.,0.,0.));",
    ] {
        let m = read(&format!("{head}{s}\nENDSEC;\nEND-ISO-10303-21;\n")).unwrap();
        let _ = check_at(&m, None).summary();
        let _ = check_at(&m, Some(f64::NAN)).summary();
    }
    // every prefix of a real file
    let text = cone(Some(1e-4));
    for k in (0..text.len()).step_by(7) {
        if text.is_char_boundary(k)
            && let Ok(m) = read(&text[..k])
        {
            let _ = check_at(&m, Some(1e-3));
        }
    }
}

/// The verdict on a file (`judge`): every blocker it names, a line each, and none for a sound solid or for what the
/// checks only note.
mod verdict {
    use super::super::super::{Omitted, judge};
    use super::*;

    fn blockers(text: &str) -> Vec<String> {
        judge(text, &Omitted::default()).blockers
    }

    #[test]
    fn a_sound_solid_has_none() {
        for (name, text) in [("cube", cube(&Odd::default())), ("pyramid", pyramid(0.0)), ("cone", cone(None))] {
            let v = judge(&text, &Omitted::default());
            assert!(v.valid() && v.model.is_ok() && v.measure.is_some() && v.checks.is_some(), "{name}: {:?}", v.blockers);
        }
    }

    #[test]
    fn noted_defects_block_nothing() {
        // a cylinder's side in two faces tangent along their edges; a side round its surface with no seam
        for (name, text) in [("halved", halved()), ("unseamed", cylinder(5.0, false))] {
            let v = judge(&text, &Omitted::default());
            let checks = v.checks.as_ref().unwrap();
            assert!(!checks.defects.is_empty() && checks.valid(), "{name}: {}", checks.summary());
            assert!(v.valid(), "{name}: {:?}", v.blockers);
        }
    }

    #[test]
    fn text_that_does_not_read_is_blocked() {
        let v = judge("not a STEP file", &Omitted::default());
        assert!(v.model.is_err() && v.measure.is_none() && v.checks.is_none(), "{:?}", v.blockers);
        assert!(v.blockers.len() == 1 && v.blockers[0].starts_with("not read back: "), "{:?}", v.blockers);
    }

    #[test]
    fn a_file_with_no_body_is_blocked() {
        let empty = "ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n#1=CARTESIAN_POINT('',(0.,0.,0.));\nENDSEC;\nEND-ISO-10303-21;\n";
        assert!(blockers(empty).contains(&"read back with no body".to_string()), "{:?}", blockers(empty));
    }

    #[test]
    fn failing_defects_are_counted() {
        // a corner moved off its three planes: one defect of one kind (and the gaps it opens)
        let b = blockers(&cube(&Odd { moved: vec![(7, [10.1, 10.1, 10.1])], ..Odd::default() }));
        assert!(b.iter().any(|l| l.starts_with("the checks find ") && l.contains(" defect") && l.contains(" of ")), "{b:?}");
        let v = judge(&cube(&Odd { moved: vec![(7, [10.1, 10.1, 10.1])], ..Odd::default() }), &Omitted::default());
        let (n, kinds) = v.checks.as_ref().unwrap().failing();
        assert!(n > 0, "{:?}", v.blockers);
        let said =
            format!("the checks find {n} {} of {kinds} {}", if n == 1 { "defect" } else { "defects" }, if kinds == 1 { "kind" } else { "kinds" });
        assert!(v.blockers.contains(&said), "{said}: {:?}", v.blockers);
        assert!(v.checks.unwrap().summary().starts_with(&format!("NOT valid: {n} ")));
    }

    #[test]
    fn a_body_not_closed_is_blocked() {
        let b = blockers(&cube(&Odd { dropped: Some(1), ..Odd::default() }));
        assert!(b.iter().any(|l| l == "the body is not closed (4 edges not used once each way)"), "{b:?}");
    }

    #[test]
    fn gaps_past_the_tolerance_are_blocked() {
        // the lower circle's curve 0.01 out from the cylinder its side lies on
        let b = blockers(&cylinder(5.01, false));
        assert!(
            b.iter().any(|l| l.starts_with("an edge ")
                && l.contains("from its face's surface, past the file's tolerance")
                && l.contains(" mm: edge #")
                && l.contains(" of face #")),
            "{b:?}"
        );
        // the cube's first corner's vertex written 0.01 off the lines that start at it
        let cube = cube(&Odd::default());
        let first = cube.lines().find(|l| l.starts_with("#1=")).unwrap();
        assert!(first.starts_with("#1=CARTESIAN_POINT"), "{first}");
        let moved = cube.replacen(first, "#1=CARTESIAN_POINT('',(0.01,0.,0.));", 1);
        let b = blockers(&moved);
        assert!(b.iter().any(|l| l.starts_with("a vertex ") && l.contains("from its edge's end, past the file's tolerance")), "{b:?}");
    }

    #[test]
    fn what_the_writer_left_out_is_blocked() {
        let omitted = Omitted { faces: 2, ..Omitted::default() };
        let v = judge(&cube(&Odd::default()), &omitted);
        assert_eq!(v.blockers, vec!["the file leaves out 2 faces".to_string()]);
    }
}
