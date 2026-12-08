use std::ffi::c_void;

/// # Safety
/// Android calls this with the live Java VM that loaded the library.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn JNI_OnLoad(vm: *mut c_void, _: *mut c_void) -> i32 {
    // SAFETY: Android supplies the VM pointer during library loading.
    unsafe { octara_host_native::register_android_app(vm.cast(), application_entry, None) }
}
