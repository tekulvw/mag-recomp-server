"""SYNTHETIC contracts for the 2.12 vehicle hit-area rule and the 2.12 area projectors.

Every value, digest and document here is invented in the test; no game file is read.
"""
import copy
import hashlib
import json
from pathlib import Path
import runpy
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
TOOLS = ROOT / 'tools/extraction'
sys.path.insert(0, str(TOOLS))
import v212_hit_areas as areas  # noqa: E402

V212 = 'retail-v2.12'
LUA = b'''--Hit areas
--Front = 0
--FrontRight = 1
--Right = 2
--RearRight = 3
--Rear = 4
--RearLeft = 5
--Left = 6
--FrontLeft = 7
--Top = 8
--NonImpact = 10
VehicleCollisionData = {
  MaxImpactErrorDistance = "0.25",
}
'''


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def native(**changes):
    values = {'classifier': {'start': '00000100'}, 'helo_coefficient': [0.5, 0.0, 0.0, 0.0],
              'ground_coefficient': [0.75, 0.0, 0.0, 0.0], 'other_vehicle_area': 0, 'non_impact_field': 44,
              'non_impact_field_registration': 44, 'helo_is_helo': 1, 'helo_is_ground': 0, 'ground_is_helo': 0,
              'ground_is_ground': 1, 'emplacement_is_helo': 0, 'emplacement_is_ground': 0}
    values.update(changes)
    return {'values': values, 'places': {}}


class RuleTests(unittest.TestCase):
    def setUp(self):
        self.rule = areas.rule(native(), LUA)

    def test_rule_takes_coefficients_predicates_and_authored_areas(self):
        self.assertEqual(self.rule['max_impact_error_distance'], 0.25)
        self.assertEqual(self.rule['non_impact_area'], 10)
        self.assertEqual(self.rule['classes']['helo'], {'coefficient': 0.5, 'bands': {
            'front': [7, 1], 'middle': [6, 2], 'rear': [5, 3]}})
        self.assertEqual(self.rule['classes']['ground']['bands'], {'front': [0, 0], 'middle': [6, 2], 'rear': [4, 4]})
        self.assertEqual(self.rule['classes']['other'], {'area': 0})

    def test_rule_refuses_other_predicates_fields_and_area_tables(self):
        for changes in ({'helo_is_ground': 1}, {'emplacement_is_helo': 1}, {'non_impact_field': 48},
                        {'other_vehicle_area': 4}, {'ground_coefficient': [0.0, 0, 0, 0]}):
            with self.subTest(changes=changes), self.assertRaises(ValueError):
                areas.rule(native(**changes), LUA)
        for text in (LUA.replace(b'--Rear = 4\n', b''), LUA.replace(b'--Left = 6', b'--Left = 7'),
                     LUA.replace(b'  MaxImpactErrorDistance = "0.25",\n', b'')):
            with self.assertRaises(ValueError):
                areas.rule(native(), text)

    def test_variant_areas_and_classification(self):
        helo = areas.variant_areas('helo', [0.0, 0.0, 1.0], [1.0, 1.0, 3.0], 0.0, self.rule)
        self.assertEqual((helo['rear_threshold_z'], helo['front_threshold_z']), (-1.0, 2.0))
        self.assertEqual(helo['bounds_min_xyz'], [-1.0, -1.0, -2.0])
        cases = {(0.5, 0, 3.0): 7, (-0.5, 0, 3.0): 1, (0.5, 0, 0.0): 6, (-0.5, 0, 0.0): 2,
                 (0.5, 0, -1.5): 5, (-0.5, 0, -1.5): 3, (0.0, 0, 0.0): 2, (1.2, 0, 0.0): 6, (1.3, 0, 0.0): 10,
                 (0.0, 0.0, 4.3): 10}
        for point, expected in cases.items():
            with self.subTest(point=point):
                self.assertEqual(areas.classify(point, helo), expected)
        ground = areas.variant_areas('ground', [0.0, 0.0, 0.0], [1.0, 1.0, 2.0], 0.0, self.rule)
        self.assertEqual((ground['rear_threshold_z'], ground['front_threshold_z']), (-1.5, 1.5))
        self.assertEqual([areas.classify(p, ground) for p in ((0.5, 0, 1.6), (-0.5, 0, -1.6), (0.5, 0, 0), (-0.5, 0, 0))],
                         [0, 4, 6, 2])
        other = areas.variant_areas('defensiveemplacement', [0.0, 0.0, 0.0], [1.0, 1.0, 1.0], 0.0, self.rule)
        self.assertEqual((other['class'], other['rear_threshold_z']), ('other', None))
        self.assertEqual([areas.classify(p, other) for p in ((0.9, 0, 0.9), (-0.9, 0, -0.9), (0, 0, 1.3))], [0, 0, 10])

    def test_inflation_widens_every_axis(self):
        row = areas.variant_areas('ground', [0.0, 0.0, 0.0], [1.0, 1.0, 1.0], 0.5, self.rule)
        self.assertEqual((row['bounds_min_xyz'], row['bounds_max_xyz']), ([-1.5] * 3, [1.5] * 3))
        with self.assertRaises(ValueError):
            areas.variant_areas('ground', [0.0, 0.0, 0.0], [1.0, 0.0, 1.0], 0.0, self.rule)


def bounds_rows(rule, kind):
    """Invented chassis bounds rows of one kind, with their hit areas."""
    rows = []
    for faction in range(3):
        row = {'kind': kind, 'faction': faction, 'template': f'{kind}-{faction}', 'physics_file': 'x.hsx',
               'resource_token': f'{0x100 + faction:08x}', 'member': f'/m{faction}.zrb',
               'member_sha256': f'{faction + 1:x}' * 64, 'packfile_offset': 16, 'packfile_sha256': f'{faction + 4:x}' * 64,
               'cached_shape_center_xyz': [0.0, 0.0, 0.0], 'cached_shape_half_extents_xyz': [1.0, 1.0, 2.0 + faction]}
        row['hit_areas'] = areas.variant_areas(kind, row['cached_shape_center_xyz'],
                                               row['cached_shape_half_extents_xyz'], 0.01, rule)
        rows.append(row)
    return rows


class ProjectorTests(unittest.TestCase):
    """The 2.12 area projectors over invented bounds rows; the rows' own re-derivation is stubbed."""

    def setUp(self):
        self.rule = areas.rule(native(), LUA)
        self.bounds = {'sources': {'retail_elf_sha256': 'e' * 64, 'retail_main_sha256': 'f' * 64,
                                   'retail_game_sha256': 'd' * 64}, 'bounds_inflation': 0.01, 'classifier': {}}

    def stub(self, tool, kind, rows=None):
        tool['GROUND']['v212_bounds_rows'] = lambda *args: (self.bounds, rows or bounds_rows(self.rule, kind), self.rule)

    def test_blast_areas_bind_the_hulk_operational_body(self):
        tool = runpy.run_path(str(TOOLS / 'project-retail-hospital-blast-areas.py'))
        rows = bounds_rows(self.rule, 'defensiveemplacement')
        self.stub(tool, 'defensiveemplacement', rows)
        hulks = {'schema': 'mag_private_retail_hospital_hulks_v1', 'source_set': V212, 'retail_elf_sha256': 'e' * 64,
                 'main_archive_sha256': 'f' * 64, 'factions': {
                     str(row['faction']): {'operational': {'packfile_sha256': row['packfile_sha256'],
                                                           'source_member_sha256': row['member_sha256']}}
                     for row in rows}}
        raw = json.dumps(hulks).encode()
        catalog, proof = tool['project_v212'](b'', b'', b'{}', b'{}', raw)
        document = json.loads(catalog)
        self.assertEqual(document['schema'], 'mag_domination_hospital_blast_areas_v2')
        self.assertEqual(document['source']['hospital_collision_sha256'], sha(raw))
        self.assertEqual(document['source']['bounds_proof_sha256'], sha(proof))
        self.assertEqual([row['bands'] for row in document['variants']],
                         [{'front': [0, 0], 'middle': [0, 0], 'rear': [0, 0]}] * 3)
        wrong = copy.deepcopy(hulks)
        wrong['factions']['2']['operational']['packfile_sha256'] = '0' * 64
        with self.assertRaisesRegex(ValueError, 'not the classified chassis'):
            tool['project_v212'](b'', b'', b'{}', b'{}', json.dumps(wrong).encode())
        v1 = dict(hulks, retail_elf_sha256='0089f0d6d17e48533ce7ff8d943dddd03487b925e7b04a1a055bfb907568694c')
        with self.assertRaisesRegex(ValueError, 'v1.0 evidence'):
            tool['project_v212'](b'', b'', b'{}', b'{}', json.dumps(v1).encode())

    def test_helo_areas_bind_the_helo_models(self):
        tool = runpy.run_path(str(TOOLS / 'project-retail-hospital-rocket-helo-areas.py'))
        rows = bounds_rows(self.rule, 'helo')
        self.stub(tool, 'helo', rows)
        models = {'schema': 'mag_private_retail_domination_helo_models_v1', 'source_set': V212,
                  'retail_elf_sha256': 'e' * 64, 'main_archive_sha256': 'f' * 64, 'game_archive_sha256': 'd' * 64,
                  'variants': {name: {'packfile_sha256': row['packfile_sha256'], 'physics_member': row['member'],
                                      'physics_member_sha256': row['member_sha256'],
                                      'physics_token': int(row['resource_token'], 16)}
                               for name, row in zip(('Valor', 'Raven', 'SVER'), rows)}}
        models_raw = json.dumps(models).encode()
        damage = {'schema': 'mag_domination_helo_damage_v1', 'retail_elf_sha256': 'e' * 64,
                  'models_sha256': sha(models_raw), 'profiles': {'0': {}, '1': {}, '2': {}}}
        rules, _ = tool['project_v212'](b'', b'', b'{}', b'{}', models_raw, json.dumps(damage).encode())
        document = json.loads(rules)
        self.assertEqual(document['schema'], 'mag_domination_hospital_rocket_helo_areas_v2')
        self.assertEqual([row['rear_threshold_z'] < row['front_threshold_z'] for row in document['variants']], [True] * 3)
        self.assertEqual(document['variants'][0]['bands']['front'], [7, 1])
        stale = dict(damage, models_sha256='0' * 64)
        with self.assertRaisesRegex(ValueError, 'source pair'):
            tool['project_v212'](b'', b'', b'{}', b'{}', models_raw, json.dumps(stale).encode())

    def test_frag_areas_bind_dynamic_templates_and_roots(self):
        tool = runpy.run_path(str(TOOLS / 'project-retail-acquisition-frag-ground-areas.py'))
        rows = []
        for role, token in ((3, 0x10), (7, 0x20), (9, 0x30)):
            for row in bounds_rows(self.rule, 'ground'):
                rows.append(dict(row, spawn_type=role, template=f'v{role}-{row["faction"]}',
                                 vehicle_type_token=f'0x{token:08x}', packfile_sha256=f'{role:x}{row["faction"]}' * 32))
        self.stub(tool, 'ground', rows)
        sources = {'source_set': V212, 'vehicles': [
            {'PropertiesFileName': row['template'] + '.zpr', 'physics': {'chassis': {'packfile_sha256': row['packfile_sha256']}}}
            for row in rows]}
        sources_raw = json.dumps(sources).encode()
        roots = [{'id': 'chassis', 'layer': 22, 'shape': {'kind': 'hull'}}, {'id': 'wheel', 'layer': 22, 'shape': {'kind': 'box'}}]
        dynamic = {'format': 'mag_dynamic_bodies', 'source': {'shape_data_sha256': sha(sources_raw)},
                   'templates': [{'id': row['template'], 'kind': 'ground_vehicle', 'roots': roots} for row in rows],
                   'runtime_bindings': {'vehicles': [{'faction': row['faction'], 'template': row['template'],
                                                      'vehicle_type_token': int(row['vehicle_type_token'], 16)}
                                                     for row in rows]}}
        values = {'chassis_layer': 22, 'wheel_layer': 22}
        tool['HOSPITAL']['native_values'] = lambda *args: {'values': values, 'places': {}}
        catalog, proof = tool['project_v212'](b'', b'', b'{}', b'{}', json.dumps(dynamic).encode(), sources_raw,
                                              'domination')
        document = json.loads(catalog)
        self.assertEqual(document['schema'], 'mag_domination_frag_ground_areas_v2')
        self.assertEqual([(row['spawn_type'], row['faction']) for row in document['variants']],
                         [(3, 0), (3, 1), (3, 2), (7, 0), (7, 1), (7, 2)])
        self.assertIn('not_rederived_from_2_12_engine', json.loads(proof))
        values['wheel_layer'] = 23
        with self.assertRaisesRegex(ValueError, 'layers differ'):
            tool['project_v212'](b'', b'', b'{}', b'{}', json.dumps(dynamic).encode(), sources_raw, 'acquisition')
        values['wheel_layer'] = 22
        dynamic['templates'][0]['roots'] = roots[:1]
        with self.assertRaisesRegex(ValueError, 'topology'):
            tool['project_v212'](b'', b'', b'{}', b'{}', json.dumps(dynamic).encode(), sources_raw, 'acquisition')

    def test_bounds_rows_need_a_hit_area_document(self):
        tool = runpy.run_path(str(TOOLS / 'project-retail-hospital-rocket-ground-bounds.py'))
        document = {'format': 'mag_v212_vehicle_chassis_bounds', 'schema_version': 1, 'source_set': V212,
                    'thresholds': None}
        with self.assertRaisesRegex(ValueError, 'hit areas'):
            tool['v212_bounds_rows'](json.dumps(document).encode(), b'', b'', b'', 'helo')


class HulkTests(unittest.TestCase):
    def test_hulk_document_refuses_v1_structures_and_non_2_12_catalogs(self):
        tool = runpy.run_path(str(TOOLS / 'project-retail-hospital-hulks.py'))
        v1 = json.dumps({'source_set': V212, 'profiles': [1],
                         'source_archive_sha256': '0089f0d6d17e48533ce7ff8d943dddd03487b925e7b04a1a055bfb907568694c'})
        with self.assertRaisesRegex(ValueError, 'v1.0 evidence'):
            tool['project'](b'', b'', b'', b'', v1.encode())
        other = json.dumps({'source_set': 'retail-v1.0', 'profiles': [1], 'source_archive_sha256': 'a' * 64})
        with self.assertRaisesRegex(ValueError, '2.12 structure catalog'):
            tool['project'](b'', b'', b'', b'', other.encode())

    def test_physics_tokens_use_lowercase_forward_slash_paths(self):
        tool = runpy.run_path(str(TOOLS / 'project-retail-hospital-hulks.py'))
        self.assertEqual(tool['physics_token']('ART\\Game\\X.hsx'), tool['physics_token']('art/game/x.hsx'))


if __name__ == '__main__':
    unittest.main()
