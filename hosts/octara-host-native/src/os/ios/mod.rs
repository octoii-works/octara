//! UIKit application, window, and platform services.

mod app;
mod container;
mod controls;
mod editor;
mod fold;
mod gestures;
mod metal_view;
mod modals;
mod navigation;
pub(super) mod overlay_view;
mod preferences;
mod presentation;
mod printing;
mod scene;
mod sheet_detents;
mod text_actions;
mod text_input;
mod view;

use super::apple_frame_clock::DisplayClock;
use super::apple_materials::SurfaceMaterials;
use super::apple_media::encode_oriented_png;
use crate::os::{
    FrameClockActivity, HostWake, OsHost, OsWindow, OsWindowContext, PlatformEvent, PlatformSender, RequestCleanup, ShellDriver,
    SurfacePresenter, SurfaceScene, WindowChromeHost, WindowTextInput,
};
use editor::{ContentView, TextInput};
use navigation::{BackNavigation, Bars};
use objc2::rc::{Retained, Weak};
use objc2::{ClassType, MainThreadMarker};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSPoint, NSRect, NSSize, NSString, NSURL};
use objc2_quartz_core::CAMetalLayer;
use objc2_ui_kit::{
    UIAccessibilityDarkerSystemColorsEnabled, UIAccessibilityIsReduceMotionEnabled, UIAccessibilityIsReduceTransparencyEnabled,
    UIApplication, UIColor, UIFont, UIFontTextStyleBody, UIImage, UIImageOrientation, UIPasteboard, UIStatusBarStyle, UIUserInterfaceStyle,
    UIView,
};
use octara::SurfaceOptions;
use octara::module::CallTicket;
use octara::module::{HostSurface, HostSurfaceKind, RawNativeSurface};
use octara::runtime::SurfaceId;
use octara_core::model::scene::geometry::SurfaceViewport;
use octara_core::model::surface::clipboard::{ClipboardItem, ClipboardKinds};
use octara_core::model::surface::effect::{HostEffectResult, HostError, HostOutcome, PlatformService, TextActions};
use octara_core::model::surface::host::HostReply;
use octara_core::model::surface::surface::{StatusBarStyle, WindowMaterial};
use octara_core::model::surface::surface::{SurfaceGeometry, WindowLevel};
use octara_core::model::theme::ColorScheme;
use raw_window_handle::{RawDisplayHandle, RawWindowHandle, UiKitDisplayHandle, UiKitWindowHandle};
use scene::AreaConnection;
use std::cell::RefCell;
use std::path::PathBuf;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Arc;
use view::{Controller, NativeWindow};

pub(super) const SURFACE_KIND: HostSurfaceKind = HostSurfaceKind::Ios;

pub(super) fn create() -> Box<dyn OsHost> {
    Box::new(IosHost { events: Arc::new(app::Queue::default()), preferences: None, memory_pressure: None })
}

struct IosHost {
    events: Arc<app::Queue>,
    preferences: Option<super::apple_preferences::Observer>,
    memory_pressure: Option<super::apple_preferences::Observer>,
}

impl OsHost for IosHost {
    fn run(self: Box<Self>, driver: Box<dyn ShellDriver>) -> Result<(), String> {
        app::run(self, driver)
    }

    fn wake(&self) -> HostWake {
        self.events.wake()
    }

    fn reduced_motion(&self) -> Option<bool> {
        Some(UIAccessibilityIsReduceMotionEnabled())
    }

    fn reduced_transparency(&self) -> Option<bool> {
        Some(UIAccessibilityIsReduceTransparencyEnabled())
    }

    fn locale(&self) -> Option<Arc<str>> {
        super::apple_preferences::locale()
    }

    fn color_scheme(&self) -> Option<ColorScheme> {
        let traits = scene::current()?.traitCollection();
        // SAFETY: The collection belongs to the current UIKit scene.
        let style = unsafe { traits.userInterfaceStyle() };
        match style {
            UIUserInterfaceStyle::Dark => Some(ColorScheme::Dark),
            UIUserInterfaceStyle::Light => Some(ColorScheme::Light),
            _ => None,
        }
    }

    fn text_scale(&self) -> Option<f32> {
        // SAFETY: The body style is a UIKit constant and the font is live.
        let point_size = unsafe { UIFont::preferredFontForTextStyle(UIFontTextStyleBody).pointSize() };
        Some(point_size as f32 / 17.0)
    }

    fn bold_text(&self) -> Option<bool> {
        Some(objc2_ui_kit::UIAccessibilityIsBoldTextEnabled())
    }

    fn high_contrast(&self) -> Option<bool> {
        Some(UIAccessibilityDarkerSystemColorsEnabled())
    }

    fn take_launch_items(&mut self) -> (Vec<String>, Vec<PathBuf>) {
        scene::take_launch_items()
    }

    fn application_active(&self) -> Option<bool> {
        Some(scene::foreground())
    }

    fn background_thread_setup(&self) -> Option<fn()> {
        Some(super::scheduling::background)
    }

    fn is_ready(&self) -> bool {
        scene::ready()
    }

    fn report_error(&self, error: &str) {
        unsafe extern "C" {
            fn NSLog(format: *const NSString, ...);
        }
        let message = NSString::from_str(error);
        let format = NSString::from_str("Octara: %@");
        // SAFETY: The Objective-C string operands are retained through the call.
        unsafe { NSLog(&*format, &*message as *const NSString) };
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
        let main = MainThreadMarker::new().ok_or("UIKit requires the application main thread")?;
        let OsWindowContext { config, sender, transparent, container_parent } = context;
        let scene = scene::current().ok_or("The UIKit scene is disconnected")?;
        let window = options.kind.parent().is_none().then(|| NativeWindow::new(main, id, sender.clone(), &scene));
        let bounds = window.as_ref().map_or_else(
            || NSRect::new(NSPoint::ZERO, NSSize::new(f64::from(options.viewport.size.width), f64::from(options.viewport.size.height))),
            |window| window.bounds(),
        );
        let content = ContentView::new(main, bounds, id, sender.clone());
        content.setContentScaleFactor(scene.screen().scale());
        let (style, hidden) = status_bar_appearance(options.presentation.status_bar, options.presentation.theme.scheme);
        let controller = Controller::new(content.clone(), style, hidden);
        if let Some(window) = &window {
            window.setRootViewController(Some(&controller));
            window.setHidden(true);
            window.layoutIfNeeded();
            scene::register(window);
        }

        let plain_content: Retained<UIView> = Retained::into_super(content.clone());
        let weak_view = Weak::new(&*content);
        let area = AreaConnection::new(
            &content,
            Rc::new(move || {
                if let Some(view) = weak_view.load() {
                    view.refresh_viewport();
                }
            }),
        );
        let editor = TextInput::new(content.clone());
        let back = window.as_ref().map(|window| {
            BackNavigation::new(
                Retained::into_super(window.clone()),
                Retained::into_super(controller.clone()),
                plain_content.clone(),
                sender.clone(),
            )
        });
        let gestures = gestures::Recognizers::new(&plain_content, sender.clone(), id);
        let render = metal_view::MetalView::new(&content);
        let layer = render.layer().downcast::<CAMetalLayer>().map_err(|_| "UIKit render view has no CAMetalLayer")?;
        content.attach_render_layer(layer.clone());
        let clock = (!config.manual_clock).then(|| Rc::new(DisplayClock::new(&plain_content, &layer, id, sender.clone())));
        let child = options
            .kind
            .parent()
            .map(|_| {
                container::Container::new(
                    &options.kind,
                    container_parent,
                    Retained::into_super(controller.clone()),
                    options.viewport.size,
                    id,
                    sender.clone(),
                    clock.as_ref(),
                )
            })
            .transpose()?;
        let bars = Bars::new(main, {
            let sender = sender.clone();
            Rc::new(move |action| crate::os::reply(&sender, id, HostReply::ChromeAction { window: id, action }))
        });
        let mut host = IosWindow {
            child,
            materials: SurfaceMaterials::default(),
            bars,
            overlays: Default::default(),
            editor,
            back,
            modals: modals::Modals::default(),
            _gestures: gestures,
            _area: area,
            clock,
            sender,
            id,
            content,
            render,
            controller,
            window,
            suspended: !scene::active(),
            layer,
            transactional: false,
            last_viewport: RefCell::new(None),
        };
        host.set_transparent(transparent);
        Ok(Box::new(host))
    }

    fn open_url(&mut self, url: &str) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) else { return };
        // SAFETY: The empty options dictionary has the types required by UIKit.
        unsafe { UIApplication::sharedApplication(mtm).openURL_options_completionHandler(&url, &NSDictionary::new(), None) };
    }

    fn read_clipboard(&mut self, accept: ClipboardKinds) -> Option<Vec<ClipboardItem>> {
        MainThreadMarker::new().map(|_| read_clipboard(accept))
    }

    fn write_clipboard(&mut self, items: &[ClipboardItem]) -> Result<(), HostError> {
        write_clipboard(items)
    }
}

struct IosWindow {
    materials: SurfaceMaterials,
    child: Option<container::Container>,
    bars: Bars,
    overlays: super::apple_overlay::slots::OverlaySlots,
    editor: TextInput,
    back: Option<BackNavigation>,
    modals: modals::Modals,
    _gestures: gestures::Recognizers,
    _area: AreaConnection,
    clock: Option<Rc<DisplayClock>>,
    sender: PlatformSender,
    id: SurfaceId,
    content: Retained<ContentView>,
    render: Retained<metal_view::MetalView>,
    controller: Retained<Controller>,
    window: Option<Retained<NativeWindow>>,
    suspended: bool,
    layer: Retained<CAMetalLayer>,
    transactional: bool,
    last_viewport: RefCell<Option<SurfaceViewport>>,
}

// SAFETY: The content view, controller, and window are retained for the entire
// host window lifetime. Hiding the window leaves the native objects alive.
unsafe impl OsWindow for IosWindow {
    fn raw_handles(&self) -> Result<(RawDisplayHandle, RawWindowHandle), String> {
        let mut handle = UiKitWindowHandle::new(NonNull::from(self.render.as_super()).cast());
        handle.ui_view_controller = Some(self.controller_handle());
        Ok((UiKitDisplayHandle::new().into(), handle.into()))
    }

    fn update_surface_content_height(&mut self, height: f32) {
        if let Some(child) = &self.child {
            child.update_content_height(height);
        }
    }

    fn host_surface(&self) -> HostSurface<'_> {
        let raw = RawNativeSurface::UiKit {
            underlay_view: NonNull::from(self.content.native_container()).cast(),
            overlay_view: NonNull::from(self.content.overlay_container()).cast(),
            ui_view_controller: self.controller_handle(),
        };
        // SAFETY: These retained UIKit objects outlive the borrowed surface.
        unsafe { HostSurface::new(SURFACE_KIND, Some(self.id)).with_raw_native(raw) }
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
        let controller = self.controller_handle();
        let view = self
            .overlays
            .mount(id, kind, self.content.overlay_container(), |parent| overlay_view::new(MainThreadMarker::from(parent), parent.bounds()));
        let raw = RawNativeSurface::UiKit {
            underlay_view: NonNull::from(self.content.native_container()).cast(),
            overlay_view: NonNull::from(view).cast(),
            ui_view_controller: controller,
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
        self.overlays.stage(self.content.overlay_container(), placements)
    }

    fn chrome_host(&mut self) -> Option<&mut dyn WindowChromeHost> {
        Some(self)
    }

    fn window_chrome(&mut self) -> octara::SurfaceChromeMetrics {
        let insets = self.bars.layout(&self.content);
        octara::SurfaceChromeMetrics { navigation_bar_height: insets.top, tab_bar_height: insets.bottom, ..Default::default() }
    }

    fn physical_size(&self) -> [u32; 2] {
        self.content.physical_size()
    }

    fn scale_factor(&self) -> f32 {
        self.content.contentScaleFactor() as f32
    }

    fn window_geometry(&mut self, viewport: SurfaceViewport) -> SurfaceGeometry {
        SurfaceGeometry { size: viewport.size, scale: viewport.scale, fullscreen: self.child.is_none(), ..Default::default() }
    }

    fn apply_presentation(
        &mut self,
        title: &str,
        color_scheme: ColorScheme,
        _material: WindowMaterial,
        status_bar: StatusBarStyle,
        _level: WindowLevel,
    ) {
        let appearance = match color_scheme {
            ColorScheme::Light => UIUserInterfaceStyle::Light,
            ColorScheme::Dark => UIUserInterfaceStyle::Dark,
        };
        if let Some(window) = &self.window {
            window.setOverrideUserInterfaceStyle(appearance);
            if let Some(scene) = window.windowScene() {
                scene.setTitle(Some(&NSString::from_str(title)));
            }
        } else {
            self.content.setOverrideUserInterfaceStyle(appearance);
            self.controller.setTitle(Some(&NSString::from_str(title)));
        }
        let (style, hidden) = status_bar_appearance(status_bar, color_scheme);
        self.controller.set_status(style, hidden);
    }

    fn focus(&mut self) {
        if let Some(window) = &self.window {
            window.makeKeyWindow();
        } else if self.native_focus() {
            self.editor.focus();
        }
    }

    fn is_focused(&self) -> bool {
        self.native_focus()
    }

    fn request_redraw(&mut self) {
        self.sender.send_event(PlatformEvent::WindowRedrawRequested(self.id));
    }

    fn set_transparent(&mut self, transparent: bool) {
        self.content.setOpaque(!transparent);
        if let Some(window) = &self.window {
            window.setOpaque(!transparent);
            if transparent {
                window.setBackgroundColor(Some(&UIColor::clearColor()));
            }
        }
        if transparent {
            self.content.setBackgroundColor(Some(&UIColor::clearColor()));
        }
    }

    fn set_native_hit_test(&mut self, hit_test: crate::os::NativeHitTest) {
        use objc2::DefinedClass;
        self.content.ivars().native_hit_test.replace(Some(hit_test));
    }

    fn close(&mut self) {
        self.materials.clear();
        self.close_native();
    }

    fn text_input(&mut self) -> &mut dyn WindowTextInput {
        self
    }

    fn modals(&mut self) -> Option<&mut dyn crate::os::WindowModals> {
        Some(self)
    }

    fn scene(&mut self) -> Option<&mut dyn SurfaceScene> {
        Some(self)
    }

    fn presentation(&mut self) -> Option<&mut dyn SurfacePresenter> {
        Some(self)
    }

    fn show(&mut self) {
        self.show_native();
    }

    fn send_request(&mut self, id: CallTicket, request: PlatformService) -> Option<RequestCleanup> {
        let outcome = match request {
            PlatformService::ReadClipboard { accept } => HostOutcome::Clipboard(read_clipboard(accept)),
            PlatformService::WriteClipboard { items } => {
                write_clipboard(&items).map_or_else(HostOutcome::Error, |()| HostOutcome::ClipboardWritten)
            }
            PlatformService::Print { document } => {
                let sender = self.sender.clone();
                let window = self.id;
                return Some(printing::present(self.content.as_super(), document, move |outcome| {
                    crate::os::complete_effect(&sender, window, id, outcome);
                }));
            }
        };
        crate::os::complete_effect(&self.sender, self.id, id, outcome);
        Some(Box::new(|| {}))
    }

    fn show_text_actions(&mut self, id: CallTicket, request: TextActions) -> Option<RequestCleanup> {
        let sender = self.sender.clone();
        let window = self.id;
        let gate = self.content.window()?.downcast::<NativeWindow>().ok()?.overlay_gate();
        text_actions::present(&self.content, &self.controller, gate, request, move |action| {
            crate::os::complete_effect(&sender, window, id, HostEffectResult::TextActions(action));
        })
    }
}

fn status_bar_appearance(style: StatusBarStyle, scheme: ColorScheme) -> (UIStatusBarStyle, bool) {
    let foreground = match (style, scheme) {
        (StatusBarStyle::Auto, ColorScheme::Dark) | (StatusBarStyle::Light, _) => UIStatusBarStyle::LightContent,
        (StatusBarStyle::Auto, ColorScheme::Light) | (StatusBarStyle::Dark, _) => UIStatusBarStyle::DarkContent,
        (StatusBarStyle::Hidden, _) => UIStatusBarStyle::Default,
    };
    (foreground, style == StatusBarStyle::Hidden)
}

fn read_clipboard(accept: ClipboardKinds) -> Vec<ClipboardItem> {
    let Some(_mtm) = MainThreadMarker::new() else { return Vec::new() };
    let pasteboard = UIPasteboard::generalPasteboard();
    let mut items = Vec::new();
    // SAFETY: These pasteboard reads are on the main thread.
    unsafe {
        if accept.contains(ClipboardKinds::TEXT)
            && let Some(texts) = pasteboard.strings()
        {
            items.extend(texts.iter().map(|text| ClipboardItem::Text(text.to_string())));
        }
        if accept.contains(ClipboardKinds::IMAGE)
            && let Some(images) = pasteboard.images()
        {
            items.extend(images.iter().filter_map(|image| clipboard_png(&image)));
        }
        if accept.contains(ClipboardKinds::FILES)
            && let Some(urls) = pasteboard.URLs()
        {
            let paths: Vec<_> = urls.iter().filter(|url| url.isFileURL()).filter_map(|url| url.to_file_path()).collect();
            if !paths.is_empty() {
                items.push(ClipboardItem::Files(paths));
            }
        }
    }
    items
}

fn clipboard_png(image: &UIImage) -> Option<ClipboardItem> {
    // SAFETY: This helper runs on the main thread as part of a pasteboard read.
    let bytes = if let Some(cg_image) = unsafe { image.CGImage() } {
        // SAFETY: The live image is still being read on the UIKit main thread.
        let orientation = match unsafe { image.imageOrientation() } {
            UIImageOrientation::UpMirrored => 2,
            UIImageOrientation::Down => 3,
            UIImageOrientation::DownMirrored => 4,
            UIImageOrientation::LeftMirrored => 5,
            UIImageOrientation::Right => 6,
            UIImageOrientation::RightMirrored => 7,
            UIImageOrientation::Left => 8,
            _ => 1,
        };
        encode_oriented_png(&cg_image, orientation).ok()?
    } else {
        image.png_representation()?.to_vec()
    };
    Some(ClipboardItem::Image { media_type: "image/png".into(), bytes })
}

fn has_paste_items() -> bool {
    // SAFETY: UIKit asks the responder to validate actions on the main thread.
    unsafe {
        let pasteboard = UIPasteboard::generalPasteboard();
        pasteboard.hasStrings() || pasteboard.hasImages() || pasteboard.hasURLs()
    }
}

fn write_clipboard(items: &[ClipboardItem]) -> Result<(), HostError> {
    let _mtm = MainThreadMarker::new().ok_or(HostError::Unavailable)?;
    let mut entries = Vec::new();
    for item in items {
        match item {
            ClipboardItem::Text(text) => entries
                .push(NSDictionary::from_slices(&[&*NSString::from_str("public.utf8-plain-text")], &[NSString::from_str(text).as_ref()])),
            ClipboardItem::Image { media_type, bytes } if media_type == "image/png" => {
                entries.push(NSDictionary::from_slices(&[&*NSString::from_str("public.png")], &[NSData::with_bytes(bytes).as_ref()]));
            }
            ClipboardItem::Files(paths) if !paths.is_empty() => {
                let kind = NSString::from_str("public.file-url");
                for path in paths {
                    let url = NSURL::from_file_path(path).ok_or(HostError::Failed)?;
                    entries.push(NSDictionary::from_slices(&[&*kind], &[url.as_ref()]));
                }
            }
            _ => return Err(HostError::Unavailable),
        }
    }
    if entries.is_empty() {
        return Err(HostError::Unavailable);
    }
    // SAFETY: UIKit pasteboard access is on the main thread. Values match their declared pasteboard types.
    unsafe { UIPasteboard::generalPasteboard().setItems(&NSArray::from_retained_slice(&entries)) };
    Ok(())
}
