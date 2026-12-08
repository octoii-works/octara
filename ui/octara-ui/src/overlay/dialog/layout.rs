use super::ModalKind;
use crate::overlay::SheetEdge;
use octara::prelude::*;

#[derive(Clone, Copy)]
pub(in crate::overlay) enum PanelLayout {
    Centered,
    Adaptive(ReadSignal<bool>),
    Bottom(Length),
    Side(SheetEdge, Length),
}

pub(super) const MAX_SHEET_HEIGHT: f32 = 0.85;

impl PanelLayout {
    pub(super) fn is_bottom(self, read: &mut ReadCx<'_>) -> bool {
        match self {
            Self::Bottom(_) => true,
            Self::Adaptive(bottom) => read.get(bottom),
            Self::Centered | Self::Side(..) => false,
        }
    }

    /// Mounts one set of action slots at the appropriate location.
    pub(super) fn actions(self, bottom: bool, mut render: impl FnMut() -> El + 'static) -> Option<View> {
        match self {
            Self::Adaptive(signal) => Some(show(move |read| read.get(signal) == bottom, move |_| render())),
            Self::Bottom(_) if bottom => Some(render().into_view()),
            Self::Centered | Self::Side(..) if !bottom => Some(render().into_view()),
            _ => None,
        }
    }

    pub(super) fn frame(self, frame: El, viewport: ReadSignal<SurfaceViewport>) -> El {
        if matches!(self, Self::Bottom(_) | Self::Side(..)) {
            return frame;
        }
        frame.style_with(move |read, style| {
            let window = read.get(viewport);
            if self.is_bottom(read) {
                return style;
            }
            let Some(bounds) = panel_bounds(&window) else { return style.padding(spacing_steps(4.0)) };
            let height = window.unobscured_size().height;
            let pad = 16.0_f32.min(bounds.w.min(bounds.h) * 0.25);
            style.padding(octara::Edges::from([
                Some(Length::Px(bounds.y + pad)),
                Some(Length::Px((window.size.width - bounds.right()).max(0.0) + pad)),
                Some(Length::Px((height - bounds.bottom()).max(0.0) + pad)),
                Some(Length::Px(bounds.x + pad)),
            ]))
        })
    }

    pub(super) fn panel(self, panel: El, kind: ModalKind, viewport: ReadSignal<SurfaceViewport>) -> El {
        let centered = move |style: StylePatch, available: f32| {
            let width = if kind == ModalKind::Alert { 320 } else { 384 };
            style.fill_width().max_width(width).max_height((available - 32.0).max(0.0)).transition(Transition::dialog())
        };
        let bottom = |style: StylePatch, window: &SurfaceViewport, height_limit: f32| {
            let mut style = style
                .position(Position::Absolute)
                .left(0)
                .right(0)
                .bottom(0)
                .material(Material::Elevated)
                .corner_radius_top(RadiusToken::Presentation)
                .corner_radius_bottom(0)
                .border(hairline())
                .border_color(ColorToken::Border);
            if let Some(bounds) = panel_bounds(window) {
                style = style
                    .left(bounds.x)
                    .right((window.size.width - bounds.right()).max(0.0))
                    .bottom((window.unobscured_size().height - bounds.bottom()).max(0.0));
            }
            style.max_height(panel_height(window) * height_limit)
        };
        match self {
            Self::Centered => panel.style_with(move |read, style| centered(style, panel_height(&read.get(viewport)))),
            Self::Adaptive(_) => panel.style_with(move |read, style| {
                let window = read.get(viewport);
                if self.is_bottom(read) { bottom(style, &window, MAX_SHEET_HEIGHT) } else { centered(style, panel_height(&window)) }
            }),
            Self::Bottom(height) => panel.height(height).style_with(move |read, style| bottom(style, &read.get(viewport), 1.0)),
            Self::Side(side, width) => {
                let panel = panel.position(Position::Absolute).top(0).width(width).max_width(fraction(1.0)).height(fraction(1.0));
                let panel = match side {
                    SheetEdge::Leading => panel.left(0).corner_radius_left(0),
                    SheetEdge::Trailing => panel.right(0).corner_radius_right(0),
                    SheetEdge::Bottom => panel,
                };
                panel.style_with(move |read, style| {
                    let window = read.get(viewport);
                    let Some(bounds) = panel_bounds(&window) else { return style.max_height(window.unobscured_size().height) };
                    let style = style.top(bounds.y).max_width(bounds.w).height(bounds.h).max_height(bounds.h);
                    match side {
                        SheetEdge::Leading => style.left(bounds.x),
                        SheetEdge::Trailing => style.right((window.size.width - bounds.right()).max(0.0)),
                        SheetEdge::Bottom => style,
                    }
                })
            }
        }
    }
}

fn panel_bounds(viewport: &SurfaceViewport) -> Option<Rect> {
    (viewport.fold.is_some() || !viewport.occlusions.is_empty()).then(|| viewport.overlay_bounds_for(None))
}

pub(super) fn panel_height(viewport: &SurfaceViewport) -> f32 {
    panel_bounds(viewport).map_or_else(|| viewport.unobscured_size().height, |bounds| bounds.h)
}
