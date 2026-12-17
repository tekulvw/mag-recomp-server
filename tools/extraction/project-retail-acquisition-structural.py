#!/usr/bin/env python3
"""Bind verified Acquisition Structural entries, native FSP rows and authored script hooks.

`--source-set` is required. retail-v1.0 reads the v1.0 receipts (initial objective capture, trigger
proof, Sim schedule). retail-v2.12 reads only 2.12 sources:
- bindings: the set's `retail_maps` catalog (`--metadata`), the map's clean level overlay
  (`--level-archive`, CLV pinned), the 2.12 game archive (`--game`, server scripts), the 2.12
  pool-census objective catalog (`--objective-catalog`, object indices) and the census-bound 2.12
  spawn catalog (`--spawn-catalog`, spawn indices);
- interactions: the census objective layer (`--objective-layer`: per-objective trigger order and
  the objective Sim order) and the 2.12 authored trigger volumes (`--trigger-volumes`), with the
  2.12 engine as `--native-elf`.
An objective without a census trigger order, or a Sim order that differs from the catalog, stops
the run; nothing is filled from v1.0.
"""
import argparse
from collections import defaultdict
import hashlib
import json
import math
from pathlib import Path
import runpy
import struct
import sys

TOOLS = Path(__file__).resolve().parent
sys.path.insert(0, str(TOOLS))
import source_sets  # noqa: E402
import v212_census  # noqa: E402

METADATA = '38703201deb85a4bf836164492658344b109eebb68274b5179b71b53bb93a9ab'
RETAIL = '0089f0d6d17e48533ce7ff8d943dddd03487b925e7b04a1a055bfb907568694c'
STRUCTURAL = 'ObjectiveDemolitionStructuralProperties'
SECURE = 'ObjectiveSecureAndHoldProperties'
ARRIVAL = 'ObjectiveArrivalProperties'
TRIGGER = 'ObjectiveTriggerProperties'
DEMOLITION_TRIGGER = 'deadbeef000000010000000003'
TRIGGER_PROOF_SHA256 = 'ec2a29ac5a59a2d78b2ca15da4effe35a658033527af9b6f1314280040612efe'
SIM_SCHEDULE_SHA256 = '89d7579b5e32c54fee5bd7e21d315eba9800b4833e4ffdbc7721caad371870cf'
TACTICAL = '/run/mag/ps3/scripts/objective_control/tactical_asset_control.lua'
TERTIARY = '/run/mag/ps3/scripts/objective_control/tertiary_objective_control.lua'
SCRIPTS = {
    TACTICAL: '62b59a815a6942a3f85847bae1251dd56c73ff6e146d87c3174c38f088e99c61',
    TERTIARY: 'f4fd90f9fa70fc6ebdbf993b6012d7e6fe714a089db1f7039436e51cfd7e2acc',
}
HOOKS = {'DeactivatedScript': 1, 'RepairedScript': 6, 'CompletedScript': 7}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(payload):
    return hashlib.sha256(payload).hexdigest()


def token(value):
    require(isinstance(value, str) and value.startswith('0x') and len(value) == 10,
            'Invalid authored token')
    return int(value[2:], 16)


def unique(rows, key):
    result = {row[key]: row for row in rows}
    require(len(result) == len(rows), f'Duplicate source {key}')
    return result


def enum(field):
    raw = bytes.fromhex(field['raw_hex'])
    require(len(raw) == 13 and raw[:9] == bytes.fromhex('deadbeef0000000100'),
            'Invalid source enum')
    return struct.unpack_from('>I', raw, 9)[0]


def script_hook(script, owner, platoons, destinations):
    require(script['immediate'] and not script['delayed'], 'Unqualified Structural script timing')
    row = script['immediate']
    require(row['delay_ms'] == 0 and row['member'] in SCRIPTS, 'Unqualified Structural script identity')
    require(all(arg.keys() == {'Object', 'Number'} and arg['Number'] == 0
                for arg in row['parameters']), 'Unqualified Structural script argument')
    args = [token(arg['Object']) for arg in row['parameters']]
    require(args and args[0] == owner, 'Script reads a different underlying objective')
    fn = row['function']
    if row['member'] == TACTICAL and fn == 'AntiaircraftControl':
        require(len(args) == 6 and platoons.get(args[5]) in (0, 1), 'Invalid anti-air script binding')
        require(len(set(args[1:5])) == 4, 'Duplicate anti-air spawn target')
        return {'function': 'antiaircraft', 'platoon': platoons[args[5]],
                'spawns': [destinations[arg] for arg in args[1:5]]}, args[1:5]
    if row['member'] == TACTICAL and fn in ('MortarControl', 'SensorControl'):
        require(len(args) == 2 and platoons.get(args[1]) in (4, 5), 'Invalid defensive script binding')
        return {'function': 'mortar' if fn == 'MortarControl' else 'sensor',
                'platoon': platoons[args[1]]}, []
    if row['member'] == TERTIARY and fn == 'MotorPoolControl':
        require(len(args) == 2, 'Invalid motor-pool script binding')
        return {'function': 'motor_pool', 'spawn': destinations[args[1]]}, args[1:]
    raise ValueError(f'Unsupported Structural script function {fn}')


def V1_ABSENT_HOOK(map_name, field, script_token):
    """v1.0: Subpen's four Deactivated hooks name an unplaced ScriptObject; with no field, the count."""
    if field is None:
        return 4 if map_name == 'mag_alaska_subpen_final' else 0
    return map_name == 'mag_alaska_subpen_final' and field == 'DeactivatedScript' and script_token == '0xce51686a'


def bind_rows(parsed, script_helper, scripts, authored, pool, objective, absent_hook):
    """Structural rows (hooks, linked spawns) and squad spawn lists from the authored level.

    `objective` supplies each objective token's index, `pool` each spawn token's index; the
    authored CLV supplies the platoons, script hooks, forward-spawn links and squad membership.
    """
    script_helper['register'](parsed, 'PlatoonProperties')
    values = script_helper['values']
    platoon_defs = {table['name_token']: values(table['fields'])
                    for table in parsed.tables('PlatoonProperties')}
    placed_objects = list(parsed.tables('InstanceProperties'))
    placed_tokens = {values(row['fields'])['Name'] for row in placed_objects}
    platoons = {}
    for row in placed_objects:
        if row['preceding_token'] not in platoon_defs:
            continue
        data = platoon_defs[row['preceding_token']]
        index = 4 * data['Team'] + data['ID']
        key = token(values(row['fields'])['Name'])
        require(key not in platoons and index not in platoons.values(), 'Duplicate original platoon')
        platoons[key] = index
    require(set(platoons.values()) == {0, 1, 4, 5}, 'Incomplete original platoon roster')
    points = {token(row['name_token']): row for row in authored['points']}
    placed = unique(pool['locations'], 'token')
    require(placed.keys() == points.keys(), 'Original spawn point coverage mismatch')
    graph = authored['objectives']
    definitions = unique(graph['definitions'], 'definition_token')
    instances = {token(row['name_token']): definitions[row['definition_token']]
                 for row in graph['instances']}
    indices = {token(row['token']): row['object_index'] for row in objective['objects']}
    require(indices.keys() <= instances.keys() and len(set(indices.values())) == len(indices),
            'Original objective binding coverage mismatch')
    rows = {}
    passive = set()
    absent_hooks = 0
    for key, definition in instances.items():
        if definition['class_name'] != STRUCTURAL:
            continue
        fields = definition['fields']
        found = {}
        for field, value in fields.items():
            if not field.endswith('Script') or value['raw_hex'] == '00000000':
                continue
            require(field in HOOKS, 'An original Structural hook requires another state')
            script_token = '0x' + value['raw_hex']
            if script_token not in scripts:
                require(absent_hook(pool['name'], field, script_token) and script_token not in placed_tokens,
                        'A Structural hook is missing its original ScriptObject')
                absent_hooks += 1
                continue
            hook, targets = script_hook(scripts[script_token], key, platoons, indices)
            passive.update(targets)
            found[HOOKS[field]] = hook
        require(fields['Active']['raw_hex'] == '01'
                and fields['InitialActiveState']['raw_hex'] == 'deadbeef000000010000000000',
                'Unqualified Structural MissionStart request')
        rows[key] = {'token': key, 'class': 'structural', 'hooks': found, 'start_deactivated': True}
    expected_absent = absent_hook(pool['name'], None, None)
    require((expected_absent is None or absent_hooks == expected_absent)
            and sum(len(row['hooks']) for row in rows.values()) + absent_hooks == 30
            and len(passive) == 12,
            'Incomplete original Structural callback coverage')
    for key in passive:
        definition = instances[key]
        fields = definition['fields']
        require(definition['class_name'] in (STRUCTURAL, SECURE)
                and enum(fields['SubType']) == 0
                and fields['Sequences']['raw_hex'] == '0000000100000000'
                and all(v['raw_hex'] == '00000000' for k,v in fields.items() if k.endswith('Script')),
                'A linked spawn has active scripts or sequences')
        if definition['class_name'] == STRUCTURAL:
            require(fields['DamageValue']['value'] == 0
                    and fields['CharacterDamageOverTimeValue']['value'] == 0,
                    'A passive motor-pool spawn objective deals damage')
        else:
            rows[key] = {'token': key, 'class': 'secure_hold', 'hooks': {}, 'start_deactivated': False}
    require(rows.keys() <= indices.keys(), "Missing Structural objective identity")

    for key, row in rows.items():
        fields = instances[key]['fields']
        require(fields['ActivationScoreValue']['value'] == fields['DeactivationScoreValue']['value'] == 0,
                'A sourced Structural entry has direct score effects')
        fsp = int(fields['ForwardSpawnPoint']['raw_hex'], 16)
        row['spawn'] = None
        if fsp:
            original_point = points[fsp]
            user = original_point['user_class']
            vehicle = user == 1
            require((user, original_point['spawn_type']) in ((0, 4), (0, 5), (0, 8), (1, 7)),
                    'Unqualified Structural linked vehicle source')
            row['spawn'] = {
                'token': fsp, 'index': placed[fsp]['index'], 'team': original_point['team'],
                'user_class': user, 'spawn_type': original_point['spawn_type'],
                'fsp_type': enum(fields['FSPType']), 'vehicle': vehicle,
            }
    squads = defaultdict(dict)
    names = ('Alpha', 'Bravo', 'Charlie', 'Delta')
    for key, original_point in points.items():
        for link in original_point['squad_links']:
            slot = link['team'] * 16 + link['platoon_id'] * 4 + names.index(link['squad'])
            require(link['slot'] not in squads[slot], 'Duplicate original squad spawn slot')
            squads[slot][link['slot']] = key
    require(set(squads) == {0,1,2,3,4,5,6,7,16,17,18,19,20,21,22,23},
            'Incomplete original squad membership')
    squad_rows = {}
    for slot, members in squads.items():
        keys = [key for _, key in sorted(members.items())]
        fallback = next((key for key in keys if points[key]['category'] == 0), None)
        squad_rows[slot] = {
            'points': [(placed[key]['index'], key) for key in keys],
            'category_zero': [placed[fallback]['index'], fallback] if fallback is not None else None,
        }
    by_index = {index: rows[key] for key, index in sorted(indices.items(), key=lambda row: row[1]) if key in rows}
    return by_index, dict(sorted(squad_rows.items()))


def project(disc, metadata_path, objective_path, spawn_path, game_path):
    metadata_raw = metadata_path.read_bytes()
    require(sha(metadata_raw) == METADATA, 'Wrong original retail map metadata')
    metadata = json.loads(metadata_raw)
    objective = json.loads(objective_path.read_bytes())
    spawn = json.loads(spawn_path.read_bytes())
    require(objective['game_type'] == spawn['match_profile']['game_type'] == 1
            and len(spawn['maps']) == 1, 'Require Acquisition profile inputs')
    pool, = spawn['maps']
    source = objective['source']
    require(pool['name'] == objective['map_name'] and pool['runtime_indices_verified']
            and source['authored_catalog_sha256'] == METADATA
            and source['source_image_sha256'] == RETAIL
            and source['capture_qualification'] == 'native_source_gameplay',
            'Objective or spawn profile source mismatch')
    authored, = [row for row in metadata['maps'] if row['map']['map'] == pool['name']]
    require(authored['map']['mode_enum'] == 'GameType128', 'Wrong authored mode')
    level_source = authored['source']
    builder = runpy.run_path(str(TOOLS / 'build-retail-spawn-catalog.py'))
    original = builder['extractor']()
    script_helper = runpy.run_path(str(TOOLS / 'project-retail-sabotage-objectives.py'))
    build = runpy.run_path(str(TOOLS / 'extract-retail-domination.py'))
    game = game_path.read_bytes()
    require(sha(game) == builder['GAME_ARCHIVE_SHA256'], 'Wrong original game archive')
    archive = original.Psarc(game)
    hashes = {}
    scripts, _ = build['read_script_bindings'](disc, authored, original, script_helper, archive, hashes)
    require({member: hashes.get(member) for member in SCRIPTS} == SCRIPTS,
            'Structural script source changed')
    scripts = unique(scripts, 'instance_token')
    original_level = (disc / level_source['archive']).read_bytes()
    require(sha(original_level) == level_source['archive_sha256'], 'Wrong original level archive')
    level = original.Psarc(original_level)
    clv = level.extract(level.names.index(level_source['clv_member']) + 1)
    require(sha(clv) == level_source['clv_sha256'], 'Wrong original CLV')
    parsed = original.retail_clv(clv)
    rows, squad_rows = bind_rows(parsed, script_helper, scripts, authored, pool, objective, V1_ABSENT_HOOK)
    return {
        'schema': 'mag_acquisition_structural_bindings_v1',
        'map': pool['name'], 'metadata_sha256': METADATA,
        'initial_objective_sha256': source['binding_capture_sha256'],
        'level_archive_sha256': level_source['archive_sha256'],
        'level_clv_sha256': level_source['clv_sha256'],
        'rows': rows,
        'squads': squad_rows,
    }


def interaction_triggers(receipt, by_token, instances, definitions):
    def definition(instance):
        return definitions[instance['definition_token']]

    authored = {key: definition(row)['fields'] for key, row in instances.items()
                if definition(row)['class_name'] == TRIGGER}
    bound = {token(row['trigger_token']): row for row in unique(receipt['triggers'], 'trigger_token').values()}
    require(bound.keys() == authored.keys(), 'Incomplete original trigger inventory')
    by_object = defaultdict(dict)
    for key, row in bound.items():
        volume = row['authored_volume']
        owner = token(row['objective_token'])
        index = row['client_trigger_index']
        source = authored[key]
        cls = definition(instances[owner])['class_name']
        require(owner == int(source['ObjectiveID']['raw_hex'], 16) == token(volume['objective_token'])
                and key == token(volume['trigger_token'])
                and cls == volume['objective_class']
                and source['TriggerType']['raw_hex'] == volume['trigger_type_raw_hex']
                and source['ObjectiveTriggerVolume']['token'] == volume['volume_token']
                and volume['volume_class'] == 'TriggerVolumeBoxProperties'
                and row['objective_initial_client_network_index'] == by_token[owner]['object_index']
                and type(index) is int and 0 <= index < 255 and index == row['sim_trigger_index']
                and row['family56_level_object_slot'] is None
                and index not in by_object[owner],
                'Unqualified original trigger binding')
        by_object[owner][index] = volume
    for owner, vector in by_object.items():
        require(sorted(vector) == list(range(len(vector))), 'Incomplete original trigger vector')
        if definition(instances[owner])['class_name'] == STRUCTURAL:
            require(all(volume['trigger_type_raw_hex'] == DEMOLITION_TRIGGER
                        for volume in vector.values()), 'Unqualified Structural trigger type')
    return by_object


def project_interactions(metadata_raw, objective_raw, bindings, trigger_raw, schedule_raw):
    require(sha(metadata_raw) == METADATA, 'Wrong original retail map metadata')
    require(sha(trigger_raw) == TRIGGER_PROOF_SHA256, 'Unqualified Acquisition trigger proof')
    require(sha(schedule_raw) == SIM_SCHEDULE_SHA256, 'Unqualified Acquisition Sim schedule')
    metadata, objective, trigger, schedule = map(
        json.loads, (metadata_raw, objective_raw, trigger_raw, schedule_raw)
    )
    source = objective['source']
    name = objective['map_name']
    require(objective['format'] == 'mag_retail_objective_catalog' and objective['schema_version'] == 1
            and objective['game_type'] == 1 and objective['entity_family'] == objective['network_type'] == 12
            and source['capture_qualification'] == 'native_source_gameplay'
            and source['authored_catalog_sha256'] == METADATA and source['source_image_sha256'] == RETAIL
            and bindings['schema'] == 'mag_acquisition_structural_bindings_v1' and bindings['map'] == name
            and bindings['metadata_sha256'] == METADATA
            and bindings['initial_objective_sha256'] == source['binding_capture_sha256'],
            'Wrong Acquisition gameplay catalog identity')
    require(trigger['status'] == 'COMMON_TRIGGER_VECTOR_WITNESSES_REPLAYED_ON_ACQUISITION_SOURCE_INPUTS'
            and schedule['schema'] == 'mag_acquisition_objective_sim_schedule_v1'
            and schedule['status'] == 'RETAIL_SIM_SOURCE_ORDER_BOUND'
            and schedule['retail_elf_sha256'] == RETAIL and schedule['metadata_sha256'] == METADATA
            and schedule['client_source_bindings_sha256'] == source['binding_capture_sha256'],
            'Unqualified Acquisition interaction evidence')

    def map_row(receipt):
        row, = [row for row in receipt['maps'] if row['map']['map'] == name]
        return row

    authored, vectors, sim = map(map_row, (metadata, trigger, schedule))
    level = authored['source']
    require(authored['map']['mode_enum'] == 'GameType128'
            and authored['map'] == vectors['map'] == sim['map']
            and level == vectors['source'] == sim['source']
            and bindings['level_archive_sha256'] == level['archive_sha256']
            and bindings['level_clv_sha256'] == level['clv_sha256'], 'Original level source mismatch')

    definitions = unique(authored['objectives']['definitions'], 'definition_token')
    instances = {token(row['name_token']): row for row in
                 unique(authored['objectives']['instances'], 'name_token').values()}
    classes = {key: definitions[row['definition_token']]['class_name'] for key, row in instances.items()}
    roster = {key for key, cls in classes.items() if cls in (STRUCTURAL, SECURE, ARRIVAL)}
    by_token = {token(row['token']): row for row in unique(objective['objects'], 'token').values()}
    require(by_token.keys() == roster
            and [(row['object_index'], token(row['token']), classes[token(row['token'])])
                 for row in objective['objects']]
            == [(row['sim_slot'], token(row['token']), row['class_name']) for row in sim['objects']],
            'Original Sim schedule and objective catalog disagree')
    bound = bindings['rows']
    require({row['token'] for row in bound.values() if row['class'] == 'structural'}
            == {key for key in roster if classes[key] == STRUCTURAL}, 'Incomplete native Structural roster')
    vectors = interaction_triggers(vectors, by_token, instances, definitions)
    return apply_interactions(objective, bindings, instances, definitions, classes, vectors)


def apply_interactions(objective, bindings, instances, definitions, classes, vectors):
    """Native Structural rules and ordered trigger positions for every bound Structural objective."""
    bound = bindings['rows']
    shared = runpy.run_path(str(TOOLS / 'project-retail-domination-gameplay-objectives.py'))
    fields, integer, range_fields, repair_rule, demolition_rule = (shared[key] for key in
        ('fields', 'integer', 'range_fields', 'structural_repair', 'structural_demolition'))

    result = []
    rows = {}
    for obj in objective['objects']:
        key = token(obj['token'])
        index = obj['object_index']
        instance = instances[key]
        if index in bound:
            cls = 'structural' if classes[key] == STRUCTURAL else 'secure_hold'
            require(bound[index]['token'] == key and bound[index]['class'] == cls
                    and classes[key] in (STRUCTURAL, SECURE), 'Structural row slot/class mismatch')
            rows[index] = dict(bound[index], trigger_positions=[])
        if classes[key] != STRUCTURAL:
            result.append(obj)
            continue
        require(index in rows and not {'native_class', 'interaction', 'repair', 'demolition'}.intersection(obj),
                'Conflicting source Structural objective rules')
        raw = fields(definitions[instance['definition_token']])
        placed = {row['name']: row['value'] for row in instance['fields']}
        owner = integer(raw['OwnerTeam'], 1)
        score = dict(owner_team=owner, activation_score=raw['ActivationScoreValue'],
                     deactivation_score=raw['DeactivationScoreValue'])
        require(score['activation_score'] == score['deactivation_score'] == 0,
                'An original Structural interaction requires direct score effects')
        repair = repair_rule(raw, owner)
        native = dict(obj, native_class='structural', repair=repair)
        vector = vectors.get(key, {})
        ordered = [vector[index] for index in range(len(vector))]
        require(repair['can_repair'] == bool(ordered),
                'Unqualified ordinary Structural repair capability')
        if ordered:
            positions = [volume['trigger_position'] for volume in ordered]
            require(all(len(p) == 3 and all(math.isfinite(x) for x in p) for p in positions),
                    'Invalid original trigger placement position')
            boxes = [{key: volume['box'][key] for key in ('centre', 'axes', 'half_extents')}
                     for volume in ordered]
            pose = [placed['Translate' + axis] for axis in 'XYZ']
            native['demolition'] = demolition_rule(raw, range_fields(pose, boxes), score)
            rows[index]['trigger_positions'] = positions
        result.append(native)
    require(rows.keys() == bound.keys(), 'Unbound Structural binding row')
    return dict(objective, objects=result), dict(
        bindings, schema='mag_acquisition_structural_bindings_v2', rows=rows)


def V212_ABSENT_HOOK(map_name, field, script_token):
    """2.12: a hook naming a ScriptObject the level never places has nothing to call and is skipped
    (bind_rows checks that it is unplaced); the number of such hooks is not pinned."""
    return None if field is None else True


def v212_authored(metadata_raw, map_name):
    """The 2.12 retail maps row of one Acquisition map (CLV pinned by the source set)."""
    source_sets.check(source_sets.V212, 'retail_maps', metadata_raw)
    metadata = json.loads(metadata_raw)
    rows = [row for row in metadata['maps'] if row['map']['map'] == map_name]
    require(len(rows) == 1 and rows[0]['map']['mode_enum'] == 'GameType128'
            and rows[0]['source']['clv_sha256'] == source_sets.level_clv(source_sets.V212, map_name),
            f'retail maps catalog has no 2.12 Acquisition row for {map_name}')
    return metadata, rows[0]


def v212_objective(objective, metadata_raw, map_name):
    source = objective['source']
    require(objective.get('format') == 'mag_retail_objective_catalog' and objective['game_type'] == 1
            and objective['map_name'] == map_name
            and source['capture_qualification'] == v212_census.QUALIFICATION
            and source['source_image_sha256'] == source_sets.identity(source_sets.V212, 'engine')
            and source['authored_catalog_sha256'] == sha(metadata_raw),
            'objective catalog is not the 2.12 pool-census catalog of this map')
    return source


def project_v212(metadata_raw, objective_raw, spawn_raw, game_raw, level_raw):
    """2.12 Structural bindings: authored 2.12 level, scripts and census-bound indices."""
    objective, spawn = json.loads(objective_raw), json.loads(spawn_raw)
    require(spawn['format'] == 'mag_spawn_catalog' and spawn['match_profile']['game_type'] == 1
            and len(spawn['maps']) == 1, 'Require one Acquisition spawn profile')
    pool, = spawn['maps']
    name = pool['name']
    provenance = json.loads(spawn['source'])
    require(pool['runtime_indices_verified'] is True
            and pool.get('runtime_indices_basis') in v212_census.INDEX_BASES.values()
            and provenance.get('level_clv_sha256') == source_sets.level_clv(source_sets.V212, name)
            and provenance.get('game_archive_sha256') == source_sets.identity(source_sets.V212, 'game_archive'),
            'spawn catalog is not bound by the 2.12 pool census')
    metadata, authored = v212_authored(metadata_raw, name)
    source = v212_objective(objective, metadata_raw, name)
    level_sha = source_sets.check_level(source_sets.V212, name, level_raw)
    source_sets.check(source_sets.V212, 'game_archive', game_raw)
    builder = runpy.run_path(str(TOOLS / 'build-retail-spawn-catalog.py'))
    original = builder['extractor']()
    script_helper = runpy.run_path(str(TOOLS / 'project-retail-sabotage-objectives.py'))
    domination = runpy.run_path(str(TOOLS / 'extract-retail-domination.py'))
    level = original.Psarc(level_raw)
    clv = level.extract(level.names.index(authored['source']['clv_member']) + 1)
    require(sha(clv) == authored['source']['clv_sha256'], 'Wrong 2.12 CLV')
    parsed = original.retail_clv(clv)
    hashes = {}
    scripts = unique(domination['script_bindings'](original.retail_clv(clv), script_helper,
                                                   original.Psarc(game_raw), hashes), 'instance_token')
    rows, squad_rows = bind_rows(parsed, script_helper, scripts, authored, pool, objective, V212_ABSENT_HOOK)
    return {
        'schema': 'mag_acquisition_structural_bindings_v1',
        'map': name, 'metadata_sha256': sha(metadata_raw),
        'initial_objective_sha256': source['binding_capture_sha256'],
        'level_archive_sha256': level_sha,
        'level_clv_sha256': authored['source']['clv_sha256'],
        'rows': rows,
        'squads': squad_rows,
    }


def v212_trigger_vectors(layer, authored, volumes_raw, by_token, instances, definitions):
    """owner token -> {census trigger index: 2.12 authored volume} for every authored trigger."""
    volumes = json.loads(volumes_raw)
    require(volumes.get('format') == 'mag_retail_objective_trigger_volumes'
            and volumes.get('source_set') == source_sets.V212, 'trigger volumes are not the 2.12 catalog')
    name = authored['map']['map']
    rows = [row for row in volumes['maps'] if row['map'] == name]
    require(len(rows) == 1 and rows[0]['source']['clv_sha256'] == authored['source']['clv_sha256'],
            f'trigger volumes have no 2.12 row for {name}')
    by_trigger = {}
    for row in rows[0]['objectives']:
        for volume in row['triggers']:
            require(token(volume['trigger_token']) not in by_trigger, 'Duplicate 2.12 trigger volume')
            by_trigger[token(volume['trigger_token'])] = volume
    authored_triggers = {key: definitions[row['definition_token']]['fields'] for key, row in instances.items()
                         if definitions[row['definition_token']]['class_name'] == TRIGGER}
    require(by_trigger.keys() == authored_triggers.keys(), 'Incomplete 2.12 trigger volume inventory')
    order = {key: row['triggers'] for key, row in layer['objects'].items()}
    by_object = defaultdict(dict)
    for key, fields in authored_triggers.items():
        volume = by_trigger[key]
        owner = int(fields['ObjectiveID']['raw_hex'], 16)
        require(owner == token(volume['objective_token'])
                and fields['TriggerType']['raw_hex'] == volume['trigger_type_raw_hex']
                and fields['ObjectiveTriggerVolume']['token'] == volume['volume_token']
                and volume['volume_class'] == 'TriggerVolumeBoxProperties'
                and definitions[instances[owner]['definition_token']]['class_name'] == volume['objective_class'],
                'Unqualified 2.12 trigger volume')
        require(owner in by_token, f'Trigger 0x{key:08x} belongs to an objective the census did not bind')
        require(key in order.get(owner, []),
                f'The census gives no trigger order for 0x{key:08x} of objective 0x{owner:08x}')
        by_object[owner][order[owner].index(key)] = volume
    for owner, vector in by_object.items():
        require(sorted(vector) == list(range(len(vector))) and len(vector) == len(order[owner]),
                'Incomplete 2.12 trigger vector')
        if definitions[instances[owner]['definition_token']]['class_name'] == STRUCTURAL:
            require(all(volume['trigger_type_raw_hex'] == DEMOLITION_TRIGGER for volume in vector.values()),
                    'Unqualified Structural trigger type')
    return by_object


def project_interactions_v212(metadata_raw, objective_raw, bindings, layer_raw, volumes_raw):
    """2.12 Structural interactions: census trigger and Sim order over 2.12 authored volumes."""
    objective = json.loads(objective_raw)
    name = objective['map_name']
    metadata, authored = v212_authored(metadata_raw, name)
    source = v212_objective(objective, metadata_raw, name)
    require(objective['schema_version'] == 1
            and bindings['schema'] == 'mag_acquisition_structural_bindings_v1' and bindings['map'] == name
            and bindings['metadata_sha256'] == sha(metadata_raw)
            and bindings['initial_objective_sha256'] == source['binding_capture_sha256'] == sha(layer_raw)
            and bindings['level_clv_sha256'] == authored['source']['clv_sha256'],
            'Wrong Acquisition gameplay catalog identity')
    layer = v212_census.objective_slots(layer_raw, name)
    definitions = unique(authored['objectives']['definitions'], 'definition_token')
    instances = {token(row['name_token']): row for row in
                 unique(authored['objectives']['instances'], 'name_token').values()}
    classes = {key: definitions[row['definition_token']]['class_name'] for key, row in instances.items()}
    roster = {key for key, cls in classes.items() if cls in (STRUCTURAL, SECURE, ARRIVAL)}
    by_token = {token(row['token']): row for row in unique(objective['objects'], 'token').values()}
    require(by_token.keys() == roster, 'The 2.12 objective catalog and the authored roster disagree')
    require(all(layer['objects'][key]['object_index'] == row['object_index'] for key, row in by_token.items()),
            'The census layer and the objective catalog disagree on objective slots')
    require(layer['ordered_tokens'] is not None, 'The census gives no objective Sim order')
    require(layer['ordered_tokens'] == [token(row['token']) for row in objective['objects']],
            'The census Sim order and the objective catalog order disagree')
    bound = bindings['rows']
    require({row['token'] for row in bound.values() if row['class'] == 'structural'}
            == {key for key in roster if classes[key] == STRUCTURAL}, 'Incomplete native Structural roster')
    vectors = v212_trigger_vectors(layer, authored, volumes_raw, by_token, instances, definitions)
    return apply_interactions(objective, bindings, instances, definitions, classes, vectors)


def write_projected(path, result, check):
    raw = (json.dumps(result, indent=2, allow_nan=False) + '\n').encode()
    if check:
        require(path.read_bytes() == raw, 'Acquisition Structural projection differs from reproduction')
    else:
        with path.open('xb') as file:
            file.write(raw)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source_sets.add_argument(parser)
    for arg in ('metadata', 'objective-catalog', 'spawn-catalog', 'game', 'output'):
        parser.add_argument('--' + arg, type=Path, required=True)
    parser.add_argument('--disc', type=Path, help='retail-v1.0: the disc root holding the level archive')
    parser.add_argument('--level-archive', type=Path, help="retail-v2.12: the map's clean level overlay")
    interaction_args = ('native-elf', 'trigger-proof', 'sim-schedule', 'objective-layer', 'trigger-volumes',
                        'objective-output')
    for arg in interaction_args:
        parser.add_argument('--' + arg, type=Path)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    v212 = args.source_set == source_sets.V212
    elf, trigger, schedule, layer, volumes, objective_output = (getattr(args, name.replace('-', '_'))
                                                                for name in interaction_args)
    evidence = (layer, volumes) if v212 else (trigger, schedule)
    crossed = (trigger, schedule, args.disc) if v212 else (layer, volumes, args.level_archive)
    if any(crossed):
        parser.error('retail-v1.0 takes --disc, --trigger-proof and --sim-schedule; '
                     'retail-v2.12 takes --level-archive, --objective-layer and --trigger-volumes')
    if (args.level_archive if v212 else args.disc) is None:
        parser.error('retail-v2.12 requires --level-archive' if v212 else 'retail-v1.0 requires --disc')
    interaction = (elf, *evidence, objective_output)
    if any(interaction) and not all(interaction):
        parser.error('Ordinary Structural projection requires all interaction inputs and --objective-output')
    outputs = [path.resolve() for path in (args.output, objective_output) if path is not None]
    inputs = {path.resolve() for path in
              (args.metadata, args.objective_catalog, args.spawn_catalog, args.game, args.level_archive,
               elf, *evidence)
              if path is not None}
    if len(set(outputs)) != len(outputs) or any(
            path.is_relative_to(TOOLS.parents[1]) or path in inputs for path in outputs):
        parser.error('Outputs must be distinct paths outside the source checkout and inputs')
    if not args.check and any(path.exists() for path in outputs):
        parser.error('Projection outputs must be new files')
    try:
        if elf:
            if v212:
                source_sets.check(source_sets.V212, 'engine', elf.read_bytes())
            else:
                with elf.open('rb') as image:
                    require(hashlib.file_digest(image, 'sha256').hexdigest() == RETAIL, 'Wrong original retail ELF')
        if v212:
            bindings = project_v212(args.metadata.read_bytes(), args.objective_catalog.read_bytes(),
                                    args.spawn_catalog.read_bytes(), args.game.read_bytes(),
                                    args.level_archive.read_bytes())
        else:
            bindings = project(args.disc, args.metadata, args.objective_catalog, args.spawn_catalog, args.game)
        if elf:
            if v212:
                objective, bindings = project_interactions_v212(
                    args.metadata.read_bytes(), args.objective_catalog.read_bytes(), bindings,
                    layer.read_bytes(), volumes.read_bytes())
            else:
                objective, bindings = project_interactions(args.metadata.read_bytes(),
                    args.objective_catalog.read_bytes(), bindings, trigger.read_bytes(), schedule.read_bytes())
            write_projected(objective_output, objective, args.check)
        write_projected(args.output, bindings, args.check)
    except (KeyError, ValueError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')


if __name__ == '__main__':
    main()
