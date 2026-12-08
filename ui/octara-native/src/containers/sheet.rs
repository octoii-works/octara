use super::{Content, watch_surface};
use crate::{modals::Route, painted};
use octara::prelude::*;
use octara_headless::{
    core::close::close_button,
    locale::KitLocale,
    overlay::sheet::{SheetEdge, SheetState},
};
use painted::{
    Glyph,
    actions::{Emphasis, button_content},
    modal,
};
use std::rc::Rc;

#[must_use]
pub struct Sheet {
    open: Binding<bool>,
    options: SurfaceOptions,
    spec: SheetSpec,
    content: Content,
}

pub fn sheet<V: IntoView + 'static>(open: impl Into<Binding<bool>>, content: impl Fn(&mut BuildCx<'_>) -> V + 'static) -> Sheet {
    Sheet {
        open: open.into(),
        options: SurfaceOptions::default(),
        spec: SheetSpec {
            detents: vec![SheetDetent::Medium, SheetDetent::Large],
            selected_detent: Some(SheetDetent::Large),
            drag_indicator: DragIndicatorVisibility::Visible,
            ..Default::default()
        },
        content: Rc::new(move |build| content(build).into_view()),
    }
}

impl Sheet {
    pub fn size(mut self, size: Size) -> Self {
        self.options.viewport.size = size;
        self
    }

    pub fn detents(mut self, detents: impl IntoIterator<Item = SheetDetent>, initial: SheetDetent) -> Self {
        self.spec.detents = detents
            .into_iter()
            .filter(|detent| match detent {
                SheetDetent::Fraction(fraction) => *fraction > 0.0 && *fraction <= 1.0,
                SheetDetent::Height(height) => height.is_finite() && *height > 0.0,
                _ => true,
            })
            .collect();
        if self.spec.detents.is_empty() {
            self.spec.detents.push(SheetDetent::Large);
        }
        self.spec.selected_detent = if self.spec.detents.contains(&initial) { Some(initial) } else { self.spec.detents.first().copied() };
        self
    }

    pub fn drag_indicator(mut self, visibility: DragIndicatorVisibility) -> Self {
        self.spec.drag_indicator = visibility;
        self
    }

    pub fn background_interaction(mut self, interaction: BackgroundInteraction) -> Self {
        self.spec.background_interaction = interaction;
        self
    }

    pub fn corner_radius(mut self, radius: f32) -> Self {
        self.spec.corner_radius = (radius.is_finite() && radius >= 0.0).then_some(radius);
        self
    }

    pub fn surface_material(mut self, material: octara::model::surface::material::SurfaceMaterial) -> Self {
        self.spec.material = Some(material);
        self
    }

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let Self { open, options, spec, content } = self;
        let route = Route::new(build, |caps| caps.native_sheet);
        let grabber = spec.drag_indicator != DragIndicatorVisibility::Hidden;
        watch_surface(build, open, route, options.clone(), content.clone(), move |_, parent| {
            Some(SurfaceKind::Sheet { parent, spec: spec.clone() })
        });

        let fallback = build.binding(move |read| read.get(open) && !route.native(read), move |write, value| write.set(open, value));
        let height = options.viewport.size.height.max(1.0);
        let look = build.read(|read| route.look(read));
        let state = SheetState::new(build, fallback, SheetEdge::Bottom, height);
        let viewport = build.viewport();
        state.root(modal::owner(), move |build| {
            let id = "native-sheet-fallback";
            let inset = spacing_steps(5.0);
            let header = state.drag_handle(
                vstack()
                    .test_id(format!("{id}-handle"))
                    .align(Align::Center)
                    .spacing(spacing_steps(2.0))
                    .padding(Edges::xy(inset, spacing_steps(3.5)))
                    .style(StyleProp::Cursor(CursorStyle::OpenHand))
                    .child(grabber.then(|| {
                        hstack()
                            .width(spacing_steps(9.0))
                            .height(spacing_steps(1.0))
                            .corner_radius(CornerRadius::Full)
                            .background(ColorToken::LabelTertiary)
                            .decorative()
                    }))
                    .child(
                        hstack()
                            .fill_width()
                            .align(Align::Center)
                            .child(
                                state.title(text("Sheet").test_id(format!("{id}-title")).level(2).grow(1.0).text_align(TextAlign::Center)),
                            )
                            .child(close_button(
                                button_content(icon(Glyph::Close.into()).size(14.0).decorative(), Emphasis::Secondary)
                                    .label(KitLocale::get(build).close)
                                    .test_id(format!("{id}-close")),
                            )),
                    ),
            );
            let body = vstack()
                .test_id(format!("{id}-body"))
                .grow(1.0)
                .min_height(0)
                .padding(Edges::horizontal(inset))
                .padding(Edges::bottom(inset))
                .scroll(Axis::Vertical)
                .child(content(build));
            let panel = state.panel(
                modal::panel(id, look)
                    .absolute()
                    .height(height)
                    .material(Material::Elevated)
                    .border(hairline())
                    .border_color(ColorToken::Border)
                    .child(header)
                    .child(body)
                    .style_with(move |read, style| {
                        let window = read.get(viewport);
                        let bounds = modal::usable_bounds(&window);
                        style
                            .left(bounds.x)
                            .width(bounds.w)
                            .max_height(bounds.h)
                            .bottom((window.unobscured_size().height - bounds.bottom()).max(0.0))
                    }),
            );
            modal::frame(state.dialog(), id, panel)
        })
    }
}

impl IntoView for Sheet {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}
