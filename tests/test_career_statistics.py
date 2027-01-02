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

    def test_private_weapon_names_follow_slot_and_inventory_identity(self):
        rows = {"Example_Weapons": {"MagWeaponStatsInfo0": {"WeaponId": "synthetic"},
                                    "MagWeaponStatsInfo1": {"WeaponId": "unbound"}}}
        items = {"FactionItemList1:7": {"name": "Synthetic"}}
        result = projector["weapon_labels"](rows, items, ["EXAMPLE TEST "], ["a", "b", "c", "d"])
        self.assertEqual(result[0]["item"], 1081)
        self.assertEqual(result[1]["names"][2], "EXAMPLE TEST 1 c")
        self.assertIsNone(result[1]["item"])
        with self.assertRaises(ValueError):
            projector["weapon_labels"](rows, {**items, "FactionItemList2:7": {"name": "Synthetic"}},
                                       ["EXAMPLE TEST "], ["a"])
