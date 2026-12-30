//! The validator (validate.rs): a clean part has no bugs, and a facet in two groups is one.

#[path = "common/groups.rs"]
mod groups;
#[path = "common/hints.rs"]
mod hints;
#[path = "common/work.rs"]
mod work;

use std::path::Path;
use untessellator::validate::{Severity, validate};
use untessellator::{measurements, mesh::Mesh, painting, pipeline, stl, watch::Watch};

fn part(name: &str) -> (Mesh, painting::Painted) {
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

/// A file may give a facet more than once. The part is painted as without the repeats, by either flow, and given as
/// solids alike, however many times a facet comes, wherever in the file and whichever of its corners is named first: each
/// facet there is the one it was, in the group it was in.
#[test]
fn facets_repeated_change_no_group() {
    for name in ["SampleBracket", "ball-seat", "cone-sweep", "tangent-fillet"] {
        let given = stl::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("testdata/{name}.stl"))).unwrap();
        let count = given.len() / 9;
        // the file with repeats: each facet's number in the plain one
        let (mut of, mut positions): (Vec<usize>, Vec<f64>) = Default::default();
        let mut put = |t: usize, turn: usize| {
            of.push(t);
            for k in 0..3 {
                let c = 9 * t + 3 * ((k + turn) % 3);
                positions.extend(&given[c..c + 3]);
            }
        };
        for t in 0..count {
            // every facet twice at least, some up to seven times
            for k in 0..if t % 5 == 0 { 2 + t % 6 } else { 2 } {
                put(t, k);
            }
        }
        for t in (0..count).step_by(7) {
            put(t, 1);
        }
        for flow in [pipeline::Flow::Classic, pipeline::Flow::Ng] {
            let paint = |positions: Vec<f64>| {
                let options = pipeline::Options { flow, ..Default::default() };
                pipeline::untessellate(Mesh::new(positions).unwrap(), &options, &Watch::none()).unwrap()
            };
            let (plain, many) = (paint(given.clone()), paint(positions.clone()));
            assert_eq!((many.mesh.count, many.mesh.repeated), (count, of.len() - count), "{name}");
            assert!((0..count).all(|t| of[many.mesh.given(t)] == t), "{name}: a facet's number among those given");
            assert_eq!(many.painted.groups.len(), plain.painted.groups.len(), "{name} {flow:?}");
            assert_eq!(many.painted.owner, plain.painted.owner, "{name} {flow:?}");
        }
    }
}
