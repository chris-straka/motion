#!/usr/bin/env python3
"""Cast bench: a game's own clips on the rigs the game plays today, scored by
`motionforge motion check` (stdlib only).

    cast_bench.py run --rigs RIGS.tsv --clips LIB.glb --out DIR
        [--configs runtime,animate,clean] [--jobs 4] [--no-through] [--bin PATH]
    cast_bench.py report DIR [--clips a,b] [--md] [--rigs]
    cast_bench.py compare OLD_DIR NEW_DIR [--config clean] [--clips a,b]

RIGS.tsv (kept outside the repo: it names the owner's files), one rig a line:

    name<TAB>path/to/rig.glb<TAB>tune|heldout[<TAB>baked]

`tune` rigs are the ones a change may be tuned on; `heldout` rigs are only
ever scored. A rig marked `baked` is also scored with the clips already in
its own file (config `baked`: what the game plays for it today).

Configs (how the library's clips get onto the rig):
  runtime  `animate --no-pin --no-contact --no-refit-width`: the plain
           by-name world-rotation copy, which is what a game does when it
           plays a shared clip library on a character at run time
  animate  `animate` as shipped (foot pin, width refit, contact pass)
  clean    `animate --clean` (then floor, plants and arms fixed per clip)

Per rig and config it keeps the animate report and `motion check --json`.
`report` prints, per set (tune, heldout) and config: the median over rigs
and the worst rig, for the share of frames with a sliding plant, the slide
in cm (1.75 m body), the frames with a foot under the floor, the frames
floating, the share of frames with a limb in the body and its depth, and
the frames past a joint limit, and the back-and-forth (the worst chain's
mean, summed over the clips). `compare` puts two runs of one config side by
side (two builds of the tool): per set, the median before and after, how
many rigs got better and how many worse, and the worst rig before and
after. A change is good only when the held-out set moves the same way as
the tuning set.
"""

import argparse
import concurrent.futures
import json
import os
import statistics
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))

CONFIGS = {
    "runtime": ["--no-pin", "--no-contact", "--no-refit-width"],
    "animate": [],
    "clean": ["--clean"],
}


def find_bin(arg):
    for cand in (arg, os.environ.get("MOTIONFORGE_BIN"),
                 os.path.join(ROOT, "rust", "target", "release", "motionforge")):
        if cand and os.path.isfile(cand):
            return cand
    sys.exit("motionforge binary not found (--bin, $MOTIONFORGE_BIN, or cargo build --release)")


def read_rigs(path):
    rigs = []
    with open(path) as f:
        for line in f:
            line = line.rstrip("\n")
            if not line.strip() or line.startswith("#"):
                continue
            cols = line.split("\t")
            if len(cols) < 3 or cols[2] not in ("tune", "heldout"):
                sys.exit(f"{path}: want name<TAB>path<TAB>tune|heldout[<TAB>baked]: {line!r}")
            rigs.append({"name": cols[0], "path": os.path.expanduser(cols[1]), "set": cols[2],
                         "baked": len(cols) > 3 and cols[3] == "baked"})
    return rigs


def run_one(job):
    binp, rig, config, clips, out, through, extra = job
    stem = os.path.join(out, f"{rig['name']}.{config}")
    check = stem + ".check.json"
    if os.path.isfile(check):
        return rig["name"], config, "cached"
    if config == "baked":
        glb = rig["path"]
    else:
        glb = stem + ".glb"
        cmd = [binp, "animate", "--input", rig["path"], "--clips", clips, "--output", glb,
               *CONFIGS[config], *extra]
        r = subprocess.run(cmd, capture_output=True, text=True)
        with open(stem + ".animate.txt", "w") as f:
            f.write(r.stdout + r.stderr)
        if r.returncode != 0:
            return rig["name"], config, "animate failed: " + (r.stderr.strip().splitlines() or ["?"])[-1]
    cmd = [binp, "motion", "check", glb, "--json"] + ([] if through else ["--no-through"])
    r = subprocess.run(cmd, capture_output=True, text=True)
    if r.returncode != 0:
        return rig["name"], config, "check failed: " + (r.stderr.strip().splitlines() or ["?"])[-1]
    with open(check, "w") as f:
        f.write(r.stdout)
    if config != "baked" and not os.environ.get("CAST_BENCH_KEEP_GLB"):
        os.remove(glb)
    return rig["name"], config, "ok"


def cmd_run(a):
    binp = find_bin(a.bin)
    rigs = read_rigs(a.rigs)
    os.makedirs(a.out, exist_ok=True)
    configs = a.configs.split(",")
    for c in configs:
        if c not in CONFIGS:
            sys.exit(f"unknown config {c}")
    extra = a.animate_flag or []
    jobs = [(binp, r, c, a.clips, a.out, not a.no_through, extra) for r in rigs for c in configs]
    jobs += [(binp, r, "baked", a.clips, a.out, not a.no_through, extra) for r in rigs if r["baked"]]
    with open(os.path.join(a.out, "rigs.json"), "w") as f:
        json.dump([{"name": r["name"], "set": r["set"], "baked": r["baked"]} for r in rigs], f, indent=1)
    failed = 0
    with concurrent.futures.ThreadPoolExecutor(max_workers=a.jobs) as pool:
        for name, config, status in pool.map(run_one, jobs):
            print(f"{name:24s} {config:8s} {status}", flush=True)
            failed += status not in ("ok", "cached")
    sys.exit(1 if failed else 0)


# (key, label, lower is better)
MEASURES = [
    ("skate_share", "sliding-plant frames %"),
    ("skate_cm", "slide cm (sum of clips)"),
    ("worst_plant_cm", "worst plant cm"),
    ("sink_share", "foot-under-floor frames %"),
    ("sink_cm", "deepest sink cm"),
    ("float_share", "floating frames %"),
    ("through_share", "limb-in-body frames %"),
    ("through_cm", "deepest in body cm"),
    ("limit_share", "past-joint-limit frames %"),
    ("shoulder_fails", "clips failing the shoulder measure"),
    ("shoulder_worst_cm", "worst shoulder median cm (side)"),
    ("rough_mm", "back-and-forth mm"),
]


def score(check, only=None):
    """One rig's numbers over its clips (frames weighted)."""
    clips = [c for c in check["clips"] if only is None or c["name"] in only]
    frames = sum(c["frames"] for c in clips) or 1
    feet = [c["feet"] for c in clips]
    thr = [c.get("through_body") or {} for c in clips]
    lim = [c.get("limits") or {} for c in clips]
    sh = [c.get("shoulders") or {} for c in clips]
    return {
        "clips": len(clips),
        "skate_share": 100.0 * sum(f["skate_frames"] for f in feet) / frames,
        "skate_cm": sum(f["skate_cm"] for f in feet),
        "worst_plant_cm": max([f["worst_plant_cm"] for f in feet] or [0]),
        "sink_share": 100.0 * sum(f["sink_frames"] for f in feet) / frames,
        "sink_cm": max([f["sink_cm"] for f in feet] or [0]),
        "float_share": 100.0 * sum(f["float_frames"] for f in feet) / frames,
        "through_share": 100.0 * sum(t.get("mesh_frames", 0) for t in thr) / frames,
        "through_cm": max([t.get("mesh_depth_cm", 0) for t in thr] or [0]),
        "limit_share": 100.0 * sum(l.get("frames", 0) for l in lim) / frames,
        "rough_mm": sum(max([r["mean_mm"] for r in c.get("rough") or []] or [0]) for c in clips),
        "shoulder_fails": sum(1 for x in sh if x.get("fails")),
        "shoulder_worst_cm": max(
            [max(abs(x.get("l_cm", 0)), abs(x.get("r_cm", 0))) for x in sh] or [0]
        ),
    }


def load(out, only=None):
    with open(os.path.join(out, "rigs.json")) as f:
        rigs = json.load(f)
    table = {}
    for r in rigs:
        for c in list(CONFIGS) + ["baked"]:
            p = os.path.join(out, f"{r['name']}.{c}.check.json")
            if os.path.isfile(p):
                with open(p) as f:
                    table[(r["name"], c)] = score(json.load(f), only)
    return rigs, table


def cmd_report(a):
    only = set(a.clips.split(",")) if a.clips else None
    rigs, table = load(a.dir, only)
    configs = [c for c in list(CONFIGS) + ["baked"] if any(k[1] == c for k in table)]
    sep = " | " if a.md else "  "
    for which in ("tune", "heldout"):
        names = [r["name"] for r in rigs if r["set"] == which]
        if not names:
            continue
        print(f"\n{'### ' if a.md else '== '}{which} set: {len(names)} rigs"
              + (f", clips {a.clips}" if a.clips else ""))
        head = ["measure (median of rigs; worst rig)"] + configs
        print(sep.join(f"{h:>22s}" if i else f"{h:36s}" for i, h in enumerate(head)))
        if a.md:
            print(sep.join(["---"] * len(head)))
        for key, label in MEASURES:
            row = [f"{label:36s}"]
            for c in configs:
                vals = [(table[(n, c)][key], n) for n in names if (n, c) in table]
                if not vals:
                    row.append(f"{'-':>22s}")
                    continue
                med = statistics.median(v for v, _ in vals)
                worst, wn = max(vals)
                row.append(f"{f'{med:.1f}; {worst:.1f} {wn[:9]}':>22s}")
            print(sep.join(row))
    if a.rigs:
        print("\nper rig:")
        for r in rigs:
            for c in configs:
                s = table.get((r["name"], c))
                if s:
                    print(f"{r['name']:22s} {r['set']:8s} {c:8s} " + " ".join(
                        f"{k}={s[k]:.1f}" for k, _ in MEASURES))


def cmd_compare(a):
    only = set(a.clips.split(",")) if a.clips else None
    rigs, old = load(a.old, only)
    _, new = load(a.new, only)
    for which in ("tune", "heldout"):
        names = [r["name"] for r in rigs
                 if r["set"] == which and (r["name"], a.config) in old and (r["name"], a.config) in new]
        if not names:
            continue
        print(f"\n== {which} set: {len(names)} rigs, config {a.config}"
              + (f", clips {a.clips}" if a.clips else ""))
        print(f"{'measure':28s}  {'median old -> new':>20s}  {'rigs better/worse':>17s}  {'worst rig old -> new':>20s}")
        for key, label in MEASURES:
            va = [old[(n, a.config)][key] for n in names]
            vb = [new[(n, a.config)][key] for n in names]
            better = sum(1 for x, y in zip(va, vb) if y < x - 0.05)
            worse = sum(1 for x, y in zip(va, vb) if y > x + 0.05)
            med = f"{statistics.median(va):.1f} -> {statistics.median(vb):.1f}"
            wor = f"{max(va):.1f} -> {max(vb):.1f}"
            print(f"{label:28s}  {med:>20s}  {f'{better}/{worse}':>17s}  {wor:>20s}")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("--rigs", required=True)
    r.add_argument("--clips", required=True)
    r.add_argument("--out", required=True)
    r.add_argument("--configs", default="runtime,animate,clean")
    r.add_argument("--jobs", type=int, default=4)
    r.add_argument("--no-through", action="store_true")
    r.add_argument("--bin")
    r.add_argument("--animate-flag", action="append", help="extra flag passed to every animate (repeatable)")
    r.set_defaults(fn=cmd_run)
    q = sub.add_parser("report")
    q.add_argument("dir")
    q.add_argument("--clips", help="only these clips (comma separated)")
    q.add_argument("--md", action="store_true")
    q.add_argument("--rigs", action="store_true", help="also one line per rig and config")

    c = sub.add_parser("compare")
    c.add_argument("old")
    c.add_argument("new")
    c.add_argument("--config", default="clean")
    c.add_argument("--clips", help="only these clips (comma separated)")
    c.set_defaults(fn=cmd_compare)
    q.set_defaults(fn=cmd_report)
    a = p.parse_args()
    a.fn(a)


if __name__ == "__main__":
    main()
