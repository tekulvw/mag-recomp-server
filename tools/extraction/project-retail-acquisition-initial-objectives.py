#!/usr/bin/env python3
"""Project externally qualified initial client-objective bindings, never ordinals.

The evidence concerns fresh client entities AND freshly constructed NetObjects,
before MissionStart/wire/dynamic mutation. It is not post-script startup or live
occupancy. Hash/structure validation does not independently certify native code.

`--source-set` (required): retail-v1.0 reads the reviewed v1.0 initial binding proof
(`--bindings`). retail-v2.12 reads the 2.12 pool-census objective layer
(`--census-bindings`), the 2.12 retail maps catalog for the authored objectives
(`--authored-catalog`) and the map's 2.12 clean level overlay for the authored squad
objective lists (`--level-archive`); its catalog names the 2.12 engine and the census.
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
import v212_census  # noqa: E402

RETAIL_SHA = '0089f0d6d17e48533ce7ff8d943dddd03487b925e7b04a1a055bfb907568694c'
TRIGGER_CLASS = 'ObjectiveTriggerProperties'
INITIAL_SCOPE = 'pre_mission_start_before_dynamic_creation'


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def encode(value):
    return (json.dumps(value, indent=2, allow_nan=False)+'\n').encode()


def digest(value):
    require(isinstance(value, str) and re.fullmatch('[0-9a-f]{64}', value) is not None, 'Invalid SHA256')
    return value


def integer(value, maximum):
    require(type(value) is int and 0 <= value <= maximum, 'Invalid unsigned integer')
    return value


def token(value):
    if isinstance(value, str):
        require(re.fullmatch('0x[0-9a-fA-F]{1,8}', value) is not None, 'Invalid token')
        value = int(value, 16)
    require(integer(value, 0xffffffff) != 0, 'Null token')
    return value


def project(spawn_bytes, proof_bytes):
    require(len(spawn_bytes) <= 1_048_576 and len(proof_bytes) <= 4_194_304, 'Input exceeds bound')
    spawn, proof = json.loads(spawn_bytes), json.loads(proof_bytes)
    require(spawn['format'] == 'mag_spawn_catalog' and spawn['schema_version'] == 1
            and spawn['match_profile']['game_type'] == 1 and len(spawn['maps']) == 1, 'Require Acquisition spawns')
    require(proof['schema'] == 'mag_acquisition_objective_initial_client_bindings_v1'
            and proof['status'] == 'ORIGINAL_CLIENT_FACTORY_AND_INITIAL_SUCCESSFUL_LOAD_TOKEN_SLOT_NET12_MODEL_BOUND',
            'Unqualified client binding evidence')
    require(proof['source_model_binding_count'] == sum(len(m['objectives']) for m in proof['maps']),
            'Proof inventory count mismatch')
    name = spawn['maps'][0]['name']
    source = json.loads(spawn['source'])
    require(source['map'] == spawn['active']['map_name'] == name, 'Spawn map mismatch')
    maps = [m for m in proof['maps'] if m['map']['map'] == name]
    require(len(maps) == 1 and maps[0]['map']['mode_enum'] == 'GameType128', 'Require one Acquisition proof map')
    selected = maps[0]
    require(source['level_archive_sha256'] == digest(selected['source']['archive_sha256'])
            and source['level_clv_sha256'] == digest(selected['source']['clv_sha256']), 'Level hash mismatch')
    pool = selected['native_initial_client_pool']
    require(pool['array'] == 12 and pool['capacity'] == 128 and pool['initial_load_success_scope'] is True
            and pool['runtime_observed'] is False, 'Unqualified initial client pool')
    objects, by_token, slots = [], {}, set()
    for row in selected['objectives']:
        # Candidate ordinals and unresolved top-level runtime fields are never used.
        binding = row['native_initial_client_binding']
        name_token = token(row['name_token'])
        index = integer(binding['client_pool_slot'], 127)
        require(binding['entity_family'] == binding['network_type'] == 12
                and binding['network_index'] == index
                and token(binding['packed_client_entity_id']) == (0x0c800000 | index)
                and binding['source_model_only'] is True and binding['runtime_observed'] is False
                and type(binding['initial_network_state']) is int and binding['initial_network_state'] == 0,
                'Inconsistent client/network/state binding')
        require(name_token not in by_token and index not in slots, 'Duplicate objective binding')
        by_token[name_token] = index; slots.add(index)
        objects.append(dict(token=f'0x{name_token:08x}', object_index=index,
                            initial_state=binding['initial_network_state']))
    require(0 < len(objects) <= 128 and sorted(slots) == sorted(pool['expected_occupied_slots'])
            and len(pool['expected_occupied_slots']) == len(slots), 'Incomplete initial pool inventory')
    squads, addresses = [], set()
    require(len(selected['squads']) == 16, 'Require sixteen Acquisition squad lists')
    for squad in selected['squads']:
        team, platoon, slot = (integer(squad[k], maximum) for k, maximum in
                               [('team', 1), ('platoon_id', 1), ('squad', 3)])
        index = team*16 + platoon*4 + slot
        require(index == squad['squad_index'] and index not in addresses, 'Invalid squad address')
        addresses.add(index)
        entries = squad['ordered_source_entries']
        require(0 < len(entries) <= 128, 'Invalid squad objective list')
        authored = []
        for entry in entries:
            name_token = token(entry['objective_token'])
            require(name_token in by_token, 'Squad references an unbound objective')
            authored.append(dict(object_index=by_token[name_token], order=integer(entry['authored_order'], 0xffffffff)))
        # All qualified constructor states are inactive. Do not promote desired
        # state or authored Active into a current state/HUD target.
        squads.append(dict(team=team, squad_index=index, initial_objective_index=65535,
                           authored_objectives=authored))
    objects.sort(key=lambda row: row['object_index']); squads.sort(key=lambda row: row['squad_index'])
    return dict(format='mag_retail_objective_catalog', schema_version=1, application_id=20231, protocol=0x6cc,
        game_type=1, map_name=name, entity_family=12, network_type=12,
        source=dict(authored_catalog_sha256=digest(proof['catalog_sha256']),
                    binding_capture_sha256=sha(proof_bytes), startup_proof_sha256=sha(proof_bytes),
                    source_image_sha256=digest(proof['original_elf_sha256']['retail']),
                    capture_qualification='native_initial_load',
                    initial_load_scope='pre_mission_start_before_dynamic_creation'),
        objects=objects, squads=squads)


def level_squad_lists(level_raw, map_name):
    """Authored squad objective lists from the map's pinned 2.12 clean level overlay."""
    source_sets.check_level(source_sets.V212, map_name, level_raw)
    spawns = runpy.run_path(str(TOOLS / 'extract-retail-spawns.py'))
    archive = spawns['Psarc'](level_raw)
    member = f'/run/mag/ps3/levels/{map_name}/{map_name}.clv'
    clv = archive.extract(archive.names.index(member) + 1)
    require(sha(clv) == source_sets.level_clv(source_sets.V212, map_name), 'Level CLV is not the 2.12 source')
    return runpy.run_path(str(TOOLS / 'project-retail-sabotage-objectives.py'))['squad_objective_lists'](clv)


FAMILY_CLASS = 'objective'


def census_objects(census, authored, classes=None):
    """Bind authored objective tokens to their 2.12 census slots.

    `authored` maps every authored objective token (triggers excluded) to its authored class.
    Each must be bound or listed by the census as not created; `classes` optionally maps an
    authored class to the client class the census must report; a census that only names the family
    (`objective`: the client normaliser does not decode the class) leaves the authored class standing.
    Script-created census slots carry no authored identity and are not catalog objects.
    """
    bound = census['objects']
    unknown = sorted(set(bound) - set(authored))
    require(not unknown, 'Census binds objectives the authored catalog does not list: '
            + ', '.join(f'0x{t:08x}' for t in unknown))
    missing = sorted(set(authored) - set(bound) - census['unbound'])
    require(not missing, 'Authored objectives neither bound nor declared unbound by the census: '
            + ', '.join(f'0x{t:08x}' for t in missing))
    objects, by_token = [], {}
    for name, row in sorted(bound.items(), key=lambda item: item[1]['object_index']):
        require(classes is None or row['class'] in (FAMILY_CLASS, classes.get(authored[name])),
                f'Census class {row["class"]} differs from the authored class of 0x{name:08x}')
        startup = census['startup']
        if startup is not None:
            require(v212_census.inactive_at_load(startup, name),
                    f'0x{name:08x} is not inactive at level load')
        by_token[name] = row['object_index']
        objects.append(dict(token=f'0x{name:08x}', object_index=row['object_index'], initial_state=0))
    return objects, by_token


def census_squads(lists, by_token, unbound, count):
    """Authored squad objective lists in 2.12 slot numbers; an unbound target is refused."""
    require(len(lists) == count, f'Require {count} authored squad objective lists')
    squads = []
    for row in lists:
        entries = []
        for entry in row['entries']:
            name = token(entry['objective_token'])
            require(name in by_token, f'Squad {row["squad_index"]} lists objective 0x{name:08x}, '
                    + ('which the census says the client did not create' if name in unbound else 'which is not authored'))
            entries.append(dict(object_index=by_token[name], order=integer(entry['order'], 0xffffffff)))
        require(0 < len(entries) <= 128, 'Invalid squad objective list')
        squads.append(dict(team=row['team'], squad_index=row['squad_index'], initial_objective_index=65535,
                           authored_objectives=entries))
    return squads


def census_source(authored_sha, census):
    return dict(authored_catalog_sha256=authored_sha, binding_capture_sha256=census['sha256'],
                startup_proof_sha256=census['sha256'], source_image_sha256=census['source']['engine_sha256'],
                capture_qualification=v212_census.QUALIFICATION, initial_load_scope=INITIAL_SCOPE)


def project_v212(spawn_bytes, census_bytes, authored_bytes, level_bytes):
    """2.12: census slots for the authored objectives of the 2.12 retail maps catalog."""
    require(len(spawn_bytes) <= 1_048_576 and len(authored_bytes) <= 64 * 1024**2, 'Input exceeds bound')
    source_sets.check(source_sets.V212, 'retail_maps', authored_bytes)
    spawn, authored = json.loads(spawn_bytes), json.loads(authored_bytes)
    require(spawn['format'] == 'mag_spawn_catalog' and spawn['schema_version'] == 1
            and spawn['match_profile']['game_type'] == 1 and len(spawn['maps']) == 1, 'Require Acquisition spawns')
    name = spawn['maps'][0]['name']
    source = json.loads(spawn['source'])
    require(source['map'] == spawn['active']['map_name'] == name, 'Spawn map mismatch')
    require(source['game_archive_sha256'] == source_sets.identity(source_sets.V212, 'game_archive')
            and source['level_clv_sha256'] == source_sets.level_clv(source_sets.V212, name),
            'Spawn catalog is not from the 2.12 source set')
    maps = [row for row in authored['maps'] if row['map']['map'] == name]
    require(len(maps) == 1 and maps[0]['map']['mode_enum'] == 'GameType128'
            and maps[0]['source']['clv_sha256'] == source['level_clv_sha256'], 'Require one 2.12 Acquisition map')
    graph = maps[0]['objectives']
    definitions = {row['definition_token']: row['class_name'] for row in graph['definitions']}
    classes = {token(row['name_token']): definitions[row['definition_token']] for row in graph['instances']}
    eligible = {name_token: cls for name_token, cls in classes.items() if cls != TRIGGER_CLASS}
    census = v212_census.objective_slots(census_bytes, name)
    objects, by_token = census_objects(census, eligible)
    squads = census_squads(level_squad_lists(level_bytes, name), by_token, census['unbound'], 16)
    return dict(format='mag_retail_objective_catalog', schema_version=1, application_id=20231, protocol=0x6cc,
                game_type=1, map_name=name, entity_family=12, network_type=12,
                source=census_source(sha(authored_bytes), census), objects=objects, squads=squads)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source_sets.add_argument(parser)
    for name in ('spawn-catalog', 'native-elf', 'output'):
        parser.add_argument('--'+name, type=Path, required=True)
    parser.add_argument('--bindings', type=Path, help='v1.0: reviewed initial client binding proof')
    parser.add_argument('--census-bindings', type=Path, help='2.12: mag_v212_objective_slot_bindings layer')
    parser.add_argument('--authored-catalog', type=Path, help='2.12: the source set\'s retail_maps catalog')
    parser.add_argument('--level-archive', type=Path, help='2.12: the map\'s clean level overlay')
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    v212 = args.source_set == source_sets.V212
    evidence = [args.census_bindings, args.authored_catalog, args.level_archive] if v212 else [args.bindings]
    if not all(evidence) or (v212 and args.bindings) or (not v212 and any(
            (args.census_bindings, args.authored_catalog, args.level_archive))):
        parser.error('retail-v1.0 needs --bindings; retail-v2.12 needs --census-bindings, '
                     '--authored-catalog and --level-archive (and never --bindings)')
    require(args.output.resolve() not in {p.resolve() for p in (args.spawn_catalog, args.native_elf, *evidence)},
            'Output must not overwrite an input')
    try:
        elf_sha = sha(args.native_elf.read_bytes())
        if v212:
            source_sets.check(source_sets.V212, 'engine', args.native_elf.read_bytes())
            raw = encode(project_v212(args.spawn_catalog.read_bytes(), args.census_bindings.read_bytes(),
                                      args.authored_catalog.read_bytes(), args.level_archive.read_bytes()))
        else:
            require(elf_sha == RETAIL_SHA, 'Wrong original retail ELF')
            proof_bytes = args.bindings.read_bytes()
            require(json.loads(proof_bytes)['original_elf_sha256']['retail'] == elf_sha, 'Binding ELF mismatch')
            raw = encode(project(args.spawn_catalog.read_bytes(), proof_bytes))
        if args.check:
            require(args.output.read_bytes() == raw, 'Initial objectives differ from reproduction')
        else:
            args.output.write_bytes(raw)
    except (KeyError, TypeError, ValueError) as error:
        parser.exit(1, str(error)+'\n')


if __name__ == '__main__':
    main()
