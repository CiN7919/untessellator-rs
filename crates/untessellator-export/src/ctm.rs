//! OpenCTM loading (the MG1 method, lossless): an indexed mesh compressed with LZMA, to flat non-indexed positions
//! (9 numbers per triangle) as an STL gives them. MG1 keeps the positions exact (32-bit floats, as an STL holds them)
//! and each triangle's corners in their turning order, but sorts the triangles and starts each at its lowest index:
//! the same facets as the STL it was made from, in another order. `stl::load` reads a CTM file by its header.

/// The first four bytes of an OpenCTM file.
pub const MAGIC: &[u8; 4] = b"OCTM";

/// Whether `data` is an OpenCTM file.
pub fn is_ctm(data: &[u8]) -> bool {
    data.starts_with(MAGIC)
}

/// An OpenCTM (MG1) file's triangles as flat positions; an error for another method, a damaged file, or a triangle
/// whose corner is not one of its vertices.
pub fn parse(data: &[u8]) -> Result<Vec<f64>, String> {
    let mesh = openctm::decode(data).map_err(|e| format!("OpenCTM: {e}"))?;
    let mut out = Vec::with_capacity(mesh.indices.len() * 3);
    for &i in &mesh.indices {
        let p = usize::try_from(i)
            .ok()
            .and_then(|i| mesh.positions.get(i))
            .ok_or_else(|| format!("OpenCTM: a triangle's corner {i} is not one of its {} vertices", mesh.positions.len()))?;
        out.extend(p.iter().map(|&c| f64::from(c)));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_what_is_not_ctm() {
        assert!(!is_ctm(b"solid x\nendsolid x\n"));
        assert!(is_ctm(b"OCTM"));
        assert!(parse(b"OCTM").is_err());
        assert!(parse(b"OCTM\x05\0\0\0RAW\0").is_err());
    }
}
