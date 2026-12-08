//! Modal and anchored overlays with their standard Kit behavior.

use super::Controls;
use crate::artwork;
use octara::prelude::*;
use octara_ui::{
    ContextMenuState, MenuState, ModalAction, OverlayExt, PopupOptions, SheetEdge, button, context_menu, form_row, icon_button, switch,
    text_field, tooltip,
};

pub(super) fn view(build: &mut BuildCx<'_>, controls: Controls) -> El {
    let dialog_open = build.signal(false);
    let alert_open = build.signal(false);
    let reset_open = build.signal(false);
    let bottom_open = build.signal(false);
    let popover_open = build.signal(false);
    let reviewed = build.signal(false);
    let note = build.signal("Review note".to_owned());
    let notify = build.signal(true);
    let saved = build.signal(("Review note".to_owned(), true));
    build.watch(
        move |read| read.get(dialog_open),
        move |write, open, _| {
            if *open {
                let (title, enabled) = write.get(saved);
                write.set(note, title);
                write.set(notify, enabled);
            }
        },
    );
    let actions = MenuState::new(build, false, move |read| {
        let reviewed = read.get(reviewed);
        Menu {
            name: "Review note actions".to_owned(),
            items: vec![
                MenuItem::Action {
                    id: "storybook.review".to_owned(),
                    label: "Mark as reviewed".to_owned(),
                    enabled: !reviewed,
                    checked: Some(reviewed),
                    shortcut: None,
                    icon: None,
                    role: Default::default(),
                    subtitle: None,
                },
                MenuItem::Action {
                    id: "storybook.reopen".to_owned(),
                    label: "Reopen review".to_owned(),
                    enabled: reviewed,
                    checked: None,
                    shortcut: None,
                    icon: None,
                    role: Default::default(),
                    subtitle: None,
                },
            ],
        }
    });
    let context_state = ContextMenuState::new(build, actions);

    vstack()
        .test_id("storybook-overlays")
        .relative()
        .fill_width()
        .spacing(spacing_steps(4.0))
        .on_command("storybook.review", move |write| {
            write.set(reviewed, true);
            controls.report(write, "Note marked as reviewed");
        })
        .on_command("storybook.reopen", move |write| {
            write.set(reviewed, false);
            controls.report(write, "Review reopened");
        })
        .child(
            panel("Modal presentations").child(
                hstack()
                    .wrap(FlexWrap::Wrap)
                    .align(Align::Center)
                    .spacing(spacing_steps(2.0))
                    .child(launch(controls, "Form sheet", "storybook-overlays-open-dialog", dialog_open))
                    .child(launch(controls, "Bottom sheet", "storybook-overlays-open-bottom", bottom_open))
                    .child(launch(controls, "Alert", "storybook-overlays-open-alert", alert_open))
                    .child(launch(controls, "Destructive alert", "storybook-overlays-open-reset", reset_open)),
            ),
        )
        .child(panel("Glass popover").child(glass_stage(controls, popover_open)))
        .child(
            hstack()
                .wrap(FlexWrap::Wrap)
                .align(Align::Stretch)
                .spacing(spacing_steps(4.0))
                .child(context_example(controls, context_state, reviewed).grow(1.0).basis(280.0).min_width(0))
                .child(tooltip_example(controls).grow(1.0).basis(240.0).min_width(0)),
        )
        .sheet(dialog_open.into(), move |sheet| {
            sheet
                .test_id("storybook-overlays-dialog")
                .title("Review details")
                .description("Choose how this note appears to your reviewers.")
                .leading_action("Restore defaults", move |write| {
                    write.set(note, "Review note".to_owned());
                    write.set(notify, true);
                })
                .cancel_action("Cancel")
                .primary_action_config(
                    ModalAction::new("Save", move |write| {
                        let details = (write.get(note), write.get(notify));
                        write.set(saved, details);
                        controls.report(write, "Review details saved");
                    })
                    .test_id("storybook-overlays-dialog-done"),
                )
                .content(move |_| {
                    vstack()
                        .spacing(spacing_steps(3.0))
                        .child(form_row("Note title").control(text_field(note.into()).label("Note title").fill_width().build()))
                        .child(
                            hstack()
                                .fill_width()
                                .align(Align::Center)
                                .distribute(Distribute::Between)
                                .child(text("Notify reviewers").font(Font::Subheadline).font_weight(500))
                                .child(switch(notify.into()).label("Notify reviewers")),
                        )
                })
        })
        .edge_sheet(bottom_open.into(), SheetEdge::Bottom, move |sheet| {
            sheet
                .test_id("storybook-overlays-bottom")
                .title("Reviewer access")
                .cancel_action("Cancel")
                .primary_action("Done", move |write| controls.report(write, "Reviewer access confirmed"))
                .content(|_| text("Workspace members can view and comment on this note.").font(Font::Body))
        })
        .alert(alert_open.into(), move |alert| {
            alert
                .test_id("storybook-overlays-alert")
                .title("Mark as reviewed?")
                .description("Workspace members will see that this note has been reviewed.")
                .cancel_action("Cancel")
                .primary_action("Mark reviewed", move |write| {
                    write.set(reviewed, true);
                    controls.report(write, "Note marked as reviewed");
                })
        })
        .alert(reset_open.into(), move |alert| {
            alert
                .test_id("storybook-overlays-reset")
                .title("Reset review?")
                .description("This clears the reviewed status of the sample note.")
                .cancel_action("Cancel")
                .destructive_action("Reset", move |write| {
                    write.set(reviewed, false);
                    controls.report(write, "Review reset");
                })
        })
}

fn launch(controls: Controls, label: &'static str, id: &'static str, open: Signal<bool>) -> View {
    keyed(
        move |read| read.get(controls.size) as u8,
        move |build, _| {
            button(label)
                .test_id(id)
                .control_size(build.sample(controls.size))
                .disabled(controls.disabled)
                .on_tap(move |write| write.set(open, true))
        },
    )
}

fn glass_stage(controls: Controls, open: Signal<bool>) -> El {
    let backdrop =
        linear_gradient(105.0, linear_color_stop(ColorToken::AccentSubtle, 0.0), linear_color_stop(ColorToken::FillPressed, 1.0));
    let popover = button(move |read: &mut ReadCx<'_>| if read.get(open) { "Close popover" } else { "Open popover" })
        .leading(icon(artwork::stack()))
        .primary()
        .disabled(controls.disabled)
        .build()
        .popover(open.into(), move |popover| {
            popover
                .test_id("storybook-overlays-glass")
                .popup(PopupOptions::default().placement(Placement::BELOW.align(Align::End)).width(236.0))
                .on_tap(move |write| {
                    let event = if write.get(open) { "Popover opened" } else { "Popover closed" };
                    controls.report(write, event);
                })
                .content(move |build| {
                    vstack()
                        .spacing(spacing_steps(2.0))
                        .padding(spacing_steps(2.0))
                        .child(text("Review visibility").font(Font::Headline))
                        .child(text("Workspace members can view this note.").font(Font::Subheadline).foreground(ColorToken::LabelSecondary))
                        .child(button("Done").test_id("storybook-overlays-glass-done").control_size(build.sample(controls.size)).on_tap(
                            move |write| {
                                write.set(open, false);
                                controls.report(write, "Popover closed");
                            },
                        ))
                })
        });

    hstack()
        .test_id("storybook-overlays-glass-stage")
        .relative()
        .height(192.0)
        .background(backdrop)
        .corner_radius(RadiusToken::Medium)
        .child(
            hstack()
                .absolute()
                .right(204.0)
                .top(70.0)
                .size(70.0)
                .shape(Shape::Capsule)
                .background(ColorToken::Accent.alpha(0.55))
                .decorative(),
        )
        .child(
            hstack()
                .absolute()
                .right(84.0)
                .top(83.0)
                .width(142.0)
                .height(48.0)
                .corner_radius(RadiusToken::Large)
                .background(ColorToken::Surface.alpha(0.70))
                .decorative(),
        )
        .child(hstack().absolute().top(12.0).right(12.0).child(popover))
}

fn context_example(controls: Controls, state: ContextMenuState, reviewed: Signal<bool>) -> El {
    panel("Context menu")
        .child(
            context_menu(state).test_id("storybook-overlays-context").trigger(
                button(move |read: &mut ReadCx<'_>| if read.get(reviewed) { "Review note · Reviewed" } else { "Review note" })
                    .leading(icon(artwork::note()))
                    .disabled(controls.disabled)
                    .align_self(AlignItems::Start)
                    .build(),
            ),
        )
        .child(text("Right-click the note or press Shift+F10.").font(Font::Subheadline).foreground(ColorToken::LabelSecondary))
}

fn tooltip_example(controls: Controls) -> El {
    panel("Tooltip").child(
        hstack().align(Align::Center).spacing(spacing_steps(2.0)).child(
            tooltip("Reviewers can comment on the note.").group("storybook-overlays-tooltips").trigger(
                icon_button(artwork::info())
                    .test_id("storybook-overlays-tooltip")
                    .label("Reviewer permissions")
                    .disabled(controls.disabled)
                    .build(),
            ),
        ),
    )
}

fn panel(title: &str) -> El {
    vstack()
        .spacing(spacing_steps(3.0))
        .padding(spacing_steps(4.0))
        .background(ColorToken::Surface)
        .corner_radius(RadiusToken::Large)
        .border(1.0)
        .border_color(ColorToken::Border)
        .child(text(title).font(Font::Headline).semantic_role(SemanticRole::Heading).level(2))
}
