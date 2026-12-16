"""Source-bound infantry projection with invented spawns and native witnesses."""
import copy
import hashlib
import io
import json
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]
TOOL = ROOT / 'tools/extraction/project-retail-interdiction-spawns.py'
COMMON = ROOT / 'tools/extraction/project-retail-interdiction.py'


def encode(value):
    return (json.dumps(value, sort_keys=True, separators=(',', ':')) + '\n').encode()


def sha(value):
    return hashlib.sha256(value).hexdigest()


class InterdictionSpawnProjectionTests(unittest.TestCase):
    def setUp(self):
        self.assertTrue(TOOL.is_file(), 'Missing explicit infantry spawn projector')
        self.tool = runpy.run_path(str(TOOL))
        self.common = runpy.run_path(str(COMMON))
        self.name = 'mag_interdiction_raven_final'
        self.metadata = {
            'format': 'mag_interdiction_authored_map', 'schema_version': 1,
            'application_id': 20231, 'map_name': self.name,
            'source': {'level_archive_sha256': self.common['MAPS'][self.name]['archive'],
                       'clv_sha256': self.common['MAPS'][self.name]['clv'],
                       'settings_sha256': self.common['SETTINGS_SHA256'],
                       'control_script_sha256': self.common['CONTROL_SHA256']},
            'authored_mode': {'owner_faction': 'Raven', 'maximum_players': 128,
                              'minimum_players': 6, 'spawn_wave_ms': [17000, 19000],
                              'initial_spawn_delay_ms': [13000, 15000],
                              'points_lost_per_death': [0, 0], 'friendly_fire_multiplier': 0.375},
            'rules': {'starting_points': [700, 900]}, 'spawns': [],
        }
        for team in range(2):
            for platoon in range(2):
                for squad in range(4):
                    for slot in range(2):
                        i = len(self.metadata['spawns'])
                        token = f'0x{0x2000+i:08x}'
                        self.metadata['spawns'].append({
                            'catalog_id': f'{self.name}:{i:03d}', 'name_token': token,
                            'authored_object_id': 0xffffffff, 'active': True, 'team': team,
                            'faction': None if team == 0 else 'Raven',
                            'position_xyz': [20. + i, 5.5, 60. + i],
                            'rotation_xyz': [0., 90. if slot else 0., 0.],
                            'scale_xyz': [1., 1., 1.], 'snap_to_terrain': i % 4 == 1,
                            'spawn_type': 3 if slot == 0 else 0,
                            'spawn_type_name': 'SpawnPointAPC' if slot == 0 else 'SpawnPointBasic',
                            'category': slot, 'user_class': 0,
                            'squad_links': [{'team': team, 'platoon_id': platoon,
                                             'squad': ('Alpha', 'Bravo', 'Charlie', 'Delta')[squad],
                                             'slot': slot, 'point_token': token}],
                            'definition_evidence': {'source_sha256': sha(f'definition {i}'.encode())},
                            'instance_evidence': {'source_sha256': sha(f'instance {i}'.encode())}})

    def bindings(self):
        return {
            'format': 'mag_interdiction_spawn_initial_bindings', 'schema_version': 1,
            'native_elf_sha256': self.common['NATIVE_SHA256'],
            'metadata_sha256': sha(encode(self.metadata)), 'map_name': self.name,
            'source': copy.deepcopy(self.metadata['source']),
            'qualification': 'static_initial_load', 'runtime_observed': False,
            'pool': {'object_type': 39, 'capacity': 128},
            'witnesses': [dict(kind=kind, file_offset=i * 4, byte_count=4,
                               sha256=sha(f'witness {i}'.encode()))
                          for i, kind in enumerate(('spawn_family', 'spawn_allocation', 'initial_load_order'))],
            # Separate, deliberately nonidentical index spaces and reordered receipt rows.
            'spawns': [dict(token=p['name_token'], pool_slot=64+i, spawn_point_index=31-i,
                            definition_sha256=p['definition_evidence']['source_sha256'],
                            instance_sha256=p['instance_evidence']['source_sha256'])
                       for i, p in reversed(list(enumerate(self.metadata['spawns'])))]}

    def project(self, metadata=None, bindings=None, **kwargs):
        authored = encode(self.metadata if metadata is None else metadata)
        proof = self.bindings() if bindings is None else bindings
        if metadata is not None and bindings is None:
            proof['metadata_sha256'] = sha(authored)
        self.tool['COMMON']['QUALIFIED_BINDINGS']['spawns'][self.name] = sha(encode(proof))
        return self.tool['project_spawns'](
            authored, encode(proof),
            self.common['NATIVE_SHA256'],
            **dict({'infantry_policy': 'authored-basic-alternates',
                    'attacking_faction': 'Valor', 'active': (1, 1, 3)}, **kwargs))

    def test_preserves_both_index_spaces_all_locations_and_sparse_squads(self):
        result = self.project()
        self.assertEqual(result['format'], 'mag_spawn_catalog')
        pool = result['maps'][0]
        self.assertEqual(pool['spawn_count'], 32)
        self.assertTrue(pool['runtime_indices_verified'])
        self.assertLessEqual(len(pool['runtime_indices_basis']), 128)
        self.assertEqual([p['index'] for p in pool['locations']], list(reversed(range(32))))
        self.assertEqual([p['token'] for p in pool['locations']], list(range(0x2000, 0x2020)))
        self.assertEqual([s['index'] for s in pool['squads']], list(range(8)) + list(range(16, 24)))
        self.assertEqual(pool['squads'][0]['available'], [30])
        self.assertEqual(pool['squads'][-1]['available'], [0])
        self.assertEqual(result['active'], {'map_name': self.name, 'squad_index': 23,
                                          'default_spawn': 0, 'available': [0]})
        self.assertEqual(pool['locations'][1]['position'], {'x': 21., 'y': 5.5, 'z': 61.})
        self.assertEqual(pool['locations'][1]['yaw'], 256)
        self.assertEqual(pool['locations'][0]['kind'], 'unsupported')
        self.assertEqual(pool['locations'][1]['kind'], 'alternate')
        self.assertEqual([s['faction'] for s in pool['squads']], [None] * 8 + [1] * 8)
        unavailable = {p['index'] for p in pool['locations'] if p['kind'] == 'unsupported'}
        self.assertTrue(all(unavailable.isdisjoint(s['available']) for s in pool['squads']))

    def test_retains_mode_values_and_explicit_scope_in_bounded_provenance(self):
        result = self.project()
        self.assertEqual(result['match_profile'], {
            'game_type': 5, 'attacking_faction': 0, 'auto_assign_teams': True,
            'team_capacity': 64, 'squad_capacity': 8, 'maximum_points': [700, 900],
            'spawn_wave_ms': [17000, 19000], 'initial_spawn_delay_ms': [13000, 15000],
            'has_bunkers': False, 'has_objectives': False})
        source = json.loads(result['source'])
        self.assertEqual(source['infantry_policy'], 'authored-basic-alternates')
        self.assertEqual(source['native_bindings_sha256'], sha(encode(self.bindings())))
        self.assertEqual(source['metadata_sha256'], sha(encode(self.metadata)))
        self.assertFalse(source['native_runtime_observed'])
        self.assertFalse(source['final_spawn_heights_qualified'])
        self.assertEqual(source['snap_to_terrain_indices'], [2, 6, 10, 14, 18, 22, 26, 30])
        self.assertIn('APC', ' '.join(source['omissions']))
        self.assertLessEqual(len(result['source'].encode()), 8192)
        self.assertEqual(encode(result), encode(self.project()))

    def test_requires_explicit_policy_opposing_faction_and_real_active_squad(self):
        for options in ({'infantry_policy': None}, {'infantry_policy': 'automatic'},
                        {'attacking_faction': None}, {'attacking_faction': 'Raven'},
                        {'attacking_faction': 'unknown'}, {'active': (0, 2, 0)},
                        {'active': (False, 0, 0)}):
            with self.subTest(options=options), self.assertRaises(ValueError):
                self.project(**options)

    def test_rejects_incomplete_duplicate_or_foreign_spawn_bindings(self):
        for change in ('missing', 'extra', 'token', 'pool_slot', 'spawn_index', 'negative', 'too_large'):
            proof = self.bindings()
            if change == 'missing': proof['spawns'].pop()
            if change == 'extra': proof['spawns'].append(copy.deepcopy(proof['spawns'][0]))
            if change == 'token': proof['spawns'][0]['token'] = '0x0000abcd'
            if change == 'pool_slot': proof['spawns'][1]['pool_slot'] = proof['spawns'][0]['pool_slot']
            if change == 'spawn_index': proof['spawns'][1]['spawn_point_index'] = proof['spawns'][0]['spawn_point_index']
            if change == 'negative': proof['spawns'][0]['pool_slot'] = -1
            if change == 'too_large': proof['spawns'][0]['spawn_point_index'] = 32
            with self.subTest(change=change), self.assertRaises(ValueError):
                self.project(bindings=proof)

    def test_rejects_foreign_sources_properties_pool_and_observation_claims(self):
        for change in ('format', 'native', 'metadata', 'map', 'source', 'definition', 'instance',
                       'pool_type', 'pool_capacity', 'qualification', 'runtime', 'witness'):
            proof = self.bindings()
            if change == 'format': proof['format'] = 'mag_interdiction_native_initial_bindings'
            if change == 'native': proof['native_elf_sha256'] = '0' * 64
            if change == 'metadata': proof['metadata_sha256'] = '0' * 64
            if change == 'map': proof['map_name'] = 'other'
            if change == 'source': proof['source']['clv_sha256'] = '0' * 64
            if change == 'definition': proof['spawns'][0]['definition_sha256'] = '0' * 64
            if change == 'instance': proof['spawns'][0]['instance_sha256'] = '0' * 64
            if change == 'pool_type': proof['pool']['object_type'] = 13
            if change == 'pool_capacity': proof['pool']['capacity'] = 32
            if change == 'qualification': proof['qualification'] = 'guessed'
            if change == 'runtime': proof['runtime_observed'] = True
            if change == 'witness': proof['witnesses'][0]['kind'] = 'objective_family'
            with self.subTest(change=change), self.assertRaises(ValueError):
                self.project(bindings=proof)

    def test_rejects_malformed_or_renumbered_authored_squad_pairs(self):
        for change in ('missing', 'duplicate', 'unlinked', 'second_link', 'compact_defender',
                       'wrong_slot', 'wrong_point', 'wrong_team', 'wrong_squad', 'wrong_platoon',
                       'basic_insertion', 'inactive', 'vehicle_basic', 'foreign_owner'):
            data = copy.deepcopy(self.metadata)
            point = data['spawns'][1]
            if change == 'missing': data['spawns'].pop()
            if change == 'duplicate': data['spawns'][2]['name_token'] = point['name_token']
            if change == 'unlinked': point['squad_links'] = []
            if change == 'second_link': point['squad_links'] *= 2
            if change == 'compact_defender': data['spawns'][17]['squad_links'][0]['team'] = 0
            if change == 'wrong_slot': point['squad_links'][0]['slot'] = 0
            if change == 'wrong_point': point['squad_links'][0]['point_token'] = '0x0000abcd'
            if change == 'wrong_team': point['team'] = 1
            if change == 'wrong_squad': point['squad_links'][0]['squad'] = 'Echo'
            if change == 'wrong_platoon': point['squad_links'][0]['platoon_id'] = 2
            if change == 'basic_insertion': point['category'] = 0
            if change == 'inactive': point['active'] = False
            if change == 'vehicle_basic': point['spawn_type_name'] = 'SpawnPointAPC'
            if change == 'foreign_owner': data['authored_mode']['owner_faction'] = 'Valor'
            with self.subTest(change=change), self.assertRaises(ValueError):
                self.project(metadata=data)

    def test_rejects_invalid_position_facing_scale_and_snap_flags(self):
        for key, value in (('position_xyz', [-1., 5., 6.]),
                           ('position_xyz', [1., float('nan'), 6.]),
                           ('position_xyz', [1., 5., 2048.]),
                           ('rotation_xyz', [True, 0., 0.]),
                           ('scale_xyz', [2., 1., 1.]), ('snap_to_terrain', 1)):
            data = copy.deepcopy(self.metadata); data['spawns'][1][key] = value
            with self.subTest(key=key, value=value), self.assertRaises(ValueError):
                self.project(metadata=data)

    def test_rejects_noncanonical_source_tokens_with_a_clear_validation_error(self):
        point = self.metadata['spawns'][10]
        point['name_token'] = '0x0000200A'
        point['squad_links'][0]['point_token'] = point['name_token']
        with self.assertRaises(ValueError):
            self.project()

    def test_foreign_authored_sources_stay_refused_with_a_matching_receipt(self):
        self.metadata['source']['clv_sha256'] = '0' * 64
        with self.assertRaises(ValueError):
            self.project()

    def test_rejects_unseatable_capacity_and_invalid_engine_mode_values(self):
        for key, value in (('maximum_players', 130), ('maximum_players', 127),
                           ('spawn_wave_ms', [0, 20000]),
                           ('initial_spawn_delay_ms', [True, 20000]),
                           ('points_lost_per_death', [1, 0])):
            data = copy.deepcopy(self.metadata); data['authored_mode'][key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                self.project(metadata=data)

    def test_verifies_spawn_specific_witness_roles_against_actual_bytes(self):
        image = b'invented source witness data'
        witnesses = [dict(kind=role, file_offset=i*4, byte_count=4,
                          sha256=sha(image[i*4:i*4+4]))
                     for i, role in enumerate(('spawn_family', 'spawn_allocation', 'initial_load_order'))]
        roles = self.tool['WITNESSES']
        self.common['verify_witnesses'](io.BytesIO(image), len(image), witnesses, roles)
        witnesses[1]['sha256'] = '0' * 64
        with self.assertRaises(ValueError):
            self.common['verify_witnesses'](io.BytesIO(image), len(image), witnesses, roles)

    def test_output_is_private_exclusive_and_check_only_is_deterministic(self):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp) / 'spawn.json'; payload = encode(self.project())
            self.tool['write_output'](output, payload, [])
            self.assertEqual(output.read_bytes(), payload)
            self.tool['write_output'](output, payload, [], check=True)
            with self.assertRaises(OSError): self.tool['write_output'](output, payload, [])
            with self.assertRaises(ValueError):
                self.tool['write_output'](output, payload+b' ', [], check=True)
            source = Path(tmp) / 'source.json'; source.write_bytes(b'preserved')
            with self.assertRaises(ValueError): self.tool['write_output'](source, payload, [source])
            alias = Path(tmp) / 'alias.json'; alias.symlink_to(source)
            with self.assertRaises(ValueError): self.tool['write_output'](alias, payload, [source])
            self.assertEqual(source.read_bytes(), b'preserved')
        with self.assertRaises(ValueError):
            self.tool['write_output'](ROOT / 'local/invented-spawns.json', b'{}', [])

    def test_rejects_unapproved_receipt_even_with_correct_native_identity(self):
        proof = self.bindings()
        for witness in proof['witnesses']:
            witness.update(file_offset=0, byte_count=1, sha256=sha(b'\x7f'))
        with self.assertRaisesRegex(ValueError, 'qualified receipt digest'):
            self.tool['project_spawns'](encode(self.metadata), encode(proof),
                self.common['NATIVE_SHA256'], infantry_policy='authored-basic-alternates',
                attacking_faction='Valor')

    def test_cli_refuses_unverified_native_image_without_creating_output(self):
        with tempfile.TemporaryDirectory() as tmp:
            private = Path(tmp)
            metadata, bindings, native, output = [private / name for name in
                                                  ('metadata.json', 'bindings.json', 'native.bin', 'output.json')]
            metadata.write_bytes(encode(self.metadata)); bindings.write_bytes(encode(self.bindings()))
            native.write_bytes(b'invented native bytes, not a qualified original')
            command = [sys.executable, str(TOOL), '--source-set', 'retail-v2.12', '--metadata', str(metadata), '--bindings', str(bindings),
                       '--native-elf', str(native), '--output', str(output),
                       '--infantry-policy', 'authored-basic-alternates', '--attacking-faction', 'Valor']
            result = subprocess.run(command, capture_output=True, text=True)
            self.assertEqual(result.returncode, 1)
            self.assertIn('Wrong original 2.12 native image', result.stderr)
            self.assertNotIn('Traceback', result.stderr)
            self.assertFalse(output.exists())
            protected = command.copy()
            protected[protected.index('--output') + 1] = str(ROOT / 'local/invented-protected-output.json')
            refused = subprocess.run(protected, capture_output=True, text=True)
            self.assertEqual(refused.returncode, 1)
            self.assertIn('Output must be outside', refused.stderr)
            self.assertFalse((ROOT / 'local/invented-protected-output.json').exists())


if __name__ == '__main__':
    unittest.main()
