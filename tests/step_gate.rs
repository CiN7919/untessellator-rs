//! The command line's STEP gate: with --solid a file its checks refuse is not written (exit code 4) unless
//! --allow-invalid is given; a valid one is written as before; --allow-invalid alone is a bad argument. The solid is
//! checked as it is built (faces the checks blame given up) unless --no-brep-check is given, which needs --solid.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A directory of its own for one test's outputs, fresh for each run (under target/, never the system's temp).
fn fresh(name: &str) -> PathBuf {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("step-gate-tests");
    let mut k = 0;
    loop {
        let dir = base.join(format!("{name}-{}-{k}", std::process::id()));
        if !dir.exists() {
            std::fs::create_dir_all(&dir).unwrap();
            return dir;
        }
        k += 1;
    }
}

fn run(part: &str, args: &[&str], out: &Path) -> Output {
    let input = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata").join(part);
    Command::new(env!("CARGO_BIN_EXE_untessellator")).arg(&input).args(args).arg("-o").arg(out).output().unwrap()
}

fn written(out: &Path, stem: &str, ext: &str) -> bool {
    out.join(format!("{stem}.{ext}")).is_file()
}

const INVALID: &str = "obj_1_Galaxy_Watch_Stand.step.stl";
const INVALID_STEM: &str = "obj_1_Galaxy_Watch_Stand.step";

#[test]
fn an_invalid_solid_is_not_written() {
    let out = fresh("invalid");
    let o = run(INVALID, &["--solid", "-q"], &out);
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(4), "{err}");
    assert!(written(&out, INVALID_STEM, "glb") && written(&out, INVALID_STEM, "json"), "{err}");
    assert!(!written(&out, INVALID_STEM, "step"), "{err}");
    assert!(err.contains("not written") && err.contains("--allow-invalid"), "{err}");
}

#[test]
fn an_invalid_solid_is_written_when_allowed() {
    let out = fresh("allowed");
    let o = run(INVALID, &["--solid", "-q", "--allow-invalid"], &out);
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(0), "{err}");
    assert!(written(&out, INVALID_STEM, "step") && written(&out, INVALID_STEM, "glb"), "{err}");
    // told, the reasons come as a warning
    let out = fresh("allowed-told");
    let o = run(INVALID, &["--solid", "--allow-invalid"], &out);
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(0), "{err}");
    assert!(written(&out, INVALID_STEM, "step"), "{err}");
    assert!(err.lines().any(|l| l.starts_with("warning: ") && l.contains("no valid solid")), "{err}");
}

#[test]
fn a_valid_solid_is_written() {
    let out = fresh("valid");
    let o = run("SampleBracket.stl", &["--solid", "-q"], &out);
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(0), "{err}");
    assert!(written(&out, "SampleBracket", "step"), "{err}");
    assert!(err.is_empty(), "{err}");
}

#[test]
fn allow_invalid_needs_solid() {
    let out = fresh("bad-argument");
    let o = run("SampleBracket.stl", &["--allow-invalid", "-q"], &out);
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(2), "{err}");
    assert!(err.contains("--allow-invalid needs --solid"), "{err}");
    assert!(!written(&out, "SampleBracket", "glb"), "{err}");
}

#[test]
fn the_check_gives_up_faces_and_says_so() {
    let out = fresh("checked");
    let o = run(INVALID, &["--solid"], &out);
    let err = String::from_utf8_lossy(&o.stderr);
    // the stand's file is not repaired within the area the check may give up: still refused, nothing kept
    assert_eq!(o.status.code(), Some(4), "{err}");
    assert!(!written(&out, INVALID_STEM, "step"), "{err}");
    let check = err.lines().find(|l| l.starts_with("step 8 B-rep check")).unwrap_or_else(|| panic!("{err}"));
    assert!(check.contains("given up by the check") && check.contains("% of the area") && check.contains("nothing kept"), "{check}");
    assert!(err.lines().any(|l| l.starts_with("step 8.1 round")), "{err}");
    let solid = err.lines().find(|l| l.starts_with("solid: ")).unwrap_or_else(|| panic!("{err}"));
    assert!(solid.contains("the check gave up") && solid.contains("nothing kept") && !solid.contains("the checks find"), "{solid}");
}

#[test]
fn a_solid_the_check_does_not_repair_is_the_one_built_unchecked() {
    let (checked, unchecked) = (fresh("not-repaired-checked"), fresh("not-repaired-unchecked"));
    let o = run(INVALID, &["--solid", "--allow-invalid"], &checked);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    let o = run(INVALID, &["--solid", "--allow-invalid", "--no-brep-check"], &unchecked);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    let read = |d: &Path| std::fs::read(d.join(format!("{INVALID_STEM}.step"))).unwrap();
    assert_eq!(read(&checked), read(&unchecked));
}

#[test]
fn no_brep_check_builds_the_solid_once() {
    let out = fresh("unchecked");
    let o = run(INVALID, &["--solid", "--no-brep-check"], &out);
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(4), "{err}");
    assert!(!err.lines().any(|l| l.starts_with("step 8")) && !err.contains("by the check"), "{err}");
    let solid = err.lines().find(|l| l.starts_with("solid: ")).unwrap_or_else(|| panic!("{err}"));
    assert!(!solid.contains("the checks find"), "{solid}");
    let o = run(INVALID, &["--solid", "--no-brep-check", "--allow-invalid", "-q"], &out);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(written(&out, INVALID_STEM, "step"));
}

#[test]
fn the_check_leaves_a_valid_solid_as_it_is() {
    let (checked, unchecked) = (fresh("valid-checked"), fresh("valid-unchecked"));
    let o = run("SampleBracket.stl", &["--solid", "-q"], &checked);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    let o = run("SampleBracket.stl", &["--solid", "-q", "--no-brep-check"], &unchecked);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    let read = |d: &Path| std::fs::read(d.join("SampleBracket.step")).unwrap();
    assert_eq!(read(&checked), read(&unchecked));
}

#[test]
fn no_brep_check_needs_solid() {
    let out = fresh("bad-argument-check");
    let o = run("SampleBracket.stl", &["--no-brep-check", "-q"], &out);
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(2), "{err}");
    assert!(err.contains("--no-brep-check needs --solid"), "{err}");
    assert!(!written(&out, "SampleBracket", "glb"), "{err}");
}

#[test]
fn the_check_budget_is_an_option_of_the_solid() {
    let out = fresh("budget-bad");
    for bad in [
        &["--solid", "--brep-check-budget", "101"][..],
        &["--solid", "--brep-check-budget", "-1"],
        &["--solid", "--brep-check-budget", "NaN"],
        &["--solid", "--brep-check-budget"],
    ] {
        let o = run("SampleBracket.stl", bad, &out);
        let err = String::from_utf8_lossy(&o.stderr);
        assert_eq!(o.status.code(), Some(2), "{bad:?}: {err}");
        assert!(err.contains("--brep-check-budget needs a share of the area in percent, 0 to 100"), "{err}");
    }
    let o = run("SampleBracket.stl", &["--brep-check-budget", "10", "-q"], &out);
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(2), "{err}");
    assert!(err.contains("--brep-check-budget needs --solid"), "{err}");
    let o = run("SampleBracket.stl", &["--solid", "--no-brep-check", "--brep-check-budget", "10", "-q"], &out);
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(2), "{err}");
    assert!(err.contains("--brep-check-budget does nothing with --no-brep-check"), "{err}");
    assert!(!written(&out, "SampleBracket", "glb"), "{err}");
}

#[test]
fn a_check_with_no_budget_judges_and_gives_nothing_up() {
    let (none, unchecked) = (fresh("budget-zero"), fresh("budget-zero-unchecked"));
    let o = run(INVALID, &["--solid", "--allow-invalid", "--brep-check-budget", "0"], &none);
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(0), "{err}");
    let check = err.lines().find(|l| l.starts_with("step 8 B-rep check")).unwrap_or_else(|| panic!("{err}"));
    // (the second has its close corners joined: that gives nothing up)
    assert!(check.contains("2 rounds, 0 faces given up by the check (0.00% of the area): the next face would pass"), "{check}");
    let o = run(INVALID, &["--solid", "--allow-invalid", "--no-brep-check", "-q"], &unchecked);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    let read = |d: &Path| std::fs::read(d.join(format!("{INVALID_STEM}.step"))).unwrap();
    assert_eq!(read(&none), read(&unchecked));
}
