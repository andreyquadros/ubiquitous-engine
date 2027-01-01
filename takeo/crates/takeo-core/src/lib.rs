//! Takeo's document model and all the decisions that need no operating system: timeline maths, automatic
//! edit, captions, camera path and scene evaluation.

pub mod autoedit;
pub mod captions;
pub mod demo;
mod figure;
pub mod geom;
pub mod icons;
pub mod ink;
pub mod model;
pub mod motion;
pub mod ops;
mod runs;
pub mod scene;
pub mod telemetry;
pub mod time;
pub mod timeline;

/// Name shown to people. The machine names (`takeo`, `.takeo`) are spelled out where they are used.
pub const APP_NAME: &str = "Takeo";
