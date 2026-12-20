#!/usr/bin/env bash
# Gate for motion-14 (PLAN item 8): the shoulder measure in `motion check`.
#  - CLI fixture walk reads shoulders present, 0 cm, fails false;
#  - planted copy (DEF-shoulder.L turned 20 deg down on every key) reads
#    ~4.4 cm low, steady 100%, side L, fails true (the measure can fail);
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

echo "== clean walk: shoulders present, at rest, passes"
if "$CLI" fixture-glb --naming def --walk --output "$T/walk.glb" > "$T/fx.out" 2>&1 \
  && "$CLI" motion check "$T/walk.glb" --no-through --json > "$T/walk.json" 2> "$T/walk.err"; then
  if python3 - "$T/walk.json" <<'PY' > "$T/chk.out" 2>&1
import json, sys
d = json.load(open(sys.argv[1]))
c = d["clips"][0]
s = c["shoulders"]
assert abs(s["l_cm"]) < 0.1 and abs(s["r_cm"]) < 0.1, s
assert s["fails"] is False, s
assert s["steady_share"] == 0.0, s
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

echo "== planted: DEF-shoulder.L rotated 20 deg down every key (new channel)"
if python3 - "$T/walk.glb" "$T/dropped.glb" <<'PY' > "$T/plant.out" 2>&1
import json, math, struct, sys

src, dst = sys.argv[1], sys.argv[2]
data = open(src, "rb").read()
jlen = struct.unpack_from("<I", data, 12)[0]
doc = json.loads(data[20:20 + jlen])
body = bytearray(data[20 + jlen + 8:])
names = [n.get("name", "") for n in doc["nodes"]]
node = names.index("DEF-shoulder.L")
s = math.sin(math.radians(10.0))
c = math.cos(math.radians(10.0))
# 20 deg about the bone's local Z axis.
q = (0.0, 0.0, s, c)

# Take the times of the existing walk channel (same key times), and add a
# rotation channel for the shoulder: the bone's rest rotation (identity when
# absent) composed with the planted turn.
anim = doc["animations"][0]
samp0 = anim["samplers"][anim["channels"][0]["sampler"]]
in_acc = doc["accessors"][samp0["input"]]
n = in_acc["count"]
# Add a fresh output accessor for the planted quaternion keys.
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
    && python3 - "$T/drop.json" <<'PY' > "$T/dchk.out" 2>&1
import json, sys
d = json.load(open(sys.argv[1]))
c = d["clips"][0]
s = c["shoulders"]
assert s["fails"] is True, s
assert s["steady_side"] == "L", s
assert s["steady_share"] > 0.9, s
drop = (s["l_cm"] + s["r_cm"]) / 100.0
assert 0.025 < abs(drop) < 0.060, s
print("planted shoulder", s)
PY
  then
    pass "planted dropped shoulder reads low, steady, side L, fails true"
  else
    fail "planted dropped shoulder check"
    cat "$T/dchk.out" "$T/drop.err" 2>/dev/null | show 15
  fi
else
  fail "could not plant the dropped shoulder"
  show 20 < "$T/plant.out"
fi

echo "== known-answer Rust test"
export CARGO_TARGET_DIR="$PWD/rust/target"
if (cd rust && cargo test --locked --offline --release -p motion_core --test motion_check a_shoulder_held_low_steadily_is_reported_and_a_still_clip_is_clear) > "$T/kt.out" 2>&1; then
  pass "a_shoulder_held_low_steadily_is_reported_and_a_still_clip_is_clear"
else
  fail "shoulder known-answer test"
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
