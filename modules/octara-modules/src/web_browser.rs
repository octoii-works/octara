//! System browser surfaces for ordinary web pages and OAuth authentication.

#[cfg(all(feature = "platform", any(target_os = "macos", target_os = "ios", target_os = "android")))]
use octara::module::HostSurfaceKind;
use octara::module::{CallTicket, ModuleCall, ModuleCallCx, ModuleError, ModuleId, OctaraModule};
use std::any::Any;

#[cfg(all(feature = "platform", any(target_os = "ios", target_os = "macos")))]
#[path = "web_browser/apple.rs"]
mod apple;

pub const ID: ModuleId = ModuleId("octara.web_browser");

/// Opens an HTTP(S) page in Safari View Controller on iOS, a Custom Tab on
/// Android, or the system browser on macOS.
pub struct Open {
    pub url: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenOutcome {
    /// The platform launched an external surface whose dismissal isn't reported.
    Opened,
    /// The user dismissed the in-app browser.
    Dismissed,
}

impl ModuleCall for Open {
    const MODULE: ModuleId = ID;
    const METHOD: &'static str = "open";
    const SENSITIVE: bool = true;
    type Output = OpenOutcome;
}

/// Starts an Apple system authentication session and returns its callback URL.
/// The caller owns OAuth state and PKCE validation. Inspection redacts this call.
pub struct Authenticate {
    pub url: String,
    pub callback_scheme: String,
    pub ephemeral: bool,
}

impl ModuleCall for Authenticate {
    const MODULE: ModuleId = ID;
    const METHOD: &'static str = "authenticate";
    const SENSITIVE: bool = true;
    type Output = String;
}

struct Browser;

pub fn module() -> impl OctaraModule {
    Browser
}

impl OctaraModule for Browser {
    fn id(&self) -> ModuleId {
        ID
    }

    fn call(&mut self, ticket: CallTicket, request: Box<dyn Any>, cx: &mut ModuleCallCx<'_>) {
        let result = match request.downcast::<Open>() {
            Ok(request) => open(ticket, cx, &request.url),
            Err(request) => cx.downcast::<Authenticate>(request).and_then(|request| authenticate(ticket, cx, request)),
        };
        if let Err(error) = result {
            let _ = cx.reply_erased(Err(error));
        }
    }
}

fn validate_url(raw: &str, https_only: bool) -> Result<url::Url, ModuleError> {
    let url = url::Url::parse(raw).map_err(|_| ModuleError::InvalidArgs("expected a web URL".into()))?;
    if !(url.scheme() == "https" || !https_only && url.scheme() == "http") || !url.username().is_empty() || url.password().is_some() {
        return Err(ModuleError::InvalidArgs("expected an HTTP(S) URL without user credentials".into()));
    }
    Ok(url)
}

fn valid_scheme(scheme: &str) -> bool {
    let mut bytes = scheme.bytes();
    bytes.next().is_some_and(|byte| byte.is_ascii_alphabetic())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
        && !["http", "https", "file", "data", "javascript"].iter().any(|reserved| scheme.eq_ignore_ascii_case(reserved))
}

fn open(_ticket: CallTicket, cx: &mut ModuleCallCx<'_>, raw: &str) -> Result<(), ModuleError> {
    let _url = validate_url(raw, false)?;
    match cx.host_kind() {
        #[cfg(all(feature = "platform", target_os = "ios"))]
        HostSurfaceKind::Ios => apple::open(_ticket, cx, &_url),
        #[cfg(all(feature = "platform", target_os = "macos"))]
        HostSurfaceKind::MacOs => apple::open_external(cx, &_url),
        #[cfg(all(feature = "platform", target_os = "android"))]
        HostSurfaceKind::Android => {
            let activity = crate::platform::android::Activity::retain(cx.surface().and_then(|surface| surface.raw_native()))?;
            activity.open_custom_tab(_url.as_str())?;
            cx.reply::<Open>(Ok(OpenOutcome::Opened))
        }
        _ => Err(ModuleError::Unavailable),
    }
}

fn authenticate(_ticket: CallTicket, cx: &mut ModuleCallCx<'_>, request: Authenticate) -> Result<(), ModuleError> {
    let _url = validate_url(&request.url, true)?;
    if !valid_scheme(&request.callback_scheme) {
        return Err(ModuleError::InvalidArgs("expected a private callback scheme".into()));
    }
    match cx.host_kind() {
        #[cfg(all(feature = "platform", target_os = "ios"))]
        HostSurfaceKind::Ios => apple::authenticate(_ticket, cx, &_url, request),
        #[cfg(all(feature = "platform", target_os = "macos"))]
        HostSurfaceKind::MacOs => apple::authenticate(_ticket, cx, &_url, request),
        _ => Err(ModuleError::Unavailable),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_auth_requests_without_exposing_credentials_in_errors() {
        assert!(validate_url("https://example.test/login", true).is_ok());
        assert!(validate_url("http://example.test/login", true).is_err());
        assert!(validate_url("file:///private/token", false).is_err());
        let error = validate_url("https://user:private@example.test", true).unwrap_err();
        assert!(!error.to_string().contains("private@example"));
        assert!(valid_scheme("app.oauth"));
        assert!(!valid_scheme("https"));
        assert!(!valid_scheme("app://callback"));
    }
}
