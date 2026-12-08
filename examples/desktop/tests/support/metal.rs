use octara_render_metal::RenderDevice;

pub fn available() -> bool {
    match RenderDevice::system_default_frame() {
        Ok(_) => true,
        Err(error) if error.diagnostic().is_some() && std::env::var_os("OCTARA_REQUIRE_GPU").is_none() => {
            eprintln!("{error}");
            false
        }
        Err(error) => panic!("{error}"),
    }
}
