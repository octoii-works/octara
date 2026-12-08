//! Native menu and prompt replies delivered to the application model.

use super::section;
use octara::prelude::*;
use octara_ui::button;

pub(super) fn action(id: &str, label: &str, checked: Option<bool>) -> MenuItem {
    MenuItem::Action {
        id: id.to_owned(),
        label: label.to_owned(),
        enabled: true,
        checked,
        shortcut: None,
        icon: None,
        role: Default::default(),
        subtitle: None,
    }
}

#[ui]
pub fn view(cx: &mut BuildCx<'_>) -> El {
    let wrap = cx.signal(true);
    let status = cx.signal("Right-click the box, or press Delete…".to_owned());
    section("Menus and prompts")
        .width(320)
        .child(
            hstack()
                .test_id("menu-target")
                .height(80)
                .corner_radius(RadiusToken::Large)
                .background(ColorToken::Surface)
                .border(1)
                .border_color(ColorToken::Border)
                .align(octara::Align::Center)
                .distribute(octara::Distribute::Center)
                .child(text("Right-click here").foreground(ColorToken::LabelSecondary))
                .on_secondary_press(move |w, pos| {
                    let menu = Menu {
                        name: "Box".into(),
                        items: vec![action("copy", "Copy", None), MenuItem::Separator, action("wrap", "Wrap lines", Some(w.get(wrap)))],
                    };
                    w.popup_menu(menu, pos, move |w, picked| {
                        if picked.as_deref() == Some("wrap") {
                            w.update(wrap, |value| *value = !*value);
                        }
                        w.set(status, format!("Menu: {}", picked.as_deref().unwrap_or("dismissed")));
                    });
                }),
        )
        .child(
            button("Delete…")
                .test_id("delete")
                .on_tap(move |w| {
                    let modal = ModalRequest::Alert {
                        presentation: AlertPresentation::Dialog,
                        level: AlertLevel::Warning,
                        message: "Delete this note?".into(),
                        detail: Some("It cannot be undone.".into()),
                        buttons: vec![
                            AlertButton::new("Cancel").role(MenuItemRole::Cancel),
                            AlertButton::new("Delete").role(MenuItemRole::Destructive),
                        ],
                    };
                    w.present_modal(modal, move |w, result| {
                        w.set(
                            status,
                            match result {
                                ModalResult::Alert(Some(1)) => "Prompt: deleted",
                                ModalResult::Alert(Some(_)) => "Prompt: kept",
                                _ => "Prompt: dismissed",
                            }
                            .to_owned(),
                        );
                    });
                })
                .build()
                .align_self(AlignItems::Start),
        )
        .child(
            text(move |r: &mut ReadCx<'_>| format!("{} (wrap {})", r.get(status), if r.get(wrap) { "on" } else { "off" })).test_id("said"),
        )
}
