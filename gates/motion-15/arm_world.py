#!/usr/bin/env python3
"""Check that a shoulder-levelling `clean` left the arms' own world rotation
as the clip had it (stdlib only; gates/motion-15/gate.sh).

    arm_world.py BEFORE.glb AFTER.glb

Samples both clips on one time grid (every 1/60 s across the clip) and
prints the worst world-rotation difference per upper arm as a quaternion L2
distance; exits 0 when both are under 2e-2.
"""
import json
import math
import struct
import sys


def load(path):
    b = open(path, "rb").read()
    jl = struct.unpack("<I", b[12:16])[0]
    j = json.loads(b[20:20 + jl])
    off = 20 + jl
    bl = struct.unpack("<I", b[off:off + 4])[0]
    return j, b[off + 8:off + 8 + bl]


def acc(j, bin_, i):
    a = j["accessors"][i]
    bv = j["bufferViews"][a["bufferView"]]
    n = a["count"]
    nc = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}[a["type"]]
    fmt = {5126: "f", 5123: "H", 5121: "B", 5125: "I"}[a["componentType"]]
    o = bv.get("byteOffset", 0) + a.get("byteOffset", 0)
    vals = struct.unpack_from("<%d%s" % (n * nc, fmt), bin_, o)
    return [list(vals[k * nc:(k + 1) * nc]) for k in range(n)]


def qmul(a, b):
    ax, ay, az, aw = a
    bx, by, bz, bw = b
    return [aw * bx + ax * bw + ay * bz - az * by,
            aw * by - ax * bz + ay * bw + az * bx,
            aw * bz + ax * by - ay * bx + az * bw,
            aw * bw - ax * bx - ay * by - az * bz]


def qslerp(a, b, u):
    d = sum(x * y for x, y in zip(a, b))
    if d < 0.0:
        b = [-x for x in b]
        d = -d
    if d > 0.9995:
        q = [x + (y - x) * u for x, y in zip(a, b)]
        l = sum(x * x for x in q) ** 0.5 or 1.0
        return [x / l for x in q]
    th = math.acos(max(-1.0, min(1.0, d)))
    s = math.sin(th)
    w0 = math.sin((1 - u) * th) / s
    w1 = math.sin(u * th) / s
    return [w0 * x + w1 * y for x, y in zip(a, b)]


def world_at(path, grid):
    """World rotations of every node at the times `grid`."""
    j, bin_ = load(path)
    names = [n.get("name", "") for n in j["nodes"]]
    par = [-1] * len(names)
    for i, n in enumerate(j["nodes"]):
        for c in n.get("children", []):
            par[c] = i
    a = j["animations"][0]
    chans = {}
    for c in a["channels"]:
        s = a["samplers"][c["sampler"]]
        t = [x[0] for x in acc(j, bin_, s["input"])]
        v = acc(j, bin_, s["output"])
        chans.setdefault(c["target"]["node"], {})[c["target"]["path"]] = (t, v)
    ix = {n: i for i, n in enumerate(names)}
    out = []
    for t in grid:
        rq = [list(n.get("rotation", [0, 0, 0, 1])) for n in j["nodes"]]
        for nd, paths in chans.items():
            if "rotation" not in paths:
                continue
            ts, vs = paths["rotation"]
            if t <= ts[0]:
                rq[nd] = vs[0]
            elif t >= ts[-1]:
                rq[nd] = vs[-1]
            else:
                k = 0
                while k + 1 < len(ts) and ts[k + 1] <= t:
                    k += 1
                u = (t - ts[k]) / (ts[k + 1] - ts[k]) if ts[k + 1] > ts[k] else 0.0
                rq[nd] = qslerp(vs[k], vs[k + 1], u)
        Wq = [None] * len(names)
        for i in range(len(names)):
            chain = []
            c = i
            while c >= 0:
                chain.append(c)
                c = par[c]
            for k in reversed(chain):
                if Wq[k] is None:
                    Wq[k] = rq[k] if par[k] < 0 else qmul(Wq[par[k]], rq[k])
        out.append(Wq)
    return ix, out


def duration(path):
    j, bin_ = load(path)
    a = j["animations"][0]
    s = a["samplers"][a["channels"][0]["sampler"]]
    t = [x[0] for x in acc(j, bin_, s["input"])]
    return max(t) if t else 0.0


def main():
    before, after = sys.argv[1], sys.argv[2]
    dur = min(duration(before), duration(after))
    n = max(2, int(round(dur * 60)) + 1)
    grid = [dur * k / (n - 1) for k in range(n)]
    ix_a, wa = world_at(before, grid)
    ix_b, wb = world_at(after, grid)
    ok = True
    for bone in ("DEF-upper_arm.L", "DEF-upper_arm.R"):
        if bone not in ix_a or bone not in ix_b:
            print("missing", bone)
            ok = False
            continue
        ka, kb = ix_a[bone], ix_b[bone]
        worst = 0.0
        for fa, fb in zip(wa, wb):
            qa, qb = fa[ka], fb[kb]
            d = min(sum((x - y) ** 2 for x, y in zip(qa, qb)) ** 0.5,
                    sum((x + y) ** 2 for x, y in zip(qa, qb)) ** 0.5)
            worst = max(worst, d)
        print(f"{bone} world rotation change (quat L2, max over {n} times) {worst:.6f}")
        if worst >= 2e-2:
            ok = False
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
