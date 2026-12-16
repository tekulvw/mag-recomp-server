"""SYNTHETIC 2.12 pool census join: invented censuses and authored catalogs only.

Real identities appear only as the pinned source-set strings the joiner compares against.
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
TOOL = ROOT / 'tools/extraction/join-v212-pool-census.py'
J = runpy.run_path(str(TOOL))
V212 = 'retail-v2.12'
MAP = 'mag_test_final'


def h(value):
    return f'0x{value:08x}'


def packed(family, slot):
    return h(family << 24 | 0x800000 | slot)


def enum(value):
    return {'type': 'enum', 'raw_hex': 'deadbeef00000001' + '00000000' + f'{value:02x}'}


# Authored: objectives (one inactive, one never networked), two triggers, five spawns, a squad,
# a forward-spawn link, two supply placements, a field hospital, a helo point and a platoon.
OBJ = {'a': 0x11110001, 'b': 0x11110002, 'c': 0x11110003, 'ghost': 0x11110009}
TRIG = {'a0': 0x22220001, 'a1': 0x22220002}
SPAWN = {'s0': 0x33330001, 's1': 0x33330002, 'fwd': 0x33330003, 'hosp': 0x33330004, 'helo': 0x33330005}
SUPPLY = {'p0': 0x44440001, 'p1': 0x44440002}
PLATOON = 0x55550001
HELO_TYPE = 0x66660001


def neutral():
    return {
        'format': 'mag_v212_authored_entities', 'schema_version': 1, 'map_name': MAP,
        'source': {'source_set': V212},
        'objectives': [
            {'token': h(OBJ['a']), 'class': 'ObjectiveSecureAndHoldProperties', 'initial_state': 1, 'active': True,
             'fsp_type': 1, 'triggers': [h(TRIG['a0']), h(TRIG['a1'])]},
            {'token': h(OBJ['b']), 'class': 'ObjectiveSecureAndHoldProperties', 'initial_state': 1, 'active': True},
            {'token': h(OBJ['c']), 'class': 'ObjectiveDemolitionStructuralProperties', 'initial_state': 0,
             'active': False},
            {'token': h(OBJ['ghost']), 'class': 'ObjectiveSecureAndHoldProperties', 'initial_state': 0,
             'active': False},
        ],
        'spawns': [{'token': h(SPAWN[name]), 'team': team} for name, team in
                   (('s0', 0), ('s1', 1), ('fwd', 0), ('hosp', 1))]
        + [{'token': h(SPAWN['helo']), 'team': 0, 'vehicle_type_token': h(HELO_TYPE)}],
        'squads': [{'team': 0, 'platoon': 0, 'squad': 0, 'spawns': [h(SPAWN['s0']), h(SPAWN['fwd'])]}],
        'forward_spawns': [{'objective_token': h(OBJ['a']), 'spawn_token': h(SPAWN['fwd']), 'fsp_type': 1}],
        'supply': [{'token': h(SUPPLY['p0']), 'authored_order': 0}, {'token': h(SUPPLY['p1']), 'authored_order': 1}],
        'emplacements': [{'spawn_token': h(SPAWN['hosp'])}],
        'platoons': [{'token': h(PLATOON)}],
    }


def entry(family, slot, token, cls, creator='level_load', **extra):
    row = {'slot': slot, 'packed_id': packed(family, slot), 'token': None if token is None else h(token),
           'class': cls, 'created_by': creator}
    row.update(extra)
    return row


def family(name, entries, order=None):
    body = {'name': name, 'count': len(entries), 'entries': entries}
    if order is not None:
        body['registration_order'] = order
    return body


def loaded_phase(states=(0, 0, 0)):
    objectives = [
        entry(13, 2, OBJ['a'], 'ClientObjectiveSecureAndHold', active=True, network_state=states[0],
              triggers=[{'token': h(TRIG['a1']), 'index': 1}, {'token': h(TRIG['a0']), 'index': 0}]),
        entry(13, 0, OBJ['b'], 'ClientObjectiveSecureAndHold', active=True, network_state=states[1]),
        entry(13, 1, OBJ['c'], 'ClientObjectiveStructural', active=False, network_state=states[2]),
        entry(13, 3, None, 'ClientObjectiveScripted', creator='script', active=True, network_state=0),
    ]
    spawns = [entry(39, slot, SPAWN[name], 'SpawnPoint', active=True)
              for slot, name in ((0, 's1'), (1, 's0'), (2, 'fwd'), (3, 'hosp'), (4, 'helo'))]
    return {
        'phase': 'level_loaded',
        'families': {
            '13': family('objective', objectives, order=[packed(13, 1), packed(13, 3), packed(13, 2), packed(13, 0)]),
            '39': family('spawn', spawns),
            '45': family('supply', [entry(45, 7, SUPPLY['p1'], 'SupplyPoint', allocation_ordinal=0),
                                    entry(45, 9, SUPPLY['p0'], 'SupplyPoint', allocation_ordinal=1)]),
            '14': family('emplacement', [entry(14, 0, None, 'Emplacement', creator='dynamic', allocation_ordinal=0,
                                               links={'spawn_packed_id': packed(39, 3)})]),
            '11': family('platoon', [entry(11, 4, PLATOON, 'Platoon')]),
        },
        'spawn_pool_order': [packed(39, 1), packed(39, 0), packed(39, 2), packed(39, 3), packed(39, 4)],
        'squads': [{'squad_packed_id': packed(9, 0), 'squad_index': 0, 'team': 0, 'platoon': 0, 'squad': 0,
                    'spawn_points': [packed(39, 1), packed(39, 2)], 'category_zero': packed(39, 1),
                    'initial_objective': packed(13, 2)}],
    }


def started_phase():
    phase = loaded_phase(states=(3, 3, 1))
    phase['phase'] = 'mission_started'
    phase.pop('squads')
    return phase


def wave_phase():
    return {'phase': 'first_spawn_wave', 'families': {'2': family('helo', [
        entry(2, 0, None, 'HeloVehicle', creator='dynamic',
              links={'spawn_packed_id': packed(39, 4), 'vehicle_type_token': h(HELO_TYPE)})])}}


def census(mode='domination', phases=None, **row):
    return {
        'format': 'mag_v212_pool_census_bindings', 'schema_version': 1,
        'client': {'engine_sha256': J['ENGINE_SHA'], 'content_level': 489979, 'client_build': 'synthetic',
                   'capture_tool': 'synthetic', 'capture_tool_version': '0', 'lab_only': True},
        'captured_at': '2026-12-17T00:00:00Z',
        'map': {'name': MAP},
        'row': dict({'mode': mode, 'attacking_faction': 0, 'defending_faction': 2}, **row),
        'phases': phases if phases is not None else [loaded_phase(), started_phase(), wave_phase()],
        'unresolved': ['synthetic'],
    }


def raw(doc):
    return json.dumps(doc).encode()


def joined(doc=None, authored=None):
    census_doc = J['load_census'](raw(doc or census()))
    model = J['load_authored']([('authored', raw(authored or neutral()))], MAP)
    return J['join'](census_doc, model)


class PoolCensusJoinTests(unittest.TestCase):
    def test_objective_layer_binds_slots_triggers_order_and_startup(self):
        layer = joined()['objective-slot-bindings']
        self.assertEqual(layer['format'], 'mag_v212_objective_slot_bindings')
        self.assertEqual(layer['client_entity_family'], 13)
        self.assertEqual(layer['source']['qualification'], 'v212_pool_census')
        self.assertEqual(layer['source']['engine_sha256'], J['ENGINE_SHA'])
        self.assertEqual([(row['token'], row['object_index'], row['packed_id']) for row in layer['objects']],
                         [(h(OBJ['b']), 0, packed(13, 0)), (h(OBJ['c']), 1, packed(13, 1)),
                          (h(OBJ['a']), 2, packed(13, 2))])
        self.assertEqual(layer['objects'][2]['triggers'], [{'token': h(TRIG['a0']), 'trigger_index': 0},
                                                           {'token': h(TRIG['a1']), 'trigger_index': 1}])
        self.assertEqual(layer['trigger_index_basis'], 'census')
        self.assertEqual(layer['unbound_authored_tokens'], [h(OBJ['ghost'])])
        self.assertEqual(layer['unauthored_entries'], [{'index': 3, 'packed_id': packed(13, 3),
                                                        'class': 'ClientObjectiveScripted', 'created_by': 'script'}])
        self.assertEqual(layer['ordered_tokens'], [h(OBJ['c']), h(OBJ['a']), h(OBJ['b'])])
        self.assertEqual(layer['startup']['desired_mapping'], {'1': 3})
        self.assertEqual(layer['startup']['initializer_network_state_request'], 1)

    def test_spawn_layer_has_pool_positions_squads_and_forward_contract(self):
        layer = joined()['spawn-pool-bindings']
        self.assertEqual(layer['index_basis'], 'slot')
        self.assertEqual([(row['token'], row['index'], row['pool_position']) for row in layer['points']],
                         [(h(SPAWN['s1']), 0, 1), (h(SPAWN['s0']), 1, 0), (h(SPAWN['fwd']), 2, 2),
                          (h(SPAWN['hosp']), 3, 3), (h(SPAWN['helo']), 4, 4)])
        self.assertFalse(layer['pool_order_equals_index'])
        self.assertEqual(layer['squads'], [{
            'squad_index': 0, 'team': 0, 'platoon': 0, 'squad': 0, 'available': [1, 2],
            'points': [h(SPAWN['s0']), h(SPAWN['fwd'])], 'index_matches_authored_formula': True,
            'category_zero': 1, 'initial_objective_index': 2}])
        self.assertEqual(layer['forward_spawns'], [{
            'objective_token': h(OBJ['a']), 'objective_index': 2, 'spawn_token': h(SPAWN['fwd']),
            'spawn_point_index': 2, 'squad_indices': [0], 'fsp_type': 1}])

    def test_spawn_point_index_reported_apart_from_the_slot_is_used(self):
        doc = census()
        for phase in doc['phases'][:2]:
            for row in phase['families']['39']['entries']:
                row['point_index'] = 10 + row['slot']
        spawns = joined(doc)['spawn-pool-bindings']
        self.assertEqual(spawns['index_basis'], 'point_index')
        self.assertEqual([(row['index'], row['slot']) for row in spawns['points']],
                         [(10, 0), (11, 1), (12, 2), (13, 3), (14, 4)])
        self.assertEqual(spawns['squads'][0]['available'], [11, 12])
        self.assertEqual(spawns['forward_spawns'][0]['spawn_point_index'], 12)
        doc['phases'][0]['families']['39']['entries'][0].pop('point_index')
        with self.assertRaisesRegex(ValueError, 'every spawn entry or none'):
            joined(doc)

    def test_supply_and_emplacement_slots_keep_allocation_order(self):
        layer = joined()['supply-bindings']
        self.assertEqual(layer['supply']['client_entity_family'], 45)
        self.assertEqual([(row['token'], row['slot'], row['allocation_ordinal'], row['authored_order'])
                          for row in layer['supply']['providers']],
                         [(h(SUPPLY['p1']), 7, 0, 1), (h(SUPPLY['p0']), 9, 1, 0)])
        self.assertEqual(layer['emplacements']['entries'], [{
            'token': None, 'spawn_token': h(SPAWN['hosp']), 'spawn_point_index': 3, 'slot': 0,
            'packed_id': packed(14, 0), 'allocation_ordinal': 0}])

    def test_domination_core_layer(self):
        layer = joined()['domination-core-bindings']
        self.assertEqual(layer['sim_schedule'], {'ordered_tokens': [h(OBJ['c']), h(OBJ['a']), h(OBJ['b'])]})
        self.assertEqual(layer['platoons'], [{'token': h(PLATOON), 'slot': 4}])
        self.assertEqual(layer['aircraft'], [{
            'point_token': h(SPAWN['helo']), 'spawn_point_index': 4, 'spawn_packed_id': packed(39, 4), 'family': 2,
            'slot': 0, 'packed_id': packed(2, 0), 'vehicle_type_token': h(HELO_TYPE), 'phase': 'first_spawn_wave'}])
        self.assertEqual([row['client_network_index'] for row in layer['mission_start']], [0, 1, 2])
        self.assertEqual(layer['poses'][2]['object_index'], 2)

    def test_non_domination_rows_have_no_core_layer_and_no_startup_without_mission_start(self):
        layers = joined(census('sabotage', phases=[loaded_phase()]))
        self.assertNotIn('domination-core-bindings', layers)
        self.assertIsNone(layers['objective-slot-bindings']['startup'])
        with self.assertRaisesRegex(ValueError, 'needs the mission_started phase'):
            joined(census('domination', phases=[loaded_phase()]))

    def test_census_identity_refusals(self):
        cases = []
        doc = census()
        doc['client']['engine_sha256'] = J['source_sets'].identity('retail-v1.0', 'engine')
        cases.append((doc, 'v1.0 engine'))
        doc = census()
        doc['client']['content_level'] = 1
        cases.append((doc, 'content level'))
        doc = census()
        doc['client']['lab_only'] = False
        cases.append((doc, 'lab capture'))
        cases.append((census(phases=[started_phase()]), 'level_loaded phase is required'))
        for doc, message in cases:
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                J['load_census'](raw(doc))

    def test_census_structure_refusals(self):
        def mutate(change, message):
            doc = census()
            change(doc['phases'][0]['families'])
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                J['load_census'](raw(doc))

        mutate(lambda f: f['13']['entries'][0].update(packed_id=packed(12, 2)), 'is not family 13 slot 2')
        mutate(lambda f: f['13']['entries'][1].update(slot=2, packed_id=packed(13, 2)), 'duplicate slot')
        mutate(lambda f: f['13'].update(count=9), 'count differs')
        mutate(lambda f: f['13']['entries'][0].update(token=None), 'has no token')
        mutate(lambda f: f['13']['entries'][1].update(token=h(OBJ['a'])), 'duplicate token')
        mutate(lambda f: f['13'].update(registration_order=[packed(13, 0)]), 'not a permutation')
        mutate(lambda f: f.pop('45'), 'no supply family')
        doc = census()
        doc['phases'][0]['spawn_pool_order'] = doc['phases'][0]['spawn_pool_order'][:2]
        with self.assertRaisesRegex(ValueError, 'spawn_pool_order'):
            J['load_census'](raw(doc))
        doc = census()
        doc['phases'][1]['families']['13']['entries'][1].update(slot=6, packed_id=packed(13, 6))
        doc['phases'][1]['families']['13'].pop('registration_order')
        with self.assertRaisesRegex(ValueError, 'moved slot'):
            J['load_census'](raw(doc))

    def test_join_refusals(self):
        doc = census()
        doc['phases'][0]['families']['13']['entries'][1]['token'] = h(0x77777777)
        with self.assertRaisesRegex(ValueError, 'is not authored'):
            joined(doc)
        doc = census()
        doc['phases'][0]['families']['13']['entries'][1]['token'] = h(TRIG['a0'])
        with self.assertRaisesRegex(ValueError, 'authored trigger'):
            joined(doc)
        doc = census()
        doc['phases'][1]['families']['13']['entries'][1]['network_state'] = 5
        with self.assertRaisesRegex(ValueError, 'two network states'):
            joined(doc)
        doc = census()
        doc['phases'][0]['families']['45']['entries'][0].pop('allocation_ordinal')
        with self.assertRaisesRegex(ValueError, 'no allocation ordinal'):
            joined(doc)
        doc = census()
        doc['phases'][0]['families']['13']['entries'][0]['triggers'] = [{'token': h(TRIG['a0']), 'index': 0}]
        with self.assertRaisesRegex(ValueError, 'differ from the authored'):
            joined(doc)
        authored = neutral()
        authored['forward_spawns'][0]['spawn_token'] = h(0x33339999)
        authored['spawns'].append({'token': h(0x33339999)})
        with self.assertRaisesRegex(ValueError, 'unbound point'):
            joined(authored=authored)
        authored = neutral()
        authored['squads'][0]['spawns'] = [h(SPAWN['s0'])]
        with self.assertRaisesRegex(ValueError, 'differ from the authored squad'):
            joined(authored=authored)

    def test_authored_inputs_must_be_212(self):
        for identity in ('engine', 'game_archive', 'rules', 'retail_maps'):
            authored = neutral()
            authored['source']['note'] = J['source_sets'].identity('retail-v1.0', identity)
            with self.subTest(identity=identity), self.assertRaisesRegex(ValueError, 'carries the v1.0 identity'):
                joined(authored=authored)
        authored = neutral()
        authored['source']['capture'] = J['V1_CAPTURES'][1]
        with self.assertRaisesRegex(ValueError, 'carries the v1.0 identity'):
            joined(authored=authored)
        authored = neutral()
        authored['source']['source_set'] = 'retail-v1.0'
        with self.assertRaisesRegex(ValueError, 'not from the 2.12 set'):
            joined(authored=authored)
        authored = neutral()
        authored['map_name'] = 'mag_other_final'
        with self.assertRaisesRegex(ValueError, 'wrong neutral map'):
            joined(authored=authored)

    def test_sabotage_and_domination_metadata_adapters(self):
        definitions = [
            {'definition_token': h(0x99990001), 'class_name': 'ObjectiveSecureAndHoldProperties',
             'fields': {'InitialActiveState': enum(1), 'Active': {'value': True}, 'FSPType': enum(1)}},
            {'definition_token': h(0x99990002), 'class_name': 'ObjectiveTriggerProperties', 'fields': {}},
        ]
        instances = [{'name_token': h(OBJ['a']), 'definition_token': h(0x99990001)},
                     {'name_token': h(TRIG['a0']), 'definition_token': h(0x99990002)}]
        spawn = {'name_token': h(SPAWN['fwd']), 'team': 0, 'spawn_type': 0, 'spawn_type_name': 'SpawnPointBasic',
                 'vehicle_type_token': h(HELO_TYPE)}
        sabotage = {'format': 'mag_retail_sabotage_objective_metadata', 'map': {'map': MAP},
                    'source': {'game_archive_sha256': J['GAME_ARCHIVE_SHA']},
                    'objectives': {'definitions': definitions, 'instances': instances},
                    'trigger_links': [{'trigger_instance_token': h(TRIG['a0']),
                                       'objective_instance_token': h(OBJ['a'])}],
                    'forward_spawn_links': [{'objective_instance_token': h(OBJ['a']), 'spawn': spawn}]}
        domination = {'format': 'mag_retail_domination_map_metadata', 'source_archive_sha256': J['GAME_ARCHIVE_SHA'],
                      'maps': [{'map': {'map': MAP},
                                'objectives': {'definitions': definitions, 'instances': instances},
                                'objective_trigger_volumes': [{'objective_token': h(OBJ['a']),
                                                               'triggers': [{'trigger_token': h(TRIG['a0'])}]}],
                                'spawns': [spawn], 'squads': [{'team': 0, 'platoon': 0, 'squad': 0,
                                                               'spawns': [h(SPAWN['fwd'])]}],
                                'forward_spawns': [{'objective_token': h(OBJ['a']), 'spawn_token': h(SPAWN['fwd'])}],
                                'bunker_candidates': [{'spawn': dict(spawn, name_token=h(SPAWN['hosp']))}]}]}
        catalog = {'format': 'mag_spawn_catalog', 'source': json.dumps({'game_archive_sha256': J['GAME_ARCHIVE_SHA']}),
                   'maps': [{'name': MAP, 'locations': [{'index': 0, 'token': SPAWN['fwd'], 'kind': 'alternate'}]}]}
        for doc in (sabotage, domination):
            with self.subTest(format=doc['format']):
                model = J['load_authored']([('a', raw(doc)), ('b', raw(catalog))], MAP)
                self.assertEqual(model['objectives'][h(OBJ['a'])],
                                 {'class': 'ObjectiveSecureAndHoldProperties', 'initial_state': 1, 'active': True,
                                  'fsp_type': 1, 'triggers': [h(TRIG['a0'])]})
                self.assertEqual(model['triggers'], {h(TRIG['a0'])})
                self.assertEqual(model['forward_spawns'], {(h(OBJ['a']), h(SPAWN['fwd'])): 1})
                self.assertEqual(model['spawns'][h(SPAWN['fwd'])]['kind'], 'alternate')
                self.assertEqual(model['spawns'][h(SPAWN['fwd'])]['spawn_type_name'], 'SpawnPointBasic')
        model = J['load_authored']([('a', raw(domination))], MAP)
        self.assertEqual(model['emplacement_spawns'], {h(SPAWN['hosp'])})
        stale = copy.deepcopy(domination)
        stale['source_archive_sha256'] = '0' * 64
        with self.assertRaisesRegex(ValueError, 'not over the 2.12 game archive'):
            J['load_authored']([('a', raw(stale))], MAP)
        conflict = copy.deepcopy(catalog)
        conflict['maps'][0]['locations'].append({'index': 1, 'token': SPAWN['fwd'], 'kind': 'insertion'})
        with self.assertRaisesRegex(ValueError, 'conflicting authored kind'):
            J['load_authored']([('b', raw(conflict))], MAP)

    def test_cli_writes_layers_provenance_and_row_comparison(self):
        with tempfile.TemporaryDirectory() as directory:
            work = Path(directory)
            authored = work / 'authored.json'
            authored.write_bytes(raw(neutral()))
            first = census(profile_id='row-a')
            second = census(profile_id='row-b')
            for phase in second['phases'][:2]:
                for row in phase['families']['39']['entries']:
                    if row['slot'] in (0, 1):
                        row['token'] = h(SPAWN['s0'] if row['slot'] == 0 else SPAWN['s1'])
            second['phases'][0]['squads'][0].update(spawn_points=[packed(39, 0), packed(39, 2)],
                                                    category_zero=packed(39, 0))
            paths = []
            for name, doc in (('a', first), ('b', second)):
                path = work / f'census-{name}.json'
                path.write_bytes(raw(doc))
                paths += ['--census', str(path)]

            def run(source_set, out):
                return subprocess.run([sys.executable, '-B', str(TOOL), '--source-set', source_set, *paths,
                                       '--authored', str(authored), '--output-dir', str(out)],
                                      capture_output=True, text=True)

            out = work / 'out'
            result = run(V212, out)
            self.assertEqual(result.returncode, 0, result.stderr)
            provenance = json.loads((out / 'PROVENANCE.json').read_text())
            self.assertEqual(len(provenance['outputs']), 8)
            layer = json.loads((out / MAP / 'row-a' / 'spawn-pool-bindings.json').read_text())
            self.assertEqual(layer['format'], 'mag_v212_spawn_pool_bindings')
            differences = provenance['row_comparison'][MAP]['differences']
            self.assertEqual({row['token'] for row in differences}, {h(SPAWN['s0']), h(SPAWN['s1'])})
            for source_set, out, message in ((V212, out, 'existing output'),
                                             ('retail-v1.0', work / 'v1', 'only for the 2.12 source set'),
                                             (V212, ROOT / 'tmp-census', 'outside the public checkout')):
                failed = run(source_set, out)
                self.assertNotEqual(failed.returncode, 0)
                self.assertIn(message, failed.stderr)


if __name__ == '__main__':
    unittest.main()
