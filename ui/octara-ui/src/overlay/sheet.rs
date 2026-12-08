//! Modal sheets attached to the bottom, leading, or trailing window edge.

use crate::theme::builder::{Root, impl_styled};
use octara::prelude::*;
pub use octara_headless::{overlay::sheet::SheetEdge, overlay::sheet::SheetState};

use super::dialog::{DialogState, ModalAction, ModalKind, ModalParts, PanelLayout, modal_slots, portal_owner};

/// An edge-attached modal with swipe-to-dismiss behavior.
pub struct Sheet {
    root: Root,
    state: SheetState,
    extent: Length,
    geometry: Option<Signal<Option<LayoutBox>>>,
    parts: ModalParts,
}

pub fn sheet(state: SheetState) -> Sheet {
    let extent = match state.edge() {
        SheetEdge::Bottom => Length::Auto,
        SheetEdge::Leading | SheetEdge::Trailing => 320.into(),
    };
    Sheet { root: Root::default(), state, extent, geometry: None, parts: ModalParts::new(ModalKind::Sheet) }
}

impl_styled!(Sheet);

impl Sheet {
    modal_slots!();

    pub(super) fn attached(build: &mut BuildCx<'_>, open: Binding<bool>, edge: SheetEdge) -> Self {
        let geometry = build.signal(None::<LayoutBox>);
        let travel = build.memo(move |read| {
            read.get(geometry)
                .map_or(320.0, |bounds| match edge {
                    SheetEdge::Bottom => bounds.rect.h,
                    SheetEdge::Leading | SheetEdge::Trailing => bounds.rect.w,
                })
                .max(1.0)
        });
        let mut sheet = sheet(SheetState::track_travel(build, DialogState::controlled(open), edge, travel));
        sheet.geometry = Some(geometry);
        sheet
    }

    /// Sets the sheet's size along its direction of travel.
    pub fn extent(mut self, extent: impl Into<Length>) -> Self {
        self.extent = extent.into();
        self
    }

    pub fn dismiss_on_outside_press(mut self, enabled: bool) -> Self {
        self.state = self.state.dismiss_on_outside_press(enabled);
        self
    }

    pub fn build(self) -> El {
        let Self { mut root, state, extent, geometry, mut parts } = self;
        let layout = match state.edge() {
            SheetEdge::Bottom => PanelLayout::Bottom(extent),
            edge => PanelLayout::Side(edge, extent),
        };
        parts.apply_root(&mut root);
        root.apply(portal_owner()).child(scoped(move |build| {
            let actions = parts.mount_actions(build);
            state.root(portal_owner(), move |build| {
                parts.render(
                    build,
                    state.dialog(),
                    layout,
                    &actions,
                    |header| state.drag_handle(header),
                    |panel| {
                        state.panel(match geometry {
                            Some(geometry) => panel.observe_geometry(geometry),
                            None => panel,
                        })
                    },
                )
            })
        }))
    }
}

impl IntoView for Sheet {
    fn into_view(self) -> View {
        self.build().into_view()
    }
}
