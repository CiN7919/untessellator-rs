//! Per-part hints for the test sets (ci/hints.tsv): `skip` leaves a part out of its set, `tol=<mm>` paints it with
//! that tolerance (Mesh::set_tolerance, as `untessellator --tol`). A part may have both, separated by spaces. Parts are named as in their baseline: a test part by its file stem, a gear as `gears/<stem>`, a gallery
//! part by its id.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use untessellator::mesh::Mesh;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hint {
    pub skip: bool,
    pub tol: Option<f64>,
}

/// The hints by part; a malformed line panics, naming it.
pub fn read(path: &Path) -> BTreeMap<String, Hint> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    let mut out: BTreeMap<String, Hint> = BTreeMap::new();
    for l in text.lines().map(|l| l.split('#').next().unwrap().trim()).filter(|l| !l.is_empty() && !l.starts_with("part\t")) {
        let mut words = l.split_whitespace();
        let name = words.next().unwrap();
        let hint = out.entry(name.to_string()).or_default();
        let mut any = false;
        for w in words {
            any = true;
            if w == "skip" {
                hint.skip = true;
            } else if let Some(v) = w.strip_prefix("tol=") {
                match v.parse::<f64>() {
                    Ok(v) if v > 0.0 => hint.tol = Some(v),
                    _ => panic!("{}: bad tolerance {w:?} for {name}", path.display()),
                }
            } else {
                panic!("{}: unknown hint {w:?} for {name} (skip, tol=<mm>)", path.display());
            }
        }
        if !any {
            panic!("{}: no hint in {l:?}", path.display());
        }
    }
    out
}

pub fn skipped(hints: &BTreeMap<String, Hint>, name: &str) -> bool {
    hints.get(name).is_some_and(|h| h.skip)
}

/// Applies a part's tolerance hint to its mesh, before painting.
pub fn apply(hints: &BTreeMap<String, Hint>, name: &str, mesh: &mut Mesh) {
    let Some(h) = hints.get(name) else { return };
    if let Some(t) = h.tol {
        mesh.set_tolerance(t).unwrap_or_else(|e| panic!("ci/hints.tsv, {name}: {e}"));
    }
}

/// The tolerance (x the diagonal) each part was painted with, from a baseline's `tol_rel` column. None for a part not
/// in it, or with an empty row.
pub fn recorded_tolerances(path: &Path) -> BTreeMap<String, f64> {
    let Ok(text) = std::fs::read_to_string(path) else { return BTreeMap::new() };
    let mut lines = text.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty());
    let Some(col) = lines.next().and_then(|h| h.split('\t').position(|c| c == "tol_rel")) else { return BTreeMap::new() };
    lines
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            // an empty row (a part stopped by a limit) has none: 0
            Some((f.first()?.to_string(), f.get(col)?.parse::<f64>().ok().filter(|&r| r > 0.0 && r.is_finite())?))
        })
        .collect()
}

/// A baseline file: ci/<name>.
pub fn ci_file(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("ci").join(name)
}

/// The painting's settings with the face tolerance's floor the mesh's bends show (bends::auto_tolerances), as the
/// CLI's without --face-tol.
pub fn auto_settings(mesh: &Mesh) -> untessellator::painting::Settings {
    let watch = untessellator::watch::Watch::none();
    let (_, both) = untessellator::bends::auto_tolerances(mesh, &watch).expect("never cancelled");
    untessellator::painting::Settings { face_floor: both.map(|(_, f)| f), ..Default::default() }
}

/// The mesh painted by the regions at its tolerance, the face tolerance's floor its bends' (auto_settings,
/// painting::surfaces_set, painting::painted).
pub fn painted(mesh: &Mesh) -> untessellator::painting::Painted {
    use untessellator::watch::Watch;
    let watch = Watch::none();
    let settings = auto_settings(mesh);
    let regions = untessellator::painting::surfaces_set(mesh, &watch, &settings).expect("never cancelled");
    untessellator::painting::painted(mesh, &regions, &watch).expect("never cancelled")
}

/// Paints a part as CI does, after its hints: by the regions, at the tolerance recorded (`recorded`, x the diagonal)
/// when there is one, else at the mesh's; within the default memory quota (watch::default_quota). With the most
/// memory it held at once (bytes, the watch's ledger), and the face tolerance it painted with. Err past the memory quota or the part's work budget
/// (work::budget: run it on the thread it is charged to, as work::on_one_thread does).
pub fn paint(
    mesh: &mut Mesh,
    recorded: Option<f64>,
) -> Result<(untessellator::painting::Painted, usize, untessellator::measurements::FaceTol), String> {
    use untessellator::watch::{Watch, default_quota};
    // the part's work budget (work.rs): past it the watch cancels the painting and the part fails
    let triangles = mesh.count;
    let budget = super::work::budget(triangles).map(super::work::Budget::start);
    let spent = || budget.as_ref().is_some_and(|b| b.spent());
    // the painting's notes and steps (what each stage and pass did: pipeline.rs), with UNTESSELLATOR_NOTES set; its
    // progress untold (no clock: the steps untimed)
    let notes = std::env::var_os("UNTESSELLATOR_NOTES").is_some();
    let told = |p: untessellator::watch::Progress| match p {
        untessellator::watch::Progress::Note(note) if notes => eprintln!("  note ({triangles} tris): {note}"),
        untessellator::watch::Progress::Step(s) if notes => eprintln!("  step {} {} ({triangles} tris): {}", s.number, s.name, s.said),
        _ => {}
    };
    let watch = Watch::new(&spent, &told).with_quota(default_quota(mesh.count));
    let why = |e: untessellator::watch::Error| match (&e, &budget) {
        (untessellator::watch::Error::Cancelled, Some(b)) => b.why(triangles),
        _ => e.to_string(),
    };
    let (_, both) = untessellator::bends::auto_tolerances(mesh, &watch).map_err(&why)?;
    let face_floor = both.map(|(_, f)| f.max(mesh.exact()));
    let mut settings = untessellator::painting::Settings { face_floor, ..Default::default() };
    // a tolerance no hint set: the bends' and then the tolerance game's (painting::calibrate), or the one recorded
    // with its baseline row, the face tolerance's floor widened as much
    let untold = mesh.on_rel <= untessellator::measurements::PREFLIGHT_DEV;
    match recorded.filter(|_| std::env::var_os("UPDATE_BASELINE").is_none()) {
        Some(r) => {
            // widened from where the game starts: the bends' point tolerance (as set_tolerance keeps it, at least
            // the default), not the default it would replace
            if untold {
                if let Some((point, _)) = both {
                    mesh.set_tolerance(point)?;
                }
                if mesh.on_rel > 0.0 {
                    settings.face_floor = face_floor.map(|f| f * r / mesh.on_rel);
                }
            }
            mesh.on_rel = r;
        }
        None if untold => {
            if let Some((point, _)) = both {
                mesh.set_tolerance(point)?;
            }
            untessellator::painting::calibrate(mesh, true, &mut settings, &watch).map_err(&why)?;
        }
        None => {}
    }
    let regions = untessellator::painting::surfaces_set(mesh, &watch, &settings).map_err(&why)?;
    let painted = untessellator::painting::painted(mesh, &regions, &watch).map_err(&why)?;
    Ok((painted, watch.peak(), settings.face_tol()))
}

/// Whether this run paints by the NG pipeline, the command line's default, not the classic one the gate is of
/// (GALLERY_FLOW=ng: ci/regress.sh).
pub fn ng() -> bool {
    std::env::var("GALLERY_FLOW").is_ok_and(|f| f == "ng")
}

/// The mesh as the NG pipeline paints it, `tol` as `--tol`, within the memory quota and the work budget `paint`
/// keeps to: the mesh with its tolerances, the painting, the most memory held and the face tolerance.
pub fn paint_ng(
    mesh: Mesh,
    tol: Option<f64>,
) -> Result<(Mesh, untessellator::painting::Painted, usize, untessellator::measurements::FaceTol), String> {
    use untessellator::pipeline::{Flow, Options, untessellate};
    use untessellator::watch::{Error, Watch, default_quota};
    let triangles = mesh.count;
    let budget = super::work::budget(triangles).map(super::work::Budget::start);
    let spent = || budget.as_ref().is_some_and(|b| b.spent());
    let watch = Watch::new(&spent, &|_| {}).with_quota(default_quota(triangles));
    let options =
        Options { tol, settings: Default::default(), solid: false, flow: Flow::Ng, barriers: None, bodies: false, patches: false, extrusions: false };
    let done = untessellate(mesh, &options, &watch).map_err(|e| match (&e, &budget) {
        (Error::Cancelled, Some(b)) => b.why(triangles),
        _ => e.to_string(),
    })?;
    Ok((done.mesh, done.painted, watch.peak(), done.settings.face_tol()))
}
