import importlib.util
from pathlib import Path
import subprocess
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "roadmap-audit.py"
SPEC = importlib.util.spec_from_file_location("roadmap_audit", SCRIPT)
roadmap_audit = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(roadmap_audit)


def git(repo, *args):
    return subprocess.check_output(["git", "-C", str(repo), *args], text=True).strip()


class ReceiptValidationTests(unittest.TestCase):
    def fixture(self):
        temp = tempfile.TemporaryDirectory()
        root = Path(temp.name)
        repo = root / "repo"
        repo.mkdir()
        git(repo, "init", "-q")
        git(repo, "config", "user.email", "audit@example.invalid")
        git(repo, "config", "user.name", "Audit Fixture")
        git(repo, "commit", "--allow-empty", "-qm", "chore(test): base")
        base = git(repo, "rev-parse", "HEAD")
        (repo / "tracked").write_text("one\n", encoding="utf-8")
        git(repo, "add", "tracked")
        git(repo, "commit", "-qm", "feat(qualification): import per-item verification receipts")
        revision = git(repo, "rev-parse", "HEAD")
        roadmap = root / "roadmap.md"
        roadmap.write_text("| 1997 | `feat(qualification): import per-item verification receipts` | Reject duplicate IDs, missing check results and unknown revisions in a sample ledger. |\n", encoding="utf-8")
        ledger = root / "ledger.tsv"
        return temp, repo, roadmap, ledger, base, revision

    def write_ledger(self, path, revision, rows):
        path.write_text("item\trevision\tstatus\tchecks\tsubject\n" + "".join(
            f"{item}\t{rev}\t{status}\t{checks}\tfeat(qualification): import per-item verification receipts\n"
            for item, rev, status, checks in rows), encoding="utf-8")

    def test_accepts_known_complete_receipt(self):
        temp, repo, roadmap, ledger, base, revision = self.fixture()
        self.addCleanup(temp.cleanup)
        self.write_ledger(ledger, revision, [(1997, revision, "verified", "unit test passed")])
        self.assertEqual(len(roadmap_audit.audit(repo, roadmap, ledger, base)), 1)

    def test_rejects_a_commit_with_a_different_subject(self):
        temp, repo, roadmap, ledger, base, _ = self.fixture()
        self.addCleanup(temp.cleanup)
        git(repo, "commit", "--allow-empty", "-qm", "chore(test): unrelated")
        revision = git(repo, "rev-parse", "HEAD")
        self.write_ledger(ledger, revision, [(1997, revision, "verified", "unit test passed")])
        with self.assertRaisesRegex(ValueError, "Git subject mismatch for item 1997"):
            roadmap_audit.audit(repo, roadmap, ledger, base)

    def test_rejects_duplicate_ids(self):
        temp, repo, roadmap, ledger, base, revision = self.fixture()
        self.addCleanup(temp.cleanup)
        self.write_ledger(ledger, revision, [(1997, revision, "verified", "ok"), (1997, revision, "verified", "ok")])
        with self.assertRaisesRegex(ValueError, "duplicate receipt ID"):
            roadmap_audit.audit(repo, roadmap, ledger, base)

    def test_rejects_missing_result(self):
        temp, repo, roadmap, ledger, base, revision = self.fixture()
        self.addCleanup(temp.cleanup)
        self.write_ledger(ledger, revision, [(1997, revision, "verified", "")])
        with self.assertRaisesRegex(ValueError, "missing result"):
            roadmap_audit.audit(repo, roadmap, ledger, base)

    def test_rejects_unknown_revision(self):
        temp, repo, roadmap, ledger, base, revision = self.fixture()
        self.addCleanup(temp.cleanup)
        self.write_ledger(ledger, revision, [(1997, "f" * 40, "verified", "ok")])
        with self.assertRaisesRegex(ValueError, "unknown revision"):
            roadmap_audit.audit(repo, roadmap, ledger, base)


if __name__ == "__main__":
    unittest.main()
