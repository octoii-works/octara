use octara::prelude::*;
use octara_headless::DialogState;

pub(crate) fn owner() -> El {
    hstack().absolute().size(0.0)
}

pub(crate) fn panel(id: &str, look: PlatformLook) -> El {
    panel_body(id, look).material(Material::GlassRegular).shadow(Elevation::Modal)
}

pub(crate) fn sheet_panel(id: &str, look: PlatformLook) -> El {
    panel_body(id, look).background(ColorToken::Elevated)
}

fn panel_body(id: &str, look: PlatformLook) -> El {
    vstack()
        .test_id(id.to_owned())
        .min_width(0)
        .foreground(ColorToken::Label)
        .animation(Animation::snappy())
        .style_patch(&super::panel_style(StylePatch::default(), look))
}

pub(crate) fn frame(state: DialogState, id: &str, panel: El) -> El {
    frame_with_alignment(state, id, panel, Distribute::Center)
}

pub(crate) fn bottom_sheet(state: DialogState, id: &str, panel: El) -> El {
    frame_with_alignment(state, id, panel, Distribute::End)
}

fn frame_with_alignment(state: DialogState, id: &str, panel: El, distribute: Distribute) -> El {
    let fade = TransitionPhase::new(Animation::fade(0.18), 1.0, TransitionOffset::None);
    let backdrop = state.backdrop(
        hstack()
            .test_id(format!("{id}-scrim"))
            .absolute()
            .inset(0)
            .size(fraction(1.0))
            .background(Color::BLACK.multiply_alpha(0.35))
            .animation(Animation::snappy())
            .transition(Transition::asymmetric(fade, fade)),
    );
    vstack()
        .absolute()
        .inset(0)
        .size(fraction(1.0))
        .align(Align::Center)
        .distribute(distribute)
        .overflow_x(Overflow::Hidden)
        .overflow_y(Overflow::Hidden)
        .child(backdrop)
        .child(panel)
}

pub(crate) fn usable_bounds(viewport: &SurfaceViewport) -> Rect {
    if viewport.fold.is_some() || !viewport.occlusions.is_empty() {
        return viewport.overlay_bounds_for(None);
    }
    let size = viewport.unobscured_size();
    Rect::new(0.0, 0.0, size.width, size.height)
}
