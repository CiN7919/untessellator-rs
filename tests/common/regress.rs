//! Two runs of the sets compared, made by ci/regress.sh: a commit's results and the working tree's, each a table a
//! set's test wrote (target/<set>-report.tsv). What is worse, and by how much it may be, is each set's own `compare`.
//!
//! REGRESS_BEFORE and REGRESS_AFTER are folders of `<set>-<group>.tsv`; GALLERY_ONLY takes some parts of them.
//! REGRESS_ACCEPTED, where set, is why the user accepted what is worse: it is told, and does not fail.
//!
//! With REGRESS_WORK set the folders hold the runs' counts too (`<set>-<group>.work`, work::write_counts), compared by
//! the gate's limits (work::compare): a set above them, or a part, fails unless REGRESS_WORK_ACCEPTED says why not.

#![allow(dead_code)]

use super::{shared, work};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub type Row = BTreeMap<&'static str, f64>;

/// Sets whose tables have the same columns, and how two rows of a part compare: what is worse and what else changed,
/// a line each, and how much was lost (to list the worst first).
pub struct Table<'a> {
    pub sets: &'a [&'a str],
    pub columns: &'a [&'static str],
    pub compare: &'a dyn Fn(&str, &Row, &Row, &mut Vec<String>, &mut Vec<String>),
    pub lost: &'a dyn Fn(&Row, &Row) -> f64,
}

/// A table's rows, and its parts that failed with their errors.
#[derive(Default)]
struct Results {
    rows: BTreeMap<String, Row>,
    errors: BTreeMap<String, String>,
}

impl Results {
    fn read(text: &str, columns: &[&'static str]) -> Results {
        // a group none of the set's parts are in has no header
        let rows =
            if text.lines().any(|l| l.starts_with("part\t")) { shared::parse_baseline(text, columns, "the results'") } else { BTreeMap::new() };
        let errors =
            text.lines().filter_map(|l| l.strip_prefix("# ")?.split_once("\terror: ")).map(|(n, e)| (n.to_string(), e.to_string())).collect();
        Results { rows, errors }
    }

    fn keep(&mut self, only: &str) {
        let takes = |n: &String| only.split(',').any(|o| n.contains(o));
        self.rows.retain(|n, _| takes(n));
        self.errors.retain(|n, _| takes(n));
    }
}

/// A part that moved: how bad (parts that fail first, then the most faces lost, then the most numbers worse), and its
/// lines.
struct Moved {
    rank: (bool, f64, usize),
    lines: Vec<String>,
}

fn worst_first(worse: &mut [Moved]) {
    worse.sort_by(|a, b| b.rank.0.cmp(&a.rank.0).then(b.rank.1.total_cmp(&a.rank.1)).then(b.rank.2.cmp(&a.rank.2)));
}

/// The parts worse, worst first, and those only better or otherwise.
fn moved(before: &Results, after: &Results, table: &Table) -> (Vec<Moved>, Vec<String>) {
    let (mut worse, mut notes) = (Vec::new(), Vec::new());
    for (name, row) in &after.rows {
        match before.rows.get(name) {
            Some(base) => {
                let mut lines = Vec::new();
                (table.compare)(name, base, row, &mut lines, &mut notes);
                if !lines.is_empty() {
                    let lost = (table.lost)(base, row);
                    worse.push(Moved { rank: (false, lost, lines.len()), lines });
                }
            }
            None if before.errors.contains_key(name) => notes.push(format!("{name}: paints now (it failed before)")),
            None => notes.push(format!("{name}: new, nothing to compare with")),
        }
    }
    for (name, e) in &after.errors {
        if before.errors.contains_key(name) {
            notes.push(format!("{name}: fails, as before: {e}"));
        } else {
            worse.push(Moved { rank: (true, 0.0, 1), lines: vec![format!("{name}: fails: {e}")] });
        }
    }
    for name in before.rows.keys().filter(|n| !after.rows.contains_key(*n) && !after.errors.contains_key(*n)) {
        worse.push(Moved { rank: (true, 0.0, 1), lines: vec![format!("{name}: no longer run")] });
    }
    worst_first(&mut worse);
    (worse, notes)
}

/// What of `after`'s work is past the gate's limits against `before`'s, and the rest there is to say. The set's total
/// only of a `whole` one.
fn slower(set: &str, before: &BTreeMap<String, work::Spent>, after: &BTreeMap<String, work::Spent>, whole: bool) -> (Vec<String>, Vec<String>) {
    let parts = before.iter().filter_map(|(n, s)| Some((n.clone(), (s.instructions?, 0)))).collect();
    work::compare(set, &work::Reference { parts, from: vec!["the other commit".into()], given: true }, after, whole)
}

/// Compares every file of the tables' sets, says what moved, and fails on what is worse and not accepted.
pub fn run(tables: &[Table]) {
    let dir = |k: &str| PathBuf::from(std::env::var_os(k).unwrap_or_else(|| panic!("{k} is not set: run ci/regress.sh")));
    let (before, after) = (dir("REGRESS_BEFORE"), dir("REGRESS_AFTER"));
    let only = std::env::var("GALLERY_ONLY").unwrap_or_default();
    let mut names: Vec<String> =
        std::fs::read_dir(&after).unwrap().filter_map(|f| Some(f.ok()?.file_name().to_string_lossy().into_owned())).collect();
    names.sort();
    let (mut parts, mut worse, mut notes) = (0, Vec::new(), Vec::new());
    let mut sets: Vec<&str> = Vec::new();
    for n in &names {
        let Some((set, _)) = n.strip_suffix(".tsv").and_then(|n| n.rsplit_once('-')) else { continue };
        let Some(table) = tables.iter().find(|t| t.sets.contains(&set)) else { continue };
        let read = |d: &Path| {
            let p = d.join(n);
            let text = std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
            let mut r = Results::read(&text, table.columns);
            r.keep(&only);
            r
        };
        let (b, a) = (read(&before), read(&after));
        parts += a.rows.len() + a.errors.len();
        if !sets.contains(&set) {
            sets.push(set);
        }
        let (w, o) = moved(&b, &a, table);
        worse.extend(w);
        notes.extend(o);
    }
    worst_first(&mut worse);
    println!("\n{parts} parts compared ({}): {} worse, {} other changes", sets.join(", "), worse.len(), notes.len());
    for m in &worse {
        println!("  WORSE {}", m.lines.join("\n        "));
    }
    for n in &notes {
        println!("  {n}");
    }
    let mut slow = Vec::new();
    if std::env::var_os("REGRESS_WORK").is_some() {
        for n in names.iter().filter_map(|n| n.strip_suffix(".tsv")) {
            let Some((set, group)) = n.rsplit_once('-').filter(|(s, _)| sets.contains(s)) else { continue };
            let read = |d: &Path| {
                let mut c = work::read_counts(&std::fs::read_to_string(d.join(format!("{n}.work"))).unwrap_or_default());
                c.retain(|n, _| only.split(',').any(|o| n.contains(o)));
                c
            };
            let (b, a) = (read(&before), read(&after));
            if a.is_empty() && !std::fs::read_to_string(after.join(format!("{n}.tsv"))).unwrap_or_default().contains("\npart\t") {
                continue; // no parts in this group
            }
            let (s, notes) = slower(&format!("{set} ({group})"), &b, &a, only.is_empty());
            slow.extend(s);
            for n in notes {
                println!("  work: {n}");
            }
        }
    }
    for s in &slow {
        println!("  SLOWER {s}");
    }
    let accepted = |k: &str| std::env::var(k).ok().filter(|w| !w.is_empty());
    let mut failed = Vec::new();
    for (bad, key, what) in [(worse.len(), "REGRESS_ACCEPTED", "worse"), (slow.len(), "REGRESS_WORK_ACCEPTED", "slower")] {
        match accepted(key) {
            _ if bad == 0 => {}
            Some(why) => println!("accepted ({what}): {why}"),
            None => failed.push(format!("{bad} {what}")),
        }
    }
    assert!(failed.is_empty(), "{} (above)", failed.join(", "));
}

#[test]
fn worse_parts_come_worst_first() {
    const COLUMNS: [&str; 2] = ["whole", "turns"];
    let compare = |name: &str, b: &Row, a: &Row, worse: &mut Vec<String>, _: &mut Vec<String>| {
        for (k, bad) in [("whole", a["whole"] < b["whole"]), ("turns", a["turns"] > b["turns"])] {
            if bad {
                worse.push(format!("{name}: {k}"));
            }
        }
    };
    let table = Table { sets: &["set"], columns: &COLUMNS, compare: &compare, lost: &|b, a| b["whole"] - a["whole"] };
    let read = |rows: &str| Results::read(&format!("# about\npart\twhole\tturns\n{rows}"), &COLUMNS);
    let before = read("fails\t5\t1\ngone\t5\t1\nloses\t5\t1\n# mended\terror: over\nrougher\t5\t1\nsame\t5\t1\n");
    let after = read("# fails\terror: over the memory quota\nloses\t3\t1\nmended\t5\t1\nrougher\t5\t1.5\nsame\t5\t1\n");
    let (worse, notes) = moved(&before, &after, &table);
    let first: Vec<&str> = worse.iter().map(|m| m.lines[0].split(':').next().unwrap()).collect();
    assert_eq!(first, ["fails", "gone", "loses", "rougher"]);
    assert_eq!(notes, ["mended: paints now (it failed before)"]);
    let (worse, notes) = moved(&before, &before, &table);
    assert!(worse.is_empty() && notes.len() == 1, "{notes:?}");
    assert!(Results::read("# no parts in this run's groups\n", &COLUMNS).rows.is_empty());
}

#[test]
fn a_slower_set_or_part_is_told() {
    let counts = |rows: &str| work::read_counts(&format!("part\tinstructions\n{rows}"));
    let before = counts("a\t1000000\nb\t1000000\nc\t100\n");
    let (slow, notes) = slower("set", &before, &counts("a\t1010000\nb\t1000000\tscaled\nc\t100\n"), true);
    assert!(slow.is_empty() && notes.len() == 2, "{slow:?} {notes:?}");
    let (slow, _) = slower("set", &before, &counts("a\t1050000\nb\t1000000\nc\t100\n"), true);
    assert!(slow.len() == 1 && slow[0].starts_with("set: work 1.0250"), "{slow:?}");
    // some parts only: no total, and a part past its own limit
    let (slow, _) = slower("set", &before, &counts("a\t1050000\nc\t300\n"), false);
    assert!(slow.len() == 1 && slow[0].starts_with("c: work 3.00"), "{slow:?}");
    let (slow, notes) = slower("set", &before, &counts(""), true);
    assert!(slow.is_empty() && notes[0].contains("not checked"), "{notes:?}");
}
