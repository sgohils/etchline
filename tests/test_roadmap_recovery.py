import json
from concurrent.futures import ThreadPoolExecutor
from unittest.mock import patch
from threading import Barrier
import unittest

import test_roadmap_progress as progress
from test_roadmap_progress import git, roadmap_audit


class ReceiptRecoveryTests(unittest.TestCase):
    setUp = progress.ProgressTests.setUp
    commit = progress.ProgressTests.commit
    receipts = progress.ProgressTests.receipts

    def prepare_recovery(self):
        self.receipts([2001])
        git(self.root, "checkout", "--detach", "-q", self.revisions[2002])
        self.evidence = self.root / "evidence.json"
        self.evidence.write_text(json.dumps({
            "item": 2002, "revision": self.revisions[2002], "status": "verified",
            "checks": "fixture check passed", "paths": [],
        }), encoding="utf-8")
        (self.root / "etchline-roadmap-2002.log").write_text(
            "test result: ok. 1 passed; 0 failed\n", encoding="utf-8"
        )

    def preview(self):
        return roadmap_audit.preview_recovery(
            self.root, self.plan, self.ledger, self.base, self.root, self.evidence
        )

    def test_previews_a_missing_receipt_without_changing_git_or_ledger(self):
        self.prepare_recovery()
        head = git(self.root, "rev-parse", "HEAD")
        before = self.ledger.read_bytes()
        result = self.preview()
        self.assertEqual(result["item"], "2002")
        self.assertEqual(result["revision"], head)
        self.assertEqual(result["checks"], "fixture check passed")
        self.assertEqual(git(self.root, "rev-parse", "HEAD"), head)
        self.assertEqual(self.ledger.read_bytes(), before)

    def test_refuses_a_log_with_evidence_from_another_revision(self):
        self.prepare_recovery()
        data = json.loads(self.evidence.read_text(encoding="utf-8"))
        data["revision"] = self.revisions[2003]
        self.evidence.write_text(json.dumps(data), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "verification evidence does not identify item 2002"):
            self.preview()

    def test_rejects_ambiguous_same_subject_commits_despite_one_log(self):
        self.prepare_recovery()
        duplicate = self.commit(self.subjects[2002])
        data = json.loads(self.evidence.read_text(encoding="utf-8"))
        data["revision"] = duplicate
        self.evidence.write_text(json.dumps(data), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "ambiguous recovery for item 2002"):
            self.preview()

    def test_rejects_scope_mismatches_in_otherwise_valid_evidence(self):
        self.prepare_recovery()
        data = json.loads(self.evidence.read_text(encoding="utf-8"))
        data["paths"] = ["docs/incorrect.md"]
        self.evidence.write_text(json.dumps(data), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "verification scope does not match commit for item 2002"):
            self.preview()

    def append_recovered(self):
        return roadmap_audit.recover_append(
            self.root, self.plan, self.ledger, self.base,
            self.root, self.evidence, self.revisions[2001],
        )

    def test_two_writers_using_the_same_expected_tip_append_exactly_once(self):
        self.prepare_recovery()
        before = self.ledger.read_bytes()
        ready = Barrier(2, timeout=10)

        def attempt():
            ready.wait()
            try:
                return self.append_recovered()["item"]
            except ValueError as error:
                return str(error)

        with ThreadPoolExecutor(max_workers=2) as workers:
            results = list(workers.map(lambda _: attempt(), range(2)))
        self.assertCountEqual(results, [
            "2002", "verified receipt tip changed; inspect the ledger before retrying",
        ])
        after = self.ledger.read_bytes()
        self.assertTrue(after.startswith(before))
        self.assertEqual(len(after[len(before):].splitlines()), 1)
        self.assertEqual(len(roadmap_audit.read_ledger(self.ledger)), 2)

    def test_failure_before_publish_preserves_prefix_and_removes_temp(self):
        self.prepare_recovery()
        before = self.ledger.read_bytes()
        with patch.object(roadmap_audit.os, "replace", side_effect=OSError("fixture publish failure")):
            with self.assertRaisesRegex(OSError, "fixture publish failure"):
                self.append_recovered()
        self.assertEqual(self.ledger.read_bytes(), before)
        self.assertEqual(list(self.root.glob(f".{self.ledger.name}.*")), [])
        self.assertEqual(self.append_recovered()["item"], "2002")
