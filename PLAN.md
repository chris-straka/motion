# motionforge — build plan

Goal: make game animation for stylized action games (Bevy/Rust) fast for
one person. Designed around Rigify-compatible humanoid skeletons (presets
`biped_hero` and `quadruped_stalker`) and arbitrary multi-limbed creatures.
Full doc map: [docs/README.md](docs/README.md).

## What it does (three features, in build order)

1. **Retarget assist**: one click from a Mixamo FBX, Cascadeur export,
   or video-to-motion clip onto the `gamerig` rig, saved as a Blender
   action and exported as a game GLB. Checks bone mapping, foot contacts
   (no sliding), and root motion.
2. **Motion stylizer**: realistic clip in, snappy game motion out. Find
   extreme poses, drop in-betweens (key reduction), push extremes away
   from neutral per bone chain (exaggeration factor), retime with holds
   and snappy easing, add anticipation and overshoot. Output editable
   keyframes. Pure curve math; no training.
3. **AutoPose (ML, the Cascadeur-like part)**: the animator moves a few
   joints (hands, feet, hips, head); a small trained model predicts the
   rest of the body in a natural pose. Used while keyframing in
   Blender.

4. **Physics pass (no ML, Cascadeur's other half)**: make keyed motion
   physically believable: center-of-mass check against the support
   feet (balance), ballistic arcs for jumps and airborne frames, momentum
   carried through turns and hits. Shows the error as an overlay and
   offers a one-click fix that adjusts the root/hips curves. Optimization
   math, runs fine on a Mac mini; build after the stylizer.

## Architecture

- Blender extension (GPL-3.0-or-later) for the UI and Blender I/O, using Blender 4.4+/5.3 Slotted Actions (`action.slots`, `anim_utils.action_get_channelbag_for_slot`, `channelbag.fcurves`, and canonical `hero`/`weapon`/`shield`/`helper` multi-slot GLB round-trips in `blender/motionforge/slotted.py` and `clip_io.py`).
- Core math + model inference in a Rust CLI or library (MIT), communicating via
  subprocess over JSON/GLB files for determinism.
- Training in Python (PyTorch, local on an Apple M4, 16 GB). Exported
  model (ONNX or a small custom format) runs on CPU in the Rust core.

## AutoPose details

- Input: positions (and optionally rotations) of 3-6 "effector" joints
  plus the character's bone lengths. Output: rotations for every
  deform bone of the `gamerig` rig.
- Model: start small (MLP); a small transformer only if the MLP fails
  the gate. Train with random effector subsets so any combination works.
- Data, licensing is the hard constraint: commercial-safe only.
  - OK: the CMU Graphics Lab motion capture database (free for any use,
    per its site — verify at build time), the owner's own animations
    and recordings.
  - BLOCKED: AMASS / SMPL-based data (non-commercial), anything under a
    research-only license. Mixamo: allowed in games, but check its terms
    before training on it; default exclude.
  - Retarget all data onto the `gamerig` skeleton first (feature 1).
- Gates: on held-out clips, predicted joint positions within a set
  error, no joint-limit violations, no foot penetration; runs under
  10 ms per pose on CPU.

## Phases

| Phase | Builds                                                                                                               | Gate                                                                              |
| ----- | -------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------- |
| P0    | Repo scaffold (Rust workspace, Blender extension, AGENTS.md: no game assets committed, determinism, licensing rules) | builds, CLI `--help`                                                              |
| P1    | Retarget assist                                                                                                      | a Mixamo clip plays on the `biped_hero` rig in the Bevy game with no foot sliding |
| P2    | Motion stylizer                                                                                                      | owner prefers the stylized version of 3 test clips                                |
| P3    | Data pipeline for AutoPose (licensed sources only, retargeted)                                                       | dataset manifest with source + license per clip                                   |
| P4    | AutoPose training + Rust inference + Blender tool                                                                    | gates above; owner keyframes one attack faster than without it                    |

## genforge adapters (built 2026-10-05)

genforge's `gen character` chain needs three local stages from this
repo: `standardize` (rename/reparent a Tripo or other rig onto the standard
humanoid skeleton so every character shares clips), `animate`
(retarget clip GLBs onto the character) and `pose-test` (range-of-motion
sheet for the owner's approval). Built as GLB commands in the Rust core
plus `motionforge adapter <stage> IN OUT RESULT.json`, the same
contract as `meshweights`'s (formerly `weightforge`) adapter. Spec, mapping rules, limits and
numbers: `docs/adapters.md`. Gate: fixture tests in every naming style,
a real game rig through all three, and a genforge rehearsal run end to
end (genforge `docs/phase-7.md`).

## Creature motion (built 2026-10-29)

AI video of our own creature in, an animation on its own skeleton out,
for bodies with no mocap (four legs, wings, tails, rock people, a
centaur): CanItCode's method, built here since his tool is unreleased.
Spec, formats, limits and numbers: `docs/creature.md` and
`docs/measurements.md` ("Creature motion").

- Rust core `motion_core::creature` + CLI `creature-profile | -poses |
-motion | -project | -solve | -compare`: a creature profile from a
  skintokens rig (rig checks pick the best of several tries), two fixed
  known cameras, random poses within the joint limits, the exam motion,
  two-view consistency check + triangulation + solve with limits,
  smoothing and planted feet, bone-by-bone scoring, and the rig GLB
  with the animation. Byte-deterministic, goldens pinned.
- `python/creature/`: Blender renderer (`render.py`: training poses with motion
  blur and random light, the exam film, the video model's start frame; per-view
  resolution and Blender 5.3 Slotted Actions compatible), a per-creature
  DINOv2-small joint finder (`finder.py`, `train.py`, Apache-2.0, trained on an
  8 GB GPU), the composite/frames detector (`detect.py`, `--layout side-by-side|top-bottom`),
  and the exam driver (`exam.py`, `$MOTIONFORGE_BIN` lookup and optional
  `--align-views` / `--align-time`).
- Gate: `python/creature/exam.py --check tests/fixtures/creature/exam_baseline.json`
  for every change; a change that makes any creature's exam worse is
  out. `cargo test` holds the deterministic half and
  `python/tests/test_creature_tracker.py` verifies tracker layout, binary
  resolution, and two-camera correspondence/alignment end-to-end.
- Video source: pluggable. Paid models (Seedance, Kling, MiniMax) wait
  for the release batch; the free open-weights try (Wan 2.2 TI2V-5B,
  Apache-2.0) is recorded in the measurements with its verdict.
- Test creatures are free stand-ins (SDXL reference -> TripoSG, MIT;
  never Hunyuan): a wolf (quadruped) and a rock golem (biped). Their
  meshes, rigs, renders and weights stay out of the repo (`data/`,
  `models/`); only the procedural fixture biped's profile is committed.

## Rules

- No game assets or licensed mocap committed; manifests only.
- Every claim in docs has a measured number and the command behind it.
- Ask the owner before loosening any gate.

## Pipeline review and work items

motion (repo motionforge, command motionforge)

Copies mocap onto our rigs, cleans and checks clips, authors sword attacks and makes creature gaits; today it is step 3 of the character route (`tools/tripo_rig.py`: standardize, sockets, clips) and the clip maker of the creature route.

### Status on today's cast (2026-12-11)

The review below is the 2026-11-18 wording; every item in it except motion-5
and the round-trip gate of motion-10 landed on 2026-11-19
(`docs/archive/log.md`). This section is what holds today.

**What the game plays.** 81 rig files on the game's main branch today
(counted from each file's skin joints): 45 on the standard humanoid and 36
creatures with their own skeletons. Of the 45, 34 have five fingers a hand
(30 finger joints; 56 joints, one rig 58) and 11 have no finger joints at
all (26 joints, one rig 22): on those the hand is one bone, and the game's
fist does nothing. None has the three-segment hand. Every one of the 45 has
upper-arm and thigh twist helpers and no forearm helper. One character (the
hero) carries its own 32 clips; every other humanoid plays the shared
31-clip library, copied onto it at run time by joint name (world rotations,
clavicles left at their own rest, no foot pin, no contact pass). The sword
hand is closed at run time by the game from its own grip data, not by the
clips.

A check of the same 45 rigs by another tool the same day (not part of this
repo) found, besides the 11 hands that cannot close: twist-helper weights
on one side only on 16 rigs, and left and right limb bones 9-23% apart in
length on 3. Those are faults of the rigs, not of the clips; nothing here
corrects them, and the IK solves each limb with its own lengths.

**Verdict per item.**

| item                                       | state                                             | does it apply to today's rigs?                                                                                                                                                                                                                                                                                                                                                       |
| ------------------------------------------ | ------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| motion-1 skin grip measure                 | landed 2026-11-19 (`153822d`)                     | The measure stands. Its case does not: no rig has the three-segment hand, and the game closes the hand itself, so a clip's grip score reads the clip's relaxed fingers (the hero's clips: 0.07-0.18, curl 3-6 deg), not what is on screen. Not a failure to fix in clips. The 11 rigs with no finger joints cannot grip whatever the clip does: that needs finger joints in the rig. |
| motion-2 two red tests                     | landed (`6d1d261`), nothing loosened              | Done. CI on main is green (run 48501900326 on `d0740bc`, and on `e6b7467` with the 2026-12-11 changes); the one red run before it (48479156413) was a package mirror failing in the Blender job.                                                                                                                                                                                     |
| motion-3 guarded gate                      | landed (`015c9de`)                                | Applies as is.                                                                                                                                                                                                                                                                                                                                                                       |
| motion-4 three-segment hand on the hilt    | landed (`b296634`)                                | Obsolete for the cast: no such rig is played (a hand has five fingers or no finger joints). Kept in the code for any rig that has one.                                                                                                                                                                                                                                               |
| motion-5 new copies into the game          | done 2026-12-11 on a game branch, not on its main | Applies, changed: the two rigs it names are gone. The hero's 32 clips and the shared library went through today's `clean`; the owner judges the film. Numbers below.                                                                                                                                                                                                                 |
| motion-6 forearm roll                      | landed (`335da4b`), 80 deg                        | Applies to all 45 humanoids: none has a forearm twist helper.                                                                                                                                                                                                                                                                                                                        |
| motion-7 giant pass                        | landed (`42f6a74`)                                | Applies. Checked on the hero's clips at k=4 (below); one defect fixed (an in-place walk slid 45.8 cm under the default timing).                                                                                                                                                                                                                                                      |
| motion-8 pro bench held-out                | landed (`b2270cd`, `3cf2c1e`)                     | Applies as is. The cast bench (`tools/bench/cast_bench.py`) is the same idea on the game's own rigs.                                                                                                                                                                                                                                                                                 |
| motion-9 creatures that aren't four-legged | landed (`8add1aa`) + measured 2026-12-19: 22 of 25 non-four-legged get clips; 3 fixed | Applies (36 creature skeletons in the game; 38 creature rigs present here, 13 four-legged). Measured on them: before the fix 18 of the 25 non-four-legged bodies got a `walk` (`creature-clips` refused 7: 3 two-legged with a stray floor limb, 3 legless with a one-bone stub the profile took for a foot, 1 many-limbed). `walk_stride` now walks on one mirror pair when at most one other limb touches the floor (2-legged knucklers), drops one-bone stubs (legless takes the wave) and leaves real quadrupeds (two floor pairs) refused: **22 of 25** get clips, all 22 pass the creature exam (`creature_gates.py`: idle/walk and attack), quadrupeds unchanged (1 of 13, `furrow_beast`, already so). Still refused: `upriver_rooted` (2 legs + 2 arms all on the floor), `thread_crawler` (4 floor limbs, two per pair), `councillor_c` (a neck chain read as the one leg). |
| motion-10 video in, scored clip out        | landed 2026-12-19: round-trip gate passes         | Applies, and it is where today's worst clips came from: the hero's ten video-made clips were put on with `animate --no-pin --no-contact` and slid 36-51 cm on the attacks. Through `clean` they slide 0. The route should end in `animate` and `clean`. Round trip on the UAL mannequin (`tools/bench/video_roundtrip.py`, gate `gates/motion-10/gate.sh`): pose 13.3 deg (<= 15), plants IoU 0.778 (>= 0.75); GEM-X hovers the feet up to 4.8 cm, so the extracted motion is grounded before `animate --clean`. |
| motion-11 video-model terms                | landed (`fe72a84`)                                | Applies as is.                                                                                                                                                                                                                                                                                                                                                                       |
| motion-12 code health                      | landed (`ee69089`)                                | Applies as is.                                                                                                                                                                                                                                                                                                                                                                       |
| motion-13 docs that agree                  | landed (`8413c42`, `f146ea6`)                     | This section replaces the stale parts of the review.                                                                                                                                                                                                                                                                                                                                 |

**What fails on today's rigs, measured** (`tools/bench/cast_bench.py`, the
library's 31 clips on 17 cast rigs: 6 tune, 11 held-out; median of rigs, tune
/ held-out; `docs/clean.md` has the commands; 15 of the bench's 18 rig files
are the ones on the game's main today, 3 are other versions of the same
characters):

| how the clips get onto the rig        | sliding-plant frames % | floating frames % | deepest sink cm | limb in body % |
| ------------------------------------- | ---------------------- | ----------------- | --------------- | -------------- |
| plain copy (what the game does today) | 27.1 / 27.1            | 49.7 / 51.1       | 38.0 / 40.5     | 69.2 / 66.9    |
| `animate`                             | 26.9 / 26.5            | 49.7 / 51.1       | 38.0 / 40.5     | 12.3 / 14.6    |
| `animate --clean`, before 2026-12-11  | 9.1 / 11.2             | 2.7 / 3.6         | 0 / 0           | 12.6 / 15.3    |
| `animate --clean`, now                | 3.0 / 5.3              | 2.7 / 3.6         | 0 / 0           | 8.3 / 15.3     |

Half the library's frames float and its deaths and dodges sink to the knee,
on every rig: the library itself carries height offsets. Under the plain
copy two frames in three have an arm or the blade in the body. Neither is
a rig matter; both are what `clean` and the contact pass are for.

**Fixed 2026-12-11** (tests with known answers; held-out rigs moved with
the tuning rigs, `docs/clean.md`):

- In-place cycles: the body rides over its planted feet and every plant
  holds on one belt. Walk and heavy walk on the hero: 12.1 and 15.4 cm of
  slide to 0.
- A locked plant holds through a heel-to-ball roll (2.9 cm leaked per switch).
- The IK bends a near-straight limb the natural way (elbows 34-44 deg
  backward on the cast's sword cuts; third-worst clip past its limits
  52.5 -> 32.4 deg on the held-out rigs).
- A loop's held first pose is dropped: the hero's idle, walk, jog and run
  each stood still 42 ms every time round.
- A clip library (no skin) is a clip source for `animate`, `motion check`
  and `clean`.
- Giant pass: an in-place cycle takes the plain slow-down.
- `animate` leaves the clavicles at their own rest slope, as the game's
  run-time copy already does (found by a rig check of the cast the same
  day). Turned to the source's slope, the 14 library clips that never move
  a clavicle held both shoulders low for their whole length: a median 4.8
  cm on the tune rigs and 2.4 cm on the held-out (7.7 cm at worst, at 1.75
  m), now 0.1 cm. Pictures in game light agree (slumped against level). Its
  cost: limb-in-body frames fall on all six tune rigs (12.8 -> 8.3%) but
  rise on 6 of 11 held-out (median 14.8 -> 15.3%, one rig 5.7 -> 15.3%).
  The losses are in the 17 library clips made on other skeletons (clavicles
  a steady 17-47 deg off the library skeleton's rest) on broad bodies, where
  the contact pass stops at its 12 cm wrist limit. Taking that offset out of
  the library made it worse on six of six rigs tried (`docs/clean.md`).

**motion-5, on the game branch.** The hero's 32 clips (`motion check`, sums
over the clips, old -> new): slide 413.7 -> 47.5 cm, frames with both feet
off the floor 946 -> 145, deepest foot under the floor 5.3 -> 0 cm,
back-and-forth 4.65 -> 5.04 mm, joint-limit frames 200 -> 201, limb-in-body
frames 679 -> 682 (no contact pass: `clean --contact` takes those to 55 but
moves arms, which is the owner's call). The library, cleaned on its own
skeleton and copied plainly onto the 17 rigs: floating 49.7 / 51.1% -> 1.9 /
2.7%, deepest sink 38.0 / 40.5 -> 1.3 / 1.8 cm; slide does not fall (312 /
316 -> 373 / 346 cm: the feet now reach the floor and count as plants, and a
plain copy onto other proportions slides them). Only `animate --clean` per
character takes the slide out.

**motion-7 on today's rig.** The hero's 32 cleaned clips at k=4: all 32
exactly twice as long, 2 m -> 8 m tall, root travel x4 (0.135 -> 0.538 m,
0.344 -> 1.374 m), the same number of plants on 28 of 32. Left: a dodge
roll with no plants at 1x scores 6 plants and 80 cm of slide at k=4, because
`motion check`'s plant speed (0.75 m/s at 1.75 m) is not Froude-scaled; the
foot paths are the same.

    motionforge giant --input hero_clean.glb --output giant.glb --scale 4
    motionforge motion check giant.glb --no-through --json

**Open, for the owner.**

1. Should every character get its own baked clips (`animate --clean`,
   about 0.7 MB each) instead of the run-time copy? It is the only route
   that takes the slide and the limbs out of the body per character.
2. `motion check`'s treadmill belt is a median over every low frame, which
   reads 8-10% slow on a jog and scores still feet as drifting
   (`docs/clean.md`). Changing it changes a gate.
3. Two library clips are bad at the source, on every rig and in the plain
   copy too: a twirl with elbows 119 deg past straight and a death with a
   knee 169 deg past. They need new source clips, not a fix here.
4. `clean --contact` on the hero (limb-in-body 682 -> 55 frames,
   back-and-forth 5.04 -> 7.09 mm): take it or not, by eye.
5. `clean` writes clips at 30 a second; the hero's were keyed at 24.
   **Answered 2026-12-19 (measured, `docs/clean.md`): no change needed.**
   Clip length is preserved exactly (max duration delta 0 over 31 clips),
   resampling alone moves no summed `motion check` number, and the game's
   own `sample()` resamples onto its 24 fps grid anyway. See item 5's
   measurement in `docs/clean.md`.
6. Clavicles at their own rest slope: level shoulders on every rig, against
   more frames with a hand in the torso on some broad bodies in the 17
   clips made on other skeletons (above). By eye, in game light; going
   back is one early return in `animate.rs` (`rest_alignment`).
7. The hero's own file holds a shoulder a steady 2-5 cm off its rest in 14
   of its 32 clips (the clips made for other characters and the ten made
   from video; one hit clip 3.3 cm low on both sides throughout). `clean`
   does not touch clavicles. Poses, or what is left of the fault in 6?
   **Measured and fixed 2026-12-19 (`clean` §4, `gates/motion-15/gate.sh`):**
   on the current 32-clip file 12 clips are >=2 cm off and 7 fail (4
   video-made, 3 library); the video clips' GEM-X SOMA sources hold the
   same 0.6-3.5 cm low (within 0.2 cm), and the library's own skeleton
   holds the 17 other-skeleton clips +4.5..+9.8 cm high (source pose, not
   item 6: re-baking with today's `animate` gives 17 fails). `clean` now
   levels a shoulder held low on same-side signed evidence (its own median
   below rest past 1.5 cm and that side below it on > 80% of frames) by
   turning the clavicle about the chest's lateral axis with the arm's world
   rotation kept: fails 7 -> 2 (five of seven fixed; the two excluded with
   their numbers: `death` L −2.0 cm at 63.8%, `quirin-death` R −3.3 cm at
   76.7% — both swing across rest), through-body 682 -> 681, everything
   else unchanged.
8. `motion check` has no shoulder measure (joint height in the chest's
   frame against rest, steady over a clip). Adding one adds a gate.
   **Landed 2026-12-19 (`ShoulderScore`, `gates/motion-14/gate.sh`):**
   median offset each side, worst frame, steady share (`> 1.5 cm` off rest
   on both median and `> 80%` of frames fails). On the hero's old 24-key
   file it fails 17 of 31 clips (medians to 8.7 cm low); on the 30 fps
   32-clip 30 fps file, 7 of 32 (max 4.0 cm).
9. The 11 rigs with no finger joints cannot close a hand. Finger joints
   are a rig matter (the rig route), not a clip one.

### Works today?

- The game’s 19 humanoid clips are Quaternius UAL clips retargeted by it (`_tools/asset-pipeline.md:497-520`); `bevy/src/skeleton.rs` and `bevy/src/clip_retarget.rs` follow its standard humanoid. The game still plays the old copies: pinned hips, the old hold, no finger bones (`<game>/docs/projects.md:400-404`).
- Tests: 223 Rust tests; 221 pass, 2 fail on purpose since a85c700 (`docs/log.md:632-640`). GitHub CI runs (public repo) and is red on main (run 44255259297, 2026-11-18). Python: `tools/tests` (4 files), `python/tests` (2), Blender smoke `blender/tests` (3).
- Last benchmark runs: grip and readability on the three-segment rig and the five-finger rig, fleet job `y45x3xbz`, 2026-11-18. Pro bench (84 CC0 UAL clips), fleet job `5je56jqj` on f, 2026-11-13; its stage table and the five `stylize` clips per clip are in `docs/pro-bench.md` ("The run with both fixes"). `stylize` re-run 2026-12-20 (commit `169272b`): 2 of 5 pass; with the contact guard (kept) 3 of 5.
- Remote is right again (`origin` = `chris-straka/motion`, renamed on GitHub 2026-11-18; fleet's `hosts/repos.txt:109` maps the folder).
- A separate session is writing the creature route command (`docs/creature-route.md`, commit 6567950). Not planned here.

### Its benchmark

- `motion check --camera game`: readability and grip at the game camera (`rust/core/src/readcam.rs`, `docs/motion-check.md`). Calibrated against blind same-frame judges on 2026-11-15. The judge called the grip pair the wrong way at game-camera distance (`docs/log.md:577-580`), so the grip part has no blind backing at the distance that matters.
- Pro bench (`tools/bench/pro_bench.py`): per stage, our copy against the professional clip on its own mannequin. It checks plants, hold, skate, sink, float, through-body, limits, rough, timing and pose. It can fail: on the first run, before two fixes, the hero rig passed raw 6 of 84, clean 35 of 84, stylize 0 of 5 (`docs/pro-bench.md:134-140`).
- Rival: the pros' own clip on the pros' own body; for retarget, Make-It-Animatable (`docs/rig-rivals.md`).
- Trust: partly. UAL is both the benchmark and the game’s clip source, so there is no held-out set. Mixamo clips may be used as a benchmark (never training) and are not used. The grip number depends on where the palm is taken to be, and that is a bone ratio, not the mesh: solver 0.55 along hand->finger root (`attack/grip.rs:47`), measure 1.0 (`readcam.rs:605`). Neither has been checked by eye at the hand camera.
- Missing: a grip measure read from the hand's skin, judged blind with planted bad cases; a held-out clip set.

### Where it falls short

- The three-segment rig's sword grip: 0.345, the handle 9.1 cm from the finger root, curl 26 deg; overall sweep/cleave/backcut/thrust 0.345/0.345/0.345/0.172. The five-finger rig scores 0.966 (`docs/log.md:623-631`; fleet `y45x3xbz` per-rig grip reports). The first rig has a 3-segment hand (`Finger1..3_R`, from the rigger's hand segments) and no fingers.
- Keypose clips on the three-segment rig (left cut) read 0.074 with grip 0 (the same job's log).
- `FOREARM_ROLL_DEG` went from 80 to 105 for every rig (`attack/mod.rs:79`). Nothing measures forearm candy-wrapping on rigs without twist bones.
- Stylize on the pro bench: 1 of 5 attack clips in `5je56jqj` (the exaggeration adds the through-body and elbow-limit frames, mostly on the forearm); after the contact guard (kept 2026-12-20) 3 of 5, the two sword combos still fail (float, rough; sink, rough) (`docs/pro-bench.md`, "Stylize on the five attack clips").
- Creatures: clips only for clean four-legged bodies; `gait::parts` refuses the rest. On 34 owner creatures, 13 got clips (`docs/creature-route.md:77-94`). Any body gets an idle from `creature-clips --clips idle`; an arm named in the creature rig or the standard humanoid gets a reach from `creature-reach` (`docs/creature.md`).
- Video to creature motion: Wan 2.2 barely moves the wolf (3.6 deg); a Seedance wolf fails the two-view check (ratio 1.14 vs 0.5) (`docs/creature.md`).

### Code health

1. Two failing tests, CI red: `rust/core/tests/attack.rs` `single_finger_chain_places_palm_socket_and_curls_round_the_handle` (miss 3.6e-8 m vs 1e-9: the damped wrist pass no longer lands exactly) and `rust/core/tests/readcam.rs` `distal_mitten_places_socket_in_palm_pocket_and_rejects_fingertip_socket` (checks the measure against the solver's own point).
2. The "distal mitten" test `palm_len > 2.0 * finger_len` is written three times (`attack/grip.rs:275`, `:371`; `readcam.rs:925-928`). Its threshold moved from 2.2 to 2.0 in 5012a0d with no reason given. A rig is a mitten or not by a bone ratio, not by its mesh.
3. `Solver::place_hand` keeps growing: a 4-pass loop, then a 17-iteration damped loop with magic numbers `0.965`, `max_wrist + 2.0` and slerp 0.5 (`attack/mod.rs:748-751`). No test pins the elbow/wrist 2-cycle it was added for.
4. Paths and hosts: `tools/tripo_rig.py:154` falls back to `../weightforge/...` (renamed to `meshweights`); `:151` tries the Mac Blender before `PATH`. `tools/bench/pro_fleet.sh:7` and `docs/pro-bench.md:28` tell agents to `fleet run --on f`, against the fleet rule. (The route session may fix `tripo_rig.py`; check before doing it twice.)
5. Smaller: 11 `partial_cmp(..).unwrap()` sorts panic on a NaN from a bad GLB (`stylize.rs:167`, `retarget.rs:211`, `clean.rs:241`, `readcam.rs:691`, `motioncheck.rs:1340`, `glb_cmds.rs:1000` and others). `contact.rs:1242` special-cases `DEF-forearm_twist` beside the helper table. `helpers.rs:64-84` re-maps the rig on every frame for unstandardized rigs. Stale docs: `TODO.md` is "as of 2026-10-03"; `AGENTS.md` describes CI as a gate while it is red.

### Other uses

- The stylised game (turn-based with timed inputs): attacks need exact hit frames and cancel windows as data in the GLB, not only the motion. Stylish spins and poses need squash-and-stretch (scale keys) and held poses. The cast has big heads and short limbs, which the retarget and contact pass have never met. Non-humanoid companions need different skeletons.
- A giant-scale gait: a giant that walks forever. A gait at huge scale, with Froude timing for humanoids, not only creatures (`creature/gait.rs:475-492` has it for creatures).
- The game’s railway giant (`<game>/design/enemies.md:91`) hangs upside down with its waist in a bridge. Its attacks are arms only: tear a hand free, swing, slam the ice. The final battle's giant reapers swing "in slow motion".
- Giant attacks from AI-generated video, what our code would need:
  1. A video intake. A pose model whose code and weights allow commercial use: GEM-X (Apache-2.0 code, NVIDIA Open Model weights, SOMA 77 joints) on f's GPU through fleet, or Uthana's paid service. Anything SMPL-based (WHAM, GVHMR, 4D-Humans) is out.
  2. SOMA to our humanoid: already done (`docs/adapters.md:72-75`).
  3. Denoise and plant: `clean` exists. Fast swings blur, so the frames around the hit need filling from key poses (`keypose/fit.rs`).
  4. A giant pass: time stretched by sqrt(scale), root travel by scale, longer anticipation, an impact settle, hit stop. Any source needs this.
  5. A body mask for partial bodies: pelvis pinned to the bridge, upside down, arms only.
  6. Licence: Google's terms for Veo/Omni output in a paid game are not confirmed, and they bar using the output to build ML models. Seedance, Kling and MiniMax terms are not in `docs/licensing.md`. A third party reports 1-2 cm of foot slide per step on generated video; nothing is reported on fighting moves.
  - Worth it? Not as the first path. The human attacks already come from UAL/Mixamo mocap, Kimodo and key poses. A giant's weight is a timing problem (item 4 above), and video doesn't solve it. The railway giant is arms only, upside down, which a filmed person can't act and key poses can. Build the giant pass first (motion-7). Build a "video in, scored clip out" intake on GEM-X, fed by the owner's own filmed moves (motion-10). Let generated video in only after the terms are read (motion-11). Generated video pays off most for non-human bodies, where MoCapAnything V2 (MIT) is the lead. (Updated 2026-12-09 (owner): Google Flow -> GEM-X (`assetgen` `gen motion video`, built & verified on `f` 2026-11-28, job `4zamccj6`) is now active for bespoke humanoid acting/animations as well as beasts; `docs/licensing.md` video-model rows are in place.)

### Work items

State and relevance of each item: the table in "Status on today's cast"
above. The wording below is the 2026-11-18 review's.

- **motion-1 Grip measure read from the hand's skin, judged blind.** Why: whether the three-segment rig's hand is 9.1 cm short depends on a bone ratio nobody has checked by eye. Measure how much of the handle's circumference sits within reach of palm and finger skin (skinned vertices of hand and finger bones), plus handle-to-palm-surface distance. Calibrate it with `gk blind make` at the hand camera and the game camera, with planted cases (open hand, fingertip socket, handle 10 cm off) and a can't-tell control. Gate missing: write `tools/bench/grip_gate.sh` first (from fleet job y45x3xbz's script: the three-segment rig, the five-finger rig and the planted rigs). Pass: every planted case < 0.3, the five-finger rig >= 0.9, blind judge agrees on at least 4 of 5 pairs, controls answered can't-tell. Who: Opus. Needs: none.
- **motion-2 The two red tests made honest.** Why: CI is red on main, so every later change lands on red. Add an exact final wrist step after the damped pass, or prove 3.6e-8 m is the solver's real floor. Rewrite the mitten test against motion-1's measure. Gate: `fleet run --snapshot --cores 4 -- sh -c 'cd rust && cargo fmt --all --check && cargo test --locked --release'` passes 223 of 223, and the GitHub `ci` run on the push is green. No tolerance loosened. Who: Opus. Needs: motion-1 for the second test.
- **motion-3 A gate for Carbon.** Why: Carbon may only take items under a gate it can't edit. `tools/gate/carbon.sh` runs fmt, the full suite and the CLI goldens. It fails if the diff touches `rust/core/tests/`, `rust/cli/tests/`, `tests/fixtures/`, `readcam.rs`, `motioncheck.rs`, `tools/bench/` or `tools/gate/`. Gate: the script fails on a planted diff in each guarded path and passes on a clean tree. Who: Opus. Needs: motion-2.
- **motion-4 Close the three-segment rig's hand on the hilt.** Why: two motion tests and every sword clip fail on it. Move the solver's palm point and curl so the handle sits in the hand as motion-1 measures it. The measure must not change. Gate: `tools/bench/grip_gate.sh`: grip on the three-segment rig >= 0.9 on all four presets, the five-finger rig within 0.02 of 0.966, `git diff` empty on the measure. Who: Opus. Needs: motion-1, motion-2.
- **motion-5 The new copies into the game.** Why: the game still plays the old copies (pinned hips, old hold, no fingers). Re-export the three-segment rig's and the five-finger rig's clips with today's animate, clean and contact pass. Film old against new with `tools/bench/phone_clip.py` at the game camera. Gate: in a game worktree, `gk check --boot <level>` green; `motionforge motion check` per clip no worse than the old copy on skate, through-body and grip. The owner judges the feel from the clip. Who: Opus, then owner. Needs: motion-4.
- **motion-6 Forearm roll 105 deg measured.** Why: widened for every rig with no measure; it may candy-wrap forearms without twist bones. Gate missing: write a forearm-wrap check (meshweights' tears on the forearm band over the attack clips, on one rig without twist bones) plus a blind pair at 80 against 105. Pass: no more forearm tears than at 80, or put 80 back. Who: Opus. Needs: none.
- **motion-7 Giant pass.** Why: the railway giant, the slow-motion reapers and Giant's Dusk all need weight that a plain slow-down doesn't give. `motionforge giant --scale k`: time by sqrt(k), root by k, anticipation and settle, hit-stop and cancel-window events in the GLB extras, and a body mask (pinned pelvis, arms only). Gate missing: known-answer tests first (k=4 runs twice as long, root travel x4, plants kept, contacts unchanged) and a blind pair against a plain slow-down at the game camera. Who: Opus. Needs: none.
- **motion-8 Pro bench with a held-out set.** Why: UAL is both the source and the benchmark. Add Mixamo clips (benchmark use is allowed) as held-out, rerun, and write the 5je56jqj and new tables into `docs/pro-bench.md` with job ids. Gate: `python3 tools/bench/pro_bench.py run` and `report` through fleet (no machine named), with the report committed. Pass: both sets have numbers, and a planted bad clip fails. Who: Opus. Needs: none.
- **motion-9 Clips for creatures that aren't four-legged.** Why: bipeds, hunched long-armed bodies, winged and legless bodies stand still in the game. Start with two-legged monsters, then legless (a body wave). Gate missing: write fixture tests per body plan (plants, skate <= 2.5 cm, the creature exam `python/creature/exam.py --check`) before the code. Who: Opus; Carbon once the fixtures are frozen. Needs: none. Coordinate with the creature route session.
- **motion-10 Video in, scored clip out.** Why: the owner's own filmed moves become clips with no licence question. GEM-X on f (`fleet run --gpu`), SOMA adapter, clean, motion check. Gate: `gates/motion-10/gate.sh` (`tools/bench/video_roundtrip.py` + `roundtrip_gate.sh`): render a UAL clip on the mannequin to video, extract it with GEM-X, ground the hovering feet, retarget with `animate --clean`, and score it against the source with pro-bench's pose and plants checks. Pass: mean pose error <= 15 deg, plants IoU >= 0.75. Landed 2026-12-19: `Walk_Loop` pose 13.3 deg, plants IoU 0.778. Who: Fable (design and GEM-X licence read), then Opus. Needs: motion-8. [GEM-X intake built in assetgen as gen motion video (2026-11-28, job 4zamccj6); round-trip gate landed 2026-12-19]
- **motion-11 Video-model terms in `docs/licensing.md`.** Why: no generated clip may become shipped motion before its terms are read. Veo/Omni, Seedance, Kling and MiniMax each get a row with the URL, the date and the verdict. Gate: `python3 tools/manifest.py --check data/manifest.json` rejects a clip whose source has no row (add that check). Who: Fable. Needs: none.
- **motion-12 Code-health sweep.** Why: Code health items 2 to 5. One mitten predicate inside `attack/grip.rs` (the measure keeps its own); `total_cmp` for the 11 sorts; `contact.rs:1242` through the helper table; cache `map_rig` in `helpers.rs`; drop `--on f` from `pro_fleet.sh` and `pro-bench.md`. Gate: `tools/gate/carbon.sh` passes, and the CLI goldens are byte-identical. Who: Carbon. Needs: motion-3.
- **motion-13 Docs that agree.** Why: `docs/log.md`, `docs/attack.md`, `docs/motion-check.md`, `TODO.md` and `AGENTS.md` disagree on grip numbers, dates and CI. Gate: `npx -y prettier@3.9.8 --check docs/*.md`, plus every number in the touched sections names a job id or command. Who: Opus. Needs: motion-4, motion-8.

### Name

Keep `motion` for the folder and `motionforge` for the repo and command. `motion` alone is too generic for a command on `PATH`, and `motionforge motion check` already reads oddly enough. The only fix needed is that every doc names both.
