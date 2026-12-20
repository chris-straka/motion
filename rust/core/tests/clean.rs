// The clean-up pass on synthetic clips with known answers (procedural
// fixture), scored by `motion check`.

use motion_core::clean::{clean_clip, CleanOptions};
use motion_core::contact::{solve_arm, Options};
use motion_core::fixture::{humanoid, Naming};
use motion_core::glb::Document;
use motion_core::math::Vec3;
use motion_core::motioncheck::{score, Subject};
use motion_core::rig::{Rig, Trs};
use motion_core::standardize::{standardize, Outcome};

fn subject() -> Subject {
    let body = humanoid(Naming::Plain, false, false).unwrap();
    let doc = match standardize(&body, "humanoid").unwrap() {
        Outcome::Done(d, _) => Document::parse(&d.to_bytes().unwrap()).unwrap(),
        Outcome::Refused(_, why) => panic!("{why}"),
    };
    Subject::new(&doc, &Options::default()).unwrap()
}

fn times(n: usize) -> Vec<f64> {
    (0..n).map(|f| f as f64 / 30.0).collect()
}

fn still(rig: &Rig, n: usize) -> Vec<Vec<Option<Trs>>> {
    vec![vec![None; rig.names.len()]; n]
}

/// Hips moved `dy` (world) on the frames `dy_of` gives.
fn hips_offset(s: &Subject, n: usize, dy_of: impl Fn(usize) -> f64) -> Vec<Vec<Option<Trs>>> {
    let rig = &s.rig;
    let hips = rig.find("DEF-spine").unwrap();
    let mut frames = still(rig, n);
    for (f, fr) in frames.iter_mut().enumerate() {
        let up = Vec3::new(0.0, dy_of(f), 0.0);
        let shift = match rig.parent[hips] {
            Some(p) => rig.rest_world[p].inverse().unwrap().apply_linear(up),
            None => up,
        };
        let mut t = rig.rest[hips];
        t.t = t.t + shift;
        fr[hips] = Some(t);
    }
    frames
}

fn clean(s: &Subject, frames: &mut [Vec<Option<Trs>>]) -> motion_core::clean::CleanReport {
    let opts = CleanOptions {
        contact: None,
        ..CleanOptions::default()
    };
    let n = frames.len();
    clean_clip(
        &s.rig,
        &s.map,
        s.body.as_ref(),
        s.height,
        frames,
        &times(n),
        "idle",
        &opts,
    )
}

#[test]
fn a_clip_held_off_the_floor_comes_down_whole() {
    let s = subject();
    let n = 12;
    let mut frames = hips_offset(&s, n, |_| 0.15 * s.k);
    assert_eq!(
        score(&s, "idle", &times(n), &frames, false)
            .feet
            .float_frames,
        n
    );
    let rep = clean(&s, &mut frames);
    assert!((rep.ground_shift_m + 0.15 * s.k).abs() < 1e-9, "{rep:?}");
    let c = score(&s, "idle", &times(n), &frames, false);
    assert_eq!(c.feet.float_frames + c.feet.sink_frames, 0, "{:?}", c.feet);
}

#[test]
fn a_clip_sunk_into_the_floor_comes_up_whole() {
    let s = subject();
    let n = 12;
    let mut frames = hips_offset(&s, n, |_| -0.04 * s.k);
    let rep = clean(&s, &mut frames);
    assert!((rep.ground_shift_m - 0.04 * s.k).abs() < 1e-9, "{rep:?}");
    let c = score(&s, "idle", &times(n), &frames, false);
    assert_eq!(c.feet.sink_frames, 0, "{:?}", c.feet);
    assert!(c.feet.sink_m < 1e-6);
}

#[test]
fn a_dip_into_the_floor_is_lifted_frame_by_frame() {
    // The body drops 6 cm into the floor on frames 8-11 of 20 only: no
    // whole-clip shift; the hips come up there, easing in and out, and
    // frames far from the dip are untouched.
    let s = subject();
    let n = 20;
    let dip = |f: usize| {
        if (8..12).contains(&f) {
            -0.06 * s.k
        } else {
            0.0
        }
    };
    let before = hips_offset(&s, n, dip);
    let mut frames = before.clone();
    let rep = clean(&s, &mut frames);
    assert_eq!(rep.ground_shift_m, 0.0, "{rep:?}");
    assert!((rep.hips_lift_max_m - 0.06 * s.k).abs() < 1e-6, "{rep:?}");
    let c = score(&s, "idle", &times(n), &frames, false);
    assert!(c.feet.sink_m < 1e-6, "{:?}", c.feet);
    let hips = s.rig.find("DEF-spine").unwrap();
    for f in [0, 1, 2, 3, 16, 17, 18, 19] {
        assert_eq!(
            format!("{:?}", frames[f][hips]),
            format!("{:?}", before[f][hips]),
            "frame {f}"
        );
    }
}

#[test]
fn a_jump_keeps_its_air() {
    // Hips up 20 cm on 6 of 20 frames: floating on purpose.
    let s = subject();
    let n = 20;
    let mut frames = hips_offset(
        &s,
        n,
        |f| if (7..13).contains(&f) { 0.2 * s.k } else { 0.0 },
    );
    let rep = clean(&s, &mut frames);
    assert_eq!(rep.ground_shift_m, 0.0, "{rep:?}");
    assert_eq!(
        score(&s, "idle", &times(n), &frames, false)
            .feet
            .float_frames,
        6
    );
}

#[test]
fn a_sliding_plant_is_locked() {
    let s = subject();
    let rig = &s.rig;
    let n = 20;
    let mut frames = still(rig, n);
    let (th, sh, ft) = (
        rig.find("DEF-thigh.L").unwrap(),
        rig.find("DEF-shin.L").unwrap(),
        rig.find("DEF-foot.L").unwrap(),
    );
    let ankle = rig.head(ft);
    for (f, fr) in frames.iter_mut().enumerate() {
        let x = 0.08 * s.k * f as f64 / (n - 1) as f64;
        solve_arm(rig, fr, th, sh, ft, ankle + Vec3::new(0.0, 0.0, x));
    }
    assert_eq!(
        score(&s, "idle", &times(n), &frames, false)
            .feet
            .skating_plants,
        1
    );
    let rep = clean(&s, &mut frames);
    assert_eq!(rep.plants_locked, 1, "{rep:?}");
    let c = score(&s, "idle", &times(n), &frames, false);
    assert_eq!(c.feet.skating_plants, 0, "{:?}", c.feet);
    assert!(c.feet.worst_plant_m < 1e-6, "{:?}", c.feet);
}

/// An in-place walk: each foot stands 14 of 24 frames on a belt moving
/// `belt` m/s under the body and swings the other 10, with every stance
/// foot wandering `wobble(f)` metres along the belt on top (what a clip
/// keyed in place carries when the pelvis' speeding up and slowing down
/// within a step was pinned out of it). The last frame repeats the first.
fn in_place_walk(
    s: &Subject,
    belt: f64,
    wobble: impl Fn(usize) -> f64,
) -> (Vec<Vec<Option<Trs>>>, Vec<f64>) {
    let rig = &s.rig;
    let (p, stance) = (24usize, 14usize);
    let n = p + 1;
    let dt = 1.0 / 30.0;
    let hips = rig.find("DEF-spine").unwrap();
    let leg_len =
        rig.head(rig.find("DEF-thigh.L").unwrap()).y - rig.head(rig.find("DEF-foot.L").unwrap()).y;
    let mut frames = still(rig, n);
    let stride = belt * stance as f64 * dt;
    for (f, fr) in frames.iter_mut().enumerate() {
        // The hips come down so both legs reach their stride.
        let mut t = rig.rest[hips];
        t.t = t.t + Vec3::new(0.0, -0.1 * leg_len, 0.0);
        fr[hips] = Some(t);
        for (side, phase) in [("L", 0usize), ("R", p / 2)] {
            let get = |b: &str| rig.find(&format!("DEF-{b}.{side}")).unwrap();
            let (th, sh, ft) = (get("thigh"), get("shin"), get("foot"));
            let g = (f + phase) % p;
            let (z, y) = if g < stance {
                (stride / 2.0 - belt * g as f64 * dt + wobble(f % p), 0.0)
            } else {
                let u = (g - stance) as f64 / (p - stance) as f64;
                (
                    -stride / 2.0 + stride * u,
                    0.1 * s.k * (std::f64::consts::PI * u).sin(),
                )
            };
            solve_arm(rig, fr, th, sh, ft, rig.head(ft) + Vec3::new(0.0, y, z));
        }
    }
    (frames, (0..n).map(|f| f as f64 * dt).collect())
}

fn clean_at(
    s: &Subject,
    frames: &mut [Vec<Option<Trs>>],
    t: &[f64],
) -> motion_core::clean::CleanReport {
    clean_clip(
        &s.rig,
        &s.map,
        s.body.as_ref(),
        s.height,
        frames,
        t,
        "walk",
        &CleanOptions::default(),
    )
}

/// The in-place walk's stance feet wander 2 cm back and forth on the belt
/// twice a cycle: no playback speed stops them sliding. After the pass
/// the body rides over them: no plant slides, the belt is the one the
/// walk was built on, the hips took about the wander and no more, and the
/// loop still closes.
#[test]
fn an_in_place_walk_rides_over_its_planted_feet() {
    let s = subject();
    let belt = 1.2 * s.k;
    let amp = 0.02 * s.k;
    let wobble = |f: usize| amp * (std::f64::consts::TAU * 2.0 * f as f64 / 24.0).sin();
    let (mut frames, t) = in_place_walk(&s, belt, wobble);
    let n = frames.len();
    let before = score(&s, "walk", &t, &frames, false);
    assert!(
        (before.feet.belt_mps - 1.2).abs() < 0.1,
        "{:?}",
        before.feet
    );
    assert!(before.feet.skating_plants >= 2, "{:?}", before.feet);
    assert!(before.feet.skate_m > 0.08 * s.k, "{:?}", before.feet);

    let rep = clean_at(&s, &mut frames, &t);
    assert!((rep.belt_mps - 1.2).abs() < 0.02, "{rep:?}");
    assert!(
        rep.ride_max_m > 0.5 * amp && rep.ride_max_m < 1.5 * amp,
        "{rep:?}"
    );
    let after = score(&s, "walk", &t, &frames, false);
    assert_eq!(after.feet.skating_plants, 0, "{:?}", after.feet);
    // What the smoothed ride leaves is under the lock's own threshold
    // (2.5 cm): the worst plant's whole path is about a centimetre.
    assert!(after.feet.worst_plant_m < 0.015 * s.k, "{:?}", after.feet);
    assert!((after.feet.belt_mps - 1.2).abs() < 0.02, "{:?}", after.feet);
    assert_eq!(after.feet.sink_frames + after.feet.float_frames, 0);
    // The loop closes: the frame that repeats the first still does.
    let (a, b) = (s.rig.world(&frames[0]), s.rig.world(&frames[n - 1]));
    for (i, (x, y)) in a.iter().zip(&b).enumerate() {
        assert!(
            (x.t - y.t).length() < 1e-6,
            "{} moved {} m between the first frame and its repeat",
            s.rig.names[i],
            (x.t - y.t).length()
        );
    }
}

/// A walk whose stance feet already stand still on the belt is left as it
/// is: the pass does not invent a ride.
#[test]
fn a_clean_in_place_walk_is_left_alone() {
    let s = subject();
    let (before, t) = in_place_walk(&s, 1.2 * s.k, |_| 0.0);
    let mut frames = before.clone();
    let rep = clean_at(&s, &mut frames, &t);
    assert!(rep.ride_max_m < 1e-4 * s.k, "{rep:?}");
    assert_eq!(rep.plants_locked, 0, "{rep:?}");
    let hips = s.rig.find("DEF-spine").unwrap();
    for f in 0..frames.len() {
        let d = s.rig.world(&frames[f])[hips].t - s.rig.world(&before[f])[hips].t;
        assert!(
            d.length() < 1e-4 * s.k,
            "frame {f}: hips moved {}",
            d.length()
        );
    }
}

/// A planted foot that tilts while it slides: the ankle is the lowest
/// point at first, then the heel lifts and the ball is. Locked, neither
/// point moves on any frame it is the one that is down, the frame where
/// the ball takes over included (1.6-1.9 cm leaked there before).
#[test]
fn a_plant_that_rolls_from_heel_to_ball_is_locked_through_the_roll() {
    let s = subject();
    let rig = &s.rig;
    let n = 20;
    let mut frames = still(rig, n);
    let (th, sh, ft) = (
        rig.find("DEF-thigh.L").unwrap(),
        rig.find("DEF-shin.L").unwrap(),
        rig.find("DEF-foot.L").unwrap(),
    );
    let ankle = rig.head(ft);
    let side = Vec3::new(1.0, 0.0, 0.0);
    for (f, fr) in frames.iter_mut().enumerate() {
        // The foot slides 8 cm forward over the clip; from frame 8 the
        // heel comes up 3 cm and the foot pitches down about its ball.
        let u = f as f64 / (n - 1) as f64;
        let lift = if f >= 8 { 0.03 * s.k } else { 0.0 };
        solve_arm(
            rig,
            fr,
            th,
            sh,
            ft,
            ankle + Vec3::new(0.0, lift, 0.08 * s.k * u),
        );
        if f >= 8 {
            let w = rig.world(fr);
            let pitch = motion_core::math::Quat::from_axis_angle(side, 0.35);
            let mut l = fr[ft].unwrap_or(rig.rest[ft]);
            l.r = w[sh].rotation().conj().mul(pitch.mul(w[ft].rotation()));
            fr[ft] = Some(l);
        }
    }
    let before = score(&s, "idle", &times(n), &frames, false);
    assert_eq!(before.feet.skating_plants, 1, "{:?}", before.feet);
    let rep = clean(&s, &mut frames);
    assert_eq!(rep.plants_locked, 1, "{rep:?}");
    let c = score(&s, "idle", &times(n), &frames, false);
    assert_eq!(c.feet.skating_plants, 0, "{:?}", c.feet);
    assert!(c.feet.worst_plant_m < 1e-6, "{:?}", c.feet);
}

/// Turn `node` (at rest) by world rotation `r` about its head.
fn turned(rig: &Rig, node: usize, r: motion_core::math::Quat) -> Trs {
    let parent = rig.parent[node].unwrap();
    let mut t = rig.rest[node];
    t.r = rig.rest_world[parent]
        .rotation()
        .conj()
        .mul(r)
        .mul(rig.rest_world[node].rotation())
        .normalized();
    t
}

/// A clip that holds a shoulder a steady offset off rest (a clavicle turned
/// down for the whole clip, as the video-made clips and the library copies
/// did): the check fails it, `clean` levels it, and the arm's own world
/// rotation is left as it was.
#[test]
fn a_shoulder_held_off_rest_is_leveled_without_moving_the_arm() {
    let s = subject();
    let rig = &s.rig;
    let n = 20;
    let clav = rig.find("DEF-shoulder.L").unwrap();
    let upper = rig.find("DEF-upper_arm.L").unwrap();
    let fwd = motion_core::animate::forward(rig, &s.map);
    // The sign of the turn that lowers the shoulder joint.
    let probe = turned(
        rig,
        clav,
        motion_core::math::Quat::from_axis_angle(fwd, 20f64.to_radians()),
    );
    let mut p_fr = still(rig, 1);
    p_fr[0][clav] = Some(probe);
    let sign = if score(&s, "idle", &times(1), &p_fr, false).shoulders.l_m < 0.0 {
        1.0
    } else {
        -1.0
    };
    let turn = motion_core::math::Quat::from_axis_angle(fwd, sign * 20f64.to_radians());
    let mut frames = still(rig, n);
    for fr in frames.iter_mut() {
        fr[clav] = Some(turned(rig, clav, turn));
    }
    let before = score(&s, "idle", &times(n), &frames, false);
    assert!(before.shoulders.fails, "{:?}", before.shoulders);
    let arm_before = rig.world(&frames[0])[upper].rotation();
    let rep = clean(&s, &mut frames);
    assert!(rep.shoulder_fix_deg > 5.0, "{rep:?}");
    let c = score(&s, "idle", &times(n), &frames, false);
    assert!(!c.shoulders.fails, "{:?}", c.shoulders);
    assert!(c.shoulders.l_m.abs() < 0.005, "{:?}", c.shoulders);
    assert!((c.shoulders.r_m).abs() < 0.002, "{:?}", c.shoulders);
    // The arm's world rotation is what the clip asked for, frame by frame.
    for (f, fr) in frames.iter().enumerate() {
        let arm_after = rig.world(fr)[upper].rotation();
        assert!(
            arm_after.angle_to(arm_before) < 1e-6,
            "frame {f}: {:?}",
            arm_after.angle_to(arm_before)
        );
    }
    // The opposite turn (the shoulder held HIGH, as the library's
    // other-skeleton clips hold it) is left alone: lifting it out of a high
    // rest is a source-pose matter, not a droop to fix (PLAN.md item 6).
    let mut high = still(rig, n);
    let up_turn = motion_core::math::Quat::from_axis_angle(fwd, -sign * 20f64.to_radians());
    for fr in high.iter_mut() {
        fr[clav] = Some(turned(rig, clav, up_turn));
    }
    let hi_before = score(&s, "idle", &times(n), &high, false);
    assert!(hi_before.shoulders.l_m > 0.02, "{:?}", hi_before.shoulders);
    let rep = clean(&s, &mut high);
    assert_eq!(rep.shoulder_fix_deg, 0.0, "{rep:?}");
    let hi_after = score(&s, "idle", &times(n), &high, false);
    assert!((hi_after.shoulders.l_m - hi_before.shoulders.l_m).abs() < 1e-9);

    // Asymmetric negative control, both directions: a steady *high*
    // shoulder on one side with a transient *low* on the other fails the
    // check (it pools the sides) but must not be levelled — the evidence
    // is neither same-side nor signed.
    let r_clav = rig.find("DEF-shoulder.R").unwrap();
    let r_probe = turned(
        rig,
        r_clav,
        motion_core::math::Quat::from_axis_angle(fwd, 20f64.to_radians()),
    );
    let mut rp = still(rig, 1);
    rp[0][r_clav] = Some(r_probe);
    let r_sign = if score(&s, "idle", &times(1), &rp, false).shoulders.r_m < 0.0 {
        1.0
    } else {
        -1.0
    };
    let r_low = motion_core::math::Quat::from_axis_angle(fwd, r_sign * 20f64.to_radians());
    let r_high = motion_core::math::Quat::from_axis_angle(fwd, -r_sign * 20f64.to_radians());
    for (hi, lo, hi_turn, lo_turn) in [(clav, r_clav, up_turn, r_low), (r_clav, clav, r_high, turn)]
    {
        let mut mix = still(rig, n);
        for fr in mix.iter_mut() {
            fr[hi] = Some(turned(rig, hi, hi_turn));
        }
        // Low on 14 of 20 frames: its median is past the threshold but its
        // signed share (0.70) is not past the steady share (0.80).
        for fr in mix.iter_mut().skip(n - 14) {
            fr[lo] = Some(turned(rig, lo, lo_turn));
        }
        let before = score(&s, "idle", &times(n), &mix, false);
        assert!(before.shoulders.fails, "{:?}", before.shoulders);
        let rep = clean(&s, &mut mix);
        assert_eq!(rep.shoulder_fix_deg, 0.0, "{rep:?}");
        let after = score(&s, "idle", &times(n), &mix, false);
        assert!((after.shoulders.l_m - before.shoulders.l_m).abs() < 1e-9);
        assert!((after.shoulders.r_m - before.shoulders.r_m).abs() < 1e-9);
    }

    // A shoulder that *swings across rest* — off rest on every frame
    // (absolute share 1.0) but low on only 14 of 20 — has its median low
    // and its absolute share past the threshold, yet its signed low share
    // (0.70) is not: not a sustained drop, left alone.
    let mut swing = still(rig, n);
    for (i, fr) in swing.iter_mut().enumerate() {
        let t = if i >= n - 6 { up_turn } else { turn };
        fr[clav] = Some(turned(rig, clav, t));
    }
    let sw_before = score(&s, "idle", &times(n), &swing, false);
    assert!(sw_before.shoulders.l_m < -0.02, "{:?}", sw_before.shoulders);
    assert!(
        sw_before.shoulders.steady_share > 0.9,
        "{:?}",
        sw_before.shoulders
    );
    assert!(sw_before.shoulders.fails, "{:?}", sw_before.shoulders);
    let rep = clean(&s, &mut swing);
    assert_eq!(rep.shoulder_fix_deg, 0.0, "{rep:?}");
    let sw_after = score(&s, "idle", &times(n), &swing, false);
    assert!((sw_after.shoulders.l_m - sw_before.shoulders.l_m).abs() < 1e-9);

    // A single side held steadily low is fixed on that side alone.
    let mut only_r = still(rig, n);
    for fr in only_r.iter_mut() {
        fr[r_clav] = Some(turned(rig, r_clav, r_low));
    }
    let r_before = score(&s, "idle", &times(n), &only_r, false);
    assert!(r_before.shoulders.r_m < -0.02, "{:?}", r_before.shoulders);
    assert!(
        r_before.shoulders.l_m.abs() < 0.002,
        "{:?}",
        r_before.shoulders
    );
    let rep = clean(&s, &mut only_r);
    assert!(rep.shoulder_fix_deg > 5.0, "{rep:?}");
    let r_after = score(&s, "idle", &times(n), &only_r, false);
    assert!(
        r_after.shoulders.r_m.abs() < 0.005,
        "{:?}",
        r_after.shoulders
    );
    assert!(
        r_after.shoulders.l_m.abs() < 0.002,
        "{:?}",
        r_after.shoulders
    );

    // A shrug in one pose (only 4 of 20 frames) is left alone.
    let mut shrug = still(rig, n);
    for fr in shrug.iter_mut().take(4) {
        fr[clav] = Some(turned(rig, clav, turn));
    }
    let rep = clean(&s, &mut shrug);
    assert_eq!(rep.shoulder_fix_deg, 0.0, "{rep:?}");
}
