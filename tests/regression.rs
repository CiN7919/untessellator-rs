//! The regression gate: every test part is painted and measured, and its numbers are compared with
//! ci/baseline.tsv. Anything worse fails; anything different (group or type counts) fails too, so a change in
//! behaviour is always seen. Also checks that what the CLI writes is well formed.
//!
//! After an intended change: `UPDATE_BASELINE=1 cargo test --release --test regression`, then review and commit the
//! baseline's diff with the change.
//!
//! Both sets take the parts of this run's size groups (UNTESSELLATOR_GROUPS, tests/common/groups.rs): an update then
//! rewrites those parts' rows and keeps the others'.

mod common;

use common::{groups, hints, read_truth, score, testdata, work};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use untessellator::export;
use untessellator::measurements::{self, Deviation};
use untessellator::mesh::Mesh;
use untessellator::painting::Painted;
use untessellator::stl;

const PARTS: [&str; 8] = [
    "tangent-fillet",
    "ball-seat",
    "cone-sweep",
    "countersunk-plate",
    "strip-fillet-A",
    "strip-fillet-C",
    "SampleBracket",
    "obj_1_Galaxy_Watch_Stand.step",
];

/// Columns of ci/baseline.tsv after the part name.
const COLUMNS: [&str; 28] = [
    "triangles",
    "groups",
    "plane",
    "cylinder",
    "cone",
    "sphere",
    "torus",
    "freeform",
    "unpainted",
    "worst_rel",
    "rms_rel",
    "on",
    "maybe",
    "off",
    "none",
    "clean",
    "typed",
    "whole",
    "turns",
    "turns_truth",
    "perimeter",
    "perimeter_truth",
    "tol_rel",
    "memory",
    "border_off",
    "border_open",
    "corners_open",
    "split_pairs",
];

/// Slack for float noise: shares in absolute terms, deviations as a factor (and a floor near STL precision).
const SHARE_SLACK: f64 = 1e-3;
const DEV_FACTOR: f64 = 2.0;
const DEV_FLOOR: f64 = 1e-7;

type Row = BTreeMap<&'static str, f64>;

/// Paint and measure the part at `path` (with its hint, ci/hints.tsv, at its recorded tolerance: hints::paint);
/// `name` finds its labels in testdata/ (none: NaN scores).
fn measure(name: &str, path: &Path, recorded: Option<f64>) -> Result<(Row, Mesh, Painted, Deviation), String> {
    let mut mesh = Mesh::new(stl::load(path).unwrap()).unwrap();
    hints::apply(&hints::read(&root().join("ci/hints.tsv")), name, &mut mesh);
    let (painted, memory, face_tol) = if hints::ng() {
        let tol = hints::read(&root().join("ci/hints.tsv")).get(name).and_then(|h| h.tol);
        let (m, painted, memory, face_tol) = hints::paint_ng(mesh, tol).map_err(|e| format!("{name}: {e}"))?;
        mesh = m;
        (painted, memory, face_tol)
    } else {
        hints::paint(&mut mesh, recorded).map_err(|e| format!("{name}: {e}"))?
    };
    let dev = measurements::measure(&mesh, &painted, &untessellator::watch::Watch::none());
    let counts = untessellator::painting::type_counts(&painted.groups);
    let mut row = Row::new();
    row.insert("triangles", mesh.count as f64);
    row.insert("groups", painted.groups.len() as f64);
    for (i, k) in ["plane", "cylinder", "cone", "sphere", "torus", "freeform"].into_iter().enumerate() {
        row.insert(k, counts[i] as f64);
    }
    row.insert("unpainted", painted.unpainted as f64);
    row.insert("tol_rel", mesh.on_rel);
    // the most memory held at once, in bytes a triangle (watch.rs, the ledger)
    row.insert("memory", (memory as f64 / mesh.count.max(1) as f64).round());
    row.insert("worst_rel", dev.worst_rel);
    row.insert("rms_rel", dev.rms_rel);
    for (i, k) in ["on", "maybe", "off", "none"].into_iter().enumerate() {
        row.insert(k, dev.share[i]);
    }
    // the borders' faults (brep::conflicts), lower is better
    row.extend(common::shared::border_faults(&mesh, &painted, face_tol));
    // NaN: no labels for this part
    let (clean, typed, whole, truth_outline) = match read_truth(name) {
        Some(t) => {
            let s = score(&mesh, &painted, &t);
            let owner: Vec<i64> = t.seg_of.iter().map(|&f| f as i64).collect();
            let truth = untessellator::measurements::outline(&mesh, &owner, &untessellator::watch::Watch::none());
            (s.clean, s.typed, s.whole as f64, [truth.turns, truth.length])
        }
        None => (f64::NAN, f64::NAN, f64::NAN, [f64::NAN; 2]),
    };
    // how smooth (in turns) and short the outlines are, lower is better; and the true faces' for comparison
    let o = untessellator::measurements::outline(&mesh, &painted.owner, &untessellator::watch::Watch::none());
    row.insert("turns", o.turns);
    row.insert("turns_truth", truth_outline[0]);
    row.insert("perimeter", o.length);
    row.insert("perimeter_truth", truth_outline[1]);
    row.insert("clean", clean);
    row.insert("typed", typed);
    row.insert("whole", whole);
    Ok((row, mesh, painted, dev))
}

/// No validator bugs, and what the CLI would write: the report is JSON-shaped and consistent, the GLB a valid glTF 2.0 container, the viewer
/// has every placeholder filled.
fn check_outputs(name: &str, mesh: &Mesh, painted: &Painted, dev: &Deviation) -> Vec<String> {
    // the validator's bugs: the painting contradicts itself (validate.rs)
    let mut bad: Vec<String> = untessellator::validate::validate(mesh, painted, dev, &untessellator::watch::Watch::none())
        .into_iter()
        .filter(|i| i.severity == untessellator::validate::Severity::Bug)
        .map(|i| format!("{name}: bug ({}): {}", i.check, i.message))
        .collect();
    let report = export::report_json(name, mesh, painted, dev, 0.0, 0, None, None, &[]);
    let (open, close) = (report.matches(['{', '[']).count(), report.matches(['}', ']']).count());
    if open != close || !report.trim_start().starts_with('{') || report.contains("NaN") || report.contains("inf") {
        bad.push(format!("{name}: report is not well-formed JSON"));
    }
    let painted_tris: usize = painted.groups.iter().map(|g| g.tris.len()).sum();
    if painted_tris + painted.unpainted != mesh.count {
        bad.push(format!("{name}: groups hold {painted_tris} + {} unpainted of {} triangles", painted.unpainted, mesh.count));
    }
    let mut owned = vec![0u8; mesh.count];
    for g in &painted.groups {
        for &t in &g.tris {
            owned[t] += 1;
        }
    }
    if owned.iter().any(|&c| c > 1) {
        bad.push(format!("{name}: a triangle is in two groups"));
    }
    if dev.levels.len() != mesh.count * 3 || dev.groups.len() != painted.groups.len() {
        bad.push(format!("{name}: deviation sizes do not match the mesh"));
    }
    let glb = export::glb(mesh, painted, dev);
    let u32_at = |o: usize| u32::from_le_bytes(glb[o..o + 4].try_into().unwrap()) as usize;
    if glb.len() < 20 || &glb[0..4] != b"glTF" || u32_at(4) != 2 || u32_at(8) != glb.len() {
        bad.push(format!("{name}: GLB header is wrong"));
    } else {
        let json_len = u32_at(12);
        let json = std::str::from_utf8(&glb[20..20 + json_len]).unwrap_or("");
        if &glb[16..20] != b"JSON" || !json.contains("\"version\":\"2.0\"") || json.matches("\"POSITION\"").count() == 0 {
            bad.push(format!("{name}: GLB JSON chunk is wrong"));
        }
        let bin = 20 + json_len;
        if glb.len() < bin + 8 || &glb[bin + 4..bin + 8] != b"BIN\0" || bin + 8 + u32_at(bin) != glb.len() {
            bad.push(format!("{name}: GLB BIN chunk is wrong"));
        }
    }
    bad
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn baseline_path() -> PathBuf {
    hints::ci_file("baseline.tsv")
}

fn read_baseline(path: &Path) -> BTreeMap<String, Row> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|_| panic!("{} (create it with UPDATE_BASELINE=1)", path.display()));
    common::shared::parse_baseline(&text, &COLUMNS, "baseline")
}

const BASELINE_HEADER: &str = "# Regression baseline for tests/regression.rs: shares are of the part's area, deviations x its diagonal,\n\
     # clean/typed/whole from testdata/*.truth.json (NaN: no labels). Regenerate only for an intended change:\n\
     # UPDATE_BASELINE=1 cargo test --release --test regression\n";

fn write_baseline(path: &Path, header: &str, rows: &[(String, Row)]) {
    let mut s = String::from(header);
    let _ = writeln!(s, "part\t{}", COLUMNS.join("\t"));
    for (name, row) in rows {
        let cells: Vec<String> = COLUMNS.iter().map(|k| format!("{:e}", row[k])).collect();
        let _ = writeln!(s, "{name}\t{}", cells.join("\t"));
    }
    std::fs::write(path, s).unwrap();
}

/// Each way `cur` is worse than (or, for counts, different from) `base`.
fn compare(name: &str, base: &Row, cur: &Row) -> Vec<String> {
    let mut out = Vec::new();
    let mut flag = |k: &str, why: &str| out.push(format!("{name}: {k} {} -> {} ({why})", base[k], cur[k]));
    for k in ["triangles", "groups", "plane", "cylinder", "cone", "sphere", "torus", "freeform", "unpainted"] {
        if base[k] != cur[k] {
            flag(k, "changed");
        }
    }
    for k in ["worst_rel", "rms_rel"] {
        if cur[k] > (base[k] * DEV_FACTOR).max(DEV_FLOOR) || cur[k].is_nan() != base[k].is_nan() {
            flag(k, "further from the surfaces");
        }
    }
    for k in ["on", "clean", "typed"] {
        if base[k].is_nan() != cur[k].is_nan() || cur[k] < base[k] - SHARE_SLACK {
            flag(k, "lower");
        }
    }
    for k in ["maybe", "off", "none"] {
        if cur[k] > base[k] + SHARE_SLACK {
            flag(k, "higher");
        }
    }
    // smoother outlines are better: more turning is worse (a little slack for float noise)
    if cur["turns"] > base["turns"] * (1.0 + 1e-9) + 1e-9 || cur["turns"].is_nan() {
        flag("turns", "outlines less smooth");
    }
    if cur["perimeter"] > base["perimeter"] * (1.0 + 1e-9) + 1e-9 || cur["perimeter"].is_nan() {
        flag("perimeter", "outlines longer");
    }
    for k in ["turns_truth", "perimeter_truth"] {
        if base[k].to_bits() != cur[k].to_bits() && (base[k] - cur[k]).abs() > 1e-9 * (1.0 + base[k].abs()) {
            flag(k, "the truth changed");
        }
    }
    if cur["whole"] < base["whole"] {
        flag("whole", "fewer faces found whole");
    }
    if common::shared::more_memory(base["memory"], cur["memory"]) {
        flag("memory", "more memory a triangle");
    }
    for k in common::shared::border_changes(base, cur).0 {
        flag(k, "more border faults");
    }
    out
}

#[test]
fn no_regression_against_the_baseline() {
    let mut rows = Vec::new();
    let mut problems = Vec::new();
    let reference = work::Reference::load("testdata");
    let updating = std::env::var_os("UPDATE_BASELINE").is_some();
    let base = if updating { BTreeMap::new() } else { read_baseline(&baseline_path()) };
    // updating some groups: the other parts' rows are kept
    let old = if updating && groups::subset() { read_baseline(&baseline_path()) } else { BTreeMap::new() };
    let tolerances = hints::recorded_tolerances(&baseline_path());
    // one part at a time (each paints on every core), shortest first, so a problem shows up early: a part's
    // regressions are printed as soon as it is done, and the watchdog stops a part that hangs
    let hints = hints::read(&root().join("ci/hints.tsv"));
    let mut order: Vec<(u64, String)> = PARTS
        .iter()
        .filter(|n| !hints::skipped(&hints, n))
        .filter(|n| groups::takes_file(&testdata().join(format!("{n}.stl"))))
        .map(|n| (groups::triangles(&testdata().join(format!("{n}.stl"))).unwrap_or(0), n.to_string()))
        .collect();
    if order.is_empty() {
        println!("no test part in this run's groups{}", groups::label());
        return;
    }
    reference.fewest_first(&mut order);
    let mut times = BTreeMap::new();
    for (i, (triangles, name)) in order.iter().enumerate() {
        let name = name.as_str();
        // [done/total]: how far the run is
        let at = format!("[{:>3}/{}]", i + 1, order.len());
        let watchdog = work::Watchdog::start(name, work::budgeted(*triangles));
        let path = testdata().join(format!("{name}.stl"));
        let (measured, spent) = work::on_one_thread(|| measure(name, &path, tolerances.get(name).copied()));
        drop(watchdog);
        // over its memory quota or CPU budget: a failure of its own, the run going on; updating, or against an
        // empty row, an empty row (common::shared::empty_row)
        let (row, mesh, painted, dev) = match measured {
            Ok(m) => m,
            Err(e) => {
                println!("{at} {name:<32} error: {e}");
                if common::shared::over_a_limit(&e) && (updating || base.get(name).is_some_and(common::shared::is_empty_row)) {
                    println!("  {e} (its baseline row is empty)");
                    times.insert(name.to_string(), spent);
                    rows.push((name.to_string(), common::shared::empty_row(&COLUMNS, *triangles as f64)));
                } else {
                    println!("  REGRESSION {e}");
                    problems.push(e);
                }
                continue;
            }
        };
        times.insert(name.to_string(), spent);
        let mut bad = check_outputs(name, &mesh, &painted, &dev);
        match base.get(name) {
            // it paints now: nothing to compare with an empty row (regenerate the baseline to record it)
            Some(b) if common::shared::is_empty_row(b) => println!("  {name}: paints now (its baseline row is empty)"),
            Some(b) => bad.extend(compare(name, b, &row)),
            None => {}
        }
        for b in &bad {
            println!("  REGRESSION {b}");
        }
        problems.extend(bad);
        println!(
            "{at} {name:<32} {:>4} groups  worst {:.1e}  rms {:.1e}  on {:5.1}%  clean {:5.1}%  {}",
            row["groups"],
            row["worst_rel"],
            row["rms_rel"],
            100.0 * row["on"],
            100.0 * row["clean"],
            spent.show()
        );
        rows.push((name.to_string(), row));
    }
    let ran = |n: &str| times.contains_key(n);
    let exists = |n: &str| PARTS.contains(&n) && !hints::skipped(&hints, n);
    rows.extend(groups::kept(&old, ran, exists));
    rows.sort_by_key(|r| PARTS.iter().position(|p| *p == r.0));
    if updating {
        assert!(problems.is_empty(), "outputs are malformed, not writing a baseline:\n{}", problems.join("\n"));
        write_baseline(&baseline_path(), BASELINE_HEADER, &rows);
        println!("wrote {}", baseline_path().display());
        println!("  work: {}", work::NOT_IN_AN_UPDATE);
        return;
    }
    let (slow, notes) = work::compare("testdata", &reference, &times, true);
    for n in notes {
        println!("  work: {n}");
    }
    if !work::accepting() {
        problems.extend(slow);
    }
    for (name, _) in &rows {
        if !base.contains_key(name) {
            problems.push(format!("{name}: not in the baseline"));
        }
    }
    if problems.is_empty()
        && let Some(p) = work::record("testdata", &times, exists, work::accepting())
    {
        println!("  work: recorded in {}", p.display());
    }
    assert!(
        problems.is_empty(),
        "\n{} regression(s) against ci/baseline.tsv:\n  {}\nIf the change is intended, regenerate with \
         UPDATE_BASELINE=1 cargo test --release --test regression and commit the baseline diff.\n",
        problems.len(),
        problems.join("\n  ")
    );
}

/// The extended set: parts with no labels (STL or OpenCTM files), measured like SampleBracket, from stls_collection/unannotated/ (a
/// submodule) and, where it is checked out, stls_collection_private/unannotated/ (an optional private one, its parts
/// named private/<set>/<stem>; without it they are left out). Slow, so ignored by a plain `cargo test`; ci/check.sh runs
/// it. It fails on a part that fails, malformed outputs and work over its limits, and writes what it measured to
/// target/extended-report.tsv, for ci/regress.sh to compare with the commit it comes from. GALLERY_ONLY takes some
/// parts (an empty one: every part) and records no work.
#[test]
#[ignore = "slow: run ci/check.sh"]
fn extended_painted() {
    let dir = root().join("stls_collection/unannotated");
    let private_dir = root().join("stls_collection_private/unannotated");
    let private = private_dir.is_dir();
    if !private {
        println!("  note: stls_collection_private/ is not checked out: its parts are skipped");
    }
    let mut parts: Vec<(u64, String)> = Vec::new();
    // each part's file
    let mut files_of: BTreeMap<String, std::path::PathBuf> = BTreeMap::new();
    let roots: Vec<(&Path, &str)> = std::iter::once((dir.as_path(), "")).chain(private.then_some((private_dir.as_path(), "private/"))).collect();
    std::fs::read_dir(&dir).expect("stls_collection/unannotated/ (git submodule update --init stls_collection)");
    for (top, prefix) in roots {
        for set in std::fs::read_dir(top).into_iter().flatten().flatten() {
            let Ok(files) = std::fs::read_dir(set.path()) else {
                continue;
            };
            for f in files.flatten() {
                let p = f.path();
                // an STL or an OpenCTM file (stl::load reads both), named by its stem
                if p.extension().is_some_and(|e| e == "stl" || e == "ctm") {
                    let rel = p.strip_prefix(top).unwrap().with_extension("");
                    let name = format!("{prefix}{}", rel.to_string_lossy());
                    let size = f.metadata().map_or(0, |m| m.len());
                    parts.push((size, name.clone()));
                    if let Some(other) = files_of.insert(name.clone(), p) {
                        panic!("{name}: two files, {} and an STL or OpenCTM beside it: keep one", other.display());
                    }
                }
            }
        }
    }
    let hints = hints::read(&root().join("ci/hints.tsv"));
    parts.retain(|(_, n)| !hints::skipped(&hints, n));
    assert!(!parts.is_empty(), "no parts in stls_collection/unannotated/");
    let only = std::env::var("GALLERY_ONLY").ok();
    assert!(!hints::ng() || only.is_some(), "the work's record is the classic pipeline's: GALLERY_FLOW=ng is ci/regress.sh's");
    parts.retain(|(_, n)| groups::takes_file(&files_of[n]) && only.as_ref().is_none_or(|o| o.split(',').any(|o| n.contains(o))));
    let report = root().join("target/extended-report.tsv");
    if parts.is_empty() {
        println!("no extended part in this run's groups{}", groups::label());
        std::fs::write(&report, "# no parts in this run's groups\n").unwrap();
        work::write_counts("extended", &BTreeMap::new(), |_| true);
        return;
    }
    // "extended-game": every part plays the tolerance game, as the gallery's do; the records of "extended" are of parts
    // painted at the tolerances a baseline held
    let reference = work::Reference::load("extended-game");
    // shortest first, so a problem shows up early
    reference.fewest_first(&mut parts);
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get()).min(parts.len());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let measured = std::sync::Mutex::new(BTreeMap::new());
    let failed = std::sync::Mutex::new(Vec::new());
    // [done/total], counted as parts finish: how far the run is
    let done = std::sync::atomic::AtomicUsize::new(0);
    let at = || format!("[{:>3}/{}]", done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1, parts.len());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some((triangles, name)) = parts.get(i) else { break };
                    let watchdog = work::Watchdog::start(name, work::budgeted(*triangles));
                    let (result, spent) = work::on_one_thread(|| measure(name, &files_of[name], None));
                    drop(watchdog);
                    // over its memory quota or CPU budget: told, and for ci/regress.sh to see whether it is new
                    let (row, mesh, painted, dev) = match result {
                        Ok(m) => m,
                        Err(e) => {
                            println!("{} {name:<40} error: {e}", at());
                            failed.lock().unwrap().push((name.clone(), e));
                            continue;
                        }
                    };
                    let bad = check_outputs(name, &mesh, &painted, &dev);
                    for b in &bad {
                        println!("  REGRESSION {b}");
                    }
                    println!(
                        "{} {name:<40} {:>6} tris {:>5} groups  worst {:.1e}  rms {:.1e}  on {:5.1}%  {}",
                        at(),
                        row["triangles"],
                        row["groups"],
                        row["worst_rel"],
                        row["rms_rel"],
                        100.0 * row["on"],
                        spent.show()
                    );
                    measured.lock().unwrap().insert(name.clone(), (row, bad, spent));
                }
            });
        }
    });
    let measured = measured.into_inner().unwrap();
    let failed = failed.into_inner().unwrap();
    let mut problems: Vec<String> = failed.iter().map(|(_, e)| e.clone()).filter(|e| !common::shared::over_a_limit(e)).collect();
    problems.extend(measured.values().flat_map(|(_, b, _)| b.clone()));
    let times: BTreeMap<String, work::Spent> = measured.iter().map(|(n, (_, _, t))| (n.clone(), *t)).collect();
    let rows: Vec<(String, Row)> = measured.into_iter().map(|(n, (r, _, _))| (n, r)).collect();
    let mut about = String::from("# the extended set, measured by tests/regression.rs: shares of the part's area, deviations x its diagonal\n");
    for (n, e) in &failed {
        let _ = writeln!(about, "# {n}\terror: {e}");
    }
    write_baseline(&report, &about, &rows);
    work::write_counts("extended", &times, |_| true);
    println!("this run: {}", report.display());
    let exists = |n: &str| (files_of.contains_key(n) && !hints::skipped(&hints, n)) || (!private && n.starts_with("private/"));
    let (slow, notes) = work::compare("extended-game", &reference, &times, only.is_none());
    for n in notes {
        println!("  work: {n}");
    }
    if !work::accepting() {
        problems.extend(slow);
    }
    if problems.is_empty()
        && only.is_none()
        && let Some(p) = work::record("extended-game", &times, exists, work::accepting())
    {
        println!("  work: recorded in {}", p.display());
    }
    assert!(problems.is_empty(), "\n{} problem(s) in the extended set:\n  {}\n", problems.len(), problems.join("\n  "));
}

/// The extended set, as ci/regress.sh compares it.
#[test]
#[ignore = "run by ci/regress.sh"]
fn the_results_are_no_worse() {
    let compare = |n: &str, b: &Row, a: &Row, worse: &mut Vec<String>, _: &mut Vec<String>| worse.extend(compare(n, b, a));
    common::regress::run(&[common::regress::Table { sets: &["extended"], columns: &COLUMNS, compare: &compare, lost: &|_, _| 0.0 }]);
}
