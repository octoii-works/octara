use super::{Route, below, watch_modal};
use crate::{interaction::disabled_signal, painted};
use octara::prelude::*;
use octara_headless::{PopoverState, locale::KitLocale};
use painted::actions::{Emphasis, activate, button, button_content};

pub(super) struct Picker {
    pub(super) id: String,
    pub(super) label: Option<String>,
    pub(super) disabled: Prop<bool>,
}

impl Picker {
    pub(super) fn new(id: &str) -> Self {
        Self { id: id.into(), label: None, disabled: Prop::Static(false) }
    }

    pub(super) fn caption(&self, label: &str, caption: impl IntoText, leading: Option<El>) -> El {
        let content = hstack()
            .align(Align::Center)
            .spacing(spacing_steps(2.0))
            .child(leading)
            .child(text(caption).select_none().monospaced_digits(true));
        button_content(content, Emphasis::Secondary).label(self.label.clone().unwrap_or_else(|| label.into()))
    }

    pub(super) fn build(
        self,
        build: &mut BuildCx<'_>,
        trigger: El,
        supported: fn(HostCapabilities) -> bool,
        request: impl Fn(&mut WriteCx<'_>, Point) -> ModalRequest + 'static,
        finish: impl Fn(&mut WriteCx<'_>, ModalResult) + Clone + 'static,
        mut content: impl FnMut(&mut BuildCx<'_>, &str, PopoverState) -> El + 'static,
    ) -> El {
        let Self { id, disabled, .. } = self;
        let route = Route::new(build, supported);
        let state = PopoverState::new(build, false).focus_trap(FocusTrapFeatures::INITIAL_FOCUS | FocusTrapFeatures::RESTORE_FOCUS);
        let disabled = disabled_signal(build, disabled);
        let open = move |read: &mut ReadCx<'_>| state.is_open(read) && !read.get(disabled);
        build.watch(
            move |read| read.get(disabled),
            move |write, &disabled, _| {
                if disabled {
                    state.set_open(write, false);
                }
            },
        );
        let bounds = build.signal(None::<Rect>);
        watch_modal(
            build,
            move |read| open(read) && route.native(read) && read.get(bounds).is_some(),
            move |write| {
                let at = below(write.get(bounds)?);
                Some((request(write, at), ()))
            },
            move |write, result, ()| {
                state.set_open(write, false);
                finish(write, result);
            },
        );
        state.button(trigger.test_id(id.clone()).disabled(disabled)).observe_layout_bounds(bounds).overlay_part(
            Placement::BELOW.fit(true),
            move |read| open(read) && !route.native(read),
            move |build| {
                state.panel(painted::surface(
                    vstack().test_id(format!("{id}-popover")).min_width(spacing_steps(52.0)).child(content(build, &id, state)),
                    route,
                ))
            },
        )
    }
}

macro_rules! picker_methods {
    ($builder:ty) => {
        impl $builder {
            pub fn label(mut self, label: impl Into<String>) -> Self {
                self.picker.label = Some(label.into());
                self
            }

            pub fn test_id(mut self, id: impl Into<String>) -> Self {
                self.picker.id = id.into();
                self
            }

            pub fn disabled(mut self, disabled: impl IntoProp<bool>) -> Self {
                self.picker.disabled = disabled.into_prop();
                self
            }
        }
    };
}

pub(super) use picker_methods;

pub(super) fn actions(
    build: &BuildCx<'_>,
    id: &str,
    state: PopoverState,
    disabled: impl IntoProp<bool>,
    apply: impl Fn(&mut WriteCx<'_>) + 'static,
) -> El {
    let locale = KitLocale::get(build);
    let cancel =
        activate(button(locale.cancel, Emphasis::Secondary).test_id(format!("{id}-cancel")), move |write| state.set_open(write, false));
    let apply = activate(button(locale.apply, Emphasis::Primary).test_id(format!("{id}-apply")).disabled(disabled), apply);
    hstack().spacing(spacing_steps(2.0)).distribute(Distribute::End).child(cancel).child(apply)
}
