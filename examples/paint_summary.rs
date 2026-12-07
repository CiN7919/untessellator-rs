//! Paints testdata/SampleBracket.stl with the regions (built in, so it runs where there are no files, as under WASI) and prints its
//! groups and a hash of every facet's group. ci/check.sh runs it natively and as WebAssembly (wasm32-wasip1, under
//! Node, with threads asked for that WASI cannot start) and requires the same lines from both.

fn main() {
    let data = include_bytes!("../testdata/SampleBracket.stl");
    let mesh = untessellator::mesh::Mesh::new(untessellator::stl::parse(data).expect("SampleBracket.stl")).expect("whole facets");
    let watch = untessellator::watch::Watch::none();
    let regions = untessellator::painting::surfaces(&mesh, &watch).expect("never cancelled");
    let painted = untessellator::painting::painted(&mesh, &regions, &watch).expect("never cancelled");
    // FNV-1a over the owners
    let hash = painted
        .owner
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, &o| o.to_le_bytes().iter().fold(h, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)));
    println!("groups {} unpainted {} owners {hash:016x}", painted.groups.len(), painted.unpainted);
}
