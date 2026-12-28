import runpy
import unittest
from pathlib import Path

TOOLS = Path(__file__).resolve().parents[1] / 'tools' / 'extraction'
projector = runpy.run_path(str(TOOLS / 'project-retail-active-ability-effects.py'))


def catalog(properties, rows, groups=2):
    factions = ('FactionTypeBlack', 'FactionTypeRed', 'FactionTypeGreen')
    return {
        'Delay_ms': 123,
        'PropsList': {
            f'{properties}{index}': {
                properties: {'Faction': faction, **rows(index)},
            }
            for index, faction in enumerate(factions * groups)
        },
    }


def cluster_properties(index):
    return {
        'NumExplosions': 3 + index,
        'TimeBetweenExplosions_ms': 24,
        'DamageDelay_ms': 5,
        'Damage': 43,
        'Radius': 17,
        'FullDamageRadius': 6,
        'FullDamageScale': 0,
        'HalfDamageRadius': 3,
        'HalfDamageScale': 0,
    }


def sensor_properties(index):
    return {
        'Duration_ms': 81 + index,
        'AttackerRadius': 12,
        'DefenderRadius': 14,
        'DetectionSpeedThreshold': 1.25,
    }


def guided_properties(index):
    return {'DamageDelay_ms': 3 + index, 'EffectiveRadius': 21 + index}


def bomblet_properties(index):
    return {
        'BombletDamage': 13 + index,
        'BombletFullDamageRadius': 6,
        'BombletFullDamageScale': 0.15,
        'BombletHalfDamageRadius': 2,
        'BombletHalfDamageScale': 0.6,
        'TimeBetweenBomblets_ms': 11 + index,
    }


def gas_properties(index):
    return {
        **bomblet_properties(index),
        'Duration_ms': 31 + index,
        'NumBomblets': 5,
        'GasDamagePerSecond': 23,
        'GasFullDamageRadius': 20,
        'GasHalfDamageRadius': 20,
        'GasFullDamageScale': 1,
        'GasHalfDamageScale': 0.75,
    }


def strafe_properties(index):
    return {
        **bomblet_properties(index),
        'DamageDelay_ms': 2 + index,
        'StrafeDuration_ms': 25,
        'StrafeLength': 100,
        'DeviationRadius': 7,
    }


def tables():
    return {
        'cluster': catalog('ClusterBombProps', cluster_properties),
        'sensor': catalog('AbilitySensorProps', sensor_properties),
        'precision_strike': catalog('PrecisionStrikeProps', lambda _: {}, groups=1),
        'guided_artillery': catalog('GuidedArtilleryProps', guided_properties),
        'gas_bombardment': catalog('GasBombardmentProps', gas_properties),
        'strafing_run': catalog('StrafingRunProps', strafe_properties),
    }


def v212_tables():
    def once(properties, rows):
        return catalog(properties, rows, groups=1)
    return {
        'cluster': once('ClusterBombProps', cluster_properties),
        'mortar_barrage': once('MortarBarrageProps', lambda index: {**cluster_properties(index), 'Damage': 61}),
        'precision_strike': once('PrecisionStrikeProps', lambda _: {}),
        'sensor': once('AbilitySensorProps', lambda index: {**sensor_properties(index), 'DetectionDuration': 6}),
        'recon_uav': once('AbilityReconUAVProps',
                          lambda index: {**sensor_properties(index), 'DetectionDuration': 7}),
        'gas_bombardment': once('GasBombardmentProps', lambda index: {**gas_properties(index), 'DamageDelay_ms': 9}),
        'strafing_run': once('StrafingRunProps', strafe_properties),
        'guided_artillery': once('GuidedArtilleryProps', guided_properties),
    }


class V212EffectProjectionTests(unittest.TestCase):
    def test_projects_eight_tables_by_faction_without_a_side(self):
        rows = projector['project_v212_tables'](v212_tables())
        self.assertEqual(len(rows), 24)
        self.assertTrue(all(row.keys() == {'faction', 'rules'} for row in rows))
        chosen = {(row['faction'], ability): rules for row in rows for ability, rules in row['rules'].items()}
        self.assertEqual(chosen['red', 'mortar_barrage']['damage'], 61)
        self.assertEqual(chosen['red', 'mortar_barrage']['count'], 4)
        self.assertEqual(chosen['green', 'sensor']['detection_seconds'], 6)
        self.assertEqual(chosen['green', 'recon_uav'], {
            'delay_ms': 123, 'duration_ms': 83, 'radius': 12, 'speed_threshold': 1.25, 'detection_seconds': 7})
        self.assertEqual(chosen['black', 'gas_bombardment']['damage_delay_ms'], 9)

    def test_rejects_v1_row_groups_and_missing_212_fields(self):
        supplied = v212_tables()
        supplied['cluster'] = catalog('ClusterBombProps', cluster_properties)
        with self.assertRaisesRegex(ValueError, 'cluster properties rows'):
            projector['project_v212_tables'](supplied)
        supplied = v212_tables()
        supplied['gas_bombardment'] = catalog('GasBombardmentProps', gas_properties, groups=1)
        with self.assertRaisesRegex(ValueError, 'gas damage delay'):
            projector['project_v212_tables'](supplied)
        supplied = v212_tables()
        del supplied['recon_uav']['PropsList']['AbilityReconUAVProps1']['AbilityReconUAVProps']['DetectionDuration']
        with self.assertRaises(KeyError):
            projector['project_v212_tables'](supplied)


class EffectProjectionTests(unittest.TestCase):
    def test_preserves_authored_side_groups_and_named_faction_not_list_index(self):
        rows = projector['project_tables'](tables())
        self.assertEqual(len(rows), 33)
        keys = {(row['side'], row['faction'], next(iter(row['rules']))) for row in rows}
        self.assertEqual(len(keys), 33)
        self.assertEqual(len({name for _, name, _, _, _ in projector['TABLES']}), 6)
        self.assertEqual({(side, faction) for side, faction, ability in keys
                          if ability == 'precision_strike'},
                         {('attacker', faction) for faction in ('black', 'green', 'red')})
        selected = next(row['rules']['cluster'] for row in rows if
                        row['side'] == 'defender' and row['faction'] == 'red'
                        and 'cluster' in row['rules'])
        self.assertEqual(selected['count'], 7)
        self.assertEqual(selected['delay_ms'], 123)
        self.assertEqual(selected['scatter_radius'], 17)
        self.assertEqual(selected['inner_radius'], 3)
        self.assertEqual(selected['outer_radius'], 6)

    def test_rejects_missing_duplicate_or_invalid_authored_rows(self):
        supplied = tables()
        cluster = supplied['cluster']
        row = cluster['PropsList']['ClusterBombProps1']['ClusterBombProps']
        row['Faction'] = 'FactionTypeBlack'
        with self.assertRaisesRegex(ValueError, 'repeated'):
            projector['project_tables'](supplied)
        row['Faction'] = 'FactionTypeRed'
        row['Damage'] = True
        with self.assertRaisesRegex(ValueError, 'Damage'):
            projector['project_tables'](supplied)
        del cluster['PropsList']['ClusterBombProps1']
        with self.assertRaisesRegex(ValueError, 'rows'):
            projector['project_tables'](supplied)

    def test_projects_platoon_values_without_conflating_sides_or_damage_channels(self):
        rows = projector['project_tables'](tables())
        chosen = {(row['side'], row['faction'], ability): rules
                  for row in rows for ability, rules in row['rules'].items()}
        gas = chosen['defender', 'red', 'gas_bombardment']
        self.assertEqual(gas['damage_delay_ms'], 0)
        self.assertEqual(gas['duration_ms'], 35)
        self.assertEqual(gas['bomblet_damage'], 17)
        self.assertEqual(gas['bomblet']['inner_radius'], 2)
        self.assertEqual(gas['gas']['outer_radius'], gas['gas']['inner_radius'])
        self.assertNotEqual(chosen['attacker', 'red', 'gas_bombardment']['interval_ms'],
                            gas['interval_ms'])
        self.assertEqual(chosen['defender', 'red', 'guided_artillery']['effective_radius'], 25)
        self.assertEqual(chosen['attacker', 'red', 'strafing_run']['damage_delay_ms'], 3)
        self.assertEqual(chosen['attacker', 'red', 'precision_strike'], {'delay_ms': 123})

    def test_rejects_extra_precision_rows_and_invalid_platoon_falloff(self):
        supplied = tables()
        supplied['precision_strike'] = catalog('PrecisionStrikeProps', lambda _: {})
        with self.assertRaisesRegex(ValueError, 'precision_strike properties rows'):
            projector['project_tables'](supplied)
        supplied = tables()
        row = supplied['gas_bombardment']['PropsList']['GasBombardmentProps2']['GasBombardmentProps']
        row['BombletFullDamageScale'] = float('nan')
        with self.assertRaisesRegex(ValueError, 'BombletFullDamageScale'):
            projector['project_tables'](supplied)
