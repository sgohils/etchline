import importlib.util
import json
from pathlib import Path
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "release_budgets.py"
SPEC = importlib.util.spec_from_file_location("release_budgets", SCRIPT)
budgets = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(budgets)


class ReleaseBudgetTests(unittest.TestCase):
    def test_reports_independent_size_and_memory_measurements(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            development = root / "etchline"
            development.write_bytes(b"development build")
            size = root / "size.json"
            size.write_text(json.dumps({"current_bytes": 8}))
            memory = root / "memory.json"
            memory.write_text(json.dumps({"peak_rss_kib": 4096}))
            result = budgets.collect(development, size, memory)
            self.assertEqual(result["build_modes"]["development"]["binary_bytes"], len(b"development build"))
            self.assertEqual(result["build_modes"]["stripped"]["binary_bytes"], 8)
            self.assertEqual(result["size_delta_bytes"], 8 - len(b"development build"))
            self.assertEqual(result["dense_export_memory"]["peak_rss_kib"], 4096)

    def test_preserves_a_platform_memory_skip_reason(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            binary = root / "etchline"
            binary.write_bytes(b"dev")
            size = root / "size.json"
            size.write_text(json.dumps({"current_bytes": 20}))
            memory = root / "memory.json"
            memory.write_text(json.dumps({"skip_reason": "native measurement is configured on Linux"}))
            result = budgets.collect(binary, size, memory)
            self.assertIsNone(result["dense_export_memory"]["peak_rss_kib"])
            self.assertIn("Linux", result["dense_export_memory"]["skip_reason"])


if __name__ == "__main__":
    unittest.main()
