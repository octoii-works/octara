use octara_bridge_build::{AndroidBridgeSources, AppleSwiftBridge, AppleTargetOs, OCTARA_BRIDGE_HEADER};

fn main() {
    AppleSwiftBridge::new("octara_apple_bridge")
        .target_os(AppleTargetOs::Ios)
        .bridging_header(OCTARA_BRIDGE_HEADER)
        .sources(&["src/os/apple_swift/TextServices.swift"])
        .emit();
    AndroidBridgeSources::new("octara_host_native").java_dir("android/src/main/java").kotlin_dir("android/src/main/kotlin").emit();
}
