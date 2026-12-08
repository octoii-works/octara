//! Platform bridge helpers for Cargo build scripts.
//!
//! # Bridge rules
//! - Prefer pure Rust (`objc2`, `windows-sys`, `wayland-client`) whenever a C/ObjC/OS API exists.
//! - Use thin `@_cdecl` Swift static bridges (`AppleSwiftBridge`) or JNI bridges
//!   (`AndroidBridgeSources`) only for platform APIs without a direct C/ObjC entry point.
//! - Every `build.rs` short-circuits immediately on non-target OSes (zero host build overhead).
//! - Cross FFI boundaries with `octara::bridge::Ffi*` (`OctaraBridge.h`) — no per-frame JSON.
//! - Keep 120Hz lists, scrolling, and layout in Rust/GPU; never rebuild `UIHostingController`
//!   or drive Taffy relayout from SwiftUI `GeometryReader` per frame.
//! - Android baseline: API 34+, Vulkan 1.3, `arm64-v8a` primary (16 KB page-aligned),
//!   `x86_64` opt-in for emulators/CI, no 32-bit ABIs. Name any future Compose island crate
//!   `octara-jetpack-compose` (never bare `compose`).

mod android;
mod apple;

pub use android::AndroidBridgeSources;
pub use apple::{AppleSwiftBridge, AppleTargetOs};

/// The C declarations for the value types in `octara::bridge`.
pub const OCTARA_BRIDGE_HEADER: &str = include_str!("../include/OctaraBridge.h");

fn feature_enabled(feature: Option<&str>) -> bool {
    feature.is_none_or(|feature| {
        let name = feature.replace('-', "_").to_uppercase();
        std::env::var_os(format!("CARGO_FEATURE_{name}")).is_some()
    })
}
