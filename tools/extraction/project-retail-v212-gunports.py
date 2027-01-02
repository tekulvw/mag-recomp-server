#!/usr/bin/env python3
"""Add the three 2.12 APC ports to matched external turret and combat rules."""
import argparse
import math
from pathlib import Path
import runpy

APC = runpy.run_path(str(Path(__file__).with_name('project-retail-apc-turrets.py')))
COMMON = APC['COMMON']
require, sha, encode, parse = (APC[key] for key in ('require', 'sha', 'encode', 'parse'))


def port_seats(props):
    seats = props['Seats']
    require(seats['MaxOccupancy'] == 16, 'wrong APC capacity')
    result = []
    for index in range(2, 5):
        row = seats['SeatPropertiesList'][index]['SeatProperties']
        offset = row['SeatPosOffset']
        require(row['SeatType'] == 'TurretOperatorSeat' and row.get('SeatCount', 1) == 1
                and row['Name'] == f'gunport_0{index - 1}' and row['TurretIndex'] == 1
                and row['occupantIsVisible'] is False and len(offset) == 3 and any(offset)
                and all(type(x) in (int, float) and math.isfinite(x) for x in offset),
                'unsupported APC gunport')
        result.append(dict(seat_index=index, seat_node=row['Name'], turret_index=row['TurretIndex'],
                           occupant_visible=row['occupantIsVisible'], local_position_xyz=offset))
    return result


def project(game, items, armory, rules_raw, combat_raw):
    APC['source_sets'].check(APC['V212'], 'game_archive', game)
    archive = APC['NATIVE']['Psarc'](game)

    def read(name):
        return COMMON['archive_member'](archive, name)

    catalog, ids, _ = COMMON['require_armory_binding'](items, armory, read)
    rules, combat = parse(rules_raw), parse(combat_raw)
    source, provenance = rules['source'], combat['provenance']
    require(rules['schema'] in {f'mag_{mode}_apc_turrets_v1' for mode in
                                ('acquisition', 'domination', 'interdiction')}
            and 'gunports' not in rules and 'apc_gunports' not in provenance
            and source['vehicle_type_token'] == APC['APC_TYPE']
            and source['retail_elf_sha256'] == provenance['engine_sha256'] == APC['V212_ENGINE']
            and source['retail_main_sha256'] == APC['V212_MAIN']
            and source['retail_archive_sha256'] == provenance['source_archive_sha256'] == sha(game)
            and source['item_catalog_sha256'] == provenance['catalog_sha256'] == sha(items)
            and provenance['source_set'] == APC['V212'] and provenance['armory_sha256'] == sha(armory),
            'expected unmodified 2.12 APC and combat bindings')
    # Keep the existing model-derived roof poses. The port positions are
    # literal offsets in the property members themselves.
    registry = APC['literal_tree'](read(APC['MAP']['VEHICLES_MEMBER']), 'vehicles.zpr')
    types = registry['VehicleTable']['Vehicle_Types']
    apc, = [r['VehicleTypeData'] for r in types.values() if r['VehicleTypeData']['Type'] == 'APC']
    guns, weapons, proof = [], {}, []
    for faction, colour in enumerate(('Green', 'Black', 'Red')):
        rows = apc['Faction_' + colour]['Vehicle_Data']
        variant, = [r['VehicleData'] for r in rows.values() if str(r['VehicleData']['ModifierLevel']) == '0']
        require(variant['Class'] == 'VehicleClass_Wheeled', 'wrong APC class')
        member = '/run/mag/ps3/scripts/vehicle/' + variant['PropertiesFileName']
        raw = read(member)
        props = APC['literal_tree'](raw, member)['GroundVehicleProperties']
        seats = APC['physical_seats'](props)
        require(len(seats) == 16 and seats[0]['type'] == 'VehicleOperatorSeat'
                and seats[1]['turret'] == 0 and all(s['type'] == 'PassengerSeat' for s in seats[5:]),
                'wrong APC layout')
        roof, port = APC['turret_weapons'](props)
        main = APC['weapon_binding'](catalog, ids, faction, roof['Weapon1'])
        current, = [row for row in rules['variants'] if row['faction'] == faction]
        require(main['wire_id'] == current['primary_item_id'] and not port.get('Weapon2'),
                'unexpected APC equipment')
        weapon = APC['weapon_binding'](catalog, ids, faction, port['Weapon1'])
        weapons[weapon['name']] = 'ground_apc_primary'
        guns.append(dict(faction=faction, maximum_occupancy=props['Seats']['MaxOccupancy'],
                         primary_item_id=weapon['wire_id'], seats=port_seats(props)))
        proof.append(dict(faction=faction, properties_member=member, properties_sha256=sha(raw),
                          primary_item_id=weapon['wire_id'], turret_index=1))
    bullets = COMMON['COMBAT']['Tables'](catalog, ids).bullets([], weapons)
    require(len(bullets) == 3 and not bullets.keys() & combat['bullets'].keys(), 'duplicate APC gun')
    rules['gunports'] = guns
    combat['bullets'].update(bullets)
    provenance['selection']['ground_apc_bullets'].extend(weapons)
    provenance['apc_gunports'] = proof
    provenance['gunport_projector_sha256'] = sha(Path(__file__).read_bytes())
    combat['limitations'].append('APC gunport primaries use the second turret definition. '
                                 'The first-turret selection applies to roof guns only.')
    return encode(rules), encode(combat)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    inputs = ('game-archive', 'item-catalog', 'armory', 'apc-turrets', 'combat')
    for name in (*inputs, 'output', 'combat-output'):
        parser.add_argument('--' + name, type=Path, required=True)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    paths = [getattr(args, name.replace('-', '_')) for name in inputs]
    try:
        rules, combat = project(*(p.read_bytes() for p in paths))
        COMMON['write_outputs'](paths, [(args.output, rules), (args.combat_output, combat)], check=args.check)
    except (OSError, KeyError, TypeError, IndexError, ValueError) as error:
        parser.error(str(error))


if __name__ == '__main__':
    main()
