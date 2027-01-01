#!/usr/bin/env bash
# Build the vcam arm64-v8a Rust+C engine and the Android debug APK locally.
#
# Requirements: Rust (with aarch64-linux-android target), cargo-ndk, Android SDK + NDK r27c+, JDK 17.
#
# Usage:
#   scripts/build_android.sh [--skip-tests] [--ndk-version VERSION] [--sdk PATH] [--help] [gradle args...]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

# Make cargo-installed tools (cargo-ndk, ...) discoverable even when the caller's
# PATH does not include ~/.cargo/bin (common in IDE/CI shells).
if [[ -d "${HOME}/.cargo/bin" ]]; then
    case ":${PATH}:" in
        *":${HOME}/.cargo/bin:"*) ;;
        *) PATH="${HOME}/.cargo/bin:${PATH}" ;;
    esac
fi
export PATH

SKIP_TESTS=0
NDK_VERSION_OVERRIDE=""
SDK_OVERRIDE=""
GRADLE_ARGS=()

while [[ $# -gt 0 ]]; do
    case "$1" in
        --skip-tests) SKIP_TESTS=1; shift ;;
        --ndk-version)
            if [[ $# -lt 2 ]]; then
                echo "missing value for --ndk-version" >&2
                exit 2
            fi
            NDK_VERSION_OVERRIDE="$2"; shift 2 ;;
        --sdk)
            if [[ $# -lt 2 ]]; then
                echo "missing value for --sdk" >&2
                exit 2
            fi
            SDK_OVERRIDE="$2"; shift 2 ;;
        -h|--help)
            sed -n '2,12p' "$0"
            exit 0 ;;
        *) GRADLE_ARGS+=("$1"); shift ;;
    esac
done

# ---------------------------------------------------------------------------
# Android SDK detection
# ---------------------------------------------------------------------------
detect_android_home() {
    local candidates=()
    if [[ -n "${ANDROID_HOME:-}" ]]; then candidates+=("${ANDROID_HOME}"); fi
    if [[ -n "${ANDROID_SDK_ROOT:-}" ]]; then candidates+=("${ANDROID_SDK_ROOT}"); fi
    if [[ -n "$SDK_OVERRIDE" ]]; then candidates+=("$SDK_OVERRIDE"); fi
    if [[ -f "$ROOT/local.properties" ]]; then
        local sdk_dir
        sdk_dir="$(sed -n 's/^sdk\.dir=//p' "$ROOT/local.properties" | head -n 1)"
        # Drop backslash escaping used by some local.properties files.
        sdk_dir="${sdk_dir//\\/}"
        if [[ -n "$sdk_dir" ]]; then candidates+=("$sdk_dir"); fi
    fi
    candidates+=(
        "${HOME}/Android/Sdk" "${HOME}/android-sdk" "${HOME}/Android/sdk"
        "/opt/android-sdk" "/usr/lib/android-sdk" "/home/dwip/android-sdk"
    )

    local c
    # Prefer an SDK that actually ships an NDK.
    for c in "${candidates[@]}"; do
        if [[ -d "$c/ndk" ]]; then
            printf '%s' "$c"
            return 0
        fi
    done
    for c in "${candidates[@]}"; do
        if [[ -d "$c" && ( -d "$c/platform-tools" || -d "$c/build-tools" || -d "$c/cmdline-tools" ) ]]; then
            printf '%s' "$c"
            return 0
        fi
    done
    return 1
}

# ---------------------------------------------------------------------------
# Android NDK detection
# ---------------------------------------------------------------------------
latest_ndk_under() {
    # Print the newest NDK version directory name under $1/ndk (or $1 itself if it
    # already looks like an NDK root). Empty output means "none found".
    local base="$1"
    local search_dir=""
    if [[ -d "$base/ndk" ]]; then
        search_dir="$base/ndk"
    elif [[ -f "$base/source.properties" || -d "$base/toolchains" ]]; then
        printf '%s' "$base"
        return 0
    else
        return 0
    fi
    if [[ -d "$search_dir" ]]; then
        find "$search_dir" -mindepth 1 -maxdepth 1 -type d -printf '%f\n' 2>/dev/null \
            | sort -V | tail -n 1
    fi
}

detect_ndk_home() {
    local sdk="$1"
    local candidates=()
    if [[ -n "${ANDROID_NDK_HOME:-}" ]]; then candidates+=("${ANDROID_NDK_HOME}"); fi
    if [[ -n "${ANDROID_NDK_ROOT:-}" ]]; then candidates+=("${ANDROID_NDK_ROOT}"); fi
    if [[ -n "${NDK_HOME:-}" ]]; then candidates+=("${NDK_HOME}"); fi

    local c
    for c in "${candidates[@]}"; do
        if [[ -d "$c" ]]; then
            printf '%s' "$c"
            return 0
        fi
    done

    local version="${NDK_VERSION_OVERRIDE:-${VCAM_NDK_VERSION:-}}"
    if [[ -n "$version" && -d "$sdk/ndk/$version" ]]; then
        printf '%s' "$sdk/ndk/$version"
        return 0
    fi

    local latest
    latest="$(latest_ndk_under "$sdk")"
    if [[ -n "$latest" ]]; then
        if [[ "$latest" == "$sdk"* ]]; then
            printf '%s' "$latest"
        else
            printf '%s' "$sdk/ndk/$latest"
        fi
        return 0
    fi

    # Common standalone locations.
    local standalone
    for standalone in "${HOME}/android-ndk" "/opt/android-ndk" "${HOME}/Android/ndk"; do
        if [[ -d "$standalone" ]]; then
            latest="$(latest_ndk_under "$standalone")"
            if [[ -n "$latest" && "$latest" != "$standalone" ]]; then
                printf '%s' "$standalone/$latest"
            else
                printf '%s' "$standalone"
            fi
            return 0
        fi
    done

    return 1
}

if ! ANDROID_HOME="$(detect_android_home)"; then
    echo "Android SDK not found. Set ANDROID_HOME/ANDROID_SDK_ROOT or pass --sdk PATH." >&2
    exit 1
fi
export ANDROID_HOME

if ! ANDROID_NDK_HOME="$(detect_ndk_home "$ANDROID_HOME")"; then
    echo "Android NDK not found under $ANDROID_HOME (install ndk;27.2.12479018 via sdkmanager)." >&2
    exit 1
fi
export ANDROID_NDK_HOME
export ANDROID_NDK_ROOT="${ANDROID_NDK_ROOT:-$ANDROID_NDK_HOME}"

# Prefer a requested version if it is actually installed.
if [[ -n "$NDK_VERSION_OVERRIDE" && -d "$ANDROID_HOME/ndk/$NDK_VERSION_OVERRIDE" ]]; then
    ANDROID_NDK_HOME="$ANDROID_HOME/ndk/$NDK_VERSION_OVERRIDE"
    export ANDROID_NDK_HOME ANDROID_NDK_ROOT="$ANDROID_NDK_HOME"
fi

# Sanity checks.
if ! cargo ndk --version >/dev/null 2>&1; then
    echo "cargo-ndk not found. Install with: cargo install cargo-ndk --locked" >&2
    exit 1
fi
if ! rustup target list --installed 2>/dev/null | grep -qx 'aarch64-linux-android'; then
    echo "Rust target aarch64-linux-android missing. Run: rustup target add aarch64-linux-android" >&2
    exit 1
fi
if [[ ! -d "$ANDROID_NDK_HOME" || ! -d "$ANDROID_NDK_HOME/toolchains" ]]; then
    echo "Android NDK not found at ANDROID_NDK_HOME=$ANDROID_NDK_HOME (install ndk;r27c via sdkmanager)." >&2
    exit 1
fi

echo "Using ANDROID_HOME=$ANDROID_HOME"
echo "Using ANDROID_NDK_HOME=$ANDROID_NDK_HOME"

echo "==> 1/3 Rust tests (desktop)"
if [[ "$SKIP_TESTS" == "0" ]]; then
    (cd engine && cargo test --release)
else
    echo "    (skipped via --skip-tests)"
fi

echo "==> 2/3 Cross-compiling engine for arm64-v8a"
(cd engine && cargo ndk -t arm64-v8a -o ../app/src/main/jniLibs build --release)
if [[ ! -d app/src/main/jniLibs/arm64-v8a ]]; then
    echo "cargo-ndk did not produce app/src/main/jniLibs/arm64-v8a" >&2
    exit 1
fi
ls -la app/src/main/jniLibs/arm64-v8a/

echo "==> 3/3 Gradle assembleDebug"
chmod +x gradlew
if [[ ${#GRADLE_ARGS[@]} -gt 0 ]]; then
    ./gradlew :app:assembleDebug --no-daemon "${GRADLE_ARGS[@]}"
else
    ./gradlew :app:assembleDebug --no-daemon
fi

echo
echo "APK: $ROOT/app/build/outputs/apk/debug/app-debug.apk"