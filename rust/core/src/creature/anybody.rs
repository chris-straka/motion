//! An idle and an attack for a creature of any body plan, read off its
//! profile by the skeleton's shape alone (no bone names): two-legged,
//! winged, many-limbed, legless, or four-legged where the planted-foot
//! gait (`gait.rs`) can't read it. What `creature-gait` is to a clean
//! four-legged body, this is to the rest, so that every creature has
//! something to stand in and something to strike with.
//!
//! The body (`read`):
//! - the centre line, followed by structure: from the hierarchy root, at
//!   each bone the child nearest the mirror plane goes on (of those about
//!   as near, the one reaching farthest forward and up), so a generated
//!   body's spine that wanders sideways is still its spine. That is the
//!   *front chain* (a quadruped's spine to its head, a biped's spine up to
//!   its head, a fish's body to its snout); the *back chain* is the centre
//!   branch reaching farthest back from the front chain's first third (a
//!   tail);
//! - side chains: every branch leaving the centre line sideways, from its
//!   first bone out to a leaf; one whose subtree holds a foot (a bone the
//!   creature stands on, from the profile) is a leg, the others are arms
//!   (arms, wings, fins);
//! - a bone with a foot anywhere below it is *held*: turning it would move
//!   a planted foot, so neither clip turns it. A body with no feet (a
//!   swimmer, a flyer) has nothing held, and may move as a whole.
//!
//! The clips start and end at rest; the idle loops. Everything is in the
//! profile's frame (Z up) through `gait`'s poser, so the clips go into the
//! GLB with `glbanim::clip_to_glb` like the gait's.

use super::gait::{
    apply_leg_pts, chain_toward, children, left_of, leg_rig_bones, make_frame, smooth, LegRig,
    Poser, Stride,
};
use super::profile::{skeleton_bounds, Creature};
use crate::clip::{fk, Clip};
use crate::detmath;
use crate::math::{Quat, Vec3};

const TAU: f64 = std::f64::consts::PI * 2.0;

/// A body read off its skeleton, as bone indices into the profile's.
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    /// From the hierarchy root forward and up to the head (the root first).
    pub front: Vec<usize>,
    /// From the first part of the front chain backward to the tip.
    pub back: Vec<usize>,
    /// Side chains holding a foot, each from the body out.
    pub legs: Vec<Vec<usize>>,
    /// Side chains holding none (arms, wings, fins), each from the body out.
    pub arms: Vec<Vec<usize>>,
    /// Per bone: a planted foot is somewhere below it.
    pub held: Vec<bool>,
    /// The body stands on nothing: no feet in the profile, lying along the
    /// ground and touching it with no limb (a fish, a flyer).
    pub floats: bool,
    /// Longest side of the skeleton's bounds.
    pub size: f64,
}

impl Body {
    fn free(&self, bones: &[usize]) -> Vec<usize> {
        bones.iter().copied().filter(|&b| !self.held[b]).collect()
    }
    /// The free part of the front chain (what can breathe and strike).
    pub fn free_front(&self) -> Vec<usize> {
        self.free(&self.front)
    }
    pub fn free_back(&self) -> Vec<usize> {
        self.free(&self.back)
    }
    /// What strikes in the attack: the free side chains when they come as
    /// a pair or more (arms, wings); else, on a body of four limbs or more,
    /// the pair whose tips reach farthest forward (a spider's front legs, a
    /// knuckle-walker's hands), lifted off the ground; it stands on the
    /// others. A lone free chain (a leg whose foot the profile cut) does not
    /// make an attack.
    pub fn strikers(&self, c: &Creature) -> Vec<Vec<usize>> {
        if self.arms.len() >= 2 {
            return self.arms.clone();
        }
        let mut all: Vec<Vec<usize>> = self.legs.iter().chain(self.arms.iter()).cloned().collect();
        if all.len() < 4 {
            return self.arms.clone();
        }
        let up = Vec3::new(0.0, 0.0, 1.0);
        let ahead = |limb: &Vec<usize>| {
            let tip = limb.last().map_or(c.skeleton.bones[limb[0]].tail, |&t| {
                c.skeleton.bones[t].tail
            });
            let b = &c.skeleton.bones[limb[0]];
            let at = b.parent.map_or(b.head, |p| c.skeleton.bones[p].head);
            tip.dot(c.forward) + 0.5 * at.dot(up)
        };
        all.sort_by(|a, b| ahead(b).total_cmp(&ahead(a)).then(a[0].cmp(&b[0])));
        all.truncate(2);
        all
    }

    /// `held` with the feet of `lifted` chains taken off the ground.
    pub fn held_without(&self, c: &Creature, lifted: &[Vec<usize>]) -> Vec<bool> {
        let off_ground: Vec<usize> = lifted.iter().flat_map(|l| subtree(c, l[0])).collect();
        let mut held = vec![false; c.skeleton.len()];
        for &f in c.feet.iter().filter(|f| !off_ground.contains(f)) {
            let mut cur = Some(f);
            while let Some(b) = cur {
                held[b] = true;
                cur = c.skeleton.bones[b].parent;
            }
        }
        held
    }
}

fn subtree(c: &Creature, bone: usize) -> Vec<usize> {
    let mut out = vec![bone];
    let mut k = 0;
    while k < out.len() {
        let b = out[k];
        out.extend(children(c, b));
        k += 1;
    }
    out
}

/// Read the body. Never fails on a skeleton with at least one bone.
pub fn read(c: &Creature) -> Body {
    let n = c.skeleton.len();
    let (lo, hi) = skeleton_bounds(&c.skeleton);
    let ext = hi - lo;
    let size = ext.x.max(ext.y).max(ext.z).max(1e-6);
    let left = left_of(c);
    let up = Vec3::new(0.0, 0.0, 1.0);
    let root = c.root();
    // Anchor the mirror plane at the median lateral head position instead of
    // global min/max: immune both to one outstretched arm/wing tip and to an
    // off-centre root bone.
    let mut head_sides: Vec<f64> = c.skeleton.bones.iter().map(|b| b.head.dot(left)).collect();
    head_sides.sort_by(f64::total_cmp);
    let mid = if head_sides.is_empty() {
        0.0
    } else if head_sides.len() % 2 == 1 {
        head_sides[head_sides.len() / 2]
    } else {
        0.5 * (head_sides[head_sides.len() / 2 - 1] + head_sides[head_sides.len() / 2])
    };
    let band = 0.10 * size;
    // Off the mirror plane, by its head. The centre line is followed by
    // structure, not by a band: at each bone the child nearest the plane
    // goes on (a generated body's spine wanders a few percent sideways;
    // its limbs leave it in pairs, well out).
    let side = |b: usize| c.skeleton.bones[b].head.dot(left) - mid;
    let off = |b: usize| side(b).abs();
    let rel_side =
        |b: usize, cur: usize| (c.skeleton.bones[b].head - c.skeleton.bones[cur].head).dot(left);
    let foot_descendant = |b: usize| -> bool {
        let mut p = Some(b);
        while let Some(x) = p {
            if c.feet.contains(&x) {
                return true;
            }
            p = c.skeleton.bones[x].parent;
        }
        false
    };
    // A child branch whose subtree terminates solely in a single foot (and
    // optional toes below it) without climbing above its parent is a leg,
    // never a spine or tail. (A quadruped's spine holds two front feet and
    // a head/neck, so it is not a pure leg.)
    let is_pure_leg = |k: usize, cur: usize| -> bool {
        let sub = subtree(c, k);
        let foot_count = sub.iter().filter(|x| c.feet.contains(x)).count();
        if foot_count != 1 {
            return false;
        }
        let all_leaves_are_foot = sub
            .iter()
            .filter(|&&x| children(c, x).is_empty())
            .all(|&leaf| foot_descendant(leaf));
        if !all_leaves_are_foot {
            return false;
        }
        let cur_z = c.skeleton.bones[cur].head.z;
        sub.iter()
            .all(|&x| c.skeleton.bones[x].head.z <= cur_z + band)
    };
    // A child that has a mirror partner on the other side of its parent
    // (comparable lateral distance, sagittal attachment within `band`,
    // matching leg role, and mirror-aligned 3D direction) is one of a pair
    // (legs, arms, wings, eyes): never the centre line.
    let paired = |k: usize, cur: usize, among: &[usize]| {
        let sk = rel_side(k, cur);
        let ak = sk.abs();
        if ak <= 0.03 * size {
            return false;
        }
        let hk = c.skeleton.bones[k].head;
        let vk = c.skeleton.bones[k].tail - hk;
        let vk_mir = vk - left.scale(2.0 * vk.dot(left));
        let k_leg = is_pure_leg(k, cur);
        among.iter().any(|&o| {
            if o == k || is_pure_leg(o, cur) != k_leg {
                return false;
            }
            let so = rel_side(o, cur);
            let ao = so.abs();
            if so * sk >= 0.0 || (ao - ak).abs() > 0.03 * size {
                return false;
            }
            let ho = c.skeleton.bones[o].head;
            if (hk - ho).dot(up).abs() > band || (hk - ho).dot(c.forward).abs() > band {
                return false;
            }
            let vo = c.skeleton.bones[o].tail - ho;
            vk_mir.dot(vo) > 0.0
        })
    };
    let reach = |b: usize, dir: Vec3| -> f64 {
        subtree(c, b)
            .iter()
            .map(|&x| c.skeleton.bones[x].tail.dot(dir))
            .fold(f64::NEG_INFINITY, f64::max)
    };
    let centre_chain = |start: usize, dir: Vec3, skip: &[usize]| -> Vec<usize> {
        let mut out = vec![start];
        let mut cur = start;
        loop {
            let all = children(c, cur);
            // an only child goes on however far it leans (a head held to one side)
            let kids: Vec<usize> = all
                .iter()
                .copied()
                .filter(|&k| {
                    !skip.contains(&k)
                        && !is_pure_leg(k, cur)
                        && (all.len() == 1 || (off(k) <= band && !paired(k, cur, &all)))
                })
                .collect();
            if kids.is_empty() {
                break;
            }
            let least = kids.iter().map(|&k| off(k)).fold(f64::INFINITY, f64::min);
            let Some(next) = kids
                .iter()
                .copied()
                .filter(|&k| off(k) <= least + 0.03 * size)
                .max_by(|a, b| reach(*a, dir).total_cmp(&reach(*b, dir)).then(b.cmp(a)))
            else {
                break;
            };
            out.push(next);
            cur = next;
        }
        out
    };
    let mut held = vec![false; n];
    for &f in &c.feet {
        let mut cur = Some(f);
        while let Some(b) = cur {
            held[b] = true;
            cur = c.skeleton.bones[b].parent;
        }
    }
    let front_dir = (c.forward + up).normalized();
    let front = centre_chain(root, front_dir, &[]);
    // The tail: the centre branch reaching farthest back from the front
    // chain's first third (the hips and what is next to them).
    let back_dir = (c.forward.scale(-1.0) + up.scale(-0.3)).normalized();
    let mut back: Vec<usize> = Vec::new();
    let mut best = f64::NEG_INFINITY;
    for &from in front.iter().take(front.len().div_ceil(3).max(1)) {
        let base = c.skeleton.bones[from].head.dot(back_dir);
        let all = children(c, from);
        let cands: Vec<usize> = all
            .iter()
            .copied()
            .filter(|&k| {
                !front.contains(&k)
                    && !is_pure_leg(k, from)
                    && off(k) <= band
                    && !paired(k, from, &all)
            })
            .collect();
        let least = cands.iter().map(|&k| off(k)).fold(f64::INFINITY, f64::min);
        for k in cands {
            if off(k) > least + 0.03 * size {
                continue;
            }
            let ch = centre_chain(k, back_dir, &front);
            if let Some(&tip_idx) = ch.last() {
                let tip = c.skeleton.bones[tip_idx].tail.dot(back_dir);
                if tip > base + 0.05 * size && tip > best {
                    best = tip;
                    back = ch;
                }
            }
        }
    }
    let mut on_line: Vec<usize> = front.clone();
    on_line.extend(&back);
    let mut legs = Vec::new();
    let mut arms = Vec::new();
    for &b in &on_line {
        for k in children(c, b) {
            if on_line.contains(&k) {
                continue;
            }
            let out = (c.skeleton.bones[k].tail - c.skeleton.bones[b].head).normalized();
            let ch = chain_toward(c, k, out, &on_line);
            let has_foot = subtree(c, k).iter().any(|x| c.feet.contains(x));
            if has_foot {
                legs.push(ch);
            } else {
                arms.push(ch);
            }
        }
    }
    // Standing on nothing the profile found is not floating when the body
    // stands upright (a robed figure: its legs are under the cloth) or a
    // side chain from a raised body reaches down to the ground (legs whose
    // feet went unread).
    let upright = match (front.first(), front.last()) {
        (Some(&a), Some(&z)) => {
            let d = c.skeleton.bones[z].tail - c.skeleton.bones[a].head;
            d.z > (d.x * d.x + d.y * d.y).sqrt()
        }
        _ => false,
    };
    let low = |z: f64, share: f64| z <= c.ground + share * c.height;
    let on_ground = arms.iter().any(|arm| {
        !low(c.skeleton.bones[arm[0]].head.z, 0.2)
            && arm.iter().any(|&b| low(c.skeleton.bones[b].tail.z, 0.05))
    });
    Body {
        floats: c.feet.is_empty() && !upright && !on_ground,
        front,
        back,
        legs,
        arms,
        held,
        size,
    }
}

fn dir_of(c: &Creature, b: usize) -> Vec3 {
    let bone = &c.skeleton.bones[b];
    (bone.tail - bone.head).normalized()
}

/// The world axis turning bone `b` so its tip moves toward `want`; when the
/// bone already points along `want` (or against it), toward `fallback`.
fn axis_toward(c: &Creature, b: usize, want: Vec3, fallback: Vec3) -> Vec3 {
    let d = dir_of(c, b);
    let a = d.cross(want);
    if a.length() >= 0.25 {
        return a.normalized();
    }
    let f = d.cross(fallback);
    if f.length() > 1e-6 {
        f.normalized()
    } else {
        left_of(c)
    }
}

/// How an idle breathes and stands. [`IdleStyle::default`] is the idle's
/// own look: one 3 s breath a loop, the chest 3°, the neck and head
/// looking 8° about.
#[derive(Clone, Debug, PartialEq)]
pub struct IdleStyle {
    /// One breath, seconds.
    pub period: f64,
    /// Breaths in one loop; the head looks about once a loop.
    pub breaths: usize,
    /// How far the free front chain below the neck rises, degrees in all.
    pub breath: f64,
    /// How far the neck and head turn, degrees in all.
    pub sway: f64,
    /// How far the arms (wings, fins) swing with each breath, degrees;
    /// `None`: 4, or 14 for a body that stands on nothing.
    pub arm_breath: Option<f64>,
    /// Arms hanging relaxed instead of in their rest pose.
    pub relax: Option<ArmRelax>,
}

impl Default for IdleStyle {
    fn default() -> Self {
        IdleStyle {
            period: 3.0,
            breaths: 1,
            breath: 3.0,
            sway: 8.0,
            arm_breath: None,
            relax: None,
        }
    }
}

impl IdleStyle {
    /// Frames in one loop at `fps`.
    pub fn frames(&self, fps: f64) -> usize {
        (self.period * self.breaths.max(1) as f64 * fps)
            .round()
            .max(1.0) as usize
    }
}

/// A relaxed hang for the arms of an idle: a rig's rest pose holds them out
/// (an A- or T-pose), which reads stiff in a standing creature.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArmRelax {
    /// Lower each upper arm to this angle from straight down, degrees
    /// (an arm already lower stays); `None` keeps its height.
    pub out: Option<f64>,
    /// Bend each elbow forward, degrees.
    pub bend: f64,
    /// Turn the palms in toward the body, degrees, spread over the upper
    /// arm (35%), the forearm (55%) and the hand (10%).
    pub pronate: f64,
}

/// An arm's upper arm, forearm and hand: a chain of four bones or more
/// starts at a shoulder (a clavicle), which stays.
fn arm_parts(arm: &[usize]) -> (usize, Option<usize>, Option<usize>) {
    let k = usize::from(arm.len() >= 4);
    (arm[k], arm.get(k + 1).copied(), arm.get(k + 2).copied())
}

/// Pose one relaxed arm: the palms turned in, the upper arm lowered (and
/// `swing` degrees lower still, its breath), the elbow bent forward.
fn relax_arm(c: &Creature, p: &mut Poser, arm: &[usize], relax: &ArmRelax, swing: f64) {
    let up = Vec3::new(0.0, 0.0, 1.0);
    let down = up.scale(-1.0);
    let (upper, fore, hand) = arm_parts(arm);
    // +1 on the creature's left, -1 on its right; the palms turn the
    // mirror way on each side.
    let side = if (c.skeleton.bones[upper].head - c.skeleton.bones[c.root()].head).dot(left_of(c))
        >= 0.0
    {
        1.0
    } else {
        -1.0
    };
    let out_dir = left_of(c).scale(side);
    let d = dir_of(c, upper);
    let drop = relax.out.map_or(0.0, |want| {
        let out = detmath::atan2(d.dot(out_dir), d.dot(down)).to_degrees();
        (out - want).max(0.0)
    });
    // Turning about it takes the arm from out at the side toward down.
    let lower = out_dir.cross(down).normalized();
    let twist = |share: f64| side * relax.pronate * share;
    p.add(upper, d, twist(0.35));
    // The elbow bends about the creature's side axis as the dropped upper
    // arm carries it: the axis given to the poser is in the upper arm's
    // turned frame, so the bend is the same at any drop.
    let carried = Quat::from_axis_angle(lower, drop.to_radians())
        .mul(Quat::from_axis_angle(d, twist(0.35).to_radians()));
    p.add(upper, lower, drop + swing);
    if let Some(fore) = fore {
        let bend_axis = carried
            .conj()
            .rotate_vec(down.cross(c.forward).normalized());
        p.add(fore, dir_of(c, fore), twist(0.55));
        p.add(fore, bend_axis, relax.bend);
    }
    if let Some(hand) = hand {
        p.add(hand, dir_of(c, hand), twist(0.10));
    }
}

/// Standing and breathing, looping, `style.frames(fps)` long: the free part
/// of the front chain rises and falls, the head looks about, a tail sways,
/// arms and wings hang and stir (or hang relaxed and swing a little with
/// each breath, `style.relax`). A body that stands on nothing sways along
/// its whole length and beats its fins or wings.
pub fn idle(c: &Creature, body: &Body, style: &IdleStyle, fps: f64) -> Clip {
    let up = Vec3::new(0.0, 0.0, 1.0);
    let down = up.scale(-1.0);
    let front = body.free_front();
    let back = body.free_back();
    // The head is the top of the free front: the bones past it (a snout, a
    // jaw hanging forward) go where it turns them. A floating body's front
    // runs level, so there it is the tip.
    let rise = |b: usize| c.skeleton.bones[b].head.z;
    let peak = front
        .iter()
        .map(|&b| rise(b))
        .fold(f64::NEG_INFINITY, f64::max);
    let end = if body.floats {
        front.len()
    } else {
        front
            .iter()
            .rposition(|&b| rise(b) >= peak - 0.02 * body.size)
            .map_or(0, |i| i + 1)
    };
    let frames = style.frames(fps);
    let breaths = style.breaths.max(1) as f64;
    let mut out = Vec::with_capacity(frames);
    for f in 0..frames {
        let t = f as f64 / frames as f64;
        let s1 = detmath::sin(TAU * t * breaths);
        let mut p = Poser::new(c);
        if let Some(&head) = front.get(end.wrapping_sub(1)) {
            // the body below the neck breathes; the neck and head look about
            let look = if end >= 3 { 2 } else { 1 };
            let (chest, neck) = front[..end].split_at(end - look);
            // (breathing in, an upright chest leans forward a little)
            if !chest.is_empty() {
                p.pitch_chain(chest, -style.breath * s1);
            }
            p.yaw_chain(neck, style.sway * detmath::sin(TAU * t + 0.6));
            // the head keeps its gaze as the chest moves
            p.pitch(head, style.breath * 2.5 / 3.0 * s1);
        }
        for (i, &b) in back.iter().enumerate() {
            let k = back.len() as f64;
            p.yaw(b, 14.0 / k * detmath::sin(TAU * t - 0.45 * i as f64));
        }
        if body.floats {
            // the whole body sways as it hangs in the water or the air
            for (i, &b) in body.front.iter().enumerate().skip(1) {
                p.yaw(b, 3.0 * detmath::sin(TAU * t + 0.5 * i as f64));
            }
        }
        let amount = style
            .arm_breath
            .unwrap_or(if body.floats { 14.0 } else { 4.0 });
        for (k, arm) in body.arms.iter().enumerate() {
            if let Some(relax) = &style.relax {
                relax_arm(c, &mut p, arm, relax, amount * s1);
                continue;
            }
            let phase = if k % 2 == 0 { 0.0 } else { 0.5 };
            let top = arm[0];
            p.add(
                top,
                axis_toward(c, top, up, c.forward),
                amount * detmath::sin(TAU * (t * breaths + phase)),
            );
            if let Some(&elbow) = arm.get(1) {
                p.add(elbow, axis_toward(c, elbow, down, c.forward), 3.0 * s1);
            }
        }
        out.push(p.frame());
    }
    Clip {
        fps,
        skeleton: c.skeleton.clone(),
        frames: out,
    }
}

/// A strike, `frames` long at `fps`, from rest to rest: rear back (the
/// free front chain lifts, the arms draw back and up, a tail rises), then
/// throw forward (the front chain and head drive forward and down, the
/// arms swing through), and recover. A body standing on five legs or more
/// and no arms strikes with its front pair; a body on nothing lunges
/// forward as a whole.
pub fn attack(c: &Creature, body: &Body, frames: usize, fps: f64) -> Clip {
    let up = Vec3::new(0.0, 0.0, 1.0);
    let left = left_of(c);
    let strikers = body.strikers(c);
    // a striking leg leaves the ground, and what only it held is free
    let held = body.held_without(c, &strikers);
    let front: Vec<usize> = body.front.iter().copied().filter(|&b| !held[b]).collect();
    let back: Vec<usize> = body.back.iter().copied().filter(|&b| !held[b]).collect();
    let mut out = Vec::with_capacity(frames);
    for f in 0..frames {
        let t = if frames > 1 {
            f as f64 / (frames - 1) as f64
        } else {
            0.0
        };
        let rear = smooth(t / 0.35) * (1.0 - smooth((t - 0.35) / 0.15));
        let strike = smooth((t - 0.35) / 0.15) * (1.0 - smooth((t - 0.55) / 0.45));
        let mut p = Poser::new(c);
        if let Some((head, rest)) = front.split_last() {
            if !rest.is_empty() {
                p.pitch_chain(rest, 18.0 * rear - 32.0 * strike);
            }
            p.pitch(*head, 12.0 * rear - 18.0 * strike);
        }
        if !back.is_empty() {
            // the tail goes against the body: down as it rears, up as it strikes
            p.pitch_chain(&back, -8.0 * rear + 14.0 * strike);
        }
        // The second striker of a pair follows a beat later (its strike
        // starts at 0.45, not 0.35) at 40% of the swing: one claw leads, as
        // a swipe does. A mirror-image strike also hid a left-right swap
        // from the blind judge (a held-out creature, 2026-11-18). Wings
        // still beat together.
        let strike_late = smooth((t - 0.45) / 0.15) * (1.0 - smooth((t - 0.65) / 0.35));
        for (k, arm) in strikers.iter().enumerate() {
            let top = arm[0];
            let tip_idx = arm.last().copied().unwrap_or(top);
            let tip = c.skeleton.bones[tip_idx].tail;
            let reach = (tip - c.skeleton.bones[top].head).normalized();
            let sideways = reach.dot(left).abs() > 0.55;
            let (gain, s) = if k == 0 || sideways {
                (1.0, strike)
            } else {
                (0.4, strike_late)
            };
            // Every striking limb swings in its own side's upright plane
            // (about the left-right axis), so it never crosses the body:
            // drawn back as the body rears, then swung through.
            p.pitch(top, gain * (-30.0 * rear + 60.0 * s));
            if let Some(&elbow) = arm.get(1) {
                p.pitch(elbow, gain * (25.0 * rear - 10.0 * s));
            }
            // A limb held out sideways (a wing, a fin) also beats: up as the
            // body rears, down through the strike.
            if sideways {
                p.add(
                    top,
                    axis_toward(c, top, up, c.forward),
                    45.0 * rear - 45.0 * strike,
                );
            }
        }
        if body.floats {
            // the whole body goes with the strike, and draws back before it
            p.shift = c.forward.scale(body.size * (0.22 * strike - 0.06 * rear));
            for &b in body.front.iter().skip(1) {
                p.pitch(b, -6.0 * strike);
            }
        }
        out.push(p.frame());
    }
    Clip {
        fps,
        skeleton: c.skeleton.clone(),
        frames: out,
    }
}

/// A test clip, never shipped: each side limb in turn (legs too, lifted
/// off the ground) swings forward and out to its own side, folds, and
/// comes back, `frames_each` frames a limb. Filmed beside the same rig with
/// its limbs swapped, it shows whether a swap can be seen at all (gate 6's
/// planted case): a limb's skin hung on its mirror partner's bones moves
/// just like the real thing when it only swings forward (the two pivots
/// differ only along that axis), and goes through the body when it swings
/// out.
pub fn sweep(c: &Creature, body: &Body, frames_each: usize, fps: f64) -> Clip {
    let up = Vec3::new(0.0, 0.0, 1.0);
    let left = left_of(c);
    let mid = c
        .skeleton
        .bones
        .iter()
        .map(|b| b.head.dot(left))
        .sum::<f64>()
        / c.skeleton.len().max(1) as f64;
    let mut limbs: Vec<&Vec<usize>> = body.legs.iter().chain(body.arms.iter()).collect();
    limbs.sort_by_key(|l| l[0]);
    let mut out = Vec::with_capacity(frames_each * limbs.len().max(1));
    for limb in &limbs {
        let Some(&tip_idx) = limb.last() else {
            continue;
        };
        let tip = c.skeleton.bones[tip_idx].tail;
        let outward = if tip.dot(left) >= mid {
            left
        } else {
            left.scale(-1.0)
        };
        for f in 0..frames_each {
            let t = f as f64 / frames_each as f64;
            let s = detmath::sin(std::f64::consts::PI * t);
            let mut p = Poser::new(c);
            let top = limb[0];
            p.add(top, axis_toward(c, top, c.forward, up), 30.0 * s);
            p.add(top, axis_toward(c, top, outward, up), 30.0 * s);
            if let Some(&mid_bone) = limb.get(1) {
                p.add(mid_bone, axis_toward(c, mid_bone, up, c.forward), 30.0 * s);
            }
            out.push(p.frame());
        }
    }
    if out.is_empty() {
        out.push(Poser::new(c).frame());
    }
    Clip {
        fps,
        skeleton: c.skeleton.clone(),
        frames: out,
    }
}

/// Trace a leg chain down to its actual foot bone in `c.feet` when the leg
/// subtree forks near the foot; otherwise keep `leg` as read.
fn leg_chain_to_foot(c: &Creature, leg: &[usize]) -> Vec<usize> {
    let top = leg[0];
    if let Some(&last) = leg.last() {
        if c.feet.contains(&last) {
            return leg.to_vec();
        }
    }
    let sub = subtree(c, top);
    if let Some(&foot) = c.feet.iter().filter(|f| sub.contains(f)).min_by(|a, b| {
        c.skeleton.bones[**a]
            .tail
            .z
            .total_cmp(&c.skeleton.bones[**b].tail.z)
            .then(a.cmp(b))
    }) {
        let mut chain = vec![foot];
        let mut cur = foot;
        while cur != top {
            let Some(p) = c.skeleton.bones[cur].parent else {
                break;
            };
            chain.push(p);
            cur = p;
        }
        chain.reverse();
        return chain;
    }
    leg.to_vec()
}

/// Index in `chain` where the rigid flat foot starts. A plantigrade 4+ bone
/// leg ending in `[..., Foot, ToeBase]` keeps both foot bones flat as one
/// block so the upper leg solves cleanly to the ankle.
fn foot_start_of(c: &Creature, chain: &[usize]) -> usize {
    let n = chain.len();
    if n < 4 {
        return n.saturating_sub(1);
    }
    let sk = &c.skeleton;
    let pen = &sk.bones[chain[n - 2]];
    let tip = &sk.bones[chain[n - 1]];
    let top = &sk.bones[chain[0]];
    let pen_len = (pen.tail - pen.head).length();
    let pen_dz = (pen.head.z - pen.tail.z).abs();
    let total_drop = (top.head.z - tip.tail.z).max(1e-6);
    let pen_above = pen.head.z - tip.tail.z;
    if pen_len > 1e-6 && pen_dz < 0.75 * pen_len && pen_above < 0.25 * total_drop {
        n - 2
    } else {
        n - 1
    }
}

/// Solve one biped/monster leg onto `contact` preserving every bone length:
/// exact 2-bone IK when `m == 2` (avoiding collinear knee lock on straight
/// rest legs) and bend-initialized FABRIK for longer chains, then aimed via
/// `gait::apply_leg_pts`.
fn solve_biped_leg(c: &Creature, rig: &LegRig, quats: &mut [Quat], shift: Vec3, contact: Vec3) {
    let sk = &c.skeleton;
    let m = rig.segs.len();
    if m == 0 {
        return;
    }
    for &b in &rig.bones {
        quats[b] = Quat::IDENTITY;
    }
    let posed = fk(sk, &make_frame(c, quats, shift));
    let mut pts: Vec<Vec3> = rig.bones[..=m].iter().map(|&b| posed[b].head).collect();
    let lens: Vec<f64> = rig.segs.iter().map(|s| s.length()).collect();
    let hip = pts[0];
    let mut ankle = contact - rig.paw_vec;
    let far = (ankle - hip).length();
    if far > 0.99 * rig.reach {
        ankle = hip + (ankle - hip).scale(0.99 * rig.reach / far);
    }

    let rest_pts: Vec<Vec3> = rig.bones[..=m].iter().map(|&b| sk.bones[b].head).collect();
    let rest_chord = rest_pts[m] - rest_pts[0];
    let rest_dir = rest_chord.normalized();
    let mut cum = vec![0.0; m + 1];
    for k in 0..m {
        cum[k + 1] = cum[k] + lens[k];
    }
    let total = cum[m].max(1e-9);
    let mut rest_bends = vec![Vec3::ZERO; m + 1];
    let mut max_bend = 0.0_f64;
    for k in 1..m {
        let frac = cum[k] / total;
        let on_line = rest_pts[0] + rest_chord.scale(frac);
        let raw = rest_pts[k] - on_line;
        let perp = raw - rest_dir.scale(raw.dot(rest_dir));
        max_bend = max_bend.max(perp.length());
        rest_bends[k] = perp;
    }
    let d = if (ankle - hip).length() > 1e-9 {
        (ankle - hip).normalized()
    } else {
        Vec3::new(0.0, 0.0, -1.0)
    };
    let perp_to = |v: Vec3| -> Vec3 { v - d.scale(v.dot(d)) };

    if m == 1 {
        pts[0] = hip;
        pts[1] = hip + d.scale(lens[0]);
    } else if m == 2 {
        let (l0, l1) = (lens[0], lens[1]);
        let min_d = (l0 - l1).abs() + 1e-4;
        let max_d = (0.995 * (l0 + l1)).max(min_d);
        let dist = (ankle - hip).length().clamp(min_d, max_d);
        let a = (l0 * l0 - l1 * l1 + dist * dist) / (2.0 * dist);
        let h = (l0 * l0 - a * a).max(0.0).sqrt();
        let hint = if max_bend >= 0.03 * rig.reach {
            rest_bends[1]
        } else {
            c.forward
        };
        let p = perp_to(hint);
        let pole = if p.length() > 1e-6 {
            p.normalized()
        } else {
            let f = perp_to(c.forward);
            if f.length() > 1e-6 {
                f.normalized()
            } else {
                left_of(c)
            }
        };
        pts[0] = hip;
        pts[1] = hip + d.scale(a) + pole.scale(h);
        pts[2] = hip + d.scale(dist);
    } else {
        let fwd_perp = {
            let f = perp_to(c.forward);
            if f.length() > 1e-6 {
                f.normalized()
            } else {
                left_of(c)
            }
        };
        for k in 1..m {
            let frac = cum[k] / total;
            let offset = if max_bend >= 0.03 * rig.reach {
                perp_to(rest_bends[k])
            } else {
                fwd_perp.scale(0.10 * rig.reach * detmath::sin(std::f64::consts::PI * frac))
            };
            pts[k] = hip.lerp(ankle, frac) + offset;
        }
        for _ in 0..48 {
            pts[m] = ankle;
            for k in (0..m).rev() {
                pts[k] = pts[k + 1] + (pts[k] - pts[k + 1]).normalized().scale(lens[k]);
            }
            pts[0] = hip;
            for k in 0..m {
                pts[k + 1] = pts[k] + (pts[k + 1] - pts[k]).normalized().scale(lens[k]);
            }
        }
    }
    apply_leg_pts(c, rig, &posed, &pts, quats);
}

fn walk_biped(c: &Creature, body: &Body, fps: f64) -> Result<Stride, String> {
    let left = left_of(c);
    let up = Vec3::new(0.0, 0.0, 1.0);
    let mut legs: Vec<Vec<usize>> = body.legs.iter().map(|l| leg_chain_to_foot(c, l)).collect();
    for leg in &legs {
        if leg.len() < 2 {
            return Err("two-legged walk requires at least 2 bones per leg".into());
        }
    }
    // Order deterministically: left leg first, right leg second.
    legs.sort_by(|a, b| {
        let tip_dot = |ch: &Vec<usize>| {
            ch.last()
                .map_or(0.0, |&t| c.skeleton.bones[t].tail.dot(left))
        };
        tip_dot(b).total_cmp(&tip_dot(a)).then(a[0].cmp(&b[0]))
    });
    let rigs: Vec<LegRig> = legs
        .iter()
        .map(|l| leg_rig_bones(c, l, foot_start_of(c, l)))
        .collect();
    let hip = (rigs[0].drop + rigs[1].drop) * 0.5;
    if hip <= 1e-6 {
        return Err("two-legged walk requires legs with positive vertical drop".into());
    }

    let duty = 0.62;
    let offsets = [0.0, 0.5];
    let froude = 0.20;
    let stride_in_hips = 1.4;
    let full_speed = (froude * 9.81 * hip).sqrt();
    let frames = ((stride_in_hips * hip / full_speed) * fps)
        .round()
        .max(16.0) as usize;
    let period = frames as f64 / fps;

    let crouch = 0.075 * hip;
    let bob = 0.025 * hip;
    let lat_shift = 0.025 * hip;
    let phase_shift = 0.5 * duty - 0.25;
    let z_shift_at = |t: f64| -crouch - bob * detmath::cos(2.0 * TAU * (t - phase_shift));
    let lat_at = |t: f64| lat_shift * detmath::sin(TAU * (t - phase_shift));

    let mut half_reach = f64::INFINITY;
    for (rig, off) in rigs.iter().zip(offsets) {
        let top = rig.bones[0];
        let ankle_bone = rig.bones[rig.segs.len()];
        let rest_off = c.skeleton.bones[ankle_bone].head - c.skeleton.bones[top].head;
        let rest_fwd = rest_off.dot(c.forward);
        let rest_lat = rest_off.dot(left);
        for k in 0..=16 {
            let u = k as f64 / 16.0;
            let s = 1.0 - 2.0 * u;
            if s.abs() < 1e-6 {
                continue;
            }
            let phase = u * duty;
            let t = (phase - off).rem_euclid(1.0);
            let dz = (rig.drop + z_shift_at(t)).max(0.0);
            let dl = rest_lat - lat_at(t);
            let avail_sq = (0.97 * rig.reach).powi(2) - dz * dz - dl * dl;
            let avail = avail_sq.max(0.0).sqrt();
            let max_h = ((avail - s.signum() * rest_fwd) / s.abs()).max(0.0);
            half_reach = half_reach.min(max_h);
        }
    }
    let stance = (duty * stride_in_hips * hip).min(2.0 * half_reach);
    if stance <= 1e-6 {
        return Err("legs cannot clear a stride without stretching".into());
    }
    let speed = stance / (duty * period);
    let half = 0.5 * stance;
    let lift = (0.14 * hip).max(0.055 * c.height).min(0.45 * hip);
    let swing_time = (1.0 - duty) * period;

    let free_front = body.free_front();
    let free_back = body.free_back();
    let legs_mid = 0.5
        * (c.skeleton.bones[legs[0][0]].head.dot(left)
            + c.skeleton.bones[legs[1][0]].head.dot(left));

    let mut out = Vec::with_capacity(frames);
    for f in 0..frames {
        let t = f as f64 / frames as f64;
        let mut p = Poser::new(c);
        let step_cos = detmath::cos(TAU * t);
        let bob_cos = detmath::cos(2.0 * TAU * (t - phase_shift));
        if let Some((head, rest)) = free_front.split_last() {
            if !rest.is_empty() {
                p.yaw_chain(rest, 6.0 * step_cos);
                p.pitch_chain(rest, 2.0 * bob_cos);
            }
            p.yaw(*head, -4.0 * step_cos);
            p.pitch(*head, -2.5 * bob_cos);
        }
        for (i, &b) in free_back.iter().enumerate() {
            let k = free_back.len() as f64;
            p.yaw(b, 14.0 / k * detmath::sin(TAU * t - 0.4 * i as f64));
        }
        // Free arms counter-swing in opposite phase to their ipsilateral leg.
        for arm in &body.arms {
            let top = arm[0];
            let tip = arm.last().copied().unwrap_or(top);
            let arm_side = 0.5
                * (c.skeleton.bones[top].head.dot(left) + c.skeleton.bones[tip].tail.dot(left))
                - legs_mid;
            let leg_off = if arm_side >= 0.0 {
                offsets[0]
            } else {
                offsets[1]
            };
            let swing = -detmath::cos(TAU * (t + leg_off));
            p.add(top, axis_toward(c, top, c.forward, up), 20.0 * swing);
            if let Some(&elbow) = arm.get(1) {
                let elbow_deg = if arm.len() >= 4 {
                    10.0 * swing
                } else {
                    10.0 * swing.max(0.0) + 4.0 * swing
                };
                p.add(elbow, axis_toward(c, elbow, c.forward, up), elbow_deg);
            }
        }
        p.shift = left.scale(lat_at(t)) + up.scale(z_shift_at(t));
        let (mut quats, shift) = (p.quats, p.shift);
        for (rig, off) in rigs.iter().zip(offsets) {
            let phase = (t + off).fract();
            let (along, height) = if phase < duty {
                (half - stance * (phase / duty), 0.0)
            } else {
                let u = (phase - duty) / (1.0 - duty);
                let (u2, u3) = (u * u, u * u * u);
                let slope = -speed * swing_time;
                let x = (2.0 * u3 - 3.0 * u2 + 1.0) * -half
                    + (u3 - 2.0 * u2 + u) * slope
                    + (-2.0 * u3 + 3.0 * u2) * half
                    + (u3 - u2) * slope;
                (x, lift * 0.5 * (1.0 - detmath::cos(TAU * u)))
            };
            let contact = rig.contact + c.forward.scale(along) + up.scale(height);
            solve_biped_leg(c, rig, &mut quats, shift, contact);
        }
        out.push(make_frame(c, &quats, shift));
    }
    Ok(Stride {
        clip: Clip {
            fps,
            skeleton: c.skeleton.clone(),
            frames: out,
        },
        speed,
        period,
        duty,
        stance,
    })
}

fn walk_legless(c: &Creature, body: &Body, fps: f64) -> Result<Stride, String> {
    let mut chain: Vec<usize> = Vec::new();
    if !body.back.is_empty() {
        for &b in body.front.iter().rev() {
            chain.push(b);
        }
        for &b in &body.back {
            if !chain.contains(&b) {
                chain.push(b);
            }
        }
    } else if let (Some(&first), Some(&last)) = (body.front.first(), body.front.last()) {
        let first_fwd = c.skeleton.bones[first].head.dot(c.forward);
        let last_fwd = c.skeleton.bones[last].tail.dot(c.forward);
        if first_fwd > last_fwd + 1e-6 {
            chain.extend_from_slice(&body.front);
        } else {
            chain.extend(body.front.iter().rev().copied());
        }
    }
    let movable: usize = chain.iter().filter(|&&b| !body.held[b]).count();
    if chain.len() < 3 || movable < 2 {
        return Err(format!(
            "legless walk requires at least 3 body bones and 2 movable segments (found {} bones, {} movable)",
            chain.len(),
            movable
        ));
    }

    let up = Vec3::new(0.0, 0.0, 1.0);
    let left = left_of(c);
    let root = c.root();
    let speed = (0.6 * body.size).max(0.15);
    let target_period = (0.8 + 0.35 * body.size).clamp(0.75, 1.5);
    let frames = (target_period * fps).round().max(16.0) as usize;
    let period = frames as f64 / fps;
    let stance = speed * period;

    let wave_k = 0.9 * std::f64::consts::PI;
    let n = chain.len();
    let base_amp = (72.0 / n as f64).clamp(6.0, 18.0);

    let mut out = Vec::with_capacity(frames);
    for f in 0..frames {
        let t = f as f64 / frames as f64;
        let mut p = Poser::new(c);
        for (i, &b) in chain.iter().enumerate() {
            if body.held[b] {
                continue;
            }
            let s = i as f64 / (n - 1) as f64;
            let mut amp = base_amp * (0.3 + 0.9 * s);
            if b == root {
                amp = amp.min(14.0);
            }
            let angle = amp * detmath::sin(TAU * t - wave_k * s);
            let axis = axis_toward(c, b, left, up);
            p.add(b, axis, angle);
        }
        for arm in &body.arms {
            let top = arm[0];
            p.add(
                top,
                axis_toward(c, top, up, c.forward),
                20.0 * detmath::sin(TAU * t),
            );
            p.add(
                top,
                axis_toward(c, top, c.forward, up),
                10.0 * detmath::cos(TAU * t),
            );
            if let Some(&elbow) = arm.get(1) {
                p.add(
                    elbow,
                    axis_toward(c, elbow, up, c.forward),
                    12.0 * detmath::sin(TAU * t - 0.8),
                );
            }
        }
        out.push(p.frame());
    }
    Ok(Stride {
        clip: Clip {
            fps,
            skeleton: c.skeleton.clone(),
            frames: out,
        },
        speed,
        period,
        duty: 1.0,
        stance,
    })
}

/// The mirror pair of leg chains on the same body bone: two chains leave one
/// parent together, opposite sides, level. `None` when no such pair exists.
fn is_mirror_pair(c: &Creature, a: &[usize], b: &[usize]) -> bool {
    let left = left_of(c);
    let up = Vec3::new(0.0, 0.0, 1.0);
    let (ba, bb) = (&c.skeleton.bones[a[0]], &c.skeleton.bones[b[0]]);
    let (Some(pa), Some(pb)) = (ba.parent, bb.parent) else {
        return false;
    };
    if pa != pb {
        return false;
    }
    let span = (ba.head - bb.head).length();
    if span < 1e-9 {
        return false;
    }
    // Mirror sides of the parent: opposite lateral sides, mid near the parent.
    let sep = (ba.head - bb.head).dot(left);
    if sep.abs() < 0.03 * span {
        return false;
    }
    let mid = (ba.head + bb.head).scale(0.5);
    let parent = c.skeleton.bones[pa].head;
    let tol = 0.08 * span + 0.05 * c.height;
    (mid - parent).dot(left).abs() <= tol
        && (ba.head - bb.head).dot(up).abs() <= tol
        && (ba.head - bb.head).dot(c.forward).abs() <= tol
}

/// A chain too short to be a leg: one bone is a leaf stub, not a limb.
fn is_stub(chain: &[usize]) -> bool {
    chain.len() < 2
}

/// Whether a chain's tip reaches the floor (its tail at or barely above the
/// profile's ground plane, within 1% of the body's height).
fn tip_on_floor(c: &Creature, chain: &[usize]) -> bool {
    match chain.last() {
        Some(&t) => c.skeleton.bones[t].tail.z - c.ground <= 0.01 * c.height,
        None => false,
    }
}

/// One looping locomotion cycle on the spot for a non-quadruped creature:
/// alternating planted-foot walk for two-legged bodies (upright bipeds and
/// hunched long-armed monsters) or a traveling sinusoidal lateral S-wave for
/// legless bodies (serpents, wyrms, fish, cloaked spines).
///
/// A body read with more than two floor chains is walked on two legs only
/// when exactly one mirror pair of them stands on the floor and no other
/// floor-reaching limb has a mirror partner of its own (a single hand or
/// knuckle beside two legs, a stub the profile took for a foot). An arm
/// whose hand reaches the floor counts as a floor chain, so a quadruped
/// (two floor pairs, whatever its bones are named) and a four-limbed
/// knuckle-walker are refused here and left to the gait. A lone one-bone
/// stub is not a leg: the body is legless and takes the body wave.
pub fn walk_stride(c: &Creature, body: &Body, fps: f64) -> Result<Stride, String> {
    if !(fps > 0.0 && fps.is_finite()) {
        return Err("fps must be finite and > 0".into());
    }
    if body.legs.len() == 2 {
        return walk_biped(c, body, fps);
    }
    if body.floats || body.legs.is_empty() {
        return walk_legless(c, body, fps);
    }
    // Stub "legs" are not legs. Demote them (and unhold them) so they swing.
    let stubs: Vec<Vec<usize>> = body.legs.iter().filter(|l| is_stub(l)).cloned().collect();
    let real_legs: Vec<Vec<usize>> = body.legs.iter().filter(|l| !is_stub(l)).cloned().collect();
    if real_legs.is_empty() && !stubs.is_empty() {
        let held = body.held_without(c, &stubs);
        let legless = Body {
            legs: Vec::new(),
            arms: body.arms.iter().chain(stubs.iter()).cloned().collect(),
            held,
            ..body.clone()
        };
        return walk_legless(c, &legless, fps);
    }
    if real_legs.len() == 2 && stubs.len() == body.legs.len() - 2 {
        // A mirror pair of legs (plus maybe stubs): walk on it.
        if is_mirror_pair(c, &real_legs[0], &real_legs[1]) {
            let held = body.held_without(c, &stubs);
            let walker = Body {
                legs: real_legs,
                arms: body.arms.iter().chain(stubs.iter()).cloned().collect(),
                held,
                ..body.clone()
            };
            return walk_biped(c, &walker, fps);
        }
    }
    // More than two real floor chains: one mirror pair may still walk if no
    // other floor-reaching limb (arm or leg) has a mirror partner.
    let floor_arms: Vec<&Vec<usize>> = body.arms.iter().filter(|a| tip_on_floor(c, a)).collect();
    let mut pairs = 0usize;
    for i in 0..real_legs.len() {
        for j in (i + 1)..real_legs.len() {
            if is_mirror_pair(c, &real_legs[i], &real_legs[j]) {
                pairs += 1;
            }
        }
    }
    for i in 0..floor_arms.len() {
        for j in (i + 1)..floor_arms.len() {
            if is_mirror_pair(c, floor_arms[i], floor_arms[j]) {
                pairs += 1;
            }
        }
    }
    if pairs == 1 {
        // Exactly one mirror pair on the floor: is it a leg pair?
        let mut leg_pair: Option<(usize, usize)> = None;
        for i in 0..real_legs.len() {
            for j in (i + 1)..real_legs.len() {
                if is_mirror_pair(c, &real_legs[i], &real_legs[j]) {
                    leg_pair = Some((i, j));
                }
            }
        }
        if let Some((i, j)) = leg_pair {
            // The pair is the legs; at most one other limb may touch the
            // floor (a single hand or knuckle beside two legs). Two or more
            // is a quadruped's front pair (or a four-limb knuckle-walker),
            // however splayed its bones.
            let mut others: Vec<Vec<usize>> = Vec::new();
            for (k, l) in real_legs.iter().enumerate() {
                if k != i && k != j {
                    others.push(l.clone());
                }
            }
            for a in &floor_arms {
                others.push((*a).clone());
            }
            if others.len() <= 1 {
                let mut legs = vec![real_legs[i].clone(), real_legs[j].clone()];
                legs.sort_by(|a, b| {
                    let tip = |ch: &Vec<usize>| {
                        ch.last()
                            .map_or(0.0, |&t| c.skeleton.bones[t].tail.dot(left_of(c)))
                    };
                    tip(b).total_cmp(&tip(a)).then(a[0].cmp(&b[0]))
                });
                let demoted: Vec<Vec<usize>> = others;
                let held = body.held_without(c, &demoted);
                let mut arms: Vec<Vec<usize>> = body
                    .arms
                    .iter()
                    .filter(|a| !demoted.iter().any(|d| d[0] == a[0]))
                    .cloned()
                    .collect();
                arms.extend(demoted.iter().cloned());
                arms.extend(stubs.iter().cloned());
                let walker = Body {
                    legs,
                    arms,
                    held,
                    ..body.clone()
                };
                return walk_biped(c, &walker, fps);
            }
        }
    }
    Err(format!(
        "walk_stride supports two-legged or legless bodies; this body has {} legs",
        body.legs.len()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::{Bone, Frame, Pose, Skeleton};
    use crate::creature::rigcheck::{from_glb, Options};
    use crate::fixture::{humanoid, Naming};

    fn rest(n: usize) -> Frame {
        Frame {
            poses: vec![
                Pose {
                    loc: Vec3::ZERO,
                    quat: Quat::IDENTITY,
                };
                n
            ],
        }
    }

    fn turn_deg(q: Quat) -> f64 {
        (2.0 * detmath::acos(q.dot(Quat::IDENTITY).abs().min(1.0))).to_degrees()
    }

    fn biped() -> Creature {
        let doc = humanoid(Naming::Mixamo, false, false).unwrap();
        from_glb(
            &doc,
            &Options {
                forward: None,
                view_size: 64,
                name: "biped".into(),
            },
        )
        .unwrap()
        .creature
    }

    #[test]
    fn a_biped_reads_two_legs_two_arms_and_a_front_chain() {
        let c = biped();
        let b = read(&c);
        assert_eq!(b.legs.len(), 2, "{:?}", b);
        assert_eq!(b.arms.len(), 2, "{:?}", b);
        assert!(b.front.len() >= 3);
        // the hips hold the feet; the head doesn't
        assert!(b.held[b.front[0]]);
        assert!(!b.held[*b.front.last().unwrap()]);
    }

    #[test]
    fn the_clips_leave_planted_feet_where_they_are() {
        let c = biped();
        let b = read(&c);
        assert!(!c.feet.is_empty());
        let still = fk(&c.skeleton, &rest(c.skeleton.len()));
        for clip in [
            idle(&c, &b, &IdleStyle::default(), 24.0),
            attack(&c, &b, 24, 24.0),
        ] {
            for frame in &clip.frames {
                let posed = fk(&c.skeleton, frame);
                for &foot in &c.feet {
                    let d = (posed[foot].head - still[foot].head).length();
                    assert!(d < 1e-9, "a foot moved {} m", d);
                    assert!(frame.poses[foot].quat.dot(Quat::IDENTITY).abs() > 1.0 - 1e-12);
                }
            }
        }
    }

    #[test]
    fn the_attack_turns_a_joint_far_and_starts_and_ends_at_rest() {
        let c = biped();
        let b = read(&c);
        let clip = attack(&c, &b, 24, 24.0);
        let first = &clip.frames[0];
        let last = &clip.frames[clip.frames.len() - 1];
        for (a, z) in first.poses.iter().zip(&last.poses) {
            assert!(turn_deg(a.quat) < 0.5 && turn_deg(z.quat) < 2.0);
        }
        let most = clip
            .frames
            .iter()
            .flat_map(|fr| fr.poses.iter())
            .map(|p| turn_deg(p.quat))
            .fold(0.0, f64::max);
        assert!(most > 30.0, "largest turn {}", most);
    }

    /// A made-up knuckle-walker: a spine that wanders 2-4% sideways, long
    /// arms whose hands stand on the ground, short legs, a head held to one
    /// side.
    fn knuckle_walker() -> Creature {
        let b = |name: &str, parent: Option<usize>, h: [f64; 3], t: [f64; 3]| Bone {
            name: name.into(),
            parent,
            head: Vec3::new(h[0], h[1], h[2]),
            tail: Vec3::new(t[0], t[1], t[2]),
        };
        let bones = vec![
            b("hips", None, [-0.03, 0.10, 0.30], [-0.02, 0.09, 0.33]),
            b("spine1", Some(0), [-0.02, 0.09, 0.42], [0.0, 0.07, 0.53]),
            b("spine2", Some(1), [0.0, 0.07, 0.53], [0.03, 0.05, 0.64]),
            b("chest", Some(2), [0.03, 0.05, 0.64], [0.01, 0.0, 0.74]),
            b("arm1.L", Some(3), [0.18, -0.02, 0.62], [0.29, -0.03, 0.47]),
            b("arm2.L", Some(4), [0.29, -0.03, 0.47], [0.30, -0.15, 0.20]),
            b("hand.L", Some(5), [0.30, -0.15, 0.20], [0.28, -0.25, 0.0]),
            b(
                "arm1.R",
                Some(3),
                [-0.14, -0.04, 0.66],
                [-0.25, -0.04, 0.50],
            ),
            b(
                "arm2.R",
                Some(7),
                [-0.25, -0.04, 0.50],
                [-0.30, -0.15, 0.20],
            ),
            b("hand.R", Some(8), [-0.30, -0.15, 0.20], [-0.30, -0.25, 0.0]),
            b("neck", Some(3), [0.01, -0.06, 0.80], [0.09, -0.10, 0.92]),
            b("head", Some(10), [0.09, -0.10, 0.92], [0.15, -0.12, 0.96]),
            b("leg1.L", Some(0), [0.08, 0.12, 0.27], [0.15, 0.13, 0.15]),
            b("leg2.L", Some(12), [0.15, 0.13, 0.15], [0.15, 0.10, 0.0]),
            b("leg1.R", Some(0), [-0.12, 0.05, 0.28], [-0.16, 0.0, 0.15]),
            b("leg2.R", Some(14), [-0.16, 0.0, 0.15], [-0.17, -0.05, 0.0]),
        ];
        let skeleton = Skeleton { bones };
        let (lo, hi) = skeleton_bounds(&skeleton);
        crate::creature::profile::build(
            "knuckles",
            skeleton,
            vec![6, 9, 13, 15],
            Vec3::new(0.0, -1.0, 0.0),
            lo,
            hi,
            64,
        )
    }

    #[test]
    fn a_wandering_spine_is_still_the_spine_and_knuckles_strike() {
        let c = knuckle_walker();
        let b = read(&c);
        let name = |i: usize| c.skeleton.bones[i].name.as_str();
        let front: Vec<&str> = b.front.iter().map(|&i| name(i)).collect();
        assert_eq!(
            front,
            ["hips", "spine1", "spine2", "chest", "neck", "head"],
            "{:?}",
            b
        );
        assert_eq!(b.legs.len(), 4, "{:?}", b);
        assert!(b.arms.is_empty());
        // the hands are feet, so the chest is held for standing ...
        assert!(b.held[3]);
        // ... the arms strike, and with them off the ground the chest is free
        let s = b.strikers(&c);
        let tops: Vec<&str> = s.iter().map(|l| name(l[0])).collect();
        assert_eq!(tops.len(), 2);
        assert!(
            tops.contains(&"arm1.L") && tops.contains(&"arm1.R"),
            "{:?}",
            tops
        );
        let held = b.held_without(&c, &s);
        assert!(!held[3] && !held[1] && held[0]);
        let clip = attack(&c, &b, 24, 24.0);
        let most = clip
            .frames
            .iter()
            .flat_map(|fr| fr.poses.iter())
            .map(|p| turn_deg(p.quat))
            .fold(0.0, f64::max);
        assert!(most > 30.0, "largest turn {}", most);
        // the legs it stands on stay put through the attack
        let still = fk(&c.skeleton, &rest(c.skeleton.len()));
        for frame in &clip.frames {
            let posed = fk(&c.skeleton, frame);
            for foot in [13, 15] {
                assert!((posed[foot].head - still[foot].head).length() < 1e-9);
            }
        }
    }

    #[test]
    fn the_idle_loops() {
        let c = biped();
        let b = read(&c);
        let clip = idle(&c, &b, &IdleStyle::default(), 24.0);
        // one step past the last frame is the first again: the change from
        // the last to the first is no bigger than from one frame to the next
        let step = |a: &Frame, z: &Frame| {
            a.poses
                .iter()
                .zip(&z.poses)
                .map(|(p, q)| 1.0 - p.quat.dot(q.quat).abs())
                .fold(0.0, f64::max)
        };
        let wrap = step(&clip.frames[71], &clip.frames[0]);
        let inner = step(&clip.frames[0], &clip.frames[1]);
        assert!(wrap <= inner * 1.5 + 1e-12, "wrap {} inner {}", wrap, inner);
    }

    #[test]
    fn the_idle_turns_the_head_not_the_snout_hanging_past_it() {
        let mk = |name: &str, parent: Option<usize>, h: [f64; 3], t: [f64; 3]| Bone {
            name: name.into(),
            parent,
            head: Vec3::new(h[0], h[1], h[2]),
            tail: Vec3::new(t[0], t[1], t[2]),
        };
        // upright on two legs; the head tops the body and its snout runs
        // forward and down from there in three small bones
        let bones = vec![
            mk("hips", None, [0.0, 0.0, 1.0], [0.0, 0.0, 1.1]),
            mk("spine", Some(0), [0.0, 0.0, 1.1], [0.0, -0.05, 1.5]),
            mk("neck", Some(1), [0.0, -0.05, 1.5], [0.0, -0.1, 1.7]),
            mk("head", Some(2), [0.0, -0.1, 1.75], [0.0, -0.22, 1.66]),
            mk("snout1", Some(3), [0.0, -0.22, 1.66], [0.0, -0.35, 1.62]),
            mk("snout2", Some(4), [0.0, -0.35, 1.62], [0.0, -0.4, 1.55]),
            mk("snout3", Some(5), [0.0, -0.4, 1.55], [0.0, -0.42, 1.5]),
            mk("leg.L", Some(0), [0.15, 0.0, 1.0], [0.15, 0.0, 0.0]),
            mk("leg.R", Some(0), [-0.15, 0.0, 1.0], [-0.15, 0.0, 0.0]),
        ];
        let skeleton = Skeleton { bones };
        let (lo, hi) = skeleton_bounds(&skeleton);
        let c = crate::creature::profile::build(
            "snout",
            skeleton,
            vec![7, 8],
            Vec3::new(0.0, -1.0, 0.0),
            lo,
            hi,
            64,
        );
        let b = read(&c);
        assert_eq!(b.free_front(), vec![1, 2, 3, 4, 5, 6], "{:?}", b);
        let clip = idle(&c, &b, &IdleStyle::default(), 24.0);
        let most = |bone: usize| {
            clip.frames
                .iter()
                .map(|f| turn_deg(f.poses[bone].quat))
                .fold(0.0, f64::max)
        };
        // the neck and head look about; the snout goes where they turn it
        assert!(most(2) > 1.0 && most(3) > 1.0, "{} {}", most(2), most(3));
        for snout in 4..7 {
            assert!(most(snout) < 1e-9, "bone {} turns {}", snout, most(snout));
        }
    }

    #[test]
    fn a_styled_idle_breathes_as_often_as_asked_and_still_loops() {
        let c = biped();
        let b = read(&c);
        let style = IdleStyle {
            period: 1.5,
            breaths: 2,
            breath: 1.2,
            sway: 2.5,
            arm_breath: Some(0.0),
            relax: None,
        };
        let clip = idle(&c, &b, &style, 24.0);
        assert_eq!(clip.frames.len(), 72);
        // two breaths: the chest is back where it started half way through
        let chest = b.free_front()[0];
        let turn = |f: usize| clip.frames[f].poses[chest].quat;
        assert!(turn(0).angle_to(turn(36)) < 1e-9);
        assert!(turn(0).angle_to(turn(9)) > 0.1f64.to_radians());
        // no arm swing asked: the arms keep their rest pose
        for arm in &b.arms {
            for f in &clip.frames {
                assert!(f.poses[arm[0]].quat.angle_to(Quat::IDENTITY) < 1e-12);
            }
        }
    }

    #[test]
    fn relaxed_arms_hang_at_the_angle_asked_with_the_elbows_forward() {
        let c = biped();
        let b = read(&c);
        assert_eq!(b.arms.len(), 2);
        let style = IdleStyle {
            arm_breath: Some(0.0),
            relax: Some(ArmRelax {
                out: Some(20.0),
                bend: 15.0,
                pronate: 30.0,
            }),
            ..IdleStyle::default()
        };
        let clip = idle(&c, &b, &style, 24.0);
        let down = Vec3::new(0.0, 0.0, -1.0);
        let rest = fk(&c.skeleton, &rest(c.skeleton.len()));
        for frame in [&clip.frames[0], &clip.frames[40]] {
            let posed = fk(&c.skeleton, frame);
            for arm in &b.arms {
                let (upper, fore, _) = arm_parts(arm);
                let fore = fore.unwrap();
                let dir = (posed[fore].head - posed[upper].head).normalized();
                let from_down = detmath::acos(dir.dot(down)).to_degrees();
                let was =
                    detmath::acos((rest[fore].head - rest[upper].head).normalized().dot(down))
                        .to_degrees();
                assert!(was > 30.0, "the fixture's arms start out ({} deg)", was);
                assert!(
                    (from_down - 20.0).abs() < 1.0,
                    "upper arm {} deg from down",
                    from_down
                );
                // the forearm swings forward of the upper arm's line
                let hand = arm[arm.len() - 1];
                let reach = posed[hand].head - posed[fore].head;
                assert!(reach.dot(c.forward) > 0.0);
            }
        }
    }

    fn foot_world_track(c: &Creature, s: &Stride, foot: usize) -> Vec<Vec3> {
        let len = c.skeleton.bone_length(foot);
        s.clip
            .frames
            .iter()
            .enumerate()
            .map(|(f, frame)| {
                let posed = fk(&c.skeleton, frame);
                let tail = posed[foot].head + posed[foot].rot.mul_vec(Vec3::new(0.0, len, 0.0));
                tail + c.forward.scale(s.speed * f as f64 / s.clip.fps)
            })
            .collect()
    }

    fn assert_bone_lengths_preserved(c: &Creature, clip: &Clip) {
        for frame in &clip.frames {
            let posed = fk(&c.skeleton, frame);
            for (i, bone) in c.skeleton.bones.iter().enumerate() {
                if let Some(p) = bone.parent {
                    let rest_d = (bone.head - c.skeleton.bones[p].head).length();
                    let now_d = (posed[i].head - posed[p].head).length();
                    assert!(
                        (rest_d - now_d).abs() < 1e-6,
                        "bone {} stretched: rest {} now {}",
                        bone.name,
                        rest_d,
                        now_d
                    );
                }
            }
        }
    }

    fn hunched_monster() -> Creature {
        let mk = |name: &str, parent: Option<usize>, h: [f64; 3], t: [f64; 3]| Bone {
            name: name.into(),
            parent,
            head: Vec3::new(h[0], h[1], h[2]),
            tail: Vec3::new(t[0], t[1], t[2]),
        };
        // Forward = -Y, left = +X, Z up. Hunched forward torso, 2 bent legs,
        // 2 long hanging arms (not feet), and a short tail.
        let bones = vec![
            mk("hips", None, [0.0, 0.0, 0.85], [0.0, -0.05, 0.95]),
            mk("spine1", Some(0), [0.0, -0.05, 0.95], [0.0, -0.18, 1.15]),
            mk("chest", Some(1), [0.0, -0.18, 1.15], [0.0, -0.32, 1.32]),
            mk("neck", Some(2), [0.0, -0.32, 1.32], [0.0, -0.44, 1.40]),
            mk("head", Some(3), [0.0, -0.44, 1.40], [0.0, -0.58, 1.42]),
            mk("tail0", Some(0), [0.0, 0.05, 0.84], [0.0, 0.25, 0.78]),
            mk("tail1", Some(5), [0.0, 0.25, 0.78], [0.0, 0.45, 0.70]),
            // Left & right legs (thigh -> shin -> foot), slightly bent knee
            mk("thigh.L", Some(0), [0.14, 0.0, 0.82], [0.14, -0.08, 0.44]),
            mk("shin.L", Some(7), [0.14, -0.08, 0.44], [0.14, 0.02, 0.08]),
            mk("foot.L", Some(8), [0.14, 0.02, 0.08], [0.14, -0.12, 0.0]),
            mk("thigh.R", Some(0), [-0.14, 0.0, 0.82], [-0.14, -0.08, 0.44]),
            mk(
                "shin.R",
                Some(10),
                [-0.14, -0.08, 0.44],
                [-0.14, 0.02, 0.08],
            ),
            mk("foot.R", Some(11), [-0.14, 0.02, 0.08], [-0.14, -0.12, 0.0]),
            // Long hanging arms (not in feet)
            mk("arm1.L", Some(2), [0.22, -0.28, 1.28], [0.26, -0.30, 0.84]),
            mk("arm2.L", Some(13), [0.26, -0.30, 0.84], [0.26, -0.36, 0.42]),
            mk("hand.L", Some(14), [0.26, -0.36, 0.42], [0.26, -0.40, 0.26]),
            mk(
                "arm1.R",
                Some(2),
                [-0.22, -0.28, 1.28],
                [-0.26, -0.30, 0.84],
            ),
            mk(
                "arm2.R",
                Some(16),
                [-0.26, -0.30, 0.84],
                [-0.26, -0.36, 0.42],
            ),
            mk(
                "hand.R",
                Some(17),
                [-0.26, -0.36, 0.42],
                [-0.26, -0.40, 0.26],
            ),
        ];
        let sk = Skeleton { bones };
        let (lo, hi) = skeleton_bounds(&sk);
        crate::creature::profile::build(
            "hunched_monster",
            sk,
            vec![9, 12],
            Vec3::new(0.0, -1.0, 0.0),
            lo,
            hi,
            64,
        )
    }

    fn serpent(with_fins: bool) -> Creature {
        let mk = |name: &str, parent: Option<usize>, h: [f64; 3], t: [f64; 3]| Bone {
            name: name.into(),
            parent,
            head: Vec3::new(h[0], h[1], h[2]),
            tail: Vec3::new(t[0], t[1], t[2]),
        };
        let mut bones = vec![
            mk("seg0", None, [0.0, -0.6, 0.3], [0.0, -0.4, 0.3]),
            mk("seg1", Some(0), [0.0, -0.4, 0.3], [0.0, -0.2, 0.3]),
            mk("seg2", Some(1), [0.0, -0.2, 0.3], [0.0, 0.0, 0.3]),
            mk("seg3", Some(2), [0.0, 0.0, 0.3], [0.0, 0.2, 0.3]),
            mk("seg4", Some(3), [0.0, 0.2, 0.3], [0.0, 0.4, 0.3]),
            mk("seg5", Some(4), [0.0, 0.4, 0.3], [0.0, 0.6, 0.3]),
        ];
        if with_fins {
            bones.extend([
                mk("fin1.L", Some(1), [0.05, -0.3, 0.3], [0.3, -0.25, 0.3]),
                mk("fin2.L", Some(6), [0.3, -0.25, 0.3], [0.5, -0.2, 0.3]),
                mk("fin1.R", Some(1), [-0.05, -0.3, 0.3], [-0.3, -0.25, 0.3]),
                mk("fin2.R", Some(8), [-0.3, -0.25, 0.3], [-0.5, -0.2, 0.3]),
            ]);
        }
        let sk = Skeleton { bones };
        let (lo, hi) = skeleton_bounds(&sk);
        crate::creature::profile::build(
            "serpent",
            sk,
            vec![],
            Vec3::new(0.0, -1.0, 0.0),
            lo,
            hi,
            64,
        )
    }

    #[test]
    fn biped_walk_plants_feet_clears_ground_and_preserves_bones() {
        let c = biped();
        let b = read(&c);
        let s = walk_stride(&c, &b, 30.0).unwrap();
        let n = s.clip.frames.len();
        assert!(n >= 16);
        assert!((s.period - n as f64 / 30.0).abs() < 1e-12);
        assert!(s.duty >= 0.60 && s.duty <= 0.65);
        assert!(s.speed > 0.1 && s.stance > 0.15 * c.height);

        let left = left_of(&c);
        let mut feet = c.feet.clone();
        feet.sort_by(|a, bb| {
            c.skeleton.bones[*bb]
                .tail
                .dot(left)
                .total_cmp(&c.skeleton.bones[*a].tail.dot(left))
        });
        let tracks: Vec<Vec<Vec3>> = feet.iter().map(|&f| foot_world_track(&c, &s, f)).collect();

        // Double support: never both feet airborne on the same frame.
        #[allow(clippy::needless_range_loop)]
        for f in 0..n {
            let any_down = feet.iter().enumerate().any(|(i, &foot)| {
                let rest_z = c.skeleton.bones[foot].tail.z;
                tracks[i][f].z <= rest_z + 0.005 * c.height
            });
            assert!(any_down, "both feet airborne on frame {f}");
        }

        for (i, (&foot, off)) in feet.iter().zip([0.0, 0.5]).enumerate() {
            let track = &tracks[i];
            let down: Vec<Vec3> = (0..n)
                .filter(|f| (*f as f64 / n as f64 + off).fract() < s.duty)
                .map(|f| {
                    let lap = ((f as f64 / n as f64 + off).floor()) * s.speed * s.period;
                    track[f] - c.forward.scale(lap)
                })
                .collect();
            assert!(down.len() >= 4);
            let mean = down
                .iter()
                .fold(Vec3::ZERO, |a, v| a + *v)
                .scale(1.0 / down.len() as f64);
            let slide = down
                .iter()
                .map(|d| (*d - mean).length())
                .fold(0.0, f64::max);
            assert!(
                slide < 0.005 * c.height && slide <= 0.025,
                "foot {i} skated {slide} m"
            );
            let rest_z = c.skeleton.bones[foot].tail.z;
            let top = track.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
            let low = track.iter().map(|v| v.z).fold(f64::INFINITY, f64::min);
            assert!(
                top > rest_z + 0.03 * c.height,
                "foot {i} lift {}",
                top - rest_z
            );
            assert!(
                low >= rest_z - 0.005 * c.height,
                "foot {i} low {}",
                low - rest_z
            );
        }
        assert_bone_lengths_preserved(&c, &s.clip);

        // Byte-deterministic across repeated calls.
        let s2 = walk_stride(&c, &b, 30.0).unwrap();
        for (a, z) in s.clip.frames.iter().zip(&s2.clip.frames) {
            for (pa, pz) in a.poses.iter().zip(&z.poses) {
                assert_eq!(pa.quat, pz.quat);
                assert_eq!(pa.loc, pz.loc);
            }
        }
    }

    #[test]
    fn hunched_long_armed_monster_walks_with_arm_counter_swing() {
        let c = hunched_monster();
        let b = read(&c);
        assert_eq!(b.legs.len(), 2);
        assert_eq!(b.arms.len(), 2);
        let s = walk_stride(&c, &b, 24.0).unwrap();
        let n = s.clip.frames.len();
        assert!(n >= 16);
        assert_bone_lengths_preserved(&c, &s.clip);

        // Planted feet & swing clearance.
        let left_foot = c.skeleton.index("foot.L").unwrap();
        let right_foot = c.skeleton.index("foot.R").unwrap();
        for (foot, off) in [(left_foot, 0.0), (right_foot, 0.5)] {
            let track = foot_world_track(&c, &s, foot);
            let down: Vec<Vec3> = (0..n)
                .filter(|f| (*f as f64 / n as f64 + off).fract() < s.duty)
                .map(|f| {
                    let lap = ((f as f64 / n as f64 + off).floor()) * s.speed * s.period;
                    track[f] - c.forward.scale(lap)
                })
                .collect();
            let mean = down
                .iter()
                .fold(Vec3::ZERO, |a, v| a + *v)
                .scale(1.0 / down.len() as f64);
            let slide = down
                .iter()
                .map(|d| (*d - mean).length())
                .fold(0.0, f64::max);
            assert!(slide < 0.005 * c.height, "monster foot slide {slide}");
            let rest_z = c.skeleton.bones[foot].tail.z;
            let top = track.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
            let low = track.iter().map(|v| v.z).fold(f64::INFINITY, f64::min);
            assert!(top > rest_z + 0.03 * c.height);
            assert!(low >= rest_z - 0.005 * c.height);
        }

        // Visible arm swing (> 10 deg) and anti-phase to ipsilateral leg.
        let arm_l = c.skeleton.index("arm1.L").unwrap();
        let hand_l = c.skeleton.index("hand.L").unwrap();
        let max_arm_deg = s
            .clip
            .frames
            .iter()
            .map(|fr| turn_deg(fr.poses[arm_l].quat))
            .fold(0.0, f64::max);
        assert!(max_arm_deg > 10.0, "arm swing {max_arm_deg} deg");

        let rest_foot_fwd = c.skeleton.bones[left_foot].tail.dot(c.forward);
        let rest_hand_fwd = c.skeleton.bones[hand_l].tail.dot(c.forward);
        let corr: f64 = s
            .clip
            .frames
            .iter()
            .map(|fr| {
                let posed = fk(&c.skeleton, fr);
                let foot_tail = crate::clip::tail_world(&c.skeleton, &posed, left_foot);
                let hand_tail = crate::clip::tail_world(&c.skeleton, &posed, hand_l);
                (foot_tail.dot(c.forward) - rest_foot_fwd)
                    * (hand_tail.dot(c.forward) - rest_hand_fwd)
            })
            .sum();
        assert!(
            corr < 0.0,
            "arm should counter-swing ipsilateral leg: {corr}"
        );
    }

    #[test]
    fn a_leg_stub_is_not_a_leg_and_the_body_takes_the_wave() {
        // A legless body whose profile took one stray leaf bone on its side
        // for a foot: a one-bone "leg" swings with the arms and the body
        // still undulates.
        let mut c = serpent(false);
        let b = read(&c);
        assert_eq!(b.legs.len(), 0, "{:?}", b);
        let host = b.front[2];
        // A leaf bone sticking out sideways, its tail on the floor.
        let idx = c.skeleton.len();
        c.skeleton.bones.push(Bone {
            name: "stray".into(),
            parent: Some(host),
            head: c.skeleton.bones[host].head,
            tail: Vec3::new(0.4, c.skeleton.bones[host].head.y, 0.0),
        });
        c.feet = vec![idx];
        let b = read(&c);
        assert_eq!(
            b.legs.len(),
            1,
            "the stray bone should read as one leg: {:?}",
            b
        );
        assert_eq!(b.legs[0].len(), 1);
        let s = walk_stride(&c, &b, 24.0).expect("a one-bone stub is not a leg");
        assert!(s.clip.frames.len() >= 16);
        assert_bone_lengths_preserved(&c, &s.clip);
    }

    #[test]
    fn a_pair_of_legs_with_one_hand_on_the_floor_walks_a_pair_of_legs() {
        // A knuckling two-legged monster: two legs on the floor and one hand
        // also touching it (the profile read that hand as a third leg). The
        // legs pair, the hand does not: it is walked on the legs and the
        // hand swings.
        let c0 = hunched_monster();
        let mut c = c0.clone();
        let hand_l = c.skeleton.index("hand.L").unwrap();
        // Put hand.L's tail on the floor so the profile takes it for a foot.
        let mut bones = c.skeleton.bones.clone();
        bones[hand_l].tail.z = 0.0;
        c.skeleton = Skeleton { bones };
        c.feet = vec![
            c.skeleton.index("foot.L").unwrap(),
            c.skeleton.index("foot.R").unwrap(),
            hand_l,
        ];
        let b = read(&c);
        assert_eq!(b.legs.len(), 3, "{:?}", b);
        let s = walk_stride(&c, &b, 24.0).expect("one loose hand beside a leg pair should walk");
        assert!(s.clip.frames.len() >= 16);
        assert_bone_lengths_preserved(&c, &s.clip);
    }

    #[test]
    fn a_four_legged_body_is_still_refused_by_walk_stride() {
        // Two mirror pairs on the floor (a quadruped, whatever its bones are
        // named) stays with the gait: the fallback must not walk it on two.
        let kw = knuckle_walker();
        let b = read(&kw);
        assert_eq!(b.legs.len(), 4, "{:?}", b);
        assert!(walk_stride(&kw, &b, 24.0).is_err());
    }

    #[test]
    fn legless_serpent_produces_traveling_lateral_s_wave() {
        for with_fins in [false, true] {
            let c = serpent(with_fins);
            let b = read(&c);
            assert!(b.floats && b.legs.is_empty());
            let s = walk_stride(&c, &b, 24.0).unwrap();
            let n = s.clip.frames.len();
            assert!(n >= 16);
            assert!(s.speed > 0.1);
            assert!((s.period - n as f64 / 24.0).abs() < 1e-12);
            assert!((s.stance - s.speed * s.period).abs() < 1e-12);
            assert_bone_lengths_preserved(&c, &s.clip);

            let left = left_of(&c);
            // Clear lateral excursion (> 0.02 * body.size).
            let mut max_lat = 0.0_f64;
            let mut seg0_lat = Vec::with_capacity(n);
            let mut seg5_lat = Vec::with_capacity(n);
            for fr in &s.clip.frames {
                let posed = fk(&c.skeleton, fr);
                for i in 0..6 {
                    let tail = crate::clip::tail_world(&c.skeleton, &posed, i);
                    let lat = tail.dot(left);
                    max_lat = max_lat.max(lat.abs());
                    if i == 0 {
                        seg0_lat.push(lat);
                    }
                    if i == 5 {
                        seg5_lat.push(lat);
                    }
                }
            }
            assert!(
                max_lat > 0.02 * b.size,
                "lateral excursion {max_lat} vs size {}",
                b.size
            );

            // Traveling wave: tail peak lags head peak (not rigid in-phase wag).
            let peak_frame = |vals: &[f64]| -> usize {
                vals.iter()
                    .enumerate()
                    .max_by(|a, bb| a.1.total_cmp(bb.1))
                    .unwrap()
                    .0
            };
            let p0 = peak_frame(&seg0_lat);
            let p5 = peak_frame(&seg5_lat);
            let lag = (p5 + n - p0) % n;
            assert!(
                lag > 0 && lag < n / 2,
                "expected head-to-tail lag, got {lag}/{n}"
            );

            if with_fins {
                let fin_l = c.skeleton.index("fin1.L").unwrap();
                let fin_turn = s
                    .clip
                    .frames
                    .iter()
                    .map(|fr| turn_deg(fr.poses[fin_l].quat))
                    .fold(0.0, f64::max);
                assert!(fin_turn > 10.0, "fin turn {fin_turn}");
            }
        }
    }

    #[test]
    fn walk_stride_rejects_unsupported_and_degenerate_bodies() {
        // 4-legged body rejected by walk_stride (quadrupeds use gait::stride).
        let kw = knuckle_walker();
        assert!(walk_stride(&kw, &read(&kw), 24.0).is_err());

        // Single-legged body rejected.
        let mut one_leg = hunched_monster();
        one_leg.feet.truncate(1);
        assert!(walk_stride(&one_leg, &read(&one_leg), 24.0).is_err());

        // 1-bone and 2-bone legless skeletons rejected.
        for count in [1usize, 2] {
            let bones: Vec<Bone> = (0..count)
                .map(|i| Bone {
                    name: format!("b{i}"),
                    parent: if i == 0 { None } else { Some(i - 1) },
                    head: Vec3::new(0.0, i as f64 * 0.2, 0.2),
                    tail: Vec3::new(0.0, (i + 1) as f64 * 0.2, 0.2),
                })
                .collect();
            let sk = Skeleton { bones };
            let (lo, hi) = skeleton_bounds(&sk);
            let c = crate::creature::profile::build(
                "tiny",
                sk,
                vec![],
                Vec3::new(0.0, -1.0, 0.0),
                lo,
                hi,
                64,
            );
            assert!(walk_stride(&c, &read(&c), 24.0).is_err());
        }
    }

    #[test]
    fn asymmetric_arm_biped_keeps_spine_as_front_and_walks() {
        let mk = |name: &str, parent: Option<usize>, h: [f64; 3], t: [f64; 3]| Bone {
            name: name.into(),
            parent,
            head: Vec3::new(h[0], h[1], h[2]),
            tail: Vec3::new(t[0], t[1], t[2]),
        };
        // Forward = -Y, left = +X, Z up. Right arm reaches far sideways
        // (-0.42) while left arm stays tucked (+0.26), pulling global
        // min/max midpoint well off the hips (-0.01) and spine (~0.0).
        let bones = vec![
            mk("hips", None, [-0.01, 0.08, 0.35], [-0.01, 0.08, 0.36]),
            mk("spine1", Some(0), [0.00, 0.05, 0.46], [0.00, -0.04, 0.55]),
            mk("spine2", Some(1), [0.00, -0.04, 0.55], [0.01, -0.14, 0.62]),
            mk("chest", Some(2), [0.01, -0.14, 0.62], [0.00, -0.21, 0.61]),
            mk("arm1.L", Some(3), [0.12, -0.20, 0.59], [0.22, -0.16, 0.50]),
            mk("arm2.L", Some(4), [0.22, -0.16, 0.50], [0.26, -0.20, 0.20]),
            mk("hand.L", Some(5), [0.26, -0.20, 0.20], [0.24, -0.24, 0.08]),
            mk(
                "arm1.R",
                Some(3),
                [-0.12, -0.20, 0.61],
                [-0.26, -0.15, 0.54],
            ),
            mk(
                "arm2.R",
                Some(7),
                [-0.26, -0.15, 0.54],
                [-0.38, -0.17, 0.22],
            ),
            mk(
                "hand.R",
                Some(8),
                [-0.38, -0.17, 0.22],
                [-0.42, -0.22, 0.06],
            ),
            mk("tail1", Some(0), [0.00, 0.19, 0.35], [0.01, 0.34, 0.28]),
            mk("tail2", Some(10), [0.01, 0.34, 0.28], [0.00, 0.50, 0.14]),
            mk("thigh.L", Some(0), [0.09, 0.03, 0.29], [0.14, 0.04, 0.19]),
            mk("shin.L", Some(12), [0.14, 0.04, 0.19], [0.16, 0.16, 0.05]),
            mk("foot.L", Some(13), [0.16, 0.16, 0.05], [0.18, 0.12, 0.00]),
            mk("thigh.R", Some(0), [-0.11, 0.04, 0.30], [-0.16, 0.05, 0.20]),
            mk("shin.R", Some(15), [-0.16, 0.05, 0.20], [-0.18, 0.16, 0.04]),
            mk("foot.R", Some(16), [-0.18, 0.16, 0.04], [-0.20, 0.11, 0.00]),
        ];
        let sk = Skeleton { bones };
        let (lo, hi) = skeleton_bounds(&sk);
        let c = crate::creature::profile::build(
            "asym_biped",
            sk,
            vec![14, 17],
            Vec3::new(0.0, -1.0, 0.0),
            lo,
            hi,
            64,
        );
        let b = read(&c);
        let names = |ids: &[usize]| -> Vec<&str> {
            ids.iter()
                .map(|&i| c.skeleton.bones[i].name.as_str())
                .collect()
        };
        assert_eq!(names(&b.front), ["hips", "spine1", "spine2", "chest"]);
        assert_eq!(names(&b.back), ["tail1", "tail2"]);
        assert_eq!(b.legs.len(), 2, "{:?}", b);
        assert_eq!(b.arms.len(), 2, "{:?}", b);

        let stride = walk_stride(&c, &b, 24.0).expect("asymmetric biped should walk");
        assert!(stride.clip.frames.len() >= 16);
        assert_bone_lengths_preserved(&c, &stride.clip);
        let atk = attack(&c, &b, 24, 24.0);
        let most = atk
            .frames
            .iter()
            .flat_map(|fr| fr.poses.iter())
            .map(|p| turn_deg(p.quat))
            .fold(0.0, f64::max);
        assert!(most > 25.0, "expected active attack swing, got {most}");
    }

    #[test]
    fn off_center_root_never_lets_foot_leg_hijack_front_chain() {
        let mk = |name: &str, parent: Option<usize>, h: [f64; 3], t: [f64; 3]| Bone {
            name: name.into(),
            parent,
            head: Vec3::new(h[0], h[1], h[2]),
            tail: Vec3::new(t[0], t[1], t[2]),
        };
        // Root sits off-center (+0.11); one downward leg sits closer to x = 0
        // than the spine, and the spine leans slightly (+0.04) opposite a
        // leg (-0.04) relative to hips. Neither may pair nor hijack `front`.
        let bones = vec![
            mk("hips", None, [0.11, 0.02, 0.48], [0.11, 0.00, 0.52]),
            mk("spine1", Some(0), [0.15, 0.00, 0.58], [0.13, -0.06, 0.70]),
            mk("spine2", Some(1), [0.13, -0.06, 0.70], [0.11, -0.14, 0.80]),
            mk("chest", Some(2), [0.11, -0.14, 0.80], [0.11, -0.22, 0.86]),
            mk("arm1.L", Some(3), [0.28, -0.16, 0.80], [0.36, -0.20, 0.52]),
            mk("arm2.L", Some(4), [0.36, -0.20, 0.52], [0.38, -0.28, 0.24]),
            mk(
                "arm1.R",
                Some(3),
                [-0.08, -0.16, 0.78],
                [-0.20, -0.20, 0.50],
            ),
            mk(
                "arm2.R",
                Some(6),
                [-0.20, -0.20, 0.50],
                [-0.26, -0.26, 0.22],
            ),
            mk("thigh.L", Some(0), [0.23, 0.02, 0.42], [0.24, 0.08, 0.22]),
            mk("shin.L", Some(8), [0.24, 0.08, 0.22], [0.24, 0.04, 0.06]),
            mk("foot.L", Some(9), [0.24, 0.04, 0.06], [0.24, -0.04, 0.00]),
            mk("thigh.R", Some(0), [0.07, 0.00, 0.38], [0.02, 0.06, 0.20]),
            mk("shin.R", Some(11), [0.02, 0.06, 0.20], [0.01, 0.04, 0.05]),
            mk("foot.R", Some(12), [0.01, 0.04, 0.05], [0.01, -0.04, 0.00]),
        ];
        let sk = Skeleton { bones };
        let (lo, hi) = skeleton_bounds(&sk);
        let c = crate::creature::profile::build(
            "off_center_biped",
            sk,
            vec![10, 13],
            Vec3::new(0.0, -1.0, 0.0),
            lo,
            hi,
            64,
        );
        let b = read(&c);
        let names = |ids: &[usize]| -> Vec<&str> {
            ids.iter()
                .map(|&i| c.skeleton.bones[i].name.as_str())
                .collect()
        };
        assert_eq!(names(&b.front), ["hips", "spine1", "spine2", "chest"]);
        assert_eq!(b.legs.len(), 2, "{:?}", b);
        assert_eq!(b.arms.len(), 2, "{:?}", b);

        let stride = walk_stride(&c, &b, 24.0).expect("off-center biped should walk");
        assert!(stride.clip.frames.len() >= 16);
        assert_bone_lengths_preserved(&c, &stride.clip);
        let atk = attack(&c, &b, 24, 24.0);
        assert_bone_lengths_preserved(&c, &atk);
    }

    #[test]
    fn diverse_body_plans_classify_cleanly() {
        let mk = |name: &str, parent: Option<usize>, h: [f64; 3], t: [f64; 3]| Bone {
            name: name.into(),
            parent,
            head: Vec3::new(h[0], h[1], h[2]),
            tail: Vec3::new(t[0], t[1], t[2]),
        };
        let names = |c: &Creature, ids: &[usize]| -> Vec<String> {
            ids.iter()
                .map(|&i| c.skeleton.bones[i].name.clone())
                .collect()
        };

        // 1. Quadruped (horizontal spine carrying two front legs + head + tail).
        {
            let bones = vec![
                mk("hips", None, [0.0, 0.30, 0.55], [0.0, 0.10, 0.55]),
                mk("spine", Some(0), [0.0, 0.10, 0.55], [0.0, -0.15, 0.56]),
                mk("chest", Some(1), [0.0, -0.15, 0.56], [0.0, -0.35, 0.57]),
                mk("neck", Some(2), [0.0, -0.35, 0.57], [0.0, -0.48, 0.68]),
                mk("head", Some(3), [0.0, -0.48, 0.68], [0.0, -0.66, 0.66]),
                mk("tail1", Some(0), [0.0, 0.34, 0.54], [0.02, 0.55, 0.50]),
                mk("tail2", Some(5), [0.02, 0.55, 0.50], [0.06, 0.74, 0.44]),
                mk("fl1.L", Some(2), [0.14, -0.28, 0.50], [0.14, -0.30, 0.24]),
                mk("fl2.L", Some(7), [0.14, -0.30, 0.24], [0.14, -0.32, 0.0]),
                mk("fl1.R", Some(2), [-0.14, -0.28, 0.50], [-0.14, -0.30, 0.24]),
                mk("fl2.R", Some(9), [-0.14, -0.30, 0.24], [-0.14, -0.32, 0.0]),
                mk("hl1.L", Some(0), [0.14, 0.28, 0.50], [0.14, 0.32, 0.24]),
                mk("hl2.L", Some(11), [0.14, 0.32, 0.24], [0.14, 0.28, 0.0]),
                mk("hl1.R", Some(0), [-0.14, 0.28, 0.50], [-0.14, 0.32, 0.24]),
                mk("hl2.R", Some(13), [-0.14, 0.32, 0.24], [-0.14, 0.28, 0.0]),
            ];
            let sk = Skeleton { bones };
            let (lo, hi) = skeleton_bounds(&sk);
            let c = crate::creature::profile::build(
                "quad",
                sk,
                vec![8, 10, 12, 14],
                Vec3::new(0.0, -1.0, 0.0),
                lo,
                hi,
                64,
            );
            let b = read(&c);
            assert_eq!(
                names(&c, &b.front),
                ["hips", "spine", "chest", "neck", "head"]
            );
            assert_eq!(names(&c, &b.back), ["tail1", "tail2"]);
            assert_eq!(b.legs.len(), 4);
            assert!(b.arms.is_empty());
        }

        // 2. Six-legged crawler/spider (legs arching sideways from thorax).
        {
            let mut bones = vec![
                mk("thorax", None, [0.0, 0.0, 0.35], [0.0, -0.15, 0.35]),
                mk("head", Some(0), [0.0, -0.15, 0.35], [0.0, -0.30, 0.35]),
                mk("abdomen", Some(0), [0.0, 0.06, 0.35], [0.0, 0.34, 0.36]),
            ];
            let mut feet = Vec::new();
            for (row, y) in [-0.12, 0.0, 0.12].iter().enumerate() {
                for (side, sx) in [("L", 1.0), ("R", -1.0)] {
                    let top = bones.len();
                    bones.push(mk(
                        &format!("leg{row}_1.{side}"),
                        Some(0),
                        [sx * 0.14, *y, 0.34],
                        [sx * 0.36, *y, 0.42],
                    ));
                    let tip = bones.len();
                    bones.push(mk(
                        &format!("leg{row}_2.{side}"),
                        Some(top),
                        [sx * 0.36, *y, 0.42],
                        [sx * 0.48, *y, 0.0],
                    ));
                    feet.push(tip);
                }
            }
            let sk = Skeleton { bones };
            let (lo, hi) = skeleton_bounds(&sk);
            let c = crate::creature::profile::build(
                "crawler",
                sk,
                feet,
                Vec3::new(0.0, -1.0, 0.0),
                lo,
                hi,
                64,
            );
            let b = read(&c);
            assert_eq!(names(&c, &b.front), ["thorax", "head"]);
            assert_eq!(names(&c, &b.back), ["abdomen"]);
            assert_eq!(b.legs.len(), 6);
            assert!(b.arms.is_empty());
        }

        // 3. Winged biped (pure-sideways wings pair via 3D mirror direction).
        {
            let bones = vec![
                mk("hips", None, [0.0, 0.0, 0.60], [0.0, -0.05, 0.72]),
                mk("chest", Some(0), [0.0, -0.05, 0.72], [0.0, -0.12, 0.88]),
                mk("head", Some(1), [0.0, -0.12, 0.88], [0.0, -0.24, 0.96]),
                mk("tail", Some(0), [0.0, 0.05, 0.58], [0.0, 0.28, 0.50]),
                mk("wing1.L", Some(1), [0.08, -0.08, 0.84], [0.42, -0.08, 0.84]),
                mk("wing2.L", Some(4), [0.42, -0.08, 0.84], [0.82, -0.08, 0.84]),
                mk(
                    "wing1.R",
                    Some(1),
                    [-0.08, -0.08, 0.84],
                    [-0.42, -0.08, 0.84],
                ),
                mk(
                    "wing2.R",
                    Some(6),
                    [-0.42, -0.08, 0.84],
                    [-0.82, -0.08, 0.84],
                ),
                mk("leg1.L", Some(0), [0.10, 0.0, 0.55], [0.10, 0.04, 0.26]),
                mk("leg2.L", Some(8), [0.10, 0.04, 0.26], [0.10, -0.06, 0.0]),
                mk("leg1.R", Some(0), [-0.10, 0.0, 0.55], [-0.10, 0.04, 0.26]),
                mk("leg2.R", Some(10), [-0.10, 0.04, 0.26], [-0.10, -0.06, 0.0]),
            ];
            let sk = Skeleton { bones };
            let (lo, hi) = skeleton_bounds(&sk);
            let c = crate::creature::profile::build(
                "winged",
                sk,
                vec![9, 11],
                Vec3::new(0.0, -1.0, 0.0),
                lo,
                hi,
                64,
            );
            let b = read(&c);
            assert_eq!(names(&c, &b.front), ["hips", "chest", "head"]);
            assert_eq!(names(&c, &b.back), ["tail"]);
            assert_eq!(b.legs.len(), 2);
            assert_eq!(b.arms.len(), 2);
        }

        // 4. Root displaced far off-centre while the body sits on x = 0.
        {
            let bones = vec![
                mk("root", None, [0.35, 0.0, 0.50], [0.0, 0.0, 0.52]),
                mk("spine1", Some(0), [0.0, 0.0, 0.55], [0.0, -0.04, 0.72]),
                mk("chest", Some(1), [0.0, -0.04, 0.72], [0.0, -0.08, 0.90]),
                mk("head", Some(2), [0.0, -0.08, 0.90], [0.0, -0.14, 1.05]),
                mk("arm.L", Some(2), [0.16, -0.08, 0.86], [0.24, -0.10, 0.50]),
                mk("arm.R", Some(2), [-0.16, -0.08, 0.86], [-0.24, -0.10, 0.50]),
                mk("leg1.L", Some(0), [0.12, 0.0, 0.48], [0.12, 0.0, 0.24]),
                mk("leg2.L", Some(6), [0.12, 0.0, 0.24], [0.12, -0.06, 0.0]),
                mk("leg1.R", Some(0), [-0.12, 0.0, 0.48], [-0.12, 0.0, 0.24]),
                mk("leg2.R", Some(8), [-0.12, 0.0, 0.24], [-0.12, -0.06, 0.0]),
            ];
            let sk = Skeleton { bones };
            let (lo, hi) = skeleton_bounds(&sk);
            let c = crate::creature::profile::build(
                "displaced_root",
                sk,
                vec![7, 9],
                Vec3::new(0.0, -1.0, 0.0),
                lo,
                hi,
                64,
            );
            let b = read(&c);
            assert_eq!(names(&c, &b.front), ["root", "spine1", "chest", "head"]);
            assert_eq!(b.legs.len(), 2);
            assert_eq!(b.arms.len(), 2);
        }
    }
}
