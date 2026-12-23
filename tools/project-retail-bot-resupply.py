#!/usr/bin/env python3
"""Project a bot-only provider catalog from one original retail level.

Supported: the three Sabotage maps, the six Acquisition and Domination maps and, for 2.12, the
three Escalation and the three Interdiction add-on maps.
"""
import argparse
import json
import math
from pathlib import Path
import re
import runpy

TOOLS = Path(__file__).resolve().parent / "extraction"
SHARED = runpy.run_path(str(TOOLS / "extract-retail-objective-volumes.py"))
HELPERS = runpy.run_path(str(TOOLS / "retail_map_helpers.py"))
SABOTAGE_MAPS = runpy.run_path(str(TOOLS / "project-retail-sabotage-objectives.py"))["SABOTAGE_MAPS"]
HUMAN = runpy.run_path(str(Path(__file__).resolve().parent / "project-retail-human-resupply.py"))
# The human table also lists Sabotage maps; their bot pins come from SABOTAGE_MAPS.
ACQDOM_MAPS = {name: level for name, level in HUMAN["MAPS"].items() if level.mode != 0}
DEFAULT_MAP = "mag_cosmodrome_final"
# Sabotage keeps its explicit visible, unfrozen, unsnapped allowlist. On the
# Acquisition and Domination maps that allowlist selects nothing on Canal and
# Panama, so those maps select every authored placement under an identity
# parent: the same placements human static resupply serves on these maps.
VISIBLE = "visible_unfrozen_unsnapped"
AUTHORED = "authored_identity_parent"
# Per-map qualification: the selection, the expected provider count it yields
# and the SHA-256 of the private witness that qualified that selection. Level
# archive and CLV identities come from the pinned Sabotage and Acquisition/
# Domination map tables.
QUALIFIED = {
    "mag_cosmodrome_final": dict(
        providers=3, selection=VISIBLE,
        qualification_sha256="f24127b06399d1353e4bb1c1a73943278227cd31a1488eda409096099b089b0d"),
    "mag_kennicott_final": dict(
        providers=2, selection=VISIBLE,
        qualification_sha256="39f2839c01b2251b84acac85b11cbcc0e66fae460afde11017abc03ff3840d06"),
    "mag_remote_comms_final": dict(
        providers=3, selection=VISIBLE,
        qualification_sha256="0198100a8c9bae0ae20b9df17a3cfa4b0ee4b3f689a00828abd47a1f744c3a1c"),
    "mag_alaska_subpen_final": dict(
        providers=10, selection=AUTHORED,
        qualification_sha256="4b4aedc1ac7efea8ac319783ce52b61ba26c86950e953bdf7323765bcf366d6a"),
    "mag_panama_military_base_final": dict(
        providers=9, selection=AUTHORED,
        qualification_sha256="9ab8eaf4351a2832534a79f20eca934bdde28276c94125dd579e50fa817b0a7b"),
    "mag_voz_final": dict(
        providers=11, selection=AUTHORED,
        qualification_sha256="93fba73764fad8c88230d999f5646e1e877fa4a93cce442d94a70e8d3408fde9"),
    "mag_baku_final": dict(
        providers=20, selection=AUTHORED,
        qualification_sha256="56b3915d59e7d05a31e8f375a48eb65db6aee97977dc60eeadad4f158bc63181"),
    "mag_canal_final": dict(
        providers=20, selection=AUTHORED,
        qualification_sha256="8d85fa6ee3720c69f1dd5f9541bf248d2b5f9d0022ee18b6e04dbf928d757c5a"),
    "mag_unalaska_final": dict(
        providers=21, selection=AUTHORED,
        qualification_sha256="5214ed98dd87a769c2c9718630fe67ccbe8d2d54926f00c1fda7ca25264814fd"),
}
# The 2.12 source set (BCUS98110 2.12): each map's clean 2.12 level overlay
# (disc archive with the 2.12 HDD patches applied, referenced blocks only) and
# its CLV. The same selections apply. The qualification is the witness this tool
# writes with --witness from that level (the selected placement identities), so
# --build v212 reproduces its own qualification and refuses any other level.
V212 = {
    "mag_cosmodrome_final": dict(
        mode=0, providers=3, selection=VISIBLE,
        level_sha256="d49e5bd13f4d92735bb559711850a4600a43f4b97ea4df7447cd021f36d08b72",
        clv_sha256="43be2c62bb3e6669a7c06bb3e2117b26d99f374ff6571fd6f0ceda4371d9ae4d",
        qualification_sha256="5a14167fcb40d3359beefccfe893da507645179efd7de285e3a45ab07ed694dd"),
    "mag_kennicott_final": dict(
        mode=0, providers=2, selection=VISIBLE,
        level_sha256="a2840b85384298d916b8011cc0f16ee501e5a936fd8dbd1a8047e8ec5ef70db7",
        clv_sha256="d841c2705acce2d8da27e90ccb0c7097b4e03f88521579e734c8ab0a91eaf957",
        qualification_sha256="76d639a69ef45e3ba8b44988ec625f63654599870e274bf88f3c6a7645853e47"),
    "mag_remote_comms_final": dict(
        mode=0, providers=3, selection=VISIBLE,
        level_sha256="4581c2c874a62f96933489895d7d20b1dc404e7d4caad33e6b405e1ab04e83da",
        clv_sha256="85b2bd689fc7cc33ccc43fa646c677f2b6633506fb924e04bfc6eeb3919736fa",
        qualification_sha256="0fffe762671fd169ded9f70d01d87f6c960fec1fb153fb81231a113060b6c6a8"),
    "mag_alaska_subpen_final": dict(
        mode=1, providers=10, selection=AUTHORED,
        level_sha256="266b774e9ac23a23b3aa80b75ea01a316851a33d5f1b1078d89310f416657ed6",
        clv_sha256="38d67b1fcc27e96fcdf051dd727d8e05b53d0c7b2e99036674e2cf5c8a2fc310",
        qualification_sha256="f51f34a698fa5bee10ca597ce18e1f4113de5454348ffd07d918f05885c12c34"),
    "mag_panama_military_base_final": dict(
        mode=1, providers=9, selection=AUTHORED,
        level_sha256="a1309fe4460d24ce93ed58f7015b71ae6658364e4c6f205e3d7f7b7c69b80d0c",
        clv_sha256="13cc5cfa6bd2eb335e44421125c00b7d05a7e43bdc60490b5d539f8f9260fb7f",
        qualification_sha256="69cff2515a122948c224c985bc7df41c120b1f4b603e483517609ef336df4b82"),
    # 2.12 authors a twelfth VOZ supply placement (11 in 1.0).
    "mag_voz_final": dict(
        mode=1, providers=12, selection=AUTHORED,
        level_sha256="4fb4c866e0597849baa086aa34edcfb864d5072630d82237f6bfc537fadac72e",
        clv_sha256="7c881beb633167fff39caef4a5dc968e4f9f822313f73ec35838c5b22a347b88",
        qualification_sha256="0338f69d4c4d03123ba50ee1ac021c409cf275200bde4a9576c91d70d9d07c6a"),
    "mag_baku_final": dict(
        mode=2, providers=20, selection=AUTHORED,
        level_sha256="d65df6f53bc824f574de5cd6be8abebe4bd552547ab2b3b8d0206fcaeead55d8",
        clv_sha256="be77631333ceb10beb67c8a8145b8cc902cbece3a75a35ef1ce68b502dd3247a",
        qualification_sha256="bbd5f882560388fb1568875567c1c38ba4fd835c4fd73b30767b845c5e9b2408"),
    "mag_canal_final": dict(
        mode=2, providers=20, selection=AUTHORED,
        level_sha256="29e2dce6365b51db54d12bc20a9de125faabf15b62f59f76bdb6853459ff0e8f",
        clv_sha256="68bfd55f0c0bb51bc1d48f81422c7f546a9f4869e976be74b4cdc59cb93abec4",
        qualification_sha256="6e588f736d6a7599f3a39f16daec39269fd4cdc688bf0c0e7c5dc0f97d447a0a"),
    "mag_unalaska_final": dict(
        mode=2, providers=21, selection=AUTHORED,
        level_sha256="dcac9bfe7bf8039876ecf8c961c136a0d6bebf57550f010ada00c11159e1c74c",
        clv_sha256="0744e8d0f7ae3eb2234ab907e6ae77e09ea06da65f2cd72924d41d9197b4ccbd",
        qualification_sha256="032e80db3158bdea0599381b7b5cff609158adfb8b6c3b971f7729a18341d737"),
    # Add-on levels (2.12 only; 4 and 5 are the worker's numbers for Escalation and Interdiction).
    "mag_3fsabotage_valor_final": dict(
        mode=4, providers=3, selection=AUTHORED,
        level_sha256="bb343069c200da1e6a53315f6291d92ac62942f740ddf9b50a2c379faec17c81",
        clv_sha256="64858e3f430c2703253da3ec297f98f4ab018439f7ae72c75291c1be61064a84",
        qualification_sha256="2c579d6f1cc6c6b5fa7d1179bbd8e8808728ec33c2b1ac0f80953fa593b0608a"),
    "mag_3fsabotage_raven_final": dict(
        mode=4, providers=3, selection=AUTHORED,
        level_sha256="37cc7bb20b834fe771788ebcd42bc9f90f34272a2e820d5a895b9e732405408c",
        clv_sha256="bc4987efcc9d66caecd59fc23ad2cc58b0b11672a7add891c7f2fcbef615a298",
        qualification_sha256="34d3148cd4988e748020cf809c0b52aa33f5c2ba95993e6131d676e2475c03c4"),
    "mag_3f_sabotage_sver_final": dict(
        mode=4, providers=3, selection=AUTHORED,
        level_sha256="9cf1d717dadb8f8162f0d4ff43c30ec7265fc165801507a2ee5a14fea8e96dda",
        clv_sha256="32a5f06ee17ac137c3d64a48ad2714d784e305899920eec2b43342e4a46da350",
        qualification_sha256="b048fbbb7feed272cb0722670dc424139c465b5739daa638d6d9bd99d0b06141"),
    "mag_interdiction_raven_final": dict(
        mode=5, providers=5, selection=AUTHORED,
        level_sha256="4a9e7e2d13e29fd95030ecb1cba75e81262ef563064b5bd41b1f1ac20cca587e",
        clv_sha256="bbb8149c4aa946f064c7f0c87adf6c5bfd8e3e72a647b53e41780e50e4b8f274",
        qualification_sha256="40201e57654203a6add2900c520152e92c0e0da67b53be26277fe3e3180b8e23"),
    "mag_interdiction_sver_final": dict(
        mode=5, providers=8, selection=AUTHORED,
        level_sha256="f8e0282501238dbe5ddc63e5f6605256c065a3642db5b94358f341dc50d4339e",
        clv_sha256="e3ff2fc6b205b0b2aeb884976ad84cf55fc0645439c7b945b357656884233449",
        qualification_sha256="ef0fc8297f1fc1b3b45947cd866a443d715d76c581baa693a85e8ea5f23d192a"),
    "mag_interdiction_valor_final": dict(
        mode=5, providers=9, selection=AUTHORED,
        level_sha256="c272f4dcf6c5008cc655f242219eee8f0d70d4c7f83b51318a22f27009b35382",
        clv_sha256="31027677e990469beed28cd0e2d979aeb3cc2473cf30dcaf5968210df9b3b6d9",
        qualification_sha256="1006ea89cf3adf693f1cb62737ed3e4ae3859382325f59647211c825ea7e26b5"),
}
BUILDS = ("v1", "v212")
CLASS = "SupplyPointObjectProperties"
QUALIFIED_START_TOLERANCE_M = 1.0
require, sha = SHARED["require"], SHARED["sha"]


def map_pins(map_name, build="v1"):
    require(build in BUILDS, f"unsupported build: {build}")
    if build == "v212":
        require(map_name in V212, f"unsupported retail map: {map_name}")
        return dict(V212[map_name], member=f"/run/mag/ps3/levels/{map_name}/{map_name}.clv")
    require(map_name in QUALIFIED and (map_name in SABOTAGE_MAPS) != (map_name in ACQDOM_MAPS),
            f"unsupported retail map: {map_name}")
    if map_name in SABOTAGE_MAPS:
        level = SABOTAGE_MAPS[map_name]
        mode, level_sha256, clv_sha256 = 0, level["level_sha256"], level["clv_sha256"]
    else:
        level = ACQDOM_MAPS[map_name]
        mode, level_sha256, clv_sha256 = level.mode, level.archive_sha, level.clv_sha
    pins = dict(QUALIFIED[map_name], mode=mode, level_sha256=level_sha256, clv_sha256=clv_sha256,
                member=f"/run/mag/ps3/levels/{map_name}/{map_name}.clv")
    require(pins["selection"] == (VISIBLE if mode == 0 else AUTHORED), "unsupported map selection")
    return pins


def values(fields):
    result = {field["name"]: field["value"] for field in fields}
    require(len(result) == len(fields), "duplicate authored fields")
    return result


def provider(row, definitions, selection=VISIBLE):
    definition = definitions.get(row["preceding_token"])
    if definition is None:
        return None
    fields = values(row["fields"])
    visible, frozen, snapped = (fields[key] for key in
                                ("IsVisible_M", "IsFrozen_M", "SnapToTerrain_M"))
    require(all(type(value) is bool for value in (visible, frozen, snapped)), "invalid placement flags")
    require(selection in (VISIBLE, AUTHORED), "unsupported provider selection")
    if selection == VISIBLE and (not visible or frozen or snapped):
        return None
    box = SHARED["box"](fields, HELPERS["euler_basis"])
    name = fields["Name"]
    require(isinstance(name, str) and re.fullmatch(r"0x[0-9a-f]{8}", name), "invalid instance name token")
    return {
        "source_offset": int(row["offset"], 16), "name_token": int(name, 16),
        "instance_sha256": row["source_sha256"],
        "definition_offset": definition["offset"], "definition_token": row["preceding_token"],
        "definition_sha256": definition["source_sha256"],
        "center": box["centre"], "euler_xyz_degrees": box["rotate_degrees"],
        "scales_xyz": box["scale"], "axes": box["axes"],
        "tick_rate_seconds": definition["tick_rate_seconds"],
        "tolerance_m": QUALIFIED_START_TOLERANCE_M,
    }


def validate_bindings(spawn_raw, collision_raw, map_name=DEFAULT_MAP, build="v1"):
    pins = map_pins(map_name, build)
    spawns = json.loads(spawn_raw)
    mode = spawns["match_profile"]["game_type"]
    require(spawns["active"]["map_name"] == map_name and type(mode) is int and mode == pins["mode"],
            f"spawn catalog must select {map_name} in mode {pins['mode']}")
    collision = json.loads(collision_raw)
    require(collision["format"] == "mag_collision_world"
            and collision["coordinate_space"] == "world"
            and collision["metadata"]["map_name"] == map_name,
            f"collision world must use {map_name} world coordinates")


def witness(map_name, pins, providers):
    """The selected placement identities on one level: the qualification a
    --build v212 catalog pins."""
    return {
        "schema_version": 1, "format": "mag_bot_resupply_qualification", "map": map_name,
        "mode": pins["mode"], "selection": pins["selection"],
        "level_sha256": pins["level_sha256"], "clv_sha256": pins["clv_sha256"],
        "providers": [{key: row[key] for key in ("source_offset", "name_token", "instance_sha256",
                                                  "definition_sha256")} for row in providers],
    }


def encode(value):
    return (json.dumps(value, indent=2, sort_keys=True, allow_nan=False) + "\n").encode()


def select(archive_raw, map_name, build="v1"):
    """Every qualified provider on one level, from the pinned archive and CLV."""
    pins = map_pins(map_name, build)
    require(sha(archive_raw) == pins["level_sha256"], f"wrong original {map_name} level archive")
    extractor = runpy.run_path(str(TOOLS / "build-retail-spawn-catalog.py"))["extractor"]()
    archive = extractor.Psarc(archive_raw)
    raw = archive.extract(archive.names.index(pins["member"]) + 1)
    require(sha(raw) == pins["clv_sha256"], f"wrong original {map_name} CLV")
    clv = extractor.retail_clv(raw)
    definitions = {}
    for match in SHARED["CLASS_HEADER"].finditer(raw):
        header = match.start()
        if match[1].decode() != CLASS or header < 16 or clv.u32(header - 16) != 7:
            continue
        token, end = clv.u32(header - 4), clv.u32(header - 8)
        require(token != 0 and token not in definitions and header < end <= len(raw),
                "ambiguous or invalid supply definition")
        fields, stop = clv.fields(match.end(), end)
        authored = values(fields)
        tick = authored["TickRate"]
        require(stop + 1 == end and authored["UsesNonUniformScale"] is True
                and type(tick) is float and math.isfinite(tick) and tick > 0,
                "invalid supply definition")
        definitions[token] = {"offset": header - 16, "source_sha256": sha(raw[header - 16:end]),
                              "tick_rate_seconds": tick}
    instances = clv.tables("InstanceProperties")
    providers = [row for instance in instances
                 if (row := provider(instance, definitions, pins["selection"])) is not None]
    if pins["selection"] == AUTHORED:
        # Every selected placement must be a depth-two child of an identity
        # parent, so its authored translation is its world position.
        nodes = HUMAN["prefab_paths"](clv, instances)
        paths = {int(row["offset"], 16): path for path, row in nodes.items()}
        for row in providers:
            path = paths.get(row["source_offset"])
            require(path is not None and len(path) == 2
                    and HUMAN["identity_parent"](clv, nodes[path[:1]]),
                    "supply placement requires an identity parent")
    require(len(providers) == pins["providers"],
            f"{map_name} must have {pins['providers']} qualified replacement providers")
    require(len({row["name_token"] for row in providers}) == len(providers),
            "ambiguous supply point name token")
    return pins, providers


def project(archive_raw, spawn_raw, collision_raw, map_name=DEFAULT_MAP, build="v1"):
    validate_bindings(spawn_raw, collision_raw, map_name, build)
    pins, providers = select(archive_raw, map_name, build)
    if build == "v212":
        require(sha(encode(witness(map_name, pins, providers))) == pins["qualification_sha256"],
                f"{map_name} selection differs from its 2.12 qualification")
    return {
        "schema_version": 1, "application_id": 20231, "map": map_name, "mode": pins["mode"],
        "spawn_sha256": sha(spawn_raw), "collision_sha256": sha(collision_raw),
        "source": {"archive_sha256": pins["level_sha256"], "clv_sha256": pins["clv_sha256"],
                   "qualification_sha256": pins["qualification_sha256"]},
        "providers": providers,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("--level-archive", "--spawn-catalog", "--collision-world", "--out"):
        parser.add_argument(name, required=True, type=Path)
    parser.add_argument("--map", choices=sorted(QUALIFIED.keys() | V212.keys()), default=DEFAULT_MAP,
                        help=f"retail map to project (default {DEFAULT_MAP})")
    parser.add_argument("--build", choices=BUILDS, default="v1",
                        help="source set: v1 (1.0 levels, default) or v212 (clean 2.12 level overlays)")
    parser.add_argument("--receipt", type=Path)
    parser.add_argument("--witness", type=Path,
                        help="also write the selection witness (the --build v212 qualification)")
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    try:
        files = [args.level_archive, args.spawn_catalog, args.collision_world, args.out]
        files += [path for path in (args.receipt, args.witness) if path is not None]
        require(len(set(path.resolve() for path in files)) == len(files), "input and outputs must be distinct")
        archive_raw = args.level_archive.read_bytes()
        rules = project(archive_raw, args.spawn_catalog.read_bytes(),
                        args.collision_world.read_bytes(), args.map, args.build)
        result = encode(rules)
        pins, providers = select(archive_raw, args.map, args.build)
        receipt = encode({"schema_version": 1, "catalog_sha256": sha(result),
                          "selection": pins["selection"], **rules["source"]})
        for path, content in ((args.out, result), (args.receipt, receipt),
                              (args.witness, encode(witness(args.map, pins, providers)))):
            if path is None:
                continue
            if args.check:
                require(path.read_bytes() == content, f"projected bytes differ from {path}")
            else:
                path.write_bytes(content)
    except (OSError, ValueError, KeyError, TypeError) as error:
        parser.exit(1, f"error: {error}\n")


if __name__ == "__main__":
    main()
