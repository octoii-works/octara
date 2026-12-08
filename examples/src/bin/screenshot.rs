//! Offscreen GPU capture of the native example applications.

use octara::{CaptureSource, HostReply, Input, Picture, prelude::*};
use octara_examples::{apps, capture, showcase, storybook, window_options};
use octara_pipeline::{SceneProjector, SceneProjectorConfig};
use std::{path::Path, time::Duration};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (flags, args): (Vec<String>, Vec<String>) = std::env::args().skip(1).partition(|arg| arg.starts_with("--"));
    let storybook = flags.iter().any(|flag| flag == "--storybook");
    let bundled = !cfg!(feature = "system-fonts") || flags.iter().any(|flag| flag == "--bundled");
    let size = flags
        .iter()
        .find_map(|flag| flag.strip_prefix("--size="))
        .map(|size| {
            let (width, height) = size.split_once('x').ok_or("--size expects WIDTHxHEIGHT")?;
            Ok::<_, Box<dyn std::error::Error>>((width.parse::<f32>()?, height.parse::<f32>()?))
        })
        .transpose()?
        .unwrap_or(if storybook { storybook::SIZE } else { (800.0, 600.0) });
    let dir = args.first().map_or(Path::new("screenshots"), |arg| Path::new(arg));
    let scale = args.get(1).map(|arg| arg.parse::<f32>()).transpose()?.unwrap_or(2.0);
    if !scale.is_finite() || scale <= 0.0 {
        return Err("capture scale must be finite and positive".into());
    }
    std::fs::create_dir_all(dir)?;
    type Case = (&'static str, fn(&mut BuildCx<'_>) -> El);
    let examples: [Case; 8] = [
        ("showcase", showcase::showcase),
        ("workspace", |b| showcase::page(b, "workspace").expect("workspace card")),
        ("counter", apps::counter),
        ("todo", |b| apps::todo(b, 8)),
        ("chat", |b| apps::chat(b, 12)),
        ("settings", apps::settings),
        ("contacts", |b| apps::contacts(b, 20)),
        ("chat_virtual", |b| apps::chat_virtual(b, 1000)),
    ];
    type ViewFactory = Box<dyn FnOnce(&mut BuildCx<'_>) -> El>;
    type Capture = (String, ViewFactory, Option<&'static str>);
    let cases: Vec<Capture> = if storybook {
        storybook::capture_cases()
            .map(|(name, options)| {
                let view: ViewFactory = Box::new(move |b| storybook::view_with(b, options));
                let overlay = match (options.story, options.appearance) {
                    (storybook::Story::Overlays, storybook::Appearance::Dark) => Some("storybook-overlays-glass"),
                    (storybook::Story::Overlays, storybook::Appearance::Light) => Some("storybook-overlays-open-dialog"),
                    _ => None,
                };
                (name, view, overlay)
            })
            .collect()
    } else {
        examples
            .into_iter()
            .map(|(name, view)| {
                let view: ViewFactory = Box::new(view);
                (name.to_owned(), view, None)
            })
            .collect()
    };
    let mut capture = capture::provider();
    for (name, view, overlay) in cases {
        let mut app = App::new(move |_, _| {
            let mut engine = SceneProjector::new(SceneProjectorConfig { system_fonts: !bundled, ..Default::default() });
            if bundled {
                for data in [octara_render::fonts::cjk::REGULAR, octara_render::fonts::cjk::SEMIBOLD] {
                    engine.register_font_data(data.into(), &octara_render::fonts::cjk::SCRIPTS);
                }
            }
            Box::new(engine)
        });
        let mut options = window_options(name.as_str(), size.0, size.1);
        options.viewport.scale = scale;
        let window = app.open_surface(options, view)?;
        if let Some(id) = overlay {
            let tree = app.runtime().surface(window).ok_or("storybook window missing")?.tree();
            let trigger = tree.test_ids(id).first().copied().ok_or(id)?;
            let target = tree.guard(trigger);
            if !app.dispatch(window, Input::Host(HostReply::SemanticAction { target, action: SemanticAction::Activate }))?.handled {
                return Err(format!("could not present {id}").into());
            }
        }
        if storybook {
            app.advance_to(Duration::from_millis(500))?;
        }
        let path = dir.join(format!("{name}.png"));
        let pixels = capture.capture_window(&mut app, window, CaptureSource::Painted)?.picture;
        write_png(&path, &pixels)?;
        println!("{}", path.display());
    }
    Ok(())
}

fn write_png(path: &Path, picture: &Picture) -> Result<(), Box<dyn std::error::Error>> {
    let mut png = png::Encoder::new(std::fs::File::create(path)?, picture.width(), picture.height());
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.write_header()?.write_image_data(picture.rgba())?;
    Ok(())
}
