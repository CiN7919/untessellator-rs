//! Deep CI: the regions' painting against the Untessellator Gallery's parts library (the `gallery` submodule), and the
//! collection's annotated parts (stls_collection/annotated/, the `stls_collection` submodule), each part
//! scored face by face against its original CAD. Run it with `ci/check.sh`, which extracts the gallery's parts first
//! and takes them by size group (tests/common/groups.rs); ignored by a plain `cargo test`.
//!
//! The truth comes from each part's original STEP: a triangle belongs to the face whose analytic surface holds all
//! three of its corners within ON_FACE (Onshape's mesher puts every vertex on its face's surface), or, for a mesh a
//! little less precise, the nearest neighbour's surface holding them within ON_FACE_GROWN. Faces lying on one surface (two
//! coplanar faces, a cylinder in two halves) are told apart by connectivity; where the mesh joins them they are
//! scored as one and counted under `merged`. Scores are those of tests/truth.rs: clean and typed area shares, and
//! faces found whole. `counts` is 1 when the groups are exactly the original's faces by number and type, the
//! gallery's own second criterion.
//!
//! A part whose original STEP is itself a triangle mesh, or has no faces (step::Step::is_mesh), has no design faces: it is not
//! annotated. It gets no true faces (`labelled` 0, `faces` 0; clean, typed, whole and counts 0), is left out of the
//! face scores in the summary, and is reviewed on its deviation alone; the rest is compared as for any part.
//!
//! A set's run fails on a part that fails, a validator's bug and work over its limits, and writes what it scored to
//! target/<set>-report.tsv. Whether that is worse than the commit it comes from is ci/regress.sh's to say (regress.rs),
//! which ci/check.sh runs on it.

mod borders;
#[path = "../common/groups.rs"]
mod groups;
#[path = "../common/hints.rs"]
mod hints;
mod planes;
mod regions;
#[path = "../common/regress.rs"]
mod regress;
mod seams;
#[path = "../common/shared.rs"]
mod shared;
mod solids;
mod status;
mod step;
mod volumes;
#[path = "../common/work.rs"]
mod work;

use std::collections::BTreeMap;
// fixed hashing, as the core: a part's work (work.rs) repeats from run to run
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use untessellator::geom::*;
use untessellator::hashing::HashMap;
use untessellator::mesh::Mesh;
use untessellator::painting::Painted;
use untessellator::stl;
use untessellator::surface::{Kind, Surface};

/// Corner distance (x the diagonal) within which a triangle lies on a face's surface.
const ON_FACE: f64 = 1e-5;
/// A triangle on no face's surface within ON_FACE (a mesh a little less precise than its STEP) goes on the nearest of
/// its neighbours' surfaces holding all three corners within this (x the diagonal): it would otherwise cut that face
/// into pieces scored as faces of their own. (The mesher meshes each face on its own: no triangle spans two.)
const ON_FACE_GROWN: f64 = 1e-4;
/// A triangle facing further than this off a surface (degrees) lies across it (lies_across).
const ACROSS: f64 = 15.0;
/// Of a STEP whose faces are all analytic, the share of its mesh's sampled triangles that must lie on its surfaces
/// (all three corners within ON_FACE), else the mesh is of another part. A matched mesh: 95% or more.
const MATCHED: f64 = 0.9;
/// Slack for float noise in shares.
const SHARE_SLACK: f64 = 1e-3;

/// Deviation may grow this many times (and up to a floor near STL precision) before it is worse, as in
/// tests/regression.rs; a doubtful or likely-wrong share where there was none is worse at once.
const DEV_FACTOR: f64 = 2.0;
const DEV_FLOOR: f64 = 1e-7;

const COLUMNS: [&str; 26] = [
    "triangles",
    "step_faces",
    "faces",
    "merged",
    "labelled",
    "groups",
    "counts",
    "clean",
    "typed",
    "whole",
    "turns",
    "turns_truth",
    "perimeter",
    "perimeter_truth",
    "worst_rel",
    "rms_rel",
    "on",
    "maybe",
    "off",
    "none",
    "tol_rel",
    "memory",
    "border_off",
    "border_open",
    "corners_open",
    "split_pairs",
];

type Row = BTreeMap<&'static str, f64>;

struct Truth {
    /// The true face of each triangle; usize::MAX when no face's surface holds it.
    label: Vec<usize>,
    kind: Vec<Kind>,
    /// Each face's surface (label's index).
    surface: Vec<Surface>,
    /// Faces in the STEP, and their types (None: not analytic).
    step_faces: usize,
    step_types: BTreeMap<Option<Kind>, usize>,
    /// STEP faces joined to another on the same surface in the mesh, so scored as one.
    merged: usize,
    /// Every distinct surface of the STEP's faces, those no triangle lies on included.
    all: Vec<Surface>,
    /// The mesh's units to a millimetre of the STEP's (what puts it on the STEP's surfaces), where found.
    unit: Option<f64>,
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn cache() -> PathBuf {
    std::env::var_os("GALLERY_CACHE").map(PathBuf::from).unwrap_or_else(|| root().join("target/gallery"))
}

/// A set of parts scored against their original STEP, each in a folder of its own (`<dir>/<id>/`, step::mesh_path
/// and step::read_original), with a report and a work record of its own.
struct Set {
    /// Named in messages and as the total's time.
    name: &'static str,
    /// The folder of the parts' folders, from the repository's root (the gallery's: cache()).
    dir: &'static str,
    /// The name of its work record (tests/common/work.rs) and of its report.
    work: &'static str,
}

impl Set {
    fn dir(&self) -> PathBuf {
        if self.dir.is_empty() { cache() } else { root().join(self.dir) }
    }
    /// What a run scored: target/<set>-report.tsv.
    fn report(&self) -> PathBuf {
        root().join(format!("target/{}-report.tsv", self.work))
    }
}

/// The gallery's parts, extracted from the `gallery` submodule by ci/gallery-extract.sh.
const GALLERY: Set = Set { name: "gallery", dir: "", work: "gallery" };

/// The collection's annotated parts (stls_collection/annotated/, in the `stls_collection` submodule).
const ANNOTATED: Set = Set { name: "annotated set", dir: "stls_collection/annotated", work: "annotated" };

/// Triangles painted at once, at most (GALLERY_TRIANGLES; a larger part paints alone): a large part holds hundreds
/// of bytes a triangle, so a few at once fill the memory.
const TRIANGLES_AT_ONCE: u64 = 4_000_000;

/// Two STEP surfaces are the same surface (to `tol`).
fn same_surface(a: &Surface, b: &Surface, tol: f64) -> bool {
    let par = |u: V3, v: V3| dot(u, v).abs() > 1.0 - 1e-9;
    match (*a, *b) {
        (Surface::Plane { origin, normal }, Surface::Plane { origin: o2, normal: n2 }) => {
            par(normal, n2) && dot(sub(o2, origin), normal).abs() <= tol
        }
        (Surface::Cylinder { axis, point, radius }, Surface::Cylinder { axis: a2, point: p2, radius: r2 }) => {
            let d = sub(p2, point);
            par(axis, a2) && (radius - r2).abs() <= tol && norm(sub(d, scale(axis, dot(d, axis)))) <= tol
        }
        (Surface::Cone { axis, apex, half_angle }, Surface::Cone { axis: a2, apex: p2, half_angle: h2 }) => {
            dot(axis, a2) > 1.0 - 1e-9 && norm(sub(apex, p2)) <= tol && (half_angle - h2).abs() < 1e-7
        }
        (Surface::Sphere { center, radius }, Surface::Sphere { center: c2, radius: r2 }) => {
            norm(sub(center, c2)) <= tol && (radius - r2).abs() <= tol
        }
        (Surface::Torus { axis, center, major, minor }, Surface::Torus { axis: a2, center: c2, major: m2, minor: n2 }) => {
            par(axis, a2) && norm(sub(center, c2)) <= tol && (major - m2).abs() <= tol && (minor - n2).abs() <= tol
        }
        _ => false,
    }
}

/// Whether triangle `t` lies across `s`: it faces more than ACROSS off every normal `s` has between the triangle's corners
/// (a chord of a curve, however coarse, faces as the curve does somewhere along it). Not asked of a sliver so thin that
/// its corners' rounding turns it as far.
fn lies_across(mesh: &Mesh, t: usize, s: &Surface) -> bool {
    const STEPS: usize = 8;
    let p = [0, 1, 2].map(|c| mesh.corner(t, c));
    let at = p.map(|c| s.normal(c));
    // as most do at a corner
    if at.iter().any(|&n| dot(mesh.normals[t], n).abs() >= ACROSS.to_radians().cos()) {
        return false;
    }
    let longest = (0..3).map(|c| norm(sub(p[(c + 1) % 3], p[c]))).fold(0.0, f64::max);
    let turned = (mesh.rounding * longest).atan2(2.0 * mesh.areas[t]).to_degrees();
    let faces = |i: usize, j: usize| {
        let (a, b) = (i as f64 / STEPS as f64, j as f64 / STEPS as f64);
        let n = [0, 1, 2].map(|k| (1.0 - a - b) * at[0][k] + a * at[1][k] + b * at[2][k]);
        dot(mesh.normals[t], n).abs() / norm(n).max(f64::MIN_POSITIVE)
    };
    let most = (0..=STEPS).flat_map(|i| (0..=STEPS - i).map(move |j| (i, j))).map(|(i, j)| faces(i, j)).fold(0.0, f64::max);
    most.min(1.0).acos().to_degrees() > ACROSS + turned
}

/// Label every triangle with its face in the original STEP; none when the STEP is a triangle mesh (not annotated).
fn label(mesh: &Mesh, step: &step::Step) -> Result<Truth, String> {
    // the STEP's length unit against the STL's (the files say metres, the meshes are in millimetres): the factor
    // that puts the most of a sample of triangles on some face's surface
    let tol = ON_FACE * mesh.diagonal;
    let step_by = (mesh.count / 300).max(1);
    let sampled = mesh.count.div_ceil(step_by);
    let hits = |k: f64| {
        let surfaces: Vec<Surface> = step.faces.iter().flatten().map(|s| step::scaled(*s, k)).collect();
        (0..mesh.count).step_by(step_by).filter(|&t| surfaces.iter().any(|s| (0..3).all(|c| s.distance(mesh.corner(t, c)).abs() <= tol))).count()
    };
    let (on, k) = [1000.0, 1.0, 25.4, 10.0, 100.0, 0.1, 0.01, 0.001, 1.0 / 25.4, 1000.0 / 25.4]
        .into_iter()
        .map(|k| (hits(k), k))
        .fold((0, f64::NAN), |best, c| if c.0 > best.0 { c } else { best });
    if step.is_mesh() {
        let label = vec![usize::MAX; mesh.count];
        return Ok(Truth {
            label,
            kind: Vec::new(),
            surface: Vec::new(),
            step_faces: step.faces.len(),
            step_types: BTreeMap::new(),
            merged: 0,
            all: Vec::new(),
            unit: (!k.is_nan()).then_some(k),
        });
    }
    if k.is_nan() {
        return Err("no unit puts the mesh on the STEP's surfaces: the mesh is not of this STEP".into());
    }
    // a STEP of analytic faces alone holds every triangle of its own mesh: one holding few holds a mesh of another
    // part (a dataset's mismatched pair), with nothing to score against
    if step.faces.iter().all(Option::is_some) && (on as f64) < MATCHED * sampled as f64 {
        return Err(format!(
            "{:.1}% of the sampled triangles on the STEP's surfaces (a matched mesh: {:.0}% or more): the mesh is not of this STEP",
            100.0 * on as f64 / sampled as f64,
            100.0 * MATCHED
        ));
    }
    let faces: Vec<Option<Surface>> = step.faces.iter().map(|f| f.map(|s| step::scaled(s, k))).collect();
    let mut step_types = BTreeMap::new();
    for f in &faces {
        *step_types.entry(f.map(|s| s.kind())).or_insert(0) += 1;
    }
    // distinct surfaces, each with the faces lying on it
    let mut surfaces: Vec<(Surface, usize)> = Vec::new();
    for s in faces.iter().flatten() {
        match surfaces.iter_mut().find(|(u, _)| same_surface(u, s, tol)) {
            Some((_, n)) => *n += 1,
            None => surfaces.push((*s, 1)),
        }
    }
    // each triangle on the surface nearest all three corners, of those it does not lie across
    let mut on = vec![usize::MAX; mesh.count];
    for (t, slot) in on.iter_mut().enumerate() {
        let mut best = tol;
        for (i, (s, _)) in surfaces.iter().enumerate() {
            let mut d = 0.0f64;
            for c in 0..3 {
                d = d.max(s.distance(mesh.corner(t, c)).abs());
                if d > best {
                    break;
                }
            }
            if d <= best {
                best = d;
                *slot = i;
            }
        }
        // the corners of a flat's triangle along the end of a curve lie on the curve as well, and rounding alone says which is
        // nearer: one lying across its nearest goes on the nearest of those holding its corners that it faces along
        if surfaces.get(*slot).is_some_and(|(s, _)| lies_across(mesh, t, s)) {
            let holds = |s: &Surface| (0..3).map(|c| s.distance(mesh.corner(t, c)).abs()).fold(0.0, f64::max);
            let others = surfaces.iter().enumerate().map(|(i, (s, _))| (i, s, holds(s)));
            let along = others.filter(|&(_, s, d)| d <= tol && !lies_across(mesh, t, s));
            if let Some((i, ..)) = along.min_by(|a, b| a.2.total_cmp(&b.2)) {
                *slot = i;
            }
        }
    }
    // a triangle on none goes on the nearest of its neighbours' surfaces holding it within ON_FACE_GROWN, until none
    // does
    let grown = ON_FACE_GROWN * mesh.diagonal;
    loop {
        let mut any = false;
        for t in 0..mesh.count {
            if on[t] != usize::MAX {
                continue;
            }
            let mut best = (grown, usize::MAX);
            for i in mesh.adjacency[t].iter().map(|e| on[e.neighbor]).filter(|&i| i != usize::MAX) {
                let d = (0..3).map(|c| surfaces[i].0.distance(mesh.corner(t, c)).abs()).fold(0.0f64, f64::max);
                if d <= best.0 {
                    best = (d, i);
                }
            }
            if best.1 != usize::MAX {
                on[t] = best.1;
                any = true;
            }
        }
        if !any {
            break;
        }
    }
    // a surface's faces are its triangles' connected pieces
    let mut label = vec![usize::MAX; mesh.count];
    let mut kind = Vec::new();
    let mut surface = Vec::new();
    let mut merged = 0;
    let mut pieces = vec![0usize; surfaces.len()];
    for s in 0..mesh.count {
        if on[s] == usize::MAX || label[s] != usize::MAX {
            continue;
        }
        let id = kind.len();
        kind.push(surfaces[on[s]].0.kind());
        surface.push(surfaces[on[s]].0);
        pieces[on[s]] += 1;
        label[s] = id;
        let mut stack = vec![s];
        while let Some(t) = stack.pop() {
            for e in &mesh.adjacency[t] {
                let u = e.neighbor;
                if on[u] == on[s] && label[u] == usize::MAX {
                    label[u] = id;
                    stack.push(u);
                }
            }
        }
    }
    for (i, (_, n)) in surfaces.iter().enumerate() {
        merged += n.saturating_sub(pieces[i].max(1));
    }
    let all = surfaces.iter().map(|(s, _)| *s).collect();
    Ok(Truth { label, kind, surface, step_faces: faces.len(), step_types, merged, all, unit: Some(k) })
}

/// tests/truth.rs's score over the labelled triangles, plus the gallery's count criterion.
fn score(mesh: &Mesh, painted: &Painted, truth: &Truth) -> Row {
    let labelled: f64 = (0..mesh.count).filter(|&t| truth.label[t] != usize::MAX).map(|t| mesh.areas[t]).sum();
    let total: f64 = mesh.areas.iter().sum();
    let mut face_area = vec![0.0; truth.kind.len()];
    for t in 0..mesh.count {
        if truth.label[t] != usize::MAX {
            face_area[truth.label[t]] += mesh.areas[t];
        }
    }
    let (mut clean, mut typed) = (0.0, 0.0);
    let mut best_cover = vec![0.0f64; truth.kind.len()];
    for g in &painted.groups {
        let mut by_face: HashMap<usize, f64> = HashMap::default();
        let mut area = 0.0;
        for &t in &g.tris {
            if truth.label[t] != usize::MAX {
                *by_face.entry(truth.label[t]).or_default() += mesh.areas[t];
                area += mesh.areas[t];
            }
        }
        let Some((&face, &own)) = by_face.iter().max_by(|a, b| a.1.partial_cmp(b.1).unwrap().then(b.0.cmp(a.0))) else {
            continue;
        };
        if g.kind() == Some(truth.kind[face]) {
            typed += area;
            if own / area >= 0.9 {
                clean += area;
            }
        }
        best_cover[face] = best_cover[face].max(own / face_area[face]);
    }
    let mut ours = BTreeMap::new();
    for g in &painted.groups {
        *ours.entry(g.kind()).or_insert(0usize) += 1;
    }
    // not annotated (the STEP is a mesh, or has no faces): nothing to score against
    let annotated = labelled > 0.0;
    let counts = annotated && painted.unpainted == 0 && ours == truth.step_types;
    let share = |a: f64| if annotated { a / labelled } else { 0.0 };
    let mut row = Row::new();
    row.insert("triangles", mesh.count as f64);
    row.insert("step_faces", truth.step_faces as f64);
    row.insert("faces", truth.kind.len() as f64);
    row.insert("merged", truth.merged as f64);
    // + 0.0: an empty sum is -0.0
    row.insert("labelled", labelled / total + 0.0);
    row.insert("groups", painted.groups.len() as f64);
    row.insert("counts", if counts { 1.0 } else { 0.0 });
    row.insert("clean", share(clean));
    row.insert("typed", share(typed));
    row.insert("whole", best_cover.iter().filter(|c| **c >= 0.9).count() as f64);
    // how smooth the outlines are (in turns, lower is better), and the true faces' (facets on no face border nothing)
    let o = untessellator::measurements::outline(mesh, &painted.owner, &untessellator::watch::Watch::none());
    row.insert("turns", o.turns);
    row.insert("perimeter", o.length);
    let owner: Vec<i64> = truth.label.iter().map(|&f| if f == usize::MAX { -1 } else { f as i64 }).collect();
    let t = untessellator::measurements::outline(mesh, &owner, &untessellator::watch::Watch::none());
    row.insert("turns_truth", t.turns);
    row.insert("perimeter_truth", t.length);
    row
}

fn run_part(dir: &Path, hints: &BTreeMap<String, hints::Hint>, recorded: Option<f64>) -> Result<Row, String> {
    let mut mesh = Mesh::new(stl::load(&step::mesh_path(dir).ok_or("no input.stl or input.ctm")?)?)?;
    let name = dir.file_name().unwrap().to_string_lossy();
    hints::apply(hints, &name, &mut mesh);
    let text = step::read_original(dir)?;
    let truth = label(&mesh, &step::parse(&text)?)?;
    let (painted, memory, face_tol) = if hints::ng() {
        let tol = hints.get(name.as_ref()).and_then(|h| h.tol);
        let (m, painted, memory, face_tol) = hints::paint_ng(mesh, tol)?;
        mesh = m;
        (painted, memory, face_tol)
    } else {
        hints::paint(&mut mesh, recorded)?
    };
    // the validator's bugs fail the part (validate.rs)
    let dev = untessellator::measurements::measure(&mesh, &painted, &untessellator::watch::Watch::none());
    let bugs: Vec<String> = untessellator::validate::validate(&mesh, &painted, &dev, &untessellator::watch::Watch::none())
        .into_iter()
        .filter(|i| i.severity == untessellator::validate::Severity::Bug)
        .map(|i| format!("bug ({}): {}", i.check, i.message))
        .collect();
    if !bugs.is_empty() {
        return Err(bugs.join("; "));
    }
    let mut row = score(&mesh, &painted, &truth);
    // deviation (measurements.rs): the farthest corner and RMS x the diagonal, and the area shares by verdict
    row.insert("worst_rel", dev.worst_rel);
    row.insert("rms_rel", dev.rms_rel);
    for (i, k) in ["on", "maybe", "off", "none"].into_iter().enumerate() {
        row.insert(k, dev.share[i]);
    }
    row.insert("tol_rel", mesh.on_rel);
    // the borders' faults (brep::conflicts), lower is better
    row.extend(shared::border_faults(&mesh, &painted, face_tol));
    // the most memory held at once, in bytes a triangle (watch.rs, the ledger)
    row.insert("memory", (memory as f64 / mesh.count.max(1) as f64).round());
    Ok(row)
}

fn table(rows: &BTreeMap<String, Result<Row, String>>, header: &str) -> String {
    let mut s = String::from(header);
    let _ = writeln!(s, "part\t{}", COLUMNS.join("\t"));
    for (name, row) in rows {
        match row {
            Ok(row) => {
                let cells: Vec<String> = COLUMNS.iter().map(|k| format!("{}", row[k])).collect();
                let _ = writeln!(s, "{name}\t{}", cells.join("\t"));
            }
            Err(e) => {
                let _ = writeln!(s, "# {name}\terror: {e}");
            }
        }
    }
    s
}

/// Each way `cur` is worse than `base`; counts that changed without being worse are notes.
fn compare(name: &str, base: &Row, cur: &Row, worse: &mut Vec<String>, notes: &mut Vec<String>) {
    let line = |k: &str| format!("{name}: {k} {} -> {}", base[k], cur[k]);
    for k in ["triangles", "step_faces", "faces", "merged"] {
        if base[k] != cur[k] {
            worse.push(line(k) + " (the truth changed)");
        }
    }
    if (base["labelled"] - cur["labelled"]).abs() > 1e-9 {
        worse.push(line("labelled") + " (the truth changed)");
    }
    if cur["whole"] < base["whole"] {
        worse.push(line("whole") + " (fewer faces found whole)");
    } else if cur["whole"] > base["whole"] {
        notes.push(line("whole") + " (better)");
    }
    if cur["counts"] < base["counts"] {
        worse.push(line("counts") + " (no longer the original's faces)");
    } else if cur["counts"] > base["counts"] {
        notes.push(line("counts") + " (now the original's faces)");
    }
    for k in ["clean", "typed"] {
        if cur[k] < base[k] - SHARE_SLACK {
            worse.push(line(k) + " (lower)");
        } else if cur[k] > base[k] + SHARE_SLACK {
            notes.push(line(k) + " (better)");
        }
    }
    // smoother outlines are better: more turning is worse (a little slack for float noise)
    if cur["turns"] > base["turns"] * (1.0 + 1e-9) + 1e-9 {
        worse.push(line("turns") + " (outlines less smooth)");
    } else if cur["turns"] < base["turns"] - 1e-9 {
        notes.push(line("turns") + " (smoother)");
    }
    if cur["perimeter"] > base["perimeter"] * (1.0 + 1e-9) + 1e-9 {
        worse.push(line("perimeter") + " (outlines longer)");
    } else if cur["perimeter"] < base["perimeter"] * (1.0 - 1e-9) - 1e-9 {
        notes.push(line("perimeter") + " (shorter)");
    }
    // deviation: further from the surfaces is worse; so is less area on them, or doubtful area where there was none
    for k in ["worst_rel", "rms_rel"] {
        if cur[k] > (base[k] * DEV_FACTOR).max(DEV_FLOOR) {
            worse.push(line(k) + " (further from the surfaces)");
        }
    }
    if cur["on"] < base["on"] - SHARE_SLACK {
        worse.push(line("on") + " (less area on its surfaces)");
    }
    let (more, fewer) = shared::border_changes(base, cur);
    for k in more {
        worse.push(line(k) + " (more border faults)");
    }
    for k in fewer {
        notes.push(line(k) + " (fewer border faults)");
    }
    for k in ["maybe", "off", "none"] {
        if cur[k] > base[k] + SHARE_SLACK || (base[k] == 0.0 && cur[k] > 0.0) {
            worse.push(line(k) + " (more area doubtful, likely wrong or with no surface)");
        }
    }
    if base["groups"] != cur["groups"] {
        notes.push(line("groups"));
    }
    if shared::more_memory(base["memory"], cur["memory"]) {
        worse.push(line("memory") + " (more memory a triangle)");
    } else if cur["memory"] < base["memory"] / shared::MEMORY_FACTOR - shared::MEMORY_SLACK {
        notes.push(line("memory") + " (less memory)");
    }
}

/// The parts a person has reviewed and accepted (ci/reviewed.tsv): the first word of each line, but comments.
fn reviewed() -> Vec<String> {
    let text = std::fs::read_to_string(hints::ci_file("reviewed.tsv")).unwrap_or_default();
    text.lines()
        .map(|l| l.split('#').next().unwrap().trim())
        .filter(|l| !l.is_empty() && !l.starts_with("part\t"))
        .filter_map(|l| l.split_whitespace().next().map(String::from))
        .collect()
}

/// The parts to review, worst first: not painted face for face, or with area doubtful, likely wrong or with no
/// surface. A part painted face for face and on its surfaces is never listed, however coarse its mesh, nor one
/// reviewed and accepted (ci/reviewed.tsv).
fn review(results: &BTreeMap<String, Result<Row, String>>) -> Vec<String> {
    let reviewed = reviewed();
    let mut out: Vec<(f64, String)> = results
        .iter()
        .filter(|(name, _)| !reviewed.contains(name))
        .filter_map(|(name, r)| {
            let r = r.as_ref().ok()?;
            let off = r["maybe"] + r["off"] + r["none"];
            let annotated = r["labelled"] > 0.0;
            if (r["counts"] == 1.0 || !annotated) && off == 0.0 {
                return None;
            }
            if !annotated {
                let line = format!(
                    "{name:<16} not annotated (its STEP has no design faces)  groups {:>3}  doubtful {:.3}%  wrong {:.3}%  no surface {:.3}%",
                    r["groups"],
                    100.0 * r["maybe"],
                    100.0 * r["off"],
                    100.0 * r["none"]
                );
                return Some((1.0 - off, line));
            }
            let line = format!(
                "{name:<16} clean {:5.1}%  whole {:>3}/{:<3} groups {:>3}  doubtful {:.3}%  wrong {:.3}%  no surface {:.3}%",
                100.0 * r["clean"],
                r["whole"],
                r["faces"],
                r["groups"],
                100.0 * r["maybe"],
                100.0 * r["off"],
                100.0 * r["none"]
            );
            // most area wrong first, then most faces not whole
            Some((r["clean"] - off + r["whole"] / r["faces"] * 1e-3, line))
        })
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    out.into_iter().map(|x| x.1).collect()
}

/// A part's budget (work::Budget) counts its own thread's work, instructions or CPU seconds: waiting spends none of
/// it, working spends it, and once spent it stays spent.
#[test]
fn a_budget_counts_the_threads_own_work() {
    for limit in [work::Limit::Seconds(0.05), work::Limit::Instructions(50_000_000)] {
        if matches!(limit, work::Limit::Instructions(_)) && !work::counted() {
            println!("note: no instruction counter here: the instruction budget is not tried");
            continue;
        }
        let budget = work::Budget::start(limit);
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!((0..1000).all(|_| !budget.spent()), "waiting spent {:.3e} ({limit:?})", budget.used());
        let mut x = 0u64;
        let started = std::time::Instant::now();
        while !budget.spent() {
            assert!(started.elapsed().as_secs() < 30, "never spent: {:.3e} ({limit:?})", budget.used());
            x = std::hint::black_box(x.wrapping_mul(6364136223846793005).wrapping_add(1));
        }
        let least = match limit {
            work::Limit::Seconds(s) => s,
            work::Limit::Instructions(i) => i as f64,
        };
        assert!(budget.used() >= least, "{:.3e} ({limit:?})", budget.used());
        assert!(budget.spent());
    }
}

/// The counter counts this thread's work alone and repeats: the same loop counts the same within a thousandth, and
/// a thread's own work is not seen by another's counter.
#[test]
fn the_counter_counts_the_threads_own_work() {
    if !work::counted() {
        println!("note: no instruction counter here: nothing to try");
        return;
    }
    let spin = |n: u64| {
        let mut x = 0u64;
        for _ in 0..n {
            x = std::hint::black_box(x.wrapping_mul(6364136223846793005).wrapping_add(1));
        }
        x
    };
    let counts: Vec<u64> = (0..3).map(|_| work::on_one_thread(|| spin(10_000_000)).1.instructions.unwrap_or(0)).collect();
    let (lo, hi) = (counts.iter().min().copied().unwrap_or(0), counts.iter().max().copied().unwrap_or(0));
    assert!(lo > 10_000_000 && (hi - lo) as f64 <= 1e-3 * lo as f64, "{counts:?}");
    let (_, here) = work::on_one_thread(|| std::thread::scope(|s| s.spawn(|| spin(50_000_000)).join().ok()));
    assert!(here.instructions.unwrap_or(0) < 5_000_000, "another thread's work counted: {here:?}");
}

#[test]
#[ignore = "slow: run ci/check.sh"]
fn gallery_painted() {
    run_set(&GALLERY);
}

#[test]
#[ignore = "slow: run ci/check.sh"]
fn annotated_painted() {
    run_set(&ANNOTATED);
}

/// Paints and scores the parts of `set` this run takes (GALLERY_ONLY, the size groups and the analytic filter:
/// tests/common/groups.rs) and writes the set's report. A GALLERY_ONLY run (an empty one: every part) records no work.
fn run_set(set: &Set) {
    let dir = set.dir();
    let only = std::env::var("GALLERY_ONLY").ok();
    let hints = hints::read(&root().join("ci/hints.tsv"));
    // every part of the set (but those a hint skips), with its triangles
    let all: Vec<(u64, String)> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e} (run ci/check.sh)", dir.display()))
        .filter_map(|d| d.ok())
        .filter_map(|d| step::mesh_path(&d.path()).map(|m| (d, m)))
        .map(|(d, m)| (groups::triangles(&m).unwrap_or(0), d.file_name().to_string_lossy().into_owned()))
        .filter(|(_, n)| !hints::skipped(&hints, n))
        .collect();
    assert!(!all.is_empty(), "no parts in {}", dir.display());
    let mut parts: Vec<(u64, String)> = all
        .iter()
        .filter(|(_, n)| only.as_ref().is_none_or(|o| o.split(',').any(|o| n.contains(o))))
        .filter(|(t, _)| groups::takes(*t))
        .filter(|(_, n)| !groups::analytic_only() || analytic(&dir.join(n)))
        .cloned()
        .collect();
    if parts.is_empty() {
        println!("no {} part in this run's groups{}", set.name, groups::label());
        std::fs::write(set.report(), "# no parts in this run's groups\n").unwrap();
        work::write_counts(set.work, &BTreeMap::new(), |_| true);
        return;
    }
    let size: BTreeMap<String, u64> = parts.iter().map(|(t, n)| (n.clone(), *t)).collect();
    let reference = work::Reference::load(set.work);
    assert!(!hints::ng() || only.is_some(), "the work's record is the classic pipeline's: GALLERY_FLOW=ng is ci/regress.sh's");
    // every part plays the tolerance game (painting::calibrate)
    // fewest instructions first, so a problem shows up early
    reference.fewest_first(&mut parts);
    let workers = std::env::var("GALLERY_JOBS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()))
        .clamp(1, parts.len());
    let at_once: u64 = std::env::var("GALLERY_TRIANGLES").ok().and_then(|v| v.parse().ok()).unwrap_or(TRIANGLES_AT_ONCE);
    // triangles being painted: a part waits while it would take them past at_once (unless none are)
    let painting = (Mutex::new(0u64), std::sync::Condvar::new());
    let started = std::time::Instant::now();
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let results = Mutex::new(BTreeMap::new());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some((_, name)) = parts.get(i) else { break };
                    let t = size[name];
                    {
                        let mut n = painting.0.lock().unwrap();
                        while *n > 0 && *n + t > at_once {
                            n = painting.1.wait(n).unwrap();
                        }
                        *n += t;
                    }
                    let watchdog = work::Watchdog::start(name, work::budgeted(t));
                    let (r, spent) = work::on_one_thread(|| run_part(&dir.join(name), &hints, None));
                    drop(watchdog);
                    *painting.0.lock().unwrap() -= t;
                    painting.1.notify_all();
                    let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                    match &r {
                        Ok(row) => eprintln!(
                            "[{n:>3}/{}] {name:<16} {:>6} tris {:>4} faces {:>4} groups  whole {:>4}  clean {:5.1}%  {}{}",
                            parts.len(),
                            row["triangles"],
                            row["faces"],
                            row["groups"],
                            row["whole"],
                            100.0 * row["clean"],
                            if row["counts"] == 1.0 { "counts ok  " } else { "" },
                            spent.show()
                        ),
                        Err(e) => eprintln!("[{n:>3}/{}] {name:<16} error: {e}", parts.len()),
                    }
                    results.lock().unwrap().insert(name.clone(), (r, spent));
                }
            });
        }
    });
    let timed = results.into_inner().unwrap();
    let times: BTreeMap<String, work::Spent> = timed.iter().map(|(n, (_, t))| (n.clone(), *t)).collect();
    let results: BTreeMap<String, Result<Row, String>> = timed.into_iter().map(|(n, (r, _))| (n, r)).collect();

    // totals
    let all_ok: Vec<&Row> = results.values().filter_map(|r| r.as_ref().ok()).collect();
    // the face scores over the annotated parts only (not a STEP that is a mesh or has no faces)
    let ok: Vec<&Row> = all_ok.iter().copied().filter(|r| r["labelled"] > 0.0).collect();
    let sum = |k: &str| ok.iter().map(|r| r[k]).sum::<f64>();
    // the run's coverage, from its totals to the end, printed and kept (coverage_file); what
    // depends on the machine (times, counts) is printed only, so a run that changes no result leaves the file
    println!("\n{}: {} parts in {:.0} s of the wall clock", set.name, results.len(), started.elapsed().as_secs_f64());
    let mut coverage = String::new();
    let mut say = |text: String| {
        println!("{text}");
        coverage.push_str(&text);
        coverage.push('\n');
    };
    say(format!(
        "\n{}{}: {} parts ({} not annotated: their STEP is a mesh or has no faces): {} faces found whole of {} \
         ({:.1}%), {} parts painted face for face, mean clean {:.1}%, typed {:.1}%, {} errors",
        set.name,
        groups::label(),
        results.len(),
        all_ok.len() - ok.len(),
        sum("whole"),
        sum("faces"),
        100.0 * sum("whole") / sum("faces"),
        sum("counts"),
        100.0 * sum("clean") / ok.len() as f64,
        100.0 * sum("typed") / ok.len() as f64,
        results.len() - all_ok.len()
    ));
    let header = format!(
        "# {}, scored by tests/gallery ({} pipeline): shares of the labelled area; whole and faces are faces, counts 1\n\
         # when groups match the STEP's faces by number and type\n",
        set.name,
        if hints::ng() { "NG" } else { "classic" }
    );
    let report = set.report();
    std::fs::write(&report, table(&results, &header)).unwrap();
    work::write_counts(set.work, &times, |n| results.get(n).is_some_and(|r| r.is_ok()));
    // the parts to look at: not the original's faces, or with area doubtful, likely wrong or with no surface
    let review = review(&results);
    if !review.is_empty() {
        say(format!("\nto review ({}):\n  {}", review.len(), review.join("\n  ")));
    }
    println!("this run: {}", report.display());

    let exists = |n: &str| all.iter().any(|(_, a)| a == n);
    // a part a limit stopped (its work budget, its memory quota) is told, and any other error fails: whether the limit is
    // new to it, ci/regress.sh sees
    let errors: Vec<String> =
        results.iter().filter_map(|(n, r)| r.as_ref().err().filter(|e| !shared::over_a_limit(e)).map(|e| format!("{n}: {e}"))).collect();
    let stopped: Vec<String> =
        results.iter().filter_map(|(n, r)| r.as_ref().err().filter(|e| shared::over_a_limit(e)).map(|e| format!("{n}: {e}"))).collect();
    // the work: printed, never in the coverage file; the set's total only for a run of all its parts in these groups
    let (slow, work_notes) = work::compare(set.name, &reference, &times, only.is_none());
    for n in &work_notes {
        println!("  work: {n}");
    }
    let mut problems = errors;
    if !work::accepting() {
        problems.extend(slow.iter().map(|w| format!("work: {w}")));
    }
    if !stopped.is_empty() {
        say(format!("\n{} part(s) over a limit:\n  {}", stopped.len(), stopped.join("\n  ")));
    }
    write_coverage(set, only.is_none(), &coverage);
    if problems.is_empty()
        && only.is_none()
        && let Some(p) = work::record(set.work, &times, exists, work::accepting())
    {
        println!("  work: recorded in {}", p.display());
    }
    assert!(problems.is_empty(), "\n{} problem(s) in the {}:\n  {}\n", problems.len(), set.name, problems.join("\n  "));
}

/// The file a set's coverage for this run's groups is kept in: target/coverage/<set>-<groups>.txt.
fn coverage_file(set: &Set) -> PathBuf {
    root().join(format!("target/coverage/{}-{}.txt", set.work, groups::file_label()))
}

/// Writes `coverage` (a run's totals to its end) to the set's coverage file, for a run of whole groups (`whole`: no
/// GALLERY_ONLY, which takes some parts only and would leave a partial account).
fn write_coverage(set: &Set, whole: bool, coverage: &str) {
    if !whole {
        return;
    }
    let path = coverage_file(set);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match std::fs::write(&path, coverage.trim_start()) {
        Ok(()) => println!("wrote {}", path.display()),
        Err(e) => println!("note: {}: {e}", path.display()),
    }
}

/// Whether the part in `dir` has a STEP whose faces are all analytic (groups::all_analytic); one that cannot be read
/// is kept (its run reports it).
fn analytic(dir: &Path) -> bool {
    step::read_original(dir).and_then(|t| step::parse(&t)).map_or(true, |s| groups::all_analytic(&s.face_types))
}

/// This program's sets, as ci/regress.sh compares them.
#[test]
#[ignore = "run by ci/regress.sh"]
fn the_results_are_no_worse() {
    let worst = |b: &Row, a: &Row| (b["whole"] - a["whole"]).max(0.0);
    let scored = regress::Table { sets: &["gallery", "annotated"], columns: &COLUMNS, compare: &compare, lost: &worst };
    let lost = |b: &Row, a: &Row| (b["recalled"] - a["recalled"]).max(0.0);
    let regions = regress::Table { sets: &["regions"], columns: &regions::COLUMNS, compare: &regions::compare_regions, lost: &lost };
    regress::run(&[scored, regions]);
}
