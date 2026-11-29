"""Invented resources exercise the 2.12 character extractor without original data or executable bytes."""
import hashlib
import importlib.util
import json
from pathlib import Path
import struct
import sys
import unittest

from test_reflective_zrb import field, nested, obj
import test_v212_bootstrap_extraction as bootstrap_tests
from test_v212_bootstrap_extraction import integer, enum, vector

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'tools/extraction'))


def token(name, value):
    return field(name, 'util::Token', struct.pack('>I', value))


def boolean(name, value):
    return field(name, 'bool', bytes([value]))


def tokens(name, *values):
    return field(name, 'ztl::vector', struct.pack('>II', 1, len(values)) + b''.join(struct.pack('>I', v) for v in values))


def side(available, equipment=()):
    fields = [boolean('Available', available)]
    if equipment:
        fields.append(tokens('Equipment', *equipment))
    return nested(obj('MagCharacterSkillData', *fields))


def skill(identity, parent=0, prerequisite=0, cost=1, level=0, equipment=(), unavailable=None):
    sides = [field(name, 'object', side(unavailable != faction, equipment))
             for faction, name in enumerate(('Green', 'Black', 'Red'))]
    return obj('MagCharacterSkill', enum('Category', 1), token('ParentSkill', parent), integer('Cost', cost), *sides,
               token('SkillID', identity), token('SkillPrerequisite', prerequisite), integer('LevelPrerequisite', level),
               field('SkillLevel', 'uint32', struct.pack('>I', 1)), boolean('Mainline', 1))


class CharacterExtractionTests(unittest.TestCase):
    def setUp(self):
        spec = importlib.util.spec_from_file_location('v212_character', ROOT / 'tools/extraction/extract-retail-v212-character.py')
        self.api = importlib.util.module_from_spec(spec)
        sys.modules[spec.name] = self.api
        spec.loader.exec_module(self.api)
        base = bootstrap_tests.BootstrapExtractionTests('setUp')
        base.setUp()
        self.base = base
        self.equipment_token = 123  # The shared-bank item (wire 0) in the bootstrap fixture.
        self.rows = [skill(101, cost=0, equipment=(self.equipment_token, 0x0bad0bad)), skill(102), skill(103, parent=102),
                     skill(104, parent=102, prerequisite=103, level=2), skill(105, unavailable=2)]
        self.inputs = self.with_skills(self.rows)

    def with_skills(self, rows, fees=(1000, 3000)):
        table = obj('MagCharacterSkillTable',
                    field('ReSpec', 'ztl::vector', vector(*(obj('MagCharacterSkillReSpec', integer('Points', fee)) for fee in fees))),
                    field('Skills', 'ztl::vector', vector(*rows)))
        return dict(self.base.inputs, headers=self.base.inputs['headers'] + table)

    def spec(self, inputs):
        sources = {key: hashlib.sha256(inputs[key]).hexdigest() for key in ('headers', 'classes', 'equipment')}
        return self.api.bootstrap.SourceSpec('synthetic-character', self.base.spec.engine, sources, (1, 1, 1, 1), 4, 3, 3)

    def render(self, inputs, count=5):
        return self.api.render(inputs, self.spec(inputs), skill_count=count)

    def test_projects_trees_starter_grants_and_training(self):
        outputs = self.render(self.inputs)
        self.assertEqual(sorted(outputs), ['retail-v212-lobby-armory.json', 'retail-v212-lobby-profile.json',
                                           'retail-v212-lobby-progression.json', 'retail-v212-lobby-skills.json'])
        skills = json.loads(outputs['retail-v212-lobby-skills.json'])
        self.assertEqual((skills['schema_version'], skills['rules'], skills['respec_fees']), (3, 'parent-tree', [1000, 3000]))
        rows = skills['skills']
        self.assertEqual([row['ordinal'] for row in rows], [0, 1, 2, 3, 4])
        self.assertEqual([(row['parent'], row['prerequisite'], row['level_prerequisite'], row['cost']) for row in rows],
                         [(None, None, 0, 0), (None, None, 0, 1), (1, None, 0, 1), (1, 2, 2, 1), (None, None, 0, 1)])
        self.assertEqual([side['available'] for side in rows[4]['factions']], [True, True, False])
        self.assertEqual([side['equipment_bits'] for side in rows[0]['factions']], [[0]] * 3)
        self.assertEqual(list(skills['equipment_tokens_without_item_ids']), ['0x0bad0bad'])
        armory = json.loads(outputs['retail-v212-lobby-armory.json'])
        for faction in armory['factions']:
            self.assertEqual(faction['skill_ids'], [0])
            self.assertEqual(faction['available_item_bits'], [0, 50])
        progression = json.loads(outputs['retail-v212-lobby-progression.json'])
        self.assertEqual(progression['training_completion']['completed_flag_mask'], 1)
        manifest = json.loads(outputs['retail-v212-lobby-profile.json'])
        self.assertEqual(manifest['format'], 'mag-retail-v212-lobby-v1')
        self.assertEqual(manifest['policy']['starter_skills'], [0])
        self.assertFalse(manifest['policy']['gameplay_worlds'])
        for entry in manifest['catalogs'].values():
            self.assertEqual(hashlib.sha256(outputs[entry['file']]).hexdigest(), entry['sha256'])
        self.assertEqual(outputs, self.render(self.inputs))
        # Every member name must be packable into a private data bundle.
        spec = importlib.util.spec_from_file_location('mag_data_bundle', ROOT / 'charts/mag-recomp-server/files/data_bundle.py')
        bundle = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(bundle)
        for name in outputs:
            self.assertEqual(bundle.safe_path(name), name)

    def test_bad_tables_fail_closed(self):
        cases = {
            'count': (self.rows, 6),
            'duplicate identity': (self.rows[:4] + [skill(102)], 5),
            'unresolved parent': (self.rows[:4] + [skill(105, parent=999)], 5),
            'self parent': (self.rows[:4] + [skill(105, parent=105)], 5),
            'cycle': ([self.rows[0], skill(102, parent=103), skill(103, parent=102)] + self.rows[3:], 5),
            'costly starter': ([skill(101, cost=1)] + self.rows[1:], 5),
            'second free skill': (self.rows[:4] + [skill(105, cost=0)], 5),
            'level out of range': (self.rows[:4] + [skill(105, level=3)], 5),
            'foreign faction equipment': (self.rows[:4] + [skill(105, equipment=(0x40b2f2a5,))], 5),
        }
        for name, (rows, count) in cases.items():
            with self.subTest(name), self.assertRaises(ValueError):
                self.render(self.with_skills(rows), count)
        with self.assertRaises(ValueError):
            self.render(self.with_skills(self.rows, fees=()))
        with self.assertRaises(ValueError):  # Source identities are still pinned.
            self.api.render(self.inputs, self.base.spec, skill_count=5)


if __name__ == '__main__':
    unittest.main()
