//! Styled command menus, with Headless navigation and dismissal.

use std::collections::BTreeMap;

use crate::{
    TOUCH_TARGET,
    theme::{
        builder::{Root, impl_styled},
        parts::{concentric, popup_surface},
    },
};
use octara::prelude::{Menu as MenuModel, *};
use octara_headless::{
    overlay::command_menu::{action_key, choices, submenu_key},
    overlay::menu::ContextMenuState as HeadlessContext,
    overlay::menu::MenuState as HeadlessMenu,
};

use super::popover::PopupOptions;

pub use octara_headless::overlay::command_menu::CommandMenuState as MenuState;

/// A scope-owned menu with pointer, keyboard, and accessibility invocation.
#[derive(Clone, Copy)]
pub struct ContextMenuState {
    menu: MenuState,
    context: HeadlessContext<String>,
}

impl ContextMenuState {
    pub fn new(build: &mut BuildCx<'_>, menu: MenuState) -> Self {
        Self { menu, context: HeadlessContext::new(build, menu.navigation()) }
    }

    pub fn is_open(self, read: &mut ReadCx<'_>) -> bool {
        self.menu.is_open(read)
    }

    pub fn set_open(self, write: &mut WriteCx<'_>, open: bool) {
        self.menu.set_open(write, open);
    }
}

/// A menu opened from an authored button.
pub type DropdownMenu = CommandMenu<MenuState>;

/// A menu opened by a context-menu gesture.
pub type ContextMenu = CommandMenu<ContextMenuState>;

/// Shared configuration for button and context command menus.
pub struct CommandMenu<S> {
    root: Root,
    state: S,
    id: String,
    options: PopupOptions,
    trigger: El,
    styles: MenuStyles,
}

pub fn dropdown_menu(state: MenuState) -> DropdownMenu {
    CommandMenu::new(state, "dropdown-menu")
}

pub fn context_menu(state: ContextMenuState) -> ContextMenu {
    CommandMenu::new(state, "context-menu")
}

impl_styled!([S] CommandMenu<S>);

impl<S> CommandMenu<S> {
    fn new(state: S, id: &str) -> Self {
        Self {
            root: Root::default(),
            state,
            id: id.into(),
            options: PopupOptions::default(),
            trigger: hstack(),
            styles: MenuStyles::default(),
        }
    }

    pub fn test_id(mut self, id: impl Into<String>) -> Self {
        self.id = id.into();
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

    pub fn style_panel(mut self, style: impl FnOnce(StylePatch) -> StylePatch) -> Self {
        self.styles.panel = style(self.styles.panel);
        self
    }

    pub fn style_row(mut self, style: impl FnOnce(StylePatch) -> StylePatch) -> Self {
        self.styles.row = style(self.styles.row);
        self
    }

    /// Supplies an icon for a command ID. Checked items give their check mark precedence.
    pub fn action_icon(mut self, command: impl Into<String>, glyph: impl Into<Icon>) -> Self {
        self.styles.icons.insert(command.into(), glyph.into());
        self
    }

    fn render(
        self,
        build: &mut BuildCx<'_>,
        invoke: impl FnOnce(S, El, Placement, Option<AnchorTarget>, MenuSurface) -> El,
        state: MenuState,
    ) -> El {
        let Self { root, state: invocation, id, options, trigger, styles } = self;
        let trigger = root.apply(trigger.test_id(id.clone()));
        let (trigger, geometry) = options.anchor(build, trigger);
        let placement = options.placement;
        let target = options.anchor_target;
        let content = Box::new(move |build: &mut BuildCx<'_>| {
            let menu = build.read(|read| state.snapshot(read));
            let panel = options.surface(menu_surface(), geometry).style_patch(&styles.panel);
            menu_panel(build, panel, &id, state.navigation(), menu, &styles)
        });
        invoke(invocation, trigger, placement, target, content)
    }
}

type MenuSurface = Box<dyn FnMut(&mut BuildCx<'_>) -> El>;

impl DropdownMenu {
    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let state = self.state;
        self.render(
            build,
            |state, trigger, placement, target, content| {
                let trigger = state.navigation().button(trigger.preserve_focus_on_press());
                state.navigation().overlay(trigger, placement, target, content)
            },
            state,
        )
    }
}

impl IntoView for DropdownMenu {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}

impl ContextMenu {
    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        let state = self.state.menu;
        self.render(build, |state, trigger, placement, target, content| state.context.trigger(trigger, placement, target, content), state)
    }
}

impl IntoView for ContextMenu {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}

#[derive(Clone, Default)]
struct MenuStyles {
    row: StylePatch,
    panel: StylePatch,
    icons: BTreeMap<String, Icon>,
}

fn menu_surface() -> El {
    concentric(popup_surface(vstack()), RadiusToken::ExtraLarge, 1.0)
        .transition(Transition::menu())
        .spacing(spacing_steps(0.5))
        .min_width(spacing_steps(36.0))
        .min_height(0)
        .scroll(octara::Axis::Vertical)
}

fn menu_panel(build: &mut BuildCx<'_>, panel: El, id: &str, state: HeadlessMenu<String>, menu: MenuModel, styles: &MenuStyles) -> El {
    let has_enabled = choices(&menu).any(|(_, choice)| !choice.disabled);
    let columns = MenuColumns::new(build, &menu, styles);
    let panel = panel.test_id(format!("{id}-menu")).label(menu.name);
    let panel = if has_enabled { panel } else { panel.focusable() };
    state.items(panel).children(menu.items.into_iter().enumerate().map(|(index, item)| match item {
        MenuItem::Action { id: command, label, checked, shortcut, icon, role, subtitle, .. } => {
            let key = action_key(&command);
            let glyph = if checked == Some(true) {
                Some(crate::UiGlyph::Check.resolve(build))
            } else {
                styles.icons.get(&command).cloned().or(icon)
            };
            let description = subtitle.clone().or_else(|| shortcut.clone());
            let label = text(label).text_overflow(TextOverflow::Ellipsis).min_width(0);
            let label = if role == MenuItemRole::Destructive { label.foreground(ColorToken::Danger) } else { label };
            let label = match subtitle {
                Some(subtitle) => vstack()
                    .min_width(0)
                    .child(label)
                    .child(text(subtitle).foreground(ColorToken::LabelSecondary).font(Font::Caption).text_overflow(TextOverflow::Ellipsis)),
                None => label,
            }
            .grow(1.0);
            let item = columns.row(format!("{id}-{key}"), glyph, label, shortcut, false).style_patch(&styles.row);
            let item = if let Some(description) = description { item.description(description) } else { item };
            let item = state.command_item(item, &key, command);
            if let Some(checked) = checked { item.semantic_role(SemanticRole::Toggle).checked(checked) } else { item }
        }
        MenuItem::Submenu { menu, .. } => {
            let key = submenu_key(index);
            let item_id = format!("{id}-{key}");
            let rows = build.list_from(choices(&menu));
            let submenu = HeadlessMenu::new(build, false, rows);
            let label = text(menu.name.clone()).min_width(0).grow(1.0).text_overflow(TextOverflow::Ellipsis);
            let item = columns.row(item_id.clone(), None, label, None, true).style_patch(&styles.row);
            let styles = styles.clone();
            state.submenu(item, &key, submenu, move |build, submenu| {
                menu_panel(build, menu_surface().style_patch(&styles.panel), &item_id, submenu, menu.clone(), &styles)
            })
        }
        MenuItem::Separator => state.separator(hstack().height(hairline()).background(ColorToken::Separator)),
    }))
}

struct MenuColumns {
    leading: bool,
    shortcut: bool,
    trailing: bool,
    chevron: Icon,
}

impl MenuColumns {
    fn new(build: &BuildCx<'_>, menu: &MenuModel, styles: &MenuStyles) -> Self {
        let mut columns = Self { leading: false, shortcut: false, trailing: false, chevron: crate::UiGlyph::ChevronRight.resolve(build) };
        for item in &menu.items {
            match item {
                MenuItem::Action { id, checked, shortcut, icon, .. } => {
                    columns.leading |= checked.is_some() || icon.is_some() || styles.icons.contains_key(id);
                    columns.shortcut |= shortcut.is_some();
                }
                MenuItem::Submenu { .. } => columns.trailing = true,
                MenuItem::Separator => {}
            }
        }
        columns
    }

    fn row(&self, id: String, leading: Option<Icon>, label: El, shortcut: Option<String>, submenu: bool) -> El {
        hstack()
            .test_id(id)
            .fill_width()
            .min_width(0)
            .shrink(0.0)
            .align(octara::Align::Center)
            .spacing(spacing_steps(2.0))
            .padding(octara::Edges::horizontal(spacing_steps(2.0)))
            .padding(octara::Edges::vertical(spacing_steps(1.0)))
            .corner_radius(CornerRadius::Control)
            .font(Font::Subheadline)
            .for_input_mode(InputMode::Touch, |style| style.min_height(TOUCH_TARGET))
            .animation(Animation::none())
            .hover(|style| style.background(ColorToken::FillHover))
            .focus_visible(|style| style.background(ColorToken::FillPressed).ring(2).ring_color(ColorToken::Focus.alpha(0.30)))
            .disabled_style(|style| style.opacity(0.5))
            .children(self.leading.then(|| glyph_slot(leading)))
            .child(label)
            .children(self.shortcut.then(|| {
                text(shortcut.unwrap_or_default()).shrink(0.0).foreground(ColorToken::LabelSecondary).monospaced_digits(true).decorative()
            }))
            .children(self.trailing.then(|| glyph_slot(submenu.then(|| self.chevron.clone()))))
    }
}

fn glyph_slot(glyph: Option<Icon>) -> El {
    glyph.map_or_else(hstack, icon).size(spacing_steps(3.5)).shrink(0.0).decorative()
}
