use std::{rc::Rc, sync::Arc};

use crate::interaction::disabled_signal;
use crate::painted::actions::focus_outline;
use octara::{
    model::surface::host::capabilities::{HostControlMetrics, HostSurfaceKind},
    module::NativeControlCommon,
    native_controls::{ControlProps, NativeControlEvent},
    prelude::*,
};

const EVENT: &str = "native-control";

pub(crate) type Change = Rc<dyn Fn(&mut WriteCx<'_>)>;

pub(super) struct Fields {
    pub(super) label: Prop<Arc<str>>,
    pub(super) disabled: Prop<bool>,
    pub(super) id: Option<String>,
}

impl Fields {
    pub fn new(label: impl IntoProp<Arc<str>>) -> Self {
        Self { label: label.into_prop(), disabled: Prop::Static(false), id: None }
    }

    pub fn mount(self, build: &mut BuildCx<'_>) -> MountedFields {
        MountedFields { label: self.label, disabled: disabled_signal(build, self.disabled), id: self.id }
    }
}

pub(super) struct MountedFields {
    pub(super) label: Prop<Arc<str>>,
    pub disabled: ReadSignal<bool>,
    pub(super) id: Option<String>,
}

impl MountedFields {
    pub fn apply(self, el: El) -> El {
        let el = el.label(self.label).disabled(self.disabled);
        match self.id {
            Some(id) => el.test_id(id),
            None => el,
        }
    }
}

macro_rules! names {
    () => {
        pub fn label(mut self, label: impl IntoProp<::std::sync::Arc<str>>) -> Self {
            self.fields.label = label.into_prop();
            self
        }

        pub fn test_id(mut self, id: impl Into<String>) -> Self {
            self.fields.id = Some(id.into());
            self
        }
    };
}

macro_rules! disabling {
    () => {
        pub fn disabled(mut self, disabled: impl IntoProp<bool>) -> Self {
            self.fields.disabled = disabled.into_prop();
            self
        }
    };
}

macro_rules! interactive_methods {
    ($notify:ident) => {
        names!();
        $crate::controls::common::disabling!();

        /// Runs after a user action changes the binding.
        pub fn $notify(mut self, callback: impl Fn(&mut WriteCx<'_>) + 'static) -> Self {
            self.change = Some(::std::rc::Rc::new(callback));
            self
        }
    };
}

pub(super) use {disabling, interactive_methods, names};

pub(super) fn checked_owner() -> El {
    focus_outline(hstack().align(Align::Center).distribute(Distribute::Center))
        .for_input_mode(InputMode::Touch, |style| style.min_width(44.0).min_height(44.0))
}

pub(crate) fn controlled<T: Clone + PartialEq + 'static>(
    build: &mut BuildCx<'_>,
    value: Binding<T>,
    disabled: ReadSignal<bool>,
    change: Option<Change>,
) -> Binding<T> {
    build.binding(
        move |read| read.get(value),
        move |write, next| {
            if !write.get(disabled)
                && write.set_if_changed(value, next.clone())
                && let Some(notify) = &change
                && write.get(value) == next
            {
                notify(write);
            }
        },
    )
}

#[derive(Clone, Copy)]
pub(crate) struct Projection {
    capabilities: ReadSignal<HostCapabilities>,
    metrics: ReadSignal<HostControlMetrics>,
    kind: &'static str,
}

impl Projection {
    pub fn new<P: ControlProps>(build: &BuildCx<'_>) -> Self {
        let env = build.env();
        Self { capabilities: env.host_capabilities, metrics: env.host_control_metrics, kind: P::KIND }
    }

    pub fn look(self, read: &mut ReadCx<'_>) -> PlatformLook {
        read.get(self.capabilities).look
    }

    pub fn uses_native(self, read: &mut ReadCx<'_>, dimensions: impl Fn(HostControlMetrics) -> Size) -> bool {
        self.supports_native(read) && usable_size(dimensions(read.get(self.metrics)))
    }

    pub fn supports_native(self, read: &mut ReadCx<'_>) -> bool {
        let caps = read.get(self.capabilities);
        caps.supports_view(self.kind) && !matches!(caps.surface, HostSurfaceKind::Headless | HostSurfaceKind::Web | HostSurfaceKind::Tui)
    }

    /// Mounts an overlay only for a supported control with usable initial metrics.
    /// The caller owns the accessible element and keeps it across projection changes.
    pub fn visual<P: ControlProps>(
        self,
        dimensions: impl Fn(HostControlMetrics) -> Size + Copy + 'static,
        props: impl Fn(&mut ReadCx<'_>) -> (P, NativeControlCommon) + Clone + 'static,
        event: impl Fn(&mut WriteCx<'_>, &NativeControlEvent) + Clone + 'static,
        paint: impl FnMut(&mut BuildCx<'_>) -> El + 'static,
    ) -> View {
        self.visual_when(dimensions, |_| true, props, event, paint)
    }

    pub fn visual_when<P: ControlProps>(
        self,
        dimensions: impl Fn(HostControlMetrics) -> Size + Copy + 'static,
        enabled: impl Fn(&mut ReadCx<'_>) -> bool + Copy + 'static,
        props: impl Fn(&mut ReadCx<'_>) -> (P, NativeControlCommon) + Clone + 'static,
        event: impl Fn(&mut WriteCx<'_>, &NativeControlEvent) + Clone + 'static,
        mut paint: impl FnMut(&mut BuildCx<'_>) -> El + 'static,
    ) -> View {
        let native = move |read: &mut ReadCx<'_>| enabled(read) && self.uses_native(read, dimensions);
        keyed(native, move |build, &is_native| {
            if !is_native {
                return paint(build);
            }
            self.overlay(build, dimensions, native, props.clone(), event.clone())
        })
    }

    pub fn overlay<P: ControlProps>(
        self,
        build: &mut BuildCx<'_>,
        dimensions: impl Fn(HostControlMetrics) -> Size + 'static,
        active: impl Fn(&mut ReadCx<'_>) -> bool + 'static,
        props: impl Fn(&mut ReadCx<'_>) -> (P, NativeControlCommon) + 'static,
        event: impl Fn(&mut WriteCx<'_>, &NativeControlEvent) + 'static,
    ) -> El {
        let props = build.memo(props);
        typed_native_view(self.kind, move |read: &mut ReadCx<'_>| {
            let (data, common) = read.get(props);
            TypedNativeProps::new(data, None).with_common(common)
        })
        .native_slot(NativeSlot::Overlay)
        .style_with(move |read, style| {
            let size = dimensions(read.get(self.metrics));
            style.width(size.width).height(size.height).max_width(fraction(1.0))
        })
        .decorative()
        .on_typed_native(move |write, name, payload: &NativeControlEvent| {
            if name == EVENT && write.read(&active) {
                event(write, payload);
            }
        })
    }
}

fn usable_size(size: Size) -> bool {
    size.width.is_finite() && size.width > 0.0 && size.height.is_finite() && size.height > 0.0
}

pub(crate) fn control_props<P: ControlProps>(props: P, disabled: bool) -> (P, NativeControlCommon) {
    (props, NativeControlCommon { disabled, ..Default::default() })
}
