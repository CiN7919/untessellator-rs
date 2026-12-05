//! OpenCTM in: a file converted from an STL (`ctmconv in.stl out.ctm --method MG1 --level 9`) reads back as the same
//! facets, each with its corners in the same turning order (MG1 sorts the facets and starts each at its lowest
//! vertex), and `stl::load` reads it by its header.

use std::path::{Path, PathBuf};
use untessellator_export::{ctm, stl};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Each facet as its corners' bits, started at its smallest corner (the turning order kept), the facets sorted.
fn facets(flat: &[f64]) -> Vec<[[u64; 3]; 3]> {
    let mut out: Vec<[[u64; 3]; 3]> = flat
        .as_chunks::<9>()
        .0
        .iter()
        .map(|t| {
            let c: [[u64; 3]; 3] = std::array::from_fn(|k| std::array::from_fn(|i| t[3 * k + i].to_bits()));
            let first = (0..3).min_by_key(|&k| c[k]).unwrap();
            std::array::from_fn(|k| c[(first + k) % 3])
        })
        .collect();
    out.sort_unstable();
    out
}

#[test]
fn ctm_reads_as_the_stl_it_was_made_from() {
    let from_stl = stl::load(&root().join("testdata/SampleBracket.stl")).unwrap();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/SampleBracket.ctm");
    let from_ctm = stl::load(&path).unwrap();
    assert_eq!(from_ctm, ctm::parse(&std::fs::read(&path).unwrap()).unwrap());
    assert_eq!(from_ctm.len(), from_stl.len());
    assert_eq!(facets(&from_ctm), facets(&from_stl));
}

#[test]
fn a_damaged_ctm_is_an_error() {
    let data = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/SampleBracket.ctm")).unwrap();
    for cut in [8, 40, data.len() / 2, data.len() - 1] {
        assert!(ctm::parse(&data[..cut]).is_err(), "cut at {cut}");
    }
}
