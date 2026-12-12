// GLB rig adapters: standardize, animate (retarget), pose test, on the
// procedural fixtures (`motion_core::fixture`).

use motion_core::animate::{retarget_clips, Mapped};
use motion_core::fixture::{humanoid, Naming};
use motion_core::glb::{Affine, Document};
use motion_core::humanoid::{canonical, map_rig, REQUIRED};
use motion_core::json::Json;
use motion_core::math::Vec3;
use motion_core::posetest;
use motion_core::rig::{Animation, Rig};
use motion_core::standardize::{standardize, Outcome};

fn done(o: Outcome) -> (Document, motion_core::standardize::Report) {
    match o {
        Outcome::Done(d, r) => (d, r),
        Outcome::Refused(_, why) => panic!("refused: {}", why),
    }
}

/// Rest-pose skinned vertex positions (what the mesh looks like).
fn skinned_positions(doc: &Document) -> Vec<Vec3> {
    let rig = Rig::from_doc(doc).unwrap();
    let mut out = Vec::new();
    for node in doc.array("nodes") {
        let (Some(mesh), Some(skin)) = (
            node.get("mesh").and_then(Json::as_usize),
            node.get("skin").and_then(Json::as_usize),
        ) else {
            continue;
        };
        let skin_json = &doc.array("skins")[skin];
        let ibms = doc
            .read_accessor(
                skin_json
                    .get("inverseBindMatrices")
                    .unwrap()
                    .as_usize()
                    .unwrap(),
            )
            .unwrap();
        let joints = &rig.skins[skin];
        for prim in doc.array("meshes")[mesh]
            .get("primitives")
            .unwrap()
            .as_arr()
            .unwrap()
        {
            let attrs = prim.get("attributes").unwrap();
            let pos = doc
                .read_accessor(attrs.get("POSITION").unwrap().as_usize().unwrap())
                .unwrap();
            let j = doc
                .read_accessor(attrs.get("JOINTS_0").unwrap().as_usize().unwrap())
                .unwrap();
            let w = doc
                .read_accessor(attrs.get("WEIGHTS_0").unwrap().as_usize().unwrap())
                .unwrap();
            for v in 0..pos.len() {
                let p = Vec3::new(pos[v][0], pos[v][1], pos[v][2]);
                let mut acc = Vec3::ZERO;
                for c in 0..4 {
                    if w[v][c] == 0.0 {
                        continue;
                    }
                    let ji = j[v][c] as usize;
                    let m = rig.rest_world[joints[ji]].mul(&Affine::from_gltf_matrix(&ibms[ji]));
                    acc = acc + m.apply(p).scale(w[v][c]);
                }
                out.push(acc);
            }
        }
    }
    out
}

fn joint_names(doc: &Document) -> Vec<String> {
    let rig = Rig::from_doc(doc).unwrap();
    rig.joints().iter().map(|&j| rig.names[j].clone()).collect()
}

fn world_heads(doc: &Document) -> Vec<(String, Vec3)> {
    let rig = Rig::from_doc(doc).unwrap();
    rig.joints()
        .iter()
        .map(|&j| (rig.names[j].clone(), rig.head(j)))
        .collect()
}

#[test]
fn standardize_every_naming_style_keeps_the_mesh_in_place() {
    for naming in [Naming::Mixamo, Naming::Plain, Naming::Def] {
        for twisted in [false, true] {
            let src = humanoid(naming, twisted, true).unwrap();
            let before = skinned_positions(&src);
            let (out, report) = done(standardize(&src, "humanoid").unwrap());
            // Round-trip through bytes like the CLI does.
            let out = Document::parse(&out.to_bytes().unwrap()).unwrap();
            let names = joint_names(&out);
            assert!(
                names.iter().all(|n| n.starts_with("DEF-")),
                "{:?}: {:?}",
                naming,
                names
            );
            for r in REQUIRED {
                assert!(names.iter().any(|n| n == r), "{:?} missing {}", naming, r);
            }
            assert_eq!(report.animations_dropped, 1);
            assert!(out.json.get("animations").is_none());
            let after = skinned_positions(&out);
            assert_eq!(before.len(), after.len());
            for (a, b) in before.iter().zip(&after) {
                assert!(
                    a.approx_eq(*b, 1e-5),
                    "{:?} twisted={} mesh moved: {:?} -> {:?}",
                    naming,
                    twisted,
                    a,
                    b
                );
            }
            // Canonical hierarchy: thighs hang from the hips, arms from shoulders.
            let rig = Rig::from_doc(&out).unwrap();
            let parent_of =
                |n: &str| rig.parent[rig.find(n).unwrap()].map(|p| rig.names[p].clone());
            assert_eq!(parent_of("DEF-thigh.L").as_deref(), Some("DEF-spine"));
            assert_eq!(
                parent_of("DEF-upper_arm.R").as_deref(),
                Some("DEF-shoulder.R")
            );
            assert_eq!(
                parent_of("DEF-shoulder.L").as_deref(),
                Some("DEF-spine.003")
            );
            // Joint world rest positions survive reparenting.
            let heads_src = world_heads(&src);
            let map = map_rig(&Rig::from_doc(&src).unwrap());
            for (name, head) in world_heads(&out) {
                // Twist/helper bones sit on their driver's joint.
                let name = motion_core::helpers::driver_of(&name).unwrap_or(name);
                let node = map.node_of(&name).unwrap();
                let src_rig = Rig::from_doc(&src).unwrap();
                assert!(src_rig.head(node).approx_eq(head, 1e-6), "{} moved", name);
                let _ = &heads_src;
            }
            // Weights stay normalized with at most four influences.
            for prim in out.array("meshes")[0]
                .get("primitives")
                .unwrap()
                .as_arr()
                .unwrap()
            {
                let w = out
                    .read_accessor(
                        prim.get("attributes")
                            .unwrap()
                            .get("WEIGHTS_0")
                            .unwrap()
                            .as_usize()
                            .unwrap(),
                    )
                    .unwrap();
                for row in w {
                    let s: f64 = row.iter().sum();
                    assert!((s - 1.0).abs() < 1e-4, "weights sum {}", s);
                }
            }
        }
    }
}

#[test]
fn standardize_maps_mixamo_names_and_merges_extras() {
    let src = humanoid(Naming::Mixamo, false, false).unwrap();
    let (_, report) = done(standardize(&src, "humanoid").unwrap());
    let renamed: Vec<(&str, &str)> = report
        .renamed
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    assert!(renamed.contains(&("mixamorig:LeftArm", "DEF-upper_arm.L")));
    assert!(renamed.contains(&("mixamorig:Spine2", "DEF-spine.003")));
    assert!(renamed.contains(&("mixamorig:LeftHandMiddle1", "DEF-f_middle.01.L")));
    assert!(report
        .merged
        .iter()
        .any(|(a, b)| a == "mixamorig:LeftHandPinky4" && b == "DEF-hand.L"));
    assert!(report.merged.iter().any(|(a, _)| a == "Root"));
    // 24 standard humanoid bones + the four twist/helpers.
    assert_eq!(report.joints_out, 28);
    assert_eq!(
        report.helpers,
        vec![
            "DEF-thigh_twist.L",
            "DEF-upper_arm_twist.L",
            "DEF-thigh_twist.R",
            "DEF-upper_arm_twist.R"
        ]
    );
}

#[test]
fn standardize_is_idempotent_and_deterministic() {
    let src = humanoid(Naming::Plain, true, false).unwrap();
    let (once, _) = done(standardize(&src, "humanoid").unwrap());
    let again = done(standardize(&src, "humanoid").unwrap()).0;
    assert_eq!(once.to_bytes().unwrap(), again.to_bytes().unwrap());
    let (twice, report) = done(standardize(&once, "humanoid").unwrap());
    assert!(report.renamed.is_empty() && report.reparented.is_empty() && report.merged.is_empty());
    assert_eq!(joint_names(&once), joint_names(&twice));
}

#[test]
fn standardize_refuses_rigs_without_the_core() {
    let mut src = humanoid(Naming::Mixamo, false, false).unwrap();
    let nodes = src.array_mut("nodes");
    for n in nodes.iter_mut() {
        if n.get("name").and_then(Json::as_str) == Some("mixamorig:LeftHand") {
            n.set("name", Json::str("mystery"));
        }
    }
    match standardize(&src, "humanoid").unwrap() {
        Outcome::Refused(r, why) => {
            assert!(why.contains("DEF-hand.L"), "{}", why);
            assert_eq!(r.missing, vec!["DEF-hand.L".to_string()]);
        }
        Outcome::Done(..) => panic!("should refuse"),
    }
    let unrigged = Document {
        json: motion_core::json::parse(r#"{"asset":{"version":"2.0"},"nodes":[{"name":"a"}]}"#)
            .unwrap(),
        bin: vec![],
    };
    assert!(matches!(
        standardize(&unrigged, "humanoid").unwrap(),
        Outcome::Refused(..)
    ));
}

#[test]
fn non_humanoids_only_get_the_def_prefix() {
    let src = humanoid(Naming::Plain, false, false).unwrap();
    let (out, report) = done(standardize(&src, "quadruped").unwrap());
    let names = joint_names(&out);
    assert!(names.iter().all(|n| n.starts_with("DEF-")));
    assert!(names.contains(&"DEF-UpperArm_L".to_string()));
    assert_eq!(report.joints_in, report.joints_out);
    assert_eq!(skinned_positions(&src), skinned_positions(&out));
}

#[test]
fn canonical_table_covers_rigforge_mobile_set() {
    let names: Vec<String> = canonical().into_iter().map(|(n, _)| n).collect();
    for n in [
        "DEF-spine.005",
        "DEF-palm.03.R",
        "DEF-f_pinky.03.L",
        "DEF-breast.L",
        "DEF-pelvis.R",
        "DEF-toe.R",
    ] {
        assert!(names.contains(&n.to_string()), "{}", n);
    }
}

/// Retarget a walk onto a standardized copy of the same body: every
/// shared joint must land where the source joint is, frame by frame.
#[test]
fn retarget_onto_same_body_reproduces_joint_positions() {
    let src = humanoid(Naming::Mixamo, true, true).unwrap();
    let body = humanoid(Naming::Plain, false, false).unwrap();
    let (target, _) = done(standardize(&body, "humanoid").unwrap());
    let (animated, reports) =
        retarget_clips(&target, &[("walk.glb".into(), src.clone())], 30.0).unwrap();
    let animated = Document::parse(&animated.to_bytes().unwrap()).unwrap();
    assert_eq!(reports.len(), 1);
    let r = &reports[0];
    assert_eq!(r.frames, 31);
    assert!(r.max_error_deg < 1e-4, "self-check {}", r.max_error_deg);
    assert!(
        (r.root_travel_m - 1.2).abs() < 1e-3,
        "travel {}",
        r.root_travel_m
    );
    let s = Mapped::new(&src).unwrap();
    let t = Mapped::new(&animated).unwrap();
    let sa = &Animation::load_all(&src).unwrap()[0];
    let ta = &Animation::load_all(&animated).unwrap()[0];
    assert_eq!(ta.name, "walk");
    let mut worst: f64 = 0.0;
    for f in 0..31 {
        let time = f as f64 / 30.0;
        let sw = s.rig.world(&sa.sample(&s.rig, time));
        let tw = t.rig.world(&ta.sample(&t.rig, time));
        for (tn, name) in &t.map.pairs {
            if let Some(sn) = s.map.node_of(name) {
                worst = worst.max((sw[sn].t - tw[*tn].t).length());
            }
        }
    }
    // f32 storage of keys bounds this, not the math.
    assert!(worst < 2e-4, "joint drift {} m", worst);
}

#[test]
fn retarget_turns_a_source_facing_backwards() {
    // Source faces -Z: rotate the whole fixture 180 deg about Y.
    let mut src = humanoid(Naming::Mixamo, false, true).unwrap();
    let nodes = src.array_mut("nodes");
    nodes[0].set(
        "rotation",
        Json::Arr(vec![
            Json::num(0.0),
            Json::num(1.0),
            Json::num(0.0),
            Json::num(0.0),
        ]),
    );
    let body = humanoid(Naming::Def, false, false).unwrap();
    let (target, _) = done(standardize(&body, "humanoid").unwrap());
    let (animated, reports) = retarget_clips(&target, &[("back.glb".into(), src)], 30.0).unwrap();
    assert!(reports[0].max_error_deg < 1e-6);
    let t = Mapped::new(&animated).unwrap();
    let ta = &Animation::load_all(&animated).unwrap()[0];
    let hips = t.map.node_of("DEF-spine").unwrap();
    let end = t.rig.world(&ta.sample(&t.rig, 1.0))[hips].t;
    // The target still walks toward its own front (+Z).
    assert!(end.z > 1.1, "walked to {:?}", end);
}

#[test]
fn pose_sheet_animations_bend_what_they_say() {
    let body = humanoid(Naming::Mixamo, true, false).unwrap();
    let (target, _) = done(standardize(&body, "humanoid").unwrap());
    let (posed, report) = posetest::build(&target, &[]).unwrap();
    let posed = Document::parse(&posed.to_bytes().unwrap()).unwrap();
    let anims = Animation::load_all(&posed).unwrap();
    assert_eq!(anims.len(), 12);
    assert_eq!(report.get("poses").unwrap().as_arr().unwrap().len(), 12);
    let m = Mapped::new(&posed).unwrap();
    let dir = |world: &[Affine], a: &str, b: &str| {
        let (a, b) = (m.map.node_of(a).unwrap(), m.map.node_of(b).unwrap());
        (world[b].t - world[a].t).normalized()
    };
    let rest = m.rig.world(&vec![None; m.rig.names.len()]);
    let angle = |anim: &Animation, a: &str, b: &str| {
        let w = m.rig.world(&anim.sample(&m.rig, 0.0));
        dir(&rest, a, b)
            .dot(dir(&w, a, b))
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees()
    };
    let find = |label: &str| anims.iter().find(|a| a.name.contains(label)).unwrap();
    assert!((angle(find("elbows 140"), "DEF-forearm.L", "DEF-hand.L") - 140.0).abs() < 0.01);
    assert!((angle(find("arms up 70"), "DEF-upper_arm.R", "DEF-forearm.R") - 70.0).abs() < 0.01);
    assert!((angle(find("knee up"), "DEF-thigh.L", "DEF-shin.L") - 90.0).abs() < 0.01);
    assert!(angle(find("rest"), "DEF-thigh.L", "DEF-shin.L") < 1e-3);
    // Arms up raises the hands.
    let w = m.rig.world(&find("arms up").sample(&m.rig, 0.0));
    let hand = m.map.node_of("DEF-hand.L").unwrap();
    assert!(w[hand].t.y > rest[hand].t.y + 0.2);
}

#[test]
fn pose_sheet_takes_clip_samples() {
    let src = humanoid(Naming::Plain, false, true).unwrap();
    let body = humanoid(Naming::Mixamo, false, false).unwrap();
    let (target, _) = done(standardize(&body, "humanoid").unwrap());
    let (animated, _) = retarget_clips(&target, &[("walk".into(), src)], 30.0).unwrap();
    let samples = posetest::clip_samples(&animated, 3, &[0.25, 0.6]).unwrap();
    assert_eq!(samples.len(), 2);
    assert_eq!(samples[0].0, "walk @25%");
    let (posed, _) = posetest::build(&target, &samples).unwrap();
    assert_eq!(Animation::load_all(&posed).unwrap().len(), 14);
}

/// A clip made on an A-pose rig must keep its bone directions on a
/// T-pose rig (rest alignment), not lift the arms by the rest difference.
#[test]
fn retarget_aligns_rest_poses() {
    use motion_core::fixture::humanoid_posed;
    let src = humanoid_posed(Naming::Mixamo, false, true, 45.0).unwrap();
    let body = humanoid(Naming::Plain, true, false).unwrap(); // T-pose, twisted joints
    let (target, _) = done(standardize(&body, "humanoid").unwrap());
    let (animated, reports) =
        retarget_clips(&target, &[("apose-walk".into(), src.clone())], 30.0).unwrap();
    assert!(
        reports[0].max_error_deg < 1e-4,
        "{}",
        reports[0].max_error_deg
    );
    let s = Mapped::new(&src).unwrap();
    let t = Mapped::new(&animated).unwrap();
    let sa = &Animation::load_all(&src).unwrap()[0];
    let ta = &Animation::load_all(&animated).unwrap()[0];
    let dir = |m: &Mapped, w: &[Affine], a: &str, b: &str| {
        let (a, b) = (m.map.node_of(a).unwrap(), m.map.node_of(b).unwrap());
        (w[b].t - w[a].t).normalized()
    };
    let mut worst: f64 = 0.0;
    for f in [0, 7, 15, 22, 30] {
        let time = f as f64 / 30.0;
        let sw = s.rig.world(&sa.sample(&s.rig, time));
        let tw = t.rig.world(&ta.sample(&t.rig, time));
        for (a, b) in [
            ("DEF-upper_arm.L", "DEF-forearm.L"),
            ("DEF-forearm.R", "DEF-hand.R"),
            ("DEF-thigh.L", "DEF-shin.L"),
        ] {
            let cos = dir(&s, &sw, a, b).dot(dir(&t, &tw, a, b)).clamp(-1.0, 1.0);
            worst = worst.max(cos.acos().to_degrees());
        }
    }
    assert!(worst < 0.05, "bone directions differ by {} deg", worst);
}

/// The same on a target whose fingers the source does not share by name
/// (one mitten bone under the hand): the hand still lines up with the
/// source's. It kept the source's rest direction before, 45 degrees off
/// here (70 on the pro bench's hero rig, an A-pose with one finger bone,
/// under clips made on a T-pose).
#[test]
fn retarget_aligns_a_hand_without_shared_fingers() {
    use motion_core::fixture::humanoid_posed;
    let src = humanoid_posed(Naming::Mixamo, false, true, 45.0).unwrap();
    let body = humanoid(Naming::Plain, false, false).unwrap();
    let (mut target, _) = done(standardize(&body, "humanoid").unwrap());
    let mut renamed = 0;
    for node in target.json.get_mut("nodes").unwrap().as_arr_mut().unwrap() {
        let name = node.get("name").and_then(Json::as_str).unwrap_or("");
        // The finger keeps its own name or the standard one, whichever
        // standardize gave it; either way it becomes a mitten nobody maps.
        let side = name
            .strip_prefix("DEF-f_middle.01.")
            .or_else(|| name.strip_prefix("Finger2_"));
        if let Some(side) = side {
            let new = format!("Mitten_{side}");
            node.set("name", Json::str(&new));
            renamed += 1;
        }
    }
    assert_eq!(renamed, 2);
    let target = Document::parse(&target.to_bytes().unwrap()).unwrap();
    let (animated, _) =
        retarget_clips(&target, &[("apose-walk".into(), src.clone())], 30.0).unwrap();
    let s = Mapped::new(&src).unwrap();
    let t = Mapped::new(&animated).unwrap();
    assert!(t.map.node_of("DEF-f_middle.01.R").is_none());
    let sa = &Animation::load_all(&src).unwrap()[0];
    let ta = &Animation::load_all(&animated).unwrap()[0];
    let mut worst: f64 = 0.0;
    for f in [0, 7, 15, 22, 30] {
        let time = f as f64 / 30.0;
        let sw = s.rig.world(&sa.sample(&s.rig, time));
        let tw = t.rig.world(&ta.sample(&t.rig, time));
        for side in ["L", "R"] {
            let sh = s.map.node_of(&format!("DEF-hand.{side}")).unwrap();
            let sm = s.map.node_of(&format!("DEF-f_middle.01.{side}")).unwrap();
            let th = t.map.node_of(&format!("DEF-hand.{side}")).unwrap();
            let tm = t.rig.find(&format!("Mitten_{side}")).unwrap();
            let cos = (sw[sm].t - sw[sh].t)
                .normalized()
                .dot((tw[tm].t - tw[th].t).normalized())
                .clamp(-1.0, 1.0);
            worst = worst.max(cos.acos().to_degrees());
        }
    }
    assert!(worst < 10.0, "hand directions differ by {} deg", worst);
}

/// Rotation of `node` relative to its parent, as a change from rest.
fn local_delta(rig: &Rig, world: &[Affine], node: usize) -> motion_core::math::Quat {
    let p = rig.parent[node].unwrap();
    let posed = world[p].inverse().unwrap().mul(&world[node]).rotation();
    let rest = rig.rest_world[p]
        .inverse()
        .unwrap()
        .mul(&rig.rest_world[node])
        .rotation();
    posed.mul(rest.conj())
}

#[test]
fn standardize_adds_unweighted_helpers_on_their_drivers() {
    let body = humanoid(Naming::Mixamo, true, false).unwrap();
    let (out, _) = done(standardize(&body, "humanoid").unwrap());
    let out = Document::parse(&out.to_bytes().unwrap()).unwrap();
    let rig = Rig::from_doc(&out).unwrap();
    let skin = &rig.skins[0];
    let ibm = out
        .read_accessor(
            out.array("skins")[0]
                .get("inverseBindMatrices")
                .unwrap()
                .as_usize()
                .unwrap(),
        )
        .unwrap();
    let pairs = motion_core::helpers::present(&rig);
    assert_eq!(pairs.len(), 4);
    for (h, d) in pairs {
        assert_eq!(rig.parent[h], rig.parent[d]);
        assert!(rig.head(h).approx_eq(rig.head(d), 1e-9));
        let (sh, sd) = (
            skin.iter().position(|&j| j == h).unwrap(),
            skin.iter().position(|&j| j == d).unwrap(),
        );
        assert_eq!(ibm[sh], ibm[sd]);
        let extras = out.array("nodes")[h]
            .get("extras")
            .unwrap()
            .get("helper_bone")
            .unwrap();
        assert_eq!(
            extras.get("driver").unwrap().as_str(),
            Some(rig.names[d].as_str())
        );
        assert_eq!(extras.get("share").unwrap().as_f64(), Some(0.5));
        // No vertex weight yet (weightforge's fix assigns it).
        let prim = &out.array("meshes")[0]
            .get("primitives")
            .unwrap()
            .as_arr()
            .unwrap()[0];
        let attrs = prim.get("attributes").unwrap();
        let j = out
            .read_accessor(attrs.get("JOINTS_0").unwrap().as_usize().unwrap())
            .unwrap();
        let w = out
            .read_accessor(attrs.get("WEIGHTS_0").unwrap().as_usize().unwrap())
            .unwrap();
        for (jr, wr) in j.iter().zip(&w) {
            for c in 0..4 {
                assert!(!(jr[c] as usize == sh && wr[c] > 0.0));
            }
        }
    }
}

#[test]
fn clips_and_poses_bake_half_the_driver_into_helpers() {
    let src = humanoid(Naming::Mixamo, true, true).unwrap();
    let body = humanoid(Naming::Plain, false, false).unwrap();
    let (target, _) = done(standardize(&body, "humanoid").unwrap());
    let (animated, _) = retarget_clips(&target, &[("walk".into(), src)], 30.0).unwrap();
    let animated = Document::parse(&animated.to_bytes().unwrap()).unwrap();
    let rig = Rig::from_doc(&animated).unwrap();
    let anim = &Animation::load_all(&animated).unwrap()[0];
    let keyed = anim.animated_nodes();
    let pairs = motion_core::helpers::present(&rig);
    let mut moved: f64 = 0.0;
    for (h, d) in &pairs {
        assert!(keyed.contains(h), "{} not keyed", rig.names[*h]);
        for f in 0..31 {
            let w = rig.world(&anim.sample(&rig, f as f64 / 30.0));
            let (dh, dd) = (local_delta(&rig, &w, *h), local_delta(&rig, &w, *d));
            // Twice the helper's turn is the driver's turn (same axis).
            assert!(
                dh.mul(dh).angle_to(dd) < 1e-4,
                "{} frame {}",
                rig.names[*h],
                f
            );
            moved = moved.max(dd.angle_to(motion_core::math::Quat::IDENTITY));
        }
    }
    assert!(moved > 0.2, "walk barely moves the limbs ({moved} rad)");
    // Pose sheet: arms up 70 turns each upper arm helper 35 degrees.
    let (posed, _) = posetest::build(&target, &[]).unwrap();
    let posed = Document::parse(&posed.to_bytes().unwrap()).unwrap();
    let prig = Rig::from_doc(&posed).unwrap();
    let up = Animation::load_all(&posed)
        .unwrap()
        .into_iter()
        .find(|a| a.name.contains("arms up"))
        .unwrap();
    let w = prig.world(&up.sample(&prig, 0.0));
    let h = prig.find("DEF-upper_arm_twist.L").unwrap();
    let deg = local_delta(&prig, &w, h)
        .angle_to(motion_core::math::Quat::IDENTITY)
        .to_degrees();
    assert!((deg - 35.0).abs() < 0.01, "helper turned {deg}");
}

#[test]
fn standardize_keeps_each_skins_own_bind() {
    // A second mesh bound in another space (its vertices offset by d, its
    // inverse bind matrices undoing that): standardize used to give every
    // skin the first skin's matrices, moving this mesh by d.
    use motion_core::math::Quat;
    let mut doc = humanoid(Naming::Mixamo, false, true).unwrap();
    let first = skinned_positions(&doc).len();
    let d = Vec3::new(0.3, -0.2, 0.5);
    let shift = Affine::from_trs(d.scale(-1.0), Quat::IDENTITY, Vec3::new(1.0, 1.0, 1.0));
    let mesh0 = doc.array("meshes")[0].clone();
    let attrs = mesh0.get("primitives").unwrap().as_arr().unwrap()[0]
        .get("attributes")
        .unwrap()
        .clone();
    let pos = doc
        .read_accessor(attrs.get("POSITION").unwrap().as_usize().unwrap())
        .unwrap();
    let moved: Vec<Vec<f64>> = pos
        .iter()
        .map(|p| vec![p[0] + d.x, p[1] + d.y, p[2] + d.z])
        .collect();
    let pos_acc = doc.push_float_accessor(&moved, "VEC3", true);
    let skin0 = doc.array("skins")[0].clone();
    let ibm0 = doc
        .read_accessor(
            skin0
                .get("inverseBindMatrices")
                .unwrap()
                .as_usize()
                .unwrap(),
        )
        .unwrap();
    let ibm1: Vec<Vec<f64>> = ibm0
        .iter()
        .map(|m| Affine::from_gltf_matrix(m).mul(&shift).to_gltf_matrix())
        .collect();
    let ibm_acc = doc.push_float_accessor(&ibm1, "MAT4", false);
    let mut mesh1 = mesh0.clone();
    mesh1.get_mut("primitives").unwrap().as_arr_mut().unwrap()[0]
        .get_mut("attributes")
        .unwrap()
        .set("POSITION", Json::num(pos_acc as f64));
    doc.array_mut("meshes").push(mesh1);
    let mut skin1 = skin0.clone();
    skin1.set("inverseBindMatrices", Json::num(ibm_acc as f64));
    doc.array_mut("skins").push(skin1);
    let node = doc.array("nodes").len();
    doc.array_mut("nodes").push(Json::obj(vec![
        ("name", Json::str("Second")),
        ("mesh", Json::num(1.0)),
        ("skin", Json::num(1.0)),
    ]));
    let scene = &mut doc.array_mut("scenes")[0];
    let mut roots = scene.get("nodes").unwrap().as_arr().unwrap().to_vec();
    roots.push(Json::num(node as f64));
    scene.set("nodes", Json::Arr(roots));

    let before = skinned_positions(&doc);
    let added = &before[first..];
    assert!(!added.is_empty());
    let mesh0_n = added.len();
    for (a, b) in before[..mesh0_n].iter().zip(added) {
        assert!(a.approx_eq(*b, 1e-5), "fixture: both meshes coincide");
    }
    let (out, _) = done(standardize(&doc, "humanoid").unwrap());
    let out = Document::parse(&out.to_bytes().unwrap()).unwrap();
    let after = skinned_positions(&out);
    assert_eq!(before.len(), after.len());
    for (i, (a, b)) in before.iter().zip(&after).enumerate() {
        assert!(a.approx_eq(*b, 1e-5), "vertex {i} moved: {a:?} -> {b:?}");
    }
    // Two different tables, not one shared.
    let s = out.array("skins");
    assert_ne!(
        s[0].get("inverseBindMatrices").unwrap().as_usize(),
        s[1].get("inverseBindMatrices").unwrap().as_usize()
    );
}

/// Hands resting with their knuckles turned differently about the hand
/// (here the target's turned 90 degrees): the retarget lays the target's
/// knuckle line on the source's in every frame, so a sword held in the
/// palm points where the source's did. Aligning the hands' directions
/// alone left the target's palm turned by the rest difference (24 degrees
/// on the hero under a Mixamo sword clip).
#[test]
fn retarget_aligns_the_hands_roll_by_the_knuckle_line() {
    use motion_core::math::Quat;
    let rename = |doc: &mut Document, pairs: &[(&str, String)]| {
        for node in doc.json.get_mut("nodes").unwrap().as_arr_mut().unwrap() {
            let name = node
                .get("name")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string();
            if let Some((_, new)) = pairs.iter().find(|(old, _)| *old == name) {
                node.set("name", Json::str(new));
            }
        }
    };
    // The fixture's middle finger and its extra hand bone stand in for the
    // index and little finger roots on both rigs.
    let mut src = humanoid(Naming::Mixamo, false, true).unwrap();
    let mut pairs = Vec::new();
    for side in ["Left", "Right"] {
        pairs.push((
            format!("mixamorig:{side}HandMiddle1"),
            format!("mixamorig:{side}HandIndex1"),
        ));
        pairs.push((
            format!("mixamorig:{side}HandPinky4"),
            format!("mixamorig:{side}HandPinky1"),
        ));
    }
    let pairs: Vec<(&str, String)> = pairs.iter().map(|(a, b)| (a.as_str(), b.clone())).collect();
    rename(&mut src, &pairs);
    let src = Document::parse(&src.to_bytes().unwrap()).unwrap();
    let mut target = humanoid(Naming::Def, false, false).unwrap();
    let mut pairs = Vec::new();
    for side in ["L", "R"] {
        pairs.push((
            format!("DEF-f_middle.01.{side}"),
            format!("DEF-f_index.01.{side}"),
        ));
        pairs.push((
            format!("DEF-palm.04.{side}"),
            format!("DEF-f_pinky.01.{side}"),
        ));
    }
    let pairs: Vec<(&str, String)> = pairs.iter().map(|(a, b)| (a.as_str(), b.clone())).collect();
    rename(&mut target, &pairs);
    // Turn the target's little finger root 90 degrees about the hand.
    let rig = Rig::from_doc(&target).unwrap();
    for side in ["L", "R"] {
        let hand = rig.find(&format!("DEF-hand.{side}")).unwrap();
        let index = rig.find(&format!("DEF-f_index.01.{side}")).unwrap();
        let little = rig.find(&format!("DEF-f_pinky.01.{side}")).unwrap();
        let axis = (rig.head(index) - rig.head(hand)).normalized();
        let off = rig.head(little) - rig.head(hand);
        let pos = rig.head(hand) + Quat::from_axis_angle(axis, 90f64.to_radians()).rotate_vec(off);
        let local = rig.rest_world[hand].inverse().unwrap().apply(pos);
        let node = &mut target.json.get_mut("nodes").unwrap().as_arr_mut().unwrap()[little];
        node.set(
            "translation",
            Json::Arr(vec![
                Json::num(local.x),
                Json::num(local.y),
                Json::num(local.z),
            ]),
        );
    }
    let target = Document::parse(&target.to_bytes().unwrap()).unwrap();
    let (animated, _) = retarget_clips(&target, &[("walk".into(), src.clone())], 30.0).unwrap();
    let s = Mapped::new(&src).unwrap();
    let t = Mapped::new(&animated).unwrap();
    let sa = &Animation::load_all(&src).unwrap()[0];
    let ta = &Animation::load_all(&animated).unwrap()[0];
    let line = |m: &Mapped, w: &[Affine], side: &str| {
        let i = m.map.node_of(&format!("DEF-f_index.01.{side}")).unwrap();
        let p = m.map.node_of(&format!("DEF-f_pinky.01.{side}")).unwrap();
        (w[i].t - w[p].t).normalized()
    };
    let mut worst: f64 = 0.0;
    for f in [0, 7, 15, 22, 30] {
        let time = f as f64 / 30.0;
        let sw = s.rig.world(&sa.sample(&s.rig, time));
        let tw = t.rig.world(&ta.sample(&t.rig, time));
        for side in ["L", "R"] {
            let cos = line(&s, &sw, side)
                .dot(line(&t, &tw, side))
                .clamp(-1.0, 1.0);
            worst = worst.max(cos.acos().to_degrees());
        }
    }
    assert!(worst < 0.5, "knuckle lines differ by {} deg", worst);
}

/// When a target's rest hand is rolled 90 deg around the forearm axis relative
/// to the source (e.g. palm-forward P2.0 vs palm-inward source), retargeting
/// shares the roll with `DEF-forearm` (instead of wringing `DEF-hand` alone)
/// and propagates the hand's roll down to finger and thumb bones so knuckles do
/// not twist 90 deg relative to the palm.
#[test]
fn retarget_shares_hand_roll_with_forearm_and_keeps_fingers_untwisted() {
    use motion_core::animate::write_animation;
    use motion_core::fixture::humanoid_hands;
    use motion_core::glb::set_node_trs;
    use motion_core::math::Quat;
    use motion_core::rig::Trs;

    let mut src = humanoid_hands(false).unwrap();
    let src_rig = Rig::from_doc(&src).unwrap();
    let src_nodes: Vec<usize> = (0..src_rig.names.len())
        .filter(|&i| src_rig.names[i].starts_with("DEF-"))
        .collect();
    let src_tracks: Vec<Vec<Trs>> = src_nodes
        .iter()
        .map(|&i| vec![src_rig.rest[i], src_rig.rest[i]])
        .collect();
    write_animation(&mut src, "idle", &[0.0, 0.5], &src_nodes, &src_tracks, None).unwrap();
    let src = Document::parse(&src.to_bytes().unwrap()).unwrap();

    let mut target = humanoid_hands(false).unwrap();
    let tgt_rig0 = Rig::from_doc(&target).unwrap();
    for side in ["L", "R"] {
        let hand = tgt_rig0.find(&format!("DEF-hand.{side}")).unwrap();
        let mid = tgt_rig0.find(&format!("DEF-f_middle.01.{side}")).unwrap();
        let axis = (tgt_rig0.head(mid) - tgt_rig0.head(hand)).normalized();
        let roll = Quat::from_axis_angle(axis, 90f64.to_radians());
        let (t, r, s) = motion_core::glb::node_trs(&target.array("nodes")[hand]);
        let node = &mut target.array_mut("nodes")[hand];
        set_node_trs(node, t, roll.mul(r).normalized(), s);
    }
    let target = Document::parse(&target.to_bytes().unwrap()).unwrap();

    let (animated, _) = retarget_clips(&target, &[("idle".into(), src.clone())], 24.0).unwrap();
    let s = Mapped::new(&src).unwrap();
    let t = Mapped::new(&animated).unwrap();
    let sa = &Animation::load_all(&src).unwrap()[0];
    let ta = &Animation::load_all(&animated).unwrap()[0];
    let sw = s.rig.world(&sa.sample(&s.rig, 0.0));
    let locals = ta.sample(&t.rig, 0.0);
    let tw = t.rig.world(&locals);

    let line = |m: &Mapped, w: &[Affine], side: &str| {
        let i = m.map.node_of(&format!("DEF-f_index.01.{side}")).unwrap();
        let p = m.map.node_of(&format!("DEF-f_pinky.01.{side}")).unwrap();
        (w[i].t - w[p].t).normalized()
    };
    for side in ["L", "R"] {
        let cos = line(&s, &sw, side)
            .dot(line(&t, &tw, side))
            .clamp(-1.0, 1.0);
        let diff = cos.acos().to_degrees();
        assert!(diff < 0.5, "{side}: knuckle lines differ by {diff} deg");

        let hand = t.map.node_of(&format!("DEF-hand.{side}")).unwrap();
        let hand_local = locals[hand].unwrap_or(t.rig.rest[hand]).r;
        let wrist_delta_deg = hand_local.angle_to(t.rig.rest[hand].r).to_degrees();
        assert!(
            wrist_delta_deg <= 45.0,
            "{side}: wrist twisted {wrist_delta_deg} deg instead of sharing roll with forearm"
        );

        for bone in [
            format!("DEF-f_index.01.{side}"),
            format!("DEF-f_middle.01.{side}"),
            format!("DEF-thumb.01.{side}"),
        ] {
            let b = t.map.node_of(&bone).unwrap();
            let bl = locals[b].unwrap_or(t.rig.rest[b]).r;
            let f_deg = bl.angle_to(t.rig.rest[b].r).to_degrees();
            assert!(
                f_deg < 1.0,
                "{bone}: twisted {f_deg} deg relative to palm on rest-pose clip"
            );
        }
    }
}

#[test]
fn standardize_preserves_single_finger_chain_and_places_palm_sockets() {
    use motion_core::fixture::humanoid_mitten;
    // Compare untwisted vs twisted single-finger rigs in an A-pose: both
    // keep all six finger joints in the skin, preserve vertex positions, and
    // place the exact same world-space palm sockets despite arbitrary joint rolls.
    let mut world_sockets: Vec<[(Vec3, Vec3); 2]> = Vec::new();
    for twisted in [false, true] {
        let src = humanoid_mitten(Naming::Plain, twisted, 75.0).unwrap();
        let before = skinned_positions(&src);
        let (out, report) = done(standardize(&src, "humanoid").unwrap());
        let out = Document::parse(&out.to_bytes().unwrap()).unwrap();
        let after = skinned_positions(&out);
        for (a, b) in before.iter().zip(&after) {
            assert!(a.approx_eq(*b, 1e-5), "twisted={twisted}: {a:?} -> {b:?}");
        }
        // Only Root merges; all six Finger1..3_L/R joints become DEF-f_middle.01..03.
        assert_eq!(report.merged.len(), 1, "{:?}", report.merged);
        assert_eq!(report.merged[0].0, "Root");
        let names = joint_names(&out);
        for side in ["L", "R"] {
            for seg in 1..=3 {
                let want = format!("DEF-f_middle.0{seg}.{side}");
                assert!(names.contains(&want), "missing {want} in {names:?}");
            }
        }
        let rig = Rig::from_doc(&out).unwrap();
        let pair: Vec<(Vec3, Vec3)> = ["L", "R"]
            .iter()
            .map(|side| {
                let sock = rig.find(&format!("Socket_Hand_{side}")).unwrap();
                let knuckle = rig.find(&format!("DEF-f_middle.01.{side}")).unwrap();
                let sw = rig.rest_world[sock];
                let d = (sw.t - rig.head(knuckle)).length();
                assert!(d > 0.02 && d < 0.05, "socket {side} {d} m from knuckle");
                (sw.t, sw.apply_linear(Vec3::new(0.0, 1.0, 0.0)).normalized())
            })
            .collect();
        world_sockets.push([pair[0], pair[1]]);
    }
    for (p0, p1) in world_sockets[0].iter().zip(&world_sockets[1]) {
        assert!(p0.0.approx_eq(p1.0, 1e-6));
        assert!(p0.1.approx_eq(p1.1, 1e-6));
    }
}

#[test]
fn standardize_preserves_existing_arm_and_forearm_twist_helpers_and_drives_them() {
    let mut src = humanoid(Naming::Plain, false, false).unwrap();
    let rig0 = Rig::from_doc(&src).unwrap();
    let mut added_nodes = Vec::new();
    for side in ["L", "R"] {
        let clav = rig0.find(&format!("Clavicle_{side}")).unwrap();
        let up = rig0.find(&format!("UpperArm_{side}")).unwrap();
        let fo = rig0.find(&format!("Forearm_{side}")).unwrap();
        let ha = rig0.find(&format!("Hand_{side}")).unwrap();
        let (ut_t, ut_r, ut_s) = motion_core::glb::node_trs(&src.array("nodes")[up]);
        let mut ut_node = Json::obj(vec![("name", Json::str(&format!("UpperArmTwist_{side}")))]);
        motion_core::glb::set_node_trs(&mut ut_node, ut_t, ut_r, ut_s);
        let (ha_t, _, _) = motion_core::glb::node_trs(&src.array("nodes")[ha]);
        let mut ft_node = Json::obj(vec![("name", Json::str(&format!("ForearmTwist_{side}")))]);
        motion_core::glb::set_node_trs(
            &mut ft_node,
            ha_t.scale(0.5),
            motion_core::math::Quat::IDENTITY,
            Vec3::new(1.0, 1.0, 1.0),
        );
        let nodes = src.array_mut("nodes");
        let ut_idx = nodes.len();
        nodes.push(ut_node);
        let ft_idx = nodes.len();
        nodes.push(ft_node);
        for (parent, child) in [(clav, ut_idx), (fo, ft_idx)] {
            let mut kids = nodes[parent]
                .get("children")
                .and_then(Json::as_arr)
                .map(|a| a.to_vec())
                .unwrap_or_default();
            kids.push(Json::num(child as f64));
            nodes[parent].set("children", Json::Arr(kids));
        }
        added_nodes.push((ut_idx, up));
        added_nodes.push((ft_idx, fo));
    }
    // Add the four twist bones to skins[0] so standardize treats them as weighted joints.
    let ibm_acc = src.array("skins")[0]
        .get("inverseBindMatrices")
        .unwrap()
        .as_usize()
        .unwrap();
    let mut ibm = src.read_accessor(ibm_acc).unwrap();
    let mut skin_joints: Vec<usize> = src.array("skins")[0]
        .get("joints")
        .unwrap()
        .as_arr()
        .unwrap()
        .iter()
        .map(|v| v.as_usize().unwrap())
        .collect();
    for (twist_idx, ref_idx) in added_nodes {
        let pos = skin_joints.iter().position(|&j| j == ref_idx).unwrap();
        let row = ibm[pos].clone();
        skin_joints.push(twist_idx);
        ibm.push(row);
    }
    let new_ibm = src.push_float_accessor(&ibm, "MAT4", false);
    let skins = src.array_mut("skins");
    skins[0].set(
        "joints",
        Json::Arr(skin_joints.iter().map(|&j| Json::num(j as f64)).collect()),
    );
    skins[0].set("inverseBindMatrices", Json::num(new_ibm as f64));

    let (out, report) = done(standardize(&src, "humanoid").unwrap());
    // Neither UpperArmTwist nor ForearmTwist is dropped/merged, and only the
    // two missing thigh_twist helpers are auto-inserted (no duplicate upper_arm_twist).
    assert!(
        !report.merged.iter().any(|(from, _)| from.contains("Twist")),
        "twist bone merged: {:?}",
        report.merged
    );
    assert_eq!(
        report.helpers,
        vec![
            "DEF-thigh_twist.L".to_string(),
            "DEF-thigh_twist.R".to_string()
        ]
    );
    let rig = Rig::from_doc(&out).unwrap();
    let fo = rig.find("DEF-forearm.R").unwrap();
    let ft = rig.find("DEF-forearm_twist.R").unwrap();
    let ha = rig.find("DEF-hand.R").unwrap();
    assert_eq!(rig.parent[ft], Some(fo));

    // Twist DEF-hand.R by 60 deg about the forearm axis + 20 deg wrist bend:
    // DEF-forearm_twist.R takes half the twist (~30 deg) and none of the bend.
    let axis_f = (rig.rest[ha].t).normalized();
    let perp = if axis_f.x.abs() < 0.9 {
        axis_f.cross(Vec3::new(1.0, 0.0, 0.0)).normalized()
    } else {
        axis_f.cross(Vec3::new(0.0, 1.0, 0.0)).normalized()
    };
    let mut locals = vec![None; rig.names.len()];
    let mut hl = rig.rest[ha];
    hl.r = motion_core::math::Quat::from_axis_angle(perp, 20.0f64.to_radians())
        .mul(motion_core::math::Quat::from_axis_angle(
            axis_f,
            60.0f64.to_radians(),
        ))
        .mul(hl.r)
        .normalized();
    locals[ha] = Some(hl);
    motion_core::helpers::drive(&rig, &mut locals);
    let ft_delta = locals[ft].unwrap().r.mul(rig.rest[ft].r.conj());
    let ft_deg = ft_delta
        .angle_to(motion_core::math::Quat::IDENTITY)
        .to_degrees();
    assert!(
        (ft_deg - 30.0).abs() < 1.0,
        "expected ~30 deg forearm twist share, got {ft_deg}"
    );
}

/// Hands and fingers come out of `standardize` in the game's frame whatever
/// the rig's rest rotations: a `+X` turn of a finger joint moves the next
/// joint into the palm (the thumb across it), the hand's palm faces `-Z`,
/// the skinned mesh stays put, and a second pass turns nothing.
#[test]
fn standardize_turns_hands_and_fingers_into_the_games_frame() {
    use motion_core::fixture::humanoid_hands;
    for twisted in [false, true] {
        let src = humanoid_hands(twisted).unwrap();
        let before = skinned_positions(&src);
        let (out, report) = done(standardize(&src, "humanoid").unwrap());
        let out = Document::parse(&out.to_bytes().unwrap()).unwrap();
        let after = skinned_positions(&out);
        for (a, b) in before.iter().zip(&after) {
            assert!(a.approx_eq(*b, 1e-5), "twisted={twisted}: {a:?} -> {b:?}");
        }
        assert!(
            !report.hands_turned.is_empty(),
            "twisted={twisted}: nothing turned"
        );
        let rig = Rig::from_doc(&out).unwrap();
        // Palms down, index toward +Z: the palm is -Y, the little finger -Z.
        let palm = Vec3::new(0.0, -1.0, 0.0);
        let to_pinky = Vec3::new(0.0, 0.0, -1.0);
        for side in ["L", "R"] {
            let hand = rig.find(&format!("DEF-hand.{side}")).unwrap();
            let z = rig.rest_world[hand]
                .apply_linear(Vec3::new(0.0, 0.0, 1.0))
                .normalized();
            assert!(z.dot(palm) < -0.99, "{side} hand -Z isn't the palm: {z:?}");
            for f in ["thumb", "f_index", "f_middle", "f_ring", "f_pinky"] {
                for seg in ["01", "02"] {
                    let j = rig.find(&format!("DEF-{f}.{seg}.{side}")).unwrap();
                    let next = rig.children[j][0];
                    let w = rig.rest_world[j];
                    let x = w.apply_linear(Vec3::new(1.0, 0.0, 0.0)).normalized();
                    let v = rig.head(next) - rig.head(j);
                    let moved = x.cross(v);
                    let toward = if f == "thumb" { palm + to_pinky } else { palm };
                    assert!(
                        moved.dot(toward) > 0.0,
                        "{side} {f}.{seg}: +X turns it out of the palm"
                    );
                }
            }
        }
        let (_, again) = done(standardize(&out, "humanoid").unwrap());
        assert!(
            again.hands_turned.is_empty(),
            "second pass turned {:?}",
            again.hands_turned
        );
    }
}

/// A clip library (`clip-lib`: the skeleton and the clips, no skin) is a
/// clip source like the rig it was cut from: the game's shared library
/// plays on a character with the same keys the animated rig gives.
#[test]
fn a_clip_library_without_a_skin_is_a_clip_source() {
    use motion_core::cliplib::clip_library;
    let src = humanoid(Naming::Def, false, true).unwrap();
    let (lib, _) = clip_library(&src).unwrap();
    assert!(lib.array("skins").is_empty(), "the library keeps no skin");
    let body = humanoid(Naming::Plain, true, false).unwrap();
    let (target, _) = done(standardize(&body, "humanoid").unwrap());
    let (from_rig, _) = retarget_clips(&target, &[("walk".into(), src)], 30.0).unwrap();
    let (from_lib, reports) = retarget_clips(&target, &[("walk".into(), lib)], 30.0).unwrap();
    assert!(reports[0].bones_driven >= REQUIRED.len());
    let t = Mapped::new(&from_rig).unwrap();
    let a = &Animation::load_all(&from_rig).unwrap()[0];
    let b = &Animation::load_all(&from_lib).unwrap()[0];
    for f in [0, 7, 15, 22, 30] {
        let time = f as f64 / 30.0;
        let wa = t.rig.world(&a.sample(&t.rig, time));
        let wb = t.rig.world(&b.sample(&t.rig, time));
        for (i, (x, y)) in wa.iter().zip(&wb).enumerate() {
            assert!(
                (x.t - y.t).length() < 1e-9,
                "frame {f}, node {}: {:?} vs {:?}",
                t.rig.names[i],
                x.t,
                y.t
            );
        }
    }
}

/// Known answer for `animate --keep-clips --keep-sockets` (baking a clip
/// library onto a character that has clips of its own): the target's own
/// clip comes out key for key, the library's clips are added beside it, a
/// library clip named like one of the target's is left out, and the hand
/// sockets keep their rotation, which a plain retarget turns.
#[test]
fn retarget_keeping_leaves_the_targets_own_clips_and_sockets() {
    use motion_core::animate::{retarget_keeping, retarget_with, Keep};
    // The library: a standardized rig (so it has hand sockets, with its own
    // joint rolls) carrying the fixture's walk.
    let walk = humanoid(Naming::Mixamo, true, true).unwrap();
    let (lib_body, _) =
        done(standardize(&humanoid(Naming::Mixamo, true, false).unwrap(), "humanoid").unwrap());
    let walk_src = [("walk.glb".to_string(), walk)];
    let (src, _) = retarget_with(&lib_body, &walk_src, 30.0, None, None, false).unwrap();
    let src = Document::parse(&src.to_bytes().unwrap()).unwrap();
    let (body, _) =
        done(standardize(&humanoid(Naming::Plain, false, false).unwrap(), "humanoid").unwrap());
    let sources = [("lib.glb".to_string(), src.clone())];
    // A target with one clip of its own, "own".
    let own_pick = vec![("walk".to_string(), "own".to_string())];
    // (Its sockets left as standardize placed them.)
    let mut as_built = Keep {
        sockets: true,
        ..Default::default()
    };
    let (target, _) = retarget_keeping(
        &body,
        &sources,
        30.0,
        Some(&own_pick),
        None,
        false,
        &mut as_built,
    )
    .unwrap();
    let target = Document::parse(&target.to_bytes().unwrap()).unwrap();
    let own_before = Animation::load_all(&target).unwrap();
    assert_eq!(own_before.len(), 1);

    let mut keep = Keep {
        clips: true,
        sockets: true,
        ..Default::default()
    };
    let (out, reports) =
        retarget_keeping(&target, &sources, 30.0, None, None, false, &mut keep).unwrap();
    let out = Document::parse(&out.to_bytes().unwrap()).unwrap();
    let after = Animation::load_all(&out).unwrap();
    let names: Vec<&str> = after.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["own", "walk"]);
    assert_eq!(reports.len(), 1);
    assert!(keep.skipped.is_empty());
    let rig_t = Rig::from_doc(&target).unwrap();
    let rig_o = Rig::from_doc(&out).unwrap();
    let (a, b) = (&own_before[0], &after[0]);
    assert_eq!(a.duration, b.duration);
    for f in 0..=30 {
        let time = f as f64 / 30.0;
        let (pa, pb) = (a.sample(&rig_t, time), b.sample(&rig_o, time));
        for (x, y) in pa.iter().zip(&pb) {
            assert_eq!(x.is_some(), y.is_some());
            if let (Some(x), Some(y)) = (x, y) {
                let (dt, dr) = ((x.t - y.t).length(), x.r.angle_to(y.r));
                assert!(
                    dt < 1e-12 && dr < 1e-6,
                    "own clip changed at {time}: {dt} m, {dr} rad"
                );
            }
        }
    }
    let mut turned_plain = false;
    let (plain, _) = retarget_with(&target, &sources, 30.0, None, None, false).unwrap();
    let rig_p = Rig::from_doc(&plain).unwrap();
    for side in ["L", "R"] {
        let name = format!("Socket_Hand_{side}");
        let (t, o, p) = (
            rig_t.find(&name).unwrap(),
            rig_o.find(&name).unwrap(),
            rig_p.find(&name).unwrap(),
        );
        assert!(
            rig_t.rest[t].r.angle_to(rig_o.rest[o].r) < 1e-9,
            "{name} turned"
        );
        turned_plain |= rig_t.rest[t].r.angle_to(rig_p.rest[p].r) > 1e-3;
    }
    assert!(
        turned_plain,
        "a plain retarget should turn the sockets here"
    );

    // A library clip named like the target's own is left out.
    let clash = vec![("walk".to_string(), "own".to_string())];
    let mut keep = Keep {
        clips: true,
        ..Default::default()
    };
    let (out, reports) = retarget_keeping(
        &target,
        &sources,
        30.0,
        Some(&clash),
        None,
        false,
        &mut keep,
    )
    .unwrap();
    assert!(reports.is_empty());
    assert_eq!(keep.skipped, ["own"]);
    assert_eq!(Animation::load_all(&out).unwrap().len(), 1);

    // With `replace` it takes the target's clip's place; the rest stay.
    let (two, _) = retarget_keeping(
        &target,
        &sources,
        30.0,
        None,
        None,
        false,
        &mut Keep {
            clips: true,
            sockets: true,
            ..Default::default()
        },
    )
    .unwrap();
    let mut keep = Keep {
        clips: true,
        replace: true,
        ..Default::default()
    };
    let (out, reports) =
        retarget_keeping(&two, &sources, 30.0, Some(&clash), None, false, &mut keep).unwrap();
    assert_eq!(reports.len(), 1);
    assert_eq!(keep.replaced, ["own"]);
    let names: Vec<String> = Animation::load_all(&out)
        .unwrap()
        .into_iter()
        .map(|a| a.name)
        .collect();
    assert_eq!(names, ["walk", "own"]);
}
