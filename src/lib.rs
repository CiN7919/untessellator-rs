//! untessellator: the command-line tools' crate, and one dependency for all of Untessellator in Rust. Its modules are
//! the other crates':
//! - untessellator-core, math only: [`mesh`], [`paint`], [`fit`], [`surface`], [`freeform`], [`brep`], ...
//! - untessellator-export, the file formats: [`stl`] and [`ctm`] in; out [`export`] (report JSON, GLB, viewer HTML) and [`step`]
//!   (the solid as STEP)
//! - untessellator-solidcraft: [`solidcraft`], building a STEP solid in SolidCraft

pub use untessellator_core::*;
pub use untessellator_export::ctm;
pub use untessellator_export::report as export;
pub use untessellator_export::scaffold_viewer;
pub use untessellator_export::step;
pub use untessellator_export::stl;
pub use untessellator_solidcraft as solidcraft;
