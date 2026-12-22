import importlib.util
import pathlib
import unittest


SCRIPT = pathlib.Path(__file__).parents[1] / "scripts" / "scale_corpus.py"
SPEC = importlib.util.spec_from_file_location("scale_corpus", SCRIPT)
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)


class ScaleCorpusTests(unittest.TestCase):
    def test_fixture_manifest_is_deterministic_and_uses_content_identity(self):
        first = MODULE.build_manifest()
        self.assertEqual(first, MODULE.build_manifest())
        self.assertEqual(first["format"], 1)
        self.assertEqual(len(first["fixtures"]), 6)
        for fixture in first["fixtures"]:
            self.assertEqual(len(fixture["sha256"]), 64)
            self.assertGreater(fixture["bytes"], 0)
            self.assertGreater(fixture["records"], 0)
        dense = next(item for item in first["fixtures"] if item["path"] == "fixtures/dense-render.json")
        self.assertGreater(sum(dense["operation_counts"].values()), 0)
        history = next(item for item in first["fixtures"] if item["path"] == "fixtures/dense-history-baseline.json")
        self.assertIn("storage.revision_count", history["stable_counters"])


if __name__ == "__main__":
    unittest.main()
