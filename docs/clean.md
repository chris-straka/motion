# Clean: fix a rigged GLB's own clips

`motionforge clean --input hero.glb --output out.glb [--clip NAME]
[--suffix _clean] [--no-ground] [--no-lock] [--no-shoulders] [--keep-hold]
[--contact] [--report r.json]`
(`rust/core/src/clean.rs`), or `animate ... --clean` after a retarget.
It fixes, on every clip, the defects `motion check` (`docs/motion-check.md`)
measures where the fix is not a judgment call. Thresholds are motion
check's, scaled by the character's height.

1. **Ground.** A clip whose upright frames (hips at 60%+ of their
   standing height above the feet) nearly all (90%) float, or nearly all
   sink, by a steady amount (the median grounded height within 4 cm of
   the 10th percentile) carries a height offset: the whole clip moves by
   that 10th percentile. Needs a quarter of the clip upright. A jump
   keeps its air (most frames are on the floor); a death is not lifted by
   its lying frames (the feet are no floor reference there).
2. **No foot under the floor.** When both feet are under the floor the
   hips come up by the smaller sink; a foot still under is lifted by leg
   IK with its world rotation kept. Lifts ease in and out over 3 frames.
3. **Plants locked.** Plants that slide more than 2.5 cm: the point that
   is down (heel side or ball) stays where it went down. When the other
   point takes over, the first still holds across that frame (as `motion
check` follows it) and the new one carries on from there. Leg IK,
   eased over 3 frames. Not on a plant that would move the foot more than
   35 cm (a fall or a drag).
   **In-place cycles** (a walk or a jog keyed on the spot; `motion check`
   reads a treadmill under them): a real pelvis speeds up and slows down
   within each step while the stance foot stays put; keyed in place, that
   shows as a stance foot wandering back and forth on the belt, which no
   playback speed can match. The body rides over the feet instead: per
   pair of frames the planted feet's mean step is what the belt should
   have moved them; the belt is the mean of those steps over the cycle
   (so the cycle still ends where it starts) and the hips take the
   difference, smoothed round the loop (at most 8 cm; a cycle with under
   a quarter of its frames supported, or needing more, is left alone).
   Then every plant is locked on that belt, round the loop. The report
   gives the belt (`belt_mps`, at 1.75 m) and the furthest the hips moved
   (`ride_max_cm`).
4. **A shoulder held low** (PLAN item 7; the `ShoulderScore` `motion
   check` reports). Per side, the upper-arm joint's height in the chest
   bone's frame against its rest height there. A side is levelled only on
   its own **same-side, signed** evidence of a sustained drop: that side's
   median past 1.5 cm **below** rest and that same side sits below rest
   past 1.5 cm on more than 80% of the clip's frames. (The check's `fails`
   pools the sides and counts an absolute held share; a pass must not — a
   steady high shoulder on one side never licenses levelling a transient
   dip on the other, and a shoulder that swings across rest is not a droop
   to level.) The clavicle is turned about the chest's lateral axis on
   every frame so the upper-arm joint moves back to rest height by that
   median, and the upper arm is turned back so the arm's own **world
   rotation is unchanged**: only the shoulder joint's height moves. A
   shrug inside a pose keeps its shape (the same height shift on every
   frame). Report: `shoulder_l_cm`, `shoulder_r_cm`, `shoulder_fix_deg`.
   `--no-shoulders` leaves it alone.
   A shoulder held **high** (the library's other-skeleton clips, +4.5..
   +9.8 cm) is left alone: lifting an arm out of a high rest took
   limb-in-body frames up on all 17 cast rigs (9.7 -> 17.4% tune, 14.8 ->
   24.6% held-out) — the same trade item 6 recorded; it is the source's
   rest slope, a source-pose matter. Tried and dropped: re-aiming the arm
   at the clip's wrist with two-bone IK after the shoulder move (limb-in-
   body 47.6% tune, past-limit 60.9%, far worse than keeping the world
   rotation).
5. **Arms out of the body** (`--contact`, off by default): the contact
   pass `animate` runs ([contact.md](contact.md)). Off because on the
   reference clips it jitters and turns wrists past their limits
   ([archive/log.md](archive/log.md)).

6. **A loop's held first pose.** A loop whose second key repeats the
   first on every channel, and whose last key closes it, stands still for
   one key every time round. The first key is dropped (`--keep-hold`
   leaves it; the report gives `hold_dropped_ms`). A clip that does not
   end where it starts, and a pose that never moves, keep their timing.

Twist helpers are re-driven from their drivers. Clips are resampled at
30 fps (as `motion check` and the stylizer sample them).

## Tests with known answers (`core/tests/clean.rs`)

- hips 15 cm up on every frame: the clip comes down exactly 15 cm, no
  frame floats or sinks after;
- hips 4 cm down on every frame: up exactly 4 cm, nothing in the floor;
- a 6 cm dip into the floor on 4 frames of 20: no whole-clip shift, the
  hips come up 6 cm there, frames 4 or more away are untouched;
- a jump (hips 20 cm up on 6 of 20 frames): no shift, still 6 frames
  in the air;
- a foot slid 8 cm through a plant: locked, the plant's slide after is 0;
- the same slide while the heel lifts and the ball takes over: locked
  through the switch, slide after under 1e-6 m (2.9 cm leaked there before
  2026-12-11);
- an in-place walk built on a 1.2 m/s belt whose stance feet wander 2 cm
  back and forth twice a cycle: no plant slides after, the belt read back
  is within 0.02 m/s of 1.2, the hips moved between half and one and a
  half times the wander, the last frame still repeats the first;
- the same walk with no wander: the hips move under 0.1 mm, nothing is
  locked;
- a clip holding a shoulder a steady 20 deg down (the left clavicle turned
  down every frame): the check fails it, `clean` levels it (under 0.5 cm
  left, right untouched, left only), the arm's own world rotation is the
  clip's on every frame to 1e-6, `shoulder_fix_deg` reports the turn; the
  same turn the other way (held high), the same turn for only 4 of 20
  frames (a shrug), a shoulder that swings across rest (low on 14 of 20
  frames, high on the last 6), and a steady high shoulder on one side with
  a transient low on the other (both sides) are all left alone, with the
  check still failing the asymmetric pair;
- a loop keyed 24 a second with its first key repeated: one key shorter,
  the rest moved up; a one-shot, a loop held on one channel only and a
  still pose are untouched (`rig.rs`, `hold_tests`).

## Reference clip suite (2026-11-13)

| measure (sum over the 31 clips) | base  | clean |
| ------------------------------- | ----- | ----- |
| skate cm                        | 344.5 | 188.4 |
| sink cm (deepest per clip)      | 710.6 | 0.0   |
| floating frames                 | 826   | 93    |
| back-and-forth mm               | 37.9  | 39.7  |
| joint-limit frames              | 243   | 245   |

The seven generated locomotion/attack clips come up 98-103 cm (they stood in the
floor to the waist), while adversary and companion takes drop 7-25 cm (they
hovered). 26 s for the 31 clips on an Apple Silicon workstation, most of it
sampling. Iterations and what was dropped: [archive/log.md](archive/log.md).

## The game's cast (2026-12-11)

The game's shared clip library (31 clips) put on 17 of the cast's rigs with
`animate --clean`, before and after the 2026-12-11 changes (the in-place
cycle ride, the lock through a heel-to-ball roll, the IK's natural bend
side, [contact.md](contact.md), and the clavicles left at their own rest
slope, [adapters.md](adapters.md)). Six rigs were looked at while the
changes were made (tune); eleven were only ever scored (held-out). A
twelfth held-out rig, a 13-thousand-vertex body that takes over half an
hour a run, was scored without the clavicle change only; there it moved with the rest
(sliding frames and slide better on 12 of 12). Median of the rigs; in
brackets, rigs better / worse.

| measure (sum or share over the 31 clips) | tune (6)           | held-out (11)        |
| ---------------------------------------- | ------------------ | -------------------- |
| frames in a sliding plant %              | 9.1 -> 3.0 (6/0)   | 11.2 -> 5.3 (11/0)   |
| slide cm                                 | 79.8 -> 45.7 (6/0) | 110.7 -> 76.0 (11/0) |
| frames past a joint limit %              | 24.6 -> 23.2 (6/0) | 24.4 -> 23.3 (10/1)  |
| back-and-forth mm                        | 24.8 -> 16.7 (4/2) | 21.1 -> 16.7 (9/2)   |
| frames with a limb in the body %         | 12.6 -> 8.3 (6/0)  | 15.3 -> 15.3 (4/6)   |
| deepest in the body cm                   | 12.4 -> 12.3 (5/1) | 12.7 -> 14.1 (5/6)   |
| the four in-place cycles: sliding %      | 51.6 -> 11.5 (6/0) | 49.2 -> 11.5 (11/0)  |
| the four in-place cycles: slide cm       | 38.5 -> 9.4 (6/0)  | 35.5 -> 8.4 (11/0)   |

Floating and under-floor frames did not change (2.7% and 3.6%; 0). The
feet's rows are the `clean` changes and are the same with or without the
clavicle change. The limb-in-body rows are the clavicle change, and they
did not carry to the held-out rigs: before it the changes were within 7
frames of 1,462 on every rig; with it the six tune rigs all gain (12.8 ->
8.3%) and the held-out split, four of them losing 2 to 10 points (one 5.7
-> 15.3%). The losses are in the library's 17 clips that were made on
other skeletons, which hold the
clavicles a steady 17-47 deg off the library skeleton's rest, on broad
bodies whose hands are in the torso on every frame before the contact pass,
where the pass stops at its 12 cm wrist limit (one rig's heavy idle: 9 ->
61 of 72 frames). Tried and dropped: taking that steady offset out of the
library first. On six rigs limb-in-body rose on all six (12.9 -> 23.0%,
15.3 -> 19.8%, 6.8 -> 14.0%).
What is left on the cycles is the jog. After the pass its stance feet move
at one speed to the frame, but `motion check` takes the belt as the median
speed of every frame a foot is under 5 cm, and on a jog only about 5 of
those 9 frames are stance: its belt reads 8-10% slower than the stance
(2.88 against 3.21 m/s on the library's own skeleton), so each planted
frame scores a constant 1.05 cm of drift. The measure was not changed.

    python3 tools/bench/cast_bench.py run --rigs RIGS.tsv --clips LIB.glb \
        --out OLD --configs clean --bin <motionforge before e6b7467 (*)>
    python3 tools/bench/cast_bench.py run --rigs RIGS.tsv --clips LIB.glb \
        --out NEW --configs clean --bin <motionforge with the clavicle change>
    python3 tools/bench/cast_bench.py compare OLD NEW
    python3 tools/bench/cast_bench.py compare OLD NEW --clips walk,jog,run,sf_walk

(\*) `e6b7467` is all of the 2026-12-11 `clean`, IK and giant changes in one
commit. Its parent cannot read a clip library that has no skin, so the
old binary is the parent with `e6b7467`'s `rig.rs` change alone.

The hero's own 32 clips through `clean` (sums over the clips, `motion
check`): slide 413.7 -> 47.5 cm, frames with both feet off the floor 946 ->
145, deepest foot under the floor 5.3 -> 0 cm, back-and-forth 4.65 -> 5.04
mm, joint-limit frames 200 -> 201, limb-in-body frames 679 -> 682. Four
loops (idle, walk, jog, run) held their first pose 42 ms. What is left of
the slide is a death (39.5 cm: brought down 9 cm onto the floor, its
collapsing feet now count as plants; a drag over 35 cm is not locked) and
the jog (8.0 cm, as above).

    motionforge clean --input hero.glb --output new.glb --report r.json
    motionforge motion check hero.glb --json > old.json
    motionforge motion check new.glb --json > new.json
    python3 tools/bench/motion_compare.py old=old.json new=new.json

Tried and dropped: sampling `clean` at the clip's own key rate instead of
30 a second (so untouched keys come back as they were). On the hero's
clips it left 22 cm more slide (69.5 against 47.5 cm): plants found at 24
keys a second are not the ones `motion check` finds at 30.

**30 fps out against the hero's 24-keyed clips (PLAN item 5, measured
2026-12-19).** Not a defect: `motion check` samples any clip at 30 fps
whatever its key rate (`--fps` to change; the keys are interpolated), and
the game's own `sample()` resamples a clip onto its 24 fps grid whatever
the clip's rate (`character.rs`: `fps = 24`, `at(f) = f / 24`), seeking by
time. So on a copy of the hero's old 24-key file (31 clips) through today's
`clean`:

- **clip length is preserved exactly** for every clip (`walk` 25 keys at 24
  fps -> 31 keys at 30 fps, both 1.000 s; max duration delta 0 over the 31
  clips), so timing in the game is unchanged;
- **resampling alone changes no `motion check` total**: `clean --no-ground
  --no-lock --keep-hold` leaves the 31 clips' summed skate, float, sink,
  plants, limits, back-and-forth and shoulder medians identical to the
  original (a 30 fps key sits where 24 fps had interpolated one, and
  `motion check` interpolates the same way at its own 30 fps sampling);
  only frame indices inside the peak-frame details shift by a frame or two.
  Comparing `motion check` at `--fps 30` against `--fps 24` on the *same*
  24-key file does move numbers (joint-limit frames 262 -> 206,
  back-and-forth 9.9 -> 91.7 mm), so the measure is 30-fps-based by design;
- real `clean` at 30 fps (ground, lock, in-place ride) drops the file's
  totals from skate 355.8 to 156.2 cm and floating 749 to 31 frames with
  the clip lengths unchanged.

Left alone: at the game's 60 Hz playback a 30 fps clip holds each key for
2 frames instead of the 2.5 a 24 fps grid interpolates, a 4 ms timing
grain difference inside the 16.7 ms frame; both stay on the 24 fps grid
after the game's own resample.
