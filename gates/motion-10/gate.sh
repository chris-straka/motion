#!/usr/bin/env bash
# Gate for motion-10 (PLAN.md): video in, scored clip out (GEM-X round-trip).
#  - the comparator self-test passes (identical walk passes, corrupted copy fails);
#  - the round-trip score (default $FORGE_BENCH/roundtrip/walk, or --out) meets
#    PLAN.md's pass line: pose error <= 15 deg AND plants IoU >= 0.75;
#  - with --run, renders the UAL clip on the UAL mannequin, extracts it with
#    GEM-X, retargets with `animate --clean`, and scores it against the source;
#  - unit tests in tools/tests/test_video_roundtrip.py and all Python stdlib
#    suites pass.
# Never hardcodes owner asset names or paths. Prints PASS/FAIL per check, ends
# with GATE PASS or GATE FAIL.
set -u
cd "$(git rev-parse --show-toplevel)" || exit 2
SLUG=motion-10
FAILS=0
pass() { echo "PASS  $1"; }
fail() { echo "FAIL  $1"; FAILS=$((FAILS + 1)); }
show() { sed 's/^/      /' | head -n "${2:-30}"; }
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT

OUT="${FORGE_BENCH:-$HOME/.cache/forge-bench}/roundtrip/walk"
CLIP="Walk_Loop"
RUN=0
while [ $# -gt 0 ]; do
  case "$1" in
    --out) OUT="$2"; shift 2 ;;
    --clip) CLIP="$2"; shift 2 ;;
    --run) RUN=1; shift ;;
    *) echo "unknown argument: $1"; exit 2 ;;
  esac
done

echo "== unit tests (tools/tests/test_video_roundtrip.py)"
if python3 -m unittest discover -s tools/tests -p 'test_video_roundtrip.py' > "$T/ut.out" 2>&1; then
  pass "video_roundtrip unit tests"
else
  fail "video_roundtrip unit tests"
  show 30 < "$T/ut.out"
fi

echo "== roundtrip_gate.sh (self-test + round-trip score)"
GATE_ARGS=(--clip "$CLIP" --out "$OUT")
[ "$RUN" -eq 1 ] && GATE_ARGS+=(--run)
if bash tools/bench/roundtrip_gate.sh "${GATE_ARGS[@]}" > "$T/rg.out" 2>&1; then
  pass "roundtrip_gate.sh"
else
  fail "roundtrip_gate.sh"
  show 30 < "$T/rg.out"
fi

echo "== python stdlib suites"
if python3 -m unittest discover -s blender/tests -p "test_pure.py" > "$T/py.out" 2>&1 \
  && python3 -m unittest discover -s python/tests -p "test_*.py" >> "$T/py.out" 2>&1 \
  && python3 -m unittest discover -s tools/tests -p "test_*.py" >> "$T/py.out" 2>&1; then
  pass "python stdlib unittest suites"
else
  fail "python stdlib unittest suites"
  show 30 < "$T/py.out"
fi

echo
if [ "$FAILS" -eq 0 ]; then
  echo "GATE PASS"
  exit 0
fi
echo "GATE FAIL ($FAILS failed)"
exit 1
