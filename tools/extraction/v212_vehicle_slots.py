#!/usr/bin/env python3
"""The server's own numbering of 2.12 ground vehicles, helos and emplacements/hospitals.

Why a rule and not a census. In the 2.12 client (705a6ec6) the creator of a ground vehicle (family
1), helo (2) or emplacement/hospital (14) names its index, and the creator is our server. The client
accepts any free index of its pool, authors no index for them, and checks no bound: an index past the
pool makes it read outside it. A census of those pools therefore only reads our own numbering back.
What must match the client is the vehicle's `spawnpoint` field: the client's own family-39 slot of the
authored spawn point, by which it binds the vehicle to that point (and objectives find the vehicle).
Those slots are level data and come from the pool census.

The rule (`RULE_TEXT`) is our choice, not a retail fact. It gives every authored vehicle spawn point of
a map one index, so it is the same for every faction row of the map, and it keeps the index of a point
whose vehicle a mode or a faction does not create. Nobody may read a role, faction or wave from an
index: the role is the row's `spawn_type`.

`build` writes the map's `mag_v212_server_vehicle_slots` layer from the 2.12 authored spawn extraction
(`extract-retail-spawns.py --source-set retail-v2.12`) and one or more census spawn layers of the map
(`mag_v212_spawn_pool_bindings`, any rows). It refuses a spawn point the census does not have, a point
whose slot differs between rows, more points than the client's pool holds, a v1.0 input, and a census
in which the client created a vehicle or emplacement itself (then its slot would not be ours to name).
`--first-index FAMILY=N` starts a family elsewhere: a lab numbering, marked as one in the layer, to show
that the client accepts another numbering.

`confirm` compares a layer with what a client did with it: the spawn point links and pool slots of a
census spawn layer taken while the server used the layer.

The other projectors read a layer with `vehicle_slots` and `match`.
"""

import argparse
import hashlib
import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import source_sets  # noqa: E402
import v212_census  # noqa: E402

LAYER = 'mag_v212_server_vehicle_slots'
BASIS = 'server_rule'
RULE_ID = 'ascending_spawn_slot_v1'
RULE_TEXT = ('Per map and family, the authored 2.12 spawn points whose spawn type creates that family are '
             'sorted by their family-39 slot, ascending, and numbered consecutively from the first index '
             '(0 unless a lab numbering says otherwise). Our server names the index; the 2.12 client accepts '
             'any free index of its pool.')
V212 = source_sets.V212
SPAWN_FAMILY = v212_census.SPAWN_FAMILY
# family name -> 2.12 client family, pool capacity (the client does not check it), and the authored
# spawn types whose points create it: 3 APC, 7 motor pool, 9 Escort; 4 helo; 8 field hospital.
FAMILIES = {
    'ground': {'client_entity_family': 1, 'capacity': 32, 'spawn_types': [3, 7, 9]},
    'helo': {'client_entity_family': 2, 'capacity': 8, 'spawn_types': [4]},
    'emplacement': {'client_entity_family': 14, 'capacity': 16, 'spawn_types': [8]},
}
require, sha = v212_census.require, v212_census.sha


def encode(value):
    return (json.dumps(value, indent=2, sort_keys=True, allow_nan=False) + '\n').encode()


def object_id(family, index):
    """The object ID of a server-named entity: no 0x800000 local flag."""
    return f'0x{family << 24 | index:08x}'


def refuse_v1(raw, label):
    text = raw.decode('utf-8', 'replace')
    found = [identity for identity in v212_census.v1_identities() if identity in text]
    require(not found, f'{label} names the v1.0 input {found[0][:8] if found else ""}')


def authored_points(raw, map_name):
    """{token: point} of a map's 2.12 authored vehicle spawn points."""
    refuse_v1(raw, 'authored spawns')
    document = v212_census.parse(raw, 'authored spawns')
    source = document.get('source') or {}
    require((document.get('map') or {}).get('map') == map_name
            and source.get('archive_sha256') == source_sets.identity(V212, source_sets.level_role(map_name))
            and source.get('clv_sha256') == source_sets.level_clv(V212, map_name),
            f'authored spawns are not the 2.12 level of {map_name}')
    result = {}
    for row in document['points']:
        name = v212_census.token(row['name_token'], 'authored spawn')
        require(name not in result, f'duplicate authored spawn {row["name_token"]}')
        result[name] = row
    return result


def spawn_slots(raws, map_name):
    """{token: family-39 slot} agreed by every census spawn layer of the map, and what each layer was."""
    slots, inputs = {}, []
    for raw in raws:
        layer = v212_census.spawn_pool(raw, map_name)
        for row in layer['layer'].get('server_created') or []:
            require(not row.get('not_server_named'),
                    f'{map_name}: the client created {row["name"]} entries itself '
                    f'(slots {[item["slot"] for item in row.get("not_server_named") or []]}); '
                    'their slots are not the server\'s to name')
        for name, point in layer['points'].items():
            require(slots.setdefault(name, point['slot']) == point['slot'],
                    f'{map_name}: spawn point 0x{name:08x} has different slots in two rows')
        inputs.append({'layer_sha256': layer['sha256'], 'row': layer['layer']['row'].get('profile_id'),
                       'census_sha256': sorted(layer['source']['census_sha256'])})
    require(inputs, 'no census spawn layer')
    require(len({row['layer_sha256'] for row in inputs}) == len(inputs), 'the same spawn layer twice')
    return slots, sorted(inputs, key=lambda row: row['layer_sha256'])


def build(map_name, authored_raw, spawn_raws, first_index=None):
    """The map's numbering layer."""
    first_index = dict(first_index or {})
    require(set(first_index) <= set(FAMILIES), 'unknown family for a first index')
    authored = authored_points(authored_raw, map_name)
    slots, inputs = spawn_slots(spawn_raws, map_name)
    families = {}
    for name, rule in FAMILIES.items():
        first = first_index.get(name, 0)
        require(type(first) is int and 0 <= first < rule['capacity'], f'{name} first index outside its pool')
        points = [key for key, row in authored.items() if row['spawn_type'] in rule['spawn_types']]
        missing = sorted(set(points) - set(slots))
        require(not missing, f'{map_name}: the census has no spawn point ' + ', '.join(f'0x{t:08x}' for t in missing))
        require(first + len(points) <= rule['capacity'],
                f'{map_name}: {len(points)} {name} points from index {first} do not fit the client pool of '
                f'{rule["capacity"]}')
        entries = []
        for index, key in enumerate(sorted(points, key=slots.__getitem__), first):
            row = authored[key]
            entries.append({'index': index, 'object_id': object_id(rule['client_entity_family'], index),
                            'spawn_token': f'0x{key:08x}', 'spawn_slot': slots[key],
                            'spawn_type': row['spawn_type'], 'authored_active': row['active'],
                            'vehicle_type_token': row.get('vehicle_type_token') or None})
        families[name] = dict(rule, first_index=first, entries=entries)
    layer = {'format': LAYER, 'schema_version': 1, 'source_set': V212, 'map_name': map_name, 'basis': BASIS,
             'rule': {'id': RULE_ID, 'text': RULE_TEXT, 'lab_numbering': any(first_index.values())},
             'source': {'engine_sha256': source_sets.identity(V212, 'engine'),
                        'authored_spawns_sha256': sha(authored_raw), 'spawn_layers': inputs, 'v1_inputs': []},
             'families': families}
    vehicle_slots(encode(layer), map_name)
    return layer


def vehicle_slots(raw, map_name):
    """Read and re-check a numbering layer: {'families': {name: {spawn token: entry}}, ...}."""
    refuse_v1(raw, 'vehicle numbering layer')
    layer = v212_census.parse(raw, 'vehicle numbering layer')
    source = layer.get('source') or {}
    require(layer.get('format') == LAYER and layer.get('schema_version') == 1
            and layer.get('source_set') == V212 and layer.get('basis') == BASIS
            and (layer.get('rule') or {}).get('id') == RULE_ID
            and source.get('engine_sha256') == source_sets.identity(V212, 'engine')
            and source.get('v1_inputs') == [],
            f'expected a 2.12 {LAYER} layer')
    require(layer.get('map_name') == map_name,
            f'vehicle numbering is for {layer.get("map_name")!r}, not {map_name!r}')
    require(set(layer['families']) == set(FAMILIES), 'vehicle numbering lacks a family')
    result, points = {}, set()
    for name, rule in FAMILIES.items():
        body, family = layer['families'][name], rule['client_entity_family']
        require(all(body.get(key) == value for key, value in rule.items()), f'{name} numbering has other pool facts')
        rows, previous = {}, -1
        for index, row in enumerate(body['entries'], body['first_index']):
            key = v212_census.token(row['spawn_token'], f'{name} spawn')
            require(v212_census.index(row['index'], f'{name} index', rule['capacity']) == index
                    and row['object_id'] == object_id(family, index),
                    f'{name} numbering is not consecutive from {body["first_index"]}')
            require(v212_census.index(row['spawn_slot'], 'spawn slot') > previous,
                    f'{name} numbering does not follow the spawn slots')
            require(key not in points and row['spawn_type'] in rule['spawn_types'],
                    f'{name} numbering names spawn {row["spawn_token"]} twice or for another family')
            points.add(key)
            previous = row['spawn_slot']
            rows[key] = row
        result[name] = rows
    spawn = [row['spawn_slot'] for rows in result.values() for row in rows.values()]
    require(len(set(spawn)) == len(spawn), 'two vehicles name one spawn slot')
    return {'layer': layer, 'sha256': sha(raw), 'families': result}


def match(slots, family, points, label):
    """The family's numbering entries for exactly these spawn points, {token: entry}.

    `points` is {spawn token: spawn index} from the consumer's census-bound catalog or layer. The
    vehicle sends that index as its `spawnpoint`, so it must be the family-39 slot the numbering used.
    A numbered point outside `points` may exist (a type the consumer does not create); a point without
    a number may not.
    """
    rows = slots['families'][family]
    missing = sorted(set(points) - set(rows))
    require(not missing, f'{label}: no {family} number for spawn ' + ', '.join(f'0x{t:08x}' for t in missing))
    for key, index in points.items():
        require(rows[key]['spawn_slot'] == index,
                f'{label}: spawn 0x{key:08x} has index {index}, not the family-39 slot {rows[key]["spawn_slot"]}')
    return {key: rows[key] for key in points}


def provenance(slots):
    """The record a projected catalog keeps of its numbering."""
    return {'vehicle_slots_sha256': slots['sha256'], 'index_basis': BASIS, 'rule': RULE_ID}


def confirm(slots, spawn_raw):
    """What a client did with the numbering: {'ok', 'families': {name: ...}}."""
    layer = v212_census.spawn_pool(spawn_raw, slots['layer']['map_name'])['layer']
    seen = {row['family']: row for row in layer['server_created']}
    report, ok = {}, True
    for name, rows in slots['families'].items():
        family = FAMILIES[name]['client_entity_family']
        links = {v212_census.token(row['spawn_token'], 'linked spawn'): row
                 for row in layer['server_links'] if row['family'] == family}
        wrong = [{'spawn_token': row['spawn_token'], 'client_slot': row['slot'],
                  'numbered': rows[key]['index'] if key in rows else None}
                 for key, row in links.items()
                 if key not in rows or (rows[key]['index'], rows[key]['spawn_slot']) != (row['slot'], row['spawn_slot'])
                 or not row['server_named']]
        extra = sorted(set(seen[family]['slots']) - {row['index'] for row in rows.values()})
        foreign = seen[family]['not_server_named']
        ok = ok and not (wrong or extra or foreign)
        report[name] = {'numbered': len(rows), 'in_client_pool': len(seen[family]['slots']),
                        'linked_as_numbered': len(links) - len(wrong), 'linked_otherwise': wrong,
                        'client_slots_not_numbered': extra, 'not_server_named': foreign,
                        'numbered_but_not_linked': sorted(row['spawn_token'] for key, row in rows.items()
                                                          if key not in links)}
    return {'ok': ok, 'map_name': slots['layer']['map_name'], 'row': layer['row'].get('profile_id'),
            'link_snapshots': layer['link_snapshots'], 'families': report}


def first_indices(values):
    result = {}
    for value in values:
        name, _, number = value.partition('=')
        require(name in FAMILIES and number.isdigit() and name not in result, 'expected --first-index FAMILY=N')
        result[name] = int(number)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source_sets.add_argument(parser)
    parser.add_argument('step', choices=('build', 'confirm'))
    parser.add_argument('--map', required=True)
    parser.add_argument('--spawn-bindings', type=Path, action='append', required=True,
                        help='census spawn layer (build: one per captured row of the map; confirm: one)')
    parser.add_argument('--authored-spawns', type=Path, help='build: the 2.12 authored spawn extraction of the map')
    parser.add_argument('--first-index', action='append', default=[], metavar='FAMILY=N', help='build: lab numbering')
    parser.add_argument('--output', type=Path, help='build: the layer to write')
    parser.add_argument('--check', action='store_true', help='build: require the output to exist and match')
    parser.add_argument('--vehicle-slots', type=Path, help='confirm: the layer the server used')
    args = parser.parse_args()
    try:
        require(args.source_set == V212, 'the vehicle numbering exists only for the 2.12 source set')
        spawns = [path.read_bytes() for path in args.spawn_bindings]
        if args.step == 'confirm':
            require(args.vehicle_slots is not None and len(spawns) == 1,
                    'confirm needs --vehicle-slots and one --spawn-bindings')
            report = confirm(vehicle_slots(args.vehicle_slots.read_bytes(), args.map), spawns[0])
            print(json.dumps(report, indent=1))
            sys.exit(0 if report['ok'] else 1)
        require(args.authored_spawns is not None and args.output is not None,
                'build needs --authored-spawns and --output')
        output = args.output.resolve()
        require(not output.is_relative_to(Path(__file__).resolve().parents[2]),
                'output must be outside the source checkout')
        layer = build(args.map, args.authored_spawns.read_bytes(), spawns, first_indices(args.first_index))
        data = encode(layer)
        if args.check:
            require(output.read_bytes() == data, 'vehicle numbering layer differs')
        else:
            with output.open('xb') as stream:
                stream.write(data)
        print(json.dumps({'output_sha256': sha(data), 'map': args.map,
                          'counts': {name: len(body['entries']) for name, body in layer['families'].items()}}))
    except (OSError, ValueError, KeyError, TypeError) as error:
        parser.exit(1, f'{parser.prog}: {type(error).__name__}: {error}\n')


if __name__ == '__main__':
    main()
