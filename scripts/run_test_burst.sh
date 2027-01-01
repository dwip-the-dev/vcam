#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
VCAM_CLI="${VCAM_CLI:-$SCRIPT_DIR/../engine/target/release/vcam_cli}"
PRESET="${PRESET:-$SCRIPT_DIR/../presets/night_147.xml}"

if [[ ! -x "$VCAM_CLI" ]]; then
    echo "vcam_cli not found or not executable: $VCAM_CLI" >&2
    exit 1
fi
if [[ ! -f "$PRESET" ]]; then
    echo "preset not found: $PRESET" >&2
    exit 1
fi

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/vcam_burst_run.XXXXXX")"
echo "work dir: $WORK_DIR"
BURST_DIR="$WORK_DIR/burst"
mkdir -p "$BURST_DIR"

python3 "$SCRIPT_DIR/gen_test_burst.py" --width 1024 --height 768 --frames 5 --out-dir "$BURST_DIR"

# read dimensions from manifest
read -r W H < <(python3 - "$BURST_DIR" <<'PY'
import json, sys
m = json.load(open(sys.argv[1] + "/manifest.json"))
print(m["width"], m["height"])
PY
)

RAW_LIST="$(python3 - "$BURST_DIR" <<'PY'
import json, os, sys
d = sys.argv[1]
m = json.load(open(os.path.join(d, "manifest.json")))
print(",".join(os.path.join(d, e["file"]) for e in m["frame_meta"]))
PY
)"

FRAME_META_ARGS=()
while IFS= read -r line; do
    [[ -n "$line" ]] && FRAME_META_ARGS+=(--frame-meta "$line")
done < <(python3 - "$BURST_DIR" <<'PY'
import json, os, sys
d = sys.argv[1]
m = json.load(open(os.path.join(d, "manifest.json")))
for e in m["frame_meta"]:
    wb = e["wb"]
    print(f"{e['iso']},{e['exposure_ns']},{wb[0]},{wb[1]},{wb[2]}")
PY
)

run_one() {
    local fmt="$1"
    local out="$2"
    echo "=== format=$fmt -> $out ==="
    "$VCAM_CLI" burst \
        --raw "$RAW_LIST" \
        --width "$W" --height "$H" \
        --preset "$PRESET" \
        --output "$out" \
        --format "$fmt" \
        --cfa rggb --black 64 --white 1023 \
        "${FRAME_META_ARGS[@]}" \
        2>&1 | tee -a "$WORK_DIR/run.log"
}

run_one jpeg "$WORK_DIR/result.jpg"
run_one png16 "$WORK_DIR/result.png"
run_one dng "$WORK_DIR/result.dng"

echo
echo "outputs in $WORK_DIR"
ls -lh "$WORK_DIR"