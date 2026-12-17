"""SYNTHETIC raw pool census snapshots: the offline objective trigger order decoder.

Bodies, handles and tokens are invented; no game data is used.
"""
import json
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
TOOL = ROOT / 'tools/extraction/decode-v212-census-triggers.py'
D = runpy.run_path(str(TOOL))
J = runpy.run_path(str(ROOT / 'tools/extraction/join-v212-pool-census.py'))
MAP = 'mag_test_final'
LABEL = f'dom/{MAP}/{MAP}-Valor'
TRIGGER_FAMILY = 30
OBJ = [0x11110001, 0x11110002, 0x11110003]
# Authored order a0, a1 for objective 0 and b0 for objective 1; objective 2 has no triggers.
TRIG = {'a0': 0x22220001, 'a1': 0x22220002, 'b0': 0x22220003}


def h(value):
    return f'0x{value:08x}'


def authored():
    return {'format': 'mag_v212_authored_entities', 'schema_version': 1, 'map_name': MAP,
            'source': {'source_set': 'retail-v2.12'},
            'objectives': [
                {'token': h(OBJ[0]), 'class': 'ObjectiveSecureAndHoldProperties',
                 'triggers': [h(TRIG['a0']), h(TRIG['a1'])]},
                {'token': h(OBJ[1]), 'class': 'ObjectiveSecureAndHoldProperties', 'triggers': [h(TRIG['b0'])]},
                {'token': h(OBJ[2]), 'class': 'ObjectiveDemolitionStructuralProperties'}],
            'spawns': [{'token': h(0x33330001)}]}


def body(words, size=256):
    raw = bytearray(size)
    for offset, value in words:
        raw[offset:offset + 4] = value.to_bytes(4, 'big')
    return raw.hex()


def snapshot(salt=1, trigger_offset=0x40, order=('a1', 'a0'), link_offset=None):
    """One raw snapshot. Handles are `index << 16 | salt` and differ per process (salt)."""
    handle = lambda index: index << 16 | salt  # noqa: E731
    trigger_rows = []
    for slot, name in enumerate(('a0', 'a1', 'b0')):
        owner = 0 if name.startswith('a') else 1
        words = [] if link_offset is None else [(link_offset, handle(100 + owner))]
        trigger_rows.append({'slot': slot, 'object_id': h(TRIGGER_FAMILY << 24 | 0x800000 | slot),
                             'token': h(TRIG[name]), 'fields': {'handle': handle(200 + slot)},
                             'prefix_hex': body(words)})
    slot_of = {'a0': 0, 'a1': 1, 'b0': 2}
    objective_words = [
        [(trigger_offset + 4 * i, handle(200 + slot_of[name])) for i, name in enumerate(order)],
        [(trigger_offset, handle(200 + slot_of['b0']))],
        []]
    objective_rows = [{'slot': slot, 'object_id': h(13 << 24 | 0x800000 | slot), 'token': h(OBJ[slot]),
                       'fields': {'handle': handle(100 + slot)}, 'prefix_hex': body(objective_words[slot])}
                      for slot in range(3)]
    return {'format': 'mag_v212_pool_census', 'schema_version': 1,
            'image': {'elf_sha256': J['ENGINE_SHA']}, 'trigger': 'settled', 'label': LABEL,
            'families': [{'type': 13, 'configured': True, 'rows': objective_rows},
                         {'type': TRIGGER_FAMILY, 'configured': True, 'rows': trigger_rows}]}


def raw(doc):
    return json.dumps(doc).encode()


def decode(*snapshots):
    return D['decode']([(f's{i}.json', raw(doc)) for i, doc in enumerate(snapshots)], [('authored', raw(authored()))])


class TriggerDecoderTests(unittest.TestCase):
    def test_objective_bodies_give_a_consistent_order_across_joins(self):
        result = decode(snapshot(salt=1), snapshot(salt=9))
        self.assertEqual(result['trigger_family'], TRIGGER_FAMILY)
        self.assertEqual(result['trigger_token_matches'], {str(TRIGGER_FAMILY): 3})
        self.assertEqual(result['method'], 'objective_body_handles')
        self.assertEqual(result['orders'], {LABEL: {h(OBJ[0]): [h(TRIG['a1']), h(TRIG['a0'])],
                                                    h(OBJ[1]): [h(TRIG['b0'])], h(OBJ[2]): []}})
        self.assertEqual((result['evidence']['objective_bodies']['offset'],
                          result['evidence']['objective_bodies']['stride']), (0x40, 4))

    def test_inconsistent_bodies_leave_the_order_missing_and_report_trigger_links(self):
        # Joins disagree on the order, and the offsets differ: no order. Trigger bodies hold the
        # owning objective's handle at one offset: the links are reported as evidence.
        result = decode(snapshot(order=('a1', 'a0'), link_offset=0x10),
                        snapshot(salt=3, trigger_offset=0x80, order=('a0', 'a1'), link_offset=0x10))
        self.assertIsNone(result['method'])
        self.assertIsNone(result['orders'])
        problems = result['evidence']['objective_bodies']['problems']
        self.assertTrue(any('differs from another join' in problem for problem in problems))
        links = result['evidence']['trigger_bodies']
        self.assertTrue(links['consistent'])
        self.assertEqual(links['offsets'], [0x10])
        self.assertEqual(links['links'], {h(TRIG['a0']): h(OBJ[0]), h(TRIG['a1']): h(OBJ[0]),
                                          h(TRIG['b0']): h(OBJ[1])})

    def test_a_body_naming_other_triggers_than_authored_is_refused(self):
        doc = snapshot()
        doc['families'][0]['rows'][1]['prefix_hex'] = body([])
        result = decode(doc)
        self.assertIsNone(result['orders'])
        self.assertTrue(any('authored 1' in problem for problem in result['evidence']['objective_bodies']['problems']))

    def test_no_trigger_family_and_other_engines(self):
        doc = snapshot()
        for row in doc['families'][1]['rows']:
            row['token'] = h(0x55550000 + row['slot'])
        result = decode(doc)
        self.assertIsNone(result['trigger_family'])
        self.assertIsNone(result['orders'])
        doc = snapshot()
        doc['image']['elf_sha256'] = J['source_sets'].identity('retail-v1.0', 'engine')
        with self.assertRaisesRegex(ValueError, 'another engine image'):
            decode(doc)

    def test_joiner_uses_a_consistent_decoded_order(self):
        result = decode(snapshot(), snapshot(salt=5))
        orders = J['load_trigger_orders']([('order', raw(result))])
        client = {'format': 'mag_v212_pool_census_bindings', 'schema_version': 1, 'label': LABEL,
                  'source_image_sha256': J['ENGINE_SHA'], 'trigger': 'settled', 'consistent': True,
                  'row': {'mode': 'dom', 'map': MAP, 'profile_id': MAP + '-Valor',
                          'attack_faction': 0, 'defend_faction': 2},
                  'families': {
                      '13': {'family': 13, 'kind': 'objective', 'consistent': True,
                             'rows': [{'family': 13, 'slot': slot, 'packed_id': h(13 << 24 | 0x800000 | slot),
                                       'token': h(OBJ[slot])} for slot in range(3)],
                             'allocation': {'contiguous_from_zero': True, 'order': 'ascending_slot'}},
                      '39': {'family': 39, 'kind': 'spawn_point', 'consistent': True,
                             'rows': [{'family': 39, 'slot': 0, 'packed_id': h(39 << 24 | 0x800000),
                                       'token': h(0x33330001)}]}}}
        census = J['load_census'](raw(client))
        model = J['load_authored']([('authored', raw(authored()))], MAP)
        layer = J['join'](census, model, orders)['objective-slot-bindings']
        self.assertEqual(layer['trigger_index_basis'], 'census_handle_scan')
        self.assertEqual(layer['objects'][0]['triggers'], [{'token': h(TRIG['a1']), 'trigger_index': 0},
                                                           {'token': h(TRIG['a0']), 'trigger_index': 1}])
        without = J['join'](census, model)['objective-slot-bindings']
        self.assertEqual(without['trigger_index_basis'], 'authored_order')

    def test_cli(self):
        with tempfile.TemporaryDirectory() as directory:
            work = Path(directory)
            (work / 's.json').write_bytes(raw(snapshot()))
            (work / 'a.json').write_bytes(raw(authored()))
            result = subprocess.run([sys.executable, '-B', str(TOOL), '--snapshot', str(work / 's.json'),
                                     '--authored', str(work / 'a.json'), '--output', str(work / 'out.json')],
                                    capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(json.loads((work / 'out.json').read_text())['method'], 'objective_body_handles')


if __name__ == '__main__':
    unittest.main()
