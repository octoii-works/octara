use super::{Activity, Scene, editor, modals};
use crate::os::{ActiveEditorView, OsWindow, PlatformSender, RequestCleanup, SurfaceScene, WindowHostEvent, WindowModals, WindowTextInput};
use jni::objects::{GlobalRef, JValue};
use octara::module::CallTicket;
use octara::module::{HostSurface, HostSurfaceKind, RawNativeSurface};
use octara::runtime::SurfaceId;
use octara_core::model::scene::geometry::SurfaceViewport;
use octara_core::model::scene::identity::TargetGuard;
use octara_core::model::surface::effect::PlatformService;
use raw_window_handle::{AndroidDisplayHandle, AndroidNdkWindowHandle, RawDisplayHandle, RawWindowHandle};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Arc;

pub(super) struct Surface(pub(super) NonNull<c_void>);

#[link(name = "android")]
unsafe extern "C" {
    fn ANativeWindow_release(window: *mut c_void);
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: The initial ANativeWindow_fromSurface owned this reference.
        unsafe { ANativeWindow_release(self.0.as_ptr()) };
    }
}

#[derive(Clone, Copy)]
pub(super) struct Geometry {
    pub size: [u32; 2],
    pub density: f32,
}

#[derive(Default)]
pub(super) struct WindowState {
    pub peer: i64,
    pub root: RefCell<Option<GlobalRef>>,
    pub fit_content: bool,
    pub content_height: Cell<Option<f32>>,
    pub geometry: Cell<Option<Geometry>>,
    pub surface: RefCell<Option<Rc<Surface>>>,
    pub id: Cell<Option<SurfaceId>>,
    pub sender: RefCell<Option<PlatformSender>>,
    pub scene: Scene,
    pub overlay: editor::Overlay,
    pub modal: Cell<Option<modals::Active>>,
    pub back_enabled: Cell<bool>,
    pub back_id: Cell<u64>,
    pub back_in_progress: Cell<bool>,
    pub active: Cell<bool>,
}

pub(super) struct AndroidWindow {
    pub(super) activity: Arc<Activity>,
    pub(super) state: Rc<WindowState>,
    surface: Rc<Surface>,
    editor: editor::Context,
}

impl AndroidWindow {
    pub(super) fn new(activity: Arc<Activity>, state: Rc<WindowState>, surface: Rc<Surface>) -> Self {
        let editor = editor::Context::new(activity.clone(), state.clone());
        Self { activity, state, surface, editor }
    }
}

// SAFETY: The window retains the ANativeWindow until the swapchain has retired.
unsafe impl OsWindow for AndroidWindow {
    fn raw_handles(&self) -> Result<(RawDisplayHandle, RawWindowHandle), String> {
        Ok((
            RawDisplayHandle::Android(AndroidDisplayHandle::new()),
            RawWindowHandle::AndroidNdk(AndroidNdkWindowHandle::new(self.surface.0)),
        ))
    }

    fn host_surface(&self) -> HostSurface<'_> {
        let surface = HostSurface::new(HostSurfaceKind::Android, self.state.id.get()).with_opaque(&self.editor);
        let root = self.state.root.borrow();
        let root = root.as_ref().unwrap_or(&self.activity.root);
        let handles = NonNull::new(self.activity.object.as_obj().as_raw().cast()).zip(NonNull::new(root.as_obj().as_raw().cast()));
        let vm = NonNull::new(self.activity.vm.get_java_vm_pointer().cast());
        vm.zip(handles).map_or(surface, |(vm, (activity, root_view))| {
            // SAFETY: The Activity owns both JNI global references and borrows the live process JVM.
            unsafe { surface.with_raw_native(RawNativeSurface::Android { vm, activity, root_view }) }
        })
    }

    fn physical_size(&self) -> [u32; 2] {
        self.state.geometry.get().map_or([0, 0], |geometry| geometry.size)
    }

    fn scale_factor(&self) -> f32 {
        self.state.geometry.get().map_or(1.0, |geometry| geometry.density)
    }

    fn is_focused(&self) -> bool {
        self.state.active.get()
    }

    fn send_request(&mut self, _id: CallTicket, _request: PlatformService) -> Option<RequestCleanup> {
        None
    }

    fn text_input(&mut self) -> &mut dyn WindowTextInput {
        self
    }

    fn scene(&mut self) -> Option<&mut dyn SurfaceScene> {
        Some(self)
    }

    fn modals(&mut self) -> Option<&mut dyn WindowModals> {
        Some(self)
    }

    fn update_surface_content_height(&mut self, height: f32) {
        if self.state.fit_content
            && height.is_finite()
            && height > 0.0
            && self.state.content_height.get().is_none_or(|previous| (previous - height).abs() >= 1.0)
        {
            self.state.content_height.set(Some(height));
            self.activity.call("resizeOctaraSheet", "(JF)V", &[JValue::Long(self.state.peer), JValue::Float(height)]);
        }
    }

    fn close(&mut self) {
        self.state.overlay.clear(&self.activity);
        if let Some(modal) = self.state.modal.take() {
            self.activity.call("dismissModal", "()V", &[]);
            if let (Some(window), Some(sender)) = (self.state.id.get(), self.state.sender.borrow().as_ref()) {
                crate::os::complete_effect(sender, window, modal.id, modal.result(None));
            }
        }
        if self.state.peer == 0 && self.state.geometry.get().is_some() {
            self.activity.call("finish", "()V", &[]);
        }
    }
}

impl WindowTextInput for AndroidWindow {
    fn sync_text_input(&mut self, _: Option<&ActiveEditorView<'_>>) {}

    fn inspect_text_input(&self) -> serde_json::Value {
        serde_json::json!({"attached": self.state.overlay.is_attached()})
    }
}

impl SurfaceScene for AndroidWindow {
    fn viewport(&self, viewport: SurfaceViewport) -> SurfaceViewport {
        self.state.scene.viewport(viewport)
    }

    fn keyboard_open(&self) -> bool {
        self.state.scene.keyboard.get() > 0.0
    }

    fn sync_back(&mut self, owner: Option<TargetGuard>) {
        self.state.back_enabled.set(owner.is_some());
    }

    fn did_present(&mut self) {}

    fn set_suspended(&mut self, _: bool) {}

    fn drain_scene_events(&mut self, _: &mut Vec<WindowHostEvent>) {}
}
