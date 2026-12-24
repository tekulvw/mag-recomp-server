import copy
from pathlib import Path
import runpy
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / "tools/navmesh/prepare.py"
SHA = "a" * 64


def world():
    region = {"min": [-1, -2, -1], "max": [19, 7, 12], "ground_verified": True,
              "obstacles_verified": True, "provenance": ["synthetic"]}
    return {"format": "mag_collision_world", "schema_version": 1, "coordinate_space": "world",
            "metadata": {"map_name": "synthetic", "physics_regions": [region]},
            "instances": [{"id": "terrain:synthetic",
                           "vertices_xyz": [[0, 2, 0], [0, 2, 11], [18, 2, 0]],
                           "triangles": [[0, 1, 2]]}]}


def placed():
    def quad(y):
        return {"vertices_xyz": [[1, y, 1], [1, y, 3], [3, y, 1]], "triangles": [[0, 1, 2]]}
    return {"format": "mag_placed_structures_v1", "map_name": "synthetic", "world_sha256": SHA,
            "structures": [{"label": "objective-3-0-0", **quad(4)},
                           {"label": "objective-3-0-1", **quad(5)},
                           {"label": "objective-4-0-0", **quad(6)}]}


class NavmeshPlacedFloorTests(unittest.TestCase):
    def setUp(self):
        self.prepare = runpy.run_path(str(SCRIPT))["prepare"]

    def test_named_structures_follow_the_static_geometry(self):
        plain, _ = self.prepare(world(), SHA)
        self.assertNotIn("placed_floors", plain)
        source = placed()
        value, report = self.prepare(world(), SHA, placed=source,
                                     floors=["objective-3-0-1", "objective-3-0-0"])
        self.assertEqual(source, placed())
        self.assertEqual(value["triangles"], [[0, 1, 2], [3, 4, 5], [6, 7, 8]])
        self.assertEqual([v[1] for v in value["vertices"][3:]], [4, 4, 4, 5, 5, 5])
        self.assertEqual(value["placed_floors"],
                         {"structures": ["objective-3-0-0", "objective-3-0-1"], "triangles": 2})
        self.assertEqual(value["world_sha256"], SHA)
        self.assertNotEqual(value["geometry_sha256"], plain["geometry_sha256"])
        self.assertEqual(report["placed_floors"], value["placed_floors"])

    def test_a_snapshot_of_another_world_or_an_absent_structure_is_refused(self):
        for key, other in (("map_name", "elsewhere"), ("world_sha256", "b" * 64), ("format", "other")):
            source = placed()
            source[key] = other
            with self.assertRaisesRegex(ValueError, "placed structures"):
                self.prepare(world(), SHA, placed=source, floors=["objective-3-0-0"])
        with self.assertRaisesRegex(ValueError, "objective-9-0-0"):
            self.prepare(world(), SHA, placed=placed(), floors=["objective-3-0-0", "objective-9-0-0"])
        with self.assertRaisesRegex(ValueError, "floor structure"):
            self.prepare(world(), SHA, placed=placed(), floors=[])
        with self.assertRaisesRegex(ValueError, "runtime meshes only"):
            self.prepare(world(), SHA, reference=True, placed=placed(), floors=["objective-3-0-0"])
        broken = copy.deepcopy(placed())
        broken["structures"][0]["triangles"] = [[0, 1, 9]]
        with self.assertRaisesRegex(ValueError, "triangle index"):
            self.prepare(world(), SHA, placed=broken, floors=["objective-3-0-0"])

    def test_a_placed_triangle_that_collapses_in_f32_is_dropped_and_counted(self):
        source = placed()
        row = source["structures"][0]
        row["vertices_xyz"].append([1 + 1e-9, 4, 1])
        row["triangles"].append([0, 3, 1])
        value, report = self.prepare(world(), SHA, placed=source, floors=["objective-3-0-0"])
        self.assertEqual(value["triangles"], [[0, 1, 2], [3, 4, 5]])
        self.assertEqual(value["placed_floors"]["triangles"], 1)
        self.assertEqual(report["placed_floor_triangles_dropped"], 1)
        row["triangles"] = [[0, 3, 1]]
        with self.assertRaisesRegex(ValueError, "objective-3-0-0"):
            self.prepare(world(), SHA, placed=source, floors=["objective-3-0-0"])
        static = world()
        static["instances"][0]["triangles"].append([0, 0, 1])
        with self.assertRaisesRegex(ValueError, "zero-area"):
            self.prepare(static, SHA)


if __name__ == "__main__":
    unittest.main()
