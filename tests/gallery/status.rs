//! The status of the gallery and of the annotated set (status/gallery.tsv, status/annotated.tsv, tracked by git): for
//! each part, whether what the command line makes of it with `--solid`, in its default pipeline, is a
//! valid STEP file, and what its checks say. One line a part, in words, counts and a rounded share, so that it changes
//! only when what a user gets does. Run by ci/status.sh, which fails when a file is not what the code gives;
//! `ci/status.sh --update` rewrites them.
//!
//! The columns:
//! - `step`: `clean` (written, nothing to warn of), `warning` (written; a modeller may refuse a face, the solid leaves the mesh, or the file has an
//!   open sheet beside its solids), `invalid` (no
//!   valid solid: the command line does not write it), `error` (no solid was built), `skipped` (ci/hints.tsv).
//! - `faces`: the original STEP's faces found whole in the solid, of all it has (as main.rs labels them: `faces`):
//!   one face of the painting holds 90% of its area, counting only the facets the solid has on a surface. A solid of
//!   bare facets is valid, and finds none. `-`: no solid, or an original with no design faces.
//! - `comment`: what there is to say of it, `-` for nothing:
//!   - `80 given up (0.23%)`: the faces on surfaces the B-rep check gave up (left as facets, for the file to be valid),
//!     and their share of the mesh's area. Not told where giving some up did not repair the file (they are put back
//!     then), nor are the faces the builder leaves as facets by itself.
//!   - the kinds of defect that fail the solid or warn of it, by the checks' names, and the reasons that are no check's
//!     (`others`, `open-sheet`, and `corner-off-mesh`, `edge-off-mesh`: Brep::off_mesh); for an error, its kind. What the checks only
//!     note is left out.

use super::*;
use std::collections::BTreeSet;
use untessellator::step::{Omitted, Verdict};
use untessellator::watch::{Error, Watch, default_quota};
use untessellator::{brep, pipeline};

const HEADER: &str = "part\tstep\tfaces\tcomment";

#[derive(Clone, Debug, PartialEq)]
struct Status {
    step: &'static str,
    faces: Option<(usize, usize)>,
    /// Faces given up by the check, and their share of the area.
    given: Option<(usize, f64)>,
    diag: BTreeSet<String>,
}

impl Status {
    fn failed(step: &'static str, why: &str) -> Status {
        Status { step, faces: None, given: None, diag: BTreeSet::from([why.to_string()]) }
    }

    /// Its line's cells after the part's name.
    fn cells(&self) -> String {
        let faces = self.faces.map_or("-".to_string(), |(n, of)| format!("{n}/{of}"));
        let given = self.given.map(|(n, share)| format!("{n} given up ({:.2}%)", 100.0 * share));
        let comment: Vec<String> = given.into_iter().chain(self.diag.iter().cloned()).collect();
        format!("{}\t{faces}\t{}", self.step, if comment.is_empty() { "-".to_string() } else { comment.join(", ") })
    }
}

/// The kind of an error, without its numbers.
fn kind_of(e: &Error) -> &'static str {
    match e {
        Error::Cancelled => "cancelled",
        Error::Refused(_) => "refused",
        Error::OverQuota { .. } => "over-quota",
    }
}

/// What makes the file no valid solid besides its checks' defects (step::judge's other reasons).
fn others(v: &Verdict, omitted: &Omitted) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut add = |s: &str| {
        out.insert(s.to_string());
    };
    if v.model.is_err() {
        add("not-read-back");
    }
    if !omitted.is_empty() {
        add("left-out");
    }
    if let Some(m) = &v.measure {
        if m.bodies.is_empty() {
            add("no-body");
        } else if m.bodies.iter().any(|b| !b.closed && !b.sheet) || m.bodies.iter().all(|b| b.sheet) {
            add("open-body");
        }
    }
    out
}

/// The original's faces the solid has whole (the module's docs), and how many there are; None with no design faces.
fn whole(mesh: &Mesh, painted: &Painted, b: &brep::Brep, truth: &Truth) -> Option<(usize, usize)> {
    let mut area = vec![0.0; truth.kind.len()];
    for (t, &f) in truth.label.iter().enumerate() {
        if f != usize::MAX {
            area[f] += mesh.areas[t];
        }
    }
    let mut best = vec![0.0f64; area.len()];
    for g in &painted.groups {
        let mut on: BTreeMap<usize, f64> = BTreeMap::new();
        for &t in &g.tris {
            let surfaced = b.facet_face.get(t).and_then(|&f| b.faces.get(f)).is_some_and(|f| f.on_surface());
            if surfaced && truth.label[t] != usize::MAX {
                *on.entry(truth.label[t]).or_default() += mesh.areas[t];
            }
        }
        for (f, a) in on {
            best[f] = best[f].max(a);
        }
    }
    let found = best.iter().zip(&area).filter(|(b, a)| **a > 0.0 && **b >= 0.9 * **a).count();
    (!area.is_empty()).then_some((found, area.len()))
}

/// The part in `dir` as the command line makes it with `--solid` (src/main.rs), its `tol=` hint as `--tol`. Err: the
/// part's own files cannot be read or matched, which is no status of ours.
fn status_of(dir: &Path, tol: Option<f64>) -> Result<Status, String> {
    let positions = stl::load(&step::mesh_path(dir).ok_or("no input.stl or input.ctm")?)?;
    let original = step::parse(&step::read_original(dir)?)?;
    let watch = Watch::none().with_quota(default_quota(positions.len() / 9));
    let options = pipeline::Options {
        tol,
        settings: Default::default(),
        solid: true,
        flow: pipeline::Flow::Ng,
        barriers: None,
        bodies: false,
        patches: false,
        extrusions: false,
    };
    let done = match Mesh::new_watched(positions, &watch).and_then(|m| pipeline::untessellate(m, &options, &watch)) {
        Ok(done) => done,
        Err(e) => return Ok(Status::failed("error", kind_of(&e))),
    };
    let (b, given) = match pipeline::solid_checked(&done.mesh, &done.painted, &done.bodies, brep::CHECK_BUDGET, &watch) {
        Ok((b, _, c)) => (b, (c.kept && c.given_up > 0).then(|| (c.given_up, c.share()))),
        Err(e) => return Ok(Status::failed("error", kind_of(&e))),
    };
    let (text, _, omitted) = untessellator::step::write_reported(&b, "input");
    let verdict = untessellator::step::judge(&text, &omitted);
    let mut diag = others(&verdict, &omitted);
    let kinds = verdict.checks.as_ref().map(|c| c.counts()).unwrap_or_default();
    diag.extend(kinds.keys().filter(|k| k.fails() || k.warns()).map(|k| k.name().to_string()));
    // an open sheet beside the solids: a warning, as the command line tells it, and the file is valid with it
    if verdict.measure.iter().flat_map(|m| &m.bodies).any(|b| b.sheet) {
        diag.insert("open-sheet".to_string());
    }
    // the solid's corners and edges off the mesh: a warning, as the file is valid with them
    match b.off_mesh(&done.mesh, &watch) {
        Ok(off) => diag.extend(off.iter().map(|o| o.what.name().to_string())),
        Err(e) => return Ok(Status::failed("error", kind_of(&e))),
    }
    let step = match (verdict.valid(), diag.is_empty()) {
        (true, true) => "clean",
        (true, false) => "warning",
        (false, _) => "invalid",
    };
    if step == "invalid" && !kinds.keys().any(|k| k.fails()) && others(&verdict, &omitted).is_empty() {
        // the one reason left: vertices or edges off their curves or faces
        diag.insert("off-tolerance".to_string());
    }
    let truth = label(&done.mesh, &original)?;
    Ok(Status { step, faces: whole(&done.mesh, &done.painted, &b, &truth), given, diag })
}

/// A set's file, from the repository's root.
fn file(set: &Set) -> String {
    format!("status/{}.tsv", set.work)
}

/// The file's lines by part, each its cells after the name; empty when there is no file.
fn read(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter(|l| !l.starts_with('#') && *l != HEADER)
        .filter_map(|l| l.split_once('\t'))
        .map(|(n, c)| (n.to_string(), c.to_string()))
        .collect()
}

/// The file's text: what it is (`whose` parts), its totals, and a line a part.
fn text(whose: &str, rows: &BTreeMap<String, String>) -> String {
    let steps = |s: &str| rows.values().filter(|c| c.split('\t').next() == Some(s)).count();
    let (mut found, mut of) = (0usize, 0usize);
    for (n, m) in rows.values().filter_map(|c| c.split('\t').nth(1)?.split_once('/')) {
        found += n.parse::<usize>().unwrap_or(0);
        of += m.parse::<usize>().unwrap_or(0);
    }
    let given: Vec<usize> = rows.values().filter_map(|c| c.split('\t').nth(2)?.split_once(" given up (")?.0.parse().ok()).collect();
    let mut out = format!(
        "# What `untessellator --solid` makes of the {whose}'s parts (those whose original faces are all analytic).\n\
         # Written by ci/status.sh --update; the columns are explained in tests/gallery/status.rs.\n\
         # {} parts: {} clean, {} warning, {} invalid, {} error, {} skipped; {found} of {of} original faces whole; {} given up, in {} parts\n\
         {HEADER}\n",
        rows.len(),
        steps("clean"),
        steps("warning"),
        steps("invalid"),
        steps("error"),
        steps("skipped"),
        given.iter().sum::<usize>(),
        given.len(),
    );
    for (n, c) in rows {
        let _ = writeln!(out, "{n}\t{c}");
    }
    out
}

#[test]
#[ignore = "slow: run ci/status.sh"]
fn gallery_status() {
    status_file(&GALLERY);
}

#[test]
#[ignore = "slow: run ci/status.sh"]
fn annotated_status() {
    status_file(&ANNOTATED);
}

/// Runs the parts of `set` this run takes (GALLERY_ONLY, the size groups, the analytic filter) and compares their lines with
/// the file's; with UPDATE_STATUS, writes them there instead (never from a GALLERY_ONLY run), the others' kept.
fn status_file(set: &Set) {
    let (dir, file) = (set.dir(), file(set));
    let hints = hints::read(&root().join("ci/hints.tsv"));
    let only = std::env::var("GALLERY_ONLY").ok();
    let updating = std::env::var_os("UPDATE_STATUS").is_some();
    assert!(!(updating && only.is_some()), "not writing the status from a GALLERY_ONLY run");
    // every part the file holds, with its triangles, largest first: a large part does not start last
    let mut all: Vec<(u64, String)> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e} (run ci/status.sh)", dir.display()))
        .filter_map(|d| d.ok())
        .filter_map(|d| step::mesh_path(&d.path()).map(|m| (d, m)))
        .filter(|(d, _)| analytic(&d.path()))
        .map(|(d, m)| (groups::triangles(&m).unwrap_or(0), d.file_name().to_string_lossy().into_owned()))
        .collect();
    all.sort_by(|a, b| b.cmp(a));
    let parts: Vec<&(u64, String)> =
        all.iter().filter(|(t, n)| groups::takes(*t) && only.as_ref().is_none_or(|o| o.split(',').any(|o| n.contains(o)))).collect();
    if parts.is_empty() && only.is_some() {
        println!("{}: no part of this run", set.name);
        return;
    }
    assert!(!parts.is_empty(), "no parts to run in {}", dir.display());

    let jobs = std::env::var("GALLERY_JOBS").ok().and_then(|v| v.parse().ok());
    let workers = jobs.unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get())).clamp(1, parts.len());
    let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
    // triangles being worked on: a part waits while it would take them past the limit (unless none are)
    let (busy, freed) = (Mutex::new(0u64), std::sync::Condvar::new());
    let results = Mutex::new(BTreeMap::new());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some((t, name)) = parts.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let hint = hints.get(name).copied().unwrap_or_default();
                    let r = if hint.skip {
                        Ok(Status { step: "skipped", faces: None, given: None, diag: BTreeSet::new() })
                    } else {
                        {
                            let mut n = busy.lock().unwrap();
                            while *n > 0 && *n + t > TRIANGLES_AT_ONCE {
                                n = freed.wait(n).unwrap();
                            }
                            *n += t;
                        }
                        let watchdog = work::Watchdog::start(name, work::unbudgeted(None));
                        let r = status_of(&dir.join(name), hint.tol);
                        drop(watchdog);
                        *busy.lock().unwrap() -= t;
                        freed.notify_all();
                        r
                    };
                    let k = done.fetch_add(1, Ordering::Relaxed) + 1;
                    let said = r.as_ref().map_or_else(|e| format!("not run: {e}"), |s| s.cells().replace('\t', "  "));
                    eprintln!("[{k:>3}/{}] {name:<16} {said}", parts.len());
                    results.lock().unwrap().insert(name.clone(), r);
                }
            });
        }
    });
    let results = results.into_inner().unwrap();
    let unread: Vec<String> = results.iter().filter_map(|(n, r)| r.as_ref().err().map(|e| format!("{n}: {e}"))).collect();
    assert!(unread.is_empty(), "parts not run:\n  {}", unread.join("\n  "));
    let ours: BTreeMap<String, String> = results.into_iter().filter_map(|(n, r)| Some((n, r.ok()?.cells()))).collect();

    let old = std::fs::read_to_string(root().join(&file)).unwrap_or_default();
    let was = read(&old);
    // the file as it should be: this run's lines, and the other parts' as they are, of parts still in the set
    let mut now: BTreeMap<String, String> = was.clone();
    now.retain(|n, _| all.iter().any(|(_, a)| a == n));
    now.extend(ours);
    let mut moved = Vec::new();
    for n in was.keys().chain(now.keys()).collect::<BTreeSet<_>>() {
        let (a, b) = (was.get(n), now.get(n));
        if a != b {
            let say = |c: Option<&String>| c.map_or("(no line)".to_string(), |c| c.replace('\t', "  "));
            moved.push(format!("{n}: {} -> {}", say(a), say(b)));
        }
    }
    let new = text(set.name, &now);
    println!("\n{}", new.lines().nth(2).unwrap_or_default().trim_start_matches("# "));
    if !moved.is_empty() {
        println!("{} moved:\n  {}", moved.len(), moved.join("\n  "));
    }
    if updating {
        std::fs::create_dir_all(root().join("status")).unwrap();
        std::fs::write(root().join(&file), new).unwrap();
        println!("wrote {file}");
        return;
    }
    assert!(moved.is_empty(), "{file} is not what the code gives ({} parts, above): ci/status.sh --update", moved.len());
    assert!(only.is_some() || old == new, "{file}: its header or order was changed: ci/status.sh --update");
}

#[test]
fn the_file_reads_back() {
    let status = Status { step: "warning", faces: Some((41, 42)), given: Some((3, 0.00234)), diag: BTreeSet::from(["loop-thin".to_string()]) };
    let rows = BTreeMap::from([
        ("a".to_string(), status.cells()),
        ("b".to_string(), Status::failed("error", "refused").cells()),
        ("c".to_string(), Status { step: "clean", faces: Some((6, 6)), given: None, diag: BTreeSet::new() }.cells()),
    ]);
    let t = text("gallery", &rows);
    assert!(
        t.contains("# 3 parts: 1 clean, 1 warning, 0 invalid, 1 error, 0 skipped; 47 of 48 original faces whole; 3 given up, in 1 parts\n"),
        "{t}"
    );
    assert!(t.contains("\na\twarning\t41/42\t3 given up (0.23%), loop-thin\n") && t.contains("\nb\terror\t-\trefused\n"), "{t}");
    assert!(t.ends_with("\nc\tclean\t6/6\t-\n"), "{t}");
    assert_eq!(read(&t), rows);
}
