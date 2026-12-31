#!/usr/bin/env bash
# Build the vcam arm64-v8a Rust+C engine and the Android debug APK locally.
# Requirements: Rust (with aarch64-linux-android target), cargo-ndk, Android SDK + NDK r27c+, JDK 17.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

ANDROID_HOME="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Android/Sdk}}"
NDK_VERSION="${VCAM_NDK_VERSION:-27.2.12479018}"
if [[ -z "${ANDROID_NDK_HOME:-}" && -d "$ANDROID_HOME/ndk/$NDK_VERSION" ]]; then
  export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/$NDK_VERSION"
fi
export ANDROID_HOME
export ANDROID_NDK_ROOT="${ANDROID_NDK_ROOT:-$ANDROID_NDK_HOME}"

if ! command -v cargo-ndk >/dev/null 2>&1; then
  echo "cargo-ndk not found. Install with: cargo install cargo-ndk --locked" >&2
  exit 1
fi
if ! rustup target list --installed 2>/dev/null | grep -q aarch64-linux-android; then
  echo "Rust target aarch64-linux-android missing. Run: rustup target add aarch64-linux-android" >&2
  exit 1
fi
if [[ ! -d "$ANDROID_NDK_HOME" ]]; then
  echo "Android NDK not found at ANDROID_NDK_HOME=$ANDROID_NDK_HOME (install ndk;$NDK_VERSION via sdkmanager)" >&2
  exit 1
fi

echo "==> 1/3 Rust tests (desktop)"
(cd engine && cargo test --release)

echo "==> 2/3 Cross-compiling engine for arm64-v8a"
(cd engine && cargo ndk -t arm64-v8a -o ../app/src/main/jniLibs build --release)
ls -la app/src/main/jniLibs/arm64-v8a/

echo "==> 3/3 Gradle assembleDebug"
chmod +x gradlew
./gradlew :app:assembleDebug --no-daemon "$@"

echo
echo "APK: $ROOT/app/build/outputs/apk/debug/app-debug.apk"
