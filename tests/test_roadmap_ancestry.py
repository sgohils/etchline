import importlib.util
from pathlib import Path
import subprocess
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "roadmap-audit.py"
SPEC = importlib.util.spec_from_file_location("roadmap_audit", SCRIPT)
roadmap_audit = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(roadmap_audit)
SUBJECT = "feat(qualification): audit roadmap order against Git ancestry"
NEXT_SUBJECT = "feat(qualification): export a portable roadmap audit index"


def git(repo, *args):
    return subprocess.check_output(["git", "-C", str(repo), *args], text=True).strip()


class AncestryTests(unittest.TestCase):
    def setup_case(self):
        temp = tempfile.TemporaryDirectory()
        root = Path(temp.name)
        repo = root / "repo"
        repo.mkdir()
        git(repo, "init", "-q")
        git(repo, "config", "user.email", "audit@example.invalid")
        git(repo, "config", "user.name", "Audit Fixture")
        def commit(name):
            (repo / "tracked").write_text(name + "\n", encoding="utf-8")
            git(repo, "add", "tracked")
            git(repo, "commit", "-qm", name)
            return git(repo, "rev-parse", "HEAD")
        base = commit("base")
        first = commit("one")
        fix = commit("unrelated fix")
        second = commit("two")
        roadmap = root / "roadmap.md"
        roadmap.write_text(
            f"| 1998 | `{SUBJECT}` | Detect a swapped pair of commits and allow unrelated fixes between consecutive items. |\n"
            "| 1999 | `feat(qualification): export a portable roadmap audit index` | Move the index and receipts to a fresh directory. Verify all links and detect a removed receipt. |\n",
            encoding="utf-8")
        ledger = root / "ledger.tsv"
        return temp, repo, roadmap, ledger, base, first, fix, second

    def ledger(self, path, revisions):
        path.write_text("item\trevision\tstatus\tchecks\tsubject\n" + "".join(
            f"{item}\t{revision}\tverified\tpassed\t{subject}\n"
            for item, revision, subject in zip((1998, 1999), revisions, (SUBJECT, NEXT_SUBJECT))), encoding="utf-8")

    def test_allows_unrelated_intervening_commit(self):
        temp, repo, roadmap, ledger, base, first, fix, second = self.setup_case()
        self.addCleanup(temp.cleanup)
        self.ledger(ledger, [first, second])
        self.assertEqual(len(roadmap_audit.audit(repo, roadmap, ledger, base)), 2)

    def test_rejects_swapped_commits(self):
        temp, repo, roadmap, ledger, base, first, fix, second = self.setup_case()
        self.addCleanup(temp.cleanup)
        self.ledger(ledger, [second, first])
        with self.assertRaisesRegex(ValueError, "not after the previous receipt"):
            roadmap_audit.audit(repo, roadmap, ledger, base)


if __name__ == "__main__":
    unittest.main()
