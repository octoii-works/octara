//! Package the Cargo application's Android bridge sources and JNI library with Gradle.

use super::{Context, require_artifact, stage_file, tool, write};
use octara_cli::harness::{ANDROID_ABI, ANDROID_TARGET, build_android};
use serde::Deserialize;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

const MIN_SDK: u32 = 34;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Config {
    library: Option<String>,
    manifest: Option<PathBuf>,
}

pub(super) fn package(cx: &Context<'_>) -> Result<(), String> {
    let sdk = env::var_os("ANDROID_HOME")
        .or_else(|| env::var_os("ANDROID_SDK_ROOT"))
        .ok_or("set ANDROID_HOME to an Android SDK with Platform 37 and Build Tools 36 or newer")?;
    let sdk = Path::new(&sdk).canonicalize().map_err(|error| format!("Android SDK {}: {error}", Path::new(&sdk).display()))?;
    let linker = ndk_linker(&sdk)?;

    let work = cx.work;
    let jni = work.join("jni").join(ANDROID_ABI);
    let resources = work.join("res/values");
    for directory in [&jni, &resources] {
        fs::create_dir_all(directory).map_err(|error| format!("{}: {error}", directory.display()))?;
    }
    let sources = build_android(cx.app, cx.config.android.library.as_deref(), &linker, cx.locked, &jni.join("liboctara_app.so"))?;

    let manifest = work.join("AndroidManifest.xml");
    if let Some(custom) = &cx.config.android.manifest {
        stage_file(&cx.path(custom)?, &manifest)?;
    } else {
        write(&manifest, include_str!("android/AndroidManifest.xml"))?;
    }
    let app = &cx.config.application;
    write(&resources.join("strings.xml"), app_name_resource(&app.name))?;
    cx.assets(work)?;
    for (file, template) in [
        ("build.gradle.kts", include_str!("android/build.gradle.kts")),
        ("settings.gradle.kts", include_str!("android/settings.gradle.kts")),
        ("gradle.properties", include_str!("android/gradle.properties")),
    ] {
        write(&work.join(file), template)?;
    }
    let mut roots = String::new();
    for source in sources {
        let path = source.to_str().filter(|path| !path.contains(['\r', '\n']));
        let path = path.ok_or_else(|| format!("Android bridge source directory must be a single UTF-8 line: {}", source.display()))?;
        roots.push_str(path);
        roots.push('\n');
    }
    write(&work.join("bridge-sources.txt"), roots)?;

    let mut gradle = Command::new(if cfg!(windows) { "gradle.bat" } else { "gradle" });
    gradle
        .current_dir(work)
        .args(["--no-daemon", "assembleDebug"])
        .arg(format!("-PoctaraApplicationId={}", app.id))
        .arg(format!("-PoctaraVersion={}", app.version))
        .arg(format!("-PoctaraAbi={ANDROID_ABI}"))
        .env("ANDROID_HOME", &sdk)
        .env_remove("ANDROID_SDK_ROOT");
    if let Some(key) = env::var_os("OCTARA_ANDROID_DEBUG_KEYSTORE") {
        let key =
            Path::new(&key).canonicalize().map_err(|error| format!("Android debug keystore {}: {error}", Path::new(&key).display()))?;
        gradle.arg(format!("-PoctaraDebugKeystore={}", key.display()));
    }
    tool(&mut gradle, "Install Gradle 9.4.1 or newer and a JDK with Java 17 support")?;
    let apk = work.join("build/outputs/apk/debug/octara-android-debug.apk");
    require_artifact(&apk)?;
    stage_file(&apk, &cx.output.join("octara-android.apk"))
}

fn ndk_linker(sdk: &Path) -> Result<PathBuf, String> {
    let find_clang = |ndk: &Path| {
        let file = format!("{ANDROID_TARGET}{MIN_SDK}-clang{}", if cfg!(windows) { ".cmd" } else { "" });
        fs::read_dir(ndk.join("toolchains/llvm/prebuilt"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path().join("bin").join(&file))
            .filter(|path| path.is_file())
            .min()
    };
    if let Some(ndk) = env::var_os("ANDROID_NDK_HOME") {
        let ndk = Path::new(&ndk);
        let ndk = ndk.canonicalize().map_err(|error| format!("Android NDK {}: {error}", ndk.display()))?;
        return find_clang(&ndk).ok_or_else(|| format!("{} does not contain the Android {MIN_SDK} arm64 Clang", ndk.display()));
    }
    let ndks = sdk.join("ndk");
    fs::read_dir(&ndks)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let version: Vec<u32> = entry.file_name().to_str()?.split('.').map(str::parse).collect::<Result<_, _>>().ok()?;
            find_clang(&entry.path()).map(|clang| (version, clang))
        })
        .max()
        .map(|(_, clang)| clang)
        .ok_or_else(|| {
            format!("install an Android NDK with Android {MIN_SDK} arm64 Clang under {} or set ANDROID_NDK_HOME", ndks.display())
        })
}

fn app_name_resource(name: &str) -> String {
    let name = name.replace('\\', "\\\\").replace('"', "\\\"").replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!("<resources><string name=\"octara_app_name\">\"{name}\"</string></resources>\n")
}
