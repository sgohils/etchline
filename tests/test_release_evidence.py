import hashlib
import importlib.util
import json
from pathlib import Path
import shutil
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

    def test_partial_candidate_reports_available_and_pending_targets_without_index(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "linux.zip").write_bytes(b"package")
            (root / "linux.log").write_text("smoke passed\n", encoding="utf-8")
            manifest = {
                "schema_version": 1,
                "candidate": "partial-local-run",
                "evidence": [
                    {"role": "linux-archive", "kind": "artifact", "path": "linux.zip"},
                    {"role": "linux-smoke", "kind": "log", "path": "linux.log"},
                ],
                "targets": [
                    {"target": "x86_64-unknown-linux-gnu", "status": "available",
                     "runner_target": "x86_64-unknown-linux-gnu",
                     "artifact_role": "linux-archive", "log_role": "linux-smoke"},
                    {"target": "aarch64-apple-darwin", "status": "pending", "reason": "native runner unavailable"},
                ],
            }
            path = root / "partial.json"
            path.write_text(json.dumps(manifest), encoding="utf-8")
            result = evidence.resolve(path)
            self.assertEqual([item["status"] for item in result["targets"]], ["available", "pending"])
            self.assertFalse((root / "index.json").exists())

    def test_smoke_result_must_match_the_exact_executable_digest(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            executable = b"packaged executable"
            (root / "etchline").write_bytes(executable)
            (root / "candidate.zip").write_bytes(b"release archive")
            (root / "smoke.json").write_text("{}", encoding="utf-8")
            manifest = {
                "schema_version": 1,
                "candidate": "linux-candidate",
                "evidence": [
                    {"role": "linux-archive", "kind": "artifact", "path": "candidate.zip"},
                    {"role": "linux-executable", "kind": "artifact", "path": "etchline"},
                    {"role": "linux-smoke", "kind": "log", "path": "smoke.json"},
                ],
                "targets": [{
                    "target": "x86_64-unknown-linux-gnu", "status": "available",
                    "runner_target": "x86_64-unknown-linux-gnu",
                    "artifact_role": "linux-archive", "executable_role": "linux-executable",
                    "log_role": "linux-smoke", "smoke_executable_sha256": "0" * 64,
                }],
            }
            path = root / "candidate.json"
            path.write_text(json.dumps(manifest), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "does not match package"):
                evidence.resolve(path)
            manifest["targets"][0]["smoke_executable_sha256"] = hashlib.sha256(executable).hexdigest()
            path.write_text(json.dumps(manifest), encoding="utf-8")
            self.assertEqual(evidence.resolve(path)["targets"][0]["smoke_executable_sha256"],
                             hashlib.sha256(executable).hexdigest())

    def test_platform_claim_requires_matching_native_runner_and_evidence(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "archive.zip").write_bytes(b"pkg")
            (root / "smoke.log").write_text("passed\n", encoding="utf-8")
            manifest = {
                "schema_version": 1,
                "candidate": "native-target-claim",
                "evidence": [
                    {"role": "archive", "kind": "artifact", "path": "archive.zip"},
                    {"role": "smoke", "kind": "log", "path": "smoke.log"},
                ],
                "targets": [{"target": "x86_64-unknown-linux-gnu", "status": "available",
                             "artifact_role": "archive", "log_role": "smoke"}],
            }
            path = root / "evidence.json"
            path.write_text(json.dumps(manifest), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "native runner evidence"):
                evidence.resolve(path)
            manifest["targets"][0]["runner_target"] = "aarch64-apple-darwin"
            path.write_text(json.dumps(manifest), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "native runner evidence"):
                evidence.resolve(path)

    def test_detached_evidence_copy_resolves_without_original_workspace(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            original = root / "original"
            detached = root / "detached"
            original.mkdir()
            (original / "candidate.zip").write_bytes(b"package")
            (original / "smoke.log").write_text("passed\n", encoding="utf-8")
            (original / "evidence.json").write_text(json.dumps({
                "schema_version": 1,
                "candidate": "detached-candidate",
                "evidence": [
                    {"role": "package", "kind": "artifact", "path": "candidate.zip"},
                    {"role": "smoke", "kind": "log", "path": "smoke.log"},
                ],
            }), encoding="utf-8")
            shutil.copytree(original, detached)
            shutil.rmtree(original)
            result = evidence.resolve(detached / "evidence.json")
            self.assertEqual([item["role"] for item in result["evidence"]], ["package", "smoke"])

    def test_fixture_provenance_checks_source_digest_and_generation_command(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            fixture_bytes = b"stable fixture bytes"
            (root / "design.json").write_bytes(fixture_bytes)
            (root / "package.zip").write_bytes(b"pkg")
            (root / "smoke.log").write_text("ok\n", encoding="utf-8")
            manifest = {
                "schema_version": 1,
                "candidate": "fixture-provenance",
                "evidence": [
                    {"role": "package", "kind": "artifact", "path": "package.zip"},
                    {"role": "smoke", "kind": "log", "path": "smoke.log"},
                ],
                "fixtures": [{"name": "board", "path": "design.json",
                              "sha256": hashlib.sha256(fixture_bytes).hexdigest(),
                              "generation_command": "etchline apply board.etch 0 design.json"}],
            }
            path = root / "evidence.json"
            path.write_text(json.dumps(manifest), encoding="utf-8")
            result = evidence.resolve(path)
            self.assertEqual(result["fixtures"][0]["sha256"], hashlib.sha256(fixture_bytes).hexdigest())
            manifest["fixtures"][0]["sha256"] = "0" * 64
            path.write_text(json.dumps(manifest), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "fixture SHA-256 mismatch"):
                evidence.resolve(path)

    def test_check_inventory_separates_skips_from_attempted_failures(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "package.zip").write_bytes(b"pkg")
            (root / "reader.log").write_text("reader failed\n", encoding="utf-8")
            manifest = {
                "schema_version": 1,
                "candidate": "check-inventory",
                "evidence": [
                    {"role": "package", "kind": "artifact", "path": "package.zip"},
                    {"role": "reader-log", "kind": "log", "path": "reader.log"},
                ],
                "checks": [
                    {"name": "external-reader", "status": "skipped", "reason": "not installed"},
                    {"name": "native-client", "status": "failed", "log_role": "reader-log"},
                ],
            }
            path = root / "evidence.json"
            path.write_text(json.dumps(manifest), encoding="utf-8")
            result = evidence.resolve(path)
            self.assertEqual([check["status"] for check in result["checks"]], ["skipped", "failed"])
            manifest["checks"][1].pop("log_role")
            path.write_text(json.dumps(manifest), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "needs a log evidence role"):
                evidence.resolve(path)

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
