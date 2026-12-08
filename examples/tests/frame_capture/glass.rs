use octara::{CaptureSource, Picture, prelude::*};
use octara_examples::window_options;
use octara_inspect::{HeadlessDriver, driver::PaintedCapture};

use super::visual::check_pixel;

fn capture_panel(provider: &mut PaintedCapture, theme: Theme, reduced_transparency: bool) -> Picture {
    let mut driver = HeadlessDriver::default();
    let app = driver.app_mut();
    app.runtime_mut().set_system_preferences(SystemPreferences { reduced_transparency, ..Default::default() }).unwrap();
    let mut options = window_options("Liquid Glass", 128.0, 80.0);
    options.viewport.scale = 2.0;
    let window = app
        .open_surface(options, move |_| {
            zstack()
                .fill_height()
                .fill_width()
                .theme(move |local| *local = theme.clone())
                .child(hstack().child(hstack().expand().background(rgb(0x325b99))).child(hstack().expand().background(rgb(0x995035))))
                .child(hstack().padding(12.0).child(hstack().expand().corner_radius(10.0).material(Material::GlassRegular)))
        })
        .unwrap();
    provider.capture_window(app, window, CaptureSource::Painted).unwrap().picture
}

pub(super) fn liquid_glass_optics(provider: &mut PaintedCapture) {
    for scheme in [ColorScheme::Light, ColorScheme::Dark] {
        let theme = Theme::system(scheme);
        let glass = capture_panel(provider, theme.clone(), false);
        let mut reference = theme.clone();
        let mut style = Material::GlassRegular.resolve(&theme, false, 0.0, false);
        let filter = style.backdrop.as_mut().unwrap();
        filter.saturation = 1.0;
        filter.highlight = 0.0;
        reference.materials.set(Material::GlassRegular, style);
        let reference = capture_panel(provider, reference, false);

        for (x, dominant, recessive) in [(70, 2, 0), (186, 0, 2)] {
            let chroma = |picture: &Picture| {
                let color = picture.pixel(x, 80).unwrap();
                i16::from(color[dominant]) - i16::from(color[recessive])
            };
            assert!(chroma(&glass) >= chroma(&reference) + 10, "{scheme:?} at x={x}");
        }

        // On the 2× fixture, the 12 pt inset puts the first and last rim pixels at y=24 and y=135.
        let rim_gain = |y| i16::from(glass.pixel(70, y).unwrap()[1]) - i16::from(reference.pixel(70, y).unwrap()[1]);
        let top = rim_gain(24) - rim_gain(80);
        let bottom = rim_gain(135) - rim_gain(80);
        let inset = rim_gain(28) - rim_gain(80);
        assert!((3..=20).contains(&top) && top >= bottom + 2 && inset.abs() <= 2, "{scheme:?}: top={top}, bottom={bottom}, inset={inset}");

        let fallback = capture_panel(provider, theme, true);
        let expected = style.fallback.to_rgba8().to_u8_array();
        check_pixel(&fallback, 70, 80, expected, 1);
        check_pixel(&fallback, 186, 80, expected, 1);
        check_pixel(&fallback, 4, 80, [50, 91, 153, 255], 1);
    }
}
