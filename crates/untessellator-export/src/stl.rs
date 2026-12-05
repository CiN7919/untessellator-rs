//! STL loading: binary or ASCII, to flat non-indexed positions (9 numbers per triangle). [`load`] also reads an
//! OpenCTM file (the `ctm` module), told by its header: a mesh compressed losslessly.

use std::fs;
use std::path::Path;

/// A mesh file's triangles: an STL, or an OpenCTM file (told by its header, whatever its extension).
pub fn load(path: &Path) -> Result<Vec<f64>, String> {
    let data = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let parsed = if super::ctm::is_ctm(&data) { super::ctm::parse(&data) } else { parse(&data) };
    parsed.map_err(|e| format!("{}: {e}", path.display()))
}

pub fn parse(data: &[u8]) -> Result<Vec<f64>, String> {
    // A binary STL's size is fixed by its triangle count; an ASCII one starts with "solid" (so may a binary header,
    // which is why the size decides first). Some exporters pad a binary file: one that is not ASCII and holds its
    // triangles is read, the rest ignored.
    let count = (data.len() >= 84)
        .then(|| u32::from_le_bytes([data[80], data[81], data[82], data[83]]) as usize)
        .filter(|&n| n.checked_mul(50).and_then(|b| b.checked_add(84)).is_some());
    if let Some(n) = count.filter(|&n| 84 + 50 * n == data.len()) {
        return binary(data, n);
    }
    let padded = count.filter(|&n| n > 0 && 84 + 50 * n < data.len());
    match std::str::from_utf8(data) {
        // text with facets; a padded binary file whose header starts "solid" and whose bytes happen to be text
        // has none, and is read as binary
        Ok(text) if text.trim_start().starts_with("solid") => match (ascii(text), padded) {
            (Ok(v), Some(n)) if v.is_empty() => binary(data, n),
            (r, _) => r,
        },
        _ => match padded {
            Some(n) => binary(data, n),
            None => Err("neither a binary nor an ASCII STL".into()),
        },
    }
}

fn binary(data: &[u8], n: usize) -> Result<Vec<f64>, String> {
    let mut out = Vec::with_capacity(n * 9);
    for i in 0..n {
        let o = 84 + 50 * i + 12;
        for k in 0..9 {
            let b = &data[o + 4 * k..o + 4 * k + 4];
            out.push(finite(f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64)?);
        }
    }
    Ok(out)
}

fn finite(v: f64) -> Result<f64, String> {
    if v.is_finite() { Ok(v) } else { Err("a vertex coordinate that is not finite".into()) }
}

fn ascii(text: &str) -> Result<Vec<f64>, String> {
    let mut out = Vec::new();
    // vertices in the facet being read (None: between facets)
    let mut corners: Option<usize> = None;
    for line in text.lines() {
        let mut it = line.split_whitespace();
        match it.next() {
            Some("facet") => {
                if corners.is_some() {
                    return Err("a facet without its endfacet".into());
                }
                corners = Some(0);
            }
            Some("endfacet") => {
                if corners != Some(3) {
                    return Err("a facet without exactly 3 vertices".into());
                }
                corners = None;
            }
            Some("vertex") => {
                let Some(c) = corners.as_mut() else {
                    return Err("a vertex outside a facet".into());
                };
                *c += 1;
                for _ in 0..3 {
                    let v: f64 =
                        it.next().ok_or("a vertex with fewer than 3 numbers")?.parse().map_err(|_| "a vertex coordinate that is not a number")?;
                    // stored as float32, as a binary STL (and the studio) would hold it
                    out.push(finite(v as f32 as f64)?);
                }
            }
            _ => {}
        }
    }
    if corners.is_some() {
        return Err("a facet without its endfacet".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::parse;

    fn facet(v: &[&str]) -> String {
        let mut s = String::from("facet normal 0 0 1\nouter loop\n");
        for p in v {
            s += &format!("vertex {p}\n");
        }
        s + "endloop\nendfacet\n"
    }

    #[test]
    fn ascii_facets_need_three_finite_vertices() {
        let ok = format!("solid x\n{}endsolid x\n", facet(&["0 0 0", "1 0 0", "0 1 0"]));
        assert_eq!(parse(ok.as_bytes()).unwrap().len(), 9);
        let two = facet(&["0 0 0", "1 0 0"]);
        let six = format!("solid x\n{two}{two}{two}endsolid x\n");
        assert!(parse(six.as_bytes()).unwrap_err().contains("exactly 3"));
        // a facet left open by the next: not its vertices joined to the next one's
        let open = "facet normal 0 0 1\nouter loop\nvertex 0 0 0\nendloop\n";
        let s = format!("solid x\n{open}{}endsolid x\n", facet(&["0 0 0", "1 0 0", "0 1 0"]));
        assert!(parse(s.as_bytes()).unwrap_err().contains("endfacet"));
        for bad in ["nan 0 0", "inf 0 0"] {
            let s = format!("solid x\n{}endsolid x\n", facet(&[bad, "1 0 0", "0 1 0"]));
            assert!(parse(s.as_bytes()).unwrap_err().contains("not finite"), "{bad}");
        }
    }

    fn binary(tris: &[[f32; 9]]) -> Vec<u8> {
        let mut d = vec![0u8; 80];
        d.extend((tris.len() as u32).to_le_bytes());
        for t in tris {
            d.extend([0u8; 12]);
            t.iter().for_each(|v| d.extend(v.to_le_bytes()));
            d.extend([0u8; 2]);
        }
        d
    }

    #[test]
    fn binary_padded_read_and_non_finite_refused() {
        let t = [0., 0., 0., 1., 0., 0., 0., 1., 0.];
        let mut d = binary(&[t]);
        assert_eq!(parse(&d).unwrap().len(), 9);
        d.extend([0u8; 2]);
        assert_eq!(parse(&d).unwrap().len(), 9, "trailing bytes");
        // its header starting "solid", every byte text (coordinates 0 and 0.5): still binary
        let mut d = binary(&[[0., 0., 0., 0.5, 0., 0., 0., 0.5, 0.]]);
        d[..6].copy_from_slice(b"solid ");
        d[6..80].fill(b' ');
        d.extend([b' '; 2]);
        assert!(std::str::from_utf8(&d).is_ok());
        assert_eq!(parse(&d).unwrap().len(), 9, "a text-looking padded binary file");
        let mut nan = t;
        nan[4] = f32::NAN;
        assert!(parse(&binary(&[nan])).unwrap_err().contains("not finite"));
    }
}
