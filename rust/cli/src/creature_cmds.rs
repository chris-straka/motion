// Creature motion commands: profile from a rig, random poses and the
// exam motion, synthetic detections, the two-view solve, and scoring.
// Spec: docs/creature.md.

use crate::{parse_f64, parse_usize, read_file, write_file, Cmd};
use motion_core::clip::{emit_clip, parse_clip};
use motion_core::creature::align::{prepare, TimeMode};
use motion_core::creature::anybody;
use motion_core::creature::compare::compare;
use motion_core::creature::detect::{project_clip, Detections};
use motion_core::creature::gait;
use motion_core::creature::glbanim::clip_to_glb;
use motion_core::creature::motion::{exam_motion, training_poses};
use motion_core::creature::profile::Creature;
use motion_core::creature::reach::{reach, ReachParams};
use motion_core::creature::rigcheck::{from_glb, Options};
use motion_core::creature::solve::{solve, SolveParams};
use motion_core::glb::Document;
use motion_core::json::{emit_pretty, Json};
use motion_core::math::Vec3;

fn load_creature(cmd: &Cmd) -> Result<Creature, (i32, String)> {
    let text = read_file(cmd.required("creature")?)?;
    Creature::parse(&text).map_err(|e| (2, format!("creature: {}", e)))
}

fn parse_seed(cmd: &Cmd) -> Result<u64, (i32, String)> {
    match cmd.get("seed") {
        None => Ok(1),
        Some(v) => v.parse::<u64>().map_err(|_| {
            (
                1,
                format!("--seed must be a non-negative integer, got '{}'", v),
            )
        }),
    }
}

fn parse_forward(v: Option<&str>) -> Result<Option<Vec3>, (i32, String)> {
    Ok(match v.unwrap_or("auto") {
        "auto" => None,
        "+x" => Some(Vec3::new(1.0, 0.0, 0.0)),
        "-x" => Some(Vec3::new(-1.0, 0.0, 0.0)),
        "+y" => Some(Vec3::new(0.0, 1.0, 0.0)),
        "-y" => Some(Vec3::new(0.0, -1.0, 0.0)),
        other => {
            return Err((
                1,
                format!(
                    "--forward must be auto|+x|-x|+y|-y (Blender Z-up axes), got '{}'",
                    other
                ),
            ))
        }
    })
}

/// creature-profile --rig IN.glb --output creature.json [--clean-glb OUT.glb]
/// [--forward auto|+x|-x|+y|-y] [--name N] [--view-size 512] [--report r.json]
pub fn cmd_profile(cmd: &Cmd) -> Result<String, (i32, String)> {
    let rig_path = cmd.required("rig")?;
    let output = cmd.required("output")?.to_string();
    let doc = Document::read(rig_path).map_err(|e| (2, format!("rig: {}", e)))?;
    let name = cmd.get("name").map(str::to_string).unwrap_or_else(|| {
        std::path::Path::new(rig_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("creature")
            .to_string()
    });
    let opts = Options {
        forward: parse_forward(cmd.get("forward"))?,
        view_size: parse_usize(cmd, "view-size", 512)?.max(16),
        name,
    };
    let built = from_glb(&doc, &opts).map_err(|e| (3, e))?;
    write_file(&output, &built.creature.emit().map_err(|e| (3, e))?)?;
    if let Some(p) = cmd.get("clean-glb") {
        built.glb.write(p).map_err(|e| (3, e))?;
    }
    let mut r = String::new();
    r.push_str("=== motionforge creature-profile ===\n");
    let c = &built.creature;
    let k = &built.checks;
    r.push_str(&format!(
        "bones: {} (from {} joints; {} fingers folded, {} out-of-body cut)\n",
        c.skeleton.len(),
        k.joints_in,
        k.fingers_folded,
        k.out_of_body_cut
    ));
    r.push_str(&format!(
        "legs on the ground: {} of {} have a bone; feet: {}\n",
        k.legs_with_bone,
        k.legs_found,
        c.feet
            .iter()
            .map(|&f| c.skeleton.bones[f].name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    ));
    r.push_str(&format!(
        "symmetry: {} of {} side joints have a mirror\n",
        k.side_matched, k.side_joints
    ));
    r.push_str(&format!(
        "joints left outside the body: {}\n",
        k.out_of_body_left
    ));
    r.push_str(&format!(
        "forward: ({:.0}, {:.0}, 0) [{}]\n",
        c.forward.x, c.forward.y, k.forward_reason
    ));
    r.push_str(&format!(
        "height: {:.3} m, ground z {:.3}\n",
        c.height, c.ground
    ));
    for v in &c.views {
        r.push_str(&format!(
            "view {}: at ({:.2}, {:.2}, {:.2}) looking at ({:.2}, {:.2}, {:.2}), fov {:.0} deg, {}x{}\n",
            v.name,
            v.position.x,
            v.position.y,
            v.position.z,
            v.look_at.x,
            v.look_at.y,
            v.look_at.z,
            v.fov_y_deg,
            v.width,
            v.height
        ));
    }
    if !built.pruned.is_empty() {
        r.push_str(&format!("pruned: {}\n", built.pruned.join(", ")));
    }
    r.push_str(&format!("score: {:.4}\n", k.score()));
    if let Some(p) = cmd.get("report") {
        let mut j = k.to_json();
        j.set("name", Json::str(&c.name));
        j.set(
            "pruned",
            Json::Arr(built.pruned.iter().map(|s| Json::str(s)).collect()),
        );
        j.set(
            "feet",
            Json::Arr(
                c.feet
                    .iter()
                    .map(|&f| Json::str(&c.skeleton.bones[f].name))
                    .collect(),
            ),
        );
        write_file(p, &emit_pretty(&j).map_err(|e| (3, e))?)?;
        r.push_str(&format!("report: {}\n", p));
    }
    if let Some(p) = cmd.get("clean-glb") {
        r.push_str(&format!("clean glb: {}\n", p));
    }
    r.push_str(&format!("output: {}\n", output));
    Ok(r)
}

/// creature-poses --creature c.json --output clip.json [--count 3000] [--seed 1] [--fast-ratio 0.5]
pub fn cmd_poses(cmd: &Cmd) -> Result<String, (i32, String)> {
    let c = load_creature(cmd)?;
    let output = cmd.required("output")?.to_string();
    let count = parse_usize(cmd, "count", 3000)?;
    if count == 0 {
        return Err((1, "--count must be at least 1".into()));
    }
    let seed = parse_seed(cmd)?;
    let fast = parse_f64(cmd, "fast-ratio", 0.5)?;
    if !(0.0..=1.0).contains(&fast) {
        return Err((1, "--fast-ratio must be in [0, 1]".into()));
    }
    let clip = training_poses(&c, count, seed, fast);
    write_file(&output, &emit_clip(&clip).map_err(|e| (3, e))?)?;
    let mut r = String::new();
    r.push_str("=== motionforge creature-poses ===\n");
    r.push_str(&format!(
        "samples: {} (frames 3k, 3k+1, 3k+2 = before, pose, after; render 3k+1 with a one-frame shutter)\n",
        count
    ));
    r.push_str(&format!("fast ratio: {:.2}, seed: {}\n", fast, seed));
    r.push_str(&format!("output: {}\n", output));
    Ok(r)
}

/// creature-motion --creature c.json --output clip.json [--frames 48] [--fps 24] [--seed 1] [--amplitude 0.8]
pub fn cmd_motion(cmd: &Cmd) -> Result<String, (i32, String)> {
    let c = load_creature(cmd)?;
    let output = cmd.required("output")?.to_string();
    let frames = parse_usize(cmd, "frames", 48)?;
    if frames == 0 {
        return Err((1, "--frames must be at least 1".into()));
    }
    let fps = parse_f64(cmd, "fps", 24.0)?;
    if !(fps > 0.0 && fps <= 1e4) {
        return Err((1, "--fps must be in (0, 1e4]".into()));
    }
    let seed = parse_seed(cmd)?;
    let amplitude = parse_f64(cmd, "amplitude", 0.8)?;
    if !(0.0..=1.0).contains(&amplitude) {
        return Err((1, "--amplitude must be in [0, 1]".into()));
    }
    let clip = exam_motion(&c, frames, fps, seed, amplitude);
    write_file(&output, &emit_clip(&clip).map_err(|e| (3, e))?)?;
    let mut r = String::new();
    r.push_str("=== motionforge creature-motion ===\n");
    r.push_str(&format!(
        "frames: {} at {} fps, seed {}, amplitude {:.2} of the limits\n",
        frames, fps, seed, amplitude
    ));
    r.push_str(&format!("output: {}\n", output));
    Ok(r)
}

/// creature-project --creature c.json --input clip.json --output det.json [--noise-px 0] [--drop 0] [--seed 1]
pub fn cmd_project(cmd: &Cmd) -> Result<String, (i32, String)> {
    let c = load_creature(cmd)?;
    let clip = parse_clip(&read_file(cmd.required("input")?)?)
        .map_err(|e| (2, format!("input: {}", e)))?;
    let output = cmd.required("output")?.to_string();
    let noise = parse_f64(cmd, "noise-px", 0.0)?;
    let drop = parse_f64(cmd, "drop", 0.0)?;
    if noise < 0.0 || !(0.0..=1.0).contains(&drop) {
        return Err((1, "--noise-px must be >= 0 and --drop in [0, 1]".into()));
    }
    let seed = parse_seed(cmd)?;
    if clip.skeleton.len() != c.skeleton.len() {
        return Err((2, "input: clip is not on the creature's skeleton".into()));
    }
    let dets = project_clip(&c, &clip, noise, drop, seed);
    write_file(&output, &dets.emit().map_err(|e| (3, e))?)?;
    let mut r = String::new();
    r.push_str("=== motionforge creature-project ===\n");
    r.push_str(&format!(
        "frames: {}, views: {}, joints: {}, noise {:.2} px, drop {:.2}, seed {}\n",
        dets.frames.len(),
        dets.views.join(", "),
        dets.joints.len(),
        noise,
        drop,
        seed
    ));
    r.push_str(&format!("output: {}\n", output));
    Ok(r)
}

/// creature-solve --creature c.json --detections det.json --output clip.json
/// [--glb-in rig.glb --glb-out anim.glb [--clip-name NAME]] [--no-pin] [--force]
/// [--smooth-sigma 1] [--quat-sigma 0.8] [--max-gap-ratio 0.08] [--max-motion-ratio 0.5]
/// [--min-conf 0.2] [--report r.json]
/// [--align-views [--align-frame 0]] [--align-time off|lag|warp|auto [--max-lag 12]]
/// [--aligned-out det.json]
pub fn cmd_solve(cmd: &Cmd) -> Result<String, (i32, String)> {
    let c = load_creature(cmd)?;
    let dets = Detections::parse(&read_file(cmd.required("detections")?)?)
        .map_err(|e| (2, format!("detections: {}", e)))?;
    let output = cmd.required("output")?.to_string();
    let params = SolveParams {
        smooth_sigma: parse_f64(cmd, "smooth-sigma", 1.0)?.max(0.0),
        quat_sigma: parse_f64(cmd, "quat-sigma", 0.8)?.max(0.0),
        pin: !cmd.flag("no-pin"),
        max_gap_ratio: parse_f64(cmd, "max-gap-ratio", 0.08)?,
        max_motion_ratio: parse_f64(cmd, "max-motion-ratio", 0.5)?,
        min_conf: parse_f64(cmd, "min-conf", 0.2)?,
        force: cmd.flag("force"),
        align_views: cmd.flag("align-views"),
        align_frame: parse_usize(cmd, "align-frame", 0)?,
        time_mode: match cmd.get("align-time") {
            None => TimeMode::Off,
            Some(s) => TimeMode::parse(s)
                .ok_or_else(|| (1, "--align-time takes off, lag, warp or auto".to_string()))?,
        },
        max_lag: parse_usize(cmd, "max-lag", 12)?,
    };
    if params.max_gap_ratio <= 0.0 || params.max_motion_ratio <= 0.0 {
        return Err((
            1,
            "--max-gap-ratio and --max-motion-ratio must be > 0".into(),
        ));
    }
    let (glb_in, glb_out) = (cmd.get("glb-in"), cmd.get("glb-out"));
    if glb_in.is_some() != glb_out.is_some() {
        return Err((1, "--glb-in and --glb-out go together".into()));
    }
    if let Some(p) = cmd.get("aligned-out") {
        let (aligned, _) = prepare(&c, &dets, &params).map_err(|e| (3, e))?;
        write_file(p, &aligned.emit().map_err(|e| (3, e))?)?;
    }
    let (clip, report) = solve(&c, &dets, &params).map_err(|e| (3, e))?;
    write_file(&output, &emit_clip(&clip).map_err(|e| (3, e))?)?;
    let mut r = String::new();
    r.push_str("=== motionforge creature-solve ===\n");
    r.push_str(&format!(
        "frames: {} at {} fps; joints seen: {} of {}\n",
        report.frames, dets.fps, report.joints_seen, report.joints_total
    ));
    if let Some(a) = &report.align {
        r.push_str(&format!(
            "before lining up: median ray gap {:.2}% of height, motion ratio {:.3}\n",
            a.gap_before * 100.0,
            a.ratio_before
        ));
        if let Some(t) = &a.timing {
            r.push_str(&format!(
                "timing: {} -> {} frames (timestamps off the grid by up to {:.2} frames{})\n",
                t.frames_in,
                t.frames_out,
                t.max_jitter_frames,
                if t.resampled { ", resampled" } else { "" }
            ));
        }
        for f in &a.fits {
            r.push_str(&format!(
                "camera {}: zoom {:.4}, shift ({:.1}, {:.1}) px; frame fit {:.1} -> {:.1} px rms over {} joints\n",
                f.view, f.scale, f.du, f.dv, f.rms_before_px, f.rms_after_px, f.joints
            ));
        }
        if let Some(t) = &a.time {
            r.push_str(&format!(
                "time: {} ({}); {} lag {:.2} frames; motion ratio none {:.3}, lag {:.3}{}; {} frames kept from frame {}\n",
                t.used,
                t.reason,
                t.view,
                t.lag_frames,
                t.ratio_none,
                t.ratio_lag,
                match t.ratio_warp {
                    Some(w) => format!(
                        ", warp {:.3} (lag {:.1}..{:.1})",
                        w, t.warp_lag_min, t.warp_lag_max
                    ),
                    None => String::new(),
                },
                t.frames_kept,
                t.first_frame
            ));
        }
    }
    r.push_str(&format!(
        "views agree: {} (median ray gap {:.2}% of height, motion ratio {:.3})\n",
        if report.consistent {
            "yes"
        } else {
            "NO (forced)"
        },
        report.median_gap_ratio * 100.0,
        report.motion_ratio
    ));
    r.push_str(&format!(
        "fit residual: {:.1} mm rms; limited bone-frames: {}\n",
        report.residual_mm, report.limited
    ));
    r.push_str(&format!(
        "feet: {} plants, max pin shift {:.1} mm\n",
        report.plants, report.max_pin_shift_mm
    ));
    if let (Some(gi), Some(go)) = (glb_in, glb_out) {
        let doc = Document::read(gi).map_err(|e| (2, format!("glb-in: {}", e)))?;
        let name = cmd.get("clip-name").unwrap_or("creature");
        let out = clip_to_glb(&doc, &clip, name).map_err(|e| (3, e))?;
        out.write(go).map_err(|e| (3, e))?;
        r.push_str(&format!("glb: {} (animation \"{}\")\n", go, name));
    }
    if let Some(p) = cmd.get("report") {
        write_file(p, &emit_pretty(&report.to_json()).map_err(|e| (3, e))?)?;
        r.push_str(&format!("report: {}\n", p));
    }
    r.push_str(&format!("output: {}\n", output));
    Ok(r)
}

/// creature-gait --creature c.json [--glb-in rig.glb --glb-out out.glb]
/// [--clips walk,trot,attack] [--frames 24] [--fps 24] [--rom rom.ron]
/// [--clips-json <dir>] (each clip also as <dir>/<name>.clip.json, for the renderer)
///
/// A quadruped's parts read from its profile; a walk and a lunge made on
/// its own skeleton and written into its GLB; its range of motion as a
/// weightforge pose set.
pub fn cmd_gait(cmd: &Cmd) -> Result<String, (i32, String)> {
    let c = load_creature(cmd)?;
    let parts = gait::parts(&c).map_err(|e| (3, e))?;
    let frames = parse_usize(cmd, "frames", 24)?;
    if frames < 2 {
        return Err((1, "--frames must be at least 2".into()));
    }
    let fps = parse_f64(cmd, "fps", 24.0)?;
    if !(fps > 0.0 && fps <= 1e4) {
        return Err((1, "--fps must be in (0, 1e4]".into()));
    }
    let name = |b: usize| c.skeleton.bones[b].name.as_str();
    let list = |bones: &[usize]| {
        bones
            .iter()
            .map(|&b| name(b))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut r = String::new();
    r.push_str("=== motionforge creature-gait ===\n");
    for leg in &parts.legs {
        r.push_str(&format!(
            "{} {} leg: {}\n",
            if leg.front { "front" } else { "hind" },
            if leg.left { "left" } else { "right" },
            list(&leg.bones)
        ));
    }
    r.push_str(&format!("spine: {}\n", list(&parts.spine)));
    r.push_str(&format!("neck: {}\n", list(&parts.neck)));
    r.push_str(&format!("tail: {}\n", list(&parts.tail)));
    if let Some(p) = cmd.get("rom") {
        write_file(p, &gait::rom_ron(&c, &parts))?;
        r.push_str(&format!("rom: {}\n", p));
    }
    match (cmd.get("glb-in"), cmd.get("glb-out")) {
        (Some(gi), Some(go)) => {
            let mut doc = Document::read(gi).map_err(|e| (2, format!("glb-in: {}", e)))?;
            let wanted = cmd.get("clips").unwrap_or("walk,trot,attack");
            for clip_name in wanted.split(',').filter(|s| !s.is_empty()) {
                let planted = |g: gait::Gait| {
                    let s = gait::stride(&c, &parts, g, fps);
                    let note = format!(
                        ", feet planted: move the body {:.3} m/s ({:.2} s a cycle, each foot down {:.0}% of it over {:.3} m)",
                        s.speed,
                        s.period,
                        s.duty * 100.0,
                        s.stance
                    );
                    (s.clip, note)
                };
                let (clip, note) = match clip_name {
                    "walk" => planted(gait::Gait::Walk),
                    "trot" => planted(gait::Gait::Trot),
                    "walk_spot" => (gait::walk_spot(&c, &parts, frames, fps), String::new()),
                    "attack" => (gait::attack(&c, &parts, frames, fps), String::new()),
                    other => {
                        return Err((
                            1,
                            format!(
                                "--clips: unknown clip '{}' (walk, trot, walk_spot, attack)",
                                other
                            ),
                        ))
                    }
                };
                if let Some(dir) = cmd.get("clips-json") {
                    let path = format!("{}/{}.clip.json", dir.trim_end_matches('/'), clip_name);
                    let text = motion_core::clip::emit_clip(&clip).map_err(|e| (3, e))?;
                    write_file(&path, &text)?;
                }
                doc = clip_to_glb(&doc, &clip, clip_name).map_err(|e| (3, e))?;
                r.push_str(&format!(
                    "clip {}: {} frames at {} fps{}\n",
                    clip_name,
                    clip.frames.len(),
                    fps,
                    note
                ));
            }
            doc.write(go).map_err(|e| (3, e))?;
            r.push_str(&format!("glb: {}\n", go));
        }
        (None, None) => {}
        _ => return Err((1, "--glb-in and --glb-out go together".into())),
    }
    Ok(r)
}

/// creature-compare --creature c.json --truth t.json --solved s.json [--output scores.json]
pub fn cmd_compare(cmd: &Cmd) -> Result<String, (i32, String)> {
    let c = load_creature(cmd)?;
    let truth = parse_clip(&read_file(cmd.required("truth")?)?)
        .map_err(|e| (2, format!("truth: {}", e)))?;
    let solved = parse_clip(&read_file(cmd.required("solved")?)?)
        .map_err(|e| (2, format!("solved: {}", e)))?;
    let scores = compare(&c, &truth, &solved).map_err(|e| (2, e))?;
    let mut r = String::new();
    r.push_str("=== motionforge creature-compare ===\n");
    r.push_str(&format!("frames compared: {}\n", scores.frames));
    r.push_str(&format!(
        "bone rotation error: mean {:.2} deg ({:.2} deg over bones with children), max {:.2} deg\n",
        scores.mean_deg, scores.mean_deg_inner, scores.max_deg
    ));
    r.push_str(&format!(
        "joint position error: mean {:.1} mm, max {:.1} mm\n",
        scores.mean_mm, scores.max_mm
    ));
    r.push_str(&format!(
        "foot slide: {:.1} mm per still frame ({} still foot-frames)\n",
        scores.foot_slide_mm, scores.still_frames
    ));
    for b in &scores.bones {
        r.push_str(&format!(
            "  {}: {:.2} deg (max {:.2}), {:.1} mm (max {:.1})\n",
            b.name, b.mean_deg, b.max_deg, b.mean_mm, b.max_mm
        ));
    }
    if let Some(p) = cmd.get("output") {
        write_file(p, &emit_pretty(&scores.to_json()).map_err(|e| (3, e))?)?;
        r.push_str(&format!("output: {}\n", p));
    }
    Ok(r)
}

/// creature-clips --glb-in rig.glb --glb-out out.glb [--creature c.json]
/// [--clips idle,attack] [--fps 24] [--replace] [idle style flags]
///
/// An idle and an attack for a creature of any body plan (two-legged,
/// winged, many-limbed, legless), its parts read from the skeleton's
/// shape; bones a planted foot hangs from stay still. The clips go into
/// the rig given (its own joints, by name), beside any clips it has. With
/// no `--creature` the profile is read from the rig itself.
pub fn cmd_clips(cmd: &Cmd) -> Result<String, (i32, String)> {
    let (gi, go) = (cmd.required("glb-in")?, cmd.required("glb-out")?);
    let mut doc = Document::read(gi).map_err(|e| (2, format!("glb-in: {}", e)))?;
    let c = match cmd.get("creature") {
        Some(_) => load_creature(cmd)?,
        None => {
            let opts = Options {
                forward: parse_forward(cmd.get("forward"))?,
                view_size: 64,
                name: "creature".into(),
            };
            from_glb(&doc, &opts)
                .map_err(|e| (3, format!("{}: no creature profile: {}", gi, e)))?
                .creature
        }
    };
    let fps = parse_f64(cmd, "fps", 24.0)?;
    if !(fps > 0.0 && fps <= 1e4) {
        return Err((1, "--fps must be in (0, 1e4]".into()));
    }
    let style = idle_style(cmd)?;
    let body = anybody::read(&c);
    let name = |b: usize| c.skeleton.bones[b].name.as_str();
    let list = |bones: &[usize]| {
        bones
            .iter()
            .map(|&b| name(b))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut r = String::new();
    r.push_str("=== motionforge creature-clips ===\n");
    r.push_str(&format!("front: {}\n", list(&body.front)));
    r.push_str(&format!("back: {}\n", list(&body.back)));
    for leg in &body.legs {
        r.push_str(&format!("leg: {}\n", list(leg)));
    }
    for arm in &body.arms {
        r.push_str(&format!("arm: {}\n", list(arm)));
    }
    r.push_str(&format!(
        "free to move: front {}, back {}; {}\n",
        body.free_front().len(),
        body.free_back().len(),
        if body.floats {
            "stands on nothing"
        } else {
            "stands on its feet"
        }
    ));
    let have: Vec<String> = doc
        .array("animations")
        .iter()
        .filter_map(|a| a.get("name").and_then(|n| n.as_str()).map(str::to_string))
        .collect();
    let wanted = cmd.get("clips").unwrap_or("idle,attack");
    let replace = cmd.flag("replace");
    for clip_name in wanted.split(',').filter(|s| !s.is_empty()) {
        if have.iter().any(|h| h == clip_name) {
            if !replace {
                return Err((
                    1,
                    format!(
                        "the rig already has a clip named '{}' (--replace to make it again)",
                        clip_name
                    ),
                ));
            }
            doc.array_mut("animations")
                .retain(|a| a.get("name").and_then(|n| n.as_str()) != Some(clip_name));
            doc.compact();
        }
        let (clip, note) = match clip_name {
            "idle" => (anybody::idle(&c, &body, &style, fps), String::new()),
            "walk" => {
                let s = anybody::walk_stride(&c, &body, fps).map_err(|e| (3, e))?;
                let note = format!(
                    ", move the body {:.3} m/s ({:.2} s a cycle, stance {:.3} m)",
                    s.speed, s.period, s.stance
                );
                (s.clip, note)
            }
            "attack" => (
                anybody::attack(&c, &body, fps.round() as usize, fps),
                String::new(),
            ),
            "sweep" => (
                anybody::sweep(&c, &body, (0.75 * fps).round() as usize, fps),
                String::new(),
            ),
            other => {
                return Err((
                    1,
                    format!(
                        "--clips: unknown clip '{}' (idle, walk, attack, sweep)",
                        other
                    ),
                ))
            }
        };
        doc = clip_to_glb(&doc, &clip, clip_name).map_err(|e| (3, e))?;
        r.push_str(&format!(
            "clip {}: {} frames at {} fps{}\n",
            clip_name,
            clip.frames.len(),
            fps,
            note
        ));
    }
    doc.write(go).map_err(|e| (3, e))?;
    r.push_str(&format!("glb: {}\n", go));
    Ok(r)
}

/// The idle's style from `--period --breaths --breath --sway --arm-breath`
/// and the relaxed arms from `--arm-out --arm-bend --arm-pronate`.
fn idle_style(cmd: &Cmd) -> Result<anybody::IdleStyle, (i32, String)> {
    let d = anybody::IdleStyle::default();
    let period = parse_f64(cmd, "period", d.period)?;
    if !(period > 0.0 && period <= 600.0) {
        return Err((1, "--period must be in (0, 600] seconds".into()));
    }
    let breaths = parse_usize(cmd, "breaths", d.breaths)?;
    if breaths == 0 {
        return Err((1, "--breaths must be at least 1".into()));
    }
    let arm_breath = match cmd.get("arm-breath") {
        Some(_) => Some(parse_f64(cmd, "arm-breath", 0.0)?),
        None => None,
    };
    let out = match cmd.get("arm-out") {
        Some(_) => Some(parse_f64(cmd, "arm-out", 0.0)?),
        None => None,
    };
    let bend = parse_f64(cmd, "arm-bend", 0.0)?;
    let pronate = parse_f64(cmd, "arm-pronate", 0.0)?;
    let relax = (out.is_some() || bend != 0.0 || pronate != 0.0).then_some(anybody::ArmRelax {
        out,
        bend,
        pronate,
    });
    Ok(anybody::IdleStyle {
        period,
        breaths,
        breath: parse_f64(cmd, "breath", d.breath)?,
        sway: parse_f64(cmd, "sway", d.sway)?,
        arm_breath,
        relax,
    })
}

/// creature-reach --glb-in rig.glb --glb-out out.glb [--side R] [--name grab]
/// [--reach 0.30] [--at 0.50] [--secs 1.6] [--lean 10] [--fps 24]
///
/// A reach-and-grab clip on the rig's own arm (`creature::reach`).
pub fn cmd_reach(cmd: &Cmd) -> Result<String, (i32, String)> {
    let (gi, go) = (cmd.required("glb-in")?, cmd.required("glb-out")?);
    let d = ReachParams::default();
    let side = match cmd.get("side").unwrap_or("R") {
        "L" => 'L',
        "R" => 'R',
        other => return Err((1, format!("--side must be L or R, got '{}'", other))),
    };
    let p = ReachParams {
        side,
        name: cmd.get("name").unwrap_or(&d.name).to_string(),
        reach: parse_f64(cmd, "reach", d.reach)?,
        at: parse_f64(cmd, "at", d.at)?,
        secs: parse_f64(cmd, "secs", d.secs)?,
        lean: parse_f64(cmd, "lean", d.lean)?,
        fps: parse_f64(cmd, "fps", d.fps)?,
    };
    if !(p.secs > 0.0 && p.secs <= 600.0) {
        return Err((1, "--secs must be in (0, 600]".into()));
    }
    if !(p.fps > 0.0 && p.fps <= 1e4) {
        return Err((1, "--fps must be in (0, 1e4]".into()));
    }
    let doc = Document::read(gi).map_err(|e| (2, format!("glb-in: {}", e)))?;
    let (out, report) = reach(&doc, &p).map_err(|e| (3, format!("{}: {}", gi, e)))?;
    out.write(go).map_err(|e| (3, e))?;
    let cm = report
        .miss_m
        .map(|m| format!("{:.0}", m * 100.0))
        .join(", ");
    Ok(format!(
        "=== motionforge creature-reach ===\nclip {}: {} joints, {} frames at {} fps ({} s)\n\
         hand from its target at the reach, the hold's end, the mouth: {} cm\nglb: {}\n",
        p.name, report.joints, report.frames, p.fps, p.secs, cm, go
    ))
}
