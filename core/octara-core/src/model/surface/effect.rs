//! Built-in calls implemented by the platform host through the module bus.

use super::clipboard::{ClipboardItem, ClipboardKinds};
mod service;

use super::modal::{ModalRequest, ModalResult};
use super::module::CallTicket;
use crate::model::interaction::input::{DragItem, PointerId};
use crate::model::scene::geometry::Rect;
use crate::model::scene::identity::SurfaceId;
use serde::{Deserialize, Serialize};
pub use service::{HostError, HostOutcome, PlatformService};

/// A live surface and an optional rectangle in its logical coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SurfaceAnchor {
    pub surface: SurfaceId,
    pub rect: Option<Rect>,
}

#[derive(Clone, Debug)]
pub enum HostEffect {
    Invoke { anchor: SurfaceAnchor, ticket: CallTicket, operation: HostOperation },
    Cancel { anchor: SurfaceAnchor, ticket: CallTicket },
}

#[derive(Clone, Debug)]
pub enum HostOperation {
    Service(PlatformService),
    Modal(ModalRequest),
    TextActions(TextActions),
    System(SurfaceAction),
}

#[derive(Debug)]
pub enum HostEffectResult {
    Service(HostOutcome),
    Modal(ModalResult),
    TextActions(Option<TextAction>),
    System,
}

#[derive(Clone, Debug)]
pub struct ReadClipboard {
    pub accept: ClipboardKinds,
}

#[derive(Clone)]
pub struct WriteClipboard {
    pub items: Vec<ClipboardItem>,
}

#[derive(Clone, Debug)]
pub struct PresentModal {
    pub anchor: SurfaceAnchor,
    pub modal: ModalRequest,
}

#[derive(Clone, octara_macros::HostEffect)]
#[octara_effect(
    crate = crate::model::surface::module,
    module = "octara.text_actions",
    method = "present",
    output = Option<TextAction>,
    anchor = "anchor",
    execution = "main",
    sensitive = true,
)]
pub struct TextActions {
    pub anchor: SurfaceAnchor,
    pub selection: String,
    pub actions: Vec<TextAction>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAction {
    Copy,
    Cut,
    Paste,
    SelectAll,
    LookUp,
    Translate,
    Speak,
}

impl From<HostOutcome> for HostEffectResult {
    fn from(value: HostOutcome) -> Self {
        Self::Service(value)
    }
}

impl From<ModalResult> for HostEffectResult {
    fn from(value: ModalResult) -> Self {
        Self::Modal(value)
    }
}

impl std::fmt::Debug for TextActions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextActions").field("anchor", &self.anchor).field("actions", &self.actions).finish_non_exhaustive()
    }
}

#[doc(hidden)]
#[derive(Clone, Debug)]
pub enum SurfaceAction {
    Focus,
    Minimize,
    ToggleMaximize,
    StartWindowDrag,
    StartDragOut { contact: Option<PointerId>, items: Vec<DragItem> },
    OpenUrl(String),
}
