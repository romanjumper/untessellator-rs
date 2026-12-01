//! Untessellator's geometry in Rust, math only (no files, no processes): auto-paint a triangle mesh into face groups,
//! fit each group an analytic surface (plane, cylinder, cone, sphere, torus) or a freeform one, and rebuild the part
//! as a solid. A port of the studio's JavaScript (js/meshCore.js, js/gaussMap.js, js/regionGrow.js, js/autoPaint.js,
//! js/paintCore.js) without its learned models.
//!
//! It never panics on purpose: no unwrap, expect, panic, assert or unreachable outside the tests; what can fail
//! returns its error to the caller (`Mesh::new`, `brep::build`, `Mesh::set_tolerance`). `ci/check.sh` enforces it
//! with these lints.
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::manual_assert,
        clippy::unwrap_in_result,
        clippy::get_unwrap
    )
)]

pub mod brep;
pub mod deviation;
pub mod fit;
pub mod freeform;
pub mod geom;
pub mod grow;
pub mod mesh;
pub mod paint;
mod par;
pub mod refine;
pub mod smooth;
pub mod supergroup;
pub mod surface;
pub mod validate;
