#!/usr/bin/env bash
# Video-in-scored-clip-out gate (motion-10): proves the GEM-X intake round-trips
# a rendered mannequin clip and that the round-trip score can fail.
#
#   1. Comparator self-test (no GPU, no Blender): a synthetic walk scored against
#      itself passes (pose 0 deg) and a corrupted copy fails (pose/float).
#   2. Real round-trip score (when present, or when --run is given): the last
#      `tools/bench/video_roundtrip.py run` result at --out (default
#      $FORGE_BENCH/roundtrip/walk) must pass PLAN.md motion-10:
#      mean pose error <= 15 deg AND plants IoU >= 0.75.
#   3. With --run: renders the clip on the UAL mannequin, extracts it with GEM-X
#      (the `gen motion video` intake or its SOMA runner), retargets with
#      `motionforge animate --clean`, and scores against the source.
#
# Never hardcodes owner asset names or paths. Exits 0 only when every check
# passes.
set -euo pipefail
ROOT="$(git rev-parse --show-toplevel)"
cd "$ROOT"

OUT="${FORGE_BENCH:-$HOME/.cache/forge-bench}/roundtrip/walk"
CLIP="Walk_Loop"
RUN=0
BIN="${MOTIONFORGE_BIN:-}"

while [ $# -gt 0 ]; do
  case "$1" in
    --out) OUT="$2"; shift 2 ;;
    --clip) CLIP="$2"; shift 2 ;;
    --run) RUN=1; shift ;;
    --bin) BIN="$2"; shift 2 ;;
    *) echo "unknown flag: $1" >&2; exit 2 ;;
  esac
done

FAILS=0
pass() { echo "PASS  $1"; }
fail() { echo "FAIL  $1"; FAILS=$((FAILS + 1)); }

if [ -z "$BIN" ]; then
  TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/rust/target}"
  BIN="$TARGET_DIR/release/motionforge"
  [ -x "$BIN" ] || (cd rust && cargo build --locked --release -p motionforge)
fi
export MOTIONFORGE_BIN="$BIN"

echo "== comparator self-test (roundtrip score can pass and can fail)"
if python3 tools/bench/video_roundtrip.py self-test > "${TMPDIR:-/tmp}/rt_self.out" 2>&1; then
  pass "video_roundtrip.py self-test (identical walk passes, corrupted copy fails)"
else
  fail "video_roundtrip.py self-test"
  tail -n 25 "${TMPDIR:-/tmp}/rt_self.out" | sed 's/^/      /'
fi

if [ "$RUN" -eq 1 ]; then
  echo "== real round-trip (render -> GEM-X -> animate --clean -> score)"
  if python3 tools/bench/video_roundtrip.py run --clip "$CLIP" --out "$OUT" --steps all \
      > "$OUT.log" 2>&1; then
    pass "video_roundtrip.py run ($CLIP)"
  else
    fail "video_roundtrip.py run ($CLIP)"
    tail -n 25 "$OUT.log" | sed 's/^/      /'
  fi
fi

echo "== round-trip score (PLAN.md motion-10: pose <= 15 deg, plants IoU >= 0.75)"
SCORE="$OUT/roundtrip_score.json"
if [ ! -f "$SCORE" ]; then
  fail "no round-trip score at $SCORE (run video_roundtrip.py run --clip $CLIP --out $OUT)"
else
  if python3 - "$SCORE" <<'PY'
import json
import sys

d = json.load(open(sys.argv[1]))
m = d["metrics"]
pose = m.get("pose_deg")
iou = m.get("plant_iou")
print(f"  clip {d.get('clip')}: pose {pose} deg (<= 15.0), plants IoU {iou} (>= 0.75), fail {m.get('fail')}")
ok = pose is not None and iou is not None and pose <= 15.0 and iou >= 0.75
sys.exit(0 if ok else 1)
PY
  then
    pass "round-trip score passes (pose <= 15 deg, plants IoU >= 0.75)"
  else
    fail "round-trip score outside the pass line"
  fi
fi

echo
if [ "$FAILS" -eq 0 ]; then
  echo "ROUNDTRIP GATE PASS"
  exit 0
fi
echo "ROUNDTRIP GATE FAIL ($FAILS failed)"
exit 1
