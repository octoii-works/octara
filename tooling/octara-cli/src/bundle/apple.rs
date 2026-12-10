//! Build and stage macOS application bundles.

mod icons;
mod signing;

use super::{Context, configured_file, require_artifact, stage_file, tool};
use crate::{
    app_package::{copy_file, invalid},
    modules::{BasePaths, write_plist},
};
use plist::{Dictionary, Value};
use serde::Deserialize;
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Macos {
    info_plist: Option<PathBuf>,
    entitlements: Option<PathBuf>,
    privacy_manifest: Option<PathBuf>,
    metallibs: Vec<PathBuf>,
    signing_identity: Option<String>,
    notary_profile: Option<String>,
}

impl Macos {
    pub(super) fn bases(&self, app_root: &Path) -> Result<BasePaths, String> {
        let resolve = |path: Option<&Path>| path.map(|path| configured_file(app_root, path)).transpose();
        Ok(BasePaths { macos_info_plist: resolve(self.info_plist.as_deref())?, macos_entitlements: resolve(self.entitlements.as_deref())? })
    }
}

pub(super) fn target() -> Result<&'static str, String> {
    if cfg!(target_os = "macos") { Ok("aarch64-apple-darwin") } else { Err("macOS bundling requires macOS with Xcode".into()) }
}

struct Layout {
    app: PathBuf,
    executable: PathBuf,
    plist: PathBuf,
    resources: PathBuf,
}

impl Layout {
    fn new(output: &Path, package: &str) -> Self {
        let app = output.join(format!("{package}.app"));
        let contents = app.join("Contents");
        Self {
            app,
            executable: contents.join("MacOS").join(package),
            plist: contents.join("Info.plist"),
            resources: contents.join("Resources"),
        }
    }

    fn create(&self) -> io::Result<()> {
        fs::create_dir_all(&self.resources)?;
        fs::create_dir_all(self.executable.parent().expect("the executable is inside an app"))
    }
}

pub(super) fn package(cx: &Context<'_>) -> Result<(), String> {
    let config = &cx.config.macos;
    let merged = &cx.merged.macos;
    let mut info = merged.info_plist.clone();
    let minimum = minimum_os(&info)?.to_owned();
    bundle_info(&mut info, cx)?;
    signing::validate(config)?;

    let layout = Layout::new(cx.output, &cx.app.package);
    layout.create().map_err(|error| path_error(&layout.app, error))?;
    cx.build(Some(&minimum), cx.merged.frameworks.macos.iter().map(String::as_str), &layout.executable)?;
    cx.assets(&layout.resources)?;
    stage_libraries(cx, &config.metallibs, &layout.resources)?;
    if let Some(icon) = &cx.config.application.icon {
        icons::compile(cx, &cx.path(icon)?, &layout.resources, &minimum, &mut info)?;
    }
    stage_privacy_manifest(cx, config.privacy_manifest.as_deref(), &layout.resources)?;
    info.sort_keys();
    write_plist(&layout.plist, info).map_err(|error| path_error(&layout.plist, error))?;
    signing::sign(cx, &layout.app, merged.entitlements.clone())?;
    disk_image(cx, &layout.app)
}

fn bundle_info(info: &mut Dictionary, cx: &Context<'_>) -> Result<(), String> {
    let app = &cx.config.application;
    let version = app.version.split(['-', '+', '~']).next().unwrap_or(&app.version);
    if ["CFBundleShortVersionString", "CFBundleVersion"].into_iter().any(|key| !info.contains_key(key)) && version_tuple(version).is_none()
    {
        return Err(invalid("the Apple bundle version must contain up to three numeric components").to_string());
    }
    for (key, value) in [
        ("CFBundleIdentifier", app.id.as_str()),
        ("CFBundleName", app.name.as_str()),
        ("CFBundleDisplayName", app.name.as_str()),
        ("CFBundleShortVersionString", version),
        ("CFBundleVersion", version),
    ] {
        if !info.contains_key(key) {
            info.insert(key.into(), value.into());
        }
    }
    let id = info.get("CFBundleIdentifier").and_then(Value::as_string);
    if !id.is_some_and(|id| {
        id.split('.').all(|component| !component.is_empty() && component.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-'))
    }) {
        return Err(invalid("CFBundleIdentifier must use letters, digits, hyphens, and dot separators").to_string());
    }
    info.insert("CFBundleExecutable".into(), cx.app.package.as_str().into());
    info.insert("CFBundlePackageType".into(), "APPL".into());
    info.insert("CFBundleSupportedPlatforms".into(), Value::Array(vec!["MacOSX".into()]));
    Ok(())
}

fn version_tuple(text: &str) -> Option<[u32; 3]> {
    let mut version = [0; 3];
    let mut components = text.split('.');
    for component in &mut version {
        let Some(part) = components.next() else { break };
        if !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        *component = part.parse().ok()?;
    }
    if components.next().is_some() { None } else { Some(version) }
}

fn minimum_os(info: &Dictionary) -> Result<&str, String> {
    let (key, floor) = ("LSMinimumSystemVersion", "15.4");
    let floor_version = version_tuple(floor).expect("the supported OS floor has a numeric version");
    if let Some(value) = info.get(key).and_then(Value::as_string)
        && version_tuple(value).is_some_and(|version| version >= floor_version)
    {
        return Ok(value);
    }
    Err(invalid(format!("{key} must be an OS version of at least {floor}")).to_string())
}

fn stage_libraries(cx: &Context<'_>, libraries: &[PathBuf], resources: &Path) -> Result<(), String> {
    for relative in libraries {
        let source = cx.path(relative)?;
        let name = relative.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        if !name.ends_with(".metallib") {
            return Err(invalid(format!("{} must name a custom .metallib resource", relative.display())).to_string());
        }
        copy_file(&source, &resources.join(name)).map_err(|error| path_error(&source, error))?;
    }
    Ok(())
}

fn stage_privacy_manifest(cx: &Context<'_>, configured: Option<&Path>, resources: &Path) -> Result<(), String> {
    let name = "PrivacyInfo.xcprivacy";
    let destination = resources.join(name);
    if let Some(configured) = configured {
        return stage_file(&cx.path(configured)?, &destination);
    }
    let project_manifest = cx.app.manifest_dir.join(name);
    match fs::symlink_metadata(&project_manifest) {
        Ok(_) => return stage_file(&cx.path(Path::new(name))?, &destination),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(path_error(&project_manifest, error)),
    }

    let reasons = [
        ("NSPrivacyAccessedAPICategoryFileTimestamp", "C617.1"),
        ("NSPrivacyAccessedAPICategorySystemBootTime", "35F9.1"),
        ("NSPrivacyAccessedAPICategoryUserDefaults", "CA92.1"),
    ];
    let entries = reasons
        .into_iter()
        .map(|(category, reason)| {
            Value::Dictionary(
                [("NSPrivacyAccessedAPIType", category.into()), ("NSPrivacyAccessedAPITypeReasons", Value::Array(vec![reason.into()]))]
                    .into_iter()
                    .collect(),
            )
        })
        .collect();
    let manifest = [("NSPrivacyAccessedAPITypes", Value::Array(entries))].into_iter().collect();
    write_plist(&destination, manifest).map_err(|error| path_error(&destination, error))
}

fn disk_image(cx: &Context<'_>, app: &Path) -> Result<(), String> {
    let folder = cx.work.join("disk-image");
    let image = cx.output.join(format!("{}.dmg", cx.app.package));
    fs::create_dir(&folder).map_err(|error| path_error(&folder, error))?;
    let staged = folder.join(app.file_name().expect("the app has a bundle name"));
    fs::rename(app, &staged).map_err(|error| path_error(app, error))?;
    #[cfg(target_os = "macos")]
    std::os::unix::fs::symlink("/Applications", folder.join("Applications")).map_err(|error| path_error(&folder, error))?;
    tool(
        Command::new("hdiutil")
            .args(["create", "-quiet", "-format", "UDZO", "-fs", "HFS+", "-volname"])
            .arg(&cx.config.application.name)
            .arg("-srcfolder")
            .arg(&folder)
            .arg(&image),
        "install macOS disk image utilities",
    )?;
    fs::rename(&staged, app).map_err(|error| path_error(app, error))?;
    require_artifact(&image)?;
    signing::notarize(&cx.config.macos, &image)
}

fn path_error(path: &Path, error: impl std::fmt::Display) -> String {
    format!("{}: {error}", path.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_minimum_preserves_newer_versions_and_rejects_older_or_invalid_ones() {
        let plist = |value: &str| [("LSMinimumSystemVersion", Value::from(value))].into_iter().collect::<Dictionary>();
        assert!(minimum_os(&plist("15.3.10")).is_err());
        assert_eq!(minimum_os(&plist("15.4")).unwrap(), "15.4");
        assert_eq!(minimum_os(&plist("15.10")).unwrap(), "15.10");
        assert!(minimum_os(&plist("15.4beta")).is_err());
    }
}
