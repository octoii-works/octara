//! Platform adapters and scope-owned resources shared by official modules.

#[cfg(all(
    feature = "platform",
    target_os = "android",
    any(feature = "keep_awake", feature = "media_session", feature = "screen_capture", feature = "splash_screen", feature = "web_browser")
))]
pub(crate) mod android;
#[cfg(all(feature = "platform", target_os = "ios", any(feature = "font_picker", feature = "quick_look", feature = "web_browser")))]
pub(crate) mod apple;
#[cfg(any(
    all(feature = "platform", feature = "splash_screen", any(target_os = "android", target_os = "ios")),
    all(
        feature = "platform",
        any(target_os = "macos", target_os = "ios"),
        any(feature = "font_picker", feature = "quick_look", feature = "web_browser")
    )
))]
pub(crate) mod completion;
#[cfg(any(
    feature = "keep_awake",
    feature = "media_session",
    feature = "screen_capture",
    all(feature = "platform", feature = "splash_screen", any(target_os = "android", target_os = "ios")),
    all(
        feature = "platform",
        any(target_os = "macos", target_os = "ios"),
        any(feature = "font_picker", feature = "quick_look", feature = "web_browser")
    )
))]
pub(crate) mod lease;
