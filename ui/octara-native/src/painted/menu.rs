use octara::prelude::{Menu as MenuModel, *};
use octara_headless::overlay::{
    command_menu::{action_key, choices, submenu_key},
    menu::MenuState,
};

use super::Glyph;
use crate::modals::{MenuAction, Route};

fn menu_surface(route: Route) -> El {
    super::surface(vstack(), route)
        .corner_radius(RadiusToken::ExtraLarge)
        .transition(Transition::menu())
        .spacing(spacing_steps(0.5))
        .min_width(spacing_steps(36.0))
        .min_height(0)
        .scroll(octara::Axis::Vertical)
}

pub(crate) fn items(
    build: &mut BuildCx<'_>,
    panel: El,
    id: &str,
    state: MenuState<String>,
    menu: MenuModel,
    route: Route,
    action: Option<MenuAction>,
) -> El {
    let has_enabled = choices(&menu).any(|(_, choice)| !choice.disabled);
    let columns = MenuColumns::new(&menu);
    let panel = panel.test_id(format!("{id}-menu")).label(menu.name);
    let panel = if has_enabled { panel } else { panel.focusable() };
    state.items(panel).children(menu.items.into_iter().enumerate().map(|(index, item)| match item {
        MenuItem::Action { id: command, label, checked, shortcut, icon, role, subtitle, .. } => {
            let key = action_key(&command);
            let glyph = if checked == Some(true) { Some(Glyph::Check.into()) } else { icon };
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
            let item = columns.row(format!("{id}-{key}"), glyph, label, shortcut, false);
            let item = if let Some(description) = description { item.description(description) } else { item };
            let item = if let Some(action) = action.clone() {
                state.item(item.on_tap(move |write| action(write, &command)), &key)
            } else {
                state.command_item(item, &key, command)
            };
            if let Some(checked) = checked { item.semantic_role(SemanticRole::Toggle).checked(checked) } else { item }
        }
        MenuItem::Submenu { menu, .. } => {
            let key = submenu_key(index);
            let item_id = format!("{id}-{key}");
            let rows = build.list_from(choices(&menu));
            let submenu = MenuState::new(build, false, rows);
            let label = text(menu.name.clone()).min_width(0).grow(1.0).text_overflow(TextOverflow::Ellipsis);
            let item = columns.row(item_id.clone(), None, label, None, true);
            let action = action.clone();
            state.submenu(item, &key, submenu, move |build, submenu| {
                items(build, menu_surface(route), &item_id, submenu, menu.clone(), route, action.clone())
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
    fn new(menu: &MenuModel) -> Self {
        let mut columns = Self { leading: false, shortcut: false, trailing: false, chevron: Glyph::Right.into() };
        for item in &menu.items {
            match item {
                MenuItem::Action { checked, shortcut, icon, .. } => {
                    columns.leading |= checked.is_some() || icon.is_some();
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
            .for_input_mode(InputMode::Touch, |style| style.min_height(44.0))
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
