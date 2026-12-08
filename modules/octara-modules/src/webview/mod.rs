//! A typed web view with WKWebView, WebKitGTK, sandboxed browser iframe, and mock backends.
//!
//! Register [module] before building a [view], and listen with
//! `El::on_typed_native::<WebViewEvent>`. Only trusted main-frame documents receive
//! native bridge privileges. Inline HTML is app-owned. For an HTML base URL or a
//! remote document, explicitly trust the origin that serves the bridge code.
//!
//! The browser backend isolates its iframe using a sandbox without
//! `allow-same-origin`. Browser framing policy (including CSP and X-Frame-Options)
//! still applies. Iframe load notifications identify the last source requested
//! by the app and can fire for pages blocked by framing policy. The browser
//! supports reloading that source. History, internal navigation policy,
//! custom schemes, dialog/file hooks, evaluation, RPC and snapshots are unavailable.
//! The iframe applies authored CSP to inline HTML. Persistent profiles, cookie
//! access, website data clearing, user scripts and download interception use WebKit.

use octara::WriteCx;
use octara::module::{
    CallTicket, HostSurfaceKind, ModuleCallCx, ModuleError, ModuleId, ModuleInstallCx, NativeSlot, NativeViewEmitter, OctaraModule,
    TypedNativeProps,
};
use octara::{El, IntoProp, Prop, typed_native_view};
use std::any::Any;

#[cfg(all(feature = "platform", any(target_os = "macos", target_os = "ios")))]
mod apple;
#[cfg(all(feature = "platform", target_arch = "wasm32", target_os = "unknown"))]
mod browser;
mod depth;
mod headless;
#[cfg(all(feature = "platform", target_os = "linux"))]
mod linux;
mod protocol;

pub use depth::{
    CookieId, DownloadDecision, DownloadId, DownloadOutcome, ScriptInjectionTime, WebViewCookie, WebViewProfile, WebViewSandboxPolicy,
    WebViewScript, WebsiteDataKind,
};
pub use headless::MockWebViewControl;
pub use protocol::{
    DialogRequest, DialogResponse, FilePickerRequest, NavigationDecision, NavigationRequest, NavigationState, RpcMethod, RpcReply,
    SchemeRequest, SchemeResponse, WebViewCommand, WebViewEvent, WebViewProps, WebViewSource,
};

pub const ID: ModuleId = ModuleId("octara.webview");
pub const KIND: &str = ID.0;

/// Builds a web view in the platform's default stacking slot. Override with `El::native_slot`.
pub fn view(props: impl IntoProp<WebViewProps>) -> El {
    let slot = NativeSlot::Underlay;
    typed_native_view(KIND, props.into_prop().map(|props| TypedNativeProps::new(props, Some(serde_json::json!({ "kind": KIND })))))
        .native_slot(slot)
}

impl IntoProp<WebViewProps> for WebViewProps {
    fn into_prop(self) -> Prop<WebViewProps> {
        Prop::Static(self)
    }
}

pub fn send(w: &mut WriteCx<'_>, test_id: &str, command: WebViewCommand) -> bool {
    let inspect = matches!(&command, WebViewCommand::GetCookies | WebViewCommand::SetCookie(_) | WebViewCommand::DeleteCookie(_))
        .then(|| serde_json::Value::from("<redacted>"));
    w.send_typed_native_command(test_id, ViewCommand::Action(command), inspect)
}

/// Sends typed input to a Promise handler registered by the page using `octara.handle`.
/// Decode the matching [WebViewEvent::Rpc] with [RpcReply::decode].
pub fn send_rpc<M: RpcMethod>(
    w: &mut WriteCx<'_>,
    test_id: &str,
    request_id: impl Into<String>,
    args: M::Input,
) -> Result<bool, ModuleError> {
    let call = protocol::RpcCall::new::<M>(request_id.into(), args)?;
    Ok(w.send_typed_native_command(test_id, ViewCommand::Rpc(call), None))
}

enum ViewCommand {
    Action(WebViewCommand),
    Rpc(protocol::RpcCall),
}

pub fn module() -> impl OctaraModule {
    WebModule { mock: None }
}

/// Installs a pure Rust view with deterministic source, load and history events.
/// Set `default-features = false` to disable platform backends.
pub fn mock() -> impl OctaraModule {
    mock_with_control().0
}

/// Install the mock and retain a handle to its deterministic platform inputs.
pub fn mock_with_control() -> (impl OctaraModule, MockWebViewControl) {
    let control = MockWebViewControl::default();
    (WebModule { mock: Some(control.clone()) }, control)
}

struct WebModule {
    mock: Option<MockWebViewControl>,
}

impl OctaraModule for WebModule {
    fn id(&self) -> ModuleId {
        ID
    }

    fn install(&mut self, cx: &mut ModuleInstallCx<'_>) -> Result<(), ModuleError> {
        match (cx.host_kind(), &self.mock) {
            (HostSurfaceKind::Headless, Some(control)) => {
                let control = control.clone();
                cx.native_views().register_with::<headless::Mock>(move |context, props, _, _| {
                    Ok(headless::Mock::new(props, context.emitter, control.clone()))
                })
            }
            #[cfg(all(feature = "platform", any(target_os = "macos", target_os = "ios")))]
            (HostSurfaceKind::MacOs | HostSurfaceKind::Ios, None) => cx.native_views().register::<apple::Instance>(),
            #[cfg(all(feature = "platform", target_os = "linux"))]
            (HostSurfaceKind::Linux, None) => cx.native_views().register::<linux::GtkView>(),
            #[cfg(all(feature = "platform", target_arch = "wasm32", target_os = "unknown"))]
            (HostSurfaceKind::Web, None) => cx.native_views().register::<browser::Iframe>(),
            _ => Ok(()),
        }
    }

    fn call(&mut self, _ticket: CallTicket, _request: Box<dyn Any>, cx: &mut ModuleCallCx<'_>) {
        let _ = cx.reply_erased(Err(ModuleError::Unavailable));
    }
}

fn emit(emitter: &NativeViewEmitter, event: WebViewEvent) {
    let _ = emit_result(emitter, event);
}

fn emit_result(emitter: &NativeViewEmitter, event: WebViewEvent) -> Result<(), ModuleError> {
    let inspect = matches!(&event, WebViewEvent::Cookies(_) | WebViewEvent::CookieChanged | WebViewEvent::DownloadRequested { .. })
        .then(|| serde_json::Value::from("<redacted>"));
    emitter.emit(event.name(), event, inspect)
}

fn unsupported_command(emitter: &NativeViewEmitter, command: WebViewCommand) {
    emit(
        emitter,
        match command {
            WebViewCommand::Evaluate { request_id, .. } => WebViewEvent::JavaScript { request_id, result: Err(ModuleError::Unavailable) },
            command => WebViewEvent::CommandFailed { command: command.name(), error: ModuleError::Unavailable },
        },
    );
}
