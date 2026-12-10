//! Untessellator's painting for the browser: the core and export crates built for WebAssembly (wasm32-unknown-unknown),
//! called from web/worker.js. The same steps as the command line's: the mesh read (STL or OpenCTM), its tolerances
//! read from its bends where none is given, the tolerance game, the painting, the measurements, and the report (JSON)
//! and the painted mesh (glTF binary) the page draws.
//!
//! Exported by name, with plain numbers only, so no glue is needed: the page asks for an input buffer
//! (`input(len)`: where to write the file's bytes in the module's memory), writes the file there, calls
//! `paint(tol, face)`, then reads each output by its pointer and length (`glb_ptr`/`glb_len`, `report_ptr`/
//! `report_len`, `info_ptr`/`info_len`). Every buffer stays where it is until the next call that changes it.
#![deny(unsafe_code)]

use std::sync::{Mutex, MutexGuard, PoisonError};
use untessellator_core::{bends, measurements, mesh::Mesh, painting, scaffold::Trace, watch::Watch};
use untessellator_export::{ctm, report, stl};

/// The buffers the page reads and writes.
struct State {
    input: Vec<u8>,
    glb: Vec<u8>,
    report: Vec<u8>,
    info: Vec<u8>,
}

static STATE: Mutex<State> = Mutex::new(State { input: Vec::new(), glb: Vec::new(), report: Vec::new(), info: Vec::new() });

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A buffer of `len` bytes for the input file: its address in the module's memory (the page writes the file there).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn input(len: usize) -> usize {
    let mut st = state();
    st.input = vec![0; len];
    st.input.as_mut_ptr() as usize
}

/// Paints the input: `tol` the point tolerance (mm; 0 or less: read from the mesh's bends, then the tolerance game),
/// `face` the face tolerance (mm; 0 or less: each chord's own sag, at least the floor read from the bends). 0 when
/// painted (glb, report and info set), 1 on an error (info: {"error": ...}).
#[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
#[unsafe(no_mangle)]
pub extern "C" fn paint(tol: f64, face: f64) -> u32 {
    let given = |x: f64| (x.is_finite() && x > 0.0).then_some(x);
    let data = std::mem::take(&mut state().input);
    let out = run(&data, given(tol), given(face));
    let mut st = state();
    match out {
        Ok((glb, report, info)) => {
            st.glb = glb;
            st.report = report.into_bytes();
            st.info = info.into_bytes();
            0
        }
        Err(e) => {
            st.glb = Vec::new();
            st.report = Vec::new();
            st.info = format!("{{\"error\":\"{}\"}}", esc(&e)).into_bytes();
            1
        }
    }
}

macro_rules! getters {
    ($($ptr:ident, $len:ident, $field:ident;)*) => {$(
        #[doc = concat!("The address of the last painting's ", stringify!($field), ".")]
        #[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $ptr() -> usize {
            state().$field.as_ptr() as usize
        }
        #[doc = concat!("The length (bytes) of the last painting's ", stringify!($field), ".")]
        #[allow(unsafe_code, reason = "exported to JavaScript by name; no unsafe operation")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $len() -> usize {
            state().$field.len()
        }
    )*};
}
getters! {
    glb_ptr, glb_len, glb;
    report_ptr, report_len, report;
    info_ptr, info_len, info;
}

/// The command line's steps on the file's bytes: the glTF binary, the report and the tolerances used (JSON).
pub fn run(data: &[u8], tol: Option<f64>, face: Option<f64>) -> Result<(Vec<u8>, String, String), String> {
    let positions = if ctm::is_ctm(data) { ctm::parse(data)? } else { stl::parse(data)? };
    if positions.is_empty() {
        return Err("no facets in the file".into());
    }
    let watch = Watch::none();
    let mut mesh = Mesh::new_watched(positions, &watch).map_err(|e| e.to_string())?;
    let mut settings = painting::Settings { face_tol: face, ..painting::Settings::default() };
    if let Some(t) = tol {
        mesh.set_tolerance(t)?;
    }
    // the tolerances the caller gave none of, from the mesh's bends: the point tolerance and the face tolerance's floor
    let mut from_bends = false;
    if tol.is_none() || face.is_none() {
        let (_, both) = bends::auto_tolerances(&mesh, &watch).map_err(|e| e.to_string())?;
        if let Some((point, floor)) = both {
            from_bends = true;
            if tol.is_none() {
                mesh.set_tolerance(point)?;
            }
            if face.is_none() {
                settings.face_floor = Some(floor.max(mesh.exact()));
            }
        }
    }
    // then the tolerance game, unless the point tolerance was given
    if tol.is_none() {
        painting::calibrate(&mut mesh, true, &mut settings, &watch).map_err(|e| e.to_string())?;
    }
    let regions = painting::surfaces_set(&mesh, &watch, &settings, &Trace::off()).map_err(|e| e.to_string())?;
    let painted = painting::painted(&mesh, &regions, &watch).map_err(|e| e.to_string())?;
    let dev = measurements::measure(&mesh, &painted, &watch);
    // no clock here: the page times the painting
    let report = report::report_json("part", &mesh, &painted, &dev, 0.0, watch.peak(), watch.quota());
    let glb = report::glb(&mesh, &painted, &dev);
    let num = |x: Option<f64>| x.filter(|v| v.is_finite()).map_or("null".to_string(), |v| format!("{v:e}"));
    let info = format!(
        "{{\"triangles\":{},\"diagonal\":{},\"tol\":{},\"tolRel\":{},\"tolGiven\":{},\"faceTol\":{},\"faceFloor\":{},\"fromBends\":{}}}",
        mesh.count,
        num(Some(mesh.diagonal)),
        num(Some(mesh.exact())),
        num(Some(mesh.on_rel)),
        tol.is_some(),
        num(settings.face_tol),
        num(settings.face_floor),
        from_bends
    );
    Ok((glb, report, info))
}

/// `s` as a JSON string's contents.
fn esc(s: &str) -> String {
    s.chars()
        .flat_map(|c| match c {
            '"' => "\\\"".chars().collect::<Vec<_>>(),
            '\\' => "\\\\".chars().collect(),
            c if (c as u32) < 0x20 => format!("\\u{:04x}", c as u32).chars().collect(),
            c => vec![c],
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn paints_the_sample_bracket() {
        let data = include_bytes!("../../../testdata/SampleBracket.stl");
        let (glb, report, info) = super::run(data, None, None).expect("painted");
        assert_eq!(&glb[..4], b"glTF");
        assert!(report.contains("\"groups\""));
        assert!(info.contains("\"tol\""));
    }

    #[test]
    fn a_broken_file_is_an_error() {
        assert!(super::run(b"solid nothing", None, None).is_err());
    }
}
