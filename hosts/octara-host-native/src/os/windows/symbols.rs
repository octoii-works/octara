//! Segoe Fluent Icons from the Windows system font registry.

use super::wide;
use octara_core::model::{
    scene::geometry::Rect,
    scene::paint::{FillRule, IconShape, Path, PathStyle, SymbolIcon, VectorIcon},
    surface::host::capabilities::HostSurfaceKind,
};
use octara_pipeline::{ResolvedSymbol, SymbolResolver};
use skrifa::{
    FontRef, MetadataProvider,
    instance::{LocationRef, Size},
    outline::{DrawSettings, OutlinePen},
    string::StringId,
};
use std::{
    ffi::OsString,
    fs,
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    ptr,
    sync::{Arc, OnceLock},
};
use windows_sys::Win32::System::{
    Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
    SystemInformation::GetSystemWindowsDirectoryW,
};

const FAMILY: &str = "Segoe Fluent Icons";

pub(crate) struct WindowsSymbols(Option<Arc<[u8]>>);

impl WindowsSymbols {
    pub(crate) fn discover() -> Self {
        static FACE: OnceLock<Option<Arc<[u8]>>> = OnceLock::new();
        Self(FACE.get_or_init(load).clone())
    }

    pub(crate) fn available(&self) -> bool {
        self.0.is_some()
    }
}

impl SymbolResolver for WindowsSymbols {
    fn surface(&self) -> HostSurfaceKind {
        HostSurfaceKind::Windows
    }

    fn resolve(&self, symbol: &SymbolIcon, points: f32, _: f32) -> Option<ResolvedSymbol> {
        if !points.is_finite() || points <= 0.0 {
            return None;
        }
        let code = symbol.windows?;
        let font = FontRef::new(self.0.as_deref()?).ok()?;
        let id = font.charmap().map(code)?;
        let glyphs = font.outline_glyphs();
        let outline = glyphs.get(id)?;
        let mut pen = Pen(Some(Path::new()));
        outline.draw(DrawSettings::unhinted(Size::new(points), LocationRef::default()), &mut pen).ok()?;
        let path = pen.0?;
        let bounds: Rect = path.bounds()?;
        if bounds.is_empty() {
            return None;
        }
        Some(ResolvedSymbol::Vector(VectorIcon::new(
            format!("Segoe Fluent Icons U+{:04X}", u32::from(code)),
            bounds,
            [IconShape { path, style: PathStyle::Fill(FillRule::NonZero) }],
        )))
    }
}

fn load() -> Option<Arc<[u8]>> {
    for path in [registered_face(), windows_fonts().map(|directory| directory.join("SegoeIcons.ttf"))].into_iter().flatten() {
        let Ok(bytes) = fs::read(path) else { continue };
        let Ok(font) = FontRef::new(&bytes) else { continue };
        if font.localized_strings(StringId::FAMILY_NAME).any(|name| name.to_string() == FAMILY) {
            return Some(bytes.into());
        }
    }
    None
}

fn registered_face() -> Option<PathBuf> {
    let key = wide("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Fonts");
    let value = wide("Segoe Fluent Icons (TrueType)");
    let mut name = [0_u16; 260];
    let mut bytes = u32::try_from(std::mem::size_of_val(&name)).ok()?;
    // SAFETY: The UTF-16 keys and the supplied buffer remain live through this registry read.
    let error = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), value.as_ptr(), RRF_RT_REG_SZ, ptr::null_mut(), name.as_mut_ptr().cast(), &mut bytes)
    };
    if error != 0 {
        return None;
    }
    let end = name.iter().position(|&code| code == 0)?;
    let file = PathBuf::from(OsString::from_wide(&name[..end]));
    if file.is_absolute() { Some(file) } else { Some(windows_fonts()?.join(file)) }
}

fn windows_fonts() -> Option<PathBuf> {
    let mut directory = [0_u16; 260];
    // SAFETY: The buffer is writable for the number of UTF-16 units passed to Windows.
    let length = unsafe { GetSystemWindowsDirectoryW(directory.as_mut_ptr(), directory.len() as u32) } as usize;
    if length == 0 || length >= directory.len() {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(&directory[..length])).join("Fonts"))
}

struct Pen(Option<Path>);

impl Pen {
    fn write(&mut self, command: impl FnOnce(Path) -> Path) {
        self.0 = self.0.take().map(command);
    }
}

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.write(|path| path.move_to((x, -y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.write(|path| path.line_to((x, -y)));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.write(|path| path.curve_to((x, -y), (cx, -cy)));
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.write(|path| path.cubic_bezier_to((x, -y), (a, -b), (c, -d)));
    }
    fn close(&mut self) {
        self.write(Path::close);
    }
}
