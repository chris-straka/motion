// Clip set commands: the clip library (a rig reduced to its skeleton and
// clips) and the foot-plant markers of its gait clips.

use crate::Cmd;
use motion_core::cliplib::clip_library;
use motion_core::glb::Document;
use motion_core::markers::{markers, MarkerSpec};
use std::path::Path;

type CmdResult = Result<String, (i32, String)>;

fn make_parent(path: &str) -> Result<(), (i32, String)> {
    match Path::new(path)
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
    {
        Some(dir) => std::fs::create_dir_all(dir)
            .map_err(|e| (3, format!("cannot create {}: {}", dir.display(), e))),
        None => Ok(()),
    }
}

/// clip-lib --input animated.glb --output library.glb
pub fn cmd_clip_lib(cmd: &Cmd) -> CmdResult {
    let input = cmd.required("input")?;
    let output = cmd.required("output")?;
    let doc = Document::read(input).map_err(|e| (2, e))?;
    let (lib, r) = clip_library(&doc).map_err(|e| (3, format!("{}: {}", input, e)))?;
    make_parent(output)?;
    lib.write(output).map_err(|e| (3, e))?;
    Ok(format!(
        "=== motionforge clip-lib ===\n{} nodes, {} clips, {} bytes of keys\noutput: {}\n",
        r.nodes, r.clips, r.key_bytes, output
    ))
}

fn list(cmd: &Cmd, key: &str, default: &str) -> Vec<String> {
    cmd.get(key)
        .unwrap_or(default)
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// `x.glb` -> `x.markers.json` beside it.
fn markers_path(glb: &str) -> String {
    match glb.strip_suffix(".glb") {
        Some(stem) => format!("{}.markers.json", stem),
        None => format!("{}.markers.json", glb),
    }
}

/// markers --glb a.glb [--glb b.glb ...] [--out a.markers.json] [--check]
/// [--loops walk,jog,run] [--once land] [--format clip-markers]
pub fn cmd_markers(cmd: &Cmd) -> CmdResult {
    let glbs = cmd.all("glb");
    if glbs.is_empty() {
        return Err((1, "missing required --glb".into()));
    }
    let outs = cmd.all("out");
    if !outs.is_empty() && (outs.len() > 1 || glbs.len() > 1) {
        return Err((1, "--out goes with a single --glb".into()));
    }
    let spec = MarkerSpec {
        loops: list(cmd, "loops", "walk,jog,run"),
        once: list(cmd, "once", "land"),
        format: cmd.get("format").unwrap_or("clip-markers").to_string(),
    };
    let check = cmd.flag("check");
    let mut report = String::from("=== motionforge markers ===\n");
    let mut stale = Vec::new();
    for glb in glbs {
        let out = outs.first().cloned().unwrap_or_else(|| markers_path(glb));
        let bytes = std::fs::read(glb).map_err(|e| (2, format!("cannot read {}: {}", glb, e)))?;
        let source = Path::new(glb)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(glb);
        let text = markers(&bytes, source, &spec)
            .map_err(|e| (2, format!("{}: {}", glb, e)))?
            .to_text();
        if check {
            match std::fs::read(&out) {
                Ok(have) if have == text.as_bytes() => {
                    report.push_str(&format!("current: {}\n", out))
                }
                Ok(_) => stale.push(format!(
                    "stale markers file: {} (remake it from {})",
                    out, glb
                )),
                Err(e) => stale.push(format!("missing markers file: {} ({})", out, e)),
            }
        } else {
            make_parent(&out)?;
            std::fs::write(&out, &text).map_err(|e| (3, format!("cannot write {}: {}", out, e)))?;
            report.push_str(&format!("markers: {}\n", out));
        }
    }
    if !stale.is_empty() {
        return Err((3, stale.join("; ")));
    }
    Ok(report)
}
