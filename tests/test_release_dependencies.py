import importlib.util
import json
from pathlib import Path
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "release_dependencies.py"
SPEC = importlib.util.spec_from_file_location("release_dependencies", SCRIPT)
dependencies = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(dependencies)


class ReleaseDependencyComparisonTests(unittest.TestCase):
    def test_classifies_additions_removals_and_version_changes(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            before = root / "before.json"
            after = root / "after.json"
            before.write_text(json.dumps({"runtime_graph": ["alpha v1.0.0", "beta v2.0.0"]}))
            after.write_text(json.dumps({"runtime_graph": ["alpha v1.1.0", "gamma v3.0.0"]}))
            self.assertEqual(dependencies.compare(before, after), {
                "schema_version": 1,
                "added": [{"name": "gamma", "versions": ["3.0.0"]}],
                "removed": [{"name": "beta", "versions": ["2.0.0"]}],
                "version_changes": [{"name": "alpha", "before": ["1.0.0"], "after": ["1.1.0"]}],
            })

    def test_rejects_malformed_inventory_identities(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "bad.json"
            path.write_text(json.dumps({"runtime_graph": ["alpha"]}))
            with self.assertRaisesRegex(ValueError, "invalid dependency identity"):
                dependencies.inventory(path)


if __name__ == "__main__":
    unittest.main()
