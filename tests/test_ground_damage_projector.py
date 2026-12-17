"""Synthetic checks of tools/extraction/project-retail-ground-damage.py (no game files)."""
import runpy
import unittest
from pathlib import Path

TOOL = runpy.run_path(str(Path(__file__).resolve().parents[1] / 'tools/extraction/project-retail-ground-damage.py'))
SCRIPTS = '/run/mag/ps3/scripts/'


def variant(name, cls='VehicleClass_Wheeled'):
    return {'VehicleData': {'ModifierLevel': '0', 'Class': cls, 'PropertiesFileName': name}}


def trees(area_count=11, armor_type=2):
    registry = {'VehicleTable': {'Vehicle_Types': {
        'Vehicle_Type0': {'VehicleTypeData': {
            'Type': 'Invented', **{key: {'Vehicle_Data': {'Vehicle_Data0': variant(f'inv_{key}.zpr')}}
                                   for key in ('Faction_Green', 'Faction_Black', 'Faction_Red')}}},
        # One faction only: not a mode vehicle.
        'Vehicle_Type1': {'VehicleTypeData': {
            'Type': 'Lonely', 'Faction_Red': {'Vehicle_Data': {'Vehicle_Data0': variant('lonely.zpr')}}}},
        # Not wheeled.
        'Vehicle_Type2': {'VehicleTypeData': {
            'Type': 'Flyer', **{key: {'Vehicle_Data': {'Vehicle_Data0': variant('fly.zpr', 'VehicleClass_Helo')}}
                                for key in ('Faction_Green', 'Faction_Black', 'Faction_Red')}}},
    }}}
    armor = {'ArmorTypeInfoList': {'ArmorTypes': {
        f'ArmorTypeInfo{i}': {'ArmorTypeInfo': {'rating': 10 * i, 'prevention': 1.0, 'm_coverage': [0.5] * 4}}
        for i in range(3)}}}
    areas = {'VehicleCollisionData': {'damageModel': 'x', 'CollisionBodyMapping': {
        f'CollisionBodyInfo{i}': {'CollisionBodyInfo': {'armorArea': i % 4, 'hitpointArea': 0,
                                                        'hitpointMult': 1 + i / 10}}
        for i in range(area_count)}}}
    members = {SCRIPTS + 'vehicles.zpr': registry, SCRIPTS + 'vehicle_damagemodel.lua': armor,
               SCRIPTS + 'vehicle_collision_info.lua': areas}
    for faction, hp in (('Faction_Green', 150), ('Faction_Black', 175), ('Faction_Red', 200)):
        members[SCRIPTS + f'vehicle/inv_{faction}.zpr'] = {'GroundVehicleProperties': {'DamageProperties': {
            'MaxHitpoints': hp, 'DamageCriticalHealthLossRate': 3, 'ArmorType': armor_type}}}
    return members


class GroundDamageTest(unittest.TestCase):
    def run_project(self, members, friendly=0.5):
        return TOOL['project'](lambda name: b'', lambda name: members[name], friendly)

    def test_authored_rows_are_kept_without_padding(self):
        policy = self.run_project(trees(11))
        self.assertEqual(len(policy['areas']), 11)
        self.assertEqual(policy['areas'][10], {'armor_area': 2, 'multiplier': 2.0})
        self.assertEqual(policy['friendly_fire_multiplier'], 0.5)
        token = TOOL['type_token']('Invented')
        self.assertEqual([(p['vehicle_type_token'], p['faction'], p['max_health']) for p in policy['profiles']],
                         [(token, 0, 150), (token, 1, 175), (token, 2, 200)])
        # ArmorType is 1-based into the authored armor table.
        self.assertEqual(policy['profiles'][0]['armor'], {'coverage': [0.5] * 4, 'prevention': 1.0, 'rating': 10})

    def test_sixteen_authored_rows_stay_sixteen(self):
        self.assertEqual(len(self.run_project(trees(16))['areas']), 16)

    def test_invalid_inputs_are_refused(self):
        with self.assertRaises(ValueError):
            self.run_project(trees(armor_type=9))
        members = trees()
        members[SCRIPTS + 'vehicle_collision_info.lua']['VehicleCollisionData']['CollisionBodyMapping'] = {
            'CollisionBodyInfo1': {'CollisionBodyInfo': {'armorArea': 0, 'hitpointMult': 1}}}
        with self.assertRaises(ValueError):
            self.run_project(members)
        with self.assertRaises(ValueError):
            self.run_project(trees(), friendly=2.0)

    def test_crossed_archive_names_its_build(self):
        with self.assertRaisesRegex(ValueError, 'game_archive'):
            TOOL['render']('retail-v2.12', b'not an archive', 'mag_canal_final', 'domination')


if __name__ == '__main__':
    unittest.main()
