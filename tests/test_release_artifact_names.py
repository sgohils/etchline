import importlib.util
from pathlib import Path
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "release_artifact_names.py"
SPEC = importlib.util.spec_from_file_location("release_artifact_names", SCRIPT)
artifact_names = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(artifact_names)


class ReleaseArtifactNamingTests(unittest.TestCase):
    def test_validates_consistent_target_names_and_checksums(self):
        result = artifact_names.validate("0.4.0", [
            {"target": "x86_64-unknown-linux-gnu", "filename": "etchline-0.4.0-x86_64-unknown-linux-gnu.zip", "sha256": "a" * 64},
            {"target": "aarch64-apple-darwin", "filename": "etchline-0.4.0-aarch64-apple-darwin.zip", "sha256": "b" * 64},
        ])
        self.assertEqual(len(result["artifacts"]), 2)

    def test_rejects_extension_and_target_mismatch(self):
        with self.assertRaisesRegex(ValueError, "artifact name"):
            artifact_names.validate("0.4.0", [
                {"target": "linux", "filename": "etchline-0.4.0-linux.tar.gz", "sha256": "a" * 64},
            ])

    def test_rejects_duplicate_or_incomplete_metadata(self):
        artifact = {"target": "linux", "filename": "etchline-0.4.0-linux.zip", "sha256": "a" * 64}
        with self.assertRaisesRegex(ValueError, "unique"):
            artifact_names.validate("0.4.0", [artifact, artifact])
        artifact.pop("sha256")
        with self.assertRaisesRegex(ValueError, "SHA-256 metadata"):
            artifact_names.validate("0.4.0", [artifact])


if __name__ == "__main__":
    unittest.main()
