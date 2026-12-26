import importlib.util
from pathlib import Path
import json
import sys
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
        first = commit(SUBJECT)
        fix = commit("unrelated fix")
        second = commit(NEXT_SUBJECT)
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

    def test_rejects_a_receipt_on_an_unselected_branch(self):
        temp, repo, roadmap, ledger, base, first, _, second = self.setup_case()
        self.addCleanup(temp.cleanup)
        self.ledger(ledger, [first, second])
        git(repo, "checkout", "-qb", "other", first)
        git(repo, "commit", "--allow-empty", "-qm", "chore(test): advance the other branch")
        selected_tip = git(repo, "rev-parse", "HEAD")
        with self.assertRaisesRegex(ValueError, "item 1999 commit .* is outside selected tip"):
            roadmap_audit.audit(repo, roadmap, ledger, base, selected_tip)
        self.assertEqual(len(roadmap_audit.audit(repo, roadmap, ledger, base, second)), 2)

    def test_rejects_swapped_commits(self):
        temp, repo, roadmap, ledger, base, first, fix, second = self.setup_case()
        self.addCleanup(temp.cleanup)
        self.ledger(ledger, [second, first])
        for path in (roadmap, ledger):
            data = path.read_text(encoding="utf-8")
            swapped = data.replace(SUBJECT, "<first>").replace(NEXT_SUBJECT, SUBJECT).replace("<first>", NEXT_SUBJECT)
            path.write_text(swapped, encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "not after the previous receipt"):
            roadmap_audit.audit(repo, roadmap, ledger, base)

class AdjacentPhaseTests(unittest.TestCase):
    def test_preceding_final_receipt_controls_the_cli_base(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            git(root, "init", "-q")
            git(root, "config", "user.email", "audit@example.invalid")
            git(root, "config", "user.name", "Audit Fixture")

            def commit(subject):
                git(root, "commit", "--allow-empty", "-qm", subject)
                return git(root, "rev-parse", "HEAD")

            base = commit("docs(release): qualify the previous roadmap")
            first_subject = "docs(roadmap): publish the follow-on plan"
            first = commit(first_subject)
            header = "item\trevision\tstatus\tchecks\tsubject\n"
            plan = root / "roadmap.md"
            plan.write_text(f"| 2001 | `{first_subject}` | Check a valid roadmap. |\n", encoding="utf-8")
            previous = root / "previous.tsv"
            current = root / "current.tsv"
            previous.write_text(
                header + f"2000\t{base}\tverified\tdocs passed\tdocs(release): qualify the previous roadmap\n",
                encoding="utf-8",
            )
            current.write_text(
                header + f"2001\t{first}\tverified\tplan passed\t{first_subject}\n",
                encoding="utf-8",
            )
            command = [sys.executable, str(SCRIPT), "audit", "--repo", str(root),
                       "--roadmap", str(plan), "--ledger", str(current), "--previous-ledger", str(previous)]
            completed = subprocess.run(command, capture_output=True, text=True, check=True)
            self.assertEqual(json.loads(completed.stdout), {"verified": True, "receipts": 1})
            previous.write_text(previous.read_text(encoding="utf-8").replace(base, first), encoding="utf-8")
            denied = subprocess.run(command, capture_output=True, text=True)
            self.assertNotEqual(denied.returncode, 0)
            self.assertIn("not after the previous receipt", denied.stderr)


if __name__ == "__main__":
    unittest.main()
