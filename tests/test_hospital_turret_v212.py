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
from test_native_projectors import archive_bytes  # noqa: E402

V212 = 'retail-v2.12'
SCRIPTS = '/run/mag/ps3/scripts/'


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def encode(value):
    return json.dumps(value, indent=2).encode()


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
