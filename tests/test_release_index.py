import importlib.util
import json
from pathlib import Path
import sys
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "release_index.py"
sys.path.insert(0, str(SCRIPT.parent))
SPEC = importlib.util.spec_from_file_location("release_index", SCRIPT)
release_index = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(release_index)


class ReleaseIndexTests(unittest.TestCase):
    def test_reopens_self_contained_index_after_sources_are_removed(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "source"
            source.mkdir()
            (source / "archive.zip").write_bytes(b"package")
            (source / "smoke.log").write_text("passed\n", encoding="utf-8")
            (source / "board.json").write_text("{}", encoding="utf-8")
            manifest = source / "evidence.json"
            manifest.write_text(json.dumps({
                "schema_version": 1,
                "candidate": "redistributable-candidate",
                "evidence": [
                    {"role": "archive", "kind": "artifact", "path": "archive.zip"},
                    {"role": "smoke", "kind": "log", "path": "smoke.log"},
                ],
                "fixtures": [{"name": "board", "path": "board.json",
                              "sha256": "44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a",
                              "generation_command": "fixture-generator board.json"}],
            }), encoding="utf-8")
            output = root / "index"
            release_index.build([manifest], output)
            import shutil
            shutil.rmtree(source)
            self.assertEqual(release_index.verify(output / "index.json"),
                             {"verified": True, "candidates": 1, "evidence": 3})

    def test_verification_rejects_missing_linked_artifacts(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "index.json").write_text(json.dumps({
                "schema_version": 1,
                "candidates": [{"candidate": "broken", "targets": [], "evidence": [
                    {"role": "archive", "path": "missing.zip", "bytes": 1, "sha256": "0" * 64}
                ]}],
            }))
            with self.assertRaisesRegex(ValueError, "evidence is missing"):
                release_index.verify(root / "index.json")


if __name__ == "__main__":
    unittest.main()
