#!/usr/bin/env python3
"""Join reviewed retail token/slot bindings with authored objective startup data.

No ordinal fallback, original binary resource loading, Lua execution, client
launch or automatic catalog activation is performed. Capture normalization is
an independent review step; this tool consumes its explicit qualified result.

`--source-set` (required) selects the build. retail-v1.0 reads the reviewed v1.0
token/slot capture (`--bindings`) and startup proof (`--startup-proof`). retail-v2.12
reads only the 2.12 pool-census objective layer (`--census-bindings`,
`mag_v212_objective_slot_bindings`): its slots, and the startup mapping observed in
the census's mission-start phase. The authored catalog, rules and every identity must
come from the same set; a v1.0 capture or proof is never accepted for 2.12.
"""
import argparse
import json
import math
from pathlib import Path
import re
import runpy
import struct
import sys

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'tools/extraction'))
import source_sets  # noqa: E402
import v212_census  # noqa: E402

HELPER = ROOT / 'tools/extraction/project-retail-objective-observer.py'
_api = runpy.run_path(str(HELPER))
require, load, token, fields, emit = (_api[k] for k in ('require', 'load', 'token', 'fields', 'emit'))


def uint(value, maximum, label):
    require(type(value) is int and 0 <= value <= maximum, 'invalid ' + label)
    return value


def digest(value, label):
    require(isinstance(value, str) and re.fullmatch('[0-9a-f]{64}', value), 'invalid ' + label)
    return value


def float32(value, label):
    require(type(value) in (int, float) and math.isfinite(value)
            and abs(value) <= 3.4028234663852886e38, 'invalid ' + label)
    return struct.unpack('>f', struct.pack('>f', value))[0]


def interactions(graph, maximum_distance):
    # This point-distance limit is a development policy, not a recovered
    # original trigger-volume range. Only linked secure-and-hold and structural
    # demolition objectives qualify; unlinked proxy objectives remain excluded.
    radius = float32(maximum_distance, 'interaction radius')
    require(radius > 0, 'interaction radius must be positive')
    definitions = {token(row['definition_token']): row for row in graph['objectives']['definitions']}
    linked = {}
    for row in graph['trigger_links']:
        name = token(row['objective_instance_token'])
        linked[name] = linked.get(name, 0) + 1
    result = {}
    for row in graph['objectives']['instances']:
        name = token(row['name_token'])
        definition = definitions[token(row['definition_token'])]
        class_name = definition['class_name']
        if name not in linked or class_name not in (
                'ObjectiveSecureAndHoldProperties', 'ObjectiveDemolitionStructuralProperties'):
            continue
        prop = {key: value['value'] for key, value in definition['fields'].items() if 'value' in value}
        prop.update(fields(row['fields']))
        can_deactivate = prop['CanDeactivate']
        require(type(can_deactivate) is bool, 'invalid authored CanDeactivate')
        common = {
            'owner_team': uint(prop['OwnerTeam'], 1, 'authored OwnerTeam'),
            'position': [float32(prop['Translate' + axis], 'authored Translate' + axis) for axis in 'XYZ'],
            'trigger_count': uint(linked[name], 255, 'linked trigger count'),
            'maximum_distance_m': radius,
            'distance_policy': 'development_point_distance',
        }
        if class_name == 'ObjectiveSecureAndHoldProperties':
            result[name] = {'interaction': dict(common,
                activate_ms=uint(prop['TimeToActivateMs'], 0xffffffff, 'authored TimeToActivateMs'),
                complete_ms=uint(prop['TimeToCompleteMs'], 0xffffffff, 'authored TimeToCompleteMs'),
                deactivate_ms=uint(prop['TimeToDeactivateMs'], 0xffffffff, 'authored TimeToDeactivateMs'),
                can_deactivate=can_deactivate)}
        else:
            timings = {key: uint(prop[source], 3_600_000, 'authored ' + source)
                       for key, source in [('arm_ms', 'TimeToArmMs'),
                                           ('detonate_ms', 'TimeToDetonateMs'),
                                           ('defuse_ms', 'TimeToDefuseMs')]}
            require(all(timings.values()), 'demolition timings must be positive')
            result[name] = {'demolition': dict(common, **timings,
                can_defuse=can_deactivate,
                activation_score=uint(prop['ActivationScoreValue'], 0xffffffff, 'authored ActivationScoreValue'),
                deactivation_score=uint(prop['DeactivationScoreValue'], 0xffffffff, 'authored DeactivationScoreValue'))}
    return result


def attach_trigger_volumes(graph, rules, volumes):
    """Replace the development sphere with authored trigger boxes.

    volumes is extract-retail-objective-volumes.py output. Each qualifying rule
    must receive exactly the boxes of the triggers the authored graph links to it.
    """
    require(volumes.get('format') == 'mag_retail_objective_trigger_volumes'
            and volumes.get('schema_version') == 1 and volumes.get('application_id') == 20231
            and volumes.get('volume_semantics') == 'oriented_box_half_scale',
            'wrong trigger volume catalog identity')
    maps = [m for m in volumes['maps'] if m['map'] == graph['map']['map']]
    require(len(maps) == 1, 'trigger volume catalog lacks this map')
    by_objective = {token(o['objective_token']): o['triggers'] for o in maps[0]['objectives']}
    linked = {}
    for row in graph['trigger_links']:
        linked.setdefault(token(row['objective_instance_token']), set()).add(token(row['trigger_instance_token']))
    for name, rule in rules.items():
        kind, body = next(iter(rule.items()))
        triggers = by_objective.get(name, [])
        require({token(t['trigger_token']) for t in triggers} == linked.get(name, set())
                and len(triggers) == body['trigger_count'], 'trigger volumes do not match linked triggers')
        body['trigger_volumes'] = [{
            'centre': [float32(v, 'trigger box centre') for v in t['box']['centre']],
            'axes': [[float32(v, 'trigger box axis') for v in row] for row in t['box']['axes']],
            'half_extents': [float32(v, 'trigger box half-extent') for v in t['box']['half_extents']],
        } for t in triggers]
        require(all(h > 0 for box in body['trigger_volumes'] for h in box['half_extents']),
                'trigger box half-extents must be positive')
        body['distance_policy'] = 'authored_trigger_box'
    return rules


def reward_rules(graph, supported_classes=(
        'ObjectiveSecureAndHoldProperties', 'ObjectiveDemolitionStructuralProperties')):
    """Keep authored reward classification on disk, including unlinked proxies.

    DemolitionStructural's reviewed native virtual type is 1. The Boolean
    records that class fact; category/subtype remain separate authored enums.
    XP amounts continue to come from the progression catalog.
    """
    definitions = {token(row['definition_token']): row for row in graph['objectives']['definitions']}

    def enum(prop, maximum, label):
        require(prop.get('type') == 'enum', 'invalid authored ' + label + ' type')
        encoded = bytes.fromhex(prop['raw_hex'])
        require(len(encoded) == 13 and encoded[:9] == bytes.fromhex('deadbeef0000000100'),
                'invalid authored ' + label + ' encoding')
        return uint(int.from_bytes(encoded[9:], 'big'), maximum, 'authored ' + label)

    result = {}
    for row in graph['objectives']['instances']:
        definition = definitions[token(row['definition_token'])]
        class_name = definition['class_name']
        if class_name not in supported_classes:
            continue
        prop = dict(definition['fields'])
        # Preserve any authored per-instance enum override, with the same
        # strict encoded representation as its definition.
        for override in row['fields']:
            if override['name'] in ('Category', 'SubType'):
                prop[override['name']] = override
        result[token(row['name_token'])] = {'reward': {
            'category': enum(prop['Category'], 4, 'Category'),
            'subtype': enum(prop['SubType'], 255, 'SubType'),
            'demolition': class_name == 'ObjectiveDemolitionStructuralProperties',
        }}
    return result


def scoring(graph):
    """Include unlinked control proxies: dummy C supplies the first 600 points."""
    definitions = {token(row['definition_token']): row for row in graph['objectives']['definitions']}
    result = {}
    for row in graph['objectives']['instances']:
        definition = definitions[token(row['definition_token'])]
        if definition['class_name'] not in (
                'ObjectiveSecureAndHoldProperties', 'ObjectiveDemolitionStructuralProperties'):
            continue
        prop = {key: value['value'] for key, value in definition['fields'].items() if 'value' in value}
        prop.update(fields(row['fields']))
        result[token(row['name_token'])] = {'scoring': {
            'owner_team': uint(prop['OwnerTeam'], 1, 'scoring OwnerTeam'),
            'activation_score': uint(prop['ActivationScoreValue'], 0xffffffff, 'ActivationScoreValue'),
            'deactivation_score': uint(prop['DeactivationScoreValue'], 0xffffffff, 'DeactivationScoreValue'),
        }}
    return result


def match_rules(rules, map_name=None):
    resource = rules['resources']['settings/gameproperties.zpr']
    types = resource['parameters']['GameCreationPropertiesTable']['m_gameCreationTypes']
    selected = [(name, row['GameCreationType']) for name, row in types.items()
                if row['GameCreationType']['m_gameType'] == 'GameType64']
    require(len(selected) == 1, 'ambiguous Sabotage game rules')
    name, creation = selected[0]
    pointer = '/GameCreationPropertiesTable/m_gameCreationTypes/' + name + '/GameCreationType'
    if 'm_gameRules' in creation:
        authored, pointer = creation['m_gameRules'], pointer + '/m_gameRules'
    else:  # 2.12 keeps a copy of the mode's rules in each of its levels.
        levels = creation.get('m_gameLevels')
        require(isinstance(levels, dict) and levels, 'missing Sabotage game rules')
        tables = [(level, row.get('GameLevelData', {}).get('m_gameRules')) for level, row in levels.items()]
        if map_name is not None:
            # The map's own level table, never another level's identical-looking copy.
            tables = [(level, row.get('GameLevelData', {}).get('m_gameRules')) for level, row in levels.items()
                      if row.get('GameLevelData', {}).get('m_levelName') == map_name]
            require(len(tables) == 1, 'no Sabotage game rules for the selected level')
        require(all(isinstance(table, dict) and table == tables[0][1] for _, table in tables),
                'per-level Sabotage game rules differ or are missing')
        authored, pointer = tables[0][1], pointer + '/m_gameLevels/' + tables[0][0] + '/GameLevelData/m_gameRules'
    return ({
        'end_game_delay_ms': uint(authored['EndGameDelay'], 3_600_000, 'EndGameDelay'),
        'major_victory_percent': uint(authored['MajorVictoryPercent'], 100, 'MajorVictoryPercent'),
    }, {
        'game_rules_sha256': digest(resource['sha256'], 'game rules resource SHA256'),
        'game_rules_json_pointer': pointer,
    })


def control_rules(graph, bound):
    """Project the reviewed literal control subset; never evaluate Lua branches."""
    controls = graph['control_argument_bindings']
    require(len(controls) == 1 and controls[0]['function'] == 'ObjectiveControl',
            'ambiguous progression control')
    control = controls[0]
    roles = {row['parameter']: token(row['Object']) for row in control['bindings']}
    require(len(roles) == len(control['bindings']), 'duplicate progression role')

    def function(member, name):
        resources = [r for r in graph['original_resources'] if r['member'] == member]
        require(len(resources) == 1, 'unresolved control resource')
        rows = [f for f in resources[0]['converted_properties']['functions'] if f['name'] == name]
        require(len(rows) == 1, 'unresolved control function')
        return rows[0]

    def index(role):
        require(role in roles and roles[role] in bound, 'unresolved progression objective')
        return bound[roles[role]]['object_index']

    def state_calls(func, state):
        result = []
        for call in func['calls_in_source_order']:
            if call['api'] != 'Mission_SetObjectiveState':
                continue
            args = call['arguments']
            require(len(args) == 3 and all(a['kind'] == 'symbol' for a in args)
                    and args[1]['name'] == 'ZScript.Caller', 'unsupported objective state call')
            if args[2]['name'] == 'ZScript.ObjectiveState.kObjectiveState' + state:
                result.append(args[0]['name'])
        require(len(result) == len(set(result)), 'duplicate objective state target')
        return result

    def bleed(func):
        calls = [c for c in func['calls_in_source_order'] if c['api'] == 'Game_SetScoreBleed']
        require(len(calls) == 1 and len(calls[0]['arguments']) == 3
                and all(a['kind'] == 'integer' and type(a['value']) is int
                        for a in calls[0]['arguments']), 'unsupported score bleed call')
        seconds, points, team = [a['value'] for a in calls[0]['arguments']]
        return (uint(seconds, 3600, 'score bleed seconds') * 1000,
                uint(points, 32767, 'score bleed points'), uint(team, 1, 'score bleed team'))

    func = function(control['script_member'], control['function'])
    require(func['parameters'] == list(roles), 'control parameters differ from binding order')
    conditions = func['conditions_in_source_order']
    require(len(conditions) == 2 and all(c['operator'] == 'all' for c in conditions),
            'unsupported progression conditions')
    prerequisites = []
    for comparison in conditions[1]['comparisons']:
        require(comparison['operator'] == 'equal'
                and comparison['state_symbol'] == 'ZScript.ObjectiveState.kObjectiveStateCompleted',
                'unsupported progression prerequisite')
        prerequisites.append(comparison['objective_parameter'])
    require(prerequisites == ['objective_a', 'objective_b']
            and conditions[0]['comparisons'] == [
                {'objective_parameter': role, 'operator': 'not_equal',
                 'state_symbol': 'ZScript.ObjectiveState.kObjectiveStateLocked'}
                for role in prerequisites], 'unsupported progression guard')
    locked, completed = state_calls(func, 'Locked'), state_calls(func, 'Completed')
    require(locked == ['objective_a', 'objective_b', 'objective_a_sat', 'objective_b_sat']
            and completed == ['spawn_a', 'spawn_b', 'spawn_c', 'spawn_d', 'dummy_c']
            and state_calls(func, 'Inactive') == ['objective_c'], 'unsupported progression effects')

    definitions = {token(r['definition_token']): r for r in graph['objectives']['definitions']}
    instances = {token(r['name_token']): r for r in graph['objectives']['instances']}
    scripts = {}
    for row in graph['script_objects']:
        for instance in row['instances']:
            name = token(fields(instance['fields'])['Name'])
            require(name not in scripts, 'duplicate control script instance')
            scripts[name] = fields(row['fields'])

    def objective_property(role, prop):
        definition = definitions[token(instances[roles[role]]['definition_token'])]
        return token(definition['fields'][prop]['token'])

    require(scripts[token(control['script_instance_token'])]['ServerFunction'] == control['function'],
            'unresolved main control script')
    delayed = scripts[objective_property('dummy_c', 'CompletedScript')]['ServerEntryPoints']
    require(len(delayed) == 1, 'ambiguous delayed control entry')
    entry = fields(delayed[0]['fields'])
    final = function('/run/mag/ps3/scripts/' + entry['Script'], entry['Function'])
    require(final['parameters'] == ['objective_c']
            and state_calls(final, 'Deactivated') == ['objective_c']
            and len(entry['Params']) == 1
            and token(fields(entry['Params'][0]['fields'])['Object']) == roles['objective_c'],
            'unsupported delayed objective binding')
    delay_ms = uint(entry['TimeDelay'], 3_600_000, 'progression delay')
    require(delay_ms > 0, 'progression delay must be positive')

    interval_ms, points, team = bleed(func)
    require(interval_ms > 0 and points > 0, 'score bleed must be positive')
    for property_name, expected_points, expected_function in [
            ('ActivatedScript', 0, 'TimerControlHold'),
            ('DeactivatedScript', points, 'TimerControlStart')]:
        script = scripts[objective_property('objective_c', property_name)]
        require(script['ServerFunction'] == expected_function, 'unsupported clock callback')
        callback = function('/run/mag/ps3/scripts/' + script['ServerScript'], script['ServerFunction'])
        require(bleed(callback) == (interval_ms, expected_points, team), 'inconsistent clock callback')
    for property_name in ('DeactivatingScript', 'CompletedScript'):
        require(objective_property('objective_c', property_name) == '0x00000000',
                'unsupported demolition clock callback')
    return {
        'progression': {'prerequisites': [index(r) for r in prerequisites],
                        'lock': [index(r) for r in locked], 'complete': [index(r) for r in completed],
                        'delayed_objective': index('objective_c'), 'delay_ms': delay_ms},
        'score_bleed': {'team': team, 'interval_ms': interval_ms, 'points': points,
                       'pause_objective': index('objective_c'),
                       # Known native ObjectiveState_t Activated, independently proved
                       # by check-retail-objective-states.py; not an authored enum value.
                       'pause_state': 3,
                       # Native structural demolition keeps Activated's hold
                       # in effect through Deactivating4 and Completed7. Those
                       # authored callbacks are null; only Deactivated1 resumes
                       # through TimerControlStart. Match-end is separate policy.
                       'pause_states': [3, 4, 7]},
    }


def reviewed_slots(args, graph, map_name, objectives, triggers):
    """v1.0: the reviewed token/slot capture and the static startup proof."""
    binding, _ = load(args.bindings)
    startup, startup_sha = load(args.startup_proof)
    require(binding['format'] == 'mag_retail_objective_slot_bindings'
            and type(binding['schema_version']) is int and binding['schema_version'] == 1,
            'wrong normalized bindings format/schema')
    require(type(binding['application_id']) is int and binding['application_id'] == graph['application_id'] == 20231,
            'wrong application identity')
    require(binding['map_name'] == map_name and type(binding['entity_family']) is int and binding['entity_family'] == 12,
            'wrong map or entity family')
    require(binding['qualification'] == 'bounded_concurrent_token_slot_capture', 'unqualified token/slot capture')
    image_sha = digest(binding['source_image_sha256'], 'source image SHA256')
    capture_sha = digest(binding['capture_sha256'], 'capture SHA256')
    require(startup['schema_version'] == 1 and startup['status'] == 'STATIC_RETAIL_DESIRED_STATE_MAPPING_AND_GATED_MISSION_START_REQUEST_PROVED',
            'unqualified startup proof')
    dataflow = startup['dataflow']
    mapping = dataflow['desired_mapping']
    require(set(mapping) == {'0', '1', '2', '3'} and all(type(v) is int and 0 <= v <= 12 for v in mapping.values()),
            'invalid startup desired mapping')
    inactive = uint(dataflow['initializer_network_state_request'], 12, 'initializer network state')
    require(dataflow['transition_request_is_not_network_publication'] is True
            and dataflow['authored_active_bool_offset'] == '40', 'unqualified separate Active gate')
    rows = binding['objects']
    require(isinstance(rows, list) and len(rows) == len(objectives), 'missing or extra objective bindings')
    expected = {row['raw_token_expected']: row for row in objectives}
    slots, states, indices = {}, {}, set()
    for row in rows:
        name = token(row['token'])
        require(name not in triggers, 'trigger token is not an objective entity')
        require(name in expected, 'unknown objective token')
        require(name not in slots, 'duplicate objective token')
        index = uint(row['object_index'], 127, 'objective object_index')
        require(index not in indices, 'duplicate objective slot')
        packed = row['packed_id']
        if isinstance(packed, str):
            packed = int(token(packed), 16)
        packed = uint(packed, 0xffffffff, 'packed objective ID')
        require(packed == 0x0c800000 | index, 'packed objective family/slot mismatch')
        authored = expected[name]
        slots[name] = index
        states[name] = mapping[str(authored['authored_initial_state'])] if authored['authored_active'] else inactive
        indices.add(index)
    require(set(slots) == set(expected), 'missing objective token bindings')
    return slots, states, {'binding_capture_sha256': capture_sha, 'startup_proof_sha256': startup_sha,
                           'source_image_sha256': image_sha, 'capture_qualification': binding['qualification']}


def census_slots(args, map_name, objectives, triggers):
    """2.12: the pool-census objective layer; its mission-start phase gives the startup states."""
    require(getattr(args, 'census_bindings', None) is not None, '2.12 needs --census-bindings')
    raw = args.census_bindings.read_bytes()
    census = v212_census.objective_slots(raw, map_name)
    require(census['startup'] is not None,
            'census layer has no mission-start phase: the 2.12 startup mapping is not observed')
    expected = {row['raw_token_expected']: row for row in objectives}
    bound = {f'0x{name:08x}': row for name, row in census['objects'].items()}
    require(not set(bound) & set(triggers), 'trigger token is not an objective entity')
    unknown = sorted(set(bound) - set(expected))
    require(not unknown, 'census binds objectives the 2.12 catalog does not author: ' + ', '.join(unknown))
    missing = sorted(set(expected) - set(bound))
    require(not missing, 'authored objectives without a 2.12 client slot: ' + ', '.join(missing))
    startup = census['startup']
    slots, states = {}, {}
    for name, authored in expected.items():
        row = startup['observed'][int(name, 16)]
        require(row['authored_initial_state'] == authored['authored_initial_state']
                and row['authored_active'] is authored['authored_active'],
                'census authored startup differs from the 2.12 catalog for ' + name)
        state = (startup['desired'].get(authored['authored_initial_state']) if authored['authored_active']
                 else startup['inactive'])
        require(state is not None, 'census startup mapping does not cover ' + name)
        slots[name] = bound[name]['object_index']
        states[name] = state
    return slots, states, {'binding_capture_sha256': census['sha256'], 'startup_proof_sha256': census['sha256'],
                           'source_image_sha256': census['source']['engine_sha256'],
                           'capture_qualification': v212_census.QUALIFICATION}


def produce(args):
    local_end_delay = getattr(args, 'local_end_game_delay_ms', None)
    if local_end_delay is not None:
        require(getattr(args, 'include_interactions', False),
                'local end-game delay requires --include-interactions')
        uint(local_end_delay, 60_000, 'local end-game delay')
        require(local_end_delay > 0, 'local end-game delay must be positive')
    source_set = getattr(args, 'source_set', source_sets.V1)
    graph, graph_sha = load(args.catalog)
    require(graph['source']['game_archive_sha256'] == source_sets.identity(source_set, 'game_archive'),
            'authored catalog is not from the ' + source_set + ' source set')
    objectives, triggers = _api['authored_entities'](graph)
    interaction_by_token = (interactions(graph, getattr(args, 'interaction_radius_m', 5.0))
                            if getattr(args, 'include_interactions', False) else {})
    if getattr(args, 'trigger_volumes', None) is not None:
        require(getattr(args, 'include_interactions', False), 'trigger volumes require --include-interactions')
        volumes, _ = load(args.trigger_volumes)
        require(volumes.get('source_set', source_sets.V1) == source_set,
                'trigger volumes are not from the ' + source_set + ' source set')
        interaction_by_token = attach_trigger_volumes(graph, interaction_by_token, volumes)
    scoring_by_token = scoring(graph) if getattr(args, 'include_interactions', False) else {}
    reward_by_token = reward_rules(graph) if getattr(args, 'include_interactions', False) else {}
    map_name = graph['map']['map']
    require(graph['application_id'] == 20231, 'wrong application identity')
    if source_set == source_sets.V212:
        slots, startup_states, provenance = census_slots(args, map_name, objectives, triggers)
    else:
        slots, startup_states, provenance = reviewed_slots(args, graph, map_name, objectives, triggers)
    bound = {}
    for name, index in slots.items():
        bound[name] = {'token': name, 'object_index': index, 'initial_state': startup_states[name]}
        if name in interaction_by_token:
            bound[name].update(interaction_by_token[name])
        if name in scoring_by_token:
            bound[name].update(scoring_by_token[name])
        if name in reward_by_token:
            bound[name].update(reward_by_token[name])
    platoons = {}
    for row in graph['platoons']:
        prop = fields(row['fields'])
        require(len(row['instances']) == 1, 'ambiguous authored platoon instance')
        instance = fields(row['instances'][0]['fields'])
        name = token(instance['Name'])
        require(name not in platoons, 'duplicate platoon instance')
        platoons[name] = (uint(prop['Team'], 1, 'platoon Team'), uint(prop['ID'], 3, 'platoon ID'))
    squads, seen_squads = [], set()
    for row in graph['squad_objective_lists']:
        prop = fields(row['fields'])
        platoon = token(prop['Platoon'])
        require(platoon in platoons, 'unresolved squad platoon instance')
        team, platoon_id = platoons[platoon]
        squad = uint(prop['Squad'], 3, 'authored Squad')
        index = 16 * team + 4 * platoon_id + squad
        require(index not in seen_squads, 'duplicate squad list')
        seen_squads.add(index)
        authored_list, initial = [], None
        for authored in prop['SquadObjectives']:
            target = fields(authored['fields'])
            name = token(target['Objective'])
            require(name in bound, 'unresolved authored squad objective')
            objective = bound[name]
            authored_list.append({'object_index': objective['object_index'],
                                  'order': uint(target['Order'], 255, 'authored Order')})
            # Startup availability uses native Deactivated1/Activated3. Order
            # remains opaque metadata; duplicate source-list entries survive.
            if initial is None and objective['initial_state'] in (1, 3):
                initial = objective['object_index']
        require(initial is not None, 'squad has no initially available authored objective')
        squads.append({'team': team, 'squad_index': index, 'initial_objective_index': initial,
                       'authored_objectives': authored_list})
    require(len(squads) == 8 and {s['team'] for s in squads} == {0, 1}, 'expected eight both-team authored squads')
    result = {'schema_version': 1, 'format': 'mag_retail_objective_catalog', 'application_id': 20231,
            'protocol': 1740, 'game_type': 0, 'map_name': map_name, 'entity_family': 12, 'network_type': 12,
            'source': dict(authored_catalog_sha256=graph_sha, **provenance),
            'objects': sorted(bound.values(), key=lambda row: row['object_index']),
            'squads': sorted(squads, key=lambda row: row['squad_index'])}
    if getattr(args, 'include_interactions', False):
        result.update(control_rules(graph, bound))
        rules, rules_sha = load(args.rules)
        require(rules['application_id'] == graph['application_id'], 'wrong rules application identity')
        if source_set == source_sets.V212:
            source_sets.check(source_set, 'rules', args.rules.read_bytes())
        result['match_rules'], provenance = match_rules(rules, map_name if source_set == source_sets.V212 else None)
        if local_end_delay is not None:
            result['match_rules']['local_end_game_delay_ms'] = local_end_delay
        result['source'].update(provenance, rules_catalog_sha256=rules_sha)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source_sets.add_argument(parser)
    parser.add_argument('--catalog', type=Path, required=True)
    parser.add_argument('--bindings', type=Path, help='v1.0: reviewed normalized token/slot capture JSON')
    parser.add_argument('--startup-proof', type=Path, help='v1.0: static startup proof')
    parser.add_argument('--census-bindings', type=Path,
                        help='2.12: mag_v212_objective_slot_bindings layer (pool census) for this map')
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--check', action='store_true')
    parser.add_argument('--include-interactions', action='store_true',
                        help='Include interactions, progression, score bleed, objective scoring/reward classification and match rules')
    parser.add_argument('--rules', type=Path, required=True)
    parser.add_argument('--local-end-game-delay-ms', type=int,
                        help='Explicit local post-match delay override, 1..60000ms; requires --include-interactions')
    parser.add_argument('--interaction-radius-m', type=float, default=5.0,
                        help='Development point-distance limit in metres; not recovered original range (default: 5.0)')
    parser.add_argument('--trigger-volumes', type=Path,
                        help='extract-retail-objective-volumes.py output; replaces the point distance with authored trigger boxes')
    args = parser.parse_args()
    if args.source_set == source_sets.V212:
        if args.bindings or args.startup_proof or not args.census_bindings:
            parser.error('retail-v2.12 reads --census-bindings only (no v1.0 capture or startup proof)')
        evidence = [args.census_bindings]
    else:
        if args.census_bindings or not (args.bindings and args.startup_proof):
            parser.error('retail-v1.0 needs --bindings and --startup-proof')
        evidence = [args.bindings, args.startup_proof]
    try:
        emit(args, produce(args), [args.catalog, *evidence, args.rules, HELPER, Path(__file__)])
    except (OSError, ValueError, KeyError, TypeError) as error:
        parser.error(str(error))


if __name__ == '__main__':
    main()
