import importlib.util
from pathlib import Path
import subprocess
import unittest
from unittest.mock import patch


SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "release_reader_matrix.py"
SPEC = importlib.util.spec_from_file_location("release_reader_matrix", SCRIPT)
matrix = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(matrix)


class ReleaseReaderMatrixTests(unittest.TestCase):
    def test_runs_native_cli_and_records_unavailable_external_prerequisites(self):
        completed = subprocess.CompletedProcess([], 0, stdout="etchline 0.4.0\n", stderr="")
        with patch.object(matrix.subprocess, "run", return_value=completed) as run, \
             patch.object(matrix.shutil, "which", return_value=None):
            result = matrix.collect(Path("/candidate/etchline"))
        self.assertEqual([item["status"] for item in result["native_client"]], ["passed", "passed"])
        self.assertEqual(len(result["external_readers"]), 3)
        self.assertTrue(all(item["status"] == "not_run" for item in result["external_readers"]))
        self.assertEqual(len(result["unsatisfied_prerequisites"]), 3)
        self.assertEqual(run.call_count, 2)

    def test_available_reader_is_reported_as_not_run_without_candidate_fixture(self):
        completed = subprocess.CompletedProcess([], 0, stdout="etchline\n", stderr="")
        with patch.object(matrix.subprocess, "run", return_value=completed), \
             patch.object(matrix.shutil, "which", side_effect=lambda name: "/tools/kicad-cli" if name == "kicad-cli" else None):
            result = matrix.collect(Path("/candidate/etchline"))
        kicad = next(item for item in result["external_readers"] if item["reader"] == "kicad-cli")
        self.assertEqual(kicad["status"], "not_run")
        self.assertIn("fixture replay", kicad["reason"])


if __name__ == "__main__":
    unittest.main()
