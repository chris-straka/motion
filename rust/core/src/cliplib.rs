//! The clip library: an animated rig reduced to its skeleton and clips,
//! for a game that plays one set of clips on any character's joints by
//! name. Kept: the scene's first root node and, below it, every `DEF-`
//! joint and `Socket_` node reached through kept nodes (a node of any
//! other name ends its branch). Dropped: meshes, skins, materials,
//! images, the other nodes, and the channels that animated them. Each
//! kept accessor gets its own tightly packed buffer view.

use crate::glb::{Document, BYTE, FLOAT, SHORT, UNSIGNED_BYTE, UNSIGNED_INT, UNSIGNED_SHORT};
use crate::json::Json;

/// What the library holds.
#[derive(Clone, Debug, PartialEq)]
pub struct LibReport {
    pub nodes: usize,
    pub clips: usize,
    /// Bytes of key data (times and values) in the library.
    pub key_bytes: usize,
}

fn kept_name(name: &str) -> bool {
    name.starts_with("DEF-") || name.starts_with("Socket_")
}

/// Bytes of one element of accessor `acc`.
fn element_size(acc: &Json) -> Result<usize, String> {
    let comp = match acc
        .get("componentType")
        .and_then(Json::as_f64)
        .map(|c| c as u64)
    {
        Some(BYTE) | Some(UNSIGNED_BYTE) => 1,
        Some(SHORT) | Some(UNSIGNED_SHORT) => 2,
        Some(UNSIGNED_INT) | Some(FLOAT) => 4,
        other => return Err(format!("accessor with component type {:?}", other)),
    };
    let width = match acc.get("type").and_then(Json::as_str) {
        Some("SCALAR") => 1,
        Some("VEC2") => 2,
        Some("VEC3") => 3,
        Some("VEC4") | Some("MAT2") => 4,
        Some("MAT3") => 9,
        Some("MAT4") => 16,
        other => return Err(format!("accessor of type {:?}", other)),
    };
    Ok(comp * width)
}

/// Copies accessors into a fresh buffer, once each.
struct Packer<'a> {
    doc: &'a Document,
    copied: Vec<Option<usize>>,
    accessors: Vec<Json>,
    views: Vec<Json>,
    bin: Vec<u8>,
}

impl Packer<'_> {
    fn take(&mut self, index: usize) -> Result<usize, String> {
        if let Some(Some(done)) = self.copied.get(index) {
            return Ok(*done);
        }
        let mut acc = self
            .doc
            .array("accessors")
            .get(index)
            .cloned()
            .ok_or_else(|| format!("accessor {} does not exist", index))?;
        let view = acc
            .get("bufferView")
            .and_then(Json::as_usize)
            .and_then(|v| self.doc.array("bufferViews").get(v))
            .ok_or_else(|| format!("accessor {} has no buffer view", index))?;
        let size = element_size(&acc)?;
        let count = acc.get("count").and_then(Json::as_usize).unwrap_or(0);
        let stride = view
            .get("byteStride")
            .and_then(Json::as_usize)
            .filter(|&s| s > 0)
            .unwrap_or(size);
        let start = view.get("byteOffset").and_then(Json::as_usize).unwrap_or(0)
            + acc.get("byteOffset").and_then(Json::as_usize).unwrap_or(0);
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let offset = self.bin.len();
        for k in 0..count {
            let at = start + k * stride;
            let bytes = self
                .doc
                .bin
                .get(at..at + size)
                .ok_or_else(|| format!("accessor {} reads past the binary chunk", index))?;
            self.bin.extend_from_slice(bytes);
        }
        self.views.push(Json::obj(vec![
            ("buffer", Json::num(0.0)),
            ("byteOffset", Json::num(offset as f64)),
            ("byteLength", Json::num((size * count) as f64)),
        ]));
        acc.set("bufferView", Json::num((self.views.len() - 1) as f64));
        acc.remove("byteOffset");
        self.accessors.push(acc);
        let new = self.accessors.len() - 1;
        if let Some(slot) = self.copied.get_mut(index) {
            *slot = Some(new);
        }
        Ok(new)
    }
}

/// The library made from `doc` (an animated rig).
pub fn clip_library(doc: &Document) -> Result<(Document, LibReport), String> {
    let nodes = doc.array("nodes");
    let scene = doc.json.get("scene").and_then(Json::as_usize).unwrap_or(0);
    let root = doc
        .array("scenes")
        .get(scene)
        .and_then(|s| s.get("nodes"))
        .and_then(Json::as_arr)
        .and_then(|r| r.first())
        .and_then(Json::as_usize)
        .filter(|&r| r < nodes.len())
        .ok_or("the scene has no root node")?;
    let anims = doc
        .json
        .get("animations")
        .and_then(Json::as_arr)
        .filter(|a| !a.is_empty())
        .ok_or("the rig has no clips")?;

    // The kept nodes, depth first from the root, and their new indices.
    let children = |i: usize| -> Vec<usize> {
        nodes[i]
            .get("children")
            .and_then(Json::as_arr)
            .unwrap_or(&[])
            .iter()
            .filter_map(Json::as_usize)
            .filter(|&c| c < nodes.len())
            .collect()
    };
    let mut keep = Vec::new();
    let mut remap = vec![None; nodes.len()];
    let mut stack = vec![root];
    while let Some(i) = stack.pop() {
        let name = nodes[i].get("name").and_then(Json::as_str).unwrap_or("");
        if remap[i].is_some() || (i != root && !kept_name(name)) {
            continue;
        }
        remap[i] = Some(keep.len());
        keep.push(i);
        stack.extend(children(i).into_iter().rev());
    }
    let new_nodes: Vec<Json> = keep
        .iter()
        .map(|&i| {
            let mut n = nodes[i].clone();
            n.remove("mesh");
            n.remove("skin");
            let kept: Vec<Json> = children(i)
                .into_iter()
                .filter_map(|c| remap[c])
                .map(|c| Json::num(c as f64))
                .collect();
            if kept.is_empty() {
                n.remove("children");
            } else {
                n.set("children", Json::Arr(kept));
            }
            n
        })
        .collect();

    let mut pack = Packer {
        doc,
        copied: vec![None; doc.array("accessors").len()],
        accessors: Vec::new(),
        views: Vec::new(),
        bin: Vec::new(),
    };
    let mut clips = Vec::with_capacity(anims.len());
    for anim in anims {
        let samplers = anim.get("samplers").and_then(Json::as_arr).unwrap_or(&[]);
        let mut new_samplers: Vec<Json> = Vec::new();
        let mut sampler_map: Vec<Option<usize>> = vec![None; samplers.len()];
        let mut channels = Vec::new();
        for ch in anim.get("channels").and_then(Json::as_arr).unwrap_or(&[]) {
            let Some(node) = ch
                .get("target")
                .and_then(|t| t.get("node"))
                .and_then(Json::as_usize)
                .and_then(|n| remap.get(n).copied().flatten())
            else {
                continue;
            };
            let s = ch
                .get("sampler")
                .and_then(Json::as_usize)
                .filter(|&s| s < samplers.len())
                .ok_or("a channel without a sampler")?;
            let new_s = match sampler_map[s] {
                Some(done) => done,
                None => {
                    let mut sp = samplers[s].clone();
                    for key in ["input", "output"] {
                        let a = sp
                            .get(key)
                            .and_then(Json::as_usize)
                            .ok_or_else(|| format!("a sampler without {}", key))?;
                        sp.set(key, Json::num(pack.take(a)? as f64));
                    }
                    new_samplers.push(sp);
                    sampler_map[s] = Some(new_samplers.len() - 1);
                    new_samplers.len() - 1
                }
            };
            let mut target = ch.get("target").cloned().unwrap_or(Json::Obj(Vec::new()));
            target.set("node", Json::num(node as f64));
            channels.push(Json::obj(vec![
                ("sampler", Json::num(new_s as f64)),
                ("target", target),
            ]));
        }
        let mut clip = Vec::new();
        if let Some(name) = anim.get("name") {
            clip.push(("name", name.clone()));
        }
        clip.push(("samplers", Json::Arr(new_samplers)));
        clip.push(("channels", Json::Arr(channels)));
        clips.push(Json::obj(clip));
    }

    let report = LibReport {
        nodes: new_nodes.len(),
        clips: clips.len(),
        key_bytes: pack.bin.len(),
    };
    let asset = doc
        .json
        .get("asset")
        .cloned()
        .unwrap_or_else(|| Json::obj(vec![("version", Json::str("2.0"))]));
    let json = Json::obj(vec![
        ("asset", asset),
        ("scene", Json::num(0.0)),
        (
            "scenes",
            Json::Arr(vec![Json::obj(vec![
                ("name", Json::str("Scene")),
                ("nodes", Json::Arr(vec![Json::num(0.0)])),
            ])]),
        ),
        ("nodes", Json::Arr(new_nodes)),
        ("animations", Json::Arr(clips)),
        ("accessors", Json::Arr(pack.accessors)),
        ("bufferViews", Json::Arr(pack.views)),
    ]);
    Ok((
        Document {
            json,
            bin: pack.bin,
        },
        report,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{humanoid, Naming};
    use crate::rig::{Animation, Rig};

    /// The walking test humanoid with a non-joint node under a joint (it
    /// and its subtree go) and a channel on it (dropped).
    fn rig() -> Document {
        let mut doc = humanoid(Naming::Def, false, true).unwrap();
        let hand = doc
            .array("nodes")
            .iter()
            .position(|n| n.get("name").and_then(Json::as_str) == Some("DEF-hand.L"))
            .unwrap();
        let n = doc.array("nodes").len();
        doc.array_mut("nodes").push(Json::obj(vec![
            ("name", Json::str("prop")),
            ("children", Json::Arr(vec![Json::num((n + 1) as f64)])),
        ]));
        doc.array_mut("nodes")
            .push(Json::obj(vec![("name", Json::str("DEF-under-prop"))]));
        let hand_node = &mut doc.array_mut("nodes")[hand];
        let mut ch: Vec<Json> = hand_node
            .get("children")
            .and_then(Json::as_arr)
            .map(|a| a.to_vec())
            .unwrap_or_default();
        ch.push(Json::num(n as f64));
        hand_node.set("children", Json::Arr(ch));
        let anim = &mut doc.array_mut("animations")[0];
        let mut channels = anim
            .get("channels")
            .and_then(Json::as_arr)
            .unwrap()
            .to_vec();
        channels.push(Json::obj(vec![
            ("sampler", Json::num(0.0)),
            (
                "target",
                Json::obj(vec![
                    ("node", Json::num(n as f64)),
                    ("path", Json::str("rotation")),
                ]),
            ),
        ]));
        anim.set("channels", Json::Arr(channels));
        doc
    }

    #[test]
    fn the_library_keeps_the_joints_and_their_clips_and_nothing_else() {
        let doc = rig();
        let (lib, report) = clip_library(&doc).unwrap();
        let names: Vec<&str> = lib
            .array("nodes")
            .iter()
            .map(|n| n.get("name").and_then(Json::as_str).unwrap_or(""))
            .collect();
        assert!(
            names.iter().skip(1).all(|n| n.starts_with("DEF-")),
            "{:?}",
            names
        );
        assert!(!names.contains(&"prop") && !names.contains(&"DEF-under-prop"));
        assert_eq!(report.nodes, names.len());
        assert_eq!(report.clips, 1);
        for key in ["meshes", "skins", "materials", "images", "textures"] {
            assert!(lib.json.get(key).is_none(), "{} kept", key);
        }
        assert!(lib
            .array("nodes")
            .iter()
            .all(|n| n.get("mesh").is_none() && n.get("skin").is_none()));
        // it reads back: same joints, and the walk samples the same
        let bytes = lib.to_bytes().unwrap();
        let back = Document::parse(&bytes).unwrap();
        let (r0, r1) = (Rig::from_doc(&doc).unwrap(), Rig::from_doc(&back).unwrap());
        let (a0, a1) = (
            Animation::load_all(&doc).unwrap(),
            Animation::load_all(&back).unwrap(),
        );
        for t in [0.0, 0.3, 0.71] {
            let (w0, w1) = (
                r0.world(&a0[0].sample(&r0, t)),
                r1.world(&a1[0].sample(&r1, t)),
            );
            for (i, name) in r1.names.iter().enumerate() {
                let j = r0.find(name).unwrap();
                assert!(w0[j].t.approx_eq(w1[i].t, 1e-9), "{} at {}", name, t);
            }
        }
    }

    #[test]
    fn every_kept_accessor_is_copied_once_and_packed() {
        let (lib, report) = clip_library(&rig()).unwrap();
        let views = lib.array("bufferViews");
        assert_eq!(views.len(), lib.array("accessors").len());
        let mut end = 0;
        for v in views {
            let off = v.get("byteOffset").and_then(Json::as_usize).unwrap();
            assert_eq!(off % 4, 0);
            assert!(off >= end);
            end = off + v.get("byteLength").and_then(Json::as_usize).unwrap();
        }
        assert_eq!(end, report.key_bytes);
        assert!(lib
            .array("accessors")
            .iter()
            .all(|a| a.get("byteOffset").is_none()));
    }

    #[test]
    fn a_rig_without_clips_is_refused() {
        let doc = humanoid(Naming::Def, false, false).unwrap();
        assert_eq!(clip_library(&doc).unwrap_err(), "the rig has no clips");
    }
}
