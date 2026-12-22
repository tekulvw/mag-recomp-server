#!/usr/bin/env python3
"""Project the complete 2.12 Acquisition ground world of a row, and bind its gunner rules.

Only `--source-set retail-v2.12`. Two steps:

`ground` (per row) starts from the APC ground catalog of `project-retail-apc-insertion.py` and the row's
final census-bound spawn catalog, and adds the vehicles no player spawns in:
- Escorts (spawn type 9, attacking team): authored inactive, so created hidden (state 0) until their
  capture; driver seat 0 and the variant's authored passenger seats, with the qualified 2.12 exits.
- Motor-pool vehicles (spawn type 7, defending team): authored active, created operational (state 2),
  no admitted seats. A point that authors the engine's old type token gets the ordinary Truck
  (`resolved_vehicle_type_token` of the ground sources).
Every authored vehicle point of the map becomes one vehicle: its index is the map's server numbering,
its spawn index the client's family-39 slot, its faction the attacker's or the map owner's, and its
pose, health and seats the 2.12 authored ones (pose raised by the variant's `Placement_Y_Offset`). The
APCs then get their driver seat (the 2.12 seat layout of the APC turret proof) and every admitted seat its
authored occupant visibility. Mount distance, position age and speed limits are the server's own
replacement policy, the same as for APCs elsewhere.

`turrets` binds the APC and Escort gunner variants (`project-retail-apc-turrets.py`,
`project-retail-escort-turrets.py`) to the six Acquisition rows' spawn and ground catalogs.

Nothing is filled from v1.0: a v1.0 identity in any input stops the run.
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
CREW = runpy.run_path(str(TOOLS / 'project-acquisition-apc-crew.py'))
VISIBILITY = runpy.run_path(str(TOOLS / 'project-retail-ground-seat-visibility.py'))
refuse_v1 = runpy.run_path(str(TOOLS / 'project-retail-hospital-turrets.py'))['refuse_v1']
require, sha, encode, token, f32 = (APC[key] for key in ('require', 'sha', 'encode', 'token', 'f32'))
FACTIONS = APC['FACTIONS']
APC_TYPE, MOTOR_POOL, ESCORT = 3, 7, 9
SCOPE = 'native_vehicle_source_points'
SPAWN_SOURCE_FAMILY = 35  # the worker's internal spawn family (2.12: 39, renumbered at the wire boundary)
ROLES = {APC_TYPE: dict(team=0, user_class=0, active=True), MOTOR_POOL: dict(team=1, user_class=1, active=True),
         ESCORT: dict(team=0, user_class=1, active=False)}
# Replacement-server limits, not extracted retail constants.
MOUNT = dict(maximum_mount_distance_m=8., maximum_mount_position_age_ms=750)
DRIVER_SPEED_MPS = 25.


def pose(point, variant):
    transform = point['source_transform']
    origin = [f32(v) for v in transform['position_xyz']]
    origin[1] = f32(origin[1] + variant['placement_y_offset'])
    return origin, APC['quaternion'](transform['rotation_xyzw'])


def ground_world(spawn_raw, apc_raw, sources_raw, slots_raw, exits_raw):
    """The row's vehicles, their sources and the Escort driver seats (no APC driver yet)."""
    for raw, what in ((spawn_raw, 'spawn catalog'), (apc_raw, 'APC ground catalog'), (sources_raw, 'ground sources'),
                      (slots_raw, 'vehicle numbering'), (exits_raw, 'ground exits')):
        refuse_v1(raw, '2.12 Acquisition ' + what)
    spawns, apc, sources = map(json.loads, (spawn_raw, apc_raw, sources_raw))
    pool, = spawns['maps']
    name, policy = pool['name'], spawns['match_profile']
    provenance = json.loads(spawns['source'])
    census = provenance.get('pool_census') or {}
    require(spawns['format'] == 'mag_spawn_catalog' and policy['game_type'] == 1
            and census.get('qualification') == v212_census.QUALIFICATION
            and provenance['game_archive_sha256'] == source_sets.identity(V212, 'game_archive'),
            'Require a census-bound 2.12 Acquisition spawn catalog')
    require(sources.get('format') == SOURCES['AUTHORED_FORMAT'] and sources.get('source_set') == V212
            and sources['game_archive_sha256'] == provenance['game_archive_sha256'],
            'Require the 2.12 authored ground sources')
    level, = [row for row in sources['maps'] if row['map'] == name]
    require(level['level_archive_sha256'] == provenance['level_archive_sha256']
            and level['level_clv_sha256'] == provenance['level_clv_sha256'], 'Ground sources are of another level')
    require(apc['format'] == 'mag_ground_vehicles' and apc['schema_version'] == 1
            and apc['source']['native_elf_sha256'] == source_sets.identity(V212, 'engine')
            and apc['source']['native_binding_sha256'] == census['layer_sha256']
            and apc['source'].get('index_basis') == v212_vehicle_slots.BASIS,
            'The APC ground catalog is not of this census-bound row')
    locations = {row['token']: row for row in pool['locations']}
    points = {token(row['token']): row for row in level['points']}
    require(all(row['registered_type'] is not None for row in points.values()),
            'A vehicle point names a type 2.12 does not define')
    slots = v212_vehicle_slots.vehicle_slots(slots_raw, name)
    numbers = v212_vehicle_slots.match(slots, 'ground', {key: locations[key]['index'] for key in points}, name)
    require(len(numbers) == len(slots['families']['ground']), 'The numbering has a point the ground sources lack')
    exits = {}
    for row in json.loads(exits_raw)['rows']:
        key = (row['map'], token(row['spawn_token']), row['faction'])
        require(key not in exits, 'Duplicate qualified exit identity')
        exits[key] = row
    apcs = {row['spawn_point_token']: row for row in apc['vehicles']}
    require(set(apcs) == {key for key, row in points.items() if row['spawn_type'] == APC_TYPE},
            'The APC ground catalog does not hold the authored APC points')
    vehicles, bindings, drivers, properties = [], [], [], {}
    for key, point in sorted(points.items(), key=lambda item: numbers[item[0]]['index']):
        kind, number, location = point['spawn_type'], numbers[key], locations[key]
        role = ROLES[kind]
        require((point['team'], point['user_class'], point['authored_active'], point['category'])
                == (role['team'], role['user_class'], role['active'], 0)
                and location['active'] is role['active'] and number['spawn_type'] == kind
                and token(number['vehicle_type_token']) == token(point['vehicle_type_token'])
                and location['kind'] == ('vehicle_passenger' if kind == APC_TYPE else 'unsupported'),
                f'Vehicle point 0x{key:08x} differs from its role, numbering or spawn row')
        faction = policy['attacking_faction'] if role['team'] == 0 else pool['owner_faction']
        variant = sources['variants'][f'{kind}:{FACTIONS[faction]}']
        vehicle_type = token(point['resolved_vehicle_type_token'])
        require(variant['type'] == kind and variant['faction'] == faction
                and token(variant['vehicle_type_token']) == vehicle_type, 'Vehicle variant does not match its source')
        properties[variant['properties_member']] = variant['properties_sha256']
        origin, rotation = pose(point, variant)
        vehicle = dict(index=number['index'], spawn_point_index=location['index'], spawn_point_token=key,
                       vehicle_type_token=vehicle_type, faction=faction, team=role['team'], modifier=0,
                       position=APC['position'](origin), rotation=[f32(v) for v in rotation],
                       health_quarter_points=variant['health_quarter_points'],
                       initial_state=2 if role['active'] else 0)
        if kind == APC_TYPE:
            prior = apcs[key]
            require(all(prior[field] == vehicle[field] for field in vehicle if field != 'initial_state'),
                    f'APC 0x{key:08x} differs from its insertion catalog')
            vehicle = dict(prior, initial_state=2)
        elif kind == ESCORT:
            require((name, key, faction) in exits, f'Escort 0x{key:08x} has no qualified exits')
            vehicle.update(passenger_seats=variant['passenger_seats'], maximum_occupancy=variant['maximum_occupancy'],
                           **MOUNT, passenger_exit_candidates=APC['exit_policy'](
                               exits[(name, key, faction)], name, key, faction, origin, rotation))
            drivers.append(dict(vehicle_index=number['index'], seat=0, maximum_speed_mps=DRIVER_SPEED_MPS))
        vehicles.append(vehicle)
        bindings.append(dict(vehicle_index=number['index'], spawn_point_index=location['index'], spawn_point_token=key,
                             vehicle_type_token=vehicle_type, spawn_type=kind, user_class=role['user_class'],
                             source_family=SPAWN_SOURCE_FAMILY, authored_active=role['active'], team=role['team']))
    passengers = sorted(apc['passenger_spawns'], key=lambda row: row['vehicle_index'])
    require([row['vehicle_index'] for row in passengers]
            == [row['vehicle_index'] for row in bindings if row['spawn_type'] == APC_TYPE],
            'APC passenger spawns differ from the APC sources')
    properties = dict(sorted({**properties, VISIBILITY['REGISTRY']: sources['registry_sha256']}.items()))
    return dict(format='mag_ground_vehicles', schema_version=1,
                source=dict(spawn_catalog_sha256=sha(spawn_raw), native_elf_sha256=apc['source']['native_elf_sha256'],
                            native_binding_sha256=census['layer_sha256'],
                            vehicle_properties_sha256=sha(encode(properties)), creation_scope=SCOPE,
                            source_set=V212, index_basis=v212_vehicle_slots.BASIS),
                vehicles=vehicles, passenger_spawns=passengers, vehicle_sources=bindings, driver_seats=drivers)


def crew_seats(proof_raw):
    """Per-faction (passenger seats, capacity) of the 2.12 APC turret proof."""
    refuse_v1(proof_raw, '2.12 APC turret proof')
    proof = json.loads(proof_raw)
    require(proof.get('source_set') == V212, 'Require the 2.12 APC turret proof')
    return {int(faction): (row['passenger_seats'], row['maximum_occupancy'])
            for faction, row in proof['variant_facts'].items()}


def ground_catalog(world, proof_raw, game_raw):
    """The worker's catalog: seat visibility from the 2.12 archive, then the APC crew (schema 2)."""
    visible = VISIBILITY['render'](world, game_raw, V212)
    apcs = {row['vehicle_index'] for row in world['vehicle_sources'] if row['spawn_type'] == APC_TYPE}
    result = CREW['upgrade_ground'](visible, apcs, crew_seats(proof_raw))
    result['driver_seats'].sort(key=lambda row: row['vehicle_index'])
    return result


def placements(kind, spawn_raw, ground_raw):
    """One row's placements of the gunner rules, read from its own catalogs."""
    refuse_v1(spawn_raw, '2.12 spawn catalog')
    refuse_v1(ground_raw, '2.12 ground catalog')
    spawns, ground = json.loads(spawn_raw), json.loads(ground_raw)
    require(ground['source']['spawn_catalog_sha256'] == sha(spawn_raw) and ground['schema_version'] == 2
            and ground['source'].get('source_set') == V212 and spawns['match_profile']['game_type'] == 1,
            'Require a 2.12 Acquisition spawn catalog and its crewed ground catalog')
    vehicles = {row['index']: row for row in ground['vehicles']}
    rows = [dict(faction=vehicles[row['vehicle_index']]['faction'], spawn_point_index=row['spawn_point_index'],
                 spawn_point_token=row['spawn_point_token'], vehicle_index=row['vehicle_index'])
            for row in ground['vehicle_sources'] if row['spawn_type'] == kind]
    require(rows and all(vehicles[row['vehicle_index']]['faction'] == spawns['match_profile']['attacking_faction']
                         for row in rows), 'A crewed vehicle is not the attacker\'s')
    return dict(map_name=spawns['maps'][0]['name'], spawn_catalog_sha256=sha(spawn_raw),
                ground_catalog_sha256=sha(ground_raw), vehicles=sorted(rows, key=lambda row: row['vehicle_index']))


def turret_rules(kind, variants_raw, pairs):
    """The variants document with the six rows bound; the APC schema becomes the Acquisition one."""
    refuse_v1(variants_raw, '2.12 gunner variants')
    rules = json.loads(variants_raw)
    expected = {APC_TYPE: 'mag_domination_apc_turrets_v1', ESCORT: 'mag_acquisition_escort_turrets_v1'}[kind]
    require(rules['schema'] == expected and rules['profiles'] == []
            and rules['source']['retail_elf_sha256'] == source_sets.identity(V212, 'engine')
            and len(rules['variants']) == 3, 'Require the unbound 2.12 gunner variants of this vehicle role')
    require(len(pairs) == 6 and len({sha(spawn) for spawn, _ in pairs}) == 6, 'Require six distinct Acquisition rows')
    types = {row['vehicle_type_token'] for _, raw in pairs for row in json.loads(raw)['vehicle_sources']
             if row['spawn_type'] == kind}
    require(types == {rules['source']['vehicle_type_token']}, 'The gunner variants are of another vehicle type')
    profiles = sorted((placements(kind, spawn, ground) for spawn, ground in pairs),
                      key=lambda row: (row['map_name'], row['spawn_catalog_sha256']))
    schema = 'mag_acquisition_apc_turrets_v1' if kind == APC_TYPE else expected
    return dict(rules, schema=schema, profiles=profiles)


def write(outputs, check):
    for path, value in outputs:
        raw = encode(value)
        if check:
            require(path.read_bytes() == raw, f'Output differs from reproduction: {path}')
        else:
            with path.open('xb') as stream:
                stream.write(raw)
        print(json.dumps({'output': path.name, 'sha256': sha(raw)}))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source_sets.add_argument(parser)
    parser.add_argument('step', choices=('ground', 'turrets'))
    ground = ('spawn-catalog', 'apc-ground', 'ground-sources', 'vehicle-slots', 'exits', 'game-archive',
              'apc-turret-proof', 'output')
    turrets = ('apc-variants', 'escort-variants', 'apc-output', 'escort-output')
    for name in ground:
        parser.add_argument('--' + name, type=Path, help='ground')
    for name in turrets:
        parser.add_argument('--' + name, type=Path, help='turrets')
    parser.add_argument('--profile', metavar=('SPAWNS', 'GROUND'), type=Path, nargs=2, action='append',
                        help='turrets: repeat once per Acquisition row')
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    value = lambda name: getattr(args, name.replace('-', '_'))  # noqa: E731
    wanted, other = (ground, turrets) if args.step == 'ground' else (turrets, ground)
    if any(value(name) is None for name in wanted) or any(value(name) for name in other) \
            or bool(args.profile) != (args.step == 'turrets'):
        parser.error(f'{args.step} takes exactly ' + ', '.join('--' + name for name in wanted)
                     + (' and --profile' if args.step == 'turrets' else ''))
    try:
        require(args.source_set == V212, 'this projector is for the retail-v2.12 source set only')
        outputs = [value(name).resolve() for name in wanted if name.endswith('output')]
        inputs = {value(name).resolve() for name in wanted if not name.endswith('output')} | {
            path.resolve() for pair in args.profile or [] for path in pair}
        require(len(set(outputs)) == len(outputs) and not inputs & set(outputs)
                and all(not path.is_relative_to(TOOLS.parents[1]) for path in outputs),
                'Outputs must be distinct, apart from every input and outside the source checkout')
        if args.step == 'ground':
            raw = [value(name).read_bytes() for name in ground[:5]]
            world = ground_world(*raw)
            write([(args.output, ground_catalog(world, args.apc_turret_proof.read_bytes(),
                                                args.game_archive.read_bytes()))], args.check)
        else:
            pairs = [(spawn.read_bytes(), catalog.read_bytes()) for spawn, catalog in args.profile]
            write([(args.apc_output, turret_rules(APC_TYPE, args.apc_variants.read_bytes(), pairs)),
                   (args.escort_output, turret_rules(ESCORT, args.escort_variants.read_bytes(), pairs))], args.check)
    except (KeyError, TypeError, ValueError, OSError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')


if __name__ == '__main__':
    main()
