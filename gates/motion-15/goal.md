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

Fix here: `clean` levels a shoulder the clip holds a steady 2-5 cm **low**
— same-side, signed evidence: that side's own median past 1.5 cm below rest
and that same side below rest past 1.5 cm on more than 80% of the clip's
frames (the check's `fails` pools the sides and counts an absolute share; a
pass must not) — by turning the clavicle about the chest's lateral axis on
every frame, and turning the upper arm back so the arm's own world rotation
(the clip's pose) is unchanged. Only the shoulder joint's height moves.
Report: `shoulder_l_cm`, `shoulder_r_cm`, `shoulder_fix_deg`;
`--no-shoulders` opts out. Known-answer test covers: held low (levelled to
< 0.5 cm, arm world rotation 1e-6), held high (alone), a shrug (4 of 20
frames; alone), a shoulder swinging across rest (low on 14 of 20; alone),
and the asymmetric pair in both directions (steady high one side, transient
low the other; both left alone though the check fails the clip).

Why low only (cast bench, `cast_bench.py compare`, config clean, 17 rigs):
on the shared library the failing clips are all held *high* by the
source's other-skeleton clavicle (+4.5..+9.8 cm); levelling those took
limb-in-body frames up on 17 of 17 rigs (9.7 -> 17.4% tune, 14.8 -> 24.6%
held-out) — the same trade item 6 recorded for the clavicle rest change —
and `worst shoulder median` went 7.2 -> 1.5 cm tune with no other measure
improving. Tried and dropped: re-aiming the arm at the clip's wrist with
two-bone IK after the shoulder move (limb-in-body 9.7 -> 47.6% tune,
past-limit frames 22.5 -> 60.9%, all 6 tune rigs worse). The high-held
library clips are a source-pose matter. On the shared library the pass
changes nothing (`cast_bench.py compare`, tune 6 rigs: 0/0 on every row,
limb-in-body 9.7 -> 9.7%), so the bench's clean config stays at the old
baseline.

Measured on the hero (`clean`, before -> after, `motion check` sums):
shoulder fails 7 -> 2, worst shoulder median 4.0 -> 3.3 cm, through-body
mesh frames 682 -> 681, skate 47.5 -> 48.1 cm, float 145 -> 145, sink
0 -> 0, joint-limit frames 201 -> 201, back-and-forth 9.7 -> 9.8 mm.
Six clips have a side levelled (`enemy-death` 17 deg, `enemy-hit` 13,
`attack_2` 9, `death` 13.4, `hit` 9.1, `land` 8.2); five of the seven
failing clips now pass, and two still fail and are **excluded with their
numbers**: `death` L −2.0 cm median (63.8% of frames below −1.5 cm; it is
−2..−3 cm for the first 30 of 47 frames and rises to +4 cm at the end; R
was levelled), and `quirin-death` R −3.3 cm (76.7%; L −1.8 cm, 60.0%) —
shoulders that sit low most of the clip but swing across rest, not a
sustained signed drop.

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
