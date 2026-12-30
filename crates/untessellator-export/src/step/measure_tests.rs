//! The measure against closed-form solids, each written as a STEP of its own (in millimetres and radians, and also
//! turned to an arbitrary frame and written in inches and degrees), read back and measured: volume and area to
//! 1e-9 of the exact values, closed, no gaps, and the box.

use super::super::read;
use super::*;
use std::collections::HashMap;
use untessellator_core::solid::params::rotate;

const X: V3 = [1.0, 0.0, 0.0];
const Y: V3 = [0.0, 1.0, 0.0];
const Z: V3 = [0.0, 0.0, 1.0];

/// A loop of a face: oriented edges, or one vertex.
enum Lp {
    E(Vec<(usize, bool)>),
    V(usize),
}

/// A STEP written record by record: geometry given in its own frame, placed by `turn` and `shift` when turned,
/// lengths written in the file's unit (millimetres or inches), angles in radians or degrees.
struct W {
    recs: Vec<String>,
    turned: bool,
    inch: bool,
    solids: Vec<usize>,
}

impl W {
    fn new(turned: bool, inch: bool) -> W {
        W { recs: Vec::new(), turned, inch, solids: Vec::new() }
    }
    fn put(&mut self, s: String) -> usize {
        self.recs.push(s);
        self.recs.len()
    }
    fn num(x: f64) -> String {
        format!("{x:.17E}")
    }
    fn len(&self, x: f64) -> String {
        W::num(if self.inch { x / 25.4 } else { x })
    }
    fn angle(&self, x: f64) -> String {
        W::num(if self.inch { x.to_degrees() } else { x })
    }
    fn turn(&self, d: V3) -> V3 {
        if self.turned { rotate(d, normalize([0.3, -0.5, 0.8]), 1.234) } else { d }
    }
    fn place(&self, p: V3) -> V3 {
        if self.turned { add(self.turn(p), [12.5, -7.25, 3.1]) } else { p }
    }
    fn pt(&mut self, p: V3) -> usize {
        let q = self.place(p);
        let s = format!("CARTESIAN_POINT('',({},{},{}))", self.len(q[0]), self.len(q[1]), self.len(q[2]));
        self.put(s)
    }
    fn dir(&mut self, d: V3) -> usize {
        let q = self.turn(d);
        self.put(format!("DIRECTION('',({},{},{}))", W::num(q[0]), W::num(q[1]), W::num(q[2])))
    }
    fn ax(&mut self, o: V3, z: V3, x: V3) -> usize {
        let (a, b, c) = (self.pt(o), self.dir(z), self.dir(x));
        self.put(format!("AXIS2_PLACEMENT_3D('',#{a},#{b},#{c})"))
    }
    fn vx(&mut self, p: V3) -> usize {
        let a = self.pt(p);
        self.put(format!("VERTEX_POINT('',#{a})"))
    }
    fn edge(&mut self, v0: usize, v1: usize, curve: usize, sense: bool) -> usize {
        self.put(format!("EDGE_CURVE('',#{v0},#{v1},#{curve},.{}.)", if sense { "T" } else { "F" }))
    }
    fn line(&mut self, v0: usize, v1: usize, p0: V3, p1: V3) -> usize {
        let o = self.pt(p0);
        let d = self.dir(normalize(sub(p1, p0)));
        let l = self.len(norm(sub(p1, p0)));
        let v = self.put(format!("VECTOR('',#{d},{l})"));
        let c = self.put(format!("LINE('',#{o},#{v})"));
        self.edge(v0, v1, c, true)
    }
    #[allow(clippy::too_many_arguments, reason = "a circle's frame and radius as written")]
    fn circle(&mut self, v0: usize, v1: usize, c: V3, axis: V3, x: V3, r: f64) -> usize {
        let a = self.ax(c, axis, x);
        let r = self.len(r);
        let c = self.put(format!("CIRCLE('',#{a},{r})"));
        self.edge(v0, v1, c, true)
    }
    /// A cubic B-spline edge from v0 round to v1 through Bézier pieces (knots of multiplicity 3 inside).
    fn bspline(&mut self, v0: usize, v1: usize, control: &[V3], knots: &[f64]) -> usize {
        let ps: Vec<String> = control.iter().map(|&p| format!("#{}", self.pt(p))).collect();
        let mut mults = vec!["4".to_string()];
        mults.extend(std::iter::repeat_n("3".to_string(), knots.len() - 2));
        mults.push("4".into());
        let ks: Vec<String> = knots.iter().map(|&k| W::num(k)).collect();
        let c = self.put(format!(
            "B_SPLINE_CURVE_WITH_KNOTS('',3,({}),.UNSPECIFIED.,.F.,.F.,({}),({}),.UNSPECIFIED.)",
            ps.join(","),
            mults.join(","),
            ks.join(",")
        ));
        self.edge(v0, v1, c, true)
    }
    fn refs(&mut self, pts: &[V3]) -> String {
        pts.iter().map(|&p| format!("#{}", self.pt(p))).collect::<Vec<_>>().join(",")
    }
    fn nums(xs: &[f64]) -> String {
        xs.iter().map(|&x| W::num(x)).collect::<Vec<_>>().join(",")
    }
    /// A rational B-spline surface (a complex record): control[i][j], i along u.
    #[allow(clippy::too_many_arguments, reason = "a B-spline surface's parts as written")]
    fn nurbs(
        &mut self,
        ud: usize,
        vd: usize,
        control: &[Vec<V3>],
        weights: &[Vec<f64>],
        um: &[usize],
        uk: &[f64],
        vm: &[usize],
        vk: &[f64],
    ) -> usize {
        let rows: Vec<String> = control.iter().map(|r| format!("({})", self.refs(r))).collect();
        let ws: Vec<String> = weights.iter().map(|r| format!("({})", W::nums(r))).collect();
        let m = |x: &[usize]| x.iter().map(|k| k.to_string()).collect::<Vec<_>>().join(",");
        self.put(format!(
            "(BOUNDED_SURFACE()B_SPLINE_SURFACE({ud},{vd},({}),.UNSPECIFIED.,.F.,.F.,.F.)B_SPLINE_SURFACE_WITH_KNOTS(({}),({}),({}),({}),.UNSPECIFIED.)GEOMETRIC_REPRESENTATION_ITEM()RATIONAL_B_SPLINE_SURFACE(({}))REPRESENTATION_ITEM('')SURFACE())",
            rows.join(","),
            m(um),
            m(vm),
            W::nums(uk),
            W::nums(vk),
            ws.join(",")
        ))
    }
    /// A B-spline surface of degree 1 both ways through four corners: S(0,0)=a, S(1,0)=b, S(0,1)=d, S(1,1)=c.
    fn bilinear(&mut self, a: V3, b: V3, c: V3, d: V3) -> usize {
        let (r0, r1) = (self.refs(&[a, d]), self.refs(&[b, c]));
        self.put(format!("B_SPLINE_SURFACE_WITH_KNOTS('',1,1,(({r0}),({r1})),.UNSPECIFIED.,.F.,.F.,.F.,(2,2),(2,2),(0.,1.),(0.,1.),.UNSPECIFIED.)"))
    }
    /// A rational B-spline curve (a complex record).
    fn nurbs_curve(&mut self, degree: usize, control: &[V3], weights: &[f64], mults: &[usize], knots: &[f64]) -> usize {
        let ps = self.refs(control);
        let m = mults.iter().map(|k| k.to_string()).collect::<Vec<_>>().join(",");
        self.put(format!(
            "(BOUNDED_CURVE()B_SPLINE_CURVE({degree},({ps}),.UNSPECIFIED.,.F.,.F.)B_SPLINE_CURVE_WITH_KNOTS(({m}),({}),.UNSPECIFIED.)CURVE()GEOMETRIC_REPRESENTATION_ITEM()RATIONAL_B_SPLINE_CURVE(({}))REPRESENTATION_ITEM(''))",
            W::nums(knots),
            W::nums(weights)
        ))
    }
    fn circle_curve(&mut self, c: V3, axis: V3, x: V3, r: f64) -> usize {
        let a = self.ax(c, axis, x);
        let r = self.len(r);
        self.put(format!("CIRCLE('',#{a},{r})"))
    }
    fn line_curve(&mut self, p: V3, d: V3) -> usize {
        let o = self.pt(p);
        let d = self.dir(d);
        let v = self.put(format!("VECTOR('',#{d},{})", self.len(1.0)));
        self.put(format!("LINE('',#{o},#{v})"))
    }
    fn extrusion(&mut self, profile: usize, d: V3, l: f64) -> usize {
        let d = self.dir(d);
        let l = self.len(l);
        let v = self.put(format!("VECTOR('',#{d},{l})"));
        self.put(format!("SURFACE_OF_LINEAR_EXTRUSION('',#{profile},#{v})"))
    }
    fn revolution(&mut self, profile: usize, o: V3, axis: V3) -> usize {
        let (o, a) = (self.pt(o), self.dir(axis));
        let ax = self.put(format!("AXIS1_PLACEMENT('',#{o},#{a})"));
        self.put(format!("SURFACE_OF_REVOLUTION('',#{profile},#{ax})"))
    }
    fn plane(&mut self, o: V3, n: V3, x: V3) -> usize {
        let a = self.ax(o, n, x);
        self.put(format!("PLANE('',#{a})"))
    }
    fn cylinder(&mut self, o: V3, axis: V3, x: V3, r: f64) -> usize {
        let a = self.ax(o, axis, x);
        let r = self.len(r);
        self.put(format!("CYLINDRICAL_SURFACE('',#{a},{r})"))
    }
    fn cone(&mut self, o: V3, axis: V3, x: V3, r: f64, half: f64) -> usize {
        let a = self.ax(o, axis, x);
        let (r, h) = (self.len(r), self.angle(half));
        self.put(format!("CONICAL_SURFACE('',#{a},{r},{h})"))
    }
    fn sphere(&mut self, o: V3, r: f64) -> usize {
        let a = self.ax(o, Z, X);
        let r = self.len(r);
        self.put(format!("SPHERICAL_SURFACE('',#{a},{r})"))
    }
    fn torus(&mut self, o: V3, axis: V3, x: V3, major: f64, minor: f64) -> usize {
        let a = self.ax(o, axis, x);
        let (m, n) = (self.len(major), self.len(minor));
        self.put(format!("TOROIDAL_SURFACE('',#{a},{m},{n})"))
    }
    fn face(&mut self, surface: usize, same: bool, loops: &[Lp]) -> usize {
        let mut bounds = Vec::new();
        for (i, l) in loops.iter().enumerate() {
            let lp = match l {
                Lp::E(es) => {
                    let oes: Vec<String> = es
                        .iter()
                        .map(|&(e, f)| format!("#{}", self.put(format!("ORIENTED_EDGE('',*,*,#{e},.{}.)", if f { "T" } else { "F" }))))
                        .collect();
                    self.put(format!("EDGE_LOOP('',({}))", oes.join(",")))
                }
                Lp::V(v) => self.put(format!("VERTEX_LOOP('',#{v})")),
            };
            let kind = if i == 0 { "FACE_OUTER_BOUND" } else { "FACE_BOUND" };
            bounds.push(format!("#{}", self.put(format!("{kind}('',#{lp},.T.)"))));
        }
        self.put(format!("ADVANCED_FACE('',({}),#{surface},.{}.)", bounds.join(","), if same { "T" } else { "F" }))
    }
    fn shell(&mut self, faces: &[usize]) -> usize {
        let fs: Vec<String> = faces.iter().map(|f| format!("#{f}")).collect();
        self.put(format!("CLOSED_SHELL('',({}))", fs.join(",")))
    }
    /// A solid of its outer shell's faces and, for each void, the faces of a closed shell facing out of the void
    /// (turned round by its ORIENTED_CLOSED_SHELL).
    fn solid(&mut self, outer: &[usize], voids: &[Vec<usize>]) {
        let o = self.shell(outer);
        let id = if voids.is_empty() {
            self.put(format!("MANIFOLD_SOLID_BREP('',#{o})"))
        } else {
            let vs: Vec<String> = voids
                .iter()
                .map(|v| {
                    let s = self.shell(v);
                    format!("#{}", self.put(format!("ORIENTED_CLOSED_SHELL('',*,#{s},.F.)")))
                })
                .collect();
            self.put(format!("BREP_WITH_VOIDS('',#{o},({}))", vs.join(",")))
        };
        self.solids.push(id);
    }
    fn text(mut self) -> String {
        let mm = self.put("(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.))".into());
        let rad = self.put("(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.))".into());
        let (len, ang) = if self.inch {
            let m = self.put(format!("LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#{mm})"));
            let e = self.put("DIMENSIONAL_EXPONENTS(1.,0.,0.,0.,0.,0.,0.)".into());
            let inch = self.put(format!("(CONVERSION_BASED_UNIT('INCH',#{m})LENGTH_UNIT()NAMED_UNIT(#{e}))"));
            let m = self.put(format!("PLANE_ANGLE_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE({}),#{rad})", W::num(PI / 180.0)));
            let e = self.put("DIMENSIONAL_EXPONENTS(0.,0.,0.,0.,0.,0.,0.)".into());
            let deg = self.put(format!("(CONVERSION_BASED_UNIT('DEGREE',#{m})NAMED_UNIT(#{e})PLANE_ANGLE_UNIT())"));
            (inch, deg)
        } else {
            (mm, rad)
        };
        let ctx =
            self.put(format!("(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#{len},#{ang}))REPRESENTATION_CONTEXT('',''))"));
        let ss: Vec<String> = self.solids.iter().map(|s| format!("#{s}")).collect();
        self.put(format!("ADVANCED_BREP_SHAPE_REPRESENTATION('',({}),#{ctx})", ss.join(",")));
        let mut t = String::from("ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nENDSEC;\nDATA;\n");
        for (i, r) in self.recs.iter().enumerate() {
            t.push_str(&format!("#{}={r};\n", i + 1));
        }
        t.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
        t
    }
}

/// Planar faces of a polyhedron, each listed counter-clockwise seen from outside, sharing straight edges; `holes`
/// adds loops to some faces. Returns the faces.
fn polyhedron(w: &mut W, v: &[V3], faces: &[[usize; 4]], holes: Vec<(usize, Lp)>) -> Vec<usize> {
    polyhedron_with(w, v, faces, holes, None)
}

/// As `polyhedron`, face `bilinear` written as a B-spline surface of degree 1 through its corners.
fn polyhedron_with(w: &mut W, v: &[V3], faces: &[[usize; 4]], holes: Vec<(usize, Lp)>, bilinear: Option<usize>) -> Vec<usize> {
    let vx: Vec<usize> = v.iter().map(|&p| w.vx(p)).collect();
    let mut edges: HashMap<(usize, usize), usize> = HashMap::new();
    let mut holes: Vec<Option<(usize, Lp)>> = holes.into_iter().map(Some).collect();
    let mut out = Vec::new();
    for (fi, f) in faces.iter().enumerate() {
        let mut n = [0.0; 3];
        for k in 0..4 {
            n = add(n, cross(v[f[k]], v[f[(k + 1) % 4]]));
        }
        let s = if bilinear == Some(fi) {
            w.bilinear(v[f[0]], v[f[1]], v[f[2]], v[f[3]])
        } else {
            w.plane(v[f[0]], normalize(n), normalize(sub(v[f[1]], v[f[0]])))
        };
        let mut lp = Vec::new();
        for k in 0..4 {
            let (i, j) = (f[k], f[(k + 1) % 4]);
            let key = (i.min(j), i.max(j));
            let e = match edges.get(&key) {
                Some(&e) => e,
                None => {
                    let e = w.line(vx[key.0], vx[key.1], v[key.0], v[key.1]);
                    edges.insert(key, e);
                    e
                }
            };
            lp.push((e, i < j));
        }
        let mut loops = vec![Lp::E(lp)];
        for h in holes.iter_mut() {
            if h.as_ref().is_some_and(|(i, _)| *i == fi)
                && let Some((_, l)) = h.take()
            {
                loops.push(l);
            }
        }
        out.push(w.face(s, true, &loops));
    }
    out
}

/// A box's corners (index x + 2y + 4z) and its faces counter-clockwise from outside: −z, +z, −y, +y, −x, +x.
fn corners(lo: V3, hi: V3) -> (Vec<V3>, [[usize; 4]; 6]) {
    let v = (0..8)
        .map(|i| [if i & 1 == 0 { lo[0] } else { hi[0] }, if i & 2 == 0 { lo[1] } else { hi[1] }, if i & 4 == 0 { lo[2] } else { hi[2] }])
        .collect();
    (v, [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]])
}

/// ∫_a^b f to rounding: 400 panels of 16-point Gauss–Legendre.
fn quad(a: f64, b: f64, f: impl Fn(f64) -> f64) -> f64 {
    let g = Gauss::new();
    let n = 400;
    let h = (b - a) / n as f64;
    let mut s = 0.0;
    for i in 0..n {
        let m = a + h * (i as f64 + 0.5);
        for k in 0..NODES {
            s += g.w[k] * f(m + 0.5 * h * g.x[k]) * 0.5 * h;
        }
    }
    s
}

struct Case {
    name: &'static str,
    build: fn(&mut W),
    volume: f64,
    area: f64,
    bbox: (V3, V3),
}

fn cube(w: &mut W) {
    let (v, f) = corners([0.0; 3], [2.0, 3.0, 5.0]);
    let faces = polyhedron(w, &v, &f, vec![]);
    w.solid(&faces, &[]);
}

fn hollow_cube(w: &mut W) {
    let (v, f) = corners([0.0; 3], [3.0; 3]);
    let outer = polyhedron(w, &v, &f, vec![]);
    let (v, f) = corners([1.0; 3], [2.0; 3]);
    let inner = polyhedron(w, &v, &f, vec![]);
    w.solid(&outer, &[inner]);
}

const R: f64 = 7.0;
const H: f64 = 11.0;

/// A cylinder of radius R and height H; its side bounded by its two circles alone, or with a seam between them.
fn cylinder(w: &mut W, seam: bool) {
    let (v0, v1) = (w.vx([R, 0.0, 0.0]), w.vx([R, 0.0, H]));
    let cb = w.circle(v0, v0, [0.0; 3], Z, X, R);
    let ct = w.circle(v1, v1, [0.0, 0.0, H], Z, X, R);
    // the bottom plane faces up, its face down
    let s = w.plane([0.0; 3], Z, X);
    let bottom = w.face(s, false, &[Lp::E(vec![(cb, false)])]);
    let s = w.plane([0.0, 0.0, H], Z, X);
    let top = w.face(s, true, &[Lp::E(vec![(ct, true)])]);
    let s = w.cylinder([0.0, 0.0, -3.0], Z, Y, R);
    let loops = if seam {
        let e = w.line(v0, v1, [R, 0.0, 0.0], [R, 0.0, H]);
        vec![Lp::E(vec![(cb, true), (e, true), (ct, false), (e, false)])]
    } else {
        vec![Lp::E(vec![(cb, true)]), Lp::E(vec![(ct, false)])]
    };
    let side = w.face(s, true, &loops);
    w.solid(&[bottom, top, side], &[]);
}

/// A cone of base radius R and height H, its apex up: the side's apex a vertex loop, or nothing.
fn cone(w: &mut W, apex: bool) {
    let v0 = w.vx([R, 0.0, 0.0]);
    let cb = w.circle(v0, v0, [0.0; 3], Z, X, R);
    let s = w.plane([0.0; 3], [0.0, 0.0, -1.0], X);
    let bottom = w.face(s, true, &[Lp::E(vec![(cb, false)])]);
    // radius R at the base, widening down the axis −z
    let s = w.cone([0.0; 3], [0.0, 0.0, -1.0], X, R, (R / H).atan());
    let mut loops = vec![Lp::E(vec![(cb, true)])];
    if apex {
        let a = w.vx([0.0, 0.0, H]);
        loops.push(Lp::V(a));
    }
    let side = w.face(s, true, &loops);
    w.solid(&[bottom, side], &[]);
}

/// Half of that cone, y ≥ 0, cut by the plane through its axis: its side's loop runs up one generator to the apex
/// and down another.
fn half_cone(w: &mut W) {
    half_cone_to(w, H)
}

/// The half cone, its generators meeting at height `top` (the apex's H, or a little past it).
fn half_cone_to(w: &mut W, top: f64) {
    let (pa, pb, pt) = ([R, 0.0, 0.0], [-R, 0.0, 0.0], [0.0, 0.0, top]);
    let (a, b, t) = (w.vx(pa), w.vx(pb), w.vx(pt));
    let arc = w.circle(a, b, [0.0; 3], Z, X, R);
    let up = w.line(a, t, pa, pt);
    let down = w.line(t, b, pt, pb);
    let across = w.line(b, a, pb, pa);
    let s = w.cone([0.0; 3], [0.0, 0.0, -1.0], X, R, (R / H).atan());
    let side = w.face(s, true, &[Lp::E(vec![(arc, true), (down, false), (up, false)])]);
    let s = w.plane([0.0; 3], [0.0, -1.0, 0.0], X);
    let cut = w.face(s, true, &[Lp::E(vec![(up, true), (down, true), (across, true)])]);
    let s = w.plane([0.0; 3], [0.0, 0.0, -1.0], X);
    let base = w.face(s, true, &[Lp::E(vec![(across, false), (arc, false)])]);
    w.solid(&[side, cut, base], &[]);
}

const R2: f64 = 4.0;

/// A frustum from radius R2 at the bottom to R at the top, height H.
fn frustum(w: &mut W) {
    let (v0, v1) = (w.vx([R2, 0.0, 0.0]), w.vx([R, 0.0, H]));
    let cb = w.circle(v0, v0, [0.0; 3], Z, X, R2);
    let ct = w.circle(v1, v1, [0.0, 0.0, H], Z, X, R);
    let s = w.plane([0.0; 3], [0.0, 0.0, -1.0], X);
    let bottom = w.face(s, true, &[Lp::E(vec![(cb, false)])]);
    let s = w.plane([0.0, 0.0, H], Z, X);
    let top = w.face(s, true, &[Lp::E(vec![(ct, true)])]);
    let s = w.cone([0.0; 3], Z, X, R2, ((R - R2) / H).atan());
    let side = w.face(s, true, &[Lp::E(vec![(cb, true)]), Lp::E(vec![(ct, false)])]);
    w.solid(&[bottom, top, side], &[]);
}

const C: V3 = [1.0, -2.0, 0.5];

/// A whole sphere of radius R about C: one face, closed by a vertex loop at an arbitrary point of it, or by none.
fn sphere(w: &mut W, vertex: bool) {
    let s = w.sphere(C, R);
    let loops = if vertex {
        let (t, f) = (1.1f64, 0.7f64);
        let v = w.vx(add(C, [R * t.sin() * f.cos(), R * t.sin() * f.sin(), R * t.cos()]));
        vec![Lp::V(v)]
    } else {
        vec![]
    };
    let f = w.face(s, true, &loops);
    w.solid(&[f], &[]);
}

/// The part of a sphere of radius R about the origin below the plane z = h.
fn cut_sphere(w: &mut W, h: f64) {
    let rho = (R * R - h * h).sqrt();
    let v = w.vx([rho, 0.0, h]);
    let c = w.circle(v, v, [0.0, 0.0, h], Z, X, rho);
    let s = w.sphere([0.0; 3], R);
    let cap = w.face(s, true, &[Lp::E(vec![(c, false)])]);
    let s = w.plane([0.0, 0.0, h], Z, X);
    let lid = w.face(s, true, &[Lp::E(vec![(c, true)])]);
    w.solid(&[cap, lid], &[]);
}

const TR: f64 = 20.0;
const TM: f64 = 5.0;

/// A whole torus: one face, closed by a parallel and a meridian each run both ways from their one vertex, or by
/// nothing.
fn torus(w: &mut W, seams: bool) {
    let s = w.torus([0.0; 3], Z, X, TR, TM);
    let loops = if seams {
        let v = w.vx([TR + TM, 0.0, 0.0]);
        let p = w.circle(v, v, [0.0; 3], Z, X, TR + TM);
        let m = w.circle(v, v, [TR, 0.0, 0.0], [0.0, -1.0, 0.0], X, TM);
        vec![Lp::E(vec![(p, true), (m, true), (p, false), (m, false)])]
    } else {
        vec![]
    };
    let f = w.face(s, true, &loops);
    w.solid(&[f], &[]);
}

/// A quarter of a torus's tube (round its axis from +x to +y), capped by two discs: its torus face bounded by two
/// meridians, each going round the tube.
fn elbow(w: &mut W) {
    let (v0, v1) = (w.vx([TR + TM, 0.0, 0.0]), w.vx([0.0, TR + TM, 0.0]));
    let m0 = w.circle(v0, v0, [TR, 0.0, 0.0], [0.0, -1.0, 0.0], X, TM);
    let m1 = w.circle(v1, v1, [0.0, TR, 0.0], X, Y, TM);
    let s = w.torus([0.0; 3], Z, X, TR, TM);
    let tube = w.face(s, true, &[Lp::E(vec![(m0, false)]), Lp::E(vec![(m1, true)])]);
    let s = w.plane([TR, 0.0, 0.0], [0.0, -1.0, 0.0], X);
    let c0 = w.face(s, true, &[Lp::E(vec![(m0, true)])]);
    let s = w.plane([0.0, TR, 0.0], [-1.0, 0.0, 0.0], Y);
    let c1 = w.face(s, true, &[Lp::E(vec![(m1, false)])]);
    w.solid(&[tube, c0, c1], &[]);
}

/// The outer (or inner) half of a torus's tube, closed by the cylinder of radius R through the tube's centre: its
/// torus face a band all round the axis between two parallels.
fn half_torus(w: &mut W, outer: bool) {
    let (vt, vb) = (w.vx([TR, 0.0, TM]), w.vx([TR, 0.0, -TM]));
    let ct = w.circle(vt, vt, [0.0, 0.0, TM], Z, X, TR);
    let cb = w.circle(vb, vb, [0.0, 0.0, -TM], Z, X, TR);
    let s = w.torus([0.0; 3], Z, X, TR, TM);
    let tube = if outer {
        w.face(s, true, &[Lp::E(vec![(cb, true)]), Lp::E(vec![(ct, false)])])
    } else {
        w.face(s, true, &[Lp::E(vec![(ct, true)]), Lp::E(vec![(cb, false)])])
    };
    let s = w.cylinder([0.0; 3], Z, X, TR);
    let wall = if outer {
        w.face(s, false, &[Lp::E(vec![(cb, false)]), Lp::E(vec![(ct, true)])])
    } else {
        w.face(s, true, &[Lp::E(vec![(cb, true)]), Lp::E(vec![(ct, false)])])
    };
    w.solid(&[tube, wall], &[]);
}

const SR: f64 = 3.0;
const SM: f64 = 5.0;
/// The upper half of a spindle torus (major radius below the minor), closed by a disc in its middle plane: of its
/// outer part (the apple, its top dimpled down to the axis), or of its inner part (the lemon, whose torus normal
/// points out of it too).
fn spindle(w: &mut W, lemon: bool) {
    let rho = if lemon { SM - SR } else { SM + SR };
    let v = w.vx([rho, 0.0, 0.0]);
    let c = w.circle(v, v, [0.0; 3], Z, X, rho);
    let s = w.torus([0.0; 3], Z, X, SR, SM);
    let top = w.face(s, true, &[Lp::E(vec![(c, true)])]);
    let s = w.plane([0.0; 3], [0.0, 0.0, -1.0], X);
    let lid = w.face(s, true, &[Lp::E(vec![(c, false)])]);
    w.solid(&[top, lid], &[]);
}

const CR: f64 = 10.0;
const CH: f64 = 20.0;
const CH_R: f64 = 4.0;
const PIECES: usize = 512;

/// Where a hole of radius CH_R along x meets the cylinder of radius CR along z, on the side `s` (±1) of x: the point
/// and its derivative at θ (y = r cos θ, z = r sin θ).
fn meet(s: f64, t: f64) -> (V3, V3) {
    let (sn, cs) = t.sin_cos();
    let q = (CR * CR - CH_R * CH_R * cs * cs).sqrt();
    ([s * q, CH_R * cs, CH_R * sn], [s * CH_R * CH_R * cs * sn / q, -CH_R * sn, CH_R * cs])
}

/// A cylinder of radius CR and height 2 CH about the origin, with a hole of radius CH_R across it along x: the
/// holes' edges cubic B-splines through Hermite pieces of the exact curves (to about 1e-10 mm).
fn cross_hole(w: &mut W) {
    let h = TAU / PIECES as f64;
    let knots: Vec<f64> = (0..=PIECES).map(|i| i as f64 * h).collect();
    let mut hole_edges = Vec::new();
    for s in [1.0, -1.0] {
        let mut ctrl = Vec::new();
        for i in 0..PIECES {
            let (p0, d0) = meet(s, i as f64 * h);
            let (p1, d1) = meet(s, (i + 1) as f64 * h);
            ctrl.push(p0);
            ctrl.push(add(p0, scale(d0, h / 3.0)));
            ctrl.push(sub(p1, scale(d1, h / 3.0)));
        }
        ctrl.push(meet(s, TAU).0);
        let v = w.vx(meet(s, 0.0).0);
        hole_edges.push(w.bspline(v, v, &ctrl, &knots));
    }
    let (gp, gm) = (hole_edges[0], hole_edges[1]);
    let (v0, v1) = (w.vx([CR, 0.0, -CH]), w.vx([CR, 0.0, CH]));
    let cb = w.circle(v0, v0, [0.0, 0.0, -CH], Z, X, CR);
    let ct = w.circle(v1, v1, [0.0, 0.0, CH], Z, X, CR);
    let s = w.plane([0.0, 0.0, -CH], Z, X);
    let bottom = w.face(s, false, &[Lp::E(vec![(cb, false)])]);
    let s = w.plane([0.0, 0.0, CH], Z, X);
    let top = w.face(s, true, &[Lp::E(vec![(ct, true)])]);
    let s = w.cylinder([0.0; 3], Z, X, CR);
    let side = w.face(s, true, &[Lp::E(vec![(cb, true)]), Lp::E(vec![(ct, false)]), Lp::E(vec![(gp, false)]), Lp::E(vec![(gm, true)])]);
    let s = w.cylinder([0.0; 3], X, Y, CH_R);
    let hole = w.face(s, false, &[Lp::E(vec![(gp, true)]), Lp::E(vec![(gm, false)])]);
    w.solid(&[bottom, top, side, hole], &[]);
}

/// A 40 × 30 × 10 plate with a hole of radius 3 countersunk at 45° to radius 6 at the top.
fn countersunk(w: &mut W) {
    let (r, rc, t) = (3.0, 6.0, 10.0);
    let d = rc - r;
    let (vt, vm, vb) = (w.vx([rc, 0.0, t]), w.vx([r, 0.0, t - d]), w.vx([r, 0.0, 0.0]));
    let c_top = w.circle(vt, vt, [0.0, 0.0, t], Z, X, rc);
    let c_mid = w.circle(vm, vm, [0.0, 0.0, t - d], Z, X, r);
    let c_bot = w.circle(vb, vb, [0.0; 3], Z, X, r);
    let (v, f) = corners([-20.0, -15.0, 0.0], [20.0, 15.0, t]);
    let mut faces = polyhedron(w, &v, &f, vec![(0, Lp::E(vec![(c_bot, true)])), (1, Lp::E(vec![(c_top, false)]))]);
    let s = w.cone([0.0, 0.0, t - d], Z, X, r, PI / 4.0);
    faces.push(w.face(s, false, &[Lp::E(vec![(c_top, true)]), Lp::E(vec![(c_mid, false)])]));
    let s = w.cylinder([0.0; 3], Z, X, r);
    faces.push(w.face(s, false, &[Lp::E(vec![(c_mid, true)]), Lp::E(vec![(c_bot, false)])]));
    w.solid(&faces, &[]);
}

/// A cylinder of radius R and height H whose side is `kind`: a rational B-spline surface, an extrusion of a circle,
/// or a revolution of a line.
fn param_cylinder(w: &mut W, kind: usize) {
    let (v0, v1) = (w.vx([R, 0.0, 0.0]), w.vx([R, 0.0, H]));
    let cb = w.circle(v0, v0, [0.0; 3], Z, X, R);
    let ct = w.circle(v1, v1, [0.0, 0.0, H], Z, X, R);
    let s = w.plane([0.0; 3], Z, X);
    let bottom = w.face(s, false, &[Lp::E(vec![(cb, false)])]);
    let s = w.plane([0.0, 0.0, H], Z, X);
    let top = w.face(s, true, &[Lp::E(vec![(ct, true)])]);
    let s = match kind {
        0 => {
            let ring = [[1.0, 0.0], [1.0, 1.0], [0.0, 1.0], [-1.0, 1.0], [-1.0, 0.0], [-1.0, -1.0], [0.0, -1.0], [1.0, -1.0], [1.0, 0.0]];
            let control: Vec<Vec<V3>> = ring.iter().map(|q| vec![[R * q[0], R * q[1], 0.0], [R * q[0], R * q[1], H]]).collect();
            let weights: Vec<Vec<f64>> = (0..9).map(|i| vec![if i % 2 == 1 { 0.5f64.sqrt() } else { 1.0 }; 2]).collect();
            w.nurbs(2, 1, &control, &weights, &[3, 2, 2, 2, 3], &[0.0, 0.25, 0.5, 0.75, 1.0], &[2, 2], &[0.0, 1.0])
        }
        1 => {
            let c = w.circle_curve([0.0; 3], Z, X, R);
            w.extrusion(c, Z, H)
        }
        _ => {
            let l = w.line_curve([R, 0.0, -2.0], Z);
            w.revolution(l, [0.0; 3], Z)
        }
    };
    let side = w.face(s, true, &[Lp::E(vec![(cb, true)]), Lp::E(vec![(ct, false)])]);
    w.solid(&[bottom, top, side], &[]);
}

/// A box with its top a B-spline surface of degree 1.
fn bilinear_box(w: &mut W) {
    let (v, f) = corners([0.0; 3], [2.0, 3.0, 5.0]);
    let faces = polyhedron_with(w, &v, &f, vec![], Some(1));
    w.solid(&faces, &[]);
}

/// A sphere of radius R about the origin as a surface of revolution of a rational semicircle from its south pole to
/// its north: whole (`cut` None), or the part below (`above` false) or above the plane z = cut.
fn revolved_sphere(w: &mut W, cut: Option<f64>, above: bool) {
    let h = 0.5f64.sqrt();
    let prof = w.nurbs_curve(
        2,
        &[[0.0, 0.0, -R], [R, 0.0, -R], [R, 0.0, 0.0], [R, 0.0, R], [0.0, 0.0, R]],
        &[1.0, h, 1.0, h, 1.0],
        &[3, 2, 3],
        &[0.0, 0.5, 1.0],
    );
    let s = w.revolution(prof, [0.0; 3], Z);
    let Some(c) = cut else {
        let f = w.face(s, true, &[]);
        w.solid(&[f], &[]);
        return;
    };
    let rho = (R * R - c * c).sqrt();
    let v = w.vx([rho, 0.0, c]);
    let e = w.circle(v, v, [0.0, 0.0, c], Z, X, rho);
    let cap = w.face(s, true, &[Lp::E(vec![(e, above)])]);
    let p = w.plane([0.0, 0.0, c], Z, X);
    let lid = w.face(p, !above, &[Lp::E(vec![(e, !above)])]);
    w.solid(&[cap, lid], &[]);
}

fn cases() -> Vec<Case> {
    let (r, h, r2) = (R, H, R2);
    let slant = |a: f64, b: f64| ((b - a) * (b - a) + h * h).sqrt();
    let cut = |c: f64| PI * (r * r * c - c * c * c / 3.0 + 2.0 * r * r * r / 3.0);
    let cut_area = |c: f64| 2.0 * PI * r * (r + c) + PI * (r * r - c * c);
    let rho = |c: f64| (r * r - c * c).sqrt();
    let (tr, tm) = (TR, TM);
    let hole_v = quad(-PI / 2.0, PI / 2.0, |f| 4.0 * CH_R * CH_R * f.cos() * f.cos() * (CR * CR - CH_R * CH_R * f.sin() * f.sin()).sqrt());
    let hole_cap = quad(-PI / 2.0, PI / 2.0, |f| 2.0 * CR * CH_R * CH_R * f.cos() * f.cos() / (CR * CR - CH_R * CH_R * f.sin() * f.sin()).sqrt());
    let hole_wall = quad(0.0, TAU, |t| 2.0 * CH_R * (CR * CR - CH_R * CH_R * t.cos() * t.cos()).sqrt());
    let ring = [-(tr + tm), -(tr + tm), -tm];
    // a spindle torus: its outer part is ρ ≤ R + s (s = √(r² − z²)) for |z| ≤ h = √(r² − R²) and R − s ≤ ρ ≤ R + s
    // above it; its inner part ρ ≤ s − R for |z| ≤ h. The areas are 2πr ∫ |R + r cos v| dv, cos v_m = −R/r.
    let (sr, sm) = (SR, SM);
    let sh = (sm * sm - sr * sr).sqrt();
    let vm = (-sr / sm).acos();
    let core = 2.0 * sh * (sr * sr + sm * sm) - 2.0 * sh.powi(3) / 3.0;
    let side = 2.0 * sr * (sh * sr + sm * sm * (sh / sm).asin());
    let apple = PI * (core + side) + 8.0 * PI * sr * (PI * sm * sm / 4.0 - sh * sr / 2.0 - sm * sm / 2.0 * (sh / sm).asin());
    let lemon = PI * (core - side);
    let apple_area = 2.0 * PI * sm * (2.0 * sr * vm + 2.0 * sm * vm.sin());
    let lemon_area = 2.0 * PI * sm * (2.0 * sm * vm.sin() - 2.0 * sr * (PI - vm));
    vec![
        Case {
            name: "half a spindle torus's apple",
            build: |w| spindle(w, false),
            volume: apple / 2.0,
            area: apple_area / 2.0 + PI * (sr + sm) * (sr + sm),
            bbox: ([-(sr + sm), -(sr + sm), 0.0], [sr + sm, sr + sm, sm]),
        },
        Case {
            name: "half a spindle torus's lemon",
            build: |w| spindle(w, true),
            volume: lemon / 2.0,
            area: lemon_area / 2.0 + PI * (sm - sr) * (sm - sr),
            bbox: ([-(sm - sr), -(sm - sr), 0.0], [sm - sr, sm - sr, sh]),
        },
        Case { name: "box", build: cube, volume: 30.0, area: 62.0, bbox: ([0.0; 3], [2.0, 3.0, 5.0]) },
        Case { name: "hollow cube", build: hollow_cube, volume: 26.0, area: 60.0, bbox: ([0.0; 3], [3.0; 3]) },
        Case {
            name: "cylinder",
            build: |w| cylinder(w, false),
            volume: PI * r * r * h,
            area: 2.0 * PI * r * (r + h),
            bbox: ([-r, -r, 0.0], [r, r, h]),
        },
        Case {
            name: "cylinder with a seam",
            build: |w| cylinder(w, true),
            volume: PI * r * r * h,
            area: 2.0 * PI * r * (r + h),
            bbox: ([-r, -r, 0.0], [r, r, h]),
        },
        Case {
            name: "cone",
            build: |w| cone(w, false),
            volume: PI * r * r * h / 3.0,
            area: PI * r * r + PI * r * slant(0.0, r),
            bbox: ([-r, -r, 0.0], [r, r, h]),
        },
        Case {
            name: "cone, apex a vertex",
            build: |w| cone(w, true),
            volume: PI * r * r * h / 3.0,
            area: PI * r * r + PI * r * slant(0.0, r),
            bbox: ([-r, -r, 0.0], [r, r, h]),
        },
        Case {
            name: "frustum",
            build: frustum,
            volume: PI * h * (r2 * r2 + r2 * r + r * r) / 3.0,
            area: PI * (r2 * r2 + r * r) + PI * (r2 + r) * slant(r2, r),
            bbox: ([-r, -r, 0.0], [r, r, h]),
        },
        Case {
            name: "sphere",
            build: |w| sphere(w, true),
            volume: 4.0 * PI * r * r * r / 3.0,
            area: 4.0 * PI * r * r,
            bbox: (sub(C, [r; 3]), add(C, [r; 3])),
        },
        Case {
            name: "sphere, no loop",
            build: |w| sphere(w, false),
            volume: 4.0 * PI * r * r * r / 3.0,
            area: 4.0 * PI * r * r,
            bbox: (sub(C, [r; 3]), add(C, [r; 3])),
        },
        Case {
            name: "half a cone, its loop through the apex",
            build: half_cone,
            volume: PI * r * r * h / 6.0,
            area: PI * r * slant(0.0, r) / 2.0 + PI * r * r / 2.0 + r * h,
            bbox: ([-r, 0.0, 0.0], [r, r, h]),
        },
        Case {
            name: "sphere cut through its centre",
            build: |w| cut_sphere(w, 0.0),
            volume: cut(0.0),
            area: cut_area(0.0),
            bbox: ([-r, -r, -r], [r, r, 0.0]),
        },
        Case {
            name: "sphere cut above its centre",
            build: |w| cut_sphere(w, 3.0),
            volume: cut(3.0),
            area: cut_area(3.0),
            bbox: ([-r, -r, -r], [r, r, 3.0]),
        },
        Case {
            name: "sphere cut below its centre",
            build: |w| cut_sphere(w, -2.5),
            volume: cut(-2.5),
            area: cut_area(-2.5),
            bbox: ([-rho(-2.5), -rho(-2.5), -r], [rho(-2.5), rho(-2.5), -2.5]),
        },
        Case {
            name: "torus",
            build: |w| torus(w, true),
            volume: 2.0 * PI * PI * tr * tm * tm,
            area: 4.0 * PI * PI * tr * tm,
            bbox: (ring, scale(ring, -1.0)),
        },
        Case {
            name: "torus, no loop",
            build: |w| torus(w, false),
            volume: 2.0 * PI * PI * tr * tm * tm,
            area: 4.0 * PI * PI * tr * tm,
            bbox: (ring, scale(ring, -1.0)),
        },
        Case {
            name: "quarter torus elbow",
            build: elbow,
            volume: PI * PI * tr * tm * tm / 2.0,
            area: PI * PI * tr * tm + 2.0 * PI * tm * tm,
            bbox: ([0.0, 0.0, -tm], [tr + tm, tr + tm, tm]),
        },
        Case {
            name: "outer half torus",
            build: |w| half_torus(w, true),
            volume: PI * PI * tr * tm * tm + 4.0 * PI * tm * tm * tm / 3.0,
            area: 2.0 * PI * PI * tr * tm + 4.0 * PI * tm * tm + 4.0 * PI * tr * tm,
            bbox: (ring, scale(ring, -1.0)),
        },
        Case {
            name: "inner half torus",
            build: |w| half_torus(w, false),
            volume: PI * PI * tr * tm * tm - 4.0 * PI * tm * tm * tm / 3.0,
            area: 2.0 * PI * PI * tr * tm - 4.0 * PI * tm * tm + 4.0 * PI * tr * tm,
            bbox: ([-tr, -tr, -tm], [tr, tr, tm]),
        },
        Case {
            name: "cylinder with a cross hole",
            build: cross_hole,
            volume: PI * CR * CR * 2.0 * CH - hole_v,
            area: 2.0 * PI * CR * CR + 2.0 * PI * CR * 2.0 * CH - 2.0 * hole_cap + hole_wall,
            bbox: ([-CR, -CR, -CH], [CR, CR, CH]),
        },
        Case {
            name: "B-spline cylinder",
            build: |w| param_cylinder(w, 0),
            volume: PI * r * r * h,
            area: 2.0 * PI * r * (r + h),
            bbox: ([-r, -r, 0.0], [r, r, h]),
        },
        Case {
            name: "extruded cylinder",
            build: |w| param_cylinder(w, 1),
            volume: PI * r * r * h,
            area: 2.0 * PI * r * (r + h),
            bbox: ([-r, -r, 0.0], [r, r, h]),
        },
        Case {
            name: "revolved cylinder",
            build: |w| param_cylinder(w, 2),
            volume: PI * r * r * h,
            area: 2.0 * PI * r * (r + h),
            bbox: ([-r, -r, 0.0], [r, r, h]),
        },
        Case { name: "box with a B-spline top", build: bilinear_box, volume: 30.0, area: 62.0, bbox: ([0.0; 3], [2.0, 3.0, 5.0]) },
        Case {
            name: "revolved sphere",
            build: |w| revolved_sphere(w, None, false),
            volume: 4.0 * PI * r * r * r / 3.0,
            area: 4.0 * PI * r * r,
            bbox: ([-r; 3], [r; 3]),
        },
        Case {
            name: "revolved sphere cut, below",
            build: |w| revolved_sphere(w, Some(3.0), false),
            volume: cut(3.0),
            area: cut_area(3.0),
            bbox: ([-r, -r, -r], [r, r, 3.0]),
        },
        Case {
            name: "revolved sphere cut, above",
            build: |w| revolved_sphere(w, Some(3.0), true),
            volume: 4.0 * PI * r * r * r / 3.0 - cut(3.0),
            area: 4.0 * PI * r * r - 2.0 * PI * r * (r + 3.0) + PI * (r * r - 9.0),
            bbox: ([-rho(3.0), -rho(3.0), 3.0], [rho(3.0), rho(3.0), r]),
        },
        Case {
            name: "countersunk plate",
            build: countersunk,
            volume: 12000.0 - 126.0 * PI,
            area: 3800.0 - 3.0 * PI + 27.0 * 2f64.sqrt() * PI,
            bbox: ([-20.0, -15.0, 0.0], [20.0, 15.0, 10.0]),
        },
    ]
}

/// Every closed-form solid, as written and also turned and in inches and degrees: one closed body, its volume and
/// area to 1e-9 of the exact ones, no gap, and (as written) its box.
#[test]
fn closed_form_solids() {
    let mut bad = Vec::new();
    for case in cases() {
        let mut worst = (0.0f64, 0.0f64, 0.0f64);
        for (turned, inch) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut w = W::new(turned, inch);
            (case.build)(&mut w);
            let text = w.text();
            let m = read(&text).unwrap();
            assert_eq!((m.malformed, m.unread.len()), (0, 0), "{}: {:?} {:?}", case.name, m.faults, m.unread);
            let ms = measure(&m);
            let tag = format!("{}{}{}", case.name, if turned { ", turned" } else { "" }, if inch { ", in inches" } else { "" });
            let [b] = &ms.bodies[..] else { panic!("{tag}: {} bodies", ms.bodies.len()) };
            let size = norm(sub(case.bbox.1, case.bbox.0));
            let rel = |x: &Result<f64, String>, want: f64| x.clone().map(|x| (x - want).abs() / want);
            let (dv, da) = (rel(&b.volume, case.volume), rel(&b.area, case.area));
            worst = (
                worst.0.max(*dv.as_ref().unwrap_or(&1.0)),
                worst.1.max(*da.as_ref().unwrap_or(&1.0)),
                worst.2.max(b.edge_gap.max(b.vertex_gap) / size),
            );
            let ok = b.closed
                && b.open_edges == 0
                && dv.as_ref().is_ok_and(|d| *d <= 1e-9)
                && da.as_ref().is_ok_and(|d| *d <= 1e-9)
                && b.vertex_gap <= 1e-9 * size
                && b.edge_gap <= 1e-8 * size;
            let boxed =
                turned || b.bbox.is_some_and(|(lo, hi)| norm(sub(lo, case.bbox.0)) <= 1e-9 * size && norm(sub(hi, case.bbox.1)) <= 1e-9 * size);
            if !ok || !boxed {
                bad.push(format!(
                    "{tag}: closed {} ({} open), volume {:?} (off {dv:?}), area {:?} (off {da:?}), gaps {:.1e} {:.1e}, box {:?}",
                    b.closed, b.open_edges, b.volume, b.area, b.vertex_gap, b.edge_gap, b.bbox
                ));
            }
        }
        println!("{:<30} volume off {:.1e}, area off {:.1e}, gaps {:.1e} of its size", case.name, worst.0, worst.1, worst.2);
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

/// The hollow cube is one body: an outer shell and a void.
#[test]
fn a_void_is_one_body_with_its_volume_taken_off() {
    let mut w = W::new(false, false);
    hollow_cube(&mut w);
    let ms = measure(&read(&w.text()).unwrap());
    let [b] = &ms.bodies[..] else { panic!("{} bodies", ms.bodies.len()) };
    assert_eq!((b.shells, b.voids, b.closed), (2, 1, true));
    assert!((b.volume.as_ref().unwrap() - 26.0).abs() < 1e-12);
    assert_eq!(b.faces.get("plane"), Some(&12));
}

/// An edge used twice the same way, or once, leaves its body open and its volume unmeasured.
#[test]
fn an_open_shell_has_no_volume() {
    let mut w = W::new(false, false);
    let (v, f) = corners([0.0; 3], [1.0; 3]);
    let faces = polyhedron(&mut w, &v, &f, vec![]);
    w.solid(&faces[..5], &[]);
    let ms = measure(&read(&w.text()).unwrap());
    let b = &ms.bodies[0];
    assert!(!b.closed && b.open_edges == 4, "{b:?}");
    assert!(b.volume.as_ref().is_err_and(|e| e.contains("not closed")), "{b:?}");
}

/// A STEP file is untrusted: reading and measuring a broken one gives errors and counts, never a panic or a hang.
/// Each closed-form solid's text, broken in a few seeded ways: a record dropped, a number made 0, −1, huge, tiny or
/// negative, a reference pointed at another record, the text cut short.
#[test]
fn broken_solids_never_panic() {
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n.max(1) as u64) as usize
    };
    let (mut runs, mut changed) = (0, 0);
    for case in cases().into_iter().filter(|c| c.name != "cylinder with a cross hole") {
        let mut w = W::new(true, true);
        (case.build)(&mut w);
        let text = w.text();
        let lines: Vec<&str> = text.lines().collect();
        let whole = format!("{:?}", measure(&read(&text).unwrap()).bodies.iter().map(|b| (b.closed, b.volume.clone())).collect::<Vec<_>>());
        for k in (0..12).map(|i| i % 6) {
            let mut ls: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
            let data: Vec<usize> = (0..ls.len()).filter(|&i| ls[i].starts_with('#')).collect();
            for _ in 0..3 {
                let i = data[next(data.len())];
                match k {
                    0 => ls[i] = String::new(),
                    1 | 2 => {
                        // a number in the record, made something else
                        let l = ls[i].clone();
                        let at: Vec<usize> =
                            l.match_indices(|c: char| c.is_ascii_digit()).map(|(j, _)| j).filter(|&j| j > l.find('=').unwrap_or(0)).collect();
                        if let Some(&j) = at.get(next(at.len().max(1))) {
                            let end = l[j..].find(|c: char| !(c.is_ascii_digit() || c == '.' || c == 'E' || c == '-')).map_or(l.len(), |e| j + e);
                            let start = if l[..j].ends_with('#') {
                                j
                            } else {
                                l[..j].rfind(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-')).map_or(j, |s| s + 1)
                            };
                            let by = ["0.", "-1.", "1.E300", "1.E-300", "-0.", "7.", "3"][next(7)];
                            let by = if l[..start].ends_with('#') { (1 + next(lines.len())).to_string() } else { by.to_string() };
                            ls[i] = format!("{}{by}{}", &l[..start], &l[end..]);
                        }
                    }
                    3 => {
                        // a reference to another record
                        let l = ls[i].clone();
                        if let Some(j) = l[1..].find('#').map(|j| j + 2) {
                            let end = l[j..].find(|c: char| !c.is_ascii_digit()).map_or(l.len(), |e| j + e);
                            ls[i] = format!("{}{}{}", &l[..j], 1 + next(lines.len()), &l[end..]);
                        }
                    }
                    4 => ls.swap(i, data[next(data.len())]),
                    _ => {
                        let cut = next(ls[i].len().max(1));
                        ls[i].truncate(cut);
                    }
                }
            }
            let broken = ls.join("\n");
            let got = std::panic::catch_unwind(|| {
                read(&broken).map(|m| format!("{:?}", measure(&m).bodies.iter().map(|b| (b.closed, b.volume.clone())).collect::<Vec<_>>()))
            });
            let Ok(got) = got else { panic!("{} broken by {k}: a panic\n{broken}", case.name) };
            runs += 1;
            changed += usize::from(got.as_ref() != Ok(&whole));
        }
    }
    println!("{runs} broken texts, {changed} measured otherwise");
    assert!(runs > 200 && changed > runs / 2);
}

/// A model built by hand, not read: a B-spline whose grid, knots or weights do not fit gives no number, and no panic.
#[test]
fn a_model_that_does_not_fit_never_panics() {
    let mut w = W::new(false, false);
    param_cylinder(&mut w, 0);
    let good = read(&w.text()).unwrap();
    let mut broken = Vec::new();
    for k in 0..5 {
        let mut m = good.clone();
        for f in &mut m.solid.faces {
            if let Surface::BSpline(s) = &mut f.surface {
                match k {
                    0 => s.control[0].pop().map(|_| ()).unwrap_or(()),
                    1 => s.u_knots.truncate(2),
                    2 => s.weights = Some(vec![vec![1.0]]),
                    3 => s.u_degree = 40,
                    _ => s.control.clear(),
                }
            }
        }
        broken.push(m);
    }
    for m in &broken {
        assert!(std::panic::catch_unwind(|| measure(m)).is_ok());
    }
}

/// Edges as files place them, a little off their surfaces within the tolerance: a hemisphere whose great circle is
/// 7e-8 outside its sphere, all but through four of the extreme points the box tests, and a half cone whose
/// generators meet 1e-7 past the apex (once refused as reaching the other nappe). Each measures, to about that much.
#[test]
fn edges_a_little_off_their_surface_still_measure() {
    let hemisphere = |w: &mut W| {
        // its vertex just short of a pole, so that no point sampled on it is the pole and the pole is all but at the
        // end of the edge's run
        // (its centre a little off the sphere's too, and run the other way round, as a file had it)
        let rho = R * (1.0 + 1e-8);
        let start = [(5e-6f64).cos(), -(5e-6f64).sin(), 0.0];
        let o = [2.5e-8, 6.7e-8, 0.0];
        let v = w.vx(add(o, scale(start, rho)));
        let c = w.circle(v, v, o, [0.0, 0.0, -1.0], start, rho);
        let s = w.sphere([0.0; 3], R);
        let cap = w.face(s, true, &[Lp::E(vec![(c, true)])]);
        let s = w.plane([0.0; 3], Z, X);
        let lid = w.face(s, true, &[Lp::E(vec![(c, false)])]);
        w.solid(&[cap, lid], &[]);
    };
    let cases: [(&str, &dyn Fn(&mut W), f64); 2] =
        [("hemisphere", &hemisphere, 2.0 * PI * R.powi(3) / 3.0), ("half cone", &|w: &mut W| half_cone_to(w, H + 1e-7), PI * R * R * H / 6.0)];
    for (name, build, volume) in cases {
        for turned in [false, true] {
            let mut w = W::new(turned, false);
            build(&mut w);
            let ms = measure(&read(&w.text()).unwrap());
            let b = &ms.bodies[0];
            let v = b.volume.as_ref().unwrap_or_else(|e| panic!("{name}, turned {turned}: {e}"));
            assert!((v - volume).abs() <= 1e-6 * volume, "{name}, turned {turned}: volume {v}, {volume}");
            assert!(b.bbox.is_some(), "{name}");
        }
    }
}

/// A cylinder whose side is stated as a cone of a thousandth's half angle, its apex 10 m away, both its circles as far
/// off it as that turns it over half the height: what a noisy cylinder painted as a cone comes out as. By the area over
/// the sine of the half angle its side measured nothing, and the solid a third of its volume. Whole, and halved by a
/// plane through its axis, where its loop goes round nothing.
#[test]
fn a_cone_all_but_a_cylinder_measures_as_one() {
    let half = 1e-3f64;
    let side = |w: &mut W| w.cone([0.0; 3], Z, X, R - 0.5 * H * half.tan(), half);
    let whole = |w: &mut W| {
        let (v0, v1) = (w.vx([R, 0.0, 0.0]), w.vx([R, 0.0, H]));
        let (cb, ct) = (w.circle(v0, v0, [0.0; 3], Z, X, R), w.circle(v1, v1, [0.0, 0.0, H], Z, X, R));
        let s = w.plane([0.0; 3], [0.0, 0.0, -1.0], X);
        let bottom = w.face(s, true, &[Lp::E(vec![(cb, false)])]);
        let s = w.plane([0.0, 0.0, H], Z, X);
        let top = w.face(s, true, &[Lp::E(vec![(ct, true)])]);
        let s = side(w);
        let round = w.face(s, true, &[Lp::E(vec![(cb, true)]), Lp::E(vec![(ct, false)])]);
        w.solid(&[bottom, top, round], &[]);
    };
    let halved = |w: &mut W| {
        let p = [[R, 0.0, 0.0], [-R, 0.0, 0.0], [-R, 0.0, H], [R, 0.0, H]];
        let v = p.map(|p| w.vx(p));
        let (cb, ct) = (w.circle(v[0], v[1], [0.0; 3], Z, X, R), w.circle(v[3], v[2], [0.0, 0.0, H], Z, X, R));
        let (back, up) = (w.line(v[1], v[0], p[1], p[0]), w.line(v[1], v[2], p[1], p[2]));
        let (over, down) = (w.line(v[2], v[3], p[2], p[3]), w.line(v[3], v[0], p[3], p[0]));
        let s = w.plane([0.0; 3], [0.0, 0.0, -1.0], X);
        let bottom = w.face(s, true, &[Lp::E(vec![(back, false), (cb, false)])]);
        let s = w.plane([0.0, 0.0, H], Z, X);
        let top = w.face(s, true, &[Lp::E(vec![(ct, true), (over, true)])]);
        let s = w.plane([0.0; 3], [0.0, -1.0, 0.0], X);
        let cut = w.face(s, true, &[Lp::E(vec![(back, true), (down, false), (over, false), (up, false)])]);
        let s = side(w);
        let round = w.face(s, true, &[Lp::E(vec![(cb, true), (up, true), (ct, false), (down, true)])]);
        w.solid(&[bottom, top, cut, round], &[]);
    };
    let cases: [(&str, &dyn Fn(&mut W), f64); 2] = [("whole", &whole, PI * R * R * H), ("halved", &halved, 0.5 * PI * R * R * H)];
    for (name, build, volume) in cases {
        for (turned, inch) in [(false, false), (true, false), (true, true)] {
            let mut w = W::new(turned, inch);
            build(&mut w);
            let ms = measure(&read(&w.text()).unwrap());
            let v = ms.bodies[0].volume.as_ref().unwrap_or_else(|e| panic!("{name}, turned {turned}, inch {inch}: {e}"));
            // its edges are 8e-4 of its radius off it
            assert!((v - volume).abs() <= 1e-4 * volume, "{name}, turned {turned}, inch {inch}: volume {v}, {volume}");
        }
    }
}
