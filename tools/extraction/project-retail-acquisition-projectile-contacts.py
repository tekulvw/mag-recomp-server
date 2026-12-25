#!/usr/bin/env python3
"""Build optional Acquisition projectile contact bindings from qualified owner inputs.

`--source-set` is required. retail-v1.0 keeps the original path (an owner contact qualification
and the v1.0 native filter receipt). retail-v2.12 derives everything from 2.12 inputs; behaviour,
in our own words:
- Row 23 (projectile contact layer) is layer 0 plus every layer the 2.12 collision filter rows pair
  with layer 23 (`project-retail-collision-filter-rows.py --source-set retail-v2.12`), and must equal
  that document's own row 23.
- Sequence contacts are every distinct (source, neutral, collision tag) resource of the map's 2.12
  sequence index; a pack's part IDs are the instance IDs of its neutral pack (`<source>.json`
  beside the index, whose bytes must hash to the neutral SHA-256). Tags must be 9, 11 or 29.
- The static world must be the map's 2.12 world (its metadata names the map and the pinned 2.12
  CLV); the dynamic catalog must not be a v1.0 catalog.
- `--mode domination` adds the hospital rows (operational body of each faction from the 2.12
  hospital hulk document) and the Helo rows (each faction's body shapes from the 2.12 Helo models
  document), all on the 2.12 vehicle contact layer.
- A derivation proof is written beside the contacts; `proof_sha256` names it.
"""
import argparse
import hashlib
import json
from pathlib import Path
import re
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import source_sets  # noqa: E402

V212 = source_sets.V212
# The v1.0 dynamic body catalog (deployed byte-identical on early 2.12 bundles); never a 2.12 input.
V1_DYNAMIC_CATALOG_SHA256 = "fb5fd08d232fc81ca8544cb865ca03442b729cad3e033fe959bbe32ae23262f3"
CONTACT_LAYER = 23
VEHICLE_LAYER = 22
SEQUENCE_TAGS = (9, 11, 29)

def sha(path):
    hasher = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            hasher.update(block)
    return hasher.hexdigest()


def read(path, limit=2 * 1024 * 1024):
    with path.open("rb") as stream:
        raw = stream.read(limit + 1)
    if len(raw) > limit:
        raise ValueError(f"contact projection input too large: {path}")
    return json.loads(raw)


def require(condition, message):
    if not condition:
        raise ValueError(message)


def digest(value):
    return isinstance(value, str) and re.fullmatch("[0-9a-f]{64}", value) is not None


def project(map_name, qualification, filter_receipt, static_world, static_receipt,
            dynamic_catalog, sequence_index):
    proof = read(qualification)
    selected = proof["maps"][map_name]
    static = read(static_receipt)
    source_index = read(sequence_index)
    native_filters = read(filter_receipt)
    require(proof["native_filter_rows_receipt_sha256"] == sha(filter_receipt),
            "original filter receipt pin mismatch")
    allowed = {0}
    for a, b in native_filters["initial_filter_enable_pairs"]:
        require(type(a) is int and type(b) is int and 0 <= a < 32 and 0 <= b < 32,
                "invalid original filter layer")
        if a == 23:
            allowed.add(b)
        elif b == 23:
            allowed.add(a)
    filter_row23 = sum(1 << layer for layer in allowed)
    require(proof["row23"] == f"{filter_row23:#010x}", "contact filter row mismatch")
    require(static["map_name"] == source_index["map"] == map_name, "contact map mismatch")
    require(
        static["source_archive_sha256"] == source_index["level_archive_sha256"]
        and digest(static["source_elf_sha256"])
        and static["source_elf_sha256"] == native_filters["retail_sha256"],
        "contact archive or ELF lineage mismatch",
    )
    require(
        selected["static_receipt_sha256"] == sha(static_receipt)
        and selected["static_world_sha256"] == static["world_sha256"] == sha(static_world)
        and selected["sequence_index_sha256"] == sha(sequence_index)
        and selected["physics_sha256"] == source_index["physics_sha256"]
        and proof["dynamic_catalog_sha256"] == sha(dynamic_catalog),
        "contact source pins mismatch",
    )
    source_keys = {
        (row["source_sha256"], row["neutral_sha256"], row["collision_tag"])
        for group in source_index["resources"].values()
        for row in group
    }
    qualified = {}
    for pack in selected["sequence"]:
        source, neutral, root, parts = (
            pack[key] for key in ("source_sha256", "neutral_sha256", "root", "part_ids")
        )
        key = (source, neutral, root)
        require(
            digest(source) and digest(neutral) and root in (9, 11, 29)
            and parts and all(isinstance(part, str) and part.strip() for part in parts)
            and sorted(set(parts)) == parts and key not in qualified,
            "invalid qualified Sequence inventory",
        )
        qualified[key] = {
            "binding": {
                "source_sha256": source, "neutral_sha256": neutral,
                "collision_tag": root, "part_ids": parts,
            },
            "contact": {"root_filter_info": root, "child_filter_info": 0, "convex_radius": 0.0},
        }
    require(qualified and qualified.keys() == source_keys, "contact Sequence inventory mismatch")
    return {
        "schema": "mag_acquisition_projectile_contacts_v1",
        "mode": 1,
        "map_name": map_name,
        "retail_elf_sha256": static["source_elf_sha256"],
        "proof_sha256": sha(qualification),
        "static_world_sha256": static["world_sha256"],
        "dynamic_catalog_sha256": proof["dynamic_catalog_sha256"],
        "static_coverage_policy": "represented_reference_pose",
        "ground_phantom_roots": ["wheel"],
        "filter_row23": filter_row23,
        "sequence": [qualified[key] for key in sorted(qualified)],
    }


def read_raw(path, limit=64 * 1024 * 1024):
    with path.open("rb") as stream:
        raw = stream.read(limit + 1)
    require(len(raw) <= limit, f"contact projection input too large: {path}")
    return raw


def hexsha(raw):
    return hashlib.sha256(raw).hexdigest()


def v212_row23(filter_raw):
    """Row 23 from the 2.12 collision filter rows: layer 0 plus every layer paired with 23."""
    rows = json.loads(filter_raw)
    provenance = rows.get("provenance", {})
    require(rows.get("format") == "mag_retail_collision_filter_rows" and provenance.get("source_set") == V212
            and provenance.get("retail_elf_sha256") == source_sets.identity(V212, "engine"),
            "expected the 2.12 collision filter rows")
    allowed = {0}
    for a, b in rows["enable_pairs"]:
        require(type(a) is int and type(b) is int and 0 <= a < 32 and 0 <= b < 32, "invalid filter layer")
        if a == CONTACT_LAYER:
            allowed.add(b)
        elif b == CONTACT_LAYER:
            allowed.add(a)
    row = sum(1 << layer for layer in allowed)
    require(rows["filter_rows"][CONTACT_LAYER] == row, "2.12 filter row 23 disagrees with its enable pairs")
    return row, provenance["retail_elf_sha256"]


def v212_sequence(index_raw, packs_dir, map_name):
    index = json.loads(index_raw)
    require(index.get("map") == map_name
            and index.get("level_archive_sha256") == source_sets.identity(V212, source_sets.level_role(map_name)),
            "sequence index is not the 2.12 level")
    rows = {}
    for group in index["resources"].values():
        for row in group:
            key = (row["source_sha256"], row["neutral_sha256"], row["collision_tag"])
            require(digest(key[0]) and digest(key[1]) and key[2] in SEQUENCE_TAGS, "invalid sequence resource")
            rows[key] = None
    require(rows, "no 2.12 sequence resources")
    result = []
    for source, neutral, tag in sorted(rows):
        pack_raw = read_raw(packs_dir / f"{source}.json")
        require(hexsha(pack_raw) == neutral, f"sequence pack {source[:12]} differs from its neutral digest")
        pack = json.loads(pack_raw)
        parts = sorted({instance["id"] for instance in pack["instances"]})
        require(parts and all(isinstance(part, str) and part.strip() for part in parts), "invalid pack parts")
        result.append({"binding": {"source_sha256": source, "neutral_sha256": neutral, "collision_tag": tag,
                                   "part_ids": parts},
                       "contact": {"root_filter_info": tag, "child_filter_info": 0, "convex_radius": 0.0}})
    return result, index["physics_sha256"]


def v212_static(world_raw, map_name):
    metadata = json.loads(world_raw)["metadata"]
    clv = source_sets.level_clv(V212, map_name)
    require(metadata.get("map_name") == map_name and metadata.get("build") == "retail-bcus98110-02.12"
            and any(clv in str(line) for line in metadata.get("provenance", [])),
            "static world is not the map's 2.12 world")
    return hexsha(world_raw)


def domination_rows(hulks_raw, helo_raw):
    """Hospital and Helo contact rows from the 2.12 hospital hulk and Helo model documents. Without
    Helo models there are no Helo rows: the contacts of a `core_without_helo_insertion` configuration,
    which has no Helo bodies."""
    hulks = json.loads(hulks_raw)
    hospital, helo = [], []
    for faction in range(3):
        operational = hulks["factions"][str(faction)]["operational"]
        require(operational["layer"] == VEHICLE_LAYER and digest(operational["packfile_sha256"]),
                "unexpected 2.12 hospital operational body")
        hospital.append({"binding": {"asset_sha256": hexsha(hulks_raw), "faction": faction,
                                     "packfile_sha256": operational["packfile_sha256"],
                                     "part_ids": [operational["body_local"]["id"]]},
                         "contact": {"root_filter_info": VEHICLE_LAYER, "child_filter_info": 0,
                                     "convex_radius": 0.0}})
    if helo_raw is None:
        return hospital, helo
    helos = json.loads(helo_raw)
    require(helos.get("collision_layer") == VEHICLE_LAYER, "unexpected 2.12 Helo contact layer")
    for faction, label in enumerate(("Valor", "Raven", "SVER")):
        variant = helos["variants"][label]
        parts = sorted({shape["shape_id"] for shape in variant["body_local"]})
        require(parts and digest(variant["packfile_sha256"]), "unexpected 2.12 Helo body")
        helo.append({"binding": {"asset_sha256": hexsha(helo_raw), "faction": faction,
                                 "packfile_sha256": variant["packfile_sha256"], "part_ids": parts},
                     "contact": {"root_filter_info": VEHICLE_LAYER, "child_filter_info": 0, "convex_radius": 0.0}})
    return hospital, helo


def project_v212(map_name, mode, filter_raw, world_raw, dynamic_raw, index_raw, packs_dir,
                 hulks_raw=None, helo_raw=None):
    hospital_turrets = Path(__file__).with_name("project-retail-hospital-turrets.py")
    refuse = __import__("runpy").run_path(str(hospital_turrets))["refuse_v1"]
    for raw, what in ((filter_raw, "filter rows"), (index_raw, "sequence index"), (dynamic_raw, "dynamic catalog"),
                      (hulks_raw or b"", "hospital hulks"), (helo_raw or b"", "Helo models")):
        refuse(raw, "2.12 " + what)
    dynamic_sha = hexsha(dynamic_raw)
    dynamic = json.loads(dynamic_raw)
    require(dynamic_sha != V1_DYNAMIC_CATALOG_SHA256 and dynamic.get("format") == "mag_dynamic_bodies",
            "dynamic catalog is not a 2.12 catalog")
    row23, engine = v212_row23(filter_raw)
    sequence, physics = v212_sequence(index_raw, packs_dir, map_name)
    world_sha = v212_static(world_raw, map_name)
    proof = {"format": "mag_v212_projectile_contact_derivation", "schema_version": 1, "source_set": V212,
             "map_name": map_name, "mode": mode, "retail_elf_sha256": engine,
             "filter_rows_sha256": hexsha(filter_raw), "filter_row23": f"{row23:#010x}",
             "sequence_index_sha256": hexsha(index_raw), "physics_sha256": physics,
             "level_archive_sha256": source_sets.identity(V212, source_sets.level_role(map_name)),
             "level_clv_sha256": source_sets.level_clv(V212, map_name),
             "static_world_sha256": world_sha, "dynamic_catalog_sha256": dynamic_sha,
             "rules": ["row 23 = layer 0 plus every layer the 2.12 filter pairs with layer 23",
                       "sequence = every distinct sequence index resource; parts = its neutral pack's instance IDs",
                       "contacts use the resource's collision tag as root filter, child 0, no convex radius"]}
    result = {"schema": "mag_acquisition_projectile_contacts_v1", "map_name": map_name,
              "retail_elf_sha256": engine, "static_world_sha256": world_sha, "dynamic_catalog_sha256": dynamic_sha,
              "static_coverage_policy": "represented_reference_pose", "ground_phantom_roots": ["wheel"],
              "filter_row23": row23, "sequence": sequence}
    if mode == "domination":
        require(hulks_raw is not None, "Domination needs hospital hulks")
        hospital, helo = domination_rows(hulks_raw, helo_raw)
        proof.update(hospital_hulks_sha256=hexsha(hulks_raw),
                     helo_models_sha256=hexsha(helo_raw) if helo_raw is not None else None)
        # The Domination document has no filter row (the worker takes it from the configuration's filters).
        del result["filter_row23"]
        result.update(schema="mag_domination_projectile_contacts_v1", hospital=hospital, helo=helo)
    else:
        require(hulks_raw is None and helo_raw is None, "hospital and Helo rows are Domination inputs")
        result["mode"] = 1
    proof_raw = (json.dumps(proof, indent=2, sort_keys=True, allow_nan=False) + "\n").encode()
    result["proof_sha256"] = hexsha(proof_raw)
    return result, proof_raw


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source_sets.add_argument(parser)
    parser.add_argument("--map", required=True)
    parser.add_argument("--mode", choices=("acquisition", "domination"), default="acquisition",
                        help="2.12 only: domination adds hospital and Helo rows")
    for name in ("qualification", "filter-receipt", "static-receipt", "filter-rows", "sequence-packs",
                 "hospital-hulks", "helo-models", "proof-output"):
        parser.add_argument(f"--{name}", type=Path)
    for name in ("static-world", "dynamic-catalog", "sequence-index", "output"):
        parser.add_argument(f"--{name}", required=True, type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    outputs = [args.output]
    if args.source_set == V212:
        if args.qualification or args.filter_receipt or args.static_receipt:
            parser.error("retail-v2.12 derives its contacts; --qualification/--filter-receipt/--static-receipt are v1.0")
        if args.filter_rows is None or args.proof_output is None:
            parser.error("retail-v2.12 requires --filter-rows and --proof-output")
        try:
            result, proof_raw = project_v212(
                args.map, args.mode, read_raw(args.filter_rows), read_raw(args.static_world),
                read_raw(args.dynamic_catalog), read_raw(args.sequence_index),
                args.sequence_packs or args.sequence_index.parent,
                read_raw(args.hospital_hulks) if args.hospital_hulks else None,
                read_raw(args.helo_models) if args.helo_models else None)
        except (KeyError, OSError, TypeError, ValueError) as error:
            parser.exit(1, f"{parser.prog}: {error}\n")
        outputs.append(args.proof_output)
        rendered = [(json.dumps(result, indent=2, sort_keys=True, allow_nan=False) + "\n").encode(), proof_raw]
    else:
        if args.mode != "acquisition" or args.filter_rows or args.hospital_hulks or args.helo_models:
            parser.error("--mode domination, --filter-rows and hospital/Helo inputs are for retail-v2.12")
        if not (args.qualification and args.filter_receipt and args.static_receipt):
            parser.error("retail-v1.0 requires --qualification, --filter-receipt and --static-receipt")
        result = project(args.map, args.qualification, args.filter_receipt, args.static_world,
                         args.static_receipt, args.dynamic_catalog, args.sequence_index)
        rendered = [(json.dumps(result, indent=2, sort_keys=True, allow_nan=False) + "\n").encode()]
    if len(rendered[0]) > 512 * 1024:
        raise ValueError("contact projection output too large")
    for path, raw in zip(outputs, rendered):
        if args.check:
            require(path.read_bytes() == raw, "contact projection differs")
        else:
            with path.open("xb") as output:
                output.write(raw)


if __name__ == "__main__":
    main()
