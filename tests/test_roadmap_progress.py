import importlib.util
import csv
import json
import sys
import subprocess
import tempfile
import unittest.mock
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "roadmap-audit.py"
SPEC = importlib.util.spec_from_file_location("roadmap_audit", SCRIPT)
roadmap_audit = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(roadmap_audit)


def git(repo, *args):
    return subprocess.check_output(["git", "-C", str(repo), *args], text=True).strip()


class ProgressTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        git(self.root, "init", "-q")
        git(self.root, "config", "user.email", "audit@example.invalid")
        git(self.root, "config", "user.name", "Audit Fixture")
        self.base = self.commit("chore(test): base")
        self.subjects = {item: f"test(roadmap): verify fixture {item}" for item in range(2001, 2004)}
        self.revisions = {item: self.commit(subject) for item, subject in self.subjects.items()}
        self.plan = self.root / "roadmap.md"
        self.plan.write_text("".join(
            f"| {item} | `{subject}` | Check the fixture. |\n"
            for item, subject in self.subjects.items()
        ), encoding="utf-8")
        self.ledger = self.root / "ledger.tsv"

    def commit(self, subject):
        git(self.root, "commit", "--allow-empty", "-qm", subject)
        return git(self.root, "rev-parse", "HEAD")

    def receipts(self, items):
        self.ledger.write_text(
            "item\trevision\tstatus\tchecks\tsubject\n"
            + "".join(
                f"{item}\t{self.revisions[item]}\tverified\tpassed\t{self.subjects[item]}\n"
                for item in items
            ), encoding="utf-8",
        )

    def test_preview_reports_the_next_item_without_mutating_ledger(self):
        self.receipts([2001, 2002])
        before = self.ledger.read_bytes()
        actual = roadmap_audit.next_item(self.root, self.plan, self.ledger, self.base)
        self.assertEqual(actual, {
            "next_item": 2003, "verified_tip": self.revisions[2002], "verified_count": 2,
        })
        self.assertEqual(self.ledger.read_bytes(), before)

    def test_rejects_a_gap_before_a_verified_receipt(self):
        self.receipts([2001, 2003])
        with self.assertRaisesRegex(ValueError, "missing roadmap receipt for item 2002 before 2003"):
            roadmap_audit.audit(self.root, self.plan, self.ledger, self.base)

    def test_failed_receipt_does_not_count_toward_completion(self):
        self.receipts([2001])
        contents = self.ledger.read_text(encoding="utf-8")
        self.ledger.write_text(contents.replace("\tverified\tpassed\t", "\tfailed\tcheck failed\t"), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "item 2001 has unverified result status 'failed'"):
            roadmap_audit.next_item(self.root, self.plan, self.ledger, self.base)

    def test_reused_revision_reports_both_item_ids(self):
        self.revisions[2002] = self.revisions[2001][:12]
        self.receipts([2001, 2002])
        with self.assertRaisesRegex(ValueError, "items 2001 and 2002 share commit"):
            roadmap_audit.audit(self.root, self.plan, self.ledger, self.base)

    def test_counts_include_pending_items(self):
        self.receipts([2001, 2002])
        rows = roadmap_audit.audit(self.root, self.plan, self.ledger, self.base)
        self.assertEqual(roadmap_audit.audit_counts(self.plan, rows), {
            "planned": 3, "verified_count": 2, "pending": 1,
        })

    def test_required_log_reports_its_missing_path_and_item(self):
        self.receipts([2001, 2002])
        rows = roadmap_audit.audit(self.root, self.plan, self.ledger, self.base)
        first = self.root / "etchline-roadmap-2001.log"
        first.write_text("test result: ok. 1 passed; 0 failed\n", encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "missing verification log for item 2002: .*etchline-roadmap-2002.log"):
            roadmap_audit.check_receipt_logs(self.root, rows)

    def test_truncated_rust_log_does_not_count_as_completed(self):
        self.receipts([2001])
        rows = roadmap_audit.audit(self.root, self.plan, self.ledger, self.base)
        path = self.root / "etchline-roadmap-2001.log"
        path.write_text("running 1 test\n", encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "no completed verification for item 2001"):
            roadmap_audit.check_receipt_logs(self.root, rows)
        path.write_text("test result: ok. 1 passed; 0 failed\n", encoding="utf-8")
        roadmap_audit.check_receipt_logs(self.root, rows)

    def test_report_identifies_unreceipted_head_and_last_verified_tip(self):
        self.receipts([2001, 2002])
        rows = roadmap_audit.audit(self.root, self.plan, self.ledger, self.base)
        with self.assertRaisesRegex(ValueError, f"HEAD {self.revisions[2003]} differs from verified receipt tip {self.revisions[2002]}"):
            roadmap_audit.require_receipt_tip(self.root, rows)
        self.receipts([2001, 2002, 2003])
        rows = roadmap_audit.audit(self.root, self.plan, self.ledger, self.base)
        roadmap_audit.require_receipt_tip(self.root, rows)

    def test_next_item_skips_an_unrelated_intervening_fix(self):
        self.receipts([2001])
        git(self.root, "commit", "--allow-empty", "-qm", "fix(router): preserve unrelated traces")
        before = self.ledger.read_bytes()
        result = roadmap_audit.next_item(self.root, self.plan, self.ledger, self.base)
        self.assertEqual(result["next_item"], 2002)
        self.assertEqual(result["verified_count"], 1)
        self.assertEqual(self.ledger.read_bytes(), before)

    def test_scope_reports_only_the_declared_dirty_path_without_mutation(self):
        target = self.root / "item target.txt"
        other = self.root / "unrelated.txt"
        target.write_text("tracked", encoding="utf-8")
        other.write_text("tracked", encoding="utf-8")
        git(self.root, "add", target.name, other.name)
        self.commit("chore(test): add scoped files")
        target.write_text("changed", encoding="utf-8")
        other.write_text("also changed", encoding="utf-8")
        before = (target.read_bytes(), other.read_bytes())
        result = roadmap_audit.scoped_changes(self.root, [target.name])
        self.assertEqual(result["blocking"], [target.name])
        self.assertEqual((target.read_bytes(), other.read_bytes()), before)

    def test_scope_distinguishes_a_staged_path_from_an_unstaged_path(self):
        staged = self.root / "staged file.txt"
        unstaged = self.root / "worktree file.txt"
        for path in (staged, unstaged):
            path.write_text("base", encoding="utf-8")
        git(self.root, "add", staged.name, unstaged.name)
        self.commit("chore(test): add neighboring files")
        staged.write_text("index change", encoding="utf-8")
        git(self.root, "add", staged.name)
        unstaged.write_text("worktree change", encoding="utf-8")
        before = git(self.root, "diff", "--cached", "--binary")
        result = roadmap_audit.scoped_changes(self.root, [staged.name, unstaged.name])
        self.assertEqual(result["changes"], [
            {"path": staged.name, "index_dirty": True, "worktree_dirty": False},
            {"path": unstaged.name, "index_dirty": False, "worktree_dirty": True},
        ])
        self.assertEqual(git(self.root, "diff", "--cached", "--binary"), before)

    def test_check_receipts_preserve_exact_argv_and_individual_outcomes(self):
        evidence = self.root / "checks.json"
        checks = [
            {"name": "plan test", "argv": [sys.executable, "-c", "raise SystemExit(0)", "literal argument"]},
            {"name": "plan tests", "argv": [sys.executable, "-c", "raise SystemExit(3)"]},
        ]
        result = roadmap_audit.run_checks(self.root, 2002, evidence, checks)
        self.assertEqual(json.loads(evidence.read_text(encoding="utf-8")), result)
        self.assertEqual(result["item"], 2002)
        self.assertEqual([row["argv"] for row in result["checks"]], [check["argv"] for check in checks])
        self.assertEqual([row["exit_code"] for row in result["checks"]], [0, 3])
        self.assertFalse(result["passed"])

    def test_names_out_of_range_receipt_without_misclassifying_a_gap(self):
        original_plan = self.plan.read_bytes()
        self.subjects[2004] = "test(roadmap): verify another phase"
        self.revisions[2004] = self.commit(self.subjects[2004])
        self.receipts([2001, 2002, 2003, 2004])
        with self.assertRaisesRegex(ValueError, "receipt item 2004 is out of range"):
            roadmap_audit.audit(self.root, self.plan, self.ledger, self.base)
        self.assertEqual(self.plan.read_bytes(), original_plan)

    def test_mixed_newline_conventions_preserve_receipt_order_and_text(self):
        self.receipts([2001, 2002])
        original = roadmap_audit.read_ledger(self.ledger)
        original[0]["checks"] = "fmt passed\ntests passed"
        alternatives = []
        for ending in ("\n", "\r\n"):
            with self.ledger.open("w", encoding="utf-8", newline="") as stream:
                writer = csv.DictWriter(stream, fieldnames=list(original[0]), delimiter="\t",
                                        lineterminator=ending)
                writer.writeheader()
                writer.writerows({**row, "checks": row["checks"].replace("\n", ending)}
                                 for row in original)
            alternatives.append(roadmap_audit.audit(self.root, self.plan, self.ledger, self.base))
        self.assertEqual(alternatives, [original, original])

    def test_duplicate_status_column_is_rejected_before_reading_rows(self):
        self.ledger.write_text("item\trevision\tstatus\tchecks\tsubject\tstatus\n", encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "duplicate receipt TSV columns: status"):
            roadmap_audit.read_ledger(self.ledger)

    def test_summary_keeps_baseline_filter_separate_from_two_passes(self):
        evidence = self.root / "skip-summary.json"
        checks = [
            {"name": "baseline filter", "argv": [sys.executable, "-c", "raise SystemExit(9)"],
             "skip_reason": "known baseline fixture failure"},
            {"name": "suite A", "argv": [sys.executable, "-c", "raise SystemExit(0)"]},
            {"name": "suite B", "argv": [sys.executable, "-c", "raise SystemExit(0)"]},
        ]
        report = roadmap_audit.run_checks(self.root, 2029, evidence, checks, summarize=True)
        self.assertEqual(report["summary"], {"skipped": 1, "executed": 2, "passed": 2})
        self.assertIsNone(report["checks"][0]["passed"])
        self.assertEqual(json.loads(evidence.read_text(encoding="utf-8")), report)
        only_skipped = roadmap_audit.run_checks(self.root, 2029, self.root / "skipped.json", checks[:1])
        self.assertFalse(only_skipped["passed"])

    def test_rust_summary_preserves_ignored_cases_separately(self):
        path = self.root / "verification.log"
        path.write_text(
            "test result: ok. 7 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out\n"
            "test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n",
            encoding="utf-8",
        )
        self.assertEqual(roadmap_audit.rust_test_counts([path]),
                         {"passed": 10, "failed": 0, "ignored": 1})

    def test_event_order_is_independent_of_input_order_and_offset(self):
        events = [
            {"timestamp": "2029-01-01T00:00:00Z", "item": 2031, "kind": "log", "evidence": "b"},
            {"timestamp": "2028-12-31T19:00:00-05:00", "item": 2030, "kind": "receipt", "evidence": "c"},
            {"timestamp": "2029-01-01T00:00:00+00:00", "item": 2031, "kind": "log", "evidence": "a"},
        ]
        normalized = roadmap_audit.order_evidence_events(events)
        self.assertEqual(normalized, roadmap_audit.order_evidence_events(list(reversed(events))))
        self.assertEqual([row["evidence"] for row in normalized], ["c", "a", "b"])
        self.assertEqual({row["timestamp"] for row in normalized}, {"2029-01-01T00:00:00Z"})

    def test_scoped_preview_returns_literal_cargo_argv_without_starting_a_process(self):
        with unittest.mock.patch.object(roadmap_audit.subprocess, "run") as command:
            preview = roadmap_audit.preview_test(2032, "formats::record", ["src/lib.rs", "src/project.rs"])
        command.assert_not_called()
        self.assertEqual(preview, {
            "item": 2032, "scope": ["src/lib.rs", "src/project.rs"],
            "argv": ["cargo", "test", "--locked", "--offline", "--lib", "formats::record"],
        })

    def test_plan_and_audit_cli_work_from_a_path_containing_spaces(self):
        import shutil
        parent = tempfile.TemporaryDirectory()
        self.addCleanup(parent.cleanup)
        fixture = Path(parent.name) / "release candidate"
        shutil.copytree(self.root, fixture)
        spaced_plan = fixture / "roadmap.md"
        spaced_ledger = fixture / "ledger.tsv"
        validator = SCRIPT.parent / "check-roadmap-plan.py"
        audit_cli = SCRIPT
        plan_args = [sys.executable, str(validator), str(spaced_plan),
                     "--first", "2001", "--last", "2003"]
        audit_args = [sys.executable, str(audit_cli), "audit", "--repo", str(fixture),
                      "--roadmap", str(spaced_plan), "--ledger", str(spaced_ledger),
                      "--base", self.base]
        before = subprocess.run([sys.executable, str(validator), str(self.plan),
                                 "--first", "2001", "--last", "2003"],
                                check=True, capture_output=True, text=True).stdout
        self.receipts([2001, 2002, 2003])
        shutil.copy2(self.ledger, spaced_ledger)
        normal = subprocess.run([sys.executable, str(audit_cli), "audit", "--repo", str(self.root),
                                 "--roadmap", str(self.plan), "--ledger", str(self.ledger),
                                 "--base", self.base], check=True, capture_output=True, text=True).stdout
        spaced_plan_result = subprocess.run(plan_args, cwd=fixture, check=True, capture_output=True, text=True).stdout
        spaced_audit = subprocess.run(audit_args, cwd=fixture, check=True, capture_output=True, text=True).stdout
        self.assertEqual(spaced_plan_result, before)
        self.assertEqual(json.loads(spaced_audit), json.loads(normal))

    def test_status_reports_first_pending_item_and_its_failed_check(self):
        self.receipts([])
        evidence = self.root / "checks"
        evidence.mkdir()
        (self.root / "pending.txt").write_text("applied patch", encoding="utf-8")
        path = evidence / "etchline-roadmap-2001.json"
        initial = roadmap_audit.status_report(self.root, self.plan, self.ledger, self.base, evidence)
        self.assertEqual(initial["checks"], [{"status": "missing"}])
        roadmap_audit.run_checks(self.root, 2001, path, [
            {"name": "unit suite", "argv": [sys.executable, "-c", "raise SystemExit(1)"]},
        ])
        before = (self.ledger.read_bytes(), path.read_bytes())
        report = roadmap_audit.status_report(self.root, self.plan, self.ledger, self.base, evidence)
        self.assertEqual(report["next_item"], 2001)
        self.assertEqual(report["checks"][0]["name"], "unit suite")
        self.assertEqual(report["checks"][0]["status"], "failed")
        self.assertEqual((self.ledger.read_bytes(), path.read_bytes()), before)

    def test_next_phase_requires_a_complete_and_adjacent_first_phase(self):
        self.receipts([2001, 2002, 2003])
        next_plan = self.root / "next-roadmap.md"
        next_plan.write_text("| 2004 | `feat(roadmap): next fixture` | Check next phase. |\n", encoding="utf-8")
        command = [sys.executable, str(SCRIPT), "next-phase", "--repo", str(self.root),
                   "--roadmap", str(self.plan), "--ledger", str(self.ledger), "--base", self.base,
                   "--following-plan", str(next_plan)]
        result = json.loads(subprocess.check_output(command, text=True))
        self.assertEqual(result["next_item"], 2004)
        self.assertEqual(result["base"], self.revisions[2003])
        self.assertEqual(result["completed"]["verified_count"], 3)
        self.receipts([2001, 2002])
        failed = subprocess.run(command, capture_output=True, text=True)
        self.assertNotEqual(failed.returncode, 0)
        self.assertIn("phase ledger is incomplete at item 2003", failed.stderr)

    def phase_fixture(self, path, items):
        roadmap, ledger = self.root / (path + ".md"), self.root / (path + ".tsv")
        subjects = {item: f"feat(roadmap): phase fixture {item}" for item in items}
        revisions = {item: self.commit(subject) for item, subject in subjects.items()}
        roadmap.write_text("".join(
            f"| {item} | `{subject}` | Check phase. |\n" for item, subject in subjects.items()
        ), encoding="utf-8")
        ledger.write_text("item\trevision\tstatus\tchecks\tsubject\n" + "".join(
            f"{item}\t{revisions[item]}\tverified\tpassed\t{subject}\n" for item, subject in subjects.items()
        ), encoding="utf-8")
        return roadmap, ledger, revisions

    def test_two_phase_summary_reports_bases_counts_and_final_tip(self):
        first_plan, first_ledger, first = self.phase_fixture("phase-one", range(2001, 2005))
        second_plan, second_ledger, second = self.phase_fixture("phase-two", range(2005, 2009))
        result = roadmap_audit.audit_two_phases(
            self.root, first_plan, first_ledger, self.base, second_plan, second_ledger,
        )
        self.assertEqual([phase["verified_count"] for phase in result["phases"]], [4, 4])
        self.assertEqual([phase["base"] for phase in result["phases"]], [self.base, first[2004]])
        self.assertEqual(result["final_tip"], second[2008])

    def test_later_incomplete_phase_keeps_first_phase_evidence(self):
        first_plan, first_ledger, first = self.phase_fixture("phase-one", range(2001, 2005))
        second_plan, second_ledger, _ = self.phase_fixture("phase-two", range(2005, 2009))
        lines = second_ledger.read_text(encoding="utf-8").splitlines(keepends=True)
        second_ledger.write_text("".join(lines[:-1]), encoding="utf-8")
        command = [sys.executable, str(SCRIPT), "audit-phases", "--repo", str(self.root),
                   "--first-plan", str(first_plan), "--first-ledger", str(first_ledger), "--base", self.base,
                   "--second-plan", str(second_plan), "--second-ledger", str(second_ledger)]
        process = subprocess.run(command, capture_output=True, text=True)
        self.assertNotEqual(process.returncode, 0)
        result = json.loads(process.stdout)
        self.assertFalse(result["verified"])
        self.assertIn("incomplete at item 2008", result["error"])
        self.assertEqual(result["phases"][0]["verified_count"], 4)
        self.assertEqual(result["final_tip"], first[2004])

    def test_replays_two_adjacent_phases_after_a_receipt_is_lost(self):
        self.receipts([2001, 2002, 2003])
        second_plan, second_ledger, second = self.phase_fixture("phase-two", range(2004, 2007))
        header, fourth, _lost, sixth = second_ledger.read_text(encoding="utf-8").splitlines(keepends=True)
        second_ledger.write_text(header + fourth, encoding="utf-8")

        incomplete = roadmap_audit.audit_two_phases(
            self.root, self.plan, self.ledger, self.base, second_plan, second_ledger,
        )
        self.assertFalse(incomplete["verified"])
        self.assertEqual(incomplete["final_tip"], self.revisions[2003])
        self.assertIn("incomplete at item 2005", incomplete["error"])

        evidence = self.root / "verification-2005.json"
        evidence.write_text(json.dumps({
            "item": 2005, "revision": second[2005], "status": "verified",
            "checks": "phase two check passed", "paths": [],
        }), encoding="utf-8")
        (self.root / "etchline-roadmap-2005.log").write_text(
            "test result: ok. 1 passed; 0 failed; 0 ignored;\n", encoding="utf-8"
        )
        recovered = roadmap_audit.recover_append(
            self.root, second_plan, second_ledger, self.revisions[2003],
            self.root, evidence, second[2004], second[2005],
        )
        self.assertEqual(recovered["item"], "2005")
        with second_ledger.open("a", encoding="utf-8") as ledger:
            ledger.write(sixth)
        result = roadmap_audit.audit_two_phases(
            self.root, self.plan, self.ledger, self.base, second_plan, second_ledger,
        )
        self.assertTrue(result["verified"])
        self.assertEqual(result["final_tip"], second[2006])
        all_rows = roadmap_audit.read_ledger(self.ledger) + roadmap_audit.read_ledger(second_ledger)
        self.assertEqual(len({row["item"] for row in all_rows}), 6)
        self.assertEqual(len({row["revision"] for row in all_rows}), 6)
