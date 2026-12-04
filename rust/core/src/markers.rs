//! Foot-plant markers: in each gait or landing clip of a humanoid rig, the
//! frame each foot arrives on the ground, so a game fires footsteps from
//! the animation instead of from distance walked.
//!
//! A foot's height is the world height (glTF +Y) of its `DEF-foot.L/R`
//! joint at each of the clip's key times (the longest sampler input). In
//! a looping clip (its last key dropped when it repeats the first, to
//! within 0.1 mm) the frames at most [`PLANT_HEIGHT`] above the cycle's
//! lowest are planted, and the foot's plant is the first frame of a
//! planted run: of several runs, the longest (then the lowest, then the
//! earliest). A clip that does not loop plants on its first planted frame.
//!
//! The markers file is JSON, written byte for byte the same every time
//! (keys sorted, one-space indent, decimals to four places): per clip its
//! `fps`, `keys`, `loop`, `seconds` and `plants` (`foot`, `frame`, `t`,
//! `phase`), plus the file's `format`, `version`, `source` (the GLB's file
//! name) and `source_sha256`.

use crate::glb::Document;
use crate::json::Json;
use crate::rig::{Animation, Rig};
use crate::sha256;

/// A foot within this height of its lowest (glTF units) is on the ground.
pub const PLANT_HEIGHT: f64 = 0.012;
/// A loop's last key repeats its first when the heights agree this well.
const LOOP_WRAP: f64 = 1e-4;
pub const VERSION: u32 = 1;
const FEET: [(&str, &str); 2] = [("L", "DEF-foot.L"), ("R", "DEF-foot.R")];

/// Which clips get markers, and the format name written into the file.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkerSpec {
    /// Clips that loop (gaits).
    pub loops: Vec<String>,
    /// Clips that play once (a landing).
    pub once: Vec<String>,
    pub format: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plant {
    pub foot: &'static str,
    pub frame: usize,
    /// Seconds from the clip's first key.
    pub t: f64,
    /// `t` over the clip's length.
    pub phase: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClipMarkers {
    pub name: String,
    pub fps: i64,
    pub keys: usize,
    pub looped: bool,
    pub seconds: f64,
    /// By frame, then foot.
    pub plants: Vec<Plant>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Markers {
    pub format: String,
    pub source: String,
    pub source_sha256: String,
    /// By name.
    pub clips: Vec<ClipMarkers>,
}

/// The plant frame of one foot from its heights at the clip's keys.
pub fn plant_frame(heights: &[f64], looped: bool) -> Result<usize, String> {
    let mut cycle = heights;
    if looped && cycle.len() > 1 && (cycle[0] - cycle[cycle.len() - 1]).abs() < LOOP_WRAP {
        cycle = &cycle[..cycle.len() - 1];
    }
    if cycle.is_empty() {
        return Err("no frames".into());
    }
    let low = cycle.iter().copied().fold(f64::INFINITY, f64::min) + PLANT_HEIGHT;
    let planted: Vec<bool> = cycle.iter().map(|&y| y <= low).collect();
    let n = cycle.len();
    if !looped {
        return planted
            .iter()
            .position(|&p| p)
            .ok_or_else(|| "no planted frame".to_string());
    }
    let starts: Vec<usize> = (0..n)
        .filter(|&i| planted[i] && !planted[(i + n - 1) % n])
        .collect();
    // Of several planted runs, the longest, then the lowest, then the first.
    let run = |start: usize| {
        let len = (0..n).take_while(|k| planted[(start + k) % n]).count();
        let lowest = (0..len)
            .map(|k| cycle[(start + k) % n])
            .fold(f64::INFINITY, f64::min);
        (len, lowest)
    };
    starts
        .into_iter()
        .map(|s| (s, run(s)))
        .min_by(|(sa, (la, ya)), (sb, (lb, yb))| lb.cmp(la).then(ya.total_cmp(yb)).then(sa.cmp(sb)))
        .map(|(s, _)| s)
        .ok_or_else(|| "no foot lift/plant transition".to_string())
}

/// The key times of animation `index`: its longest sampler input.
fn key_times(doc: &Document, index: usize) -> Result<Vec<f64>, String> {
    let anim = &doc.array("animations")[index];
    let samplers = anim.get("samplers").and_then(Json::as_arr).unwrap_or(&[]);
    let mut times: Vec<f64> = Vec::new();
    for ch in anim.get("channels").and_then(Json::as_arr).unwrap_or(&[]) {
        let input = ch
            .get("sampler")
            .and_then(Json::as_usize)
            .and_then(|s| samplers.get(s))
            .and_then(|s| s.get("input"))
            .and_then(Json::as_usize)
            .ok_or("a channel with a bad sampler")?;
        let t: Vec<f64> = doc
            .read_accessor(input)?
            .into_iter()
            .map(|r| r[0])
            .collect();
        if t.len() > times.len() {
            times = t;
        }
    }
    Ok(times)
}

/// Round to four decimals the way the file's numbers are written.
fn round4(x: f64) -> f64 {
    format!("{:.4}", x).parse().unwrap_or(x)
}

/// The markers of the GLB `bytes`, named `source` in the file.
pub fn markers(bytes: &[u8], source: &str, spec: &MarkerSpec) -> Result<Markers, String> {
    if spec.loops.is_empty() && spec.once.is_empty() {
        return Err("no clips asked for".into());
    }
    if let Some(both) = spec.loops.iter().find(|c| spec.once.contains(c)) {
        return Err(format!("clip '{}' cannot both loop and play once", both));
    }
    let doc = Document::parse(bytes)?;
    let rig = Rig::from_doc(&doc)?;
    let mut feet = Vec::new();
    for (side, joint) in FEET {
        let node = rig
            .find(joint)
            .ok_or_else(|| format!("GLB '{}' is missing joint '{}'", source, joint))?;
        feet.push((side, node));
    }
    let names: Vec<Option<&str>> = doc
        .array("animations")
        .iter()
        .map(|a| a.get("name").and_then(Json::as_str))
        .collect();
    // The last clip of a name wins, as a JSON object's last key would.
    let index_of = |clip: &str| names.iter().rposition(|n| *n == Some(clip));
    let wanted: Vec<(&String, bool)> = spec
        .loops
        .iter()
        .map(|c| (c, true))
        .chain(spec.once.iter().map(|c| (c, false)))
        .collect();
    let missing: Vec<&str> = wanted
        .iter()
        .filter(|(c, _)| index_of(c).is_none())
        .map(|(c, _)| c.as_str())
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "GLB '{}' is missing required clip(s): {}",
            source,
            missing.join(", ")
        ));
    }
    let anims = Animation::load_all(&doc)?;
    let mut clips = Vec::new();
    for (name, looped) in wanted {
        let index = index_of(name).unwrap_or(0);
        let times = key_times(&doc, index)?;
        if times.len() < 2 {
            return Err(format!("clip '{}' has fewer than 2 keyframes", name));
        }
        let (t0, span) = (times[0], times[times.len() - 1] - times[0]);
        if span <= 0.0 {
            return Err(format!("clip '{}' has non-positive duration", name));
        }
        let mut heights = vec![Vec::with_capacity(times.len()); feet.len()];
        for &t in &times {
            let world = rig.world(&anims[index].sample(&rig, t));
            for (h, &(_, node)) in heights.iter_mut().zip(&feet) {
                h.push(world[node].t.y);
            }
        }
        let mut plants = Vec::new();
        for ((side, _), h) in feet.iter().zip(&heights) {
            let frame =
                plant_frame(h, looped).map_err(|e| format!("clip '{}' ({}): {}", name, side, e))?;
            let t = times[frame] - t0;
            plants.push(Plant {
                foot: side,
                frame,
                t: round4(t),
                phase: round4(t / span),
            });
        }
        plants.sort_by(|a, b| a.frame.cmp(&b.frame).then(a.foot.cmp(b.foot)));
        clips.push(ClipMarkers {
            name: name.clone(),
            fps: ((times.len() - 1) as f64 / span).round_ties_even() as i64,
            keys: times.len(),
            looped,
            seconds: round4(span),
            plants,
        });
    }
    clips.sort_by(|a, b| a.name.cmp(&b.name));
    clips.dedup_by(|a, b| a.name == b.name);
    Ok(Markers {
        format: spec.format.clone(),
        source: source.to_string(),
        source_sha256: sha256::hex(bytes),
        clips,
    })
}

/// A decimal written as a float always is: `0.0`, `0.75`, `12.0`.
fn float_text(x: f64) -> String {
    let s = format!("{}", x);
    if s.contains('.') || s.contains("inf") || s.contains("NaN") {
        s
    } else {
        format!("{}.0", s)
    }
}

/// A JSON string with every character past ASCII escaped.
fn string_text(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 || (c as u32) > 0x7e => {
                let mut units = [0u16; 2];
                for u in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{:04x}", u));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

impl Markers {
    /// The file's text: keys sorted, a one-space indent, a final newline.
    pub fn to_text(&self) -> String {
        let mut o = String::from("{\n \"clips\": {");
        for (i, c) in self.clips.iter().enumerate() {
            o.push_str(if i == 0 { "\n" } else { ",\n" });
            o.push_str(&format!("  {}: {{\n", string_text(&c.name)));
            o.push_str(&format!("   \"fps\": {},\n", c.fps));
            o.push_str(&format!("   \"keys\": {},\n", c.keys));
            o.push_str(&format!("   \"loop\": {},\n", c.looped));
            o.push_str("   \"plants\": [");
            for (k, p) in c.plants.iter().enumerate() {
                o.push_str(if k == 0 { "\n" } else { ",\n" });
                o.push_str(&format!(
                    "    {{\n     \"foot\": {},\n     \"frame\": {},\n     \"phase\": {},\n     \"t\": {}\n    }}",
                    string_text(p.foot),
                    p.frame,
                    float_text(p.phase),
                    float_text(p.t)
                ));
            }
            o.push_str(if c.plants.is_empty() {
                "],\n"
            } else {
                "\n   ],\n"
            });
            o.push_str(&format!("   \"seconds\": {}\n  }}", float_text(c.seconds)));
        }
        o.push_str(if self.clips.is_empty() {
            "},\n"
        } else {
            "\n },\n"
        });
        o.push_str(&format!(" \"format\": {},\n", string_text(&self.format)));
        o.push_str(&format!(" \"source\": {},\n", string_text(&self.source)));
        o.push_str(&format!(
            " \"source_sha256\": {},\n",
            string_text(&self.source_sha256)
        ));
        o.push_str(&format!(" \"version\": {}\n}}\n", VERSION));
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animate::write_animation;
    use crate::glb::set_node_trs;
    use crate::math::{Quat, Vec3};
    use crate::rig::Trs;

    const FPS: f64 = 24.0;

    fn spec() -> MarkerSpec {
        MarkerSpec {
            loops: vec!["walk".into(), "run".into()],
            once: vec!["land".into()],
            format: "clip-markers".into(),
        }
    }

    /// A foot's height over a gait cycle of `n` frames (+ the closing key):
    /// on the ground from frame `down` for `stance` frames, else lifted.
    fn gait(n: usize, down: usize, stance: usize) -> Vec<f64> {
        (0..=n)
            .map(|f| {
                let k = (f + n - down) % n;
                if k < stance {
                    0.002 * k as f64 / stance as f64
                } else {
                    let u = (k - stance) as f64 / (n - stance) as f64;
                    0.15 * (u * (1.0 - u) * 4.0)
                }
            })
            .collect()
    }

    /// A rig whose hips sway (a keyed rotation the feet hang from) and whose
    /// feet are keyed to the heights given, so the plants are known.
    fn rig_with(clips: &[(&str, Vec<f64>, Vec<f64>)]) -> Document {
        let mut doc = Document {
            json: Json::obj(vec![
                ("asset", Json::obj(vec![("version", Json::str("2.0"))])),
                ("scene", Json::num(0.0)),
                (
                    "scenes",
                    Json::Arr(vec![Json::obj(vec![(
                        "nodes",
                        Json::Arr(vec![Json::num(0.0)]),
                    )])]),
                ),
            ]),
            bin: Vec::new(),
        };
        let node = |name: &str, children: &[usize]| {
            let mut n = Json::obj(vec![("name", Json::str(name))]);
            if !children.is_empty() {
                n.set(
                    "children",
                    Json::Arr(children.iter().map(|&c| Json::num(c as f64)).collect()),
                );
            }
            n
        };
        doc.array_mut("nodes").extend([
            node("Armature", &[1]),
            node("DEF-hips", &[2, 3]),
            node("DEF-foot.L", &[]),
            node("DEF-foot.R", &[]),
        ]);
        set_node_trs(
            &mut doc.array_mut("nodes")[1],
            Vec3::new(0.0, 0.9, 0.0),
            Quat::IDENTITY,
            Vec3::new(1.0, 1.0, 1.0),
        );
        for (name, left, right) in clips {
            let times: Vec<f64> = (0..left.len()).map(|f| f as f64 / FPS).collect();
            let hips: Vec<Trs> = (0..left.len())
                .map(|f| Trs {
                    t: Vec3::new(0.0, 0.9, 0.0),
                    // the hips turn about the vertical: the feet swing
                    // round, at the heights designed
                    r: Quat::from_axis_angle(
                        Vec3::new(0.0, 1.0, 0.0),
                        0.3 * crate::detmath::sin(f as f64),
                    ),
                    s: Vec3::new(1.0, 1.0, 1.0),
                })
                .collect();
            let foot = |x: f64, h: &Vec<f64>| -> Vec<Trs> {
                h.iter()
                    .map(|&y| Trs {
                        t: Vec3::new(x, y - 0.9, 0.0),
                        r: Quat::IDENTITY,
                        s: Vec3::new(1.0, 1.0, 1.0),
                    })
                    .collect()
            };
            write_animation(
                &mut doc,
                name,
                &times,
                &[1, 2, 3],
                &[hips, foot(0.1, left), foot(-0.1, right)],
                Some(1),
            )
            .unwrap();
            // write_animation moves only the root: key the feet by hand
            let anim_index = doc.array("animations").len() - 1;
            for (node, h, x) in [(2usize, left, 0.1), (3usize, right, -0.1)] {
                let rows: Vec<Vec<f64>> = h.iter().map(|&y| vec![x, y - 0.9, 0.0]).collect();
                let out = doc.push_float_accessor(&rows, "VEC3", false);
                let anim = &mut doc.array_mut("animations")[anim_index];
                let input = anim.get("samplers").and_then(Json::as_arr).unwrap()[0]
                    .get("input")
                    .cloned()
                    .unwrap();
                let mut samplers = anim
                    .get("samplers")
                    .and_then(Json::as_arr)
                    .unwrap()
                    .to_vec();
                samplers.push(Json::obj(vec![
                    ("input", input),
                    ("output", Json::num(out as f64)),
                ]));
                let mut channels = anim
                    .get("channels")
                    .and_then(Json::as_arr)
                    .unwrap()
                    .to_vec();
                channels.push(Json::obj(vec![
                    ("sampler", Json::num((samplers.len() - 1) as f64)),
                    (
                        "target",
                        Json::obj(vec![
                            ("node", Json::num(node as f64)),
                            ("path", Json::str("translation")),
                        ]),
                    ),
                ]));
                anim.set("samplers", Json::Arr(samplers));
                anim.set("channels", Json::Arr(channels));
            }
        }
        doc
    }

    fn walk_run_land() -> Vec<u8> {
        let land: Vec<f64> = (0..=10).map(|f| 0.004 * (f as f64 / 10.0)).collect();
        rig_with(&[
            ("walk", gait(24, 5, 9), gait(24, 17, 9)),
            ("run", gait(16, 2, 4), gait(16, 10, 4)),
            ("land", land.clone(), land),
            ("idle", vec![0.0; 5], vec![0.0; 5]),
        ])
        .to_bytes()
        .unwrap()
    }

    /// The oracle: each foot's height from the GLB alone, by its own
    /// forward kinematics (quaternions, not the rig module's matrices).
    fn oracle_heights(bytes: &[u8], clip: &str) -> (Vec<f64>, [Vec<f64>; 2]) {
        let doc = Document::parse(bytes).unwrap();
        let nodes = doc.array("nodes");
        let anim = doc
            .array("animations")
            .iter()
            .find(|a| a.get("name").and_then(Json::as_str) == Some(clip))
            .unwrap();
        let samplers = anim.get("samplers").and_then(Json::as_arr).unwrap();
        let mut keyed: Vec<(usize, String, Vec<Vec<f64>>)> = Vec::new();
        let mut times = Vec::new();
        for ch in anim.get("channels").and_then(Json::as_arr).unwrap() {
            let s = &samplers[ch.get("sampler").and_then(Json::as_usize).unwrap()];
            let t: Vec<f64> = doc
                .read_accessor(s.get("input").and_then(Json::as_usize).unwrap())
                .unwrap()
                .into_iter()
                .map(|r| r[0])
                .collect();
            let v = doc
                .read_accessor(s.get("output").and_then(Json::as_usize).unwrap())
                .unwrap();
            let target = ch.get("target").unwrap();
            keyed.push((
                target.get("node").and_then(Json::as_usize).unwrap(),
                target
                    .get("path")
                    .and_then(Json::as_str)
                    .unwrap()
                    .to_string(),
                v,
            ));
            if t.len() > times.len() {
                times = t;
            }
        }
        let parent = |i: usize| {
            nodes.iter().position(|n| {
                n.get("children")
                    .and_then(Json::as_arr)
                    .is_some_and(|c| c.iter().any(|x| x.as_usize() == Some(i)))
            })
        };
        let rest = |i: usize, key: &str, d: Vec<f64>| {
            nodes[i]
                .get(key)
                .and_then(Json::as_arr)
                .map(|a| a.iter().filter_map(Json::as_f64).collect())
                .unwrap_or(d)
        };
        let mut out = [Vec::new(), Vec::new()];
        for (k, &(_, joint)) in FEET.iter().enumerate() {
            let foot = nodes
                .iter()
                .position(|n| n.get("name").and_then(Json::as_str) == Some(joint))
                .unwrap();
            for f in 0..times.len() {
                let mut chain = vec![foot];
                while let Some(p) = parent(*chain.last().unwrap()) {
                    chain.push(p);
                }
                let (mut pos, mut rot) = (Vec3::ZERO, Quat::IDENTITY);
                for &i in chain.iter().rev() {
                    let key = |path: &str| keyed.iter().find(|(n, p, _)| *n == i && p == path);
                    let t = key("translation")
                        .map(|(_, _, v)| v[f].clone())
                        .unwrap_or_else(|| rest(i, "translation", vec![0.0; 3]));
                    let r = key("rotation")
                        .map(|(_, _, v)| v[f].clone())
                        .unwrap_or_else(|| rest(i, "rotation", vec![0.0, 0.0, 0.0, 1.0]));
                    pos = pos + rot.rotate_vec(Vec3::new(t[0], t[1], t[2]));
                    rot = rot.mul(Quat::new(r[3], r[0], r[1], r[2]).normalized());
                }
                out[k].push(pos.y);
            }
        }
        (times, out)
    }

    /// The oracle's plants: the first frame of each run within the plant
    /// height of the foot's lowest.
    fn oracle_starts(h: &[f64], looped: bool) -> Vec<usize> {
        let mut h = h.to_vec();
        if looped && h.len() > 1 && (h[0] - h[h.len() - 1]).abs() < 1e-4 {
            h.pop();
        }
        let lo = h.iter().copied().fold(f64::INFINITY, f64::min);
        let low: Vec<bool> = h.iter().map(|&x| x <= lo + PLANT_HEIGHT).collect();
        let n = h.len();
        if !looped {
            return low.iter().position(|&l| l).into_iter().collect();
        }
        (0..n)
            .filter(|&i| low[i] && !low[(i + n - 1) % n])
            .collect()
    }

    #[test]
    fn the_oracle_finds_one_plant_per_foot_in_a_walk() {
        let (_, h) = oracle_heights(&walk_run_land(), "walk");
        for side in &h {
            assert_eq!(oracle_starts(side, true).len(), 1);
        }
    }

    #[test]
    fn each_plant_is_within_one_frame_of_the_foots_lowest_arrival() {
        let bytes = walk_run_land();
        let m = markers(&bytes, "rig.glb", &spec()).unwrap();
        for c in &m.clips {
            let (times, h) = oracle_heights(&bytes, &c.name);
            assert_eq!(c.keys, times.len());
            assert!((c.seconds - (times[times.len() - 1] - times[0])).abs() < 1e-3);
            for (k, (side, _)) in FEET.iter().enumerate() {
                let want = oracle_starts(&h[k], c.looped);
                assert_eq!(want.len(), 1, "{}/{} oracle", c.name, side);
                let got: Vec<&Plant> = c.plants.iter().filter(|p| p.foot == *side).collect();
                assert_eq!(got.len(), 1, "{}/{}", c.name, side);
                let n = if c.looped { c.keys - 1 } else { c.keys };
                let d = got[0].frame.abs_diff(want[0]);
                let d = if c.looped { d.min(n - d) } else { d };
                assert!(
                    d <= 1,
                    "{}/{}: marker {} oracle {}",
                    c.name,
                    side,
                    got[0].frame,
                    want[0]
                );
                assert!((got[0].phase - got[0].t / c.seconds).abs() < 1e-3);
                assert!((got[0].t - (times[got[0].frame] - times[0])).abs() < 1e-2);
            }
        }
    }

    #[test]
    fn a_looping_gait_has_one_plant_per_foot_and_they_alternate() {
        let m = markers(&walk_run_land(), "rig.glb", &spec()).unwrap();
        for c in m.clips.iter().filter(|c| c.looped) {
            assert!(c.seconds > 0.3, "{}", c.name);
            let mut feet: Vec<&str> = c.plants.iter().map(|p| p.foot).collect();
            feet.sort();
            assert_eq!(feet, ["L", "R"], "{}", c.name);
            let gap = (c.plants[0].phase - c.plants[1].phase).abs();
            assert!(
                (0.35..=0.65).contains(&gap),
                "{} feet {} apart",
                c.name,
                gap
            );
            assert!(c.plants.iter().all(|p| (0.0..1.0).contains(&p.phase)));
        }
        let walk = m.clips.iter().find(|c| c.name == "walk").unwrap();
        assert_eq!((walk.fps, walk.keys, walk.seconds), (24, 25, 1.0));
        assert_eq!((walk.plants[0].frame, walk.plants[1].frame), (5, 17));
    }

    #[test]
    fn the_landing_plants_both_feet_at_the_start() {
        let m = markers(&walk_run_land(), "rig.glb", &spec()).unwrap();
        let land = m.clips.iter().find(|c| c.name == "land").unwrap();
        assert!(!land.looped);
        assert_eq!(land.plants.len(), 2);
        assert!(land.plants.iter().all(|p| p.frame == 0 && p.phase == 0.0));
    }

    #[test]
    fn a_markers_file_names_its_glb_and_only_the_clips_asked_for() {
        let bytes = walk_run_land();
        let m = markers(&bytes, "rig.glb", &spec()).unwrap();
        assert_eq!(m.source, "rig.glb");
        assert_eq!(m.source_sha256, sha256::hex(&bytes));
        let names: Vec<&str> = m.clips.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["land", "run", "walk"]);
        let text = m.to_text();
        let parsed = crate::json::parse(&text).unwrap();
        assert_eq!(
            parsed.get("format").and_then(Json::as_str),
            Some("clip-markers")
        );
        assert_eq!(parsed.get("version").and_then(Json::as_f64), Some(1.0));
    }

    #[test]
    fn the_markers_are_made_the_same_every_time_and_written_as_python_would() {
        let bytes = walk_run_land();
        let a = markers(&bytes, "rig.glb", &spec()).unwrap().to_text();
        let b = markers(&bytes, "rig.glb", &spec()).unwrap().to_text();
        assert_eq!(a, b);
        assert!(
            a.starts_with("{\n \"clips\": {\n  \"land\": {\n   \"fps\": 24,\n"),
            "{}",
            a
        );
        assert!(
            a.contains("     \"phase\": 0.0,\n     \"t\": 0.0\n"),
            "{}",
            a
        );
        assert!(a.contains("   \"seconds\": 1.0\n"), "{}", a);
        assert!(a.ends_with(" \"version\": 1\n}\n"));
        assert_eq!(string_text("é\"x"), "\"\\u00e9\\\"x\"");
        assert_eq!(float_text(0.2778), "0.2778");
        assert_eq!(round4(0.123456), 0.1235);
    }

    #[test]
    fn the_tool_refuses_a_glb_without_the_feet_or_the_clips() {
        let bytes = walk_run_land();
        let mut s = spec();
        s.loops.push("jog".into());
        let e = markers(&bytes, "rig.glb", &s).unwrap_err();
        assert_eq!(e, "GLB 'rig.glb' is missing required clip(s): jog");
        let bare = Document {
            json: Json::obj(vec![
                ("asset", Json::obj(vec![("version", Json::str("2.0"))])),
                (
                    "nodes",
                    Json::Arr(vec![Json::obj(vec![("name", Json::str("x"))])]),
                ),
            ]),
            bin: Vec::new(),
        }
        .to_bytes()
        .unwrap();
        let e = markers(&bare, "none.glb", &spec()).unwrap_err();
        assert_eq!(e, "GLB 'none.glb' is missing joint 'DEF-foot.L'");
        s.once.push("walk".into());
        assert!(markers(&bytes, "rig.glb", &s)
            .unwrap_err()
            .contains("both loop"));
    }

    #[test]
    fn the_plant_rule() {
        // one-shot: the first planted frame
        assert_eq!(plant_frame(&[0.3, 0.2, 0.0, 0.005, 0.4], false), Ok(2));
        // a loop wraps: the run starting at the last frame
        assert_eq!(plant_frame(&[0.0, 0.01, 0.2, 0.3, 0.005, 0.0], true), Ok(4));
        // two runs: the longer wins, wherever it is
        assert_eq!(
            plant_frame(&[0.0, 0.2, 0.0, 0.001, 0.002, 0.3, 0.4], true),
            Ok(2)
        );
        // equal runs: the lower wins
        assert_eq!(plant_frame(&[0.005, 0.2, 0.0, 0.3], true), Ok(2));
        // never lifted: an error
        assert!(plant_frame(&[0.0, 0.001, 0.0], true).is_err());
        assert!(plant_frame(&[], false).is_err());
    }
}
