use super::picker::{Picker, actions, picker_methods};
use crate::painted;
use octara::native_controls::ColorWellStyle;
use octara::prelude::*;
use octara_headless::locale::KitLocale;

/// A color picker controlled by its color binding.
#[must_use]
pub struct ColorPicker {
    picker: Picker,
    value: Binding<Color>,
    alpha: bool,
}

#[ui]
pub fn color_picker(value: impl Into<Binding<Color>>) -> ColorPicker {
    ColorPicker { picker: Picker::new("color-picker"), value: value.into(), alpha: false }
}

picker_methods!(ColorPicker);

impl ColorPicker {
    /// Offers an opacity channel along with the red, green, and blue channels.
    pub fn alpha(mut self, enabled: bool) -> Self {
        self.alpha = enabled;
        self
    }

    pub fn build(self, build: &mut BuildCx<'_>) -> El {
        self.build_with_style(build, ColorWellStyle::Expanded)
    }

    pub(crate) fn build_with_style(self, build: &mut BuildCx<'_>, style: ColorWellStyle) -> El {
        let Self { picker, value, alpha } = self;
        let caption = move |read: &mut ReadCx<'_>| hex(read.get(value), alpha);
        let label = KitLocale::get(build).color;
        let sample = swatch(move |read| read.get(value));
        let trigger = match style {
            ColorWellStyle::Minimal => painted::actions::button_content(sample, painted::actions::Emphasis::Secondary)
                .label(picker.label.clone().unwrap_or_else(|| label.to_owned())),
            ColorWellStyle::Expanded => picker.caption(label, caption, Some(sample)),
        }
        .semantic_value(caption);
        picker.build(
            build,
            trigger,
            |capabilities| capabilities.native_color_picker,
            move |write, at| ModalRequest::ColorPicker { at, spec: ColorPickerSpec { value: write.get(value), alpha } },
            move |write, result| {
                if let ModalResult::ColorPicker(Some(new)) = result {
                    commit(write, value, new, alpha);
                }
            },
            move |build, id, state| {
                let initial = build.sample(value);
                let draft = build.signal(initial);
                let locale = KitLocale::get(build);
                let channels = [("red", locale.red), ("green", locale.green), ("blue", locale.blue), ("alpha", locale.opacity)];
                let channels = channels
                    .into_iter()
                    .take(if alpha { 4 } else { 3 })
                    .enumerate()
                    .map(|(index, (part, label))| {
                        let channel = build.binding(
                            move |read| read.get(draft).components[index].clamp(0.0, 1.0) as f64,
                            move |write, channel| {
                                let mut components = write.get(draft).components;
                                components[index] = channel as f32;
                                write.set(draft, Color::new(components));
                            },
                        );
                        vstack()
                            .child(text(label).font(Font::Caption))
                            .child(painted::slider::color_channel(build, channel).label(label).test_id(format!("{id}-{part}")))
                    })
                    .collect::<Vec<_>>();
                vstack()
                    .spacing(spacing_steps(2.0))
                    .child(
                        hstack()
                            .align(Align::Center)
                            .spacing(spacing_steps(2.0))
                            .child(swatch(move |read| read.get(draft)))
                            .child(text(move |read: &mut ReadCx<'_>| hex(read.get(draft), alpha)).monospaced_digits(true)),
                    )
                    .children(channels)
                    .child(actions(build, id, state, false, move |write| {
                        let new = write.get(draft);
                        commit(write, value, new, alpha);
                        state.set_open(write, false);
                    }))
            },
        )
    }
}

impl IntoView for ColorPicker {
    fn into_view(self) -> View {
        scoped(move |build| self.build(build))
    }
}

fn swatch(color: impl FnMut(&mut ReadCx<'_>) -> Color + 'static) -> El {
    hstack()
        .size(spacing_steps(4.0))
        .shrink(0.0)
        .corner_radius(RadiusToken::Small)
        .border(1)
        .border_color(ColorToken::Separator)
        .background(color)
        .decorative()
}

pub(crate) fn commit(write: &mut WriteCx<'_>, value: Binding<Color>, new: Color, alpha: bool) {
    let mut components = new.components;
    if !alpha {
        components[3] = write.get(value).components[3];
    }
    write.set_if_changed(value, Color::new(components));
}

fn hex(color: Color, alpha: bool) -> String {
    let [r, g, b, a] = color.components.map(|value| (255.0 * value.clamp(0.0, 1.0)).round() as u8);
    if alpha { format!("#{r:02X}{g:02X}{b:02X}{a:02X}") } else { format!("#{r:02X}{g:02X}{b:02X}") }
}
