#!/usr/bin/env python3
"""Prepare private 2.12 Interdiction data without executing original code.

`extract` inventories authored posts, rules and spawns with no native indices.
`configure` requires a complete matching static native initial-binding receipt
and explicit replacement policies. Neither stage establishes live acceptance.
Original inputs and generated outputs must remain outside this source checkout.
"""
import argparse
import hashlib
import json
import math
from pathlib import Path
import re
import runpy
import stat
import struct


TOOLS = Path(__file__).resolve().parent
ROOT = TOOLS.parents[1]
SETTINGS_SHA256 = 'b229233ab0353780c5c62d73ebf14a8d38265d43e158107ff3da36c2f575a830'
CONTROL_SHA256 = '2cb2e9d52ff8fb9cf92733bb77fa843a49c774ef2df226a3573a5f14e0d625d2'
NATIVE_SHA256 = '705a6ec6a25458b2401b869e75e2904597304e2c06d9534a171a1dcd54aca2b3'
NATIVE_BYTES = 23202968
MAPS = {
    'mag_interdiction_raven_final': {
        'archive': '4a9e7e2d13e29fd95030ecb1cba75e81262ef563064b5bd41b1f1ac20cca587e',
        'clv': 'bbb8149c4aa946f064c7f0c87adf6c5bfd8e3e72a647b53e41780e50e4b8f274'},
    'mag_interdiction_sver_final': {
        'archive': 'f8e0282501238dbe5ddc63e5f6605256c065a3642db5b94358f341dc50d4339e',
        'clv': 'e3ff2fc6b205b0b2aeb884976ad84cf55fc0645439c7b945b357656884233449'},
    'mag_interdiction_valor_final': {
        'archive': 'c272f4dcf6c5008cc655f242219eee8f0d70d4c7f83b51318a22f27009b35382',
        'clv': '31027677e990469beed28cd0e2d979aeb3cc2473cf30dcaf5968210df9b3b6d9'},
}
# Immutable private receipt digests, populated only after the native class/factory/
# traversal reconstruction qualifies every row. Witness byte hashes alone do
# not prove semantics. Adding another source requires a reviewed pin update.
QUALIFIED_BINDINGS = {
    'objectives': {
        'mag_interdiction_raven_final': 'bcc090d84ffeea144c5ef704251a7a28b97d8e25d74441ab63f6c69ebaa34f2e',
        'mag_interdiction_sver_final': '522e1ae63eb2124f46566384511ad90ba9ccc396c2b1648ea19f29ac50870ee2',
        'mag_interdiction_valor_final': 'cc78b84ee53a343597a21bc0e9423369790bab5447e1cda1d3ec60503fdfb7aa',
    },
    'spawns': {
        'mag_interdiction_raven_final': 'ef6056deb7c3fd1a119b237c18daa7df45d7a61ac747eb2af97c09321ad96ad1',
        'mag_interdiction_sver_final': 'a283831736351c17efe73450e26412560c6b6e6cc775fa663ee1ddf62d5b34f5',
        'mag_interdiction_valor_final': 'd74587a1c4bb62cc5af38845aee715774398820d8451aeb0420c4b8a1ec0abf6',
    },
}

POST = 'ObjectiveSecureAndHoldProperties'
MORTAR = 'ObjectiveDemolitionStructuralProperties'
WITNESSES = {'objective_family', 'objective_allocation', 'initial_load_order',
             'objective_network_index'}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def encode(value):
    return (json.dumps(value, sort_keys=True, separators=(',', ':'), allow_nan=False) + '\n').encode()


def read_bounded(path, limit):
    require(path.stat().st_size <= limit, 'Preparation input exceeds bound')
    with path.open('rb') as source:
        raw = source.read(limit + 1)
    require(len(raw) <= limit, 'Preparation input exceeds bound')
    return raw


def digest(value):
    require(isinstance(value, str) and re.fullmatch('[0-9a-f]{64}', value), 'Invalid source digest')
    return value


def integer(value, minimum=0, maximum=0xffffffff):
    require(type(value) is int and minimum <= value <= maximum, 'Invalid integer field')
    return value


def token(value):
    require(isinstance(value, str) and re.fullmatch('0x[0-9a-fA-F]{8}', value), 'Invalid token')
    require(int(value, 16) != 0, 'Null token')
    return value.lower()


def unique(rows, key):
    result = {row[key]: row for row in rows}
    require(len(result) == len(rows), 'Duplicate ' + key)
    return result


def finite_f32(value):
    require(type(value) in (int, float) and math.isfinite(value), 'Invalid finite f32')
    try:
        rounded = struct.unpack('>f', struct.pack('>f', value))[0]
    except (OverflowError, struct.error):
        raise ValueError('Value exceeds finite f32 range') from None
    require(math.isfinite(rounded), 'Value exceeds finite f32 range')
    return rounded


def qualified_receipt(raw, map_name, kind):
    require(sha(raw) == QUALIFIED_BINDINGS[kind].get(map_name),
            'Unapproved qualified receipt digest; native witness bytes alone do not qualify mappings')


def vector(value):
    require(isinstance(value, list) and len(value) == 3 and
            all(type(v) in (int, float) and math.isfinite(v) for v in value), 'Invalid finite vector')
    for component in value:
        finite_f32(component)
    return value


def box(value):
    require(set(value) == {'centre', 'axes', 'half_extents'}, 'Unsupported trigger box fields')
    vector(value['centre'])
    require(all(0 < finite_f32(v) <= 1000 and v <= 1000
                for v in vector(value['half_extents'])), 'Invalid trigger extent')
    axes = value['axes']
    require(isinstance(axes, list) and len(axes) == 3, 'Invalid trigger axes')
    for axis in axes:
        require(abs(sum(v * v for v in vector(axis)) - 1) <= 1e-4, 'Nonunit trigger axis')
    for i in range(3):
        for j in range(i):
            require(abs(sum(a * b for a, b in zip(axes[i], axes[j]))) <= 1e-4,
                    'Nonorthogonal trigger axes')
    return value


def read_settings(raw, map_name):
    parser = runpy.run_path(str(TOOLS / 'extract-item-catalog.py'))
    properties = parser['normalize'](parser['Parser'](raw.decode(), 'gameproperties.zpr').parse())
    types = properties['GameCreationPropertiesTable']['m_gameCreationTypes']
    matches = [v['GameCreationType'] for v in types.values()
               if v['GameCreationType']['m_gameType'] == 'GameTypeInterdiction']
    require(len(matches) == 1, 'Missing or ambiguous Interdiction mode')
    creation = matches[0]
    levels = [v['GameLevelData'] for v in creation['m_gameLevels'].values()]
    selected = [v for v in levels if v['m_levelName'] == map_name]
    require(len(selected) == 1 and all(v['m_gameRules'] == selected[0]['m_gameRules'] for v in levels),
            'Missing map or inconsistent per-level rules')
    rule = selected[0]['m_gameRules']
    maximum = integer(creation['m_maxPlayers'], 2, 128)
    minimum = integer(creation['m_minPlayers'], 0, maximum)
    require(maximum == 128, 'Unsupported authored Interdiction capacity')
    points = [integer(rule[f'StartingPointsTeam{i}'], 1, 32767) for i in (0, 1)]
    mode = {'minimum_players': minimum, 'maximum_players': maximum,
            'spawn_wave_ms': [integer(rule[f'SpawnIntervalTeam{i}'], 1, 600000) for i in (0, 1)],
            'initial_spawn_delay_ms': [integer(rule[f'SpawnInitialDelayTeam{i}'], 0, 600000) for i in (0, 1)],
            'points_lost_per_death': [integer(rule[f'PointsLostPerDeathTeam{i}'], 0, 32767) for i in (0, 1)],
            'friendly_fire_multiplier': rule['FriendlyFireDamageMultiplier']}
    friendly = mode['friendly_fire_multiplier']
    require(type(friendly) in (int, float) and math.isfinite(friendly) and friendly >= 0,
            'Invalid friendly-fire multiplier')
    return {'starting_points': points, 'clock_ms': integer(rule['ClockEndGameTime'], 1, 7200000),
            'end_game_delay_ms': integer(rule['EndGameDelay'], 0, 60000),
            'major_victory_percent': integer(rule['MajorVictoryPercent'], 0, 100)}, mode


def control_rules(raw):
    # Only this exact retained script is supported. No original code is emitted
    # or executed; the literal rates and destination-team arguments become data.
    require(sha(raw) == CONTROL_SHA256, 'Unsupported Interdiction control script')
    text = re.sub(r'--[^\n]*', '', raw.decode())
    rates = re.findall(r'local\s+num_obj_owned_([123])\s*=\s*(\d+)\b', text)
    require([k for k, _ in rates] == ['1', '2', '3'], 'Ambiguous post-count rates')
    calls = re.findall(r'ZScript\.Game_SetScoreBleed\(\s*(\d+)\s*,\s*tonumber\(bleed_team([01])\)\s*,\s*([01])\s*\)', text)
    require(len(calls) == 2 and {int(team) for _, team, _ in calls} == {0, 1}
            and all(team == destination for _, team, destination in calls)
            and len({seconds for seconds, _, _ in calls}) == 1, 'Unqualified opposing bleed calls')
    interval = integer(int(calls[0][0]) * 1000, 1, 600000)
    values = [0] + [integer(int(v), 0, 32767) for _, v in rates]
    require(values == sorted(values), 'Nonmonotonic post-count rates')
    return {'bleed_interval_ms': interval, 'bleed_by_hold_count': values}


def field_value(field):
    if 'value' in field:
        return field['value']
    if 'token' in field:
        return field['token']
    raw = bytes.fromhex(field['raw_hex'])
    require(field['type'] == 'enum' and len(raw) == 13 and
            raw[:8] == bytes.fromhex('deadbeef00000001'), 'Unsupported objective enum')
    return int.from_bytes(raw[12:], 'big', signed=True)


def extract_authored(level_path, settings, control, map_name):
    require(map_name in MAPS, 'Unsupported Interdiction map')
    require(len(settings) <= 2 * 1024**2 and sha(settings) == SETTINGS_SHA256,
            'Wrong 2.12 settings identity')
    require(len(control) <= 65536, 'Control script exceeds bound')
    rules = control_rules(control)
    selected_rules, mode = read_settings(settings, map_name)
    rules.update(selected_rules)
    x = runpy.run_path(str(TOOLS / 'extract-retail-spawns.py'))
    maps = runpy.run_path(str(TOOLS / 'extract-retail-maps.py'))
    helpers = runpy.run_path(str(TOOLS / 'retail_map_helpers.py'))
    scripts = runpy.run_path(str(TOOLS / 'project-retail-sabotage-objectives.py'))
    volumes = runpy.run_path(str(TOOLS / 'extract-retail-objective-volumes.py'))
    infos = [r for r in x['catalog_settings'](settings.decode()) if r['map'] == map_name]
    require(len(infos) == 1 and infos[0]['mode_enum'] == 'GameTypeInterdiction', 'Wrong configured map')
    require(level_path.stat().st_size <= 256 * 1024**2, 'Level archive exceeds bound')
    archive_bytes = level_path.read_bytes()
    require(sha(archive_bytes) == MAPS[map_name]['archive'], 'Wrong level archive identity')
    archive = x['Psarc'](archive_bytes)
    member = f'/run/mag/ps3/levels/{map_name}/{map_name}.clv'
    require(archive.names.count(member) == 1, 'Missing or ambiguous level member')
    raw = archive.extract(archive.names.index(member) + 1)
    require(len(raw) <= 16 * 1024**2 and sha(raw) == MAPS[map_name]['clv'], 'Wrong CLV identity')
    graph = maps['objective_graph'](raw, helpers)
    clv = x['retail_clv'](raw)
    instances = clv.tables('InstanceProperties')
    geometry = volumes['project_level'](graph, instances, volumes['classes_by_token'](clv), helpers['euler_basis'])
    by_volume = unique(geometry['objectives'], 'objective_token')
    scripts['register'](clv, 'ScriptObjectProperties')
    controllers = []
    for table in clv.tables('ScriptObjectProperties'):
        fields = scripts['values'](scripts['decoded_fields'](clv, table['fields']))
        if fields.get('ServerScript') != 'objective_control/gametype_128_int.lua':
            continue
        require(fields['ServerFunction'] == 'ObjectiveControl', 'Unsupported control entrypoint')
        linked = [r for r in instances if r['preceding_token'] == table['name_token']]
        require(len(linked) == 1, 'Ambiguous control instance')
        placed = {r['name']: r['value'] for r in linked[0]['fields']}
        params = fields['ServerParams']
        require(len(params) == 3, 'Incomplete three-post script binding')
        controllers.append((placed['Name'], [r['fields'] for r in params]))
    require(len(controllers) == 1, 'Missing or ambiguous objective controller')
    controller, params = controllers[0]
    post_tokens = []
    for fields in params:
        values = scripts['values'](fields)
        require(values['Number'] == 0, 'Unsupported control parameter')
        post_tokens.append(token(values['Object']))
    definitions = unique(graph['definitions'], 'definition_token')
    objectives = []
    for instance in graph['instances']:
        definition = definitions[instance['definition_token']]
        if definition['class_name'] not in (POST, MORTAR):
            continue
        fields = {k: field_value(v) for k, v in definition['fields'].items()
                  if k in {'Active', 'OwnerTeam', 'InitialActiveState', 'TimeToActivateMs',
                           'TimeToCompleteMs', 'TimeToDeactivateMs', 'CanDeactivate',
                           'CompletedScript', 'DeactivatedScript'}}
        placed = {r['name']: r['value'] for r in instance['fields']}
        row = {'token': token(instance['name_token']), 'class_name': definition['class_name'],
               'definition_sha256': definition['source_sha256'],
               'instance_sha256': instance['source']['source_sha256'],
               'definition_offset': definition['offset'], 'instance_offset': instance['source']['offset'],
               'authored_object_id': placed['ObjectID'], 'active': fields['Active'],
               'owner_team': fields['OwnerTeam'], 'initial_active_state': fields['InitialActiveState']}
        if definition['class_name'] == POST:
            require(fields['CompletedScript'] == fields['DeactivatedScript'] == controller,
                    'Post settled-state callbacks differ from the bound controller')
            triggers = by_volume[row['token']]['triggers']
            require(len(triggers) == 1 and triggers[0]['trigger_type_raw_hex'] == 'deadbeef000000010000000003',
                    'Unsupported post trigger binding')
            row.update(activate_ms=fields['TimeToActivateMs'], complete_ms=fields['TimeToCompleteMs'],
                       deactivate_ms=fields['TimeToDeactivateMs'], can_deactivate=fields['CanDeactivate'],
                       position=[placed['Translate' + a] for a in 'XYZ'],
                       trigger_volumes=[{k: triggers[0]['box'][k] for k in ('centre', 'axes', 'half_extents')}])
        objectives.append(row)
    posts = [r for r in objectives if r['class_name'] == POST]
    require(len(posts) == 3 and len(objectives) == 5 and
            len(set(post_tokens)) == 3 and set(post_tokens) == {r['token'] for r in posts},
            'Incomplete post/mortar/control inventory')
    spawns = x['extract_map'](level_path, infos[0])
    require(len(spawns['points']) == 32 and not spawns['unresolved_squad_references'],
            'Incomplete authored Interdiction spawns')
    return {'format': 'mag_interdiction_authored_map', 'schema_version': 1,
            'application_id': 20231, 'map_name': map_name,
            'source': {'level_archive_sha256': sha(archive_bytes), 'clv_sha256': sha(raw),
                       'settings_sha256': sha(settings), 'control_script_sha256': sha(control)},
            'authored_mode': dict(mode, owner_faction=infos[0]['owner_faction']), 'rules': rules,
            'post_tokens': post_tokens, 'objectives': objectives, 'spawns': spawns['points'],
            'native_indices_verified': False, 'native_runtime_observed': False}


def witness_shape(witnesses, required=WITNESSES):
    require(isinstance(witnesses, list) and len(witnesses) == len(required) and
            {w.get('kind') for w in witnesses} == required, 'Missing native source witnesses')
    for witness in witnesses:
        integer(witness['file_offset'])
        integer(witness['byte_count'], 1, 65536)
        digest(witness['sha256'])


def verify_witnesses(image, size, witnesses, required=WITNESSES):
    witness_shape(witnesses, required)
    for witness in witnesses:
        start, count = witness['file_offset'], witness['byte_count']
        require(start + count <= size, 'Native witness outside image')
        image.seek(start)
        require(sha(image.read(count)) == witness['sha256'], 'Native source witness mismatch')


def verify_native(path, bindings, required_witnesses=WITNESSES):
    require(path.stat().st_size == NATIVE_BYTES, 'Wrong original 2.12 native image size')
    hasher = hashlib.sha256()
    with path.open('rb') as image:
        for chunk in iter(lambda: image.read(1024**2), b''):
            hasher.update(chunk)
        require(hasher.hexdigest() == NATIVE_SHA256 == bindings['native_elf_sha256'],
                'Wrong original 2.12 native image')
        verify_witnesses(image, image.tell(), bindings['witnesses'], required_witnesses)
    return hasher.hexdigest()


def project_config(metadata_raw, bindings_raw, policy_raw, native_sha):
    require(len(metadata_raw) <= 4 * 1024**2 and len(bindings_raw) <= 1024**2
            and len(policy_raw) <= 4096, 'Preparation input exceeds bound')
    metadata, proof, policy = map(json.loads, (metadata_raw, bindings_raw, policy_raw))
    require(metadata['format'] == 'mag_interdiction_authored_map'
            and integer(metadata['schema_version'], 1, 1) == 1
            and metadata['application_id'] == 20231, 'Unsupported authored metadata')
    name, source = metadata['map_name'], metadata['source']
    qualified_receipt(bindings_raw, name, 'objectives')
    require(name in MAPS and source == {
        'level_archive_sha256': MAPS[name]['archive'], 'clv_sha256': MAPS[name]['clv'],
        'settings_sha256': SETTINGS_SHA256, 'control_script_sha256': CONTROL_SHA256},
        'Foreign authored source identity')
    require(proof['format'] == 'mag_interdiction_native_initial_bindings'
            and integer(proof['schema_version'], 1, 1) == 1
            and native_sha == proof['native_elf_sha256'] == NATIVE_SHA256
            and proof['metadata_sha256'] == sha(metadata_raw) and proof['map_name'] == name
            and proof['source'] == source and proof['pool'] == {'object_type': 13, 'capacity': 128}
            and proof['qualification'] == 'static_initial_load' and proof['runtime_observed'] is False,
            'Unqualified or foreign native binding receipt')
    witness_shape(proof['witnesses'])
    require(set(policy) == {'format', 'schema_version', 'restart_bleed_on_recheck', 'clock_tie_winner'}
            and policy['format'] == 'mag_interdiction_projection_policy'
            and integer(policy['schema_version'], 1, 1) == 1
            and type(policy['restart_bleed_on_recheck']) is bool, 'Explicit projection policy required')
    integer(policy['clock_tie_winner'], 0, 1)
    rows = unique(metadata['objectives'], 'token')
    bound = unique(proof['objectives'], 'token')
    require(len(rows) == 5 and bound.keys() == rows.keys(), 'Incomplete native objective inventory')
    require(all({'pool_slot', 'network_index'}.issubset(r) and 'object_index' not in r
                for r in bound.values()), 'Separate native pool and network bindings required')
    slots = [integer(r['pool_slot'], 0, 127) for r in bound.values()]
    indices = [integer(r['network_index'], 0, 127) for r in bound.values()]
    require(slots == indices, 'Initial objective network index must match its qualified pool slot')
    require(len(set(slots)) == len(slots) and len(set(indices)) == len(indices),
            'Duplicate native objective slot or network index')
    posts = []
    for key, row in rows.items():
        require(token(key) == key and row['authored_object_id'] == 0xffffffff and row['active'] is True
                and bound[key]['definition_sha256'] == digest(row['definition_sha256'])
                and bound[key]['instance_sha256'] == digest(row['instance_sha256']),
                'Objective source binding mismatch')
        integer(row['owner_team'], 0, 1)
        integer(row['initial_active_state'], 0, 255)
        if row['class_name'] == MORTAR:
            require(row['owner_team'] in (0, 1) and row['initial_active_state'] == 0,
                    'Unsupported mortar inventory')
            continue
        require(row['class_name'] == POST and row['owner_team'] == 1
                and row['initial_active_state'] == 4 and row['can_deactivate'] is True,
                'Unsupported authored post behavior')
        position = vector(row['position'])
        require(len(row['trigger_volumes']) == 1, 'Expected exactly one authored trigger')
        volume = box(row['trigger_volumes'][0])
        times = {k: integer(row[k], 1, 600000) for k in ('activate_ms', 'complete_ms', 'deactivate_ms')}
        envelope = math.dist(position, volume['centre']) + math.hypot(*volume['half_extents'])
        require(finite_f32(envelope) > 0, 'Invalid objective distance envelope')
        posts.append(dict(token=key, object_index=bound[key]['network_index'], initial_active_state=4,
                          initial_owner=None, own_on_activation=False, can_deactivate=True,
                          position=position, maximum_distance_m=envelope,
                          distance_policy='authored_trigger_box', trigger_volumes=[volume], **times))
    require(len(posts) == 3 and len(set(metadata['post_tokens'])) == 3
            and set(metadata['post_tokens']) == {p['token'] for p in posts}, 'Incomplete three-post binding')
    require(metadata['authored_mode']['points_lost_per_death'] == [0, 0], 'Unsupported death ticket cost')
    for cost in metadata['authored_mode']['points_lost_per_death']:
        integer(cost, 0, 0)
    rules = metadata['rules']
    require(set(rules) == {'starting_points', 'clock_ms', 'end_game_delay_ms', 'major_victory_percent',
                           'bleed_interval_ms', 'bleed_by_hold_count'}, 'Unsupported rule fields')
    require(len(rules['starting_points']) == 2 and len(rules['bleed_by_hold_count']) == 4,
            'Invalid team or bleed cardinality')
    for points in rules['starting_points']:
        integer(points, 1, 32767)
    rates = [integer(v, 0, 32767) for v in rules['bleed_by_hold_count']]
    require(rates[0] == 0 and rates == sorted(rates), 'Invalid opposing ticket rates')
    integer(rules['clock_ms'], 1, 7200000)
    integer(rules['end_game_delay_ms'], 0, 60000)
    integer(rules['major_victory_percent'], 0, 100)
    integer(rules['bleed_interval_ms'], 1, 600000)
    return {'format': 'mag_interdiction_config', 'schema_version': 1, 'map_name': name,
            'source': {'level_archive': source['level_archive_sha256'], 'level_clv': source['clv_sha256'],
                       'settings': source['settings_sha256'], 'control_script': source['control_script_sha256'],
                       'authored_metadata': sha(metadata_raw), 'native_image': native_sha,
                       'native_bindings': sha(bindings_raw), 'projection_policy': sha(policy_raw)},
            'objectives': sorted(posts, key=lambda r: r['object_index']),
            'rules': dict(rules, restart_bleed_on_recheck=policy['restart_bleed_on_recheck'],
                          clock_tie_winner=policy['clock_tie_winner'])}


def protect_output(path, inputs):
    resolved = path.resolve()
    require(not resolved.is_relative_to(ROOT) and resolved not in {p.resolve() for p in inputs},
            'Output must be outside the source checkout and original inputs')


def write_output(path, payload, inputs, *, check=False):
    protect_output(path, inputs)
    if check:
        require(stat.S_ISREG(path.stat().st_mode), 'Output comparison requires a regular file')
        with path.open('rb') as existing:
            require(existing.read(len(payload) + 1) == payload,
                    'Output differs from deterministic reproduction')
    else:
        with path.open('xb') as destination:
            destination.write(payload)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest='command', required=True)
    extract = commands.add_parser('extract', help='Authored inventory only; no native indices')
    for field in ('level-archive', 'settings', 'control-script'):
        extract.add_argument('--' + field, type=Path, required=True)
    extract.add_argument('--map-name', choices=sorted(MAPS), required=True)
    configure = commands.add_parser('configure', help='Require source-bound native indices and policy')
    for field in ('metadata', 'bindings', 'policy', 'native-elf'):
        configure.add_argument('--' + field, type=Path, required=True)
    for command in (extract, configure):
        command.add_argument('--output', type=Path, required=True)
        command.add_argument('--check', action='store_true')
    args = parser.parse_args()
    try:
        if args.command == 'extract':
            inputs = [args.level_archive, args.settings, args.control_script]
            protect_output(args.output, inputs)
            result = extract_authored(args.level_archive, read_bounded(args.settings, 2 * 1024**2),
                                      read_bounded(args.control_script, 65536), args.map_name)
        else:
            inputs = [args.metadata, args.bindings, args.policy, args.native_elf]
            protect_output(args.output, inputs)
            raw = [read_bounded(p, limit) for p, limit in zip(inputs[:3], (4 * 1024**2, 1024**2, 4096))]
            native_sha = verify_native(args.native_elf, json.loads(raw[1]))
            result = project_config(*raw, native_sha)
        write_output(args.output, encode(result), inputs, check=args.check)
        print(json.dumps({'map_name': result['map_name'], 'stage': args.command,
                          'sha256': sha(encode(result)), 'native_runtime_acceptance': False}))
    except (KeyError, TypeError, OSError, ValueError, OverflowError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')


if __name__ == '__main__':
    main()
