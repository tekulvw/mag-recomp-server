#!/usr/bin/env python3
"""Project the authored Helo flight paths of the 2.12 Domination levels.

`--source-set` is required. Only retail-v2.12 has a public producer: the v1.0 path receipt
came from private native proofs and is not reproduced here.

Each Helo spawn point (`SpawnPointProperties.SPType` 4) of a level names its flight path
(`AircraftPath`), the knot it drops its passengers at (`DropPointIndex`) and its inbound and
outbound flight times (`InboundFlightTime`, `OutboundFlightTime`). The level CLV carries the
paths in one count-prefixed table of records:

    token u32, knot count u32, parameter end f32 (1.0), knot count x parameter f32,
    knot count x (position xyz f32, parameter f32, tangent xyz f32, tangent time f32),
    terminator u32 (0)

The parameters rise strictly from 0.0 to the parameter end; each knot repeats its own
parameter. The tool finds the one table whose records all satisfy that layout, and refuses a
level with none, several, a Helo path missing from it or a knot whose two parameters differ.
Inputs are the set's pinned clean level overlays; nothing is read from v1.0 files.
"""
import argparse
import hashlib
import json
import math
from pathlib import Path
import re
import runpy
import struct
import sys

TOOLS = Path(__file__).resolve().parent
sys.path.insert(0, str(TOOLS.parent / 'collision'))
sys.path.insert(0, str(TOOLS))
from archive import Psarc  # noqa: E402
import source_sets  # noqa: E402

SCHEMA = 'mag_private_retail_domination_helo_paths_v1'
MAPS = ('mag_baku_final', 'mag_canal_final', 'mag_unalaska_final')
HELO = 4
MAX_KNOTS = 128
MAX_PATHS = 256
RECORD_HEAD = b'\x3f\x80\x00\x00\x00\x00\x00\x00'  # parameter end 1.0, then the first parameter 0.0


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def encode(value):
    return (json.dumps(value, indent=1, sort_keys=True, allow_nan=False) + '\n').encode()


def path_record(clv, offset):
    """One path record at `offset`, or None when the bytes there are not one."""
    if offset + 16 > len(clv):
        return None
    token, count = struct.unpack_from('>II', clv, offset)
    if not 2 <= count <= MAX_KNOTS or offset + 12 + 36 * count + 4 > len(clv):
        return None
    end = struct.unpack_from('>f', clv, offset + 8)[0]
    parameters = struct.unpack_from(f'>{count}f', clv, offset + 12)
    at = offset + 12 + 4 * count
    knots = [struct.unpack_from('>8f', clv, at + 32 * index) for index in range(count)]
    terminator = struct.unpack_from('>I', clv, at + 32 * count)[0]
    if (end != 1.0 or parameters[0] != 0.0 or parameters[-1] != end or terminator != 0
            or not all(a < b for a, b in zip(parameters, parameters[1:]))
            or not all(math.isfinite(value) for knot in knots for value in knot)):
        return None
    return {'token': token, 'offset': offset, 'parameters': parameters, 'knots': knots,
            'end': at + 32 * count + 4}


def path_table(clv):
    """The one count-prefixed table of path records in a CLV: {token: record}."""
    tables = []
    for match in re.finditer(re.escape(RECORD_HEAD), clv):
        start = match.start() - 8
        if start < 4:
            continue
        count = struct.unpack_from('>I', clv, start - 4)[0]
        if not 1 <= count <= MAX_PATHS:
            continue
        records, cursor = [], start
        for _ in range(count):
            record = path_record(clv, cursor)
            if record is None:
                break
            records.append(record)
            cursor = record['end']
        if len(records) == count:
            tables.append((start - 4, records))
    require(len(tables) == 1, f'Expected one Helo path table in the level, found {len(tables)}')
    offset, records = tables[0]
    by_token = {record['token']: record for record in records}
    require(len(by_token) == len(records), 'Duplicate path token in the level path table')
    return offset, by_token


def helo_points(clv):
    """Authored Helo spawn points: [{point_token, path_token, drop index, flight seconds, team, vehicle}]."""
    spawns = runpy.run_path(str(TOOLS / 'extract-retail-spawns.py'))
    level = spawns['retail_clv'](clv)
    definitions = {row['name_token']: row for row in level.tables('SpawnPointProperties')}
    points = []
    for instance in level.tables('InstanceProperties'):
        definition = definitions.get(instance['preceding_token'])
        if definition is None:
            continue
        fields = {row['name']: row for row in definition['fields']}
        if fields['SPType']['value'] != HELO:
            continue
        name = {row['name']: row for row in instance['fields']}['Name']
        times = [fields[key]['value'] for key in ('InboundFlightTime', 'OutboundFlightTime')]
        require(all(type(value) is float and 0. < value <= 60. for value in times), 'Invalid Helo flight time')
        points.append({'point_token': int(name['raw_hex'], 16), 'path_token': int(fields['AircraftPath']['raw_hex'], 16),
                       'authored_drop_point_index': fields['DropPointIndex']['value'],
                       'inbound_flight_seconds': times[0], 'outbound_flight_seconds': times[1],
                       'team': fields['Team']['value'], 'vehicle_type_token': int(fields['VehicleType']['raw_hex'], 16),
                       'definition_offset': definition['offset'], 'instance_offset': instance['offset']})
    require(points, 'Level authors no Helo spawn point')
    require(len({row['point_token'] for row in points}) == len(points), 'Duplicate Helo spawn point token')
    return points


def project_level(map_name, clv):
    table_offset, table = path_table(clv)
    paths = []
    for point in sorted(helo_points(clv), key=lambda row: row['point_token']):
        record = table.get(point['path_token'])
        require(record is not None, f'{map_name}: Helo point 0x{point["point_token"]:08x} names a missing path')
        knots = record['knots']
        require(all(knot[3] == parameter for knot, parameter in zip(knots, record['parameters'])),
                f'{map_name}: path 0x{record["token"]:08x} knot parameters differ from its parameter list')
        drop = point['authored_drop_point_index']
        require(type(drop) is int and 0 < drop < len(knots) - 1, f'{map_name}: invalid Helo drop point index')
        raw = clv[record['offset']:record['end'] - 4]
        paths.append({
            'point_token': point['point_token'], 'path_token': record['token'],
            'team': point['team'], 'vehicle_type_token': point['vehicle_type_token'],
            'authored_drop_point_index': drop,
            'inbound_flight_seconds': point['inbound_flight_seconds'],
            'outbound_flight_seconds': point['outbound_flight_seconds'],
            'knots': [{'position_xyz': list(knot[0:3]), 'normalized_parameter': knot[3],
                       'tangent_xyz': list(knot[4:7]), 'tangent_time_wire': knot[7]} for knot in knots],
            'source_clv_offset': record['offset'], 'source_record_bytes': len(raw),
            'source_record_sha256': sha(raw),
            'spawn_definition_offset': point['definition_offset'], 'spawn_instance_offset': point['instance_offset']})
    return {'map': map_name, 'level_clv_sha256': sha(clv), 'path_table_offset': table_offset,
            'path_table_records': len(table), 'paths': paths}


def level_clv(source_set, map_name, archive_raw):
    """The pinned CLV of a pinned level archive."""
    archive_sha = source_sets.check_level(source_set, map_name, archive_raw)
    archive = Psarc(archive_raw)
    members = [(index, name) for index, name in enumerate(archive.names, 1) if name.endswith('.clv')]
    require(len(members) == 1, f'{map_name}: expected one CLV member')
    clv = archive.extract(members[0][0])
    require(sha(clv) == source_sets.level_clv(source_set, map_name), f'{map_name}: CLV is not the {source_set} source')
    return archive_sha, clv


def project(source_set, levels):
    """levels: {map name: level archive bytes} for the three Domination maps."""
    require(source_set == source_sets.V212,
            f'{source_set} Helo paths have no public producer; only {source_sets.V212} is supported')
    require(sorted(levels) == sorted(MAPS), 'Expected the Baku, Canal and Unalaska level archives')
    maps = []
    for map_name in MAPS:
        archive_sha, clv = level_clv(source_set, map_name, levels[map_name])
        row = project_level(map_name, clv)
        row['level_archive_sha256'] = archive_sha
        maps.append(row)
    return {'schema': SCHEMA, 'source_set': source_set, 'maps': maps,
            'record_layout': 'token, knot count, parameter end, parameters, knots (position, parameter, '
                             'tangent, tangent time), terminator; one count-prefixed table per level',
            'spawn_fields': ['SPType', 'AircraftPath', 'DropPointIndex', 'InboundFlightTime', 'OutboundFlightTime',
                             'Team', 'VehicleType']}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source_sets.add_argument(parser)
    parser.add_argument('--level', action='append', default=[], metavar='MAP=ARCHIVE',
                        help='a pinned clean level overlay (repeat for Baku, Canal and Unalaska)')
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    try:
        paths = {}
        for value in args.level:
            name, _, path = value.partition('=')
            require(name and path and name not in paths, f'Invalid or repeated --level {value!r}')
            paths[name] = Path(path)
        require(args.output.resolve() not in {path.resolve() for path in paths.values()},
                'Output must not replace an input')
        output = encode(project(args.source_set, {name: path.read_bytes() for name, path in paths.items()}))
        if args.check:
            require(args.output.read_bytes() == output, 'Projected Helo paths differ')
        else:
            with args.output.open('xb') as stream:
                stream.write(output)
        print(json.dumps({'output_sha256': sha(output), 'check': args.check}))
    except (KeyError, OSError, ValueError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')


if __name__ == '__main__':
    main()
