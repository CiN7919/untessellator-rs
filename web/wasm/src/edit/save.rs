//! A painting kept outside the module (the page's store.js: the browser's storage, a .untess file) and made again from
//! it by any later version, with nothing fitted again: what is kept is what the painting is (each region's surface or
//! patch, its tolerance, each facet's region, the bodies' tolerances), not how it was painted.
//!
//! - `save()`: the painting being edited (what `edit_apply` would apply), else the one
//!   kept, written in `saved_ptr`/`saved_len`; nothing changed. Info: `format`, `regions`, `unpainted`. 1 when there
//!   is none, or while a brush stroke is open.
//! - `restore()`: the painting written in `saved(len)`'s buffer made again on the file in the input buffer: shown and
//!   kept as `edit_apply` shows and keeps one. 1 when it cannot be (info: {"error": ...}): not a painting, damaged, of a
//!   format not known here, or of other facets than the file's as this version reads it.
//!
//! The format's number is its first word after the mark. It goes up only when a reader of the one before would read it
//! wrong, and a painting is written in the lowest format that holds it, so a version reads whatever it can hold.
//! **Format 1 is out in the users' browsers and files: its layout never changes, and every later version reads it**
//! (`testdata/saved-1.bin`, `a_painting_saved_in_format_1_opens`; so with 2).
//!
//! Format 1, little-endian, `opt` a number or NaN (none):
//! - the mark `UTPAINT\0`, the format (u32), the facets' count n (u32), the hash of their corners ([`corners_hash`], u64);
//! - the point tolerance x the diagonal (f64), flags (u32: 1 it was given, 2 read from the bends), the face tolerance
//!   and its floor (opt f64 each, mm), the edges the seams shut (u32; u32::MAX: not said);
//! - the bodies painted apart, their count (u32; 0: painted whole), each its tolerance x its own diagonal (f64), its
//!   face tolerance and floor (opt f64 each); where there are any, each facet's body (n u32);
//! - the regions' count (u32), each: its kind (u32: 1 plane .. 5 torus, 6 a patch), its tolerance and its farthest
//!   corner (f64 each, mm), then its surface: a plane's origin and normal; a cylinder's axis, point and radius; a
//!   cone's axis, apex and half angle; a sphere's centre and radius; a torus's axis, centre, major and minor radius (f64
//!   each); a patch's degrees (2 u32), counts (2 u32), control points (3 f64 each) and knots (f64), then whether its
//!   curves alone lay it (u32); then its curves' words, counted (u32) and as `edit_guides` reads them, and what the last
//!   fit made of each, counted (u32), a word each ([`USES`]);
//! - each facet's region by its place in that list (n u32; u32::MAX: unpainted). Nothing after.
//!
//! Format 2: as format 1, with a curve fitted through vertices among some patch's (its words' way 4 or more, RFC 0008);
//! a painting without one is written in format 1 still.

use super::super::{Apart, Basis, Kept, Output, State, esc, kept_again, mesh_of, shown, state};
use super::{Curve, Editor, Guides, KINDS, PATCH, Region, applied, applied_to, curves_read, from_painting, guides_given, guides_kept};
use std::sync::Arc;
use untessellator_core::geom::V3;
use untessellator_core::mesh::Mesh;
use untessellator_core::nurbs::Nurbs;
use untessellator_core::painting;
use untessellator_core::patch;
use untessellator_core::pipeline;
use untessellator_core::surface::Surface;
use untessellator_core::watch::Watch;

const MARK: &[u8; 8] = b"UTPAINT\0";
/// The newest format written and read here.
const FORMAT: u32 = 2;
/// No region, no count: a word that is none.
const NO: u32 = u32::MAX;
/// What a fit makes of a curve, by its word in the format: the places never change, a new use goes last.
const USES: [patch::Use; 14] = [
    patch::Use::Used,
    patch::Use::Outside,
    patch::Use::Hole,
    patch::Use::Edge,
    patch::Use::Corner,
    patch::Use::Sides,
    patch::Use::SameWay,
    patch::Use::Overlaps,
    patch::Use::Unordered,
    patch::Use::Folds,
    patch::Use::Unsolved,
    patch::Use::Loose,
    patch::Use::Section,
    patch::Use::Bent,
];

/// The facets' corners in their order, to single precision (-0 as 0), hashed (FNV-1a, 64 bits, a word at a time): the
/// facets a painting is of, told apart from another file's or the same file read in another order.
fn corners_hash(mesh: &Mesh) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &x in &mesh.positions {
        let x = x as f32;
        h = (h ^ u64::from(if x == 0.0 { 0 } else { x.to_bits() })).wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

// ── writing ─────────────────────────────────────────────────────────────────

#[derive(Default)]
struct Writer(Vec<u8>);

impl Writer {
    fn word(&mut self, x: u32) {
        self.0.extend(x.to_le_bytes());
    }
    /// A count or a facet's number.
    fn count(&mut self, x: usize) -> Result<(), String> {
        self.word(u32::try_from(x).ok().filter(|&x| x != NO).ok_or("too large to save")?);
        Ok(())
    }
    fn num(&mut self, x: f64) {
        self.0.extend(x.to_le_bytes());
    }
    fn opt(&mut self, x: Option<f64>) {
        self.num(x.unwrap_or(f64::NAN));
    }
    fn point(&mut self, p: V3) {
        p.into_iter().for_each(|x| self.num(x));
    }
}

/// A patch region's curves as `edit_guides` reads them.
fn words_of(curves: &[Curve]) -> Result<Vec<u32>, String> {
    let mut w = vec![u32::try_from(curves.len()).map_err(|_| "too many curves to save".to_string())?];
    for c in curves {
        c.words(&mut w)?;
    }
    Ok(w)
}

/// The painting `ed` is on `mesh`, of the bodies `apart` (none: whole), in the lowest format that holds it.
fn written(mesh: &Mesh, ed: &Editor, apart: Option<&Apart>) -> Result<Vec<u8>, String> {
    if ed.stroke.is_some() {
        return Err("a brush stroke is open: end it first".into());
    }
    let mut w = Writer(MARK.to_vec());
    let fitted = ed.regions.iter().flatten().any(|v| v.surfaced() && v.guides.iter().any(|c| c.fit.is_some()));
    w.word(if fitted { 2 } else { 1 });
    w.count(mesh.count)?;
    w.0.extend(corners_hash(mesh).to_le_bytes());
    let b = &ed.basis;
    w.num(mesh.on_rel);
    w.word(u32::from(b.tol_given) + 2 * u32::from(b.from_bends));
    w.opt(b.face_tol);
    w.opt(b.face_floor);
    match b.barriers {
        Some(n) => w.count(n)?,
        None => w.word(NO),
    }
    let bodies = apart.map_or(&[][..], |a| &a.bodies);
    w.count(bodies.len())?;
    for b in bodies {
        w.num(b.on_rel);
        w.opt(b.settings.face_tol);
        w.opt(b.settings.face_floor);
    }
    if !bodies.is_empty() {
        let mut of = vec![NO; mesh.count];
        for (k, b) in bodies.iter().enumerate() {
            for &t in &b.facets {
                if let Some(o) = of.get_mut(t) {
                    *o = u32::try_from(k).unwrap_or(NO);
                }
            }
        }
        of.into_iter().for_each(|k| w.word(k));
    }
    // the regions there, numbered without the gaps
    let mut place = vec![NO; ed.regions.len()];
    let there: Vec<(usize, &Region)> = ed.regions.iter().enumerate().filter_map(|(r, v)| Some((r, v.as_ref().filter(|v| v.surfaced())?))).collect();
    w.count(there.len())?;
    for (k, &(r, v)) in there.iter().enumerate() {
        place[r] = u32::try_from(k).unwrap_or(NO);
        region_written(&mut w, v)?;
    }
    for &r in &ed.owner {
        w.word(place.get(r).copied().unwrap_or(NO));
    }
    Ok(w.0)
}

fn region_written(w: &mut Writer, v: &Region) -> Result<(), String> {
    let head = |w: &mut Writer, kind: u32| {
        w.word(kind);
        w.num(v.tol);
        w.num(v.worst);
    };
    match (&v.patch, v.surface) {
        (Some(n), _) => {
            head(w, PATCH);
            for x in n.degree().into_iter().chain(n.count()) {
                w.count(x)?;
            }
            n.control().iter().for_each(|&p| w.point(p));
            n.knots().iter().flatten().for_each(|&k| w.num(k));
            w.word(u32::from(v.by_hand));
        }
        (None, Some(s)) => {
            head(w, KINDS.iter().position(|&k| k == s.kind()).map_or(0, |k| k as u32 + 1));
            match s {
                Surface::Plane { origin, normal } => [origin, normal].into_iter().for_each(|p| w.point(p)),
                Surface::Cylinder { axis, point, radius } => {
                    [axis, point].into_iter().for_each(|p| w.point(p));
                    w.num(radius);
                }
                Surface::Cone { axis, apex, half_angle } => {
                    [axis, apex].into_iter().for_each(|p| w.point(p));
                    w.num(half_angle);
                }
                Surface::Sphere { center, radius } => {
                    w.point(center);
                    w.num(radius);
                }
                Surface::Torus { axis, center, major, minor } => {
                    [axis, center].into_iter().for_each(|p| w.point(p));
                    w.num(major);
                    w.num(minor);
                }
            }
        }
        (None, None) => return Err("a region on no surface".into()),
    }
    let words = words_of(&v.guides)?;
    w.count(words.len())?;
    words.into_iter().for_each(|x| w.word(x));
    w.count(v.uses.len())?;
    for u in &v.uses {
        w.word(USES.iter().position(|x| x == u).map_or(NO, |k| k as u32));
    }
    Ok(())
}

// ── reading ─────────────────────────────────────────────────────────────────

/// The bytes left. Every read past their end is an error, and a list is read only once they are known to hold it.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Result<&'a [u8], String> {
        let (head, rest) = self.0.split_at_checked(n).ok_or("the saved painting is cut short")?;
        self.0 = rest;
        Ok(head)
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N], String> {
        self.bytes(N)?.try_into().map_err(|_| "the saved painting is cut short".to_string())
    }
    fn word(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.array()?))
    }
    fn count(&mut self) -> Result<usize, String> {
        Ok(self.word()? as usize)
    }
    fn words(&mut self, n: usize) -> Result<Vec<u32>, String> {
        Ok(self.bytes(n.saturating_mul(4))?.as_chunks::<4>().0.iter().map(|&b| u32::from_le_bytes(b)).collect())
    }
    /// A number, NaN and all.
    fn raw(&mut self) -> Result<f64, String> {
        Ok(f64::from_le_bytes(self.array()?))
    }
    fn opt(&mut self) -> Result<Option<f64>, String> {
        Ok(Some(self.raw()?).filter(|x| x.is_finite()))
    }
    fn num(&mut self) -> Result<f64, String> {
        self.opt()?.ok_or_else(|| "the saved painting is damaged: a number that is none".to_string())
    }
    /// A length above 0.
    fn length(&mut self) -> Result<f64, String> {
        let x = self.num()?;
        if x > 0.0 { Ok(x) } else { Err(format!("the saved painting is damaged: a length of {x}")) }
    }
    fn point(&mut self) -> Result<V3, String> {
        Ok([self.num()?, self.num()?, self.num()?])
    }
    fn unit(&mut self) -> Result<V3, String> {
        let p = self.point()?;
        let long = p.iter().map(|x| x * x).sum::<f64>().sqrt();
        if (long - 1.0).abs() < 1e-3 { Ok(p) } else { Err(format!("the saved painting is damaged: a direction of length {long}")) }
    }
}

/// A body's tolerance x its diagonal, its face tolerance and the floor of it.
type BodyTold = (f64, Option<f64>, Option<f64>);

/// A saved painting read, not yet held against a mesh.
struct Saved {
    count: usize,
    hash: u64,
    on_rel: f64,
    basis: Basis,
    bodies: Vec<BodyTold>,
    body_of: Vec<u32>,
    regions: Vec<Region>,
    owner: Vec<u32>,
}

fn read(data: &[u8]) -> Result<Saved, String> {
    let mut r = Reader(data);
    if r.bytes(MARK.len()).ok() != Some(&MARK[..]) {
        return Err("not a saved painting".into());
    }
    let format = r.word()?;
    if format == 0 || format > FORMAT {
        return Err(format!("the painting is saved in format {format}, and this version reads up to {FORMAT}"));
    }
    let count = r.count()?;
    let hash = u64::from_le_bytes(r.array()?);
    let on_rel = r.length()?;
    let flags = r.word()?;
    let (face_tol, face_floor) = (r.opt()?, r.opt()?);
    let barriers = Some(r.word()?).filter(|&n| n != NO).map(|n| n as usize);
    let basis =
        Basis { tol_given: flags & 1 != 0, face_tol, face_floor, from_bends: flags & 2 != 0, steps: String::new(), memory: (0, None), barriers };
    let mut bodies = Vec::new();
    for _ in 0..r.count()? {
        bodies.push((r.length()?, r.opt()?, r.opt()?));
    }
    let body_of = if bodies.is_empty() { Vec::new() } else { r.words(count)? };
    let mut regions = Vec::new();
    for _ in 0..r.count()? {
        regions.push(region_read(&mut r)?);
    }
    let owner = r.words(count)?;
    if !r.0.is_empty() {
        return Err(format!("the saved painting is damaged: {} bytes after its end", r.0.len()));
    }
    Ok(Saved { count, hash, on_rel, basis, bodies, body_of, regions, owner })
}

fn region_read(r: &mut Reader) -> Result<Region, String> {
    let kind = r.word()?;
    let (tol, worst) = (r.length()?, r.raw()?);
    let (mut patch, mut by_hand) = (None, false);
    let surface = match kind {
        1 => Some(Surface::Plane { origin: r.point()?, normal: r.unit()? }),
        2 => Some(Surface::Cylinder { axis: r.unit()?, point: r.point()?, radius: r.length()? }),
        3 => Some(Surface::Cone { axis: r.unit()?, apex: r.point()?, half_angle: r.length()? }),
        4 => Some(Surface::Sphere { center: r.point()?, radius: r.length()? }),
        5 => Some(Surface::Torus { axis: r.unit()?, center: r.point()?, major: r.length()?, minor: r.length()? }),
        PATCH => {
            let (degree, net) = ([r.count()?, r.count()?], [r.count()?, r.count()?]);
            let mut nums = |n: usize| -> Result<Vec<f64>, String> {
                Ok(r.bytes(n.saturating_mul(8))?.as_chunks::<8>().0.iter().map(|&b| f64::from_le_bytes(b)).collect())
            };
            let control = nums(net[0].saturating_mul(net[1]).saturating_mul(3))?.as_chunks::<3>().0.to_vec();
            let along = |k: usize| net[k].saturating_add(degree[k]).saturating_add(1);
            let knots = [nums(along(0))?, nums(along(1))?];
            let n = Nurbs::new(degree, net, control, knots, &Watch::none()).ok_or("the saved painting is damaged: a patch that is no surface")?;
            patch = Some(Arc::new(n));
            by_hand = r.word()? != 0;
            None
        }
        k => return Err(format!("the saved painting is damaged: a region of kind {k}")),
    };
    let words = r.count()?;
    let guides = curves_read(&r.words(words)?)?;
    let uses = r.count()?;
    // a use not known here: what the fit made of the curves is not said until the next fit
    let uses: Option<Vec<patch::Use>> = r.words(uses)?.into_iter().map(|u| USES.get(u as usize).cloned()).collect();
    let uses = uses.filter(|u| u.len() == guides.len()).unwrap_or_default();
    Ok(Region { surface, patch, tol, worst, group: None, guides, uses, by_hand })
}

/// The painting `saved` made again on the file `data`: what it gives the page, and its patches' curves by group.
fn restored(data: &[u8], saved: &[u8]) -> Result<(Output, Vec<(usize, Guides)>), String> {
    let Saved { count, hash, on_rel, basis, bodies, body_of, regions, owner } = read(saved)?;
    let mut mesh = mesh_of(data)?;
    if mesh.count != count {
        return Err(format!("the painting is of {count} facets, the file has {}", mesh.count));
    }
    if corners_hash(&mesh) != hash {
        return Err("the painting is of other facets than the file's, or in another order".into());
    }
    if on_rel > untessellator_core::measurements::MAX_TOL {
        return Err(format!("the saved painting is damaged: a tolerance of {on_rel} x the diagonal"));
    }
    mesh.on_rel = on_rel;
    let settings = |face_tol, face_floor| painting::Settings { face_tol, face_floor, ..painting::Settings::default() };
    let whole = settings(basis.face_tol, basis.face_floor);
    let mut ed = Editor::new(None, count, whole.face_tol(), basis.clone());
    for v in regions {
        let r = ed.add_region();
        ed.regions[r] = Some(v);
    }
    for (t, &r) in owner.iter().enumerate() {
        match r {
            NO => {}
            r if (r as usize) < ed.regions.len() => ed.put_owner(t, r as usize),
            r => return Err(format!("the saved painting is damaged: facet {t} in region {r} of {}", ed.regions.len())),
        }
    }
    let out = if bodies.is_empty() {
        applied(mesh, &ed, basis)?
    } else {
        let mut told: Vec<pipeline::Told> =
            bodies.into_iter().map(|(on_rel, tol, floor)| pipeline::Told { facets: Vec::new(), on_rel, settings: settings(tol, floor) }).collect();
        for (t, &k) in body_of.iter().enumerate() {
            told.get_mut(k as usize).ok_or_else(|| format!("the saved painting is damaged: facet {t} in body {k}"))?.facets.push(t);
        }
        let u = pipeline::unpainted(mesh, whole, told, &Watch::none()).map_err(|e| e.to_string())?;
        applied_to(kept_again(u, whole.face_tol(), basis), &ed)?
    };
    let guides = guides_kept(&ed, Some(&out.kept));
    Ok((out, guides))
}

// ── the calls ───────────────────────────────────────────────────────────────

/// The painting being edited, else the one kept, written, and the info of it.
fn saving(st: &State) -> Result<(Vec<u8>, String), String> {
    let of_kept = |k: &Kept| {
        let mut ed = from_painting(k);
        guides_given(&mut ed, &st.patch_guides);
        ed
    };
    let (bytes, regions, unpainted) = match (&st.edit, &st.kept) {
        (Some(ed), kept) => {
            let (mesh, apart) = match (&ed.own, kept) {
                (Some(m), _) => (m, None),
                (None, Some(k)) => (&k.mesh, k.apart.as_ref()),
                (None, None) => return Err("no painting kept".into()),
            };
            (written(mesh, ed, apart)?, ed.alive(), ed.unpainted)
        }
        (None, Some(k)) => {
            let ed = of_kept(k);
            (written(&k.mesh, &ed, k.apart.as_ref())?, ed.alive(), ed.unpainted)
        }
        (None, None) => return Err("no painting kept".into()),
    };
    let format = bytes.get(MARK.len()).copied().unwrap_or(0);
    Ok((bytes, format!("{{\"format\":{format},\"regions\":{regions},\"unpainted\":{unpainted}}}")))
}

/// Writes the painting being edited, else the one kept (see the module).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn save() -> u32 {
    let mut st = state();
    let (saved, info, failed) = match saving(&st) {
        Ok((bytes, info)) => (bytes, info, 0),
        Err(e) => (Vec::new(), format!("{{\"error\":\"{}\"}}", esc(&e)), 1),
    };
    st.saved = saved;
    st.info = info.into_bytes();
    failed
}

/// A buffer of `len` bytes for a saved painting: its address in the module's memory.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn saved(len: usize) -> usize {
    let mut st = state();
    st.saved = vec![0; len];
    st.saved.as_mut_ptr() as usize
}

/// Makes the painting saved again on the input (see the module). Any painting kept is let go.
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn restore() -> u32 {
    let (data, saved) = {
        let mut st = state();
        st.forget();
        (std::mem::take(&mut st.input), std::mem::take(&mut st.saved))
    };
    let (out, guides) = match restored(&data, &saved) {
        Ok((out, guides)) => (Ok(out), guides),
        Err(e) => (Err(e), Vec::new()),
    };
    let mut st = state();
    let failed = shown(&mut st, out);
    st.patch_guides = guides;
    failed
}

#[cfg(test)]
mod tests {
    use super::super::super::{EXTRUSIONS, PATCHES, asked, cubes_stl, run};
    use super::super::{Crossed, Fitted};
    use super::*;

    const SAMPLE: &[u8] = include_bytes!("../../../../testdata/SampleBracket.stl");

    fn painted(data: &[u8]) -> Kept {
        run(data, &asked(None, None, 1), None, &|_: &str| {}).expect("painted").kept
    }

    fn save_kept(k: &Kept, guides: &[(usize, Guides)]) -> Vec<u8> {
        let mut ed = from_painting(k);
        guides_given(&mut ed, guides);
        written(&k.mesh, &ed, k.apart.as_ref()).expect("written")
    }

    /// The same groups on the same surfaces at the same tolerances, bit for bit, and the same bodies.
    fn same(a: &Kept, b: &Kept) {
        assert_eq!(a.painted.owner, b.painted.owner);
        assert_eq!(a.painted.groups.len(), b.painted.groups.len());
        for (g, h) in a.painted.groups.iter().zip(&b.painted.groups) {
            assert_eq!((g.id, &g.tris, g.surface, g.tol, &g.patch), (h.id, &h.tris, h.surface, h.tol, &h.patch));
        }
        assert_eq!(a.mesh.exact(), b.mesh.exact());
        assert_eq!(a.face_tol, b.face_tol);
        let bodies = |k: &Kept| k.bodies().iter().map(|b| (b.facets.clone(), b.tol, b.settings.face_tol(), b.groups.clone())).collect::<Vec<_>>();
        assert_eq!(bodies(a), bodies(b));
    }

    #[test]
    fn a_painting_saved_and_made_again_is_the_same() {
        let first = painted(SAMPLE);
        let bytes = save_kept(&first, &[]);
        let (again, _) = restored(SAMPLE, &bytes).expect("made again");
        same(&first, &again.kept);
        assert_eq!(save_kept(&again.kept, &[]), bytes, "saved again, the same bytes");
    }

    /// Patches and extrusions the flow read itself (no curve of theirs drawn) come back as they were; not asked for, there
    /// is none.
    #[test]
    fn faces_the_flow_read_come_back() {
        use untessellator_shapes::catalogue::{CHANGES, SHAPES, made};
        for (id, added, extruded) in [("saddle", PATCHES, false), ("cam", EXTRUSIONS, true)] {
            let i = SHAPES.iter().position(|s| s.id == id).expect("a shape");
            let values: Vec<f64> = SHAPES[i].params.iter().chain(CHANGES).map(|p| p.default).collect();
            let data = made(i, &values).expect("made").stl();
            let found = |k: &Kept| k.painted.groups.iter().filter_map(|g| g.patch.as_ref()).filter(|n| n.extrusion().is_some() == extruded).count();
            assert_eq!(found(&painted(&data)), 0, "{id}");
            let first = run(&data, &asked(None, None, 1 + added), None, &|_: &str| {}).expect("painted").kept;
            assert!(found(&first) > 0, "{id}");
            let (again, _) = restored(&data, &save_kept(&first, &[])).expect("made again");
            same(&first, &again.kept);
        }
    }

    #[test]
    fn bodies_painted_apart_come_back_apart() {
        let data = cubes_stl(&[([0.0; 3], 100.0), ([200.0, 0.0, 0.0], 1.0)]);
        let first = painted(&data);
        assert_eq!(first.bodies().len(), 2);
        let (again, _) = restored(&data, &save_kept(&first, &[])).expect("made again");
        same(&first, &again.kept);
    }

    /// The sample painted, one of its curved regions made a patch (a facet of it given), with a tracked curve and, where
    /// `fitted`, one fitted through vertices.
    fn curved(fitted: bool) -> (Kept, Editor, usize) {
        let k = painted(SAMPLE);
        let t = k.painted.groups.iter().find(|g| g.surface.is_some_and(|s| s.kind().curved())).expect("a curved group").tris[0];
        let curve = Curve { way: patch::Way::V, jump: true, bases: vec![(1, 2, true)], edges: vec![(1, 2), (3, super::super::OPEN + 1)], fit: None };
        let net = Nurbs::new(
            [1, 1],
            [2, 2],
            vec![[0.1, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.3], [1.0, 1.0, 0.0]],
            [vec![0.0, 0.0, 1.0, 1.0], vec![0.0, 0.0, 1.0, 1.0]],
            &Watch::none(),
        )
        .expect("a patch");
        let mut ed = from_painting(&k);
        let r = ed.owner[t];
        let v = ed.regions[r].as_mut().expect("its region");
        (v.surface, v.patch, v.guides, v.uses, v.by_hand) = (None, Some(Arc::new(net)), vec![curve], vec![patch::Use::Folds], true);
        if fitted {
            let on = vec![Crossed { facet: 1, side: 2, share: 0.0, place: [0.5; 3] }, Crossed { facet: 3, side: 0, share: 0.25, place: [1.5; 3] }];
            let fit = Some(Fitted { tol: 0.1, points: vec![(1, 2), (4, 0)], on });
            v.guides.push(Curve { way: patch::Way::U, jump: false, bases: vec![], edges: vec![], fit });
            v.uses.push(patch::Use::Used);
        }
        (k, ed, t)
    }

    /// A patch with its curves and its map by hand: its net, its knots and its curves as they were; in format 1 but for
    /// a curve fitted through vertices.
    #[test]
    fn a_patch_and_its_curves_come_back() {
        for (fitted, format) in [(false, 1), (true, 2)] {
            let (k, ed, t) = curved(fitted);
            let want = ed.regions[ed.owner[t]].clone().expect("a region");
            let bytes = written(&k.mesh, &ed, None).expect("written");
            assert_eq!(bytes[8], format);
            let (out, guides) = restored(SAMPLE, &bytes).expect("made again");
            let group = out.kept.painted.groups.iter().find(|h| h.tris.contains(&t)).expect("its group");
            assert_eq!(group.patch.as_ref(), want.patch.as_deref());
            let (_, (curves, uses, by_hand)) = guides.iter().find(|(id, _)| *id == group.id).expect("its curves");
            assert_eq!((curves, uses, *by_hand), (&want.guides, &want.uses, true));
            assert_eq!(save_kept(&out.kept, &guides).len(), bytes.len());
        }
    }

    /// An extrusion saved comes back as one, in the same format: its numbers say what it is.
    #[test]
    fn an_extrusion_comes_back() {
        let (data, mesh, ed, r) = super::super::tests::swept_painted(super::super::EXTRUSION);
        let want = ed.regions[r].clone().expect("a region");
        let bytes = written(&mesh, &ed, None).expect("written");
        let (out, _) = restored(&data, &bytes).expect("made again");
        let t = ed.facets_of(r)[0];
        let group = out.kept.painted.groups.iter().find(|h| h.tris.contains(&t)).expect("its group");
        assert_eq!(group.patch.as_ref(), want.patch.as_deref());
        assert!(group.patch.as_ref().is_some_and(|n| n.extrusion().is_some()));
    }

    /// The file a page of the first version with storage wrote: read by this one and every later one.
    #[test]
    fn a_painting_saved_in_format_1_opens() {
        let bytes = include_bytes!("../../testdata/saved-1.bin");
        let (out, _) = restored(SAMPLE, bytes).expect("format 1 opens in every version");
        let (groups, unpainted) = (&out.kept.painted.groups, out.kept.painted.unpainted);
        assert_eq!(save_kept(&out.kept, &[]), bytes, "{} groups, {unpainted} unpainted", groups.len());
    }

    /// The file the first version with fitted curves wrote: read by this one and every later one.
    #[test]
    fn a_painting_saved_in_format_2_opens() {
        let bytes = include_bytes!("../../testdata/saved-2.bin");
        let (out, guides) = restored(SAMPLE, bytes).expect("format 2 opens in every version");
        let (_, ed, t) = curved(true);
        let group = out.kept.painted.groups.iter().find(|h| h.tris.contains(&t)).expect("its group");
        let (_, (curves, ..)) = guides.iter().find(|(id, _)| *id == group.id).expect("its curves");
        assert_eq!(Some(curves), ed.regions[ed.owner[t]].as_ref().map(|v| &v.guides));
    }

    /// Writes that file, once a format: `cargo test -- --ignored writes_the_saved_painting`.
    #[test]
    #[ignore = "writes testdata/saved-<format>.bin, only when a format is new"]
    fn writes_the_saved_painting() {
        let path = format!("{}/testdata/saved-{FORMAT}.bin", env!("CARGO_MANIFEST_DIR"));
        assert!(!std::path::Path::new(&path).exists(), "{path} is there: a format out in the world never changes");
        let (k, ed, _) = curved(true);
        std::fs::write(path, written(&k.mesh, &ed, None).expect("written")).expect("kept");
    }

    #[test]
    fn damaged_or_foreign_bytes_are_refused() {
        let k = painted(SAMPLE);
        let good = save_kept(&k, &[]);
        let why = |b: &[u8]| restored(SAMPLE, b).err().expect("refused");
        assert!(why(b"").contains("not a saved painting"));
        assert!(why(&[&good[..], &[0]].concat()).contains("after its end"));
        let mut newer = good.clone();
        newer[8] = 3;
        assert!(why(&newer).contains("format 3"));
        let cube = cubes_stl(&[([0.0; 3], 1.0)]);
        assert!(restored(&cube, &good).err().expect("refused").contains("facets"));
        // the same file, its first two facets the other way round
        let mut turned = SAMPLE.to_vec();
        let (a, b) = turned[84..184].split_at_mut(50);
        a.swap_with_slice(b);
        assert!(restored(&turned, &good).err().expect("refused").contains("another order"));
        // cut anywhere, or a byte changed anywhere: an error or a painting, never a panic (read alone, over them all)
        for n in 0..good.len() {
            assert!(read(&good[..n]).is_err(), "cut at {n}");
        }
        for at in 0..good.len() {
            for flip in [0x01, 0x80, 0xff] {
                let mut bad = good.clone();
                bad[at] ^= flip;
                drop(read(&bad));
            }
        }
        for at in (0..good.len()).step_by(good.len() / 60 + 1) {
            let mut bad = good.clone();
            bad[at] ^= 0xff;
            drop(restored(SAMPLE, &bad));
        }
    }

    #[test]
    fn an_open_stroke_is_not_saved() {
        let k = painted(SAMPLE);
        let mut ed = from_painting(&k);
        ed.stroke = Some(super::super::Stroke::default());
        assert!(written(&k.mesh, &ed, None).is_err());
        assert!(super::super::NONE as u32 == NO);
    }
}
