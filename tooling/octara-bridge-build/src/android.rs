use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

const MANIFEST: &str = "octara-android-sources";

/// Advertises Java and Kotlin source roots of a Cargo package to Android packagers.
#[must_use]
pub struct AndroidBridgeSources<'a> {
    name: &'a str,
    feature: Option<&'a str>,
    directories: Vec<&'a Path>,
}

impl<'a> AndroidBridgeSources<'a> {
    pub fn new(name: &'a str) -> Self {
        Self { name, feature: None, directories: Vec::new() }
    }

    /// Enable discovery only when the consuming package selects this Cargo feature.
    pub fn feature(mut self, name: &'a str) -> Self {
        self.feature = Some(name);
        self
    }

    pub fn java_dir(mut self, path: &'a str) -> Self {
        self.directories.push(Path::new(path));
        self
    }

    pub fn kotlin_dir(mut self, path: &'a str) -> Self {
        self.directories.push(Path::new(path));
        self
    }

    /// Publish one UTF-8, absolute source directory per line in the Cargo output directory.
    ///
    /// A package with a Cargo `links` value also exposes the manifest to immediate dependent
    /// build scripts as `DEP_<LINKS>_OCTARA_ANDROID_SRC`.
    pub fn emit(self) {
        println!("cargo::rerun-if-changed=Cargo.toml");
        if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("android") {
            return;
        }
        let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory")).join(MANIFEST);
        if !super::feature_enabled(self.feature) {
            // Cargo can reuse an output directory when build-script inputs change.
            match fs::remove_file(&out) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => panic!("cannot remove {}: {error}", out.display()),
            }
            return;
        }

        let package = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("Cargo package directory"));
        let mut directories: Vec<_> = self.directories.iter().map(|directory| package.join(directory)).collect();
        directories.sort();
        directories.dedup();
        let mut contents = String::new();
        for directory in directories {
            let root = directory
                .to_str()
                .filter(|path| !path.contains(['\n', '\r']))
                .unwrap_or_else(|| panic!("{}: invalid Android source path {directory:?}", self.name));
            assert!(directory.is_dir(), "{}: Android source directory does not exist: {root}", self.name);
            println!("cargo::rerun-if-changed={root}");
            writeln!(contents, "{root}").expect("writing to a String");
        }
        fs::write(&out, contents).unwrap_or_else(|error| panic!("cannot write {}: {error}", out.display()));
        println!("cargo::metadata=OCTARA_ANDROID_SRC={}", out.display());
    }
}
