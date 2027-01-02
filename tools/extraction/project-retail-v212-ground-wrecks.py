#!/usr/bin/env python3
"""Add authored ground wreck fades to one existing 2.12 lifecycle document.

Use Interdiction ground rules, the Domination lifecycle or Acquisition gameplay
with its ground catalog. Keep the existing damage binding and verify it against
the same properties member as the two fades. Never infer timing from FX duration.
"""
import argparse
from copy import deepcopy
import json
import math
from pathlib import Path
import runpy

bodies = runpy.run_path(str(Path(__file__).with_name('project-retail-dynamic-bodies.py')))
sets = bodies['source_sets']
require = sets.require
ENGINE = sets.identity(sets.V212, 'engine')


def fades(props):
    result = {}
    for field, name in [('fx_seconds', 'DestroyFXFadeOutTime'), ('hulk_seconds', 'DestroyedHulkFadeOutTime')]:
        value = props.get(name)
        require(type(value) in (int, float, str), f'Missing or invalid {name}')
        seconds = float(value)
        require(math.isfinite(seconds) and 0 <= seconds * 1000 < 2**31 - 1000, f'Invalid {name}')
        result[field] = seconds
    return result


def variants(raw):
    sets.check(sets.V212, 'game_archive', raw)
    game = bodies['Psarc'](raw)
    result = {}
    for row in bodies['authored'](game)['variants']:
        key = row['vehicle_type_token'], row['faction_index']
        require(key not in result, 'Repeated 2.12 vehicle variant')
        kind = {'APC': 3, 'Truck': 7, 'Escort': 9}[row['type_name']]
        member = row['properties_source']['member']
        data, _ = bodies['member'](game, member)
        damage = bodies['parse_script'](data, member)['GroundVehicleProperties']['DamageProperties']
        result[key] = dict(kind=kind, hulk=row['hulk_template'], fades=fades(damage),
                           blast=dict(damage=float(damage['DestroyDamageValue']),
                                      half_radius=float(damage['DestroyDamageHalfRadius']),
                                      full_radius=float(damage['DestroyDamageFullRadius'])))
    return result


def project(document, registry, ground=None):
    output = deepcopy(document)
    if output.get('format') == 'mag_acquisition_gameplay':
        require(ground and ground['source']['native_elf_sha256'] == ENGINE and
                ground['source']['spawn_catalog_sha256'] == output['source']['spawn_catalog_sha256'],
                'Require matching 2.12 Acquisition ground catalog')
        rows = output['ground_capabilities']
        vehicles = {v['index']: v for v in ground['vehicles']}
        kinds = {v['vehicle_index']: v['spawn_type'] for v in ground['vehicle_sources']}
        require(len(vehicles) == len(ground['vehicles']) == len(ground['vehicle_sources']) == len(rows)
                and set(vehicles) == set(kinds) == {r['vehicle_index'] for r in rows},
                'Incomplete Acquisition vehicle coverage')
    else:
        require(ground is None and output.get('schema') in
                ('mag_interdiction_ground_v1', 'mag_domination_ground_lifecycle_v1')
                and output['native_elf_sha256'] == ENGINE, 'Require 2.12 ground rules')
        rows = output['vehicles']
    count = 0
    for row in rows:
        vehicle = vehicles[row['vehicle_index']] if ground else row
        variant = registry.get((vehicle['vehicle_type_token'], vehicle['faction']))
        require(variant is not None, 'Unknown 2.12 vehicle variant')
        if ground:
            require(variant['kind'] == kinds[row['vehicle_index']], 'Ground spawn type mismatch')
            if variant['kind'] == 9:
                continue
        caps = row['capabilities']
        require(variant['kind'] in (3, 7) and caps['hulk_template'] == variant['hulk']
                and caps['destruction'] == variant['blast'], 'Ground hulk or blast mismatch')
        require(caps.setdefault('wreck_fades', variant['fades']) == variant['fades'], 'Ground fades mismatch')
        count += 1
    require(count, 'No respawning ground vehicles')
    return output


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--source-set', required=True, choices=[sets.V212])
    parser.add_argument('--game-archive', type=Path, required=True)
    parser.add_argument('--input', type=Path, required=True)
    parser.add_argument('--ground-vehicles', type=Path, help='Acquisition only')
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    ground = json.loads(args.ground_vehicles.read_bytes()) if args.ground_vehicles else None
    result = project(json.loads(args.input.read_bytes()), variants(args.game_archive.read_bytes()), ground)
    with args.output.open('x', encoding='utf-8') as stream:
        json.dump(result, stream, indent=2, allow_nan=False)
        stream.write('\n')


if __name__ == '__main__':
    main()
