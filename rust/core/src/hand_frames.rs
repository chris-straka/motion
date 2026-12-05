//! Turn each hand and finger bone into the frame the game's hands use,
//! keeping every joint's position and the mesh exactly.
//!
//! Every bone's `+Y` runs along it (the hand toward the middle finger's
//! root, a finger joint toward the next; the last one keeps its parent's
//! direction), and:
//! - Hand (`DEF-hand.L/R`): the palm faces local `-Z` (the rope grip and
//!   the hand sockets assume it).
//! - Fingers (`DEF-f_*`): the palm side is local `+Z`, so a `+X` turn
//!   curls the finger into the palm (the game's fist and grips). `+X` is
//!   one sideways axis per finger, taken at its root, so a finger the model
//!   holds bent keeps one curl axis down its joints.
//! - Thumb (`DEF-thumb.*`): `+Z` toward the palm and across it toward the
//!   little finger, where a `+X` turn folds it.
//!
//! The palm comes from the joints alone (`hand-tools`' measure): the hand's
//! axis runs from the wrist to the middle of the finger roots, across from
//! the little finger's root to the index's, and the palm is out of the plane
//! they make (mirrored for the right hand). A rig made another way (Tripo's
//! Mixamo preset rolls the left fingers and the right hand half a turn from
//! these) gets a correction `C` per joint, a turn about the joint itself:
//! its local transform becomes `L * C`, each child's `C^-1 * L_child`, and
//! each skin's inverse bind `C^-1 * IBM`, so the rest pose and the skinned
//! mesh don't move. Animations are not rewritten: run this where a rig has
//! none (`standardize` drops them before it). A hand without index and
//! little-finger roots is left as it is.

use crate::detmath;
use crate::glb::{node_local, set_node_trs, Affine, Document};
use crate::json::Json;
use crate::math::{Mat3, Quat, Vec3};
use crate::rig::Rig;

/// A bone already this close to its frame (radians) is left alone, so a rig
/// made to the convention keeps its bytes.
const TURN_EPS: f64 = 1e-4;

const FINGERS: [&str; 4] = ["f_index", "f_middle", "f_ring", "f_pinky"];

/// What one joint's turn changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Turned {
    pub bone: String,
    /// How far its frame turned, degrees.
    pub degrees: f64,
}

/// The game's frame for each hand and finger joint of a rig (joint, world
/// rotation), parents before children.
pub fn targets(rig: &Rig) -> Vec<(usize, Mat3)> {
    let mut out = Vec::new();
    for side in ["L", "R"] {
        let Some(hand) = rig.find(&format!("DEF-hand.{side}")) else {
            continue;
        };
        let (Some(index), Some(pinky)) = (
            rig.find(&format!("DEF-f_index.01.{side}")),
            rig.find(&format!("DEF-f_pinky.01.{side}")),
        ) else {
            continue;
        };
        let roots: Vec<Vec3> = FINGERS
            .iter()
            .filter_map(|f| rig.find(&format!("DEF-{f}.01.{side}")))
            .map(|j| rig.head(j))
            .collect();
        let wrist = rig.head(hand);
        let mean = roots
            .iter()
            .fold(Vec3::ZERO, |a, &p| a + p)
            .scale(1.0 / roots.len() as f64);
        let axis = (mean - wrist).normalized();
        let lat = rig.head(index) - rig.head(pinky);
        let lat = (lat - axis.scale(lat.dot(axis))).normalized();
        let n = axis.cross(lat);
        let palm = if side == "L" { n } else { n.scale(-1.0) };
        if palm.length_sq() < 0.5 {
            continue;
        }
        let toward_middle = rig
            .find(&format!("DEF-f_middle.01.{side}"))
            .map(|j| (rig.head(j) - wrist).normalized())
            .unwrap_or(axis);
        if let Some(f) = frame(toward_middle, palm.scale(-1.0)) {
            out.push((hand, f));
        }
        let thumb_toward = (palm - lat).normalized();
        for (name, toward) in FINGERS
            .iter()
            .map(|f| (*f, palm))
            .chain(std::iter::once(("thumb", thumb_toward)))
        {
            let chain: Vec<usize> = ["01", "02", "03"]
                .iter()
                .filter_map(|seg| rig.find(&format!("DEF-{name}.{seg}.{side}")))
                .collect();
            let mut dir = None;
            // One sideways axis per finger, from its root: a joint's own
            // `along x palm` flips once the joints above bend it past the
            // palm, and would turn a half-curled finger's frame backwards.
            let mut side_axis: Option<Vec3> = None;
            for (k, &j) in chain.iter().enumerate() {
                let next = chain
                    .get(k + 1)
                    .copied()
                    .or_else(|| rig.children[j].first().copied());
                if let Some(nx) = next {
                    let d = rig.head(nx) - rig.head(j);
                    if d.length_sq() > 1e-12 {
                        dir = Some(d.normalized());
                    }
                }
                let Some(d) = dir else {
                    continue;
                };
                if side_axis.is_none() {
                    let x = d.cross(toward);
                    if x.length_sq() > 1e-12 {
                        side_axis = Some(x.normalized());
                    }
                }
                if let Some(f) = side_axis.and_then(|x| frame_across(d, x)) {
                    out.push((j, f));
                }
            }
        }
    }
    out
}

/// Columns X, Y, Z with `Y` along `along` and `X` toward `x_want` across it.
fn frame_across(along: Vec3, x_want: Vec3) -> Option<Mat3> {
    let y = along.normalized();
    let x = x_want - y.scale(x_want.dot(y));
    if x.length_sq() < 1e-12 {
        return None;
    }
    let x = x.normalized();
    Some(Mat3::from_cols(x, y, x.cross(y)))
}

/// Columns X, Y, Z with `Y` along `along` and `Z` toward `z_want` across it.
fn frame(along: Vec3, z_want: Vec3) -> Option<Mat3> {
    let y = along.normalized();
    let z = z_want - y.scale(z_want.dot(y));
    if z.length_sq() < 1e-12 {
        return None;
    }
    let z = z.normalized();
    Some(Mat3::from_cols(y.cross(z), y, z))
}

/// Turn the hand and finger joints of a document whose nodes are the rig's
/// into the game's frames; returns what turned.
pub fn apply(out: &mut Document, rig: &Rig) -> Result<Vec<Turned>, String> {
    let n = out.array("nodes").len();
    let mut corr: Vec<Option<Affine>> = vec![None; n];
    let mut turned = Vec::new();
    for (j, want) in targets(rig) {
        let m = rig.rest_world[j].m;
        let col = |c: usize| Vec3::new(m[0][c], m[1][c], m[2][c]).normalized();
        let have = Mat3::from_cols(col(0), col(1), col(2));
        // World W*C = want (rotations): C = have^T * want.
        let c = have.transpose().mul_mat(want);
        let cos = ((c.col(0).x + c.col(1).y + c.col(2).z - 1.0) * 0.5).clamp(-1.0, 1.0);
        let angle = detmath::acos(cos);
        if angle <= TURN_EPS {
            continue;
        }
        let q = Quat::from_mat3(c).normalized();
        corr[j] = Some(Affine::from_trs(Vec3::ZERO, q, Vec3::new(1.0, 1.0, 1.0)));
        turned.push(Turned {
            bone: rig.names[j].clone(),
            degrees: (angle.to_degrees() * 10.0).round() / 10.0,
        });
    }
    if turned.is_empty() {
        return Ok(turned);
    }
    // Locals: L' = Cparent^-1 * L * C.
    let locals: Vec<Affine> = out.array("nodes").iter().map(node_local).collect();
    for i in 0..n {
        let pc = rig.parent.get(i).copied().flatten().and_then(|p| corr[p]);
        let own = corr[i];
        if pc.is_none() && own.is_none() {
            continue;
        }
        let mut l = locals[i];
        if let Some(p) = pc {
            l = p.inverse().ok_or("singular turn")?.mul(&l);
        }
        if let Some(c) = own {
            l = l.mul(&c);
        }
        let (t, r, s) = l.decompose();
        let node = &mut out.array_mut("nodes")[i];
        node.remove("matrix");
        set_node_trs(node, t, r, s);
    }
    // Inverse binds: IBM' = C^-1 * IBM, per skin that holds the joint.
    let skins: Vec<Json> = out.array("skins").to_vec();
    for (si, skin) in skins.iter().enumerate() {
        let joints: Vec<usize> = skin
            .get("joints")
            .and_then(Json::as_arr)
            .map(|a| a.iter().filter_map(Json::as_usize).collect())
            .unwrap_or_default();
        if !joints
            .iter()
            .any(|&j| corr.get(j).copied().flatten().is_some())
        {
            continue;
        }
        let rows: Vec<Vec<f64>> = match skin.get("inverseBindMatrices").and_then(Json::as_usize) {
            Some(acc) => out.read_accessor(acc)?,
            None => vec![Affine::IDENTITY.to_gltf_matrix(); joints.len()],
        };
        let mut new_rows = Vec::with_capacity(joints.len());
        for (&j, row) in joints.iter().zip(rows.iter()) {
            new_rows.push(match corr.get(j).copied().flatten() {
                Some(c) => c
                    .inverse()
                    .ok_or("singular turn")?
                    .mul(&Affine::from_gltf_matrix(row))
                    .to_gltf_matrix(),
                None => row.clone(),
            });
        }
        let acc = out.push_float_accessor(&new_rows, "MAT4", false);
        out.array_mut("skins")[si].set("inverseBindMatrices", Json::num(acc as f64));
    }
    Ok(turned)
}
