//! The gallery's original parts as it scores against them: every ADVANCED_FACE with its analytic surface (plane,
//! cylinder, cone, sphere, torus), read by untessellator's STEP reader (`untessellator::step::read`, in millimetres).
//! No trims: the faces' boundaries come from the mesh (see main.rs).
//!
//! A part's folder holds its mesh as `input.stl` or `input.ctm` (OpenCTM: `stl::load` reads both) and its STEP as
//! `original.step` or `original.step.zst` (zstd, as the annotated set keeps it: `zstd -19 --long=27`).

use std::io::Read;
use std::path::{Path, PathBuf};
use untessellator::geom::*;
use untessellator::surface::Surface;

/// The meshes a part's folder may hold, in the order they are looked for.
const MESHES: [&str; 2] = ["input.stl", "input.ctm"];

/// The largest zstd window a STEP may be compressed with (`--long=27`: 128 MB).
const WINDOW_LOG_MAX: u32 = 27;

/// A part folder's mesh, `input.stl` or `input.ctm`; None when it has neither.
pub fn mesh_path(dir: &Path) -> Option<PathBuf> {
    MESHES.iter().map(|m| dir.join(m)).find(|p| p.is_file())
}

/// A part folder's original STEP as text: `original.step`, else `original.step.zst` decompressed.
pub fn read_original(dir: &Path) -> Result<String, String> {
    let plain = dir.join("original.step");
    if plain.is_file() {
        return std::fs::read_to_string(&plain).map_err(|e| format!("{}: {e}", plain.display()));
    }
    let packed = dir.join("original.step.zst");
    let file = std::fs::File::open(&packed).map_err(|e| format!("{}: {e} (and no original.step)", packed.display()))?;
    decompress(file).map_err(|e| format!("{}: {e}", packed.display()))
}

/// zstd-compressed text, decompressed with a window of up to 2^WINDOW_LOG_MAX bytes.
fn decompress(from: impl Read) -> std::io::Result<String> {
    let mut d = zstd::stream::read::Decoder::new(from)?;
    d.window_log_max(WINDOW_LOG_MAX)?;
    let mut text = String::new();
    d.read_to_string(&mut text)?;
    Ok(text)
}

pub struct Step {
    /// One per ADVANCED_FACE, in file order: its surface, or None when it is not analytic (a B-spline, say).
    pub faces: Vec<Option<Surface>>,
    /// The same faces' surface types as the file names them, readably ("plane", "B-spline surface", ...).
    pub face_types: Vec<String>,
    /// How many of them are triangles: a plane bounded by one loop of three straight edges.
    pub triangles: usize,
}

impl Step {
    /// Whether the file has no design faces to compare a painting with: a triangle mesh saved as a solid (at least
    /// 90% of its faces triangles; 00008046_007: 1624 triangles), or no faces at all (curves alone).
    pub fn is_mesh(&self) -> bool {
        self.triangles * 10 >= self.faces.len() * 9
    }
}

/// The gallery's view of a STEP file read by untessellator's reader (`untessellator::step::read`): every
/// ADVANCED_FACE in the file's order, its analytic surface, its type, and the triangles among them.
pub fn parse(text: &str) -> Result<Step, String> {
    use untessellator::step::{Curve, Loop, Surface as S};
    let m = untessellator::step::read(text)?;
    let mut seen = untessellator::hashing::HashSet::default();
    let mut order: Vec<usize> = (0..m.faces.len()).filter(|&f| m.advanced[f] && seen.insert(m.face_records[f])).collect();
    order.sort_by_key(|&f| m.face_records[f]);
    let faces: Vec<&untessellator::step::Face> = order.iter().map(|&f| &m.faces[f]).collect();
    // a face that is a plane bounded by one loop of three straight edges
    let is_triangle = |f: &untessellator::step::Face| {
        matches!(&f.surface, S::Plane { .. }) || matches!(&f.surface, S::Unread(n) if n == "PLANE")
    } && matches!(&f.bounds[..], [b] if matches!(&b.lp, Loop::Edges(es) if es.len() == 3 && es.iter().all(|&(e, _)| matches!(m.edges[e].curve, Curve::Line { .. }))));
    Ok(Step {
        faces: faces.iter().map(|f| f.surface.analytic()).collect(),
        face_types: faces.iter().map(|f| f.surface.type_name()).collect(),
        triangles: faces.iter().filter(|f| is_triangle(f)).count(),
    })
}

/// The surface scaled by `k` about the origin (unit conversion).
pub fn scaled(s: Surface, k: f64) -> Surface {
    match s {
        Surface::Plane { origin, normal } => Surface::Plane { origin: scale(origin, k), normal },
        Surface::Cylinder { axis, point, radius } => Surface::Cylinder { axis, point: scale(point, k), radius: radius * k },
        Surface::Cone { axis, apex, half_angle } => Surface::Cone { axis, apex: scale(apex, k), half_angle },
        Surface::Sphere { center, radius } => Surface::Sphere { center: scale(center, k), radius: radius * k },
        Surface::Torus { axis, center, major, minor } => Surface::Torus { axis, center: scale(center, k), major: major * k, minor: minor * k },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every gallery original (and annotated one, where ANNOTATED_PARTS names their folder) reads without error,
    /// with a solid body per MANIFOLD_SOLID_BREP and BREP_WITH_VOIDS record and a sheet per SHELL_BASED_SURFACE_MODEL;
    /// what is not read is counted and printed. Skipped where the gallery is not extracted (ci/gallery-extract.sh).
    #[test]
    fn every_original_reads() {
        let mut dirs: Vec<PathBuf> = Vec::new();
        for root in
            [PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/gallery"), PathBuf::from(std::env::var("ANNOTATED_PARTS").unwrap_or_default())]
        {
            if let Ok(rd) = std::fs::read_dir(&root) {
                dirs.extend(rd.flatten().map(|e| e.path()).filter(|p| p.join("original.step").is_file() || p.join("original.step.zst").is_file()));
            }
        }
        if dirs.is_empty() {
            println!("no gallery extracted: not checked");
            return;
        }
        dirs.sort();
        let (mut unread, mut malformed, mut sheets) = (std::collections::BTreeMap::<String, usize>::new(), 0, 0);
        for d in &dirs {
            let text = read_original(d).unwrap();
            let m = untessellator::step::read(&text).unwrap_or_else(|e| panic!("{}: {e}", d.display()));
            let count = |name: &str| text.matches(&format!("{name}(")).filter(|_| true).count();
            // records of each kind, written with or without a space before the parenthesis
            let records = |name: &str| count(name) + text.matches(&format!("{name} (")).count();
            let solids = records("MANIFOLD_SOLID_BREP") + records("BREP_WITH_VOIDS");
            let got = m.bodies.iter().filter(|b| !b.sheet).count();
            assert_eq!(got, solids, "{}: solid bodies", d.display());
            assert_eq!(m.bodies.len() - got, records("SHELL_BASED_SURFACE_MODEL"), "{}: sheets", d.display());
            sheets += m.bodies.len() - got;
            malformed += m.malformed;
            if m.malformed > 0 {
                println!("{}: {:?}", d.display(), m.faults);
            }
            for (k, v) in &m.unread {
                *unread.entry(k.clone()).or_default() += v;
            }
        }
        println!("{} originals read: {sheets} sheet bodies, {malformed} malformed records, not read: {unread:?}", dirs.len());
    }

    /// A STEP compressed as the annotated set's are (level 19, a long-distance window of 2^27) reads back as
    /// the same text; a cut one is an error.
    #[test]
    fn a_zstd_step_reads_back() {
        let text = "ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\n#1=CARTESIAN_POINT('',(0.,0.,0.));\nENDSEC;\nEND-ISO-10303-21;\n".repeat(50);
        let mut e = zstd::stream::write::Encoder::new(Vec::new(), 19).unwrap();
        e.long_distance_matching(true).unwrap();
        e.window_log(WINDOW_LOG_MAX).unwrap();
        std::io::Write::write_all(&mut e, text.as_bytes()).unwrap();
        let packed = e.finish().unwrap();
        assert_eq!(decompress(&packed[..]).unwrap(), text);
        assert!(decompress(&packed[..packed.len() / 2]).is_err());
    }
}
