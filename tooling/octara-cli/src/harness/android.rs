//! Build the Android shared library and read source declarations from the same Cargo invocation.

use super::{Host, Project, build_harness_with_messages, cargo, check_lock};
use crate::api::plain;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::ErrorKind,
    path::{Path, PathBuf},
    process::{Command, Output},
};

#[doc(hidden)]
pub const ANDROID_TARGET: &str = "aarch64-linux-android";
#[doc(hidden)]
pub const ANDROID_ABI: &str = "arm64-v8a";
const SOURCE_MANIFEST: &str = "octara-android-sources";

/// Stage the Android application library and return the bridge roots reported by its build graph.
#[doc(hidden)]
pub fn build_android(
    project: &Project,
    library: Option<&str>,
    linker: &Path,
    locked: bool,
    destination: &Path,
) -> Result<Vec<PathBuf>, String> {
    let Some(library) = library else {
        let target = project.runner()?;
        check_lock(&target, locked, Command::output)?;
        return build_harness_with_messages(&target, Host::Android(linker), None, File::lock, Command::output, |messages, _, manifest| {
            stage(messages, "octara_app", manifest, destination)
        });
    };
    if !project.has_cdylib(library) {
        return Err(format!("[android] library {library:?} is not a cdylib target in package {}", project.package));
    }

    let directory = project.target_dir.join("octara");
    fs::create_dir_all(&directory).map_err(|error| format!("{}: {error}", directory.display()))?;
    let lock = File::create(directory.join("bundle-build.lock")).map_err(|error| format!("bundle build lock: {error}"))?;
    lock.lock().map_err(|error| format!("bundle build lock: {error}"))?;
    let mut command = cargo();
    command
        .current_dir(&project.manifest_dir)
        .args(["build", "--quiet", "--message-format=json", "--manifest-path"])
        .arg(&project.manifest_path)
        .arg("--target-dir")
        .arg(&project.target_dir)
        .args(["--package", &project.package, "--lib"]);
    if locked {
        command.arg("--locked");
    }
    configure(&mut command, linker);
    let output = command.output().map_err(|error| format!("could not run cargo: {error}"))?;
    if !output.status.success() {
        return Err(format!("building Android library `{library}` failed:\n{}", diagnostics(&output)));
    }
    stage(&output.stdout, library, &project.manifest_path, destination)
}

pub(super) fn configure(command: &mut Command, linker: &Path) {
    command.args(["--target", ANDROID_TARGET]).env("CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER", linker);
}

pub(super) fn diagnostics(output: &Output) -> String {
    let mut text = String::from_utf8_lossy(&output.stderr).into_owned();
    for message in messages(&output.stdout).filter(|message| message["reason"] == "compiler-message") {
        if let Some(rendered) = message["message"]["rendered"].as_str() {
            text.push_str(rendered);
        }
    }
    text
}

fn messages(output: &[u8]) -> impl Iterator<Item = Value> {
    output.split(|&byte| byte == b'\n').filter_map(|line| serde_json::from_slice(line).ok())
}

fn stage(output: &[u8], name: &str, manifest: &Path, destination: &Path) -> Result<Vec<PathBuf>, String> {
    let (library, sources) = artifacts(output, name, manifest)?;
    fs::copy(library, destination).map_err(|error| format!("staging {}: {error}", destination.display()))?;
    Ok(sources)
}

fn artifacts(output: &[u8], name: &str, manifest: &Path) -> Result<(PathBuf, Vec<PathBuf>), String> {
    let mut libraries = BTreeSet::new();
    let mut source_manifests = BTreeMap::new();
    for message in messages(output) {
        match message["reason"].as_str() {
            Some("compiler-artifact")
                if message["target"]["name"] == name
                    && message["manifest_path"].as_str().is_some_and(|path| plain(Path::new(path)) == manifest)
                    && message["target"]["crate_types"].as_array().is_some_and(|types| types.iter().any(|ty| ty == "cdylib")) =>
            {
                libraries.extend(
                    message["filenames"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(PathBuf::from)
                        .filter(|path| path.extension().is_some_and(|extension| extension == "so")),
                );
            }
            Some("build-script-executed") => {
                if let Some(out_dir) = message["out_dir"].as_str().map(Path::new).filter(|path| path.is_absolute()) {
                    let package = message["package_id"].as_str().unwrap_or_default();
                    source_manifests.entry(out_dir.join(SOURCE_MANIFEST)).or_insert_with(|| package.to_owned());
                }
            }
            _ => {}
        }
    }
    let library = match libraries.len() {
        0 => return Err(format!("cargo did not report the {name} Android shared library")),
        1 => libraries.pop_first().expect("one Android shared library"),
        _ => return Err(format!("cargo reported several Android shared libraries for {name}: {libraries:?}")),
    };
    Ok((library, bridge_roots(source_manifests)?))
}

fn bridge_roots(manifests: BTreeMap<PathBuf, String>) -> Result<Vec<PathBuf>, String> {
    let mut directories = BTreeSet::new();
    for (path, package) in manifests {
        let error = |message: &str| format!("Android bridge sources from {package} in {}: {message}", path.display());
        let content = match fs::read_to_string(&path) {
            Ok(content) => content,
            Err(cause) if cause.kind() == ErrorKind::NotFound => continue,
            Err(cause) => return Err(error(&cause.to_string())),
        };
        for (index, line) in content.lines().enumerate() {
            let directory = Path::new(line);
            if !directory.is_absolute() {
                return Err(error(&format!("line {} must be an absolute directory: {line:?}", index + 1)));
            }
            let directory = directory.canonicalize().map_err(|cause| error(&format!("{line:?}: {cause}")))?;
            if !directory.is_dir() {
                return Err(error(&format!("{line:?} is not a directory")));
            }
            directories.insert(plain(&directory));
        }
    }
    if directories.is_empty() {
        return Err("cargo reported no Android bridge source directories. Use an Android host that declares its bridge sources".into());
    }
    Ok(directories.into_iter().collect())
}

#[cfg(test)]
mod tests;
