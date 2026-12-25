"""SYNTHETIC 2.12 pool-census consumers: layers come from the joiner over invented censuses.

The objective and spawn projectors read `mag_v212_objective_slot_bindings` and
`mag_v212_spawn_pool_bindings` and must never accept a v1.0 capture under 2.12.
"""
import argparse
import copy
import hashlib
import importlib.util
import json
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
TOOLS = ROOT / 'tools/extraction'
sys.path.insert(0, str(TOOLS))
import source_sets  # noqa: E402
import v212_census  # noqa: E402

JT = runpy.run_path(str(ROOT / 'tests/test_v212_pool_census_join.py'))
h, OBJ, TRIG, SPAWN, MAP = (JT[name] for name in ('h', 'OBJ', 'TRIG', 'SPAWN', 'MAP'))
V212 = source_sets.V212
ENGINE = source_sets.identity(V212, 'engine')


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def encode(value):
    return json.dumps(value).encode()


def layers(doc=None):
    return JT['joined'](doc)


def objective_raw(doc=None):
    return encode(layers(doc)['objective-slot-bindings'])


def spawn_raw(doc=None):
    return encode(layers(doc)['spawn-pool-bindings'])


def module(name):
    spec = importlib.util.spec_from_file_location(name.replace('-', '_'), TOOLS / name)
    loaded = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(loaded)
    return loaded


class LayerReaderTests(unittest.TestCase):
    def test_objective_layer_from_the_joiner_reads_slots_order_and_startup(self):
        census = v212_census.objective_slots(objective_raw(), MAP)
        self.assertEqual({t: row['object_index'] for t, row in census['objects'].items()},
                         {OBJ['b']: 0, OBJ['c']: 1, OBJ['a']: 2})
        self.assertEqual(census['objects'][OBJ['a']]['triggers'], [TRIG['a0'], TRIG['a1']])
        self.assertEqual(census['unbound'], {OBJ['ghost']})
        self.assertEqual(census['unauthored_slots'], [3])
        self.assertEqual(census['ordered_tokens'], [OBJ['c'], OBJ['a'], OBJ['b']])
        self.assertEqual((census['startup']['desired'], census['startup']['inactive']), ({1: 3}, 1))

    def test_layers_must_name_the_2_12_engine_census_and_no_v1_input(self):
        good = json.loads(objective_raw())
        for change, message in (
                (lambda l: l['source'].update(engine_sha256=source_sets.identity(source_sets.V1, 'engine')),
                 'not from the 2.12 engine'),
                (lambda l: l['source'].update(qualification='bounded_concurrent_token_slot_capture'),
                 'not a 2.12 pool census'),
                (lambda l: l['source']['census_sha256'].append(source_sets.identity(source_sets.V1, 'game_archive')),
                 'v1.0 input'),
                (lambda l: l['objects'][0].update(packed_id='0x0c800000'), 'packed ID'),
                (lambda l: l.update(map_name='other_map'), 'not \'mag_test_final\''),
                (lambda l: l['startup']['desired_mapping'].update({'1': 4}), 'contradicts')):
            with self.subTest(message=message):
                layer = copy.deepcopy(good)
                change(layer)
                with self.assertRaisesRegex(ValueError, message):
                    v212_census.objective_slots(encode(layer), MAP)

    def test_spawn_layer_reads_indices_squads_and_forward_links_in_either_basis(self):
        pool = v212_census.spawn_pool(spawn_raw(), MAP)
        self.assertEqual(v212_census.spawn_index_basis(pool), 'v212_pool_census_slots')
        self.assertEqual(pool['points'][SPAWN['s0']]['index'], 1)
        self.assertEqual(pool['squads'][0]['members'], [1, 2])
        self.assertEqual(pool['forward_spawns'][0]['squads'], [0])
        doc = JT['census']()
        for phase in doc['phases'][:2]:
            for row in phase['families']['39']['entries']:
                row['point_index'] = 10 + row['slot']
        pool = v212_census.spawn_pool(spawn_raw(doc), MAP)
        self.assertEqual(v212_census.spawn_index_basis(pool), 'v212_pool_census_point_index')
        self.assertEqual((pool['points'][SPAWN['s0']]['index'], pool['points'][SPAWN['s0']]['slot']), (11, 1))


    def test_spawn_layer_without_pool_order_or_census_squads_reads_authored_squads(self):
        doc = JT['census']()
        for phase in doc['phases'][:2]:
            phase.pop('spawn_pool_order', None)
            phase.pop('squads', None)
        layer = json.loads(spawn_raw(doc))
        self.assertEqual((layer['pool_order_equals_index'], layer['squad_basis']), (None, 'authored_formula'))
        pool = v212_census.spawn_pool(encode(layer), MAP)
        self.assertIsNone(pool['points'][SPAWN['s0']]['pool_position'])
        self.assertEqual(pool['squad_basis'], 'authored_formula')
        self.assertEqual(pool['squads'][0]['members'], [1, 2])
        layer['points'][0]['pool_position'] = 0
        with self.assertRaisesRegex(ValueError, 'every point or none'):
            v212_census.spawn_pool(encode(layer), MAP)


class LevelLoadStateTests(unittest.TestCase):
    @staticmethod
    def startup(*rows):
        return {'observed': {name: dict(level_loaded_state=loaded, mission_started_state=started,
                                        authored_initial_state=authored)
                             for name, (loaded, started, authored) in enumerate(rows)}}

    def test_the_settled_state_counts_unless_it_was_taken_after_mission_start(self):
        early = self.startup((0, 1, 0), (0, 0, 0), (3, 3, 0))
        self.assertEqual([v212_census.inactive_at_load(early, i) for i in range(3)], [True, True, False])
        # Every objective already holds its mission-started state: the authored start decides.
        late = self.startup((1, 1, 0), (0, 0, 0), (1, 1, 2))
        self.assertEqual([v212_census.inactive_at_load(late, i) for i in range(3)], [True, True, False])
        # Nothing moved at all: that is an observation of inactive objectives.
        still = self.startup((0, 0, 0), (0, 0, None))
        self.assertTrue(v212_census.inactive_at_load(still, 1))
        self.assertFalse(v212_census.inactive_at_load(self.startup((1, 1, None)), 0))


class ObjectiveRuntimeTests(unittest.TestCase):
    def test_2_12_slots_and_startup_states_come_from_the_census_only(self):
        runtime = runpy.run_path(str(TOOLS / 'project-retail-objective-runtime.py'))
        authored = [{'raw_token_expected': h(OBJ[name]), 'authored_initial_state': state, 'authored_active': active}
                    for name, state, active in (('a', 1, True), ('b', 1, True), ('c', 0, False))]
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'layer.json'
            raw = objective_raw()
            path.write_bytes(raw)
            args = argparse.Namespace(census_bindings=path)
            slots, states, source = runtime['census_slots'](args, MAP, authored, [h(TRIG['a0'])])
            self.assertEqual(slots, {h(OBJ['a']): 2, h(OBJ['b']): 0, h(OBJ['c']): 1})
            self.assertEqual(states, {h(OBJ['a']): 3, h(OBJ['b']): 3, h(OBJ['c']): 1})
            self.assertEqual(source, {'binding_capture_sha256': sha(raw), 'startup_proof_sha256': sha(raw),
                                      'source_image_sha256': ENGINE, 'capture_qualification': 'v212_pool_census'})
            with self.assertRaisesRegex(ValueError, 'without a 2.12 client slot'):
                runtime['census_slots'](args, MAP, authored + [{'raw_token_expected': h(OBJ['ghost']),
                                                                'authored_initial_state': 0,
                                                                'authored_active': False}], [])
            authored[0]['authored_initial_state'] = 2
            with self.assertRaisesRegex(ValueError, 'differs from the 2.12 catalog'):
                runtime['census_slots'](args, MAP, authored, [])
            layer = json.loads(raw)
            layer['startup'] = None
            path.write_bytes(encode(layer))
            with self.assertRaisesRegex(ValueError, 'no mission-start phase'):
                runtime['census_slots'](args, MAP, authored, [])

    def test_per_level_rules_name_the_maps_own_level(self):
        match = runpy.run_path(str(TOOLS / 'project-retail-objective-runtime.py'))['match_rules']
        levels = {f'GameLevelData{i}': {'GameLevelData': {'m_levelName': f'map_{i}', 'm_gameRules': {
            'EndGameDelay': 1000, 'MajorVictoryPercent': 70}}} for i in range(3)}
        rules = {'resources': {'settings/gameproperties.zpr': {'sha256': 'a' * 64, 'parameters': {
            'GameCreationPropertiesTable': {'m_gameCreationTypes': {'Invented': {'GameCreationType': {
                'm_gameType': 'GameType64', 'm_gameLevels': levels}}}}}}}}
        _, source = match(rules, 'map_2')
        self.assertTrue(source['game_rules_json_pointer'].endswith('/GameLevelData2/GameLevelData/m_gameRules'))
        with self.assertRaisesRegex(ValueError, 'selected level'):
            match(rules, 'map_9')


class InitialObjectiveTests(unittest.TestCase):
    def setUp(self):
        self.common = runpy.run_path(str(TOOLS / 'project-retail-acquisition-initial-objectives.py'))
        self.census = v212_census.objective_slots(objective_raw(), MAP)
        self.authored = {OBJ[name]: 'ObjectiveSecureAndHoldProperties' for name in ('a', 'b', 'c', 'ghost')}

    def test_bound_objectives_keep_census_slots_and_lists_refuse_uncreated_targets(self):
        objects, by_token = self.common['census_objects'](self.census, self.authored)
        self.assertEqual([(row['token'], row['object_index'], row['initial_state']) for row in objects],
                         [(h(OBJ['b']), 0, 0), (h(OBJ['c']), 1, 0), (h(OBJ['a']), 2, 0)])
        lists = [{'team': 0, 'platoon': 0, 'squad': 1, 'squad_index': 1,
                  'entries': [{'objective_token': h(OBJ['a']), 'order': 1}, {'objective_token': h(OBJ['a']), 'order': 1}]}]
        squads = self.common['census_squads'](lists, by_token, self.census['unbound'], 1)
        self.assertEqual(squads[0]['authored_objectives'], [{'object_index': 2, 'order': 1}] * 2)
        self.assertEqual(squads[0]['initial_objective_index'], 65535)
        lists[0]['entries'].append({'objective_token': h(OBJ['ghost']), 'order': 2})
        with self.assertRaisesRegex(ValueError, 'did not create'):
            self.common['census_squads'](lists, by_token, self.census['unbound'], 1)

    def test_authored_objectives_must_be_bound_or_declared_and_classes_agree(self):
        authored = {**self.authored, 0x11110077: 'ObjectiveSecureAndHoldProperties'}
        with self.assertRaisesRegex(ValueError, 'neither bound nor declared unbound'):
            self.common['census_objects'](self.census, authored)
        classes = {'ObjectiveSecureAndHoldProperties': 'ClientObjectiveSecureAndHold'}
        with self.assertRaisesRegex(ValueError, 'differs from the authored class'):
            self.common['census_objects'](self.census, {**self.authored, OBJ['c']: 'ObjectiveSecureAndHoldProperties'},
                                          classes)
        for row in self.census['objects'].values():  # a normaliser that only names the family decodes no class
            row['class'] = 'objective'
        self.assertEqual(len(self.common['census_objects'](self.census, self.authored, classes)[0]), 3)

    def test_source_names_the_engine_census_and_pre_mission_scope(self):
        source = self.common['census_source']('d' * 64, self.census)
        self.assertEqual(source['source_image_sha256'], ENGINE)
        self.assertEqual(source['capture_qualification'], 'v212_pool_census')
        self.assertEqual(source['initial_load_scope'], 'pre_mission_start_before_dynamic_creation')


class DominationTriggerTests(unittest.TestCase):
    def inputs(self, layer):
        raw = encode(layer)
        metadata = {'format': 'mag_retail_domination_map_metadata', 'schema_version': 1, 'mode_enum': 'GameType256',
                    'source_set': V212, 'maps': [{'map': {'map': MAP}, 'objective_trigger_volumes': [
                        {'objective_token': h(OBJ['a']), 'triggers': [
                            {'trigger_token': h(TRIG[name]), 'objective_token': h(OBJ['a'])} for name in ('a1', 'a0')]}]}]}
        metadata_raw = encode(metadata)
        catalog = {'format': 'mag_retail_objective_catalog', 'schema_version': 1, 'game_type': 2, 'map_name': MAP,
                   'entity_family': 12, 'network_type': 12,
                   'source': {'source_image_sha256': ENGINE, 'authored_catalog_sha256': sha(metadata_raw),
                              'binding_capture_sha256': sha(raw), 'capture_qualification': 'v212_pool_census'},
                   'objects': [{'token': h(OBJ[name]), 'object_index': index, 'initial_state': 0}
                               for name, index in (('b', 0), ('c', 1), ('a', 2))]}
        return metadata_raw, raw, encode(catalog)

    def test_trigger_vectors_follow_the_census_order(self):
        triggers = runpy.run_path(str(TOOLS / 'project-retail-domination-triggers.py'))
        result = triggers['project_v212'](*self.inputs(json.loads(objective_raw())))
        self.assertEqual([(row['object_index'], row['trigger_index'], row['authored_volume']['trigger_token'])
                          for row in result['triggers']], [(2, 0, h(TRIG['a0'])), (2, 1, h(TRIG['a1']))])
        self.assertEqual(result['source']['native_elf_sha256'], ENGINE)
        layer = json.loads(objective_raw())
        layer['trigger_index_basis'] = 'authored_order'
        with self.assertRaisesRegex(ValueError, 'trigger order'):
            triggers['project_v212'](*self.inputs(layer))

    def test_a_trigger_under_two_objectives_is_refused(self):
        triggers = runpy.run_path(str(TOOLS / 'project-retail-domination-triggers.py'))
        layer = json.loads(objective_raw())
        b = next(row for row in layer['objects'] if row['token'] == h(OBJ['b']))
        b['triggers'] = [{'token': h(TRIG['a1']), 'trigger_index': 0}]
        with self.assertRaisesRegex(ValueError, 'must be unique'):
            triggers['project_v212'](*self.inputs(layer))
        # A layer joined while over-read arrays were accepted as shared triggers.
        b['shared_triggers'] = [{'token': h(TRIG['a1']), 'authored_owner': h(OBJ['a'])}]
        with self.assertRaisesRegex(ValueError, 'join it again'):
            triggers['project_v212'](*self.inputs(layer))

    def test_gameplay_refuses_a_sim_order_that_differs_from_the_slots(self):
        gameplay = runpy.run_path(str(TOOLS / 'project-retail-domination-gameplay-objectives.py'))
        layer = json.loads(objective_raw())
        metadata_raw, raw, catalog_raw = self.inputs(layer)
        with self.assertRaisesRegex(ValueError, 'our own server.*--engine'):  # states the client was sent
            gameplay['project_v212'](metadata_raw, catalog_raw, raw)
        layer['startup']['basis'] = 'v212_engine_mission_start_rule'
        metadata_raw, raw, catalog_raw = self.inputs(layer)
        with self.assertRaisesRegex(ValueError, 'Client and Sim objective bindings disagree'):
            gameplay['project_v212'](metadata_raw, catalog_raw, raw)


class SpawnPoolBindingTests(unittest.TestCase):
    def setUp(self):
        self.saved = copy.deepcopy(source_sets.SOURCE_SETS), copy.deepcopy(source_sets.LEVEL_CLVS)
        source_sets.SOURCE_SETS[V212]['roles']['level:' + MAP] = source_sets.role('e' * 64, 'derived', 'x')
        source_sets.LEVEL_CLVS[V212][MAP] = 'f' * 64
        self.builder = module('build-retail-spawn-catalog.py')
        doc = JT['census']()
        for phase in doc['phases'][:2]:
            for row in phase['families']['39']['entries']:
                row['active'] = row['token'] in (h(SPAWN['s0']), h(SPAWN['s1']))
        self.layer = v212_census.spawn_pool(spawn_raw(doc), MAP)

    def tearDown(self):
        source_sets.SOURCE_SETS.clear()
        source_sets.SOURCE_SETS.update(self.saved[0])
        source_sets.LEVEL_CLVS.clear()
        source_sets.LEVEL_CLVS.update(self.saved[1])

    def catalog(self, game_type):
        order = ('s0', 's1', 'fwd', 'hosp', 'helo')  # authored order differs from the client slots
        locations = [{'index': i, 'token': SPAWN[name], 'kind': 'insertion' if name in ('s0', 's1') else 'unsupported',
                      'active': name in ('s0', 's1'), 'position': {'x': 1.0 + i, 'y': 2.0, 'z': 3.0}}
                     for i, name in enumerate(order)]
        source = {'game_archive_sha256': source_sets.identity(V212, 'game_archive'), 'level_archive_sha256': 'e' * 64,
                  'level_clv_sha256': 'f' * 64, 'unsupported_spawn_links': [{'index': 2}]}
        squad = {'index': 0, 'team': 0, 'platoon': 0, 'squad': 0, 'faction': None, 'available': [0], 'default_spawn': 0}
        return {'format': 'mag_spawn_catalog', 'schema_version': 1, 'source': json.dumps(source),
                'match_profile': {'game_type': game_type, 'has_objectives': False},
                'active': {'map_name': MAP, 'squad_index': 0, 'default_spawn': 0, 'available': [0]},
                'maps': [{'name': MAP, 'spawn_count': 5, 'locations': locations, 'owner_faction': 2,
                          'runtime_indices_verified': False, 'squads': [squad]}]}

    def test_indices_become_census_slots_and_forward_links_stay_with_the_mode_projector(self):
        result = self.builder.bind_pool(self.catalog(2), self.layer)
        world = result['maps'][0]
        self.assertEqual([(row['index'], row['token']) for row in world['locations']],
                         [(0, SPAWN['s1']), (1, SPAWN['s0']), (2, SPAWN['fwd']), (3, SPAWN['hosp']), (4, SPAWN['helo'])])
        self.assertEqual((world['runtime_indices_verified'], world['runtime_indices_basis']),
                         (True, 'v212_pool_census_slots'))
        self.assertEqual(world['squads'][0]['available'], [1])
        self.assertEqual(result['active']['default_spawn'], 1)
        source = json.loads(result['source'])
        self.assertEqual(source['pool_census']['forward_links_for_mode_projectors'], 1)
        self.assertEqual(source['pool_census']['engine_sha256'], ENGINE)
        self.assertNotIn('forward_spawns', world)

    def test_sabotage_forward_links_open_authored_drop_zones(self):
        objectives = {'format': 'mag_retail_objective_catalog', 'map_name': MAP,
                      'source': {'source_image_sha256': ENGINE, 'capture_qualification': 'v212_pool_census',
                                 'binding_capture_sha256': 'c' * 64},
                      'objects': [{'token': h(OBJ['a']), 'object_index': 2}]}
        point = {'name_token': h(SPAWN['fwd']), 'spawn_type': 5, 'category': 2, 'active': False, 'user_class': 0,
                 'snap_to_terrain': False, 'radius': 1.0, 'position_xyz': [3.0, 2.0, 3.0], 'rotation_xyz': [0, 90, 0]}
        with self.assertRaisesRegex(SystemExit, 'need --objective-catalog'):
            self.builder.bind_pool(self.catalog(0), self.layer)
        result = self.builder.bind_pool(self.catalog(0), self.layer, {'points': [point]}, objectives, b'objectives')
        world = result['maps'][0]
        self.assertEqual(world['forward_spawns'], [{'objective_index': 2, 'squad_index': 0, 'spawn_point_index': 2}])
        self.assertEqual(world['locations'][2]['kind'], 'parachute')
        self.assertEqual(world['locations'][2]['parachute']['yaw'], 256)
        self.assertTrue(result['match_profile']['has_objectives'])
        objectives['source']['source_image_sha256'] = source_sets.identity(source_sets.V1, 'engine')
        with self.assertRaisesRegex(SystemExit, 'pool-census objective catalog'):
            self.builder.bind_pool(self.catalog(0), self.layer, {'points': [point]}, objectives, b'objectives')

    def test_an_acquisition_catalog_with_its_objectives_says_so(self):
        objectives = {'format': 'mag_retail_objective_catalog', 'map_name': MAP,
                      'source': {'source_image_sha256': ENGINE, 'capture_qualification': 'v212_pool_census',
                                 'binding_capture_sha256': 'c' * 64},
                      'objects': [{'token': h(OBJ['a']), 'object_index': 2}]}
        self.assertFalse(self.builder.bind_pool(self.catalog(1), self.layer)['match_profile']['has_objectives'])
        result = self.builder.bind_pool(self.catalog(1), self.layer, None, objectives, b'objectives')
        source = json.loads(result['source'])
        self.assertTrue(result['match_profile']['has_objectives'])
        self.assertEqual(source['objective_runtime_activation'],
                         {'objective_catalog_sha256': sha(b'objectives'), 'binding_capture_sha256': 'c' * 64})
        self.assertEqual(source['pool_census']['forward_links_for_mode_projectors'], 1)
        self.assertNotIn('forward_spawns', result['maps'][0])  # the Structural provider activates them
        domination = self.builder.bind_pool(self.catalog(2), self.layer, None, objectives, b'objectives')
        self.assertTrue(domination['match_profile']['has_objectives'])  # the FSP bindings activate its points
        self.assertNotIn('forward_spawns', domination['maps'][0])
        with self.assertRaisesRegex(SystemExit, 'for Sabotage, Acquisition and Domination'):
            self.builder.bind_pool(self.catalog(3), self.layer, None, objectives, b'objectives')
        objectives['objects'][0]['object_index'] = 1
        with self.assertRaisesRegex(SystemExit, 'differs from the objective catalog'):
            self.builder.bind_pool(self.catalog(1), self.layer, None, objectives, b'objectives')
        objectives['source']['initial_load_scope'] = 'pre_mission_start_before_dynamic_creation'
        with self.assertRaisesRegex(SystemExit, 'not the initial-load one'):
            self.builder.bind_pool(self.catalog(1), self.layer, None, objectives, b'objectives')

    def test_census_without_active_keeps_authored_active_and_sabotage_drop_radius(self):
        # The client's decoded `enabled` byte is not the Active flag: a layer from client files has
        # no Active, so the authored 2.12 flag stands and the provenance says so.
        doc = JT['census']()
        for phase in doc['phases'][:2]:
            for row in phase['families']['39']['entries']:
                row.pop('active', None)
        layer = v212_census.spawn_pool(spawn_raw(doc), MAP)
        result = self.builder.bind_pool(self.catalog(2), layer)
        self.assertEqual(json.loads(result['source'])['pool_census']['active_basis'], 'authored')
        self.assertEqual([row['active'] for row in result['maps'][0]['locations']],
                         [True, True, False, False, False])
        self.assertEqual(json.loads(self.builder.bind_pool(self.catalog(2), self.layer)['source'])
                         ['pool_census']['active_basis'], 'census')
        doc['phases'][0]['families']['39']['entries'][0]['active'] = True
        with self.assertRaisesRegex(SystemExit, 'for some spawn points only'):
            self.builder.bind_pool(self.catalog(2), v212_census.spawn_pool(spawn_raw(doc), MAP))
        # 2.12 Sabotage drop zones author radius 0 or 20; the pose does not use it, the provenance keeps it.
        objectives = {'format': 'mag_retail_objective_catalog', 'map_name': MAP,
                      'source': {'source_image_sha256': ENGINE, 'capture_qualification': 'v212_pool_census',
                                 'binding_capture_sha256': 'c' * 64},
                      'objects': [{'token': h(OBJ['a']), 'object_index': 2}]}
        for radius in (0.0, 20.0):
            point = {'name_token': h(SPAWN['fwd']), 'spawn_type': 5, 'category': 2, 'active': False,
                     'user_class': 0, 'snap_to_terrain': False, 'radius': radius, 'position_xyz': [3.0, 2.0, 3.0],
                     'rotation_xyz': [0, 90, 0]}
            result = self.builder.bind_pool(self.catalog(0), self.layer, {'points': [point]}, objectives, b'o')
            self.assertEqual(json.loads(result['source'])['forward_spawn_projection']['authored_radius_m'],
                             {'2': radius})
            self.assertEqual(result['maps'][0]['locations'][2]['parachute']['spacing_m'], 10.0)
        point['radius'] = -1.0
        with self.assertRaisesRegex(SystemExit, 'invalid drop radius'):
            self.builder.bind_pool(self.catalog(0), self.layer, {'points': [point]}, objectives, b'o')

    def test_refuses_a_catalog_or_census_that_disagrees(self):
        catalog = self.catalog(2)
        catalog['maps'][0]['locations'][0]['active'] = False
        with self.assertRaisesRegex(SystemExit, 'census Active differs'):
            self.builder.bind_pool(catalog, self.layer)
        catalog = self.catalog(2)
        source = json.loads(catalog['source'])
        source['level_clv_sha256'] = '0' * 64
        catalog['source'] = json.dumps(source)
        with self.assertRaisesRegex(SystemExit, 'built from the 2.12 source set'):
            self.builder.bind_pool(catalog, self.layer)
        catalog = self.catalog(2)
        catalog['maps'][0]['locations'].pop()
        catalog['maps'][0]['spawn_count'] = 4
        with self.assertRaisesRegex(SystemExit, 'does not author'):
            self.builder.bind_pool(catalog, self.layer)


class CommandLineTests(unittest.TestCase):
    def run_tool(self, name, *args):
        return subprocess.run([sys.executable, '-B', str(TOOLS / name), *args], capture_output=True, text=True)

    def test_2_12_runs_refuse_v1_receipts_and_v1_runs_refuse_census_layers(self):
        cases = {
            'project-retail-objective-runtime.py': ['--catalog', 'C', '--rules', 'R', '--output', 'O'],
            'project-retail-acquisition-initial-objectives.py': ['--spawn-catalog', 'S', '--native-elf', 'E',
                                                                 '--output', 'O'],
            'project-retail-domination-initial-objectives.py': ['--metadata', 'M', '--native-elf', 'E',
                                                                '--map', 'mag_baku_final', '--output', 'O'],
            'project-retail-domination-triggers.py': ['--metadata', 'M', '--objective-catalog', 'C',
                                                      '--native-elf', 'E', '--output', 'O'],
            'project-retail-domination-spawns.py': ['--spawn-catalog', 'S', '--native-elf', 'E', '--output', 'O'],
            'project-retail-domination-gameplay-objectives.py': ['--metadata', 'M', '--initial', 'I',
                                                                 '--native-elf', 'E', '--output', 'O'],
        }
        census = {'project-retail-domination-spawns.py': '--pool-bindings'}
        for name, args in cases.items():
            flag = census.get(name, '--census-bindings')
            with self.subTest(tool=name):
                crossed = self.run_tool(name, '--source-set', 'retail-v2.12', *args, flag, 'L', '--bindings', 'B')
                self.assertEqual(crossed.returncode, 2, crossed.stderr)
                v1 = self.run_tool(name, '--source-set', 'retail-v1.0', *args, flag, 'L')
                self.assertEqual(v1.returncode, 2, v1.stderr)
                missing = self.run_tool(name, *args)
                self.assertEqual(missing.returncode, 2)
                self.assertIn('--source-set', missing.stderr)

    def test_observer_and_interdiction_name_their_only_build(self):
        observer = self.run_tool('project-retail-objective-observer.py', '--source-set', 'retail-v2.12',
                                 '--catalog', 'C', '--spawn-observer', 'S', '--pool-proof', 'P',
                                 '--binding-proof', 'B', '--startup-proof', 'U', '--output', 'O')
        self.assertEqual(observer.returncode, 2)
        self.assertIn('pool census', observer.stderr)
        interdiction = self.run_tool('project-retail-interdiction-spawns.py', '--source-set', 'retail-v1.0',
                                     '--metadata', 'M', '--bindings', 'B', '--native-elf', 'E', '--output', 'O',
                                     '--infantry-policy', 'authored-basic-alternates', '--attacking-faction', 'Valor')
        self.assertEqual(interdiction.returncode, 2)
        self.assertIn('2.12 DLC mode', interdiction.stderr)


class RewardTests(unittest.TestCase):
    def test_2_12_rewards_need_the_2_12_engine_and_census(self):
        rewards = runpy.run_path(str(TOOLS / 'project-retail-objective-rewards.py'))
        catalog = {'format': 'mag_retail_objective_catalog', 'schema_version': 1, 'application_id': 20231,
                   'protocol': 1740, 'entity_family': 12, 'network_type': 12, 'game_type': 2,
                   'source': {'authored_catalog_sha256': sha(b'{}'), 'source_image_sha256': rewards['RETAIL_SHA'],
                              'capture_qualification': 'native_source_gameplay'}}
        with self.assertRaisesRegex(ValueError, 'source image'):
            rewards['project'](encode(catalog), b'{}', V212)
        catalog['source']['source_image_sha256'] = ENGINE
        with self.assertRaisesRegex(ValueError, 'gameplay qualification'):
            rewards['project'](encode(catalog), b'{}', V212)


if __name__ == '__main__':
    unittest.main()
