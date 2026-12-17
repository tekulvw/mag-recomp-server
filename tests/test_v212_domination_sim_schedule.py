"""SYNTHETIC 2.12 Domination Sim schedule producer contracts.

The engine is an invented ELF64 image (test_native_matcher's builder) with invented code,
invented type names' vtables and a repinned 2.12 engine identity; census layers come from the
joiner over an invented census and invented 2.12 Domination metadata. No original bytes are used.
"""
import copy
import hashlib
import json
from pathlib import Path
import runpy
import struct
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
TOOLS = ROOT / 'tools/extraction'
TOOL = TOOLS / 'project-retail-v212-domination-sim-schedule.py'
sys.path.insert(0, str(TOOLS))
sys.path.insert(0, str(ROOT / 'tests'))
import native_matcher as nm  # noqa: E402
import source_sets  # noqa: E402
import test_native_matcher as synthetic  # noqa: E402

P = runpy.run_path(str(TOOL))
J = runpy.run_path(str(TOOLS / 'join-v212-pool-census.py'))
JT = runpy.run_path(str(ROOT / 'tests/test_v212_pool_census_join.py'))
V212 = source_sets.V212
MAP = 'mag_canal_final'
SH, DS, TRIGGER = 'ObjectiveSecureAndHoldProperties', 'ObjectiveDemolitionStructuralProperties', 'ObjectiveTriggerProperties'
OBJ = {'a': 0x51510001, 'b': 0x51510002, 'c': 0x51510003, 'ghost': 0x51510009}
SPAWN = {'s0': 0x53530001, 's1': 0x53530002}
DATA = synthetic.DATA
NAMES = {P['OBJECTIVE_TYPE']: DATA + 0x100, P['SIM_TYPES'][SH]: DATA + 0x140, P['SIM_TYPES'][DS]: DATA + 0x180}
INFOS = {P['OBJECTIVE_TYPE']: DATA + 0x200, P['SIM_TYPES'][SH]: DATA + 0x210, P['SIM_TYPES'][DS]: DATA + 0x220}
SLOT = 0x10  # the invented predicate slot


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def h(value):
    return f'0x{value:08x}'


def xori(ra, rs, value):
    return 26 << 26 | rs << 21 | ra << 16 | (value & 0xffff)


def cmpwi(ra, value):
    return 11 << 26 | 7 << 23 | ra << 16 | (value & 0xffff)


def cmplwi(ra, value):
    return 10 << 26 | 7 << 23 | ra << 16 | (value & 0xffff)


def oris(ra, rs, value):
    return 25 << 26 | rs << 21 | ra << 16 | (value & 0xffff)


FUNCTIONS = {'predicate': 0x10100, 'update': 0x10200, 'walk': 0x10300, 'lookup': 0x10400,
             'allocator': 0x10500, 'other': 0x10600}


def engine(states=(5, 7), override=None, split_allocator=False):
    """Invented engine: predicate, update, walk, lookup, allocator; three type names and vtables.

    `override`: the Sim type whose predicate slot points at another function instead."""
    BLR, MFLR = synthetic.BLR, synthetic.MFLR
    allocator = [synthetic.stdu(0x80), MFLR, cmpwi(10, -1), cmplwi(9, 1023), oris(0, 0, 0x80), BLR]
    other = [synthetic.stdu(0x20), synthetic.li(3, 4), BLR]
    if split_allocator:
        allocator = [synthetic.stdu(0x80), MFLR, cmpwi(10, -1), cmplwi(9, 1023), BLR]
        other = [synthetic.stdu(0x20), oris(0, 0, 0x80), BLR]
    functions = [
        (FUNCTIONS['predicate'], [synthetic.lwz(0, 12, 3), xori(11, 0, states[0]), cmpwi(0, states[1]), BLR]),
        (FUNCTIONS['update'], [synthetic.stdu(0x40), MFLR, synthetic.li(3, 1), BLR]),
        (FUNCTIONS['walk'], [synthetic.stdu(0x60), MFLR, synthetic.li(3, 2), synthetic.add(3, 3, 3), BLR]),
        (FUNCTIONS['lookup'], [synthetic.stdu(0x20), synthetic.li(3, 3), BLR]),
        (FUNCTIONS['allocator'], allocator),
        (FUNCTIONS['other'], other),
    ]
    opd = DATA + 0x8000
    descriptor = {name: opd + 8 * index for index, name in enumerate(FUNCTIONS)}
    cells = {}
    for name, address in NAMES.items():
        cells[address] = name.encode() + b'\0'
    for name, info in INFOS.items():
        cells[info] = struct.pack('>II', 0x0000abcd, NAMES[name])
    # A derived type info names its base type info: not a vtable (its "offset to top" is a pointer).
    cells[INFOS[P['SIM_TYPES'][SH]]] += struct.pack('>I', INFOS[P['OBJECTIVE_TYPE']])

    def vtable(at, top, info, predicate_slot):
        words = [descriptor['other']] * 8
        if predicate_slot:
            words[SLOT // 4] = descriptor['predicate']
        cells[at] = struct.pack('>iI', top, info) + struct.pack('>8I', *words)

    vtable(DATA + 0x300, 0, INFOS[P['OBJECTIVE_TYPE']], True)
    for index, authored in enumerate((SH, DS)):
        name = P['SIM_TYPES'][authored]
        vtable(DATA + 0x400 + 0x100 * index, 0, INFOS[name], False)
        vtable(DATA + 0x480 + 0x100 * index, -0x44, INFOS[name], override != authored)
    return synthetic.elf(functions, cells, opd)


def witnesses(raw, states=(5, 7), complete=True):
    image = nm.Image(raw)

    def code(name):
        start, end = image.function(FUNCTIONS[name])
        return ({'start': f'{start:08x}', 'end_exclusive': f'{end:08x}', 'sha256': sha(image.read(start, end - start)),
                 'masked_sha256': '0' * 64}, {'v212_function': f'{start:08x}', 'confidence': 'exact'})

    def place(address, confidence='exact'):
        return {'v212_instruction': f'{address:08x}', 'confidence': confidence, 'method': 'function_equal'}

    sections = {}
    rows = {
        'w4simsched_completed_predicate': {
            'predicate': code('predicate'),
            'state_field_offset': (12, place(FUNCTIONS['predicate'])),
            'completed_state_a': (states[0], place(FUNCTIONS['predicate'] + 4)),
            'completed_state_b': (states[1], place(FUNCTIONS['predicate'] + 8))},
        'w4simsched_update_walk': {'object_manager_update': code('update'), 'object_pool_tick_walk': code('walk')},
        'w4simsched_registration': {
            'net_object_lookup': code('lookup'),
            'pool_full_word': (-1, place(FUNCTIONS['allocator'] + 8, 'medium')),
            'pool_slot_limit': (1023, place(FUNCTIONS['allocator'] + 12, 'medium')),
            'pool_handle_flag_high': (0x80, place(FUNCTIONS['allocator'] + 16, 'high'))},
    }
    for section, fields in rows.items():
        sections[section] = {'status': 'complete', 'values': {k: v[0] for k, v in fields.items()},
                             'places': {k: v[1] for k, v in fields.items()}, 'unmapped': [], 'changed_from_v1': []}
    if not complete:
        sections['w4simsched_registration'].update(status='incomplete', unmapped=['pool_handle_flag_high'])
    return {'format': 'mag_retail_native_witnesses', 'schema_version': 1, 'retail_elf_sha256': sha(raw),
            'sections': sections}


def metadata(object_ids=None):
    definitions = [{'definition_token': h(0x60000001), 'class_name': SH, 'fields': {'Active': {'value': True}}},
                   {'definition_token': h(0x60000002), 'class_name': DS, 'fields': {'Active': {'value': True}}},
                   {'definition_token': h(0x60000003), 'class_name': TRIGGER, 'fields': {}}]
    kinds = {'a': 0x60000001, 'b': 0x60000001, 'c': 0x60000002, 'ghost': 0x60000002}
    instances = [{'name_token': h(OBJ[name]), 'definition_token': h(kinds[name]),
                  'fields': [{'name': 'ObjectID', 'value': (object_ids or {}).get(name, 0xffffffff)}]}
                 for name in OBJ]
    return {'format': 'mag_retail_domination_map_metadata', 'schema_version': 1, 'source_set': V212,
            'source_archive_sha256': J['GAME_ARCHIVE_SHA'],
            'maps': [{'map': {'map': MAP}, 'objectives': {'definitions': definitions, 'instances': instances},
                      'spawns': [{'name_token': h(SPAWN[name]), 'team': team} for name, team in (('s0', 0), ('s1', 1))]}]}


def census_doc(objectives=None):
    families = {13: objectives or [(2, OBJ['a']), (0, OBJ['b']), (1, OBJ['c'])],
                39: [(0, SPAWN['s1']), (1, SPAWN['s0'])]}
    doc = JT['client_doc']('settled', families)
    doc['label'] = f'dom/{MAP}/{MAP}-Valor'
    doc['row'].update(map=MAP, profile_id=MAP + '-Valor')
    return doc


def layers(metadata_raw, doc=None):
    census = J['load_census_group']([('settled', json.dumps(doc or census_doc()).encode())])
    joined = J['join'](census, J['load_authored']([('metadata', metadata_raw)], MAP))
    return joined['objective-slot-bindings'], joined['domination-core-bindings']


class SimScheduleTests(unittest.TestCase):
    def setUp(self):
        self.saved = copy.deepcopy(source_sets.SOURCE_SETS)
        self.metadata_raw = json.dumps(metadata()).encode()
        self.objective, self.core = layers(self.metadata_raw)
        self.engine = engine()
        source_sets.SOURCE_SETS[V212]['roles']['engine']['sha256'] = sha(self.engine)
        for layer in (self.objective, self.core):
            layer['source']['engine_sha256'] = sha(self.engine)
        # The joiner's proof names the real 2.12 code; the invented engine's code sits elsewhere.
        self.objective['ordered_tokens_note'] = 'synthetic walk 0x10200 -> 0x10300; first free 0x10500'

    def tearDown(self):
        source_sets.SOURCE_SETS.clear()
        source_sets.SOURCE_SETS.update(self.saved)

    def run_project(self, objective=None, core=None, raw=None, native=None, metadata_raw=None):
        raw = raw or self.engine
        source_sets.SOURCE_SETS[V212]['roles']['engine']['sha256'] = sha(raw)
        objective, core = copy.deepcopy(objective or self.objective), copy.deepcopy(core or self.core)
        if raw != self.engine:
            for layer in (objective, core):
                layer['source']['engine_sha256'] = sha(raw)
        return P['project'](V212, raw, json.dumps(native or witnesses(raw)).encode(),
                            metadata_raw or self.metadata_raw, json.dumps(objective).encode(), json.dumps(core).encode())

    def test_schedule_names_2_12_sources_ascending_slots_and_the_engine_predicate(self):
        result = self.run_project()
        self.assertEqual((result['schema'], result['status']),
                         ('mag_domination_structural_sim_schedule_v1',
                          'RETAIL_SIM_SOURCE_ORDER_AND_COMPLETION_PREDICATE_BOUND'))
        self.assertEqual(result['retail_elf_sha256'], sha(self.engine))
        self.assertEqual(result['metadata_sha256'], sha(self.metadata_raw))
        self.assertEqual(result['client_source_bindings_sha256'], sha(json.dumps(self.objective).encode()))
        self.assertEqual(result['source']['census_core_layer_sha256'], sha(json.dumps(self.core).encode()))
        self.assertEqual(result['completed_predicate'], [5, 7])
        self.assertEqual(result['maps'], [{'map': MAP, 'ordered_tokens': [h(OBJ['b']), h(OBJ['c']), h(OBJ['a'])]}])
        self.assertEqual(result['order']['unbound_authored_tokens'], [h(OBJ['ghost'])])
        predicate = result['engine']['completed_predicate']
        self.assertEqual((predicate['objective_vtable_offset'], predicate['state_field_offset']), (SLOT, 12))
        self.assertEqual({row['offset_to_top'] for row in predicate['sim_classes'].values()}, {-0x44})
        self.assertEqual(result['engine']['allocator'],
                         {'function': f'{FUNCTIONS["allocator"]:08x}', 'slot_capacity': 1024, 'handle_flag': '0x800000'})
        self.assertLessEqual(len(P['encode'](result)), P['LIMIT'])

    def test_completed_states_are_read_from_the_2_12_engine(self):
        raw = engine(states=(9, 7))
        self.assertEqual(self.run_project(raw=raw, native=witnesses(raw, states=(9, 7)))['completed_predicate'], [7, 9])
        raw = engine(states=(7, 7))
        with self.assertRaisesRegex(ValueError, 'does not name two objective states'):
            self.run_project(raw=raw, native=witnesses(raw, states=(7, 7)))
        with self.assertRaisesRegex(ValueError, 'disagrees with the 2.12 engine: w4simsched_completed_predicate'):
            self.run_project(native=witnesses(self.engine, states=(6, 7)))

    def test_engine_gaps_and_class_overrides_are_refused(self):
        with self.assertRaisesRegex(ValueError, 'No confident 2.12 counterpart for w4simsched_registration'):
            self.run_project(native=witnesses(self.engine, complete=False))
        for authored in (SH, DS):
            raw = engine(override=authored)
            with self.subTest(authored=authored), self.assertRaisesRegex(ValueError, 'does not inherit'):
                self.run_project(raw=raw, native=witnesses(raw))
        raw = engine(split_allocator=True)
        native = witnesses(raw)
        native['sections']['w4simsched_registration']['places']['pool_handle_flag_high']['v212_instruction'] = \
            f'{FUNCTIONS["other"] + 4:08x}'
        with self.assertRaisesRegex(ValueError, 'not in one function'):
            self.run_project(raw=raw, native=native)
        changed = witnesses(self.engine)
        changed['sections']['w4simsched_update_walk']['values']['object_pool_tick_walk']['sha256'] = '1' * 64
        with self.assertRaisesRegex(ValueError, 'code differs in the 2.12 engine'):
            self.run_project(native=changed)
        with self.assertRaisesRegex(ValueError, 'engine: input is not the retail-v2.12 source'):
            P['project'](V212, engine(states=(5, 8)), json.dumps(witnesses(self.engine)).encode(), self.metadata_raw,
                         json.dumps(self.objective).encode(), json.dumps(self.core).encode())

    def test_census_basis_and_slot_refusals(self):
        for basis in ('registration_order', 'ascending_authored_id', None):
            layer = dict(self.objective, ordered_tokens_basis=basis)
            with self.subTest(basis=basis), self.assertRaisesRegex(ValueError, 'order basis is'):
                self.run_project(objective=layer)
        layer = dict(self.objective, ordered_tokens_note='another proof 0x10200 0x10300')
        with self.assertRaisesRegex(ValueError, 'does not name the witnessed 2.12 allocator code'):
            self.run_project(objective=layer)
        # A script-created objective holds a walked slot.
        doc = census_doc([(2, OBJ['a']), (0, OBJ['b']), (1, OBJ['c']), (3, 0x7777aaaa)])
        objective, core = layers(self.metadata_raw, doc)
        for layer in (objective, core):
            layer['source']['engine_sha256'] = sha(self.engine)
        objective['ordered_tokens_note'] = self.objective['ordered_tokens_note']
        with self.assertRaisesRegex(ValueError, 'Script-created or dynamic objectives'):
            self.run_project(objective=objective, core=core)
        # Bound objectives must fill 0..n-1 in walk order.
        gap = copy.deepcopy(self.objective)
        gap['objects'][-1].update(object_index=5, slot=5, packed_id=h(13 << 24 | 0x800000 | 5))
        with self.assertRaisesRegex(ValueError, 'do not fill slots 0..n-1'):
            self.run_project(objective=gap)

    def test_core_layer_and_inventory_must_agree(self):
        core = copy.deepcopy(self.core)
        core['sim_schedule']['ordered_tokens'] = list(reversed(core['sim_schedule']['ordered_tokens']))
        with self.assertRaisesRegex(ValueError, 'Core layer Sim order differs'):
            self.run_project(core=core)
        core = copy.deepcopy(self.core)
        core['source']['census_sha256'] = ['e' * 64]
        with self.assertRaisesRegex(ValueError, 'not from the same census join'):
            self.run_project(core=core)
        core = copy.deepcopy(self.core)
        core['sim_schedule'] = None
        with self.assertRaisesRegex(ValueError, 'Core layer Sim order differs'):
            self.run_project(core=core)
        other = json.loads(self.metadata_raw)
        other['limitations'] = ['another 2.12 metadata']
        with self.assertRaisesRegex(ValueError, 'not joined over this 2.12 Domination metadata'):
            self.run_project(metadata_raw=json.dumps(other).encode())
        unreported = copy.deepcopy(self.objective)
        unreported['unbound_authored_tokens'] = []
        with self.assertRaisesRegex(ValueError, 'neither ordered nor reported unbound'):
            self.run_project(objective=unreported)
        # An authored ObjectID means the order is not the slot walk.
        authored_id = json.dumps(metadata({'a': 2})).encode()
        objective = copy.deepcopy(self.objective)
        objective['source']['authored_sha256']['domination_metadata'] = [sha(authored_id)]
        core = copy.deepcopy(self.core)
        core['source'] = objective['source']
        with self.assertRaisesRegex(ValueError, 'has an authored ObjectID'):
            self.run_project(objective=objective, core=core, metadata_raw=authored_id)

    def test_only_2_12_domination_inputs(self):
        with self.assertRaisesRegex(ValueError, 'only retail-v2.12 is projected'):
            P['project']('retail-v1.0', b'', b'', b'', b'', b'')
        foreign = copy.deepcopy(self.objective)
        foreign['unresolved'] = [source_sets.identity('retail-v1.0', 'engine')]
        with self.assertRaisesRegex(ValueError, 'carries a v1.0 identity'):
            self.run_project(objective=foreign)
        sabotage = copy.deepcopy(self.objective)
        sabotage['row'] = dict(sabotage['row'], mode='sabotage')
        with self.assertRaisesRegex(ValueError, 'not a Domination row'):
            self.run_project(objective=sabotage)
        v1_metadata = json.loads(self.metadata_raw)
        v1_metadata['source_set'] = 'retail-v1.0'
        with self.assertRaisesRegex(ValueError, 'Expected the 2.12 Domination map metadata'):
            self.run_project(metadata_raw=json.dumps(v1_metadata).encode())

    def test_command_line_refuses_v1_and_writes_outside_the_checkout(self):
        result = subprocess.run([sys.executable, '-B', str(TOOL), '--source-set', 'retail-v1.0', '--retail-elf', 'e',
                                 '--native-witnesses', 'w', '--metadata', 'm', '--census-objectives', 'o',
                                 '--census-core', 'c', '--output', 'x'], capture_output=True, text=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('only retail-v2.12 is projected', result.stderr)
        result = subprocess.run([sys.executable, '-B', str(TOOL), '--source-set', V212, '--retail-elf', 'e',
                                 '--native-witnesses', 'w', '--metadata', 'm', '--census-objectives', 'o',
                                 '--census-core', 'c', '--output', str(ROOT / 'schedule.json')],
                                capture_output=True, text=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('outside the source checkout', result.stderr)
        self.assertFalse((ROOT / 'schedule.json').exists())


if __name__ == '__main__':
    unittest.main()
