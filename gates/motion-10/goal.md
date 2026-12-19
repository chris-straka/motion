# Goal: motion-10 — Video in, scored clip out (GEM-X round-trip gate)

Close the round-trip gate for the GEM-X video intake (`assetgen` `gen motion
video`, SOMA 77-joint, built 2026-11-28): render a UAL clip on the UAL
mannequin to a video, extract the motion from that video with GEM-X, retarget
it with `motionforge animate --clean` onto the standardized mannequin, and
score it against the source clip with pro-bench's pose and plants checks.

## Scope

- Add `tools/bench/video_roundtrip.py` (stdlib only; drives Blender, ffmpeg,
  GEM-X and the motionforge CLI), its `tools/bench/roundtrip_gate.sh`, the unit
  tests in `tools/tests/test_video_roundtrip.py`, and `gates/motion-10/`.
- The render introduces `"stamp": false` in `tools/bench/motion_video_render.py`
  so the detector sees only the figure (no caption text).
- No game assets, character names, home paths or rival binaries are committed;
  the UAL clip library and mannequin come from `$FORGE_BENCH/clips` (CC0,
  fetched by `tools/bench/fetch.sh`), the local GEM-X model/SOMA-X folders from
  `$GENFORGE_LOCAL`.

## Design

1. **`tools/bench/video_roundtrip.py`**:
   - `run --clip CLIP [--out DIR] [--steps render,extract,animate,score]`
     - `render`: `motion_video_render.py` (Blender, `stamp: false`, `cam:
       close`) on the UAL clip library, then ffmpeg to `source.mp4` at 30 fps.
     - `extract`: `gen motion video` (the intake contract, writes
       `*.source.glb` + `motion.json` + `.gemx.npz`) when the `gen` binary is
       present (`$GEN_BIN`, PATH, or a sibling assetgen build), else the same
       SOMA runner script (`gemx_run.py`) from `$GENFORGE_LOCAL`.
     - `animate`: `motionforge standardize` the UAL mannequin, then
       `animate --clean --pick CLIP=rt_walk` from the SOMA source GLB. When
       only the runner ran, write the clip-source GLB from the motion JSON
       (`write_soma_glb`, the same rewrite `motion::Motion::to_glb` does).
     - `score`: `motion check --tracks` on the source clip (the UAL clip
       library, the pro reference) and on the retargeted clip, then
       `pro_bench.compare(pro, rt, "retarget")`; write
       `roundtrip_score.json` and print the pass line.
   - `self-test`: offline comparator self-check (no GPU/Blender): a synthetic
     walk scored against itself passes, a corrupted copy fails.
   - Pass line (PLAN.md): mean pose error <= 15 deg and plants IoU >= 0.75.

2. **`tools/bench/roundtrip_gate.sh`**:
   - runs the self-test; with `--run` runs the real round-trip
     (`--clip`, `--out`); then reads `roundtrip_score.json` and checks
     pose <= 15.0 and plants IoU >= 0.75. Ends with `ROUNDTRIP GATE PASS` or
     `ROUNDTRIP GATE FAIL (<N> failed)`.

3. **`gates/motion-10/gate.sh`**: scope + unit tests + `roundtrip_gate.sh`
   (with `--run` when a GPU/Blender/GEM-X is available) + the Python stdlib
   suites.

## Evidence of Done

- `gates/motion-10/gate.sh` prints `GATE PASS` and exits 0.
- `tools/bench/roundtrip_gate.sh` prints `ROUNDTRIP GATE PASS` on a real
  UAL round-trip score (pose <= 15 deg, plants IoU >= 0.75).
- All unit tests in `tools/tests/test_video_roundtrip.py` pass and all Python
  stdlib suites stay green.
