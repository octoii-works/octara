use crate::webview::{
    NavigationDecision, NavigationRequest, NavigationState, ViewCommand, WebViewCommand, WebViewEvent, WebViewProfile, WebViewProps,
    WebViewSource, emit, unsupported_command,
};
use octara::module::{
    CallTicket, HostSurface, HostSurfaceKind, ModuleDispatcher, ModuleError, NativeControlCommon, NativeId, NativeModifier,
    NativePlacement, NativeSlot, NativeViewEmitter, PropsDiff, TypedNativeView,
};
use std::sync::{Arc, Mutex};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use web_sys::{Event, HtmlElement, HtmlIFrameElement};

fn create_iframe(surface: HostSurface<'_>, props: &WebViewProps, emitter: NativeViewEmitter) -> Result<Iframe, ModuleError> {
    let parent = surface.downcast_ref::<HtmlElement>().ok_or(ModuleError::Unavailable)?;
    let document = parent.owner_document().ok_or(ModuleError::Unavailable)?;
    let iframe: HtmlIFrameElement = document.create_element("iframe").map_err(dom_error)?.unchecked_into();
    // Opaque origin, no popups, top navigation, downloads, or modal permission.
    iframe.set_attribute("sandbox", "allow-scripts allow-forms").map_err(dom_error)?;
    iframe.set_attribute("referrerpolicy", "no-referrer").map_err(dom_error)?;
    iframe.set_title("Web view");
    let style = iframe.style();
    for (key, value) in [("width", "100%"), ("height", "100%"), ("border", "0"), ("display", "block")] {
        style.set_property(key, value).map_err(dom_error)?;
    }

    let current = Arc::new(Mutex::new(None::<NavigationState>));
    let state = current.clone();
    let events = emitter.clone();
    let load = Closure::<dyn FnMut(Event)>::new(move |_| {
        let loaded = state.lock().expect("iframe navigation state").as_mut().map(|state| {
            state.loading = false;
            state.clone()
        });
        if let Some(loaded) = loaded {
            emit(&events, WebViewEvent::Navigation(loaded.clone()));
            emit(&events, WebViewEvent::Loaded { url: loaded.url });
        }
    });
    iframe.add_event_listener_with_callback("load", load.as_ref().unchecked_ref()).map_err(dom_error)?;
    let mut view = Iframe { iframe, load, emitter, current, source: None };
    // Set the authored source before insertion so the iframe starts with that document.
    view.navigate(props.clone());
    parent.append_child(&view.iframe).map_err(dom_error)?;
    Ok(view)
}

fn dom_error(error: JsValue) -> ModuleError {
    ModuleError::Failed(error.as_string().unwrap_or_else(|| format!("{error:?}")))
}

pub(super) struct Iframe {
    iframe: HtmlIFrameElement,
    load: Closure<dyn FnMut(Event)>,
    emitter: NativeViewEmitter,
    current: Arc<Mutex<Option<NavigationState>>>,
    source: Option<WebViewSource>,
}

impl Iframe {
    fn navigate(&mut self, props: WebViewProps) {
        let remote = matches!(&props.source, WebViewSource::Url(_));
        if !props.scripts.is_empty() || matches!(props.profile, WebViewProfile::Persistent(_)) || (remote && props.sandbox.is_some()) {
            emit(&self.emitter, WebViewEvent::CommandFailed { command: "configure", error: ModuleError::Unavailable });
            return;
        }
        let url = match &props.source {
            WebViewSource::Url(url) => Some(url.clone()),
            WebViewSource::Html { base_url, .. } => base_url.clone(),
        };
        if let Some(url) = &url {
            let request = NavigationRequest { url: url.clone(), main_frame: true, new_window: false };
            let supported = url::Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https" | "data"));
            if !supported || props.decision(&request, false) == NavigationDecision::Cancel {
                emit(&self.emitter, WebViewEvent::NavigationBlocked(request));
                return;
            }
        }
        let source = match (props.source, props.sandbox) {
            (WebViewSource::Html { document, base_url }, Some(policy)) => {
                WebViewSource::Html { document: policy.document(&with_base(document, base_url)), base_url: None }
            }
            (source, _) => source,
        };
        if self.source.as_ref() == Some(&source) {
            return;
        }
        let state = NavigationState { url, loading: true, ..Default::default() };
        *self.current.lock().expect("iframe navigation state") = Some(state.clone());
        self.source = Some(source);
        emit(&self.emitter, WebViewEvent::Navigation(state));
        self.load_source();
    }

    fn load_source(&self) {
        match &self.source {
            Some(WebViewSource::Url(url)) => {
                self.iframe.set_src(url);
                let _ = self.iframe.remove_attribute("srcdoc");
            }
            Some(WebViewSource::Html { document, base_url }) => {
                self.iframe.set_srcdoc(&with_base(document.clone(), base_url.clone()));
                let _ = self.iframe.remove_attribute("src");
            }
            None => {}
        }
    }
}

fn with_base(document: String, base_url: Option<String>) -> String {
    let Some(url) = base_url else { return document };
    let url = url.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;");
    format!("<!doctype html><base href=\"{url}\">{document}")
}

impl TypedNativeView for Iframe {
    const KIND: &'static str = super::KIND;
    type Props = WebViewProps;
    type Command = ViewCommand;

    fn supports_slot(surface: HostSurfaceKind, _: NativeSlot) -> bool {
        surface == HostSurfaceKind::Web
    }

    fn create(
        surface: HostSurface<'_>,
        _: NativeId,
        _: NativeSlot,
        props: &WebViewProps,
        _: &NativeControlCommon,
        _: &[NativeModifier],
        emitter: NativeViewEmitter,
    ) -> Result<Self, ModuleError> {
        create_iframe(surface, props, emitter)
    }

    fn update(&mut self, diff: PropsDiff<'_, WebViewProps>, _: &NativeControlCommon, _: &[NativeModifier]) {
        if !diff.is_initial() {
            self.navigate(diff.new().clone());
        }
    }

    fn place(&mut self, placement: &NativePlacement) {
        let _ = self.iframe.style().set_property("visibility", if placement.visible { "visible" } else { "hidden" });
    }

    fn call(&mut self, _ticket: CallTicket, command: ViewCommand, _reply: ModuleDispatcher) {
        match command {
            ViewCommand::Action(WebViewCommand::Reload) => {
                let loading = self.current.lock().expect("iframe navigation state").as_mut().map(|state| {
                    state.loading = true;
                    state.clone()
                });
                if let Some(loading) = loading {
                    emit(&self.emitter, WebViewEvent::Navigation(loading));
                }
                self.load_source();
            }
            ViewCommand::Action(command) => unsupported_command(&self.emitter, command),
            ViewCommand::Rpc(call) => emit(&self.emitter, call.reply(Err(ModuleError::Unavailable))),
        }
    }
}

impl Drop for Iframe {
    fn drop(&mut self) {
        let _ = self.iframe.remove_event_listener_with_callback("load", self.load.as_ref().unchecked_ref());
        self.iframe.remove();
    }
}
