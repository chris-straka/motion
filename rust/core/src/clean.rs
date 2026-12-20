//! Clean-up for a rigged GLB's own clips: the defects `motion check`
//! measures, fixed where a fix is unambiguous.
//!
//! 1. **Ground.** When a clip keeps both feet off the floor on nearly
//!    every frame (90%+), or keeps a foot under it on nearly every frame,
//!    it carries a height offset (a take keyed with the hips somewhere
//!    else): the whole clip moves by the 10th-percentile height of its
//!    lowest foot point (its most grounded frames), so those land on the
//!    floor. A jump keeps its air: most of its frames are not off the
//!    floor. Only upright frames count (hips at 60%+ of their standing
//!    height above the feet), and only when at least half the clip is
//!    upright: lying down, the feet are no floor reference. And only a
//!    steady offset (the median within 4 cm of the 10th percentile): a
//!    death whose feet sink while it buckles is fixed frame by frame.
//! 2. **No foot under the floor.** Per frame, when both feet are under
//!    the floor the hips come up by the smaller sink; a foot whose lowest
//!    point (heel side or ball) is still under is lifted by leg IK, its
//!    world rotation kept. Lifts ease in and out over 3 frames.
//! 3. **Plants locked.** The plants `motion check` scores (lowest foot
//!    point under 5 cm, slower than 0.75 m/s, on the clip's treadmill
//!    for an in-place cycle), when they slide more than 2.5 cm: the point
//!    that is down stays where it touched down (heel, then the ball after
//!    a roll; `docs/motion-check.md`), the ankle moved by leg IK, eased in
//!    and out over 3 frames. The Kovar-style footskate lock, per contact
//!    point. Not on plants that would need a foot moved more than 35 cm
//!    (a fall or a drag). An in-place cycle (a walk, a jog) first has its
//!    body ride over the planted feet ([`belt_ride`]): the hips take the
//!    stance foot's back-and-forth on the belt, so the feet stand still on
//!    one belt speed and the cycle still ends where it started; the lock
//!    then runs on that belt, round the loop.
//! 4. **Arms out of the body** (opt-in, `--contact`). The contact pass
//!    (`contact::fix_clip`), as `animate` runs it.
//!
//! 5. **A loop's held first pose.** A loop whose second key repeats the
//!    first on every channel (and whose last key closes it) stands still
//!    for one key every time round: the first key is dropped
//!    (`Animation::drop_loop_hold`). A clip that does not end where it
//!    starts keeps its timing.
//!
//! Thresholds are `motion check`'s, scaled by the character's height.
//! Twist helpers are re-driven from their drivers afterwards.

use crate::contact::{Body, ClipContact, Options as ContactOptions};
use crate::detmath;
use crate::glb::{canonical_quat, Document};
use crate::humanoid::Mapping;
use crate::json::Json;
use crate::math::{Quat, Vec3};
use crate::motioncheck::{
    self, CONTACT_HEIGHT, PLANT_SPEED, REF_HEIGHT, SHOULDER_DROP_M, SHOULDER_STEADY_SHARE,
    SINK_DEPTH, SKATE_DISTANCE,
};
use crate::rig::{Animation, Rig, Trs};

/// Share of frames that must float (or sink) for the whole clip to move.
pub const GROUND_SHARE: f64 = 0.9;
/// Frames of ease at each end of a locked plant (and of a lift).
pub const LOCK_RAMP: usize = 3;
/// A whole-clip offset is steady: the median grounded height is within
/// this (m at reference height) of the 10th percentile.
pub const STEADY: f64 = 0.04;
/// Upright: hips at least this share of their standing height above the
/// lowest foot point.
pub const UPRIGHT: f64 = 0.6;
/// Largest foot move a lock may make (m at reference height).
pub const LOCK_MAX: f64 = 0.35;

#[derive(Clone, Debug)]
pub struct CleanOptions {
    pub ground: bool,
    pub lock: bool,
    /// Drop a loop's held first key (`Animation::drop_loop_hold`).
    pub hold: bool,
    /// Level a shoulder the clip holds a steady offset off its rest height
    /// (the `ShoulderScore` the check reports; `docs/clean.md`).
    pub shoulders: bool,
    /// The contact pass, when given.
    pub contact: Option<ContactOptions>,
}

impl Default for CleanOptions {
    fn default() -> Self {
        CleanOptions {
            ground: true,
            lock: true,
            hold: true,
            shoulders: true,
            // Off by default: on the game's 31 clips it took through-body
            // frames 889 -> 186 but doubled back-and-forth and added wrist
            // turns past their limits (docs/archive/log.md, 2026-11-13).
            contact: None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct CleanReport {
    pub name: String,
    pub source: String,
    pub frames: usize,
    /// Whole-clip height change, metres (negative = down).
    pub ground_shift_m: f64,
    /// Largest per-frame hips lift (both feet under the floor), metres.
    pub hips_lift_max_m: f64,
    pub lift_frames: usize,
    pub lift_max_m: f64,
    pub plants_locked: usize,
    pub lock_frames: usize,
    pub lock_max_m: f64,
    /// A loop's held first key taken out, seconds (0 for none).
    pub hold_dropped_s: f64,
    /// An in-place cycle: the belt its planted feet stand still on after
    /// the pass (m/s on a 1.75 m body; 0 for any other clip)...
    pub belt_mps: f64,
    /// ...and the furthest the hips moved to ride over them, metres.
    pub ride_max_m: f64,
    /// A shoulder the clip held off its rest height: how far it was
    /// (metres at reference height, per side, before the pass) and how far
    /// the clavicle was turned to level it (degrees).
    pub shoulder_l_m: f64,
    pub shoulder_r_m: f64,
    pub shoulder_fix_deg: f64,
    pub contact: Option<ClipContact>,
}

impl CleanReport {
    pub fn to_json(&self) -> Json {
        let cm = |m: f64| Json::num((m * 1000.0).round() / 10.0);
        let mut f = vec![
            ("name", Json::str(&self.name)),
            ("source", Json::str(&self.source)),
            ("frames", Json::num(self.frames as f64)),
            ("ground_shift_cm", cm(self.ground_shift_m)),
            ("hips_lift_max_cm", cm(self.hips_lift_max_m)),
            ("lift_frames", Json::num(self.lift_frames as f64)),
            ("lift_max_cm", cm(self.lift_max_m)),
            ("plants_locked", Json::num(self.plants_locked as f64)),
            ("lock_frames", Json::num(self.lock_frames as f64)),
            ("lock_max_cm", cm(self.lock_max_m)),
        ];
        if self.hold_dropped_s > 0.0 {
            f.push((
                "hold_dropped_ms",
                Json::num((self.hold_dropped_s * 10000.0).round() / 10.0),
            ));
        }
        if self.belt_mps > 0.0 {
            f.push((
                "belt_mps",
                Json::num((self.belt_mps * 1000.0).round() / 1000.0),
            ));
            f.push(("ride_max_cm", cm(self.ride_max_m)));
        }
        if self.shoulder_fix_deg != 0.0 {
            f.push(("shoulder_l_cm", cm(self.shoulder_l_m)));
            f.push(("shoulder_r_cm", cm(self.shoulder_r_m)));
            f.push((
                "shoulder_fix_deg",
                Json::num((self.shoulder_fix_deg * 10.0).round() / 10.0),
            ));
        }
        if let Some(c) = &self.contact {
            f.push(("contact", c.to_json()));
        }
        Json::obj(f)
    }
}

/// A leg: thigh, shin, foot nodes and the foot's contact points with
/// their rest heights.
struct Leg {
    th: usize,
    sh: usize,
    ft: usize,
    points: Vec<(usize, f64)>,
}

fn legs(rig: &Rig, map: &Mapping) -> Vec<Leg> {
    let mut out = Vec::new();
    for side in ["L", "R"] {
        let get = |b: &str| map.node_of(&format!("DEF-{b}.{side}"));
        let (Some(th), Some(sh), Some(ft)) = (get("thigh"), get("shin"), get("foot")) else {
            continue;
        };
        let mut points = vec![(ft, rig.head(ft).y)];
        if let Some(t) = get("toe") {
            points.push((t, rig.head(t).y));
        }
        out.push(Leg { th, sh, ft, points });
    }
    out
}

/// Lowest contact point of a leg on a posed frame: (node, height above
/// its rest standing height).
fn lowest(leg: &Leg, world: &[crate::glb::Affine]) -> (usize, f64) {
    leg.points
        .iter()
        .map(|&(n, y)| (n, world[n].t.y - y))
        .fold(
            (leg.ft, f64::INFINITY),
            |a, b| if b.1 < a.1 { b } else { a },
        )
}

/// Move the ankle to `target` by leg IK, keeping the foot's world rotation.
fn place_foot(rig: &Rig, locals: &mut [Option<Trs>], leg: &Leg, target: Vec3, foot_rot: Quat) {
    crate::contact::solve_arm(rig, locals, leg.th, leg.sh, leg.ft, target);
    let world = rig.world(locals);
    let mut l = locals[leg.ft].unwrap_or(rig.rest[leg.ft]);
    l.r = canonical_quat(world[leg.sh].rotation().conj().mul(foot_rot));
    locals[leg.ft] = Some(l);
}

/// Move the hips by `delta` (world) on one frame.
fn shift_hips(rig: &Rig, locals: &mut [Option<Trs>], hips: usize, delta: Vec3) {
    let world = rig.world(locals);
    let parent = rig.parent[hips]
        .map(|p| world[p])
        .unwrap_or(crate::glb::Affine::IDENTITY);
    let Some(inv) = parent.inverse() else {
        return;
    };
    let mut l = locals[hips].unwrap_or(rig.rest[hips]);
    l.t = inv.apply(world[hips].t + delta);
    locals[hips] = Some(l);
}

fn smoothstep(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Clean one clip in place (`frames`: local overrides at `times`).
#[allow(clippy::too_many_arguments)]
pub fn clean_clip(
    rig: &Rig,
    map: &Mapping,
    body: Option<&Body>,
    height: f64,
    frames: &mut [Vec<Option<Trs>>],
    times: &[f64],
    name: &str,
    opts: &CleanOptions,
) -> CleanReport {
    let n = frames.len();
    let mut rep = CleanReport {
        name: name.to_string(),
        source: name.to_string(),
        frames: n,
        ..Default::default()
    };
    let Some(hips) = map.node_of("DEF-spine") else {
        return rep;
    };
    let legs = legs(rig, map);
    if n < 2 || legs.is_empty() {
        return rep;
    }
    let k = height / REF_HEIGHT;
    let up = Vec3::new(0.0, 1.0, 0.0);
    let dt = ((times[n - 1] - times[0]) / (n - 1) as f64).max(1e-9);

    // 1. Ground offset, read on upright frames only (lying down, the feet
    // are no floor reference: a death lifted by its lying frames floated).
    if opts.ground {
        let hip_rest = rig.rest_world[hips].t.y
            - legs
                .iter()
                .flat_map(|l| l.points.iter().map(|p| p.1))
                .fold(f64::INFINITY, f64::min);
        let mut low = Vec::new();
        for f in frames.iter() {
            let w = rig.world(f);
            let feet_y = legs
                .iter()
                .flat_map(|l| l.points.iter().map(|&(nd, _)| w[nd].t.y))
                .fold(f64::INFINITY, f64::min);
            if w[hips].t.y - feet_y < UPRIGHT * hip_rest {
                continue;
            }
            low.push(
                legs.iter()
                    .map(|l| lowest(l, &w).1)
                    .fold(f64::INFINITY, f64::min),
            );
        }
        if low.len() * 4 >= n && low.len() >= 5 {
            let m = low.len();
            let floating = low.iter().filter(|h| **h > CONTACT_HEIGHT * k).count();
            let sinking = low.iter().filter(|h| **h < -SINK_DEPTH * k).count();
            let mut sorted = low.clone();
            sorted.sort_by(f64::total_cmp);
            let c = sorted[(m - 1) / 10];
            // An offset is steady: the grounded half of the frames agree.
            let steady = sorted[(m - 1) / 2] - c < STEADY * k;
            let whole = (m as f64 * GROUND_SHARE).ceil() as usize;
            if steady
                && ((floating >= whole && c > CONTACT_HEIGHT * k)
                    || (sinking >= whole && c < -SINK_DEPTH * k))
            {
                for f in frames.iter_mut() {
                    shift_hips(rig, f, hips, up.scale(-c));
                }
                rep.ground_shift_m = -c;
            }
        }
    }

    // 2. No foot under the floor. When both feet are under, the body is
    // too low: the hips come up by the smaller sink; then each foot still
    // under is lifted by leg IK, its world rotation kept. Every lift is
    // spread over LOCK_RAMP frames each side (one that starts and stops on
    // a single frame is a kink).
    if opts.ground {
        let spread = |need: &[f64]| -> Vec<f64> {
            (0..n)
                .map(|f| {
                    let lo = f.saturating_sub(LOCK_RAMP);
                    let hi = (f + LOCK_RAMP).min(n - 1);
                    (lo..=hi)
                        .map(|g| {
                            let d = f.abs_diff(g) as f64 / (LOCK_RAMP + 1) as f64;
                            need[g] * smoothstep(1.0 - d)
                        })
                        .fold(0.0, f64::max)
                })
                .collect()
        };
        let both: Vec<f64> = frames
            .iter()
            .map(|f| {
                let w = rig.world(f);
                legs.iter()
                    .map(|l| (-lowest(l, &w).1).max(0.0))
                    .fold(f64::INFINITY, f64::min)
            })
            .collect();
        let body_lift = spread(&both);
        for (f, fr) in frames.iter_mut().enumerate() {
            if body_lift[f] > 1e-4 * k {
                shift_hips(rig, fr, hips, up.scale(body_lift[f]));
                rep.hips_lift_max_m = rep.hips_lift_max_m.max(body_lift[f]);
            }
        }
        for leg in &legs {
            let need: Vec<f64> = frames
                .iter()
                .map(|f| (-lowest(leg, &rig.world(f)).1).max(0.0))
                .collect();
            let lift = spread(&need);
            for (f, fr) in frames.iter_mut().enumerate() {
                if lift[f] < 1e-4 * k {
                    continue;
                }
                let w = rig.world(fr);
                let rot = w[leg.ft].rotation();
                place_foot(rig, fr, leg, w[leg.ft].t + up.scale(lift[f]), rot);
                rep.lift_frames += 1;
                rep.lift_max_m = rep.lift_max_m.max(lift[f]);
            }
        }
    }

    // 3. Plants locked.
    if opts.lock {
        let world_of = |frames: &[Vec<Option<Trs>>]| -> Vec<Vec<crate::glb::Affine>> {
            frames.iter().map(|f| rig.world(f)).collect()
        };
        let mut world = world_of(frames);
        let median_belt = motioncheck::treadmill(
            &legs
                .iter()
                .map(|l| {
                    (0..n)
                        .map(|f| {
                            l.points
                                .iter()
                                .map(|&(nd, y)| (world[f][nd].t, world[f][nd].t.y - y))
                                .collect()
                        })
                        .collect()
                })
                .collect::<Vec<_>>(),
            &(0..n).map(|f| world[f][hips].t).collect::<Vec<_>>(),
            dt,
            k,
        );
        // An in-place cycle: the body rides over its planted feet so they
        // stand still on one belt, then what is left is locked like any
        // plant. A cycle that cannot be read that way is left alone.
        let ride = if median_belt.length() > 0.0 {
            belt_ride(&legs, &world, hips, median_belt, k, dt)
        } else {
            None
        };
        let mut changed = vec![false; n];
        let mut apply = |frames: &mut [Vec<Option<Trs>>],
                         rep: &mut CleanReport,
                         leg: &Leg,
                         f: usize,
                         o: Vec3| {
            if o.length() < 1e-7 {
                return;
            }
            let w = rig.world(&frames[f]);
            let rot = w[leg.ft].rotation();
            place_foot(rig, &mut frames[f], leg, w[leg.ft].t + o, rot);
            changed[f] = true;
            rep.lock_max_m = rep.lock_max_m.max(o.length());
        };
        match ride {
            Some(ride) => {
                for (f, fr) in frames.iter_mut().enumerate() {
                    let d = ride.shift[if f < ride.period { f } else { 0 }];
                    if d.length() > 1e-7 {
                        shift_hips(rig, fr, hips, d);
                        rep.ride_max_m = rep.ride_max_m.max(d.length());
                    }
                }
                rep.belt_mps = ride.belt.length() / k;
                world = world_of(frames);
                let p = ride.period;
                let period_s = p as f64 * dt;
                for leg in &legs {
                    // Start the cycle on a frame this leg is in the air, so
                    // each of its plants is one run of frames.
                    let flat_seq: Vec<(usize, f64)> = (0..p).map(|f| (f, times[f])).collect();
                    let planted = plants_of(leg, &world, &flat_seq, ride.belt, k);
                    let Some(r) = planted.iter().position(|pl| !pl) else {
                        continue;
                    };
                    let seq: Vec<(usize, f64)> = (0..p)
                        .map(|j| {
                            let f = (r + j) % p;
                            (f, times[f] + if r + j >= p { period_s } else { 0.0 })
                        })
                        .collect();
                    let (locks, plants) = lock_offsets(leg, &world, &seq, ride.belt, k, true);
                    rep.plants_locked += plants;
                    for (j, o) in locks.iter().enumerate() {
                        apply(frames, &mut rep, leg, seq[j].0, *o);
                        // The frame that repeats the first gets the first's.
                        if seq[j].0 == 0 && p < n {
                            apply(frames, &mut rep, leg, n - 1, *o);
                        }
                    }
                }
            }
            // An in-place cycle that was not read keeps its stance speed
            // (locking it to the median belt made the walk's skate worse).
            None if median_belt.length() > 0.0 => {}
            None => {
                let seq: Vec<(usize, f64)> = (0..n).map(|f| (f, times[f])).collect();
                for leg in &legs {
                    let (locks, plants) = lock_offsets(leg, &world, &seq, Vec3::ZERO, k, false);
                    rep.plants_locked += plants;
                    for (f, o) in locks.iter().enumerate() {
                        apply(frames, &mut rep, leg, f, *o);
                    }
                }
            }
        }
        rep.lock_frames = changed.iter().filter(|c| **c).count();
    }

    // 4. A shoulder held off its rest height (§5): the `ShoulderScore`
    // `motion check` reports, levelled at the clavicle with the arm's own
    // world rotation kept.
    if opts.shoulders {
        level_shoulders(rig, map, frames, k, &mut rep);
    }

    // 5. Arms out of the body.
    if let (Some(b), Some(o)) = (body, &opts.contact) {
        rep.contact = Some(crate::contact::fix_clip(b, rig, frames, times, name, o));
    }
    let helper_drivers = crate::helpers::Drivers::for_rig(rig);
    for f in frames.iter_mut() {
        helper_drivers.drive(rig, f);
    }
    rep
}

/// Largest horizontal move of the hips the belt ride may make (m at
/// reference height). More than this is not a stance wobble.
pub const RIDE_MAX: f64 = 0.08;
/// The last frame repeats the first when every foot point and the hips are
/// within this of where they started (m at reference height).
pub const LOOP_REPEAT: f64 = 0.002;

/// An in-place cycle read as a body riding over planted feet.
struct Ride {
    /// The belt every planted foot stands still on (m/s, horizontal).
    belt: Vec3,
    /// Frames in one period (the clip's frames, less a last frame that
    /// repeats the first).
    period: usize,
    /// Horizontal hips move per frame of the period.
    shift: Vec<Vec3>,
}

/// A leg's planted frames along `seq` (frame, time), on `belt`: lowest
/// point under `CONTACT_HEIGHT` and slower than `PLANT_SPEED`, as `motion
/// check` scores them.
fn plants_of(
    leg: &Leg,
    world: &[Vec<crate::glb::Affine>],
    seq: &[(usize, f64)],
    belt: Vec3,
    k: f64,
) -> Vec<bool> {
    let m = seq.len();
    let fpos = |j: usize, node: usize| world[seq[j].0][node].t - belt.scale(seq[j].1 - seq[0].1);
    (0..m)
        .map(|j| {
            let (node, h) = lowest(leg, &world[seq[j].0]);
            let (a, b) = (j.saturating_sub(1), (j + 1).min(m - 1));
            if a == b {
                return h < CONTACT_HEIGHT * k;
            }
            let speed = flat(fpos(b, node) - fpos(a, node)).length() / (seq[b].1 - seq[a].1);
            h < CONTACT_HEIGHT * k && speed < PLANT_SPEED * k
        })
        .collect()
}

/// The ankle moves that lock one leg's sliding plants along `seq` (frame,
/// time; positions taken on `belt`), per step of `seq`, eased in and out
/// over `LOCK_RAMP` steps (round the end of `seq` when it is a `cycle`),
/// and how many plants were locked. The point that is down stays where it
/// is; the move carries on across a heel-to-ball roll.
fn lock_offsets(
    leg: &Leg,
    world: &[Vec<crate::glb::Affine>],
    seq: &[(usize, f64)],
    belt: Vec3,
    k: f64,
    cycle: bool,
) -> (Vec<Vec3>, usize) {
    let m = seq.len();
    let fpos = |j: usize, node: usize| world[seq[j].0][node].t - belt.scale(seq[j].1 - seq[0].1);
    let low: Vec<(usize, f64)> = (0..m).map(|j| lowest(leg, &world[seq[j].0])).collect();
    let planted = plants_of(leg, world, seq, belt, k);
    let mut offset = vec![Vec3::ZERO; m];
    let mut weight = vec![0.0f64; m];
    let mut locked = 0;
    let mut f = 0;
    while f < m {
        if !planted[f] {
            f += 1;
            continue;
        }
        let a = f;
        while f < m && planted[f] {
            f += 1;
        }
        let b = f;
        if b - a < 2 {
            continue;
        }
        let slide: f64 = (a..b - 1)
            .map(|g| flat(fpos(g + 1, low[g].0) - fpos(g, low[g].0)).length())
            .sum();
        // A cycle's plants all hold: what one plant slides is under the
        // threshold, but left in, the stance speed is not the belt's and
        // every plant drifts on it.
        if !cycle && slide <= SKATE_DISTANCE * k {
            continue;
        }
        // The point that is down stays where it is. When another point
        // becomes the lowest (a heel-to-ball roll, or a flat foot's tie
        // flipping), the old one still holds across that frame, as `motion
        // check` follows it, and the new one takes over from where that
        // leaves it. (Holding the new point from the frame before let the
        // old one move as the foot tilted: 1.6-1.9 cm of slide per switch
        // on the cast's video-made clips.)
        let mut plant_off = vec![Vec3::ZERO; b - a];
        let mut cur = low[a].0;
        let mut anchor = flat(fpos(a, cur));
        for g in a + 1..b {
            let off = anchor - flat(fpos(g, cur));
            plant_off[g - a] = off;
            let node = low[g].0;
            if node != cur {
                anchor = flat(fpos(g, node)) + off;
                cur = node;
            }
        }
        // A plant that would have to move the foot far is a fall or a
        // deliberate drag, not a skate.
        if plant_off.iter().any(|o| o.length() > LOCK_MAX * k)
            || plant_off.iter().all(|o| o.length() < 1e-7)
        {
            continue;
        }
        locked += 1;
        for g in a..b {
            offset[g] = plant_off[g - a];
            weight[g] = 1.0;
        }
        for r in 1..=LOCK_RAMP {
            let w = smoothstep(1.0 - r as f64 / (LOCK_RAMP + 1) as f64);
            let before = if a >= r {
                Some(a - r)
            } else if cycle {
                Some((a + m - r % m) % m)
            } else {
                None
            };
            if let Some(i) = before.filter(|&i| w > weight[i]) {
                offset[i] = offset[a];
                weight[i] = w;
            }
            let after = if b - 1 + r < m {
                Some(b - 1 + r)
            } else if cycle {
                Some((b - 1 + r) % m)
            } else {
                None
            };
            if let Some(i) = after.filter(|&i| w > weight[i]) {
                offset[i] = offset[b - 1];
                weight[i] = w;
            }
        }
    }
    ((0..m).map(|j| offset[j].scale(weight[j])).collect(), locked)
}

/// An in-place cycle as a body riding over its planted feet. On a real
/// walk the pelvis speeds up and slows down within each step while the
/// stance foot stays put; a clip keyed in place carries that as a stance
/// foot that wanders back and forth on the belt, which no playback speed
/// can match. Per pair of frames, the planted feet's mean horizontal step
/// is what the belt should have moved them: the belt is the mean of those
/// steps over the cycle (so the body ends where it started), and the hips
/// take the difference, smoothed, so the feet stand still on that one
/// belt. None when under a quarter of the cycle is supported or the hips
/// would move more than `RIDE_MAX`: not a gait this reads.
fn belt_ride(
    legs: &[Leg],
    world: &[Vec<crate::glb::Affine>],
    hips: usize,
    median_belt: Vec3,
    k: f64,
    dt: f64,
) -> Option<Ride> {
    let n = world.len();
    let repeats = legs
        .iter()
        .flat_map(|l| l.points.iter().map(|p| p.0))
        .chain([hips])
        .all(|nd| (world[n - 1][nd].t - world[0][nd].t).length() < LOOP_REPEAT * k);
    let p = if repeats { n - 1 } else { n };
    if p < 4 {
        return None;
    }
    // Planted on the median belt, the cycle's frames taken round.
    let low: Vec<Vec<(usize, f64)>> = legs
        .iter()
        .map(|l| (0..p).map(|f| lowest(l, &world[f])).collect())
        .collect();
    let planted: Vec<Vec<bool>> = (0..legs.len())
        .map(|i| {
            (0..p)
                .map(|f| {
                    let (node, h) = low[i][f];
                    let (a, b) = ((f + p - 1) % p, (f + 1) % p);
                    let v = flat(world[b][node].t - world[a][node].t).scale(1.0 / (2.0 * dt));
                    h < CONTACT_HEIGHT * k && (v - median_belt).length() < PLANT_SPEED * k
                })
                .collect()
        })
        .collect();
    // Per pair of frames: the planted feet's mean step.
    let mut step = vec![None; p];
    let mut sum = Vec3::ZERO;
    let mut supported = 0usize;
    for f in 0..p {
        let g = (f + 1) % p;
        let mut d = Vec3::ZERO;
        let mut c = 0usize;
        for i in 0..legs.len() {
            if planted[i][f] && planted[i][g] {
                let node = low[i][f].0;
                d = d + flat(world[g][node].t - world[f][node].t);
                c += 1;
            }
        }
        if c > 0 {
            let d = d.scale(1.0 / c as f64);
            step[f] = Some(d);
            sum = sum + d;
            supported += 1;
        }
    }
    if supported * 4 < p {
        return None;
    }
    let belt_step = sum.scale(1.0 / supported as f64);
    let mut shift = vec![Vec3::ZERO; p];
    for f in 0..p - 1 {
        shift[f + 1] = shift[f] + step[f].map(|d| belt_step - d).unwrap_or(Vec3::ZERO);
    }
    // Smoothed round the cycle (the feet's own jitter stays out of the
    // body; the lock takes it), about its mean.
    for _ in 0..2 {
        let prev = shift.clone();
        for f in 0..p {
            shift[f] = (prev[(f + p - 1) % p] + prev[f].scale(2.0) + prev[(f + 1) % p]).scale(0.25);
        }
    }
    let mean = shift
        .iter()
        .fold(Vec3::ZERO, |a, v| a + *v)
        .scale(1.0 / p as f64);
    for v in shift.iter_mut() {
        *v = *v - mean;
    }
    if shift.iter().any(|v| v.length() > RIDE_MAX * k) {
        return None;
    }
    Some(Ride {
        belt: belt_step.scale(1.0 / dt),
        period: p,
        shift,
    })
}

fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

/// Median (0 for none); sorts `v`.
fn median(v: &mut [f64]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    let m = v.len() / 2;
    if v.len() % 2 == 1 {
        v[m]
    } else {
        0.5 * (v[m - 1] + v[m])
    }
}

/// Level a shoulder the clip holds a steady offset off its rest height
/// (the `ShoulderScore` `motion check` reports; §5 in `docs/clean.md`).
///
/// Per side, the upper-arm joint's height in the chest bone's frame
/// (`DEF-spine.003`) against its rest height there; the clip's median
/// offset each side, scaled by `k` to metres at reference height. A side
/// is levelled when its own signed evidence says it is dropped for the
/// clip: its own median past `SHOULDER_DROP_M` **below** rest and that
/// same side below it on more than `SHOULDER_STEADY_SHARE` of frames (the
/// check's `fails` pools the two sides and counts an absolute held share;
/// a pass may not: a steady high side never licenses a transient dip on
/// the other). The clavicle is turned about the chest's lateral axis on every frame so that the
/// upper-arm joint moves back to rest height by that median, and the upper
/// arm is turned back by the same amount so the arm's own world rotation
/// (the clip's pose) is unchanged; only the shoulder joint's height
/// changes. A shrug inside a pose keeps its shape: the same height shift
/// is applied on every frame. A shoulder held *high* (the library's
/// other-skeleton clips) is left alone: lifting the arm out of a high rest
/// is where the limb-in-body cost of item 6 came from (`PLAN.md`).
fn level_shoulders(
    rig: &Rig,
    map: &Mapping,
    frames: &mut [Vec<Option<Trs>>],
    k: f64,
    rep: &mut CleanReport,
) {
    let Some(chest) = map.node_of("DEF-spine.003") else {
        return;
    };
    let n = frames.len();
    if n == 0 {
        return;
    }
    // The chest-lateral axis in the chest frame: the frame's own Y is the
    // bone's up, so the left-right axis is (0, 1, 0) x the arm vector.
    struct Side {
        name: &'static str,
        clav: usize,
        upper: usize,
        off_m: Vec<f64>,
        median_m: f64,
    }
    let mut sides: Vec<Side> = Vec::new();
    let rest_inv = rig.rest_world[chest].inverse();
    for s in ["L", "R"] {
        let (Some(clav), Some(upper)) = (
            map.node_of(&format!("DEF-shoulder.{s}")),
            map.node_of(&format!("DEF-upper_arm.{s}")),
        ) else {
            continue;
        };
        if rig.parent[clav] != Some(chest) || rig.parent[upper] != Some(clav) {
            continue;
        }
        let Some(rest_inv) = rest_inv else { continue };
        let rest_y = rest_inv.apply(rig.rest_world[upper].t).y;
        let mut off_m = Vec::with_capacity(n);
        for fr in frames.iter() {
            let w = rig.world(fr);
            let Some(inv) = w[chest].inverse() else {
                continue;
            };
            off_m.push((inv.apply(w[upper].t).y - rest_y) / k);
        }
        let mut v = off_m.clone();
        let median_m = median(&mut v);
        sides.push(Side {
            name: s,
            clav,
            upper,
            off_m,
            median_m,
        });
    }
    if sides.is_empty() {
        return;
    }
    // Which sides to level: each side's own evidence, signed. A side is
    // dropped when its own median sits past `SHOULDER_DROP_M` *below* rest
    // and that same side sits below it on more than `SHOULDER_STEADY_SHARE`
    // of the clip's frames. No pooling across sides and no absolute share:
    // the check's `fails` takes the max absolute share over either side
    // against either median, and a steady *high* shoulder on one side must
    // not license levelling a transient dip on the other (below: a
    // high-held side is left alone).
    let dropped: Vec<bool> = sides
        .iter()
        .map(|s| {
            if s.off_m.is_empty() || s.median_m >= -SHOULDER_DROP_M {
                return false;
            }
            // Signed, same-side: the frames this side sits *below* rest
            // past `SHOULDER_DROP_M`. A shoulder that swings across rest
            // (off rest either way) is not a droop to level.
            let low_share = s.off_m.iter().filter(|o| **o < -SHOULDER_DROP_M).count() as f64
                / s.off_m.len() as f64;
            low_share > SHOULDER_STEADY_SHARE
        })
        .collect();
    // Only a *low*-held shoulder is levelled. A clip held *high* (the
    // library's other-skeleton clips, +4.5..+9.8 cm) is the source's own
    // rest slope, not a droop to lift: on the cast bench lowering those
    // took limb-in-body frames up on all 17 rigs (9.7 -> 17.4% tune,
    // 14.8 -> 24.6% held-out), the same trade item 6 recorded for the
    // clavicle rest change; that is a source-pose matter (`PLAN.md`).
    if !dropped.iter().any(|d| *d) {
        return;
    }
    for (i, s) in sides.iter().enumerate() {
        if dropped[i] {
            if s.name == "L" {
                rep.shoulder_l_m = s.median_m;
            } else {
                rep.shoulder_r_m = s.median_m;
            }
        }
    }
    let mut max_deg = 0.0f64;
    for fr in frames.iter_mut() {
        // Apply one side, then recompute the world for the next (the
        // sides hang off the chest independently).
        let mut w = rig.world(fr);
        for (i, s) in sides.iter().enumerate() {
            if !dropped[i] {
                continue;
            }
            let c_rot = w[chest].rotation();
            let s_head = w[s.clav].t;
            let u_head = w[s.upper].t;
            let v_c = c_rot.conj().rotate_vec(u_head - s_head);
            let h = (v_c.x * v_c.x + v_c.z * v_c.z).sqrt();
            let y0 = v_c.y;
            if h < 1e-6 || y0.abs() < 1e-6 {
                continue;
            }
            // Height in the chest frame to take out: the median offset
            // (metres at reference height -> world metres).
            let delta = -s.median_m * k;
            // A rotation about a lateral axis keeps |v| and h: it cannot
            // raise the joint past its mirror (level). y1 is the height
            // that leaves the joint back at its rest height.
            let y1 = (y0 + delta).clamp(-y0.abs(), y0.abs());
            let a0 = detmath::atan2(y0, h);
            let a1 = detmath::atan2(y1, h);
            let theta = a0 - a1;
            if theta.abs() < 1e-9 {
                continue;
            }
            let axis_c = Vec3::new(0.0, 1.0, 0.0).cross(v_c).normalized();
            let r_chest = Quat::from_axis_angle(axis_c, theta);
            // Clavicle: premultiply its local rotation (parent frame is the
            // chest's frame).
            let mut l_clav = fr[s.clav].unwrap_or(rig.rest[s.clav]);
            let old_world = w[s.clav].rotation();
            let r_world = c_rot.mul(r_chest).mul(c_rot.conj());
            let clav_world = r_world.mul(old_world);
            l_clav.r = canonical_quat(r_chest.mul(l_clav.r));
            fr[s.clav] = Some(l_clav);
            // Upper arm: keep its world rotation (the pose), so its local
            // rotation is taken under the clavicle's new world.
            let mut l_up = fr[s.upper].unwrap_or(rig.rest[s.upper]);
            let up_world = w[s.upper].rotation();
            l_up.r = canonical_quat(clav_world.conj().mul(up_world));
            fr[s.upper] = Some(l_up);
            w = rig.world(fr);
            max_deg = max_deg.max(theta.to_degrees().abs());
        }
    }
    rep.shoulder_fix_deg = max_deg;
}

/// Nodes a cleaned clip writes: everything it animated, plus the hips,
/// legs, arms and twist helpers the passes may move.
pub fn written_nodes(rig: &Rig, map: &Mapping, anim: &Animation) -> Vec<usize> {
    let mut nodes = anim.animated_nodes();
    let mut add = |n: Option<usize>| {
        if let Some(n) = n {
            if !nodes.contains(&n) {
                nodes.push(n);
            }
        }
    };
    add(map.node_of("DEF-spine"));
    for side in ["L", "R"] {
        for b in [
            "thigh",
            "shin",
            "foot",
            "toe",
            "upper_arm",
            "forearm",
            "hand",
            "shoulder",
        ] {
            add(map.node_of(&format!("DEF-{b}.{side}")));
        }
    }
    for h in crate::helpers::driven_nodes(rig) {
        add(Some(h));
    }
    nodes.sort_unstable();
    nodes
}

/// Clean clips of a rigged GLB (every clip when `clips` is empty). With
/// `suffix` the cleaned clip is added as `<name><suffix>`; without, it
/// replaces the original.
pub fn clean_glb(
    doc: &Document,
    opts: &CleanOptions,
    clips: &[String],
    suffix: Option<&str>,
) -> Result<(Document, Vec<CleanReport>), String> {
    let rig = Rig::from_doc(doc)?;
    let map = crate::humanoid::map_rig(&rig);
    map.node_of("DEF-spine").ok_or("no hips bone found")?;
    let anims = Animation::load_all(doc)?;
    for c in clips {
        if !anims.iter().any(|a| &a.name == c) {
            return Err(format!("no clip named '{}'", c));
        }
    }
    let body = match &opts.contact {
        Some(o) => Body::build(doc, &rig, o)?,
        None => None,
    };
    let height = match &body {
        Some(b) => b.height,
        None => Body::build(doc, &rig, &ContactOptions::default())?
            .map(|b| b.height)
            .unwrap_or_else(|| {
                let ys: Vec<f64> = rig.joints().iter().map(|&j| rig.head(j).y).collect();
                let lo = ys.iter().cloned().fold(f64::INFINITY, f64::min);
                let hi = ys.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
                (hi - lo) * 1.08
            }),
    };
    let mut out = doc.clone();
    let mut reports = Vec::new();
    let mut new_anims = Vec::new();
    for (ai, anim) in anims.iter().enumerate() {
        if !clips.is_empty() && !clips.contains(&anim.name) {
            continue;
        }
        let mut anim = anim.clone();
        let hold = if opts.hold {
            anim.drop_loop_hold()
        } else {
            0.0
        };
        let anim = &anim;
        let (times, mut frames) = motioncheck::sample(&rig, anim, None);
        let name = match suffix {
            Some(s) => format!("{}{}", anim.name, s),
            None => anim.name.clone(),
        };
        let mut rep = clean_clip(
            &rig,
            &map,
            body.as_ref(),
            height,
            &mut frames,
            &times,
            &anim.name,
            opts,
        );
        rep.name = name.clone();
        rep.hold_dropped_s = hold;
        let nodes = written_nodes(&rig, &map, anim);
        let json = crate::stylize_body::encode_clip(&mut out, &rig, &name, &times, &nodes, &frames);
        new_anims.push((ai, json));
        reports.push(rep);
    }
    let list = out.array_mut("animations");
    for (ai, j) in new_anims {
        match suffix {
            Some(_) => list.push(j),
            None => list[ai] = j,
        }
    }
    out.compact();
    Ok((out, reports))
}
