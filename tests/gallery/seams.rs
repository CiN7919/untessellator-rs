//! The seam tracker's truth, for ci/seam-check.sh (on request, never the gate): each part's facets as the web page
//! hands them to web/seam.js's `readMesh` (nine float32 a facet, in the file's order: an STL's as three.js reads it,
//! an OpenCTM's as the module does) and each facet's true face: from its original STEP (`label`, main.rs) or, for
//! testdata, its truth file's `segOf`.
//!
//! `SEAM_SET`: `gallery` (target/gallery/, ci/gallery-extract.sh), `annotated` (stls_collection/annotated/, read in
//! place) or `testdata` (testdata/*.truth.json). Writes, under
//! target/seam-truth/<set>/: `<id>.pos` (float32 LE, nine a facet), `<id>.lab` (u32 LE a facet, 0xffffffff where no
//! face holds it), `<id>.kinds` (each face's surface type, a line each, by label) and `skipped.tsv` (the parts with no
//! truth, and why). A part dumped before is kept (`SEAM_FRESH=1` dumps it again); `GALLERY_ONLY` as for the gallery.

use super::{label, root, step};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use untessellator::mesh::Mesh;
use untessellator::stl;

/// A part's truth: its facets' corners and each facet's face (usize::MAX: none), each face's surface type.
struct Dumped {
    pos: Vec<f64>,
    label: Vec<usize>,
    kinds: Vec<String>,
}

/// A gallery or annotated part: its mesh, labelled against its original STEP. A STEP that is itself a mesh has no truth.
fn from_step(dir: &Path) -> Result<Dumped, String> {
    let pos = stl::load(&step::mesh_path(dir).ok_or("no input.stl or input.ctm")?)?;
    let mesh = Mesh::new(pos.clone())?;
    let parsed = step::parse(&step::read_original(dir)?)?;
    if parsed.is_mesh() {
        return Err("its STEP is a mesh or has no faces (not annotated)".into());
    }
    let truth = label(&mesh, &parsed)?;
    if truth.kind.is_empty() {
        return Err("no facet lies on a face of its STEP".into());
    }
    Ok(Dumped { pos, label: truth.label, kinds: truth.kind.iter().map(|k| k.name().to_string()).collect() })
}

/// A testdata part: `<id>.stl` and its truth file's `segOf` (each facet's face) and `truth` (each face's `type`).
fn from_truth_file(json: &Path) -> Result<Dumped, String> {
    let text = std::fs::read_to_string(json).map_err(|e| format!("{}: {e}", json.display()))?;
    let stl_path = PathBuf::from(json.to_string_lossy().trim_end_matches(".truth.json").to_string() + ".stl");
    let pos = stl::load(&stl_path)?;
    // the file's own shape, read by hand (no JSON reader here): "segOf": [n, n, ...] and each face's "type": "..."
    let seg = text.split("\"segOf\"").nth(1).and_then(|s| s.split('[').nth(1)).and_then(|s| s.split(']').next()).ok_or("no segOf")?;
    let label: Vec<usize> = seg
        .split(',')
        .map(|x| x.trim())
        .filter(|x| !x.is_empty())
        .map(|x| x.parse::<i64>().map(|v| if v < 0 { usize::MAX } else { v as usize }))
        .collect::<Result<_, _>>()
        .map_err(|e| format!("segOf: {e}"))?;
    let faces = text.split("\"segOf\"").next().unwrap_or("");
    let kinds: Vec<String> = faces.split("\"type\"").skip(1).filter_map(|s| s.split('"').nth(1)).map(str::to_string).collect();
    if label.len() * 9 != pos.len() {
        return Err(format!("{} labels for {} facets", label.len(), pos.len() / 9));
    }
    Ok(Dumped { pos, label, kinds })
}

fn write(out: &Path, id: &str, d: &Dumped) -> std::io::Result<()> {
    let pos: Vec<u8> = d.pos.iter().flat_map(|&x| (x as f32).to_le_bytes()).collect();
    let lab: Vec<u8> = d.label.iter().flat_map(|&l| (if l == usize::MAX { u32::MAX } else { l as u32 }).to_le_bytes()).collect();
    std::fs::write(out.join(format!("{id}.kinds")), d.kinds.join("\n") + "\n")?;
    std::fs::write(out.join(format!("{id}.lab")), lab)?;
    // the positions last: a part is dumped once its .pos is there
    std::fs::write(out.join(format!("{id}.pos")), pos)
}

#[test]
#[ignore = "on request: ci/seam-check.sh"]
fn seam_truth_dump() {
    let set = std::env::var("SEAM_SET").unwrap_or_else(|_| "gallery".into());
    let dir = match set.as_str() {
        "gallery" => super::cache(),
        "annotated" => super::ANNOTATED.dir(),
        "testdata" => root().join("testdata"),
        other => panic!("SEAM_SET {other}: gallery, annotated or testdata"),
    };
    let only = std::env::var("GALLERY_ONLY").ok();
    let fresh = std::env::var_os("SEAM_FRESH").is_some();
    let out = root().join("target/seam-truth").join(&set);
    std::fs::create_dir_all(&out).unwrap();
    // (id, the part's folder or truth file)
    let mut parts: Vec<(String, PathBuf)> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .filter_map(|d| d.ok())
        .map(|d| d.path())
        .filter_map(|p| {
            let name = p.file_name()?.to_string_lossy().into_owned();
            if set == "testdata" {
                name.strip_suffix(".truth.json").map(|id| (id.to_string(), p.clone()))
            } else {
                step::mesh_path(&p).map(|_| (name, p.clone()))
            }
        })
        .filter(|(n, _)| only.as_ref().is_none_or(|o| o.split(',').any(|o| n.contains(o))))
        .collect();
    parts.sort();
    assert!(!parts.is_empty(), "no parts in {}", dir.display());
    let workers = std::env::var("GALLERY_JOBS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()))
        .clamp(1, parts.len());
    let next = AtomicUsize::new(0);
    let skipped = Mutex::new(Vec::new());
    let (dumped, kept) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let previous: Vec<(String, String)> = std::fs::read_to_string(out.join("skipped.tsv"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once('\t').map(|(a, b)| (a.to_string(), b.to_string())))
        .collect();
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some((id, path)) = parts.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if !fresh {
                        if out.join(format!("{id}.pos")).is_file() {
                            kept.fetch_add(1, Ordering::Relaxed);
                            continue;
                        }
                        if let Some((_, why)) = previous.iter().find(|(p, _)| p == id) {
                            skipped.lock().unwrap().push((id.clone(), why.clone()));
                            continue;
                        }
                    }
                    let r = if set == "testdata" { from_truth_file(path) } else { from_step(path) };
                    match r.and_then(|d| write(&out, id, &d).map_err(|e| e.to_string())) {
                        Ok(()) => {
                            dumped.fetch_add(1, Ordering::Relaxed);
                        }
                        Err(e) => skipped.lock().unwrap().push((id.clone(), e.replace(['\t', '\n'], " "))),
                    }
                }
            });
        }
    });
    let mut skipped = skipped.into_inner().unwrap();
    skipped.sort();
    let text: String = skipped.iter().map(|(id, why)| format!("{id}\t{why}\n")).collect();
    // a GALLERY_ONLY run lists only its own parts' reasons: it leaves the set's list as it was
    if only.is_none() {
        std::fs::write(out.join("skipped.tsv"), text).unwrap();
    }
    println!(
        "{set}: {} parts: {} dumped, {} kept from before, {} with no truth ({}/skipped.tsv) in {}",
        parts.len(),
        dumped.into_inner(),
        kept.into_inner(),
        skipped.len(),
        out.display(),
        dir.display()
    );
}
