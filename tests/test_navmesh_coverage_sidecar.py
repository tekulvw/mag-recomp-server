"""Synthetic checks for collision coverage sidecars and whole-map preparation."""
import copy
import hashlib
import json
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]
PREPARE = ROOT / "tools/navmesh/prepare.py"
MAKE = ROOT / "tools/navmesh/make-coverage-sidecar.py"
SHA = "a" * 64


def world(side=18):
    return {"format": "mag_collision_world", "schema_version": 1, "coordinate_space": "world",
            "metadata": {"map_name": "synthetic", "build": "synthetic", "coverage": "provisional",
                         "provenance": ["synthetic"], "unknowns": [], "physics_regions": []},
            "instances": [{"id": "floor", "vertices_xyz": [[0, 2, 0], [0, 2, side], [side, 2, 0]],
                           "triangles": [[0, 1, 2]]}]}


def region(minimum, maximum):
    return {"min": minimum, "max": maximum, "ground_verified": True, "obstacles_verified": True,
            "provenance": ["synthetic assertion"]}


def sidecar(world_sha256=SHA, regions=None):
    return {"format": "mag_collision_coverage_v1", "map_name": "synthetic", "world_sha256": world_sha256,
            "basis": "operator_assertion", "provenance": ["synthetic"],
            "physics_regions": regions or [region([-1, -1, -1], [19, 6, 19])]}


class CoverageSidecarTests(unittest.TestCase):
    def setUp(self):
        self.tools = runpy.run_path(str(PREPARE))

    def test_sidecar_validation_binds_world_hash_and_map(self):
        validate = self.tools["validate_coverage_sidecar"]
        self.assertEqual(validate(sidecar(), SHA, "synthetic"), sidecar()["physics_regions"])
        with self.assertRaisesRegex(ValueError, "world mismatch"):
            validate(sidecar(), "b" * 64, "synthetic")
        with self.assertRaisesRegex(ValueError, "world mismatch"):
            validate(sidecar(), SHA, "elsewhere")
        bad_region = region([5, 0, 0], [1, 1, 1])
        far = region([0, 0, 0], [1, 1, 200_000])
        for key, value in [("format", "mag_collision_coverage_v2"), ("basis", "guess"),
                           ("provenance", []), ("physics_regions", []),
                           ("physics_regions", [bad_region]), ("physics_regions", [far]),
                           ("physics_regions", [dict(region([0, 0, 0], [1, 1, 1]), extra=1)]),
                           ("world_sha256", "A" * 64), ("unknown", True)]:
            invalid = sidecar()
            invalid[key] = value
            with self.assertRaisesRegex(ValueError, "invalid collision coverage sidecar", msg=key):
                validate(invalid, SHA, "synthetic")

    def test_prepare_unions_sidecar_regions_with_the_world_regions(self):
        prepare = self.tools["prepare"]
        source = world()
        with self.assertRaisesRegex(ValueError, "no verified static coverage"):
            prepare(source, SHA)
        unchanged = copy.deepcopy(source)
        value, report = prepare(source, SHA, coverage=sidecar())
        self.assertEqual(source, unchanged)
        self.assertEqual(value["physics_regions"], sidecar()["physics_regions"])
        self.assertEqual(value["bounds"], {"min": [-1, -1, -1], "max": [19, 6, 19]})
        self.assertEqual(report["coverage_sidecar_regions"], 1)
        self.assertEqual(report["runtime_layout"], "tiled_256")
        own = region([100, 0, 100], [110, 5, 110])
        source["metadata"]["physics_regions"] = [own]
        value, _ = prepare(source, SHA, coverage=sidecar())
        self.assertEqual(value["physics_regions"], [own] + sidecar()["physics_regions"])
        self.assertEqual(value["bounds"], {"min": [100, 0, 100], "max": [110, 5, 110]})
        with self.assertRaisesRegex(ValueError, "world mismatch"):
            prepare(world(), SHA, coverage=sidecar("b" * 64))
        with self.assertRaisesRegex(ValueError, "never claims coverage"):
            prepare(world(), SHA, reference=True, coverage=sidecar())

    def test_prepare_reports_the_runtime_grid_layout_and_refuses_over_512_tiles(self):
        prepare, grid_tiles = self.tools["prepare"], self.tools["grid_tiles"]
        self.assertEqual(grid_tiles({"min": [0, 0, 0], "max": [819.2, 1, 819.2]}), 256)
        self.assertEqual(grid_tiles({"min": [0, 0, 0], "max": [870, 1, 870]}), 289)
        wide = sidecar(regions=[region([0, -3, 0], [870, 3, 870])])
        _, report = prepare(world(870), SHA, coverage=wide)
        self.assertEqual((report["runtime_grid_tiles"], report["runtime_layout"]), (289, "wide_512"))
        too_wide = sidecar(regions=[region([0, -3, 0], [1200, 3, 1200])])
        with self.assertRaisesRegex(ValueError, "512-tile"):
            prepare(world(870), SHA, coverage=too_wide)


class CharacterMovementLayerTests(unittest.TestCase):
    def setUp(self):
        self.tools = runpy.run_path(str(PREPARE))

    @staticmethod
    def layered_world():
        source = world()
        floor = source["instances"][0]
        floor["collision"] = {"filter_info": 9, "convex_radius": 0.0}
        source["instances"].append({"id": "vehicle-blocker", "vertices_xyz": [[9, 2, 0], [9, 6, 0], [9, 2, 9]],
                                    "triangles": [[0, 1, 2]], "collision": {"filter_info": 0x10000 | 11}})
        source["instances"].append({"id": "unlabelled", "vertices_xyz": [[4, 2, 0], [4, 6, 0], [4, 2, 9]],
                                    "triangles": [[0, 1, 2]]})
        return source

    def test_rows_choose_which_static_layers_stay_in_the_bake(self):
        prepare, rows_of = self.tools["prepare"], self.tools["find_filter_rows"]
        rows = [0] * 32
        rows[1] = (1 << 9) | (1 << 29)
        self.assertEqual(rows_of({"setup": {"filter_rows": rows}}), rows)
        self.assertEqual(rows_of(rows), rows)
        self.assertIsNone(rows_of({"filter_rows": [1, 2]}))
        plain, plain_report = prepare(self.layered_world(), SHA, coverage=sidecar())
        self.assertNotIn("character_movement_layers", plain)
        self.assertNotIn("excluded_by_layer", plain_report)
        self.assertEqual(plain_report["triangles"], 3)
        value, report = prepare(self.layered_world(), SHA, coverage=sidecar(), movement_layers=rows[1])
        self.assertEqual(value["character_movement_layers"], rows[1])
        self.assertEqual(report["triangles"], 2)
        self.assertEqual(report["excluded_by_layer"], {"11": {"instances": 1, "triangles": 1}})
        self.assertNotEqual(value["geometry_sha256"], plain["geometry_sha256"])
        with self.assertRaisesRegex(ValueError, "invalid character movement layers"):
            prepare(self.layered_world(), SHA, reference=True, movement_layers=rows[1])


class MakeCoverageSidecarTests(unittest.TestCase):
    def run_tool(self, *args):
        return subprocess.run([sys.executable, "-I", str(MAKE), *map(str, args)],
                              capture_output=True, text=True, check=False)

    def test_whole_world_sidecar_requires_an_assertion_and_the_exact_world(self):
        with tempfile.TemporaryDirectory() as directory:
            directory = Path(directory)
            source = directory / "world.json"
            source.write_text(json.dumps(world()))
            digest = hashlib.sha256(source.read_bytes()).hexdigest()
            output = directory / "coverage.json"
            missing = self.run_tool("--world", source, "--expected-world-sha256", digest,
                                    "--output", output, "--whole-world")
            self.assertNotEqual(missing.returncode, 0)
            self.assertIn("--operator-assertion", missing.stderr)
            wrong = self.run_tool("--world", source, "--expected-world-sha256", "b" * 64, "--output", output,
                                  "--whole-world", "--operator-assertion", "synthetic")
            self.assertNotEqual(wrong.returncode, 0)
            self.assertIn("world source hash mismatch", wrong.stderr)
            self.assertFalse(output.exists())
            made = self.run_tool("--world", source, "--expected-world-sha256", digest, "--output", output,
                                 "--whole-world", "--operator-assertion", "synthetic review",
                                 "--region", -5, -1, -5, 5, 4, 5)
            self.assertEqual(made.returncode, 0, made.stderr)
            value = json.loads(output.read_text())
            self.assertEqual(value["world_sha256"], digest)
            self.assertEqual(value["basis"], "operator_assertion")
            self.assertEqual([r["min"] for r in value["physics_regions"]], [[0, -1, 0], [-5, -1, -5]])
            self.assertEqual(value["physics_regions"][0]["max"], [18, 5, 18])
            self.assertIn("operator assertion: synthetic review", value["provenance"])
            self.assertEqual(json.loads(made.stdout)["sidecar_sha256"],
                             hashlib.sha256(output.read_bytes()).hexdigest())
            again = self.run_tool("--world", source, "--expected-world-sha256", digest, "--output", output,
                                  "--whole-world", "--operator-assertion", "synthetic")
            self.assertNotEqual(again.returncode, 0)
            prepare = runpy.run_path(str(PREPARE))["prepare"]
            prepared, _ = prepare(world(), digest, coverage=value)
            self.assertEqual(prepared["bounds"], {"min": [0, -1, 0], "max": [18, 5, 18]})

    def test_prepare_cli_records_the_sidecar_hash(self):
        with tempfile.TemporaryDirectory() as directory:
            directory = Path(directory)
            source = directory / "world.json"
            source.write_text(json.dumps(world()))
            digest = hashlib.sha256(source.read_bytes()).hexdigest()
            coverage = directory / "coverage.json"
            coverage.write_text(json.dumps(sidecar(digest)))
            output = directory / "prep"
            result = subprocess.run([sys.executable, "-I", str(PREPARE), "--world", str(source),
                                     "--expected-world-sha256", digest, "--collision-coverage", str(coverage),
                                     "--output", str(output)], capture_output=True, text=True, check=False)
            self.assertEqual(result.returncode, 0, result.stderr)
            manifest = json.loads((output / "manifest.json").read_text())
            self.assertEqual(manifest["coverage_sidecar_sha256"], hashlib.sha256(coverage.read_bytes()).hexdigest())
            prepared = json.loads((output / "input.json").read_text())
            self.assertEqual(prepared["physics_regions"], sidecar(digest)["physics_regions"])
            both = subprocess.run([sys.executable, "-I", str(PREPARE), "--world", str(source),
                                   "--expected-world-sha256", digest, "--collision-coverage", str(coverage),
                                   "--reference", "--output", str(directory / "other")],
                                  capture_output=True, text=True, check=False)
            self.assertNotEqual(both.returncode, 0)


DERIVE = ROOT / "tools/navmesh/derive-coverage-sidecar.py"


def two_root_world():
    source = world()
    source["metadata"]["build"] = "synthetic-build"
    source["instances"] = [
        {"id": "terrain:a:pack-0:mesh-0", "vertices_xyz": [[0, 2, 0], [0, 2, 18], [18, 2, 0]], "triangles": [[0, 1, 2]]},
        {"id": "compiled:b:mesh-0", "vertices_xyz": [[2, 2, 2], [2, 4, 2], [4, 2, 2]], "triangles": [[0, 1, 2]]},
    ]
    return source


def inventory(omitted=(), roots=("terrain:a:pack-0", "compiled:b"), meshes=2):
    return {"schema": "mag_private_domination_source_root_inventory_v212",
            "maps": [{"map": "synthetic", "original_clv_sha256": "c" * 64,
                      "source_membership": {"mesh_instances": meshes, "source_roots": len(roots),
                                            "source_meshes_omitted": list(omitted)},
                      "root_inventory": [{"root_id": r} for r in roots]}]}


class DerivedCoverageTests(unittest.TestCase):
    def setUp(self):
        self.tools = runpy.run_path(str(DERIVE))

    def test_inventory_receipt_derives_a_source_verified_whole_world_box(self):
        source = two_root_world()
        value = self.tools["derive"](source, SHA, inventory=inventory(), inventory_sha256="d" * 64)
        self.assertEqual(value["basis"], "source_verified")
        box, = value["physics_regions"]
        self.assertEqual((box["min"], box["max"]), ([0, -1, 0], [18, 7, 18]))
        self.assertTrue(any("no source mesh omitted" in line for line in value["provenance"]))
        self.assertTrue(all(line.startswith(("derived:", "written by")) for line in value["provenance"]))
        omitted = self.tools["derive"](source, SHA, inventory=inventory(
            omitted=[{"id": "terrain:a:pack-0:mesh-9", "source_triangles": 1}]), inventory_sha256="d" * 64)
        self.assertTrue(any("terrain:a:pack-0:mesh-9 (1 source triangles)" in line for line in omitted["provenance"]))
        runpy.run_path(str(PREPARE))["validate_coverage_sidecar"](value, SHA, "synthetic")

    def test_inventory_must_match_the_world_exactly(self):
        derive = self.tools["derive"]
        for bad, message in [(inventory(meshes=3), "mesh count"),
                             (inventory(roots=("terrain:a:pack-0", "compiled:c")), "roots differ"),
                             (inventory(roots=("terrain:a:pack-0",)), "roots differ"),
                             (dict(inventory(), schema="other"), "unsupported root inventory")]:
            with self.assertRaisesRegex(ValueError, message):
                derive(two_root_world(), SHA, inventory=bad, inventory_sha256="d" * 64)
        other_map = inventory()
        other_map["maps"][0]["map"] = "elsewhere"
        with self.assertRaisesRegex(ValueError, "ambiguous"):
            derive(two_root_world(), SHA, inventory=other_map, inventory_sha256="d" * 64)

    def test_assembly_receipt_binds_the_world_hash_and_completeness(self):
        derive = self.tools["derive"]
        good = {"schema": "mag_retail_compiled_reuse_v1", "scope": "initial_compiled_static_geometry",
                "map": "synthetic", "world_sha256": SHA, "missing_resources": [], "instances": 2,
                "dynamic_exclusions": [{"instance": 1}]}
        value = derive(two_root_world(), SHA, assembly=good, assembly_sha256="e" * 64)
        self.assertEqual(value["basis"], "source_verified")
        self.assertTrue(any("1 moving parent-attached" in line for line in value["provenance"]))
        for key, bad in [("world_sha256", "b" * 64), ("missing_resources", ["x"]), ("instances", 3),
                         ("scope", "everything"), ("map", "elsewhere")]:
            with self.assertRaises(ValueError, msg=key):
                derive(two_root_world(), SHA, assembly=dict(good, **{key: bad}), assembly_sha256="e" * 64)
        with self.assertRaisesRegex(ValueError, "exactly one"):
            derive(two_root_world(), SHA, inventory=inventory(), inventory_sha256="d" * 64,
                   assembly=good, assembly_sha256="e" * 64)

    def test_narrowed_bounds_stay_inside_the_extent_and_need_a_reason(self):
        derive = self.tools["derive"]
        args = dict(inventory=inventory(), inventory_sha256="d" * 64)
        value = derive(two_root_world(), SHA, bounds=[1, 0, 1, 10, 5, 10], bounds_reason="dense corner", **args)
        box, = value["physics_regions"]
        self.assertEqual((box["min"], box["max"]), ([1, 0, 1], [10, 5, 10]))
        self.assertTrue(any("dense corner" in line for line in value["provenance"]))
        with self.assertRaisesRegex(ValueError, "need a reason"):
            derive(two_root_world(), SHA, bounds=[1, 0, 1, 10, 5, 10], bounds_reason=" ", **args)
        with self.assertRaisesRegex(ValueError, "inside the whole-world extent"):
            derive(two_root_world(), SHA, bounds=[-5, 0, 1, 10, 5, 10], bounds_reason="too wide", **args)

    def test_cli_checks_the_world_hash_and_refuses_existing_output(self):
        with tempfile.TemporaryDirectory() as directory:
            directory = Path(directory)
            source = directory / "world.json"
            source.write_text(json.dumps(two_root_world()))
            digest = hashlib.sha256(source.read_bytes()).hexdigest()
            receipt = directory / "inventory.json"
            receipt.write_text(json.dumps(inventory()))
            output = directory / "coverage.json"
            run = lambda sha: subprocess.run([sys.executable, "-I", str(DERIVE), "--world", str(source),
                                              "--expected-world-sha256", sha, "--root-inventory", str(receipt),
                                              "--output", str(output)], capture_output=True, text=True, check=False)
            self.assertNotEqual(run("b" * 64).returncode, 0)
            result = run(digest)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(json.loads(output.read_text())["world_sha256"], digest)
            self.assertNotEqual(run(digest).returncode, 0)


if __name__ == "__main__":
    unittest.main()
