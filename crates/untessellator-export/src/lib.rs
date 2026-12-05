//! Untessellator's file formats around the math of untessellator-core: STL and OpenCTM in (`stl`, `ctm`); out, the painted part as a
//! JSON report, a GLB and a self-contained HTML viewer (`report`), and the solid as STEP AP214 (`step`).
#![forbid(unsafe_code)]

pub mod ctm;
pub mod report;
pub mod scaffold_viewer;
pub mod step;
pub mod stl;
