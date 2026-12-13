//! Untessellator's file formats around the math of untessellator-core: STL and OpenCTM in (`stl`, `ctm`); out, the painted part as a
//! JSON report and a GLB (`report`), and the solid as STEP AP214 (`step`).
#![forbid(unsafe_code)]

pub mod ctm;
pub mod report;
pub mod step;
pub mod stl;
