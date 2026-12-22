"""SYNTHETIC checks of tools/extraction/v212_vehicle_slots.py: invented points, slots and tokens only.

Real identities appear only as the pinned source-set strings the tool compares against.
"""
import copy
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1] / 'tools/extraction'
sys.path.insert(0, str(TOOLS))
import source_sets  # noqa: E402
import v212_vehicle_slots as SLOTS  # noqa: E402

V212 = source_sets.V212
MAP = 'mag_voz_final'
# (token, authored spawn type, family-39 slot): types interleave and no order but the slot is ascending.
POINTS = [(0x900, 3, 11), (0x901, 9, 1), (0x902, 7, 57), (0x903, 3, 23), (0x904, 8, 34), (0x905, 8, 30),
          (0x906, 4, 12), (0x907, 0, 2), (0x908, 5, 27)]


def h(value):
    return f'0x{value:08x}'


def raw(value):
    return json.dumps(value).encode()


def authored(points=POINTS, map_name=MAP):
    return {'map': {'map': map_name},
            'source': {'archive_sha256': source_sets.identity(V212, source_sets.level_role(map_name)),
                       'clv_sha256': source_sets.level_clv(V212, map_name)},
            'points': [{'name_token': h(name), 'spawn_type': kind, 'active': kind != 9,
                        'vehicle_type_token': '' if kind == 0 else h(0x7000 + kind)} for name, kind, _ in points]}


def spawn_layer(points=POINTS, profile='mode1-attack0-defend2', links=(), pools=None, foreign=(), map_name=MAP):
    """A census spawn layer; `links` are (spawn token, spawn slot, family, slot) the client recorded."""
    pools = {1: [], 2: [], 14: []} if pools is None else pools
    report = [{'family': family, 'name': name, 'slots': pools.get(family, []), 'unread': [], 'reason': 'synthetic',
               'server_named': len(pools.get(family, [])),
               'not_server_named': [{'slot': slot} for number, slot in foreign if number == family]}
              for family, name in ((1, 'ground'), (2, 'helo'), (14, 'emplacement'))]
    return {'format': 'mag_v212_spawn_pool_bindings', 'schema_version': 1, 'map_name': map_name,
            'row': {'mode': 'acquisition', 'attacking_faction': 0, 'defending_faction': 2, 'profile_id': profile},
            'source': {'engine_sha256': source_sets.identity(V212, 'engine'), 'census_sha256': ['c' * 64],
                       'authored_sha256': {'spawns': ['d' * 64]}, 'qualification': 'v212_pool_census',
                       'joiner': 'tools/extraction/join-v212-pool-census.py'},
            'client_entity_family': 39, 'index_basis': 'slot', 'pool_order_equals_index': None,
            'points': sorted(({'token': h(name), 'index': slot, 'slot': slot, 'active': None,
                               'packed_id': h(39 << 24 | 0x800000 | slot)} for name, _, slot in points),
                             key=lambda row: row['index']),
            'server_created': report,
            'link_snapshots': [{'phase': 'mission_late', 'offset_ms': 60000}],
            'server_links': [{'spawn_token': h(name), 'spawn_slot': spawn, 'family': family, 'slot': slot,
                              'server_named': True} for name, spawn, family, slot in links]}


def numbering(map_name, points, **first_index):
    """A numbering layer for invented points [(token, spawn type, family-39 slot, vehicle type token)]."""
    families = {}
    for name, rule in SLOTS.FAMILIES.items():
        first = first_index.get(name, 0)
        rows = sorted((row for row in points if row[1] in rule['spawn_types']), key=lambda row: row[2])
        families[name] = dict(rule, first_index=first, entries=[
            {'index': index, 'object_id': SLOTS.object_id(rule['client_entity_family'], index),
             'spawn_token': h(token), 'spawn_slot': slot, 'spawn_type': kind, 'authored_active': True,
             'vehicle_type_token': None if vehicle is None else h(vehicle)}
            for index, (token, kind, slot, vehicle) in enumerate(rows, first)])
    return {'format': SLOTS.LAYER, 'schema_version': 1, 'source_set': V212, 'map_name': map_name,
            'basis': 'server_rule', 'rule': {'id': SLOTS.RULE_ID, 'text': SLOTS.RULE_TEXT, 'lab_numbering': False},
            'source': {'engine_sha256': source_sets.identity(V212, 'engine'), 'authored_spawns_sha256': 'a' * 64,
                       'spawn_layers': [], 'v1_inputs': []}, 'families': families}


class VehicleSlotsTests(unittest.TestCase):
    def build(self, points=POINTS, layers=None, **first_index):
        return SLOTS.build(MAP, raw(authored(points)), [raw(layer) for layer in layers or [spawn_layer(points)]],
                           first_index)

    def test_rule_numbers_each_family_by_ascending_spawn_slot(self):
        layer = self.build()
        self.assertEqual({name: [(row['index'], row['spawn_slot'], row['spawn_type'], row['object_id'])
                                 for row in body['entries']] for name, body in layer['families'].items()},
                         {'ground': [(0, 1, 9, '0x01000000'), (1, 11, 3, '0x01000001'), (2, 23, 3, '0x01000002'),
                                     (3, 57, 7, '0x01000003')],
                          'helo': [(0, 12, 4, '0x02000000')],
                          'emplacement': [(0, 30, 8, '0x0e000000'), (1, 34, 8, '0x0e000001')]})
        self.assertEqual((layer['basis'], layer['source']['v1_inputs'], layer['rule']['lab_numbering']),
                         ('server_rule', [], False))
        self.assertEqual(layer['source']['authored_spawns_sha256'], SLOTS.sha(raw(authored())))
        self.assertIn('family-39 slot', layer['rule']['text'])
        self.assertEqual([SLOTS.FAMILIES[name]['capacity'] for name in ('ground', 'helo', 'emplacement')], [32, 8, 16])

    def test_numbering_is_the_same_for_every_row_and_input_order(self):
        rows = [spawn_layer(), spawn_layer(profile='mode1-attack1-defend2')]
        families = self.build(layers=rows)['families']
        self.assertEqual(families, self.build(layers=rows[:1])['families'])
        self.assertEqual(self.build(layers=rows), self.build(layers=rows[::-1]))
        shuffled = SLOTS.build(MAP, raw(authored(POINTS[::-1])), [raw(rows[0])])
        self.assertEqual(shuffled['families'], families)

    def test_build_refusals(self):
        moved = [(name, kind, 24 if name == 0x903 else slot) for name, kind, slot in POINTS]
        v1 = authored()
        v1['source']['archive_sha256'] = '0' * 64
        named = dict(authored(), note=source_sets.identity(source_sets.V1, 'engine'))
        v1_layer = spawn_layer()
        v1_layer['source']['engine_sha256'] = source_sets.identity(source_sets.V1, 'engine')
        many = [(0x2000 + n, 8, n) for n in range(17)]
        for message, authored_doc, layers, first in (
                ('different slots in two rows', authored(), [spawn_layer(), spawn_layer(moved, 'other')], {}),
                ('no spawn point 0x00000900', authored(), [spawn_layer(POINTS[1:])], {}),
                ('not the 2.12 level', v1, [spawn_layer()], {}),
                ('names the v1.0 input', named, [spawn_layer()], {}),
                ('not from the 2.12 engine', authored(), [v1_layer], {}),
                ('17 emplacement points from index 0 do not fit', authored(many), [spawn_layer(many)], {}),
                ('4 ground points from index 29 do not fit', authored(), [spawn_layer()], {'ground': 29}),
                ('first index outside', authored(), [spawn_layer()], {'helo': 8}),
                ('unknown family', authored(), [spawn_layer()], {'turret': 1}),
                ('client created emplacement entries itself', authored(), [spawn_layer(foreign=[(14, 3)])], {}),
                ('same spawn layer twice', authored(), [spawn_layer(), spawn_layer()], {}),
                ('no census spawn layer', authored(), [], {})):
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                SLOTS.build(MAP, raw(authored_doc), [raw(layer) for layer in layers], first)

    def test_reader_rechecks_the_rule_and_the_pool_ranges(self):
        layer = numbering(MAP, [(1, 3, 5, 9), (2, 7, 8, 9), (3, 8, 6, 9)])
        self.assertEqual(SLOTS.vehicle_slots(raw(layer), MAP)['families']['ground'][2]['index'], 1)
        cases = []

        def change(message, edit):
            broken = copy.deepcopy(layer)
            edit(broken)
            cases.append((message, broken))

        ground = lambda doc: doc['families']['ground']  # noqa: E731
        change('ground index', lambda d: ground(d).update(first_index=32, entries=[
            dict(row, index=32 + n) for n, row in enumerate(ground(d)['entries'])]))
        change('not consecutive', lambda d: ground(d)['entries'][1].update(index=0))
        change('not consecutive', lambda d: ground(d)['entries'][1].update(object_id='0x01800001'))
        change('does not follow the spawn slots', lambda d: ground(d)['entries'][1].update(spawn_slot=5))
        change('one spawn slot', lambda d: d['families']['emplacement']['entries'][0].update(spawn_slot=5))
        change('twice or for another family', lambda d: ground(d)['entries'][1].update(spawn_token='0x00000001'))
        change('twice or for another family', lambda d: ground(d)['entries'][1].update(spawn_type=8))
        change('other pool facts', lambda d: ground(d).update(capacity=64))
        change('expected a 2.12', lambda d: d.update(basis='v212_pool_census'))
        change('expected a 2.12', lambda d: d['source'].update(v1_inputs=['x']))
        change('names the v1.0 input', lambda d: d.update(note=source_sets.identity(source_sets.V1, 'engine')))
        for message, broken in cases:
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                SLOTS.vehicle_slots(raw(broken), MAP)
        with self.assertRaisesRegex(ValueError, "not 'mag_other'"):
            SLOTS.vehicle_slots(raw(layer), 'mag_other')

    def test_consumers_need_a_number_and_the_family_39_slot(self):
        slots = SLOTS.vehicle_slots(raw(numbering(MAP, [(1, 3, 5, 9), (2, 7, 8, 9)])), MAP)
        self.assertEqual({key: row['index'] for key, row in SLOTS.match(slots, 'ground', {2: 8}, 'x').items()}, {2: 1})
        with self.assertRaisesRegex(ValueError, 'no ground number for spawn 0x00000003'):
            SLOTS.match(slots, 'ground', {1: 5, 3: 9}, 'x')
        with self.assertRaisesRegex(ValueError, 'index 4, not the family-39 slot 5'):
            SLOTS.match(slots, 'ground', {1: 4}, 'x')

    def test_lab_numbering_moves_the_index_and_keeps_the_spawn_slot(self):
        lab, plain = self.build(ground=16, emplacement=8), self.build()
        self.assertTrue(lab['rule']['lab_numbering'])
        for name, shift in (('ground', 16), ('helo', 0), ('emplacement', 8)):
            pairs = list(zip(lab['families'][name]['entries'], plain['families'][name]['entries']))
            self.assertTrue(all(a['index'] == b['index'] + shift and a['spawn_slot'] == b['spawn_slot']
                                and a['spawn_token'] == b['spawn_token'] for a, b in pairs))

    def test_confirm_compares_the_client_links_with_the_numbering(self):
        slots = SLOTS.vehicle_slots(SLOTS.encode(self.build(ground=16)), MAP)
        good = [(0x901, 1, 1, 16), (0x900, 11, 1, 17), (0x903, 23, 1, 18), (0x902, 57, 1, 19), (0x905, 30, 14, 0),
                (0x904, 34, 14, 1)]
        pools = {1: [16, 17, 18, 19], 2: [], 14: [0, 1]}
        report = SLOTS.confirm(slots, raw(spawn_layer(links=good, pools=pools)))
        self.assertTrue(report['ok'])
        self.assertEqual((report['families']['ground']['linked_as_numbered'], report['families']['helo']), (4, {
            'numbered': 1, 'in_client_pool': 0, 'linked_as_numbered': 0, 'linked_otherwise': [],
            'client_slots_not_numbered': [], 'not_server_named': [], 'numbered_but_not_linked': [h(0x906)]}))
        swapped = [(0x901, 1, 1, 17), (0x900, 11, 1, 16), *good[2:]]
        report = SLOTS.confirm(slots, raw(spawn_layer(links=swapped, pools=pools)))
        self.assertEqual((report['ok'], [(row['client_slot'], row['numbered'])
                                         for row in report['families']['ground']['linked_otherwise']]),
                         (False, [(17, 16), (16, 17)]))
        report = SLOTS.confirm(slots, raw(spawn_layer(links=good, pools=pools | {1: [3, 16, 17, 18, 19]})))
        self.assertEqual((report['ok'], report['families']['ground']['client_slots_not_numbered']), (False, [3]))

    def test_cli_builds_checks_and_confirms(self):
        with tempfile.TemporaryDirectory() as directory:
            work = Path(directory)
            (work / 'authored').write_bytes(raw(authored()))
            (work / 'spawns').write_bytes(raw(spawn_layer(links=[(0x901, 1, 1, 0)], pools={1: [0]})))

            def run(step, *extra):
                return subprocess.run([sys.executable, '-B', str(TOOLS / 'v212_vehicle_slots.py'), '--source-set', V212,
                                       step, '--map', MAP, '--spawn-bindings', str(work / 'spawns'), *extra],
                                      capture_output=True, text=True)

            build = ('--authored-spawns', str(work / 'authored'), '--output', str(work / 'out'))
            done = run('build', *build)
            self.assertEqual(done.returncode, 0, done.stderr)
            self.assertEqual(json.loads(done.stdout)['counts'], {'ground': 4, 'helo': 1, 'emplacement': 2})
            self.assertEqual(run('build', *build, '--check').returncode, 0)
            self.assertIn('differs', run('build', *build, '--first-index', 'ground=16', '--check').stderr)
            self.assertIn('FAMILY=N', run('build', *build, '--first-index', 'ground').stderr)
            self.assertEqual(run('confirm', '--vehicle-slots', str(work / 'out')).returncode, 0)


if __name__ == '__main__':
    unittest.main()
