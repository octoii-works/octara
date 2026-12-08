//! Commands and replies exchanged between Octara and a window host.

pub mod capabilities;

use crate::model::interaction::input::{Chord, DroppedFile, PasteEvent};
use crate::model::interaction::semantic::SemanticAction;
use crate::model::scene::geometry::{Size, SurfaceViewport, Vec2};
use crate::model::scene::identity::{ExitTicket, SurfaceId, TargetGuard};
use crate::model::surface::menu::Menu;
use crate::model::surface::native::{NativeMeasureTicket, TypedNativeCommand};
use crate::model::surface::surface::{ChromeAction, StatusBarStyle, SurfaceChrome, SurfaceChromeMetrics, WindowMaterial};
use crate::model::surface::surface::{SurfaceGeometry, SurfaceGeometryRequest, SystemPreferences, UserAttention, WindowLevel};
use crate::model::theme::ColorScheme;
use capabilities::{HostCapabilities, HostControlMetrics};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug)]
pub enum HostCommand {
    OpenSurface(SurfaceId),
    CloseSurface(SurfaceId),
    UpdateSurfaceChrome(SurfaceChromeUpdate),
    CommitSurfaceFrame { window: SurfaceId, command: TypedNativeCommand },
    RequestAttention { window: Option<SurfaceId>, attention: UserAttention },
}

#[derive(Debug)]
pub enum SurfaceChromeUpdate {
    Presentation {
        window: SurfaceId,
        title: Arc<str>,
        color_scheme: ColorScheme,
        material: WindowMaterial,
        status_bar: StatusBarStyle,
        level: WindowLevel,
    },
    Controls {
        window: SurfaceId,
        chrome: Box<SurfaceChrome>,
    },
    Geometry {
        window: SurfaceId,
        geometry: SurfaceGeometryRequest,
    },
    Menus(Vec<Menu>),
    AppBadge(Option<Arc<str>>),
}

/// Window notifications and replies to requests, already associated with a receiving window.
///
/// `FilesDropped` targets the guarded node that registered a file-drop handler.
/// `Paste` offers clipboard data to the current focus and its logical ancestors.
/// `LiveResize` carries a viewport sample during a native drag or its final size.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostReply {
    ViewportChanged(SurfaceViewport),
    LiveResize { viewport: SurfaceViewport, active: bool },
    ChromeChanged(SurfaceChromeMetrics),
    ChromeAction { window: SurfaceId, action: ChromeAction },
    GeometryChanged(SurfaceGeometry),
    SystemPreferencesChanged(SystemPreferences),
    CapabilitiesChanged { capabilities: HostCapabilities, metrics: HostControlMetrics },
    CloseRequested,
    FocusChanged { target: Option<TargetGuard>, visible: bool },
    DocumentSelection { selection: Option<(TargetGuard, [crate::model::interaction::state::TextPosition; 2])> },
    ScrollChanged { target: TargetGuard, offset: Vec2, at_end: bool },
    FilesDropped { target: TargetGuard, files: Vec<DroppedFile> },
    Paste(PasteEvent),
    MenuCommand { name: String, chord: Option<Chord> },
    NativeLive { target: TargetGuard, live: bool },
    NativeMeasurement { ticket: NativeMeasureTicket, size: Size },
    ExitFinished(ExitTicket),
    SemanticAction { target: TargetGuard, action: SemanticAction },
    ContextMenuRequested { target: TargetGuard },
    ActivateRequested { target: TargetGuard },
}
