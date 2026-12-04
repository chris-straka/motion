//! A reach-and-grab clip on a creature's own arm: the hand goes out to a
//! point in front of the body, holds, pulls back to the mouth, and returns
//! to rest; the upper spine leans in at full reach. Everything else keeps
//! its rest pose.
//!
//! The arm is solved per frame with cyclic coordinate descent (damped to
//! 12° a joint a pass, 24 passes, warm-started from the frame before) in
//! the skeleton's own frame: the rest rotations and translations from the
//! `DEF-` root up, before any armature or scene scale, so `reach` and the
//! targets are in the model's own units.
//!
//! Joints, by name: the arm `DEF-arm.001..008.<side>` (the creature rig's)
//! or `DEF-shoulder/upper_arm/forearm/hand.<side>` (the standard humanoid);
//! the head `DEF-head`, `DEF-neck` or `DEF-spine.006`; the leaning bone
//! `DEF-spine.003` (optional); the root, the topmost `DEF-` ancestor of
//! `DEF-hips` or `DEF-spine`. Forward is glTF +Z, up +Y.

use crate::animate::write_animation;
use crate::detmath;
use crate::glb::Document;
use crate::json::Json;
use crate::math::{Quat, Vec3};
use crate::rig::{Rig, Trs};

/// What the reach does. Lengths are in the model's own units (before its
/// scene scale), times in seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct ReachParams {
    /// `'L'` or `'R'`: the arm that reaches.
    pub side: char,
    /// The clip's name (a clip of that name is replaced).
    pub name: String,
    /// How far in front of the head the hand reaches.
    pub reach: f64,
    /// The target's height, as a share of the model's height above its feet.
    pub at: f64,
    pub secs: f64,
    /// Upper spine lean at full reach, degrees.
    pub lean: f64,
    pub fps: f64,
}

impl Default for ReachParams {
    fn default() -> Self {
        ReachParams {
            side: 'R',
            name: "grab".into(),
            reach: 0.30,
            at: 0.50,
            secs: 1.6,
            lean: 10.0,
            fps: 24.0,
        }
    }
}

/// What came out: the keyed joints, and how far the hand ended from its
/// target at the reach, the hold's end and the mouth (scene metres: model
/// units times the scene scale).
#[derive(Clone, Debug, PartialEq)]
pub struct ReachReport {
    pub joints: usize,
    pub frames: usize,
    pub miss_m: [f64; 3],
}

/// When the beats fall (share of the clip), where the hand is going, and
/// how far the spine leans.
#[derive(Clone, Copy)]
struct Beat {
    at: f64,
    target: Vec3,
    lean: f64,
}

/// The skeleton above its `DEF-` root, at rest.
struct Arm<'a> {
    rig: &'a Rig,
    root: usize,
    chain: Vec<usize>,
    hand_len: f64,
}

impl Arm<'_> {
    /// (rotation, position) of joint `i` in the skeleton's frame under the
    /// rotations `rot` (indexed by node), translations at rest.
    fn world(&self, rot: &[Quat], i: usize) -> (Quat, Vec3) {
        let mut path = vec![i];
        while *path.last().unwrap_or(&i) != self.root {
            match self.rig.parent[*path.last().unwrap_or(&i)] {
                Some(p) => path.push(p),
                None => break,
            }
        }
        let (mut q, mut p) = (Quat::IDENTITY, Vec3::ZERO);
        for &k in path.iter().rev() {
            p = p + q.rotate_vec(self.rig.rest[k].t);
            q = q.mul(rot[k]);
        }
        (q, p)
    }

    /// The fingertips: past the last joint along its own +Y.
    fn tip(&self, rot: &[Quat]) -> Vec3 {
        let end = self.chain[self.chain.len() - 1];
        let (q, p) = self.world(rot, end);
        p + q.rotate_vec(Vec3::new(0.0, self.hand_len, 0.0))
    }
}

/// The turn taking direction `a` onto `b`, at most `limit_deg`.
fn between(a: Vec3, b: Vec3, limit_deg: f64) -> Quat {
    let (la, lb) = (a.length(), b.length());
    if la < 1e-9 || lb < 1e-9 {
        return Quat::IDENTITY;
    }
    let (a, b) = (a.scale(1.0 / la), b.scale(1.0 / lb));
    let axis = a.cross(b);
    let s = axis.length();
    if s < 1e-9 {
        return Quat::IDENTITY;
    }
    let angle = detmath::atan2(s, a.dot(b)).min(limit_deg.to_radians());
    Quat::from_axis_angle(axis, angle)
}

fn smoothstep(u: f64) -> f64 {
    u * u * (3.0 - 2.0 * u)
}

fn find(rig: &Rig, names: &[String]) -> Option<usize> {
    names.iter().find_map(|n| rig.find(n))
}

/// The arm's joints, shoulder to hand.
fn arm_chain(rig: &Rig, side: char) -> Vec<usize> {
    let creature: Vec<usize> = (1..9)
        .filter_map(|i| rig.find(&format!("DEF-arm.00{i}.{side}")))
        .collect();
    if creature.len() >= 3 {
        return creature;
    }
    ["shoulder", "upper_arm", "forearm", "hand"]
        .iter()
        .filter_map(|b| rig.find(&format!("DEF-{b}.{side}")))
        .collect()
}

/// The model's height (its meshes' bind box on Y): (lowest, highest).
fn mesh_heights(doc: &Document) -> Option<(f64, f64)> {
    let accessors = doc.array("accessors");
    let mut span: Option<(f64, f64)> = None;
    for mesh in doc.array("meshes") {
        for prim in mesh.get("primitives").and_then(Json::as_arr).unwrap_or(&[]) {
            let Some(acc) = prim
                .get("attributes")
                .and_then(|a| a.get("POSITION"))
                .and_then(Json::as_usize)
                .and_then(|i| accessors.get(i))
            else {
                continue;
            };
            let y = |key: &str| {
                acc.get(key)
                    .and_then(Json::as_arr)
                    .and_then(|v| v.get(1))
                    .and_then(Json::as_f64)
            };
            if let (Some(lo), Some(hi)) = (y("min"), y("max")) {
                span = Some(span.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi))));
            }
        }
    }
    span
}

/// Add the reach clip to `doc` (replacing one of the same name).
pub fn reach(doc: &Document, p: &ReachParams) -> Result<(Document, ReachReport), String> {
    if p.side != 'L' && p.side != 'R' {
        return Err(format!("side must be L or R, got {}", p.side));
    }
    if !(p.secs > 0.0 && p.fps > 0.0) {
        return Err("the clip needs a positive length and frame rate".into());
    }
    let rig = Rig::from_doc(doc)?;
    let chain = arm_chain(&rig, p.side);
    if chain.len() < 3 {
        return Err(format!(
            "no arm chain DEF-arm.00N.{s} (or DEF-upper_arm/forearm/hand.{s})",
            s = p.side
        ));
    }
    let names = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let head = find(&rig, &names(&["DEF-head", "DEF-neck", "DEF-spine.006"]))
        .ok_or("no head joint (DEF-head, DEF-neck or DEF-spine.006)")?;
    let lean = rig.find("DEF-spine.003");
    let mut root = find(&rig, &names(&["DEF-hips", "DEF-spine"]))
        .ok_or("no hips joint (DEF-hips or DEF-spine)")?;
    while let Some(up) = rig.parent[root].filter(|&u| rig.names[u].starts_with("DEF-")) {
        root = up;
    }
    for &j in chain.iter().chain([head].iter()) {
        if !rig.is_ancestor(root, j) && j != root {
            return Err(format!(
                "{} is not under the root {}",
                rig.names[j], rig.names[root]
            ));
        }
    }
    let (low, high) = mesh_heights(doc).ok_or("no mesh to measure the model's height by")?;
    let height = high - low;
    let end = chain[chain.len() - 1];
    let arm = Arm {
        rig: &rig,
        root,
        hand_len: 0.35 * rig.rest[end].t.length(),
        chain,
    };
    let rest: Vec<Quat> = rig.rest.iter().map(|t| t.r).collect();

    let (_, head_at) = arm.world(&rest, head);
    let out_at = Vec3::new(head_at.x, low + p.at * height, head_at.z + p.reach);
    let mouth = Vec3::new(
        head_at.x,
        head_at.y - 0.04 * height,
        head_at.z + 0.08 * height,
    );
    let start = arm.tip(&rest);
    let beats = [
        Beat {
            at: 0.0,
            target: start,
            lean: 0.0,
        },
        Beat {
            at: 0.32,
            target: out_at,
            lean: 1.0,
        },
        Beat {
            at: 0.45,
            target: out_at,
            lean: 1.0,
        },
        Beat {
            at: 0.75,
            target: mouth,
            lean: 0.5,
        },
        Beat {
            at: 1.0,
            target: start,
            lean: 0.0,
        },
    ];

    let frames = (p.secs * p.fps).round().max(1.0) as usize;
    let times: Vec<f64> = (0..=frames).map(|i| i as f64 / p.fps).collect();
    let keyed: Vec<usize> = arm.chain.iter().copied().chain(lean).collect();
    let mut tracks: Vec<Vec<Trs>> = vec![Vec::with_capacity(times.len()); keyed.len()];
    let mut rot = rest.clone();
    let mut misses = Vec::with_capacity(times.len());
    for &t in &times {
        let u = (t / p.secs).clamp(0.0, 1.0);
        let k = beats
            .windows(2)
            .position(|w| u <= w[1].at)
            .unwrap_or(beats.len() - 2);
        let (b0, b1) = (beats[k], beats[k + 1]);
        let w = smoothstep((u - b0.at) / (b1.at - b0.at).max(1e-6));
        let target = b0.target.lerp(b1.target, w);
        if let Some(l) = lean {
            let share = b0.lean + (b1.lean - b0.lean) * w;
            rot[l] = rest[l].mul(Quat::from_axis_angle(
                Vec3::new(1.0, 0.0, 0.0),
                (p.lean * share).to_radians(),
            ));
        }
        for _ in 0..24 {
            for &j in arm.chain.iter().rev() {
                let (gq, gp) = arm.world(&rot, j);
                let turn = between(arm.tip(&rot) - gp, target - gp, 12.0);
                let parent = rig.parent[j].ok_or("an arm joint without a parent")?;
                let (pq, _) = arm.world(&rot, parent);
                rot[j] = pq.conj().mul(turn).mul(gq).normalized();
            }
        }
        misses.push((arm.tip(&rot) - target).length());
        for (track, &j) in tracks.iter_mut().zip(&keyed) {
            track.push(Trs {
                t: rig.rest[j].t,
                r: rot[j],
                s: rig.rest[j].s,
            });
        }
    }

    let scale = doc
        .json
        .get("scenes")
        .and_then(Json::as_arr)
        .and_then(|s| s.first())
        .and_then(|s| s.get("nodes"))
        .and_then(Json::as_arr)
        .map(|roots| {
            roots
                .iter()
                .filter_map(Json::as_usize)
                .map(|r| rig.rest_local[r].decompose().2.y)
                .fold(f64::NEG_INFINITY, f64::max)
        })
        .filter(|s| s.is_finite())
        .unwrap_or(1.0);
    let held =
        |share: f64| misses[((frames as f64 * share) as usize).min(misses.len() - 1)] * scale;

    let mut out = doc.clone();
    let before = out.array("animations").len();
    out.array_mut("animations")
        .retain(|a| a.get("name").and_then(Json::as_str) != Some(p.name.as_str()));
    if out.array("animations").len() != before {
        out.compact();
    }
    write_animation(&mut out, &p.name, &times, &keyed, &tracks, None)?;
    Ok((
        out,
        ReachReport {
            joints: keyed.len(),
            frames: times.len(),
            miss_m: [held(0.32), held(0.45), held(0.75)],
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{humanoid, Naming};
    use crate::rig::Animation;

    fn rig_doc() -> Document {
        humanoid(Naming::Def, false, false).unwrap()
    }

    #[test]
    fn between_turns_one_direction_onto_another_within_its_limit() {
        let a = Vec3::new(1.0, 0.0, 0.0);
        let b = Vec3::new(0.0, 1.0, 0.0);
        let q = between(a, b, 90.0);
        assert!(q.rotate_vec(a).approx_eq(b, 1e-12));
        let q = between(a, b, 12.0);
        assert!((q.angle_to(Quat::IDENTITY) - 12f64.to_radians()).abs() < 1e-12);
        assert_eq!(between(a, a, 12.0), Quat::IDENTITY);
        assert_eq!(between(Vec3::ZERO, b, 12.0), Quat::IDENTITY);
    }

    #[test]
    fn the_hand_reaches_its_targets_and_comes_back_to_rest() {
        let doc = rig_doc();
        let (out, report) = reach(&doc, &ReachParams::default()).unwrap();
        // shoulder, upper arm, forearm, hand and the leaning chest
        assert_eq!(report.joints, 5);
        assert_eq!(report.frames, 39);
        for m in report.miss_m {
            assert!(m < 0.02, "the hand ends {} m from its target", m);
        }
        let rig = Rig::from_doc(&out).unwrap();
        let anims = Animation::load_all(&out).unwrap();
        let grab = anims.iter().find(|a| a.name == "grab").unwrap();
        // the first frame is the rest pose; by the last the hand is back
        // where it started (the arm may hold it a little differently)
        for (i, l) in grab.sample(&rig, 0.0).iter().enumerate() {
            if let Some(l) = l {
                assert!(l.r.angle_to(rig.rest[i].r) < 1e-6, "{}", rig.names[i]);
            }
        }
        let hand = rig.find("DEF-hand.R").unwrap();
        let tip = Vec3::new(0.0, 0.35 * rig.rest[hand].t.length(), 0.0);
        let last = rig.world(&grab.sample(&rig, grab.duration));
        let back = (last[hand].apply(tip) - rig.rest_world[hand].apply(tip)).length();
        assert!(
            back < 0.01,
            "the fingertips end {} m from where they started",
            back
        );
    }

    #[test]
    fn the_reaching_hand_goes_forward_of_the_head() {
        let doc = rig_doc();
        let (out, _) = reach(
            &doc,
            &ReachParams {
                side: 'L',
                ..Default::default()
            },
        )
        .unwrap();
        let rig = Rig::from_doc(&out).unwrap();
        let anims = Animation::load_all(&out).unwrap();
        let grab = &anims[0];
        let hand = rig.find("DEF-hand.L").unwrap();
        let head = rig.find("DEF-spine.006").unwrap();
        let world = rig.world(&grab.sample(&rig, 0.4 * grab.duration));
        assert!(world[hand].t.z > rig.rest_world[head].t.z + 0.1);
        // the other arm keeps its rest pose: it is not keyed
        assert!(grab
            .animated_nodes()
            .iter()
            .all(|&n| !rig.names[n].ends_with(".R")));
    }

    #[test]
    fn a_second_reach_replaces_the_first_and_a_rig_without_arms_is_refused() {
        let doc = rig_doc();
        let (once, _) = reach(&doc, &ReachParams::default()).unwrap();
        let (twice, _) = reach(&once, &ReachParams::default()).unwrap();
        assert_eq!(once.array("animations").len(), 1);
        assert_eq!(twice.array("animations").len(), 1);
        assert_eq!(once.to_bytes().unwrap(), twice.to_bytes().unwrap());
        let mut bare = doc.clone();
        for n in bare.array_mut("nodes").iter_mut() {
            if n.get("name")
                .and_then(Json::as_str)
                .is_some_and(|s| s.contains("arm"))
            {
                n.set("name", Json::str("x"));
            }
        }
        let err = reach(&bare, &ReachParams::default()).unwrap_err();
        assert!(err.contains("no arm chain"), "{}", err);
    }
}
