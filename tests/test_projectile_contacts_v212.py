"""Synthetic checks of the 2.12 path of the projectile contact projector (no game files)."""
import hashlib
import json
from pathlib import Path
import runpy
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1] / 'tools/extraction'
TOOL = runpy.run_path(str(TOOLS / 'project-retail-acquisition-projectile-contacts.py'))
SETS = runpy.run_path(str(TOOLS / 'source_sets.py'))
MAP = 'mag_voz_final'  # identities only; no level data is read


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def encode(value):
    return json.dumps(value).encode()


class ContactsV212Test(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.packs = Path(self.temp.name)
        pairs = [[23, 9], [14, 23], [5, 6]]
        rows = [0] * 32
        rows[23] = 1 | 1 << 9 | 1 << 14
        self.filters = {'format': 'mag_retail_collision_filter_rows', 'enable_pairs': pairs, 'filter_rows': rows,
                        'provenance': {'source_set': 'retail-v2.12',
                                       'retail_elf_sha256': SETS['identity']('retail-v2.12', 'engine')}}
        resources = []
        for source, parts, tag in (('1' * 64, ['b-part', 'a-part'], 9), ('2' * 64, ['c-part'], 29)):
            raw = encode({'instances': [{'id': part} for part in parts]})
            (self.packs / f'{source}.json').write_bytes(raw)
            resources.append({'source_sha256': source, 'neutral_sha256': sha(raw), 'collision_tag': tag})
        self.index = {'map': MAP, 'level_archive_sha256': SETS['identity']('retail-v2.12', 'level:' + MAP),
                      'physics_sha256': '3' * 64, 'resources': {'t1': resources, 't2': resources[:1]}}
        self.world = {'metadata': {'map_name': MAP, 'build': 'retail-bcus98110-02.12',
                                   'provenance': ['Original CLV SHA256 ' + SETS['level_clv']('retail-v2.12', MAP)]}}
        self.dynamic = {'format': 'mag_dynamic_bodies'}

    def tearDown(self):
        self.temp.cleanup()

    def run_tool(self, mode='acquisition', hulks=None, helo=None, **changes):
        inputs = {**dict(filters=self.filters, world=self.world, dynamic=self.dynamic, index=self.index), **changes}
        return TOOL['project_v212'](MAP, mode, encode(inputs['filters']), encode(inputs['world']),
                                    encode(inputs['dynamic']), encode(inputs['index']), self.packs,
                                    hulks, helo)

    def test_acquisition_contacts_derive_from_2_12_inputs(self):
        result, proof = self.run_tool()
        self.assertEqual(result['filter_row23'], 1 | 1 << 9 | 1 << 14)
        self.assertEqual([row['binding']['part_ids'] for row in result['sequence']], [['a-part', 'b-part'], ['c-part']])
        self.assertEqual(result['sequence'][1]['contact'], {'root_filter_info': 29, 'child_filter_info': 0,
                                                           'convex_radius': 0.0})
        self.assertEqual(result['proof_sha256'], sha(proof))
        self.assertEqual(result['mode'], 1)
        self.assertEqual(result['retail_elf_sha256'], SETS['identity']('retail-v2.12', 'engine'))

    def test_inconsistent_or_v1_inputs_are_refused(self):
        rows = list(self.filters['filter_rows'])
        rows[23] = 1
        with self.assertRaisesRegex(ValueError, 'row 23'):
            self.run_tool(filters=dict(self.filters, filter_rows=rows))
        with self.assertRaises(ValueError):
            self.run_tool(filters=dict(self.filters, provenance={'source_set': 'retail-v1.0'}))
        with self.assertRaises(ValueError):
            self.run_tool(world={'metadata': dict(self.world['metadata'], build='retail-bcus98110-01.00')})
        (self.packs / ('1' * 64 + '.json')).write_bytes(b'{"instances": []}')
        with self.assertRaisesRegex(ValueError, 'neutral'):
            self.run_tool()

    def test_domination_adds_hospital_and_helo_rows(self):
        hulks = encode({'factions': {str(f): {'operational': {
            'layer': 22, 'packfile_sha256': str(f + 4) * 64, 'body_local': {'id': f'hospital-operational-{f}'}}}
            for f in range(3)}})
        helo = encode({'collision_layer': 22, 'variants': {label: {
            'packfile_sha256': str(i + 7) * 64, 'body_local': [{'shape_id': f'shape-{i}'}]}
            for i, label in enumerate(('Valor', 'Raven', 'SVER'))}})
        result, _ = self.run_tool('domination', hulks, helo)
        self.assertEqual(result['schema'], 'mag_domination_projectile_contacts_v1')
        self.assertNotIn('mode', result)
        self.assertNotIn('filter_row23', result)  # the worker's Domination form refuses unknown fields
        self.assertEqual([row['binding']['part_ids'] for row in result['hospital']],
                         [['hospital-operational-0'], ['hospital-operational-1'], ['hospital-operational-2']])
        self.assertEqual(result['helo'][2]['binding']['asset_sha256'], sha(helo))
        without, _ = self.run_tool('domination', hulks)  # a configuration without helicopters has no Helo bodies
        self.assertEqual((without['hospital'], without['helo']), (result['hospital'], []))
        with self.assertRaises(ValueError):
            self.run_tool('domination')


if __name__ == '__main__':
    unittest.main()
