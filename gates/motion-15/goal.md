# motion-15: `clean` levels a shoulder held off its rest height (PLAN item 7)

PLAN item 7. With `ShoulderScore` in `motion check` (motion-14), measure
the hero's 32 clips: which hold a shoulder a steady 2-5 cm off rest, and
whether the fault is the source pose or what is left of item 6.

Measured 2026-12-19 (the game's 32-clip hero file, 2 m): 12 clips medians >= 2 cm, 7 fail. Of the 10 video-made clips
(Flow + GEM-X) 4 fail; of the 22 library clips 3 fail.

- The 10 video-made clips: their GEM-X/SOMA source motion holds the same
  shoulder low in the chest frame (median within 0.2 cm of the hero's:
  `hit` SOMA -2.1/-2.4 cm, hero -2.0/-2.2; `attack_3` -1.3/-3.5 vs
  -1.2/-3.2; `death` -2.0/-3.2 vs -2.0/-3.2). The SOMA clavicle holds a
  steady 6-22 deg rotation from rest through the clip. Source pose.
- The 22 library clips: the library on its own skeleton holds the 17
  other-skeleton clips +4.5..+9.8 cm HIGH (its rest clavicle slopes 30.5
  deg down, the hero's is level) — the source's steady clavicle offset is
  still carried as clip motion; item 6 only stopped the rest slope being
  dragged on. Re-baking the library onto the hero with today's `animate`
  gives 17 fails, +4..+8 cm high on the same clips.

So the fault is the source's steady clavicle pose in both routes; neither
`animate` nor `clean` may level a static pose (item 6 is owner-call).

Fix here: `clean` levels a shoulder the clip holds a steady offset off
rest — the check's own rule (median past 1.5 cm and that side past it on
more than 80% of frames) — by turning the clavicle about the chest's
lateral axis on every frame, and turning the upper arm back so the arm's
own world rotation (the clip's pose) is unchanged. Only the shoulder
joint's height moves. Report: `shoulder_l_cm`, `shoulder_r_cm`,
`shoulder_fix_deg`; `--no-shoulders` opts out.

Measured on the hero (`clean`, before -> after, `motion check` sums):
shoulder fails 7 -> 0, worst shoulder median 4.0 -> 3.2 cm (the fixed
clips 0.0 cm), through-body mesh frames 682 -> 671, skate 47.5 -> 48.1 cm,
float 145 -> 145, sink 0 -> 0, joint-limit frames 201 -> 201, back-and-
forth 9.7 -> 9.9 mm.

## Gate

`gates/motion-15/gate.sh`:

1. the CLI fixture walk scores `shoulders.fails: false` both ways, and a
   planted copy with `DEF-shoulder.L` turned 20 deg down on every key
   fails the check before `clean` and passes after it, with
   `shoulder_fix_deg` > 0 in the report and the arm's world rotation
   unchanged (checked from the two GLBs);
2. the known-answer Rust test
   `a_shoulder_held_off_rest_is_leveled_without_moving_the_arm` passes;
3. `tools/gate/carbon.sh` passes (fmt, offline release build with no
   warnings, all Rust and CLI golden tests, Python stdlib suites).
