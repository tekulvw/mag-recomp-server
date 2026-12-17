"""SYNTHETIC contracts for the 2.12 helpers of project-retail-hospital-turrets.py.

Engines, archives, item catalogs and Armories are invented; the 2.12 source-set identities are
repinned to them locally. No original bytes are used.
"""
import copy
import hashlib
import importlib.util
import json
from pathlib import Path
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
TOOLS = ROOT / 'tools/extraction'
sys.path.insert(0, str(TOOLS))
sys.path.insert(0, str(ROOT / 'tests'))
import native_matcher as nm  # noqa: E402
import source_sets  # noqa: E402
import test_native_matcher as synthetic  # noqa: E402
import struct  # noqa: E402

V212 = 'retail-v2.12'
SCRIPTS = '/run/mag/ps3/scripts/'


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def encode(value):
    return json.dumps(value, indent=2).encode()


def archive_bytes(resources):
    """An invented uncompressed PSARC (one 64 KiB block per member) with a manifest member first."""
    payloads = [('\n'.join(resources) + '\n').encode(), *resources.values()]
    count = len(payloads)
    assert all(len(value) < 65536 for value in payloads)
    toc = 32 + 30 * count + 2 * count
    raw = bytearray(struct.pack('>4sI4sIIIII', b'PSAR', 0x10003, b'zlib', toc, 30, count, 65536, 0))
    offset = toc
    for index, value in enumerate(payloads):
        raw.extend(bytes(16) + struct.pack('>I', index) + len(value).to_bytes(5, 'big') + offset.to_bytes(5, 'big'))
        offset += len(value)
    raw.extend(b''.join(len(value).to_bytes(2, 'big') for value in payloads))
    raw.extend(b''.join(payloads))
    return bytes(raw)


def repin(role, raw):
    source_sets.SOURCE_SETS[V212]['roles'][role]['sha256'] = sha(raw)


def load(name='project-retail-hospital-turrets'):
    spec = importlib.util.spec_from_file_location('synthetic_' + name.replace('-', '_'), TOOLS / (name + '.py'))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def witness_document(old, new, targets):
    """A real native map and witness document over invented engines (v1 and 2.12 repinned)."""
    source_sets.SOURCE_SETS['retail-v1.0']['roles']['engine']['sha256'] = sha(old)
    repin('engine', new)
    mapping = nm.Matcher(nm.Image(old), nm.Image(new)).run(nm.merge_targets([targets]))
    return load('project-retail-native-witnesses').project(new, json.dumps(mapping).encode(), V212)


class Items:
    """An invented 2.12 item catalog, script overlay and Armory with two weapons per faction."""

    def __init__(self):
        self.members = {SCRIPTS + name: f'invented {name}'.encode()
                        for name in ('item_list.zpr', 'weapons.lua', 'hitscanammo.lua', 'projectileammo.lua')}
        self.game = archive_bytes(self.members)
        repin('game_archive', self.game)
        items, armory = {}, []
        for faction in range(3):
            for ordinal in range(2):
                ref = f'FactionItemList{faction + 1}:{ordinal}'
                items[ref] = {'authored_ref': ref, 'name': f'weapon_{faction}_{ordinal}', 'item_type': 'kWeapon'}
                armory.append({'authored_ref': ref, 'wire_id': 1074 + 1024 * faction + ordinal})
        self.catalog = encode({'schema_version': 2, 'application_id': 20231,
                               'build': {'source_archive_sha256': sha(self.game)},
                               'sources': {name.rsplit('/', 1)[1]: {'sha256': sha(raw)}
                                           for name, raw in self.members.items()},
                               'items': items})
        repin('items', self.catalog)
        self.armory = {'schema_version': 1, 'application_id': 20231, 'profile': 'retail-v2.12-bootstrap',
                       'engine_sha256': source_sets.identity(V212, 'engine'), 'items': armory, 'factions': []}

    def read(self, name):
        return self.members[name]


def stw(register, displacement, base):
    return (36 << 26) | (register << 21) | (base << 16) | (displacement & 0xffff)


def named_engine(family=14, capacity=16, widths=(3, 7)):
    """An invented 2.12 engine: a pool registration named DefensiveEmplacement and a named markup."""
    toc = synthetic.DATA + 0x8000
    registration = [synthetic.stdu(0x80), synthetic.MFLR, synthetic.lwz(4, -0x7ff8),
                    synthetic.bl(0x10208 + 4, 0x10400), synthetic.NOP, synthetic.li(5, capacity),
                    synthetic.li(6, family), synthetic.bl(0x10208 + 28, 0x10400), synthetic.BLR]
    markup = [synthetic.stdu(0x80), synthetic.MFLR, synthetic.lwz(4, -0x7ff4), synthetic.bl(0x10308 + 4, 0x10400),
              synthetic.li(9, widths[0]), synthetic.li(0, widths[1]), stw(9, 20, 7), stw(0, 24, 7), synthetic.BLR]
    lookup = [synthetic.stdu(0x80), synthetic.lwz(4, -0x7ff4), synthetic.BLR]
    cells = {toc - 0x7ff8: (synthetic.DATA + 0x100).to_bytes(4, 'big'),
             toc - 0x7ff4: (synthetic.DATA + 0x140).to_bytes(4, 'big'),
             synthetic.DATA + 0x100: b'DefensiveEmplacement\0', synthetic.DATA + 0x140: b'NetVehicle6to6\0'}
    return synthetic.elf([(0x10200, registration), (0x10300, markup), (0x10400, [synthetic.stdu(0x20), synthetic.BLR]),
                          (0x10500, lookup)], cells, toc)


class HelperTests(unittest.TestCase):
    def setUp(self):
        self.saved = copy.deepcopy(source_sets.SOURCE_SETS)

    def tearDown(self):
        source_sets.SOURCE_SETS.clear()
        source_sets.SOURCE_SETS.update(self.saved)

    def test_armory_binding_takes_2_12_wire_ids_and_refuses_v1_inputs(self):
        items = Items()
        tool = load()
        catalog, ids, members = tool.require_armory_binding(items.catalog, encode(items.armory), items.read)
        self.assertEqual(ids['FactionItemList2:1'], 2099)
        self.assertEqual(set(members), set(items.members))
        with self.assertRaisesRegex(ValueError, 'items: input is not the retail-v2.12 source'):
            tool.require_armory_binding(items.catalog + b' ', encode(items.armory), items.read)
        stale = dict(items.armory, engine_sha256=source_sets.identity('retail-v1.0', 'engine'))
        with self.assertRaisesRegex(ValueError, 'not the 2.12 Armory'):
            tool.require_armory_binding(items.catalog, encode(stale), items.read)
        tagged = dict(items.armory, source_sha256={'bindings': source_sets.identity('retail-v1.0', 'game_archive')})
        with self.assertRaisesRegex(ValueError, 'names v1.0 evidence b49c9435'):
            tool.require_armory_binding(items.catalog, encode(tagged), items.read)
        changed = dict(items.members)
        changed[SCRIPTS + 'weapons.lua'] = b'other'
        with self.assertRaisesRegex(ValueError, 'source member differs for weapons.lua'):
            tool.require_armory_binding(items.catalog, encode(items.armory), changed.__getitem__)
        partial = dict(items.armory, items=items.armory['items'][1:])
        with self.assertRaisesRegex(ValueError, 'armory_and_catalog_items_differ'):
            tool.require_armory_binding(items.catalog, encode(partial), items.read)

    def test_archives_must_be_the_2_12_overlays(self):
        game = archive_bytes({SCRIPTS + 'vehicles.zpr': b'invented'})
        main = archive_bytes({'/run/mag/ps3/global_resources/body.zrb': b'body'})
        repin('game_archive', game)
        tool = load()
        with self.assertRaisesRegex(ValueError, 'main_archive: input is not the retail-v2.12 source'):
            tool.open_v212_archives(game, main)
        repin('main_archive', main)
        read_game, read_main, _ = tool.open_v212_archives(game, main)
        self.assertEqual(read_main('/run/mag/ps3/global_resources/body.zrb'), b'body')
        self.assertEqual(read_game(SCRIPTS + 'vehicles.zpr'), b'invented')
        source_sets.SOURCE_SETS[V212]['roles']['main_archive']['sha256'] = source_sets.identity(V212, 'disc_main_archive')
        with self.assertRaisesRegex(ValueError, 'main_archive: input is not the retail-v2.12 source'):
            tool.open_v212_archives(game, main)

    def test_native_values_reread_code_strings_and_tables_from_the_2_12_engine(self):
        old, new = synthetic.string_images()
        toc = synthetic.DATA + 0x8000
        document = witness_document(old, new, {
            'format': 'mag_native_match_targets', 'schema_version': 1,
            'functions': [{'name': 'hosp.consumer', 'v1_address': '00010200'}],
            'references': [{'name': 'hosp.label', 'v1_instruction': '00010208', 'kind': 'tocptr_cstring'}],
            'data': [{'name': 'hosp.table', 'v1_address': f'{toc - 0x7ff4:08x}', 'kind': 'tocptr_u32x2'}],
            'sections': {'hosp_demo': {'consumer': 'hosp.consumer', 'label': 'hosp.label', 'table': 'hosp.table'}}})
        tool = load()
        raw = encode(document)
        kinds = {'consumer': 'code', 'label': 'tocptr_cstring', 'table': 'tocptr_u32x2'}
        result = tool.native_values(raw, new, 'hosp_demo', kinds)
        self.assertEqual(result['values']['label'], 'seat_two')
        self.assertEqual(result['values']['table'], [7, 9])
        self.assertEqual(result['values']['consumer']['start'], '00010800')
        self.assertEqual(result['native_witnesses_sha256'], sha(raw))
        with self.assertRaisesRegex(ValueError, 'different fields'):
            tool.native_values(raw, new, 'hosp_demo', {'label': 'tocptr_cstring'})
        tampered = copy.deepcopy(document)
        tampered['sections']['hosp_demo']['values']['label'] = 'seat_one'
        with self.assertRaisesRegex(ValueError, 'disagrees with the 2.12 engine: hosp_demo.label'):
            tool.native_values(encode(tampered), new, 'hosp_demo', kinds)
        tampered = copy.deepcopy(document)
        tampered['sections']['hosp_demo']['values']['consumer']['sha256'] = '0' * 64
        with self.assertRaisesRegex(ValueError, 'code witness differs'):
            tool.native_values(encode(tampered), new, 'hosp_demo', kinds)
        tampered = copy.deepcopy(document)
        tampered['sections']['hosp_demo'].update(status='incomplete', unmapped=['label'])
        with self.assertRaisesRegex(ValueError, 'No confident 2.12 counterpart for hosp_demo: label'):
            tool.native_values(encode(tampered), new, 'hosp_demo', kinds)
        with self.assertRaisesRegex(ValueError, 'engine: input is not the retail-v2.12 source'):
            tool.native_values(raw, old, 'hosp_demo', kinds)

    def test_named_registration_and_markups_come_from_the_2_12_engine(self):
        tool = load()
        image = nm.Image(named_engine())
        sites = tool.named_loads(image, 'DefensiveEmplacement', image.function(0x10200))
        self.assertEqual(sites, [(0x10208, 'tocptr_cstring')])
        self.assertEqual(tool.call_arguments(image, 0x10208), ({5: 16, 6: 14}, 0x1021c))
        built = tool.named_loads(image, 'NetVehicle6to6')
        self.assertEqual([address for address, _ in built], [0x10308, 0x10504])
        self.assertEqual(tool.markup_widths(image, 0x10308), (3, 7))
        with self.assertRaisesRegex(ValueError, 'stores no widths'):
            tool.markup_widths(image, 0x10504, limit=3)
        self.assertEqual(tool.named_loads(image, 'Other'), [])

    def test_v1_helpers_stay_available_to_runpy_consumers(self):
        tool = load()
        for name in ('require_item_binding', 'native_witness', 'NATIVE', 'FACTIONS', 'SQUADS', 'name_token',
                     'read_model', 'indexed', 'digest', 'archive_member', 'output_paths', 'write_outputs',
                     'RETAIL_ELF_SHA256', 'GAME_ARCHIVE_SHA256', 'MAIN_ARCHIVE_SHA256'):
            self.assertTrue(hasattr(tool, name), name)
        self.assertEqual(tool.RETAIL_ELF_SHA256, source_sets.identity('retail-v1.0', 'engine'))
        self.assertEqual(tool.V212_EMPLACEMENT_FAMILY, 14)


if __name__ == '__main__':
    unittest.main()


class StageTests(unittest.TestCase):
    """Stage 1 (variants from 2.12 files) and stage 2 (census-bound profiles), with invented inputs."""

    def setUp(self):
        self.saved = copy.deepcopy(source_sets.SOURCE_SETS)
        from test_hospital_turret_projector import Fixture
        self.fixture = fixture = Fixture()
        self.engine = synthetic.images()[1]
        repin('engine', self.engine)
        self.game = archive_bytes(fixture.game)
        self.main = archive_bytes(fixture.main)
        repin('game_archive', self.game)
        repin('main_archive', self.main)
        fixture.catalog['build']['source_archive_sha256'] = sha(self.game)
        self.catalog = encode(fixture.catalog)
        repin('items', self.catalog)
        self.armory = encode({'schema_version': 1, 'application_id': 20231, 'profile': 'retail-v2.12-bootstrap',
                              'engine_sha256': sha(self.engine), 'factions': [],
                              'items': [{'authored_ref': ref, 'wire_id': wire} for ref, wire in
                                        fixture.bindings['binding_configuration']['by_authored_ref'].items()]})
        self.tool = load()
        self.witnesses = encode({'invented': 'witnesses'})
        self.tool.native_pose_v212 = lambda raw, engine, image=None: {
            'native_witnesses_sha256': sha(raw), 'values': {'gunner_seat_name': 'gunner_seat'},
            'places': {}, 'unmapped': ['hulk_activate_heading']}
        self.tool.native_wire_v212 = lambda raw, engine, image=None: ({
            'native_witnesses_sha256': sha(raw), 'native_map_sha256': 'e' * 64, 'values': {}, 'places': {},
            'pool': {'family': 14, 'capacity': 16}, 'markups': {}, 'unmapped': []}, dict(self.tool.RUNTIME_ANGLES))

    def tearDown(self):
        source_sets.SOURCE_SETS.clear()
        source_sets.SOURCE_SETS.update(self.saved)

    def variants(self):
        fixture = self.fixture
        return self.tool.project_v212_stage(self.engine, self.game, self.main, self.catalog, self.armory,
                                            self.witnesses, fixture.read_model, lambda archive: fixture.locate_body)

    def structures(self, document):
        registry = document['registry']
        return encode(dict(self.fixture.structures, source_archive_sha256=sha(self.game),
                           native_rules={'original_elf_sha256': sha(self.engine)},
                           item_catalog_sha256=sha(self.catalog),
                           source_sha256={'vehicles.zpr': registry['sha256'], **registry['properties_sha256']}))

    def profiles(self, structure_raw, mode='domination', maps=('mag_baku_final', 'mag_canal_final', 'mag_unalaska_final')):
        pairs = []
        for owner, name in enumerate(maps):
            count = 16 if mode == 'domination' else 8
            locations = [{'index': 40 + i, 'token': 70000 + 100 * owner + i, 'kind': 'bunker_passenger', 'active': True}
                         for i in range(count)]
            placements = [{'object_index': i, 'spawn_index': 40 + i, 'spawn_token': 70000 + 100 * owner + i,
                           'properties_source': f'vehicle/test_property_{owner}.zpr'} for i in range(count)]
            for attacker in range(3):
                if attacker == owner:
                    continue
                provenance = {'map': name, 'game_archive_sha256': sha(self.game),
                              'level_archive_sha256': source_sets.identity(V212, 'level:' + name),
                              'level_clv_sha256': source_sets.level_clv(V212, name), 'hospital_allocation_sha256': 'a' * 64,
                              'pool_census': {'qualification': 'v212_pool_census', 'engine_sha256': sha(self.engine),
                                              'census_sha256': ['c' * 64]}}
                spawns = encode({'format': 'mag_spawn_catalog', 'schema_version': 1, 'source': json.dumps(provenance),
                                 'active': {'map_name': name},
                                 'match_profile': {'game_type': 2 if mode == 'domination' else 1,
                                                   'attacking_faction': attacker, 'auto_assign_teams': True,
                                                   'has_bunkers': True},
                                 'maps': [{'name': name, 'owner_faction': owner, 'runtime_indices_verified': True,
                                           'runtime_indices_basis': 'v212_pool_census_slots',
                                           'locations': locations, 'squads': []}]})
                hospitals = encode({'format': 'mag_domination_hospital_placements_v1', 'map_name': name,
                                    'allocation_scope': 'successful_production_fresh_level_load',
                                    'passenger_pose_scope': 'retail_unresolved_passenger_node_zero_local_pose',
                                    'passenger_pose_sha256': 'b' * 64, 'spawn_catalog_sha256': sha(spawns),
                                    'structure_catalog_sha256': sha(structure_raw), 'source_proof_sha256': 'a' * 64,
                                    'vehicle_type_token': self.tool.name_token('DefensiveEmplacement'),
                                    'placements': placements})
                pairs.append((spawns, hospitals))
        return pairs

    def test_variants_come_from_2_12_registry_models_and_armory(self):
        document = self.variants()
        self.assertEqual(document['variants'][1], {
            'faction': 1, 'primary_item_id': 2101, 'secondary_item_id': 2118,
            'properties_source': 'vehicle/test_property_1.zpr', 'seat_node': 'gunner_seat', 'seat_index': 0,
            'turret_index': 0, 'seat_pose_scope': 'retail_root0_identity_fallback', 'occupant_visible': False})
        self.assertEqual((document['wire']['client_entity_family'], document['wire']['allocations']), (14, 16))
        self.assertEqual(document['sources']['retail_main_sha256'], sha(self.main))
        self.assertEqual(document['seat_pose_sha256'], sha(self.tool.encode(document['pose'])))
        self.assertTrue(document['wire']['not_rederived_from_2_12_engine'])
        self.assertEqual(self.variants(), document)

    def test_bind_takes_only_census_bound_2_12_profiles(self):
        document = self.tool.encode(self.variants())
        structure = self.structures(json.loads(document))
        rules, proof = self.tool.bind_v212(document, structure, self.profiles(structure), 'domination')
        self.assertEqual(rules['schema'], 'mag_domination_hospital_turrets_v1')
        self.assertEqual(rules['source']['retail_elf_sha256'], sha(self.engine))
        self.assertEqual(rules['source']['retail_archive_sha256'], sha(self.game))
        self.assertEqual(len(rules['profiles']), 6)
        self.assertEqual(rules['profiles'][0]['placements'][3],
                         {'object_index': 3, 'spawn_index': 43, 'spawn_token': 70003, 'faction': 0})
        self.assertEqual(proof['wire']['client_entity_family'], 14)
        pairs = self.profiles(structure)
        spawns = json.loads(pairs[0][0])
        source = json.loads(spawns['source'])
        source['pool_census']['qualification'] = 'v1_native_capture'
        spawns['source'] = json.dumps(source)
        with self.assertRaisesRegex(ValueError, 'not a census-bound 2.12 catalog'):
            self.tool.bind_v212(document, structure, [(encode(spawns), pairs[0][1])] + pairs[1:], 'domination')
        tagged = json.loads(pairs[0][1])
        tagged['source_proof_sha256'] = source_sets.identity('retail-v1.0', 'rules')
        with self.assertRaisesRegex(ValueError, 'names v1.0 evidence'):
            self.tool.bind_v212(document, structure, [(pairs[0][0], encode(tagged))] + pairs[1:], 'domination')
        with self.assertRaisesRegex(ValueError, 'expected six'):
            self.tool.bind_v212(document, structure, pairs[1:], 'domination')
        with self.assertRaisesRegex(ValueError, 'not the 2.12 one'):
            self.tool.bind_v212(document, encode(dict(json.loads(structure), source_archive_sha256='0' * 64)),
                                pairs, 'domination')
        acquisition = self.profiles(structure, 'acquisition',
                                    ('mag_voz_final', 'mag_panama_military_base_final', 'mag_alaska_subpen_final'))
        rules, _ = self.tool.bind_v212(document, structure, acquisition, 'acquisition')
        self.assertEqual(rules['schema'], 'mag_acquisition_hospital_turrets_v1')
        with self.assertRaisesRegex(ValueError, 'not a census-bound 2.12 catalog'):
            self.tool.bind_v212(document, structure, acquisition, 'domination')


class RocketStageTests(StageTests):
    """project-retail-hospital-rockets.py 2.12 stages over the same invented turret variants."""

    def setUp(self):
        from types import SimpleNamespace
        from test_hospital_rocket_projector import source_ballistics
        from test_hospital_turret_projector import node
        fixture_setup = super().setUp
        fixture_setup()
        fixture = self.fixture
        for model in fixture.model.values():
            model['nodes'].append(node(3, 2, 'firepoint_02'))
            model['reference_transforms'].append(SimpleNamespace(
                translation_xyz=(0.2, 0., 0.5), quaternion_xyzw=(0., 0., 0., 1.), uniform_scale=1.))
            model['node_evidence'] = [{'node': index} for index in range(4)]
            model['transform_evidence'] = [{'transform': index} for index in range(4)]
        definitions = fixture.catalog['definitions']
        for faction in range(3):
            weapon, ammo = source_ballistics()
            name = f'test_secondary_{faction}'
            weapon.update(id=name, ammo_name=name, infinite_ammo=True, magazine_capacity=2,
                          initial_magazine_count=1, fire_mode=dict(weapon['fire_mode'], refire_time=1., reload_time=10.))
            definitions['weapons'][name] = {'parameters': weapon}
            definitions['projectile_ammo'][name] = {'parameters': dict(ammo, id=name)}
        fixture.game['/run/mag/ps3/scripts/tokenoverride.zpr'] = b'"other_name", "renamed"\n'
        self.game = archive_bytes(fixture.game)
        repin('game_archive', self.game)
        fixture.catalog['build']['source_archive_sha256'] = sha(self.game)
        self.catalog = encode(fixture.catalog)
        repin('items', self.catalog)
        self.tool = load()
        self.tool.native_pose_v212 = lambda raw, engine, image=None: {
            'native_witnesses_sha256': sha(raw), 'values': {'gunner_seat_name': 'gunner_seat'},
            'places': {}, 'unmapped': []}
        self.tool.native_wire_v212 = lambda raw, engine, image=None: ({
            'native_witnesses_sha256': sha(raw), 'native_map_sha256': 'e' * 64, 'values': {}, 'places': {},
            'pool': {'family': 14, 'capacity': 16}, 'markups': {}, 'unmapped': []}, dict(self.tool.RUNTIME_ANGLES))
        self.rockets = load('project-retail-hospital-rockets')
        self.rockets.HOSPITAL = vars(self.tool)
        self.rockets.native_launch_v212 = lambda raw, engine, image=None: {
            'retail_elf_sha256': sha(engine), 'native_witnesses_sha256': sha(raw),
            'projectile_slot_families': [17, 18, 19, 20], 'age_grace_seconds': 2.0, 'raw_collision_layer': 23}

    def test_rocket_variants_bind_only_their_own_mode_and_turret_variants(self):
        document = self.tool.encode(self.variants())
        rockets = self.rockets.project_v212_variants(document, self.catalog, self.game, self.main, self.engine,
                                                     self.witnesses, self.fixture.read_model)
        variant = rockets['variants'][2]
        self.assertEqual((variant['faction'], variant['secondary_item_id']), (2, 2918))
        self.assertEqual(variant['flight']['age_grace_seconds'], 2.0)
        self.assertEqual(variant['muzzle']['firepoint']['position_xyz'], (0.2, 0., 0.5))
        self.assertEqual(variant['ammo_token'], self.tool.name_token('test_secondary_2'))
        structure = self.structures(json.loads(document))
        turret_rules, turret_proof = self.tool.bind_v212(document, structure, self.profiles(structure), 'domination')
        encoded = self.tool.encode(rockets)
        rules, proof = self.rockets.bind_v212(encoded, self.tool.encode(turret_rules), self.tool.encode(turret_proof),
                                              'domination')
        self.assertEqual(rules['schema'], 'mag_domination_hospital_rockets_v1')
        self.assertEqual(rules['source']['hospital_turrets_sha256'], sha(self.tool.encode(turret_rules)))
        self.assertEqual(rules['source']['retail_main_sha256'], sha(self.main))
        self.assertEqual(rules['source']['launch_proof_sha256'], sha(self.tool.encode(proof)))
        with self.assertRaisesRegex(ValueError, 'acquisition rockets need'):
            self.rockets.bind_v212(encoded, self.tool.encode(turret_rules), self.tool.encode(turret_proof),
                                   'acquisition')
        changed = dict(turret_rules, variants=[dict(row, secondary_item_id=9) for row in turret_rules['variants']])
        with self.assertRaisesRegex(ValueError, 'differ from the rocket variants'):
            self.rockets.bind_v212(encoded, self.tool.encode(changed), self.tool.encode(turret_proof), 'domination')
