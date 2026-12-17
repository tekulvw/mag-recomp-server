#!/usr/bin/env python3
"""Join one Domination profile to original Helo spline, factory and seat sources.

`--source-set` is required. retail-v1.0 joins the private v1.0 aircraft link, path and model
receipts exactly as before. retail-v2.12 has two steps:

- `--mode aircraft-links`: the Helo links of one map from the 2.12 pool census
  (`mag_v212_domination_core_bindings` `aircraft`, family 2) on the census-bound 2.12 spawn
  catalog: every authored Helo spawn point gets its family-2 slot. The document records the
  2.12 client families (`client_entity_family: 2`, spawn family 39) and packed IDs as the
  census has them; nothing is renumbered here.
  With `--native-witnesses`, `--game-archive` and `--authored-spawns` it also states, for every
  authored LALO drop zone (spawn type 5), why its vehicle request creates nothing on the server
  (`lalo`). The rule, in our own words, from the 2.12 engine places the wave-4 Domination targets
  (`native-targets/v212-wave4-wdom.json`, sections `w4wdom_lalo_*`) locate:
  * the spawn point's create step looks the point's vehicle type up in the vehicle registry
    (`vehicles.zpr` of the 2.12 game archive) and goes no further on a null result
    (`w4wdom_lalo_create_link.lookup_null_gate` is 0); the registry walk compares each type's
    token and yields null when none matches (`w4wdom_lalo_registry_lookup`). A type the 2.12
    registry does not define is `v212_absent_registry_returns_null`;
  * the vehicle factory returns null for null data and for one vehicle class
    (`w4wdom_lalo_factory.class_gate`); a registered type every variant of which has the class
    whose 2.12 enum value is that gate (`fixed_wing_class`, the value the engine gives
    `VehicleClass_FixedWing`) is `v212_factory_class_returns_null`;
  * anything else has no verdict (`server_link: null`, `engine_verified: false`); the worker
    refuses it.
  Every section must be complete (exact, high or medium matches) for the 2.12 engine.
- `--mode fleet` (the default): the fleet from that document, the 2.12 Helo paths
  (`project-retail-domination-helo-paths.py`) and the 2.12 Helo models
  (`project-retail-domination-helo-models.py`). The carrier order is the family-2 slot order.

A 2.12 run refuses v1.0 receipts, and the reverse, naming the build they belong to.
"""
import argparse
import json
import math
from pathlib import Path
import runpy
import sys

HELPERS = runpy.run_path(str(Path(__file__).with_name('project-retail-apc-insertion.py')))
require, sha, encode = (HELPERS[key] for key in ('require', 'sha', 'encode'))
sys.path.insert(0, str(Path(__file__).resolve().parent))
import source_sets  # noqa: E402
import v212_census  # noqa: E402
HELPERS_NATIVE = runpy.run_path(str(Path(__file__).with_name('native_matcher.py')))

V212_LINKS = 'mag_v212_domination_aircraft_links'
CORE_LAYER = 'mag_v212_domination_core_bindings'
HELO_FAMILY = 2  # the 2.12 client's Helo family, as the census records it
ROLES = {0: 'Valor', 1: 'Raven', 2: 'SVER'}
V1_SCHEMAS = {'links': 'mag_private_retail_domination_aircraft_links_v1'}


def project(spawns_raw, links_raw, paths_raw, models_raw):
    spawns, links, paths, models = map(json.loads, (spawns_raw, links_raw, paths_raw, models_raw))
    policy = spawns['match_profile']
    require(spawns['format'] == 'mag_spawn_catalog' and policy['game_type'] == 2
            and policy['auto_assign_teams'] is True and len(spawns['maps']) == 1,
            'Require native Domination spawn profile')
    pool = spawns['maps'][0]
    map_name = pool['name']
    provenance = json.loads(spawns['source'])
    require(pool['runtime_indices_verified'] is True and map_name == spawns['active']['map_name']
            and links['schema'] == 'mag_private_retail_domination_aircraft_links_v1'
            and paths['schema'] == 'mag_private_retail_domination_helo_paths_v1'
            and models['schema'] == 'mag_private_retail_domination_helo_models_v1'
            and paths['retail_elf_sha256'] == links['retail_elf_sha256'] == models['retail_elf_sha256']
            and models['game_archive_sha256'] == provenance['game_archive_sha256']
            and models['vehicle_registry_sha256'] == links['vehicle_registry_sha256']
            and paths['aircraft_links_sha256'] == sha(links_raw)
            and links['initial_spawn_bindings_sha256'] == provenance['native_spawn_bindings_sha256'],
            'Unbound Domination Helo source receipts')
    link_sets = [row for row in links['maps'] if row['map'] == map_name]
    route_sets = [row for row in paths['maps'] if row['map'] == map_name]
    require(len(link_sets) == len(route_sets) == 1
            and route_sets[0]['level_clv_sha256'] == provenance['level_clv_sha256'],
            'Domination Helo level differs')
    roles = {0: 'Valor', 1: 'Raven', 2: 'SVER'}
    faction = policy['attacking_faction']
    model = models['variants'][roles[faction]]
    passenger = [group for group in model['seat_groups'] if group['SeatType'] == 'PassengerSeat']
    require(model['max_occupancy'] == 16 and len(passenger) == 1
            and model['seat_groups'][-1] == passenger[0]
            and passenger[0]['Name'] == '' and passenger[0]['occupantIsVisible'] == 'false'
            and int(passenger[0]['SeatCount']) in (14, 15),
            'Unsupported original Helo passenger layout')
    passenger_start = 16 - int(passenger[0]['SeatCount'])
    locations = {point['index']: point for point in pool['locations']}
    authored = {point['index']: point for point in provenance['unsupported_spawn_links']
                if point['spawn_type'] == 4}
    routes = {route['point_token']: route for route in route_sets[0]['paths']}
    require(len(locations) == len(pool['locations']) and len(routes) == len(authored) == 4
            and len(link_sets[0]['helo_points']) == 4, 'Incomplete Domination Helo sources')
    carriers = []
    for index, link in enumerate(link_sets[0]['helo_points']):
        packed = link['packed_family35_id']
        spawn_index = packed & 0xffff
        point = locations[spawn_index]
        origin = authored[spawn_index]
        require(packed == (0x23800000 | spawn_index)
                and link['candidate_family2_index'] == index and link['spawn_type'] == 4
                and point['token'] == link['point_token'] and point['kind'] == 'unsupported'
                and not point['active'] and not origin['active']
                and origin['category'] == 2 and origin['user_class'] == 0
                and len(origin['squad_links']) == 2
                and all(side == 0 and slot == 2 and 0 <= platoon <= 3 and 0 <= squad <= 3
                        for side, platoon, squad, slot in origin['squad_links']),
                'Domination Helo spawn point differs')
        squads = sorted({platoon * 4 + squad for _, platoon, squad, _ in origin['squad_links']})
        require(len(squads) == 2, 'Duplicate source Helo squad membership')
        route = routes[point['token']]
        knots = route['knots']
        parameters = [knot['normalized_parameter'] for knot in knots]
        require(3 <= len(knots) <= 128
                and 0 < route['authored_drop_point_index'] < len(knots) - 1
                and parameters[0] == 0.0 and parameters[-1] == 1.0
                and all(a < b for a, b in zip(parameters, parameters[1:]))
                and all(len(knot[key]) == 3 and all(math.isfinite(v) for v in knot[key])
                        for knot in knots for key in ('position_xyz', 'tangent_xyz')),
                'Invalid original Helo spline order')
        carriers.append(dict(object_index=index, spawn_index=spawn_index, spawn_token=point['token'],
                             vehicle_type_token=link['vehicle_type_token'], faction=faction,
                             squads=squads, health_quarter_points=int(model['max_hitpoints'] * 4),
                             passenger_start=passenger_start,
                             acceleration_seconds=model['acceleration_seconds'],
                             braking_seconds=model['braking_seconds'],
                             start_delay_max_seconds=model['flight_start_delay_max_seconds'],
                             route=dict(inbound_flight_seconds=route['inbound_flight_seconds'],
                                        outbound_flight_seconds=route['outbound_flight_seconds'],
                                        drop_point_index=route['authored_drop_point_index'],
                                        hover_position_delay_seconds=model['hover_delay_seconds'],
                                        knots=[{key: knot[key] for key in
                                                ('position_xyz', 'normalized_parameter', 'tangent_xyz')}
                                               for knot in route['knots']])))
    return encode(dict(schema='mag_domination_helo_fleet_v1', map=map_name,
                       spawn_catalog_sha256=sha(spawns_raw),
                       source_receipt_sha256=[sha(links_raw), sha(paths_raw), sha(models_raw)],
                       carriers=carriers))


def census_spawn_catalog(spawns_raw):
    """A census-bound 2.12 Domination spawn catalog: (catalog, its map, its provenance)."""
    spawns = json.loads(spawns_raw)
    policy = spawns['match_profile']
    require(spawns['format'] == 'mag_spawn_catalog' and policy['game_type'] == 2
            and policy['auto_assign_teams'] is True and len(spawns['maps']) == 1,
            'Require native Domination spawn profile')
    pool = spawns['maps'][0]
    provenance = json.loads(spawns['source'])
    map_name = pool['name']
    v1 = v212_census.v1_identities()
    require(provenance.get('game_archive_sha256') == source_sets.identity(source_sets.V212, 'game_archive')
            and provenance.get('level_clv_sha256') == source_sets.level_clv(source_sets.V212, map_name)
            and not any(identity in spawns['source'] for identity in v1),
            f'spawn catalog is not the {source_sets.V212} {map_name} level'
            + (' (it names a retail-v1.0 input)' if any(identity in spawns['source'] for identity in v1) else ''))
    census = provenance.get('pool_census') or {}
    require(pool.get('runtime_indices_verified') is True
            and pool.get('runtime_indices_basis') in v212_census.INDEX_BASES.values()
            and census.get('qualification') == v212_census.QUALIFICATION
            and census.get('engine_sha256') == source_sets.identity(source_sets.V212, 'engine'),
            'Domination spawn catalog is not bound by a 2.12 pool census')
    return spawns, pool, provenance


def helo_spawn_points(pool, provenance):
    locations = {point['index']: point for point in pool['locations']}
    require(len(locations) == len(pool['locations']), 'Duplicate spawn index')
    authored = {point['index']: point for point in provenance['unsupported_spawn_links']
                if point['spawn_type'] == 4}
    return locations, authored


def aircraft_links_v212(spawns_raw, core_raw, lalo=None):
    """The 2.12 census Helo links of one map (2.12 families and packed IDs)."""
    spawns, pool, provenance = census_spawn_catalog(spawns_raw)
    map_name = pool['name']
    layer = v212_census.parse(core_raw, 'Domination core binding layer')
    source = v212_census.check_source(layer, CORE_LAYER, map_name)
    census = provenance['pool_census']
    require(sorted(source['census_sha256']) == sorted(census['census_sha256']),
            'Core binding layer and spawn catalog come from different censuses')
    locations, authored = helo_spawn_points(pool, provenance)
    by_token = {locations[index]['token']: index for index in authored}
    points, slots = [], set()
    for row in layer.get('aircraft') or []:
        if row.get('family') != HELO_FAMILY:
            continue
        point = v212_census.token(row['point_token'], 'Helo spawn')
        require(point in by_token, f'census Helo links spawn 0x{point:08x}, not an authored Helo point')
        index = v212_census.index(row['spawn_point_index'], 'Helo spawn index')
        require(index == by_token[point], f'census Helo spawn index for 0x{point:08x} differs from the catalog')
        slot = v212_census.index(row['slot'], 'Helo slot', 0x800000)
        require(slot not in slots, f'Duplicate census Helo slot {slot}')
        slots.add(slot)
        v212_census.packed(row['packed_id'], HELO_FAMILY, slot, 'Helo')
        spawn_packed = row['spawn_packed_id']
        require(isinstance(spawn_packed, str) and v212_census.TOKEN.fullmatch(spawn_packed)
                and int(spawn_packed, 16) >> 23 == (v212_census.SPAWN_FAMILY << 1 | 1),
                'census Helo spawn packed ID is not a family-39 ID')
        points.append({'point_token': point, 'spawn_point_index': index, 'spawn_packed_id': spawn_packed,
                       'slot': slot, 'packed_id': row['packed_id'],
                       'vehicle_type_token': v212_census.token(row['vehicle_type_token'], 'Helo vehicle type')})
    require(sorted(row['point_token'] for row in points) == sorted(by_token),
            'census has no Helo for authored Helo spawn points '
            + ', '.join(f'0x{t:08x}' for t in sorted(set(by_token) - {row['point_token'] for row in points})))
    document = {'format': V212_LINKS, 'schema_version': 1, 'source_set': source_sets.V212,
                'retail_elf_sha256': source_sets.identity(source_sets.V212, 'engine'),
                'map': map_name, 'level_clv_sha256': provenance['level_clv_sha256'],
                'qualification': v212_census.QUALIFICATION, 'core_bindings_sha256': sha(core_raw),
                'spawn_pool_bindings_sha256': census['layer_sha256'],
                'census_sha256': sorted(source['census_sha256']),
                'spawn_client_entity_family': v212_census.SPAWN_FAMILY,
                'helo': {'client_entity_family': HELO_FAMILY,
                         'points': sorted(points, key=lambda row: row['slot'])}}
    if lalo is not None:
        document['lalo'] = lalo_links(locations, provenance, map_name, *lalo)
    return encode(document)


LALO_SPAWN_TYPE = 5
LALO_SECTIONS = ('w4wdom_lalo_factory', 'w4wdom_lalo_create_link', 'w4wdom_lalo_registry_lookup')
FIXED_WING = 'VehicleClass_FixedWing'
REGISTRY_MEMBER = '/run/mag/ps3/scripts/vehicles.zpr'


def registry_classes(registry_raw):
    """{type token: sorted variant classes} of the 2.12 `vehicles.zpr`."""
    parser = runpy.run_path(str(Path(__file__).with_name('extract-item-catalog.py')))
    table = parser['normalize'](parser['Parser'](registry_raw.decode('utf-8-sig'), 'vehicles.zpr').parse())
    type_token = runpy.run_path(str(Path(__file__).with_name('project-retail-ground-damage.py')))['type_token']
    result = {}
    for wrapper in table['VehicleTable']['Vehicle_Types'].values():
        data = wrapper['VehicleTypeData']
        token = type_token(data['Type'])
        require(token not in result, f'ambiguous 2.12 vehicle registry token 0x{token:08x}')
        classes = {row['VehicleData']['Class'] for group in data.values() if isinstance(group, dict)
                   for row in (group.get('Vehicle_Data') or {}).values()}
        result[token] = sorted(classes)
    return result


def lalo_links(locations, provenance, map_name, witnesses_raw, registry_raw, authored_raw):
    """The `lalo` block: each authored LALO drop zone and the 2.12 engine path that yields no vehicle."""
    native = HELPERS_NATIVE['witness_section']
    document = json.loads(witnesses_raw)
    engine = source_sets.identity(source_sets.V212, 'engine')
    facts = {section: native(document, engine, section)['values'] for section in LALO_SECTIONS}
    factory, link = facts['w4wdom_lalo_factory'], facts['w4wdom_lalo_create_link']
    authored = json.loads(authored_raw)
    require(authored['map']['map'] == map_name
            and authored['source']['clv_sha256'] == source_sets.level_clv(source_sets.V212, map_name)
            and authored['source']['archive_sha256'] == source_sets.identity(source_sets.V212, 'level:' + map_name),
            f'authored spawns are not the 2.12 {map_name} level')
    types = {v212_census.token(point['name_token'], 'authored spawn'): point for point in authored['points']}
    registry = registry_classes(registry_raw)
    lookup_null = link['lookup_null_gate'] == 0
    class_null = factory['null_data_gate'] == 0 and factory['class_gate'] == factory['fixed_wing_class']
    points = []
    for row in sorted(provenance['unsupported_spawn_links'], key=lambda row: row['index']):
        if row['spawn_type'] != LALO_SPAWN_TYPE:
            continue
        token = locations[row['index']]['token']
        point = types.get(token)
        require(point is not None and point['spawn_type'] == LALO_SPAWN_TYPE,
                f'LALO spawn 0x{token:08x} is not an authored 2.12 LALO drop zone')
        vehicle = v212_census.token(point['vehicle_type_token'], 'LALO vehicle type')
        classes = registry.get(vehicle)
        link_name = None
        if classes is None and lookup_null:
            link_name = 'v212_absent_registry_returns_null'
        elif classes == [FIXED_WING] and lookup_null and class_null:
            link_name = 'v212_factory_class_returns_null'
        points.append({'point_token': token, 'spawn_point_index': row['index'], 'vehicle_type_token': vehicle,
                       'registered_classes': classes, 'server_link': link_name,
                       'engine_verified': link_name is not None})
    return {'native_witnesses_sha256': sha(witnesses_raw), 'registry_sha256': sha(registry_raw),
            'authored_spawns_sha256': sha(authored_raw), 'factory_class_gate': factory['class_gate'],
            'points': points}


def foreign(document, label):
    """Name the build of a receipt that is not a 2.12 one."""
    text = json.dumps(document)
    if source_sets.identity(source_sets.V1, 'engine') in text or document.get('schema') in V1_SCHEMAS.values():
        return f'{label} is a {source_sets.V1} receipt, not a {source_sets.V212} one'
    return f'{label} is not a {source_sets.V212} receipt'


def project_v1(spawns_raw, links_raw, paths_raw, models_raw):
    """The v1.0 join; a 2.12 input stops it, naming its build."""
    for raw, label in ((spawns_raw, 'spawn catalog'), (links_raw, 'aircraft links'), (paths_raw, 'Helo paths'),
                       (models_raw, 'Helo models')):
        text = raw.decode('utf-8', 'replace')
        require(source_sets.V212 not in text and source_sets.identity(source_sets.V212, 'engine') not in text,
                f'{label} is a {source_sets.V212} input, not a {source_sets.V1} one')
    return project(spawns_raw, links_raw, paths_raw, models_raw)


def project_v212(spawns_raw, links_raw, paths_raw, models_raw):
    spawns, pool, provenance = census_spawn_catalog(spawns_raw)
    links, paths, models = map(json.loads, (links_raw, paths_raw, models_raw))
    policy = spawns['match_profile']
    map_name = pool['name']
    engine = source_sets.identity(source_sets.V212, 'engine')
    require(links.get('format') == V212_LINKS and links.get('source_set') == source_sets.V212
            and links.get('retail_elf_sha256') == engine, foreign(links, 'aircraft links'))
    require(paths.get('schema') == 'mag_private_retail_domination_helo_paths_v1'
            and paths.get('source_set') == source_sets.V212, foreign(paths, 'Helo paths'))
    require(models.get('schema') == 'mag_private_retail_domination_helo_models_v1'
            and models.get('source_set') == source_sets.V212 and models.get('retail_elf_sha256') == engine,
            foreign(models, 'Helo models'))
    census = provenance['pool_census']
    require(map_name == spawns['active']['map_name'] == links['map']
            and links['spawn_pool_bindings_sha256'] == census['layer_sha256']
            and sorted(links['census_sha256']) == sorted(census['census_sha256'])
            and links['level_clv_sha256'] == provenance['level_clv_sha256']
            and models['game_archive_sha256'] == provenance['game_archive_sha256'],
            'Unbound Domination Helo source receipts')
    route_sets = [row for row in paths['maps'] if row['map'] == map_name]
    require(len(route_sets) == 1 and route_sets[0]['level_clv_sha256'] == provenance['level_clv_sha256'],
            'Domination Helo level differs')
    faction = policy['attacking_faction']
    model = models['variants'][ROLES[faction]]
    passenger = [group for group in model['seat_groups'] if group['SeatType'] == 'PassengerSeat']
    require(model['max_occupancy'] == 16 and len(passenger) == 1
            and model['seat_groups'][-1] == passenger[0]
            and passenger[0]['Name'] == '' and passenger[0]['occupantIsVisible'] == 'false'
            and int(passenger[0]['SeatCount']) in (14, 15),
            'Unsupported original Helo passenger layout')
    passenger_start = 16 - int(passenger[0]['SeatCount'])
    locations, authored = helo_spawn_points(pool, provenance)
    routes = {route['point_token']: route for route in route_sets[0]['paths']}
    helos = sorted(links['helo']['points'], key=lambda row: row['slot'])
    require(links['helo']['client_entity_family'] == HELO_FAMILY and len(helos) == len(authored) == 4
            and len(routes) == 4 and [row['slot'] for row in helos] == list(range(4)),
            'Incomplete Domination Helo sources: the family-2 slots must be 0..3')
    carriers = []
    for index, link in enumerate(helos):
        spawn_index = link['spawn_point_index']
        point = locations[spawn_index]
        origin = authored.get(spawn_index)
        route = routes.get(link['point_token'])
        require(origin is not None and route is not None and point['token'] == link['point_token']
                and point['kind'] == 'unsupported' and not point['active'] and not origin['active']
                and origin['category'] == 2 and origin['user_class'] == 0
                and len(origin['squad_links']) == 2
                and route['vehicle_type_token'] == link['vehicle_type_token']
                and all(side == 0 and slot == 2 and 0 <= platoon <= 3 and 0 <= squad <= 3
                        for side, platoon, squad, slot in origin['squad_links']),
                'Domination Helo spawn point differs')
        squads = sorted({platoon * 4 + squad for _, platoon, squad, _ in origin['squad_links']})
        require(len(squads) == 2, 'Duplicate source Helo squad membership')
        knots = route['knots']
        parameters = [knot['normalized_parameter'] for knot in knots]
        require(3 <= len(knots) <= 128
                and 0 < route['authored_drop_point_index'] < len(knots) - 1
                and parameters[0] == 0.0 and parameters[-1] == 1.0
                and all(a < b for a, b in zip(parameters, parameters[1:]))
                and all(len(knot[key]) == 3 and all(math.isfinite(v) for v in knot[key])
                        for knot in knots for key in ('position_xyz', 'tangent_xyz')),
                'Invalid original Helo spline order')
        carriers.append(dict(object_index=index, spawn_index=spawn_index, spawn_token=point['token'],
                             vehicle_type_token=link['vehicle_type_token'], faction=faction,
                             squads=squads, health_quarter_points=int(model['max_hitpoints'] * 4),
                             passenger_start=passenger_start,
                             acceleration_seconds=model['acceleration_seconds'],
                             braking_seconds=model['braking_seconds'],
                             start_delay_max_seconds=model['flight_start_delay_max_seconds'],
                             route=dict(inbound_flight_seconds=route['inbound_flight_seconds'],
                                        outbound_flight_seconds=route['outbound_flight_seconds'],
                                        drop_point_index=route['authored_drop_point_index'],
                                        hover_position_delay_seconds=model['hover_delay_seconds'],
                                        knots=[{key: knot[key] for key in
                                                ('position_xyz', 'normalized_parameter', 'tangent_xyz')}
                                               for knot in knots])))
    return encode(dict(schema='mag_domination_helo_fleet_v1', map=map_name,
                       spawn_catalog_sha256=sha(spawns_raw),
                       source_receipt_sha256=[sha(links_raw), sha(paths_raw), sha(models_raw)],
                       carriers=carriers))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source_sets.add_argument(parser)
    parser.add_argument('--mode', choices=('fleet', 'aircraft-links'), default='fleet',
                        help='aircraft-links is the 2.12 census step')
    for name in ('spawn-catalog', 'aircraft-links', 'paths', 'models', 'core-bindings', 'output',
                 'native-witnesses', 'game-archive', 'authored-spawns'):
        parser.add_argument('--' + name, type=Path)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    v212 = args.source_set == source_sets.V212
    names = (('spawn_catalog', 'core_bindings') if args.mode == 'aircraft-links'
             else ('spawn_catalog', 'aircraft_links', 'paths', 'models'))
    unused = {'spawn_catalog', 'aircraft_links', 'paths', 'models', 'core_bindings'} - set(names)
    if args.output is None or any(getattr(args, name) is None for name in names):
        parser.error(f'{args.mode} needs --output and ' + ', '.join('--' + n.replace('_', '-') for n in names))
    if any(getattr(args, name) is not None for name in unused):
        parser.error(f'{args.mode} takes only ' + ', '.join('--' + n.replace('_', '-') for n in names))
    if args.mode == 'aircraft-links' and not v212:
        parser.error('aircraft-links is the retail-v2.12 census step')
    lalo_names = ('native_witnesses', 'game_archive', 'authored_spawns')
    given = [getattr(args, name) is not None for name in lalo_names]
    if any(given) and (args.mode != 'aircraft-links' or not all(given)):
        parser.error('LALO verdicts need aircraft-links with --native-witnesses, --game-archive and --authored-spawns')
    inputs = [getattr(args, name) for name in names] + ([getattr(args, n) for n in lalo_names] if all(given) else [])
    try:
        require(len({path.resolve() for path in [*inputs, args.output]}) == len(inputs) + 1,
                'Require distinct Domination Helo inputs and output')
        raws = [path.read_bytes() for path in inputs]
        if args.mode == 'aircraft-links':
            lalo = None
            if all(given):
                witnesses, game, authored = raws[2:]
                source_sets.check(source_sets.V212, 'game_archive', game)
                psarc = runpy.run_path(str(Path(__file__).with_name('extract-retail-spawns.py')))['Psarc'](game)
                require(psarc.names.count(REGISTRY_MEMBER) == 1, 'missing or ambiguous 2.12 vehicles.zpr')
                lalo = (witnesses, psarc.extract(psarc.names.index(REGISTRY_MEMBER) + 1), authored)
            output = aircraft_links_v212(*raws[:2], lalo)
        else:
            output = (project_v212 if v212 else project_v1)(*raws)
        if args.check:
            require(args.output.read_bytes() == output, 'Projected Domination Helo fleet differs')
        else:
            with args.output.open('xb') as stream:
                stream.write(output)
    except (KeyError, TypeError, OSError, ValueError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')


if __name__ == '__main__':
    main()
