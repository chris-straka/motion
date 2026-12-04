# Clip sets: the clip library and foot-plant markers

Two commands for a game that plays one set of clips on every character's
joints by name (`rust/core/src/cliplib.rs`, `rust/core/src/markers.rs`).

## `clip-lib`: the clip library

```bash
motionforge clip-lib --input animated.glb --output clips.glb
```

An animated rig reduced to its skeleton and clips: the scene's first root
node and, below it, every `DEF-` joint and `Socket_` node reached through
kept nodes (a node of any other name ends its branch). Meshes, skins,
materials, images, the other nodes and their channels go. Each kept key
accessor gets its own packed buffer view. Prints the nodes, clips and key
bytes kept.

## `markers`: foot-plant markers

```bash
motionforge markers --glb rig.glb [--glb other.glb] [--out rig.markers.json] [--check]
    [--loops walk,jog,run] [--once land] [--format clip-markers]
```

For each clip named (`--loops` loop, `--once` play once), the frame each
foot arrives on the ground, written to `<name>.markers.json` beside the GLB
(or `--out`, with one `--glb`). `--check` writes nothing and fails when a
file is missing or differs from what would be written.

- A foot's height is the world height (glTF +Y) of `DEF-foot.L` / `DEF-foot.R`
  at the clip's key times (its longest sampler input).
- A looping clip drops its last key when it repeats the first (to 0.1 mm).
  Frames at most 1.2 cm above the cycle's lowest are planted; the plant is
  the first frame of a planted run (of several: the longest, then the
  lowest, then the earliest). A clip that plays once plants on its first
  planted frame.
- A GLB without both feet or without a clip named is an error and writes
  nothing.

The file (deterministic: keys sorted, one-space indent, decimals to four
places, a final newline):

```json
{
 "clips": {
  "walk": {
   "fps": 24,
   "keys": 25,
   "loop": true,
   "plants": [
    {
     "foot": "L",
     "frame": 5,
     "phase": 0.2083,
     "t": 0.2083
    }
   ],
   "seconds": 1.0
  }
 },
 "format": "clip-markers",
 "source": "rig.glb",
 "source_sha256": "<sha-256 of the GLB>",
 "version": 1
}
```

`phase` is `t` over the clip's `seconds`; `plants` are ordered by frame,
then foot. `--format` sets the `format` name a game checks for.
