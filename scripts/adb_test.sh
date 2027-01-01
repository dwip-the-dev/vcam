#!/usr/bin/env bash
# Install vcam on a connected (wireless) ADB device, seed presets, launch it and
# show filtered logcat with per-stage engine timings.
#
# Usage:
#   scripts/adb_test.sh [--apk path/to/app-debug.apk] [--no-install] [--log-seconds N] [--serial SERIAL]
# The device must already be paired / connected (`adb devices` shows it).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APK="$ROOT/app/build/outputs/apk/debug/app-debug.apk"
PKG="com.dwip.vcam"
LOG_SECONDS=0
INSTALL=1
SERIAL=""

while [[ $# -gt 0 ]]; do
    case "$1" in
        --apk)
            if [[ $# -lt 2 ]]; then echo "missing value for --apk" >&2; exit 2; fi
            APK="$2"; shift 2 ;;
        --no-install) INSTALL=0; shift ;;
        --log-seconds)
            if [[ $# -lt 2 ]]; then echo "missing value for --log-seconds" >&2; exit 2; fi
            if [[ ! "$2" =~ ^[0-9]+$ ]]; then echo "--log-seconds must be a non-negative integer" >&2; exit 2; fi
            LOG_SECONDS="$2"; shift 2 ;;
        --serial)
            if [[ $# -lt 2 ]]; then echo "missing value for --serial" >&2; exit 2; fi
            SERIAL="$2"; shift 2 ;;
        -h|--help)
            sed -n '2,12p' "$0"; exit 0 ;;
        *) echo "unknown option $1" >&2; exit 2 ;;
    esac
done

if [[ -n "$SERIAL" ]]; then
    export ANDROID_SERIAL="$SERIAL"
fi

# ---------------------------------------------------------------------------
# ADB device checks
# ---------------------------------------------------------------------------
if ! adb get-state >/dev/null 2>&1; then
    echo "No ADB device. For wireless debugging run: adb mdns services  ->  adb connect <ip:port>" >&2
    adb mdns services 2>/dev/null || true
    exit 1
fi

device_count="$(adb devices 2>/dev/null | awk 'NR>1 && $2 == "device" { n++ } END { print n + 0 }')"
if [[ "$device_count" -eq 0 ]]; then
    echo "No ADB device in 'device' state." >&2
    adb devices >&2 || true
    exit 1
fi
if [[ "$device_count" -gt 1 && -z "${ANDROID_SERIAL:-}" ]]; then
    echo "Multiple ADB devices connected; set ANDROID_SERIAL or pass --serial." >&2
    adb devices >&2
    exit 1
fi

echo "== device =="
adb shell 'getprop ro.product.model; getprop ro.board.platform; getprop ro.build.version.release'

install_apk() {
    local apk="$1"
    local log_file="$2"
    : > "$log_file"
    if adb install -r "$apk" >"$log_file" 2>&1; then
        cat "$log_file"
        return 0
    fi
    cat "$log_file" >&2
    if grep -Eq 'INSTALL_FAILED_UPDATE_INCOMPATIBLE|signatures do not match|INSTALL_FAILED_INVALID_APK|INSTALL_PARSE_FAILED' "$log_file"; then
        echo "Install failed due to signing/APK mismatch — uninstalling previous $PKG and retrying." >&2
        adb uninstall "$PKG" >/dev/null 2>&1 || true
        adb install "$apk"
    else
        return 1
    fi
}

if [[ "$INSTALL" == "1" ]]; then
    if [[ ! -f "$APK" ]]; then
        echo "APK not found at $APK (build it first, e.g. scripts/build_android.sh)" >&2
        exit 1
    fi
    echo "== installing $APK =="
    INSTALL_LOG="$(mktemp)"
    # shellcheck disable=SC2064
    trap "rm -f '$INSTALL_LOG'" EXIT
    if ! install_apk "$APK" "$INSTALL_LOG"; then
        echo "adb install failed; see output above." >&2
        exit 1
    fi
fi

echo "== granting permissions =="
adb shell "pm grant $PKG android.permission.CAMERA" >/dev/null 2>&1 || true
adb shell "pm grant $PKG android.permission.RECORD_AUDIO" >/dev/null 2>&1 || true

echo "== pushing starter presets + LUTs into the app drop folder =="
adb shell "run-as $PKG mkdir -p files/presets files/luts" >/dev/null 2>&1 || true

shopt -s nullglob
for f in "$ROOT"/presets/*.xml; do
    [[ -f "$f" ]] || continue
    if ! adb push "$f" "/sdcard/Android/data/$PKG/files/presets/$(basename "$f")" >/dev/null 2>&1; then
        adb shell "run-as $PKG sh -c 'cat > files/presets/$(basename "$f")'" < "$f" >/dev/null 2>&1 || true
    fi
done
if [[ -d "$ROOT/presets/luts" ]]; then
    for f in "$ROOT"/presets/luts/*.cube; do
        [[ -f "$f" ]] || continue
        adb push "$f" "/sdcard/Android/data/$PKG/files/luts/$(basename "$f")" >/dev/null 2>&1 || true
    done
fi
shopt -u nullglob

adb logcat -c >/dev/null 2>&1 || true

echo "== launching vcam =="
adb shell am force-stop "$PKG" >/dev/null 2>&1 || true
if ! adb shell monkey -p "$PKG" -c android.intent.category.LAUNCHER 1 >/dev/null 2>&1; then
    adb shell am start -n "$PKG/.MainActivity" >/dev/null 2>&1 || true
fi

cat <<'EOF'

Now use the phone:
  * rear camera: press the shutter -> RAW burst -> native merge -> gallery toast
  * flip to selfie -> YUV single shot (must never crash)
  * swipe presets (top pill XML) -> try "iPhone 14 Ultra Pixel"

Filtered logcat follows (Ctrl-C to stop):
  tags: vcam / CameraDevice / AndroidRuntime / DEBUG / libc
EOF

LOGCAT_ARGS=(vcam:V AndroidRuntime:E DEBUG:E libc:F CameraDevice:W Camera2Client:W '*:S')
FILTER='VCAM_|vcam|CameraDevice|Camera2Client|AndroidRuntime|FATAL EXCEPTION|libc|CameraService'

if [[ "$LOG_SECONDS" != "0" ]]; then
    timeout "$LOG_SECONDS" adb logcat -v color "${LOGCAT_ARGS[@]}" 2>/dev/null \
        | grep --line-buffered -E "$FILTER" || true
else
    adb logcat -v color "${LOGCAT_ARGS[@]}" 2>/dev/null \
        | grep --line-buffered -E "$FILTER" || true
fi