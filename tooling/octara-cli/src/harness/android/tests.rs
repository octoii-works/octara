use super::{SOURCE_MANIFEST, artifacts, bridge_roots, cargo, plain, stage};
use serde_json::json;
use std::{collections::BTreeMap, fs, path::Path};

fn crate_at(root: &Path, name: &str, dependencies: &str) {
    let directory = root.join(name);
    fs::create_dir_all(directory.join("src")).unwrap();
    fs::write(
        directory.join("Cargo.toml"),
        format!("[package]\nname = {name:?}\nversion = \"0.0.0\"\nedition = \"2024\"\n\n{dependencies}"),
    )
    .unwrap();
    fs::write(directory.join("src/lib.rs"), "").unwrap();
}

fn fixture_bridge(root: &Path, name: &str) {
    let directory = root.join(name);
    for language in ["java", "kotlin"] {
        fs::create_dir_all(directory.join(language)).unwrap();
    }
    fs::write(
        directory.join("build.rs"),
        r#"
fn main() {
    let root = std::env::current_dir().unwrap();
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("octara-android-sources");
    let java = root.join("java");
    let kotlin = root.join("kotlin");
    std::fs::write(out, format!("{}\n{}\n{}\n", kotlin.display(), java.display(), java.display())).unwrap();
    println!("cargo::rerun-if-changed=build.rs");
}
"#,
    )
    .unwrap();
}

#[test]
fn packages_only_declared_transitive_sources_on_clean_and_fresh_builds() {
    let fixture = tempfile::tempdir().unwrap();
    let root = plain(&fixture.path().canonicalize().unwrap());
    fs::write(root.join("Cargo.toml"), "[workspace]\nresolver = \"3\"\nmembers = [\"app\", \"module\", \"bridge\", \"stale\"]\n").unwrap();
    crate_at(&root, "app", "[dependencies]\nmodule = { path = \"../module\" }\n");
    crate_at(&root, "module", "[dependencies]\nbridge = { path = \"../bridge\" }\n");
    crate_at(&root, "bridge", "");
    crate_at(&root, "stale", "");
    fixture_bridge(&root, "bridge");
    fixture_bridge(&root, "stale");

    let check = |package| {
        // These are Cargo's real build-script messages. A synthetic Android compiler
        // artifact lets the fixture run without an Android NDK or Rust target.
        let output = cargo()
            .current_dir(&root)
            .args(["check", "--offline", "--quiet", "--message-format=json", "-p", package])
            .arg("--target-dir")
            .arg(root.join("target"))
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        output.stdout
    };
    check("stale");
    let manifest = root.join("app/Cargo.toml");
    let library = root.join("libapp.so");
    fs::write(&library, b"example JNI library").unwrap();
    let source_message = json!({
        "reason": "compiler-artifact",
        "manifest_path": manifest,
        "target": { "name": "app", "crate_types": ["cdylib"] },
        "filenames": [library],
    });
    for fresh in [false, true] {
        let mut output = check("app");
        assert!(super::messages(&output).any(|message| {
            message["reason"] == "compiler-artifact" && message["target"]["name"] == "bridge" && message["fresh"] == fresh
        }));
        output.extend_from_slice(source_message.to_string().as_bytes());
        let destination = root.join("liboctara_app.so");
        assert_eq!(stage(&output, "app", &manifest, &destination).unwrap(), vec![root.join("bridge/java"), root.join("bridge/kotlin")]);
        assert_eq!(fs::read(destination).unwrap(), b"example JNI library");
    }
}

#[test]
fn invalid_manifest_errors_identify_the_package_and_line() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(SOURCE_MANIFEST);
    fs::write(&path, "relative/src\n").unwrap();
    let error = bridge_roots(BTreeMap::from([(path, "module-id".into())])).unwrap_err();
    assert!(error.contains("module-id") && error.contains(SOURCE_MANIFEST) && error.contains("line 1"));
}

#[test]
fn conflicting_cargo_shared_libraries_are_reported_in_path_order() {
    let message = json!({
        "reason": "compiler-artifact",
        "manifest_path": "/project/Cargo.toml",
        "target": { "name": "app", "crate_types": ["cdylib"] },
        "filenames": ["/project/z/libapp.so", "/project/a/libapp.so"],
    });
    let error = artifacts(message.to_string().as_bytes(), "app", Path::new("/project/Cargo.toml")).unwrap_err();
    assert!(error.contains("several Android shared libraries") && error.find("/project/a/") < error.find("/project/z/"));
}
