//! Tooltip triggers projected into their owning platform surface.

use super::common::Projection;
use octara::{
    native_controls::{ControlProps, NativeTooltipProps},
    prelude::*,
};
use std::sync::Arc;

#[must_use]
pub struct Tooltip {
    trigger: El,
    text: Prop<Arc<str>>,
}

pub fn tooltip(text: impl IntoProp<Arc<str>>) -> Tooltip {
    Tooltip { trigger: hstack(), text: text.into_prop() }
}

impl Tooltip {
    pub fn trigger(mut self, trigger: El) -> Self {
        self.trigger = trigger;
        self
    }

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let Self { trigger, mut text } = self;
        let text = build.memo(move |read| match &mut text {
            Prop::Static(value) => value.clone(),
            Prop::Dyn(get) => get(read),
        });
        let projection = Projection::new::<NativeTooltipProps>(build);
        let native = move |read: &mut ReadCx<'_>| projection.supports_native(read);
        hstack()
            .position(Position::Relative)
            .child(trigger.tooltip(move |read: &mut ReadCx<'_>| if native(read) { Arc::from("") } else { read.get(text) }))
            .child(keyed(native, move |_, &native| {
                if native {
                    typed_native_view(NativeTooltipProps::KIND, move |read: &mut ReadCx<'_>| {
                        TypedNativeProps::new(NativeTooltipProps { text: read.get(text).to_string() }, None)
                    })
                    .native_slot(NativeSlot::Overlay)
                    .position(Position::Absolute)
                    .left(0.0)
                    .top(0.0)
                    .fill()
                    .decorative()
                    .pointer_events_none()
                    .into_view()
                } else {
                    View::empty()
                }
            }))
    }
}

impl IntoView for Tooltip {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}
