#!/usr/bin/env python3
"""Build an all-faction retail Suppression, Sabotage, Acquisition or Domination spawn profile.

Reads the selected source set's level archive and game archive directly (`--source-set`,
required: retail-v1.0 or retail-v2.12; each input must be that set's pinned identity),
through the tracked extract-retail-spawns.py parser, and writes the Rust
SpawnCatalog schema. Never writes next to the game files. Positions are the
authored pre-terrain-snap coordinates and the rules are the map's own level table.
Runtime pool indices are NOT verified by this extraction.

For 2.12, `--pool-bindings` installs a `mag_v212_spawn_pool_bindings` census layer
(tools/extraction/v212_census.py): indices become the 2.12 client slots
(`runtime_indices_basis: v212_pool_census_slots`, or
`v212_pool_census_point_index` when the census reports SpawnPoint indices), squads are checked against the
census order and, for Sabotage, the census forward-spawn links become `forward_spawns`
with their authored drop zones as parachute points. v1.0 captures are never accepted.
"""
import argparse
import hashlib
import importlib.util
import json
import math
import runpy
from pathlib import Path
import sys

TOOLS = Path(__file__).resolve().parent
sys.path.insert(0, str(TOOLS))
import source_sets  # noqa: E402
import v212_census  # noqa: E402

GAME_ARCHIVE_SHA256 = 'b49c9435be729832029ad7019874d478080dc9764ebde1809b2851d353bc769f'
SETTINGS_SHA256 = 'ed3b62d496bb0f36d53ec9a2ec3b29cae930f9e714af41e8c828f3c2dd9ed922'
# settings/gameproperties.zpr inside the 2.12 source set's game archive (the script overlay).
V212_SETTINGS_SHA256 = 'b229233ab0353780c5c62d73ebf14a8d38265d43e158107ff3da36c2f575a830'

FACTIONS = {'Valor': 0, 'Raven': 1, 'SVER': 2}
KINDS = {0: 'insertion', 1: 'alternate'}
SQUADS = {'Alpha': 0, 'Bravo': 1, 'Charlie': 2, 'Delta': 3}
OPPOSING_MODES = {'GameType64': 0, 'GameType128': 1, 'GameType256': 2}
MODES = {**OPPOSING_MODES, 'GameTypeFactionExercise': 3}
# Authored (definitions, direct instances) objective cardinality pinned for each
# supported retail Sabotage map; the configured defender comes from the archive.
# Capacity policies. The retail Squad object seats 8 members, so every policy
# uses squads of 8; they differ only in how many characters a side holds.
#   local64:  32 per side (a 64-character world) in every mode. Acquisition and
#             Domination keep all their authored squads, so only some of them
#             are full at once; the worker chooses which.
#   authored: the mode's authored maximum (Acquisition 128, Domination 256),
#             which fills every authored squad on both sides.
CAPACITY_POLICIES = ('local64', 'authored')
SQUAD_CAPACITY = 8
LOCAL_TEAM_CAPACITY = 32
SABOTAGE_OBJECTIVES = {
    'mag_cosmodrome_final': (13, 13),
    'mag_kennicott_final': (13, 13),
    'mag_remote_comms_final': (13, 13),
}


def sha(data):
    return hashlib.sha256(data).hexdigest()


def extractor():
    spec = importlib.util.spec_from_file_location('extract_retail_spawns', TOOLS / 'extract-retail-spawns.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def creation_rules(key, creation, level_name=None):
    """A mode's authored rule table and its JSON pointer. v1.0 keeps one table on the mode; 2.12
    moved it into every level of the mode. With `level_name`, a per-level layout gives that
    level's own table; without it, the copies must all be identical and the first is named."""
    base = f'/GameCreationPropertiesTable/m_gameCreationTypes/{key}/GameCreationType'
    if 'm_gameRules' in creation:
        return creation['m_gameRules'], base + '/m_gameRules'
    levels = creation.get('m_gameLevels')
    if not isinstance(levels, dict) or not levels:
        raise SystemExit('Require one original selected mode rule table')
    if level_name is not None:
        own = [(name, wrapper.get('GameLevelData', {})) for name, wrapper in levels.items()
               if isinstance(wrapper, dict) and wrapper.get('GameLevelData', {}).get('m_levelName') == level_name]
        if len(own) != 1 or not isinstance(own[0][1].get('m_gameRules'), dict):
            raise SystemExit('Require one rule table for the selected level')
        name, data = own[0]
        return data['m_gameRules'], f'{base}/m_gameLevels/{name}/GameLevelData/m_gameRules'
    tables = [(name, wrapper.get('GameLevelData', {}).get('m_gameRules')) for name, wrapper in levels.items()]
    if any(not isinstance(table, dict) for _, table in tables) or any(table != tables[0][1] for _, table in tables):
        raise SystemExit('Per-level authored mode rules differ or are missing')
    return tables[0][1], f'{base}/m_gameLevels/{tables[0][0]}/GameLevelData/m_gameRules'


def original_rules(settings, mode_enum, level_name=None, settings_sha256=None):
    """Parse the original literal table; never execute authored Lua/ZPR. `level_name` selects that
    level's own table in a per-level (2.12) layout; `settings_sha256` pins another build's member."""
    if sha(settings) != (SETTINGS_SHA256 if settings_sha256 is None else settings_sha256):
        raise SystemExit('Wrong retail gameproperties.zpr')
    parser = runpy.run_path(str(TOOLS / 'extract-item-catalog.py'))
    properties = parser['normalize'](parser['Parser'](settings.decode(), 'gameproperties.zpr').parse())
    types = properties['GameCreationPropertiesTable']['m_gameCreationTypes']
    matches = [(key, wrapper['GameCreationType']) for key, wrapper in types.items()
               if wrapper['GameCreationType']['m_gameType'] == mode_enum]
    if len(matches) != 1:
        raise SystemExit('Require one original selected mode rule table')
    key, creation = matches[0]
    rules, pointer = creation_rules(key, creation, level_name)
    points = [rules[f'StartingPointsTeam{team}'] for team in (0, 1)]
    waves = [rules[f'SpawnIntervalTeam{team}'] for team in (0, 1)]
    initial = [rules[f'SpawnInitialDelayTeam{team}'] for team in (0, 1)]
    death_cost = ([rules[f'PointsLostPerDeathTeam{team}'] for team in (0, 1)]
                  if mode_enum == 'GameType256' else [])
    # The add-on modes' tables are read for their rules only; their spawns are projected elsewhere.
    if (mode_enum not in ('GameTypeFactionExercise', 'GameType64', 'GameType128', 'GameType256',
                          'GameTypeInterdiction', 'GameType_96_Sabotage')
            or any(type(value) is not int or not 0 <= value < 2**32
                   for value in points + waves + initial + death_cost)
            or any(value <= 0 for value in points + waves)
            or type(creation.get('m_minPlayers')) is not int
            or type(creation.get('m_maxPlayers')) is not int
            or not 0 <= creation['m_minPlayers'] <= creation['m_maxPlayers'] <= 256):
        raise SystemExit('Unsupported or malformed authored mode rules')
    profile = {'maximum_points': points, 'spawn_wave_ms': waves}
    if mode_enum in ('GameType64', 'GameType128', 'GameType256', 'GameTypeInterdiction', 'GameType_96_Sabotage'):
        profile['initial_spawn_delay_ms'] = initial
    if death_cost:
        profile['points_lost_per_death'] = death_cost
    return profile, {
        'member': '/run/mag/ps3/settings/gameproperties.zpr',
        'sha256': sha(settings),
        'rules_json_pointer': pointer,
        'authored_maximum_players': creation['m_maxPlayers'],
        'authored_minimum_players': creation['m_minPlayers'],
        'literal_parser': 'tools/extraction/extract-item-catalog.py',
    }


def team_capacity(policy, mode, squads, rules_source):
    """Return (team_capacity, admission note) for one capacity policy.

    Squads keep their authored addresses (team*16 + platoon*4 + squad) under
    every policy; capacity never drops or renumbers a squad.
    """
    if policy == 'local64':
        team = LOCAL_TEAM_CAPACITY
        note = (f'Local maximum{2 * team}/team{team}/squad{SQUAD_CAPACITY} (capacity local64); '
                'authored capacity is provenance only')
    elif policy == 'authored':
        if mode not in ('GameType128', 'GameType256'):
            raise SystemExit('Authored capacity is supported only for Acquisition and Domination')
        maximum = rules_source['authored_maximum_players']
        if type(maximum) is not int or maximum <= 0 or maximum % 2:
            raise SystemExit('Authored maximum players must be a positive even count')
        team = maximum // 2
        # The authored maximum must seat exactly every authored squad of each side.
        if any(sum(s['team'] == side for s in squads) * SQUAD_CAPACITY != team for side in (0, 1)):
            raise SystemExit('Authored maximum players does not match the authored squads')
        note = (f'Authored maximum{maximum}/team{team}/squad{SQUAD_CAPACITY} (capacity authored, '
                'from authored_maximum_players)')
    else:
        raise SystemExit('Unknown capacity policy')
    if any(sum(s['team'] == side for s in squads) * SQUAD_CAPACITY < team for side in (0, 1)):
        raise SystemExit('Authored squads cannot seat the team capacity')
    return team, note


def faction_exercise_rules(settings):
    return original_rules(settings, 'GameTypeFactionExercise')


def game_identities(source_set):
    """(game archive, settings member) SHA-256 a source set's catalogs are built from."""
    if source_set == source_sets.V1:
        return GAME_ARCHIVE_SHA256, SETTINGS_SHA256
    if source_set == source_sets.V212:
        return source_sets.identity(source_set, 'game_archive'), V212_SETTINGS_SHA256
    raise SystemExit(f'Unsupported source set {source_set!r}')


def extract(disc, game_archive, map_name, source_set=source_sets.V1):
    """Run the tracked retail extractor for one map straight from the source set's files."""
    x = extractor()
    game = game_archive.read_bytes()
    game_sha, settings_sha = game_identities(source_set)
    if sha(game) != game_sha:
        raise SystemExit(f'Wrong retail game.psarc for {source_set}')
    arc = x.Psarc(game)
    settings = arc.extract(arc.names.index('/run/mag/ps3/settings/gameproperties.zpr') + 1)
    info = {m['map']: m for m in x.catalog_settings(settings.decode())}.get(map_name)
    if info is None or info['mode_enum'] not in MODES:
        raise SystemExit('Map is not a supported retail spawn profile')
    match_rules, rules_source = original_rules(settings, info['mode_enum'], map_name, settings_sha)
    level = disc / 'PS3_GAME/USRDIR/run/mag/ps3/levels' / (map_name + '.psarc')
    try:
        points = x.extract_map(level, info, source_set)
    except ValueError as error:
        raise SystemExit(str(error)) from error
    if info['mode_enum'] == 'GameType256':
        domination = runpy.run_path(str(TOOLS / 'extract-retail-domination.py'))
        if points['unresolved_squad_references']:
            raise SystemExit('Unresolved authored Domination squad references')
        domination['squad_links'](domination['index'](points['points'], 'name_token'))
    if info['mode_enum'] in OPPOSING_MODES:
        # Reuse the maintained objective parser to document disabled authored content.
        maps = runpy.run_path(str(TOOLS / 'extract-retail-maps.py'))
        helpers = runpy.run_path(str(TOOLS / 'retail_map_helpers.py'))
        archive = x.Psarc(level.read_bytes())
        data = archive.extract(archive.names.index(points['source']['clv_member']) + 1)
        points['objectives'] = maps['objective_graph'](data, helpers)
    # Same grouping as extract-retail-spawns.py's squad-spawns.json for this map.
    grouped = {}
    for p in points['points']:
        for ref in p['squad_links']:
            grouped.setdefault((ref['team'], ref['platoon_id'], ref['squad']), []).append((ref['slot'], p))
    groups = [{'team': t, 'platoon_id': pl, 'squad': sq, 'points': [p for _, p in sorted(v, key=lambda e: e[0])]}
              for (t, pl, sq), v in sorted(grouped.items())]
    return points, groups, sha(game), match_rules, rules_source


def build(disc, game_archive, map_name, active_team, active_platoon, active_squad,
          attacking_faction=None, capacity='local64', source_set=source_sets.V1):
    points, groups, game_sha, match_rules, rules_source = extract(disc, game_archive, map_name, source_set)
    owner = points['map']['owner_faction']
    mode = points['map']['mode_enum']
    sabotage = mode == 'GameType64'
    acquisition = mode == 'GameType128'
    domination = mode == 'GameType256'
    opposing = mode in OPPOSING_MODES
    if mode not in MODES:
        raise SystemExit('Map is not a supported retail spawn profile')
    if owner not in FACTIONS or any(p['team'] not in (0, 1)
            or p['faction'] != (None if opposing and p['team'] == 0 else owner)
            for p in points['points']):
        raise SystemExit('Map has inconsistent authored side/faction bindings')
    owner = FACTIONS[owner]
    if opposing:
        # Preserve the established Syr Darya/Valor profile for existing callers.
        # Every new profile requires its match-selected attacker explicitly.
        if (attacking_faction is None and sabotage and map_name == 'mag_cosmodrome_final'
                and owner == FACTIONS['SVER']):
            attacking_faction = 'Valor'
        if attacking_faction not in FACTIONS or FACTIONS[attacking_faction] == owner:
            raise SystemExit('Opposing mode requires an explicit opposing attacking faction')
    elif attacking_faction is not None:
        raise SystemExit('Explicit attacking faction is supported only for Sabotage, Acquisition or Domination')
    index = {}
    locations = []
    unsupported_links = []
    for i, p in enumerate(points['points']):
        if p['catalog_id'] != f'{map_name}:{i:03d}' or (not opposing and p['user_class'] != 0):
            raise SystemExit('Unsupported retail spawn identity ' + p['catalog_id'])
        basic = (p['spawn_type_name'] == 'SpawnPointBasic' and p['spawn_type'] == 0
                 and p['user_class'] == 0 and p['category'] in KINDS)
        inactive_lalo = (sabotage and p['spawn_type_name'] == 'SpawnPointLALODropZone'
                         and p['spawn_type'] == 5 and p['category'] == 2 and p['active'] is False)
        if not basic and not opposing:
            raise SystemExit('Unsupported retail spawn point ' + p['catalog_id'])
        if inactive_lalo:
            unsupported_links.append({'index': i, 'catalog_id': p['catalog_id'],
                                      'spawn_type': p['spawn_type'], 'category': p['category'],
                                      'active': False, 'authored_squad_links': p['squad_links']})
        elif opposing and not basic:
            # Compact raw provenance; these indices are not verified native IDs.
            unsupported_links.append({'index': i, 'spawn_type': p['spawn_type'],
                                      'category': p['category'], 'user_class': p['user_class'],
                                      'active': p['active'], 'squad_links': [
                                          [r['team'], r['platoon_id'], SQUADS[r['squad']], r['slot']]
                                          for r in p['squad_links']]})
        index[p['catalog_id']] = i
        x, y, z = p['position_xyz']
        locations.append({'index': i, 'token': int(p['name_token'], 16),
                          'kind': KINDS[p['category']] if basic else 'unsupported',
                          'active': p['active'], 'position': {'x': x, 'y': y, 'z': z}})
    squads = []
    fallbacks = []
    for g in groups:
        squad_index = g['team'] * 16 + g['platoon_id'] * 4 + SQUADS[g['squad']]
        available = [index[p['catalog_id']] for p in g['points']
                     if p['active'] and locations[index[p['catalog_id']]]['kind'] != 'unsupported']
        defaults = [index[p['catalog_id']] for p in g['points']
                    if p['category'] == 0 and index[p['catalog_id']] in available]
        # Domination's only supported substitute is the authored Basic slot 1
        # attached to an attacking squad with an active APC slot 0.
        apc_insertion = (domination and g['team'] == 0 and len(g['points']) >= 2
                         and g['points'][0]['spawn_type_name'] == 'SpawnPointAPC'
                         and g['points'][0]['spawn_type'] == 3
                         and g['points'][0]['category'] == 0
                         and g['points'][0]['user_class'] == 0
                         and g['points'][0]['active']
                         and g['points'][1]['category'] == 1)
        if (acquisition or apc_insertion) and not defaults:
            defaults = [index[p['catalog_id']] for p in g['points']
                        if p['category'] == 1 and index[p['catalog_id']] in available]
            if domination and defaults != [index[g['points'][1]['catalog_id']]]:
                raise SystemExit('Squad requires one supported active spawn default')
            if len(defaults) == 1:
                fallbacks.append({'squad_index': squad_index,
                                  'default_spawn': defaults[0],
                                  'policy': 'Local Basic alternate; authored insertion unavailable'})
        if len(defaults) != 1:
            raise SystemExit('Squad requires one supported active spawn default')
        default = defaults[0]
        squads.append({'index': squad_index, 'team': g['team'],
                       'platoon': g['platoon_id'], 'squad': SQUADS[g['squad']],
                       'faction': owner if g['team'] == 1 else None, 'available': available, 'default_spawn': default})
    squads.sort(key=lambda s: s['index'])
    if domination and [s['index'] for s in squads] != list(range(32)):
        raise SystemExit('Domination requires all 32 authored squads')
    active = next((s for s in squads if (s['team'], s['platoon'], s['squad']) ==
                   (active_team, active_platoon, active_squad)), None)
    if active is None:
        raise SystemExit('Active squad is not present in the selected map')
    team_seats, admission_note = team_capacity(capacity, mode, squads, rules_source)
    source = {'extractor': 'tools/extraction/extract-retail-spawns.py', 'map': map_name, 'game_archive_sha256': game_sha,
              'level_archive_sha256': points['source']['archive_sha256'], 'level_clv_sha256': points['source']['clv_sha256'],
              'game_rules_source': rules_source,
              'note': 'Authored pre-terrain-snap coordinates; retail runtime pool indices unverified'}
    if source_set != source_sets.V1:
        source['source_set'] = source_set
    if opposing:
        graph = points['objectives']
        expected = SABOTAGE_OBJECTIVES.get(map_name) if sabotage else None
        if expected is not None and (len(graph['definitions']), len(graph['instances'])) != expected:
            raise SystemExit('Original Sabotage objective cardinality changed')
        source.update(unsupported_spawn_links=unsupported_links, authored_objectives={
            'definitions': len(graph['definitions']), 'direct_instances': len(graph['instances']),
            'catalog': 'gameplay/data/retail-maps.json', 'map': map_name,
            'runtime_policy': 'Disabled for entry foundation; authored objectives are present, runtime identities/control unresolved'})
    if domination:
        source['authored_points_lost_per_death'] = match_rules['points_lost_per_death']
    if acquisition or domination:
        source['default_spawn_fallbacks'] = fallbacks
        source['admission_policy'] = admission_note
    # Original-proven modes: Faction Exercise3, Sabotage0, Acquisition1, Domination2.
    # No vehicle spawns are supported here. Objectives are disabled above;
    # Faction Exercise objectives remain an unverified absence policy.
    # Opposing attackers are explicit except for the legacy Syr Darya profile;
    # map ownership never supplies an opposing mode's attacker.
    # Admission limits/automatic balancing below are explicit local/user policy;
    # they are not new property fields recovered from the level archive. Keep
    # them in the generated runtime configuration rather than Rust constants.
    profile = {'game_type': MODES[mode],
               'attacking_faction': FACTIONS[attacking_faction] if opposing else owner,
               'auto_assign_teams': True, 'team_capacity': team_seats, 'squad_capacity': SQUAD_CAPACITY,
               'maximum_points': match_rules['maximum_points'],
               'spawn_wave_ms': match_rules['spawn_wave_ms'],
               'has_bunkers': False, 'has_objectives': False}
    if opposing:
        profile['initial_spawn_delay_ms'] = match_rules['initial_spawn_delay_ms']
    source_json = json.dumps(source, sort_keys=True, separators=(',', ':') if domination else None)
    if len(source_json.encode()) >= 8192:
        raise SystemExit('Runtime spawn provenance exceeds source field bound')
    return {'format': 'mag_spawn_catalog', 'schema_version': 1, 'source': source_json,
            'match_profile': profile,
            'active': {'map_name': map_name, 'squad_index': active['index'], 'default_spawn': active['default_spawn'], 'available': active['available']},
            'maps': [{'name': map_name, 'spawn_count': len(locations), 'locations': locations, 'owner_faction': owner,
                      'runtime_indices_verified': False, 'squads': squads}]}


def check_objectives(objectives, name):
    """A 2.12 objective catalog bound by the same census family; returns {object_index: token}."""
    source = objectives.get('source', {})
    if (objectives.get('format') != 'mag_retail_objective_catalog' or objectives.get('map_name') != name
            or source.get('source_image_sha256') != source_sets.identity(source_sets.V212, 'engine')
            or source.get('capture_qualification') != v212_census.QUALIFICATION):
        raise SystemExit('Forward spawns need the 2.12 pool-census objective catalog of this map')
    return {row['object_index']: int(row['token'], 16) for row in objectives['objects']}


def promote_drop_zone(location, point):
    """An authored inactive LALO drop zone becomes a parachute point with its authored pose."""
    if not (point['spawn_type'] == 5 and point['category'] == 2 and point['active'] is False
            and point['user_class'] == 0 and point['snap_to_terrain'] is False
            and [location['position'][axis] for axis in 'xyz'] == point['position_xyz']):
        raise SystemExit(f"Forward spawn {location['index']} is not an authored inactive LALO drop zone")
    lalo = runpy.run_path(str(TOOLS / 'project-retail-acquisition-lalo.py'))
    # The 2.12 Sabotage drop zones author radius 0 (Cosmodrome, Kennicott) or 20 (Remote Comms), not
    # the Acquisition default 1. The pose below does not use it (authored rotation, fixed wave
    # spacing), so it is kept in the provenance rather than refused.
    radius = point['radius']
    if type(radius) not in (int, float) or not math.isfinite(radius) or radius < 0:
        raise SystemExit(f"Forward spawn {location['index']} has an invalid drop radius")
    try:
        pose = lalo['drop_pose'](point['rotation_xyz'])
    except SystemExit as error:
        raise SystemExit(f"Forward spawn {location['index']}: {error}") from error
    location['kind'] = 'parachute'
    location['parachute'] = pose
    return float(radius)


def bind_pool(catalog, binding, authored=None, objectives=None, objectives_raw=b''):
    """Install a 2.12 pool census on a freshly built 2.12 catalog.

    Indices become the 2.12 client slots, squads keep their authored lists in slot numbers and
    are checked against the census order, and Sabotage forward spawns become the census's
    authored objective -> drop-zone links. Nothing missing is filled from authored order.
    """
    result = json.loads(json.dumps(catalog))
    if len(result['maps']) != 1:
        raise SystemExit('Pool census binds a one-map catalog')
    world = result['maps'][0]
    name = world['name']
    source = json.loads(result['source'])
    if (source.get('game_archive_sha256') != source_sets.identity(source_sets.V212, 'game_archive')
            or source.get('level_archive_sha256') != source_sets.identity(source_sets.V212, source_sets.level_role(name))
            or source.get('level_clv_sha256') != source_sets.level_clv(source_sets.V212, name)):
        raise SystemExit('Pool census binds only a catalog built from the 2.12 source set')
    if world.get('runtime_indices_verified') is not False or 'runtime_indices_basis' in world:
        raise SystemExit('Catalog already has runtime indices')
    pool = binding['points']
    tokens = {location['token'] for location in world['locations']}
    missing = sorted(tokens - set(pool))
    if missing:
        raise SystemExit('Authored spawn points without a 2.12 client slot: '
                         + ', '.join(f'0x{t:08x}' for t in missing))
    if set(pool) != tokens:
        raise SystemExit('Census binds spawn points this catalog does not author')
    if sorted(row['index'] for row in pool.values()) != list(range(len(tokens))):
        raise SystemExit('Authored 2.12 spawn indices are not the dense range 0..n-1 a catalog indexes')
    # The census observes a point's Active flag for every point or for none (the client's decoded
    # `enabled` byte is not it); without it the authored 2.12 Active flag stands, and the
    # provenance says so.
    observed = [row['active'] is not None for row in pool.values()]
    if any(observed) and not all(observed):
        raise SystemExit('Census gives the Active flag for some spawn points only')
    remap = {}
    for location in world['locations']:
        row = pool[location['token']]
        if row['active'] is not None and row['active'] is not location['active']:
            raise SystemExit(f"Spawn 0x{location['token']:08x}: census Active differs from authored Active")
        remap[location['index']] = row['index']
        location['index'] = row['index']
    world['locations'].sort(key=lambda row: row['index'])
    by_index = {row['index']: row for row in world['locations']}
    for squad in [result['active'], *world['squads']]:
        squad['available'] = [remap[index] for index in squad['available']]
        squad['default_spawn'] = remap[squad['default_spawn']]
    if binding['squads']:
        if set(binding['squads']) != {squad['index'] for squad in world['squads']}:
            raise SystemExit('Census squads differ from the authored squads')
        for squad in world['squads']:
            census = binding['squads'][squad['index']]
            supported = [i for i in census['members']
                         if i in by_index and by_index[i]['active'] and by_index[i]['kind'] != 'unsupported']
            if squad['available'] != supported:
                raise SystemExit(f"Squad {squad['index']}: availability differs from the census point order")
            zero = census['category_zero']
            if zero is not None and zero in squad['available'] and zero != squad['default_spawn']:
                raise SystemExit(f"Squad {squad['index']}: default differs from the census category-zero point")
    for row in source.get('unsupported_spawn_links', []):
        row['index'] = remap[row['index']]
    for row in source.get('default_spawn_fallbacks', []):
        row['default_spawn'] = remap[row['default_spawn']]
    source['pool_census'] = v212_census.provenance(binding)
    source['pool_census']['index_basis'] = binding['basis']
    source['pool_census']['active_basis'] = 'census' if any(observed) else 'authored'
    source['pool_census']['squad_order'] = (binding['squad_basis'] or 'authored') if binding['squads'] else 'authored'
    source['note'] = 'Authored pre-terrain-snap coordinates; 2.12 client slots from the pool census'
    world['runtime_indices_verified'] = True
    world['runtime_indices_basis'] = v212_census.spawn_index_basis(binding)
    links = binding['forward_spawns']
    if result['match_profile']['game_type'] == MODES['GameType64'] and links:
        if objectives is None:
            raise SystemExit('Sabotage forward spawns need --objective-catalog')
        slots = check_objectives(objectives, name)
        points = {int(p['name_token'], 16): p for p in (authored or {}).get('points', [])}
        rules, promoted, radii = [], [], {}
        for link in links:
            if slots.get(link['objective_index']) != link['objective_token']:
                raise SystemExit(f"Forward objective {link['objective_index']} differs from the objective catalog")
            location = by_index[link['spawn_point_index']]
            if location['kind'] == 'unsupported':
                if location['token'] not in points:
                    raise SystemExit('Forward drop zones need the authored spawn extraction')
                radii[location['index']] = promote_drop_zone(location, points[location['token']])
                promoted.append(location['index'])
            for squad in link['squads']:
                rules.append({'objective_index': link['objective_index'], 'squad_index': squad,
                              'spawn_point_index': location['index']})
        world['forward_spawns'] = sorted(rules, key=lambda r: (r['objective_index'], r['squad_index']))
        result['match_profile']['has_objectives'] = True
        source['objective_runtime_activation'] = {
            'objective_catalog_sha256': sha(objectives_raw),
            'binding_capture_sha256': objectives['source']['binding_capture_sha256']}
        source['forward_spawn_projection'] = {
            'points': sorted(set(promoted)), 'contract': 'census forward links',
            'authored_radius_m': {str(index): radii[index] for index in sorted(radii)},
            'pose': 'authored drop zone: rotation applied to +z, 10 m wave spacing (project-retail-acquisition-lalo.py)'}
    elif objectives is not None:
        # Acquisition and Domination: the worker's own objective provider activates the forward points
        # (Structural; the Domination FSP bindings); the catalog only says that the row has its objective
        # runtime, after the census links and slots agree.
        if result['match_profile']['game_type'] not in (MODES['GameType128'], MODES['GameType256']):
            raise SystemExit('--objective-catalog is for Sabotage, Acquisition and Domination catalogs')
        slots = check_objectives(objectives, name)
        if objectives['source'].get('initial_load_scope') is not None:
            raise SystemExit('The spawn catalog needs the gameplay objective catalog, not the initial-load one')
        for link in links:
            if slots.get(link['objective_index']) != link['objective_token']:
                raise SystemExit(f"Forward objective {link['objective_index']} differs from the objective catalog")
        result['match_profile']['has_objectives'] = True
        source['objective_runtime_activation'] = {
            'objective_catalog_sha256': sha(objectives_raw),
            'binding_capture_sha256': objectives['source']['binding_capture_sha256']}
        source['pool_census']['forward_links_for_mode_projectors'] = len(links)
    elif links:
        source['pool_census']['forward_links_for_mode_projectors'] = len(links)
    result['source'] = json.dumps(source, sort_keys=True, separators=(',', ':')
                                  if result['match_profile']['game_type'] == MODES['GameType256'] else None)
    if len(result['source'].encode()) >= 8192:
        raise SystemExit('Runtime spawn provenance exceeds source field bound')
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source_sets.add_argument(parser)
    parser.add_argument('--disc', type=Path, required=True,
                        help="disc-layout directory with PS3_GAME/USRDIR/run/mag/ps3/levels (2.12: the set's clean level overlays)")
    parser.add_argument('--game-archive', type=Path, required=True,
                        help="the source set's game_archive (v1.0 game.psarc; 2.12 script overlay)")
    parser.add_argument('--pool-bindings', type=Path,
                        help='2.12 only: mag_v212_spawn_pool_bindings layer for this map (2.12 client slots)')
    parser.add_argument('--objective-catalog', type=Path,
                        help='2.12 with --pool-bindings: the pool-census objective catalog the forward spawns name')
    parser.add_argument('--authored-spawns', type=Path,
                        help='2.12 Sabotage with --pool-bindings: extract-retail-spawns.py output for the drop-zone poses')
    parser.add_argument('--map', required=True)
    parser.add_argument('--active', required=True, help='team/platoon/squad index for the local player')
    parser.add_argument('--attacking-faction', choices=tuple(FACTIONS),
                        help='Required opposing attacker for Sabotage, Acquisition and Domination; legacy Syr Darya defaults to Valor')
    parser.add_argument('--capacity', choices=CAPACITY_POLICIES, default='local64',
                        help='local64 (default): 32 per side, squads of 8. authored: the authored '
                             'Acquisition 128 / Domination 256 world, squads of 8')
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--check', action='store_true', help='Fail unless OUTPUT already matches')
    args = parser.parse_args()
    if args.output.resolve() == args.game_archive.resolve() or args.output.resolve().is_relative_to(args.disc.resolve()):
        raise SystemExit('Output must not replace original assets')
    if args.source_set != source_sets.V212 and (args.pool_bindings or args.objective_catalog or args.authored_spawns):
        raise SystemExit('--pool-bindings, --objective-catalog and --authored-spawns are 2.12 options')
    if args.pool_bindings is None and (args.objective_catalog or args.authored_spawns):
        raise SystemExit('--objective-catalog and --authored-spawns need --pool-bindings')
    catalog = build(args.disc, args.game_archive, args.map, *map(int, args.active.split('/')),
                    attacking_faction=args.attacking_faction, capacity=args.capacity,
                    source_set=args.source_set)
    if args.pool_bindings is not None:
        try:
            binding = v212_census.spawn_pool(args.pool_bindings.read_bytes(), args.map)
        except (KeyError, TypeError, ValueError) as error:
            raise SystemExit(f'Spawn pool layer: {error}') from error
        objectives_raw = args.objective_catalog.read_bytes() if args.objective_catalog else b''
        authored = None
        if args.authored_spawns:
            authored = json.loads(args.authored_spawns.read_bytes())
            if authored.get('source', {}).get('clv_sha256') != source_sets.level_clv(source_sets.V212, args.map):
                raise SystemExit('Authored spawn extraction is not this 2.12 level')
        catalog = bind_pool(catalog, binding, authored,
                            json.loads(objectives_raw) if objectives_raw else None, objectives_raw)
    text = json.dumps(catalog, indent=2) + '\n'
    if args.check:
        if args.output.read_text() != text:
            raise SystemExit('Catalog differs from reproduction')
    else:
        args.output.write_text(text)


if __name__ == '__main__':
    main()
