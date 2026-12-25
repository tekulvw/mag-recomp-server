import copy
import hashlib
import json
from pathlib import Path
import runpy
import struct
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "tools/project-retail-human-resupply.py"
CLV = runpy.run_path(str(ROOT / "tools/extraction/extract-retail-spawns.py"))
INSTANCE_CLASS_TOKEN = 0x12001000
SUPPLY_TOKEN = 0x12002000


def encoded_string(value):
    raw = value.encode() + b"\0"
    return struct.pack(">I", len(raw)) + raw


def encoded_fields(fields):
    return b"".join(b"\x01" + encoded_string(name) + encoded_string(kind)
                    + struct.pack(">I", 4 + len(raw)) + raw
                    for name, kind, raw in fields) + b"\0"


def prefab_tree():
    raw = bytearray(struct.pack(">I", 3))

    def put_node(prefab, name, children, center=(1, 2, 3), parent_shift=0):
        offset = len(raw)
        fields = [("Name", "util::Token", struct.pack(">I", name)),
                  ("ObjectID", "uint32", struct.pack(">I", 0xFFFFFFFF))]
        for prefix, values in (("Translate", center), ("Rotate", (0, 90, 0)), ("Scale", (6, 4, 2))):
            fields.extend((prefix + axis, "float", struct.pack(">f", value))
                          for axis, value in zip("XYZ", values))
        body = struct.pack(">II", 0xDEADBEEF, 3) + encoded_string("InstanceProperties") + encoded_fields(fields)
        end = offset + 24 + len(body)
        raw.extend(struct.pack(">IIIIII", 5, prefab, 7, INSTANCE_CLASS_TOKEN, end, 0) + body)
        matrix = (1, 0, 0, parent_shift, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1)
        raw.extend(bytes(8) + b"\x01" + struct.pack(">IIIIII", 0x10001, end + 101, 7, end + 29, 0, 0))
        raw.extend(struct.pack(">17f", *matrix, 1) + struct.pack(">IBI", 0x10001, 0, children))
        return offset + 12

    first_parent = put_node(0, 0x100, 1)
    first = put_node(SUPPLY_TOKEN, 0xEF, 0)
    put_node(0x12003000, 0x200, 0)
    put_node(0, 0x300, 1)
    second = put_node(SUPPLY_TOKEN, 0xA5, 0, (7, 8, 9))
    tokens = CLV["RetailTokens"]({INSTANCE_CLASS_TOKEN: "InstanceProperties"})
    clv = CLV["Clv"](bytes(raw), tokens)
    return clv, clv.tables("InstanceProperties"), (first_parent, first, second)


class HumanStaticSupplyProjectorTests(unittest.TestCase):
    def setUp(self):
        self.tool = runpy.run_path(str(SCRIPT))
        self.definition = {
            "token": SUPPLY_TOKEN, "offset": 411, "sha256": "b" * 64,
            "tick_rate_seconds": 1.25, "percent_refresh_rate": 13.5,
        }
        self.native = {"family": 42, "pool_capacity": 32, "start_tolerance_m": 1.5,
                       "unit_half_extent": 0.5}

    def providers(self, clv, rows):
        return self.tool["project_providers"](clv, rows, self.definition, self.native)

    def test_initial_target_follows_prefab_callback_order_and_each_authored_box(self):
        clv, rows, (_, first, second) = prefab_tree()
        result = self.providers(clv, list(reversed(rows)))
        self.assertEqual([p["packed_target"] for p in result], [0x2A800000, 0x2A800001])
        self.assertEqual([p["source"]["instance_offset"] for p in result], [first, second])
        self.assertEqual([p["source"]["instance_name_token"] for p in result], [0xEF, 0xA5])
        self.assertEqual([p["source"]["prefab_path"] for p in result], [[0, 0], [2, 0]])
        self.assertEqual(result[0]["box"]["center"], [1.0, 2.0, 3.0])
        self.assertEqual(result[1]["box"]["center"], [7.0, 8.0, 9.0])
        self.assertEqual(result[0]["box"]["scales_xyz"], [6.0, 4.0, 2.0])
        self.assertAlmostEqual(result[0]["box"]["axes"][0][2], -1.0)
        self.assertEqual(result[0]["tick_rate_seconds"], 1.25)
        self.assertEqual(result[0]["percent_refresh_rate"], 13.5)
        self.assertEqual(result[0]["box"]["start_tolerance_m"], 1.5)

    def test_refuses_incomplete_source_tree_or_unknown_parent_transform(self):
        clv, rows, (parent, _, _) = prefab_tree()
        with self.assertRaisesRegex(ValueError, "prefab coverage"):
            self.providers(clv, rows[:2] + rows[3:])
        parent_end = int(next(row["end"] for row in rows if int(row["offset"], 16) == parent), 16)
        raw = bytearray(clv.b)
        struct.pack_into(">f", raw, parent_end + 33 + 12, 2.0)
        moved = CLV["Clv"](bytes(raw), clv.tokens)
        with self.assertRaisesRegex(ValueError, "identity parent"):
            self.providers(moved, moved.tables("InstanceProperties"))

    def test_refuses_duplicate_name_and_explicit_level_object_id(self):
        clv, rows, (_, first, second) = prefab_tree()
        for offset, field, value, error in (
            (second, "Name", 0xEF, "unique authored Name"),
            (first, "ObjectID", 5, "automatic LevelObject ID"),
        ):
            with self.subTest(field=field):
                raw = bytearray(clv.b)
                row = next(row for row in rows if int(row["offset"], 16) == offset)
                location = next(int(f["offset"], 16) for f in row["fields"] if f["name"] == field)
                struct.pack_into(">I", raw, location, value)
                changed = CLV["Clv"](bytes(raw), clv.tokens)
                with self.assertRaisesRegex(ValueError, error):
                    self.providers(changed, changed.tables("InstanceProperties"))

    def test_definition_keeps_two_authored_rates_and_refuses_duplicates(self):
        fields = [("TickRate", "float", struct.pack(">f", 1.25)),
                  ("PercentRefreshRate", "float", struct.pack(">f", 13.5)),
                  ("UsesNonUniformScale", "bool", b"\x01")]
        body = struct.pack(">III", 0xDEADBEEF, 3, 0) + b"SupplyPointObjectProperties\0"
        body += encoded_fields(fields)
        raw = struct.pack(">IIII", 7, 0x12004000, 16 + len(body), SUPPLY_TOKEN) + body
        parse = self.tool["parse_definition"]
        definition = parse(CLV["Clv"](raw, {}))
        self.assertEqual(definition["token"], SUPPLY_TOKEN)
        self.assertEqual(definition["tick_rate_seconds"], 1.25)
        self.assertEqual(definition["percent_refresh_rate"], 13.5)
        with self.assertRaisesRegex(ValueError, "unique authored static supply definition"):
            parse(CLV["Clv"](raw + struct.pack(">IIII", 7, 0x12004000, len(raw) * 2, SUPPLY_TOKEN) + body, {}))

    def test_refuses_profile_from_another_source_or_mode(self):
        map_name = "mag_panama_military_base_final"
        level = self.tool["MAPS"][map_name]
        source = {"map": map_name, "level_archive_sha256": level.archive_sha,
                  "level_clv_sha256": level.clv_sha, "native_elf_sha256": self.tool["RETAIL_SHA"]}
        spawn = {"format": "mag_spawn_catalog", "schema_version": 1,
                  "active": {"map_name": map_name},
                  "maps": [{"name": map_name, "owner_faction": 1}],
                 "match_profile": {"game_type": 1, "attacking_faction": 0}, "source": json.dumps(source)}
        world = {"format": "mag_collision_world", "schema_version": 1, "coordinate_space": "world",
                 "metadata": {"map_name": map_name, "build": "retail-bcus98110-01.00",
                              "provenance": ["Original CLV SHA256 " + level.clv_sha]}}
        encode = lambda value: json.dumps(value).encode()
        validate = self.tool["validate_profile"]
        result = validate(encode(spawn), encode(world))
        self.assertEqual(result["spawn_sha256"], hashlib.sha256(encode(spawn)).hexdigest())
        for candidate, path, value, error in (
            ("spawn", ("match_profile", "game_type"), True, "spawn catalog must select"),
            ("spawn", ("active", "map_name"), "unknown_map", "unsupported static supply map"),
            ("spawn", ("source",), json.dumps(dict(source, level_clv_sha256="f" * 64)), "spawn catalog source"),
            ("spawn", ("source",), json.dumps(dict(source, native_elf_sha256=None)), "Acquisition native ELF"),
            ("world", ("metadata", "provenance"), ["original source unknown"], "collision world source"),
        ):
            with self.subTest(path=path):
                inputs = copy.deepcopy({"spawn": spawn, "world": world})
                current = inputs[candidate]
                for key in path[:-1]:
                    current = current[key]
                current[path[-1]] = value
                with self.assertRaisesRegex(ValueError, error):
                    validate(encode(inputs["spawn"]), encode(inputs["world"]))

    def test_domination_binds_native_spawn_witness_without_direct_elf_field(self):
        map_name = "mag_baku_final"
        clv_sha = "64add78c0f427360d58f82afa09eacf3abe743eb6bb5f57ae236a1c733f39e6f"
        source = {"map": map_name, "level_clv_sha256": clv_sha,
                  "level_archive_sha256": "e355622ac2b42c91d9aa22c0b46f80cbbc190dc61cc75c710157d08b4ba674e7",
                  "native_spawn_bindings_sha256": "7ef4dd3e613b001dd27bdbfae4140e9b320ca9e6f2eab6ef1c68e64c7f989918"}
        spawn = {"format": "mag_spawn_catalog", "schema_version": 1, "active": {"map_name": map_name},
                 "match_profile": {"game_type": 2, "attacking_faction": 1},
                 "maps": [{"name": map_name, "owner_faction": 2}], "source": json.dumps(source)}
        world = {"format": "mag_collision_world", "schema_version": 1, "coordinate_space": "world",
                 "metadata": {"map_name": map_name, "build": "retail-bcus98110-01.00",
                              "provenance": ["Original CLV SHA256 " + clv_sha]}}
        encode = lambda value: json.dumps(value).encode()
        validate = self.tool["validate_profile"]
        result = validate(encode(spawn), encode(world))
        self.assertEqual((result["map"], result["mode"], result["attacking_faction"]), (map_name, 2, 1))
        self.assertEqual(result["collision_sha256"], hashlib.sha256(encode(world)).hexdigest())
        for variant in (
            {**source, "native_spawn_bindings_sha256": "a" * 64},
            {**source, "native_elf_sha256": "b" * 64},
            {key: value for key, value in source.items() if key != "native_spawn_bindings_sha256"},
        ):
            with self.subTest(variant=variant):
                invalid = {**spawn, "source": json.dumps(variant)}
                with self.assertRaisesRegex(ValueError, "Domination native spawn witness"):
                    validate(encode(invalid), encode(world))
        for mode, attacker in ((1, 1), (2, 2), (2, True)):
            with self.subTest(mode=mode, attacker=attacker):
                invalid = {**spawn, "match_profile": {"game_type": mode, "attacking_faction": attacker}}
                with self.assertRaisesRegex(ValueError, "spawn catalog must select"):
                    validate(encode(invalid), encode(world))
        invalid = {**spawn, "maps": [{"name": map_name, "owner_faction": 1}]}
        with self.assertRaisesRegex(ValueError, "defending faction"):
            validate(encode(invalid), encode(world))

    def test_sabotage_binds_rules_archive_and_each_map_defender(self):
        for map_name, attacker, defender in (("mag_cosmodrome_final", 0, 2),
                                             ("mag_kennicott_final", 2, 0),
                                             ("mag_remote_comms_final", 0, 1)):
            level = self.tool["MAPS"][map_name]
            self.assertEqual((level.mode, level.defender), (0, defender))
            source = {"map": map_name, "level_archive_sha256": level.archive_sha,
                      "level_clv_sha256": level.clv_sha,
                      "game_archive_sha256": self.tool["RULES_ARCHIVE_SHA"]}
            spawn = {"format": "mag_spawn_catalog", "schema_version": 1, "active": {"map_name": map_name},
                     "match_profile": {"game_type": 0, "attacking_faction": attacker},
                     "maps": [{"name": map_name, "owner_faction": defender}], "source": json.dumps(source)}
            world = {"format": "mag_collision_world", "schema_version": 1, "coordinate_space": "world",
                     "metadata": {"map_name": map_name, "build": "retail-bcus98110-01.00",
                                  "provenance": ["Original CLV SHA256 " + level.clv_sha]}}
            encode = lambda value: json.dumps(value).encode()
            validate = self.tool["validate_profile"]
            with self.subTest(map=map_name):
                result = validate(encode(spawn), encode(world))
                self.assertEqual((result["map"], result["mode"], result["attacking_faction"]),
                                 (map_name, 0, attacker))
                for variant in ({**source, "game_archive_sha256": "a" * 64},
                                {**source, "native_elf_sha256": "b" * 64},
                                {key: value for key, value in source.items() if key != "game_archive_sha256"}):
                    invalid = {**spawn, "source": json.dumps(variant)}
                    with self.assertRaisesRegex(ValueError, "Sabotage rules archive"):
                        validate(encode(invalid), encode(world))
                for mode, other in ((1, attacker), (0, defender)):
                    invalid = {**spawn, "match_profile": {"game_type": mode, "attacking_faction": other}}
                    with self.assertRaisesRegex(ValueError, "spawn catalog must select"):
                        validate(encode(invalid), encode(world))

    def test_new_output_is_exactly_checkable_and_cannot_overwrite(self):
        write = self.tool["write_output"]
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory) / "catalog.json"
            write(output, b"one", check=False)
            write(output, b"one", check=True)
            with self.assertRaisesRegex(ValueError, "projected bytes differ"):
                write(output, b"two", check=True)
            with self.assertRaises(FileExistsError):
                write(output, b"two", check=False)
            self.assertEqual(output.read_bytes(), b"one")


# ---- retail-v2.12 (SYNTHETIC: invented engine, invented map, invented census) -------------------
import importlib.util  # noqa: E402
import sys  # noqa: E402

sys.path.insert(0, str(ROOT / "tools/extraction"))
sys.path.insert(0, str(ROOT / "tests"))
import source_sets  # noqa: E402
import test_native_matcher as synthetic  # noqa: E402

FAMILY, CAPACITY, TOLERANCE, HALF = 0x33, 24, 1.25, 0.75
CLASSES = (("zWorldObjects", "SupplyPointObjectProperties"), ("zWorldObjects", "SupplyPointLevelObject"),
           ("zWorldObjects", "SimLevelSupplyPoint"), ("zEntity", "SimTriggerVolumeBox"))


def load_module():
    spec = importlib.util.spec_from_file_location("synthetic_human_resupply", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def lis(register, value):
    return 0x3C000000 | register << 21 | value


def ori_ffff(register):
    return 0x60000000 | register << 21 | register << 16 | 0xFFFF


def lwz(register, displacement, base):
    return 0x80000000 | register << 21 | base << 16 | (displacement & 0xFFFF)


def invented_engine(extra_request=False):
    """Invented level-loaded, registration, participation, membership and Start range functions,
    invented class tables and type names, and invented constants."""
    toc = synthetic.DATA + 0x8000
    s = synthetic
    functions = [
        (0x10100, [s.stdu(0x40), s.MFLR, lis(4, FAMILY << 8 | 0x80), s.add(3, 31, 31), ori_ffff(4), s.BLR]),
        (0x10200, [s.stdu(0x40), s.MFLR, s.add(3, 31, 31), lis(4, FAMILY << 8 | 0x80), s.add(5, 3, 3),
                   ori_ffff(4), s.BLR]),
        (0x10300, [s.stdu(0x40), s.MFLR, s.li(5, CAPACITY), s.li(6, FAMILY), s.BLR]),
        (0x10400, [s.stdu(0x40), s.add(3, 4, 4), s.li(5, CAPACITY), s.li(6, FAMILY), s.BLR]),
        (0x10500, [s.li(3, 6), s.BLR]),
        (0x10600, [s.stdu(0x40), s.add(3, 4, 4), s.lfs(12, -0x7ff0), s.BLR]),
        (0x10700, [s.stdu(0x40), s.MFLR, lwz(9, 0x60, 3), s.lfs(1, -0x7fe8), lwz(11, 0, 9), lwz(9, 0x2C, 11),
                   lwz(0, 0, 9), 0x7C0903A6, 0x4E800421, s.BLR]),
        (0x10800, [s.stdu(0x40), s.MFLR, s.bl(0x10808, 0x10700), s.BLR]),
    ]
    if extra_request:
        functions.append((0x10900, [s.stdu(0x40), lis(4, FAMILY << 8 | 0x80), s.NOP, ori_ffff(4), s.BLR]))
    descriptor = {address: toc + 8 * index for index, (address, _) in enumerate(functions)}
    cells = {toc - 0x7FF0: struct.pack(">f", HALF), toc - 0x7FE8: struct.pack(">f", TOLERANCE)}
    slots = {  # class index -> {slot: function}
        0: {0x40: 0x10500}, 1: {0x10: 0x10100}, 2: {0x10: 0x10200}, 3: {0x2C: 0x10600},
    }
    for index, (namespace, name) in enumerate(CLASSES):
        name_at = synthetic.DATA + 0x1000 + 0x80 * index
        cells[name_at - 1] = b"\0" + f"N{len(namespace)}{namespace}{len(name)}{name}E".encode() + b"\0"
        info = synthetic.DATA + 0x2000 + 0x10 * index
        cells[info] = struct.pack(">II", 0x55AA0000 + index, name_at)
        table = synthetic.DATA + 0x3000 + 0x100 * index
        words = [info] + [descriptor.get(slots[index].get(slot), 0x00FFFFF0) for slot in range(0, 0x60, 4)]
        cells[table - 4] = struct.pack(f">{len(words)}I", *words)
    return synthetic.elf(functions, cells, toc)


def invented_map(engine, **changes):
    def function(name, start, confidence="exact"):
        return {"name": name, "confidence": confidence, "v212": {"start": f"{start:08x}"}}

    def reference(name, instruction, kind, value, confidence="exact"):
        return {"name": name, "kind": kind, "mapped": True, "method": "function_equal", "confidence": confidence,
                "v212_instruction": f"{instruction:08x}", "v212_value": value}

    mapping = {"format": "mag_native_function_map", "schema_version": 1,
               "v1_elf_sha256": source_sets.identity(source_sets.V1, "engine"),
               "v212_elf_sha256": hashlib.sha256(engine).hexdigest(), "targets_sha256": "e" * 64,
               "functions": [function("supply.client_level_loaded", 0x10100, "low"),
                             function("supply.sim_level_loaded", 0x10200, "high"),
                             function("supply.client_pool_registration", 0x10300, "medium"),
                             function("supply.sim_pool_registration", 0x10400, "low"),
                             function("supply.participation", 0x10500),
                             function("supply.sim_interaction_lookup", 0x10800, "low"),
                             function("supply.sim_box_membership", 0x10600)],
               "references": [reference("supply.sim_request_family", 0x1020C, "uimm", FAMILY << 8 | 0x80, "high"),
                              reference("supply.client_pool_capacity", 0x10308, "simm", CAPACITY, "medium"),
                              reference("supply.client_pool_family", 0x1030C, "simm", FAMILY, "medium"),
                              reference("supply.participation_mask", 0x10500, "simm", 6),
                              reference("supply.unit_half_extent", 0x10608, "toc_f32", HALF)]}
    for name, update in changes.items():
        for row in mapping["functions"] + mapping["references"]:
            if row["name"] == name:
                row.update(update)
    return json.dumps(mapping).encode()


def invented_placement(name, offset, centre):
    return {"path": (offset, 0), "name": name, "fields": {},
            "row": {"offset": f"{offset:x}", "source_sha256": f"{name:064x}"},
            "parent": {"source_sha256": "c" * 64},
            "box": {"centre": list(centre), "axes": [[1, 0, 0], [0, 1, 0], [0, 0, 1]],
                    "rotate_degrees": [0, 0, 0], "scale": [4, 4, 4]}}


class HumanStaticSupplyV212Tests(unittest.TestCase):
    MAP = "mag_canal_final"

    def setUp(self):
        self.saved = copy.deepcopy(source_sets.SOURCE_SETS)
        self.tool = load_module()
        self.engine = invented_engine()
        source_sets.SOURCE_SETS[source_sets.V212]["roles"]["engine"]["sha256"] = hashlib.sha256(self.engine).hexdigest()

    def tearDown(self):
        source_sets.SOURCE_SETS.clear()
        source_sets.SOURCE_SETS.update(self.saved)

    def test_engine_facts_are_read_from_the_2_12_engine(self):
        facts = self.tool.native_data_v212(self.engine, invented_map(self.engine), source_sets.V212)
        self.assertEqual((facts["family"], facts["pool_capacity"]), (FAMILY, CAPACITY))
        self.assertEqual((facts["start_tolerance_m"], facts["unit_half_extent"]), (TOLERANCE, HALF))
        places = facts["places"]
        self.assertEqual(places["supply.client_level_loaded"]["method"], "class_table_slot")
        self.assertTrue(places["supply.client_level_loaded"]["native_map_candidate_agrees"])
        self.assertEqual(places["supply.sim_pool_registration"]["v212_instruction"], "00010408")
        self.assertEqual(places["supply.start_tolerance"]["v212_instruction"], "0001070c")
        self.assertTrue(places["supply.start_tolerance"]["called_from_native_map_lookup_candidate"])

    def test_engine_facts_refuse_weak_or_ambiguous_places(self):
        for changes, error in (
            ({"supply.sim_level_loaded": {"confidence": "low"}}, "No confident 2.12 counterpart for supply.sim_level_loaded"),
            ({"supply.unit_half_extent": {"mapped": False}}, "No confident 2.12 counterpart for supply.unit_half_extent"),
            ({"supply.sim_level_loaded": {"v212": {"start": "00010100"}}}, "Sim level-loaded class entry"),
            ({"supply.client_pool_family": {"v212_value": 42}}, "engine value differs from the map"),
        ):
            with self.subTest(changes=changes):
                with self.assertRaisesRegex(ValueError, error):
                    self.tool.native_data_v212(self.engine, invented_map(self.engine, **changes), source_sets.V212)
        extra = invented_engine(extra_request=True)
        source_sets.SOURCE_SETS[source_sets.V212]["roles"]["engine"]["sha256"] = hashlib.sha256(extra).hexdigest()
        with self.assertRaisesRegex(ValueError, "requested outside the supply level-loaded entries"):
            self.tool.native_data_v212(extra, invented_map(extra), source_sets.V212)
        with self.assertRaisesRegex(ValueError, "engine: input is not the retail-v2.12 source"):
            self.tool.native_data_v212(self.engine, invented_map(self.engine), source_sets.V212)
        with self.assertRaisesRegex(ValueError, "2.12 source set"):
            self.tool.native_data_v212(self.engine, invented_map(self.engine), source_sets.V1)

    def profile_inputs(self, attacker=0, defender=2, **source_changes):
        clv = "d" * 64
        archive = source_sets.identity(source_sets.V212, "level:" + self.MAP)
        source = {"map": self.MAP, "level_archive_sha256": archive, "level_clv_sha256": clv,
                  "game_archive_sha256": source_sets.identity(source_sets.V212, "game_archive"), **source_changes}
        spawn = {"format": "mag_spawn_catalog", "schema_version": 1, "active": {"map_name": self.MAP},
                 "match_profile": {"game_type": 2, "attacking_faction": attacker},
                 "maps": [{"name": self.MAP, "owner_faction": defender}], "source": json.dumps(source)}
        world = {"format": "mag_collision_world", "schema_version": 1, "coordinate_space": "world",
                 "metadata": {"map_name": self.MAP, "build": "retail-bcus98110-02.12",
                              "provenance": ["Original CLV SHA256 " + clv]}}
        return spawn, world, archive, clv

    def census(self, slots, family=FAMILY, engine=None, row=None, tokens=(0xA1, 0xB2)):
        return json.dumps({
            "format": "mag_v212_supply_bindings", "schema_version": 1, "map_name": self.MAP,
            "row": row or {"mode": "domination", "attacking_faction": 0, "defending_faction": 2},
            "source": {"engine_sha256": engine or hashlib.sha256(self.engine).hexdigest(),
                       "census_sha256": ["f" * 64], "authored_sha256": {}, "qualification": "v212_pool_census",
                       "joiner": "tools/extraction/join-v212-pool-census.py"},
            "supply": {"client_entity_family": family, "providers": [
                {"token": f"0x{token:08x}", "slot": slot, "packed_id": f"0x{family << 24 | 0x800000 | slot:08x}",
                 "allocation_ordinal": slot, "authored_order": None} for token, slot in zip(tokens, slots)]},
            "emplacements": {"client_entity_family": 14, "entries": []}}).encode()

    def project(self, census, own=None, **profile):
        spawn, world, archive, clv = self.profile_inputs(**profile)
        placements = [invented_placement(0xA1, 0x100, (1, 2, 3)), invented_placement(0xB2, 0x200, (4, 5, 6))]
        definition = {"token": 7, "offset": 9, "sha256": "a" * 64, "tick_rate_seconds": 1.0,
                      "percent_refresh_rate": 10.0}
        authored = {"source": {"level_archive_sha256": archive, "clv_sha256": clv,
                               "clv_member": f"/run/mag/ps3/levels/{self.MAP}/{self.MAP}.clv",
                               "definition": {"token": 7, "offset": 9, "sha256": "a" * 64}}}
        self.tool.authored_layer = lambda *_: (authored, placements, definition)
        encode = lambda value: json.dumps(value).encode()
        return self.tool.project_v212(source_sets.V212, self.engine, invented_map(self.engine), b"", self.MAP,
                                      census, encode(spawn), encode(world), own)

    def test_catalog_takes_slots_from_the_census_and_keeps_the_worker_family(self):
        catalog, receipt, _ = self.project(self.census([1, 0]))
        self.assertEqual(catalog["entity_family"], 42)
        self.assertEqual([p["source"]["instance_name_token"] for p in catalog["providers"]], [0xB2, 0xA1])
        self.assertEqual([p["packed_target"] for p in catalog["providers"]], [0x2A800000, 0x2A800001])
        self.assertEqual([p["box"]["start_tolerance_m"] for p in catalog["providers"]], [TOLERANCE] * 2)
        self.assertEqual(catalog["source"]["allocation_pool_capacity"], CAPACITY)
        self.assertEqual(catalog["source"]["retail_elf_sha256"], hashlib.sha256(self.engine).hexdigest())
        self.assertEqual(receipt["client_entity_family"], FAMILY)
        self.assertEqual(receipt["client_packed_targets"], ["0x33800000", "0x33800001"])
        self.assertFalse(receipt["slots_equal_authored_order"])
        self.assertTrue(self.project(self.census([0, 1]))[1]["slots_equal_authored_order"])
        unordered = json.loads(self.census([1, 0]))
        unordered["supply"]["allocation_order"] = "not_derivable_from_one_snapshot"
        for provider in unordered["supply"]["providers"]:
            provider["allocation_ordinal"] = None
        catalog, receipt, _ = self.project(json.dumps(unordered).encode())
        self.assertEqual([p["packed_target"] for p in catalog["providers"]], [0x2A800000, 0x2A800001])
        self.assertEqual(receipt["allocation_ordinals"], [None, None])
        self.assertEqual(receipt["allocation_order"], "not_derivable_from_one_snapshot")

    def test_another_faction_rows_positions_need_the_rows_own_census(self):
        other = {"mode": "domination", "attacking_faction": 1, "defending_faction": 2}
        bound = json.loads(self.census([0, 1], row=other))
        bound["supply"]["unjoined_slots"] = []
        own = json.loads(self.census([]))
        own["supply"]["unjoined_slots"] = [0, 1]
        encode = lambda value: json.dumps(value).encode()
        with self.assertRaisesRegex(ValueError, "another mode or faction row"):
            self.project(encode(bound))
        catalog, receipt, _ = self.project(encode(bound), encode(own))
        self.assertEqual(catalog["providers"], self.project(self.census([0, 1]))[0]["providers"])
        self.assertEqual(receipt["row_supply_bindings"]["row"]["attacking_faction"], 0)
        for change, error in (
            (lambda b, o: o["supply"].update(unjoined_slots=[0, 1, 2]), "holds other supply slots"),
            (lambda b, o: o["row"].update(attacking_faction=1), "not a census of this row"),
            (lambda b, o: o["source"].update(engine_sha256="1" * 64), "not a census of this row"),
            (lambda b, o: o["supply"].update(providers=b["supply"]["providers"]), "binds supply points; use it"),
            (lambda b, o: b["supply"].update(unjoined_slots=[2]), "holds other supply slots"),
            (lambda b, o: b["row"].update(mode="acquisition"), "captured for another mode"),
        ):
            with self.subTest(error=error):
                changed = json.loads(encode(bound)), json.loads(encode(own))
                change(*changed)
                with self.assertRaisesRegex(ValueError, error):
                    self.project(*map(encode, changed))

    def test_catalog_refuses_census_and_profiles_that_do_not_fit(self):
        v1_engine = source_sets.identity(source_sets.V1, "engine")
        for census, profile, error in (
            (self.census([0, 1], family=42), {}, "census supply family differs"),
            (self.census([0]), {}, "does not bind authored providers 0x000000b2"),
            (self.census([0, 2]), {}, "not dense from zero"),
            (self.census([0, 0]), {}, "repeats a supply slot"),
            (self.census([0, 1], tokens=(0xA1, 0xC3)), {}, "unknown or repeated token 0x000000c3"),
            (self.census([0, 1], engine="1" * 64), {}, "2.12 pool census of this engine"),
            (self.census([0, 1], row={"mode": "domination", "attacking_faction": 1, "defending_faction": 2}), {},
             "another mode or faction row"),
            (self.census([0, 1]), {"native_spawn_bindings_sha256": "7ef4dd3e" + "0" * 56}, "names a v1.0 identity"),
            (self.census([0, 1]), {"native_elf_sha256": v1_engine}, "native_elf_sha256 is not the retail-v2.12"),
            (self.census([0, 1]), {"level_clv_sha256": "e" * 64}, "spawn catalog source must be"),
        ):
            with self.subTest(error=error):
                with self.assertRaisesRegex(ValueError, error):
                    self.project(census, **profile)

    def test_collision_world_must_be_the_2_12_build(self):
        spawn, world, archive, clv = self.profile_inputs()
        encode = lambda value: json.dumps(value).encode()
        validate = self.tool.validate_profile_v212
        _, defender = validate(source_sets.V212, encode(spawn), encode(world), self.MAP, archive, clv)
        self.assertEqual(defender, 2)
        world["metadata"]["build"] = "retail-bcus98110-01.00"
        with self.assertRaisesRegex(ValueError, "collision world source"):
            validate(source_sets.V212, encode(spawn), encode(world), self.MAP, archive, clv)

    def test_an_escalation_catalog_names_the_first_teams_faction(self):
        name, clv = "mag_3fsabotage_valor_final", "d" * 64
        archive = source_sets.identity(source_sets.V212, "level:" + name)
        spawn, world, _, _ = self.profile_inputs(defender=0)
        spawn["active"]["map_name"] = spawn["maps"][0]["name"] = world["metadata"]["map_name"] = name
        spawn["match_profile"] = {"game_type": 4, "factions": [1, 0, 2]}
        spawn["source"] = json.dumps({"map": name, "level_archive_sha256": archive, "level_clv_sha256": clv})
        encode = lambda value: json.dumps(value).encode()
        validate = lambda: self.tool.validate_profile_v212(source_sets.V212, encode(spawn), encode(world), name,
                                                           archive, clv)
        profile, _ = validate()
        self.assertEqual((profile["mode"], profile["attacking_faction"]), (4, 1))
        spawn["match_profile"]["factions"] = [1, 0]
        with self.assertRaisesRegex(ValueError, "three factions"):
            validate()

    def test_an_interdiction_catalog_names_its_level_by_archive_and_clv(self):
        name, clv = "mag_interdiction_valor_final", "d" * 64
        archive = source_sets.identity(source_sets.V212, "level:" + name)
        spawn, world, _, _ = self.profile_inputs(attacker=1, defender=0)
        spawn["active"]["map_name"] = spawn["maps"][0]["name"] = world["metadata"]["map_name"] = name
        spawn["match_profile"]["game_type"] = 5
        encode = lambda value: json.dumps(value).encode()
        validate = lambda: self.tool.validate_profile_v212(source_sets.V212, encode(spawn), encode(world), name,
                                                           archive, clv)
        spawn["source"] = json.dumps({"level_archive_sha256": archive, "clv_sha256": clv})
        profile, defender = validate()
        self.assertEqual((profile["mode"], profile["attacking_faction"], defender), (5, 1, 0))
        spawn["source"] = json.dumps({"level_archive_sha256": archive, "clv_sha256": "e" * 64})
        with self.assertRaisesRegex(ValueError, "spawn catalog source must be"):
            validate()
