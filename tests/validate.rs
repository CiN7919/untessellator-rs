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

/// A wall two bodies own is judged on both: the base of two boxes, each of its facets in the mesh once for either, cut in
/// two in one box's painting and whole in the other's is told, whichever box's it is.
#[test]
fn a_wall_split_in_one_of_its_bodies_is_told() {
    let none = Watch::none();
    let corners = |h: f64| (0..8).map(move |k| [(k & 1) as f64, (k >> 1 & 1) as f64, h * (k >> 2) as f64]).collect::<Vec<[f64; 3]>>();
    let faces = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
    let cube = |h: f64| {
        let p = corners(h);
        faces.iter().flat_map(|&[a, b, c, d]| [a, b, c, a, c, d]).flat_map(|k| p[k]).collect::<Vec<f64>>()
    };
    let mesh = Mesh::new([cube(1.0), cube(1.5)].concat()).unwrap();
    assert_eq!((mesh.repeated, mesh.copies.len()), (0, 2));
    let regions = painting::surfaces(&mesh, &none).unwrap();
    let told = |regions: &[painting::Region]| {
        let painted = painting::painted(&mesh, regions, &none).unwrap();
        let dev = measurements::measure(&mesh, &painted, &none);
        let all = validate(&mesh, &painted, &dev, &none);
        all.into_iter().filter(|i| i.check == "same-surface-neighbour").map(|i| i.groups).collect::<Vec<_>>()
    };
    assert!(regions.len() == 12 && told(&regions).is_empty(), "{:?}", told(&regions));
    let base = |r: &painting::Region| r.support.iter().all(|&t| mesh.centroids[t][2] == 0.0);
    let bases: Vec<usize> = (0..12).filter(|&i| base(&regions[i])).collect();
    assert_eq!(bases.len(), 2);
    for i in bases {
        let mut cut = regions.clone();
        let half = cut[i].support.split_off(1);
        cut.push(painting::Region { support: half, ..cut[i].clone() });
        let all = told(&cut);
        assert!(matches!(&all[..], [pair] if pair.len() == 2), "{all:?}");
    }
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
