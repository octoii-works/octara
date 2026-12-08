//! Kit styling for caller-authored elements and Headless parts.

use crate::{ButtonVariant, ControlSize, TOUCH_TARGET};
use octara::prelude::*;
use octara_headless::action::interactive;

pub(crate) const REGULAR_HEIGHT_STEPS: f32 = 6.5;

/// Gives a control a keyboard-visible focus outline and disabled styling.
pub fn focus_outline<C>(element: El<C>) -> El<C> {
    outline(element, State::FOCUS_VISIBLE)
}

/// Gives an editor a keyboard-visible focus outline.
pub fn input_outline<C>(element: El<C>) -> El<C> {
    outline(element, State::FOCUS_VISIBLE)
}

/// Gives a compound input a shared focus ring when any child has focus.
pub fn input_group_outline<C>(element: El<C>) -> El<C> {
    outline(element, State::FOCUS_WITHIN)
}

fn outline<C>(element: El<C>, state: State) -> El<C> {
    element
        .animation(Animation::ease_out(0.14))
        .ring(2)
        .ring_color(ColorToken::Focus.alpha(0.0))
        .for_state(state, |p| p.ring_color(ColorToken::Focus.alpha(0.55)))
        .disabled_style(|p| p.opacity(0.5))
}

pub(crate) enum ActionChrome {
    Button(ButtonVariant, ControlSize),
    Icon,
}

pub(crate) fn action_chrome<C>(element: El<C>, kind: ActionChrome, shape: Shape) -> El<C> {
    let element = focus_outline(interactive::button(element)).align(Align::Center).distribute(Distribute::Center).shape(shape);
    let ActionChrome::Button(variant, size) = kind else {
        return element
            .size(spacing_steps(6.0))
            .fixed()
            .for_input_mode(InputMode::Touch, |p| p.min_width(TOUCH_TARGET).min_height(TOUCH_TARGET))
            .when(StyleCondition::Terminal, |p| p.size(spacing_steps(7.0)))
            .foreground(ColorToken::LabelSecondary)
            .hover(|p| p.background(ColorToken::FillHover).foreground(ColorToken::Label).animation(Animation::fade(0.05)))
            .pressed(|p| p.background(ColorToken::FillPressed));
    };
    let element = action_metrics(element, size).font_weight(500).foreground(ColorToken::Label);
    match variant {
        ButtonVariant::Primary => element
            .background(ColorToken::Accent)
            .foreground(ColorToken::OnAccent)
            .pressed(|style| style.background(ColorToken::AccentPressed))
            .when(StyleCondition::InactiveWindow, |p| p.background(ColorToken::FillPressed).foreground(ColorToken::Label))
            .when(StyleCondition::InactiveState(State::BUSY), |p| p.background(ColorToken::Accent).foreground(ColorToken::OnAccent)),
        ButtonVariant::Secondary => bezel(element),
        ButtonVariant::Ghost => element
            .background(Color::TRANSPARENT)
            .animation(Animation::fade(0.12))
            .hover(|p| p.background(ColorToken::FillHover).animation(Animation::fade(0.05)))
            .pressed(|p| p.background(ColorToken::FillPressed)),
        ButtonVariant::Destructive => element
            .background(ColorToken::Danger.alpha(0.10))
            .foreground(ColorToken::Danger)
            .hover(|p| p.background(ColorToken::Danger.alpha(0.16)))
            .pressed(|p| p.background(ColorToken::Danger.alpha(0.22))),
    }
}

fn bezel<C>(element: El<C>) -> El<C> {
    element
        .background(ColorToken::Fill)
        .border(0)
        .shadow(Elevation::Subtle)
        .when(StyleCondition::Terminal, |p| p.shadow(Shadows::None))
        .hover(|p| p.background(ColorToken::FillHover))
        .pressed(|p| p.background(ColorToken::FillPressed))
}

pub(crate) fn button_part<C>(element: El<C>, size: ControlSize, variant: ButtonVariant) -> El<C> {
    action_chrome(element, ActionChrome::Button(variant, size), Shape::Concentric)
}

fn action_metrics<C>(element: El<C>, size: ControlSize) -> El<C> {
    let (height, horizontal, vertical, touch_horizontal, font) = match size {
        ControlSize::Small => (5.5, 2.0, 0.5, 2.0, Font::Caption),
        ControlSize::Regular => (REGULAR_HEIGHT_STEPS, 2.5, 0.75, 3.0, Font::Subheadline),
        ControlSize::Large => (8.5, 3.5, 1.5, 4.0, Font::Body),
    };
    let element = element
        .padding(Edges::horizontal(spacing_steps(horizontal)))
        .padding(Edges::vertical(spacing_steps(vertical)))
        .min_height(spacing_steps(height))
        .when(StyleCondition::Touch, |p| {
            p.min_width(TOUCH_TARGET).min_height(TOUCH_TARGET).padding(Edges::xy(spacing_steps(touch_horizontal), spacing_steps(3.0)))
        })
        .font_size(font);
    terminal_row(element)
}

pub(crate) fn terminal_row<C>(element: El<C>) -> El<C> {
    element
        .when(StyleCondition::Terminal, |p| p.padding(Edges::xy(spacing_steps(1.0), 0.0)).min_height(1))
        .when(StyleCondition::TerminalLogicalPixels, |p| p.min_height(16))
}

/// Gives the surface a radius and inset that its descendants inherit.
pub fn concentric<C>(element: El<C>, radius: RadiusToken, padding_steps: f32) -> El<C> {
    element.corner_radius(radius).padding(spacing_steps(padding_steps))
}

pub(crate) enum SurfaceChrome {
    Solid,
    Glass,
}

pub(crate) fn surface_chrome<C>(element: El<C>, kind: SurfaceChrome, elevation: Elevation) -> El<C> {
    let element = element.shape(Shape::Concentric).shadow(elevation).foreground(ColorToken::Label);
    match kind {
        SurfaceChrome::Solid => element.background(ColorToken::Elevated).border(hairline()).border_color(ColorToken::Border),
        SurfaceChrome::Glass => element.material(Material::GlassRegular),
    }
}

/// Styles a raised surface with a theme-defined elevation and edge.
pub fn elevated_surface<C>(element: El<C>) -> El<C> {
    surface_chrome(element, SurfaceChrome::Solid, Elevation::Floating)
}

/// Styles the surface of an anchored popup.
pub fn popup_surface<C>(element: El<C>) -> El<C> {
    surface_chrome(element, SurfaceChrome::Glass, Elevation::Floating)
        .padding(8)
        .spacing(spacing_steps(2.0))
        .animation(Animation::snappy())
        .transition(Transition::popover())
}

pub(crate) enum FieldChrome {
    Outlined(State),
    Plain,
}

pub(crate) fn field_chrome<C>(element: El<C>, kind: FieldChrome) -> El<C> {
    match kind {
        FieldChrome::Outlined(focus) => outline(element, focus)
            .background(ColorToken::ControlSurface)
            .border(hairline())
            .border_color(ColorToken::Border)
            .shape(Shape::Concentric)
            .when(StyleCondition::Terminal, |p| p.background(ColorToken::Fill).border(0)),
        FieldChrome::Plain => element.background(Color::TRANSPARENT).border(0).ring(0),
    }
}

pub(crate) fn field_trigger(element: El, size: ControlSize) -> El {
    action_metrics(bezel(focus_outline(interactive::button(element))).shape(Shape::Concentric).align(Align::Center), size)
}

/// Applies the Kit surface, border and focus ring to a standalone editor.
pub fn editor_style(editor: TextInput) -> TextInput {
    field_chrome(editor_content(editor), FieldChrome::Outlined(State::FOCUS_VISIBLE))
}

/// Styles an editor embedded in a compound input with its own surface and focus ring.
pub fn plain_editor_style(editor: TextInput) -> TextInput {
    field_chrome(editor_content(editor), FieldChrome::Plain)
}

pub(crate) fn editor_content(editor: TextInput) -> TextInput {
    editor
        .padding(Edges::xy(spacing_steps(2.0), spacing_steps(0.75)))
        .min_height(spacing_steps(REGULAR_HEIGHT_STEPS))
        .for_input_mode(InputMode::Touch, |p| p.padding(spacing_steps(3.0)).min_height(TOUCH_TARGET).min_width(TOUCH_TARGET))
        .font(Font::Subheadline)
        .foreground(ColorToken::Label)
        .background(Color::TRANSPARENT)
        .when(StyleCondition::Terminal, |p| p.padding(Edges::xy(spacing_steps(1.0), 0.0)).min_height(Length::Auto))
}

pub(crate) enum TrackChrome {
    Segmented,
    Range,
    Switch,
}

pub(crate) fn track_chrome(element: El, kind: TrackChrome) -> El {
    let element = element.background(ColorToken::Recessed);
    match kind {
        TrackChrome::Segmented => element
            .shape(Shape::Concentric)
            .border(0)
            .padding(2)
            .when(StyleCondition::Terminal, |p| p.spacing(3).border(hairline()).border_color(ColorToken::Border)),
        TrackChrome::Range => element.shape(Shape::Capsule),
        TrackChrome::Switch => element
            .shape(Shape::Capsule)
            .for_state(State::CHECKED, |p| p.background(ColorToken::Accent))
            .when(StyleCondition::InactiveState(State::CHECKED), |p| p.background(ColorToken::LabelTertiary)),
    }
}

pub(crate) enum ThumbChrome {
    Segment,
    Tab,
    Knob,
    Fill,
}

pub(crate) fn thumb_chrome(element: El, kind: ThumbChrome) -> El {
    match kind {
        ThumbChrome::Fill => element
            .shape(Shape::Capsule)
            .background(ColorToken::Accent)
            .when(StyleCondition::InactiveWindow, |p| p.background(ColorToken::LabelTertiary)),
        ThumbChrome::Tab => element.shape(Shape::Concentric).background(ColorToken::FillHover),
        ThumbChrome::Segment => element
            .shape(Shape::Concentric)
            .background(ColorToken::Elevated)
            .border(0)
            .shadow(Elevation::Subtle)
            .when(StyleCondition::Terminal, |p| {
                p.background(ColorToken::ControlSurface).border(hairline()).border_color(ColorToken::ControlBorder)
            }),
        ThumbChrome::Knob => element
            .shape(Shape::Circle)
            .background(Color::WHITE)
            .border(hairline())
            .border_color(ColorToken::ControlBorder)
            .shadow(Elevation::Subtle),
    }
}

pub(crate) enum CheckableKind {
    Checkbox,
    Radio,
}

pub(crate) fn checkable_chrome(element: El, kind: CheckableKind) -> El {
    let element = match kind {
        CheckableKind::Checkbox => element.corner_radius(RadiusToken::ExtraSmall),
        CheckableKind::Radio => element.shape(Shape::Circle),
    };
    element
        .background(ColorToken::ControlSurface)
        .border(1.0)
        .border_color(ColorToken::Outline)
        .for_state(State::CHECKED, |p| p.background(ColorToken::Accent).border_color(ColorToken::Accent))
        .when(StyleCondition::InactiveState(State::CHECKED), |p| {
            p.background(ColorToken::LabelTertiary).border_color(ColorToken::LabelTertiary)
        })
}

/// Styles the scrolling container that holds a picker's options.
pub fn option_list<C>(element: El<C>) -> El<C> {
    element.spacing(spacing_steps(0.5)).shrink(1.0).scroll(octara::Axis::Vertical)
}

/// Styles a picker's option, including its selected, disabled and hover states.
pub fn option_row<C>(element: El<C>) -> El<C> {
    element
        .fill_width()
        .min_width(0)
        .shrink(0.0)
        .padding(octara::Edges::horizontal(spacing_steps(3.0)))
        .padding(octara::Edges::vertical(spacing_steps(1.5)))
        .for_input_mode(InputMode::Touch, |p| p.min_height(TOUCH_TARGET))
        .shape(Shape::Concentric)
        .monospaced_digits(true)
        .font(Font::Subheadline)
        .font_weight(500)
        .foreground(ColorToken::Label)
        .for_state(State::SELECTED, |p| p.foreground(ColorToken::Accent))
        .disabled_style(|p| p.opacity(0.5))
        .hover(|p| p.background(ColorToken::FillHover))
}
