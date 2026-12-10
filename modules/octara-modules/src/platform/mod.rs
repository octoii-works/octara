//! Platform adapters and scope-owned resources shared by official modules.

#[cfg(all(feature = "platform", target_os = "macos", any(feature = "font_picker", feature = "quick_look", feature = "web_browser")))]
pub(crate) mod completion;
#[cfg(any(
    feature = "keep_awake",
    feature = "media_session",
    feature = "screen_capture",
    all(feature = "platform", target_os = "macos", any(feature = "font_picker", feature = "quick_look", feature = "web_browser"))
))]
pub(crate) mod lease;
