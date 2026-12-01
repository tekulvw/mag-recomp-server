"""Interdiction preparation checks. All geometry, tokens and witnesses are invented."""
import copy
import hashlib
import io
import json
from pathlib import Path
import runpy
import tempfile
import unittest
from unittest import mock


ROOT = Path(__file__).resolve().parents[1]
TOOL = ROOT / 'tools/extraction/project-retail-interdiction.py'


def encode(value):
    return (json.dumps(value, sort_keys=True, separators=(',', ':')) + '\n').encode()


def sha(value):
    return hashlib.sha256(value).hexdigest()


class InterdictionProjectionTests(unittest.TestCase):
    def setUp(self):
        self.assertTrue(TOOL.is_file(), 'Missing the source-bound Interdiction projector')
        self.tool = runpy.run_path(str(TOOL))
        self.name = 'mag_interdiction_raven_final'
        self.metadata = {
            'format': 'mag_interdiction_authored_map', 'schema_version': 1,
            'application_id': 20231, 'map_name': self.name,
            'source': {'level_archive_sha256': self.tool['MAPS'][self.name]['archive'],
                       'clv_sha256': self.tool['MAPS'][self.name]['clv'],
                       'settings_sha256': self.tool['SETTINGS_SHA256'],
                       'control_script_sha256': self.tool['CONTROL_SHA256']},
            'rules': {'starting_points': [700, 900], 'clock_ms': 600000,
                      'end_game_delay_ms': 500, 'major_victory_percent': 60,
                      'bleed_interval_ms': 12000, 'bleed_by_hold_count': [0, 11, 17, 23]},
            'authored_mode': {'maximum_players': 128, 'minimum_players': 6,
                              'spawn_wave_ms': [17000, 19000],
                              'initial_spawn_delay_ms': [13000, 15000],
                              'points_lost_per_death': [0, 0],
                              'friendly_fire_multiplier': 0.375},
            'post_tokens': ['0x00001002', '0x00001000', '0x00001001'],
            'objectives': [], 'spawns': [],
        }
        for i in range(5):
            row = {'token': f'0x{0x1000+i:08x}',
                   'class_name': ('ObjectiveSecureAndHoldProperties' if i < 3 else
                                  'ObjectiveDemolitionStructuralProperties'),
                   'definition_sha256': sha(f'invented definition {i}'.encode()),
                   'instance_sha256': sha(f'invented instance {i}'.encode()),
                   'authored_object_id': 0xffffffff,
                   'active': True, 'owner_team': 1 if i < 3 else i - 3,
                   'initial_active_state': 4 if i < 3 else 0}
            if i < 3:
                row.update(activate_ms=1500, complete_ms=9000, deactivate_ms=1200,
                           can_deactivate=True, position=[i * 20., 10., 30.],
                           trigger_volumes=[{'centre': [i * 20. + 1., 10., 30.],
                                            'axes': [[0., 0., 1.], [0., 1., 0.], [-1., 0., 0.]],
                                            'half_extents': [2., 1., 3.]}])
            self.metadata['objectives'].append(row)
        self.policy = {'format': 'mag_interdiction_projection_policy', 'schema_version': 1,
                       'restart_bleed_on_recheck': False, 'clock_tie_winner': 1}

    def bindings(self):
        return {'format': 'mag_interdiction_native_initial_bindings', 'schema_version': 1,
                'native_elf_sha256': self.tool['NATIVE_SHA256'],
                'metadata_sha256': sha(encode(self.metadata)), 'map_name': self.name,
                'source': copy.deepcopy(self.metadata['source']),
                'qualification': 'static_initial_load', 'runtime_observed': False,
                'pool': {'object_type': 13, 'capacity': 128},
                'witnesses': [dict(kind=kind, file_offset=i * 4, byte_count=4,
                                   sha256=sha(f'invented witness {i}'.encode()))
                              for i, kind in enumerate(('objective_family', 'objective_allocation',
                                                        'initial_load_order', 'objective_network_index'))],
                'objectives': [dict(token=row['token'], pool_slot=slot, network_index=index,
                                    definition_sha256=row['definition_sha256'],
                                    instance_sha256=row['instance_sha256'])
                               for row, slot, index in zip(
                                   self.metadata['objectives'], [4, 0, 2, 1, 3], [4, 0, 2, 1, 3])]}

    def project(self, metadata=None, bindings=None, policy=None):
        raw_proof = encode(self.bindings() if bindings is None else bindings)
        # Inject only this invented receipt as the fixture's trust anchor.
        self.tool['QUALIFIED_BINDINGS']['objectives'][self.name] = sha(raw_proof)
        return self.tool['project_config'](
            encode(self.metadata if metadata is None else metadata),
            raw_proof,
            encode(self.policy if policy is None else policy), self.tool['NATIVE_SHA256'])

    def test_projects_three_posts_in_native_slot_order_and_retains_authored_rules(self):
        result = self.project()
        self.assertEqual(result['format'], 'mag_interdiction_config')
        self.assertEqual([p['object_index'] for p in result['objectives']], [0, 2, 4])
        self.assertEqual([p['token'] for p in result['objectives']],
                         ['0x00001001', '0x00001002', '0x00001000'])
        self.assertEqual(result['rules']['starting_points'], [700, 900])
        self.assertEqual(result['rules']['bleed_by_hold_count'], [0, 11, 17, 23])
        self.assertFalse(result['rules']['restart_bleed_on_recheck'])
        self.assertEqual(result['rules']['clock_tie_winner'], 1)
        point = result['objectives'][0]
        self.assertEqual(point['activate_ms'], 1500)
        self.assertEqual(point['trigger_volumes'][0]['axes'][0], [0., 0., 1.])
        self.assertFalse(point['own_on_activation'])
        self.assertIsNone(point['initial_owner'])
        self.assertAlmostEqual(point['maximum_distance_m'], 1. + (14. ** 0.5))
        self.assertEqual(result['source']['native_bindings'], sha(encode(self.bindings())))

    def test_refuses_missing_duplicate_or_incomplete_native_bindings(self):
        for change in ('missing_post', 'missing_mortar', 'duplicate_slot', 'foreign_token'):
            with self.subTest(change=change):
                proof = self.bindings()
                if change == 'missing_post': proof['objectives'].pop(0)
                if change == 'missing_mortar': proof['objectives'].pop()
                if change == 'duplicate_slot': proof['objectives'][1]['pool_slot'] = 4
                if change == 'foreign_token': proof['objectives'][1]['token'] = '0x00001234'
                with self.assertRaises(ValueError): self.project(bindings=proof)

    def test_rejects_foreign_artifacts_metadata_and_property_hashes(self):
        for change in ('native', 'metadata', 'map', 'archive', 'definition', 'instance', 'pool'):
            with self.subTest(change=change):
                proof = self.bindings()
                if change == 'native': proof['native_elf_sha256'] = '0' * 64
                if change == 'metadata': proof['metadata_sha256'] = '0' * 64
                if change == 'map': proof['map_name'] = 'foreign'
                if change == 'archive': proof['source']['level_archive_sha256'] = '0' * 64
                if change == 'definition': proof['objectives'][0]['definition_sha256'] = '0' * 64
                if change == 'instance': proof['objectives'][0]['instance_sha256'] = '0' * 64
                if change == 'pool': proof['pool']['object_type'] = 35
                with self.assertRaises(ValueError): self.project(bindings=proof)

    def test_requires_deliberate_tie_and_recheck_policy(self):
        for policy in ({}, {'clock_tie_winner': 1}, dict(self.policy, restart_bleed_on_recheck=1),
                       dict(self.policy, clock_tie_winner=True), dict(self.policy, extra='ignored')):
            with self.subTest(policy=policy), self.assertRaises(ValueError):
                self.project(policy=policy)

    def test_rejects_invalid_post_shape_and_unimplemented_authored_behavior(self):
        for key, value in (('owner_team', 0), ('initial_active_state', 0), ('active', False),
                           ('activate_ms', True), ('complete_ms', 0), ('can_deactivate', False),
                           ('position', [float('nan'), 0, 0]), ('trigger_volumes', [])):
            with self.subTest(key=key):
                self.metadata['objectives'][0][key] = value
                with self.assertRaises(ValueError): self.project()
                self.setUp()

    def test_refuses_nonorthogonal_or_multiple_trigger_boxes(self):
        box = self.metadata['objectives'][0]['trigger_volumes'][0]
        box['axes'][1] = box['axes'][0][:]
        with self.assertRaises(ValueError): self.project()
        self.setUp()
        self.metadata['objectives'][0]['trigger_volumes'] *= 2
        with self.assertRaises(ValueError): self.project()

    def test_rejects_boolean_values_for_integer_identity_and_rule_fields(self):
        for change in ('metadata_version', 'proof_version', 'policy_version', 'post_owner',
                       'mortar_owner', 'death_cost'):
            with self.subTest(change=change):
                self.setUp()
                if change == 'metadata_version': self.metadata['schema_version'] = True
                if change == 'post_owner': self.metadata['objectives'][0]['owner_team'] = True
                if change == 'mortar_owner': self.metadata['objectives'][-1]['owner_team'] = True
                if change == 'death_cost': self.metadata['authored_mode']['points_lost_per_death'] = [False, False]
                proof, policy = self.bindings(), copy.deepcopy(self.policy)
                if change == 'proof_version': proof['schema_version'] = True
                if change == 'policy_version': policy['schema_version'] = True
                with self.assertRaises(ValueError): self.project(bindings=proof, policy=policy)

    def test_input_reads_are_bounded_before_loading_whole_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp) / 'invented-input'; p.write_bytes(b'invented input bytes')
            self.assertEqual(self.tool['read_bounded'](p, 20), b'invented input bytes')
            with self.assertRaises(ValueError): self.tool['read_bounded'](p, 8)

    def test_static_proof_cannot_misstate_runtime_observation(self):
        proof = self.bindings(); proof['runtime_observed'] = True
        with self.assertRaises(ValueError): self.project(bindings=proof)
        proof = self.bindings(); proof['qualification'] = 'unverified'
        with self.assertRaises(ValueError): self.project(bindings=proof)

    def test_allocator_slots_alone_do_not_qualify_network_indices(self):
        proof = self.bindings()
        for row in proof['objectives']:
            row['object_index'] = row.pop('network_index')
        with self.assertRaises(ValueError):
            self.project(bindings=proof)
        proof = self.bindings()
        proof['witnesses'] = [w for w in proof['witnesses'] if w['kind'] != 'objective_network_index']
        with self.assertRaises(ValueError):
            self.project(bindings=proof)

    def test_objective_network_index_must_equal_initial_pool_slot(self):
        proof = self.bindings(); proof['objectives'][0]['network_index'] = 7
        with self.assertRaisesRegex(ValueError, 'network index must match'):
            self.project(bindings=proof)

    def test_checks_native_source_witness_bytes_and_required_roles(self):
        data = b'invented native witness bytes'
        witnesses = [dict(kind=kind, file_offset=i * 4, byte_count=4,
                          sha256=sha(data[i * 4:i * 4+4])) for i, kind in enumerate(
                              ('objective_family', 'objective_allocation', 'initial_load_order',
                               'objective_network_index'))]
        self.tool['verify_witnesses'](io.BytesIO(data), len(data), witnesses)
        witnesses[1]['sha256'] = '0' * 64
        with self.assertRaises(ValueError):
            self.tool['verify_witnesses'](io.BytesIO(data), len(data), witnesses)
        with self.assertRaises(ValueError):
            self.tool['verify_witnesses'](io.BytesIO(data), len(data), [])

    def test_private_output_is_exclusive_and_check_only_is_deterministic(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'invented.json'; payload = encode(self.project())
            self.tool['write_output'](path, payload, [])
            self.assertEqual(path.read_bytes(), payload)
            self.tool['write_output'](path, payload, [], check=True)
            with self.assertRaises(OSError): self.tool['write_output'](path, payload, [])
            with self.assertRaises(ValueError): self.tool['write_output'](path, payload + b' ', [], check=True)

    def test_rejects_unapproved_receipt_even_with_correct_native_identity(self):
        proof = self.bindings()
        for witness in proof['witnesses']:
            witness.update(file_offset=0, byte_count=1, sha256=sha(b'\x7f'))
        with self.assertRaisesRegex(ValueError, 'qualified receipt digest'):
            self.tool['project_config'](encode(self.metadata), encode(proof),
                                        encode(self.policy), self.tool['NATIVE_SHA256'])

    def test_rejects_geometry_outside_runtime_f32_contract(self):
        for change in ('extent', 'position', 'centre', 'tiny_extent', 'envelope'):
            with self.subTest(change=change):
                self.setUp()
                row = self.metadata['objectives'][0]
                box = row['trigger_volumes'][0]
                if change == 'extent': box['half_extents'][0] = 1001
                if change == 'position': row['position'][0] = 1e40
                if change == 'centre': box['centre'][0] = 1e40
                if change == 'tiny_extent': box['half_extents'][0] = 1e-100
                if change == 'envelope':
                    row['position'][0] = 3e38
                    box['centre'][0] = -3e38
                with self.assertRaises(ValueError): self.project()

    def test_check_reads_only_expected_size_plus_one_and_refuses_devices(self):
        class BoundedOutput:
            def resolve(self): return Path('/tmp/invented-bounded-output.json')
            def stat(self):
                import stat
                return type('Info', (), {'st_mode': stat.S_IFREG})()
            def open(self, mode):
                self.stream = mock.MagicMock()
                self.stream.__enter__.return_value = self.stream
                self.stream.read.return_value = b'{}'
                return self.stream
            def read_bytes(self): raise AssertionError('unbounded output read')
        output = BoundedOutput()
        self.tool['write_output'](output, b'{}', [], check=True)
        output.stream.read.assert_called_once_with(3)
        with self.assertRaisesRegex(ValueError, 'regular file'):
            self.tool['write_output'](Path('/dev/zero'), b'{}', [], check=True)

    def test_refuses_outputs_inside_public_tree_or_aliasing_an_input(self):
        with self.assertRaises(ValueError):
            self.tool['write_output'](ROOT / 'local/invented-interdiction-output.json', b'{}', [])
        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp) / 'input.json'; source.write_bytes(b'unchanged')
            with self.assertRaises(ValueError): self.tool['write_output'](source, b'{}', [source])
            self.assertEqual(source.read_bytes(), b'unchanged')


if __name__ == '__main__':
    unittest.main()
