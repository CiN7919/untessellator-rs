//! Two runs of the sets compared, made by ci/regress.sh: a commit's results and the working tree's, each a table as
//! run_set writes it (target/<set>-report.tsv). What is worse, and by how much it may be, is the gate's (`compare`).
//!
//! REGRESS_BEFORE and REGRESS_AFTER are folders of `<set>-<group>.tsv`; GALLERY_ONLY takes some parts of them.
//! REGRESS_ACCEPTED, where set, is why the user accepted what is worse: it is told, and does not fail.

use super::*;

/// A table's rows, and its parts that failed with their errors.
#[derive(Default)]
struct Results {
    rows: BTreeMap<String, Row>,
    errors: BTreeMap<String, String>,
}

impl Results {
    fn read(text: &str) -> Results {
        // a group none of the set's parts are in has no header
        let rows =
            if text.lines().any(|l| l.starts_with("part\t")) { shared::parse_baseline(text, &COLUMNS, "the results'") } else { BTreeMap::new() };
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

/// The parts worse, worst first, and those only better or otherwise.
fn moved(before: &Results, after: &Results) -> (Vec<Moved>, Vec<String>) {
    let (mut worse, mut notes) = (Vec::new(), Vec::new());
    for (name, row) in &after.rows {
        match before.rows.get(name) {
            Some(base) => {
                let mut lines = Vec::new();
                compare(name, base, row, &mut lines, &mut notes);
                if !lines.is_empty() {
                    let lost = (base["whole"] - row["whole"]).max(0.0);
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
    worse.sort_by(|a, b| b.rank.0.cmp(&a.rank.0).then(b.rank.1.total_cmp(&a.rank.1)).then(b.rank.2.cmp(&a.rank.2)));
    (worse, notes)
}

#[test]
#[ignore = "run by ci/regress.sh"]
fn the_results_are_no_worse() {
    let dir = |k: &str| PathBuf::from(std::env::var_os(k).unwrap_or_else(|| panic!("{k} is not set: run ci/regress.sh")));
    let (before, after) = (dir("REGRESS_BEFORE"), dir("REGRESS_AFTER"));
    let only = std::env::var("GALLERY_ONLY").unwrap_or_default();
    let mut names: Vec<String> =
        std::fs::read_dir(&after).unwrap().filter_map(|f| Some(f.ok()?.file_name().to_string_lossy().into_owned())).collect();
    names.sort();
    assert!(!names.is_empty(), "no results in {}", after.display());
    let (mut parts, mut worse, mut notes) = (0, Vec::new(), Vec::new());
    for n in &names {
        let read = |d: &Path| {
            let p = d.join(n);
            let mut r = Results::read(&std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display())));
            r.keep(&only);
            r
        };
        let (b, a) = (read(&before), read(&after));
        parts += a.rows.len() + a.errors.len();
        let (w, o) = moved(&b, &a);
        worse.extend(w);
        notes.extend(o);
    }
    assert!(parts > 0, "no part's id contains {only:?}");
    worse.sort_by(|a, b| b.rank.0.cmp(&a.rank.0).then(b.rank.1.total_cmp(&a.rank.1)).then(b.rank.2.cmp(&a.rank.2)));
    println!("\n{parts} parts compared: {} worse, {} other changes", worse.len(), notes.len());
    for m in &worse {
        println!("  WORSE {}", m.lines.join("\n        "));
    }
    for n in &notes {
        println!("  {n}");
    }
    match std::env::var("REGRESS_ACCEPTED").ok().filter(|w| !w.is_empty()) {
        Some(why) if !worse.is_empty() => println!("accepted: {why}"),
        _ => assert!(worse.is_empty(), "{} part(s) worse (above)", worse.len()),
    }
}

#[test]
fn worse_parts_come_worst_first() {
    let row = |whole: f64, turns: f64| -> Row {
        COLUMNS
            .iter()
            .map(|k| {
                (
                    *k,
                    if *k == "whole" {
                        whole
                    } else if *k == "turns" {
                        turns
                    } else {
                        0.0
                    },
                )
            })
            .collect()
    };
    let read =
        |rows: Vec<(&str, Result<Row, String>)>| Results::read(&table(&rows.into_iter().map(|(n, r)| (n.to_string(), r)).collect(), "# about\n"));
    let before = read(vec![
        ("fails", Ok(row(5.0, 1.0))),
        ("gone", Ok(row(5.0, 1.0))),
        ("loses", Ok(row(5.0, 1.0))),
        ("mended", Err("over".into())),
        ("rougher", Ok(row(5.0, 1.0))),
        ("same", Ok(row(5.0, 1.0))),
    ]);
    let after = read(vec![
        ("fails", Err("over the memory quota".into())),
        ("loses", Ok(row(3.0, 1.0))),
        ("mended", Ok(row(5.0, 1.0))),
        ("rougher", Ok(row(5.0, 1.5))),
        ("same", Ok(row(5.0, 1.0))),
    ]);
    let (worse, notes) = moved(&before, &after);
    let first: Vec<&str> = worse.iter().map(|m| m.lines[0].split(':').next().unwrap()).collect();
    assert_eq!(first, ["fails", "gone", "loses", "rougher"]);
    assert_eq!(notes, ["mended: paints now (it failed before)"]);
    let (worse, notes) = moved(&before, &before);
    assert!(worse.is_empty() && notes.len() == 1, "{notes:?}");
    assert!(Results::read("# no parts in this group\n").rows.is_empty());
}
