#!/usr/bin/env python3
"""Build one row's 2.12 Acquisition gameplay configuration and its Arrival collision subset.

Only `--source-set retail-v2.12`. Everything in the configuration comes from the row's own 2.12
catalogs and the 2.12 level, scripts settings and engine witnesses:

- rules: starting points, major-victory percentage and end delay from the level's own rule table in
  `gameproperties.zpr` (the starting points and wave intervals must be the spawn catalog's);
- objectives: every SecureAndHold and Arrival objective in slot order (Structural ones run in the
  Structural provider). A capture that the controller chains names has its Escort's spawn point, index
  and creation pose; an Arrival has its authored score;
- squads: the authored objective lists, as tokens. The authored FRAGO lists are read too and must be
  empty (they are on every 2.12 Acquisition map), so no FRAGO order is dropped silently. The gate value
  is the server's own start value 0;
- volumes: the controller's four damage volumes, as the engine queries them. In our own words, from the
  2.12 script DamageVolume call (`native-targets/v212-acquisition.json`): the box half extents are the
  authored scale times one half; its centre is the authored translation raised along world Y by the
  half height; its orientation is the authored Euler rotation; its convex radius is an engine constant;
- Arrival triggers: the authored vehicle trigger box of each Arrival;
- ground capabilities per vehicle: the variant's authored destruction blast, the hulk its dynamic body
  binding names, and for an Escort the authored `VehicleInertTimeMs` of the Arrival that names it;
- the 2.12 collision filter rows and ground damage policy;
- `arrival_static`: the triangles of fixed layer-9 roots of the 2.12 compiled static world near an
  Arrival trigger, up to the height the server's upward Arrival ray can reach. The server uses it only
  as positive evidence that something is above; the horizontal margin (a parked Escort's root can stand
  beside the trigger it touches) is our choice.

Paths of the other members are written as `resources/<sha256>.json` beside the configuration; the bundle
puts the files there. Nothing is filled from v1.0: a v1.0 identity in any input stops the run.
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

V212 = source_sets.V212
STRUCTURAL = runpy.run_path(str(TOOLS / 'project-retail-acquisition-structural.py'))
HOSPITAL = runpy.run_path(str(TOOLS / 'project-retail-hospital-turrets.py'))
VOLUMES = runpy.run_path(str(TOOLS / 'extract-retail-objective-volumes.py'))
require, sha, token = STRUCTURAL['require'], STRUCTURAL['sha'], STRUCTURAL['token']
CLASSES = {STRUCTURAL['SECURE']: 'capture', STRUCTURAL['ARRIVAL']: 'arrival'}
VEHICLE_TRIGGER = 'deadbeef000000010000000006'
VOLUME_SECTION = 'acqcfg_damage_volume'
VOLUME_KINDS = {'degrees_to_radians': 'toc_f32', 'half_scale': 'toc_f32', 'convex_radius': 'f32_const',
                'query_code': 'code'}
SETTINGS = '/run/mag/ps3/settings/gameproperties.zpr'
STATIC_LAYER = 9
ARRIVAL_RAY_M = 5.  # the worker's upward Arrival ray
ARRIVAL_MARGIN_M = 5.
ESCORT = 9
# Members the worker loads by path: option name -> place in the configuration.
MEMBERS = {'controller': ('controller_path',), 'escort-turrets': ('ground_turrets',), 'apc-turrets': ('apc_turrets',),
           'hospital-turrets': ('hospital_turrets',), 'hospital-rockets': ('hospital_rockets',),
           'frag-ground-areas': ('frag_ground_areas',), 'projectile-contacts': ('projectile_contacts',),
           'structural-bindings': ('structural', 'bindings'), 'structural-effects': ('structural', 'effects'),
           'structures': ('structural', 'repair_catalog')}
OPTIONAL = {'human-static-resupply': ('human_static_resupply',)}


def encode(value):
    return (json.dumps(value, indent=1, allow_nan=False) + '\n').encode()


def matrix(rows):
    return [list(row) for row in zip(*rows)]


def level_rules(settings_raw, map_name):
    builder = runpy.run_path(str(TOOLS / 'build-retail-spawn-catalog.py'))
    _, source = builder['original_rules'](settings_raw, 'GameType128', map_name,
                                          builder['game_identities'](V212)[1])
    parser = runpy.run_path(str(TOOLS / 'extract-item-catalog.py'))
    selected = parser['normalize'](parser['Parser'](settings_raw.decode(), SETTINGS).parse())
    for part in source['rules_json_pointer'].split('/')[1:]:
        selected = selected[part]
    return selected, source


def rule_block(rules, source, spawns):
    provenance = json.loads(spawns['source'])['game_rules_source']
    require(all(provenance[key] == source[key] for key in ('sha256', 'rules_json_pointer')),
            'The spawn catalog records another rule table')
    points = [rules[f'StartingPointsTeam{team}'] for team in (0, 1)]
    waves = [rules[f'SpawnIntervalTeam{team}'] for team in (0, 1)]
    percent, delay = rules['MajorVictoryPercent'], rules['EndGameDelay']
    require(all(type(value) is int for value in (*points, *waves, percent, delay)), 'Rules need literal integers')
    policy = spawns['match_profile']
    require(points == policy['maximum_points'] and waves == policy['spawn_wave_ms'],
            'Starting points or spawn waves differ from the spawn catalog')
    return dict(end_delay_ms=delay, major_percent=percent, starting_points=points), waves


def level_tables(level_raw, map_name):
    """(CLV reader, instances by name token, class by definition token, helpers) of the pinned level."""
    source_sets.check_level(V212, map_name, level_raw)
    spawns = runpy.run_path(str(TOOLS / 'extract-retail-spawns.py'))
    archive = spawns['Psarc'](level_raw)
    member = f'/run/mag/ps3/levels/{map_name}/{map_name}.clv'
    data = archive.extract(archive.names.index(member) + 1)
    require(sha(data) == source_sets.level_clv(V212, map_name), 'Level CLV is not the 2.12 source')
    clv = spawns['retail_clv'](data)
    named = {}
    for table in clv.tables('InstanceProperties'):
        fields = {row['name']: row for row in table['fields']}
        name = fields.get('Name', {}).get('token')
        if name is not None:
            named.setdefault(token(name), []).append(table)
    return clv, named, VOLUMES['classes_by_token'](clv)


def damage_volume(name, named, classes, euler_basis, engine):
    tables = named.get(name, [])
    require(len(tables) == 1 and classes.get(tables[0]['preceding_token']) == VOLUMES['BOX_CLASS'],
            f'Damage volume 0x{name:08x} is not one authored trigger volume box')
    box = VOLUMES['box']({row['name']: row['value'] for row in tables[0]['fields']}, euler_basis)
    f32 = VOLUMES['float32']
    half = [f32(value * engine['half_scale'], 'half extent') for value in box['scale']]
    centre = list(box['centre'])
    centre[1] = f32(centre[1] + half[1], 'volume centre')
    return dict(half_extents=half, pose=dict(rotation=matrix(box['axes']), translation=centre),
                radius=engine['convex_radius'], token=name)


def require_no_frago_orders(clv, squads=16):
    helper = runpy.run_path(str(TOOLS / 'project-retail-sabotage-objectives.py'))
    helper['register'](clv, 'SquadObjectiveListPropTable')
    tables = clv.tables('SquadObjectiveListPropTable')
    require(len(tables) == squads and all(
        helper['values'](helper['decoded_fields'](clv, table['fields']))['SquadObjectivesFRAGO'] == []
        for table in tables), 'The level authors squad FRAGO orders, which are not projected')


def arrival_boxes(volumes_raw, map_name, arrivals):
    volumes = json.loads(volumes_raw)
    require(volumes.get('format') == VOLUMES['FORMAT'] and volumes.get('source_set') == V212,
            'Trigger volumes are not the 2.12 catalog')
    level, = [row for row in volumes['maps'] if row['map'] == map_name]
    require(level['source']['clv_sha256'] == source_sets.level_clv(V212, map_name), 'Trigger volumes of another level')
    boxes = {}
    for row in level['objectives']:
        name = token(row['objective_token'])
        if name in arrivals:
            trigger, = row['triggers']
            require(trigger['trigger_type_raw_hex'] == VEHICLE_TRIGGER, 'Arrival trigger is not a vehicle contact')
            boxes[name] = {key: trigger['box'][key] for key in ('axes', 'centre', 'half_extents')}
    require(set(boxes) == set(arrivals), 'An Arrival has no trigger volume')
    return boxes


def arrival_static(world_raw, map_name, boxes):
    """Layer-9 static triangles near the Arrival boxes, below the reach of the upward ray."""
    world = json.loads(world_raw)
    metadata = world['metadata']
    require(world['format'] == 'mag_collision_world' and metadata['map_name'] == map_name
            and metadata['build'] == 'retail-bcus98110-02.12'
            and any(source_sets.level_clv(V212, map_name) in line for line in metadata['provenance']),
            'Collision world is not the 2.12 world of this level')
    regions = []
    for box in boxes.values():
        reach = [sum(abs(axis[i]) * half for axis, half in zip(box['axes'], box['half_extents'])) for i in range(3)]
        low = [box['centre'][i] - reach[i] - ARRIVAL_MARGIN_M for i in range(3)]
        high = [box['centre'][i] + reach[i] + ARRIVAL_MARGIN_M for i in range(3)]
        low[1], high[1] = box['centre'][1] - reach[1], box['centre'][1] + reach[1] + ARRIVAL_RAY_M
        regions.append((low, high))
    instances = []
    for item in world['instances']:
        if item['collision']['filter_info'] & 31 != STATIC_LAYER:
            continue
        vertices, kept = item['vertices_xyz'], []
        for triangle in item['triangles']:
            corners = [vertices[index] for index in triangle]
            if any(all(min(c[i] for c in corners) <= high[i] and max(c[i] for c in corners) >= low[i]
                       for i in range(3)) for low, high in regions):
                kept.append(corners)
        if kept:
            instances.append(dict(id=item['id'], vertices_xyz=[c for corners in kept for c in corners],
                                  triangles=[[3 * i, 3 * i + 1, 3 * i + 2] for i in range(len(kept))]))
    require(instances, 'No static collision near an Arrival')
    return dict(format='mag_collision_world', schema_version=1, coordinate_space='world', metadata=dict(
        map_name=map_name, build=metadata['build'], coverage='provisional', physics_regions=[],
        provenance=[f'Compiled world SHA256 {sha(world_raw)}',
                    f'Fixed layer-{STATIC_LAYER} root triangles within {ARRIVAL_MARGIN_M} m of an authored Arrival '
                    f'box and up to {ARRIVAL_RAY_M} m above it.'],
        unknowns=['Positive witness for the upward Arrival ray only; an absent hit proves nothing.']),
        instances=instances)


def capabilities(ground, sources, bodies, inert):
    """Destruction blast, hulk and delivery timer of every vehicle of the row."""
    hulks = {(row['vehicle_type_token'], row['faction']): row['hulk_template']
             for row in bodies['runtime_bindings']['vehicles']}
    variants = {(row['type'], row['faction']): row for row in sources['variants'].values()}
    roles = {row['vehicle_index']: row for row in ground['vehicle_sources']}
    rows = []
    for vehicle in sorted(ground['vehicles'], key=lambda row: row['index']):
        kind = roles[vehicle['index']]['spawn_type']
        variant = variants[(kind, vehicle['faction'])]['destruction']
        hulk = hulks[(vehicle['vehicle_type_token'], vehicle['faction'])]
        require(Path(variant['DestroyedHulk']).stem == hulk, 'The dynamic bodies name another hulk')
        delivered = inert.get(vehicle['spawn_point_token'])
        require((delivered is not None) == (kind == ESCORT), 'Escort and Arrival rosters differ')
        rows.append(dict(vehicle_index=vehicle['index'], capabilities=dict(
            delivered_inert_seconds=None if delivered is None else delivered / 1000., hulk_template=hulk,
            destruction=dict(damage=float(variant['DestroyDamageValue']),
                             full_radius=float(variant['DestroyDamageFullRadius']),
                             half_radius=float(variant['DestroyDamageHalfRadius'])))))
    return rows


def project(inputs, members, paths):
    """(configuration, Arrival static world) of one row; `inputs` and `members` are {name: bytes}."""
    for name, raw in {**inputs, **members}.items():
        if name not in ('level-archive', 'game-archive', 'elf', 'collision-world', 'native-witnesses'):
            HOSPITAL['refuse_v1'](raw, '2.12 Acquisition ' + name)
    load = lambda name: json.loads(inputs[name])  # noqa: E731
    spawns, objective, ground = load('spawn-catalog'), load('objective-catalog'), load('ground')
    controller = json.loads(members['controller'])
    pool, = spawns['maps']
    name = pool['name']
    spawn_sha, objective_source = sha(inputs['spawn-catalog']), objective['source']
    require(ground['source']['spawn_catalog_sha256'] == controller['source']['spawn_catalog_sha256'] == spawn_sha
            and controller['source']['map_name'] == objective['map_name'] == name
            and ground['source'].get('source_set') == V212
            and controller['source']['game_archive_sha256'] == source_sets.identity(V212, 'game_archive')
            and objective_source['capture_qualification'] == v212_census.QUALIFICATION
            and objective_source.get('initial_load_scope') is None,
            'The row\'s catalogs do not belong together')
    settings = runpy.run_path(str(TOOLS / 'extract-retail-spawns.py'))['Psarc'](inputs['game-archive'])
    source_sets.check(V212, 'game_archive', inputs['game-archive'])
    rules, waves = rule_block(*level_rules(settings.extract(settings.names.index(SETTINGS) + 1), name), spawns)
    engine = HOSPITAL['native_values'](inputs['native-witnesses'], inputs['elf'], VOLUME_SECTION, VOLUME_KINDS)['values']
    clv, named, classes = level_tables(inputs['level-archive'], name)
    require_no_frago_orders(clv)
    _, authored = STRUCTURAL['v212_authored'](inputs['authored-catalog'], name)
    definitions = {row['definition_token']: row for row in authored['objectives']['definitions']}
    instances = {token(row['name_token']): definitions[row['definition_token']]
                 for row in authored['objectives']['instances']}
    captures = {row['capture_token']: row for row in controller['chains']}
    arrivals = {row['arrival_token']: row for row in controller['chains']}
    vehicles = {row['spawn_point_token']: row for row in ground['vehicles']}
    objectives, inert = [], {}
    for row in objective['objects']:
        key = token(row['token'])
        definition = instances[key]
        kind = CLASSES.get(definition['class_name'])
        if kind is None:
            continue
        fields = definition['fields']
        require((kind == 'arrival') == (key in arrivals) and fields['Active']['value'] is (kind == 'capture'),
                f'Objective 0x{key:08x} differs from the controller chains or its authored start')
        entry = dict(activation_score_value=fields['ActivationScoreValue']['value'] if kind == 'arrival' else 0,
                     initial_active=kind == 'capture', object_index=row['object_index'],
                     owner_team=fields['OwnerTeam']['value'], token=key)
        entry['class'] = kind
        if key in captures:
            vehicle = vehicles[captures[key]['vehicle_spawn_token']]
            entry['fsp'] = dict(position=vehicle['position'], rotation=vehicle['rotation'],
                                spawn_point_index=vehicle['spawn_point_index'],
                                spawn_point_token=vehicle['spawn_point_token'], vehicle_index=vehicle['index'])
        elif kind == 'arrival':
            escort = arrivals[key]['vehicle_spawn_token']
            require(token(fields['VehicleSpawnPoint']['token']) == escort, 'Arrival names another Escort')
            inert[escort] = fields['VehicleInertTimeMs']['value']
        objectives.append(entry)
    require(len(captures) == len(arrivals) == 4 and captures.keys() <= {row['token'] for row in objectives},
            'Incomplete controller chains')
    by_index = {row['object_index']: token(row['token']) for row in objective['objects']}
    squads = [dict(frago=[], gate_value=0, squad_index=row['squad_index'], team=row['team'],
                   normal=[dict(objective_token=by_index[item['object_index']], order=item['order'])
                           for item in row['authored_objectives']])
              for row in sorted(objective['squads'], key=lambda row: row['squad_index'])]
    euler_basis = runpy.run_path(str(TOOLS / 'retail_map_helpers.py'))['euler_basis']
    boxes = arrival_boxes(inputs['trigger-volumes'], name, arrivals)
    static = arrival_static(inputs['collision-world'], name, boxes)
    static_raw = encode(static)
    filters = load('filter-rows')
    require(filters.get('format') == 'mag_retail_collision_filter_rows'
            and filters['provenance']['source_set'] == V212, 'Filter rows are not the 2.12 ones')
    config = dict(
        format='mag_acquisition_gameplay', schema_version=1,
        source=dict(map_name=name, spawn_catalog_sha256=spawn_sha, controller_sha256=sha(members['controller']),
                    objective_binding_sha256=objective_source['binding_capture_sha256'],
                    startup_proof_sha256=objective_source['startup_proof_sha256'],
                    native_rules_sha256=objective_source['rules_catalog_sha256']),
        rules=rules, vehicle_reinforcement_intervals_ms=waves, filter_rows=filters['filter_rows'],
        objectives=objectives, squads=squads,
        volumes=[damage_volume(row['volume_token'], named, classes, euler_basis, engine)
                 for row in controller['chains']],
        arrival_triggers=[dict(objective_token=row['arrival_token'], volume=boxes[row['arrival_token']])
                          for row in controller['chains']],
        arrival_static=dict(path=resource(static_raw), sha256=sha(static_raw)),
        ground_capabilities=capabilities(ground, load('ground-sources'), load('dynamic-bodies'), inert),
        ground_damage=load('ground-damage'), frag_character_blast=True, structural=dict(paths))
    for option, place in {**MEMBERS, **OPTIONAL}.items():
        if option in members:
            target = config if len(place) == 1 else config[place[0]]
            target[place[-1]] = resource(members[option])
    return config, static


def resource(raw):
    return f'resources/{sha(raw)}.json'


INPUTS = ('spawn-catalog', 'objective-catalog', 'ground', 'authored-catalog', 'trigger-volumes', 'level-archive',
          'game-archive', 'elf', 'native-witnesses', 'filter-rows', 'ground-sources', 'dynamic-bodies', 'ground-damage',
          'collision-world')
PATHS = ('collision-assets', 'terrain-index', 'terrain-materials')


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source_sets.add_argument(parser)
    for name in (*INPUTS, *MEMBERS, 'output', 'arrival-output'):
        parser.add_argument('--' + name, type=Path, required=True)
    for name in OPTIONAL:
        parser.add_argument('--' + name, type=Path)
    for name in PATHS:
        parser.add_argument('--' + name, required=True, help='structural member path, relative to the configuration')
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    value = lambda name: getattr(args, name.replace('-', '_'))  # noqa: E731
    try:
        require(args.source_set == V212, 'this projector is for the retail-v2.12 source set only')
        files = {name: value(name) for name in (*INPUTS, *MEMBERS, *OPTIONAL) if value(name) is not None}
        outputs = [args.output.resolve(), args.arrival_output.resolve()]
        require(outputs[0] != outputs[1] and not {path.resolve() for path in files.values()} & set(outputs)
                and all(not path.is_relative_to(TOOLS.parents[1]) for path in outputs),
                'Outputs must be distinct, apart from every input and outside the source checkout')
        config, static = project({name: files[name].read_bytes() for name in INPUTS},
                                 {name: path.read_bytes() for name, path in files.items() if name not in INPUTS},
                                 {name.replace('-', '_'): value(name) for name in PATHS})
        for path, document in zip(outputs, (config, static)):
            raw = encode(document)
            if args.check:
                require(path.read_bytes() == raw, f'Output differs from reproduction: {path}')
            else:
                with path.open('xb') as stream:
                    stream.write(raw)
        print(json.dumps({'config_sha256': sha(encode(config)), 'arrival_static_sha256': sha(encode(static)),
                          'arrival_triangles': sum(len(row['triangles']) for row in static['instances'])}))
    except (KeyError, TypeError, ValueError, OSError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')


if __name__ == '__main__':
    main()
