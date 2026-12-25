"""SYNTHETIC contracts for the 2.12 ground-vehicle exits (project-retail-v212-ground-exits.py) and the
witness-checked hospital placement rule (project-retail-v212-hospital-placer.py --native-witnesses).

Every engine constant, box, model, world and archive here is invented; the 2.12 source-set
identities are repinned to these bytes locally. No original resources are used.
"""
import copy
import hashlib
import importlib.util
import json
from pathlib import Path
import runpy
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
TOOLS = ROOT / 'tools/extraction'
sys.path.insert(0, str(TOOLS))
sys.path.insert(0, str(ROOT / 'tests'))
import source_sets  # noqa: E402
from test_combat_source_sets import archive_bytes  # noqa: E402

SPEC = importlib.util.spec_from_file_location('v212_ground_exits', TOOLS / 'project-retail-v212-ground-exits.py')
EXITS = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(EXITS)
APC = runpy.run_path(str(TOOLS / 'project-retail-apc-insertion.py'))
V212 = source_sets.V212
MAP = 'mag_voz_final'
CLV = 'c' * 64
CHARACTER = '''CharacterProperties = { Capsule = { fCapsule_StandKeepDistance = "0.05",
  fCapsule_StandHalfheight = "0.5", fCapsule_StandRadius = "0.4", fCapsule_StandCenter = "0.9" } }'''
# Invented constants with the engine's shape (vectors carry their value in the first lane).
CANDIDATES = {'code': {}, 'bounds_tolerance': 0.25, 'lateral_margin': 1.0, 'longitudinal_margin_vector': [1.0, 0, 0, 0],
              'longitudinal_extra_vector': [0.5, 0, 0, 0], 'longitudinal_half': 0.5, 'longitudinal_minimum_step': 1.0,
              'longitudinal_minimum_rear_step': -1.0, 'longitudinal_last_index': 2, 'moving_threshold': 0.5,
              'centre_margin_vector': [1.0, 1.0, 1.0, 1.0]}
TEST = {'code': {}, 'line_of_sight_code': {}, 'ray_start': 2.0, 'vertical_threshold': 2.0,
        'ray_length_vector': [40.0, 0, 0, 0], 'feet_offset': 0.125, 'clearance_query_offset': 0.5,
        'sight_retest_height': 1.0, 'sight_radius': 0.25, 'ground_class_first': -1, 'ground_class_span': 1,
        'helo_class': 7}
DISPATCH = {'emplacement_class': 6, 'helo_class': 7, 'ground_class_first': -1, 'ground_class_span': 1,
            'fallback_lift_vector': [4.0, 0, 0, 0], 'dismount_occupant_code': {}, 'dismount_codec': {}}
CLASSES = {'wheeled': 1, 'tracked': 2, 'defensive_emplacement': 6}
PLACER_HEIGHT = {'placement_offset_field': 40, 'initial_offset_read': 40, 'respawn_offset_read': 40,
                 'respawn_operational_state': 2, 'get_spawn_data': {}}
PLACER_TRANSFORM = {'snap_to_terrain_field': 12, 'instance_degrees_to_radians': 0.0174533, 'transform_math': {},
                    'set_transform_dispatch': {}}


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def witnesses(**overrides):
    sections = {'w4exit_ground_candidates': CANDIDATES, 'w4exit_exit_test': TEST, 'w4exit_dismount_dispatch': DISPATCH,
                'w4exit_vehicle_classes': CLASSES, 'w4placer_height_offset': PLACER_HEIGHT,
                'w4placer_transform': PLACER_TRANSFORM, **overrides}
    return json.dumps({'format': 'mag_retail_native_witnesses', 'schema_version': 1, 'source_set': V212,
                       'retail_elf_sha256': source_sets.identity(V212, 'engine'),
                       'sections': {name: {'status': 'complete', 'values': values, 'unmapped': [], 'changed_from_v1': [],
                                           'places': {}} for name, values in sections.items()}}).encode()


def world(wall_x=None):
    """A floor at y = 0 over the play area, optionally a tall wall across x = wall_x."""
    vertices = [[50, 0.0, 50], [150, 0.0, 50], [150, 0.0, 150], [50, 0.0, 150]]
    triangles = [[0, 1, 2], [0, 2, 3]]
    if wall_x is not None:
        vertices += [[wall_x, -1, 80], [wall_x, 10, 80], [wall_x, 10, 120], [wall_x, -1, 120]]
        triangles += [[4, 5, 6], [4, 6, 7]]
    return json.dumps({'format': 'mag_collision_world', 'schema_version': 1, 'coordinate_space': 'world',
                       'metadata': {'map_name': MAP, 'build': EXITS.PLACER.BUILD,
                                    'provenance': ['Original CLV SHA256 ' + CLV]},
                       'instances': [{'id': 'floor', 'vertices_xyz': vertices, 'triangles': triangles}]}).encode()


def sources(rotation_xyzw=(0.0, 0.0, 0.0, 1.0), degrees=(0.0, 0.0, 0.0)):
    variant = {'type': 3, 'registered_type': 'APC', 'faction': 1, 'vehicle_type_token': '0x00000a0c',
               'properties_member': '/run/mag/ps3/scripts/vehicle/invented_apc.zpr', 'properties_sha256': 'e' * 64,
               'physics_file': 'invented/apc.hsx', 'placement_y_offset': 1.0}
    point = {'token': '0x00000101', 'spawn_type': 3, 'registered_type': 'APC', 'team': 0, 'authored_active': True,
             'snap_to_terrain': True, 'user_class': 0, 'category': 0, 'vehicle_type_token': '0x00000a0c',
             'squad_links': [], 'source_transform': {'position_xyz': [100.0, 0.0, 100.0],
                                                     'rotation_euler_degrees': list(degrees),
                                                     'rotation_xyzw': list(rotation_xyzw)}}
    return json.dumps({'format': 'mag_v212_ground_vehicle_sources', 'schema_version': 1, 'source_set': V212,
                       'game_archive_sha256': source_sets.identity(V212, 'game_archive'),
                       'main_archive_sha256': source_sets.identity(V212, 'main_archive'),
                       'variants': {'3:Raven': variant},
                       'maps': [{'map': MAP, 'level_clv_sha256': CLV, 'points': [point]}]}).encode()


def bounds(sources_raw):
    box = {'kind': 'ground', 'spawn_type': 3, 'faction': 1, 'vehicle_type_token': '0x00000a0c',
           'physics_file': 'invented/apc.hsx', 'member': '/run/mag/ps3/global_resources/invented.zrb',
           'packfile_sha256': 'f' * 64, 'cached_shape_center_xyz': [0.0, 1.0, 0.0],
           'cached_shape_half_extents_xyz': [0.75, 1.0, 1.75]}
    return json.dumps({'format': 'mag_v212_vehicle_chassis_bounds', 'schema_version': 1, 'source_set': V212,
                       'sources': {'retail_main_sha256': source_sets.identity(V212, 'main_archive'),
                                   'retail_elf_sha256': source_sets.identity(V212, 'engine'),
                                   'ground_sources_sha256': sha(sources_raw)},
                       'variants': [box]}).encode()


class GroundExitTests(unittest.TestCase):
    def setUp(self):
        self.saved = copy.deepcopy(source_sets.SOURCE_SETS)
        self.saved_clvs = copy.deepcopy(source_sets.LEVEL_CLVS)
        source_sets.LEVEL_CLVS[V212][MAP] = CLV
        self.game = archive_bytes({'/run/mag/ps3/scripts/character.zpr': CHARACTER.encode()})
        source_sets.SOURCE_SETS[V212]['roles']['game_archive']['sha256'] = sha(self.game)

    def tearDown(self):
        source_sets.SOURCE_SETS.clear()
        source_sets.SOURCE_SETS.update(self.saved)
        source_sets.LEVEL_CLVS.clear()
        source_sets.LEVEL_CLVS.update(self.saved_clvs)

    def run_projector(self, wall_x=None, witnesses_raw=None, **source_args):
        raw = sources(**source_args)
        rule, exits = EXITS.project(witnesses_raw or witnesses(), raw, bounds(raw), self.game, {MAP: world(wall_x)})
        return json.loads(rule), json.loads(exits)

    def test_candidates_follow_the_engine_search_order(self):
        k, _, _ = EXITS.engine_constants(witnesses())
        self.assertEqual(k['ground_classes'], [1, 2])
        model = EXITS.model_candidates([0.0, 1.0, 0.0], [0.75, 1.0, 1.75], k)
        # Box x: +-(0.75 + 0.25) -> lateral 2.0; box z: +-2.0 -> reach 3.5, step -1.75.
        self.assertEqual((model['lateral'], model['step']), (2.0, -1.75))
        self.assertEqual((model['centre_beyond_rear'], model['centre_beyond_front']), (-3.0, 3.0))
        order = [(c['search'], c['multiple'], c['side'], c['local_xyz'][0], c['local_xyz'][2], c['repeat_of_earlier'])
                 for c in model['candidates']]
        self.assertEqual(order, [
            ('first', 0, 'right', 2.0, 0.0, False), ('first', 0, 'left', -2.0, 0.0, False),
            ('first', 1, 'right', 2.0, -1.75, False), ('first', 1, 'left', -2.0, -1.75, False),
            ('first', 2, 'right', 2.0, -3.5, False), ('first', 2, 'left', -2.0, -3.5, False),
            ('first', 2, 'centre', 0.0, -3.5, False),
            ('reversed', 0, 'right', 2.0, 0.0, True), ('reversed', 0, 'left', -2.0, 0.0, True),
            ('reversed', 1, 'right', 2.0, 1.75, False), ('reversed', 1, 'left', -2.0, 1.75, False),
            ('reversed', 2, 'right', 2.0, 3.5, False), ('reversed', 2, 'left', -2.0, 3.5, False),
            ('reversed', 2, 'centre', 0.0, 3.5, False)])
        tiny = EXITS.model_candidates([0.0, 0.0, 0.0], [0.1, 0.1, 0.1], k)
        self.assertEqual(tiny['step'], -1.0)  # at least one metre

    def test_first_passing_candidate_in_engine_order_and_apc_insertion_accepts_the_row(self):
        _, open_exits = self.run_projector()
        row, = open_exits['rows']
        self.assertEqual(row['candidates'][0]['native_index'], 0)
        self.assertEqual(row['vehicle_world_position'], [100.0, 1.0, 100.0])
        self.assertEqual([round(v, 6) for v in row['candidates'][0]['position_world']], [102.0, 0.125, 100.0])
        self.assertEqual(row['qualification'], EXITS.QUALIFICATION)
        self.assertTrue(row['placement_checks']['authored_snap_to_terrain'])
        self.assertEqual(row['placement_checks']['authored_floor_gap_m'], 0.0)
        accepted = APC['exit_policy'](row, MAP, 0x101, 1, [100.0, 1.0, 100.0], [0.0, 0.0, 0.0, 1.0])
        self.assertEqual(accepted[0]['ranking_offset'], [2.0, 0.0, 0.0])
        self.assertEqual([round(v, 4) for v in accepted[0]['position_offset']], [2.0, -0.875, 0.0])
        # A wall just right of the vehicle blocks every right-hand sight sweep; the left one passes first.
        _, walled = self.run_projector(wall_x=101.5)
        row, = walled['rows']
        self.assertEqual(row['candidates'][0]['side'], 'left')
        self.assertEqual(row['candidates'][0]['native_index'], 1)
        self.assertIn('sight sweep from the vehicle origin is blocked', {r['reason'] for r in row['rejected']})

    def test_rule_records_engine_and_chosen_parts(self):
        rule, exits = self.run_projector()
        self.assertTrue(rule['engine_verified'])
        self.assertFalse(rule['rules_we_chose']['engine_verified'])
        self.assertEqual(rule['rules_we_chose']['character_shape']['radius'], 0.4)
        self.assertTrue(rule['placement']['height_offset']['engine_verified'])
        self.assertFalse(rule['placement']['rotation']['engine_verified'])
        self.assertFalse(exits['engine_verified'])
        self.assertEqual(rule['models']['3:Raven']['placement_y_offset'], 1.0)

    def test_reverse_euler_order_is_measured(self):
        _, exits = self.run_projector(degrees=(10.0, 30.0, 0.0),
                                      rotation_xyzw=EXITS.euler_quaternion((10.0, 30.0, 0.0), (2, 1, 0)))
        self.assertGreater(exits['rows'][0]['placement_checks']['reverse_euler_order_displacement_m'], 0.05)
        _, level = self.run_projector()
        self.assertEqual(level['placement_checks']['reverse_euler_order_displacement_max_m'], 0.0)

    def test_incomplete_or_foreign_inputs_are_refused(self):
        raw = json.loads(witnesses())
        raw['sections']['w4exit_exit_test']['status'] = 'incomplete'
        raw['sections']['w4exit_exit_test']['unmapped'] = ['ray_start']
        with self.assertRaisesRegex(ValueError, 'No confident 2.12 counterpart for w4exit_exit_test'):
            self.run_projector(witnesses_raw=json.dumps(raw).encode())
        with self.assertRaisesRegex(ValueError, 'wheeled class is not routed'):
            self.run_projector(witnesses_raw=witnesses(w4exit_vehicle_classes=dict(CLASSES, wheeled=4)))
        raw_sources = sources()
        with self.assertRaisesRegex(ValueError, 'measured for different ground sources'):
            EXITS.project(witnesses(), raw_sources, bounds(raw_sources + b' '), self.game, {MAP: world()})
        with self.assertRaisesRegex(ValueError, 'not the 2.12 mag_voz_final world'):
            EXITS.project(witnesses(), raw_sources, bounds(raw_sources), self.game,
                          {MAP: world().replace(CLV.encode(), b'd' * 64)})

    def test_bind_domination_wraps_the_rows_of_one_census_bound_map(self):
        _, exits = self.run_projector()
        exits_raw = json.dumps(exits).encode()
        transform = {'position_xyz': [100.0, 0.0, 100.0], 'rotation_xyzw': [0.0, 0.0, 0.0, 1.0]}
        ground = {'format': 'mag_domination_ground_sources_v1', 'source_set': V212,
                  'native_elf_sha256': source_sets.identity(V212, 'engine'),
                  'maps': [{'map': MAP, 'rows': [{'spawn_point_token': '0x00000101', 'spawn_type': 3,
                                                   'source_transform': transform}]}]}
        ground_raw = json.dumps(ground).encode()
        bound = json.loads(EXITS.bind_domination(exits_raw, ground_raw, MAP))
        self.assertEqual((bound['format'], bound['ground_source_sha256']), (EXITS.DOMINATION_EXITS, sha(ground_raw)))
        self.assertEqual([row['spawn_token'] for row in bound['rows']], ['0x00000101'])
        moved = copy.deepcopy(ground)
        moved['maps'][0]['rows'][0]['source_transform']['position_xyz'] = [101.0, 0.0, 100.0]
        with self.assertRaisesRegex(ValueError, 'qualified at another placement'):
            EXITS.bind_domination(exits_raw, json.dumps(moved).encode(), MAP)
        missing = copy.deepcopy(ground)
        missing['maps'][0]['rows'][0]['spawn_point_token'] = '0x00000102'
        with self.assertRaisesRegex(ValueError, 'has no qualified exits'):
            EXITS.bind_domination(exits_raw, json.dumps(missing).encode(), MAP)

    def test_worker_transform_and_wire_truncation(self):
        self.assertEqual(EXITS.wire(1.99), 1.96875)
        self.assertEqual(EXITS.wire(-1.99), -1.96875)
        feet = EXITS.worker_feet([100.0, 1.0, 100.0], [0.0, 0.0, 0.0, 1.0], [102.0, 0.125, 100.0])
        self.assertEqual(feet, [102.0, 0.125, 100.0])


class HospitalPlacementRuleTests(unittest.TestCase):
    def test_height_offset_is_engine_checked_and_the_rest_stays_chosen(self):
        rule = EXITS.PLACER.verified_placement_rule(witnesses())
        self.assertFalse(rule['engine_verified'])
        self.assertTrue(rule['height_offset']['engine_verified'])
        self.assertFalse(rule['rotation']['engine_verified'])
        self.assertFalse(rule['terrain_snap']['engine_verified'])
        with self.assertRaisesRegex(ValueError, 'not the Placement_Y_Offset field'):
            EXITS.PLACER.verified_placement_rule(witnesses(w4placer_height_offset=dict(PLACER_HEIGHT,
                                                                                     respawn_offset_read=44)))

    def test_reverse_order_displacement_vanishes_for_yaw_only_rotations(self):
        self.assertAlmostEqual(EXITS.PLACER.reverse_order_displacement([0.0, 75.0, 0.0], [[4.0, -1.0, 2.0]]), 0.0)
        self.assertGreater(EXITS.PLACER.reverse_order_displacement([20.0, 75.0, 0.0], [[4.0, -1.0, 2.0]]), 0.1)


if __name__ == '__main__':
    unittest.main()
