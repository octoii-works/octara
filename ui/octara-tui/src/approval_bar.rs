use crate::{BorderStyle, TuiTheme, controls::button_surface, panel};
use octara::prelude::*;

/// A decision the application can apply to its pending request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalDecision {
    ApproveOnce,
    ApproveAlways,
    Deny,
}

/// An inline, nonmodal approval bar. Mount it below the content while a request is pending.
///
/// The `y`, `a`, and `n` shortcuts work while one of the bar's buttons has focus.
/// The application owns the pending request and handles dismissal after a decision.
pub fn approval_bar(message: impl IntoText, on_decision: impl Fn(&mut WriteCx<'_>, ApprovalDecision) + Clone + 'static) -> El {
    use ApprovalDecision::*;
    let actions = [('y', ApproveOnce, "Approve once"), ('a', ApproveAlways, "Always approve"), ('n', Deny, "Deny")];
    let buttons = actions.map(|(key, decision, label)| {
        let select = on_decision.clone();
        let shortcut = on_decision.clone();
        let mut keycap = text(key.to_string()).font_weight(Weight::Bold).decorative();
        if decision == ApproveAlways {
            keycap = keycap.style_in_env(|read, env, patch| patch.foreground(TuiTheme::read(read, env).accent));
        }
        button_surface(move |write| select(write, decision))
            .spacing(1)
            .child(keycap)
            .child(text(label))
            .label(label)
            .style_in_env(move |read, env, patch| {
                let theme = TuiTheme::read(read, env);
                let (surface, foreground) = match decision {
                    ApproveOnce => (theme.accent_surface, theme.accent_foreground),
                    ApproveAlways => (theme.elevated, theme.primary),
                    Deny => (theme.elevated, theme.danger),
                };
                patch.background(surface).foreground(foreground)
            })
            .on_key(move |write, event| {
                if !event.modifiers.is_empty() {
                    return false;
                }
                let Some((_, decision, _)) = actions.iter().find(|(key, _, _)| event.key == Key::Char(*key)) else { return false };
                if !event.repeat {
                    shortcut(write, *decision);
                }
                true
            })
    });
    panel(BorderStyle::LeftBar, None)
        .min_width(0)
        .shrink(0.0)
        .padding(Edges::horizontal(Length::Px(1.0)))
        .style_in_env(|read, env, patch| patch.border_color(TuiTheme::read(read, env).warning))
        .semantic_role(SemanticRole::Region)
        .semantic_label("Approval required")
        .semantic_action("decide", "decide(approve_once | approve_always | deny)", move |write, args| {
            let decision = match args.and_then(SemanticValue::as_str) {
                Some("approve_once") => ApproveOnce,
                Some("approve_always") => ApproveAlways,
                Some("deny") => Deny,
                _ => return false,
            };
            on_decision(write, decision);
            true
        })
        .child(text(message).min_width(0).style_in_env(|read, env, patch| patch.foreground(TuiTheme::read(read, env).secondary)))
        .child(hstack().fill_width().min_width(0).spacing(1).wrap(octara::FlexWrap::Wrap).children(buttons))
}
