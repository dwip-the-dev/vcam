#!/usr/bin/env bash
# Install vcam on a connected (wireless) ADB device, seed presets, launch it and
# show filtered logcat with per-stage engine timings.
#
# Usage:
#   scripts/adb_test.sh [--apk path/to/app-debug.apk] [--no-install] [--log-seconds N]
# The device must already be paired / connected (`adb devices` shows it).
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APK="$ROOT/app/build/outputs/apk/debug/app-debug.apk"
PKG="com.dwip.vcam"
LOG_SECONDS=0
INSTALL=1
while [[ $# -gt 0 ]]; do
  case "$1" in
    --apk) APK="$2"; shift 2 ;;
    --no-install) INSTALL=0; shift ;;
    --log-seconds) LOG_SECONDS="$2"; shift 2 ;;
    -h|--help) sed -n '2,10p' "$0"; exit 0 ;;
    *) echo "unknown option $1" >&2; exit 2 ;;
  esac
done

if ! adb get-state >/dev/null 2>&1; then
  echo "No ADB device. For wireless debugging run: adb mdns services  ->  adb connect <ip:port>" >&2
  adb mdns services || true
  exit 1
fi

echo "== device =="
adb shell 'getprop ro.product.model; getprop ro.board.platform; getprop ro.build.version.release'

if [[ "$INSTALL" == "1" ]]; then
  if [[ ! -f "$APK" ]]; then
    echo "APK not found at $APK (build it first, e.g. scripts/build_android.sh)" >&2
    exit 1
  fi
  echo "== installing $APK =="
  if ! adb install -r "$APK" 2>&1 | tee /tmp/vcam_install.log; then
    if grep -q "INSTALL_FAILED_UPDATE_INCOMPATIBLE" /tmp/vcam_install.log; then
      echo "CI debug signing key changed — uninstalling previous vcam and reinstalling"
      adb uninstall "$PKG" || true
      adb install "$APK"
    else
      exit 1
    fi
  fi
fi

echo "== granting permissions =="
adb shell pm grant "$PKG" android.permission.CAMERA 2>/dev/null || true
adb shell pm grant "$PKG" android.permission.RECORD_AUDIO 2>/dev/null || true

echo "== pushing starter presets + LUTs into the app drop folder =="
adb shell "run-as $PKG mkdir -p files/presets files/luts" 2>/dev/null || true
for f in "$ROOT"/presets/*.xml; do
  adb push "$f" "/sdcard/Android/data/$PKG/files/presets/$(basename "$f")" >/dev/null 2>&1 || \
    (adb shell "run-as $PKG sh -c 'cat > files/presets/$(basename "$f")'" < "$f" 2>/dev/null || true)
done
for f in "$ROOT"/presets/luts/*.cube; do
  adb push "$f" "/sdcard/Android/data/$PKG/files/luts/$(basename "$f")" >/dev/null 2>&1 || true
done

adb logcat -c || true
echo "== launching vcam =="
adb shell am force-stop "$PKG" || true
adb shell monkey -p "$PKG" -c android.intent.category.LAUNCHER 1 >/dev/null 2>&1 || \
  adb shell am start -n "$PKG/.MainActivity"

cat <<'EOF'

Now use the phone:
  * rear camera: press the shutter -> RAW burst -> native merge -> gallery toast
  * flip to selfie -> YUV single shot (must never crash)
  * swipe presets (top pill XML) -> try "iPhone 14 Ultra Pixel"

Filtered logcat follows (Ctrl-C to stop):
  tags: vcam / CameraDevice / AndroidRuntime / DEBUG / libc
EOF

FILTER='vcam|VCAM_|CameraDevice|Camera2Client|AndroidRuntime|FATAL EXCEPTION|libc|CameraService.*[Ee]rror|OpenGLRenderer.*vcam'
if [[ "$LOG_SECONDS" != "0" ]]; then
  timeout "$LOG_SECONDS" adb logcat -v time -s vcam:V VCAM_TIMING:V AndroidRuntime:E DEBUG:E libc:F CameraDevice:W Camera2Client:W || true
else
  adb logcat -v color | grep --line-buffered -E "$FILTER"
fi
