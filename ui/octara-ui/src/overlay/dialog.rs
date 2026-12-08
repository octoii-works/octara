//! Styled modal dialogs with Headless focus and dismissal.

use crate::{
    KitLocale, icon_button,
    theme::{
        builder::{Root, impl_styled},
        parts::{SurfaceChrome, surface_chrome},
    },
};
use octara::prelude::*;
pub use octara_headless::overlay::dialog::DialogState;
use octara_headless::{core::close::close_button, overlay::sheet::SheetState};

mod actions;
mod layout;

pub use actions::ModalAction;
pub(super) use layout::PanelLayout;

use self::{
    actions::{ActionSlot, ModalActions, MountedActions},
    layout::{MAX_SHEET_HEIGHT, panel_height},
};

/// Modal dialog builder. Build the content in the dialog's scope to use its close action.
pub struct Dialog {
    root: Root,
    state: DialogState,
    adaptive: bool,
    parts: ModalParts,
}

/// An important message or confirmation presented in a modal dialog.
pub type AlertDialog = Dialog;

/// Creates a centered dialog that dismisses on an outside press by default.
pub fn dialog(state: DialogState) -> Dialog {
    Dialog { root: Root::default(), state, adaptive: false, parts: ModalParts::new(ModalKind::Dialog) }
}

/// Creates an alert dialog that stays open on an outside press by default.
pub fn alert_dialog(state: DialogState) -> AlertDialog {
    Dialog {
        root: Root::default(),
        state: state.alert().dismiss_on_outside_press(false),
        adaptive: false,
        parts: ModalParts::new(ModalKind::Alert),
    }
}

impl_styled!(Dialog);

macro_rules! modal_slots {
    () => {
        pub fn test_id(mut self, id: impl Into<String>) -> Self {
            self.parts.id = id.into();
            self
        }

        pub fn title(mut self, title: impl Into<String>) -> Self {
            self.parts.title = title.into();
            self
        }

        pub fn description(mut self, description: impl Into<String>) -> Self {
            self.parts.description = description.into();
            self
        }

        pub fn content<V: IntoView + 'static>(mut self, mut render: impl FnMut(&mut BuildCx<'_>) -> V + 'static) -> Self {
            self.parts.content = Some(Box::new(move |build| render(build).into_view()));
            self
        }

        /// Adds a secondary action that dismisses this modal.
        pub fn cancel_action(mut self, label: impl Into<String>) -> Self {
            self.parts.actions.cancel = Some(label.into());
            self
        }

        /// Runs the action and dismisses the modal.
        pub fn primary_action(self, label: impl Into<String>, on_tap: impl FnMut(&mut WriteCx<'_>) + 'static) -> Self {
            self.primary_action_config(ModalAction::new(label, on_tap))
        }

        pub fn primary_action_config(mut self, action: ModalAction) -> Self {
            self.parts.actions.primary = Some(action);
            self
        }

        /// Runs the destructive action and dismisses the modal.
        pub fn destructive_action(self, label: impl Into<String>, on_tap: impl FnMut(&mut WriteCx<'_>) + 'static) -> Self {
            self.destructive_action_config(ModalAction::new(label, on_tap))
        }

        pub fn destructive_action_config(mut self, action: ModalAction) -> Self {
            self.parts.actions.destructive = Some(action);
            self
        }

        /// Adds a utility action that leaves the modal open.
        pub fn leading_action(mut self, label: impl Into<String>, on_tap: impl FnMut(&mut WriteCx<'_>) + 'static) -> Self {
            self.parts.actions.leading = Some(ModalAction::new(label, on_tap).closes_on_tap(false));
            self
        }

        /// Adds custom content to the fixed footer below any semantic actions.
        pub fn footer<V: IntoView + 'static>(mut self, mut render: impl FnMut(&mut BuildCx<'_>) -> V + 'static) -> Self {
            self.parts.footer = Some(Box::new(move |build| render(build).into_view()));
            self
        }

        pub fn style_footer(mut self, style: impl FnOnce(StylePatch) -> StylePatch) -> Self {
            self.parts.footer_style = style(self.parts.footer_style);
            self
        }

        /// Overrides the close button policy for this presentation.
        pub fn show_close_button(mut self, enabled: bool) -> Self {
            self.parts.show_close = Some(enabled);
            self
        }

        pub fn style_panel(mut self, style: impl FnOnce(StylePatch) -> StylePatch) -> Self {
            self.parts.panel = style(self.parts.panel);
            self
        }

        pub fn style_header(mut self, style: impl FnOnce(StylePatch) -> StylePatch) -> Self {
            self.parts.header = style(self.parts.header);
            self
        }

        pub fn style_body(mut self, style: impl FnOnce(StylePatch) -> StylePatch) -> Self {
            self.parts.body = style(self.parts.body);
            self
        }

        pub fn style_backdrop(mut self, style: impl FnOnce(StylePatch) -> StylePatch) -> Self {
            self.parts.backdrop = style(self.parts.backdrop);
            self
        }
    };
}

pub(super) use modal_slots;

impl Dialog {
    modal_slots!();

    pub fn dismiss_on_outside_press(mut self, enabled: bool) -> Self {
        self.state = self.state.dismiss_on_outside_press(enabled);
        self
    }

    /// Uses a bottom sheet in compact windows or touch mode.
    pub fn adaptive_sheet(mut self, enabled: bool) -> Self {
        self.adaptive = enabled;
        self
    }

    pub fn build(mut self) -> El {
        let state = self.state;
        self.parts.apply_root(&mut self.root);
        let owner = self.root.apply(portal_owner());
        let mut parts = self.parts;
        owner.child(scoped(move |build| {
            let actions = parts.mount_actions(build);
            if !self.adaptive || parts.kind == ModalKind::Alert {
                return state.root(portal_owner(), move |build| {
                    parts.render(build, state, PanelLayout::Centered, &actions, |header| header, |panel| state.panel(panel))
                });
            }
            let viewport = build.viewport();
            let env = build.env();
            let bottom = build.memo(move |read| {
                cfg!(any(target_os = "ios", target_os = "android"))
                    || read.get(env.input_mode) == InputMode::Touch
                    || read.get(env.size_class) == SizeClass::Compact
            });
            let layout = PanelLayout::Adaptive(bottom);
            let geometry = build.signal(None::<LayoutBox>);
            let travel = build.memo(move |read| {
                let available = panel_height(&read.get(viewport)) * MAX_SHEET_HEIGHT;
                read.get(geometry).map_or(available, |bounds| bounds.rect.h).max(1.0)
            });
            let sheet = SheetState::adaptive(build, state, bottom, travel);
            sheet.root(portal_owner(), move |build| {
                parts.render(
                    build,
                    state,
                    layout,
                    &actions,
                    |header| sheet.drag_handle(header),
                    |panel| sheet.panel(panel.observe_geometry(geometry)),
                )
            })
        }))
    }
}

impl IntoView for Dialog {
    fn into_view(self) -> View {
        self.build().into_view()
    }
}

pub(super) fn portal_owner() -> El {
    hstack().position(Position::Absolute).size(0.0)
}

pub(super) type Content = Box<dyn FnMut(&mut BuildCx<'_>) -> View>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ModalKind {
    Dialog,
    Alert,
    Sheet,
}

pub(super) struct ModalParts {
    kind: ModalKind,
    pub(super) id: String,
    pub(super) title: String,
    pub(super) description: String,
    pub(super) content: Option<Content>,
    pub(super) actions: ModalActions,
    pub(super) footer: Option<Content>,
    pub(super) footer_style: StylePatch,
    pub(super) show_close: Option<bool>,
    root_style: StylePatch,
    pub(super) panel: StylePatch,
    pub(super) header: StylePatch,
    pub(super) body: StylePatch,
    pub(super) backdrop: StylePatch,
}

impl ModalParts {
    pub(super) fn new(kind: ModalKind) -> Self {
        let (id, title) = match kind {
            ModalKind::Dialog => ("dialog", "Dialog"),
            ModalKind::Alert => ("alert-dialog", "Alert"),
            ModalKind::Sheet => ("sheet", "Sheet"),
        };
        Self {
            kind,
            id: id.into(),
            title: title.into(),
            description: String::new(),
            content: None,
            actions: ModalActions::default(),
            footer: None,
            footer_style: StylePatch::default(),
            show_close: None,
            root_style: StylePatch::default(),
            panel: StylePatch::default(),
            header: StylePatch::default(),
            body: StylePatch::default(),
            backdrop: StylePatch::default(),
        }
    }

    pub(super) fn apply_root(&mut self, root: &mut Root) {
        self.root_style = root.take_style();
    }

    pub(super) fn mount_actions(&mut self, build: &mut BuildCx<'_>) -> MountedActions {
        std::mem::take(&mut self.actions).mount(build)
    }

    fn inset(&self) -> Length {
        spacing_steps(if self.kind == ModalKind::Alert { 6.0 } else { 5.0 })
    }

    fn render_header(&self, build: &BuildCx<'_>, state: DialogState, layout: PanelLayout, actions: &MountedActions) -> El {
        let id = &self.id;
        let inset = self.inset();
        let alert = self.kind == ModalKind::Alert;
        let show_close = self.show_close.unwrap_or(!alert && !actions.has_confirmation() && self.footer.is_none());
        let title = state.title(
            text(self.title.clone()).test_id(format!("{id}-title")).level(2).grow(1.0).min_width(0).font_weight(600).style_with(
                move |read, style| {
                    if layout.is_bottom(read) {
                        style.grow(2.0).basis(0.0).text_align(TextAlign::Center)
                    } else if alert {
                        style.text_align(TextAlign::Center)
                    } else {
                        style
                    }
                },
            ),
        );
        let header = vstack()
            .fill_width()
            .min_width(0)
            .shrink(0.0)
            .align(Align::Center)
            .spacing(spacing_steps(2.0))
            .padding(Edges::horizontal(inset))
            .padding(Edges::top(inset))
            .padding(Edges::bottom(spacing_steps(3.5)));
        let header = if matches!(layout, PanelLayout::Centered) {
            header
        } else {
            header
                .test_id(format!("{id}-handle"))
                .style_with(move |read, style| {
                    if matches!(layout, PanelLayout::Side(..)) || layout.is_bottom(read) {
                        style.style(StyleProp::Cursor(CursorStyle::OpenHand)).style(StyleProp::UserSelect(UserSelect::None))
                    } else {
                        style
                    }
                })
                .child(
                    hstack()
                        .width(spacing_steps(9.0))
                        .height(spacing_steps(1.0))
                        .corner_radius(CornerRadius::Full)
                        .background(ColorToken::LabelTertiary)
                        .pointer_events_none()
                        .decorative()
                        .visible_when(move |read: &mut ReadCx<'_>| layout.is_bottom(read)),
                )
        };
        let close = show_close.then(|| {
            close_button(
                icon_button(crate::UiGlyph::Close.resolve(build))
                    .label(KitLocale::get(build).close)
                    .shape(Shape::Circle)
                    .background(ColorToken::Fill)
                    .build(),
            )
            .test_id(format!("{id}-close"))
        });

        let header_slot = || hstack().min_width(0).grow(1.0).basis(0.0).align(Align::Center);
        let leading = header_slot().visible_when(move |read: &mut ReadCx<'_>| layout.is_bottom(read)).child({
            let actions = actions.clone();
            let id = id.clone();
            layout.actions(true, move || hstack().min_width(0).child(actions.render(&id, ActionSlot::Cancel, false, true)))
        });
        let trailing_action = {
            let actions = actions.clone();
            let id = id.clone();
            layout.actions(true, move || hstack().min_width(0).child(actions.render(&id, actions.compact_trailing(), false, true)))
        };
        let trailing = header_slot()
            .distribute(Distribute::End)
            .spacing(spacing_steps(1.0))
            .style_with(move |read, style| if layout.is_bottom(read) { style } else { style.grow(0.0).basis(Length::Auto) })
            .child(trailing_action)
            .child(close);
        header.style_patch(&self.header).child(hstack().fill_width().align(Align::Center).child(leading).child(title).child(trailing))
    }

    fn render_footer(&mut self, build: &mut BuildCx<'_>, layout: PanelLayout, actions: &MountedActions) -> Option<El> {
        let alert = self.kind == ModalKind::Alert;
        let custom = self.footer.as_mut().map(|render| render(build));
        let desktop = (actions.has_confirmation() || actions.leading.is_some())
            .then(|| {
                let actions = actions.clone();
                let id = self.id.clone();
                layout.actions(false, move || actions.footer_row(&id, alert))
            })
            .flatten();
        let compact = (actions.leading.is_some() || (actions.primary.is_some() && actions.destructive.is_some()))
            .then(|| {
                let actions = actions.clone();
                let id = self.id.clone();
                layout.actions(true, move || actions.compact_footer_row(&id))
            })
            .flatten();
        if desktop.is_none() && compact.is_none() && custom.is_none() {
            return None;
        }
        let inset = self.inset();
        let footer = vstack()
            .test_id(format!("{}-footer", self.id))
            .fill_width()
            .min_width(0)
            .shrink(0.0)
            .child((!alert).then(divider))
            .child(
                vstack()
                    .spacing(spacing_steps(2.0))
                    .padding(Edges::horizontal(inset))
                    .padding(Edges::top(if alert { 0.0.into() } else { spacing_steps(3.0) }))
                    .padding(Edges::bottom(inset))
                    .child(desktop)
                    .child(compact)
                    .child(custom),
            )
            .style_patch(&self.footer_style);
        if self.footer.is_some() || actions.leading.is_some() || (actions.primary.is_some() && actions.destructive.is_some()) {
            Some(footer)
        } else {
            Some(footer.visible_when(move |read: &mut ReadCx<'_>| !layout.is_bottom(read)))
        }
    }

    pub(super) fn render(
        &mut self,
        build: &mut BuildCx<'_>,
        state: DialogState,
        layout: PanelLayout,
        actions: &MountedActions,
        bind_header: impl FnOnce(El) -> El,
        bind_panel: impl FnOnce(El) -> El,
    ) -> El {
        let viewport = build.viewport();
        let id = self.id.clone();
        let inset = self.inset();
        let alert = self.kind == ModalKind::Alert;
        let header = bind_header(self.render_header(build, state, layout, actions));
        let helper = (!self.description.trim().is_empty()).then(|| {
            state.description(
                text(self.description.clone())
                    .test_id(format!("{id}-description"))
                    .font(Font::Subheadline)
                    .foreground(ColorToken::LabelSecondary)
                    .text_align(if alert { TextAlign::Center } else { TextAlign::Start }),
            )
        });
        let body = vstack()
            .test_id(format!("{id}-body"))
            .fill_width()
            .min_width(0)
            .min_height(0)
            .grow(1.0)
            .scroll(octara::Axis::Vertical)
            .spacing(spacing_steps(4.0))
            .padding(octara::Edges::horizontal(inset))
            .padding(octara::Edges::bottom(inset))
            .style_patch(&self.body)
            .children(helper)
            .children(self.content.as_mut().map(|render| render(build)));
        let footer = self.render_footer(build, layout, actions);
        let panel = surface_chrome(vstack(), SurfaceChrome::Glass, Elevation::Modal)
            .corner_radius(if alert { RadiusToken::Presentation } else { RadiusToken::Large })
            .test_id(id.clone())
            .padding(0)
            .min_width(0)
            .animation(Animation::snappy())
            .foreground(ColorToken::Label)
            .child(header)
            .child(body)
            .child(footer);
        let panel = if alert && actions.cancel.is_none() && actions.destructive.is_some() {
            panel.focusable().tab_index(-1).autofocus()
        } else {
            panel
        };
        let panel = layout.panel(panel, self.kind, viewport).style_patch(&self.root_style).style_patch(&self.panel);
        let backdrop = state.backdrop(
            hstack()
                .test_id(format!("{id}-scrim"))
                .position(Position::Absolute)
                .inset(0)
                .size(fraction(1.0))
                .background(Color::BLACK.multiply_alpha(0.35))
                .animation(Animation::snappy())
                .transition(Transition::asymmetric(
                    TransitionPhase::new(Animation::fade(0.18), 1.0, TransitionOffset::None),
                    TransitionPhase::new(Animation::fade(0.18), 1.0, TransitionOffset::None),
                ))
                .style_patch(&self.backdrop),
        );
        let frame = vstack()
            .position(Position::Absolute)
            .inset(0)
            .size(fraction(1.0))
            .align(octara::Align::Center)
            .distribute(octara::Distribute::Center)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);
        layout.frame(frame, viewport).child(backdrop).child(bind_panel(panel))
    }
}
