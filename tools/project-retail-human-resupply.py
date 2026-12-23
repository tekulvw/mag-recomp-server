#!/usr/bin/env python3
"""Project source-qualified Sabotage, Acquisition and Domination static resupply providers.

`--source-set retail-v1.0` reads the v1.0 engine at its known places and replays its compiled
slot allocation over the v1.0 level archives (unchanged behaviour).

`--source-set retail-v2.12` reads only 2.12 inputs:
- authored providers (boxes, rates, instance identities) from the 2.12 clean level overlay;
- engine facts (supply entity family, pool capacity, client and Sim participation, Start
  tolerance and unit half extent) from the 2.12 engine, located through a v1.0 -> 2.12 native
  function map (tools/extraction/native_matcher.py) and the engine's own class tables, and
  re-read there; a fact without a confident 2.12 place is refused, never filled from v1.0;
- per-provider slots from a `mag_v212_supply_bindings` layer (2.12 client pool census, joined by
  tools/extraction/join-v212-pool-census.py). No static 2.12 allocation replay is made: the
  allocation functions have no confident 2.12 counterpart, so slots come from the census only.
The worker catalog keeps the worker's internal supply family (WORKER_SUPPLY_FAMILY); the 2.12
client family and packed IDs go to the receipt. The 2.12 stages can also write the authored layer
(`--authored-out`) and the engine facts (`--native-out`) on their own.
"""
import argparse
from collections import Counter
import json
import math
from pathlib import Path
import re
import runpy
import struct
import sys
from typing import NamedTuple


ROOT = Path(__file__).resolve().parents[1]
TOOLS = ROOT / "tools/extraction"
sys.path.insert(0, str(TOOLS))
import native_matcher  # noqa: E402
import source_sets  # noqa: E402
SPAWN = runpy.run_path(str(TOOLS / "extract-retail-spawns.py"))
SHARED = runpy.run_path(str(TOOLS / "extract-retail-objective-volumes.py"))
MAP_HELPERS = runpy.run_path(str(TOOLS / "retail_map_helpers.py"))
NATIVE = runpy.run_path(str(TOOLS / "extract-retail-falling-damage.py"))
require, sha = SHARED["require"], SHARED["sha"]
RETAIL_SHA = NATIVE["SOURCES"]["retail"]
RULES_ARCHIVE_SHA = NATIVE["SOURCES"]["archive"]
DOM_SPAWN_BINDINGS_SHA = "7ef4dd3e613b001dd27bdbfae4140e9b320ca9e6f2eab6ef1c68e64c7f989918"
SCOPE = "retail_fresh_successful_compiled_load"
SUPPLY_CLASS = "SupplyPointObjectProperties"
IDENTITY = (1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1)


class MapSource(NamedTuple):
    mode: int
    defender: int
    archive_sha: str
    clv_sha: str
    instance_count: int
    provider_count: int


MAPS = {
    "mag_cosmodrome_final": MapSource(0, 2,
        "8157f5abc55ddd2ca9eaad3379e87ae909d0b8f7c9b08fa04f1f1e2d8018d96e",
        "d336caea88351dda5f3204a34e64fdde8eabdf0532b3133e2338cdd150488f4b", 4558, 5),
    "mag_kennicott_final": MapSource(0, 0,
        "399a38f568f4cd4c9c1d787b8ebbe857506b807638dc19f7e2e893ef051332ec",
        "f17814c8eea43f636541059c8eb910d3707ced53ff9d1cc87d0ad83300825b56", 3581, 4),
    "mag_remote_comms_final": MapSource(0, 1,
        "f066f00a74a58d36a531526f4216538300362d5f358a0f40c6b75f2edc226313",
        "71f5dd11198a5d8d34055276a0fa031f8b8e833f2b8a6c6b9edb9fc4f3a1c888", 5787, 5),
    "mag_alaska_subpen_final": MapSource(1, 0,
        "fb0e9c12653dcecd9c6f444ec6c5a997aec7f99f481f7951065bf4b64a39f7a0",
        "b4c2cfe7db94901b98c10a11f1d57a52cfed4941e061196627b3a753a3fe3a7e", 8506, 10),
    "mag_panama_military_base_final": MapSource(1, 1,
        "232e7abf68e89c669bcf6b3335830748975ce4216d3f5ed6b8b3317910e6b1f2",
        "c054fe57e5fc8b81f2769368ac756cff36eafc8bf071cccc64ff912e330f1c6e", 9908, 9),
    "mag_voz_final": MapSource(1, 2,
        "e8bf8760097604ef7186583ef9f1208f5d8dc5fddc4f972f30990a79590cead4",
        "19f7fc0bcf9877633776ca5b1ae4910404499f79315003f5f0671e536c355a65", 8535, 11),
    "mag_baku_final": MapSource(2, 2,
        "e355622ac2b42c91d9aa22c0b46f80cbbc190dc61cc75c710157d08b4ba674e7",
        "64add78c0f427360d58f82afa09eacf3abe743eb6bb5f57ae236a1c733f39e6f", 12164, 20),
    "mag_canal_final": MapSource(2, 1,
        "90295495a150c06762284b15de411fca11657557cb228fba8f854ee68ee6059e",
        "7eff93236d9c5d2f56aadcb406cb7095ea9d69a18d96407e0801343ee859fdce", 11530, 20),
    "mag_unalaska_final": MapSource(2, 0,
        "bbd2f66f3664aca428b04f879e9268df121b6d7fb4ca155f3e0b53a7a241b8ed",
        "bdc4a33b6f3542ac84756f1bd22f6babc30f150aa07dbcc8ccf7e62a94aff0c3", 11959, 21),
}


def native_data(elf):
    # Elf verifies the full supported original before resolving these layout sites.
    word = elf.word
    classes = (
        (SUPPLY_CLASS, 0x1AD5EB0, 0x4C, 0xE19EB0),
        ("SupplyPointLevelObject", 0x1A71730, 0x10, 0x735E80),
        ("SimLevelSupplyPoint", 0x1AD6368, 0x10, 0xE1BF50),
    )
    for name, table, slot, entry in classes:
        name_bytes = f"N13zWorldObjects{len(name)}{name}E".encode() + b"\0"
        name_address = word(word(table - 4) + 4)
        require(elf.read(name_address, len(name_bytes))[0] == name_bytes
                and word(word(table + slot)) == entry, f"unsupported native {name} class")
    mask_entry = word(word(0x1AD5EB0 + 0x48))
    require(word(mask_entry) == 0x38600006, "static supply must participate in client and Sim passes")

    # Census the original automatic-ID request form in the executable image.
    requests = []
    for offset, address, length, flags in elf.segments:
        if flags & 1:
            raw = memoryview(elf.raw)[offset:offset + length // 4 * 4]
            requests.extend(address + index * 4 for index, (value,) in enumerate(struct.iter_unpack(">I", raw))
                            if value & 0xFC1FFFFF == 0x3C002A80)
    require(requests == [0x735EDC, 0xE1BF84]
            and word(0x735EE4) == word(0xE1BF8C) == 0x6084FFFF,
            "unexpected static family-42 automatic allocation sites")
    family = word(0x72104) & 0xFFFF
    pool_capacity = word(0x72100) & 0xFFFF
    require(family == 42 and pool_capacity == 32
            and word(0x72104) == word(0x90911C)
            and word(0x72100) == word(0x909118)
            and word(0x1B4ADAC) != word(0x1B96F38),
            "static supply client and Sim pool registration differs")
    require(word(0x2FB2C4) == 0xA1250002 and word(0x2FB394) == 0x64000080
            and word(0x2FB3C4) == 0x90040004 and word(0x2F6858) == 0x7D3DF12E,
            "unsupported native automatic slot allocation")
    require(word(0x735FBC) == 0x80030018 and word(0x735FC0) == 0x901B0070
            and word(0x6521F4) == 0x80190070 and word(0x6521F8) == 0x90090004
            and word(0x67E348) == 0x9123001C and word(0x67EED0) == 0x801B001C
            and word(0x661030) == 0x801E001C,
            "unsupported native selected target dataflow")

    # Original Start passes its tolerance to the installed box membership query.
    tolerance, half_extent = [struct.unpack(">f", elf.read(address, 4)[0])[0]
                              for address in (0x1B55870 - 14784, 0x1B55870 - 14472)]
    require(all(math.isfinite(value) and value > 0 for value in (tolerance, half_extent)),
            "invalid native static supply range constants")
    ranges = {
        "recursive_prefab": (0x33D7BC, 0x33D874),
        "level_loaded_sorted_callback": (0xF82FF0, 0xF84078),
        "client_registered_array": (0x720E0, 0x72110),
        "sim_registered_array": (0x909108, 0x909128),
        "configure_resets_array": (0x2F872C, 0x2F87B8),
        "preserved_native_family": (0x2FC94C, 0x2FC984),
        "first_clear_slot": (0x2FB26C, 0x2FB3E8),
        "successful_allocation_commit": (0x2F6800, 0x2F6870),
        "client_level_loaded": (0x735E80, 0x736040),
        "sim_level_loaded": (0xE1BF50, 0xE1C060),
        "selected_target_state_transition": (0x652188, 0x652204),
        "interaction_state_target": (0x67E338, 0x67E35C),
        "interaction_start": (0x67EEC4, 0x67EF0C),
        "interaction_stop": (0x661024, 0x66106C),
        "sim_interaction_lookup": (0x789924, 0x789A10),
        "sim_authored_box": (0x86AE00, 0x86B1B4),
        "sim_start_range": (0x868F88, 0x868FE4),
        "sim_box_membership": (0x86A200, 0x86A3AC),
    }
    return {"family": family, "pool_capacity": pool_capacity,
            "start_tolerance_m": tolerance, "unit_half_extent": half_extent,
            "direct_request_addresses": requests,
            "spans": {name: {"address": start, "size": end - start, "sha256": sha(elf.read(start, end - start)[0])}
                      for name, (start, end) in ranges.items()}}


def fields_by_name(row):
    fields = {field["name"]: field for field in row["fields"]}
    require(len(fields) == len(row["fields"]), "duplicate authored fields")
    return fields


def parse_definition(clv):
    definitions = []
    for match in SHARED["CLASS_HEADER"].finditer(clv.b):
        header = match.start()
        if match[1] != SUPPLY_CLASS.encode() or header < 16 or clv.u32(header - 16) != 7:
            continue
        token, end = clv.u32(header - 4), clv.u32(header - 8)
        require(token != 0 and match.end() < end <= len(clv.b), "invalid authored supply definition")
        fields, stop = clv.fields(match.end(), end)
        values = fields_by_name({"fields": fields})
        tick = values["TickRate"]["value"]
        refresh = values["PercentRefreshRate"]["value"]
        require(stop + 1 == end and values["UsesNonUniformScale"]["value"] is True
                and type(tick) is float and math.isfinite(tick) and tick > 0
                and type(refresh) is float and math.isfinite(refresh) and 0 < refresh <= 100,
                "invalid authored static supply rates or shape")
        definitions.append({"token": token, "offset": header - 16, "sha256": sha(clv.b[header - 16:end]),
                            "tick_rate_seconds": tick, "percent_refresh_rate": refresh})
    require(len(definitions) == 1, "expected a unique authored static supply definition")
    return definitions[0]


def prefab_paths(clv, rows):
    """Walk contiguous compiled prefab records in the original root and child order."""
    nodes = []
    for row in sorted(rows, key=lambda row: int(row["offset"], 16)):
        offset, end = (int(row[key], 16) for key in ("offset", "end"))
        start = offset - 12
        require(4 <= start < end <= len(clv.b) - 13
                and clv.u32(start) == 5 and clv.u32(start + 4) == row["preceding_token"]
                and clv.u32(offset - 4) == 7 and sha(clv.b[offset - 4:end]) == row["source_sha256"],
                "invalid compiled prefab record")
        geometry_present = clv.b[end + 8]
        require(geometry_present in (0, 1), "invalid compiled prefab geometry flag")
        cursor = end + 9
        if geometry_present:
            collision = clv.u32(end + 13)
            require(end + 17 <= collision < len(clv.b) - 4
                    and clv.u32(cursor) == clv.u32(collision) == 0x10001
                    and clv.b[collision + 4] in (0, 1), "invalid compiled prefab geometry")
            cursor = collision + (77 if clv.b[collision + 4] else 5)
        require(cursor + 4 <= len(clv.b), "compiled prefab child count outside source")
        nodes.append((start, cursor + 4, clv.u32(cursor), row))
    require(nodes and all(a[1] == b[0] for a, b in zip(nodes, nodes[1:])), "compiled prefab coverage has a gap")

    expected_roots = clv.u32(nodes[0][0] - 4)
    stack = []
    paths = {}
    root = 0
    for _, _, count, row in nodes:
        while stack and stack[-1][1] == stack[-1][2]:
            stack.pop()
        if stack:
            parent, index, total = stack[-1]
            path = (*parent, index)
            stack[-1] = (parent, index + 1, total)
        else:
            path = (root,)
            root += 1
        paths[path] = row
        if count:
            stack.append((path, 0, count))
    require(root == expected_roots and all(index == count for _, index, count in stack),
            "compiled prefab coverage has incomplete roots or children")
    return paths


def identity_parent(clv, row):
    end = int(row["end"], 16)
    return (row["preceding_token"] == 0 and clv.b[end + 8] == 1
            and clv.u32(end + 9) == 0x10001 and clv.u32(end + 13) == end + 101
            and clv.u32(end + 17) == 7 and clv.u32(end + 21) == end + 29
            and clv.u32(end + 25) == clv.u32(end + 29) == 0
            and struct.unpack_from(">16f", clv.b, end + 33) == IDENTITY)


def authored_placements(clv, instances, definition):
    """Authored static supply placements in the original root and child order."""
    paths = prefab_paths(clv, instances)
    fields = {path: fields_by_name(row) for path, row in paths.items()}
    require(all(row["ObjectID"]["type"] == "uint32" and row["ObjectID"]["value"] == 0xFFFFFFFF
                for row in fields.values()), "expected automatic LevelObject ID on every compiled placement")
    names = Counter(row["Name"]["token"] for row in fields.values())
    # The native sorted callback order follows ascending automatic LevelObject
    # slots, so other prefab classes can leave gaps without changing this order.
    placements = []
    for path, row in paths.items():
        if row["preceding_token"] != definition["token"]:
            continue
        source_fields = fields[path]
        name = source_fields["Name"]["token"]
        require(int(name, 16) != 0 and names[name] == 1, "expected unique authored Name on static supply")
        require(len(path) == 2 and path[0:1] in paths and identity_parent(clv, paths[path[0:1]]),
                "static supply requires an identity parent with no prefab token")
        box = SHARED["box"]({key: field["value"] for key, field in source_fields.items()},
                            MAP_HELPERS["euler_basis"])
        placements.append({"path": path, "row": row, "name": int(name, 16), "fields": source_fields,
                           "box": box, "parent": paths[path[:-1]]})
    return placements, len(paths)


def provider_row(placement, slot, family, definition, tolerance, half_extent):
    box, row = placement["box"], placement["row"]
    return {
        "packed_target": (family << 24) | 0x00800000 | slot,
        "low16": slot,
        "tick_rate_seconds": definition["tick_rate_seconds"],
        "percent_refresh_rate": definition["percent_refresh_rate"],
        "box": {"center": box["centre"], "axes": box["axes"],
                "euler_xyz_degrees": box["rotate_degrees"], "scales_xyz": box["scale"],
                "start_tolerance_m": tolerance, "unit_half_extent": half_extent},
        "source": {"instance_offset": int(row["offset"], 16), "instance_name_token": placement["name"],
                   "instance_sha256": row["source_sha256"], "prefab_path": list(placement["path"]),
                   "parent_instance_sha256": placement["parent"]["source_sha256"]},
    }


def project_providers(clv, instances, definition, native):
    scheduled, _ = authored_placements(clv, instances, definition)
    require(0 < len(scheduled) <= native["pool_capacity"], "static supply placement count outside native pool")
    return [provider_row(placement, slot, native["family"], definition, native["start_tolerance_m"],
                         native["unit_half_extent"]) for slot, placement in enumerate(scheduled)]


def validate_profile(spawn_raw, world_raw):
    spawn = json.loads(spawn_raw)
    map_name = spawn["active"]["map_name"]
    level = MAPS.get(map_name)
    require(level is not None, f"unsupported static supply map {map_name}")
    profile = spawn["match_profile"]
    mode, attacker = profile["game_type"], profile["attacking_faction"]
    require(spawn["format"] == "mag_spawn_catalog" and type(spawn["schema_version"]) is int
            and spawn["schema_version"] == 1 and type(mode) is int and mode == level.mode
            and type(attacker) is int and attacker in (0, 1, 2) and attacker != level.defender,
            f"spawn catalog must select a qualified mode and attacking faction for {map_name}")
    map_rows = [row for row in spawn["maps"] if row["name"] == map_name]
    require(len(map_rows) == 1 and type(map_rows[0]["owner_faction"]) is int
            and map_rows[0]["owner_faction"] == level.defender, "wrong spawn catalog defending faction")
    source = json.loads(spawn["source"])
    require(source["map"] == map_name and source["level_archive_sha256"] == level.archive_sha
            and source["level_clv_sha256"] == level.clv_sha,
            f"spawn catalog source must match supported original {map_name}")
    if mode == 0:
        # Sabotage spawn catalogs bind the original rules archive; the supplied
        # ELF is checked directly and the worker binds it again through the
        # profile's objective catalog.
        require(source.get("game_archive_sha256") == RULES_ARCHIVE_SHA
                and source.get("native_elf_sha256", RETAIL_SHA) == RETAIL_SHA,
                "wrong Sabotage rules archive source")
    elif mode == 1:
        require(source.get("native_elf_sha256") == RETAIL_SHA, "wrong Acquisition native ELF source")
    else:
        # Current Domination spawn catalogs bind the qualified original
        # family-35 witness, which carries this same original ELF identity.
        require(source.get("native_spawn_bindings_sha256") == DOM_SPAWN_BINDINGS_SHA
                and source.get("native_elf_sha256", RETAIL_SHA) == RETAIL_SHA,
                "wrong Domination native spawn witness")
    world = json.loads(world_raw)
    metadata = world["metadata"]
    require(world["format"] == "mag_collision_world" and type(world["schema_version"]) is int
            and world["schema_version"] == 1 and world["coordinate_space"] == "world"
            and metadata["map_name"] == map_name and metadata["build"] == "retail-bcus98110-01.00"
            and isinstance(metadata["provenance"], list)
            and f"Original CLV SHA256 {level.clv_sha}" in metadata["provenance"],
            f"collision world source must match supported original {map_name}")
    return {"map": map_name, "mode": mode, "attacking_faction": attacker,
            "spawn_sha256": sha(spawn_raw), "collision_sha256": sha(world_raw)}


def project(elf, archive_raw, spawn_raw, world_raw):
    profile = validate_profile(spawn_raw, world_raw)
    map_name = profile["map"]
    level = MAPS[map_name]
    member = f"/run/mag/ps3/levels/{map_name}/{map_name}.clv"
    require(sha(archive_raw) == level.archive_sha, f"unsupported original {map_name} level archive")
    archive = SPAWN["Psarc"](archive_raw)
    require(archive.names.count(member) == 1, f"expected one original {map_name} CLV member")
    raw = archive.extract(archive.names.index(member) + 1)
    require(sha(raw) == level.clv_sha, f"unsupported original {map_name} CLV")
    native = native_data(elf)
    clv = SPAWN["retail_clv"](raw)
    definition = parse_definition(clv)
    instances = clv.tables("InstanceProperties")
    require(len(instances) == level.instance_count, f"incomplete original {map_name} prefab inventory")
    providers = project_providers(clv, instances, definition, native)
    require(len(providers) == level.provider_count, f"incomplete original {map_name} supply allocation roster")
    return {
        "schema_version": 1, "format": "mag_retail_human_static_resupply", "application_id": 20231,
        "entity_family": native["family"], **profile,
        "source": {"retail_elf_sha256": RETAIL_SHA, "level_archive_sha256": level.archive_sha,
                   "clv_sha256": level.clv_sha, "clv_member": member, "id_scope": SCOPE,
                   "allocation_pool_capacity": native["pool_capacity"],
                   "allocation_proof_sha256": sha(encode(native)),
                   "definition": {name: definition[name] for name in ("offset", "token", "sha256")}},
        "providers": providers,
    }, native


# ---- retail-v2.12 ------------------------------------------------------------------------------

# Mode each supported 2.12 map's providers are projected for, by the worker's mode numbers
# (0 Sabotage, 1 Acquisition, 2 Domination, 4 Escalation, 5 Interdiction).
V212_MODES = {
    "mag_cosmodrome_final": 0, "mag_kennicott_final": 0, "mag_remote_comms_final": 0,
    "mag_alaska_subpen_final": 1, "mag_panama_military_base_final": 1, "mag_voz_final": 1,
    "mag_baku_final": 2, "mag_canal_final": 2, "mag_unalaska_final": 2,
    "mag_3fsabotage_valor_final": 4, "mag_3fsabotage_raven_final": 4, "mag_3f_sabotage_sver_final": 4,
    "mag_interdiction_raven_final": 5, "mag_interdiction_sver_final": 5, "mag_interdiction_valor_final": 5,
}
MODE_NAMES = {0: "sabotage", 1: "acquisition", 2: "domination", 4: "escalation", 5: "interdiction"}
# The worker numbers entity families the way the engine it was written against does; the 1793
# boundary renumbers families, so the catalog keeps the worker's own supply family and the 2.12
# client family (derived from the 2.12 engine, checked against the census) goes to the receipt.
WORKER_SUPPLY_FAMILY = 42
V212_BUILD = "retail-bcus98110-02.12"
ACCEPTED = ("exact", "high", "medium")
LEVEL_LOADED_SLOT = 0x10  # level-loaded entry in the level-object class tables
MEMBERSHIP_SLOT = 0x2C    # box membership query in the Sim trigger box class table
CLASS_NAMES = {
    "properties": ("zWorldObjects", SUPPLY_CLASS),
    "client": ("zWorldObjects", "SupplyPointLevelObject"),
    "sim": ("zWorldObjects", "SimLevelSupplyPoint"),
    "trigger_box": ("zEntity", "SimTriggerVolumeBox"),
}
# First eight hex digits of the v1.0 native capture witnesses earlier catalogs were bound to; a
# 2.12 input that names one of them (or any v1.0 source-set or level identity) is refused.
V1_WITNESS_PREFIXES = ("f6d0c674", "966d7baa", "b6c620d5", "a079de3c", "bec8db0f", "b357122a",
                       "fe65e513", "7ef4dd3e", "feb5f988", "81795b79")
DIGESTS = re.compile(r"(?<![0-9a-f])[0-9a-f]{64}(?![0-9a-f])")


def v1_identities():
    found = {row["sha256"] for row in source_sets.get(source_sets.V1)["roles"].values()}
    for level in MAPS.values():
        found.update((level.archive_sha, level.clv_sha))
    return found


def refuse_v1(text, what):
    known = v1_identities()
    for digest in DIGESTS.findall(text):
        require(digest not in known and digest[:8] not in V1_WITNESS_PREFIXES,
                f"{what} names a v1.0 identity ({digest[:8]})")


def v212_level(set_name, map_name, archive_raw):
    require(map_name in V212_MODES, f"unsupported static supply map {map_name}")
    archive_sha = source_sets.check(set_name, f"level:{map_name}", archive_raw)
    member = f"/run/mag/ps3/levels/{map_name}/{map_name}.clv"
    archive = SPAWN["Psarc"](archive_raw)
    require(archive.names.count(member) == 1, f"expected one {map_name} CLV member")
    return archive_sha, member, archive.extract(archive.names.index(member) + 1)


def authored_layer(set_name, map_name, archive_raw):
    """The authored 2.12 supply layer (`mag_v212_static_supply_authored`): no engine facts, no slots."""
    archive_sha, member, raw = v212_level(set_name, map_name, archive_raw)
    clv = SPAWN["retail_clv"](raw)
    definition = parse_definition(clv)
    placements, instances = authored_placements(clv, clv.tables("InstanceProperties"), definition)
    require(placements, f"no authored static supply on {map_name}")
    rows = [{"authored_order": order, "instance_name_token": placement["name"],
             "instance_offset": int(placement["row"]["offset"], 16),
             "instance_sha256": placement["row"]["source_sha256"], "prefab_path": list(placement["path"]),
             "parent_instance_sha256": placement["parent"]["source_sha256"],
             "flags": {key: placement["fields"][key]["value"]
                       for key in ("IsVisible_M", "IsFrozen_M", "SnapToTerrain_M")},
             "box": {"center": placement["box"]["centre"], "axes": placement["box"]["axes"],
                     "euler_xyz_degrees": placement["box"]["rotate_degrees"],
                     "scales_xyz": placement["box"]["scale"]}}
            for order, placement in enumerate(placements)]
    return {"format": "mag_v212_static_supply_authored", "schema_version": 1, "map": map_name,
            "not_a_worker_catalog": "Authored 2.12 source layer for human_static_resupply; slots come from "
                                    "a 2.12 pool census and engine facts from the 2.12 engine.",
            "source": {"source_set": set_name, "level_archive_sha256": archive_sha, "clv_member": member,
                       "clv_sha256": sha(raw), "instances": instances,
                       "every_compiled_placement_has_automatic_object_id": True,
                       "definition": {name: definition[name] for name in ("token", "offset", "sha256")}},
            "tick_rate_seconds": definition["tick_rate_seconds"],
            "percent_refresh_rate": definition["percent_refresh_rate"],
            "placements": rows}, placements, definition


def loaded_pointers(image, value):
    """Word-aligned data addresses that hold `value`."""
    pattern, found = struct.pack(">I", value), []
    for offset, address, size, flags in image.segments:
        if flags & 1:
            continue
        blob = image.raw[offset:offset + size]
        cursor = blob.find(pattern)
        while cursor >= 0:
            if (address + cursor) % 4 == 0:
                found.append(address + cursor)
            cursor = blob.find(pattern, cursor + 1)
    return found


def class_table(image, namespace, name):
    """Primary class table of a polymorphic engine class, found through its type name."""
    mangled = f"N{len(namespace)}{namespace}{len(name)}{name}E".encode() + b"\0"
    names = []
    for offset, address, size, _ in image.segments:
        blob = image.raw[offset:offset + size]
        cursor = blob.find(mangled)
        while cursor >= 0:
            if cursor and blob[cursor - 1] == 0:
                names.append(address + cursor)
            cursor = blob.find(mangled, cursor + 1)
    require(len(names) == 1, f"expected one type name for {name}")
    infos = [pointer - 4 for pointer in loaded_pointers(image, names[0])]
    require(len(infos) == 1, f"expected one type record for {name}")
    tables = sorted(pointer + 4 for pointer in loaded_pointers(image, infos[0]))
    require(tables, f"no class table for {name}")
    return tables[0]


def table_entry(image, table, slot):
    return image.word(image.word(table + slot))


def table_entries(image, table, slots=32):
    entries = []
    for slot in range(0, 4 * slots, 4):
        try:
            entries.append(table_entry(image, table, slot))
        except ValueError:
            pass
    return entries


def automatic_requests(image):
    """(address, family) of every `lis rD,(family<<8)|0x80` followed two words later by
    `ori rD,rD,0xffff`: the engine's automatic-slot ID request for a family."""
    found = []
    for address, words in image.text_words():
        for index in range(len(words) - 2):
            word = words[index]
            if word & 0xFC1F00FF == 0x3C000080:
                register = (word >> 21) & 31
                if words[index + 2] == 0x60000000 | register << 21 | register << 16 | 0xFFFF:
                    found.append((address + 4 * index, (word >> 8) & 0xFF))
    return found


def pool_registrations(image, family):
    """(address, capacity) of every `li r5,capacity; li r6,family` pool registration."""
    found = []
    for address, words in image.text_words():
        for index in range(len(words) - 1):
            if words[index] >> 16 == 0x38A0 and words[index + 1] == 0x38C00000 | family:
                found.append((address + 4 * index, words[index] & 0xFFFF))
    return found


def start_range_sites(image):
    """TOC float loads into f1 that feed a call through slot 0x2c of the object at this+0x60."""
    found = []
    for address, words in image.text_words():
        for index, word in enumerate(words):
            if word >> 21 != (48 << 5 | 1) or (word >> 16) & 31 != 2:
                continue
            before, after = words[max(0, index - 12):index], words[index + 1:index + 17]
            if any(w >> 26 == 32 and (w >> 16) & 31 == 3 and w & 0xFFFF == 0x60 for w in before) \
                    and any(w >> 26 == 32 and w & 0xFFFF == MEMBERSHIP_SLOT for w in after) \
                    and 0x4E800421 in after:
                found.append(address + 4 * index)
    return found


def native_data_v212(engine_raw, map_raw, set_name):
    """2.12 static supply engine facts, located through the native map and re-read in the engine."""
    require(set_name == source_sets.V212, "2.12 engine facts need the 2.12 source set")
    engine = source_sets.check(set_name, "engine", engine_raw)
    mapping = json.loads(map_raw)
    require(mapping.get("format") == "mag_native_function_map" and mapping.get("schema_version") == 1
            and mapping.get("v212_elf_sha256") == engine
            and mapping.get("v1_elf_sha256") == source_sets.identity(source_sets.V1, "engine"),
            "native map was built for different engines")
    image = native_matcher.Image(engine_raw)
    functions = {row["name"]: row for row in mapping["functions"]}
    references = {row["name"]: row for row in mapping["references"]}
    places = {}

    def function(name):
        row = functions.get(name)
        require(row is not None and row.get("v212") and row.get("confidence") in ACCEPTED,
                f"No confident 2.12 counterpart for {name}")
        start = int(row["v212"]["start"], 16)
        places[name] = {"v212_function": row["v212"]["start"], "method": "native_map",
                        "confidence": row["confidence"]}
        return start

    def reference(name):
        row = references.get(name)
        require(row is not None and row.get("mapped") and row.get("confidence") in ACCEPTED,
                f"No confident 2.12 counterpart for {name}")
        instruction = int(row["v212_instruction"], 16)
        value, _ = native_matcher.Matcher.value(image, instruction, row["kind"], row)
        require(value == row["v212_value"], f"{name}: engine value differs from the map")
        places[name] = {"v212_instruction": row["v212_instruction"], "method": row["method"],
                        "confidence": row["confidence"]}
        return instruction, value

    def candidate(name):
        row = functions.get(name) or {}
        return row.get("confidence", "none"), int(row["v212"]["start"], 16) if row.get("v212") else None

    tables = {key: class_table(image, *names) for key, names in CLASS_NAMES.items()}

    # Level-loaded entries: the Sim one is the matched function and the same class-table slot of
    # the client level object is the client one.
    sim_loaded = table_entry(image, tables["sim"], LEVEL_LOADED_SLOT)
    require(function("supply.sim_level_loaded") == sim_loaded,
            "Sim level-loaded class entry differs from the matched function")
    client_loaded = table_entry(image, tables["client"], LEVEL_LOADED_SLOT)
    confidence, start = candidate("supply.client_level_loaded")
    places["supply.client_level_loaded"] = {
        "v212_function": native_matcher.hexa(client_loaded), "method": "class_table_slot",
        "confidence": "high", "native_map_candidate_agrees": start == client_loaded,
        "native_map_confidence": confidence}

    # Automatic ID requests: one in each level-loaded entry, for one family requested nowhere else.
    requests = automatic_requests(image)
    client_sites = [row for row in requests if image.function(row[0])[0] == client_loaded]
    sim_sites = [row for row in requests if image.function(row[0])[0] == sim_loaded]
    require(len(client_sites) == 1 and len(sim_sites) == 1 and client_sites[0][1] == sim_sites[0][1],
            "unexpected static supply automatic allocation sites")
    family = sim_sites[0][1]
    require(sorted(address for address, value in requests if value == family)
            == sorted((client_sites[0][0], sim_sites[0][0])),
            "static supply family is requested outside the supply level-loaded entries")
    instruction, value = reference("supply.sim_request_family")
    require(instruction == sim_sites[0][0] and value == (family << 8) | 0x80,
            "matched Sim request differs from the class-table site")

    # Pool registration: one client and one Sim pool of the same capacity for that family.
    registrations = pool_registrations(image, family)
    require(len(registrations) == 2 and registrations[0][1] == registrations[1][1],
            "static supply client and Sim pool registration differs")
    client_registration = function("supply.client_pool_registration")
    capacity_at, capacity = reference("supply.client_pool_capacity")
    family_at, registered = reference("supply.client_pool_family")
    require(registered == family and family_at == capacity_at + 4 and (capacity_at, capacity) in registrations
            and image.function(capacity_at)[0] == client_registration,
            "matched client pool registration differs from the census")
    sim_registration = [address for address, _ in registrations if address != capacity_at][0]
    require(image.function(sim_registration)[0] != client_registration, "one function registers both pools")
    confidence, start = candidate("supply.sim_pool_registration")
    places["supply.sim_pool_registration"] = {
        "v212_instruction": native_matcher.hexa(sim_registration), "method": "registration_census",
        "confidence": "high", "native_map_candidate_agrees": start == image.function(sim_registration)[0],
        "native_map_confidence": confidence}

    # Client and Sim participation of the authored properties class.
    participation = function("supply.participation")
    _, mask = reference("supply.participation_mask")
    require(participation in table_entries(image, tables["properties"]) and mask == 6
            and image.word(participation) == 0x38600006,
            "static supply must participate in client and Sim passes")

    # Box membership (unit half extent) and the Start range query (tolerance).
    membership = function("supply.sim_box_membership")
    require(table_entry(image, tables["trigger_box"], MEMBERSHIP_SLOT) == membership,
            "matched box membership is not the trigger box class entry")
    half_at, half_extent = reference("supply.unit_half_extent")
    require(image.function(half_at)[0] == membership, "unit half extent is read outside box membership")
    sites = start_range_sites(image)
    require(len(sites) == 1, "No unique 2.12 Start range query")
    tolerance = float(image.scalar(image.toc_reference(sites[0]), "f32"))
    confidence, lookup = candidate("supply.sim_interaction_lookup")
    places["supply.start_tolerance"] = {
        "v212_instruction": native_matcher.hexa(sites[0]),
        "v212_address": native_matcher.hexa(image.toc_reference(sites[0])), "method": "role_census_unique",
        "confidence": "high", "called_from_native_map_lookup_candidate":
            lookup is not None and lookup in image.callers(image.function(sites[0])[0]),
        "native_map_lookup_confidence": confidence}
    require(all(math.isfinite(value) and value > 0 for value in (tolerance, half_extent)),
            "invalid native static supply range constants")
    require(0 < capacity <= 0x7FFFFF, "invalid static supply pool capacity")
    return {"family": family, "pool_capacity": capacity, "start_tolerance_m": tolerance,
            "unit_half_extent": half_extent,
            "class_tables": {key: native_matcher.hexa(value) for key, value in sorted(tables.items())},
            "places": dict(sorted(places.items()))}


def native_document(engine_raw, map_raw, set_name):
    native = native_data_v212(engine_raw, map_raw, set_name)
    mapping = json.loads(map_raw)
    return {"schema_version": 1, "format": "mag_v212_static_supply_native", "application_id": 20231,
            "source_set": set_name, "retail_elf_sha256": sha(engine_raw), "native_map_sha256": sha(map_raw),
            "targets_sha256": mapping.get("targets_sha256"),
            "tools": {"projector_sha256": sha(Path(__file__).read_bytes()),
                      "matcher_sha256": sha((TOOLS / "native_matcher.py").read_bytes())},
            "facts": native,
            "not_derived": ["Per-provider slots: the allocation functions have no confident 2.12 "
                            "counterpart, so slots come only from a 2.12 pool census."],
            "limitations": ["Static file evidence: matched code, class tables and re-read constants; "
                            "no execution."]}, native


def validate_profile_v212(set_name, spawn_raw, world_raw, map_name, archive_sha, clv_sha):
    spawn = json.loads(spawn_raw)
    mode = V212_MODES[map_name]
    profile = spawn["match_profile"]
    if mode == 4:
        # Three factions in team order. The worker's catalog names the first team's, as its profile does.
        factions = profile["factions"]
        require(isinstance(factions, list) and sorted(factions) == [0, 1, 2], "Escalation needs three factions")
        attacker = factions[0]
    else:
        attacker = profile["attacking_faction"]
    map_rows = [row for row in spawn["maps"] if row["name"] == map_name]
    require(spawn["format"] == "mag_spawn_catalog" and type(spawn["schema_version"]) is int
            and spawn["schema_version"] == 1 and spawn["active"]["map_name"] == map_name
            and type(profile["game_type"]) is int and profile["game_type"] == mode
            and len(map_rows) == 1 and type(map_rows[0]["owner_faction"]) is int
            and type(attacker) is int and attacker in (0, 1, 2) and map_rows[0]["owner_faction"] in (0, 1, 2)
            and (mode == 4 or attacker != map_rows[0]["owner_faction"]),
            f"spawn catalog must select the {MODE_NAMES[mode]} mode and two factions for {map_name}")
    source = json.loads(spawn["source"])
    if mode == 5:
        # project-retail-interdiction-spawns.py names the level by its archive and CLV alone.
        named = source["level_archive_sha256"] == archive_sha and source["clv_sha256"] == clv_sha
    else:
        named = (source["map"] == map_name and source["level_archive_sha256"] == archive_sha
                 and source["level_clv_sha256"] == clv_sha)
    require(named, f"spawn catalog source must be the {set_name} {map_name} level")
    for key, role_name in (("native_elf_sha256", "engine"), ("game_archive_sha256", "game_archive")):
        require(key not in source or source[key] == source_sets.identity(set_name, role_name),
                f"spawn catalog {key} is not the {set_name} {role_name}")
    refuse_v1(spawn["source"], "spawn catalog source")
    world = json.loads(world_raw)
    metadata = world["metadata"]
    require(world["format"] == "mag_collision_world" and type(world["schema_version"]) is int
            and world["schema_version"] == 1 and world["coordinate_space"] == "world"
            and metadata["map_name"] == map_name and metadata["build"] == V212_BUILD
            and isinstance(metadata["provenance"], list)
            and f"Original CLV SHA256 {clv_sha}" in metadata["provenance"],
            f"collision world source must be the {set_name} {map_name} level")
    refuse_v1(json.dumps(metadata["provenance"]), "collision world provenance")
    return {"map": map_name, "mode": mode, "attacking_faction": attacker,
            "spawn_sha256": sha(spawn_raw), "collision_sha256": sha(world_raw)}, map_rows[0]["owner_faction"]


def same_map_row(own_raw, layer, engine_sha, map_name, row, family):
    """Let a row whose own census has no supply positions use another row's of the same map.

    Static supply points are level objects, so a faction row should not move them. That is checked, not
    assumed: the row's own layer must be a census of this row on this engine and map, must have found no
    placement itself, and must hold exactly the slots the other row bound.
    """
    own = json.loads(own_raw)
    refuse_v1(json.dumps(own["source"]), "supply binding source of the row")
    require(own.get("format") == layer["format"] and own.get("map_name") == map_name
            and own["source"].get("engine_sha256") == engine_sha
            and own["source"].get("qualification") == "v212_pool_census"
            and all(own["row"].get(key) == value for key, value in (
                ("mode", MODE_NAMES[row["mode"]]), ("attacking_faction", row["attacking_faction"]),
                ("defending_faction", row["defending_faction"]))),
            "the row's own supply bindings are not a census of this row")
    require(own["supply"].get("client_entity_family") == family and own["supply"]["providers"] == [],
            "the row's own census binds supply points; use it")
    bound = sorted(provider["slot"] for provider in layer["supply"]["providers"])
    require(sorted(own["supply"]["unjoined_slots"]) == bound and layer["supply"].get("unjoined_slots") == [],
            "the row's own census holds other supply slots than the other row's")
    require(layer["row"].get("mode") == MODE_NAMES[row["mode"]], "supply bindings were captured for another mode")


def census_slots(bindings_raw, engine_sha, map_name, placements, native, row, own_raw=None):
    """Per-token 2.12 client slots from a `mag_v212_supply_bindings` census layer. `own_raw` is the
    row's own layer when `bindings_raw` is another faction row's (see `same_map_row`)."""
    layer = json.loads(bindings_raw)
    require(layer.get("format") == "mag_v212_supply_bindings" and layer.get("schema_version") == 1
            and layer.get("map_name") == map_name, f"expected a {map_name} supply binding layer")
    source = layer["source"]
    require(source.get("engine_sha256") == engine_sha and source.get("qualification") == "v212_pool_census"
            and isinstance(source.get("census_sha256"), list) and source["census_sha256"]
            and all(isinstance(value, str) and re.fullmatch(r"[0-9a-f]{64}", value)
                    for value in source["census_sha256"]),
            "supply bindings must come from a 2.12 pool census of this engine")
    refuse_v1(json.dumps(source), "supply binding source")
    census_row = layer["row"]
    family = native["family"]
    if row["mode"] == 4:
        require(own_raw is None and census_row.get("mode") == MODE_NAMES[4]
                and sorted(census_row.get("factions") or ()) == [0, 1, 2],
                "supply bindings were captured for another mode")
    elif own_raw is not None:
        same_map_row(own_raw, layer, engine_sha, map_name, row, family)
    else:
        require(census_row.get("mode") == MODE_NAMES[row["mode"]]
                and census_row.get("attacking_faction") == row["attacking_faction"]
                and census_row.get("defending_faction") == row["defending_faction"],
                "supply bindings were captured for another mode or faction row")
    supply = layer["supply"]
    require(supply.get("client_entity_family") == family,
            "census supply family differs from the 2.12 engine family")
    authored = {placement["name"]: order for order, placement in enumerate(placements)}
    slots = {}
    for provider in supply["providers"]:
        token = provider["token"]
        require(isinstance(token, str) and re.fullmatch(r"0x[0-9a-f]{8}", token), "invalid census token")
        name = int(token, 16)
        # The census leaves allocation_ordinal null when one snapshot cannot order the slots;
        # the worker needs only the slot.
        slot, ordinal, order = provider["slot"], provider.get("allocation_ordinal"), provider.get("authored_order")
        require(name in authored and name not in slots, f"census binds unknown or repeated token {token}")
        require(type(slot) is int and 0 <= slot < native["pool_capacity"]
                and provider["packed_id"] == f"0x{(family << 24) | 0x800000 | slot:08x}"
                and (ordinal is None or type(ordinal) is int and ordinal >= 0)
                and (order is None or order == authored[name]),
                f"invalid census slot for {token}")
        slots[name] = {"slot": slot, "packed_id": provider["packed_id"], "allocation_ordinal": ordinal}
    require(len({value["slot"] for value in slots.values()}) == len(slots), "census repeats a supply slot")
    missing = sorted(set(authored) - set(slots))
    require(not missing, "census does not bind authored providers " + ", ".join(f"0x{v:08x}" for v in missing))
    return slots, layer


def supply_order(layer):
    order = layer["supply"].get("allocation_order")
    require(order in (None, "ascending_slot", "not_derivable_from_one_snapshot"), "unknown census allocation order")
    return order


def project_v212(set_name, engine_raw, map_raw, archive_raw, map_name, bindings_raw, spawn_raw, world_raw,
                 own_raw=None):
    authored, placements, definition = authored_layer(set_name, map_name, archive_raw)
    archive_sha, clv_sha = authored["source"]["level_archive_sha256"], authored["source"]["clv_sha256"]
    profile, defender = validate_profile_v212(set_name, spawn_raw, world_raw, map_name, archive_sha, clv_sha)
    native_doc, native = native_document(engine_raw, map_raw, set_name)
    row = {"mode": profile["mode"], "attacking_faction": profile["attacking_faction"], "defending_faction": defender}
    slots, layer = census_slots(bindings_raw, native_doc["retail_elf_sha256"], map_name, placements, native, row,
                                own_raw)
    ordered = sorted(placements, key=lambda placement: slots[placement["name"]]["slot"])
    # The worker indexes providers by slot, so the census slots must be dense from zero.
    require([slots[placement["name"]]["slot"] for placement in ordered] == list(range(len(ordered))),
            "census supply slots are not dense from zero; the worker catalog cannot index them")
    providers = [provider_row(placement, slot, WORKER_SUPPLY_FAMILY, definition, native["start_tolerance_m"],
                              native["unit_half_extent"]) for slot, placement in enumerate(ordered)]
    proof = {"native": native_doc, "supply_bindings_sha256": sha(bindings_raw)}
    if own_raw is not None:
        proof["row_supply_bindings_sha256"] = sha(own_raw)
    catalog = {
        "schema_version": 1, "format": "mag_retail_human_static_resupply", "application_id": 20231,
        "entity_family": WORKER_SUPPLY_FAMILY, **profile,
        "source": {"retail_elf_sha256": native_doc["retail_elf_sha256"], "level_archive_sha256": archive_sha,
                   "clv_sha256": clv_sha, "clv_member": authored["source"]["clv_member"], "id_scope": SCOPE,
                   "allocation_pool_capacity": native["pool_capacity"],
                   "allocation_proof_sha256": sha(encode(proof)),
                   "definition": dict(authored["source"]["definition"])},
        "providers": providers,
    }
    receipt = {
        "source_set": set_name, "client_entity_family": native["family"],
        "worker_entity_family": WORKER_SUPPLY_FAMILY,
        "client_packed_targets": [slots[placement["name"]]["packed_id"] for placement in ordered],
        "allocation_ordinals": [slots[placement["name"]]["allocation_ordinal"] for placement in ordered],
        "allocation_order": supply_order(layer),
        "slots_equal_authored_order": [slots[p["name"]]["slot"] for p in placements] == list(range(len(placements))),
        "supply_bindings": {"sha256": sha(bindings_raw), "source": layer["source"], "row": layer["row"]},
        "authored_layer_sha256": sha(encode(authored)),
        "native": native_doc,
    }
    if own_raw is not None:
        receipt["row_supply_bindings"] = {
            "sha256": sha(own_raw), "row": json.loads(own_raw)["row"],
            "basis": "positions from another faction row of the map; this row's census holds the same slots"}
    return catalog, receipt, authored


def encode(value):
    return (json.dumps(value, indent=2, sort_keys=True, allow_nan=False) + "\n").encode()


def write_output(path, raw, *, check):
    if check:
        require(path.read_bytes() == raw, f"projected bytes differ from {path}")
    else:
        with path.open("xb") as file:
            file.write(raw)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source_sets.add_argument(parser)
    parser.add_argument("--elf", required=True, type=Path)
    parser.add_argument("--level-archive", required=True, type=Path)
    for name in ("--spawn-catalog", "--collision-world", "--out", "--receipt"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--native-map", type=Path, help="2.12: native_matcher.py output for the 2.12 engine")
    parser.add_argument("--map", help="2.12: level name (selects the level:<map> source role)")
    parser.add_argument("--supply-bindings", type=Path, help="2.12: mag_v212_supply_bindings census layer")
    parser.add_argument("--row-supply-bindings", type=Path,
                        help="2.12: the row's own layer without positions, when --supply-bindings is another "
                             "faction row's of the same map")
    parser.add_argument("--authored-out", type=Path, help="2.12: write the authored layer")
    parser.add_argument("--native-out", type=Path, help="2.12: write the engine facts")
    parser.add_argument("--check", action="store_true", help="verify existing output bytes without writing")
    args = parser.parse_args()
    try:
        v212 = args.source_set == source_sets.V212
        catalog_inputs = (args.spawn_catalog, args.collision_world, args.out)
        wants_catalog = any(path is not None for path in catalog_inputs + (args.supply_bindings, args.receipt))
        if v212:
            require(args.native_map is not None and args.map, "2.12 needs --native-map and --map")
            require(wants_catalog or args.authored_out or args.native_out, "nothing to write")
            if wants_catalog:
                require(all(path is not None for path in catalog_inputs + (args.supply_bindings,)),
                        "a 2.12 catalog needs --supply-bindings, --spawn-catalog, --collision-world and --out")
        else:
            require(args.native_map is None and args.map is None and args.supply_bindings is None
                    and args.row_supply_bindings is None
                    and args.authored_out is None and args.native_out is None,
                    "--native-map, --map, --supply-bindings, --authored-out and --native-out are 2.12 options")
            require(all(path is not None for path in catalog_inputs), "v1.0 needs --spawn-catalog, "
                    "--collision-world and --out")
        outputs = [path for path in (args.out, args.receipt, args.authored_out, args.native_out) if path is not None]
        inputs = [path for path in (args.elf, args.level_archive, args.spawn_catalog, args.collision_world,
                                    args.native_map, args.supply_bindings, args.row_supply_bindings)
                  if path is not None]
        all_paths = inputs + outputs
        require(len({path.resolve() for path in all_paths}) == len(all_paths), "inputs and outputs must be distinct")
        require(all(not path.resolve().is_relative_to(ROOT) for path in outputs),
                "outputs must be outside the source checkout")
        require(args.check or not any(path.exists() for path in outputs),
                "outputs already exist, use --check or choose new paths")
        writes = []
        if v212:
            engine_raw = native_matcher.read_bounded(args.elf)
            map_raw = args.native_map.read_bytes()
            archive_raw = args.level_archive.read_bytes()
            if args.authored_out is not None:
                writes.append((args.authored_out, encode(authored_layer(args.source_set, args.map, archive_raw)[0])))
            if args.native_out is not None:
                writes.append((args.native_out, encode(native_document(engine_raw, map_raw, args.source_set)[0])))
            if wants_catalog:
                catalog, receipt, _ = project_v212(args.source_set, engine_raw, map_raw, archive_raw, args.map,
                                                   args.supply_bindings.read_bytes(), args.spawn_catalog.read_bytes(),
                                                   args.collision_world.read_bytes(),
                                                   args.row_supply_bindings.read_bytes()
                                                   if args.row_supply_bindings else None)
                raw = encode(catalog)
                writes.append((args.out, raw))
                if args.receipt is not None:
                    receipt = {"schema_version": 1, "catalog_sha256": sha(raw), "source": catalog["source"],
                               "spawn_sha256": catalog["spawn_sha256"],
                               "collision_sha256": catalog["collision_sha256"], **receipt}
                    writes.append((args.receipt, encode(receipt)))
        else:
            require(sha(args.elf.read_bytes()) == source_sets.identity(args.source_set, "engine"),
                    "ELF is not the retail-v1.0 engine")
            rules, native = project(NATIVE["Elf"](args.elf, "retail"), args.level_archive.read_bytes(),
                                    args.spawn_catalog.read_bytes(), args.collision_world.read_bytes())
            raw = encode(rules)
            writes.append((args.out, raw))
            if args.receipt is not None:
                receipt = {"schema_version": 1, "catalog_sha256": sha(raw), "source": rules["source"],
                           "spawn_sha256": rules["spawn_sha256"], "collision_sha256": rules["collision_sha256"],
                           "native": native}
                writes.append((args.receipt, encode(receipt)))
        for path, raw in writes:
            write_output(path, raw, check=args.check)
            print(json.dumps({"output": str(path), "sha256": sha(raw), "check": args.check}))
    except (AssertionError, OSError, ValueError, KeyError, TypeError, struct.error) as error:
        parser.exit(1, f"error: {error}\n")


if __name__ == "__main__":
    main()
