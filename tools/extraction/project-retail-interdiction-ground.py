#!/usr/bin/env python3
"""Project Interdiction's APC insertions: both sides' APCs, their gunner rules and the profile's rules.

2.12 only (`--source-set retail-v2.12`); every input is a pinned 2.12 role or was derived from one.
Behaviour, in our own words:

- `vehicles` (one profile). Every authored APC insertion of the level (spawn type 3, both teams) becomes
  one vehicle: its index is our server's numbering (`v212_vehicle_slots.py`), its spawn index the pool
  census slot, its pose the authored transform raised by the variant's placement offset, and its faction
  its team's. The authored transform must lie on the static world's floor (the points author
  snap-to-terrain), as `project-retail-v212-ground-exits.py` measured. Passengers sit in the authored
  passenger seats, leave through that row's qualified exits, and each squad's first spawn becomes its APC
  with the authored on-foot spawn as its alternate. The spawn catalog records the census it is bound to.
- `turrets` (all profiles). The three 2.12 APC gunner variants of `project-retail-apc-turrets.py`, bound
  to the profiles' vehicles (`mag_interdiction_apc_turrets_v1`).
- `config` (one profile). The worker's `mag_interdiction_ground_v1` rules: health, wreck and wreck blast
  of each APC variant from the 2.12 lifecycle bodies, the wave period from the spawn catalog, and the
  damage, hit-area, gunner and repair-tool documents by file name and digest.

Rules we chose (not 2.12 facts): the vehicle numbering, and the mount distance (8 m), mount position age
(750 ms) and driver speed limit (25 m/s) Domination's APCs use.
"""
import argparse
import json
from pathlib import Path
import runpy
import sys

TOOLS = Path(__file__).resolve().parent
sys.path.insert(0, str(TOOLS))
import source_sets  # noqa: E402
import v212_census  # noqa: E402
import v212_vehicle_slots  # noqa: E402

V212 = source_sets.V212
APC = runpy.run_path(str(TOOLS / 'project-retail-apc-insertion.py'))
SOURCES = runpy.run_path(str(TOOLS / 'project-retail-v212-ground-sources.py'))
VISIBILITY = runpy.run_path(str(TOOLS / 'project-retail-ground-seat-visibility.py'))
require, sha, encode, f32, token = (APC[name] for name in ('require', 'sha', 'encode', 'f32', 'token'))
FACTIONS, SQUADS = APC['FACTIONS'], APC['SQUADS']
SCOPE = 'native_interdiction_vehicle_source_points'
GAME_TYPE, APC_TYPE = 5, 3
MAXIMUM_FLOOR_GAP_M = 0.05
TURRETS, UNBOUND_TURRETS = 'mag_interdiction_apc_turrets_v1', 'mag_domination_apc_turrets_v1'


def refuse_v1(raw, label):
    v212_vehicle_slots.refuse_v1(raw, label)


def interdiction(spawn_raw):
    """The spawn document of one Interdiction profile, its pool and its provenance."""
    refuse_v1(spawn_raw, 'spawn catalog')
    spawns = json.loads(spawn_raw)
    require(spawns.get('format') == 'mag_spawn_catalog' and spawns['match_profile']['game_type'] == GAME_TYPE
            and len(spawns['maps']) == 1 and spawns['maps'][0].get('runtime_indices_verified') is True
            and spawns['maps'][0]['name'] == spawns['active']['map_name'], 'Require an Interdiction spawn catalog')
    return spawns, spawns['maps'][0], json.loads(spawns['source'])


def seated(ground, read_member):
    """Driver seat 0 and the authored occupant visibility of every admitted seat."""
    ground['driver_seats'] = [dict(vehicle_index=row['index'], seat=0, maximum_speed_mps=25.)
                              for row in ground['vehicles']]
    for row in ground['vehicles']:
        row.update(maximum_mount_distance_m=8., maximum_mount_position_age_ms=750)
    return VISIBILITY['project_v212'](ground, source_sets.identity(V212, 'game_archive'), read_member)


def vehicles(spawn_raw, layer_raw, sources_raw, slots_raw, exits_raw, read_member):
    """(spawn catalog bytes, ground catalog bytes) of one profile."""
    spawns, pool, provenance = interdiction(spawn_raw)
    name, policy = pool['name'], spawns['match_profile']
    for raw, label in ((sources_raw, 'ground sources'), (exits_raw, 'ground exits')):
        refuse_v1(raw, label)
    sources, exits = json.loads(sources_raw), json.loads(exits_raw)
    layer = v212_census.spawn_pool(layer_raw, name)
    slots = v212_vehicle_slots.vehicle_slots(slots_raw, name)
    require(sources.get('format') == SOURCES['AUTHORED_FORMAT'] and sources.get('source_set') == V212
            and sources['game_archive_sha256'] == source_sets.identity(V212, 'game_archive')
            and exits.get('format') == 'mag_v212_ground_exits' and exits.get('source_set') == V212
            and exits['ground_sources_sha256'] == sha(sources_raw), 'Unbound 2.12 ground sources or exits')
    level = [row for row in sources['maps'] if row['map'] == name]
    require(len(level) == 1 and level[0]['level_archive_sha256'] == provenance['level_archive_sha256']
            and level[0]['level_clv_sha256'] == provenance['clv_sha256'], f'{name}: another level')
    points = level[0]['points']
    require(points and all(p['spawn_type'] == APC_TYPE and p['authored_active'] and p['user_class'] == 0
                           for p in points), f'{name}: Interdiction ground points are APC insertions only')
    require({p['team'] for p in points} == {0, 1}, f'{name}: both teams need APC insertions')
    locations = {row['token']: row for row in pool['locations']}
    require(locations.keys() == layer['points'].keys()
            and all(row['index'] == layer['points'][key]['index'] for key, row in locations.items()),
            f'{name}: the spawn catalog is not on this census layer')
    numbered = v212_vehicle_slots.match(
        slots, 'ground', {token(p['token']): locations[token(p['token'])]['index'] for p in points}, name)
    squads = {(row['team'], row['platoon'], row['squad']): row for row in pool['squads']}
    rows = {(row['map'], token(row['spawn_token']), row['faction']): row for row in exits['rows']}
    factions = (policy['attacking_faction'], pool['owner_faction'])
    require(factions[0] != factions[1], f'{name}: one faction on both sides')
    ground, passengers, bindings, properties, restored = [], [], [], {}, set()
    for point in points:
        key, team = token(point['token']), point['team']
        location, faction = locations[key], factions[team]
        variant = sources['variants'][f'{APC_TYPE}:{FACTIONS[faction]}']
        properties[variant['properties_member']] = variant['properties_sha256']
        transform = point['source_transform']
        origin = [f32(v) for v in transform['position_xyz']]
        require(location['position'] == dict(zip('xyz', origin)) and location['kind'] == 'unsupported'
                and location['active'], f'{name}: spawn point {point["token"]} differs from its source')
        origin[1] = f32(origin[1] + variant['placement_y_offset'])
        rotation = APC['quaternion'](transform['rotation_xyzw'])
        exit_row = rows[name, key, faction]
        gap = exit_row['placement_checks']['authored_floor_gap_m']
        require(gap is not None and abs(gap) <= MAXIMUM_FLOOR_GAP_M,
                f'{name}: APC {point["token"]} does not stand on the static floor')
        require(len(point['squad_links']) == 1, 'An APC insertion serves one squad')
        link = point['squad_links'][0]
        address = (team, link['platoon_id'], SQUADS[link['squad']])
        squad = squads[address]
        index = location['index']
        require(link['team'] == team and link['slot'] == 0 and address not in restored
                and index not in squad['available'] and squad['available'] == [squad['default_spawn']],
                'An APC insertion is not its squad\'s first spawn')
        restored.add(address)
        number = numbered[key]['index']
        ground.append(dict(
            index=number, spawn_point_index=index, spawn_point_token=key,
            vehicle_type_token=token(point['resolved_vehicle_type_token']), faction=faction, team=team, modifier=0,
            position=APC['position'](origin), rotation=[f32(v) for v in rotation],
            health_quarter_points=variant['health_quarter_points'], initial_state=2,
            passenger_seats=variant['passenger_seats'], maximum_occupancy=variant['maximum_occupancy'],
            passenger_exit_candidates=APC['exit_policy'](exit_row, name, key, faction, origin, rotation)))
        passengers.append(dict(spawn_point_index=index, spawn_point_token=key, vehicle_index=number))
        bindings.append(dict(vehicle_index=number, spawn_point_index=index, spawn_point_token=key,
                             vehicle_type_token=ground[-1]['vehicle_type_token'], spawn_type=APC_TYPE, user_class=0,
                             source_family=SOURCES['WORKER_SPAWN_FAMILY'], authored_active=True, team=team))
        location['kind'] = 'vehicle_passenger'
        squad['available'].insert(0, index)
        squad['default_spawn'] = index
    require(restored == set(squads), f'{name}: a squad has no APC insertion')
    active = next(row for row in pool['squads'] if row['index'] == spawns['active']['squad_index'])
    spawns['active'].update(available=active['available'], default_spawn=active['default_spawn'])
    left = [row for row in provenance.pop('omissions', []) if not row.startswith('APC insertion')]
    provenance.update(omissions=left, level_clv_sha256=provenance['clv_sha256'],
                      pool_census=dict(v212_census.provenance(layer), index_basis=layer['basis']),
                      interdiction_ground=dict(ground_sources_sha256=sha(sources_raw), exits_sha256=sha(exits_raw),
                                               **v212_vehicle_slots.provenance(slots)))
    spawns['source'] = json.dumps(provenance, sort_keys=True, separators=(',', ':'), allow_nan=False)
    require(len(spawns['source'].encode()) <= 8192, 'Spawn source exceeds its bound')
    spawn = encode(spawns)
    catalog = dict(
        format='mag_ground_vehicles', schema_version=1,
        source=dict(spawn_catalog_sha256=sha(spawn), native_elf_sha256=source_sets.identity(V212, 'engine'),
                    native_binding_sha256=layer['sha256'], vehicle_properties_sha256=sha(encode(properties)),
                    creation_scope=SCOPE, index_basis=v212_vehicle_slots.BASIS),
        vehicles=sorted(ground, key=lambda row: row['index']),
        passenger_spawns=sorted(passengers, key=lambda row: row['vehicle_index']),
        vehicle_sources=sorted(bindings, key=lambda row: row['vehicle_index']))
    return spawn, encode(seated(catalog, read_member))


def turrets(variants_raw, pairs):
    """The gunner rules bound to every (spawn, ground) pair."""
    refuse_v1(variants_raw, 'gunner variants')
    rules = json.loads(variants_raw)
    require(rules.get('schema') == UNBOUND_TURRETS and rules['profiles'] == [] and len(rules['variants']) == 3
            and rules['source']['retail_elf_sha256'] == source_sets.identity(V212, 'engine'),
            'Require the unbound 2.12 APC gunner variants')
    require(pairs and len({sha(spawn) for spawn, _ in pairs}) == len(pairs), 'Require distinct profiles')
    profiles = []
    for spawn_raw, ground_raw in pairs:
        _, pool, _ = interdiction(spawn_raw)
        ground = json.loads(ground_raw)
        require(ground['source']['creation_scope'] == SCOPE and ground['source']['spawn_catalog_sha256'] == sha(spawn_raw)
                and {row['vehicle_type_token'] for row in ground['vehicles']} == {rules['source']['vehicle_type_token']},
                'The ground catalog is not this profile\'s')
        profiles.append(dict(
            map_name=pool['name'], spawn_catalog_sha256=sha(spawn_raw), ground_catalog_sha256=sha(ground_raw),
            vehicles=[dict(vehicle_index=row['index'], spawn_point_index=row['spawn_point_index'],
                           spawn_point_token=row['spawn_point_token'], faction=row['faction'])
                      for row in ground['vehicles']]))
    profiles.sort(key=lambda row: (row['map_name'], row['spawn_catalog_sha256']))
    return encode(dict(rules, schema=TURRETS, profiles=profiles))


def config(spawn_raw, ground_raw, bodies_raw, resources):
    """The worker's vehicle rules of one profile. `resources`: {field: (file name, bytes)}."""
    spawns, pool, _ = interdiction(spawn_raw)
    ground, bodies = json.loads(ground_raw), json.loads(bodies_raw)
    engine = source_sets.identity(V212, 'engine')
    require(ground['source']['spawn_catalog_sha256'] == sha(spawn_raw) and ground['source']['creation_scope'] == SCOPE
            and ground['source']['native_elf_sha256'] == engine, 'The ground catalog is not this profile\'s')
    refuse_v1(bodies_raw, 'lifecycle bodies')
    variants = {}
    for vehicle in ground['vehicles']:
        key = (vehicle['vehicle_type_token'], vehicle['faction'])
        found = [row for row in bodies['vehicles'] if (row['vehicle_type_token'], row['faction']) == key]
        require(len(found) == 1 and found[0]['maximum_health_quarter_points'] == vehicle['health_quarter_points'],
                'No 2.12 lifecycle body for an APC variant')
        body = found[0]['capabilities']
        require(body['hulk_template'] and body['destruction'] and body['delivered_inert_seconds'] is None,
                'An APC body lacks its wreck')
        variants[key] = dict(vehicle_type_token=key[0], faction=key[1],
                             maximum_health_quarter_points=vehicle['health_quarter_points'], capabilities=body)
    result = dict(
        schema='mag_interdiction_ground_v1', map_name=pool['name'], native_elf_sha256=engine,
        spawn_catalog_sha256=sha(spawn_raw), ground_catalog_sha256=sha(ground_raw),
        team_interval_ms=spawns['match_profile']['spawn_wave_ms'],
        vehicles=[variants[key] for key in sorted(variants)])
    for field, (path, raw) in resources.items():
        refuse_v1(raw, field)
        result[field] = dict(path=path, sha256=sha(raw))
    return encode(result)


def member_reader(game_raw):
    source_sets.check(V212, 'game_archive', game_raw)
    archive = runpy.run_path(str(TOOLS / 'extract-retail-spawns.py'))['Psarc'](game_raw)

    def read(name):
        require(archive.names.count(name) == 1, 'Missing or ambiguous 2.12 member ' + name)
        return archive.extract(archive.names.index(name) + 1)

    return read


STEPS = {'vehicles': (('spawn-catalog', 'spawn-bindings', 'ground-sources', 'vehicle-slots', 'exits', 'game-archive'),
                      ('spawn-output', 'ground-output')),
         'turrets': (('apc-variants',), ('output',)),
         'config': (('spawn-catalog', 'ground', 'bodies', 'ground-damage', 'blast-areas', 'ground-turrets',
                     'repair-tool'), ('output',))}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source_sets.add_argument(parser)
    commands = parser.add_subparsers(dest='step', required=True)
    for step, names in STEPS.items():
        command = commands.add_parser(step)
        for name in names[0] + names[1]:
            command.add_argument('--' + name, type=Path, required=True)
        command.add_argument('--check', action='store_true')
        if step == 'turrets':
            command.add_argument('--profile', metavar=('SPAWNS', 'GROUND'), type=Path, nargs=2, action='append',
                                 required=True)
    args = parser.parse_args()
    try:
        require(args.source_set == V212, 'Interdiction exists only in the retail-v2.12 source set')
        value = lambda name: getattr(args, name.replace('-', '_'))  # noqa: E731
        inputs, outputs = ([value(name) for name in names] for names in STEPS[args.step])
        resolved = {path.resolve() for path in outputs}
        require(len(resolved) == len(outputs) and not resolved & {path.resolve() for path in inputs}
                and not any(path.is_relative_to(TOOLS.parents[1]) for path in resolved),
                'Outputs must be distinct, apart from the inputs and outside the source checkout')
        raw = [path.read_bytes() for path in inputs]
        if args.step == 'vehicles':
            rendered = vehicles(*raw[:5], member_reader(raw[5]))
        elif args.step == 'turrets':
            rendered = [turrets(raw[0], [tuple(path.read_bytes() for path in pair) for pair in args.profile])]
        else:
            fields = ('ground_damage', 'blast_areas', 'ground_turrets', 'repair_tool')
            rendered = [config(*raw[:3], {field: (path.name, data) for field, path, data
                                          in zip(fields, inputs[3:], raw[3:], strict=True)})]
        for path, data in zip(outputs, rendered, strict=True):
            if args.check:
                require(path.read_bytes() == data, f'Output differs from reproduction: {path.name}')
            else:
                with path.open('xb') as stream:
                    stream.write(data)
            print(json.dumps({'output': path.name, 'sha256': sha(data)}))
    except (KeyError, TypeError, ValueError, OSError) as error:
        parser.exit(1, f'{parser.prog}: {type(error).__name__}: {error}\n')


if __name__ == '__main__':
    main()
