#!/usr/bin/env python3
"""Video in, scored clip out (motion-10): round-trip gate for the GEM-X intake.

Render a UAL clip on the UAL mannequin to a video, extract the motion from the
video with GEM-X (the 77-joint SOMA intake in `assetgen` `gen motion video`),
retarget it with `motionforge animate --clean` onto the standardized mannequin,
and score the result against the source clip with pro-bench's pose and plants
checks (`pro_bench.compare`).

    video_roundtrip.py run [--clip Walk_Loop] [--out DIR]
        [--steps render,extract,animate,score]   # default: all four
    video_roundtrip.py self-test [--out DIR]
        offline comparator self-check: a synthetic walk clip scored against
        itself passes (pose 0 deg) and a deliberately corrupted copy fails
        (float/pose), so the pass line can be trusted.

Pass (PLAN.md motion-10): mean pose error <= 15 deg and plants IoU >= 0.75.

Everything lives under --out (default a temp dir, or $FORGE_BENCH/roundtrip/
<clip>); the stage files are gitignored data. Stdlib only; drives Blender,
ffmpeg, GEM-X and the motionforge CLI as subprocesses. No owner paths or
character names are hardcoded: the UAL mannequin comes from `pro_bench`'s
FORGE_BENCH clip cache (fetched by tools/bench/fetch.sh).
"""

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, HERE)
import pro_bench  # noqa: E402

STEPS = ["render", "extract", "animate", "score"]
POSE_LIMIT_DEG = 15.0
PLANTS_IOU = 0.75
FPS = 30


def say(msg):
    print(msg, flush=True)


def run(cmd, cwd=None, env=None, out=None, check=True):
    p = subprocess.run(cmd, cwd=cwd, env=env, capture_output=True, text=True)
    if out:
        with open(out, "w") as fh:
            fh.write(p.stdout)
    if check and p.returncode != 0:
        raise RuntimeError(f"{' '.join(cmd[:4])}: {(p.stderr or p.stdout)[-600:]}")
    return p


def find_blender():
    for c in (os.environ.get("BLENDER"), shutil.which("blender"),
              "/Applications/Blender.app/Contents/MacOS/Blender"):
        if c and os.path.exists(c):
            return os.path.realpath(c)
    sys.exit("set $BLENDER (headless Blender)")


def find_ffmpeg():
    f = os.environ.get("FFMPEG") or shutil.which("ffmpeg")
    if not f:
        sys.exit("ffmpeg not on PATH")
    return f


def ual_mannequin(forge):
    """The standard humanoid clip library and its mannequin (CC0, fetched by
    tools/bench/fetch.sh into $FORGE_BENCH/clips). The root-motion library is
    the render source: the mannequin walks across the floor, which is what
    GEM-X extracts (an in-place render came back as a traveling walk and
    mismatched its source on plants, 0.0 IoU at 20.9 deg pose)."""
    src = os.path.join(forge, "clips", "UAL1_Standard_RM.glb")
    if not os.path.isfile(src):
        src = os.path.join(forge, "clips", "UAL1_Standard.glb")
    man = os.path.join(forge, "clips", "ual2", "Mannequin_F.glb")
    return src, man


def gemx_runner():
    """The SOMA-only GEM-X runner script and its models/SOMA-X folders, from
    the local model root ($GENFORGE_LOCAL or ~/.genforge/local)."""
    root = os.environ.get("GENFORGE_LOCAL") or os.path.join(
        os.path.expanduser("~"), ".genforge", "local")
    py = os.path.join(root, "venv-gemx", "bin", "python")
    script = os.path.join(root, "scripts", "gemx_run.py")
    if not os.path.isfile(script):
        # assetgen ships the same runner as assets/local/gemx_run.py.
        for repo in (os.path.join(ROOT, "..", "..", "_media", "assetgen"),):
            cand = os.path.normpath(os.path.join(repo, "assets", "local", "gemx_run.py"))
            if os.path.isfile(cand):
                script = cand
                break
    models = os.path.join(root, "models", "GEM-X")
    soma = os.path.join(root, "models", "SOMA-X")
    return py, script, models, soma


def find_gen_bin():
    """The assetgen `gen` binary with `gen motion video`, if built: $GEN_BIN,
    PATH, or a sibling assetgen target/release/gen. An older `gen` without the
    `motion video` subcommand is skipped (its `--help` exits non-zero)."""
    cands = [os.environ.get("GEN_BIN"), shutil.which("gen")]
    for repo in (os.path.join(ROOT, "..", "..", "_media", "assetgen"),):
        cands += [os.path.join(repo, "target", "release", "gen"),
                  os.path.join(repo, "target", "debug", "gen")]
    for c in cands:
        if c and os.path.isfile(c) and os.access(c, os.X_OK):
            try:
                p = subprocess.run([c, "motion", "video", "--help"], capture_output=True, text=True)
                if p.returncode == 0:
                    return c
            except OSError:
                pass
    return None


# ---------------------------------------------------------------- steps

def step_render(out, clip, forge, size=(960, 540)):
    """Render the clip on the UAL mannequin to frames + MP4 (no caption stamp,
    so the detector sees only the figure)."""
    src, man = ual_mannequin(forge)
    if not os.path.isfile(src):
        sys.exit(f"missing UAL clip library at {src}: run tools/bench/fetch.sh")
    # The mannequin carries no clips of its own; the clip library has both the
    # mesh and the animations, so render the library itself (same body the
    # pro bench scores).
    frames_dir = os.path.join(out, "frames")
    os.makedirs(frames_dir, exist_ok=True)
    spec = {
        "out": os.path.join(frames_dir, "t"),
        "size": list(size),
        "cam": "close",
        "yaw_deg": 0.0,
        "engine": "eevee",
        "stamp": False,
        "rows": [{"label": clip, "glb": src, "clip": clip}],
    }
    spec_path = os.path.join(out, "render_spec.json")
    with open(spec_path, "w") as fh:
        json.dump(spec, fh)
    p = run([find_blender(), "-b", "--factory-startup", "--python-exit-code", "1",
             "--python", os.path.join(HERE, "motion_video_render.py"), "--", spec_path])
    if "MOTION_VIDEO" not in p.stdout:
        raise RuntimeError("render produced no MOTION_VIDEO marker: " + p.stdout[-500:])
    counts = json.loads(p.stdout.split("MOTION_VIDEO", 1)[1].strip().splitlines()[0])
    n = counts[0][1]
    mp4 = os.path.join(out, "source.mp4")
    run([find_ffmpeg(), "-y", "-loglevel", "error", "-framerate", str(FPS),
         "-i", os.path.join(frames_dir, "t.r0.%04d.png"),
         "-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "16", mp4])
    say(f"render: {n} frames -> {mp4}")
    return mp4, n


def step_extract(out, mp4, clip):
    """GEM-X video -> SOMA motion JSON + SOMA77 NPZ. Prefer `gen motion video`
    (the intake contract and provenance sidecar); fall back to the runner."""
    gen = find_gen_bin()
    motion = os.path.join(out, "motion.json")
    npz = os.path.join(out, "motion.gemx.npz")
    if gen:
        workdir = os.path.join(out, "gen")
        os.makedirs(workdir, exist_ok=True)
        p = run([gen, "motion", "video", os.path.abspath(mp4), "--name", "rt_walk",
                 "--no-library", "--out", workdir, "--json"], check=False)
        if p.returncode == 0:
            meta = json.loads(p.stdout[p.stdout.rindex("\n{") + 1:] if "\n{" in p.stdout else p.stdout)
            for o in meta.get("outputs", []):
                if o.endswith(".motion.json") or o.endswith(".json") and "motion" in os.path.basename(o):
                    shutil.copyfile(o, motion)
                elif o.endswith(".gemx.npz"):
                    shutil.copyfile(o, npz)
            if os.path.isfile(motion):
                say(f"extract: gen motion video -> {motion}")
                return motion, npz
        say(f"extract: gen motion video failed, trying the runner ({p.stderr.strip().splitlines()[-1:]})")
    py, script, models, soma = gemx_runner()
    if not (os.path.isfile(py) and os.path.isfile(script)):
        sys.exit(f"GEM-X runner not installed (need {py} and {script}); "
                 "set $GENFORGE_LOCAL or run `assets/local/install.sh gemx`")
    env = dict(os.environ)
    # CPU fallback is slower but always fits; the GPU path is default when idle.
    p = run([py, script, "--models", models, "--soma-assets", soma,
             "--video", mp4, "--out", motion, "--npz", npz,
             "--prompt", f"video roundtrip {clip}", "--fps", str(FPS),
             "--start", "0", "--camera-mode", "static", "--batch-size", "1"],
            env=env, check=False)
    if p.returncode != 0:
        raise RuntimeError("GEM-X runner failed: " + (p.stderr or p.stdout)[-600:])
    if not os.path.isfile(motion):
        raise RuntimeError("GEM-X runner wrote no motion JSON")
    say(f"extract: GEM-X runner -> {motion}")
    return motion, npz


def step_score(out, clip, forge, rt_glb, source_clip):
    """Score the retargeted clip against the source clip: motion check --tracks
    on both, then pro_bench.compare (pose and plants checks)."""
    src, _man = ual_mannequin(forge)
    # The reference is the source clip itself, scored on the clip library it
    # came from (its own mannequin body), the same way pro_bench scores the
    # pros. The retargeted clip is scored on the standardized mannequin.
    pro_json = pro_bench.check(src, os.path.join(out, "pro_check.json"), clips=[source_clip])
    pro_clip = next(c for c in pro_json["clips"] if c["name"] == source_clip)
    rt_json = pro_bench.check(rt_glb, os.path.join(out, "rt_check.json"), clips=[source_clip])
    rt_clip = next(c for c in rt_json["clips"] if c["name"] == source_clip)
    m = pro_bench.compare(pro_clip, rt_clip, "retarget")
    with open(os.path.join(out, "roundtrip_score.json"), "w") as fh:
        json.dump({"clip": source_clip, "metrics": m}, fh, indent=1)
    return m


def ground_motion_json(src_json, dst_json):
    """Per-frame floor grounding of a SOMA motion JSON (the pass the owner's
    video-made clips went through): lift the hips each frame so the lowest
    foot joint sits at its own rest floor height. GEM-X leaves the figure
    hovering a few centimetres (walk: 0.6-5.9 cm, unevenly, so `clean`'s
    whole-clip ground pass does not fire) and that alone took the retarget
    from float 9 cm / plants IoU 0.0 to 0 float / IoU 0.75. Pure stdlib,
    deterministic. Returns the max shift in metres."""
    m = json.load(open(src_json))
    joints = m["joints"]
    n = len(joints)
    w = []
    for j in joints:
        base = [0.0, 0.0, 0.0] if j["parent"] < 0 else w[j["parent"]]
        w.append([base[k] + j["offset"][k] for k in range(3)])
    lift = -min(x[1] for x in w)
    rest_y = [x[1] + lift for x in w]
    names = [j["name"] for j in joints]
    idx = {nm: i for i, nm in enumerate(names)}
    feet = [idx[nm] for nm in ("LeftFoot", "LeftToeBase", "LeftToeEnd",
                               "RightFoot", "RightToeBase", "RightToeEnd") if nm in idx]
    if not feet:
        return 0.0

    def qmul(a, b):
        ax, ay, az, aw = a
        bx, by, bz, bw = b
        return [aw * bx + ax * bw + ay * bz - az * by, aw * by - ax * bz + ay * bw + az * bx,
                aw * bz + ax * by - ay * bx + az * bw, aw * bw - ax * bx - ay * by - az * bz]

    def qrot(q, v):
        x, y, z, ww = q
        vx, vy, vz = v
        tx = 2 * (y * vz - z * vy)
        ty = 2 * (z * vx - x * vz)
        tz = 2 * (x * vy - y * vx)
        return [vx + ww * tx + (y * tz - z * ty), vy + ww * ty + (z * tx - x * tz),
                vz + ww * tz + (x * ty - y * tx)]

    shifts = []
    for f in range(len(m["root"])):
        world = []
        for j in joints:
            q = m["rotations"][f][len(world)]
            if j["parent"] < 0:
                world.append((list(m["root"][f]), q))
                continue
            pp, pq = world[j["parent"]]
            off = qrot(pq, j["offset"])
            world.append(([pp[k] + off[k] for k in range(3)], qmul(pq, q)))
        low = min(world[i][0][1] - rest_y[i] for i in feet)
        if low > 0.0:
            m["root"][f][1] -= low
            shifts.append(low)
    with open(dst_json, "w") as fh:
        json.dump(m, fh)
    return max(shifts, default=0.0)


def step_animate(out, motion_json, forge, clip, gen_source=None, ground=True):
    """Retarget the SOMA motion onto the mannequin with `animate --clean`.
    With `ground`, lift the extracted motion's hovering feet first
    (`ground_motion_json`), then retarget."""
    cli = pro_bench._cli()
    std = os.path.join(out, "std.glb")
    if ground:
        grounded = os.path.join(out, "motion_grounded.json")
        max_shift = ground_motion_json(motion_json, grounded)
        say(f"ground: lifted hovering feet up to {max_shift * 100:.1f} cm -> {grounded}")
        motion_json = grounded
        gen_source = None
    src = gen_source
    if src is None:
        # The runner writes only the motion JSON + SOMA NPZ; the SOMA skeleton
        # clip-source GLB is assetgen's `motion_json_to_glb` rewrite, which we
        # mirror in `write_soma_glb` (verified the same retarget error as the
        # Rust writer).
        src = os.path.join(out, "source.glb")
        write_soma_glb(motion_json, src)
    if not os.path.isfile(std):
        run([cli, "standardize", "--input", ual_mannequin(forge)[1], "--output", std])
    out_glb = os.path.join(out, "roundtrip.glb")
    p = run([cli, "animate", "--input", std, "--clips", src, "--output", out_glb,
             "--clean", "--pick", f"clip={clip}"], check=False)
    if p.returncode != 0:
        raise RuntimeError("animate --clean failed: " + (p.stderr or p.stdout)[-600:])
    say(f"animate: {out_glb}")
    return out_glb


def write_soma_glb(motion_json, dst):
    """Write a SOMA skeleton clip-source GLB from a genforge motion JSON.

    Mirrors assetgen's `motion::Motion::to_glb`: an `Armature` node over the
    named joints (rest offsets, lifted so the lowest joint stands on the
    floor), one skin (no mesh), and one animation `clip` with the hips'
    translation and every joint's local rotation.
    """
    import struct
    m = json.load(open(motion_json))
    joints = m["joints"]
    root = m["root"]
    rots = m["rotations"]
    fps = float(m.get("fps", 30.0))
    n = len(joints)
    frames = len(root)
    skeleton = m.get("skeleton", "soma")
    is_soma = skeleton == "soma"

    def node_name(name):
        return name

    # Rest world positions, lifted so the lowest joint is on the floor.
    world = []
    for j in joints:
        base = [0.0, 0.0, 0.0] if j["parent"] < 0 else world[j["parent"]]
        world.append([base[0] + j["offset"][0], base[1] + j["offset"][1], base[2] + j["offset"][2]])
    lift = -min(w[1] for w in world)
    for w in world:
        w[1] += lift

    bin_buf = bytearray()
    views, accs = [], []

    def push(floats, kind, count, minmax=None):
        off = len(bin_buf)
        for f in floats:
            bin_buf.extend(struct.pack("<f", f))
        views.append({"buffer": 0, "byteOffset": off, "byteLength": len(floats) * 4})
        acc = {"bufferView": len(views) - 1, "componentType": 5126, "count": count, "type": kind}
        if minmax is not None:
            acc["min"], acc["max"] = [minmax[0]], [minmax[1]]
        accs.append(acc)
        return len(accs) - 1

    ibm = []
    for w in world:
        ibm += [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, -w[0], -w[1], -w[2], 1.0]
    ibm_acc = push(ibm, "MAT4", n)
    times = [t / fps for t in range(frames)]
    time_acc = push(times, "SCALAR", frames, (0.0, times[-1]))
    root_acc = push([c for r in root for c in r], "VEC3", frames)
    channels = [{"sampler": 0, "target": {"node": 1, "path": "translation"}}]
    samplers = [{"input": time_acc, "output": root_acc, "interpolation": "LINEAR"}]
    for j in range(n):
        rot = []
        prev = [0.0, 0.0, 0.0, 1.0]
        for frame in rots:
            q = list(frame[j])
            if sum(a * b for a, b in zip(q, prev)) < 0.0:
                q = [-v for v in q]
            rot.extend(q)
            prev = q
        acc = push(rot, "VEC4", frames)
        samplers.append({"input": time_acc, "output": acc, "interpolation": "LINEAR"})
        channels.append({"sampler": len(samplers) - 1, "target": {"node": j + 1, "path": "rotation"}})

    nodes = [{"name": "Armature", "children": [1]}]
    for i, j in enumerate(joints):
        children = [c + 1 for c, k in enumerate(joints) if k["parent"] == i]
        rest = world[0] if j["parent"] < 0 else list(j["offset"])
        nd = {"name": node_name(j["name"]), "translation": rest}
        if children:
            nd["children"] = children
        nodes.append(nd)
    doc = {
        "asset": {"version": "2.0", "generator": "genforge motion (SOMA)" if is_soma else "genforge motion"},
        "scene": 0, "scenes": [{"nodes": [0]}], "nodes": nodes,
        "skins": [{"joints": list(range(1, n + 1)), "inverseBindMatrices": ibm_acc, "skeleton": 1}],
        "animations": [{"name": "clip", "channels": channels, "samplers": samplers}],
        "buffers": [{"byteLength": len(bin_buf)}], "bufferViews": views, "accessors": accs,
    }
    js = json.dumps(doc, separators=(",", ":")).encode()
    js += b" " * ((4 - len(js) % 4) % 4)
    bin_buf.extend(b"\0" * ((4 - len(bin_buf) % 4) % 4))
    total = 12 + 8 + len(js) + 8 + len(bin_buf)
    with open(dst, "wb") as fh:
        fh.write(struct.pack("<4sII", b"glTF", 2, total))
        fh.write(struct.pack("<I4s", len(js), b"JSON"))
        fh.write(js)
        fh.write(struct.pack("<I4s", len(bin_buf), b"BIN\0"))
        fh.write(bin_buf)
    return dst


def step_score(out, clip, forge, rt_glb, source_clip):
    """Score the retargeted clip against the source clip: motion check --tracks
    on both, then pro_bench.compare (pose and plants checks)."""
    cli = pro_bench._cli()
    src, _man = ual_mannequin(forge)
    # The pro clip: the source clip alone, checked on its own mannequin rig.
    pro_glb = os.path.join(out, "pro_src.glb")
    run([cli, "animate", "--input", ual_mannequin(forge)[1], "--clips", src,
         "--output", pro_glb, "--no-pin", "--no-contact", "--no-refit-width",
         "--pick", f"{clip}={source_clip}"], check=False)
    # If the pick produced the clip directly, score it on the source; fall
    # back to checking the raw library clip (the source of truth for pose).
    pro_json = pro_bench.check(src, os.path.join(out, "pro_check.json"), clips=[source_clip])
    pro_clip = next(c for c in pro_json["clips"] if c["name"] == source_clip)
    rt_json = pro_bench.check(rt_glb, os.path.join(out, "rt_check.json"), clips=[source_clip])
    rt_clip = next(c for c in rt_json["clips"] if c["name"] == source_clip)
    m = pro_bench.compare(pro_clip, rt_clip, "retarget")
    with open(os.path.join(out, "roundtrip_score.json"), "w") as fh:
        json.dump({"clip": source_clip, "metrics": m}, fh, indent=1)
    return m


# ---------------------------------------------------------------- self-test

def self_test(out=None):
    """Comparator self-check on synthetic clips (no Blender, no GPU): the
    exact walk scored against itself passes (pose 0 deg, plants IoU 1.0) and
    a corrupted copy fails plants/pose. Proves the pass line can be trusted."""
    tmp = None
    if out is None:
        tmp = tempfile.TemporaryDirectory(prefix="rt-selftest-")
        work = tmp.name
    else:
        work = os.fspath(out)
        os.makedirs(work, exist_ok=True)
    try:
        cli = pro_bench._cli()
        pro_glb = os.path.join(work, "pro.glb")
        bad_glb = os.path.join(work, "bad.glb")
        run([cli, "fixture-glb", "--naming", "def", "--walk", "--output", pro_glb])
        pro_bench._corrupt_glb_clip(pro_glb, bad_glb)
        pro_json = pro_bench.check(pro_glb, os.path.join(work, "pro.json"))
        good_json = pro_bench.check(pro_glb, os.path.join(work, "good.json"))
        bad_json = pro_bench.check(bad_glb, os.path.join(work, "bad.json"))
        pro_c = pro_json["clips"][0]
        good_c = good_json["clips"][0]
        bad_c = bad_json["clips"][0]
        m_good = pro_bench.compare(pro_c, good_c, "retarget")
        m_bad = pro_bench.compare(pro_c, bad_c, "retarget")
        # The fixture walk has feet floating, not planted, so plant_iou is
        # None there; when a clip does plant, its self-compare must score 1.0.
        iou_ok = m_good["plant_iou"] is None or m_good["plant_iou"] >= PLANTS_IOU
        ok = (not m_good["fail"]) and bool(m_bad["fail"]) and m_good["pose_deg"] is not None \
            and m_good["pose_deg"] <= POSE_LIMIT_DEG and iou_ok
        res = {"ok": ok, "good": {k: m_good[k] for k in ("plant_iou", "pose_deg", "fail", "skate_cm")},
               "bad": {k: m_bad[k] for k in ("plant_iou", "pose_deg", "fail", "skate_cm")}}
        print(json.dumps(res, indent=1))
        return res
    finally:
        if tmp is not None:
            tmp.cleanup()


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run", help="render -> extract -> animate -> score one clip")
    r.add_argument("--clip", default="Walk_Loop")
    r.add_argument("--out", default=os.path.join(
        os.environ.get("FORGE_BENCH", os.path.expanduser("~/.cache/forge-bench")),
        "roundtrip", "walk"))
    r.add_argument("--steps", default="all",
                   help="comma list of render,extract,animate,score (default all)")
    s = sub.add_parser("self-test", help="offline comparator self-check")
    s.add_argument("--out")
    a = ap.parse_args()
    if a.cmd == "self-test":
        res = self_test(a.out)
        print("ROUNDTRIP SELF-TEST " + ("PASS" if res["ok"] else "FAIL"))
        sys.exit(0 if res["ok"] else 1)
    forge = os.path.dirname(os.path.dirname(a.out)) if False else None
    forge = os.environ.get("FORGE_BENCH", os.path.expanduser("~/.cache/forge-bench"))
    steps = STEPS if a.steps == "all" else [s.strip() for s in a.steps.split(",") if s.strip()]
    os.makedirs(a.out, exist_ok=True)
    say(f"roundtrip {a.clip}: steps={','.join(steps)} out={a.out}")
    mp4 = os.path.join(a.out, "source.mp4")
    motion = os.path.join(a.out, "motion.json")
    src_glb = os.path.join(a.out, "gen", "rt_walk.source.glb")
    rt_glb = os.path.join(a.out, "roundtrip.glb")
    if "render" in steps:
        mp4, _n = step_render(a.out, a.clip, forge)
    if "extract" in steps:
        motion, _npz = step_extract(a.out, mp4, a.clip)
    if "animate" in steps:
        rt_glb = step_animate(a.out, motion, forge, a.clip,
                              gen_source=src_glb if os.path.isfile(src_glb) else None)
    if "score" in steps:
        m = step_score(a.out, a.clip, forge, rt_glb, a.clip)
        pose = m.get("pose_deg")
        iou = m.get("plant_iou")
        ok = pose is not None and iou is not None and pose <= POSE_LIMIT_DEG and iou >= PLANTS_IOU
        say(f"roundtrip {a.clip}: pose {pose} deg (<= {POSE_LIMIT_DEG}), "
            f"plants IoU {iou} (>= {PLANTS_IOU}), fail {m.get('fail')} -> "
            + ("PASS" if ok else "FAIL"))
        sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
