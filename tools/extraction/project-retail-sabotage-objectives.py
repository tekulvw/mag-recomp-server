#!/usr/bin/env python3
"""Project original Sabotage objective/control metadata; never execute original Lua.

Supports the three retail Sabotage maps listed in SABOTAGE_MAPS. Each map pins
its configured defender and authored cardinalities; `--source-set` (required) selects
the build whose level archive, CLV and game archive identities are accepted: the v1.0
pins below, or the 2.12 source set's clean level overlays and script overlay. A 2.12
run never reads a v1.0 input.

No native resources, runtime object identities or general Lua interpretation are
supplied. Typed CLV fields retain raw bytes/offsets for unresolved semantics.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import runpy
import struct
import sys

TOOLS = Path(__file__).resolve().parent
sys.path.insert(0, str(TOOLS))
import source_sets  # noqa: E402

GAME_SHA = 'b49c9435be729832029ad7019874d478080dc9764ebde1809b2851d353bc769f'
MAP = 'mag_cosmodrome_final'
# Identity pins and authored cardinalities per supported retail Sabotage map.
# `records` counts ScriptObjectProperties, SquadObjectiveListPropTable and
# PlatoonProperties tables; `controls` counts ObjectiveControl bindings.
SABOTAGE_MAPS = {
    'mag_cosmodrome_final': dict(
        owner_faction_enum='FactionTypeRed',
        level_sha256='8157f5abc55ddd2ca9eaad3379e87ae909d0b8f7c9b08fa04f1f1e2d8018d96e',
        clv_sha256='d336caea88351dda5f3204a34e64fdde8eabdf0532b3133e2338cdd150488f4b',
        objectives=13, records=(4, 8, 2), controls=1, triggers=3, forward_spawns=4),
    'mag_kennicott_final': dict(
        owner_faction_enum='FactionTypeGreen',
        level_sha256='399a38f568f4cd4c9c1d787b8ebbe857506b807638dc19f7e2e893ef051332ec',
        clv_sha256='f17814c8eea43f636541059c8eb910d3707ced53ff9d1cc87d0ad83300825b56',
        objectives=13, records=(4, 8, 2), controls=1, triggers=3, forward_spawns=4),
    'mag_remote_comms_final': dict(
        owner_faction_enum='FactionTypeBlack',
        level_sha256='f066f00a74a58d36a531526f4216538300362d5f358a0f40c6b75f2edc226313',
        clv_sha256='71f5dd11198a5d8d34055276a0fa031f8b8e833f2b8a6c6b9edb9fc4f3a1c888',
        objectives=13, records=(4, 8, 2), controls=1, triggers=3, forward_spawns=4),
}


def map_profile(map_name, source_set=source_sets.V1):
    """Return the pinned identity/cardinality profile and member paths for one map."""
    require(map_name in SABOTAGE_MAPS, 'Unsupported retail Sabotage map: ' + str(map_name))
    row = dict(SABOTAGE_MAPS[map_name])
    if source_set != source_sets.V1:
        row.update(level_sha256=source_sets.identity(source_set, source_sets.level_role(map_name)),
                   clv_sha256=source_sets.level_clv(source_set, map_name))
    profile = dict(row, map=map_name,
                   level='PS3_GAME/USRDIR/run/mag/ps3/levels/' + map_name + '.psarc',
                   clv='/run/mag/ps3/levels/' + map_name + '/' + map_name + '.clv')
    return profile


LEVEL = 'PS3_GAME/USRDIR/run/mag/ps3/levels/' + MAP + '.psarc'
LEVEL_SHA = SABOTAGE_MAPS[MAP]['level_sha256']
CLV = '/run/mag/ps3/levels/' + MAP + '/' + MAP + '.clv'
CLV_SHA = SABOTAGE_MAPS[MAP]['clv_sha256']
MEMBERS = {
    'scripts/objective_control/gametype_64.lua': '39ad009271454fec6352822201aa58dac14e4c2900c82ac2a3a8a4f2d71b16b9',
    'scripts/objective_control/gametype_timer_control.lua': '1a1f6cf1af260faeadac6e76f9b917ee51b96b0627b5d615cd14f0f9b9430faf',
    'scripts/game_objective_descriptions/gametype_64_descriptions.zpr': '31f8dfd74957f2855d11509510055c659c56ad778cdf7e626a27b1d70375ba87',
    'scripts/game_objective_descriptions/gametype_description_table_locations.zpr': '7316233becc911e5782aaccc2ca8d60e2416c734609130833601b406983fe93c',
}
# The same members inside the 2.12 game archive (be9db71b). Three are byte-identical to v1.0;
# the description table locations changed.
V212_MEMBERS = dict(MEMBERS, **{
    'scripts/game_objective_descriptions/gametype_description_table_locations.zpr': '2b8dcc51df552efef88ad2d962773b1b4728542a99b14382c9e3ea3065ebb840',
})


def build_inputs(source_set):
    """(game archive SHA-256, script members) a source set's projection reads."""
    if source_set == source_sets.V1:
        return GAME_SHA, MEMBERS
    require(source_set == source_sets.V212, f'Unsupported source set {source_set!r}')
    return source_sets.identity(source_set, 'game_archive'), V212_MEMBERS


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def checked(raw, expected, label):
    require(sha(raw) == expected, 'Original resource hash mismatch: ' + label)
    return raw


def register(clv, classname):
    marker = struct.pack('>I', len(classname) + 1) + classname.encode() + b'\0'
    tokens = set()
    for match in re.finditer(re.escape(marker), clv.b):
        p = match.start()
        if (p >= 24 and clv.b[p - 8:p] == bytes.fromhex('deadbeef00000003')
                and clv.u32(p - 24) == 7):
            tokens.add(clv.u32(p - 20))
    require(len(tokens) == 1, 'Missing/ambiguous property class: ' + classname)
    token = tokens.pop()
    clv.tokens[token] = classname
    clv.byname[classname] = token


def decoded_fields(clv, fields, depth=0):
    """Decode only string and inline-property vectors; retain original typed data."""
    require(depth <= 4, 'Nested property vector depth exceeded')
    result = []
    for field in fields:
        row = dict(field)
        raw = bytes.fromhex(field['raw_hex'])
        if field['type'] == 'ztl::string':
            require(len(raw) >= 4 and int.from_bytes(raw[:4], 'big') == len(raw) - 4,
                    'Invalid authored string boundary')
            row['decoded_value'] = raw[4:].rstrip(b'\0').decode('utf-8')
        elif field['type'] == 'ztl::vector':
            require(len(raw) >= 8, 'Invalid property vector header')
            version, count = struct.unpack_from('>II', raw)
            require(version == 1 and count <= 128, 'Unsupported property vector')
            cursor = int(field['offset'], 16) + 8
            end = int(field['offset'], 16) + field['bytes']
            values = []
            for _ in range(count):
                require(clv.b[cursor:cursor + 8] == bytes.fromhex('deadbeef00000003'),
                        'Unsupported inline property encoding')
                classname, start = clv.string(cursor + 8)
                nested, finish = clv.fields(start, end)
                values.append({'class_name': classname,
                               'fields': decoded_fields(clv, nested, depth + 1),
                               'source': {'offset': hex(cursor), 'end': hex(finish + 1),
                                          'sha256': sha(clv.b[cursor:finish + 1])}})
                cursor = finish + 1
            require(cursor == end, 'Invalid inline property vector boundary')
            row['decoded_value'] = values
        result.append(row)
    return result


def values(fields):
    return {f['name']: f.get('decoded_value', f['value']) for f in fields}


def instance_rows(instances, token):
    rows = [dict(i, runtime_pool_id=None) for i in instances if i['preceding_token'] == token]
    require(len(rows) == 1, 'Expected one original property instance')
    return rows


def squad_objective_lists(raw_clv):
    """Every authored squad objective list of one level CLV, in any mode.

    Returns rows {team, platoon, squad, squad_index, entries: [{objective_token, order}]} with
    squad_index = 16 * team + 4 * platoon + squad; entries keep authored list order (duplicates
    included). Authored data only: which objectives the client creates is separate evidence.
    """
    x = runpy.run_path(str(TOOLS / 'extract-retail-spawns.py'))
    clv = x['retail_clv'](raw_clv)
    for classname in ('SquadObjectiveListPropTable', 'PlatoonProperties'):
        register(clv, classname)
    instances = clv.tables('InstanceProperties')
    platoons = {}
    for table in clv.tables('PlatoonProperties'):
        prop = values(table['fields'])
        name = values(instance_rows(instances, table['name_token'])[0]['fields'])['Name']
        require(name not in platoons, 'Duplicate platoon instance')
        platoons[name] = (prop['Team'], prop['ID'])
    rows, seen = [], set()
    for table in clv.tables('SquadObjectiveListPropTable'):
        instance_rows(instances, table['name_token'])
        prop = values(decoded_fields(clv, table['fields']))
        require(prop['Platoon'] in platoons, 'Unresolved squad list platoon')
        team, platoon = platoons[prop['Platoon']]
        squad = prop['Squad']
        require(all(type(v) is int for v in (team, platoon, squad)) and team in (0, 1)
                and 0 <= platoon < 4 and 0 <= squad < 4, 'Invalid authored squad address')
        address = 16 * team + 4 * platoon + squad
        require(address not in seen, 'Duplicate authored squad objective list')
        seen.add(address)
        entries = []
        for entry in prop['SquadObjectives']:
            target = values(entry['fields'])
            entries.append({'objective_token': target['Objective'], 'order': target['Order']})
        rows.append({'team': team, 'platoon': platoon, 'squad': squad, 'squad_index': address, 'entries': entries})
    return sorted(rows, key=lambda row: row['squad_index'])


def script_facts(raw):
    """Convert a hash-pinned literal Lua subset to data; never emit/execute code.

    Source order and conditions are recorded, but branch scopes/general Lua
    semantics are deliberately not reconstructed by this inventory projector.
    """
    text = raw.decode('utf-8')
    matches = list(re.finditer(r'^function\s+(\w+)\(([^)]*)\)', text, re.M))
    functions = []
    def argument(token):
        token = token.strip()
        if token in ('true', 'false'):
            return {'kind': 'bool', 'value': token == 'true'}
        if re.fullmatch(r'-?\d+', token):
            return {'kind': 'integer', 'value': int(token)}
        if token.startswith('"'):
            return {'kind': 'string', 'value': json.loads(token)}
        require(bool(re.fullmatch(r'[A-Za-z_]\w*(?:\.[A-Za-z_]\w*)*', token)),
                'Unsupported script argument expression')
        return {'kind': 'symbol', 'name': token}
    for index, match in enumerate(matches):
        end = matches[index + 1].start() if index + 1 < len(matches) else len(text)
        body = text[match.end():end]
        calls, conditions = [], []
        for line, content in enumerate(body.splitlines(), text[:match.end()].count('\n') + 1):
            call = re.fullmatch(r'\s*ZScript\.(\w+)\((.*)\)\s*', content)
            if call:
                # This pinned subset has no commas inside string literals.
                calls.append({'source_line': line, 'api': call[1],
                              'arguments': [argument(t) for t in call[2].split(',')] if call[2] else []})
            if content.lstrip().startswith('if '):
                comparisons = re.findall(r'ZScript\.Mission_GetObjectiveState\((\w+)\)\s*(~=|==)\s*(ZScript\.ObjectiveState\.\w+)', content)
                require(comparisons and ' and ' in content, 'Unsupported script condition')
                conditions.append({'source_line': line, 'operator': 'all',
                                   'comparisons': [{'objective_parameter': obj,
                                                    'operator': 'not_equal' if op == '~=' else 'equal',
                                                    'state_symbol': state}
                                                   for obj, op, state in comparisons]})
        parameters = [p.strip() for p in match[2].split(',') if p.strip()]
        require(all(re.fullmatch(r'\w+', p) for p in parameters), 'Invalid script signature')
        functions.append({'name': match[1], 'parameters': parameters,
                          'conditions_in_source_order': conditions,
                          'calls_in_source_order': calls})
    require(functions, 'Missing original script functions')
    return {'functions': functions,
            'interpretation_scope': 'Literal signatures, comparisons and standalone calls only. Call order is source order; branch scopes and generalized Lua semantics are not implemented.'}


def cardinality(profile, key, actual, message):
    """Compare an authored count with the selected map's pinned expectation."""
    require(actual == profile[key], message)


def project(disc, game_archive, map_name=MAP, source_set=source_sets.V1):
    profile = map_profile(map_name, source_set)
    game_sha, members = build_inputs(source_set)
    level, clv_member = profile['level'], profile['clv']
    x = runpy.run_path(str(TOOLS / 'extract-retail-spawns.py'))
    maps = runpy.run_path(str(TOOLS / 'extract-retail-maps.py'))
    helpers = runpy.run_path(str(TOOLS / 'retail_map_helpers.py'))
    game = x['Psarc'](checked(game_archive.read_bytes(), game_sha, 'game.psarc'))
    def member(relative):
        path = '/run/mag/ps3/' + relative
        return game.extract(game.names.index(path) + 1)
    settings = member('settings/gameproperties.zpr')
    configured = [m for m in x['catalog_settings'](settings.decode()) if m['map'] == map_name]
    require(len(configured) == 1 and configured[0]['mode_enum'] == 'GameType64'
            and configured[0]['owner_faction_enum'] == profile['owner_faction_enum'],
            'Unexpected configured Sabotage map identity')
    archive = x['Psarc'](checked((disc / level).read_bytes(), profile['level_sha256'], level))
    raw = checked(archive.extract(archive.names.index(clv_member) + 1), profile['clv_sha256'], clv_member)
    graph = maps['objective_graph'](raw, helpers)
    require(len(graph['definitions']) == len(graph['instances']), 'Unexpected objective cardinality')
    cardinality(profile, 'objectives', len(graph['instances']), 'Unexpected objective cardinality')
    clv = x['retail_clv'](raw)
    instances = clv.tables('InstanceProperties')
    records = {}
    for classname in ('ScriptObjectProperties', 'SquadObjectiveListPropTable', 'PlatoonProperties'):
        register(clv, classname)
        rows = []
        for table in clv.tables(classname):
            row = {'definition_token': f"0x{table['name_token']:08x}",
                   'class_name': classname, 'fields': table['fields'],
                   'instances': instance_rows(instances, table['name_token']),
                   'source': x['evidence'](table), 'runtime_pool_id': None}
            if classname != 'PlatoonProperties':
                row['fields'] = decoded_fields(clv, table['fields'])
            else:
                row['squad_spawn_references'] = clv.squad_references(table)
            rows.append(row)
        records[classname] = rows
    cardinality(profile, 'records', tuple(len(records[c]) for c in records),
                'Unexpected control/list/platoon counts')
    resources = []
    for path, expected in members.items():
        data = checked(member(path), expected, path)
        resources.append({'member': '/run/mag/ps3/' + path, 'bytes': len(data),
                          'sha256': sha(data),
                          'converted_properties': script_facts(data) if path.endswith('.lua')
                              else helpers['parse_zpr'](data.decode('utf-8'))})
    controls = []
    for row in records['ScriptObjectProperties']:
        field = values(row['fields'])
        if field['ServerFunction'] != 'ObjectiveControl':
            continue
        script = next(r for r in resources if r['member'].endswith('/' + field['ServerScript']))
        signatures = [f for f in script['converted_properties']['functions']
                      if f['name'] == field['ServerFunction']]
        require(len(signatures) == 1, 'Expected one original ObjectiveControl signature')
        names = signatures[0]['parameters']
        params = field['ServerParams']
        require(len(names) == len(params) and all(re.fullmatch(r'\w+', n) for n in names),
                'Script signature/argument mismatch')
        controls.append({'script_instance_token': values(row['instances'][0]['fields'])['Name'],
                         'script_member': script['member'], 'function': field['ServerFunction'],
                         'bindings': [{'parameter': name, **values(param['fields'])}
                                      for name, param in zip(names, params)],
                         'basis': 'Original function parameter names joined to ordered authored CLV arguments; no Lua execution or generalized state-machine interpretation.'})
    cardinality(profile, 'controls', len(controls), 'Missing original control argument binding')
    triggers = []
    forward = []
    spawn = x['extract_map'](disc / level, configured[0], source_set)
    by_token = {p['name_token']: p for p in spawn['points']}
    for definition in graph['definitions']:
        field = definition['fields']
        inst = next(i for i in graph['instances'] if i['definition_token'] == definition['definition_token'])
        if definition['class_name'] == 'ObjectiveTriggerProperties':
            triggers.append({'trigger_instance_token': inst['name_token'],
                             'objective_instance_token': field['ObjectiveID']['token'],
                             'volume_instance_token': field['ObjectiveTriggerVolume']['token']})
        point = field.get('ForwardSpawnPoint', {}).get('token')
        if point and point != '0x00000000':
            require(point in by_token, 'Unresolved authored forward spawn token')
            p = by_token[point]
            require(p['active'] is False and p['spawn_type_name'] == 'SpawnPointLALODropZone',
                    'Unexpected forward-spawn policy')
            forward.append({'objective_instance_token': inst['name_token'], 'spawn': p,
                            'runtime_policy': 'Unsupported inactive authored LALO; metadata only, not selectable or activated by this projection.'})
    require(len(triggers) == profile['triggers'] and len(forward) == profile['forward_spawns'],
            'Unexpected authored objective links')
    source = {'game_archive_sha256': game_sha, 'level_archive': level,
                       'level_archive_sha256': profile['level_sha256'], 'clv_member': clv_member,
                       'clv_sha256': profile['clv_sha256'], 'settings_member': '/run/mag/ps3/settings/gameproperties.zpr',
                       'settings_sha256': sha(settings),
                       'projector': 'tools/extraction/project-retail-sabotage-objectives.py',
                       'readers': ['tools/extraction/extract-retail-spawns.py',
                                   'tools/extraction/extract-retail-maps.py',
                                   'tools/extraction/retail_map_helpers.py', 'tools/collision/archive.py']}
    if source_set != source_sets.V1:
        source['source_set'] = source_set
    return {'schema_version': 1, 'format': 'mag_retail_sabotage_objective_metadata',
            'application_id': 20231, 'map': configured[0], 'runtime_indices_verified': False,
            'source': source,
            'objectives': graph, 'trigger_links': triggers,
            'script_objects': records['ScriptObjectProperties'],
            'control_argument_bindings': controls,
            'squad_objective_lists': records['SquadObjectiveListPropTable'],
            'platoons': records['PlatoonProperties'],
            'forward_spawn_links': forward, 'original_resources': resources,
            'limitations': ['Static original resource data only; no live gameplay acceptance.',
                'Objective enums remain typed raw original values; no numeric wire-state mapping is supplied.',
                'Authored tokens are not runtime replication pool indices.',
                'Script references/argument bindings do not implement the original Lua or sequence system.',
                'No win/end condition, damage authority, objective activation or LALO support is inferred.',
                'Converted script call/condition lists preserve source order but not branch scopes; original Lua text is not emitted.',
                'Localized-string tokens are retained; displayed translations are not resolved.']}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source_sets.add_argument(parser)
    parser.add_argument('--disc', type=Path, required=True,
                        help="disc-layout directory with PS3_GAME/USRDIR/run/mag/ps3/levels (2.12: the set's clean level overlays)")
    parser.add_argument('--game-archive', type=Path, required=True)
    parser.add_argument('--map', default=MAP, choices=tuple(SABOTAGE_MAPS),
                        help='Retail Sabotage map; defaults to ' + MAP)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--check', action='store_true', help='Require byte-identical existing output; write nothing')
    args = parser.parse_args()
    try:
        output = args.output.resolve()
        require(output != args.game_archive.resolve() and not output.is_relative_to(args.disc.resolve()),
                'Output cannot replace original assets')
        require(args.check or not args.output.exists(), 'Output already exists; use --check')
        result = project(args.disc, args.game_archive, args.map, args.source_set)
        encoded = (json.dumps(result, indent=2, allow_nan=False) + '\n').encode()
        if args.check:
            require(args.output.read_bytes() == encoded, 'Objective projection differs')
        else:
            fd = os.open(args.output, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
            with os.fdopen(fd, 'wb') as stream:
                stream.write(encoded)
        print(json.dumps({'projected': True, 'checked': args.check,
                          'bytes': len(encoded), 'sha256': sha(encoded),
                          'definitions': len(result['objectives']['definitions']),
                          'instances': len(result['objectives']['instances'])}))
    except (ValueError, OSError, KeyError, AssertionError, UnicodeError) as error:
        print(json.dumps({'projected': False, 'failure': str(error)}), file=sys.stderr)
        return 1
    return 0


if __name__ == '__main__':
    sys.exit(main())
