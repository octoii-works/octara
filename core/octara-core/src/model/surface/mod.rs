//! Presentation surfaces and platform protocols.

pub mod bridge;
pub mod clipboard;
pub mod effect;
pub mod frame_pacing;
pub mod host;
pub mod material;
pub mod menu;
pub mod modal;
pub mod module;
pub mod native;
pub mod print;
pub mod resource;
#[allow(clippy::module_inception, reason = "canonical surface model path")]
pub mod surface;
pub mod system;
pub mod terminal;
pub mod transition;
