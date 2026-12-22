import importlib.util
import pathlib
import unittest


SCRIPT = pathlib.Path(__file__).parents[1] / "scripts" / "compare-outline-reports.py"
SPEC = importlib.util.spec_from_file_location("compare_outline_reports", SCRIPT)
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)


class OutlineComparisonTests(unittest.TestCase):
    def test_reports_localized_physical_difference_with_source_object(self):
        source = {"preview": {"objects": [{"kind": "board", "bounds_um":
                                             {"min": [0, 0], "max": [40000, 25000]}}]}}
        converted = {"preview": {"objects": [{"kind": "board", "bounds_um":
                                                {"min": [0, 0], "max": [40100, 25000]}}]}}
        self.assertEqual(MODULE.compare(source, converted), {
            "matches": False,
            "differences": [{"source_object": "board:outline", "axis": "x",
                             "edge": "max", "source_um": 40000,
                             "converted_um": 40100, "delta_um": 100}],
        })


if __name__ == "__main__":
    unittest.main()
