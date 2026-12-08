//! Direct AppKit ownership, native window services, and Metal presentation.

mod application;
mod chrome;
mod chrome_host;
mod clipboard;
mod container;
mod controls;
mod dock_progress;
mod drag;
mod editor;
mod input;
mod memory_pressure;
mod menu_bar_extra;
mod menus;
mod modals;
pub(super) mod overlay_view;
mod preferences;
mod presentation;
mod printing;
mod text_actions;
mod toolbar;
mod view;
mod window;

use super::apple_frame_clock::DisplayClock;
use super::apple_materials::SurfaceMaterials;
use super::{
    FrameClockActivity, HostWake, OsHost, OsWindow, OsWindowContext, PlatformEvent, PlatformSender, RequestCleanup, ShellDriver,
    SurfacePresenter, WindowChromeHost, WindowModals, WindowTextInput, reply,
};
use application::{Application, EventQueue, Launch};
use objc2::rc::Retained;
use objc2::{ClassType, MainThreadMarker};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication, NSColor,
    NSRequestUserAttentionType, NSWindow, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{NSPoint, NSRect, NSString, NSURL};
use objc2_quartz_core::CAMetalLayer;
use octara::module::CallTicket;
use octara::module::{HostSurface, HostSurfaceKind, RawNativeSurface};
use octara::runtime::SurfaceId;
use octara::{StatusBarStyle, SurfaceChromeMetrics, SurfaceGeometry, SurfaceGeometryRequest, SurfaceOptions, WindowMaterial};
use octara_core::model::interaction::input::{CursorStyle, DragItem, InteractionEvent, PasteEvent};
use octara_core::model::scene::geometry::SurfaceViewport;
use octara_core::model::scene::paint::Image;
use octara_core::model::surface::clipboard::{ClipboardItem, ClipboardKinds};
use octara_core::model::surface::effect::{HostEffectResult, HostError, HostOutcome, PlatformService, TextAction, TextActions};
use octara_core::model::surface::host::HostReply;
use octara_core::model::surface::menu::Menu;
use octara_core::model::surface::modal::ModalRequest;
use octara_core::model::surface::surface::{UserAttention, WindowLevel};
use octara_core::model::theme::{Color, ColorScheme};
use raw_window_handle::{AppKitDisplayHandle, AppKitWindowHandle, RawDisplayHandle, RawWindowHandle};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::ptr::NonNull;
use std::rc::{Rc, Weak};
use std::sync::Arc;

pub(super) const SURFACE_KIND: HostSurfaceKind = HostSurfaceKind::MacOs;

type MenuRouting = Rc<RefCell<HashMap<NonNull<NSWindow>, SurfaceId>>>;

struct MacHost {
    menu_bar: Option<menus::MenuBar>,
    routing: MenuRouting,
    queue: EventQueue,
    launch: Rc<Launch>,
    application: Weak<Application>,
    activate_on_first_regular_window: bool,
    dock_progress: Rc<RefCell<dock_progress::DockProgress>>,
}

pub(super) fn create() -> Box<dyn OsHost> {
    let routing = MenuRouting::default();
    let commands = routing.clone();
    let queue = EventQueue::default();
    let sender = queue.sender();
    let menu_bar = menus::MenuBar::new(move |selection| {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let app = NSApplication::sharedApplication(mtm);
        let window = [app.keyWindow(), app.mainWindow()]
            .into_iter()
            .flatten()
            .find_map(|window| commands.borrow().get(&NonNull::from(&*window)).copied());
        let Some(window) = window else { return };
        let response = match selection {
            menus::Selection::Command { name, chord } => HostReply::MenuCommand { name, chord },
            menus::Selection::Paste => HostReply::Paste(PasteEvent { items: clipboard::read_clipboard(ClipboardKinds::all()) }),
        };
        reply(&sender, window, response);
    });
    Box::new(MacHost {
        menu_bar,
        routing,
        queue,
        launch: Rc::default(),
        application: Weak::new(),
        activate_on_first_regular_window: true,
        dock_progress: Rc::default(),
    })
}

impl OsHost for MacHost {
    fn run(self: Box<Self>, driver: Box<dyn ShellDriver>) -> Result<(), String> {
        application::run(self, driver)
    }

    fn wake(&self) -> HostWake {
        self.queue.wake()
    }

    fn take_launch_items(&mut self) -> (Vec<String>, Vec<PathBuf>) {
        self.launch.take_items()
    }

    fn application_active(&self) -> Option<bool> {
        MainThreadMarker::new().map(|main| NSApplication::sharedApplication(main).isActive())
    }

    fn color_scheme(&self) -> Option<ColorScheme> {
        preferences::color_scheme()
    }

    fn accent_color(&self) -> Option<Color> {
        preferences::accent_color()
    }

    fn reduced_motion(&self) -> Option<bool> {
        Some(NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion())
    }

    fn reduced_transparency(&self) -> Option<bool> {
        Some(NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceTransparency())
    }

    fn locale(&self) -> Option<Arc<str>> {
        super::apple_preferences::locale()
    }

    fn bold_text(&self) -> Option<bool> {
        preferences::bold_text()
    }

    fn font_contrast(&self) -> Option<f32> {
        preferences::font_contrast()
    }

    fn high_contrast(&self) -> Option<bool> {
        Some(NSWorkspace::sharedWorkspace().accessibilityDisplayShouldIncreaseContrast())
    }

    fn supports_surface_materials(&self) -> bool {
        true
    }

    fn register_native_controls(&self, registry: &mut octara::module::NativeViewRegistry) -> Result<(), octara::module::ModuleError> {
        controls::register_controls(registry)
    }

    fn create_window(
        &mut self,
        id: SurfaceId,
        options: &SurfaceOptions,
        context: OsWindowContext<'_>,
    ) -> Result<Box<dyn OsWindow>, String> {
        let mtm = MainThreadMarker::new().ok_or("AppKit windows must be created on the main thread")?;
        let OsWindowContext { config, sender, transparent, container_parent } = context;
        let window = window::create(mtm, options);
        let content_size = window.contentRectForFrameRect(window.frame()).size;
        let application = self.application.clone();
        let input_sender = sender.clone();
        let dispatch: Rc<view::Dispatch> = Rc::new(move |event, drag| {
            if matches!(event, PlatformEvent::CursorMoved { .. } | PlatformEvent::Interaction { event: InteractionEvent::Wheel { .. }, .. })
            {
                input_sender.send_event(event);
                return false;
            }
            application.upgrade().is_some_and(|app| app.dispatch(event, drag))
        });
        let view = view::OctaraView::new(mtm, NSRect::new(NSPoint::ZERO, content_size), id, dispatch, sender.wake());
        let menu_tracking = view.watch_menus(&window);
        let container = window::attach(&window, &view);
        let editor = editor::Editor::new(&view);
        let fullscreen = Rc::default();
        let closed = Rc::default();
        let layer = view.layer().and_then(|layer| layer.downcast::<CAMetalLayer>().ok()).ok_or("AppKit render view has no CAMetalLayer")?;
        let clock = (!config.manual_clock).then(|| Rc::new(DisplayClock::new(&view.clone().into_super(), &layer, id, sender.clone())));
        let child = (options.kind.parent().is_some() || matches!(options.kind, octara::SurfaceKind::MenuBarExtra { .. }))
            .then(|| container::Container::new(&options.kind, container_parent, &window, &view, id, sender.clone(), clock.as_ref()))
            .transpose()?;
        let delegate = window::Delegate::install(
            &window,
            window::DelegateState {
                window: id,
                view: view.clone(),
                sender: sender.clone(),
                application: self.application.clone(),
                fullscreen: Rc::clone(&fullscreen),
                closed: Rc::clone(&closed),
                clock: clock.as_ref().map(Rc::downgrade).unwrap_or_default(),
            },
        );
        let chrome = chrome::Chrome::new(window.clone(), fullscreen);
        self.routing.borrow_mut().insert(NonNull::from(&*window), id);
        let toolbar = toolbar::Toolbar::new(&window, {
            let sender = sender.clone();
            Rc::new(move |action| reply(&sender, id, HostReply::ChromeAction { window: id, action }))
        });
        let mut window = MacWindow {
            child,
            overlays: Default::default(),
            routing: self.routing.clone(),
            id,
            sender,
            window,
            container,
            view,
            _delegate: delegate,
            _menu_tracking: menu_tracking,
            closed,
            chrome,
            editor,
            toolbar,
            materials: SurfaceMaterials::default(),
            dock_progress: self.dock_progress.clone(),
            modals: Rc::default(),
            clock,
            transactional: false,
            activate_on_show: !options.kind.is_non_activating_panel() && std::mem::take(&mut self.activate_on_first_regular_window),
        };
        window.set_transparent(transparent);
        Ok(Box::new(window))
    }

    fn set_menus(&mut self, menus: &[Menu]) {
        if let Some(bar) = &mut self.menu_bar {
            bar.set(menus);
        }
    }

    fn set_app_badge(&mut self, badge: Option<&str>) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let label = badge.map(NSString::from_str);
        NSApplication::sharedApplication(mtm).dockTile().setBadgeLabel(label.as_deref());
    }

    fn request_user_attention(&mut self, _: Option<&mut dyn OsWindow>, attention: UserAttention) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        NSApplication::sharedApplication(mtm).requestUserAttention(match attention {
            UserAttention::Informational => NSRequestUserAttentionType::InformationalRequest,
            UserAttention::Critical => NSRequestUserAttentionType::CriticalRequest,
        });
    }

    fn open_url(&mut self, url: &str) {
        if let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) {
            NSWorkspace::sharedWorkspace().openURL(&url);
        }
    }

    fn read_clipboard(&mut self, accept: ClipboardKinds) -> Option<Vec<ClipboardItem>> {
        Some(clipboard::read_clipboard(accept))
    }

    fn write_clipboard(&mut self, items: &[ClipboardItem]) -> Result<(), HostError> {
        clipboard::write_clipboard(items)
    }

    fn write_clipboard_image(&mut self, image: &Image) {
        clipboard::write_image(image);
    }

    fn background_thread_setup(&self) -> Option<fn()> {
        Some(super::scheduling::background)
    }
}

struct MacWindow {
    child: Option<container::Container>,
    overlays: super::apple_overlay::slots::OverlaySlots,
    routing: MenuRouting,
    id: SurfaceId,
    sender: PlatformSender,
    window: Retained<NSWindow>,
    container: Retained<window::ContentView>,
    view: Retained<view::OctaraView>,
    _delegate: Retained<window::Delegate>,
    _menu_tracking: super::system_overlay_touch_gate::AppKitMenuTracking,
    closed: Rc<Cell<bool>>,
    chrome: chrome::Chrome,
    editor: editor::Editor,
    toolbar: toolbar::Toolbar,
    materials: SurfaceMaterials,
    dock_progress: Rc<RefCell<dock_progress::DockProgress>>,
    modals: Rc<modals::Shown>,
    clock: Option<Rc<DisplayClock>>,
    transactional: bool,
    activate_on_show: bool,
}

// SAFETY: MacWindow retains the NSWindow, content container, and render view on AppKit's
// main thread for its entire lifetime, including after close().
unsafe impl OsWindow for MacWindow {
    fn raw_handles(&self) -> Result<(RawDisplayHandle, RawWindowHandle), String> {
        Ok((
            RawDisplayHandle::AppKit(AppKitDisplayHandle::new()),
            RawWindowHandle::AppKit(AppKitWindowHandle::new(NonNull::from(self.view.as_super()).cast())),
        ))
    }

    fn update_surface_content_height(&mut self, height: f32) {
        if let Some(child) = &self.child {
            child.update_content_height(&self.window, height);
        }
    }

    fn host_surface(&self) -> HostSurface<'_> {
        let surface = HostSurface::new(SURFACE_KIND, Some(self.id));
        let raw = RawNativeSurface::AppKit {
            ns_window: NonNull::from(&*self.presentation_window()).cast(),
            underlay_view: NonNull::from(self.container.native_container()).cast(),
            overlay_view: NonNull::from(self.container.overlay_container()).cast(),
        };
        // SAFETY: The window and native view container are retained for the surface's borrow.
        unsafe { surface.with_raw_native(raw) }
    }

    fn native_view_surface(
        &mut self,
        id: octara_core::model::scene::identity::NativeId,
        kind: &str,
        slot: octara_core::model::surface::native::NativeSlot,
    ) -> HostSurface<'_> {
        if slot != octara_core::model::surface::native::NativeSlot::Overlay {
            return self.host_surface();
        }
        let window = self.presentation_window();
        let view = self.overlays.mount(id, kind, self.container.overlay_container(), |parent| {
            overlay_view::new(MainThreadMarker::from(parent), parent.bounds())
        });
        let raw = RawNativeSurface::AppKit {
            ns_window: NonNull::from(&*window).cast(),
            underlay_view: NonNull::from(self.container.native_container()).cast(),
            overlay_view: NonNull::from(view).cast(),
        };
        // SAFETY: The mounted overlay plane and its window are retained for the surface borrow.
        unsafe { HostSurface::new(SURFACE_KIND, Some(self.id)).with_raw_native(raw) }
    }

    fn retire_native_overlay(&mut self, id: octara_core::model::scene::identity::NativeId) {
        self.overlays.retire(id);
    }

    fn stage_surface_materials(&mut self, placements: &[octara_core::model::surface::material::MaterialPlacement]) -> bool {
        self.materials.stage(placements)
    }

    fn stage_native_overlays(&mut self, placements: &[octara_core::model::surface::native::NativePlacement]) -> bool {
        self.overlays.stage(self.container.overlay_container(), placements)
    }

    fn physical_size(&self) -> [u32; 2] {
        let size = self.view.convertRectToBacking(self.view.bounds()).size;
        [size.width.round() as u32, size.height.round() as u32]
    }

    fn scale_factor(&self) -> f32 {
        self.presentation_window().backingScaleFactor() as f32
    }

    fn request_redraw(&mut self) {
        self.sender.send_event(PlatformEvent::WindowRedrawRequested(self.id));
    }

    fn set_cursor(&mut self, style: CursorStyle) {
        self.view.set_cursor(style);
    }

    fn set_transparent(&mut self, transparent: bool) {
        self.window.setOpaque(!transparent);
        let background = if transparent { NSColor::clearColor() } else { NSColor::windowBackgroundColor() };
        self.window.setBackgroundColor(Some(&background));
    }

    fn set_native_hit_test(&mut self, hit_test: crate::os::NativeHitTest) {
        self.container.set_native_hit_test(hit_test);
    }

    fn is_focused(&self) -> bool {
        self.presentation_window().isKeyWindow()
    }

    fn text_input(&mut self) -> &mut dyn WindowTextInput {
        &mut self.editor
    }

    fn chrome_host(&mut self) -> Option<&mut dyn WindowChromeHost> {
        Some(self)
    }

    fn configure_chrome(&mut self, options: &SurfaceOptions) {
        self.chrome.configure(options);
    }

    fn apply_presentation(
        &mut self,
        title: &str,
        color_scheme: ColorScheme,
        _material: WindowMaterial,
        _status_bar: StatusBarStyle,
        level: WindowLevel,
    ) {
        self.window.setTitle(&NSString::from_str(title));
        window::set_level(&self.window, level);
        // SAFETY: These are process-lifetime AppKit appearance names.
        let name = unsafe {
            match color_scheme {
                ColorScheme::Light => NSAppearanceNameAqua,
                ColorScheme::Dark => NSAppearanceNameDarkAqua,
            }
        };
        self.window.setAppearance(NSAppearance::appearanceNamed(name).as_deref());
        if self.chrome.relayout_after_presentation(&self.container) {
            self.sender.send_event(PlatformEvent::RefreshViewport { window: self.id });
        }
    }

    fn window_chrome(&mut self) -> SurfaceChromeMetrics {
        self.toolbar.refresh_tracking(&self.container);
        self.chrome.metrics(&self.container)
    }

    fn window_geometry(&mut self, viewport: SurfaceViewport) -> SurfaceGeometry {
        if self.child.as_ref().is_some_and(container::Container::is_popover) {
            return SurfaceGeometry { size: viewport.size, scale: viewport.scale, ..Default::default() };
        }
        self.chrome.geometry(viewport)
    }

    fn prepare_window_metrics(&mut self) {
        self.chrome.apply_pending();
    }

    fn in_live_resize(&self) -> bool {
        self.window.inLiveResize()
    }

    fn set_window_geometry(&mut self, geometry: SurfaceGeometryRequest) {
        self.chrome.set_geometry(geometry);
    }

    fn toggle_maximize(&mut self) {
        self.chrome.toggle_maximize();
    }

    fn minimize(&mut self) {
        self.chrome.minimize();
    }

    fn start_window_drag(&mut self) {
        self.chrome.start_drag();
    }

    fn start_drag_out(&mut self, items: Vec<DragItem>) -> bool {
        self.view.start_drag_out(&items)
    }

    fn focus(&mut self) {
        if self.child.as_ref().is_some_and(container::Container::is_popover) {
            if let Some(window) = self.view.window() {
                window.makeFirstResponder(Some(&self.view));
            }
            return;
        }
        if self.window.isMiniaturized() {
            self.window.deminiaturize(None);
        }
        self.window.makeKeyAndOrderFront(None);
    }

    fn modals(&mut self) -> Option<&mut dyn WindowModals> {
        Some(self)
    }

    fn presentation(&mut self) -> Option<&mut dyn SurfacePresenter> {
        Some(self)
    }

    fn send_request(&mut self, id: CallTicket, request: PlatformService) -> Option<RequestCleanup> {
        let send = |outcome| crate::os::complete_effect(&self.sender, self.id, id, outcome);
        match request {
            PlatformService::ReadClipboard { accept } => send(HostOutcome::Clipboard(clipboard::read_clipboard(accept))),
            PlatformService::WriteClipboard { items } => {
                send(clipboard::write_clipboard(&items).map_or_else(HostOutcome::Error, |()| HostOutcome::ClipboardWritten));
            }
            PlatformService::Print { document } => {
                let sender = self.sender.clone();
                let window = self.id;
                return Some(printing::present(self.window.clone(), document, move |outcome| {
                    crate::os::complete_effect(&sender, window, id, outcome);
                }));
            }
        }
        Some(Box::new(|| {}))
    }

    fn show_text_actions(&mut self, id: CallTicket, request: TextActions) -> Option<RequestCleanup> {
        let action = text_actions::show_definition(&self.view, &request).then_some(TextAction::LookUp);
        crate::os::complete_effect(&self.sender, self.id, id, HostEffectResult::TextActions(action));
        Some(Box::new(|| {}))
    }

    fn show(&mut self) {
        if let Some(child) = &self.child {
            child.show(&self.window);
        } else if self.window.styleMask().contains(NSWindowStyleMask::NonactivatingPanel) {
            self.window.orderFrontRegardless();
        } else {
            if std::mem::take(&mut self.activate_on_show) {
                NSApplication::sharedApplication(MainThreadMarker::from(&*self.window)).activate();
            }
            self.focus();
        }
        self.chrome.did_show();
        if let Some(clock) = &self.clock {
            clock.did_show();
        }
    }

    fn close(&mut self) {
        dock_progress::DockProgress::update(&self.dock_progress, self.id, None, MainThreadMarker::from(&*self.window));
        self.editor.focused(false);
        self.modals.close();
        self.set_frame_clock_activity(FrameClockActivity::Paused);
        if let Some(child) = &self.child {
            child.close(&self.window);
        }
        if !self.closed.replace(true) {
            self.window.close();
        }
    }
}

impl WindowModals for MacWindow {
    fn present_modal(&mut self, id: CallTicket, modal: ModalRequest) -> Option<ModalRequest> {
        let (sender, window) = (self.sender.clone(), self.id);
        self.modals.show(&self.view, id, modal, Rc::new(move |id, result| crate::os::complete_effect(&sender, window, id, result)));
        None
    }

    fn dismiss_modal(&mut self, id: CallTicket) {
        self.modals.withdraw(id);
    }
}

impl Drop for MacWindow {
    fn drop(&mut self) {
        self.window.setDelegate(None);
        self.close();
        self.routing.borrow_mut().remove(&NonNull::from(&*self.window));
        self.materials.clear();
    }
}
