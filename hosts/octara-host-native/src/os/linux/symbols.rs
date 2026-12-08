//! Symbolic SVGs from the current Freedesktop icon theme.

use octara_core::model::scene::paint::SymbolIcon;
use octara_core::model::surface::host::capabilities::HostSurfaceKind;
use octara_pipeline::{ResolvedSymbol, SymbolResolver};
use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
};

pub(crate) struct LinuxSymbols {
    roots: Vec<PathBuf>,
    theme: String,
}

impl LinuxSymbols {
    pub(crate) fn discover() -> Self {
        let home = env::var_os("HOME").map(PathBuf::from);
        let data_home = env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| home.as_ref().map(|home| home.join(".local/share")));
        let data_dirs =
            env::var_os("XDG_DATA_DIRS").filter(|dirs| !dirs.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        let roots = data_home
            .into_iter()
            .chain(env::split_paths(&data_dirs))
            .filter(|path| path.is_absolute())
            .map(|path| path.join("icons"))
            .collect();
        let config = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| home.as_ref().map(|home| home.join(".config")));
        let theme = config
            .and_then(|config| {
                let desktop = env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
                if desktop.split(':').any(|name| name.eq_ignore_ascii_case("kde"))
                    && let Some(theme) = setting(&config.join("kdeglobals"), "Icons", "Theme")
                {
                    return Some(theme);
                }
                setting(&config.join("gtk-4.0/settings.ini"), "Settings", "gtk-icon-theme-name")
            })
            .unwrap_or_else(|| "hicolor".into());
        Self { roots, theme }
    }

    fn lookup(&self, name: &str, points: f32, scale: f32) -> Option<PathBuf> {
        if !name.ends_with("-symbolic") || !valid_component(name) {
            return None;
        }
        let file = format!("{name}.svg");
        let mut visited = BTreeSet::new();
        self.in_theme(&self.theme, &file, points * scale, &mut visited)
            .or_else(|| self.in_theme("hicolor", &file, points * scale, &mut visited))
    }

    fn in_theme(&self, theme: &str, file: &str, pixels: f32, visited: &mut BTreeSet<String>) -> Option<PathBuf> {
        if !valid_component(theme) || !visited.insert(theme.into()) {
            return None;
        }
        let index = self.roots.iter().find_map(|root| fs::read_to_string(root.join(theme).join("index.theme")).ok())?;
        let directories = value(&index, "Icon Theme", "Directories")
            .into_iter()
            .chain(value(&index, "Icon Theme", "ScaledDirectories"))
            .flat_map(|value| value.split(',').map(str::trim));
        let candidate = directories
            .filter(|directory| directory.split('/').all(valid_component))
            .filter_map(|directory| {
                let image = self.roots.iter().map(|root| root.join(theme).join(directory).join(file)).find(|image| image.is_file())?;
                let get = |key| value(&index, directory, key).and_then(|item| item.parse::<f32>().ok()).filter(|value| value.is_finite());
                let size = get("Size").unwrap_or(pixels);
                let scale = get("Scale").unwrap_or(1.0);
                let (min, max) = match value(&index, directory, "Type") {
                    Some("Scalable") => (get("MinSize").unwrap_or(size), get("MaxSize").unwrap_or(size)),
                    Some("Fixed") => (size, size),
                    _ => {
                        let threshold = get("Threshold").unwrap_or(2.0);
                        (size - threshold, size + threshold)
                    }
                };
                let distance = (min * scale - pixels).max(pixels - max * scale).max(0.0);
                Some((distance, image))
            })
            .min_by(|(a, _), (b, _)| a.total_cmp(b));
        candidate.map(|(_, image)| image).or_else(|| {
            value(&index, "Icon Theme", "Inherits")?
                .split(',')
                .map(str::trim)
                .find_map(|parent| self.in_theme(parent, file, pixels, visited))
        })
    }
}

impl SymbolResolver for LinuxSymbols {
    fn surface(&self) -> HostSurfaceKind {
        HostSurfaceKind::Linux
    }

    fn resolve(&self, symbol: &SymbolIcon, points: f32, backing_scale: f32) -> Option<ResolvedSymbol> {
        let path = self.lookup(symbol.linux.as_deref()?, points, backing_scale)?;
        let svg = fs::read_to_string(path).ok()?;
        octara_core::model::scene::paint::svg::parse(&svg).ok().map(ResolvedSymbol::Vector)
    }
}

fn valid_component(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'@'))
}

fn setting(path: &Path, section: &str, key: &str) -> Option<String> {
    value(&fs::read_to_string(path).ok()?, section, key).map(str::to_owned)
}

fn value<'a>(document: &'a str, section: &str, key: &str) -> Option<&'a str> {
    document
        .lines()
        .map(str::trim)
        .skip_while(|line| line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) != Some(section))
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter_map(|line| line.split_once('='))
        .find_map(|(name, value)| (name.trim() == key).then(|| value.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbolic_svg_searches_the_configured_theme_before_its_parents() {
        let root = tempfile::tempdir().unwrap();
        for (theme, inherits) in [("current", "\nInherits=parent"), ("parent", "")] {
            let directory = root.path().join(theme);
            fs::create_dir_all(directory.join("16x16/actions")).unwrap();
            fs::write(
                directory.join("index.theme"),
                format!("[Icon Theme]\nDirectories=16x16/actions{inherits}\n[16x16/actions]\nType=Fixed\nSize=16\n"),
            )
            .unwrap();
        }
        let svg = r#"<svg viewBox="0 0 16 16" xmlns="http://www.w3.org/2000/svg"><path d="M2 2h12v12H2z"/></svg>"#;
        let name = "edit-find-symbolic";
        let in_theme = |theme: &str| root.path().join(format!("{theme}/16x16/actions/{name}.svg"));
        fs::write(in_theme("parent"), svg).unwrap();
        let resolver = LinuxSymbols { roots: vec![root.path().into()], theme: "current".into() };
        assert_eq!(resolver.lookup(name, 16.0, 2.0), Some(in_theme("parent")));
        fs::write(in_theme("current"), svg).unwrap();
        assert_eq!(resolver.lookup(name, 16.0, 1.0), Some(in_theme("current")));
        assert!(matches!(resolver.resolve(&SymbolIcon::new().linux(name), 16.0, 1.0), Some(ResolvedSymbol::Vector(_))));
        assert!(resolver.lookup("../edit-find-symbolic", 16.0, 1.0).is_none());
    }
}
