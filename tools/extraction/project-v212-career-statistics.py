"""Make the private SVO field-name map from two pinned retail 2.12 inputs."""
import argparse
import hashlib
import json
from pathlib import Path
import struct

ELF = "705a6ec6a25458b2401b869e75e2904597304e2c06d9534a171a1dcd54aca2b3"
RULES = "a7e9c99b50e9fe920ce5ef2d89bfa035250632b004af70b64577a79441e0edee"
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


def read(path, digest):
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError("expected pinned retail 2.12 input")
    return data


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for flag in ("elf", "rules", "output"):
        parser.add_argument("--" + flag, type=Path, required=True)
    args = parser.parse_args()
    image = read(args.elf, ELF)
    keys = {}
    for stat in range(138):
        pointer, = struct.unpack_from(">I", image, 0x15FCD4C + 4 * stat)
        start = pointer - 0x10000
        keys[image[start:image.index(0, start)].decode("ascii")] = stat
    resource = json.loads(read(args.rules, RULES))["resources"]["scripts/character_stats.zpr"]
    if resource["sha256"] != MEMBER:
        raise ValueError("wrong 2.12 character statistics resource")
    output = project(keys, resource["parameters"]["CharacterStatsInfoTable"]["Stats"])
    with args.output.open("xb") as stream:
        stream.write(output)
    print(len(output), hashlib.sha256(output).hexdigest())


if __name__ == "__main__":
    main()
