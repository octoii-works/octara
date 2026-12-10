use super::{Context, Macos, invalid, path_error, tool, write_plist};
use plist::Dictionary;
use std::{path::Path, process::Command};

pub(super) fn validate(config: &Macos) -> Result<(), String> {
    if let Some(identity) = &config.signing_identity {
        nonempty(identity, "macos.signing_identity")?;
    }
    if let Some(profile) = &config.notary_profile {
        nonempty(profile, "macos.notary_profile")?;
        if !config.signing_identity.as_deref().is_some_and(|identity| identity != "-") {
            return Err(invalid("[macos] notary_profile requires a Developer ID signing_identity").to_string());
        }
    }
    Ok(())
}

fn nonempty(value: &str, field: &str) -> Result<(), String> {
    if value.trim().is_empty() || value.chars().any(char::is_control) {
        return Err(invalid(format!("{field} must be nonempty and contain no control characters")).to_string());
    }
    Ok(())
}

pub(super) fn sign(cx: &Context<'_>, app: &Path, mut entitlements: Dictionary) -> Result<(), String> {
    let path = cx.output.join(format!("{}.entitlements", cx.app.package));
    let has_entitlements = !entitlements.is_empty();
    if has_entitlements {
        entitlements.sort_keys();
        write_plist(&path, entitlements).map_err(|error| path_error(&path, error))?;
    }
    let Some(identity) = cx.config.macos.signing_identity.as_deref() else { return Ok(()) };
    let mut sign = Command::new("codesign");
    sign.args(["--force", "--sign", identity]);
    if identity != "-" {
        sign.args(["--options", "runtime", "--timestamp"]);
    }
    if has_entitlements {
        sign.arg("--entitlements").arg(path);
    }
    tool(sign.arg(app), "install the macOS codesign utility and configure the requested certificate")?;
    tool(Command::new("codesign").args(["--verify", "--strict"]).arg(app), "verify the app signature")
}

pub(super) fn notarize(config: &Macos, image: &Path) -> Result<(), String> {
    let Some(profile) = &config.notary_profile else { return Ok(()) };
    let identity = config.signing_identity.as_deref().expect("notarization settings were validated");
    tool(
        Command::new("codesign").args(["--force", "--sign", identity, "--timestamp"]).arg(image),
        "configure the requested Developer ID certificate",
    )?;
    tool(
        Command::new("xcrun").args(["notarytool", "submit"]).arg(image).args(["--keychain-profile", profile, "--wait"]),
        "configure a notarytool keychain profile",
    )?;
    tool(Command::new("xcrun").args(["stapler", "staple"]).arg(image), "install Xcode notarization utilities")
}
