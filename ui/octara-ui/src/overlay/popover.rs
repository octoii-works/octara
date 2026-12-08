//! Styled nonmodal popup surfaces.

use crate::theme::{
    builder::{Root, impl_styled},
    parts::popup_surface,
};
use octara::prelude::*;
pub use octara_headless::overlay::popover::PopoverState;

/// Placement and sizing shared by Kit's anchored popups.
#[derive(Clone, Debug, PartialEq)]
pub struct PopupOptions {
    pub(crate) placement: Placement,
    pub(crate) anchor_target: Option<AnchorTarget>,
    width: Option<Length>,
    min_width: Option<Length>,
    max_height: Option<Length>,
    match_trigger_width: bool,
    surface_style: Option<StylePatch>,
}

impl Default for PopupOptions {
    fn default() -> Self {
        Self {
            placement: Placement::BELOW.fit(true),
            anchor_target: None,
            width: None,
            min_width: None,
            max_height: None,
            match_trigger_width: false,
            surface_style: None,
        }
    }
}

impl PopupOptions {
    pub fn placement(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    pub fn anchor_target(mut self, target: AnchorTarget) -> Self {
        self.anchor_target = Some(target);
        self
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = Some(width.into());
        self
    }

    pub fn min_width(mut self, width: impl Into<Length>) -> Self {
        self.min_width = Some(width.into());
        self
    }

    pub fn max_height(mut self, height: impl Into<Length>) -> Self {
        self.max_height = Some(height.into());
        self
    }

    /// Follows the trigger's measured width, subject to explicit size limits.
    pub fn match_trigger_width(mut self, enabled: bool) -> Self {
        self.match_trigger_width = enabled;
        self
    }

    /// Applies a style patch after the surface defaults and sizing.
    pub fn surface_style(mut self, style: StylePatch) -> Self {
        self.surface_style = Some(style);
        self
    }

    pub(crate) fn anchor<C>(&self, b: &mut BuildCx<'_>, trigger: El<C>) -> (El<C>, Option<ReadSignal<Option<f32>>>) {
        if !self.match_trigger_width {
            return (trigger, None);
        }
        let geometry = b.signal(None::<LayoutBox>);
        let width = trigger_width(b, geometry.read_only());
        (trigger.observe_geometry(geometry), Some(width))
    }

    pub(crate) fn surface<C>(&self, mut element: El<C>, trigger_width: Option<ReadSignal<Option<f32>>>) -> El<C> {
        if self.width.is_some() || trigger_width.is_some() {
            element = element.min_width(Length::Auto);
        }
        if let Some(width) = self.width {
            element = element.width(width);
        }
        if let Some(trigger_width) = trigger_width {
            element = element.style_with(move |r, p| match r.get(trigger_width) {
                Some(width) => p.width(width),
                None => p,
            });
        }
        if let Some(width) = self.min_width {
            element = element.min_width(width);
        }
        if let Some(height) = self.max_height {
            element = element.max_height(height).scroll(octara::Axis::Vertical);
        }
        apply_style(element, self.surface_style.as_ref())
    }
}

fn trigger_width(build: &mut BuildCx<'_>, geometry: ReadSignal<Option<LayoutBox>>) -> ReadSignal<Option<f32>> {
    build.memo(move |read| read.get(geometry).map(|bounds| bounds.rect.w))
}

pub(crate) fn apply_style<C>(element: El<C>, style: Option<&StylePatch>) -> El<C> {
    match style {
        Some(style) => element.style_patch(style),
        None => element,
    }
}

type Content = Box<dyn FnMut(&mut BuildCx<'_>) -> View>;

/// A nonmodal popup anchored to a caller-authored button.
pub struct Popover {
    root: Root,
    state: PopoverState,
    id: Option<String>,
    trigger: El,
    options: PopupOptions,
    content: Option<Content>,
    panel: StylePatch,
}

pub fn popover(state: PopoverState) -> Popover {
    Popover {
        root: Root::default(),
        state: state.focus_trap(FocusTrapFeatures::INITIAL_FOCUS | FocusTrapFeatures::RESTORE_FOCUS),
        id: None,
        trigger: hstack(),
        options: PopupOptions::default(),
        content: None,
        panel: StylePatch::default(),
    }
}

impl_styled!(Popover);

impl Popover {
    /// Sets the trigger's test ID and the prefix of the popup's test ID.
    pub fn test_id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn trigger(mut self, trigger: El) -> Self {
        self.trigger = trigger;
        self
    }

    pub fn on_tap(mut self, handler: impl Fn(&mut WriteCx<'_>) + 'static) -> Self {
        self.root = self.root.configure(move |element| element.on_tap(handler));
        self
    }

    pub fn focus_trap(mut self, features: FocusTrapFeatures) -> Self {
        self.state = self.state.focus_trap(features);
        self
    }

    pub fn popup(mut self, options: PopupOptions) -> Self {
        self.options = options;
        self
    }

    pub fn placement(mut self, placement: Placement) -> Self {
        self.options = self.options.placement(placement);
        self
    }

    pub fn anchor_target(mut self, target: AnchorTarget) -> Self {
        self.options = self.options.anchor_target(target);
        self
    }

    pub fn match_trigger_width(mut self, enabled: bool) -> Self {
        self.options = self.options.match_trigger_width(enabled);
        self
    }

    pub fn content<V: IntoView + 'static>(mut self, mut render: impl FnMut(&mut BuildCx<'_>) -> V + 'static) -> Self {
        self.content = Some(Box::new(move |build| render(build).into_view()));
        self
    }

    pub fn style_panel(mut self, style: impl FnOnce(StylePatch) -> StylePatch) -> Self {
        self.panel = style(self.panel);
        self
    }

    pub fn build(self, _build: &mut BuildCx<'_>) -> El {
        self.attach(true)
    }

    pub(super) fn attached(self, trigger: El) -> El {
        self.trigger(trigger).attach(false)
    }

    fn attach(self, default_trigger_id: bool) -> El {
        let Self { root, state, id, mut trigger, options, mut content, panel } = self;
        let panel_id = format!("{}-popover", id.as_deref().unwrap_or("popover"));
        if let Some(id) = id.or_else(|| default_trigger_id.then(|| "popover".into())) {
            trigger = trigger.test_id(id);
        }
        let trigger = state.button(root.apply(trigger));
        state.overlay_measured(trigger, options.placement, options.anchor_target, options.match_trigger_width, move |build, geometry| {
            let width = geometry.map(|geometry| trigger_width(build, geometry));
            state.panel(
                options
                    .surface(popup_surface(vstack()).test_id(panel_id.clone()).scroll(octara::Axis::Vertical), width)
                    .style_patch(&panel)
                    .children(content.as_mut().map(|render| render(build))),
            )
        })
    }
}

impl IntoView for Popover {
    fn into_view(self) -> View {
        self.attach(true).into_view()
    }
}
