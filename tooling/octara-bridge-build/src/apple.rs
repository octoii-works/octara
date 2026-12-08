use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The Apple operating systems for which a bridge is compiled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppleTargetOs {
    Ios,
    Macos,
    /// Both iOS and macOS.
    Apple,
}

/// Builds a Swift static archive and publishes its native linker settings.
#[must_use]
pub struct AppleSwiftBridge<'a> {
    name: &'a str,
    target_os: AppleTargetOs,
    feature: Option<&'a str>,
    header: Option<&'a str>,
    sources: &'a [&'a str],
}

impl<'a> AppleSwiftBridge<'a> {
    pub fn new(name: &'a str) -> Self {
        Self { name, target_os: AppleTargetOs::Apple, feature: None, header: None, sources: &[] }
    }

    pub fn target_os(mut self, target_os: AppleTargetOs) -> Self {
        self.target_os = target_os;
        self
    }

    /// Enable the bridge only when the consuming package selects this Cargo feature.
    pub fn feature(mut self, name: &'a str) -> Self {
        self.feature = Some(name);
        self
    }

    /// Supply the contents of the C header imported by Swift.
    pub fn bridging_header(mut self, header: &'a str) -> Self {
        self.header = Some(header);
        self
    }

    /// Swift source paths relative to the consuming package's manifest.
    pub fn sources(mut self, sources: &'a [&'a str]) -> Self {
        self.sources = sources;
        self
    }

    /// Build and link the Swift archive for the selected target.
    pub fn emit(self) {
        // Setting a watch keeps Cargo from scanning the entire package on inactive targets.
        println!("cargo::rerun-if-changed=Cargo.toml");
        let os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
        let enabled = match self.target_os {
            AppleTargetOs::Ios => os == "ios",
            AppleTargetOs::Macos => os == "macos",
            AppleTargetOs::Apple => matches!(os.as_str(), "ios" | "macos"),
        };
        if !enabled || !super::feature_enabled(self.feature) {
            return;
        }

        assert!(valid_identifier(self.name), "use a Swift module identifier for the bridge archive name: {}", self.name);
        assert!(!self.sources.is_empty(), "Swift bridge {} needs at least one source", self.name);
        for variable in ["DEVELOPER_DIR", "SDKROOT", "TOOLCHAINS", "IPHONEOS_DEPLOYMENT_TARGET", "MACOSX_DEPLOYMENT_TARGET"] {
            println!("cargo::rerun-if-env-changed={variable}");
        }
        let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("Cargo package directory"));
        let sources: Vec<_> = self.sources.iter().map(|source| manifest.join(source)).collect();
        for source in &sources {
            println!("cargo::rerun-if-changed={}", source.display());
        }

        let target = env::var("TARGET").expect("Cargo target");
        let rustc = env::var_os("RUSTC").expect("Rust compiler");
        let deployment = output(Command::new(rustc).args(["--print", "deployment-target", "--target", &target]));
        let (_, minimum) = deployment.split_once('=').expect("rustc deployment target has a value");
        let (sdk, swift_target) = swift_target(&target, &os, minimum);
        let sdk_path = output(Command::new("xcrun").args(["--sdk", sdk, "--show-sdk-path"]));
        let compiler = PathBuf::from(output(Command::new("xcrun").args(["--sdk", sdk, "--find", "swiftc"])));
        let swift_libs = swift_libraries(&compiler, sdk);
        let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory")).join(self.name);
        fs::create_dir_all(&out).unwrap_or_else(|error| panic!("cannot create {}: {error}", out.display()));

        let mut swift = Command::new(compiler);
        swift.args(["-target", &swift_target, "-sdk", &sdk_path]);
        swift.args(["-parse-as-library", "-O", "-emit-library", "-static", "-module-name", self.name]);
        if let Some(header) = self.header {
            let path = out.join("OctaraBridge.h");
            fs::write(&path, header).unwrap_or_else(|error| panic!("cannot write {}: {error}", path.display()));
            swift.arg("-import-objc-header").arg(path);
        }
        swift.args(sources).arg("-o").arg(out.join(format!("lib{}.a", self.name)));
        let status = swift.status().unwrap_or_else(|error| panic!("{swift:?}: {error}"));
        assert!(status.success(), "{swift:?}: {status}");

        println!("cargo::rustc-link-search=native={}", out.display());
        println!("cargo::rustc-link-search=native={}", swift_libs.display());
        println!("cargo::rustc-link-search=native={sdk_path}/usr/lib/swift");
        println!("cargo::rustc-link-lib=static={}", self.name);
    }
}

fn valid_identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|first| first == b'_' || first.is_ascii_alphabetic())
        && bytes.all(|byte| byte == b'_' || byte.is_ascii_alphanumeric())
}

fn swift_target(target: &str, os: &str, minimum: &str) -> (&'static str, String) {
    let architecture = match target.split('-').next() {
        Some("aarch64") => "arm64",
        Some("arm64e") => "arm64e",
        Some("x86_64") => "x86_64",
        _ => panic!("unsupported Apple bridge architecture: {target}"),
    };
    let (sdk, platform, suffix) = match os {
        "macos" => ("macosx", "macosx", ""),
        "ios" if target.ends_with("-macabi") => ("macosx", "ios", "-macabi"),
        "ios" if target.ends_with("-sim") || architecture == "x86_64" => ("iphonesimulator", "ios", "-simulator"),
        "ios" => ("iphoneos", "ios", ""),
        _ => unreachable!("Swift bridge requires an Apple target"),
    };
    (sdk, format!("{architecture}-apple-{platform}{minimum}{suffix}"))
}

fn swift_libraries(compiler: &Path, sdk: &str) -> PathBuf {
    compiler.parent().and_then(Path::parent).expect("xcrun returns a Swift toolchain path").join("lib/swift").join(sdk)
}

fn output(command: &mut Command) -> String {
    let result = command.stderr(Stdio::inherit()).output().unwrap_or_else(|error| panic!("{command:?}: {error}"));
    assert!(result.status.success(), "{command:?}: {}", result.status);
    String::from_utf8(result.stdout).expect("tool output is UTF-8").trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_cargo_targets_to_swift_sdk_and_triple() {
        for (target, os, sdk, swift) in [
            ("aarch64-apple-darwin", "macos", "macosx", "arm64-apple-macosx15.0"),
            ("aarch64-apple-ios", "ios", "iphoneos", "arm64-apple-ios15.0"),
            ("aarch64-apple-ios-sim", "ios", "iphonesimulator", "arm64-apple-ios15.0-simulator"),
            ("x86_64-apple-ios", "ios", "iphonesimulator", "x86_64-apple-ios15.0-simulator"),
            ("x86_64-apple-ios-macabi", "ios", "macosx", "x86_64-apple-ios15.0-macabi"),
        ] {
            assert_eq!(swift_target(target, os, "15.0"), (sdk, swift.to_owned()));
        }
    }
}
