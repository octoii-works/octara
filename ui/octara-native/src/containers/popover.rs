use super::{Content, watch_surface};
use crate::{modals::Route, painted};
use octara::prelude::*;
use octara_headless::PopoverState;
use std::rc::Rc;

#[must_use]
pub struct Popover {
    open: Binding<bool>,
    options: SurfaceOptions,
    edge: PopoverEdge,
    trigger: El,
    content: Content,
}

pub fn popover<V: IntoView + 'static>(
    open: impl Into<Binding<bool>>,
    trigger: El,
    content: impl Fn(&mut BuildCx<'_>) -> V + 'static,
) -> Popover {
    Popover {
        open: open.into(),
        options: SurfaceOptions {
            viewport: SurfaceViewport { size: Size::new(320.0, 240.0), ..Default::default() },
            ..SurfaceOptions::default()
        },
        edge: PopoverEdge::Bottom,
        trigger,
        content: Rc::new(move |build| content(build).into_view()),
    }
}

impl Popover {
    pub fn size(mut self, size: Size) -> Self {
        self.options.viewport.size = size;
        self
    }

    pub fn edge(mut self, edge: PopoverEdge) -> Self {
        self.edge = edge;
        self
    }

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let Self { open, options, edge, trigger, content } = self;
        let route = Route::new(build, |caps| caps.native_popover);
        let bounds = build.signal(None::<Rect>);
        let size = options.viewport.size;
        watch_surface(build, open, route, options, content.clone(), move |read, parent| {
            read.get(bounds).map(|anchor| SurfaceKind::Popover { parent, anchor, spec: PopoverSpec { edge } })
        });

        let state = PopoverState::controlled(open);
        let placement = match edge {
            PopoverEdge::Top => Placement::ABOVE,
            PopoverEdge::Bottom => Placement::BELOW,
            PopoverEdge::Leading => Placement { side: Side::Left, ..Placement::RIGHT },
            PopoverEdge::Trailing => Placement::RIGHT,
        };
        state.button(trigger.observe_layout_bounds(bounds)).overlay(
            placement.fit(true),
            move |read| state.is_open(read) && !route.native(read),
            move |build| {
                build.provide_close(move |write| state.set_open(write, false));
                state.panel(
                    painted::surface(vstack().width(size.width).max_height(size.height).scroll(Axis::Vertical), route)
                        .test_id("native-popover-fallback")
                        .child(content(build)),
                )
            },
        )
    }
}

impl IntoView for Popover {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}
