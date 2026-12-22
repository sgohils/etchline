import importlib.util
import unittest
from pathlib import Path


SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "scale_benchmark.py"
SPEC = importlib.util.spec_from_file_location("scale_benchmark", SCRIPT)
benchmark = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(benchmark)


class ScaleBenchmarkEnvelopeTests(unittest.TestCase):
    def test_counters_within_envelope_have_no_regressions(self):
        envelope = {"schema_version": 1, "input_sha256": "fixture", "maximum": {"svg.bytes": 100}}
        self.assertEqual(benchmark.compare_envelope({"svg.bytes": 100}, envelope, "fixture"), [])

    def test_counter_growth_is_reported_with_a_numeric_delta(self):
        envelope = {"schema_version": 1, "input_sha256": "fixture", "maximum": {"svg.bytes": 100}}
        self.assertEqual(
            benchmark.compare_envelope({"svg.bytes": 125}, envelope, "fixture"),
            [{"counter": "svg.bytes", "limit": 100, "actual": 125, "delta": 25}],
        )

    def test_envelope_rejects_different_fixture_identity(self):
        envelope = {"schema_version": 1, "input_sha256": "old", "maximum": {}}
        with self.assertRaisesRegex(ValueError, "fixture identity"):
            benchmark.compare_envelope({}, envelope, "new")


if __name__ == "__main__":
    unittest.main()
