use std::rc::Rc;

use octara::prelude::*;
use octara_headless::overlay::command_menu::CommandMenuState;

use super::{DETAIL_ACTION, Dispatch, Entry, EntryKey, NativeListEvent, NativeListStyle, NativeRowAccessory, Projection, VisibleRow};
use crate::{
    modals,
    painted::{
        Glyph,
        actions::{Emphasis, activate, button, focus_outline},
    },
};

pub(super) fn viewport(build: &mut BuildCx<'_>, projection: Projection, style: NativeListStyle, id: &str, dispatch: Dispatch) -> El {
    let state = dispatch.state;
    let entries = build.derive_list(move |read| {
        read.with(state, |snapshot| {
            snapshot.entries.iter().map(|(key, entry)| (key.clone(), (snapshot.window.revision, entry.clone()))).collect()
        })
    });
    let scroll = vstack().fill().min_height(0.0).scroll(Axis::Vertical).test_id(format!("{id}-viewport"));
    let scroll = if dispatch.refreshable {
        let dispatch = dispatch.clone();
        let pull = build.signal(None);
        scroll.on_overscroll(move |write, event| match event.phase {
            GesturePhase::Started | GesturePhase::Changed if event.displacement.y <= -48.0 => {
                if write.get(pull).is_none() {
                    let revision = write.with(dispatch.state, |snapshot| snapshot.window.revision);
                    write.set(pull, Some(revision));
                }
            }
            GesturePhase::Ended => {
                if let Some(revision) = write.get(pull) {
                    write.set(pull, None);
                    if event.displacement.y <= -48.0 {
                        dispatch.event(write, &NativeListEvent::Refresh { revision });
                    }
                }
            }
            GesturePhase::Cancelled => write.set(pull, None),
            _ => {}
        })
    } else {
        scroll
    };
    let refresh = dispatch.refreshable.then(|| {
        let refreshing = dispatch.refreshing;
        let disabled = dispatch.disabled;
        let dispatch = dispatch.clone();
        activate(
            button(move |read: &mut ReadCx<'_>| if read.get(refreshing) { "Refreshing…" } else { "Refresh" }, Emphasis::Ghost)
                .test_id(format!("{id}-refresh")),
            move |write| dispatch.refresh(write),
        )
        .disabled(move |read: &mut ReadCx<'_>| read.get(disabled) || read.get(refreshing))
    });
    let id = Rc::<str>::from(id);
    let rows = virtual_each(entries, VirtualOptions { estimated_row_height: 40.0, ..Default::default() }, move |_, key, row| {
        let id = row_test_id(&id, key);
        let dispatch = dispatch.clone();
        hstack().fill_width().min_width(0.0).child(keyed(
            move |read| read.try_get(row).map_or(0, |(revision, _)| revision),
            move |build, _| {
                let Some((revision, entry)) = build.read(|read| read.try_get(row)) else { return hstack() };
                match entry {
                    Entry::Header(title) => header(projection, style, &id, title),
                    Entry::Row(row) => row_view(build, projection, style, &id, revision, &row, dispatch.clone()),
                }
            },
        ))
    });
    vstack().fill().min_width(0.0).child(refresh).child(scroll.child(rows))
}

fn row_test_id(list: &str, key: &EntryKey) -> String {
    match key {
        EntryKey::Header(id, 0) => format!("{list}-section-{id}"),
        EntryKey::Row(id, 0) => format!("{list}-row-{id}"),
        EntryKey::Header(id, occurrence) => format!("{list}-section-{id}-{occurrence}"),
        EntryKey::Row(id, occurrence) => format!("{list}-row-{id}-{occurrence}"),
    }
}

fn header(projection: Projection, style: NativeListStyle, id: &str, title: String) -> El {
    text(title)
        .test_id(id.to_owned())
        .semantic_role(SemanticRole::Heading)
        .select_none()
        .fill_width()
        .font(Font::Caption)
        .foreground(ColorToken::LabelSecondary)
        .style_with(move |read, patch| {
            let (inset, _, _) = metrics(projection.look(read), style);
            patch.padding(Edges::xy(inset, 6.0))
        })
}

fn row_view(
    build: &mut BuildCx<'_>,
    projection: Projection,
    style: NativeListStyle,
    id: &str,
    revision: u64,
    row: &VisibleRow,
    dispatch: Dispatch,
) -> El {
    let row_id = Rc::<str>::from(row.id.as_str());
    let depth = row.depth.min(12) as f32;
    let has_children = row.has_children;
    let expanded = row.expanded;
    let enabled = row.enabled
        && build.read(|read| read.with(dispatch.state, |snapshot| snapshot.rows.get(row_id.as_ref()).is_some_and(Option::is_some)));
    let disabled = dispatch.disabled;
    let blocked = move |read: &mut ReadCx<'_>| !enabled || read.get(disabled);
    let selection = dispatch.selected;
    let selected = {
        let row_id = row_id.clone();
        move |read: &mut ReadCx<'_>| read.with(selection, |selected| selected.as_deref() == Some(row_id.as_ref()))
    };
    let select = {
        let row_id = row_id.clone();
        let dispatch = dispatch.clone();
        move |write: &mut WriteCx<'_>| dispatch.event(write, &NativeListEvent::Select { id: row_id.to_string(), revision })
    };
    let expand = {
        let row_id = row_id.clone();
        let dispatch = dispatch.clone();
        move |write: &mut WriteCx<'_>, expanded: bool| {
            dispatch.event(write, &NativeListEvent::Expand { id: row_id.to_string(), expanded, revision });
        }
    };
    let disclosure = has_children.then(|| {
        let glyph = if expanded { Glyph::Down } else { Glyph::Right };
        let label = if expanded { "Collapse" } else { "Expand" };
        let expand = expand.clone();
        activate(
            crate::painted::actions::button_content(icon(glyph.into()).size(14.0), Emphasis::Ghost)
                .test_id(format!("{id}-disclosure"))
                .label(label),
            move |write| expand(write, !expanded),
        )
        .disabled(blocked)
    });
    let label = vstack().min_width(0.0).grow(1.0).child(text(row.title.clone()).truncate().select_none()).child(
        row.subtitle
            .clone()
            .map(|subtitle| text(subtitle).font(Font::Caption).foreground(ColorToken::LabelSecondary).truncate().select_none()),
    );
    let accessory = if row.accessory == NativeRowAccessory::Detail {
        let dispatch = dispatch.clone();
        let row_id = row_id.clone();
        Some(
            activate(button("ⓘ", Emphasis::Ghost).label("Details").test_id(format!("{id}-detail")), move |write| {
                dispatch.event(write, &NativeListEvent::Action { id: row_id.to_string(), action: DETAIL_ACTION.into(), revision });
            })
            .disabled(blocked),
        )
    } else {
        accessory(row.accessory)
    };
    let content = focus_outline(hstack())
        .test_id(id.to_owned())
        .label(row.title.clone())
        .semantic_role(SemanticRole::Item)
        .selected(selected.clone())
        .expanded_state(has_children.then_some(expanded))
        .focusable()
        .disabled(blocked)
        .min_width(0.0)
        .fill_width()
        .align(Align::Center)
        .spacing(6.0)
        .hover(|style| style.background(ColorToken::FillHover))
        .on_tap(select.clone())
        .on_key(move |write, event| {
            if !event.modifiers.is_empty() {
                return false;
            }
            match event.key {
                Key::Enter | Key::Space => select(write),
                Key::Left if has_children && expanded => expand(write, false),
                Key::Right if has_children && !expanded => expand(write, true),
                _ => return false,
            }
            true
        })
        .style_with(move |read, patch| {
            let (inset, radius, height) = metrics(projection.look(read), style);
            let patch = patch
                .padding(Edges { left: Some((inset + depth * 14.0).into()), right: Some(inset.into()), ..Edges::default() })
                .min_height(height)
                .corner_radius(radius);
            if selected(read) { patch.background(ColorToken::Accent.alpha(0.17)) } else { patch.background(ColorToken::ControlSurface) }
        })
        .child(disclosure)
        .child(row.icon.clone().map(|glyph| icon(glyph).size(18.0).shrink(0.0).decorative()))
        .child(label)
        .child(accessory);
    let content = if let Some(subtitle) = &row.subtitle { content.description(subtitle.clone()) } else { content };
    let swipes = !row.swipe_actions.is_empty();
    let menu = action_menu(&row.swipe_actions, row.context_menu.as_ref(), id);
    if menu.items.is_empty() {
        return content;
    }
    let menu = CommandMenuState::new(build, false, move |_| menu.clone());
    let open = move |write: &mut WriteCx<'_>| {
        if !write.read(blocked) {
            menu.set_open(write, true);
        }
    };
    let action: modals::MenuAction = Rc::new(move |write, action| {
        dispatch.event(write, &NativeListEvent::Action { id: row_id.to_string(), action: action.to_owned(), revision });
    });
    let more = activate(button("⋯", Emphasis::Ghost).label("Row actions").test_id(format!("{id}-actions")), open).disabled(blocked);
    let content = hstack().fill_width().child(content.width(0.0).grow(1.0)).child(more).on_context_menu(move |write, _| {
        open(write);
        true
    });
    let content = if swipes {
        content.on_drag(move |write, drag| {
            let offset = drag.displacement;
            if drag.phase == DragPhase::End && offset.x < -48.0 && offset.x.abs() > offset.y.abs() {
                open(write);
            }
        })
    } else {
        content
    };
    modals::attach_with_action(build, menu, menu.anchor(content), id.to_owned(), |_| None, |_| false, Some(action))
}

fn metrics(look: PlatformLook, style: NativeListStyle) -> (f32, f32, f32) {
    let (inset, radius, height) = match look {
        PlatformLook::Apple => (10.0, 7.0, 34.0),
        PlatformLook::Fluent => (12.0, 4.0, 36.0),
        PlatformLook::Material => (16.0, 12.0, 48.0),
        PlatformLook::Neutral => (10.0, 5.0, 38.0),
    };
    match style {
        NativeListStyle::Plain => (inset, 0.0, height),
        NativeListStyle::InsetGrouped => (inset + 6.0, radius, height + 4.0),
        NativeListStyle::Sidebar => (inset, radius, height - 2.0),
    }
}

fn accessory(accessory: NativeRowAccessory) -> Option<El> {
    match accessory {
        NativeRowAccessory::None | NativeRowAccessory::Detail => None,
        NativeRowAccessory::Disclosure => Some(icon(Glyph::Right.into()).size(14.0).decorative()),
        NativeRowAccessory::Checkmark => Some(icon(Glyph::Check.into()).size(14.0).decorative()),
    }
}

fn action_menu(swipes: &[super::NativeListAction], context: Option<&Menu>, id: &str) -> Menu {
    let mut menu = context.cloned().unwrap_or_else(|| Menu { name: "Row actions".into(), items: Vec::new() });
    if !menu.items.is_empty() && !swipes.is_empty() {
        menu.items.push(MenuItem::Separator);
    }
    for action in swipes {
        if !menu.items.iter().any(|item| matches!(item, MenuItem::Action { id, .. } if *id == action.id)) {
            menu.items.push(MenuItem::Action {
                id: action.id.clone(),
                label: action.label.clone(),
                enabled: true,
                checked: None,
                shortcut: None,
                icon: None,
                role: if action.destructive { MenuItemRole::Destructive } else { MenuItemRole::Default },
                subtitle: None,
            });
        }
    }
    if menu.name.is_empty() {
        menu.name = id.to_owned();
    }
    menu
}
