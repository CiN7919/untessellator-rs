//! The validator (validate.rs): a clean part has no bugs, and a facet in two groups is one.

#[path = "common/groups.rs"]
mod groups;
#[path = "common/hints.rs"]
mod hints;
#[path = "common/timing.rs"]
mod timing;

use std::path::Path;
use untessellator::validate::{Severity, validate};
use untessellator::{measurements, mesh::Mesh, paint, stl};

fn part(name: &str) -> (Mesh, paint::Painted) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("testdata/{name}.stl"));
    let mesh = Mesh::new(stl::load(&path).unwrap()).unwrap();
    let painted = hints::painted(&mesh);
    (mesh, painted)
}

#[test]
fn clean_part_has_no_bugs() {
    let (mesh, painted) = part("strip-fillet-A");
    let dev = measurements::measure(&mesh, &painted, &untessellator::watch::Watch::none());
    let bugs: Vec<_> =
        validate(&mesh, &painted, &dev, &untessellator::watch::Watch::none()).into_iter().filter(|i| i.severity == Severity::Bug).collect();
    assert!(bugs.is_empty(), "{bugs:?}");
}

#[test]
fn a_facet_in_two_groups_is_a_bug() {
    let (mesh, mut painted) = part("strip-fillet-A");
    // a facet of one group put in another too
    let t = painted.groups[0].tris[0];
    let other = painted.groups.len() - 1;
    assert_ne!(other, 0, "one group only");
    painted.groups[other].tris.push(t);
    let dev = measurements::measure(&mesh, &painted, &untessellator::watch::Watch::none());
    let issues = validate(&mesh, &painted, &dev, &untessellator::watch::Watch::none());
    assert!(issues.iter().any(|i| i.severity == Severity::Bug && i.check == "owner" && i.groups == vec![0, other]), "{issues:?}");
}
