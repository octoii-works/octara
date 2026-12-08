#![cfg(all(
    feature = "keep_awake",
    feature = "screen_capture",
    feature = "splash_screen",
    feature = "web_browser",
    feature = "quick_look",
    feature = "font_picker",
    feature = "store_review",
    feature = "media_session",
    not(target_arch = "wasm32"),
))]

use octara::{module::ModuleError, prelude::*};
use octara_inspect::HeadlessDriver;
use octara_modules::{font_picker, keep_awake, media_session, quick_look, screen_capture, splash_screen, store_review, web_browser};

#[test]
fn opted_in_modules_report_unavailable_on_an_unsupported_surface() {
    let mut driver = HeadlessDriver::default();
    let results = driver.app_mut().build(|build| build.signal(Vec::new())).unwrap();
    let [window] = driver
        .launch(
            AppDefinition::new()
                .with_module(keep_awake::module())
                .with_module(screen_capture::module())
                .with_module(splash_screen::module())
                .with_module(web_browser::module())
                .with_module(quick_look::module())
                .with_module(font_picker::module())
                .with_module(store_review::module())
                .with_module(media_session::module())
                .surface(SurfaceDefinition::new(SurfaceOptions::default(), |_| text("Modules"))),
        )
        .unwrap()
        .try_into()
        .unwrap();

    driver
        .app_mut()
        .update_surface(window, |write| {
            let record = move |write: &mut WriteCx<'_>, result| write.update(results, |events| events.push(result));
            write.call_module(keep_awake::Hold, record);
            write.call_module(screen_capture::Protect, record);
            write.call_module(splash_screen::HoldUntilFirstFrame, record);
            write.call_module(quick_look::Preview { path: std::env::current_dir().unwrap().join("preview.pdf") }, record);
            write.call_module(store_review::Request, record);
            write.call_module(media_session::Hold(media_session::NowPlaying::default()), record);
            write.call_module(web_browser::Open { url: "https://example.test".into() }, move |write, outcome| {
                record(write, outcome.map(|_| ()))
            });
            write.call_module(font_picker::Pick, move |write, outcome| record(write, outcome.map(|_| ())));
        })
        .unwrap();
    assert_eq!(driver.app_mut().update(|write| write.get(results)).unwrap(), vec![Err(ModuleError::Unavailable); 8]);
}
