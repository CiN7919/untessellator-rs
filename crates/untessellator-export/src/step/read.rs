//! Reading a STEP file (ISO 10303-21, AP203/AP214/AP242 boundary representations) into a model of its bodies:
//! shells, faces with their surfaces and bounds, loops of oriented edges, edges on their curves, vertices. Lengths
//! come out in millimetres and angles in radians, whatever units the file declares, and each body is placed where
//! the file's assembly puts it.
//!
//! The text is not trusted: a record that cannot be read is skipped and counted (`Model::malformed`, the first few
//! reasons in `Model::faults`), a record of a type this reader does not interpret is counted by its type name
//! (`Model::unread` where a body reaches it, `Model::other` for the rest of the file); nothing in the text makes it
//! panic. Read only from text: no file, process, clock or environment.

use std::collections::{BTreeMap, HashMap, HashSet};
use untessellator_core::brep::Frame;
use untessellator_core::geom::{V3, add, cross, dot, norm, perp, scale, sub};
use untessellator_core::solid;
pub use untessellator_core::solid::{BSplineCurve, BSplineSurface, Body, Bound, Curve, Edge, Face, Loop, Shell, Surface};

/// The faults kept word for word (the rest only counted).
const FAULTS_KEPT: usize = 20;
/// The deepest nesting of lists in a record, and of references followed from one record (a curve on a curve).
const DEPTH_MAX: usize = 64;
/// The most placements of one solid an assembly may make (each a copy of its geometry).
const INSTANCES_MAX: usize = 100_000;
/// The highest B-spline degree read.
const DEGREE_MAX: usize = 32;

/// A STEP file's boundary representation, in millimetres and radians: its bodies as the core's checks see them
/// (`solid`, whose fields are read as the model's own), and what the file adds.
///
/// Its faces are those of the bodies, then any face record no body reaches (`body` None), each in the file's order
/// within its body. A body is a MANIFOLD_SOLID_BREP or BREP_WITH_VOIDS, or a sheet, a SHELL_BASED_SURFACE_MODEL; a face
/// is turned round in its shell by an ORIENTED_FACE or an ORIENTED_CLOSED_SHELL whose orientation is false. The
/// `uncertainty` is the file's distance accuracy (UNCERTAINTY_MEASURE_WITH_UNIT), where it gives one.
#[derive(Clone, Debug, Default)]
pub struct Model {
    pub solid: solid::Model,
    /// The record each vertex, edge, face and body was read from (its VERTEX_POINT, EDGE_CURVE, ...), as the solid's
    /// lists hold them.
    pub vertex_records: Vec<u64>,
    pub edge_records: Vec<u64>,
    pub face_records: Vec<u64>,
    pub body_records: Vec<u64>,
    /// Whether each face is an ADVANCED_FACE (else a FACE_SURFACE).
    pub advanced: Vec<bool>,
    /// Millimetres per length unit and radians per angle unit of the file (its first representation's).
    pub length_unit: f64,
    pub angle_unit: f64,
    /// Records the bodies reach that are not read (a surface, curve or loop of a type not interpreted), by type.
    pub unread: BTreeMap<String, usize>,
    /// The file's other records, not part of any body (products, presentation, ...), by type.
    pub other: BTreeMap<String, usize>,
    /// Records skipped as malformed (bad syntax, a reference to nothing or to the wrong type, a bad number).
    pub malformed: usize,
    /// The first malformed records' reasons.
    pub faults: Vec<String>,
}

impl std::ops::Deref for Model {
    type Target = solid::Model;
    fn deref(&self) -> &solid::Model {
        &self.solid
    }
}

/// The model of a STEP file's text. An error only for text that is no exchange file at all (no DATA section);
/// anything wrong within one is skipped and counted.
///
/// # Errors
/// The text has no DATA section.
pub fn read(text: &str) -> Result<Model, String> {
    let records = records(text).ok_or("not a STEP file: no DATA section")?;
    let mut file = File { recs: HashMap::with_capacity(records.len()), order: Vec::with_capacity(records.len()), malformed: 0, faults: Vec::new() };
    for r in records {
        match instance(r) {
            Ok((id, rec)) => {
                if file.recs.insert(id, rec).is_some() {
                    file.fault(format!("#{id} given twice: the last kept"));
                } else {
                    file.order.push(id);
                }
            }
            Err(e) => file.fault(e),
        }
    }
    file.order.sort_unstable();
    Ok(Reader::new(&file).run())
}

/// The DATA sections' records (`;`-terminated, outside strings and comments), trimmed; None without a DATA section.
fn records(text: &str) -> Option<Vec<&str>> {
    let mut out = Vec::new();
    let mut found = false;
    let mut rest = text;
    while let Some(i) = find_data(rest) {
        found = true;
        rest = &rest[i..];
        let b = rest.as_bytes();
        let (mut start, mut k, mut quoted) = (0, 0, false);
        let mut end = rest.len();
        while k < b.len() {
            match b[k] {
                b'\'' => quoted = !quoted,
                b'/' if !quoted && b.get(k + 1) == Some(&b'*') => {
                    // a comment: to its end, as if not there (kept in the record: a record holds none in practice)
                    k = rest[k + 2..].find("*/").map_or(b.len(), |e| k + 2 + e + 1);
                }
                b';' if !quoted => {
                    let r = strip_comments(rest[start..k].trim());
                    if r == "ENDSEC" {
                        end = k + 1;
                        break;
                    }
                    if !r.is_empty() {
                        out.push(r);
                    }
                    start = k + 1;
                }
                _ => {}
            }
            k += 1;
        }
        rest = &rest[end.min(rest.len())..];
    }
    found.then_some(out)
}

/// A record with any comment before it left off (a comment within one is rare: the parser skips it as bad syntax).
fn strip_comments(r: &str) -> &str {
    let mut r = r;
    while let Some(s) = r.strip_prefix("/*") {
        r = s.find("*/").map_or("", |e| s[e + 2..].trim());
    }
    r
}

/// Where the next DATA section's records begin (past `DATA;` or `DATA(..);`).
fn find_data(text: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(i) = text[from..].find("DATA") {
        let at = from + i;
        let after = text[at + 4..].trim_start();
        let before_ok = at == 0 || !text.as_bytes()[at - 1].is_ascii_alphanumeric() && text.as_bytes()[at - 1] != b'_';
        if before_ok && (after.starts_with(';') || after.starts_with('(')) {
            let semi = text[at..].find(';')?;
            return Some(at + semi + 1);
        }
        from = at + 4;
    }
    None
}

/// A parameter of a record.
#[derive(Clone, Debug)]
enum Arg {
    Ref(u64),
    Num(f64),
    Str,
    Enum(String),
    Typed(Vec<Arg>),
    List(Vec<Arg>),
    Null,
    Derived,
}

/// A record: one part (a simple record), or several (a complex one, `( A(..) B(..) )`), each its type and parameters.
#[derive(Clone, Debug)]
struct Rec {
    parts: Vec<(String, Vec<Arg>)>,
}

impl Rec {
    /// Its type: the part's, or the parts' joined by `+`.
    fn name(&self) -> String {
        match &self.parts[..] {
            [(n, _)] => n.clone(),
            parts => parts.iter().map(|p| p.0.as_str()).collect::<Vec<_>>().join("+"),
        }
    }
    /// The parameters of its part of type `name`.
    fn part(&self, name: &str) -> Option<&[Arg]> {
        self.parts.iter().find(|p| p.0 == name).map(|p| &p.1[..])
    }
    /// Its one part, when it is a simple record.
    fn simple(&self) -> Option<(&str, &[Arg])> {
        match &self.parts[..] {
            [(n, a)] => Some((n, a)),
            _ => None,
        }
    }
    fn has(&self, name: &str) -> bool {
        self.parts.iter().any(|p| p.0 == name)
    }
}

/// `#id = BODY` as its number and record.
fn instance(r: &str) -> Result<(u64, Rec), String> {
    let short = || r.chars().take(60).collect::<String>();
    let rest = r.strip_prefix('#').ok_or_else(|| format!("not an instance: {}", short()))?;
    let eq = rest.find('=').ok_or_else(|| format!("no '=': {}", short()))?;
    let id: u64 = rest[..eq].trim().parse().map_err(|_| format!("a bad instance number: {}", short()))?;
    let body = rest[eq + 1..].trim();
    let mut p = Parser { s: body.as_bytes(), i: 0 };
    let rec = p.record().ok_or_else(|| format!("#{id}: bad syntax: {}", short()))?;
    p.ws();
    if p.i != p.s.len() {
        return Err(format!("#{id}: bad syntax after the record: {}", short()));
    }
    Ok((id, rec))
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        loop {
            while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
                self.i += 1;
            }
            // a comment
            if self.s.get(self.i) == Some(&b'/') && self.s.get(self.i + 1) == Some(&b'*') {
                let mut k = self.i + 2;
                while k + 1 < self.s.len() && !(self.s[k] == b'*' && self.s[k + 1] == b'/') {
                    k += 1;
                }
                self.i = (k + 2).min(self.s.len());
            } else {
                return;
            }
        }
    }

    fn word(&mut self) -> Option<String> {
        let a = self.i;
        while self.i < self.s.len() && (self.s[self.i].is_ascii_alphanumeric() || self.s[self.i] == b'_' || self.s[self.i] == b'-') {
            self.i += 1;
        }
        (self.i > a).then(|| String::from_utf8_lossy(&self.s[a..self.i]).to_ascii_uppercase())
    }

    /// A simple record `NAME(args)`, or a complex one `( NAME(args) NAME(args) .. )`.
    fn record(&mut self) -> Option<Rec> {
        self.ws();
        if self.s.get(self.i) == Some(&b'(') {
            self.i += 1;
            let mut parts = Vec::new();
            loop {
                self.ws();
                match self.s.get(self.i) {
                    Some(b')') => {
                        self.i += 1;
                        break;
                    }
                    Some(_) => {
                        let name = self.word()?;
                        self.ws();
                        if self.s.get(self.i) != Some(&b'(') {
                            return None;
                        }
                        parts.push((name, self.args(0)?));
                    }
                    None => return None,
                }
            }
            return (!parts.is_empty()).then_some(Rec { parts });
        }
        let name = self.word()?;
        self.ws();
        if self.s.get(self.i) != Some(&b'(') {
            return None;
        }
        let args = self.args(0)?;
        Some(Rec { parts: vec![(name, args)] })
    }

    /// The parameters in parentheses (at `(`).
    fn args(&mut self, depth: usize) -> Option<Vec<Arg>> {
        if depth > DEPTH_MAX {
            return None;
        }
        self.i += 1;
        let mut out = Vec::new();
        loop {
            self.ws();
            match *self.s.get(self.i)? {
                b')' => {
                    self.i += 1;
                    return Some(out);
                }
                b',' if !out.is_empty() => self.i += 1,
                _ => {
                    out.push(self.arg(depth)?);
                    self.ws();
                    match *self.s.get(self.i)? {
                        b',' => self.i += 1,
                        b')' => {}
                        _ => return None,
                    }
                }
            }
        }
    }

    fn arg(&mut self, depth: usize) -> Option<Arg> {
        let c = *self.s.get(self.i)?;
        Some(match c {
            b'(' => Arg::List(self.args(depth + 1)?),
            b'#' => {
                self.i += 1;
                let a = self.i;
                while self.i < self.s.len() && self.s[self.i].is_ascii_digit() {
                    self.i += 1;
                }
                Arg::Ref(std::str::from_utf8(&self.s[a..self.i]).ok()?.parse().ok()?)
            }
            b'\'' => {
                self.i += 1;
                loop {
                    match *self.s.get(self.i)? {
                        b'\'' if self.s.get(self.i + 1) == Some(&b'\'') => self.i += 2,
                        b'\'' => break,
                        _ => self.i += 1,
                    }
                }
                self.i += 1;
                Arg::Str
            }
            b'"' => {
                self.i += 1;
                while *self.s.get(self.i)? != b'"' {
                    self.i += 1;
                }
                self.i += 1;
                Arg::Str
            }
            b'$' => {
                self.i += 1;
                Arg::Null
            }
            b'*' => {
                self.i += 1;
                Arg::Derived
            }
            b'.' if self.s.get(self.i + 1).is_some_and(|d| d.is_ascii_alphabetic() || *d == b'_') => {
                self.i += 1;
                let w = self.word()?;
                if self.s.get(self.i) != Some(&b'.') {
                    return None;
                }
                self.i += 1;
                Arg::Enum(w)
            }
            b'-' | b'+' | b'.' | b'0'..=b'9' => {
                let a = self.i;
                while self.i < self.s.len() && matches!(self.s[self.i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
                    self.i += 1;
                }
                Arg::Num(number(std::str::from_utf8(&self.s[a..self.i]).ok()?)?)
            }
            b'A'..=b'Z' | b'a'..=b'z' | b'_' => {
                // a typed value, LENGTH_MEASURE(1.0)
                self.word()?;
                self.ws();
                if self.s.get(self.i) != Some(&b'(') {
                    return None;
                }
                Arg::Typed(self.args(depth + 1)?)
            }
            _ => return None,
        })
    }
}

/// A STEP real or integer ("1.", "1.E-3", "-2", ".5").
fn number(s: &str) -> Option<f64> {
    if let Ok(v) = s.parse::<f64>() {
        return Some(v);
    }
    // "1.E3": a point with no digits after it before the exponent
    let fixed = s.replacen(".E", ".0E", 1).replacen(".e", ".0e", 1);
    fixed.parse().ok()
}

/// The file's records by number, in order.
struct File {
    recs: HashMap<u64, Rec>,
    order: Vec<u64>,
    malformed: usize,
    faults: Vec<String>,
}

impl File {
    fn fault(&mut self, why: String) {
        self.malformed += 1;
        if self.faults.len() < FAULTS_KEPT {
            self.faults.push(why);
        }
    }
}

fn num(a: Option<&Arg>) -> Option<f64> {
    match a? {
        Arg::Num(v) => Some(*v),
        Arg::Typed(v) => num(v.first()),
        _ => None,
    }
}

fn reference(a: Option<&Arg>) -> Option<u64> {
    match a? {
        Arg::Ref(r) => Some(*r),
        _ => None,
    }
}

fn list(a: Option<&Arg>) -> Option<&[Arg]> {
    match a? {
        Arg::List(v) => Some(v),
        _ => None,
    }
}

fn flag(a: Option<&Arg>) -> Option<bool> {
    match a? {
        Arg::Enum(e) if e == "T" => Some(true),
        Arg::Enum(e) if e == "F" => Some(false),
        _ => None,
    }
}

fn refs(a: Option<&Arg>) -> Vec<u64> {
    list(a).map_or_else(Vec::new, |v| v.iter().filter_map(|x| reference(Some(x))).collect())
}

/// A rigid placement: rotation (columns: where x, y, z go) and translation.
#[derive(Clone, Copy, Debug)]
struct Xf {
    r: [V3; 3],
    t: V3,
}

impl Xf {
    const ID: Xf = Xf { r: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], t: [0.0; 3] };

    fn of(f: &Frame) -> Xf {
        Xf { r: [f.ref_dir, cross(f.axis, f.ref_dir), f.axis], t: f.origin }
    }
    fn dir(&self, d: V3) -> V3 {
        add(add(scale(self.r[0], d[0]), scale(self.r[1], d[1])), scale(self.r[2], d[2]))
    }
    fn point(&self, p: V3) -> V3 {
        add(self.dir(p), self.t)
    }
    /// This after `b`: b first, then this.
    fn after(&self, b: &Xf) -> Xf {
        Xf { r: [self.dir(b.r[0]), self.dir(b.r[1]), self.dir(b.r[2])], t: self.point(b.t) }
    }
    fn inverse(&self) -> Xf {
        // the transpose of the rotation
        let r = [[self.r[0][0], self.r[1][0], self.r[2][0]], [self.r[0][1], self.r[1][1], self.r[2][1]], [self.r[0][2], self.r[1][2], self.r[2][2]]];
        let inv = Xf { r, t: [0.0; 3] };
        Xf { r, t: scale(inv.dir(self.t), -1.0) }
    }
}

/// A placement's frame from its axis and a direction toward its reference direction (made square to the axis; any
/// square direction where it is along the axis or absent).
fn frame_of(origin: V3, axis: V3, toward: Option<V3>) -> Frame {
    let along = |t: V3| sub(t, scale(axis, dot(t, axis)));
    let r = toward.map(along).filter(|r| norm(*r) > 1e-12).unwrap_or_else(|| perp(axis));
    Frame { origin, axis, ref_dir: scale(r, 1.0 / norm(r)) }
}

/// The geometry's units and placement for one copy of a body.
#[derive(Clone, Copy)]
struct Place {
    /// Millimetres per length unit, radians per angle unit.
    len: f64,
    ang: f64,
    xf: Xf,
}

/// Records a representation holds (its items) and its units.
struct Rep {
    items: Vec<u64>,
    len: f64,
    ang: f64,
}

struct Reader<'a> {
    f: &'a File,
    m: Model,
    malformed: usize,
    faults: Vec<String>,
    /// The records read as part of a body (or a representation, unit, ...), so the rest is counted in `other`.
    used: HashSet<u64>,
    /// This copy's vertices, edges and faces by record.
    vertex_at: HashMap<u64, usize>,
    edge_at: HashMap<u64, usize>,
    face_at: HashMap<u64, usize>,
    /// Every face record read in any copy (those no body reaches are read at the end).
    faces_read: HashSet<u64>,
}

/// The type of every geometric and topological record a body may reach that the reader interprets.
const READ: [&str; 40] = [
    "MANIFOLD_SOLID_BREP",
    "BREP_WITH_VOIDS",
    "SHELL_BASED_SURFACE_MODEL",
    "CLOSED_SHELL",
    "OPEN_SHELL",
    "ORIENTED_CLOSED_SHELL",
    "ORIENTED_OPEN_SHELL",
    "ADVANCED_FACE",
    "FACE_SURFACE",
    "ORIENTED_FACE",
    "FACE_BOUND",
    "FACE_OUTER_BOUND",
    "EDGE_LOOP",
    "VERTEX_LOOP",
    "ORIENTED_EDGE",
    "EDGE_CURVE",
    "VERTEX_POINT",
    "CARTESIAN_POINT",
    "DIRECTION",
    "VECTOR",
    "AXIS1_PLACEMENT",
    "AXIS2_PLACEMENT_3D",
    "LINE",
    "CIRCLE",
    "ELLIPSE",
    "B_SPLINE_CURVE_WITH_KNOTS",
    "POLYLINE",
    "SURFACE_CURVE",
    "SEAM_CURVE",
    "INTERSECTION_CURVE",
    "TRIMMED_CURVE",
    "PCURVE",
    "DEFINITIONAL_REPRESENTATION",
    "PLANE",
    "CYLINDRICAL_SURFACE",
    "CONICAL_SURFACE",
    "SPHERICAL_SURFACE",
    "TOROIDAL_SURFACE",
    "SURFACE_OF_REVOLUTION",
    "SURFACE_OF_LINEAR_EXTRUSION",
];

impl<'a> Reader<'a> {
    fn new(f: &'a File) -> Reader<'a> {
        Reader {
            f,
            m: Model { length_unit: 1.0, angle_unit: 1.0, ..Model::default() },
            malformed: f.malformed,
            faults: f.faults.clone(),
            used: HashSet::new(),
            vertex_at: HashMap::new(),
            edge_at: HashMap::new(),
            face_at: HashMap::new(),
            faces_read: HashSet::new(),
        }
    }

    fn fault(&mut self, why: String) {
        self.malformed += 1;
        if self.faults.len() < FAULTS_KEPT {
            self.faults.push(why);
        }
    }

    fn rec(&self, id: u64) -> Option<&'a Rec> {
        self.f.recs.get(&id)
    }

    /// The record `id` as a simple one of type `name`: its parameters.
    fn args(&mut self, id: u64, name: &str) -> Option<&'a [Arg]> {
        self.used.insert(id);
        let r = self.rec(id)?;
        r.part(name).filter(|_| r.parts.len() == 1)
    }

    fn run(mut self) -> Model {
        let (reps, links) = self.representations();
        // the first representation's units are the file's
        if let Some(r) = reps.values().next() {
            self.m.length_unit = r.len;
            self.m.angle_unit = r.ang;
        }
        let bodies: Vec<u64> = self
            .f
            .order
            .iter()
            .copied()
            .filter(|id| {
                self.rec(*id)
                    .and_then(Rec::simple)
                    .is_some_and(|(n, _)| matches!(n, "MANIFOLD_SOLID_BREP" | "BREP_WITH_VOIDS" | "SHELL_BASED_SURFACE_MODEL"))
            })
            .collect();
        // each body's representation, and the copies of it the assembly places
        let mut rep_of: HashMap<u64, u64> = HashMap::new();
        for (&r, rep) in &reps {
            for &i in &rep.items {
                rep_of.entry(i).or_insert(r);
            }
        }
        for id in bodies {
            let places = match rep_of.get(&id) {
                Some(&r) => self.places(r, &reps, &links),
                None => vec![Place { len: self.m.length_unit, ang: self.m.angle_unit, xf: Xf::ID }],
            };
            for p in places {
                self.body(id, p);
            }
        }
        // faces no body reaches, in the file's units, unplaced
        let place = Place { len: self.m.length_unit, ang: self.m.angle_unit, xf: Xf::ID };
        let loose: Vec<u64> = self
            .f
            .order
            .iter()
            .copied()
            .filter(|id| {
                !self.faces_read.contains(id) && self.rec(*id).and_then(Rec::simple).is_some_and(|(n, _)| n == "ADVANCED_FACE" || n == "FACE_SURFACE")
            })
            .collect();
        self.vertex_at.clear();
        self.edge_at.clear();
        self.face_at.clear();
        for id in loose {
            self.face(id, &place, None);
        }
        // the rest of the file
        for &id in &self.f.order {
            if !self.used.contains(&id)
                && let Some(r) = self.rec(id)
            {
                *self.m.other.entry(r.name()).or_default() += 1;
            }
        }
        self.m.malformed = self.malformed;
        self.m.faults = self.faults;
        self.m
    }

    /// Every representation (its items and units), and each link from one to another: (child, parent, the child's
    /// placement in the parent).
    fn representations(&mut self) -> (BTreeMap<u64, Rep>, Vec<(u64, u64, Xf)>) {
        let mut reps = BTreeMap::new();
        let mut links = Vec::new();
        for &id in &self.f.order {
            let Some(r) = self.rec(id) else { continue };
            if let Some((name, a)) = r.simple()
                && name.ends_with("REPRESENTATION")
                && a.len() >= 3
                && list(a.get(1)).is_some()
            {
                let Some(ctx) = reference(a.get(2)) else { continue };
                self.used.insert(id);
                let (len, ang, unc) = self.units(ctx);
                if self.m.uncertainty.is_none() {
                    self.m.solid.uncertainty = unc;
                }
                reps.insert(id, Rep { items: refs(a.get(1)), len, ang });
                continue;
            }
            let rel = r.part("REPRESENTATION_RELATIONSHIP").or_else(|| r.part("SHAPE_REPRESENTATION_RELATIONSHIP").filter(|_| r.parts.len() == 1));
            if let Some(a) = rel {
                let (Some(r1), Some(r2)) = (reference(a.get(2)), reference(a.get(3))) else { continue };
                self.used.insert(id);
                let xf = match r.part("REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION").and_then(|t| reference(t.first())) {
                    Some(t) => (t, None),
                    None => (0, Some(Xf::ID)),
                };
                links.push((r1, r2, xf));
            }
        }
        // each transformation in its representations' units (the first placement in the child's, the second in the
        // parent's); the child the one holding solids where only one does
        let holds_solid = |reps: &BTreeMap<u64, Rep>, r: u64, me: &Self| {
            reps.get(&r).is_some_and(|rep| {
                rep.items.iter().any(|i| {
                    me.rec(*i)
                        .and_then(Rec::simple)
                        .is_some_and(|(n, _)| matches!(n, "MANIFOLD_SOLID_BREP" | "BREP_WITH_VOIDS" | "SHELL_BASED_SURFACE_MODEL" | "MAPPED_ITEM"))
                })
            })
        };
        let mut out = Vec::new();
        for (r1, r2, (t, fixed)) in links {
            let (mut child, mut parent) = (r1, r2);
            let swap = holds_solid(&reps, r2, self) && !holds_solid(&reps, r1, self);
            if swap {
                (child, parent) = (r2, r1);
            }
            let xf = match fixed {
                Some(x) => x,
                None => {
                    let units = |r: u64| reps.get(&r).map_or((1.0, 1.0), |rep| (rep.len, rep.ang));
                    match self.item_transform(t, units(r1), units(r2)) {
                        Some(x) if swap => x.inverse(),
                        Some(x) => x,
                        None => {
                            self.fault(format!("#{t}: a placement that cannot be read: taken as none"));
                            Xf::ID
                        }
                    }
                }
            };
            out.push((child, parent, xf));
        }
        (reps, out)
    }

    /// ITEM_DEFINED_TRANSFORMATION: the placement taking its first frame (in the units `u1`) onto its second (`u2`).
    fn item_transform(&mut self, t: u64, u1: (f64, f64), u2: (f64, f64)) -> Option<Xf> {
        let a = self.args(t, "ITEM_DEFINED_TRANSFORMATION")?;
        let (i1, i2) = (reference(a.get(2))?, reference(a.get(3))?);
        let f1 = self.placement(i1, &Place { len: u1.0, ang: u1.1, xf: Xf::ID })?;
        let f2 = self.placement(i2, &Place { len: u2.0, ang: u2.1, xf: Xf::ID })?;
        Some(Xf::of(&f2).after(&Xf::of(&f1).inverse()))
    }

    /// Every copy of the representation `r` (each path of links up to one no link places): its units and its
    /// placement in the file's space.
    fn places(&mut self, r: u64, reps: &BTreeMap<u64, Rep>, links: &[(u64, u64, Xf)]) -> Vec<Place> {
        let (len, ang) = reps.get(&r).map_or((self.m.length_unit, self.m.angle_unit), |rep| (rep.len, rep.ang));
        let mut out = Vec::new();
        // (representation, placement so far, depth)
        let mut stack = vec![(r, Xf::ID, 0usize)];
        while let Some((at, xf, depth)) = stack.pop() {
            let ups: Vec<&(u64, u64, Xf)> = links.iter().filter(|l| l.0 == at && l.1 != at).collect();
            if ups.is_empty() || depth >= DEPTH_MAX {
                out.push(Place { len, ang, xf });
                if out.len() >= INSTANCES_MAX {
                    self.fault(format!("#{r}: more than {INSTANCES_MAX} placements: the rest left out"));
                    break;
                }
                continue;
            }
            for l in ups {
                stack.push((l.1, l.2.after(&xf), depth + 1));
            }
        }
        // a link to a placement of nothing (the representation of the part as a whole) is the same copy: copies
        // with one placement are one
        let mut seen: Vec<Xf> = Vec::new();
        out.retain(|p| {
            let same = seen.iter().any(|s| s.t == p.xf.t && s.r == p.xf.r);
            if !same {
                seen.push(p.xf);
            }
            !same
        });
        out.reverse();
        out
    }

    /// The units of a representation context: millimetres per length unit, radians per angle unit, and the distance
    /// accuracy in millimetres. Millimetres and radians where it names none.
    fn units(&mut self, ctx: u64) -> (f64, f64, Option<f64>) {
        self.used.insert(ctx);
        let (mut len, mut ang, mut unc) = (None, None, None);
        let Some(c) = self.rec(ctx) else { return (1.0, 1.0, None) };
        if let Some(a) = c.part("GLOBAL_UNIT_ASSIGNED_CONTEXT") {
            for u in refs(a.first()) {
                match self.unit(u, 0) {
                    Some((Kind::Length, k)) if len.is_none() => len = Some(k),
                    Some((Kind::Angle, k)) if ang.is_none() => ang = Some(k),
                    _ => {}
                }
            }
        }
        if let Some(a) = c.part("GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT") {
            for u in refs(a.first()) {
                let Some(m) = self.args(u, "UNCERTAINTY_MEASURE_WITH_UNIT") else { continue };
                let (Some(v), Some(unit)) = (num(m.first()), reference(m.get(1))) else { continue };
                if let Some((Kind::Length, k)) = self.unit(unit, 0) {
                    unc = unc.or(Some(v * k));
                }
            }
        }
        (len.unwrap_or(1.0), ang.unwrap_or(1.0), unc)
    }

    /// A unit's kind and size: millimetres per length unit, radians per angle unit.
    fn unit(&mut self, u: u64, depth: usize) -> Option<(Kind, f64)> {
        if depth > 8 {
            return None;
        }
        self.used.insert(u);
        let r = self.rec(u)?;
        let kind = if r.has("LENGTH_UNIT") {
            Some(Kind::Length)
        } else if r.has("PLANE_ANGLE_UNIT") {
            Some(Kind::Angle)
        } else if r.has("SOLID_ANGLE_UNIT") {
            Some(Kind::Other)
        } else {
            None
        };
        if let Some(a) = r.part("SI_UNIT") {
            let prefix = match a.first() {
                Some(Arg::Enum(p)) => prefix(p)?,
                _ => 1.0,
            };
            let (k, base) = match a.get(1) {
                Some(Arg::Enum(n)) if n == "METRE" => (Kind::Length, 1000.0),
                Some(Arg::Enum(n)) if n == "RADIAN" => (Kind::Angle, 1.0),
                _ => (Kind::Other, 1.0),
            };
            return Some((kind.unwrap_or(k), prefix * base));
        }
        if let Some(a) = r.part("CONVERSION_BASED_UNIT") {
            let m = reference(a.get(1))?;
            self.used.insert(m);
            let mr = self.rec(m)?;
            let (_, ma) = mr.simple()?;
            let v = num(ma.first())?;
            let (k, base) = self.unit(reference(ma.get(1))?, depth + 1)?;
            return Some((kind.unwrap_or(k), v * base));
        }
        None
    }

    /// One copy of a body.
    fn body(&mut self, id: u64, p: Place) {
        let Some((name, a)) = self.rec(id).and_then(Rec::simple) else { return };
        self.used.insert(id);
        self.vertex_at.clear();
        self.edge_at.clear();
        self.face_at.clear();
        let b = self.m.bodies.len();
        let mut shells = Vec::new();
        match name {
            "MANIFOLD_SOLID_BREP" | "BREP_WITH_VOIDS" => {
                match reference(a.get(1)).and_then(|s| self.shell(s, &p, b, false)) {
                    Some(s) => shells.push(s),
                    None => {
                        self.fault(format!("#{id}: a solid with no shell that can be read: left out"));
                        return;
                    }
                }
                if name == "BREP_WITH_VOIDS" {
                    for v in refs(a.get(2)) {
                        match self.shell(v, &p, b, true) {
                            Some(s) => shells.push(s),
                            None => self.fault(format!("#{v}: a void that cannot be read: left out")),
                        }
                    }
                }
            }
            _ => {
                for s in refs(a.get(1)) {
                    match self.shell(s, &p, b, false) {
                        Some(s) => shells.push(s),
                        None => self.fault(format!("#{s}: a shell that cannot be read: left out")),
                    }
                }
            }
        }
        self.m.body_records.push(id);
        self.m.solid.bodies.push(Body { sheet: name == "SHELL_BASED_SURFACE_MODEL", shells });
    }

    /// A shell (CLOSED_SHELL, OPEN_SHELL, or one ORIENTED_ of those).
    fn shell(&mut self, id: u64, p: &Place, body: usize, void: bool) -> Option<Shell> {
        let r = self.rec(id)?;
        let (name, a) = r.simple()?;
        self.used.insert(id);
        match name {
            "CLOSED_SHELL" | "OPEN_SHELL" => {
                let mut faces = Vec::new();
                for f in refs(a.get(1)) {
                    match self.face_use(f, p, body) {
                        Some(u) => faces.push(u),
                        None => {
                            let n = self.rec(f).map_or_else(|| "nothing".into(), Rec::name);
                            self.unread_or_fault(f, &n, "a face");
                        }
                    }
                }
                Some(Shell { faces, void, closed: name == "CLOSED_SHELL" })
            }
            "ORIENTED_CLOSED_SHELL" | "ORIENTED_OPEN_SHELL" => {
                let inner = reference(a.get(2))?;
                let along = flag(a.get(3))?;
                let mut s = self.shell(inner, p, body, void)?;
                if !along {
                    for f in &mut s.faces {
                        f.1 = !f.1;
                    }
                }
                Some(s)
            }
            _ => None,
        }
    }

    /// A record a body reaches that is not read: counted by type where it is a record of a type not read, a fault
    /// where it is one of a type read (it was malformed) or none at all.
    fn unread_or_fault(&mut self, id: u64, name: &str, what: &str) {
        if self.rec(id).is_some() && !READ.contains(&name) {
            self.used.insert(id);
            *self.m.unread.entry(name.to_string()).or_default() += 1;
        } else {
            self.fault(format!("#{id}: {what} that cannot be read ({name}): left out"));
        }
    }

    /// A face as a shell uses it: the face and whether it is turned round.
    fn face_use(&mut self, id: u64, p: &Place, body: usize) -> Option<(usize, bool)> {
        let (name, a) = self.rec(id)?.simple()?;
        if name == "ORIENTED_FACE" {
            self.used.insert(id);
            let inner = reference(a.get(2))?;
            let along = flag(a.get(3))?;
            let (f, turned) = self.face_use(inner, p, body)?;
            return Some((f, turned != !along));
        }
        if let Some(&f) = self.face_at.get(&id) {
            return Some((f, false));
        }
        Some((self.face(id, p, Some(body))?, false))
    }

    fn face(&mut self, id: u64, p: &Place, body: Option<usize>) -> Option<usize> {
        let (name, a) = self.rec(id)?.simple()?;
        if name != "ADVANCED_FACE" && name != "FACE_SURFACE" {
            return None;
        }
        self.used.insert(id);
        self.faces_read.insert(id);
        let surface = match reference(a.get(2)) {
            Some(s) => self.surface(s, p, 0),
            None => {
                self.fault(format!("#{id}: a face with no surface"));
                Surface::Unread(String::new())
            }
        };
        let Some(same_sense) = flag(a.get(3)) else {
            self.fault(format!("#{id}: a face with no sense: left out"));
            return None;
        };
        let mut bounds = Vec::new();
        for b in refs(a.get(1)) {
            match self.bound(b, p) {
                Some(bd) => bounds.push(bd),
                None => self.fault(format!("#{b}: a face bound that cannot be read: left out")),
            }
        }
        let f = self.m.faces.len();
        self.m.face_records.push(id);
        self.m.advanced.push(name == "ADVANCED_FACE");
        self.m.solid.faces.push(Face { surface, same_sense, bounds, body });
        self.face_at.insert(id, f);
        Some(f)
    }

    fn bound(&mut self, id: u64, p: &Place) -> Option<Bound> {
        let (name, a) = self.rec(id)?.simple()?;
        if name != "FACE_BOUND" && name != "FACE_OUTER_BOUND" {
            return None;
        }
        self.used.insert(id);
        let lp = reference(a.get(1))?;
        let orientation = flag(a.get(2))?;
        let lp = self.lp(lp, p);
        Some(Bound { outer: name == "FACE_OUTER_BOUND", orientation, lp })
    }

    fn lp(&mut self, id: u64, p: &Place) -> Loop {
        let Some(r) = self.rec(id) else {
            self.fault(format!("#{id}: no such loop"));
            return Loop::Unread(String::new());
        };
        let Some((name, a)) = r.simple() else {
            self.unread_or_fault(id, &r.name(), "a loop");
            return Loop::Unread(r.name());
        };
        match name {
            "EDGE_LOOP" => {
                self.used.insert(id);
                let mut out = Vec::new();
                for oe in refs(a.get(1)) {
                    match self.oriented_edge(oe, p, 0) {
                        Some(e) => out.push(e),
                        None => {
                            self.fault(format!("#{oe}: an edge of loop #{id} that cannot be read: the loop left unread"));
                            return Loop::Unread("EDGE_LOOP".into());
                        }
                    }
                }
                Loop::Edges(out)
            }
            "VERTEX_LOOP" => {
                self.used.insert(id);
                match reference(a.get(1)).and_then(|v| self.vertex(v, p)) {
                    Some(v) => Loop::Vertex(v),
                    None => {
                        self.fault(format!("#{id}: a vertex loop with no vertex"));
                        Loop::Unread("VERTEX_LOOP".into())
                    }
                }
            }
            n => {
                self.unread_or_fault(id, n, "a loop");
                Loop::Unread(n.to_string())
            }
        }
    }

    /// An ORIENTED_EDGE: its edge, and whether it runs from the edge's start to its end.
    fn oriented_edge(&mut self, id: u64, p: &Place, depth: usize) -> Option<(usize, bool)> {
        if depth > 4 {
            return None;
        }
        let (name, a) = self.rec(id)?.simple()?;
        self.used.insert(id);
        match name {
            "ORIENTED_EDGE" => {
                let along = flag(a.get(4))?;
                let (e, fw) = self.oriented_edge(reference(a.get(3))?, p, depth + 1)?;
                Some((e, fw == along))
            }
            "EDGE_CURVE" => Some((self.edge(id, p)?, true)),
            _ => None,
        }
    }

    fn edge(&mut self, id: u64, p: &Place) -> Option<usize> {
        if let Some(&e) = self.edge_at.get(&id) {
            return Some(e);
        }
        let a = self.args(id, "EDGE_CURVE")?;
        let start = self.vertex(reference(a.get(1))?, p)?;
        let end = self.vertex(reference(a.get(2))?, p)?;
        let same = flag(a.get(4))?;
        let (curve, sense) = match reference(a.get(3)) {
            Some(c) => self.curve(c, p, 0),
            None => (Curve::Unread(String::new()), true),
        };
        let e = self.m.edges.len();
        self.m.edge_records.push(id);
        self.m.solid.edges.push(Edge { start, end, curve, same_sense: same == sense });
        self.edge_at.insert(id, e);
        Some(e)
    }

    fn vertex(&mut self, id: u64, p: &Place) -> Option<usize> {
        if let Some(&v) = self.vertex_at.get(&id) {
            return Some(v);
        }
        let a = self.args(id, "VERTEX_POINT")?;
        let pt = self.point(reference(a.get(1))?, p)?;
        let v = self.m.vertices.len();
        self.m.solid.vertices.push(pt);
        self.m.vertex_records.push(id);
        self.vertex_at.insert(id, v);
        Some(v)
    }

    /// A CARTESIAN_POINT, in millimetres, placed.
    fn point(&mut self, id: u64, p: &Place) -> Option<V3> {
        let a = self.args(id, "CARTESIAN_POINT")?;
        let c = list(a.get(1))?;
        let x = [num(c.first())?, num(c.get(1)).unwrap_or(0.0), num(c.get(2)).unwrap_or(0.0)];
        let q = p.xf.point(scale(x, p.len));
        q.iter().all(|v| v.is_finite()).then_some(q)
    }

    /// A DIRECTION, unit length, placed.
    fn direction(&mut self, id: u64, p: &Place) -> Option<V3> {
        let a = self.args(id, "DIRECTION")?;
        let c = list(a.get(1))?;
        let d = [num(c.first())?, num(c.get(1)).unwrap_or(0.0), num(c.get(2)).unwrap_or(0.0)];
        let n = norm(d);
        (n > 0.0 && n.is_finite()).then(|| p.xf.dir(scale(d, 1.0 / n)))
    }

    /// An AXIS2_PLACEMENT_3D (or AXIS2_PLACEMENT_2D, in its plane), placed: the axis along z where it gives none.
    fn placement(&mut self, id: u64, p: &Place) -> Option<Frame> {
        let r = self.rec(id)?;
        let (name, a) = r.simple()?;
        self.used.insert(id);
        let origin = self.point(reference(a.get(1))?, p)?;
        if name == "AXIS2_PLACEMENT_2D" {
            let toward = reference(a.get(2)).and_then(|d| self.direction(d, p));
            return Some(frame_of(origin, p.xf.dir([0.0, 0.0, 1.0]), toward));
        }
        if name != "AXIS2_PLACEMENT_3D" {
            return None;
        }
        let axis = match a.get(2) {
            Some(Arg::Ref(d)) => self.direction(*d, p)?,
            _ => p.xf.dir([0.0, 0.0, 1.0]),
        };
        let toward = match a.get(3) {
            Some(Arg::Ref(d)) => Some(self.direction(*d, p)?),
            _ => Some(p.xf.dir([1.0, 0.0, 0.0])),
        };
        Some(frame_of(origin, axis, toward))
    }

    /// A curve, and whether it runs its basis's way (false: a TRIMMED_CURVE against its basis curve).
    fn curve(&mut self, id: u64, p: &Place, depth: usize) -> (Curve, bool) {
        let unread = |me: &mut Self, name: String| {
            me.unread_or_fault(id, &name, "a curve");
            (Curve::Unread(name), true)
        };
        let Some(r) = self.rec(id) else { return unread(self, String::new()) };
        if depth > DEPTH_MAX {
            return unread(self, r.name());
        }
        if r.parts.len() > 1 {
            // a complex record: a rational B-spline curve, or a B-spline curve given in parts
            self.used.insert(id);
            return match self.bspline_curve_parts(r, p) {
                Some(c) => (Curve::BSpline(c), true),
                None => unread(self, r.name()),
            };
        }
        let Some((name, a)) = r.simple() else { return unread(self, r.name()) };
        self.used.insert(id);
        let got = match name {
            "LINE" => (|| {
                let origin = self.point(reference(a.get(1))?, p)?;
                let v = self.args(reference(a.get(2))?, "VECTOR")?;
                let dir = self.direction(reference(v.get(1))?, p)?;
                Some(Curve::Line { origin, dir })
            })(),
            "CIRCLE" => (|| {
                let frame = self.placement(reference(a.get(1))?, p)?;
                let radius = num(a.get(2))? * p.len;
                Some(Curve::Circle { frame, radius })
            })(),
            "ELLIPSE" => (|| {
                let frame = self.placement(reference(a.get(1))?, p)?;
                Some(Curve::Ellipse { frame, semi_axis_1: num(a.get(2))? * p.len, semi_axis_2: num(a.get(3))? * p.len })
            })(),
            "B_SPLINE_CURVE_WITH_KNOTS" => (|| {
                let degree = num(a.get(1))?;
                let control = self.points(a.get(2), p)?;
                let knots = knots(a.get(6), a.get(7))?;
                bspline_curve(degree, control, None, knots).map(Curve::BSpline)
            })(),
            "POLYLINE" => self.points(a.get(1), p).filter(|v| v.len() >= 2).map(Curve::Polyline),
            "SURFACE_CURVE" | "SEAM_CURVE" | "INTERSECTION_CURVE" => {
                let Some(c) = reference(a.get(1)) else { return unread(self, name.into()) };
                // its pcurves are not read: they and their representations are part of it
                for pc in refs(a.get(2)) {
                    self.used.insert(pc);
                    if let Some(pa) = self.rec(pc).and_then(|r| r.part("PCURVE"))
                        && let Some(d) = reference(pa.get(2))
                    {
                        self.used.insert(d);
                    }
                }
                return self.curve(c, p, depth + 1);
            }
            "TRIMMED_CURVE" => {
                let Some(c) = reference(a.get(1)) else { return unread(self, name.into()) };
                let sense = flag(a.get(4)).unwrap_or(true);
                let (curve, s) = self.curve(c, p, depth + 1);
                return (curve, s == sense);
            }
            _ => None,
        };
        match got {
            Some(c) => (c, true),
            None => unread(self, name.into()),
        }
    }

    /// Control points, placed.
    fn points(&mut self, a: Option<&Arg>, p: &Place) -> Option<Vec<V3>> {
        let mut out = Vec::new();
        for r in refs(a) {
            out.push(self.point(r, p)?);
        }
        (!out.is_empty() && out.len() == list(a)?.len()).then_some(out)
    }

    /// A B-spline curve from a complex record's parts (B_SPLINE_CURVE, B_SPLINE_CURVE_WITH_KNOTS, and
    /// RATIONAL_B_SPLINE_CURVE where it is rational).
    fn bspline_curve_parts(&mut self, r: &Rec, p: &Place) -> Option<BSplineCurve> {
        let b = r.part("B_SPLINE_CURVE")?;
        let k = r.part("B_SPLINE_CURVE_WITH_KNOTS")?;
        let degree = num(b.first())?;
        let control = self.points(b.get(1), p)?;
        let knots = knots(k.first(), k.get(1))?;
        let weights = match r.part("RATIONAL_B_SPLINE_CURVE") {
            Some(w) => Some(list(w.first())?.iter().map(|x| num(Some(x))).collect::<Option<Vec<f64>>>()?),
            None => None,
        };
        bspline_curve(degree, control, weights, knots)
    }

    /// A surface; one that cannot be read as its type (counted).
    fn surface(&mut self, id: u64, p: &Place, depth: usize) -> Surface {
        let unread = |me: &mut Self, name: String| {
            me.unread_or_fault(id, &name, "a surface");
            Surface::Unread(name)
        };
        let Some(r) = self.rec(id) else {
            self.fault(format!("#{id}: no such surface"));
            return Surface::Unread(String::new());
        };
        if depth > DEPTH_MAX {
            return unread(self, r.name());
        }
        if r.parts.len() > 1 {
            self.used.insert(id);
            return match self.bspline_surface_parts(r, p) {
                Some(s) => Surface::BSpline(s),
                None => unread(self, r.name()),
            };
        }
        let Some((name, a)) = r.simple() else { return unread(self, r.name()) };
        self.used.insert(id);
        let got = match name {
            "PLANE" | "CYLINDRICAL_SURFACE" | "CONICAL_SURFACE" | "SPHERICAL_SURFACE" | "TOROIDAL_SURFACE" | "DEGENERATE_TOROIDAL_SURFACE" => {
                (|| {
                    let frame = self.placement(reference(a.get(1))?, p)?;
                    let l = |i: usize| num(a.get(i)).map(|v| v * p.len);
                    Some(match name {
                        "PLANE" => Surface::Plane { frame },
                        "CYLINDRICAL_SURFACE" => Surface::Cylinder { frame, radius: l(2)? },
                        "CONICAL_SURFACE" => Surface::Cone { frame, radius: l(2)?, half_angle: num(a.get(3))? * p.ang },
                        "SPHERICAL_SURFACE" => Surface::Sphere { frame, radius: l(2)? },
                        _ => Surface::Torus { frame, major: l(2)?, minor: l(3)? },
                    })
                })()
            }
            "B_SPLINE_SURFACE_WITH_KNOTS" => (|| {
                let (ud, vd) = (num(a.get(1))?, num(a.get(2))?);
                let control = self.grid(a.get(3), p)?;
                let u_knots = knots(a.get(8), a.get(10))?;
                let v_knots = knots(a.get(9), a.get(11))?;
                bspline_surface(ud, vd, control, None, u_knots, v_knots).map(Surface::BSpline)
            })(),
            "SURFACE_OF_REVOLUTION" => (|| {
                let (profile, _) = self.curve(reference(a.get(1))?, p, depth + 1);
                let ax = self.args(reference(a.get(2))?, "AXIS1_PLACEMENT")?;
                let origin = self.point(reference(ax.get(1))?, p)?;
                let axis = match ax.get(2) {
                    Some(Arg::Ref(d)) => self.direction(*d, p)?,
                    _ => p.xf.dir([0.0, 0.0, 1.0]),
                };
                Some(Surface::Revolution { profile: Box::new(profile), origin, axis })
            })(),
            "SURFACE_OF_LINEAR_EXTRUSION" => (|| {
                let (profile, _) = self.curve(reference(a.get(1))?, p, depth + 1);
                let v = self.args(reference(a.get(2))?, "VECTOR")?;
                let dir = self.direction(reference(v.get(1))?, p)?;
                let len = num(v.get(2))? * p.len;
                Some(Surface::Extrusion { profile: Box::new(profile), along: scale(dir, len) })
            })(),
            _ => None,
        };
        match got {
            Some(s) => s,
            None => unread(self, name.into()),
        }
    }

    /// A grid of control points, placed.
    fn grid(&mut self, a: Option<&Arg>, p: &Place) -> Option<Vec<Vec<V3>>> {
        let rows = list(a)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(self.points(Some(row), p)?);
        }
        Some(out)
    }

    fn bspline_surface_parts(&mut self, r: &Rec, p: &Place) -> Option<BSplineSurface> {
        let b = r.part("B_SPLINE_SURFACE")?;
        let k = r.part("B_SPLINE_SURFACE_WITH_KNOTS")?;
        let (ud, vd) = (num(b.first())?, num(b.get(1))?);
        let control = self.grid(b.get(2), p)?;
        let u_knots = knots(k.first(), k.get(2))?;
        let v_knots = knots(k.get(1), k.get(3))?;
        let weights = match r.part("RATIONAL_B_SPLINE_SURFACE") {
            Some(w) => Some(
                list(w.first())?
                    .iter()
                    .map(|row| list(Some(row))?.iter().map(|x| num(Some(x))).collect::<Option<Vec<f64>>>())
                    .collect::<Option<Vec<_>>>()?,
            ),
            None => None,
        };
        bspline_surface(ud, vd, control, weights, u_knots, v_knots)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Length,
    Angle,
    Other,
}

/// An SI prefix's factor.
fn prefix(p: &str) -> Option<f64> {
    Some(match p {
        "EXA" => 1e18,
        "PETA" => 1e15,
        "TERA" => 1e12,
        "GIGA" => 1e9,
        "MEGA" => 1e6,
        "KILO" => 1e3,
        "HECTO" => 1e2,
        "DECA" => 1e1,
        "DECI" => 1e-1,
        "CENTI" => 1e-2,
        "MILLI" => 1e-3,
        "MICRO" => 1e-6,
        "NANO" => 1e-9,
        "PICO" => 1e-12,
        "FEMTO" => 1e-15,
        "ATTO" => 1e-18,
        _ => return None,
    })
}

/// Every knot, each repeated as its multiplicity says; None where they are not numbers, do not match, would be too
/// many, or go down (by more than rounding).
fn knots(mults: Option<&Arg>, values: Option<&Arg>) -> Option<Vec<f64>> {
    let (m, v) = (list(mults)?, list(values)?);
    if m.len() != v.len() {
        return None;
    }
    let mut out = Vec::new();
    for (m, v) in m.iter().zip(v) {
        let (m, mut v) = (num(Some(m))?, num(Some(v))?);
        if !((1.0..=64.0).contains(&m) && m.fract() == 0.0 && v.is_finite()) {
            return None;
        }
        // a knot below the one before by no more than the rounding of the numbers written is that one
        if let Some(&l) = out.last()
            && v < l
        {
            if l - v > 1e-12 * (1.0 + l.abs().max(v.abs())) {
                return None;
            }
            v = l;
        }
        out.extend(std::iter::repeat_n(v, m as usize));
    }
    Some(out)
}

fn bspline_curve(degree: f64, control: Vec<V3>, weights: Option<Vec<f64>>, knots: Vec<f64>) -> Option<BSplineCurve> {
    if !(degree >= 1.0 && degree <= DEGREE_MAX as f64 && degree.fract() == 0.0) {
        return None;
    }
    let degree = degree as usize;
    if knots.len() != control.len() + degree + 1 || weights.as_ref().is_some_and(|w| w.len() != control.len() || w.iter().any(|w| !(*w > 0.0))) {
        return None;
    }
    Some(BSplineCurve { degree, control, weights, knots })
}

fn bspline_surface(
    ud: f64,
    vd: f64,
    control: Vec<Vec<V3>>,
    weights: Option<Vec<Vec<f64>>>,
    u_knots: Vec<f64>,
    v_knots: Vec<f64>,
) -> Option<BSplineSurface> {
    let ok = |d: f64| d >= 1.0 && d <= DEGREE_MAX as f64 && d.fract() == 0.0;
    if !ok(ud) || !ok(vd) {
        return None;
    }
    let (ud, vd) = (ud as usize, vd as usize);
    let nu = control.len();
    let nv = control.first()?.len();
    if control.iter().any(|r| r.len() != nv) || u_knots.len() != nu + ud + 1 || v_knots.len() != nv + vd + 1 {
        return None;
    }
    if let Some(w) = &weights
        && (w.len() != nu || w.iter().any(|r| r.len() != nv || r.iter().any(|x| !(*x > 0.0))))
    {
        return None;
    }
    Some(BSplineSurface { u_degree: ud, v_degree: vd, control, weights, u_knots, v_knots })
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n";
    const TAIL: &str = "ENDSEC;\nEND-ISO-10303-21;\n";

    #[test]
    fn numbers_as_step_writes_them() {
        for (s, v) in [("1.", 1.0), ("1.E-3", 1e-3), ("-2", -2.0), ("0.5", 0.5), ("+3.25E+2", 325.0), ("1.5e1", 15.0)] {
            assert_eq!(number(s), Some(v), "{s}");
        }
        assert_eq!(number("1.2.3"), None);
    }

    /// Text that is not STEP, or broken anywhere, reads as an error or as records skipped and counted: never a
    /// panic.
    #[test]
    fn broken_text_never_panics() {
        assert!(read("hello").is_err());
        let samples = [
            "#1=;",
            "#1=CARTESIAN_POINT(;",
            "#=X();",
            "#99999999999999999999999=X();",
            "#1=X((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((();",
            "#1=EDGE_LOOP('',(#1));#2=FACE_BOUND('',#1,.T.);#3=ADVANCED_FACE('',(#2),#4,.T.);#4=PLANE('',#5);",
            "#1=MANIFOLD_SOLID_BREP('',#2);#2=CLOSED_SHELL('',(#3));#3=ADVANCED_FACE('',(#4),#9,.T.);#4=FACE_BOUND('',#5,.T.);#5=EDGE_LOOP('',(#6));#6=ORIENTED_EDGE('',*,*,#6,.T.);",
            "#1=B_SPLINE_CURVE_WITH_KNOTS('',3,(#2),.UNSPECIFIED.,.F.,.F.,(1000000000),(0.),.UNSPECIFIED.);#2=CARTESIAN_POINT('',(1e400,0.,0.));",
            "#1=TRIMMED_CURVE('',#1,(),(),.T.,.UNSPECIFIED.);#2=EDGE_CURVE('',#3,#3,#1,.T.);#3=VERTEX_POINT('',#4);#4=CARTESIAN_POINT('',(0.,0.,0.));",
            "#1=SURFACE_CURVE('',#1,(),.CURVE_3D.);#2=EDGE_CURVE('',#3,#3,#1,.T.);#3=VERTEX_POINT('',#4);#4=CARTESIAN_POINT('',(0.,0.,0.));",
            "#1='unterminated",
            "#1=X('a''b',\"00\",.ENUM.,$,*,#2,(1,2,(3)),LENGTH_MEASURE(1.));",
            "/* a comment */ #1=CARTESIAN_POINT('', (0.,0.,0.)) /* and another */;",
        ];
        for s in samples {
            let m = read(&format!("{HEAD}{s}\n{TAIL}")).unwrap();
            assert!(m.bodies.len() <= 1, "{s}");
        }
        // every prefix of a real file
        let text = format!(
            "{HEAD}#1=MANIFOLD_SOLID_BREP('',#2);#2=CLOSED_SHELL('',(#3));#3=ADVANCED_FACE('',(#4),#10,.T.);#4=FACE_OUTER_BOUND('',#5,.T.);\
             #5=VERTEX_LOOP('',#6);#6=VERTEX_POINT('',#7);#7=CARTESIAN_POINT('',(0.,0.,1.));#10=SPHERICAL_SURFACE('',#11,1.);\
             #11=AXIS2_PLACEMENT_3D('',#12,#13,#14);#12=CARTESIAN_POINT('',(0.,0.,0.));#13=DIRECTION('',(0.,0.,1.));#14=DIRECTION('',(1.,0.,0.));\n{TAIL}"
        );
        for k in 0..text.len() {
            if text.is_char_boundary(k) {
                let _ = read(&text[..k]);
            }
        }
        let m = read(&text).unwrap();
        assert_eq!((m.bodies.len(), m.faces.len(), m.malformed), (1, 1, 0));
    }

    /// A file in inches and degrees whose one solid an assembly places twice: two bodies, every length in
    /// millimetres and the cone's angle in radians, each copy where its placement puts it (the second placement
    /// turned a quarter round z and moved 10 inches along x, the other moved 5 inches up).
    #[test]
    fn inches_degrees_and_an_assembly() {
        let text = format!(
            "{HEAD}#1=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
             #2=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#1);\n\
             #3=(CONVERSION_BASED_UNIT('INCH',#2)LENGTH_UNIT()NAMED_UNIT(#4));\n\
             #4=DIMENSIONAL_EXPONENTS(1.,0.,0.,0.,0.,0.,0.);\n\
             #5=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
             #6=PLANE_ANGLE_MEASURE_WITH_UNIT(PLANE_ANGLE_MEASURE(0.0174532925199433),#5);\n\
             #7=(CONVERSION_BASED_UNIT('DEGREE',#6)NAMED_UNIT(#8)PLANE_ANGLE_UNIT());\n\
             #8=DIMENSIONAL_EXPONENTS(0.,0.,0.,0.,0.,0.,0.);\n\
             #11=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n\
             #10=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(0.001),#3,'distance_accuracy_value','');\n\
             #9=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#10))GLOBAL_UNIT_ASSIGNED_CONTEXT((#3,#7))REPRESENTATION_CONTEXT('',''));\n\
             #19=MANIFOLD_SOLID_BREP('',#20);\n#20=CLOSED_SHELL('',(#21));\n#21=ADVANCED_FACE('',(#22),#30,.T.);\n\
             #22=FACE_OUTER_BOUND('',#23,.T.);\n#23=VERTEX_LOOP('',#24);\n#24=VERTEX_POINT('',#25);\n#25=CARTESIAN_POINT('',(1.,2.,3.));\n\
             #30=CONICAL_SURFACE('',#31,2.,30.);\n#31=AXIS2_PLACEMENT_3D('',#32,#33,#34);\n#32=CARTESIAN_POINT('',(1.,0.,0.));\n\
             #33=DIRECTION('',(0.,0.,1.));\n#34=DIRECTION('',(1.,0.,0.));\n\
             #40=ADVANCED_BREP_SHAPE_REPRESENTATION('',(#19),#9);\n#41=SHAPE_REPRESENTATION('',(#50,#51,#52),#9);\n\
             #50=AXIS2_PLACEMENT_3D('',#53,$,$);\n#53=CARTESIAN_POINT('',(0.,0.,0.));\n\
             #51=AXIS2_PLACEMENT_3D('',#54,#55,#56);\n#54=CARTESIAN_POINT('',(10.,0.,0.));\n#55=DIRECTION('',(0.,0.,1.));\n#56=DIRECTION('',(0.,1.,0.));\n\
             #52=AXIS2_PLACEMENT_3D('',#57,$,$);\n#57=CARTESIAN_POINT('',(0.,0.,5.));\n\
             #60=(REPRESENTATION_RELATIONSHIP('','',#40,#41)REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#61)SHAPE_REPRESENTATION_RELATIONSHIP());\n\
             #61=ITEM_DEFINED_TRANSFORMATION('','',#50,#51);\n\
             #62=(REPRESENTATION_RELATIONSHIP('','',#40,#41)REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#63)SHAPE_REPRESENTATION_RELATIONSHIP());\n\
             #63=ITEM_DEFINED_TRANSFORMATION('','',#50,#52);\n{TAIL}"
        );
        let m = read(&text).unwrap();
        assert_eq!((m.bodies.len(), m.faces.len(), m.malformed), (2, 2, 0), "{:?}", m.faults);
        assert!((m.length_unit - 25.4).abs() < 1e-12 && (m.angle_unit - std::f64::consts::PI / 180.0).abs() < 1e-15);
        assert!((m.uncertainty.unwrap() - 0.0254).abs() < 1e-15);
        let close = |p: V3, q: V3| (0..3).all(|k| (p[k] - q[k]).abs() < 1e-9);
        // each copy's vertex and cone, in the order the placements were read
        let mut seen = Vec::new();
        for f in &m.faces {
            let Loop::Vertex(v) = f.bounds[0].lp else { panic!("a vertex loop") };
            let Surface::Cone { frame, radius, half_angle } = f.surface else { panic!("a cone") };
            assert!((radius - 50.8).abs() < 1e-12 && (half_angle - std::f64::consts::FRAC_PI_6).abs() < 1e-12);
            seen.push((m.vertices[v], frame.origin, frame.axis, frame.ref_dir));
        }
        seen.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
        let up = &seen[0];
        assert!(close(up.0, [25.4, 50.8, 76.2 + 127.0]) && close(up.1, [25.4, 0.0, 127.0]) && close(up.3, [1.0, 0.0, 0.0]), "{up:?}");
        let turned = &seen[1];
        assert!(close(turned.0, [254.0 - 50.8, 25.4, 76.2]) && close(turned.1, [254.0, 25.4, 0.0]), "{turned:?}");
        assert!(close(turned.2, [0.0, 0.0, 1.0]) && close(turned.3, [0.0, 1.0, 0.0]), "{turned:?}");
    }
}
