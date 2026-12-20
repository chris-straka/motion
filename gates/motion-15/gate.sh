#!/usr/bin/env bash
# Gate for motion-15 (PLAN item 7): `clean` levels a shoulder held off its
# rest height.
#  - CLI fixture walk reads shoulders fails false;
#  - planted copy (DEF-shoulder.L turned 20 deg down on every key, reading
#    low) fails the
#    check; `clean` levels it (0 cm, fails false, shoulder_fix_deg > 0) and
#    leaves the arm's own world rotation (DEF-upper_arm.L) as it was on
#    every key;
#  - known-answer Rust test passes;
#  - tools/gate/carbon.sh passes (fmt, offline release build, all Rust +
#    CLI goldens, Python stdlib suites).
# Prints PASS/FAIL per check, ends with GATE PASS or GATE FAIL.
set -u
export LC_ALL=C

cd "$(git rev-parse --show-toplevel)" || exit 2

FAILS=0
pass() { echo "PASS  $1"; }
fail() { echo "FAIL  $1"; FAILS=$((FAILS + 1)); }
show() { sed 's/^/      /' | head -n "${1:-30}"; }

T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT

CLI="${CARGO_TARGET_DIR:-$PWD/rust/target}/release/motionforge"
if [ ! -x "$CLI" ]; then
  if (cd rust && cargo build --locked --offline --release --bin motionforge) > "$T/build.out" 2>&1; then
    pass "built motionforge CLI"
  else
    fail "build motionforge CLI"
    show 30 < "$T/build.out"
  fi
fi

echo "== clean walk: shoulders at rest, passes"
if "$CLI" fixture-glb --naming def --walk --output "$T/walk.glb" > "$T/fx.out" 2>&1 \
  && "$CLI" motion check "$T/walk.glb" --no-through --json > "$T/walk.json" 2> "$T/walk.err"; then
  if python3 - "$T/walk.json" <<'PY' > "$T/chk.out" 2>&1
import json, sys
s = json.load(open(sys.argv[1]))["clips"][0]["shoulders"]
assert s["fails"] is False and abs(s["l_cm"]) < 0.1 and abs(s["r_cm"]) < 0.1, s
print("clean walk shoulders", s)
PY
  then
    pass "clean walk: shoulders at rest, fails false"
  else
    fail "clean walk shoulder check"
    show 10 < "$T/chk.out"
  fi
else
  fail "motion check on the walk fixture"
  show 20 < "$T/walk.err"
fi

echo "== planted: DEF-shoulder.L rotated 20 deg on every key; clean levels it"
if python3 - "$T/walk.glb" "$T/dropped.glb" <<'PY' > "$T/plant.out" 2>&1
import json, math, struct, sys

src, dst = sys.argv[1], sys.argv[2]
data = open(src, "rb").read()
jlen = struct.unpack_from("<I", data, 12)[0]
doc = json.loads(data[20:20 + jlen])
body = bytearray(data[20 + jlen + 8:])
names = [n.get("name", "") for n in doc["nodes"]]
node = names.index("DEF-shoulder.L")
# Turned down (about -Z): the planted shoulder reads LOW (-4.7 cm), the
# fault the hero's own clips had; `clean` levels a low-held shoulder.
s = -math.sin(math.radians(10.0))
c = math.cos(math.radians(10.0))
q = (0.0, 0.0, s, c)
anim = doc["animations"][0]
samp0 = anim["samplers"][anim["channels"][0]["sampler"]]
n = doc["accessors"][samp0["input"]]["count"]
out_bytes = struct.pack("<%df" % (n * 4), *([q[0], q[1], q[2], q[3]] * n))
while len(body) % 4:
    body += b"\0"
off = len(body)
body += out_bytes
bv = len(doc["bufferViews"])
doc["bufferViews"].append({"buffer": 0, "byteOffset": off, "byteLength": len(out_bytes)})
acc = len(doc["accessors"])
doc["accessors"].append({"bufferView": bv, "componentType": 5126, "count": n, "type": "VEC4"})
smp = len(anim["samplers"])
anim["samplers"].append({"input": samp0["input"], "output": acc, "interpolation": "LINEAR"})
anim["channels"].append({"sampler": smp, "target": {"node": node, "path": "rotation"}})
jbytes = json.dumps(doc, separators=(",", ":")).encode("utf-8")
while len(jbytes) % 4:
    jbytes += b" "
out = bytearray()
out += b"glTF" + struct.pack("<II", 2, 12 + 8 + len(jbytes) + 8 + len(body))
out += struct.pack("<II", len(jbytes), 0x4E4F534A) + jbytes
out += struct.pack("<II", len(body), 0x004E4942) + bytes(body)
open(dst, "wb").write(out)
print("planted", dst)
PY
then
  if "$CLI" motion check "$T/dropped.glb" --no-through --json > "$T/drop.json" 2> "$T/drop.err" \
    && "$CLI" clean --input "$T/dropped.glb" --output "$T/fixed.glb" --report "$T/fix.json" > "$T/clean.out" 2>&1 \
    && "$CLI" motion check "$T/fixed.glb" --no-through --json > "$T/fixed.json" 2> "$T/fixed.err"; then
    if python3 - "$T/drop.json" "$T/fixed.json" "$T/fix.json" <<'PY' > "$T/dchk.out" 2>&1
import json, sys
before = json.load(open(sys.argv[1]))["clips"][0]["shoulders"]
after = json.load(open(sys.argv[2]))["clips"][0]["shoulders"]
rep = json.load(open(sys.argv[3]))[0]
assert before["fails"] is True and before["steady_share"] > 0.9, before
assert after["fails"] is False, after
assert abs(after["l_cm"]) < 0.2 and abs(after["r_cm"]) < 0.2, after
assert rep["shoulder_fix_deg"] > 5.0, rep
print("before", before)
print("after", after)
print("report", rep["shoulder_fix_deg"], rep["shoulder_l_cm"], rep["shoulder_r_cm"])
PY
    then
      pass "planted shoulder fails the check; clean levels it (0 cm, fails false)"
    else
      fail "planted shoulder clean check"
      cat "$T/dchk.out" "$T/clean.out" "$T/fixed.err" 2>/dev/null | show 20
    fi
  else
    fail "clean or re-check on the planted walk"
    cat "$T/clean.out" "$T/drop.err" "$T/fixed.err" 2>/dev/null | show 20
  fi
else
  fail "could not plant the dropped shoulder"
  show 20 < "$T/plant.out"
fi

echo "== the arm's own world rotation is unchanged by the shoulder pass"
if python3 gates/motion-15/arm_world.py "$T/dropped.glb" "$T/fixed.glb" > "$T/arm.out" 2>&1; then
  pass "the arm's own world rotation is unchanged (upper_arm.L/R)"
else
  fail "arm world rotation changed by the shoulder pass"
  show 20 < "$T/arm.out"
fi

echo "== known-answer Rust test"
export CARGO_TARGET_DIR="$PWD/rust/target"
if (cd rust && cargo test --locked --offline --release -p motion_core --test clean a_shoulder_held_off_rest_is_leveled_without_moving_the_arm) > "$T/kt.out" 2>&1; then
  pass "a_shoulder_held_off_rest_is_leveled_without_moving_the_arm"
else
  fail "shoulder clean known-answer test"
  show 20 < "$T/kt.out"
fi

echo "== carbon.sh"
if bash tools/gate/carbon.sh > "$T/carbon.out" 2>&1; then
  pass "tools/gate/carbon.sh"
else
  fail "tools/gate/carbon.sh"
  show 60 < "$T/carbon.out"
fi

echo
if [ "$FAILS" -eq 0 ]; then
  echo "GATE PASS"
  exit 0
fi
echo "GATE FAIL ($FAILS)"
exit 1
