#!/usr/bin/env python3
"""Project proved initial client/Sim trigger vector indices and authored boxes.

`--source-set` (required): retail-v1.0 reads the v1.0 trigger binding proof
(`--bindings`). retail-v2.12 reads the trigger order each objective has in the 2.12
pool-census objective layer (`--census-bindings`; it must be the census's own order,
a census `trigger_index_basis`, never authored order), against the 2.12 Domination
metadata and a 2.12 census-bound objective catalog.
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

COMMON = runpy.run_path(str(TOOLS / 'project-retail-acquisition-initial-objectives.py'))
RETAIL_SHA = COMMON['RETAIL_SHA']
require, sha, encode, integer, token = (
    COMMON[name] for name in ('require', 'sha', 'encode', 'integer', 'token')
)
MAPS = {'mag_baku_final': 95, 'mag_canal_final': 108, 'mag_unalaska_final': 96}
STATUS = 'ORIGINAL_RETAIL_CLIENT_AND_SIM_INITIAL_TRIGGER_VECTOR_ORDER_BOUND'


# Trigger orders the client census gives: a decoded trigger array (primary), the raw-body handle scan
# (fallback) or the draft census form. Authored order is never accepted.
CENSUS_TRIGGER_BASES = ('census_decoded_array', 'census_handle_scan', 'census')

def unique(rows, index):
    result = {index(row): row for row in rows}
    require(len(result) == len(rows), 'Duplicate source row identity')
    return result


def project(metadata_raw, trigger_raw, objective_raw):
    require(len(metadata_raw) <= 32 * 1024**2 and len(trigger_raw) <= 8 * 1024**2
            and len(objective_raw) <= 1_048_576, 'Input exceeds bound')
    metadata, proof, catalog = map(json.loads, (metadata_raw, trigger_raw, objective_raw))
    require(metadata['format'] == 'mag_retail_domination_map_metadata'
            and metadata['schema_version'] == 1 and metadata['mode_enum'] == 'GameType256'
            and catalog['format'] == 'mag_retail_objective_catalog' and catalog['schema_version'] == 1
            and catalog['game_type'] == 2 and catalog['entity_family'] == catalog['network_type'] == 12,
            'Wrong Domination source types')
    source = catalog['source']
    require(proof['schema'] == 'mag_domination_initial_trigger_bindings_v1'
            and proof['status'] == STATUS
            and proof['original_elf_sha256']['retail'] == source['source_image_sha256'] == RETAIL_SHA
            and proof['authored_metadata_sha256'] == source['authored_catalog_sha256'] == sha(metadata_raw)
            and proof['objective_binding_sha256'] == source['binding_capture_sha256']
            and source['capture_qualification'] == 'native_initial_load'
            and source['initial_load_scope'] == 'pre_mission_start_before_dynamic_creation',
            'Unqualified trigger or objective bindings')
    authored_maps = unique(metadata['maps'], lambda row: row['map']['map'])
    bound_maps = unique(proof['maps'], lambda row: row['map']['map'])
    name = catalog['map_name']
    require(set(authored_maps) == set(bound_maps) == MAPS.keys() and name in MAPS,
            'Incomplete original Domination proof maps')
    authored, qualified = authored_maps[name], bound_maps[name]
    require(authored['map'] == qualified['map'] and authored['source'] == qualified['source'],
            'Map/level source mismatch')
    volumes = unique([trigger for objective in authored['objective_trigger_volumes']
                      for trigger in objective['triggers']], lambda row: token(row['trigger_token']))
    bindings = unique(qualified['triggers'], lambda row: token(row['trigger_token']))
    objectives = unique(catalog['objects'], lambda row: token(row['token']))
    require(len(volumes) == MAPS[name] and volumes.keys() == bindings.keys(), 'Incomplete trigger inventory')
    indices = set()
    output = []
    for trigger_token, volume in volumes.items():
        row = bindings[trigger_token]
        objective_token = token(row['objective_token'])
        object_index = integer(row['objective_initial_client_network_index'], 127)
        index = integer(row['client_trigger_index'], 254)
        require(row['authored_volume'] == volume and objective_token == token(volume['objective_token'])
                and objectives[objective_token]['object_index'] == object_index,
                'Trigger volume/objective source mismatch')
        require(row['sim_trigger_index'] == index and row['family56_level_object_slot'] is None
                and (object_index, index) not in indices, 'Conflicting native trigger vector index')
        indices.add((object_index, index))
        output.append(dict(object_index=object_index, trigger_index=index, authored_volume=volume))
    indexed = sorted(output, key=lambda row: (row['object_index'], row['trigger_index']))
    seen = {}
    for row in indexed:
        count = seen.get(row['object_index'], 0)
        require(row['trigger_index'] == count, 'Incomplete per-objective trigger vector')
        seen[row['object_index']] = count + 1
    return dict(
        format='mag_domination_trigger_catalog_v1', schema_version=1, map_name=name,
        source=dict(metadata_sha256=sha(metadata_raw), objective_catalog_sha256=sha(objective_raw),
                    trigger_binding_sha256=sha(trigger_raw), native_elf_sha256=RETAIL_SHA,
                    scope='successful_initial_client_and_sim_level_loaded_registration'),
        triggers=indexed,
    )


def project_v212(metadata_raw, census_raw, objective_raw):
    """2.12: each objective's trigger vector is the order the census recorded for it."""
    require(len(metadata_raw) <= 32 * 1024**2 and len(objective_raw) <= 1_048_576, 'Input exceeds bound')
    metadata, catalog = map(json.loads, (metadata_raw, objective_raw))
    require(metadata['format'] == 'mag_retail_domination_map_metadata' and metadata['schema_version'] == 1
            and metadata['mode_enum'] == 'GameType256' and metadata.get('source_set') == source_sets.V212
            and catalog['format'] == 'mag_retail_objective_catalog' and catalog['schema_version'] == 1
            and catalog['game_type'] == 2 and catalog['entity_family'] == catalog['network_type'] == 12,
            'Wrong 2.12 Domination source types')
    source = catalog['source']
    name = catalog['map_name']
    census = v212_census.objective_slots(census_raw, name)
    require(census['layer'].get('trigger_index_basis') in CENSUS_TRIGGER_BASES,
            'Census layer does not carry the client trigger order (trigger_index_basis is not a census basis)')
    require(source['source_image_sha256'] == census['source']['engine_sha256']
            and source['authored_catalog_sha256'] == sha(metadata_raw)
            and source['binding_capture_sha256'] == census['sha256']
            and source['capture_qualification'] == v212_census.QUALIFICATION,
            'Objective catalog is not bound by this census layer')
    authored = [row for row in metadata['maps'] if row['map']['map'] == name]
    require(len(authored) == 1, 'Map missing from the 2.12 metadata')
    volumes = unique([trigger for objective in authored[0]['objective_trigger_volumes']
                      for trigger in objective['triggers']], lambda row: token(row['trigger_token']))
    objectives = unique(catalog['objects'], lambda row: token(row['token']))
    # A trigger may sit in more than one objective's array on 2.12 (a demolition pair sharing one
    # trigger): each holder gets its own (objective, index) row with the same authored volume. Every
    # holder but the authored owner must name it in its shared_triggers.
    ordered = {}
    for objective, row in census['objects'].items():
        for position, trigger in enumerate(row['triggers']):
            ordered.setdefault(trigger, []).append((objective, position, row['shared_triggers'].get(trigger)))
    require(set(ordered) <= set(volumes), 'Census orders triggers the metadata does not author')
    output = []
    for trigger_token, volume in volumes.items():
        objective_token = token(volume['objective_token'])
        if objective_token in census['unbound']:
            require(trigger_token not in ordered, 'A trigger of an uncreated objective has an index')
            continue
        require(trigger_token in ordered, f'Authored trigger 0x{trigger_token:08x} has no census index')
        holders = ordered[trigger_token]
        require(objective_token in objectives
                and [holder for holder, _, shared in holders if shared is None] == [objective_token]
                and all(shared in (None, objective_token) for _, _, shared in holders),
                'Trigger volume/objective source mismatch')
        for holder, index, _ in holders:
            require(holder in objectives, 'Trigger volume/objective source mismatch')
            output.append(dict(object_index=objectives[holder]['object_index'], trigger_index=index,
                               authored_volume=volume))
    return dict(
        format='mag_domination_trigger_catalog_v1', schema_version=1, map_name=name,
        source=dict(metadata_sha256=sha(metadata_raw), objective_catalog_sha256=sha(objective_raw),
                    trigger_binding_sha256=census['sha256'], native_elf_sha256=census['source']['engine_sha256'],
                    scope='v212_pool_census_level_loaded_trigger_order'),
        triggers=sorted(output, key=lambda row: (row['object_index'], row['trigger_index'])),
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source_sets.add_argument(parser)
    for name in ('metadata', 'objective-catalog', 'native-elf', 'output'):
        parser.add_argument('--' + name, required=True, type=Path)
    parser.add_argument('--bindings', type=Path, help='v1.0: initial trigger binding proof')
    parser.add_argument('--census-bindings', type=Path, help='2.12: mag_v212_objective_slot_bindings layer')
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    v212 = args.source_set == source_sets.V212
    evidence = args.census_bindings if v212 else args.bindings
    if evidence is None or (args.bindings if v212 else args.census_bindings) is not None:
        parser.error('retail-v1.0 reads --bindings; retail-v2.12 reads --census-bindings')
    try:
        output = args.output.resolve()
        require(not output.is_relative_to(TOOLS.parents[1]) and output not in {
            path.resolve() for path in (args.metadata, evidence, args.objective_catalog, args.native_elf)
        }, 'Output must be outside the source checkout and inputs')
        if v212:
            source_sets.check(source_sets.V212, 'engine', args.native_elf.read_bytes())
            raw = encode(project_v212(args.metadata.read_bytes(), evidence.read_bytes(),
                                      args.objective_catalog.read_bytes()))
        else:
            require(sha(args.native_elf.read_bytes()) == RETAIL_SHA, 'Wrong original retail ELF')
            raw = encode(project(args.metadata.read_bytes(), evidence.read_bytes(),
                                 args.objective_catalog.read_bytes()))
        if args.check:
            require(args.output.read_bytes() == raw, 'Trigger sidecar differs from reproduction')
        else:
            with output.open('xb') as file:
                file.write(raw)
    except (KeyError, OSError, ValueError, TypeError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')


if __name__ == '__main__':
    main()
