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
import zlib

ROOT = Path(__file__).resolve().parents[1]
TOOL = ROOT / 'tools/extraction/join-v212-pool-census.py'
J = runpy.run_path(str(TOOL))
V212 = 'retail-v2.12'
MAP = 'mag_test_final'


def h(value):
    return f'0x{value:08x}'


def packed(family, slot):
    return h(family << 24 | 0x800000 | slot)


def server(family, slot):
    """(object ID, name token) of an entity our server created: no 0x800000 flag, `Vehicle<object ID>`."""
    return h(family << 24 | slot), J['server_name_token'](family << 24 | slot)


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
CENSUS = runpy.run_path(str(ROOT / 'tools/extraction/v212_census.py'))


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
        'platoons': [{'token': h(PLATOON)}],
    }


def neutral_with(names):
    """The authored fixture without squads and links, keeping only these spawn points."""
    doc = neutral()
    keep = {h(SPAWN[name]) for name in names}
    doc.update(spawns=[row for row in doc['spawns'] if row['token'] in keep], squads=[], forward_spawns=[])
    return doc


def entry(family, slot, token, cls, creator='level_load', **extra):
    row = {'slot': slot, 'packed_id': packed(family, slot), 'token': None if token is None else h(token),
           'class': cls, 'created_by': creator}
    row.update(extra)
    return row


def server_entry(number, slot, cls):
    object_id, name = server(number, slot)
    return dict(entry(number, slot, None, cls, creator='dynamic'), packed_id=object_id, token=name)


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
            '14': family('emplacement', [server_entry(14, 0, 'Emplacement')]),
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
        server_entry(2, 0, 'HeloVehicle')])}}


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


CLIENT_KINDS = {1: 'ground_vehicle', 2: 'helo_vehicle', 13: 'objective', 14: 'defensive_emplacement',
                39: 'spawn_point', 45: 'supply_point'}


def client_doc(trigger, families, decoded=None):
    """A file as the client normaliser (mag-recomp tools/v212_pool_census.py) writes it."""
    body = {}
    for number, rows in families.items():
        rows = sorted(rows)
        contiguous = [slot for slot, _ in rows] == list(range(len(rows)))
        body[str(number)] = {
            'family': number, 'kind': CLIENT_KINDS.get(number), 'consistent': True, 'observations': 3,
            'rows': [dict({'family': number, 'slot': slot, 'packed_id': packed(number, slot), 'token': h(token),
                           'allocation_ordinal': index if contiguous else None},
                          **({'decoded': decoded[(number, slot)]} if decoded and (number, slot) in decoded else {}))
                     for index, (slot, token) in enumerate(rows)],
            'allocation': {'rule': 'lowest clear slot', 'contiguous_from_zero': contiguous,
                           'order': 'ascending_slot' if contiguous else 'not_derivable_from_one_snapshot'},
            'variants': []}
    label = f'dom/{MAP}/{MAP}-Valor'
    return {'format': 'mag_v212_pool_census_bindings', 'schema_version': 1, 'label': label,
            'source_image_sha256': J['ENGINE_SHA'], 'trigger': trigger,
            'snapshots': [{'file': 'pool-census-001.json', 'sha256': '0' * 64, 'sequence': 1,
                           'utc': '2026-12-17T00:00:00Z', 'trigger': trigger}],
            'families': body, 'consistent': True, 'excluded': [], 'token_semantics': 'synthetic',
            'row': {'mode': 'dom', 'mode_enum': 2, 'map': MAP, 'profile_id': MAP + '-Valor',
                    'attack_faction': 0, 'attack_faction_name': 'Valor',
                    'defend_faction': 2, 'defend_faction_name': 'SVER'},
            'row_error': None}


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

    def test_supply_slots_keep_allocation_order(self):
        layer = joined()['supply-bindings']
        self.assertEqual(layer['supply']['client_entity_family'], 45)
        self.assertEqual([(row['token'], row['slot'], row['allocation_ordinal'], row['authored_order'])
                          for row in layer['supply']['providers']],
                         [(h(SUPPLY['p1']), 7, 0, 1), (h(SUPPLY['p0']), 9, 1, 0)])
        self.assertNotIn('emplacements', layer)
        self.assertNotIn('turrets', layer)

    def test_domination_core_layer(self):
        layer = joined()['domination-core-bindings']
        self.assertEqual(layer['sim_schedule'], {'ordered_tokens': [h(OBJ['c']), h(OBJ['a']), h(OBJ['b'])]})
        self.assertEqual(layer['platoons'], [{'token': h(PLATOON), 'slot': 4}])
        self.assertNotIn('aircraft', layer)
        self.assertEqual([row['client_network_index'] for row in layer['mission_start']], [0, 1, 2])
        self.assertEqual(layer['poses'][2]['object_index'], 2)

    def test_non_domination_rows_have_no_core_layer_and_no_startup_without_mission_start(self):
        layers = joined(census('sabotage', phases=[loaded_phase()]))
        self.assertNotIn('domination-core-bindings', layers)
        self.assertIsNone(layers['objective-slot-bindings']['startup'])
        core = joined(census('domination', phases=[loaded_phase()]))['domination-core-bindings']
        self.assertIsNone(core['mission_start'])
        self.assertEqual(core['sim_schedule'], {'ordered_tokens': [h(OBJ['c']), h(OBJ['a']), h(OBJ['b'])]})
        self.assertEqual([note.split(':')[0] for note in core['missing']],
                         ['mission_start', 'owners', 'fsp_contracts', 'squads', 'squad contents'])

    def test_server_created_families_are_reported_with_their_name_check_and_never_joined(self):
        self.assertEqual(server(1, 0x10), ('0x01000010', h(zlib.crc32(b'vehicle1000010'))))
        for mode in ('domination', 'acquisition'):
            layers = joined(census(mode))
            self.assertEqual([name for name in layers if 'vehicle' in name], [])
            for layer in layers.values():
                rows = {row['family']: row for row in layer['server_created']}
                self.assertEqual(sorted(rows), [1, 2, 14, 21])
                self.assertEqual([(rows[f]['slots'], rows[f].get('server_named'), rows[f].get('not_server_named'))
                                  for f in (1, 2, 14)], [([], 0, []), ([0], 1, []), ([0], 1, [])])
                self.assertEqual(layer['replicated_entries'], [])
        # An entry the client created itself, one with another name, and one whose name is a server
        # name but whose ID says otherwise: none passes the check.
        for change in ({'packed_id': packed(14, 0), 'token': h(SPAWN['hosp'])}, {'token': h(SPAWN['hosp'])},
                       {'token': server(14, 1)[1]}, {'packed_id': packed(14, 0)}):
            doc = census()
            for phase in doc['phases'][:2]:
                phase['families']['14']['entries'][0].update(change)
            report = joined(doc)['spawn-pool-bindings']['server_created'][2]
            self.assertEqual((report['server_named'], [row['slot'] for row in report['not_server_named']]), (0, [0]))

    def test_turrets_are_server_derived_whatever_their_tag(self):
        families = {13: [(0, OBJ['a']), (1, OBJ['b']), (2, OBJ['c'])], 39: [(0, SPAWN['s0']), (1, SPAWN['fwd'])],
                    21: [(slot, 0x25ed4cb7) for slot in range(3)]}
        doc = client_doc('settled', families)
        for row in doc['families']['21']['rows']:
            row['source'] = 'level'
        layers = J['join'](J['load_census'](raw(doc)), J['load_authored']([('a', raw(neutral_with(('s0', 'fwd'))))], MAP))
        for name, layer in layers.items():
            report = layer['server_created'][3]
            self.assertEqual((report['family'], report['slots']), (21, [0, 1, 2]))
            self.assertIn('level data', report['reason'])
            body = {key: value for key, value in layer.items() if key not in ('server_created', 'source')}
            self.assertNotIn('0x25ed4cb7', json.dumps(body), name)
        # Our own objects may differ between joins (destroyed, respawned): noted, the rest still joins.
        doc['families']['21'].update(consistent=False, rows=None)
        doc['excluded'] = [{'file': 'x', 'type': 14, 'reason': 'synthetic'}]
        report = J['join'](J['load_census'](raw(doc)), J['load_authored']([('a', raw(neutral_with(('s0', 'fwd'))))], MAP))[
            'spawn-pool-bindings']['server_created']
        self.assertEqual([row['unread'] for row in report],
                         [[], [], ['excluded by the normaliser: synthetic'], ['differs between joins']])

    def link_files(self, *states, offsets=(None, 15000, 60000)):
        """Settled and timed files; each state maps a spawn slot to its linked (family, slot) or a dict."""
        families = {13: [(0, OBJ['a']), (1, OBJ['b']), (2, OBJ['c'])],
                    39: [(0, SPAWN['s0']), (1, SPAWN['fwd']), (2, SPAWN['s1']), (3, SPAWN['hosp']), (4, SPAWN['helo'])]}
        files = []
        for offset, links in zip(offsets, states):
            decoded = {(39, slot): {'linked': None} for slot in range(5)}
            decoded.update({(13, slot): {'state': 0} for slot in range(3)})
            for slot, link in links.items():
                decoded[(39, slot)]['linked'] = link if not isinstance(link, tuple) else {
                    'family': link[0], 'slot': link[1], 'token': server(*link)[1], 'source': 'replicated'}
            doc = client_doc('settled' if offset is None else 'timed', families, decoded)
            if offset is not None:
                doc['offset_ms'] = offset
            files.append((str(offset), raw(doc)))
        return J['join'](J['load_census_group'](files),
                         J['load_authored']([('a', raw(neutral()))], MAP))['spawn-pool-bindings']

    def test_spawn_links_come_from_the_latest_timed_snapshot(self):
        def links(layer):
            return [(row['spawn_token'], row['spawn_slot'], row['family'], row['slot'], row['server_named'],
                     row['snapshot']['offset_ms']) for row in layer['server_links']]

        # The first Baku capture: nothing linked at settle, every hospital at +15 s. Not a conflict.
        layer = self.link_files({}, {3: (14, 5)}, {3: (14, 5), 4: (2, 1)})
        self.assertEqual(links(layer), [(h(SPAWN['hosp']), 3, 14, 5, True, 60000), (h(SPAWN['helo']), 4, 2, 1, True, 60000)])
        self.assertEqual([row['changed'] for row in layer['server_links']], [[], []])
        self.assertEqual([row['offset_ms'] for row in layer['link_snapshots']], [60000, 15000])
        self.assertEqual(layer['server_links'][0]['snapshot'], {'phase': 'mission_late', 'offset_ms': 60000})
        # A link the latest snapshot no longer has (vehicle gone) stays, with the snapshot it came from.
        layer = self.link_files({}, {3: (14, 5)}, {})
        self.assertEqual(links(layer), [(h(SPAWN['hosp']), 3, 14, 5, True, 15000)])
        # The latest value wins; an earlier timed one that differs is named.
        layer = self.link_files({}, {3: (14, 5)}, {3: (14, 6)})
        self.assertEqual(links(layer)[0][3], 6)
        self.assertEqual(layer['server_links'][0]['changed'],
                         [{'packed_id': server(14, 5)[0], 'snapshot': {'phase': 'mission_started', 'offset_ms': 15000}}])
        # Never from the settled snapshot, nor from a timed one before +15 s.
        layer = self.link_files({3: (14, 5)})
        self.assertEqual((layer['server_links'], layer['link_snapshots']), ([], []))
        layer = self.link_files({}, {3: (14, 5)}, offsets=(None, 5000))
        self.assertEqual((layer['server_links'], layer['link_snapshots']), ([], []))
        layer = self.link_files({3: (14, 1)}, {3: (14, 5)}, offsets=(None, 15000))
        self.assertEqual([(row['slot'], row['changed']) for row in layer['server_links']], [(5, [])])
        # Unresolved in the latest, read in an earlier one; unresolved in all.
        self.assertEqual(self.link_files({}, {3: (14, 5)}, {3: 'unresolved'})['unresolved_links'], [])
        self.assertEqual(self.link_files({}, {}, {3: 'unresolved'})['unresolved_links'], [h(SPAWN['hosp'])])
        # A link to an entity without a server name is kept and says so.
        layer = self.link_files({}, {3: {'family': 14, 'slot': 5, 'token': h(SPAWN['hosp']), 'source': 'replicated'}})
        self.assertFalse(layer['server_links'][0]['server_named'])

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
        mutate(lambda f: f.pop('39'), 'no spawn family')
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
        # Objectives a and b share the authored start 1 but start in 3 and 5: listed, never mapped.
        startup = joined(doc)['objective-slot-bindings']['startup']
        self.assertEqual(startup['conflicting_initial_states'], {'1': [3, 5]})
        self.assertEqual(startup['desired_mapping'], {})
        doc = census()
        doc['phases'][0]['families']['45']['entries'][0].pop('allocation_ordinal')
        with self.assertRaisesRegex(ValueError, 'no allocation ordinal'):
            joined(doc)
        doc = census()
        for phase in doc['phases'][:2]:
            phase['families']['13']['entries'][0]['triggers'] = [{'token': h(TRIG['a0']), 'index': 0}]
        with self.assertRaisesRegex(ValueError, 'differ from the authored'):
            joined(doc)
        doc = census()
        doc['phases'][1]['families']['13']['entries'][0]['triggers'] = [{'token': h(TRIG['a0']), 'index': 0}]
        with self.assertRaisesRegex(ValueError, 'trigger list changed at mission_started'):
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
        instances = [{'name_token': h(OBJ['a']), 'definition_token': h(0x99990001),
                      'fields': [{'name': 'ObjectID', 'value': 7}]},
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
                                  'fsp_type': 1, 'triggers': [h(TRIG['a0'])], 'object_id': 7})
                self.assertEqual(model['triggers'], {h(TRIG['a0'])})
                self.assertEqual(model['forward_spawns'], {(h(OBJ['a']), h(SPAWN['fwd'])): 1})
                self.assertEqual(model['spawns'][h(SPAWN['fwd'])]['kind'], 'alternate')
                self.assertEqual(model['spawns'][h(SPAWN['fwd'])]['spawn_type_name'], 'SpawnPointBasic')
        model = J['load_authored']([('a', raw(domination))], MAP)
        self.assertIn(h(SPAWN['hosp']), model['spawns'])
        stale = copy.deepcopy(domination)
        stale['source_archive_sha256'] = '0' * 64
        with self.assertRaisesRegex(ValueError, 'not over the 2.12 game archive'):
            J['load_authored']([('a', raw(stale))], MAP)
        conflict = copy.deepcopy(catalog)
        conflict['maps'][0]['locations'].append({'index': 1, 'token': SPAWN['fwd'], 'kind': 'insertion'})
        with self.assertRaisesRegex(ValueError, 'conflicting authored kind'):
            J['load_authored']([('b', raw(conflict))], MAP)

    def test_client_normaliser_files_join(self):
        settled = client_doc('settled', {
            13: [(2, OBJ['a']), (0, OBJ['b']), (1, OBJ['c']), (3, 0x12340000)],
            39: [(0, SPAWN['s1']), (1, SPAWN['s0']), (2, SPAWN['fwd']), (3, SPAWN['hosp']), (4, SPAWN['helo'])],
            45: [(0, SUPPLY['p1']), (1, SUPPLY['p0'])]})
        request = client_doc('request', {2: [(0, SPAWN['helo'])]})
        census_doc = J['load_census_group']([('settled', raw(settled)), ('request', raw(request))])
        self.assertEqual(sorted(census_doc['phases']), ['first_spawn_wave', 'level_loaded'])
        self.assertEqual(census_doc['row'], {'mode': 'domination', 'attacking_faction': 0, 'defending_faction': 2,
                                             'profile_id': MAP + '-Valor', 'label': 'dom/' + MAP + '/' + MAP + '-Valor',
                                             'raw_label': 'dom/' + MAP + '/' + MAP + '-Valor'})
        self.assertEqual(len(census_doc['sha256']), 2)
        layers = J['join'](census_doc, J['load_authored']([('authored', raw(neutral()))], MAP))
        objectives = layers['objective-slot-bindings']
        self.assertEqual([(row['token'], row['object_index']) for row in objectives['objects']],
                         [(h(OBJ['b']), 0), (h(OBJ['c']), 1), (h(OBJ['a']), 2)])
        self.assertEqual(objectives['trigger_index_basis'], 'authored_order')
        # A token the authored data does not name is reported, not bound or refused.
        self.assertEqual(objectives['unauthored_entries'], [{
            'index': 3, 'packed_id': packed(13, 3), 'class': 'objective', 'created_by': 'unknown',
            'token': h(0x12340000)}])
        self.assertIsNone(objectives['startup'])
        spawns = layers['spawn-pool-bindings']
        self.assertEqual(spawns['squad_basis'], 'authored_formula')
        self.assertIsNone(spawns['pool_order_equals_index'])
        self.assertEqual(spawns['squads'][0]['available'], [1, 2])
        self.assertEqual(spawns['forward_spawns'][0]['squad_indices'], [0])
        supply = layers['supply-bindings']
        self.assertEqual([(row['token'], row['slot'], row['allocation_ordinal'])
                          for row in supply['supply']['providers']], [(h(SUPPLY['p1']), 0, 0), (h(SUPPLY['p0']), 1, 1)])
        self.assertEqual(supply['supply']['allocation_order'], 'ascending_slot')
        core = layers['domination-core-bindings']
        # The request file's helo names its spawn point, not `Vehicle<object ID>`: it is flagged.
        self.assertEqual([row['slot'] for row in core['server_created'][1]['not_server_named']], [0])
        self.assertEqual([note.split(':')[0] for note in core['missing']],
                         ['mission_start', 'owners', 'fsp_contracts', 'triggers', 'squads',
                          'squad contents', 'platoons'])
        # Automatic authored IDs and family 13 filled 0..n-1: the tick walk order (ascending slot).
        self.assertEqual(objectives['ordered_tokens_basis'], 'v212_tick_walk_ascending_slot')
        self.assertEqual(core['sim_schedule'], {'ordered_tokens': [h(OBJ['b']), h(OBJ['c']), h(OBJ['a'])]})
        self.assertIn('0x2a3364', objectives['ordered_tokens_note'])
        # The CLI groups a row's settled and request files into one census.
        with tempfile.TemporaryDirectory() as directory:
            work = Path(directory)
            args = []
            for name, doc in (('settled', settled), ('request', request), ('authored', neutral())):
                (work / name).write_bytes(raw(doc))
                args += ['--authored' if name == 'authored' else '--census', str(work / name)]
            result = subprocess.run([sys.executable, '-B', str(TOOL), '--source-set', V212, *args,
                                     '--output-dir', str(work / 'out')], capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            provenance = json.loads((work / 'out' / 'PROVENANCE.json').read_text())
            self.assertEqual(sorted(provenance['outputs']),
                             [f'{MAP}/{MAP}-Valor/{name}.json' for name in (
                                 'domination-core-bindings', 'objective-slot-bindings', 'spawn-pool-bindings',
                                 'supply-bindings')])

    def test_client_add_on_mode_rows_join(self):
        doc = client_doc('settled', {
            13: [(0, OBJ['b']), (1, OBJ['c']), (2, OBJ['a'])],
            39: [(0, SPAWN['s1']), (1, SPAWN['s0']), (2, SPAWN['fwd']), (3, SPAWN['hosp']), (4, SPAWN['helo'])],
            45: [(0, SUPPLY['p1']), (1, SUPPLY['p0'])]})
        doc['label'] = f'int/{MAP}/interdiction-valor-raven'
        doc['row'] = {'mode': 'int', 'mode_enum': 5, 'map': MAP, 'profile_id': 'interdiction-valor-raven',
                      'attack_faction': 1, 'attack_faction_name': 'Raven',
                      'defend_faction': 0, 'defend_faction_name': 'Valor'}
        layers = J['join'](J['load_census'](raw(doc)), J['load_authored']([('authored', raw(neutral()))], MAP))
        self.assertEqual(sorted(layers), ['objective-slot-bindings', 'spawn-pool-bindings', 'supply-bindings'])
        for layer in layers.values():
            self.assertEqual([layer['row'][key] for key in ('mode', 'attacking_faction', 'defending_faction')],
                             ['interdiction', 1, 0])
        self.assertEqual([(row['token'], row['slot']) for row in layers['supply-bindings']['supply']['providers']],
                         [(h(SUPPLY['p1']), 0), (h(SUPPLY['p0']), 1)])
        doc['row'] = {'mode': 'esc', 'mode_enum': 4, 'map': MAP, 'profile_id': 'escalation-invented',
                      'factions': [1, 0, 2]}
        layers = J['join'](J['load_census'](raw(doc)), J['load_authored']([('authored', raw(neutral()))], MAP))
        row = layers['supply-bindings']['row']
        self.assertEqual((row['mode'], row['factions']), ('escalation', [1, 0, 2]))
        self.assertNotIn('attacking_faction', row)
        doc['row']['factions'] = [1, 0]
        with self.assertRaisesRegex(ValueError, 'invalid Escalation factions'):
            J['load_census'](raw(doc))
        doc['row']['mode'] = 'exercise'
        with self.assertRaisesRegex(ValueError, 'invalid row mode'):
            J['load_census'](raw(doc))

    def decoded_files(self, late_state=3):
        """Settled + timed (+15 s, +60 s) client files with the final F3b decoded fields."""
        families = {13: [(2, OBJ['a']), (0, OBJ['b']), (1, OBJ['c'])],
                    39: [(0, SPAWN['s1']), (1, SPAWN['s0']), (2, SPAWN['fwd']), (3, SPAWN['hosp']), (4, SPAWN['helo'])],
                    9: [(0, 0x77770000)], 11: [(4, PLATOON)]}

        def objectives(states):
            # net_index is the slot; the handle index is a process-local table index.
            rows = {}
            for (slot, name), state in zip(((2, 'a'), (0, 'b'), (1, 'c')), states):
                rows[(13, slot)] = {'state': state, 'owner_team': 1, 'fsp_type': 1 if name == 'a' else 0,
                                    'forward_spawn': {'family': 39, 'slot': 2, 'token': h(SPAWN['fwd'])}
                                    if name == 'a' else None,
                                    'net_index': slot, 'authored_id': None,
                                    'handle': {'index': 900 + slot, 'salt': 7}}
            return rows

        def spawns():
            rows = {(39, slot): {'enabled': True, 'spawn_type': 0, 'linked': None, 'handle': None}
                    for slot in range(5)}
            rows[(39, 3)]['linked'] = {'family': 14, 'slot': 0, 'token': h(SPAWN['hosp'])}
            rows[(39, 4)]['linked'] = {'family': 2, 'slot': 0, 'token': h(SPAWN['helo'])}
            return rows

        files = []
        for offset, states in ((None, (0, 0, 0)), (15000, (3, 3, 1)), (60000, (late_state, 3, 1))):
            doc = client_doc('settled' if offset is None else 'timed', families,
                             {**objectives(states), **spawns()})
            if offset is not None:
                doc['offset_ms'] = offset
            files.append((f'census-{offset}', raw(doc)))
        return files

    def authored_with_ids(self, ids=(2, 0, 1)):
        authored = neutral()
        authored['platoons'] = [{'token': h(PLATOON)}]
        for row, object_id in zip(authored['objectives'][:3], ids):
            row['object_id'] = object_id
        return authored

    def join_files(self, files, authored=None):
        census_doc = J['load_census_group'](files)
        return J['join'](census_doc, J['load_authored']([('authored', raw(authored or self.authored_with_ids()))], MAP))

    def test_decoded_fields_fill_startup_contracts_owners_and_links(self):
        census_doc = J['load_census_group'](self.decoded_files(late_state=4))
        self.assertEqual(sorted(census_doc['phases']), ['level_loaded', 'mission_late', 'mission_started'])
        layers = self.join_files(self.decoded_files(late_state=4))
        objectives = layers['objective-slot-bindings']
        self.assertEqual(objectives['index_basis'], 'net_index')
        self.assertEqual([(row['token'], row['object_index'], row['packed_id']) for row in objectives['objects']],
                         [(h(OBJ['b']), 0, packed(13, 0)), (h(OBJ['c']), 1, packed(13, 1)),
                          (h(OBJ['a']), 2, packed(13, 2))])
        # Every authored ObjectID (matched by token) equals the net index: ascending authored ID.
        self.assertEqual(objectives['ordered_tokens_basis'], 'ascending_authored_id')
        self.assertEqual(objectives['ordered_tokens'], [h(OBJ['b']), h(OBJ['c']), h(OBJ['a'])])
        self.assertEqual(objectives['startup']['desired_mapping'], {'1': 3})
        self.assertEqual(objectives['startup']['initializer_network_state_request'], 1)
        self.assertEqual(objectives['startup']['late_changes'],
                         [{'token': h(OBJ['a']), 'mission_started_state': 3, 'late_state': 4}])
        spawns = layers['spawn-pool-bindings']
        self.assertEqual(spawns['forward_spawn_basis'], 'census_decoded')
        self.assertEqual(spawns['forward_spawns'], [{
            'objective_token': h(OBJ['a']), 'objective_index': 2, 'spawn_token': h(SPAWN['fwd']),
            'spawn_point_index': 2, 'squad_indices': [0], 'fsp_type': 1}])
        self.assertEqual(spawns['forward_spawn_comparison'],
                         {'unresolved_objectives': [], 'authored_only': [], 'census_only': [],
                          'fsp_type_differences': []})
        self.assertEqual(spawns['unresolved_links'], [])
        self.assertEqual([(row['spawn_token'], row['family'], row['slot']) for row in spawns['server_links']],
                         [(h(SPAWN['hosp']), 14, 0), (h(SPAWN['helo']), 2, 0)])
        core = layers['domination-core-bindings']
        self.assertEqual([row['client_network_index'] for row in core['mission_start']], [0, 1, 2])
        self.assertEqual(core['sim_schedule'], {'ordered_tokens': [h(OBJ['b']), h(OBJ['c']), h(OBJ['a'])]})
        self.assertEqual({row['owner_team'] for row in core['owners']}, {1})
        self.assertEqual(core['fsp_contracts'], spawns['forward_spawns'])
        self.assertEqual(core['platoons'], [{'token': h(PLATOON), 'slot': 4}])
        self.assertEqual(core['squads'], [{'token': h(0x77770000), 'slot': 0}])
        self.assertEqual([note.split(':')[0] for note in core['missing']], ['triggers', 'squad contents'])

    def test_decoded_field_partial_evidence_and_refusals(self):
        files = self.decoded_files()
        settled = json.loads(files[0][1])
        # Automatic authored ObjectIDs (0xffffffff) in a pool filled 0..n-1: ascending slot.
        layer = self.join_files(files, self.authored_with_ids((0xffffffff,) * 3))
        self.assertEqual(layer['objective-slot-bindings']['ordered_tokens_basis'], 'v212_tick_walk_ascending_slot')
        self.assertEqual(layer['objective-slot-bindings']['ordered_tokens'], [h(OBJ['b']), h(OBJ['c']), h(OBJ['a'])])
        # A hole in family 13, some explicit IDs, or a mismatch: no order is claimed.
        holed = copy.deepcopy(settled)
        holed['families']['13']['allocation'].update(contiguous_from_zero=False,
                                                     order='not_derivable_from_one_snapshot')
        for files_in, ids, note in (
                ([('settled', raw(holed))] + files[1:], (0xffffffff,) * 3,
                 'family 13 slots are not contiguous from zero'),
                (files, (0xffffffff, 0, 1), '1 of 3 objectives have no authored u16 ObjectID'),
                (files, (2, 0, 5), 'authored ObjectIDs differ from the net index')):
            layer = self.join_files(files_in, self.authored_with_ids(ids))
            self.assertIsNone(layer['objective-slot-bindings']['ordered_tokens'])
            self.assertEqual(layer['objective-slot-bindings']['ordered_tokens_note'], note)
            self.assertIn(note, ' '.join(layer['domination-core-bindings']['missing']))
        # "unresolved" references are reported, never used as links.
        doc = copy.deepcopy(settled)
        doc['families']['13']['rows'][2]['decoded']['forward_spawn'] = 'unresolved'
        doc['families']['39']['rows'][3]['decoded']['linked'] = 'unresolved'
        layer = self.join_files([('settled', raw(doc))] + files[1:])
        spawns = layer['spawn-pool-bindings']
        self.assertEqual(spawns['forward_spawns'], [])
        self.assertEqual(spawns['forward_spawn_comparison']['unresolved_objectives'], [h(OBJ['a'])])
        self.assertEqual(spawns['forward_spawn_comparison']['authored_only'], [[h(OBJ['a']), h(SPAWN['fwd'])]])
        # Only the settled link is unresolved; the timed snapshots have it.
        self.assertEqual(spawns['unresolved_links'], [])
        self.assertEqual(len(spawns['server_links']), 2)
        # State 13 is a valid 2.12 objective state.
        doc = copy.deepcopy(settled)
        for row in doc['families']['13']['rows']:
            row['decoded']['state'] = 13
        self.join_files([('settled', raw(doc))])
        cases = []
        doc = copy.deepcopy(settled)
        doc['families']['13']['rows'][2]['decoded']['forward_spawn']['token'] = h(SPAWN['s0'])
        cases.append(([('settled', raw(doc))], 'is not that census point'))
        doc = copy.deepcopy(settled)
        doc['families']['13']['rows'][0]['decoded'].pop('net_index')
        cases.append(([('settled', raw(doc))], 'net_index on some objectives only'))
        doc = copy.deepcopy(settled)
        doc['families']['13']['rows'][0]['decoded']['net_index'] = 5
        cases.append(([('settled', raw(doc))], 'net_index is not its slot'))
        doc = copy.deepcopy(settled)
        doc['families']['13']['rows'][0]['decoded']['state'] = 14
        cases.append(([('settled', raw(doc))], 'invalid .* state'))
        doc = copy.deepcopy(settled)
        doc['families']['39']['rows'][3]['decoded']['linked'] = 'elsewhere'
        cases.append(([('settled', raw(doc))], 'invalid linked entity'))
        doc = copy.deepcopy(settled)
        doc['families']['39']['rows'][3]['decoded']['enabled'] = 2
        cases.append(([('settled', raw(doc))], 'invalid enabled'))
        doc = copy.deepcopy(settled)
        doc['trigger'] = 'later'
        cases.append(([('settled', raw(doc))], 'settled, request or timed'))
        for files_in, message in cases:
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                self.join_files(files_in)

    def test_decoded_trigger_arrays_and_supply_positions(self):
        """First-capture shape: decoded trigger arrays, supply points without tokens, positions."""
        authored = neutral()
        authored['supply'] = [{'token': h(SUPPLY['p0']), 'authored_order': 0, 'position': [10.0, 5.0, 20.0]},
                              {'token': h(SUPPLY['p1']), 'authored_order': 1, 'position': [40.0, 5.0, 20.0]}]
        authored['spawns'][0]['position'] = [1.0, 2.0, 3.0]
        families = {13: [(2, OBJ['a']), (0, OBJ['b']), (1, OBJ['c'])],
                    39: [(0, SPAWN['s1']), (1, SPAWN['s0']), (2, SPAWN['fwd']), (3, SPAWN['hosp']),
                         (4, SPAWN['helo'])],
                    45: [(0, 0), (1, 0)]}

        def decoded(triggers=(TRIG['a1'], TRIG['a0']), supply=((40.01, 5.0, 20.0), (10.0, 5.0, 19.98)),
                    spawn=(1.0, 2.0, 3.0)):
            rows = {(13, 2): {'triggers': [h(t) for t in triggers]}, (13, 0): {'triggers': []},
                    (13, 1): {'triggers': []}}
            for slot, position in enumerate(supply):
                rows[(45, slot)] = {'position': list(position)}
            rows[(39, 1)] = {'position': list(spawn)}
            return rows

        def run(**changes):
            doc = client_doc('settled', families, decoded(**changes))
            return J['join'](J['load_census'](raw(doc)), J['load_authored']([('a', raw(authored))], MAP))

        layers = run()
        objectives = layers['objective-slot-bindings']
        # The objective's own array order wins over the authored order (a0, a1).
        self.assertEqual(objectives['trigger_index_basis'], 'census_decoded_array')
        self.assertEqual(objectives['objects'][2]['triggers'], [{'token': h(TRIG['a1']), 'trigger_index': 0},
                                                                {'token': h(TRIG['a0']), 'trigger_index': 1}])
        supply = layers['supply-bindings']['supply']
        self.assertEqual([(row['slot'], row['token'], row['join'], row['position_distance_m'])
                          for row in supply['providers']],
                         [(0, h(SUPPLY['p1']), 'position', 0.01), (1, h(SUPPLY['p0']), 'position', 0.02)])
        self.assertEqual(supply['unjoined_slots'], [])
        check = layers['spawn-pool-bindings']['position_check']
        self.assertEqual((check['checked'], check['over_tolerance']), (1, []))
        # A token-joined spawn far from its authored position is reported, not refused.
        check = run(spawn=(1.0, 2.5, 3.0))['spawn-pool-bindings']['position_check']
        self.assertEqual(check['over_tolerance'], [{'token': h(SPAWN['s0']), 'distance_m': 0.5}])
        for changes, message in (
                ({'triggers': (TRIG['a0'],)}, 'differ from the authored'),
                ({'triggers': (TRIG['a0'], TRIG['a1'], 0x22229999)},
                 'differ from the authored'),
                ({'supply': ((40.2, 5.0, 20.0), (10.0, 5.0, 20.0))}, 'm from the nearest authored placement'),
                ({'supply': ((40.0, 5.0, 20.0), (40.0, 5.0, 20.01))}, 'two census supply points join')):
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                run(**changes)
        # Two authored placements within the ambiguity margin: refused.
        authored['supply'][1]['position'] = [10.5, 5.0, 20.0]
        with self.assertRaisesRegex(ValueError, 'more than one authored placement'):
            run(supply=((10.0, 5.0, 20.0), (40.0, 5.0, 20.0)))
        # Joins that disagree on decoded fields: the client nulls them; the joiner notes it.
        doc = client_doc('settled', families)
        doc['families']['13']['rows'][0].update(decoded=None, decoded_observations=[{'file': 'a'}, {'file': 'b'}])
        census_doc = J['load_census'](raw(doc))
        self.assertTrue(any('differ between joins' in note for note in census_doc['unresolved']))

    def test_subpen_f3c_shapes(self):
        """Sub Pen F3c: generic turret tokens, replicated IDs, spawn fields."""
        authored = neutral()
        authored['supply'] = [{'token': h(SUPPLY['p0']), 'authored_order': 0, 'position': [10.0, 5.0, 20.0]},
                              {'token': h(SUPPLY['p1']), 'authored_order': 1, 'position': [40.0, 5.0, 20.0]}]
        authored['spawns'][1]['active'] = True  # s1
        families = {13: [(2, OBJ['a']), (0, OBJ['b']), (1, OBJ['c'])],
                    39: [(0, SPAWN['s1']), (1, SPAWN['s0']), (2, SPAWN['fwd']), (3, SPAWN['hosp']),
                         (4, SPAWN['helo'])],
                    45: [(0, 0), (1, 0)], 21: [(0, 0x25ed4cb7), (1, 0x25ed4cb7), (2, 0x25ed4cb7)]}
        decoded = {(13, 2): {'triggers': [h(TRIG['a0']), h(TRIG['a1'])]},
                   (13, 0): {'triggers': []}, (13, 1): {'triggers': []},
                   (45, 0): {'position': [10.0, 5.0, 20.0]}, (45, 1): {'position': [40.0, 5.0, 20.0]},
                   (39, 0): {'enabled': 0, 'active': 0, 'team': 1, 'spawn_type': 0, 'user_class': 0, 'category': 0}}

        def run(doc):
            return J['join'](J['load_census'](raw(doc)), J['load_authored']([('a', raw(authored))], MAP))

        doc = client_doc('settled', families, decoded)
        layers = run(doc)
        census = J['load_census'](raw(doc))
        self.assertTrue(any('share the generic token 0x25ed4cb7' in note for note in census['unresolved']))
        turrets = census['phases']['level_loaded']['families'][21]
        self.assertEqual([(e['slot'], e['token'], e['generic_token'], e['source']) for e in turrets['by_slot'].values()],
                         [(slot, None, '0x25ed4cb7', 'level') for slot in range(3)])
        spawn = {row['token']: row for row in layers['spawn-pool-bindings']['points']}[h(SPAWN['s1'])]
        self.assertEqual((spawn['enabled'], spawn['census_active'], spawn['census_team'], spawn['active']),
                         (False, False, 1, None))
        check = layers['spawn-pool-bindings']['field_check']
        self.assertEqual(check['active_mismatches'], [{'token': h(SPAWN['s1']), 'census': False, 'authored': True}])
        self.assertEqual(check['team_mismatches'], [])
        supply = layers['supply-bindings']['supply']
        self.assertEqual([(row['slot'], row['position_distance_m']) for row in supply['providers']], [(0, 0.0), (1, 0.0)])
        self.assertTrue(supply['authored_order_equals_slot'])
        # Without a tag the 0x800000 bit decides; the normaliser's source tag wins when present.
        replicated = client_doc('settled', {**families, 2: [(0, SPAWN['helo'])]}, decoded)
        row = replicated['families']['2']['rows'][0]
        row['packed_id'] = h(2 << 24)
        entry = J['load_census'](raw(replicated))['phases']['level_loaded']['families'][2]['by_slot'][0]
        self.assertEqual(entry['source'], 'replicated')
        row['source'] = 'level'
        entry = J['load_census'](raw(replicated))['phases']['level_loaded']['families'][2]['by_slot'][0]
        self.assertEqual(entry['source'], 'level')
        row['source'] = 'server'
        with self.assertRaisesRegex(ValueError, 'unknown source tag'):
            J['load_census'](raw(replicated))

    def test_a_neighbouring_objectives_trigger_is_refused_and_raw_arrays_decide(self):
        """The normaliser's pointer scan over-reads: objective b seems to hold a trigger of a."""
        families = {13: [(2, OBJ['a']), (0, OBJ['b']), (1, OBJ['c'])],
                    39: [(0, SPAWN['s1']), (1, SPAWN['s0']), (2, SPAWN['fwd']), (3, SPAWN['hosp']), (4, SPAWN['helo'])]}
        right = {h(OBJ['a']): [h(TRIG['a0']), h(TRIG['a1'])], h(OBJ['b']): [], h(OBJ['c']): []}

        def run(b=None, order=None, sha='0' * 64):
            """b: objective b's normalised array (None: the normaliser gave no arrays at all)."""
            arrays = {} if b is None else {(13, 2): {'triggers': right[h(OBJ['a'])]}, (13, 0): {'triggers': b},
                                           (13, 1): {'triggers': []}}
            doc = client_doc('settled', families, arrays)
            orders = None if order is None else J['load_trigger_orders']([('raw', raw({
                'format': 'mag_v212_census_trigger_order', 'schema_version': 2, 'engine_sha256': J['ENGINE_SHA'],
                'snapshots': [{'file': 'pool-census-001.json', 'sha256': sha, 'label': doc['label']}],
                'orders': {doc['label']: order}}))])
            return J['join'](J['load_census'](raw(doc)), J['load_authored']([('a', raw(neutral()))], MAP), orders)[
                'objective-slot-bindings']

        def triggers(layer):
            return {row['token']: [t['token'] for t in row['triggers']] for row in layer['objects']}

        with self.assertRaisesRegex(ValueError, f'{h(TRIG["a1"])} is authored under {h(OBJ["a"])}.*over-read'):
            run(b=[h(TRIG['a1'])])
        with self.assertRaisesRegex(ValueError, 'differ from the authored ones.*over-read'):
            run(b=[h(0x22229999)])
        # No normalised arrays: the raw ones, in their own order.
        layer = run(order=right)
        self.assertEqual((layer['trigger_index_basis'], triggers(layer)), ('census_raw_array', right))
        self.assertTrue(all('shared_triggers' not in row for row in layer['objects']))
        turned = dict(right, **{h(OBJ['a']): right[h(OBJ['a'])][::-1]})
        self.assertEqual(triggers(run(order=turned)), turned)
        # Both, agreeing or not.
        self.assertEqual(run(b=[], order=right)['trigger_index_basis'], 'census_raw_array')
        with self.assertRaisesRegex(ValueError, 'differ from its array in the raw snapshots.*over-read'):
            run(b=[h(TRIG['a1'])], order=right)
        with self.assertRaisesRegex(ValueError, 'differ from its array in the raw snapshots'):
            run(b=[], order=turned)
        # The raw arrays face the authored triggers too, cover every objective, and come from the same capture.
        with self.assertRaisesRegex(ValueError, 'differ from the authored ones'):
            run(order=dict(right, **{h(OBJ['b']): [h(TRIG['a1'])]}))
        with self.assertRaisesRegex(ValueError, f'lack objective {h(OBJ["c"])}'):
            run(order={key: value for key, value in right.items() if key != h(OBJ['c'])})
        with self.assertRaisesRegex(ValueError, 'were not read from the snapshot 0000'):
            run(order=right, sha='1' * 64)

    def test_client_569_fields(self):
        """mag-recomp #569: source tags, replicated rows, turret parents, raw mismatch, supersession,
        canonical labels and per-offset timed files."""
        families = {13: [(2, OBJ['a']), (0, OBJ['b']), (1, OBJ['c'])],
                    39: [(0, SPAWN['s1']), (1, SPAWN['s0']), (2, SPAWN['fwd']), (3, SPAWN['hosp']),
                         (4, SPAWN['helo']), (5, 0x33339999)],
                    21: [(0, 0x25ed4cb7), (1, 0x25ed4cb7)]}
        decoded = {(21, 0): {'parent': {'offset': 64, 'family': 37, 'slot': 0, 'packed_id': h(37 << 24 | 0x800000),
                                        'token': h(0x44445555), 'source': 'level'}},
                   (21, 1): {'parent': {'family': 14, 'slot': 3, 'allocated': False}},
                   (13, 2): {'state': 0, 'forward_spawn': {'family': 39, 'slot': 2, 'token': h(SPAWN['fwd']),
                                                           'source': 'level'}},
                   (13, 0): {'state': 0}, (13, 1): {'state': 0}}
        doc = client_doc('settled', families, decoded)
        for item in doc['families']['39']['rows']:
            item['source'] = 'level'
        # A creator-named spawn slot (no 0x800000): never joined, even with a token no catalog knows.
        extra = doc['families']['39']['rows'][5]
        extra.update(packed_id=h(39 << 24 | 5), source='replicated')
        doc['families']['39']['rows'][1]['raw_mismatch'] = [{'file': 'a', 'field': 'team', 'raw': 1, 'observer': 0}]
        doc['superseded'] = [{'file': 'pool-census-001.json', 'superseded_by': 'pool-census-002.json'}]
        doc['label'] = 'dom/test/' + MAP + '-Valor'
        doc['row']['canonical_label'] = f'dom/{MAP}/{MAP}-Valor'
        timed = client_doc('timed', {13: families[13]}, {(13, s): {'state': 0} for s in range(3)})
        timed.update(offset_ms=15000, label=doc['label'])
        timed['row']['canonical_label'] = doc['row']['canonical_label']
        census = J['load_census_group']([('s', raw(doc)), ('t', raw(timed))])
        self.assertEqual(census['row']['label'], f'dom/{MAP}/{MAP}-Valor')
        self.assertEqual(census['row']['raw_label'], 'dom/test/' + MAP + '-Valor')
        self.assertIn('mission_started', census['phases'])
        self.assertTrue(any('raw body and observer decode differ' in note for note in census['unresolved']))
        self.assertTrue(any('superseded snapshot pool-census-001.json' in note for note in census['unresolved']))
        layers = J['join'](census, J['load_authored']([('a', raw(neutral()))], MAP))
        spawns = layers['spawn-pool-bindings']
        self.assertEqual(len(spawns['points']), 5)
        self.assertEqual(spawns['replicated_entries'], [{'family': 39, 'slot': 5, 'packed_id': h(39 << 24 | 5),
                                                         'token': h(0x33339999)}])
        self.assertEqual(spawns['forward_spawns'][0]['spawn_token'], h(SPAWN['fwd']))
        self.assertEqual(spawns['server_created'][3]['slots'], [0, 1])
        self.assertEqual([entry['parent']['family'] for entry in
                          census['phases']['level_loaded']['families'][21]['by_slot'].values()], [37, 14])
        # A link to an unallocated slot is refused.
        bad = copy.deepcopy(doc)
        bad['families']['13']['rows'][2]['decoded']['forward_spawn']['allocated'] = False
        with self.assertRaisesRegex(ValueError, 'unallocated slot'):
            J['load_census_group']([('s', raw(bad))])

    def test_client_normaliser_refusals(self):
        base = {13: [(0, OBJ['a'])], 39: [(0, SPAWN['s0'])]}
        cases = []
        doc = client_doc('settled', base)
        doc['source_image_sha256'] = J['source_sets'].identity('retail-v1.0', 'engine')
        cases.append((doc, 'v1.0 engine'))
        doc = client_doc('settled', base)
        doc['families']['13'].update(consistent=False, rows=None)
        cases.append((doc, 'family 13 differs between joins'))
        doc = client_doc('settled', base)
        doc.update(row=None, row_error='label is not <mode>/<map>/<profile_id>')
        cases.append((doc, 'label did not parse'))
        doc = client_doc('settled', base)
        doc['families']['39']['kind'] = 'objective'
        cases.append((doc, "family 39 is not 'objective'"))
        doc = client_doc('settled', base)
        doc['families']['13']['rows'][0]['packed_id'] = packed(12, 0)
        cases.append((doc, 'is not family 13 slot 0'))
        cases.append((client_doc('request', base), 'level_loaded phase is required'))
        for doc, message in cases:
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                J['load_census'](raw(doc))
        with self.assertRaisesRegex(ValueError, 'duplicate phase'):
            J['load_census_group']([('a', raw(client_doc('settled', base))), ('b', raw(client_doc('settled', base)))])

    def test_first_sabotage_capture_shapes(self):
        """Shapes of the first real Sabotage captures (pre-F3c), on invented tokens."""
        families = {13: [(0, OBJ['a']), (1, OBJ['b']), (2, OBJ['c'])],
                    39: [(0, SPAWN['s0']), (1, SPAWN['fwd']), (2, SPAWN['s1']), (3, SPAWN['hosp']),
                         (4, SPAWN['helo'])]}
        decoded = {(39, slot): {'enabled': 0, 'spawn_type': 0, 'linked': None, 'handle': None} for slot in range(5)}
        decoded.update({(13, slot): {'state': 0, 'net_index': slot} for slot in range(3)})
        decoded[(39, 2)]['enabled'] = 1
        # A drop zone gated by an entity of a family no join reads (family 37 on the Sabotage maps).
        decoded[(39, 1)].update(spawn_type=5, linked={'family': 37, 'slot': 0, 'token': h(0x77770037)})
        settled = client_doc('settled', families, decoded)
        timed = client_doc('timed', families, {**decoded, **{(13, slot): {'state': 1, 'net_index': slot}
                                                             for slot in range(3)}})
        timed['offset_ms'] = 15000
        for doc in (settled, timed):
            # `--families all`: families no layer reads may differ between joins or repeat a token.
            doc['families']['44'] = {'family': 44, 'kind': None, 'consistent': False, 'rows': None,
                                     'variants': [{'rows': []}, {'rows': []}]}
            doc['families']['3'] = {'family': 3, 'kind': 'character', 'consistent': True, 'rows': [
                {'family': 3, 'slot': slot, 'packed_id': packed(3, slot), 'token': h(0x77770003)}
                for slot in range(2)]}
            doc['consistent'] = False
        census_doc = J['load_census_group']([('settled', raw(settled)), ('timed', raw(timed))])
        skipped = [note for note in census_doc['unresolved'] if note.startswith('families not read')]
        self.assertEqual(skipped, ['families not read by any layer, skipped: 3, 44'])
        layers = J['join'](census_doc, J['load_authored']([('a', raw(neutral()))], MAP))
        spawns = layers['spawn-pool-bindings']
        # The decoded enabled byte is kept as `enabled`; it is not the authored Active flag.
        self.assertEqual([(row['index'], row['enabled'], row['active']) for row in spawns['points']],
                         [(0, False, None), (1, False, None), (2, True, None), (3, False, None),
                          (4, False, None)])
        self.assertEqual(spawns['other_links'], [{
            'spawn_token': h(SPAWN['fwd']), 'spawn_slot': 1, 'family': 37, 'slot': 0, 'packed_id': packed(37, 0),
            'token': h(0x77770037), 'snapshot': {'phase': 'mission_started', 'offset_ms': 15000}, 'changed': []}])
        self.assertEqual((spawns['unresolved_links'], spawns['server_links']), ([], []))
        CENSUS['spawn_pool'](raw(spawns), MAP)

    def test_spawn_extraction_gives_authored_squad_lists_with_drop_zones(self):
        sets = J['source_sets']
        saved = copy.deepcopy(sets.SOURCE_SETS), copy.deepcopy(sets.LEVEL_CLVS)
        try:
            sets.SOURCE_SETS[V212]['roles']['level:' + MAP] = sets.role('e' * 64, 'derived', 'x')
            sets.LEVEL_CLVS[V212][MAP] = 'f' * 64

            def point(name, team, squad, slot, spawn_type=0):
                return {'name_token': h(SPAWN[name]), 'team': team, 'spawn_type': spawn_type,
                        'position_xyz': [1.0, 2.0, 3.0],
                        'squad_links': [{'team': team, 'platoon_id': 0, 'squad': squad, 'slot': slot}]}
            extraction = {'map': {'map': MAP}, 'parser_audit': {}, 'unresolved_squad_references': [],
                          'source': {'archive_sha256': 'e' * 64, 'clv_sha256': 'f' * 64},
                          'points': [point('s0', 0, 'Alpha', 0), point('fwd', 0, 'Alpha', 2, 5),
                                     point('helo', 0, 'Alpha', 1), point('s1', 1, 'Bravo', 0)]}
            authored = neutral()
            authored.pop('squads')
            inputs = [('neutral', raw(authored)), ('extraction', raw(extraction))]
            model = J['load_authored'](inputs, MAP)
            self.assertEqual(model['squads'], {(0, 0, 0): (h(SPAWN['s0']), h(SPAWN['helo']), h(SPAWN['fwd'])),
                                               (1, 0, 1): (h(SPAWN['s1']),)})
            self.assertIn('spawn_extraction', model['roles'])
            doc = census(mode='sabotage')
            for phase in doc['phases']:
                phase.pop('squads', None)
            spawns = J['join'](J['load_census'](raw(doc)), model)['spawn-pool-bindings']
            self.assertEqual(spawns['squad_basis'], 'authored_formula')
            self.assertEqual([(row['squad_index'], row['available']) for row in spawns['squads']],
                             [(0, [1, 4, 2]), (17, [0])])
            self.assertEqual([(row['spawn_point_index'], row['squad_indices']) for row in spawns['forward_spawns']],
                             [(2, [0])])
            extraction['source']['clv_sha256'] = '0' * 64
            with self.assertRaisesRegex(ValueError, 'not the 2.12 level'):
                J['load_authored']([('extraction', raw(extraction))], MAP)
            extraction['source']['clv_sha256'] = 'f' * 64
            extraction['points'][1]['squad_links'][0]['slot'] = 0
            with self.assertRaisesRegex(ValueError, 'duplicate squad list slot'):
                J['load_authored']([('extraction', raw(extraction))], MAP)
        finally:
            sets.SOURCE_SETS.clear()
            sets.SOURCE_SETS.update(saved[0])
            sets.LEVEL_CLVS.clear()
            sets.LEVEL_CLVS.update(saved[1])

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
