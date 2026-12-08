use std::rc::Rc;

use crate::painted::actions::focus_outline;
use octara::{
    model::surface::host::capabilities::HostSurfaceKind,
    module::NativeControlCommon,
    native_controls::{NativeButtonSpec, NativeControlEvent},
    prelude::*,
};
use octara_headless::overlay::command_menu::CommandMenuState;

use super::common::{Change, Fields, Projection, disabling, names};
use crate::{modals::attach_menu, painted};

pub use octara::native_controls::{ButtonRole, NativeButtonStyle, NativeControlSize};

/// A structured platform button with an optional command menu.
#[must_use]
pub struct Button {
    spec: NativeButtonSpec,
    common: NativeControlCommon,
    fields: Fields,
    tap: Option<Change>,
}

/// Creates a platform button with a visible title.
pub fn button(title: impl Into<String>) -> Button {
    let title = title.into();
    Button {
        fields: Fields::new(title.clone()),
        spec: NativeButtonSpec {
            title,
            subtitle: None,
            icon: None,
            style: NativeButtonStyle::default(),
            role: ButtonRole::default(),
            menu: None,
        },
        common: NativeControlCommon::default(),
        tap: None,
    }
}

impl Button {
    names!();
    disabling!();

    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.spec.subtitle = Some(subtitle.into());
        self
    }

    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.spec.icon = Some(icon.into());
        self
    }

    pub fn style(mut self, style: NativeButtonStyle) -> Self {
        self.spec.style = style;
        self
    }

    pub fn role(mut self, role: ButtonRole) -> Self {
        self.spec.role = role;
        self
    }

    pub fn control_size(mut self, size: NativeControlSize) -> Self {
        self.common.control_size = size;
        self
    }

    pub fn accent(mut self, accent: Color) -> Self {
        self.common.accent = Some(accent);
        self
    }

    /// Opens this menu on activation and dispatches the selected item's command.
    pub fn menu(mut self, menu: Menu) -> Self {
        self.spec.menu = Some(menu);
        self
    }

    /// Runs when a button without an attached menu is activated.
    pub fn on_tap(mut self, tap: impl Fn(&mut WriteCx<'_>) + 'static) -> Self {
        self.tap = Some(Rc::new(tap));
        self
    }

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let Self { spec, common, fields, tap } = self;
        let projection = Projection::new::<NativeButtonSpec>(build);
        let fields = fields.mount(build);
        let disabled = fields.disabled;
        let capabilities = build.env().host_capabilities;
        let spec = Rc::new(spec);
        let menu = spec.menu.as_ref().map(|menu| {
            let menu = menu.clone();
            CommandMenuState::new(build, false, move |_| menu.clone())
        });
        let width = button_width(&spec, common.control_size);
        let scale = size_scale(common.control_size);
        let subtitle_height = if spec.subtitle.is_some() { 14.0 * scale } else { 0.0 };
        let dimensions = move |metrics: octara::model::surface::host::capabilities::HostControlMetrics| {
            let height = metrics.button_height;
            Size::new(width, if height > 0.0 { height * scale + subtitle_height } else { height })
        };
        let activate = move |write: &mut WriteCx<'_>| {
            if !write.get(disabled) {
                if let Some(menu) = menu {
                    let open = write.read(|read| menu.is_open(read));
                    menu.set_open(write, !open);
                } else if let Some(tap) = &tap {
                    tap(write);
                }
            }
        };
        let native = move |read: &mut ReadCx<'_>| projection.uses_native(read, dimensions);
        let visual = keyed(native, {
            let spec = spec.clone();
            let activate = activate.clone();
            move |build, &uses_native| {
                if !uses_native {
                    return painted::button::content(projection, &spec, &common).into_view();
                }
                let props = spec.clone();
                let spec = spec.clone();
                let common = common.clone();
                let activate = activate.clone();
                projection
                    .overlay(
                        build,
                        dimensions,
                        native,
                        move |read| ((*props).clone(), NativeControlCommon { disabled: read.get(disabled), ..common.clone() }),
                        move |write, event| {
                            if write.get(disabled) {
                                return;
                            }
                            match event {
                                NativeControlEvent::Button => activate(write),
                                NativeControlEvent::ButtonMenu(action) if spec.menu.as_ref().is_some_and(|menu| accepts(menu, action)) => {
                                    write.request_command_after_commit(action);
                                }
                                _ => {}
                            }
                        },
                    )
                    .style_with(move |read, style| {
                        if read.get(capabilities).surface == HostSurfaceKind::Ios {
                            style.width(Length::Auto).min_width(width)
                        } else {
                            style
                        }
                    })
                    .into_view()
            }
        });
        let panel_id = fields.id.clone().unwrap_or_else(|| "button".into());
        let owner = focus_outline(hstack())
            .align(Align::Center)
            .for_input_mode(InputMode::Touch, |style| style.min_width(44.0).min_height(44.0))
            .semantic_role(SemanticRole::Button)
            .focusable()
            .on_tap(activate)
            .child(visual);
        let owner = if let Some(subtitle) = &spec.subtitle { owner.description(subtitle.clone()) } else { owner };
        let owner = fields.apply(owner);

        if let Some(menu) = menu {
            build.watch(
                move |read| read.get(disabled),
                move |write, &disabled, _| {
                    if disabled {
                        menu.set_open(write, false);
                    }
                },
            );
            attach_menu(build, menu, menu.anchor(owner), panel_id, |_| None, move |read| projection.uses_native(read, dimensions))
        } else {
            owner
        }
    }
}

impl IntoView for Button {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}

pub(crate) fn size_scale(size: NativeControlSize) -> f32 {
    match size {
        NativeControlSize::Small => 0.85,
        NativeControlSize::Regular => 1.0,
        NativeControlSize::Large => 1.15,
    }
}

fn button_width(spec: &NativeButtonSpec, control_size: NativeControlSize) -> f32 {
    let text_width = |text: &str| text.chars().map(|character| if character.is_ascii() { 7.0 } else { 14.0 }).sum::<f32>();
    let title = text_width(&spec.title);
    let subtitle = spec.subtitle.as_deref().map_or(0.0, text_width);
    let icon = if spec.icon.is_some() { 22.0 } else { 0.0 };
    let menu = if spec.menu.is_some() { 18.0 } else { 0.0 };
    ((title.max(subtitle) + 28.0 + icon + menu) * size_scale(control_size)).max(44.0)
}

fn accepts(menu: &Menu, action: &str) -> bool {
    menu.items.iter().any(|item| match item {
        MenuItem::Action { id, enabled, .. } => *enabled && id == action,
        MenuItem::Submenu { menu, enabled } => *enabled && accepts(menu, action),
        MenuItem::Separator => false,
    })
}
