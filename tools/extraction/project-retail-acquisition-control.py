#!/usr/bin/env python3
"""Project external Acquisition controller bindings without executing Lua.

The restricted parser accepts ordered state-condition groups and explicit
objective/damage-volume calls. Trailing calls remain unbound; unsupported grammar
is an error. The supplied proof is externally qualified evidence, not certified
by this projector's hash/coherence checks.

`--source-set retail-v1.0` reads the controller graph from an external graph proof.
`--source-set retail-v2.12` builds the same graph from the 2.12 clean level overlay itself: the
placed controller registration that calls the Acquisition objective-control script, its twelve
object parameters (four capture/Arrival pairs, then four volumes) and the capture objectives'
forward spawn points. The script comes from the 2.12 game archive and the spawn catalog must name
the same 2.12 level and no v1.0 identity.
"""
import argparse
import hashlib
import json
from pathlib import Path
import re
import runpy
import sys

TOOLS = Path(__file__).resolve().parent
sys.path.insert(0, str(TOOLS))
import source_sets  # noqa: E402
GAME_SHA = source_sets.identity(source_sets.V1, 'game_archive')
ACQUISITION_MAPS = ('mag_alaska_subpen_final', 'mag_panama_military_base_final', 'mag_voz_final')
CONTROL_SCRIPT = '/run/mag/ps3/scripts/objective_control/gametype_128.lua'
IDENT = r'[A-Za-z_][A-Za-z_0-9]*'
CONDITION = re.compile(r'(if|elseif)\s*\(\s*ZScript\.Mission_GetObjectiveState\(\s*('
                       + IDENT + r')\s*\)\s*==\s*ZScript\.ObjectiveState\.kObjectiveState'
                       r'(Completed|Deactivated)\s*\)\s*then')
OPERATIONS = {'Mission_LockObjective': 'lock', 'Mission_EnableObjective': 'enable',
              'Mission_DisableObjective': 'disable'}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def encode(value):
    return (json.dumps(value, indent=2, allow_nan=False) + '\n').encode()


def digest(value):
    require(isinstance(value, str) and re.fullmatch('[0-9a-f]{64}', value) is not None,
            'Invalid source fingerprint')
    return value


def token(value):
    if isinstance(value, str):
        require(re.fullmatch('0x[0-9a-fA-F]{1,8}', value) is not None, 'Invalid token')
        value = int(value, 16)
    require(type(value) is int and 0 < value < 2**32, 'Invalid token')
    return value


def integer(value):
    require(re.fullmatch(r'-?\d+', value) is not None, 'Expected literal integer argument')
    result = int(value)
    require(-2**31 <= result < 2**31, 'Argument outside i32')
    return result


def parse_script(raw):
    """Parse a small explicit grammar, never evaluate or translate arbitrary Lua."""
    require(isinstance(raw, bytes) and len(raw) <= 65_536, 'Script exceeds bound')
    parameters, function, groups, unbound = None, None, [], []
    group, branch, finished = None, None, False
    for original in raw.decode('utf-8').splitlines():
        # Preserve quoted debug text while removing comments outside strings.
        line = re.sub(r'"(?:[^"\\]|\\.)*"|--.*',
                      lambda m: '' if m[0].startswith('--') else m[0], original).strip()
        if not line:
            continue
        require(not finished, 'Content after function end')
        header = re.fullmatch(r'function\s+(' + IDENT + r')\(([^()]*)\)', line)
        if header:
            require(parameters is None, 'Only one function is supported')
            function = header[1]
            parameters = [v.strip() for v in header[2].split(',')]
            require(len(parameters) == 12 and len(set(parameters)) == 12
                    and all(re.fullmatch(IDENT, v) for v in parameters), 'Expected twelve distinct parameters')
            continue
        require(parameters is not None, 'Statement outside function')
        condition = CONDITION.fullmatch(line)
        if condition:
            require(not unbound and condition[2] in parameters, 'Invalid condition parameter/order')
            if condition[1] == 'if':
                require(group is None, 'Nested condition unsupported')
                group = dict(branches=[])
                groups.append(group)
            else:
                require(group is not None, 'elseif outside group')
            branch = dict(condition=dict(parameter=condition[2], state=condition[3].lower()), commands=[])
            group['branches'].append(branch)
            continue
        if line == 'end':
            if group is not None:
                group, branch = None, None
            else:
                finished = True
            continue
        if re.fullmatch(r'ZScript\.DebugPrint\("(?:[^"\\]|\\.)*"\)', line):
            continue
        call = re.fullmatch(r'ZScript\.(' + IDENT + r')\(([^()]*)\)', line)
        require(call is not None, 'Unsupported script statement: ' + line[:100])
        name, arguments = call[1], [v.strip() for v in call[2].split(',')]
        if group is None:
            require(len(groups) == 4, 'Only trailing unbound calls are supported')
            unbound.append(dict(symbol=name, arguments=[integer(v) for v in arguments]))
        elif name in OPERATIONS:
            require(len(arguments) == 1 and arguments[0] in parameters, 'Invalid objective call')
            branch['commands'].append(dict(kind='objective', parameter=arguments[0], operation=OPERATIONS[name]))
        elif name == 'DamageVolume':
            require(len(arguments) == 7 and arguments[0] in parameters, 'Invalid volume call')
            require(all(re.fullmatch(r'ZScript\.' + IDENT + r'(?:\.' + IDENT + r')+', v)
                        for v in arguments[5:]), 'Invalid damage symbol')
            branch['commands'].append(dict(kind='damage_volume', parameter=arguments[0],
                arguments=[integer(v) for v in arguments[1:5]],
                damage_type_symbol=arguments[5][8:], damage_source_symbol=arguments[6][8:]))
        else:
            raise ValueError('Unsupported conditional call: ' + name)
    require(finished and group is None and len(groups) == 4, 'Incomplete four-group function')
    require(len(unbound) <= 8 and all(len(v['arguments']) <= 8 for v in unbound), 'Unbound call limit')
    for item in groups:
        require(0 < len(item['branches']) <= 3, 'Branch count limit')
        predicates = [(v['condition']['parameter'], v['condition']['state']) for v in item['branches']]
        require(len(set(predicates)) == len(predicates), 'Duplicate condition')
        require(all(0 < len(v['commands']) <= 8 for v in item['branches']), 'Command count limit')
    return dict(function=function, parameters=parameters, groups=groups, unbound_calls=unbound)


def spawn_source(spawn_bytes):
    spawn = json.loads(spawn_bytes)
    require(spawn['format'] == 'mag_spawn_catalog' and spawn['schema_version'] == 1
            and len(spawn['maps']) == 1 and spawn['match_profile']['game_type'] == 1, 'Expected Acquisition spawn catalog')
    source = json.loads(spawn['source'])
    map_name = spawn['maps'][0]['name']
    require(spawn['active']['map_name'] == source['map'] == map_name, 'Spawn map mismatch')
    return spawn, source, map_name


def project(spawn_bytes, proof_bytes, script_bytes):
    require(len(spawn_bytes) <= 1_048_576 and len(proof_bytes) <= 2_097_152, 'Input exceeds bound')
    proof = json.loads(proof_bytes)
    require(proof['schema'] == 'mag_acquisition_arrival_adjacent_frontier_v1'
            and proof['status'] == 'ALL_THREE_MAP_SCRIPT_AND_ESCORT_LINKS_BOUND_RETAIL_ARRIVAL_GUARDS_PARTIAL',
            'Unsupported graph proof')
    spawn, source, map_name = spawn_source(spawn_bytes)
    selected = [m for m in proof['maps'] if m['map']['map'] == map_name]
    require(len(selected) == 1, 'Require one selected proof map')
    selected = selected[0]
    require(source['game_archive_sha256'] == digest(proof['original_game_sha256'])
            and source['level_archive_sha256'] == digest(selected['source']['archive_sha256'])
            and source['level_clv_sha256'] == digest(selected['source']['clv_sha256']), 'Original source mismatch')
    script_hash = digest(proof['scripts']['gametype_128.lua']['sha256'])
    return project_graph(spawn, spawn_bytes, selected, script_bytes, script_hash, proof['original_game_sha256'],
                         sha(proof_bytes))


def project_graph(spawn, spawn_bytes, selected, script_bytes, script_hash, game_sha, graph_sha):
    map_name = spawn['maps'][0]['name']
    require(selected['map']['mode_enum'] == 'GameType128', 'Wrong authored mode')
    require(sha(script_bytes) == script_hash, 'Script fingerprint mismatch')
    parsed = parse_script(script_bytes)
    parameters = selected['parameters']
    require(parsed['function'] == selected['script_function'] and len(parameters) == 12
            and [p['index'] for p in parameters] == list(range(12))
            and parsed['parameters'] == [p['label'] for p in parameters], 'Script parameter mismatch')
    symbols = {p['label']: token(p['object_token']) for p in parameters}
    controller = token(selected['script_instance_name_token'])
    chains, objective_tokens, volume_tokens = [], set(), set()
    require(len(selected['chains']) == 4, 'Expected four chains')
    point_tokens = {token(p['token']) for p in spawn['maps'][0]['locations']}
    all_tokens = {controller}
    for i, chain in enumerate(selected['chains']):
        require(chain['chain'] == str(i//2+1) + ('a' if i%2 == 0 else 'b'), 'Invalid chain order/address')
        capture, arrival, vehicle, volume = [token(chain[k]) for k in
            ('spawn_objective_token', 'arrival_objective_token', 'vehicle_spawn_token', 'kill_volume_token')]
        require([capture, arrival] == [token(p['object_token']) for p in parameters[i*2:i*2+2]]
                and volume == token(parameters[8+i]['object_token']), 'Chain parameter mismatch')
        require(vehicle in point_tokens, 'Missing escort spawn point')
        require(chain['spawn_definition']['class_name'] == 'ObjectiveSecureAndHoldProperties'
                and chain['arrival_definition']['class_name'] == 'ObjectiveArrivalProperties', 'Wrong objective classes')
        sf, af = chain['spawn_definition']['fields'], chain['arrival_definition']['fields']
        require(token(sf['ForwardSpawnPoint']['token']) == vehicle == token(af['VehicleSpawnPoint']['token']),
                'Capture/Arrival vehicle join mismatch')
        require(all(token(fields[hook]['token']) == controller for fields in (sf, af)
                    for hook in ('CompletedScript', 'DeactivatedScript')), 'Controller event hook mismatch')
        require(all(t not in all_tokens for t in (capture, arrival, vehicle, volume))
                and len({capture, arrival, vehicle, volume}) == 4, 'Duplicate graph identity')
        all_tokens.update((capture, arrival, vehicle, volume))
        objective_tokens.update((capture, arrival)); volume_tokens.add(volume)
        chains.append(dict(platoon=i//2, stage='a' if i%2 == 0 else 'b', capture_token=capture,
                           arrival_token=arrival, vehicle_spawn_token=vehicle, volume_token=volume))
    groups = []
    for group in parsed['groups']:
        branches = []
        for branch in group['branches']:
            condition = branch['condition']
            target = symbols[condition['parameter']]
            require(target in objective_tokens, 'Condition addresses a nonobjective')
            commands = []
            for command in branch['commands']:
                command = command.copy(); target = symbols[command.pop('parameter')]
                require(target in (objective_tokens if command['kind'] == 'objective' else volume_tokens),
                        'Command target family mismatch')
                commands.append(dict(command, target=target))
            branches.append(dict(condition=dict(objective_token=symbols[condition['parameter']], state=condition['state']), commands=commands))
        groups.append(dict(branches=branches))
    return dict(format='mag_acquisition_control', schema_version=1, controller_token=controller,
        source=dict(map_name=map_name, spawn_catalog_sha256=sha(spawn_bytes),
                    game_archive_sha256=game_sha, script_sha256=script_hash, graph_proof_sha256=graph_sha),
        chains=chains, groups=groups, unbound_calls=parsed['unbound_calls'])


def render(spawns, proof, game):
    raw = game.read_bytes()
    require(sha(raw) == GAME_SHA, 'Wrong retail game archive')
    proof_bytes = proof.read_bytes()
    evidence = json.loads(proof_bytes)
    require(evidence['original_game_sha256'] == GAME_SHA, 'Graph game archive mismatch')
    builder = runpy.run_path(str(TOOLS/'build-retail-spawn-catalog.py'))
    archive = builder['extractor']().Psarc(raw)
    member = evidence['scripts']['gametype_128.lua']['member']
    require(archive.names.count(member) == 1, 'Missing/ambiguous original script member')
    script = archive.extract(archive.names.index(member)+1)
    return project(spawns.read_bytes(), proof_bytes, script)


def controller_graph(map_name, graph, bindings, script_bytes):
    """The controller graph of one level from its placed registration and objective definitions.

    `bindings` are the level's placed script registrations (extract-retail-domination.py
    `script_bindings`); `graph` is its objective graph (extract-retail-maps.py `objective_graph`)."""
    calls = [(row, entry) for row in bindings
             for entry in ([row['immediate']] if row['immediate'] else []) + row['delayed']
             if entry['member'] == CONTROL_SCRIPT]
    require(len(calls) == 1, f'Expected one {map_name} objective-control registration')
    row, entry = calls[0]
    require(entry['delay_ms'] == 0 and len(entry['parameters']) == 12
            and all(p['Number'] == 0 and p['Object'] for p in entry['parameters']),
            'Expected twelve immediate object parameters')
    labels = parse_script(script_bytes)['parameters']
    parameters = [dict(index=i, label=label, object_token=p['Object'])
                  for i, (label, p) in enumerate(zip(labels, entry['parameters']))]
    definitions = {d['definition_token']: d for d in graph['definitions']}
    instances = {}
    for instance in graph['instances']:
        require(instance['name_token'] not in instances, 'Duplicate objective instance')
        instances[instance['name_token']] = definitions[instance['definition_token']]

    def definition(value):
        found = instances.get(value)
        require(found is not None, f'Controller parameter {value} is not a placed objective')
        return {'class_name': found['class_name'], 'fields': found['fields']}

    chains = []
    for i in range(4):
        capture, arrival = parameters[2 * i]['object_token'], parameters[2 * i + 1]['object_token']
        capture_definition = definition(capture)
        forward = capture_definition['fields'].get('ForwardSpawnPoint', {}).get('token')
        require(forward not in (None, '0x00000000'), 'Capture objective has no forward spawn point')
        chains.append(dict(chain=str(i // 2 + 1) + ('a' if i % 2 == 0 else 'b'), spawn_objective_token=capture,
                           arrival_objective_token=arrival, vehicle_spawn_token=forward,
                           kill_volume_token=parameters[8 + i]['object_token'],
                           spawn_definition=capture_definition, arrival_definition=definition(arrival)))
    return dict(map=dict(map=map_name, mode_enum='GameType128'), script_function=entry['function'],
                script_instance_name_token=row['instance_token'], script_member=CONTROL_SCRIPT,
                parameters=parameters, chains=chains)


def render_v212(spawns, game, level_archive, source_set):
    """2.12: the graph comes from the clean level overlay, the script from the 2.12 game archive."""
    spawn_bytes = spawns.read_bytes()
    require(len(spawn_bytes) <= 1_048_576, 'Input exceeds bound')
    spawn, source, map_name = spawn_source(spawn_bytes)
    require(map_name in ACQUISITION_MAPS, f'Unsupported Acquisition map {map_name}')
    raw = game.read_bytes()
    game_sha = source_sets.check(source_set, 'game_archive', raw)
    level_raw = level_archive.read_bytes()
    level_sha = source_sets.check(source_set, 'level:' + map_name, level_raw)
    v1 = {row['sha256'] for row in source_sets.get(source_sets.V1)['roles'].values()}
    require(not any(identity in spawn['source'] for identity in v1), 'Spawn catalog names a v1.0 identity')
    spawns_tool = runpy.run_path(str(TOOLS / 'extract-retail-spawns.py'))
    level = spawns_tool['Psarc'](level_raw)
    member = f'/run/mag/ps3/levels/{map_name}/{map_name}.clv'
    require(level.names.count(member) == 1, f'Expected one {map_name} CLV member')
    data = level.extract(level.names.index(member) + 1)
    require(source.get('game_archive_sha256') == game_sha and source['level_archive_sha256'] == level_sha
            and source['level_clv_sha256'] == sha(data), f'Spawn catalog is not the {source_set} {map_name} level')
    archive = spawns_tool['Psarc'](raw)
    require(archive.names.count(CONTROL_SCRIPT) == 1, 'Missing/ambiguous objective-control script')
    script = archive.extract(archive.names.index(CONTROL_SCRIPT) + 1)
    bindings = runpy.run_path(str(TOOLS / 'extract-retail-domination.py'))['script_bindings'](
        spawns_tool['retail_clv'](data), runpy.run_path(str(TOOLS / 'project-retail-sabotage-objectives.py')),
        archive, {})
    objectives = runpy.run_path(str(TOOLS / 'extract-retail-maps.py'))['objective_graph'](
        data, runpy.run_path(str(TOOLS / 'retail_map_helpers.py')))
    graph = controller_graph(map_name, objectives, bindings, script)
    graph['source'] = dict(source_set=source_set, archive_sha256=level_sha, clv_sha256=sha(data),
                           game_archive_sha256=game_sha)
    graph_bytes = encode(graph)
    result = project_graph(spawn, spawn_bytes, graph, script, sha(script), game_sha, sha(graph_bytes))
    return result, graph_bytes


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source_sets.add_argument(parser)
    for name in ('spawn-catalog', 'game-archive', 'output'):
        parser.add_argument('--'+name, type=Path, required=True)
    parser.add_argument('--graph-proof', type=Path, help='retail-v1.0: external controller graph proof')
    parser.add_argument('--level-archive', type=Path, help='retail-v2.12: clean level overlay of the map')
    parser.add_argument('--graph-out', type=Path, help='retail-v2.12: also write the derived controller graph')
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    inputs = [p for p in (args.spawn_catalog, args.graph_proof, args.game_archive, args.level_archive) if p]
    outputs = [p for p in (args.output, args.graph_out) if p]
    try:
        require(not {p.resolve() for p in outputs} & {p.resolve() for p in inputs}, 'Output must not overwrite an input')
        writes = []
        if args.source_set == source_sets.V212:
            require(args.level_archive is not None and args.graph_proof is None,
                    '2.12 builds the graph from --level-archive (no --graph-proof)')
            result, graph = render_v212(args.spawn_catalog, args.game_archive, args.level_archive, args.source_set)
            writes.append((args.output, encode(result)))
            if args.graph_out:
                writes.append((args.graph_out, graph))
        else:
            require(args.graph_proof is not None and args.level_archive is None and args.graph_out is None,
                    'v1.0 needs --graph-proof')
            writes.append((args.output, encode(render(args.spawn_catalog, args.graph_proof, args.game_archive))))
        for path, raw in writes:
            if args.check:
                require(path.read_bytes() == raw, 'Controller differs from source reproduction')
            else:
                path.write_bytes(raw)
            print(json.dumps({'output': str(path), 'sha256': sha(raw), 'check': args.check}))
    except (KeyError, TypeError, ValueError, OSError) as error:
        parser.exit(1, str(error)+'\n')


if __name__ == '__main__':
    main()
