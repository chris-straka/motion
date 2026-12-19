"""Tests for tools/bench/video_roundtrip.py (motion-10: video in, scored clip out)."""
import os
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
BENCH_DIR = ROOT / "tools" / "bench"
sys.path.insert(0, str(BENCH_DIR))
import video_roundtrip  # noqa: E402


class VideoRoundtripTests(unittest.TestCase):
    def test_pass_line_matches_plan(self):
        self.assertEqual(video_roundtrip.POSE_LIMIT_DEG, 15.0)
        self.assertEqual(video_roundtrip.PLANTS_IOU, 0.75)
        self.assertEqual(video_roundtrip.STEPS, ["render", "extract", "animate", "score"])

    def test_self_test_passes_and_corrupted_copy_fails(self):
        cli = os.environ.get("MOTIONFORGE_BIN") or video_roundtrip.pro_bench._cli()
        if not os.path.exists(cli) and not os.environ.get("MF_REQUIRE_CLI"):
            self.skipTest(f"needs built motionforge CLI at {cli}")
        with tempfile.TemporaryDirectory() as td:
            res = video_roundtrip.self_test(td)
            self.assertTrue(res["ok"], f"self-test failed: {res}")
            self.assertFalse(res["good"]["fail"], res["good"])
            self.assertTrue(res["bad"]["fail"], res["bad"])

    def test_gemx_runner_paths_resolve_without_owner_paths(self):
        py, script, models, soma = video_roundtrip.gemx_runner()
        self.assertTrue(py.endswith("python"))
        self.assertIn("venv-gemx", py)
        self.assertTrue(script.endswith("gemx_run.py"))

    def test_soma_glb_writer_round_trips_a_motion_json(self):
        """A genforge motion JSON -> clip-source GLB that motionforge animates
        (the same rewrite assetgen's motion_json_to_glb does)."""
        motion = {
            "fps": 30.0,
            "prompt": "",
            "skeleton": "soma",
            "joints": [
                {"name": "Hips", "parent": -1, "offset": [0.0, 0.0, 0.0]},
                {"name": "LeftLeg", "parent": 0, "offset": [0.1, -0.5, 0.0]},
                {"name": "LeftShin", "parent": 1, "offset": [0.0, -0.45, 0.0]},
                {"name": "LeftFoot", "parent": 2, "offset": [0.0, -0.08, 0.05]},
                {"name": "RightLeg", "parent": 0, "offset": [-0.1, -0.5, 0.0]},
                {"name": "RightShin", "parent": 4, "offset": [0.0, -0.45, 0.0]},
                {"name": "RightFoot", "parent": 5, "offset": [0.0, -0.08, 0.05]},
            ],
            "root": [[0.0, 0.9, 0.0], [0.0, 0.9, 0.01]],
            "rotations": [[[0.0, 0.0, 0.0, 1.0]] * 7, [[0.0, 0.0, 0.0, 1.0]] * 7],
        }
        import json
        with tempfile.TemporaryDirectory() as td:
            mj = Path(td) / "motion.json"
            glb = Path(td) / "source.glb"
            mj.write_text(json.dumps(motion))
            video_roundtrip.write_soma_glb(str(mj), str(glb))
            raw = glb.read_bytes()
            self.assertEqual(raw[:4], b"glTF")
            self.assertIn(b"Armature", raw)
            self.assertIn(b"LeftLeg", raw)

    def test_ground_motion_json_lifts_hovering_feet_to_the_floor(self):
        """A SOMA motion whose feet hover 5 cm above their rest floor height
        is lifted down to the floor; a grounded motion is left alone."""
        import json
        motion = {
            "fps": 30.0,
            "prompt": "",
            "skeleton": "soma",
            "joints": [
                {"name": "Hips", "parent": -1, "offset": [0.0, 0.0, 0.0]},
                {"name": "LeftLeg", "parent": 0, "offset": [0.1, -0.5, 0.0]},
                {"name": "LeftShin", "parent": 1, "offset": [0.0, -0.45, 0.0]},
                {"name": "LeftFoot", "parent": 2, "offset": [0.0, -0.08, 0.05]},
                {"name": "LeftToeBase", "parent": 3, "offset": [0.0, -0.03, 0.1]},
                {"name": "RightFoot", "parent": 0, "offset": [-0.1, -0.58, 0.05]},
            ],
            # rest world: Hips 1.06, LeftToeBase 0 (lowest); root = 1.11 means
            # every foot hovers 5 cm, root 1.13 hovers 7 cm
            "root": [[0.0, 1.11, 0.0], [0.0, 1.13, 0.02]],
            "rotations": [[[0.0, 0.0, 0.0, 1.0]] * 6, [[0.0, 0.0, 0.0, 1.0]] * 6],
        }
        with tempfile.TemporaryDirectory() as td:
            src = Path(td) / "in.json"
            dst = Path(td) / "out.json"
            src.write_text(json.dumps(motion))
            shift = video_roundtrip.ground_motion_json(str(src), str(dst))
            self.assertAlmostEqual(shift, 0.07, places=6)
            out = json.loads(dst.read_text())
            self.assertAlmostEqual(out["root"][0][1], 1.06, places=6)
            self.assertAlmostEqual(out["root"][1][1], 1.06, places=6)
            # grounded motion: no shift at all
            motion["root"] = [[0.0, 1.06, 0.0]] * 2
            src.write_text(json.dumps(motion))
            self.assertEqual(video_roundtrip.ground_motion_json(str(src), str(dst)), 0.0)


if __name__ == "__main__":
    unittest.main()
