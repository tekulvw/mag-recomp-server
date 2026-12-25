"""SYNTHETIC checks of the 2.12 Acquisition objective, ground and configuration projectors.

Every map, token, pose and vehicle is invented. Real identities appear only as the pinned source-set
strings the tools compare against.
"""
import copy
import hashlib
import json
from pathlib import Path
import runpy
import sys
import unittest

from test_v212_vehicle_slots import numbering

TOOLS = Path(__file__).resolve().parents[1] / 'tools/extraction'
sys.path.insert(0, str(TOOLS))
import source_sets  # noqa: E402

V212 = source_sets.V212
GROUND = runpy.run_path(str(TOOLS / 'project-retail-v212-acquisition-ground.py'))
CONFIG = runpy.run_path(str(TOOLS / 'project-retail-v212-acquisition-config.py'))
OBJECTIVES = runpy.run_path(str(TOOLS / 'project-retail-v212-acquisition-objectives.py'))
ENGINE = source_sets.identity(V212, 'engine')
GAME = source_sets.identity(V212, 'game_archive')
MAP = 'invented_map'
TYPES = {3: 0x3000, 7: 0x7000, 9: 0x9000}
OLD_TRUCK = 0xabcd  # an authored token the engine resolves to 0x7000
# token, spawn type, family-39 slot; the numbering follows the slots: Escort 0, APC 1, trucks 2 and 3.
POINTS = [(0x101, 9, 1), (0x102, 3, 11), (0x103, 7, 40), (0x104, 7, 42)]


def raw(value):
    return json.dumps(value).encode()


def sha(value):
    return hashlib.sha256(value).hexdigest()


def variant(kind, faction):
    return {'type': kind, 'faction': faction, 'vehicle_type_token': f'0x{TYPES[kind]:08x}',
            'properties_member': f'{kind}-{faction}.zpr', 'properties_sha256': 'e' * 64, 'placement_y_offset': 1.0,
            'health_quarter_points': 100 * kind, 'passenger_seats': list(range(2, 10)), 'maximum_occupancy': 8,
            'destruction': {'DestroyDamageValue': 300, 'DestroyDamageFullRadius': 8, 'DestroyDamageHalfRadius': 7,
                            'DestroyedHulk': f'x/hulk_{kind}_{faction}.dae'}}


def fixture():
    """The five inputs of `ground_world` for an attacker of faction 0 on a map owned by faction 2."""
    names = GROUND['FACTIONS']
    points = []
    for index, (name, kind, _) in enumerate(POINTS):
        authored = OLD_TRUCK if name == 0x104 else TYPES[kind]
        points.append({'token': f'0x{name:08x}', 'spawn_type': kind, 'user_class': 0 if kind == 3 else 1, 'category': 0,
                       'team': 1 if kind == 7 else 0, 'authored_active': kind != 9, 'registered_type': 'X',
                       'vehicle_type_token': f'0x{authored:08x}', 'resolved_vehicle_type_token': f'0x{TYPES[kind]:08x}',
                       'source_transform': {'position_xyz': [10. * index, 5., 7.], 'rotation_xyzw': [0., 0., 0., 1.]}})
    sources = {'format': GROUND['SOURCES']['AUTHORED_FORMAT'], 'source_set': V212, 'game_archive_sha256': GAME,
               'registry_sha256': 'a' * 64,
               'maps': [{'map': MAP, 'level_archive_sha256': '1' * 64, 'level_clv_sha256': '2' * 64, 'points': points}],
               'variants': {f'{kind}:{names[f]}': variant(kind, f) for kind in TYPES for f in range(3)}}
    provenance = {'game_archive_sha256': GAME, 'level_archive_sha256': '1' * 64, 'level_clv_sha256': '2' * 64,
                  'pool_census': {'qualification': 'v212_pool_census', 'layer_sha256': 'c' * 64}}
    spawns = {'format': 'mag_spawn_catalog', 'source': json.dumps(provenance),
              'match_profile': {'game_type': 1, 'attacking_faction': 0},
              'maps': [{'name': MAP, 'owner_faction': 2, 'locations': [
                  {'index': slot, 'token': name, 'active': kind != 9,
                   'kind': 'vehicle_passenger' if kind == 3 else 'unsupported'} for name, kind, slot in POINTS]}]}
    apc = {'index': 1, 'spawn_point_index': 11, 'spawn_point_token': 0x102, 'vehicle_type_token': TYPES[3], 'faction': 0,
           'team': 0, 'modifier': 0, 'position': {'x': 10., 'y': 6., 'z': 7.}, 'rotation': [0., 0., 0., 1.],
           'health_quarter_points': 300, 'passenger_seats': [5], 'maximum_occupancy': 1, 'passenger_exit_candidates': [{}]}
    apcs = {'format': 'mag_ground_vehicles', 'schema_version': 1, 'vehicles': [apc],
            'source': {'native_elf_sha256': ENGINE, 'native_binding_sha256': 'c' * 64, 'index_basis': 'server_rule'},
            'passenger_spawns': [{'spawn_point_index': 11, 'spawn_point_token': 0x102, 'vehicle_index': 1}]}
    slots = numbering(MAP, [(name, kind, slot, OLD_TRUCK if name == 0x104 else TYPES[kind])
                            for name, kind, slot in POINTS])
    exits = {'rows': [{'map': MAP, 'spawn_token': '0x00000101', 'faction': 0, 'provenance': {'rule': 'invented'},
                       'qualification': 'neutral_static_ground_and_clearance',
                       'vehicle_world_position': [0., 6., 7.], 'rotation_xyzw': [0., 0., 0., 1.],
                       'candidates': [{'position_world': [2., 5., 7.], 'ranking_offset_model': [2., 0., 0.]}]}]}
    return [spawns, apcs, sources, slots, exits]


def world(parts):
    return GROUND['ground_world'](*map(raw, parts))


class GroundWorldTests(unittest.TestCase):
    def test_every_authored_point_becomes_one_vehicle_at_its_server_number(self):
        parts = fixture()
        result = world(parts)
        self.assertEqual([(v['index'], v['spawn_point_token'], v['faction'], v['initial_state'], v['vehicle_type_token'])
                          for v in result['vehicles']],
                         [(0, 0x101, 0, 0, TYPES[9]), (1, 0x102, 0, 2, TYPES[3]),
                          (2, 0x103, 2, 2, TYPES[7]), (3, 0x104, 2, 2, TYPES[7])])  # the old token is a Truck
        escort, _, truck, _ = result['vehicles']
        self.assertEqual((escort['position'], escort['passenger_seats'], escort['maximum_occupancy']),
                         ({'x': 0., 'y': 6., 'z': 7.}, list(range(2, 10)), 8))
        self.assertEqual(escort['passenger_exit_candidates'],
                         [{'ranking_offset': [2., 0., 0.], 'position_offset': [2., -1., 0.]}])
        self.assertNotIn('passenger_seats', truck)
        self.assertEqual(result['driver_seats'], [{'vehicle_index': 0, 'seat': 0, 'maximum_speed_mps': 25.}])
        self.assertEqual([(s['spawn_type'], s['team'], s['authored_active'], s['source_family'])
                          for s in result['vehicle_sources']],
                         [(9, 0, False, 35), (3, 0, True, 35), (7, 1, True, 35), (7, 1, True, 35)])
        source = result['source']
        self.assertEqual((source['spawn_catalog_sha256'], source['native_binding_sha256'], source['index_basis'],
                          source['creation_scope']),
                         (sha(raw(parts[0])), 'c' * 64, 'server_rule', 'native_vehicle_source_points'))

    def test_inputs_that_do_not_belong_together_are_refused(self):
        def changed(change):
            parts = fixture()
            change(*parts)
            return parts
        for change, message in (
                (lambda s, a, g, n, e: e['rows'].clear(), 'no qualified exits'),
                (lambda s, a, g, n, e: g['maps'][0]['points'][2].update(registered_type=None), '2.12 does not define'),
                (lambda s, a, g, n, e: g['maps'][0].update(level_clv_sha256='9' * 64), 'another level'),
                (lambda s, a, g, n, e: a['vehicles'][0].update(health_quarter_points=1), 'insertion catalog'),
                (lambda s, a, g, n, e: a['vehicles'].clear(), 'authored APC points'),
                (lambda s, a, g, n, e: a['source'].update(native_binding_sha256='d' * 64), 'census-bound row'),
                (lambda s, a, g, n, e: g['maps'][0]['points'].pop(), 'ground sources lack'),
                (lambda s, a, g, n, e: s['maps'][0]['locations'][0].update(active=True), 'differs from its role'),
                (lambda s, a, g, n, e: s['match_profile'].update(game_type=2), '2.12 Acquisition spawn catalog'),
                (lambda s, a, g, n, e: g.update(note=source_sets.identity(source_sets.V1, 'engine')), 'v1.0')):
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                world(changed(change))


class TurretBindingTests(unittest.TestCase):
    def rows(self):
        pairs = []
        for row in range(6):
            spawn = raw({'match_profile': {'game_type': 1, 'attacking_faction': row % 3}, 'maps': [{'name': f'map{row // 2}'}],
                         'row': row})
            ground = {'schema_version': 2, 'source': {'spawn_catalog_sha256': sha(spawn), 'source_set': V212},
                      'vehicles': [{'index': i, 'faction': row % 3} for i in range(3)],
                      'vehicle_sources': [{'vehicle_index': i, 'spawn_type': kind, 'spawn_point_index': 20 + i,
                                           'spawn_point_token': 100 + i, 'vehicle_type_token': TYPES[kind]}
                                          for i, kind in enumerate((9, 3, 7))]}
            pairs.append((spawn, raw(ground)))
        return pairs

    def variants(self, kind):
        schema = {3: 'mag_domination_apc_turrets_v1', 9: 'mag_acquisition_escort_turrets_v1'}[kind]
        return {'schema': schema, 'profiles': [], 'variants': [{}, {}, {}],
                'source': {'retail_elf_sha256': ENGINE, 'vehicle_type_token': TYPES[kind]}}

    def test_each_role_binds_its_own_vehicles_of_the_six_rows(self):
        pairs = self.rows()
        for kind, schema, index in ((3, 'mag_acquisition_apc_turrets_v1', 1), (9, 'mag_acquisition_escort_turrets_v1', 0)):
            rules = GROUND['turret_rules'](kind, raw(self.variants(kind)), pairs)
            self.assertEqual((rules['schema'], len(rules['profiles'])), (schema, 6))
            for profile in rules['profiles']:
                spawn, ground = next(pair for pair in pairs if sha(pair[0]) == profile['spawn_catalog_sha256'])
                self.assertEqual(profile['ground_catalog_sha256'], sha(ground))
                self.assertEqual([row['vehicle_index'] for row in profile['vehicles']], [index])

    def test_refusals(self):
        pairs = self.rows()
        bound = dict(self.variants(3), profiles=[{}])
        for kind, variants, rows, message in (
                (3, bound, pairs, 'unbound 2.12 gunner variants'), (9, self.variants(3), pairs, 'this vehicle role'),
                (3, self.variants(3), pairs[:5], 'six distinct'), (3, self.variants(3), pairs[:5] + pairs[:1], 'six distinct'),
                (3, dict(self.variants(3), source={'retail_elf_sha256': ENGINE, 'vehicle_type_token': 5}), pairs,
                 'another vehicle type')):
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                GROUND['turret_rules'](kind, raw(variants), rows)


class ConfigurationTests(unittest.TestCase):
    def test_rules_come_from_the_level_table_the_spawn_catalog_records(self):
        rules = {'StartingPointsTeam0': 1200, 'StartingPointsTeam1': 1000, 'SpawnIntervalTeam0': 20000,
                 'SpawnIntervalTeam1': 25000, 'MajorVictoryPercent': 50, 'EndGameDelay': 2000}
        source = {'sha256': 'a' * 64, 'rules_json_pointer': '/x'}
        spawns = {'source': json.dumps({'game_rules_source': source}),
                  'match_profile': {'maximum_points': [1200, 1000], 'spawn_wave_ms': [20000, 25000]}}
        self.assertEqual(CONFIG['rule_block'](rules, source, spawns),
                         ({'end_delay_ms': 2000, 'major_percent': 50, 'starting_points': [1200, 1000]}, [20000, 25000]))
        with self.assertRaisesRegex(ValueError, 'another rule table'):
            CONFIG['rule_block'](rules, dict(source, rules_json_pointer='/y'), spawns)
        with self.assertRaisesRegex(ValueError, 'differ from the spawn catalog'):
            CONFIG['rule_block'](dict(rules, SpawnIntervalTeam0=1), source, spawns)

    def test_damage_volume_is_lifted_by_its_half_height_and_turned_by_columns(self):
        fields = {'TranslateX': 1., 'TranslateY': 2., 'TranslateZ': 3., 'RotateX': 0., 'RotateY': 90., 'RotateZ': 0.,
                  'ScaleX': 2., 'ScaleY': 4., 'ScaleZ': 6.}
        table = {'preceding_token': 'box', 'fields': [{'name': k, 'value': v} for k, v in fields.items()]}
        basis = runpy.run_path(str(TOOLS / 'retail_map_helpers.py'))['euler_basis']
        engine = {'half_scale': 0.5, 'convex_radius': 0.05}
        classes = {'box': 'TriggerVolumeBoxProperties', 'other': 'SomethingElse'}
        volume = CONFIG['damage_volume'](7, {7: [table]}, classes, basis, engine)
        self.assertEqual((volume['half_extents'], volume['pose']['translation'], volume['radius'], volume['token']),
                         ([1., 2., 3.], [1., 4., 3.], 0.05, 7))
        axes = basis([0., 90., 0.])
        self.assertEqual(volume['pose']['rotation'], [[float(axes[c][r]) for c in range(3)] for r in range(3)])
        for tables in ([], [table, table], [dict(table, preceding_token='other')]):
            with self.assertRaisesRegex(ValueError, 'not one authored trigger volume box'):
                CONFIG['damage_volume'](7, {7: tables}, classes, basis, engine)

    def test_arrival_static_keeps_only_near_layer_nine_triangles(self):
        clv = source_sets.level_clv(V212, 'mag_voz_final')

        def slab(name, x, y, layer=9):
            return {'id': name, 'vertices_xyz': [[x, y, 0], [x + 1, y, 0], [x, y, 1], [90, y, 90], [91, y, 90], [90, y, 91]],
                    'triangles': [[0, 1, 2], [3, 4, 5]], 'collision': {'filter_info': layer}}
        document = {'format': 'mag_collision_world', 'metadata': {
            'map_name': 'mag_voz_final', 'build': 'retail-bcus98110-02.12', 'provenance': [f'CLV {clv}']},
            'instances': [slab('roof', 0, 5), slab('beside', 5, 5), slab('too high', 0, 7), slab('below', 0, -3),
                          slab('wrong layer', 0, 5, 11), slab('far', 50, 5)]}
        boxes = {1: {'axes': [[1, 0, 0], [0, 1, 0], [0, 0, 1]], 'centre': [0, 0, 0], 'half_extents': [1, 1, 1]}}
        result = CONFIG['arrival_static'](raw(document), 'mag_voz_final', boxes)
        self.assertEqual([(row['id'], len(row['triangles'])) for row in result['instances']], [('roof', 1), ('beside', 1)])
        self.assertEqual(result['metadata']['coverage'], 'provisional')
        document['metadata']['build'] = 'retail-bcus98110-01.00'
        with self.assertRaisesRegex(ValueError, 'not the 2.12 world'):
            CONFIG['arrival_static'](raw(document), 'mag_voz_final', boxes)

    def test_capabilities_take_the_hulk_of_the_dynamic_bodies_and_the_arrival_timer(self):
        ground = {'vehicles': [{'index': 1, 'faction': 0, 'vehicle_type_token': TYPES[9], 'spawn_point_token': 5},
                               {'index': 0, 'faction': 2, 'vehicle_type_token': TYPES[7], 'spawn_point_token': 6}],
                  'vehicle_sources': [{'vehicle_index': 1, 'spawn_type': 9}, {'vehicle_index': 0, 'spawn_type': 7}]}
        sources = {'variants': {'9:Valor': variant(9, 0), '7:SVER': variant(7, 2)}}
        bodies = {'runtime_bindings': {'vehicles': [
            {'vehicle_type_token': TYPES[9], 'faction': 0, 'hulk_template': 'hulk_9_0'},
            {'vehicle_type_token': TYPES[7], 'faction': 2, 'hulk_template': 'hulk_7_2'}]}}
        rows = CONFIG['capabilities'](ground, sources, bodies, {5: 12000})
        self.assertEqual([(r['vehicle_index'], r['capabilities']['hulk_template'],
                           r['capabilities']['delivered_inert_seconds']) for r in rows],
                         [(0, 'hulk_7_2', None), (1, 'hulk_9_0', 12.)])
        self.assertEqual(rows[0]['capabilities']['destruction'], {'damage': 300., 'full_radius': 8., 'half_radius': 7.})
        with self.assertRaisesRegex(ValueError, 'Escort and Arrival rosters'):
            CONFIG['capabilities'](ground, sources, bodies, {})
        wrong = copy.deepcopy(bodies)
        wrong['runtime_bindings']['vehicles'][0]['hulk_template'] = 'hulk_9_1'
        with self.assertRaisesRegex(ValueError, 'another hulk'):
            CONFIG['capabilities'](ground, sources, wrong, {5: 12000})


class HoldInteractionTests(unittest.TestCase):
    def test_authored_times_over_the_ordered_boxes(self):
        fields = {'OwnerTeam': 1, 'CanDeactivate': False, 'TimeToActivateMs': 3000, 'TimeToCompleteMs': 0,
                  'TimeToDeactivateMs': 3000, 'ActivationScoreValue': 0, 'DeactivationScoreValue': 0}
        definition = {'fields': {key: {'value': value} for key, value in fields.items()}}
        instance = {'fields': [{'name': 'Translate' + axis, 'value': 1.} for axis in 'XYZ']}
        volume = {'trigger_type_raw_hex': OBJECTIVES['CHARACTER_TRIGGERS'][0], 'box': {
            'centre': [1., 1., 1.], 'axes': [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]], 'half_extents': [3., 0., 4.]}}
        rule = OBJECTIVES['hold_interaction'](definition, instance, [volume])
        self.assertEqual((rule['activate_ms'], rule['complete_ms'], rule['deactivate_ms'], rule['can_deactivate'],
                          rule['owner_team'], rule['trigger_count'], rule['maximum_distance_m']),
                         (3000, 0, 3000, False, 1, 1, 5.))
        vehicle = dict(volume, trigger_type_raw_hex=CONFIG['VEHICLE_TRIGGER'])
        with self.assertRaisesRegex(ValueError, 'Unqualified hold trigger'):
            OBJECTIVES['hold_interaction'](definition, instance, [vehicle])
        definition['fields']['ActivationScoreValue']['value'] = 5
        with self.assertRaisesRegex(ValueError, 'direct score effects'):
            OBJECTIVES['hold_interaction'](definition, instance, [volume])


if __name__ == '__main__':
    unittest.main()
