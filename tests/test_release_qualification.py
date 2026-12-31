import hashlib
import importlib.util
import json
from pathlib import Path
import shutil
import tempfile
from unittest import mock
import unittest

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "release_qualification.py"
SPEC = importlib.util.spec_from_file_location("release_qualification", SCRIPT)
qualification = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(qualification)


class ReleaseQualificationTests(unittest.TestCase):

    def test_2961_required_inventory_reports_each_unpaired_gate_once(self):
        gates = [{"name": name, "required": True, "host_id": "linux-x86_64"}
                 for name in ("build-linux", "tests", "artifact-index")]
        receipts = [{"gate": "tests", "host_id": "linux-x86_64", "artifact_kind": "test-log"}]
        report = qualification.gate_inventory("r3000-a1", gates, receipts)
        self.assertEqual(report["candidate"], "r3000-a1")
        self.assertEqual([row["gate"] for row in report["gates"]],
                         ["build-linux", "tests", "artifact-index"])
        self.assertEqual([row["paired"] for row in report["gates"]], [False, True, False])
        self.assertFalse(report["ready"])
        with self.assertRaisesRegex(ValueError, "duplicate or invalid release gate"):
            qualification.gate_inventory("r3000-a1", gates + gates[:1], receipts)

    def test_2962_cycle_reports_only_cycle_members_even_with_a_dependent(self):
        gates = [{"name": "publish", "required": True, "depends_on": ["build-linux"]},
                 {"name": "build-linux", "required": True, "depends_on": ["tests"]},
                 {"name": "tests", "required": True, "depends_on": ["build-linux"]}]
        report = qualification.gate_inventory("r3000-a1", gates, [])
        self.assertEqual(report["error"], "dependency_cycle: build-linux,tests")
        self.assertEqual(report["dependency_cycle"], ["build-linux", "tests"])
        self.assertEqual(report["order"], [])
        self.assertFalse(report["ready"])
        self.assertTrue(all(row.get("status") != "passed" for row in report["gates"]))

    def test_2963_only_passed_gate_counts_and_pending_keeps_release_unready(self):
        gates = [{"name": name, "required": True, "host_id": "linux-x86_64"}
                 for name in ("build-linux", "tests")]
        report = qualification.evaluate_gates("r3000-a1", gates, [
            {"gate": "build-linux", "host_id": "linux-x86_64", "status": "pending",
             "tested_revision": "r3000-a1", "artifact_kind": "linux-gnu-zip"},
            {"gate": "tests", "host_id": "linux-x86_64", "status": "passed",
             "tested_revision": "r3000-a1", "artifact_kind": "test-log"}])
        self.assertEqual([row["status"] for row in report["gates"]], ["pending", "passed"])
        self.assertEqual([row["gate"] for row in report["blockers"]], ["build-linux"])
        self.assertFalse(report["ready"])

    def test_2964_missing_index_digest_names_gate_host_and_exact_field(self):
        gate = {"name": "artifact-index", "required": True, "host_id": "linux-x86_64",
                "required_receipt_fields": ["artifact_index_sha256"]}
        receipt = {"gate": "artifact-index", "host_id": "linux-x86_64", "status": "passed",
                   "tested_revision": "r3000-a1", "artifact_kind": "release-manifest"}
        report = qualification.evaluate_gates("r3000-a1", [gate], [receipt])
        blocker, = report["blockers"]
        self.assertEqual((blocker["gate"], blocker["host_id"]), ("artifact-index", "linux-x86_64"))
        self.assertEqual(blocker["status"], "blocked")
        self.assertEqual(blocker["reason"], "missing_receipt_field: artifact_index_sha256")
        self.assertFalse(report["ready"])

    def test_2965_prior_revision_pass_remains_failed_for_current_candidate(self):
        gate = {"name": "tests", "required": True, "host_id": "linux-x86_64"}
        receipt = {"gate": "tests", "host_id": "linux-x86_64", "status": "passed",
                   "tested_revision": "r3000-a1", "artifact_kind": "test-log"}
        report = qualification.evaluate_gates("r3000-a2", [gate], [receipt])
        blocker, = report["blockers"]
        self.assertEqual(blocker["status"], "failed")
        self.assertEqual(blocker["reason"], "revision_mismatch: receipt=r3000-a1 candidate=r3000-a2")
        self.assertEqual(report["candidate"], "r3000-a2")
        self.assertEqual(receipt["tested_revision"], "r3000-a1")

    def test_2966_collection_preserves_pass_fail_skip_and_each_evidence_pair(self):
        gates = [
            {"name": name, "required": True, "host_id": "linux-x86_64"}
            for name in ("build-linux", "tests", "docs")
        ]
        fixtures = [("build-linux", "passed", "linux-gnu-zip"),
                    ("tests", "failed", "test-log"), ("docs", "skipped", "none")]
        receipts = [
            {"gate": gate, "host_id": "linux-x86_64", "tested_revision": "r3000-a1",
             "status": status, "artifact_kind": kind}
            for gate, status, kind in fixtures
        ]
        report = qualification.evaluate_gates("r3000-a1", gates, receipts)
        self.assertEqual(
            [(row["gate"], row["status"], row["artifact_kind"], row["host_id"])
             for row in report["outcomes"]],
            [(gate, status, kind, "linux-x86_64") for gate, status, kind in sorted(fixtures)],
        )

    def test_2967_required_docs_skip_is_visible_and_does_not_count_as_pass(self):
        gate = {"name": "docs", "required": True, "host_id": "linux-x86_64"}
        receipt = {"gate": "docs", "host_id": "linux-x86_64", "status": "skipped",
                   "reason": "not-configured", "tested_revision": "r3000-a1", "artifact_kind": "none"}
        report = qualification.evaluate_gates("r3000-a1", [gate], [receipt])
        self.assertEqual(report["counts"]["skipped"], 1)
        self.assertEqual(report["counts"]["passed"], 0)
        self.assertEqual(report["blockers"][0]["reason"], "not-configured")
        self.assertEqual(report["blockers"][0]["status"], "skipped")
        self.assertFalse(report["ready"])

    def test_2968_absent_or_synthetic_windows_record_cannot_supply_native_linux_pass(self):
        empty = qualification.native_linux_package("r3000-a1")
        self.assertEqual(empty["host_id"], "linux-x86_64")
        self.assertEqual(empty["artifact_kind"], "linux-gnu-zip")
        self.assertEqual(empty["status"], "unavailable")
        with tempfile.TemporaryDirectory() as path:
            manifest = Path(path) / "manifest.json"
            manifest.write_text(json.dumps({
                "synthetic": True, "native_identity": {
                    "host_id": "windows-x86_64", "artifact_kind": "windows-msvc-zip",
                    "tested_revision": "r3000-a1",
                }}), encoding="utf-8")
            result = qualification.native_linux_package("r3000-a1", manifest)
        self.assertEqual(result["status"], "unavailable")
        self.assertEqual(result["reason"], "native_identity_mismatch")
        self.assertNotIn("archive_sha256", result)

    def test_2969_exact_host_metadata_and_target_mismatch(self):
        base = {"host": {"host_id": "linux-x86_64", "target": "x86_64-unknown-linux-gnu", "toolchain": "rustc 1.100.1"},
                "required_host": {"host_id": "linux-x86_64", "target": "x86_64-unknown-linux-gnu", "toolchain": "rustc 1.100.1"}}
        self.assertEqual(qualification.validate_host_metadata(base)[0], {"accepted": True, "mismatch_code": None})
        base["host"]["target"] = "aarch64-apple-darwin"
        self.assertEqual(qualification.validate_host_metadata(base)[0]["mismatch_code"], "host_target_mismatch")

    def test_2970_fixture_provenance(self):
        doc = {"manifest_sha256": "a41c9e20", "source_revision": "r3000-a1"}
        result, status = qualification.fixture_provenance(doc)
        self.assertEqual(status, 0)
        self.assertEqual(result["receipt"], {"manifest_sha256": "a41c9e20", "source_revision": "r3000-a1"})
        doc["observed_source_sha256"] = "deadbeef"
        self.assertEqual(qualification.fixture_provenance(doc)[0]["error"], "fixture_provenance_mismatch")

    def test_2971_fixture_drift_does_not_mutate_fixture(self):
        with tempfile.TemporaryDirectory() as td:
            path = Path(td) / "fixture.bin"
            path.write_bytes(b"abd")
            expected = hashlib.sha256(b"abc").hexdigest()
            result, status = qualification.verify_fixture_source({"fixture": "fixture.bin", "expected_sha256": expected}, td)
            self.assertEqual(status, 1)
            self.assertEqual(result["status"], "fixture_drift")
            self.assertEqual(result["observed_sha256"], hashlib.sha256(b"abd").hexdigest())
            self.assertFalse(result["run_evidence_attached"])
            self.assertEqual(path.read_bytes(), b"abd")

    def test_2972_staged_rehearsal_preserves_order(self):
        doc = {"stages": [{"name":"build","status":"pass"},{"name":"test","status":"pass"},{"name":"package","status":"not-run"}],
               "expected_stage_order": ["build","test","package"], "package_stage":"package", "candidate_published":False}
        result, status = qualification.staged_rehearsal(doc)
        self.assertEqual(status, 0)
        self.assertEqual(result, {"stage_order":["build","test","package"],"package_status":"not-run","candidate_published":False})
        doc["candidate_published"] = True
        result, status = qualification.staged_rehearsal(doc)
        self.assertEqual(status, 1)
        self.assertFalse(result["candidate_published"])

    def test_2973_failed_stage_keeps_candidate_and_cleans_temp(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            previous = root / "candidate.zip"
            previous.write_bytes(b"previous")

            def fail_index(index):
                self.assertEqual((index.parent / "candidate.zip").read_bytes(), b"next")
                raise OSError("injected index write failure")

            with self.assertRaisesRegex(OSError, "stage_write_failed: release/index.json"):
                qualification.stage_release_artifacts(
                    root / "release", lambda archive: archive.write_bytes(b"next"), fail_index
                )
            self.assertEqual(previous.read_bytes(), b"previous")
            self.assertEqual(list(root.iterdir()), [previous])

    def test_2974_artifact_kind_extensions(self):
        doc = {"allowed_extensions":{"linux-gnu-zip":[".zip"],"release-notes":[".txt"]},
               "entries":[{"name":"etchline-linux.zip","kind":"linux-gnu-zip"},{"name":"notes.txt","kind":"release-notes"},{"name":"etchline-linux.exe","kind":"linux-gnu-zip"}]}
        result, status = qualification.validate_artifact_names(doc)
        self.assertEqual(status, 1)
        self.assertEqual([x["accepted"] for x in result["entries"]], [True,True,False])
        self.assertEqual(result["entries"][2]["error"], "artifact_kind_extension_mismatch")

    def test_2975_relocated_manifest_resolves_and_recomputes_the_member_digest(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            source = root / "candidate"
            source.mkdir()
            data = b"synthetic archive"
            (source / "etchline-linux.zip").write_bytes(data)
            document = {"member": "etchline-linux.zip", "artifact_kind": "linux-gnu-zip",
                        "artifact_sha256": hashlib.sha256(data).hexdigest()}
            (source / "manifest.json").write_text(json.dumps(document), encoding="utf-8")
            (root / "archive").mkdir()
            moved = source.rename(root / "archive" / "candidate")
            manifest = json.loads((moved / "manifest.json").read_text(encoding="utf-8"))
            result, code = qualification.verify_relocated_manifest(
                {**manifest, "manifest_directory": "archive/candidate"}, root)
            self.assertEqual(code, 0)
            self.assertEqual(result["artifact_sha256"], document["artifact_sha256"])
            source.mkdir()
            (moved / "manifest.json").rename(source / "manifest.json")
            result, code = qualification.verify_relocated_manifest(
                {**manifest, "manifest_directory": "candidate"}, root)
            self.assertEqual(code, 1)
            self.assertEqual(result["manifest_only_move_error"], "artifact_missing: linux-gnu-zip")

    def test_2976_reader_qualification(self):
        doc = {"required":["svg","fab-zip"], "readers":[{"kind":"svg","reader":"svg-checker/1"},{"kind":"fab-zip","reader":"zip-checker/2"}]}
        self.assertEqual(qualification.qualify_readers(doc)[0]["reader_counts"], {"svg":1,"fab-zip":1})
        doc["readers"].pop()
        self.assertEqual(qualification.qualify_readers(doc)[0]["errors"], ["reader_unqualified: fab-zip"])

    def test_2977_reader_completeness(self):
        result, status = qualification.evidence_completeness({"required":["test-log","linux-gnu-zip","release-manifest"],"provided":["test-log","linux-gnu-zip"]})
        self.assertEqual(status, 1)
        self.assertEqual(result, {"missing":["release-manifest"],"ready":False})

    def test_2978_release_summary_counts_and_identity(self):
        outcomes = [{"gate_id":"build","status":"pass","host_id":"linux-x86_64","artifact_kind":"linux-gnu-zip"},
                    {"gate_id":"tests","status":"fail","host_id":"linux-x86_64","artifact_kind":"test-log"},
                    {"gate_id":"docs","status":"skipped","host_id":"linux-x86_64","artifact_kind":"none"}]
        result, status = qualification.summarize_outcomes({"outcomes":outcomes})
        self.assertEqual(status, 0)
        self.assertEqual(result["counts"], {"pass":1,"fail":1,"skip":1,"blocked":0})
        self.assertTrue(all("host_id" in x and "artifact_kind" in x for x in result["outcomes"]))

    def test_2979_summary_is_deterministic(self):
        a = [{"gate_id":"z","host_id":"b","status":"pass"},{"gate_id":"a","host_id":"c","status":"skip"}]
        b = list(reversed(a))
        result, status = qualification.canonical_summary({"orders":[a,b]})
        self.assertEqual(status, 0); self.assertTrue(result["canonical_equal"]); self.assertTrue(result["sha256_equal"])
        self.assertEqual([(x["gate_id"],x["host_id"]) for x in result["entries"]], [("a","c"),("z","b")])

    def test_2980_dependency_closure(self):
        doc = {"dependencies":{"publish":["package"],"package":["build"],"build":[],"tests":[]},"requested":["publish","tests"]}
        result, status = qualification.dependency_closure(doc)
        self.assertEqual(status, 0); self.assertEqual(result["closure"], ["build","package","publish","tests"])
        self.assertEqual(result["undeclared_prerequisites"], [])

    def test_2981_stale_ancestry_blocks_inheritance(self):
        doc = {"receipt_parent":"r3000-a0","candidate_parent":"r3000-a1","inherited_gates":["build"]}
        result, status = qualification.validate_ancestry(doc)
        self.assertEqual(status, 1)
        self.assertEqual(result["error"], "stale_ancestry: expected_parent=r3000-a1 actual_parent=r3000-a0")
        self.assertEqual(result["inherited_gates_counted"], [])

    def test_2982_detached_bundle_recomputes_hashes(self):
        with tempfile.TemporaryDirectory() as td:
            records=[]
            for kind, host, path, payload in [("release-manifest","host-independent","manifest.json",b"{}"),("test-log","linux-x86_64","test.log",b"pass"),("linux-gnu-zip","linux-x86_64","etchline-linux.zip",b"PK\x03\x04")]:
                Path(td,path).write_bytes(payload); records.append({"kind":kind,"host_id":host,"path":path,"sha256":hashlib.sha256(payload).hexdigest()})
            result, status = qualification.verify_evidence_index({"artifacts":records}, td)
            self.assertEqual(status, 0); self.assertTrue(result["hashes_recomputed"])
            self.assertEqual([(x["kind"],x["host_id"]) for x in result["artifacts"]], [(x["kind"],x["host_id"]) for x in records])
            self.assertFalse(result["source_checkout_required"])

    def test_2983_index_tamper_rejected(self):
        original = b"{}"
        mutated = b"{ "
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            index = root / "index.json"
            index.write_bytes(original)
            document = {"index_path": "index.json", "receipt_sha256": hashlib.sha256(original).hexdigest()}
            self.assertEqual(qualification.verify_index_identity(document, root)[1], 0)
            index.write_bytes(mutated)
            result, status = qualification.verify_index_identity(document, root)
            self.assertEqual(status, 1)
            self.assertEqual(result["error"], "index_hash_mismatch")
            self.assertEqual(result["expected_sha256"], hashlib.sha256(original).hexdigest())
            self.assertEqual(result["observed_sha256"], hashlib.sha256(mutated).hexdigest())
            self.assertFalse(result["bundle_accepted"])

    def test_2984_workflow_evidence_gate(self):
        doc = {"revision":"r3000-a1", "workflow_receipt":{"revision":"r3000-a1"},
               "artifacts":[{"kind":"fab-zip","revision":"r3000-a1"}], "required":["drc-json","fab-zip"]}
        result, status = qualification.workflow_evidence_gate(doc)
        self.assertEqual(status, 1); self.assertFalse(result["ready"])
        self.assertEqual(result["blockers"], ["required_artifact_missing: drc-json"])

    def test_2985_budget_completion_excludes_optional_skips(self):
        doc = {"rows": [{"required": True, "status": "complete"} for _ in range(40)] +
               [{"required": False, "status": "skipped"} for _ in range(2)]}
        report, code = qualification.budget_completion(doc)
        self.assertEqual(code, 0)
        self.assertEqual(report["completion_numerator"], 40)
        self.assertEqual(report["skip_count"], 2)
        self.assertEqual(report["required_pass_ratio"], 1.0)

    def test_2986_explicit_skip_requires_timestamp_reason_and_none_artifact(self):
        doc = {"skip": {"gate": "macos-arm64-build", "reason": "host-unavailable", "host": "macos-arm64",
                        "artifact_kind": "none", "timestamp": "2026-12-27T12:00:00Z", "status": "skipped"}}
        report, code = qualification.explicit_skip(doc)
        self.assertEqual(code, 0)
        self.assertEqual(report["visible_status"], "skipped")
        self.assertTrue(report["timestamp_present"])

    def test_2987_required_skip_blocks_release(self):
        report, code = qualification.skip_gate_prevention({"release_ready": True, "gates": [{"gate": "windows-build", "required": True, "status": "skipped"}]})
        self.assertEqual(code, 1)
        self.assertFalse(report["release_ready"])
        self.assertEqual(report["blockers"][0]["code"], "skip_not_pass")

    def test_2988_tracked_file_drift_invalidates_package_gate(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            path = root / "src" / "main.rs"
            path.parent.mkdir()
            path.write_text("fn main() {}", encoding="utf-8")
            tracked = ["src/main.rs"]
            captured = qualification.candidate_tree_digest(root, tracked)
            doc = {"candidate": "r3000-a1", "tracked_paths": tracked, "captured_tree_hash": captured}
            self.assertEqual(qualification.candidate_tree_check(doc, root)[1], 0)
            path.write_text("fn main() { println!(\"changed\"); }", encoding="utf-8")
            report, code = qualification.candidate_tree_check(doc, root)
            self.assertEqual(code, 1)
            self.assertFalse(report["package_gate_valid"])
            self.assertEqual(report["tree_drift"], [
                captured, qualification.candidate_tree_digest(root, tracked)])

    def test_2989_chunks_are_bounded_contiguous_and_digest_checked(self):
        chunks = []
        for start in range(2001, 3001, 100):
            rows = [{"id": item, "status": "complete"} for item in range(start, start + 100)]
            digest = hashlib.sha256(json.dumps(rows, sort_keys=True, separators=(",", ":")).encode()).hexdigest()
            chunks.append({"start": start, "end": start + 99, "rows": rows, "sha256": digest})
        document = {"max_rows_per_chunk": 100, "chunks": chunks}
        report, code = qualification.verify_audit_chunks(document)
        self.assertEqual(code, 0)
        self.assertEqual(report["chunk_count"], 10)
        self.assertEqual(report["max_rows"], 100)
        self.assertEqual(report["bounds"], [[start, start + 99] for start in range(2001, 3001, 100)])
        self.assertTrue(report["digests_verified"])
        chunks[-1]["rows"][-1]["status"] = "pending"
        rejected, code = qualification.verify_audit_chunks(document)
        self.assertEqual(code, 1)
        self.assertEqual(rejected["errors"], [{"chunk": 9, "code": "digest_mismatch"}])

    def test_2990_duplicate_and_missing_receipts_remain_visible(self):
        report, _ = qualification.audit_duplicate_receipts({"receipts": [
            {"receipt_id": "r-pass", "gate": "tests", "host_id": "linux-x86_64", "status": "passed"},
            {"receipt_id": "r-missing", "gate": "tests", "host_id": "linux-x86_64", "status": "missing"}]})
        self.assertEqual(report["duplicates"][0]["receipt_ids"], ["r-pass", "r-missing"])
        self.assertEqual(report["missing_receipts"], ["r-missing"])
        self.assertFalse(report["missing_collapsed"])

    def test_2991_missing_receipt_field_is_named_exactly(self):
        receipt = {key: "value" for key in ("run_id", "tested_revision", "host_id", "artifact_kind", "status", "artifact_sha256", "started_at")}
        report, code = qualification.audit_receipt_fields({"receipt": receipt})
        self.assertNotEqual(code, 0)
        self.assertEqual(report["missing_fields"], ["finished_at"])
        self.assertEqual(report["blockers"][0]["field"], "finished_at")

    def test_2992_claim_does_not_override_incomplete_state(self):
        expected = list(range(2001, 3001))
        items = [{"id": item, "status": "pending" if item == 2999 else "complete"}
                 for item in expected]
        report, code = qualification.actual_completion_state(
            {"expected_ids": expected, "items": items, "claimed_complete": True})
        self.assertEqual(code, 1)
        self.assertEqual(report["actual_state"], "incomplete")
        self.assertEqual(report["completed_count"], 999)
        self.assertEqual(report["pending_ids"], [2999])
        self.assertTrue(report["completion_claim_rejected"])

    def test_2993_coverage_pairs_host_and_artifact_kind(self):
        pairs = [("linux-x86_64", "linux-gnu-zip"), ("windows-x86_64", "windows-msvc-zip"),
                 ("macos-arm64", "macos-arm64-zip"), ("macos-x64", "macos-x64-zip")]
        required = [{"host_id": host, "artifact_kind": kind} for host, kind in pairs]
        report, code = qualification.coverage_summary(
            {"required": required, "receipts": [{**required[0], "status": "passed"}]})
        self.assertEqual(code, 1)
        self.assertEqual((report["paired_count"], report["required_count"]), (1, 4))
        self.assertEqual(report["gaps"], required[1:])

    def test_2994_audit_reports_missing_and_incomplete_rows(self):
        rows = [{"id": item, "status": "pending" if item == 2445 else "complete"}
                for item in range(2001, 3001) if item != 2444]
        report, code = qualification.audit_completion_gate(
            {"start_id": 2001, "end_id": 3000, "items": rows})
        self.assertEqual(code, 1)
        self.assertEqual(report["missing_ids"], [2444])
        self.assertEqual(report["incomplete_ids"], [2445])
        self.assertEqual(report["completed_count"], 998)
        self.assertTrue(report["audit_incomplete"])
        self.assertTrue(report["release_blocked"])

    def test_2995_native_and_synthetic_provenance_are_separate(self):
        doc = {"native_evidence": [{"record_id": "n", "provenance": "native", "availability": "unavailable", "status": "unavailable", "host_id": "host-a", "artifact_kind": "none", "receipt_fields": {"reason": "offline"}}],
               "synthetic_evidence": [{"record_id": "s", "provenance": "synthetic", "host_id": "host-b", "artifact_kind": "archive"}]}
        report, code = qualification.partition_evidence(doc)
        self.assertEqual(code, 0)
        self.assertEqual(report["native_count"], 1)
        self.assertEqual(report["synthetic_count"], 1)
        doc["native_evidence"][0]["status"] = "passed"
        self.assertNotEqual(qualification.partition_evidence(doc)[1], 0)

    def test_2996_unrun_hosts_are_disclosed_without_validation_claim(self):
        report, code = qualification.disclose_unrun_hosts({"targets": [{"host_id": "windows-x86_64", "status": "not-run", "reason": "host-unavailable", "artifact_kind": "none", "validated": False}]})
        self.assertEqual(code, 0)
        self.assertEqual(report["disclosures"][0]["status"], "not-run")
        self.assertEqual(report["disclosures"][0]["host_id"], "windows-x86_64")
        self.assertEqual(report["disclosures"][0]["reason"], "host-unavailable")
        self.assertFalse(report["windows_validation_implied"])

    def test_2997_detached_bundle_checks_size_digest_and_host_binding(self):
        with tempfile.TemporaryDirectory() as directory:
            source, copied = Path(directory) / "source", Path(directory) / "copied"
            source.mkdir()
            members = []
            for name, host in (("release-manifest", "host-independent"),
                               ("test-log", "linux-x86_64"), ("linux-gnu-zip", "linux-x86_64")):
                payload = name.encode()
                (source / name).write_bytes(payload)
                members.append({"name": name, "length": len(payload),
                                "sha256": hashlib.sha256(payload).hexdigest(),
                                "host_id": host, "tested_revision": "r3000-a1"})
            shutil.copytree(source, copied)
            shutil.rmtree(source)
            receipt = [{"host_id": host, "tested_revision": "r3000-a1"}
                       for host in ("host-independent", "linux-x86_64")]
            doc = {"members": members, "receipts": receipt}
            report, code = qualification.verify_detached_bundle(doc, copied)
            self.assertEqual(code, 0)
            self.assertEqual(report["verified_members"], [row["name"] for row in members])
            self.assertEqual(report["host_revision_pairs"],
                             [("host-independent", "r3000-a1"), ("linux-x86_64", "r3000-a1")])
            (copied / "test-log").unlink()
            report, code = qualification.verify_detached_bundle(doc, copied)
            self.assertEqual(code, 1)
            self.assertIn("artifact_missing: test-log", report["errors"])

    def test_2998_post_receipt_revision_change_rejects_final_receipt(self):
        report, code = qualification.audit_post_receipt_phase({"receipt_revision": "r3000-a1", "phases": [
            {"phase": "build", "revision": "r3000-a1", "status": "complete"},
            {"phase": "package", "revision": "r3000-a2", "status": "complete"}]})
        self.assertNotEqual(code, 0)
        self.assertTrue(report["post_receipt_phase_incomplete"])
        self.assertEqual(report["changed_revisions"], ["r3000-a2"])
        self.assertFalse(report["final_receipt_accepted"])

    def test_2999_closure_pairs_exact_receipts_and_rejects_a_missing_package_pair(self):
        with tempfile.TemporaryDirectory() as directory:
            payload = b"release archive"
            Path(directory, "release.zip").write_bytes(payload)
            revision = "r3000-a1"
            host = "linux-x86_64"
            gates = [
                {"receipt_id": "rcpt-build-01", "gate": "build-linux", "host_id": host, "artifact_kind": "linux-gnu-zip"},
                {"receipt_id": "rcpt-test-01", "gate": "tests", "host_id": host, "artifact_kind": "test-log"}
            ]
            document = {
                "expected_item_ids": [2001, 2002],
                "items": [{"id": item, "status": "complete"} for item in [2001, 2002]],
                "receipts": [{**row, "tested_revision": revision} for row in gates],
                "gates": gates,
                "bundle": {
                    "members": [{"name": "release.zip", "length": len(payload),
                                 "sha256": hashlib.sha256(payload).hexdigest(), "host_id": host, "tested_revision": revision}],
                    "receipts": [{"host_id": host, "tested_revision": revision}]
                },
                "receipt_revision": revision,
                "phases": [{"phase": "closure", "revision": revision, "status": "complete"}]
            }
            report, code = qualification.audit_closure(document, directory)
            self.assertEqual(code, 0)
            self.assertEqual(report["paired_gates"], gates)
            self.assertTrue(report["closure_complete"])
            gates.append({"gate": "package-linux", "receipt_id": "absent",
                          "host_id": host, "artifact_kind": "linux-gnu-zip"})
            report, code = qualification.audit_closure(document, directory)
            self.assertEqual(code, 1)
            self.assertIn({"code": "unpaired_gate_receipt", "gate": "package-linux"}, report["errors"])

    def test_3000_requires_the_actual_complete_receipt_range_and_preserves_every_skip(self):
        rows = [{"id": item, "status": "complete", "revision": f"rev-{item}"}
                for item in range(2001, 3001)]
        final = {"tested_revision": "rev-3000", "native_host_results": [
            {"host_id": "linux-x86_64", "artifact_kind": "linux-gnu-zip", "status": "passed"}
        ], "skips": [
            {"check": "windows-build", "host_id": "windows-x86_64",
             "status": "skipped", "reason": "host-unavailable", "required": True},
            {"check": "macos-build", "host_id": "macos-arm64",
             "status": "skipped", "reason": "host-unavailable", "required": True}
        ]}
        digest = hashlib.sha256(b"synthetic complete portable audit").hexdigest()
        result = qualification._receipt_decision(final, rows, digest, "rev-3000")
        self.assertEqual(result["verified_items"], 1000)
        self.assertEqual(result["tested_revision"], "rev-3000")
        self.assertEqual(result["audit_digest"], digest)
        self.assertEqual(result["skips"], final["skips"])
        self.assertTrue(result["roadmap_complete"])
        self.assertFalse(result["release_ready"])
        with self.assertRaisesRegex(ValueError, "audit_incomplete"):
            qualification._receipt_decision(final, rows[:-1], digest, "rev-3000")
        rows[443]["status"] = "pending"
        with self.assertRaisesRegex(ValueError, "audit_incomplete"):
            qualification._receipt_decision(final, rows, digest, "rev-3000")
        with self.assertRaisesRegex(ValueError, "revision mismatch"):
            qualification._receipt_decision(final, rows, digest, "rev-3001")

    def test_3000_detached_verifier_checks_a_complete_portable_audit_and_rejects_tamper(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / "source"
            audit = root / "audit"
            receipts = audit / "receipts"
            receipts.mkdir(parents=True)
            subjects = []
            records = []
            rows = []
            roadmap_revision = "1" * 40
            for item in range(2001, 3001):
                revision = roadmap_revision if item == 3000 else f"rev-{item}"
                subject = f"test(audit): verify item {item}"
                subjects.append(f"| {item} | {chr(96)}{subject}{chr(96)} | verify |")
                row = {"item": str(item), "revision": revision, "status": "verified",
                       "checks": "synthetic test fixture", "subject": subject}
                path = receipts / f"{item}.json"
                payload = json.dumps(row).encode()
                path.write_bytes(payload)
                records.append({"item": item, "path": path.relative_to(audit).as_posix(),
                                "sha256": hashlib.sha256(payload).hexdigest()})
                rows.append({"id": item, "revision": revision, "status": "complete"})
            check = b"synthetic check log"
            (audit / "check.log").write_bytes(check)
            for record in records:
                record["log"] = {"path": "check.log", "sha256": hashlib.sha256(check).hexdigest()}
            plan = "\n".join(subjects).encode()
            (audit / "roadmap.md").write_bytes(plan)
            index = {"schema_version": 1, "receipt_count": len(records), "receipts": records,
                     "plan": {"path": "roadmap.md", "sha256": hashlib.sha256(plan).hexdigest()}}
            index_path = audit / "index.json"
            index_path.write_text(json.dumps(index), encoding="utf-8")
            digest = hashlib.sha256(index_path.read_bytes()).hexdigest()
            decision = qualification._receipt_decision(
                {"tested_revision": roadmap_revision, "native_host_results": [], "skips": []},
                rows, digest, roadmap_revision)
            (root / "decision.json").write_text(json.dumps(decision), encoding="utf-8")
            moved = root.rename(root.with_name("offline"))
            self.assertEqual(qualification.verify_qualification(moved), decision)

            raw = f"tree {'2' * 40}\nparent {roadmap_revision}\n\nCorrect the failing test\n".encode()
            candidate = hashlib.sha1(f"commit {len(raw)}\0".encode() + raw,
                                     usedforsecurity=False).hexdigest()
            lineage_file = moved / "lineage" / f"{candidate}.commit"
            lineage_file.parent.mkdir()
            lineage_file.write_bytes(raw)
            receipt = {**decision, "tested_revision": candidate}
            with self.assertRaisesRegex(ValueError, "revision mismatch"):
                qualification._receipt_decision(receipt, rows, digest, roadmap_revision)
            corrected = qualification._receipt_decision(receipt, rows, digest, roadmap_revision, [candidate])
            (moved / "decision.json").write_text(json.dumps(corrected), encoding="utf-8")
            self.assertEqual(corrected["roadmap_revision"], roadmap_revision)
            self.assertEqual(qualification.verify_qualification(moved), corrected)
            with self.assertRaisesRegex(ValueError, "does not follow"):
                qualification._verify_candidate_lineage(moved, "3" * 40, [candidate])
            lineage_file.write_bytes(raw + b"changed")
            with self.assertRaisesRegex(ValueError, "commit checksum mismatch"):
                qualification.verify_qualification(moved)
            lineage_file.write_bytes(raw)
            (moved / "audit" / "receipts" / "2444.json").write_bytes(b"{}")
            with self.assertRaisesRegex(ValueError, "receipt checksum mismatch for item 2444"):
                qualification.verify_qualification(moved)
