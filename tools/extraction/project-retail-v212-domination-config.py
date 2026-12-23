#!/usr/bin/env python3
"""Build one row's 2.12 Domination gameplay configuration and the three documents only it needs.

Only `--source-set retail-v2.12`. Everything comes from the row's own 2.12 catalogs, its pool-census
objective layer, the 2.12 level and the 2.12 engine witnesses:

- qualified poses (`--poses-output`): every objective's authored root pose (the instance translation and
  its authored Euler rotation) and, per trigger in the client's own trigger order (the census layer),
  the centre of the authored trigger volume box;
- initial squad assignments (`--assignments-output`): the eight authored platoons (team and platoon ID of
  the level's PlatoonProperties, named by their one placed instance) at slot 4 * team + platoon, which
  must be the slots the census saw. A new squad has no manual objective tag: the engine's squad
  constructor starts the tag at -1 (`native-targets/v212-domination-config.json`, section
  `domcfg_initial_squad`). The authored squad FRAGO lists are read and must be empty, so no order is
  dropped silently;
- initial collision filters (`--filters-output`): the enable pairs of the 2.12 engine's filter rows
  (`project-retail-collision-filter-rows.py`), rebuilt into rows as the worker does and compared;
- the configuration (`--output`): the paths of every member, written as `resources/<sha256>.json` beside
  the configuration, where the bundle puts the files. With `--helo-fleet`, `--helo-models`,
  `--helo-paths` and `--helo-damage` it takes the `core_with_helo_insertion` scope; without them the
  worker drops the helicopter points (`core_without_helo_insertion`). `--helo-random-seed` is the
  operator's own number, not game data.

The members must name each other: the spawn catalog's hash in the forward spawns, the hospital turrets,
the lifecycle and the fleet, the ground catalog's in the lifecycle. A v1.0 identity in any input stops
the run; nothing is filled from v1.0.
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
SHARED = runpy.run_path(str(TOOLS / 'project-retail-v212-acquisition-config.py'))
TRIGGERS = runpy.run_path(str(TOOLS / 'project-retail-domination-triggers.py'))
HOSPITAL = SHARED['HOSPITAL']
require, sha, token, encode, resource, matrix = (
    SHARED[name] for name in ('require', 'sha', 'token', 'encode', 'resource', 'matrix'))
SQUAD_SECTION = 'domcfg_initial_squad'
SQUAD_KINDS = {'initial_manual_tag': 'simm', 'constructor': 'code'}
OBJECTIVES = ('ObjectiveSecureAndHoldProperties', 'ObjectiveDemolitionStructuralProperties')
NO_TAG = 0xffffffff
# Members the worker loads by path: option name -> place in the configuration.
MEMBERS = {'controller': ('controller',), 'census-bindings': ('mission_start',), 'sim-schedule': ('sim_schedule',),
           'forward-spawns': ('forward_spawns',), 'structural-effects': ('structural_effects',),
           'aircraft-links': ('core', 'aircraft_links'), 'hospital-hulks': ('core', 'hospital_hulks'),
           'hospital-blast-areas': ('core', 'hospital_blast_areas'), 'hospital-turrets': ('core', 'hospital_turrets'),
           'hospital-rockets': ('core', 'hospital_rockets'), 'chassis-bounds': ('core', 'hospital_rocket_ground'),
           'frag-ground-areas': ('core', 'frag_ground_areas'), 'projectile-contacts': ('core', 'projectile_contacts'),
           'apc-turrets': ('core', 'ground_turrets'), 'ground-damage': ('core', 'ground_damage'),
           'ground-lifecycle': ('core', 'ground_lifecycle')}
OPTIONAL = {'human-static-resupply': ('core', 'human_static_resupply'),
            'infantry-rockets': ('core', 'infantry_rockets')}  # without them a player's launcher does nothing
HELO = {'helo-fleet': ('core', 'helo', 'fleet'), 'helo-models': ('core', 'helo', 'models'),
        'helo-paths': ('core', 'helo', 'paths'), 'helo-damage': ('core', 'helo', 'damage')}
HELO_AREAS = {'helo-rocket-areas': ('core', 'helo', 'hospital_rocket_damage_areas'),
              'helo-frag-areas': ('core', 'helo', 'frag_damage_areas')}
INPUTS = ('spawn-catalog', 'objective-catalog', 'ground', 'metadata', 'level-archive', 'elf', 'native-witnesses',
          'filter-rows')
BINARY = ('level-archive', 'elf', 'native-witnesses')
PATHS = ('sequence-assets', 'terrain-index', 'terrain-materials')
POSES = 'mag_domination_qualified_live_poses_v1'
ASSIGNMENTS = 'mag_domination_initial_squad_assignment_v1'
FILTERS = 'mag_acquisition_volume_native_boundary_v1'


def poses(metadata_raw, census_raw, objective_raw, map_name):
    """The worker's root and trigger poses, from 2.12 authored values in the census's order."""
    euler_basis = runpy.run_path(str(TOOLS / 'retail_map_helpers.py'))['euler_basis']
    metadata, objectives = json.loads(metadata_raw), json.loads(objective_raw)
    level, = [row for row in metadata['maps'] if row['map']['map'] == map_name]
    classes = {row['definition_token']: row['class_name'] for row in level['objectives']['definitions']}
    instances = {token(row['name_token']): row for row in level['objectives']['instances']}
    roots = []
    for row in objectives['objects']:
        key = token(row['token'])
        require(key in instances and classes[instances[key]['definition_token']] in OBJECTIVES,
                f'Objective 0x{key:08x} is not an authored 2.12 Domination objective')
        value = {field['name']: field.get('value') for field in instances[key]['fields']}
        roots.append(dict(token=key, index=row['object_index'], pose=dict(
            translation=[value['Translate' + axis] for axis in 'XYZ'],
            rotation=matrix(euler_basis([value['Rotate' + axis] for axis in 'XYZ'])))))
    triggers = TRIGGERS['project_v212'](metadata_raw, census_raw, objective_raw)['triggers']
    source = objectives['source']
    return dict(schema=POSES, source_set=V212, retail_elf_sha256=source['source_image_sha256'],
                metadata_sha256=source['authored_catalog_sha256'],
                client_source_bindings_sha256=source['binding_capture_sha256'], map=map_name,
                level_archive_sha256=level['source']['archive_sha256'], level_clv_sha256=level['source']['clv_sha256'],
                objective_poses=sorted(roots, key=lambda row: row['index']),
                trigger_positions=[dict(objective_index=row['object_index'], trigger_index=row['trigger_index'],
                                        position=row['authored_volume']['box']['centre']) for row in triggers])


def platoons(clv, named, census):
    """The eight authored platoons as the worker names them; the census must have seen the same slots."""
    properties = {}
    for table in clv.tables('PlatoonProperties'):
        value = {row['name']: row.get('value') for row in table['fields']}
        require(table['name_token'] not in properties, 'Duplicate platoon definition')
        properties[table['name_token']] = (value['Team'], value['ID'])
    rows = []
    for name, tables in named.items():
        for table in tables:
            if table['preceding_token'] in properties:
                team, platoon = properties[table['preceding_token']]
                require(len(tables) == 1 and team in (0, 1) and platoon in range(4), 'Invalid authored platoon')
                rows.append(dict(source_token=name, team=team, platoon=platoon, slot=4 * team + platoon))
    rows.sort(key=lambda row: row['slot'])
    require([row['slot'] for row in rows] == list(range(8)) and len(properties) == 8,
            'Require the eight authored platoons, each placed once')
    seen = {token(row['token']): row['slot'] for row in census}
    require(seen == {row['source_token']: row['slot'] for row in rows},
            'The census platoon slots differ from the authored team and platoon IDs')
    return rows


def assignments(level_raw, core_raw, engine, map_name):
    clv, named, _ = SHARED['level_tables'](level_raw, map_name)
    SHARED['require_no_frago_orders'](clv, 32)
    core = json.loads(core_raw)
    require(core.get('format') == 'mag_v212_domination_core_bindings', 'Require the census Domination core layer')
    v212_census.check_source(core, 'mag_v212_domination_core_bindings', map_name)
    require(engine['initial_manual_tag'] == -1, 'A new 2.12 squad starts with a manual tag')
    return dict(schema=ASSIGNMENTS, source_set=V212, retail_elf_sha256=source_sets.identity(V212, 'engine'),
                native_manual_tag=engine['initial_manual_tag'] & 0xffffffff,
                maps=[dict(map=map_name, archive_sha256=source_sets.identity(V212, 'level:' + map_name),
                           clv_sha256=source_sets.level_clv(V212, map_name),
                           platoons=platoons(clv, named, core['platoons']))])


def filters(rows_raw):
    document = json.loads(rows_raw)
    require(document.get('format') == 'mag_retail_collision_filter_rows'
            and document['provenance']['source_set'] == V212
            and document['provenance']['retail_elf_sha256'] == source_sets.identity(V212, 'engine'),
            'Filter rows are not the 2.12 ones')
    rows = document['filter_rows']
    rebuilt = [0xffffffff] + [1] * 31  # layer 0 meets every layer; the rest comes from the pairs
    for left, right in document['enable_pairs']:
        rebuilt[left] |= 1 << right
        rebuilt[right] |= 1 << left
    require(rebuilt == rows, 'The enable pairs do not rebuild the 2.12 filter rows')
    return dict(schema=FILTERS, source_set=V212, retail_sha256=document['provenance']['retail_elf_sha256'],
                filter_rows_sha256=sha(rows_raw), initial_filter_enable_pairs=document['enable_pairs'],
                initial_filter6_allowed_layers=[layer for layer in range(32) if rows[6] >> layer & 1])


def check_members(inputs, members, map_name):
    """The row's catalogs name each other."""
    spawn, ground = sha(inputs['spawn-catalog']), sha(inputs['ground'])
    load = lambda name: json.loads(members[name])  # noqa: E731
    require(json.loads(inputs['ground'])['source']['spawn_catalog_sha256'] == spawn
            and load('forward-spawns')['spawn_catalog_sha256'] == spawn,
            'The ground catalog or the forward spawns belong to another spawn catalog')
    for name in ('hospital-turrets', 'apc-turrets'):
        require(spawn in {row['spawn_catalog_sha256'] for row in load(name)['profiles']}, f'{name} lack this row')
    require((spawn, ground) in {(row['spawn_sha256'], row['ground_sha256']) for row in load('ground-lifecycle')['profiles']},
            'The ground lifecycle lacks this row')
    schedule, = load('sim-schedule')['maps']
    require(schedule['map'] == load('structural-effects')['map'] == load('projectile-contacts')['map_name']
            == load('aircraft-links')['map'] == map_name, 'A member belongs to another map')
    if 'helo-fleet' in members:
        fleet = load('helo-fleet')
        require(fleet['spawn_catalog_sha256'] == spawn and fleet['map'] == map_name
                and fleet['source_receipt_sha256'] == [sha(members[name]) for name in
                                                       ('aircraft-links', 'helo-paths', 'helo-models')],
                'The helicopter fleet belongs to other sources')


def project(inputs, core_raw, members, paths, random_seed=None):
    """(configuration, poses, assignments, filters) of one row; `inputs` and `members` are {name: bytes}."""
    for name, raw in {**inputs, **members, 'core layer': core_raw}.items():
        if name not in BINARY:
            HOSPITAL['refuse_v1'](raw, '2.12 Domination ' + name)
    spawns, objective = json.loads(inputs['spawn-catalog']), json.loads(inputs['objective-catalog'])
    pool, = spawns['maps']
    map_name, source = pool['name'], objective['source']
    require(spawns['match_profile']['game_type'] == objective['game_type'] == 2 and objective['map_name'] == map_name
            and source['capture_qualification'] == v212_census.QUALIFICATION
            and source.get('initial_load_scope') is None
            and source['binding_capture_sha256'] == source['startup_proof_sha256'] == sha(members['census-bindings'])
            and source['authored_catalog_sha256'] == sha(inputs['metadata']),
            'The row\'s catalogs do not belong together')
    check_members(inputs, members, map_name)
    helo = [name for name in (*HELO, *HELO_AREAS) if name in members]
    require(not helo or set(HELO) <= set(helo), 'Helicopters need the fleet, models, paths and damage together')
    require(bool(helo) == (type(random_seed) is int and 0 <= random_seed < 2**32),
            'Helicopters need an operator random seed, and only they take one')
    engine = HOSPITAL['native_values'](inputs['native-witnesses'], inputs['elf'], SQUAD_SECTION, SQUAD_KINDS)['values']
    documents = [poses(inputs['metadata'], members['census-bindings'], inputs['objective-catalog'], map_name),
                 assignments(inputs['level-archive'], core_raw, engine, map_name), filters(inputs['filter-rows'])]
    config = dict(format='mag_domination_gameplay_configuration_v1', schema_version=1,
                  sequence_assets=paths['sequence-assets'], initial_assignments=resource(encode(documents[1])),
                  core=dict(scope='core_with_helo_insertion' if helo else 'core_without_helo_insertion',
                            frag_character_blast=True, qualified_poses=resource(encode(documents[0])),
                            initial_filters=resource(encode(documents[2])),
                            ground_damage_sha256=sha(members['ground-damage']),
                            ground_lifecycle_sha256=sha(members['ground-lifecycle']),
                            terrain_material_index=paths['terrain-index'],
                            terrain_material_pixels=paths['terrain-materials']))
    if helo:
        config['core']['helo'] = dict(random_seed=random_seed)
    for option, place in {**MEMBERS, **OPTIONAL, **HELO, **HELO_AREAS}.items():
        if option in members:
            target = config
            for part in place[:-1]:
                target = target[part]
            target[place[-1]] = resource(members[option])
    return config, *documents


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source_sets.add_argument(parser)
    outputs = ('output', 'poses-output', 'assignments-output', 'filters-output')
    for name in (*INPUTS, 'core-bindings', *MEMBERS, *outputs):
        parser.add_argument('--' + name, type=Path, required=True)
    for name in (*OPTIONAL, *HELO, *HELO_AREAS):
        parser.add_argument('--' + name, type=Path)
    for name in PATHS:
        parser.add_argument('--' + name, required=True, help='member path, relative to the configuration')
    parser.add_argument('--helo-random-seed', type=int, help="operator policy: the fleet's flight-delay seed")
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    value = lambda name: getattr(args, name.replace('-', '_'))  # noqa: E731
    try:
        require(args.source_set == V212, 'this projector is for the retail-v2.12 source set only')
        members = [name for name in (*MEMBERS, *OPTIONAL, *HELO, *HELO_AREAS) if value(name) is not None]
        files = {name: value(name) for name in (*INPUTS, 'core-bindings', *members)}
        targets = [value(name).resolve() for name in outputs]
        require(len(set(targets)) == 4 and not {path.resolve() for path in files.values()} & set(targets)
                and all(not path.is_relative_to(TOOLS.parents[1]) for path in targets),
                'Outputs must be distinct, apart from every input and outside the source checkout')
        results = project({name: files[name].read_bytes() for name in INPUTS}, files['core-bindings'].read_bytes(),
                          {name: files[name].read_bytes() for name in members}, {name: value(name) for name in PATHS},
                          args.helo_random_seed)
        for path, document in zip(targets, results):
            raw = encode(document)
            if args.check:
                require(path.read_bytes() == raw, f'Output differs from reproduction: {path}')
            else:
                with path.open('xb') as stream:
                    stream.write(raw)
        print(json.dumps({name: sha(encode(document)) for name, document in zip(outputs, results)}))
    except (KeyError, TypeError, ValueError, OSError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')


if __name__ == '__main__':
    main()
