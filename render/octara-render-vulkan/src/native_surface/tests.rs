use super::*;
use octara_core::model::{
    inspect::capture::PaintSample,
    scene::identity::{FencingEpoch, FrameStamp, TreeId},
};
use octara_render::frame::writer::RamFrameWriter;
use raw_window_handle::{RawDisplayHandle, RawWindowHandle, XlibDisplayHandle, XlibWindowHandle};
use std::{
    ffi::{CStr, c_char, c_int, c_uint, c_ulong, c_void},
    ptr::{self, NonNull},
    time::{Duration, Instant},
};

unsafe extern "C" {
    fn dlopen(file: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> c_int;
}

struct Xlib {
    library: NonNull<c_void>,
    display: NonNull<c_void>,
}

impl Xlib {
    fn open() -> Self {
        // SAFETY: The filename is NUL-terminated and RTLD_NOW resolves all symbols before use.
        let library = NonNull::new(unsafe { dlopen(c"libX11.so.6".as_ptr(), 2) }).expect("Xlib");
        // SAFETY: These signatures match the library's exported functions.
        let open: unsafe extern "C" fn(*const c_char) -> *mut c_void = unsafe { std::mem::transmute(symbol(library, c"XOpenDisplay")) };
        // SAFETY: A null display name asks Xlib to use DISPLAY.
        let display = NonNull::new(unsafe { open(ptr::null()) }).expect("X11 display");
        Self { library, display }
    }

    fn surface(&self, [width, height]: [u32; 2]) -> Surface {
        type Create = unsafe extern "C" fn(*mut c_void, c_ulong, c_int, c_int, c_uint, c_uint, c_uint, c_ulong, c_ulong) -> c_ulong;
        type WindowRequest = unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int;
        // SAFETY: Xlib supplies these signatures and the display connection is live.
        let window = unsafe {
            let root: unsafe extern "C" fn(*mut c_void) -> c_ulong = std::mem::transmute(symbol(self.library, c"XDefaultRootWindow"));
            let create: Create = std::mem::transmute(symbol(self.library, c"XCreateSimpleWindow"));
            let map: WindowRequest = std::mem::transmute(symbol(self.library, c"XMapWindow"));
            let sync: unsafe extern "C" fn(*mut c_void, c_int) -> c_int = std::mem::transmute(symbol(self.library, c"XSync"));
            let display = self.display.as_ptr();
            let window = create(display, root(display), 0, 0, width, height, 0, 0, 0);
            map(display, window);
            sync(display, 0);
            window
        };
        let display = RawDisplayHandle::Xlib(XlibDisplayHandle::new(Some(self.display), 0));
        let window = RawWindowHandle::Xlib(XlibWindowHandle::new(window));
        // SAFETY: The test keeps the connection and both windows alive through drawable retirement.
        unsafe { Surface::new(display, window) }.unwrap()
    }
}

impl Drop for Xlib {
    fn drop(&mut self) {
        // SAFETY: The connection and library are live and all native resources have been released.
        unsafe {
            let close: unsafe extern "C" fn(*mut c_void) -> c_int = std::mem::transmute(symbol(self.library, c"XCloseDisplay"));
            close(self.display.as_ptr());
            dlclose(self.library.as_ptr());
        }
    }
}

fn symbol(library: NonNull<c_void>, name: &CStr) -> *mut c_void {
    // SAFETY: Callers retain the loaded library through symbol use.
    let pointer = unsafe { dlsym(library.as_ptr(), name.as_ptr()) };
    assert!(!pointer.is_null(), "missing Xlib symbol {name:?}");
    pointer
}

fn acquire(surface: &RenderSurface, color: OutputColor) -> VulkanDrawableTarget {
    let deadline = Instant::now() + Duration::from_secs(1);
    loop {
        match surface.acquire(color) {
            DrawableAcquisition::Ready(target) => return target,
            DrawableAcquisition::Retry if Instant::now() < deadline => std::thread::yield_now(),
            _ => panic!("Vulkan drawable unavailable"),
        }
    }
}

#[test]
fn native_surfaces_retain_one_device_and_retire_independently() {
    if std::env::var_os("OCTARA_TEST_VULKAN_X11").is_none() {
        return;
    }
    let x11 = Xlib::open();
    let physical = x11.surface([32, 16]);
    let device = RenderDevice::for_frame_surface(&physical).unwrap();
    let weak = Arc::downgrade(&device);
    let first = device.create_surface(physical).unwrap();
    let second = device.create_surface(x11.surface([16, 24])).unwrap();
    assert!(Arc::ptr_eq(first.render_device(), second.render_device()));

    let generation = Arc::new(DeviceGeneration::new(1, None));
    let first_color = first.configure(&generation, [32, 16], false).unwrap().unwrap();
    let second_color = second.configure(&generation, [16, 24], false).unwrap().unwrap();
    let first_target = acquire(&first, first_color);
    assert_eq!(first_target.image.target().2.width, 32);

    let draw_second = || {
        let target = acquire(&second, second_color);
        assert_eq!(target.image.target().2.height, 24);
        let frame = RamFrameWriter::new([16.0, 24.0], 1.0).finish().unwrap();
        let stamp = FrameStamp {
            tree: TreeId::new([0, 0], 1),
            frame: 1,
            surface_generation: 1,
            device_generation: 1,
            native_rev: 1,
            epoch: FencingEpoch(1),
            sample: PaintSample { revision: 1, sampled_at: Duration::ZERO },
        };
        second.draw_frame(&generation, target, frame.view(), &FrameAssets::default(), FrameParameters { stamp }).unwrap()
    };
    let drawn = draw_second();
    assert_eq!(drawn.profile.frame_index, 1);
    assert!(matches!(drawn.target.present(), Ok(DrawablePresent::Presented)));
    drop(device);
    drop(first);
    drop(first_target);
    assert!(weak.upgrade().is_some());

    let drawn = draw_second();
    assert_eq!(drawn.profile.frame_index, 2);
    assert!(matches!(drawn.target.present(), Ok(DrawablePresent::Presented)));
    assert_eq!(generation.pending_submissions(), 1);
    drop(second);
    assert_eq!(generation.pending_submissions(), 0);
    assert!(drawn.progress.gpu_complete());
    assert!(weak.upgrade().is_none());
}
