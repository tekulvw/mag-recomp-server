"""SYNTHETIC contracts for projectors that read 2.12 engine constants through native witnesses.

Engines are invented ELF images from test_native_matcher; the 2.12 identity is repinned to
them locally. No original bytes are used.
"""
import copy
import hashlib
import importlib.util
import json
from pathlib import Path
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
TOOLS = ROOT / 'tools/extraction'
sys.path.insert(0, str(TOOLS))
sys.path.insert(0, str(ROOT / 'tests'))
import source_sets  # noqa: E402
import test_native_matcher as synthetic  # noqa: E402
import native_matcher as nm  # noqa: E402


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def load(name):
    spec = importlib.util.spec_from_file_location('synthetic_' + name.replace('-', '_'), TOOLS / (name + '.py'))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class PortedProjectorTests(unittest.TestCase):
    """Projectors that read engine constants take the 2.12 ones from the native witnesses."""

    def setUp(self):
        self.saved = copy.deepcopy(source_sets.SOURCE_SETS)

    def tearDown(self):
        source_sets.SOURCE_SETS.clear()
        source_sets.SOURCE_SETS.update(self.saved)

    def witnesses(self, engine, section, values, places=None, status='complete'):
        return {'format': 'mag_retail_native_witnesses', 'schema_version': 1, 'application_id': 20231,
                'retail_elf_sha256': engine, 'native_map_sha256': 'e' * 64,
                'sections': {section: {'status': status, 'values': values, 'places': places or {},
                                       'unmapped': [] if status == 'complete' else ['minimum_damage_exclusive'],
                                       'changed_from_v1': []}}}

    def rules(self, archive):
        modifier = {'CharacterLeadershipModifier': {'Modifier': 'kCharModAutoHeal', 'ModifierValue': 2}}
        levels = {f'CharacterLeadershipAbilityLevel{i}': {'CharacterLeadershipAbilityLevel': {
            'Name': f'Invented{i}', 'LeadershipModifiers': {} if i == 0 else {'CharacterLeadershipModifier0': modifier}}}
            for i in range(4)}
        return {'schema_version': 1, 'application_id': 20231, 'source_archive_sha256': archive,
                'resources': {'scripts/character_leadership_abilities.zpr': {'sha256': 'd' * 64, 'parameters': {
                    'CharacterLeadershipAbilityTable': {'MaxSeparationRange': 15, 'LeadershipAbilityLevels': levels}}}}}

    def test_leadership_takes_2_12_timings_only_from_2_12_witnesses(self):
        tool = load('project-retail-leadership-passives')
        engine = source_sets.identity('retail-v2.12', 'engine')
        archive = source_sets.identity('retail-v2.12', 'game_archive')
        native = self.witnesses(engine, 'leadership', {'refresh_hold_ms': 2500, 'removal_grace_ms': 750})
        result = tool.project(self.rules(archive), native, 'retail-v2.12')
        self.assertEqual((result['refresh_hold_ms'], result['removal_grace_ms']), (2500, 750))
        v1_witness = {'schema_version': 1, 'application_id': 20231, 'consumer_constants':
                      {'refresh_hold_ms': 3000, 'removal_grace_ms': 1000},
                      'retail_elf_sha256': source_sets.identity('retail-v1.0', 'engine')}
        with self.assertRaisesRegex(ValueError, 'native witness document'):
            tool.project(self.rules(archive), v1_witness, 'retail-v2.12')
        with self.assertRaisesRegex(ValueError, 'not from the retail-v1.0 game archive'):
            tool.project(self.rules(archive), v1_witness, 'retail-v1.0')
        v1_archive = source_sets.identity('retail-v1.0', 'game_archive')
        self.assertEqual(tool.project(self.rules(v1_archive), v1_witness, 'retail-v1.0')['refresh_hold_ms'], 3000)
        native['sections']['leadership']['status'] = 'incomplete'
        native['sections']['leadership']['unmapped'] = ['removal_grace_ms']
        with self.assertRaisesRegex(ValueError, 'No confident 2.12 counterpart for leadership: removal_grace_ms'):
            tool.project(self.rules(archive), native, 'retail-v2.12')

    def test_blast_rereads_2_12_places_from_the_engine(self):
        old, new = synthetic.images()
        source_sets.SOURCE_SETS['retail-v2.12']['roles']['engine']['sha256'] = sha(new)
        tool = load('project-character-blast-rules')
        image = nm.Image(new)
        toc_place = '00010814'
        places = {'armor_rating_reduction': {'v212_instruction': toc_place,
                                             'v212_address': f'{image.toc_reference(0x10814):08x}'},
                  'armor_prevention_reduction': {'v212_instruction': toc_place,
                                                 'v212_address': f'{image.toc_reference(0x10814):08x}'},
                  'hit_location': {'v212_instruction': '0001082c'}, 'damage_type': {'v212_instruction': '0001082c'}}
        values = {'armor_rating_reduction': 3.0, 'armor_prevention_reduction': 3.0, 'hit_location': 9, 'damage_type': 9}
        raw = json.dumps(self.witnesses(sha(new), 'blast', values, places)).encode()
        result = tool.project_v212(new, raw)
        self.assertEqual(result['character_damage'], values)
        self.assertEqual(result['provenance']['original_retail_elf_sha256'], sha(new))
        values['damage_type'] = 10
        with self.assertRaisesRegex(ValueError, 'native_witness_engine_disagreement:damage_type'):
            tool.project_v212(new, json.dumps(self.witnesses(sha(new), 'blast', values, places)).encode())
        with self.assertRaisesRegex(ValueError, 'not the retail-v2.12 source'):
            tool.project_v212(old, raw)

    def test_falling_refuses_when_2_12_has_no_counterpart(self):
        _, new = synthetic.images()
        source_sets.SOURCE_SETS['retail-v2.12']['roles']['engine']['sha256'] = sha(new)
        tool = load('extract-retail-falling-damage')
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'engine').write_bytes(new)
            (root / 'witnesses.json').write_text(json.dumps(self.witnesses(
                sha(new), 'falling', {'jump_fall_state': 1}, status='incomplete')))
            with self.assertRaisesRegex(ValueError, 'No confident 2.12 counterpart for falling: minimum_damage_exclusive'):
                tool.produce_v212(root / 'engine', root / 'archive', root / 'witnesses.json')


    def test_vehicle_collision_rereads_2_12_operands_and_refuses_gaps(self):
        from test_native_projectors import archive_bytes
        _, new = synthetic.images(new_value=3.0, new_immediate=5)
        source_sets.SOURCE_SETS['retail-v2.12']['roles']['engine']['sha256'] = sha(new)
        tool = load('extract-retail-vehicle-collision')
        image = nm.Image(new)
        cell = f'{image.toc_reference(0x10814):08x}'
        places = {'recent_exit_grace_ms': {'v212_instruction': '00010608'},
                  'motion_freshness_ms': {'v212_instruction': '00010608'},
                  'damage_type': {'v212_instruction': '0001082c'},
                  'damage_source_type': {'v212_instruction': '00010608'},
                  'catastrophic_damage_hp': {'v212_instruction': '00010814', 'v212_address': cell},
                  'minimum_motion_interval_ms': {'v212_address': cell}}
        values = {'recent_exit_grace_ms': 3, 'motion_freshness_ms': 3, 'damage_type': 5,
                  'damage_source_type': 3, 'catastrophic_damage_hp': 3.0, 'minimum_motion_interval_ms': 3.0}
        zpr = b'Invented = { VehicleCollisionDamageMinVelocity = "4", VehicleCollisionDamageFactor = "21" }'
        game = archive_bytes({tool.MEMBER: zpr})
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'engine').write_bytes(new)
            (root / 'game').write_bytes(game)
            witnesses = root / 'witnesses.json'
            witnesses.write_text(json.dumps(self.witnesses(sha(new), 'vehicle_collision', values, places)))
            with self.assertRaisesRegex(ValueError, 'game_archive: input is not the retail-v2.12 source'):
                tool.produce_v212(root / 'engine', root / 'game', witnesses)
            source_sets.SOURCE_SETS['retail-v2.12']['roles']['game_archive']['sha256'] = sha(game)
            result = tool.produce_v212(root / 'engine', root / 'game', witnesses)
            self.assertEqual([result[key] for key in values], list(values.values()))
            self.assertEqual((result['minimum_velocity_mps'], result['damage_per_mps']), (4, 21))
            self.assertEqual(result['source_build'], 'retail')
            self.assertEqual(result['provenance']['retail_elf_sha256'], sha(new))
            self.assertEqual(result['provenance']['source_set'], 'retail-v2.12')
            witnesses.write_text(json.dumps(self.witnesses(sha(new), 'vehicle_collision',
                                                           dict(values, damage_type=6), places)))
            with self.assertRaisesRegex(ValueError, 'disagrees with the 2.12 engine: damage_type'):
                tool.produce_v212(root / 'engine', root / 'game', witnesses)
            incomplete = self.witnesses(sha(new), 'vehicle_collision', values, places, status='incomplete')
            incomplete['sections']['vehicle_collision']['unmapped'] = ['catastrophic_damage_hp']
            witnesses.write_text(json.dumps(incomplete))
            with self.assertRaisesRegex(ValueError, 'No confident 2.12 counterpart for vehicle_collision'):
                tool.produce_v212(root / 'engine', root / 'game', witnesses)


def filter_engines():
    """Invented setup functions enabling layer pairs through one enable function."""
    toc = synthetic.DATA + 0x8000

    def setup(base, enable, pairs, scratch):
        words = [synthetic.stdu(0x80), synthetic.MFLR, synthetic.add(scratch, 3, 3)]
        for a, b in pairs:
            words += [0x38800000 | a, 0x38a00000 | b, synthetic.bl(base + 4 * (len(words) + 2), enable)]
        return words + [synthetic.BLR]

    enable_body = [synthetic.add(9, 3, 4), synthetic.add(10, 9, 5), synthetic.mullw(9, 9, 10), synthetic.BLR]
    pairs = [(1, 2), (3, 3), (31, 4)]
    old = synthetic.elf([(0x10100, setup(0x10100, 0x10400, pairs, 9)), (0x10400, enable_body)], {}, toc)
    new = synthetic.elf([(0x10200, setup(0x10200, 0x10600, pairs + [(5, 6)], 11)), (0x10600, enable_body)], {}, toc)
    return old, new


class CollisionFilterTests(unittest.TestCase):
    def setUp(self):
        self.saved = copy.deepcopy(source_sets.SOURCE_SETS)
        self.tool = load('project-retail-collision-filter-rows')

    def tearDown(self):
        source_sets.SOURCE_SETS.clear()
        source_sets.SOURCE_SETS.update(self.saved)

    def test_rows_set_layer_zero_and_both_directions(self):
        rows = self.tool.rows_from_pairs([(1, 2), (3, 3)])
        self.assertEqual(rows[0], 0xffffffff)
        self.assertEqual(rows[1], 0b101)
        self.assertEqual(rows[2], 0b11)
        self.assertEqual(rows[3], 0b1001)
        self.assertEqual(rows[20], 1)
        with self.assertRaisesRegex(ValueError, 'out of range'):
            self.tool.rows_from_pairs([(1, 32)])

    def test_2_12_rows_come_from_the_mapped_setup_and_report_new_pairs(self):
        old, new = filter_engines()
        source_sets.SOURCE_SETS['retail-v1.0']['roles']['engine']['sha256'] = sha(old)
        source_sets.SOURCE_SETS['retail-v2.12']['roles']['engine']['sha256'] = sha(new)
        mapping = nm.Matcher(nm.Image(old), nm.Image(new)).run({'functions': [
            {'name': 'collision.filter_setup', 'v1_address': '00010100'},
            {'name': 'collision.filter_enable', 'v1_address': '00010400'}]})
        result = self.tool.project(new, 'retail-v2.12', json.dumps(mapping).encode())
        self.assertEqual(result['enable_pairs'], [[1, 2], [3, 3], [31, 4], [5, 6]])
        self.assertEqual(result['provenance']['setup_function'], '00010200')
        self.assertEqual(result['filter_rows'][5], 1 | 1 << 6)
        with self.assertRaisesRegex(ValueError, 'retail-v2.12 source'):
            self.tool.project(old, 'retail-v2.12', json.dumps(mapping).encode())
        weak = copy.deepcopy(mapping)
        weak['functions'][0]['confidence'] = 'low'
        with self.assertRaisesRegex(ValueError, 'confidence for collision.filter_setup is low'):
            self.tool.project(new, 'retail-v2.12', json.dumps(weak).encode())
        moved = copy.deepcopy(mapping)
        moved['functions'][1]['v212']['start'] = '00010200'
        with self.assertRaisesRegex(ValueError, 'do not call the mapped enable function'):
            self.tool.project(new, 'retail-v2.12', json.dumps(moved).encode())


if __name__ == '__main__':
    unittest.main()
