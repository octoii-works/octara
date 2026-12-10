//! Platform bridge helpers for Cargo build scripts.
//!
//! # Bridge rules
//! - Prefer pure Rust (`objc2`, `windows-sys`, `wayland-client`) whenever a C/ObjC/OS API exists.
//! - Use thin `@_cdecl` Swift static bridges (`AppleSwiftBridge`) only for macOS APIs without a
//!   direct C/ObjC entry point.
//! - Every `build.rs` short-circuits immediately on non-target OSes (zero host build overhead).
//! - Cross FFI boundaries with `octara::bridge::Ffi*` (`OctaraBridge.h`) — no per-frame JSON.
//! - Keep 120Hz lists, scrolling, and layout in Rust/GPU; never rebuild `NSHostingController`
//!   or drive Taffy relayout from SwiftUI `GeometryReader` per frame.

mod apple;

pub use apple::AppleSwiftBridge;

/// The C declarations for the value types in `octara::bridge`.
pub const OCTARA_BRIDGE_HEADER: &str = include_str!("../include/OctaraBridge.h");

fn feature_enabled(feature: Option<&str>) -> bool {
    feature.is_none_or(|feature| {
        let name = feature.replace('-', "_").to_uppercase();
        std::env::var_os(format!("CARGO_FEATURE_{name}")).is_some()
    })
}
