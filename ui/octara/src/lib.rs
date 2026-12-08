//! Author views and applications using explicit reactive capabilities.

extern crate self as octara;

mod app;
mod authoring;
#[doc(hidden)]
pub mod component_search {
    pub use octara_core::kernel::{BitPattern, BitSearchIndex};
}
pub mod declarative;
#[doc(hidden)]
pub mod native_controls;
#[cfg(any(feature = "preset-mobile", feature = "preset-web-lite", feature = "preset-tui", feature = "preset-dst"))]
pub mod preset;
mod router;
pub mod module {
    //! Explicit application modules and platform view extension points.
    pub use octara_core::model::scene::identity::NativeId;
    pub use octara_core::model::surface::native::{
        NamedSlot, NamedSlots, NativeAccessibility, NativeChange, NativeControlCommon, NativeMeasureRequest, NativeModifier,
        NativePlacement, NativeProps, NativeSlot, PropsDiff, TypedNativeCommand, TypedNativeEvent, TypedNativeProps,
    };
    pub use octara_core::runtime::module::*;
    pub use octara_macros::{HostEffect, NativeProps};
}
pub mod tui;
pub mod view;

pub use app::{App, AppDefinition, PreparedApp, Surface, SurfaceActions, SurfaceDefinition};
pub use octara_core::model;
pub use octara_core::model::inspect::diagnostics;
pub use octara_core::model::surface::bridge;
pub use octara_core::{runtime, tree};
pub use octara_macros::HostEffect;
pub use router::{RouteCodec, Router};
pub use view::*;

pub use authoring::*;
pub use octara_core::model::inspect::capture::{CaptureSource, FrameReceipt, PaintFallback, PaintOutcome, PaintSample, Picture};
pub use octara_core::model::inspect::memory::{CacheBudget, CachePriority, CacheTrim, ManagedCache, MemoryPressure};
pub use octara_core::model::inspect::privacy::{Redacted, SensitiveCx};
pub use octara_core::model::interaction::input::{
    BackPhase, ContactTarget, EditorEvent, GestureEvent, GesturePhase, InteractionEvent, PointerId, PointerKind, WheelPhase,
};
pub use octara_core::model::scene::identity::{EditorSessionId, TargetGuard};
pub use octara_core::model::scene::text::{AtomicRange, CommitKind, TextEdit};
pub use octara_core::model::surface::host::{HostCommand, HostReply};
pub use octara_core::runtime::cycle::{AppError, CycleReceipt};
pub use octara_core::runtime::media::{
    CancellationToken, LoadedMedia, MediaFuture, MediaLoader, MediaProgress, MediaRequest, VideoAdapter,
};
pub use octara_core::runtime::{AppRuntime, CommitOutput, HostEngine, Input, ProjectError, ProjectFeedback, SurfaceRuntime};
pub use octara_core::tree::{
    NodeId, Tree, TreeDelta,
    editor::{EditorBackend, EditorRichText, EditorRope, EditorSession, EditorState},
};

/// Imports for authoring views with Octara.
pub mod prelude {
    pub use crate::authoring::*;
    pub use crate::view::*;
    pub use crate::{
        App, AppDefinition, AppError, AtomicRange, EditorBackend, EditorRichText, EditorRope, EditorState, GestureEvent, GesturePhase,
        RouteCodec, Router, Store, Surface, SurfaceActions, SurfaceDefinition, ui,
    };
}
