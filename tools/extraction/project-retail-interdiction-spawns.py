#!/usr/bin/env python3
"""Project private Interdiction infantry spawns from qualified initial bindings.

Requires an explicit authored-basic-alternates policy and opposing faction.
Preserves APC identities as unsupported entries; it does not implement APC
insertion or establish final terrain-snapped heights or native runtime parity.

`--source-set` is required and must be retail-v2.12: Interdiction is a 2.12 DLC mode, and
the projector's engine and level pins are that set's identities.
"""
import argparse
import json
import math
from pathlib import Path
import runpy
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import source_sets  # noqa: E402


TOOLS = Path(__file__).resolve().parent
COMMON = runpy.run_path(str(TOOLS / 'project-retail-interdiction.py'))
FACING = runpy.run_path(str(TOOLS / 'add-spawn-facing.py'))
require, sha, encode = (COMMON[key] for key in ('require', 'sha', 'encode'))
integer, digest, token = (COMMON[key] for key in ('integer', 'digest', 'token'))
protect_output, write_output = (COMMON[key] for key in ('protect_output', 'write_output'))
WITNESSES = {'spawn_family', 'spawn_allocation', 'initial_load_order'}
FACTIONS = {'Valor': 0, 'Raven': 1, 'SVER': 2}
OWNERS = {f'mag_interdiction_{name.lower()}_final': name for name in FACTIONS}
SQUADS = {'Alpha': 0, 'Bravo': 1, 'Charlie': 2, 'Delta': 3}
POLICY = 'authored-basic-alternates'


def vector(value):
    require(isinstance(value, list) and len(value) == 3
            and all(type(v) in (int, float) and math.isfinite(v) for v in value),
            'Invalid finite spawn vector')
    return value


def per_team(value, minimum, maximum):
    require(isinstance(value, list) and len(value) == 2, 'Expected two team values')
    return [integer(v, minimum, maximum) for v in value]


def project_spawns(metadata_raw, bindings_raw, native_sha, *, infantry_policy,
                   attacking_faction, active=(0, 0, 0)):
    require(len(metadata_raw) <= 4 * 1024**2 and len(bindings_raw) <= 1024**2,
            'Spawn preparation input exceeds bound')
    metadata, proof = map(json.loads, (metadata_raw, bindings_raw))
    require(infantry_policy == POLICY, 'Explicit authored-basic-alternates infantry policy required')
    require(metadata['format'] == 'mag_interdiction_authored_map'
            and type(metadata['schema_version']) is int and metadata['schema_version'] == 1
            and type(metadata['application_id']) is int and metadata['application_id'] == 20231,
            'Unsupported authored metadata')
    name, source = metadata['map_name'], metadata['source']
    COMMON['qualified_receipt'](bindings_raw, name, 'spawns')
    require(name in COMMON['MAPS'] and source == {
        'level_archive_sha256': COMMON['MAPS'][name]['archive'],
        'clv_sha256': COMMON['MAPS'][name]['clv'],
        'settings_sha256': COMMON['SETTINGS_SHA256'],
        'control_script_sha256': COMMON['CONTROL_SHA256']}, 'Foreign authored source identity')
    require(proof['format'] == 'mag_interdiction_spawn_initial_bindings'
            and type(proof['schema_version']) is int and proof['schema_version'] == 1
            and native_sha == proof['native_elf_sha256'] == COMMON['NATIVE_SHA256']
            and proof['metadata_sha256'] == sha(metadata_raw) and proof['map_name'] == name
            and proof['source'] == source and proof['pool'] == {'object_type': 39, 'capacity': 128}
            and proof['qualification'] == 'static_initial_load' and proof['runtime_observed'] is False,
            'Unqualified or foreign native spawn binding receipt')
    COMMON['witness_shape'](proof['witnesses'], WITNESSES)
    mode = metadata['authored_mode']
    owner = mode['owner_faction']
    require(owner == OWNERS[name] and attacking_faction in FACTIONS
            and attacking_faction != owner, 'Explicit opposing faction and matching map owner required')
    maximum = integer(mode['maximum_players'], 128, 128)
    integer(mode['minimum_players'], 0, maximum)
    waves = per_team(mode['spawn_wave_ms'], 1, 120000)
    delays = per_team(mode['initial_spawn_delay_ms'], 1, 120000)
    require(per_team(mode['points_lost_per_death'], 0, 32767) == [0, 0],
            'Unsupported Interdiction death ticket cost')
    friendly = mode['friendly_fire_multiplier']
    require(type(friendly) in (int, float) and math.isfinite(friendly) and friendly >= 0,
            'Invalid authored friendly-fire multiplier')
    points = per_team(metadata['rules']['starting_points'], 1, 32767)
    require(isinstance(active, (tuple, list)) and len(active) == 3, 'Expected team/platoon/squad selection')
    selected_team, selected_platoon, selected_squad = [integer(v, 0, limit)
                                                     for v, limit in zip(active, (1, 1, 3))]
    active_index = selected_team * 16 + selected_platoon * 4 + selected_squad
    authored, bound = metadata['spawns'], proof['spawns']
    require(isinstance(authored, list) and len(authored) == 32
            and isinstance(bound, list) and len(bound) == 32, 'Require complete 32-spawn inventory')
    rows = COMMON['unique'](authored, 'name_token')
    bindings = COMMON['unique'](bound, 'token')
    require(rows.keys() == bindings.keys(), 'Native spawn inventory differs from authored tokens')
    pool_slots = [integer(b['pool_slot'], 0, 127) for b in bound]
    spawn_indices = [integer(b['spawn_point_index'], 0, 31) for b in bound]
    require(len(set(pool_slots)) == 32 and set(spawn_indices) == set(range(32)),
            'Duplicate or incomplete native spawn indices')
    locations, groups, snap_indices = [], {}, []
    for ordinal, point in enumerate(authored):
        key = token(point['name_token'])
        require(key == point['name_token'], 'Noncanonical authored spawn token')
        binding = bindings[key]
        require(point['catalog_id'] == f'{name}:{ordinal:03d}'
                and point['authored_object_id'] == 0xffffffff and point['active'] is True
                and binding['definition_sha256'] == digest(point['definition_evidence']['source_sha256'])
                and binding['instance_sha256'] == digest(point['instance_evidence']['source_sha256']),
                'Authored spawn identity or native source binding mismatch')
        # SpawnPoint::index and the family-39 object-pool slot are separate
        # proven fields. Only the receipt's explicit SpawnPoint index is used
        # in the runtime spawn catalog; source order is not an index proof.
        index = binding['spawn_point_index']
        position, rotation = vector(point['position_xyz']), vector(point['rotation_xyz'])
        require(all(abs(v) < 2048 for v in position) and position[0] >= 0 and position[2] >= 0,
                'Authored position exceeds runtime spawn bounds')
        require(vector(point['scale_xyz']) == [1, 1, 1]
                and type(point['snap_to_terrain']) is bool, 'Unsupported spawn scale or terrain-snap flag')
        if point['snap_to_terrain']:
            snap_indices.append(index)
        links = point['squad_links']
        require(isinstance(links, list) and len(links) == 1, 'Expected one structured squad reference per spawn')
        link = links[0]
        team = integer(link['team'], 0, 1)
        platoon = integer(link['platoon_id'], 0, 1)
        require(link['squad'] in SQUADS, 'Unsupported authored squad')
        squad = SQUADS[link['squad']]
        slot = integer(link['slot'], 0, 1)
        require(type(point['team']) is int and point['team'] == team
                and point['faction'] == (None if team == 0 else owner)
                and token(link['point_token']) == key and type(point['user_class']) is int
                and point['user_class'] == 0, 'Spawn squad side or point reference mismatch')
        require(type(point['spawn_type']) is int and type(point['category']) is int
                and point['category'] == slot
                and (point['spawn_type'], point['spawn_type_name']) ==
                ((3, 'SpawnPointAPC') if slot == 0 else (0, 'SpawnPointBasic')),
                'Expected authored APC insertion and Basic alternate pair')
        address = team * 16 + platoon * 4 + squad
        choices = groups.setdefault(address, {})
        require(slot not in choices, 'Duplicate authored squad spawn slot')
        choices[slot] = index
        locations.append(dict(index=index, token=int(key, 16),
                              kind='unsupported' if slot == 0 else 'alternate', active=True,
                              position=dict(zip(('x', 'y', 'z'), position)),
                              yaw=FACING['packed_yaw'](rotation)))
    expected = set(range(8)) | set(range(16, 24))
    require(groups.keys() == expected and all(set(v) == {0, 1} for v in groups.values()),
            'Require all sixteen sparse authored squad pairs')
    squads = [dict(index=index, team=index // 16, platoon=index % 16 // 4, squad=index % 4,
                   faction=None if index < 16 else FACTIONS[owner],
                   available=[groups[index][1]], default_spawn=groups[index][1])
              for index in sorted(groups)]
    selected = next(s for s in squads if s['index'] == active_index)
    provenance = dict(source, metadata_sha256=sha(metadata_raw), native_elf_sha256=native_sha,
                      native_bindings_sha256=sha(bindings_raw), infantry_policy=infantry_policy,
                      native_qualification='static_initial_load', native_runtime_observed=False,
                      final_spawn_heights_qualified=False,
                      position_policy='Authored XYZ retained without terrain snapping',
                      snap_to_terrain_indices=sorted(snap_indices),
                      index_policy='Explicit receipt SpawnPoint index; distinct family-39 pool slot',
                      omissions=['APC insertion, vehicles, seats, turrets and full native match acceptance',
                                 'Final terrain-snapped heights and collision/navigation qualification'])
    source_text = encode(provenance).decode().rstrip('\n')
    require(len(source_text.encode()) <= 8192, 'Spawn provenance exceeds runtime bound')
    return {
        'format': 'mag_spawn_catalog', 'schema_version': 1, 'source': source_text,
        'match_profile': dict(game_type=5, attacking_faction=FACTIONS[attacking_faction],
                              auto_assign_teams=True, team_capacity=maximum // 2, squad_capacity=8,
                              maximum_points=points, spawn_wave_ms=waves,
                              initial_spawn_delay_ms=delays, has_bunkers=False, has_objectives=False),
        'active': dict(map_name=name, squad_index=active_index,
                       default_spawn=selected['default_spawn'], available=selected['available']),
        'maps': [dict(name=name, owner_faction=FACTIONS[owner], spawn_count=32,
                      runtime_indices_verified=True,
                      runtime_indices_basis='static_initial_load SpawnPoint index receipt ' + sha(bindings_raw),
                      locations=locations, squads=squads)]}


def parse_active(value):
    try:
        parts = tuple(int(v) for v in value.split('/'))
    except ValueError as error:
        raise argparse.ArgumentTypeError('Expected team/platoon/squad integers') from error
    if len(parts) != 3:
        raise argparse.ArgumentTypeError('Expected team/platoon/squad integers')
    return parts


def check_pins():
    """The projector's 2.12 pins are the 2.12 source set's identities."""
    require(COMMON['NATIVE_SHA256'] == source_sets.identity(source_sets.V212, 'engine')
            and all(row['archive'] == source_sets.identity(source_sets.V212, 'dlc_' + name[4:-6])
                    for name, row in COMMON['MAPS'].items()), 'Interdiction pins differ from the 2.12 source set')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source_sets.add_argument(parser)
    for field in ('metadata', 'bindings', 'native-elf', 'output'):
        parser.add_argument('--' + field, type=Path, required=True)
    parser.add_argument('--infantry-policy', choices=(POLICY,), required=True)
    parser.add_argument('--attacking-faction', choices=tuple(FACTIONS), required=True)
    parser.add_argument('--active', type=parse_active, default=(0, 0, 0), help='team/platoon/squad (default 0/0/0)')
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    if args.source_set != source_sets.V212:
        parser.error('Interdiction is a 2.12 DLC mode: use --source-set retail-v2.12')
    try:
        check_pins()
        inputs = [args.metadata, args.bindings, args.native_elf]
        protect_output(args.output, inputs)
        metadata_raw = COMMON['read_bounded'](args.metadata, 4 * 1024**2)
        bindings_raw = COMMON['read_bounded'](args.bindings, 1024**2)
        native_sha = COMMON['verify_native'](args.native_elf, json.loads(bindings_raw),
                                              required_witnesses=WITNESSES)
        result = project_spawns(metadata_raw, bindings_raw, native_sha,
                                infantry_policy=args.infantry_policy,
                                attacking_faction=args.attacking_faction, active=args.active)
        payload = encode(result)
        write_output(args.output, payload, inputs, check=args.check)
        print(json.dumps(dict(map_name=result['active']['map_name'], sha256=sha(payload),
                              infantry_policy=args.infantry_policy, native_runtime_acceptance=False)))
    except (KeyError, TypeError, OSError, ValueError, OverflowError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')


if __name__ == '__main__':
    main()
