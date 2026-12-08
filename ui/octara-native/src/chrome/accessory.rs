//! Native tab and titlebar accessories with inline painted fallbacks.

use crate::controls::common::{Change, Projection};
use octara::{
    native_controls::{ControlProps, NativeControlEvent, TabAccessoryProps, TitlebarAccessoryProps},
    prelude::*,
};
use std::{rc::Rc, sync::Arc};

#[derive(Clone, Copy)]
enum Kind {
    Tab,
    Titlebar,
}

/// A system accessory with an optional action.
#[must_use]
pub struct Accessory {
    kind: Kind,
    title: Prop<Arc<str>>,
    action: Option<Change>,
}

/// Projects a UIKit bottom tab accessory on iOS 26 and later.
pub fn tab_accessory(title: impl IntoProp<Arc<str>>) -> Accessory {
    Accessory { kind: Kind::Tab, title: title.into_prop(), action: None }
}

/// Projects an AppKit titlebar accessory into the owning native window.
pub fn titlebar_accessory(title: impl IntoProp<Arc<str>>) -> Accessory {
    Accessory { kind: Kind::Titlebar, title: title.into_prop(), action: None }
}

impl Accessory {
    pub fn on_action(mut self, action: impl Fn(&mut WriteCx<'_>) + 'static) -> Self {
        self.action = Some(Rc::new(action));
        self
    }

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let Self { kind, mut title, action } = self;
        let title = build.memo(move |read| match &mut title {
            Prop::Static(label) => label.clone(),
            Prop::Dyn(get) => get(read),
        });
        let projection = match kind {
            Kind::Tab => Projection::new::<TabAccessoryProps>(build),
            Kind::Titlebar => Projection::new::<TitlebarAccessoryProps>(build),
        };
        let actionable = action.is_some();
        hstack().child(keyed(
            move |read| projection.supports_native(read),
            move |_, &native| {
                let action = action.clone();
                if native {
                    let element = match kind {
                        Kind::Tab => typed_native_view(TabAccessoryProps::KIND, move |read: &mut ReadCx<'_>| {
                            TypedNativeProps::new(TabAccessoryProps { title: read.get(title).to_string(), actionable }, None)
                        })
                        .fill_width()
                        // Allow room for the UIKit capsule and its bottom inset inside the overlay clip.
                        .height(64.0),
                        Kind::Titlebar => typed_native_view(TitlebarAccessoryProps::KIND, move |read: &mut ReadCx<'_>| {
                            TypedNativeProps::new(TitlebarAccessoryProps { title: read.get(title).to_string(), actionable }, None)
                        })
                        .width(0.0)
                        .height(0.0),
                    };
                    return element.native_slot(NativeSlot::Overlay).decorative().on_typed_native(
                        move |write, name, event: &NativeControlEvent| {
                            if name == "native-control"
                                && matches!(event, NativeControlEvent::Submit)
                                && let Some(action) = &action
                            {
                                action(write);
                            }
                        },
                    );
                }
                let label = text(title).padding(6.0);
                if let Some(action) = action {
                    hstack().focusable().semantic_role(SemanticRole::Button).label(title).child(label).on_tap(move |write| action(write))
                } else {
                    hstack().child(label)
                }
            },
        ))
    }
}

impl IntoView for Accessory {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}
