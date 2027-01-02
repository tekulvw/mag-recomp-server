import runpy
import unittest
from pathlib import Path

projector = runpy.run_path(str(Path(__file__).parents[1] / "tools/extraction/project-v212-career-statistics.py"))


class CareerStatistics(unittest.TestCase):
    def test_no_helper_or_positional_ids(self):
        rows = [{"Stat": "A", "SVO": "one"}, {"Stat": "B"}, {"Stat": "helper", "SVO": "two"}]
        self.assertEqual(projector["project"]({"A": 22, "B": 23}, rows), b'{"22":"one"}')
        with self.assertRaises(ValueError):
            projector["project"]({"A": 22}, rows + rows)

    def test_wrong_input_is_rejected(self):
        with self.assertRaises(ValueError):
            projector["read"](Path(__file__), projector["ELF"])
