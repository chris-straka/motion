# motion-14: a shoulder measure in `motion check`

PLAN item 8. `motion check` had no measure of a shoulder held off its rest
height in the chest's frame (the fault a rig check found on the cast: 14 of
a hero's 32 clips held a shoulder a steady 2-5 cm low for the whole clip).

`rust/core/src/motioncheck.rs` gains `ShoulderScore`: per side, the median
over the clip's frames of the upper-arm joint's height in the chest bone's
frame (`DEF-spine.003`) against its rest height there; the worst frame on
either side; the share of frames the shoulder sits further than
`SHOULDER_DROP_M` (1.5 cm at 1.75 m) off rest. A clip *fails* when a
shoulder is held past that threshold for more than `SHOULDER_STEADY_SHARE`
(80%) of its frames and its median is past the threshold: a held droop, not
a shrug inside a pose.

Reported in `motion check --json` per clip (`shoulders`: `l_cm`, `r_cm`,
`worst_cm`, `worst_side`, `worst_frame`, `steady_share`, `steady_side`,
`fails`) and in the text table.

## Gate

`gates/motion-14/gate.sh`:

1. the CLI fixture `walk` scores `shoulders` present, 0 cm, `fails: false`;
2. a planted copy of the same walk with `DEF-shoulder.L` turned 20 deg
   down on every key reads the shoulder ~4.4 cm low, steady 100% of frames,
   side L, `fails: true` (the measure can fail);
3. the known-answer Rust test
   `a_shoulder_held_low_steadily_is_reported_and_a_still_clip_is_clear`
   passes;
4. `tools/gate/carbon.sh` passes (fmt, offline release build with no
   warnings, all Rust and CLI golden tests, Python stdlib suites).
