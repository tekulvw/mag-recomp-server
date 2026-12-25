"""SYNTHETIC raw pool census snapshots: the offline objective trigger array reader.

Bodies, handles and tokens are invented; no game data is used.
"""
import copy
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
MAP = 'mag_test_final'
LABEL = f'domination/test/{MAP}-Valor'
OBJ = [0x11110001, 0x11110002, 0x11110003]
# Objective 0 holds a0, a1; objective 1 holds b0; objective 2 has none.
TRIG = {'a0': 0x22220001, 'a1': 0x22220002, 'b0': 0x22220003}
OWNER = {'a0': 0, 'a1': 0, 'b0': 1}


def h(value):
    return f'0x{value:08x}'


def object_id(slot):
    return 13 << 24 | 0x800000 | slot


def hit(name, offset=404, index=0, depth=1, owner=None, vtable=0x01567ce8):
    body = bytearray(224)
    for at, value in ((0, vtable), (20, TRIG[name]), (172, object_id(OWNER[name] if owner is None else owner))):
        body[at:at + 4] = value.to_bytes(4, 'big')
    return {'offset': offset, 'depth': depth, 'index': index, 'handle': 7, 'object_hex': body.hex()}


def element(count, storage=None):
    """An objective's raw element body whose trigger vector holds `count` pointers."""
    body, begin = bytearray(420), 0x40001000 if count else 0
    for at, value in ((404, begin), (408, begin + 4 * count), (412, begin + 4 * (storage or count))):
        body[at:at + 4] = value.to_bytes(4, 'big')
    return body.hex()


def snapshot(*hits, trigger='settled', counts=(2, 1, 0)):
    """One raw snapshot; `hits` are the recorded trigger pointers of objectives 0, 1 and 2, `counts`
    the sizes of their trigger vectors."""
    hits = hits or ([hit('a0'), hit('a1', index=1)], [hit('b0')], [])
    return {'format': 'mag_v212_pool_census', 'schema_version': 1, 'image': {'elf_sha256': D['ENGINE_SHA']},
            'trigger': trigger, 'label': LABEL, 'families': [{'type': 13, 'configured': True, 'errors': [], 'rows': [
                {'slot': slot, 'object_id': h(object_id(slot)), 'token': h(OBJ[slot]), 'triggers': hits[slot],
                 'prefix_hex': element(counts[slot], 4)}
                for slot in range(3)]}]}


def raw(doc):
    return json.dumps(doc).encode()


def decode(*snapshots):
    return D['decode']([(f's{i}.json', raw(doc)) for i, doc in enumerate(snapshots)])


EXPECTED = {LABEL: {h(OBJ[0]): [h(TRIG['a0']), h(TRIG['a1'])], h(OBJ[1]): [h(TRIG['b0'])], h(OBJ[2]): []}}


class TriggerArrayTests(unittest.TestCase):
    def test_only_the_vector_at_404_up_to_its_end_counts(self):
        # Over-reads: a neighbour's trigger at a lower offset, more hits at a higher one, entries past the
        # end (one right behind it), a direct pointer at 404, and strays in an objective without triggers.
        noisy = snapshot(
            [hit('b0', offset=360, index=56), hit('a1', index=1), hit('a0'), hit('b0', index=63)],
            [hit('a0', offset=360, index=56), hit('b0'), hit('a0', offset=1560, index=62),
             hit('a1', offset=1560, index=63), hit('a0', depth=0), hit('a1', index=1)],
            [hit('b0', offset=1564, index=63), hit('b0', index=0)])
        result = decode(snapshot(), noisy)
        self.assertEqual((result['schema_version'], result['orders']), (2, EXPECTED))
        self.assertEqual(sorted(row['sha256'] for row in result['snapshots']),
                         sorted(D['sha'](raw(doc)) for doc in (snapshot(), noisy)))
        self.assertEqual((result['rule']['element_offset'], result['rule']['depth']), (404, 1))

    def test_the_observer_count_must_agree_with_the_element(self):
        counted = snapshot()
        for row, count in zip(counted['families'][0]['rows'], (2, 1, 0)):
            row['trigger_array'] = {'offset': 404, 'count': count}
        self.assertEqual(decode(counted)['orders'], EXPECTED)
        without_body = copy.deepcopy(counted)
        for row in without_body['families'][0]['rows']:
            del row['prefix_hex']
        self.assertEqual(decode(without_body)['orders'], EXPECTED)
        for change, message in (({'count': 1}, 'differs from the element body'),
                                ({'error': 'bounds'}, 'could not read the trigger array')):
            bad = copy.deepcopy(counted)
            bad['families'][0]['rows'][0]['trigger_array'].update(change)
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                decode(bad)

    def test_refusals(self):
        good = snapshot()
        foreign = snapshot([hit('a0'), hit('a1', index=1)], [hit('a1')], [])
        other = snapshot([hit('a1'), hit('a0', index=1)], [hit('b0')], [])
        bare = copy.deepcopy(good)
        del bare['families'][0]['rows'][0]['triggers'][0]['object_hex']
        old = copy.deepcopy(good)
        del old['families'][0]['rows'][2]['triggers']
        engine = copy.deepcopy(good)
        engine['image']['elf_sha256'] = '0' * 64
        empty = copy.deepcopy(good)
        empty['families'][0]['rows'] = []
        unbounded = copy.deepcopy(good)
        del unbounded['families'][0]['rows'][0]['prefix_hex']
        broken = copy.deepcopy(good)
        broken['families'][0]['rows'][0]['prefix_hex'] = element(2, 1)
        for docs, message in (
                ((unbounded,), 'no trigger array bounds'), ((broken,), 'invalid trigger array bounds'),
                ((snapshot(counts=(3, 1, 0)),), 'array entry 2 was not recorded'),
                ((foreign,), 'array entry 0 belongs to objective ID 0x0d800000'),
                ((snapshot([hit('a0', vtable=5)], [], []),), 'is not a trigger'),
                ((snapshot([hit('a0'), hit('a0', index=1)], [], []),), 'repeats in the array'),
                ((snapshot([hit('a0'), hit('a1')], [], []),), 'two trigger pointers at one array index'),
                ((good, other), 'differ from another snapshot'),
                ((bare,), 'body not captured'), ((old,), 'no recorded trigger pointers'),
                ((engine,), 'another engine image'), ((good, good), 'same snapshot twice'),
                ((empty,), 'no snapshot holds objectives')):
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                decode(*docs)
        # A loading snapshot without objectives is left out.
        self.assertEqual(len(decode(empty, good)['snapshots']), 1)

    def test_cli(self):
        with tempfile.TemporaryDirectory() as directory:
            work = Path(directory)
            (work / 's.json').write_bytes(raw(snapshot()))
            command = [sys.executable, '-B', str(TOOL), '--snapshot', str(work / 's.json'), '--output',
                       str(work / 'out.json')]
            done = subprocess.run(command, capture_output=True, text=True)
            self.assertEqual(done.returncode, 0, done.stderr)
            self.assertEqual(json.loads((work / 'out.json').read_text())['orders'], EXPECTED)


if __name__ == '__main__':
    unittest.main()
