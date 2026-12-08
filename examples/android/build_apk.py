#!/usr/bin/env python3
"""Build and debug-sign the Android 14+ Octara example APK."""

import argparse
import os
from pathlib import Path
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[2]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sdk", type=Path, help="Override ANDROID_HOME")
    parser.add_argument("--ndk", type=Path, help="Override ANDROID_NDK_HOME")
    args = parser.parse_args()

    env = os.environ.copy()
    for name, override in [("ANDROID_HOME", args.sdk), ("ANDROID_NDK_HOME", args.ndk)]:
        if override is not None:
            env[name] = str(override.resolve())

    target = Path(env.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
    env["CARGO_TARGET_DIR"] = str(target)
    output = target / "android-example"
    output.mkdir(parents=True, exist_ok=True)
    keystore = output / "debug.keystore"
    if keystore.is_file():
        env.setdefault("OCTARA_ANDROID_DEBUG_KEYSTORE", str(keystore))

    apk = output / "octara-android.apk"
    with tempfile.TemporaryDirectory(dir=output) as temporary:
        bundle = Path(temporary) / "bundle"
        subprocess.run(
            [
                "cargo", "run", "--locked", "--package", "octara-cli", "--",
                "bundle", "android", "--locked", "--package", "octara-example-android", "--out-dir", bundle,
            ],
            cwd=ROOT,
            env=env,
            check=True,
        )
        (bundle / apk.name).replace(apk)
    print(apk)


if __name__ == "__main__":
    main()
