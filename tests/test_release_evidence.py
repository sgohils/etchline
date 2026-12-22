import hashlib
import importlib.util
import json
from pathlib import Path
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "release_evidence.py"
SPEC = importlib.util.spec_from_file_location("release_evidence", SCRIPT)
evidence = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(evidence)


class ReleaseEvidenceTests(unittest.TestCase):
    def test_resolves_artifact_and_log_roles_with_content_identity(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "candidate.zip").write_bytes(b"package")
            (root / "linux.log").write_text("smoke passed\n", encoding="utf-8")
            manifest = {
                "schema_version": 1,
                "candidate": "local-rc-1",
                "evidence": [
                    {"role": "linux-archive", "kind": "artifact", "path": "candidate.zip"},
                    {"role": "linux-smoke", "kind": "log", "path": "linux.log"},
                ],
            }
            path = root / "evidence.json"
            path.write_text(json.dumps(manifest), encoding="utf-8")
            result = evidence.resolve(path)
            self.assertEqual(result["schema_version"], 1)
            self.assertEqual(result["evidence"][0]["sha256"], hashlib.sha256(b"package").hexdigest())
            self.assertEqual(result["evidence"][1]["bytes"], len(b"smoke passed\n"))

    def test_rejects_artifact_digest_mismatch_and_path_escape(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "artifact.zip").write_bytes(b"actual")
            path = root / "evidence.json"
            manifest = {"schema_version": 1, "candidate": "candidate", "evidence": [
                {"role": "package", "kind": "artifact", "path": "artifact.zip", "sha256": "0" * 64},
                {"role": "log", "kind": "log", "path": "../outside.log"},
            ]}
            path.write_text(json.dumps(manifest), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "SHA-256 mismatch"):
                evidence.resolve(path)
            manifest["evidence"][0].pop("sha256")
            path.write_text(json.dumps(manifest), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "escapes"):
                evidence.resolve(path)


if __name__ == "__main__":
    unittest.main()
