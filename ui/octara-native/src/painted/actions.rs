use octara::prelude::*;

#[derive(Clone, Copy)]
pub(crate) enum Emphasis {
    Secondary,
    Primary,
    Ghost,
    Destructive,
}

pub(crate) fn focus_outline<C>(element: El<C>) -> El<C> {
    element
        .animation(Animation::ease_out(0.14))
        .ring(2)
        .ring_color(ColorToken::Focus.alpha(0.0))
        .focus_visible(|style| style.ring_color(ColorToken::Focus.alpha(0.55)))
        .disabled_style(|style| style.opacity(0.5))
}

pub(crate) fn button(label: impl IntoText, emphasis: Emphasis) -> El {
    button_content(text(label).select_none().min_width(0), emphasis)
}

pub(crate) fn button_content(content: El, emphasis: Emphasis) -> El {
    let element = focus_outline(octara_headless::action::interactive::button(
        hstack().select_none().align(Align::Center).distribute(Distribute::Center).child(content),
    ))
    .text_align(TextAlign::Center)
    .shape(Shape::Concentric)
    .padding(Edges::xy(spacing_steps(2.5), spacing_steps(0.75)))
    .min_height(spacing_steps(6.5))
    .for_input_mode(InputMode::Touch, |style| style.min_width(44.0).min_height(44.0).padding(spacing_steps(3.0)))
    .when(StyleCondition::Terminal, |style| style.min_height(1).padding(Edges::horizontal(spacing_steps(1.0))))
    .when(StyleCondition::TerminalLogicalPixels, |style| style.min_height(16))
    .font_size(Font::Subheadline)
    .font_weight(500)
    .foreground(ColorToken::Label)
    .animation(if matches!(emphasis, Emphasis::Ghost) { Animation::fade(0.12) } else { Animation::snappy_with(0.18, 0.0) })
    .pressed(|style| style.style(StyleProp::PressScale(None)).animation(Animation::ease_out(0.06)));
    match emphasis {
        Emphasis::Secondary => element
            .background(ColorToken::Fill)
            .shadow(Elevation::Subtle)
            .when(StyleCondition::Terminal, |style| style.shadow(Shadows::None))
            .hover(|style| style.background(ColorToken::FillHover))
            .pressed(|style| style.background(ColorToken::FillPressed)),
        Emphasis::Primary => element
            .background(ColorToken::Accent)
            .foreground(ColorToken::OnAccent)
            .pressed(|style| style.background(ColorToken::AccentPressed))
            .when(StyleCondition::InactiveWindow, |style| style.background(ColorToken::FillPressed).foreground(ColorToken::Label)),
        Emphasis::Ghost => element
            .background(Color::TRANSPARENT)
            .hover(|style| style.background(ColorToken::FillHover))
            .pressed(|style| style.background(ColorToken::FillPressed)),
        Emphasis::Destructive => element
            .background(ColorToken::Danger.alpha(0.10))
            .foreground(ColorToken::Danger)
            .hover(|style| style.background(ColorToken::Danger.alpha(0.16)))
            .pressed(|style| style.background(ColorToken::Danger.alpha(0.22))),
    }
}

/// Attach activation feedback to an authored fallback action.
pub(crate) fn activate(element: El, action: impl Fn(&mut WriteCx<'_>) + 'static) -> El {
    element.on_tap(move |write| {
        write.notify_module(HapticToken::ImpactLight);
        action(write);
    })
}
