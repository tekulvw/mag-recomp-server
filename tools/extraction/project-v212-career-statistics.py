"""Make the private SVO field-name map from pinned retail 2.12 inputs."""
import argparse
import hashlib
import json
from pathlib import Path
import struct

ELF = "705a6ec6a25458b2401b869e75e2904597304e2c06d9534a171a1dcd54aca2b3"
RULES = "a7e9c99b50e9fe920ce5ef2d89bfa035250632b004af70b64577a79441e0edee"
ITEMS = "2ab9706c8a74ade3af109cec40f40fc27ee08d366f92478952ba6e99de8529d5"
WEAPONS = "47835d84c079a58f22aa0e12a6c4f023dc31e5191a42807dfe5717f2da606608"
MEMBER = "8950038ec97a3ddc82d160ed0c13abca32a6c7d4c11e2e7a2c1b28ab647b438a"


def project(keys, rows):
    labels = {}
    for row in rows:
        label = row.get("SVO")
        if not label or row["Stat"] not in keys:
            continue  # dividers and four helpers without 1793 IDs
        stat = keys[row["Stat"]]
        if not 1 <= stat <= 137 or stat in labels or label in labels.values():
            raise ValueError("duplicate or invalid career statistic")
        labels[stat] = label
    return json.dumps(labels, sort_keys=True, separators=(",", ":")).encode("ascii")


def weapon_labels(groups, items, prefixes, suffixes):
    """Join by authored name. No positional guesses for missing items."""
    result = []
    for prefix in prefixes:
        rows = groups[prefix.split()[0].title() + "_Weapons"]
        for index in range(len(rows)):
            key = rows[f"MagWeaponStatsInfo{index}"]["WeaponId"].casefold()
            refs = [ref for ref, item in items.items() if (item["name"] or "").casefold() == key]
            if len(refs) > 1:
                raise ValueError("ambiguous weapon identity")
            item = None
            if refs:
                namespace, ordinal = refs[0].split(":")
                faction = int(namespace.removeprefix("FactionItemList"))
                # The same 2.12 inventory identity as ItemCatalog.
                item = (faction << 10) + int(ordinal) + (50 if faction else 0)
            result.append({"item": item, "names": [f"{prefix}{index} {suffix}" for suffix in suffixes]})
    return result


def read(path, digest):
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError("expected pinned retail 2.12 input")
    return data


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for flag in ("elf", "rules", "items", "output"):
        parser.add_argument("--" + flag, type=Path, required=True)
    args = parser.parse_args()
    image = read(args.elf, ELF)
    keys = {}
    for stat in range(138):
        pointer, = struct.unpack_from(">I", image, 0x15FCD4C + 4 * stat)
        start = pointer - 0x10000
        keys[image[start:image.index(0, start)].decode("ascii")] = stat
    resources = json.loads(read(args.rules, RULES))["resources"]
    resource = resources["scripts/character_stats.zpr"]
    if resource["sha256"] != MEMBER:
        raise ValueError("wrong 2.12 character statistics resource")
    rows = resource["parameters"]["CharacterStatsInfoTable"]["Stats"]
    labels = json.loads(project(keys, rows))
    extras = [r["SVO"] for r in rows if r.get("SVO") and r["Stat"] not in keys]
    weapons = resources["scripts/weapon_stats.zpr"]
    if weapons["sha256"] != WEAPONS:
        raise ValueError("wrong 2.12 weapon statistics resource")
    parts = [part.decode("ascii") for part in image[0x1258C80:0x1258CD8].split(bytes(1)) if part]
    fields = weapon_labels(weapons["parameters"]["MagWeaponStatsInfoTable"],
                           json.loads(read(args.items, ITEMS))["items"], parts[:3], parts[3:])
    if (len(labels), len(extras), len(parts), len(fields)) != (130, 4, 7, 113):
        raise ValueError("unexpected career label coverage")
    output = json.dumps({"characters": labels, "extras": extras, "weapons": fields},
                        sort_keys=True, separators=(",", ":")).encode("ascii")
    with args.output.open("xb") as stream:
        stream.write(output)
    print(len(output), hashlib.sha256(output).hexdigest())


if __name__ == "__main__":
    main()
