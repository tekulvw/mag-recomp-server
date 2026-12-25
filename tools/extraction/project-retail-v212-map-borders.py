#!/usr/bin/env python3
"""Project each team's map border from the 2.12 levels.

2.12 only (`--source-set retail-v2.12`): every level archive is a pinned `level:<map>` role of
that set, and nothing is read from v1.0 files.

A level's one `GameInfoObjectProperties` record names a border path per team:
`AttackerBoundary` (team 0), `DefenderBoundary` (team 1) and, on three-team levels,
`ThirdTeamBoundary` (team 2). A two-team level has no third field, or a zero token in it. The paths are in
the level's one table of path records, the same table that holds the helicopter flights (its
layout is described in `project-retail-domination-helo-paths.py`). The engine uses only the
X and Z of a border's knots, joined by straight lines and closed from the last knot to the
first; the heights and tangents are not used.

Writes one `mag_map_borders` document per level into `--output-dir`, named after the map, for
the `map_border` member of its match profiles. `--check` compares instead of writing.
"""
import argparse
import importlib.util
import json
from pathlib import Path
import runpy
import struct
import sys

TOOLS = Path(__file__).resolve().parent
sys.path.insert(0, str(TOOLS))
import source_sets  # noqa: E402

FORMAT = 'mag_map_borders'
SCHEMA_VERSION = 1
CLASS = 'GameInfoObjectProperties'
FIELDS = ('AttackerBoundary', 'DefenderBoundary', 'ThirdTeamBoundary')
WORLD_SIDE = 2048.0


def helo_paths():
    spec = importlib.util.spec_from_file_location('helo_paths', TOOLS / 'project-retail-domination-helo-paths.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


PATHS = helo_paths()
require, sha = PATHS.require, PATHS.sha


def encode(value):
    return (json.dumps(value, indent=1, allow_nan=False) + '\n').encode()


def class_token(clv, name):
    """The token the level uses for a property class, from the class's own records."""
    marker = struct.pack('>I', len(name) + 1) + name.encode() + b'\0'
    found, at = set(), 0
    while (at := clv.find(marker, at)) >= 0:
        # A version-7 property record: version, token, end, name token, object marker, class name.
        if at >= 24 and clv[at - 8:at] == bytes.fromhex('deadbeef00000003') \
                and clv[at - 24:at - 20] == struct.pack('>I', 7):
            found.add(struct.unpack_from('>I', clv, at - 20)[0])
        at += 1
    require(len(found) == 1, f'Expected one {name} class in the level, found {len(found)}')
    return found.pop()


def border_tokens(clv):
    """The level's border path tokens in team order."""
    level = runpy.run_path(str(TOOLS / 'extract-retail-spawns.py'))['retail_clv'](clv)
    token = class_token(clv, CLASS)
    level.tokens[token], level.byname[CLASS] = CLASS, token
    records = level.tables(CLASS)
    require(len(records) == 1, f'Expected one {CLASS} record in the level, found {len(records)}')
    fields = {row['name']: row for row in records[0]['fields']}
    tokens = []
    for name in FIELDS:
        # Levels older than the three-team mode have no third field at all.
        if name == FIELDS[2] and name not in fields:
            tokens.append(0)
            continue
        require(name in fields and fields[name]['type'] == 'util::Token', f'The level has no {name} token')
        tokens.append(int(fields[name]['raw_hex'], 16))
    require(tokens[0] and tokens[1], 'The level names no border for the attackers or the defenders')
    return tokens if tokens[2] else tokens[:2]


def outline(knots):
    """The closed X/Z outline of a border path, without repeated neighbours."""
    points = []
    for knot in knots:
        point = [knot[0], knot[2]]
        require(all(0. <= value <= WORLD_SIDE for value in point), 'Border knot outside the world square')
        if not points or points[-1] != point:
            points.append(point)
    if points[-1] == points[0]:
        points.pop()
    require(len(points) >= 3, 'Border path has fewer than three corners')
    area = sum(a[0] * b[1] - b[0] * a[1] for a, b in zip(points, points[1:] + points[:1]))
    require(area != 0., 'Border path encloses no area')
    return points


def project_level(map_name, clv):
    _, table = PATHS.path_table(clv)
    borders = []
    for team, token in enumerate(border_tokens(clv)):
        record = table.get(token)
        require(record is not None, f'{map_name}: {FIELDS[team]} 0x{token:08x} names a missing path')
        raw = clv[record['offset']:record['end'] - 4]
        borders.append({'team': team, 'path_token': token, 'source_record_sha256': sha(raw),
                        'outline_xz': outline(record['knots'])})
    return borders


def project(source_set, map_name, archive_raw):
    require(source_set == source_sets.V212, f'Map borders are projected for {source_sets.V212} only')
    archive_sha, clv = PATHS.level_clv(source_set, map_name, archive_raw)
    return {'format': FORMAT, 'schema_version': SCHEMA_VERSION, 'source_set': source_set, 'map_name': map_name,
            'source': {'level_archive_sha256': archive_sha, 'level_clv_sha256': sha(clv)},
            'borders': project_level(map_name, clv)}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source_sets.add_argument(parser)
    parser.add_argument('--level', action='append', required=True, metavar='MAP=ARCHIVE',
                        help='a pinned 2.12 level archive (repeat for more maps)')
    parser.add_argument('--output-dir', type=Path, required=True, help='an existing private directory')
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    try:
        paths = {}
        for value in args.level:
            name, _, path = value.partition('=')
            require(name and path and name not in paths, f'Invalid or repeated --level {value!r}')
            require(source_sets.has_level(args.source_set, name), f'{args.source_set} pins no level {name}')
            paths[name] = Path(path)
        outputs = {name: encode(project(args.source_set, name, path.read_bytes())) for name, path in paths.items()}
        for name, output in outputs.items():
            target = args.output_dir / f'{name}--borders.json'
            if args.check:
                require(target.read_bytes() == output, f'{name}: projected borders differ')
            else:
                with target.open('xb') as stream:
                    stream.write(output)
        print(json.dumps({'outputs': {name: sha(output) for name, output in outputs.items()}, 'check': args.check}))
    except (AssertionError, KeyError, OSError, ValueError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')


if __name__ == '__main__':
    main()
