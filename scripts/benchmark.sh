#!/usr/bin/env bash
# Run the vcam engine benchmark (grading throughput) on an input image.
#
# Wraps `vcam_cli benchmark` with sane defaults and builds the CLI if needed.
#
# Usage:
#   scripts/benchmark.sh --input photo.jpg [--preset presets/day_4995.xml]
#                       [--iterations 5] [--max-dim 1600] [--lut-dir presets/luts]
#                       [--json] [--out result.json]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CLI="${VCAM_CLI:-$ROOT/engine/target/release/vcam_cli}"
INPUT=""
PRESET="$ROOT/presets/day_4995.xml"
ITERATIONS=3
MAX_DIM=1600
LUT_DIR="$ROOT/presets/luts"
JSON=0
OUT_FILE=""

while [[ $# -gt 0 ]]; do
    case "$1" in
        --input)
            if [[ $# -lt 2 ]]; then echo "missing value for --input" >&2; exit 2; fi
            INPUT="$2"; shift 2 ;;
        --preset)
            if [[ $# -lt 2 ]]; then echo "missing value for --preset" >&2; exit 2; fi
            PRESET="$2"; shift 2 ;;
        --iterations)
            if [[ $# -lt 2 ]]; then echo "missing value for --iterations" >&2; exit 2; fi
            ITERATIONS="$2"; shift 2 ;;
        --max-dim)
            if [[ $# -lt 2 ]]; then echo "missing value for --max-dim" >&2; exit 2; fi
            MAX_DIM="$2"; shift 2 ;;
        --lut-dir)
            if [[ $# -lt 2 ]]; then echo "missing value for --lut-dir" >&2; exit 2; fi
            LUT_DIR="$2"; shift 2 ;;
        --json) JSON=1; shift ;;
        --out)
            if [[ $# -lt 2 ]]; then echo "missing value for --out" >&2; exit 2; fi
            OUT_FILE="$2"; shift 2 ;;
        -h|--help)
            sed -n '2,14p' "$0"; exit 0 ;;
        *) echo "unknown option $1" >&2; exit 2 ;;
    esac
done

if [[ -z "$INPUT" ]]; then
    echo "--input is required" >&2
    exit 2
fi
if [[ ! -f "$INPUT" ]]; then
    echo "input not found: $INPUT" >&2
    exit 1
fi
if [[ ! -f "$PRESET" ]]; then
    echo "preset not found: $PRESET" >&2
    exit 1
fi

if [[ ! -x "$CLI" ]]; then
    echo "vcam_cli not found at $CLI; building..." >&2
    (cd "$ROOT/engine" && cargo build --release --bin vcam_cli)
fi
if [[ ! -x "$CLI" ]]; then
    echo "failed to build vcam_cli" >&2
    exit 1
fi

CMD=("$CLI" benchmark --input "$INPUT" --preset "$PRESET" --iterations "$ITERATIONS" --max-dim "$MAX_DIM")
if [[ -d "$LUT_DIR" ]]; then
    CMD+=(--lut-dir "$LUT_DIR")
fi
if [[ "$JSON" == "1" ]]; then
    CMD+=(--json)
fi

if [[ -n "$OUT_FILE" ]]; then
    mkdir -p "$(dirname "$OUT_FILE")"
    "${CMD[@]}" | tee "$OUT_FILE"
else
    "${CMD[@]}"
fi