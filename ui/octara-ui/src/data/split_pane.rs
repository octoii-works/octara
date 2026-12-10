//! Two resizable panes with an accessible divider and collapse controls.

use crate::UiGlyph;
use crate::{
    KitLocale,
    action::button::{ButtonVariant, ControlSize},
    theme::{
        builder::{Root, impl_styled},
        parts::button_part,
    },
};
use octara::prelude::*;
use octara_headless::{data::split_pane::Pane, data::split_pane::SplitPaneState};

/// The initial pane shown when the split enters a compact size class.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AdaptiveCollapse {
    #[default]
    Primary,
    Secondary,
}

impl AdaptiveCollapse {
    fn initial(self) -> Pane {
        match self {
            Self::Primary => Pane::Primary,
            Self::Secondary => Pane::Secondary,
        }
    }
}

/// A resizable pair of panes controlled by a headless split state.
#[must_use]
pub struct SplitPane {
    root: Root,
    state: SplitPaneState,
    id: Option<String>,
    primary: Option<View>,
    secondary: Option<View>,
    primary_style: StylePatch,
    secondary_style: StylePatch,
    divider_style: StylePatch,
    adaptive_collapse: Option<AdaptiveCollapse>,
    collapse_buttons: bool,
}

/// Creates a split pane with caller-supplied primary and secondary content.
pub fn split_pane(state: SplitPaneState) -> SplitPane {
    SplitPane {
        root: Root::default(),
        state,
        id: None,
        primary: None,
        secondary: None,
        primary_style: StylePatch::default(),
        secondary_style: StylePatch::default(),
        divider_style: StylePatch::default(),
        adaptive_collapse: None,
        collapse_buttons: false,
    }
}

impl_styled!(SplitPane);

impl SplitPane {
    /// Names the root and its divider and collapse controls for testing.
    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn primary(mut self, primary: impl IntoView) -> Self {
        self.primary = Some(primary.into_view());
        self
    }

    pub fn secondary(mut self, secondary: impl IntoView) -> Self {
        self.secondary = Some(secondary.into_view());
        self
    }

    /// Shows one retained pane at a time in the compact horizontal size class.
    pub fn adaptive_collapse(mut self, collapse: AdaptiveCollapse) -> Self {
        self.adaptive_collapse = Some(collapse);
        self
    }

    /// Shows dedicated collapse buttons at the ends of the divider.
    pub fn collapse_buttons(mut self, enabled: bool) -> Self {
        self.collapse_buttons = enabled;
        self
    }

    pub fn style_primary(mut self, style: impl FnOnce(StylePatch) -> StylePatch) -> Self {
        self.primary_style = style(self.primary_style);
        self
    }

    pub fn style_secondary(mut self, style: impl FnOnce(StylePatch) -> StylePatch) -> Self {
        self.secondary_style = style(self.secondary_style);
        self
    }

    pub fn style_divider(mut self, style: impl FnOnce(StylePatch) -> StylePatch) -> Self {
        self.divider_style = style(self.divider_style);
        self
    }

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let state = self.state;
        let horizontal = state.axis() == Orientation::Horizontal;
        let env = build.env();
        let compact_pane = self.adaptive_collapse.map(|collapse| {
            build.memo(move |read| {
                (read.get(env.size_class) == SizeClass::Compact).then(|| state.active_pane(read).unwrap_or_else(|| collapse.initial()))
            })
        });
        let locale = KitLocale::get(build);
        let directions =
            if horizontal { (UiGlyph::ChevronLeft, UiGlyph::ChevronRight) } else { (UiGlyph::ChevronUp, UiGlyph::ChevronDown) };
        let control = |pane, part, (close, open), (toward_primary, toward_secondary): (UiGlyph, UiGlyph)| {
            let glyph = keyed(
                move |read| state.is_collapsed(read, pane),
                move |build, collapsed| {
                    let reversed = *collapsed == (pane == Pane::Primary);
                    let glyph = if reversed { toward_secondary } else { toward_primary };
                    icon(glyph.resolve(build)).size(spacing_steps(3.5)).decorative()
                },
            );
            let button = button_part(hstack().child(glyph), ControlSize::Small, ButtonVariant::Ghost)
                .label(bind(move |read| if state.is_collapsed(read, pane) { open } else { close }));
            state.collapse_button(test_part(button, self.id.as_deref(), part), pane)
        };
        let line = hstack().background(ColorToken::Border).decorative();
        let line = if horizontal { line.width(hairline()).fill_height() } else { line.fill_width().height(hairline()) };
        let handle = test_part(
            hstack()
                .label(locale.resize)
                .grow(1.0)
                .min_width(0)
                .min_height(0)
                .align(octara::Align::Center)
                .distribute(octara::Distribute::Center)
                .cursor(if horizontal { CursorStyle::ResizeLeftRight } else { CursorStyle::ResizeUpDown })
                .border(hairline())
                .border_color(Color::TRANSPARENT)
                .focus_visible(|style| style.border_color(ColorToken::Focus))
                .style_patch(&self.divider_style)
                .child(line),
            self.id.as_deref(),
            "divider",
        );
        let handle = if self.collapse_buttons {
            handle
        } else if horizontal {
            handle.min_width(9.0)
        } else {
            handle.min_height(9.0)
        };
        let handle = state.divider(super::splitter::delayed_highlight(build, handle));
        let controls =
            if horizontal { vstack() } else { hstack() }
                .fixed()
                .child(
                    self.collapse_buttons
                        .then(|| control(Pane::Primary, "primary-toggle", (locale.collapse_primary, locale.expand_primary), directions)),
                )
                .child(handle)
                .child(self.collapse_buttons.then(|| {
                    control(Pane::Secondary, "secondary-toggle", (locale.collapse_secondary, locale.expand_secondary), directions)
                }));
        let controls = controls.visible_when(move |read: &mut ReadCx<'_>| compact_pane.and_then(|active| read.get(active)).is_none());
        let pane_visible = move |read: &mut ReadCx<'_>, pane| {
            compact_pane.and_then(|active| read.get(active)).map_or_else(|| !state.is_collapsed(read, pane), |active| active == pane)
        };
        let primary = hstack().min_width(0).min_height(0).fixed().style_with(move |read, style| {
            if !pane_visible(read, Pane::Secondary) {
                return style.grow(1.0).basis(0.0);
            }
            let size = state.primary_size(read);
            if horizontal { style.width(size) } else { style.height(size) }
        });
        let secondary = hstack().grow(1.0).basis(0.0).min_width(0).min_height(0);
        let pane = |element: El, pane| state.named_pane(element, pane).visible_when(move |read: &mut ReadCx<'_>| pane_visible(read, pane));
        let root = (if horizontal { hstack() } else { vstack() })
            .min_width(0)
            .min_height(0)
            .align(octara::Align::Stretch)
            .child(pane(primary.style_patch(&self.primary_style).child(self.primary), Pane::Primary))
            .child(controls)
            .child(pane(secondary.style_patch(&self.secondary_style).child(self.secondary), Pane::Secondary));
        let root = match self.id {
            Some(id) => root.test_id(id),
            None => root,
        };
        self.root.apply(state.root(root))
    }
}

impl IntoView for SplitPane {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}

fn test_part(el: El, id: Option<&str>, part: &str) -> El {
    match id {
        Some(id) => el.test_id(format!("{id}-{part}")),
        None => el,
    }
}
