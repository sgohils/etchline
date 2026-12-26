import importlib.util
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "roadmap-audit.py"
SPEC = importlib.util.spec_from_file_location("roadmap_audit", SCRIPT)
roadmap_audit = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(roadmap_audit)
SUBJECT = "feat(qualification): export a portable roadmap audit index"


def git(repo, *args):
    return subprocess.check_output(["git", "-C", str(repo), *args], text=True).strip()


class PortableIndexTests(unittest.TestCase):
    def fixture(self):
        temp = tempfile.TemporaryDirectory()
        root = Path(temp.name)
        repo = root / "repo"
        repo.mkdir()
        git(repo, "init", "-q")
        git(repo, "config", "user.email", "audit@example.invalid")
        git(repo, "config", "user.name", "Audit Fixture")
        def commit(value):
            (repo / "file").write_text(value + "\n", encoding="utf-8")
            git(repo, "add", "file")
            git(repo, "commit", "-qm", value)
            return git(repo, "rev-parse", "HEAD")
        base = commit("base")
        revision = commit(SUBJECT)
        roadmap = root / "roadmap.md"
        roadmap.write_text(f"| 1999 | `{SUBJECT}` | Move the index and receipts to a fresh directory. Verify all links and detect a removed receipt. |\n", encoding="utf-8")
        ledger = root / "ledger.tsv"
        ledger.write_text("item\trevision\tstatus\tchecks\tsubject\n" +
                          f"1999\t{revision}\tverified\tportable index check passed\t{SUBJECT}\n", encoding="utf-8")
        return temp, root, repo, roadmap, ledger, base

    def test_index_rechecks_after_relocation(self):
        temp, root, repo, roadmap, ledger, base = self.fixture()
        self.addCleanup(temp.cleanup)
        original = root / "exported"
        roadmap_audit.export_index(repo, roadmap, ledger, base, original)
        moved = root / "fresh" / "renamed-audit"
        moved.parent.mkdir()
        shutil.move(original, moved)
        self.assertEqual(roadmap_audit.verify_index(moved / "index.json"), {"verified": True, "receipts": 1})
        index = json.loads((moved / "index.json").read_text(encoding="utf-8"))
        self.assertFalse(Path(index["receipts"][0]["path"]).is_absolute())

    def test_reports_an_unsupported_index_version(self):
        temp, root, repo, roadmap, ledger, base = self.fixture()
        self.addCleanup(temp.cleanup)
        exported = root / "exported"
        roadmap_audit.export_index(repo, roadmap, ledger, base, exported)
        path = exported / "index.json"
        record = json.loads(path.read_text(encoding="utf-8"))
        record["schema_version"] = 999
        path.write_text(json.dumps(record), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "unsupported roadmap index schema version 999"):
            roadmap_audit.verify_index(path)

    def test_checksum_mismatch_identifies_the_affected_item_and_path(self):
        temp, root, repo, roadmap, ledger, base = self.fixture()
        self.addCleanup(temp.cleanup)
        exported = root / "exported"
        roadmap_audit.export_index(repo, roadmap, ledger, base, exported)
        relative = "receipts/item-1999.json"
        receipt = exported / relative
        payload = json.loads(receipt.read_text(encoding="utf-8"))
        payload["checks"] = "different verification outcome"
        receipt.write_text(json.dumps(payload), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, f"receipt checksum mismatch for item 1999 at {relative}"):
            roadmap_audit.verify_index(exported / "index.json")

    def test_archived_plan_and_receipts_relocate_and_recheck_the_prefix(self):
        temp, root, repo, roadmap, ledger, base = self.fixture()
        self.addCleanup(temp.cleanup)
        with roadmap.open("a", encoding="utf-8") as stream:
            stream.write("| 2000 | `docs(release): record remaining decisions` | Record the choices. |\n")
        original = root / "exported"
        roadmap_audit.export_index(repo, roadmap, ledger, base, original)
        relocated = root / "relocated"
        shutil.move(original, relocated)
        index_file = relocated / "index.json"
        self.assertEqual(roadmap_audit.verify_index(index_file), {"verified": True, "receipts": 1})
        self.assertEqual((relocated / "roadmap.md").read_bytes(), roadmap.read_bytes())

        index = json.loads(index_file.read_text(encoding="utf-8"))
        wrong_plan = b"| 1998 | `docs(release): describe prior evidence` | Record evidence. |\n"
        (relocated / "roadmap.md").write_bytes(wrong_plan)
        index["plan"]["sha256"] = hashlib.sha256(wrong_plan).hexdigest()
        index_file.write_text(json.dumps(index), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "archived roadmap plan does not match"):
            roadmap_audit.verify_index(index_file)

    def test_nested_log_relative_path_survives_relocation(self):
        temp, root, repo, roadmap, ledger, base = self.fixture()
        self.addCleanup(temp.cleanup)
        logs = root / "local logs"
        logs.mkdir()
        content = b"test result: ok. 1 passed; 0 failed\n"
        (logs / "etchline-roadmap-1999.log").write_bytes(content)
        original = root / "exported"
        roadmap_audit.export_index(repo, roadmap, ledger, base, original, logs=logs)
        relocated = root / "another location"
        shutil.move(original, relocated)
        path = relocated / "index.json"
        record = json.loads(path.read_text(encoding="utf-8"))["receipts"][0]["log"]
        nested = "checks/item-1999/etchline-roadmap-1999.log"
        self.assertEqual(record["path"], nested)
        self.assertEqual((relocated / nested).read_bytes(), content)
        self.assertTrue(roadmap_audit.verify_index(path)["verified"])
        (relocated / nested).unlink()
        with self.assertRaisesRegex(ValueError, "verification log is missing for item 1999"):
            roadmap_audit.verify_index(path)

    def test_identical_histories_export_the_same_bytes_across_checkout_roots(self):
        temp, root, repo, roadmap, ledger, base = self.fixture()
        self.addCleanup(temp.cleanup)
        moved_repo = root / "second checkout"
        shutil.copytree(repo, moved_repo)
        destinations = [root / "first result", root / "second result"]
        for checkout, destination in zip((repo, moved_repo), destinations, strict=True):
            roadmap_audit.export_index(checkout, roadmap, ledger, base, destination)
            self.assertTrue(roadmap_audit.verify_index(destination / "index.json")["verified"])

        def contents(directory):
            return {path.relative_to(directory): path.read_bytes()
                    for path in directory.rglob("*") if path.is_file()}

        first, second = (contents(directory) for directory in destinations)
        self.assertEqual(first, second)
        self.assertTrue(all(str(root).encode("utf-8") not in payload for payload in first.values()))

    def test_rejects_removed_receipt_after_relocation(self):
        temp, root, repo, roadmap, ledger, base = self.fixture()
        self.addCleanup(temp.cleanup)
        exported = root / "exported"
        roadmap_audit.export_index(repo, roadmap, ledger, base, exported)
        shutil.rmtree(exported / "receipts")
        with self.assertRaisesRegex(ValueError, "receipt is missing"):
            roadmap_audit.verify_index(exported / "index.json")


if __name__ == "__main__":
    unittest.main()
