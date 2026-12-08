//! Optional native and Web capability modules for Octara.

#[cfg(feature = "audio")]
pub mod audio;
#[cfg(feature = "biometrics")]
pub mod biometrics;
#[cfg(feature = "camera")]
pub mod camera;
#[cfg(feature = "desktop-shell")]
pub mod desktop_shell;
#[cfg(feature = "font_picker")]
pub mod font_picker;
#[cfg(feature = "haptics")]
pub mod haptics;
#[cfg(feature = "keep_awake")]
pub mod keep_awake;
#[cfg(feature = "location")]
pub mod location;
#[cfg(feature = "media_session")]
pub mod media_session;
#[cfg(feature = "network")]
pub mod network;
#[cfg(feature = "notifications")]
pub mod notifications;
#[cfg(feature = "picker")]
pub mod picker;
#[cfg(any(
    feature = "font_picker",
    feature = "keep_awake",
    feature = "media_session",
    feature = "quick_look",
    feature = "screen_capture",
    feature = "splash_screen",
    feature = "web_browser"
))]
mod platform;
#[cfg(feature = "quick_look")]
pub mod quick_look;
#[cfg(feature = "release")]
pub mod release;
#[cfg(feature = "screen_capture")]
pub mod screen_capture;
#[cfg(feature = "secure-store")]
pub mod secure_store;
#[cfg(feature = "share")]
pub mod share;
#[cfg(feature = "splash_screen")]
pub mod splash_screen;
#[cfg(feature = "storage")]
pub mod storage;
#[cfg(feature = "store_review")]
pub mod store_review;
#[cfg(feature = "video")]
pub mod video;
#[cfg(feature = "web_browser")]
pub mod web_browser;
#[cfg(feature = "webview")]
pub mod webview;
