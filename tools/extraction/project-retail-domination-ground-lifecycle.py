#!/usr/bin/env python3
"""Project qualified Domination ground lifecycle configuration into a private file.

`--source-set` is required. retail-v1.0 keeps the original path (private body/lifecycle bindings,
fixed v1.0 engine cell). retail-v2.12, behaviour in our own words:
- Vehicle bodies are built here from 2.12 sources, not supplied: for every APC (3) and motor-pool
  (7) variant of the 2.12 authored ground sources, the 2.12 property member's health, destruction
  blast and fade quantities, the hulk template (the stem of `DestroyedHulk`) and the hash of the
  2.12 main archive member that holds that hulk model.
- The destruction material penetration is the 2.12 witness `ground_lifecycle` (the cell the
  vehicle property factories load); both 2.12 ground property factories must load that same cell.
- The team wave interval comes from each profile's own 2.12 level rules and must agree.
- Profile rosters: vehicle indices are server-numbered (below 32, any order) and there is one
  source per authored APC/motor-pool point of the map (v1.0: sixteen at 0..16, eight of each).
- Without profiles (before the census) only the body document (`--bodies-output`) is written.
"""
import argparse
import hashlib
import json
import math
from pathlib import Path
import runpy
import struct
import sys

TOOLS = Path(__file__).resolve().parent
sys.path.insert(0, str(TOOLS))
import native_matcher  # noqa: E402
import source_sets  # noqa: E402

V212 = source_sets.V212
LIFECYCLE_KINDS = {'destruction_material_penetration': 'toc_f32', 'property_factory_a': 'code',
                   'property_factory_b': 'code'}
QUANTITIES = ('MaxHitpoints', 'DestroyDamageValue', 'DestroyDamageFullRadius', 'DestroyDamageHalfRadius',
              'DestroyFXTime', 'DestroyFXFadeOutTime', 'DestroyedHulkFadeOutTime')
BODY_SCHEMA = 'mag_private_ground_lifecycle_bindings_v1'


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def unique(rows, key):
    indexed = {key(row): row for row in rows}
    require(len(indexed) == len(rows), 'Duplicate source records')
    return indexed


def v212_roster(sources, authored_points):
    """2.12: server-numbered indices (below 32, any order) and one source per authored APC/motor-pool point."""
    require(all(type(index) is int and 0 <= index < 32 for index in sources),
            'Census ground slot outside the worker ground index range (0..31)')
    return ({row['spawn_point_token']: row['spawn_type'] for row in sources.values()} == authored_points
            and 3 in authored_points.values())


def project_profile(spawn_raw, ground_raw, elf_sha, archive_sha, rules_source, interval, source_family=35,
                    authored_points=None):
    """One profile. `authored_points` ({spawn token: spawn type} of the map's authored APC and motor-pool
    points) selects the 2.12 roster; without it the v1.0 sixteen vehicles at 0..16 (8 APC + 8 motor pool)."""
    spawn, ground = map(json.loads, (spawn_raw, ground_raw))
    policy = spawn['match_profile']
    pool, = spawn['maps']
    provenance = json.loads(spawn['source'])
    require(spawn['format'] == 'mag_spawn_catalog' and policy['game_type'] == 2
            and pool['runtime_indices_verified'] is True
            and pool['name'] == spawn['active']['map_name'] == provenance['map']
            and policy['spawn_wave_ms'] == interval
            and provenance['game_archive_sha256'] == archive_sha
            and (rules_source is None or all(provenance['game_rules_source'][key] == rules_source[key]
                                             for key in ('sha256', 'rules_json_pointer'))),
            'Unbound Domination spawn profile or original wave settings')
    source = ground['source']
    require(ground['format'] == 'mag_ground_vehicles'
            and source['creation_scope'] == 'native_domination_vehicle_source_points'
            and source['spawn_catalog_sha256'] == sha(spawn_raw)
            and source['native_elf_sha256'] == elf_sha
            and source['native_binding_sha256'] == provenance['domination_ground_sources_sha256'],
            'Unbound ground catalog')
    vehicles = unique(ground['vehicles'], lambda row: row['index'])
    sources = unique(ground['vehicle_sources'], lambda row: row['vehicle_index'])
    points = unique(pool['locations'], lambda row: row['index'])
    if authored_points is None:
        require(set(vehicles) == set(sources) == set(range(16))
                and sorted(row['spawn_type'] for row in sources.values()) == [3] * 8 + [7] * 8,
                'Unexpected ground roster')
    else:
        require(set(vehicles) == set(sources) and v212_roster(sources, authored_points),
                'Unexpected ground roster')
    require(len({row['spawn_point_index'] for row in sources.values()}) == len(sources),
            'Duplicate ground spawn point')
    attacker = policy['attacking_faction']
    defender = pool['owner_faction']
    require(attacker in range(3) and defender in range(3) and attacker != defender,
            'Unexpected ground factions')
    health = {}
    types = {}
    for index, vehicle in vehicles.items():
        row = sources[index]
        types[index] = kind = row['spawn_type']
        team = 0 if kind == 3 else 1
        point = points[row['spawn_point_index']]
        require(row['source_family'] == source_family and row['authored_active'] is True
                and row['user_class'] == row['team'] == vehicle['team'] == team
                and vehicle['faction'] == (attacker if kind == 3 else defender)
                and point['token'] == row['spawn_point_token']
                and all(vehicle[key] == row[key] for key in (
                    'spawn_point_index', 'spawn_point_token', 'vehicle_type_token')),
                'Ground creation differs from its bound source point')
        key = (vehicle['vehicle_type_token'], vehicle['faction'])
        hp = vehicle['health_quarter_points']
        require(health.setdefault(key, hp) == hp, 'Inconsistent source vehicle max health')
    return (pool['name'], attacker, defender), types, health


def project(elf_path, game_path, body_raw, pairs):
    original = runpy.run_path(str(TOOLS / 'extract-retail-falling-damage.py'))
    native = original['Elf'](elf_path, 'retail')
    elf_sha = sha(native.raw)
    game_raw = game_path.read_bytes()
    archive_sha = sha(game_raw)
    require(archive_sha == original['SOURCES']['archive'], 'Wrong original game archive')
    game = original['Psarc'](game_raw)
    reader = runpy.run_path(str(TOOLS / 'build-retail-spawn-catalog.py'))
    parse = runpy.run_path(str(TOOLS / 'retail_map_helpers.py'))['parse_zpr']
    literal = runpy.run_path(str(TOOLS / 'extract-item-catalog.py'))

    def extract(member):
        require(game.names.count(member) == 1, f'Missing or ambiguous original member {member}')
        return game.extract(game.names.index(member) + 1)

    name = '/run/mag/ps3/settings/gameproperties.zpr'
    raw = extract(name)
    _, rules_source = reader['original_rules'](raw, 'GameType256')
    rules = literal['normalize'](literal['Parser'](raw.decode(), name).parse())
    for part in rules_source['rules_json_pointer'].split('/')[1:]:
        rules = rules[part]
    interval = [rules[f'SpawnIntervalTeam{team}'] for team in range(2)]
    require(all(type(value) is int and 0 < value <= 60000 for value in interval),
            'Unsupported original team wave interval')
    require(len(pairs) == 6, 'Require six paired Domination catalogs')
    profiles = []
    observed = {}
    required_health = {}
    for spawn_path, ground_path in pairs:
        spawn_raw, ground_raw = spawn_path.read_bytes(), ground_path.read_bytes()
        (level, attacker, defender), types, health = project_profile(
            spawn_raw, ground_raw, elf_sha, archive_sha, rules_source, interval)
        attackers = observed.setdefault((level, defender), set())
        require(attacker not in attackers, 'Duplicate Domination profile')
        attackers.add(attacker)
        for key, hp in health.items():
            require(required_health.setdefault(key, hp) == hp, 'Inconsistent profile vehicle HP')
        profiles.append(dict(profile=ground_path.name, ground_sha256=sha(ground_raw),
                             spawn_sha256=sha(spawn_raw), spawn_types=types))
    require(len({level for level, _ in observed}) == len(observed) == 3
            and all(attackers == set(range(3)) - {defender}
                    for (_, defender), attackers in observed.items())
            and len(required_health) == 6, 'Incomplete original profile/faction inventory')

    body = json.loads(body_raw)
    require(body['schema'] == 'mag_private_ground_lifecycle_bindings_v1',
            'Require qualified ground body/lifecycle source')
    body_rows = unique(body['vehicles'], lambda row: (row['vehicle_type_token'], row['faction']))
    vehicles = []
    for key, row in body_rows.items():
        if key not in required_health:
            continue
        props_source = row['properties_source']
        props_raw = extract(props_source['member'])
        require(sha(props_raw) == props_source['sha256'], 'Changed original vehicle properties')
        props = parse(props_raw.decode('utf-8-sig'))['GroundVehicleProperties']['DamageProperties']
        capabilities = row['capabilities']
        blast = capabilities['destruction']
        require('DestroyMaterialPenetration' not in props
                and 4 * float(props['MaxHitpoints']) == row['maximum_health_quarter_points']
                == required_health[key]
                and float(props['DestroyDamageValue']) == blast['damage']
                and float(props['DestroyDamageFullRadius']) == blast['full_radius']
                and float(props['DestroyDamageHalfRadius']) == blast['half_radius']
                and 0 < blast['half_radius'] < blast['full_radius'] and blast['damage'] > 0
                and props['DestroyedHulkPhysicsModel']
                and capabilities['hulk_template']
                and capabilities['hulk_template'] == row['hulk_template']
                and len(row['hulk_resource_sha256']) == 64
                and all(char in '0123456789abcdef' for char in row['hulk_resource_sha256'])
                and capabilities['delivered_inert_seconds'] is None,
                'Qualified ground body differs from original vehicle properties')
        vehicles.append(row)
    require(len(vehicles) == len(required_health), 'Missing required ground body bindings')
    # Scalar cell qualified separately for both retail Ground property factories.
    penetration = struct.unpack('>f', native.read(0x1b3dc3c, 4)[0])[0]
    require(math.isfinite(penetration) and penetration > 0., 'Invalid native penetration value')
    return dict(schema='mag_domination_ground_lifecycle_v1', native_elf_sha256=elf_sha,
                game_rules_source=rules_source, base_lifecycle_sha256=sha(body_raw),
                material_penetration=penetration, team_interval_ms=interval, vehicles=vehicles,
                profiles=sorted(profiles, key=lambda row: row['profile']))


def v212_penetration(engine_raw, witnesses_raw):
    """The 2.12 destruction penetration, re-read from the engine; both ground factories load its cell."""
    hospital = runpy.run_path(str(TOOLS / 'project-retail-hospital-turrets.py'))
    row = hospital['native_values'](witnesses_raw, engine_raw, 'ground_lifecycle', LIFECYCLE_KINDS)
    cell = int(row['places']['destruction_material_penetration']['v212_address'], 16)
    image = native_matcher.Image(engine_raw)
    for field in ('property_factory_a', 'property_factory_b'):
        start, end = (int(row['values'][field][key], 16) for key in ('start', 'end_exclusive'))
        loads = [start + 4 * i for i, word in enumerate(image.words(start, end))
                 if word >> 26 == 48 and (word >> 16) & 31 == 2]
        require(any(image.toc_reference(address) == cell for address in loads),
                f'2.12 {field} does not load the agreed penetration cell')
    value = row['values']['destruction_material_penetration']
    require(math.isfinite(value) and value > 0., 'Invalid 2.12 penetration value')
    return value, row


def v212_bodies(game_raw, main_raw, authored_raw):
    """2.12 body/lifecycle bindings for the APC and motor-pool variants of the authored ground sources."""
    game_sha = source_sets.check(V212, 'game_archive', game_raw)
    main_sha = source_sets.check(V212, 'main_archive', main_raw)
    sources = runpy.run_path(str(TOOLS / 'project-retail-v212-ground-sources.py'))
    authored = json.loads(authored_raw)
    require(authored.get('format') == sources['AUTHORED_FORMAT'] and authored.get('source_set') == V212
            and authored['game_archive_sha256'] == game_sha and authored['main_archive_sha256'] == main_sha,
            'Require the 2.12 authored ground sources over these archives')
    psarc = runpy.run_path(str(TOOLS / 'extract-retail-spawns.py'))['Psarc']
    game, main_archive = psarc(game_raw), psarc(main_raw)

    def read_game(member):
        require(game.names.count(member) == 1, f'missing 2.12 member {member}')
        return game.extract(game.names.index(member) + 1)

    rows = bodies_from(authored, read_game, lambda tokens: sources['model_members'](main_archive, tokens),
                       sources['literal'])
    return {'schema': BODY_SCHEMA, 'source_set': V212, 'game_archive_sha256': game_sha,
            'main_archive_sha256': main_sha, 'authored_sources_sha256': sha(authored_raw), 'vehicles': rows}


def bodies_from(authored, read_game, hulk_members, literal):
    """Body rows of the APC/motor-pool variants; `hulk_members(tokens) -> {token: (member, sha256)}`."""
    type_token = runpy.run_path(str(TOOLS / 'project-retail-ground-damage.py'))['type_token']
    rows, hulks = [], []
    for key, variant in authored['variants'].items():
        if variant['type'] not in (3, 7):
            continue
        member = variant['properties_member']
        raw = read_game(member)
        require(sha(raw) == variant['properties_sha256'], f'2.12 properties changed: {member}')
        damage = literal(raw, Path(member).name)['GroundVehicleProperties']['DamageProperties']
        require('DestroyMaterialPenetration' not in damage, f'{member} overrides the destruction penetration')
        quantities = {name: float(damage[name]) for name in QUANTITIES}
        hulk = damage.get('DestroyedHulk')
        require(isinstance(hulk, str) and hulk.endswith('.dae') and damage.get('DestroyedHulkPhysicsModel'),
                f'{member} has no destroyed hulk')
        hulk = hulk.replace('\\', '/')
        hulks.append(type_token(hulk))
        rows.append({'vehicle_type_token': int(variant['vehicle_type_token'], 16), 'faction': variant['faction'],
                     'properties_source': {'member': member, 'sha256': sha(raw)},
                     'operational_template': Path(member).stem,
                     'hulk_template': Path(hulk).stem, 'hulk_model': hulk,
                     'placement_y_offset': variant['placement_y_offset'],
                     'maximum_health_quarter_points': int(4 * quantities['MaxHitpoints']),
                     'quantities': quantities,
                     'capabilities': {'destruction': {'damage': quantities['DestroyDamageValue'],
                                                      'full_radius': quantities['DestroyDamageFullRadius'],
                                                      'half_radius': quantities['DestroyDamageHalfRadius']},
                                      'hulk_template': Path(hulk).stem, 'delivered_inert_seconds': None},
                     'caveat': 'Hulk timer policy still requires qualification; no explosion delay inferred.'})
    require(rows, 'no APC or motor-pool variants')
    found = hulk_members(set(hulks))
    for row, value in zip(rows, hulks):
        require(value in found, f"missing 2.12 hulk model {row['hulk_model']}")
        row['hulk_resource_member'], row['hulk_resource_sha256'] = found[value]
    require(len({(row['vehicle_type_token'], row['faction']) for row in rows}) == len(rows), 'duplicate body variant')
    return sorted(rows, key=lambda row: (row['vehicle_type_token'], row['faction']))


def project_v212(engine_raw, witnesses_raw, game_raw, main_raw, authored_raw, pairs):
    engine_sha = source_sets.check(V212, 'engine', engine_raw)
    penetration, witness = v212_penetration(engine_raw, witnesses_raw)
    bodies = v212_bodies(game_raw, main_raw, authored_raw)
    body_raw = (json.dumps(bodies, indent=2, sort_keys=True, allow_nan=False) + '\n').encode()
    if not pairs:
        return bodies, body_raw, None
    require(len(pairs) == 6, 'Require six paired Domination catalogs')
    reader = runpy.run_path(str(TOOLS / 'build-retail-spawn-catalog.py'))
    literal = runpy.run_path(str(TOOLS / 'extract-item-catalog.py'))
    game = runpy.run_path(str(TOOLS / 'extract-retail-spawns.py'))['Psarc'](game_raw)
    name = '/run/mag/ps3/settings/gameproperties.zpr'
    settings = game.extract(game.names.index(name) + 1)
    tree = literal['normalize'](literal['Parser'](settings.decode(), name).parse())
    profiles, observed, required_health, sources, intervals = [], {}, {}, {}, set()
    # Counts come from the authored 2.12 sources: every APC (3) and motor-pool (7) point of the map.
    authored_points = {row['map']: {int(point['token'], 16): point['spawn_type'] for point in row['points']
                                    if point['spawn_type'] in (3, 7)}
                       for row in json.loads(authored_raw)['maps']}
    for spawn_path, ground_path in pairs:
        spawn_raw, ground_raw = spawn_path.read_bytes(), ground_path.read_bytes()
        level = json.loads(json.loads(spawn_raw)['source'])['map']
        _, rules_source = reader['original_rules'](settings, 'GameType256', level,
                                                   reader['game_identities'](V212)[1])
        rules = tree
        for part in rules_source['rules_json_pointer'].split('/')[1:]:
            rules = rules[part]
        interval = [rules[f'SpawnIntervalTeam{team}'] for team in range(2)]
        require(all(type(value) is int and 0 < value <= 60000 for value in interval),
                'Unsupported 2.12 team wave interval')
        intervals.add(tuple(interval))
        sources[level] = rules_source
        require(level in authored_points, f'No authored 2.12 ground sources for {level}')
        (level, attacker, defender), types, health = project_profile(
            spawn_raw, ground_raw, engine_sha, source_sets.identity(V212, 'game_archive'), None, interval,
            authored_points=authored_points[level])
        attackers = observed.setdefault((level, defender), set())
        require(attacker not in attackers, 'Duplicate Domination profile')
        attackers.add(attacker)
        for key, hp in health.items():
            require(required_health.setdefault(key, hp) == hp, 'Inconsistent profile vehicle HP')
        profiles.append(dict(profile=ground_path.name, ground_sha256=sha(ground_raw),
                             spawn_sha256=sha(spawn_raw), spawn_types=types))
    require(len(intervals) == 1, 'The 2.12 Domination levels author different team wave intervals')
    require(len({level for level, _ in observed}) == len(observed) == 3
            and all(attackers == set(range(3)) - {defender} for (_, defender), attackers in observed.items()),
            'Incomplete 2.12 profile/faction inventory')
    vehicles = [row for row in bodies['vehicles'] if (row['vehicle_type_token'], row['faction']) in required_health]
    require(len(vehicles) == len(required_health) and all(
        row['maximum_health_quarter_points'] == required_health[(row['vehicle_type_token'], row['faction'])]
        for row in vehicles), 'Ground health differs from the 2.12 bodies')
    result = dict(schema='mag_domination_ground_lifecycle_v1', source_set=V212, native_elf_sha256=engine_sha,
                  game_rules_sources=dict(sorted(sources.items())), base_lifecycle_sha256=sha(body_raw),
                  material_penetration=penetration, material_penetration_witness=witness['places'],
                  team_interval_ms=list(intervals.pop()), vehicles=vehicles,
                  profiles=sorted(profiles, key=lambda row: row['profile']))
    return bodies, body_raw, result


def main_v212(args, parser):
    if args.body_lifecycle is not None:
        parser.error('retail-v2.12 builds its bodies from 2.12 sources; --body-lifecycle is the v1.0 input')
    for name in ('native_witnesses', 'main_archive', 'ground_sources_authored', 'bodies_output'):
        if getattr(args, name) is None:
            parser.error(f'retail-v2.12 requires --{name.replace("_", "-")}')
    pairs = args.profile or []
    if pairs and args.output is None:
        parser.error('profiles need --output')
    inputs = [args.elf, args.game_archive, args.main_archive, args.native_witnesses, args.ground_sources_authored]
    inputs.extend(path for pair in pairs for path in pair)
    outputs = [args.bodies_output] + ([args.output] if pairs else [])
    resolved = {path.resolve() for path in inputs}
    require(all(not path.resolve().is_relative_to(TOOLS.parents[1]) and path.resolve() not in resolved
                for path in outputs), 'Outputs must be outside the source checkout and inputs')
    bodies, body_raw, result = project_v212(
        args.elf.read_bytes(), args.native_witnesses.read_bytes(), args.game_archive.read_bytes(),
        args.main_archive.read_bytes(), args.ground_sources_authored.read_bytes(), pairs)
    rendered = [(args.bodies_output, body_raw)]
    if result is not None:
        rendered.append((args.output, (json.dumps(result, indent=2, sort_keys=True, allow_nan=False) + '\n').encode()))
    for path, data in rendered:
        if args.check:
            require(path.read_bytes() == data, 'Ground lifecycle output differs')
        else:
            with path.open('xb') as stream:
                stream.write(data)
    print(json.dumps({path.name: sha(data) for path, data in rendered}))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source_sets.add_argument(parser)
    for flag in ('elf', 'game-archive'):
        parser.add_argument('--' + flag, type=Path, required=True)
    for flag in ('body-lifecycle', 'output', 'native-witnesses', 'main-archive', 'ground-sources-authored',
                 'bodies-output'):
        parser.add_argument('--' + flag, type=Path)
    parser.add_argument('--profile', type=Path, nargs=2, action='append', metavar=('SPAWNS', 'GROUND'))
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    if args.source_set == V212:
        try:
            main_v212(args, parser)
        except (KeyError, TypeError, ValueError, OSError) as error:
            parser.exit(1, f'{parser.prog}: {error}\n')
        return
    if args.body_lifecycle is None or args.output is None or not args.profile:
        parser.error('retail-v1.0 requires --body-lifecycle, --output and --profile')
    try:
        output = args.output.resolve()
        inputs = [args.elf, args.game_archive, args.body_lifecycle]
        inputs.extend(path for pair in args.profile for path in pair)
        require(not output.is_relative_to(TOOLS.parents[1])
                and output not in {path.resolve() for path in inputs},
                'Output must be outside the source checkout and inputs')
        result = project(args.elf, args.game_archive, args.body_lifecycle.read_bytes(), args.profile)
        data = (json.dumps(result, indent=2, sort_keys=True, allow_nan=False) + '\n').encode()
        if args.check:
            require(output.read_bytes() == data, 'Ground lifecycle output differs')
        else:
            with output.open('xb') as stream:
                stream.write(data)
        print(json.dumps({'output_sha256': sha(data)}))
    except (KeyError, TypeError, ValueError, OSError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')


if __name__ == '__main__':
    main()
