"""SYNTHETIC v1.0 -> 2.12 function matcher contracts.

Both engines here are invented ELF64 images assembled in the test: invented instruction
words, invented constants and invented descriptor tables. No original bytes are used.
"""
import copy
import hashlib
import json
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
TOOLS = ROOT / 'tools/extraction'
sys.path.insert(0, str(TOOLS))
import native_matcher as nm  # noqa: E402
import source_sets  # noqa: E402

TEXT, DATA = 0x10000, 0x100000
BLR, NOP, MFLR = 0x4e800020, 0x60000000, 0x7c0802a6


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def stdu(frame):
    return 0xf8210001 | ((-frame) & 0xfffc)


def li(register, value):
    return 0x38000000 | register << 21 | (value & 0xffff)


def lfs(register, displacement, base=2):
    return 0xc0000000 | register << 21 | base << 16 | (displacement & 0xffff)


def stb(register, displacement):
    return 0x98000000 | register << 21 | 1 << 16 | (displacement & 0xffff)


def stw(register, displacement):
    return 0x90000000 | register << 21 | 1 << 16 | (displacement & 0xffff)


def fcmpu(left, right):
    return 0xfc000000 | 7 << 23 | left << 16 | right << 11


def bc(bo, bit, displacement):
    return 0x40000000 | bo << 21 | (28 + bit) << 16 | (displacement & 0xfffc)


def bl(site, target):
    return 0x48000001 | ((target - site) & 0x3fffffc)


def b(site, target):
    return 0x48000000 | ((target - site) & 0x3fffffc)


def add(rt, ra, rb):
    return 0x7c000214 | rt << 21 | ra << 16 | rb << 11


def mullw(rt, ra, rb):
    return 0x7c0001d6 | rt << 21 | ra << 16 | rb << 11


def elf(functions, cells, toc):
    """functions: [(address, words)], cells: {address: bytes}; one TOC for every function."""
    text = bytearray(0x4000)
    for address, words in functions:
        struct.pack_into(f'>{len(words)}I', text, address - TEXT, *words)
    data = bytearray(0x10000)
    for address, raw in cells.items():
        data[address - DATA:address - DATA + len(raw)] = raw
    opd = DATA + 0x8000
    for index, (address, _) in enumerate(functions):
        struct.pack_into('>II', data, opd - DATA + 8 * index, address, toc)
    header_size, ph_size, sh_size = 64, 56, 64
    text_offset = 0x1000
    data_offset = text_offset + len(text)
    sh_offset = data_offset + len(data)
    out = bytearray(sh_offset + 2 * sh_size)
    ident = b'\x7fELF\x02\x02\x01' + bytes(9)
    struct.pack_into('>16sHHIQQQIHHHHHH', out, 0, ident, 2, 21, 1, opd, header_size, sh_offset, 0,
                     header_size, ph_size, 2, sh_size, 2, 0)
    struct.pack_into('>IIQQQQQQ', out, header_size, 1, 5, text_offset, TEXT, TEXT, len(text), len(text), 16)
    struct.pack_into('>IIQQQQQQ', out, header_size + ph_size, 1, 6, data_offset, DATA, DATA, len(data), len(data), 16)
    out[text_offset:text_offset + len(text)] = text
    out[data_offset:data_offset + len(data)] = data
    struct.pack_into('>IIQQQQIIQQ', out, sh_offset + sh_size, 1, 1, 3, opd, data_offset + opd - DATA,
                     8 * len(functions), 0, 0, 8, 0)
    return bytes(out)


def body(constant_displacement, immediate, scratch):
    """An invented function: compares a value against a TOC constant, then stores a code."""
    return [stdu(0x80), MFLR, add(scratch, 3, 4), mullw(scratch, scratch, 5), add(scratch + 1, scratch, 6),
            lfs(0, constant_displacement), fcmpu(31, 0), bc(12, 1, 12), NOP,
            li(scratch, 0), stb(scratch, 161), li(scratch, immediate), stb(scratch, 161),
            mullw(scratch + 2, scratch + 1, 7), add(3, scratch + 2, scratch), BLR]


def feeder(scratch):
    return [stdu(0x40), MFLR, li(scratch, 3), li(scratch + 1, 9), add(3, scratch, scratch + 1),
            mullw(3, 3, 3), add(4, 3, 3), BLR]


def images(new_value=3.0, new_immediate=9):
    """v1: feeder at 0x10100 (fallthrough + 2 at 0x10140), target at 0x10200 reading TOC-0x7ff8.
    2.12: an extra function first, everything moved, registers renamed, the TOC cell moved."""
    toc = DATA + 0x8000
    old_target = body(-0x7ff8, 5, 9)
    old_other = [stdu(0x40), li(3, 2), BLR]
    old_feeder = feeder(9)
    old_feeder[6] = bl(0x10100 + 24, 0x10200)
    old = elf([(0x10100, old_feeder), (0x10140, old_other), (0x10200, old_target)],
              {toc - 0x7ff8: struct.pack('>f', 2.5)}, toc)
    new_target = body(-0x7ff0, new_immediate, 11)
    new_feeder = feeder(11)
    new_feeder[6] = bl(0x10600 + 24, 0x10800)
    filler = [stdu(0x20), li(3, 1), li(4, 1), add(3, 3, 4), BLR]
    new = elf([(0x10400, filler), (0x10600, new_feeder), (0x10640, [stdu(0x40), li(3, 2), BLR]),
               (0x10800, new_target)], {toc - 0x7ff0: struct.pack('>f', new_value)}, toc)
    return old, new


def lwz(register, displacement, base=2):
    return (32 << 26) | (register << 21) | (base << 16) | (displacement & 0xffff)


def string_images():
    """An invented consumer loading a TOC cell that points at a C string, plus a cell pointing at
    two invented words; 2.12 moves the code and the cells and changes the string."""
    toc = DATA + 0x8000

    def consumer(displacement, scratch):
        return [stdu(0x40), MFLR, lwz(scratch, displacement), add(scratch + 1, scratch, 4),
                mullw(3, scratch + 1, 5), add(4, 3, scratch), lwz(scratch + 2, displacement + 4),
                add(3, 3, scratch + 2), BLR]

    def cells(string_at, table_at, label):
        return {toc - 0x7ff8 + string_at: struct.pack('>II', DATA + 0x100 + string_at, DATA + 0x200 + table_at),
                DATA + 0x100 + string_at: label + b'\0', DATA + 0x200 + table_at: struct.pack('>II', 7, 9)}

    old = elf([(0x10100, feeder(9)), (0x10200, consumer(-0x7ff8, 9))], cells(0, 0, b'seat_one'), toc)
    new = elf([(0x10400, [stdu(0x20), li(3, 1), BLR]), (0x10600, feeder(11)), (0x10800, consumer(-0x7ff0, 11))],
              cells(8, 16, b'seat_two'), toc)
    return old, new


def addi(rt, ra, value):
    return 0x38000000 | rt << 21 | ra << 16 | (value & 0xffff)


def ori(ra, rs, value):
    return 0x60000000 | rs << 21 | ra << 16 | (value & 0xffff)


def frame_images():
    """An invented builder: a frame structure at a build-specific offset, an invented byte code at
    field 9 and an invented word code at field 0; a key load through a pointer pair followed by
    its invented field offset. 2.12 moves the frame, reorders the stores and moves the key code
    into an unrelated function among look-alike key loads."""
    toc = DATA + 0x8000

    def keys(base, name_cells):
        rows = {}
        for index, (cell, label) in enumerate(name_cells):
            rows[toc - 0x7ff8 + cell] = struct.pack('>I', DATA + 0x300 + base + 4 * index)
            rows[DATA + 0x300 + base + 4 * index] = struct.pack('>I', DATA + 0x400 + base + 32 * index)
            rows[DATA + 0x400 + base + 32 * index] = label + b'\0'
        return rows

    old_builder = [stdu(0x100), MFLR, addi(0, 1, 0x60), li(9, 1), li(0, 6), li(9, 32), stb(0, 0x60 + 9),
                   li(11, 4), ori(0, 0, 22), stw(0, 0x60), BLR]
    old_keys = [stdu(0x40), lwz(9, -0x7ff8), li(6, 12), lwz(9, -0x7ff4), li(6, 16), BLR]
    new_builder = [stdu(0x120), MFLR, addi(0, 1, 0x80), li(0, 6), stb(9, 0x80 + 11), li(9, 32), stb(0, 0x80 + 9),
                   ori(10, 10, 22), li(0, 1), stw(10, 0x80), BLR]
    new_keys = [stdu(0x40), lwz(9, -0x7ff4), li(6, 20), lwz(9, -0x7ff8), li(6, 28), BLR]
    constant = {toc - 0x7fe0: struct.pack('>f', 2.5)}
    old = elf([(0x10100, old_builder), (0x10180, body(-0x7fe0, 5, 9)), (0x10200, old_keys)],
              {**keys(0, [(0, b'InventedOther'), (4, b'InventedKey')]), **constant}, toc)
    new = elf([(0x10400, [stdu(0x20), li(3, 1), BLR]), (0x10600, new_builder), (0x10680, body(-0x7fe0, 5, 11)),
               (0x10800, new_keys)], {**keys(0x40, [(0, b'InventedKey'), (4, b'InventedOther')]), **constant}, toc)
    return old, new


MTCTR, BCTRL = 0x7c0903a6, 0x4e800421


def cmpwi(field, register, value):
    return (11 << 26) | field << 23 | register << 16 | (value & 0xffff)


def v212_images():
    """An invented restructured classifier (two virtual predicates, a vector constant on each
    predicate's true path, an area code on the second's false path and a float field read through a
    pointer), a registration that loads a string through two pointers after setting r6, and an
    invented class (typeinfo name, primary vtable) whose slots return constants. v1.0 has the
    classifier unchanged and no class."""
    toc = DATA + 0x8000
    classifier = [stdu(0x80), MFLR, lwz(9, 0, 3), lwz(11, 100, 9), lwz(0, 0, 11), MTCTR, BCTRL, cmpwi(7, 3, 0),
                  bc(12, 2, 4 * 3), lwz(9, -0x7ff8), BLR,
                  lwz(9, 0, 3), lwz(11, 92, 9), lwz(0, 0, 11), MTCTR, BCTRL, cmpwi(7, 3, 0),
                  bc(4, 2, 4 * 3), li(3, 4), BLR, lwz(9, -0x7ff4), lfs(0, 52, 9), BLR]
    registration = [stdu(0x40), li(6, 52), cmpwi(7, 0, 0), bc(12, 2, 4 * 3), li(6, 40), BLR,
                    lwz(9, -0x7ff0), lwz(4, 0, 9), BLR]
    yes, no = [li(3, 1), BLR], [li(3, 0), BLR]

    def cells(with_class):
        rows = {toc - 0x7ff8: struct.pack('>I', DATA + 0x400), DATA + 0x400: struct.pack('>4f', 0.25, 0, 0, 0),
                toc - 0x7ff4: struct.pack('>I', DATA + 0x410), DATA + 0x410: struct.pack('>4f', 0.75, 0, 0, 0),
                toc - 0x7ff0: struct.pack('>I', DATA + 0x500), DATA + 0x500: struct.pack('>I', DATA + 0x520),
                DATA + 0x520: b'InventedDistance\0'}
        if with_class:
            opd = DATA + 0x8000  # descriptors of functions 2 (yes) and 3 (no)
            rows.update({DATA + 0x600: b'N8Invented4KindE\0', DATA + 0x700: struct.pack('>II', 0, DATA + 0x600),
                         DATA + 0x800: struct.pack('>IIII', 0, DATA + 0x700, opd + 16, opd + 24)})
        return rows

    old = elf([(0x10100, classifier), (0x10200, registration)], cells(False), toc)
    new = elf([(0x10400, classifier), (0x10600, registration), (0x10700, yes), (0x10740, no)], cells(True), toc)
    return old, new


class V212ReferenceTests(unittest.TestCase):
    def setUp(self):
        old, new = v212_images()
        self.matcher = nm.Matcher(nm.Image(old), nm.Image(new))
        self.targets = {'functions': [{'name': 'cls', 'v1_address': '00010100'}], 'v212_references': [
            {'name': 'first', 'kind': 'tocptr_f32x4', 'v212_scope': 'cls', 'v212_role': {'after_predicate': 100}},
            {'name': 'second', 'kind': 'tocptr_f32x4', 'v212_scope': 'cls',
             'v212_role': {'after_predicate': 92, 'result': True}},
            {'name': 'other', 'kind': 'simm', 'v212_scope': 'cls', 'v212_role': {'after_predicate': 92, 'result': False}},
            {'name': 'field', 'kind': 'simm', 'v212_scope': 'cls', 'v212_role': {'heap_float_load': True}},
            {'name': 'registered', 'kind': 'simm', 'v212_scope': {'loads_string': 'InventedDistance', 'indirection': 2},
             'v212_role': {'registers_string': 'InventedDistance', 'indirection': 2, 'register': 6}},
            {'name': 'yes', 'kind': 'virtual_const', 'rtti_class': 'N8Invented4KindE', 'displacement': 0},
            {'name': 'no', 'kind': 'virtual_const', 'rtti_class': 'N8Invented4KindE', 'displacement': 4},
            {'name': 'missing', 'kind': 'virtual_const', 'rtti_class': 'N8Invented5OtherE', 'displacement': 0},
            {'name': 'ambiguous', 'kind': 'simm', 'v212_scope': 'cls', 'v212_role': {'opcode': 14, 'stores_to': 8}}]}

    def test_roles_name_added_places_inside_the_matched_scope(self):
        rows = {row['name']: row for row in self.matcher.run(self.targets)['references']}
        self.assertEqual(rows['first']['v212_value'], [0.25, 0.0, 0.0, 0.0])
        self.assertEqual(rows['first']['v212_instruction'], f'{0x10400 + 4 * 9:08x}')
        self.assertEqual(rows['second']['v212_value'], [0.75, 0.0, 0.0, 0.0])
        self.assertEqual((rows['other']['v212_value'], rows['field']['v212_value']), (4, 52))
        self.assertEqual((rows['registered']['v212_value'], rows['registered']['confidence']), (52, 'high'))
        for name in ('first', 'second', 'other', 'field'):
            self.assertEqual((rows[name]['method'], rows[name]['v1_value'], rows[name]['confidence']),
                             ('v212_role', None, 'high'))
        self.assertEqual((rows['yes']['v212_value'], rows['no']['v212_value'], rows['yes']['v1_value']), (1, 0, None))
        self.assertEqual(rows['yes']['confidence'], 'exact')
        self.assertFalse(rows['missing']['mapped'])
        self.assertEqual(rows['ambiguous']['reason'], 'role_not_found')

    def test_scope_without_a_confident_function_maps_nothing(self):
        targets = {'functions': [{'name': 'cls', 'v1_address': '00010200'}],
                   'v212_references': [self.targets['v212_references'][0]]}
        row = self.matcher.run(targets)['references'][0]
        self.assertFalse(row['mapped'])

    def test_predicate_successors_follow_the_branch_sense(self):
        image = self.matcher.new
        rows = nm.predicate_successors(image, image.function(0x10400), 100)
        self.assertEqual(rows, [(0x10400 + 4 * 9, 0x10400 + 4 * 11)])
        rows = nm.predicate_successors(image, image.function(0x10400), 92)
        self.assertEqual(rows, [(0x10400 + 4 * 20, 0x10400 + 4 * 18)])
        self.assertEqual(nm.predicate_successors(image, image.function(0x10400), 96), [])

    def test_witnesses_reread_2_12_places_and_refuse_a_moved_role(self):
        old, new = v212_images()
        saved = copy.deepcopy(source_sets.SOURCE_SETS)
        try:
            source_sets.SOURCE_SETS['retail-v1.0']['roles']['engine']['sha256'] = sha(old)
            source_sets.SOURCE_SETS['retail-v2.12']['roles']['engine']['sha256'] = sha(new)
            import importlib.util
            spec = importlib.util.spec_from_file_location('synthetic_witnesses_v212',
                                                          TOOLS / 'project-retail-native-witnesses.py')
            tool = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(tool)
            targets = dict(self.targets, v212_references=self.targets['v212_references'][:7],
                           sections={'demo': {'code': 'cls', 'first': 'first', 'other': 'other',
                                              'registered': 'registered', 'yes': 'yes', 'no': 'no'}})
            mapping = self.matcher.run(targets)
            row = tool.project(new, json.dumps(mapping).encode(), 'retail-v2.12')['sections']['demo']
            self.assertEqual(row['status'], 'complete')
            self.assertEqual((row['values']['first'], row['values']['yes'], row['values']['no']),
                             ([0.25, 0.0, 0.0, 0.0], 1, 0))
            self.assertEqual(row['places']['yes']['rtti_class'], 'N8Invented4KindE')
            self.assertIn({'field': 'first', 'v1_value': None, 'v212_value': [0.25, 0.0, 0.0, 0.0]},
                          row['changed_from_v1'])
            moved = copy.deepcopy(mapping)
            entry = next(r for r in moved['references'] if r['name'] == 'other')
            entry['v212_instruction'] = f'{0x10400 + 4 * 19:08x}'
            with self.assertRaises(ValueError):
                tool.project(new, json.dumps(moved).encode(), 'retail-v2.12')
        finally:
            source_sets.SOURCE_SETS.clear()
            source_sets.SOURCE_SETS.update(saved)

    def test_merge_targets_keeps_v212_references(self):
        merged = nm.merge_targets([{'functions': [], 'v212_references': [{'name': 'a'}]},
                                   {'references': [{'name': 'b'}], 'sections': {'s': {'x': 'a', 'y': 'b'}}}])
        self.assertEqual([row['name'] for row in merged['v212_references']], ['a'])
        with self.assertRaisesRegex(ValueError, 'Duplicate'):
            nm.merge_targets([{'v212_references': [{'name': 'a'}]}, {'functions': [{'name': 'a'}]}])


class TargetFileTests(unittest.TestCase):
    def test_merge_refuses_collisions_and_unknown_section_targets(self):
        one = {'format': 'mag_native_match_targets', 'schema_version': 1,
               'functions': [{'name': 'a', 'v1_address': '00010200'}], 'sections': {'s': {'f': 'a'}}}
        merged = nm.merge_targets([one, {'references': [{'name': 'b', 'v1_instruction': '0', 'kind': 'simm'}]}])
        self.assertEqual([row['name'] for row in merged['functions'] + merged['references']], ['a', 'b'])
        with self.assertRaisesRegex(ValueError, 'Duplicate target a'):
            nm.merge_targets([one, {'functions': [{'name': 'a', 'v1_address': '1'}]}])
        with self.assertRaisesRegex(ValueError, 'Duplicate witness section s'):
            nm.merge_targets([one, {'sections': {'s': {'g': 'a'}}}])
        with self.assertRaisesRegex(ValueError, 'unknown target'):
            nm.merge_targets([{'sections': {'s': {'f': 'missing'}}}])
        with self.assertRaisesRegex(ValueError, 'different engines'):
            nm.merge_targets([dict(one, old_elf_sha256='1'), {'old_elf_sha256': '2'}])

    def test_pointer_kinds_read_strings_and_tables(self):
        old, _ = string_images()
        image = nm.Image(old)
        self.assertEqual(nm.Matcher.value(image, 0x10208, 'tocptr_cstring', {})[0], 'seat_one')
        self.assertEqual(nm.Matcher.value(image, 0x10218, 'tocptr_u32x2', {})[0], [7, 9])
        self.assertEqual(nm.data_value(image, DATA + 0x8000 - 0x7ff4, 'tocptr_u32x2'), [7, 9])
        with self.assertRaisesRegex(ValueError, 'Unknown data kind'):
            nm.data_value(image, DATA, 'tocptr_bogus')

    def test_f32_const_reads_direct_and_pointer_forms(self):
        toc = DATA + 0x8000
        pointer = DATA + 0x300
        words = [stdu(0x40), lfs(0, -0x7ff8), lwz(11, -0x7ff4), li(0, 3), lfs(1, 4, base=11),
                 lwz(9, -0x7ff4), li(9, 1), lfs(2, 0, base=9), lfs(3, 0, base=12), BLR]
        image = nm.Image(elf([(0x10100, words)], {toc - 0x7ff8: struct.pack('>f', 2.5),
                                                  toc - 0x7ff4: struct.pack('>I', pointer),
                                                  pointer + 4: struct.pack('>f', 0.75)}, toc))
        self.assertEqual(nm.Matcher.value(image, 0x10104, 'f32_const', {}), (2.5, toc - 0x7ff8))
        self.assertEqual(nm.Matcher.value(image, 0x10110, 'f32_const', {}), (0.75, pointer + 4))
        with self.assertRaisesRegex(ValueError, 'not a TOC pointer'):
            nm.Matcher.value(image, 0x1011c, 'f32_const', {})
        with self.assertRaisesRegex(ValueError, 'No TOC pointer load'):
            nm.Matcher.value(image, 0x10120, 'f32_const', {})
        with self.assertRaisesRegex(ValueError, 'not a f32 load'):
            nm.Matcher.value(image, 0x1010c, 'f32_const', {})

    def test_every_published_target_file_pins_both_engines_and_merges(self):
        files = sorted((TOOLS / 'native-targets').glob('*.json'))
        documents = [json.loads(path.read_text()) for path in files]
        for document in documents:
            self.assertEqual(document['old_elf_sha256'], source_sets.identity('retail-v1.0', 'engine'))
            self.assertEqual(document['new_elf_sha256'], source_sets.identity('retail-v2.12', 'engine'))
        nm.merge_targets(documents)


class ImageTests(unittest.TestCase):
    def test_descriptors_calls_and_toc_references(self):
        old, _ = images()
        image = nm.Image(old)
        self.assertEqual(image.descriptors[0x10200], DATA + 0x8000)
        self.assertEqual(image.function(0x10230), (0x10200, 0x10240))
        self.assertIn(0x10200, image.callers(0x10200) | {0x10200})
        self.assertEqual(image.callers(0x10200), {0x10100})
        self.assertEqual(image.toc_reference(0x10214), DATA + 0x8000 - 0x7ff8)
        self.assertEqual(image.literals(0x10200, 0x10240), [2.5])

    def test_rejects_non_elf_and_missing_descriptor_section(self):
        with self.assertRaisesRegex(ValueError, 'big-endian ELF64'):
            nm.Image(b'\x7fELF\x01\x01' + bytes(100))
        old, _ = images()
        broken = bytearray(old)
        struct.pack_into('>Q', broken, 24, 0x5000)  # entry outside every section
        with self.assertRaisesRegex(ValueError, 'entry descriptor'):
            nm.Image(bytes(broken))

    def test_masks_relocations_registers_and_layout(self):
        self.assertEqual(nm.mask_relocations(bl(0x100, 0x900)), nm.mask_relocations(bl(0x200, 0x10)))
        self.assertEqual(nm.mask_relocations(lfs(0, 8)), nm.mask_relocations(lfs(0, -64)))
        self.assertNotEqual(nm.mask_relocations(lfs(0, 8, base=1)), nm.mask_relocations(lfs(0, 12, base=1)))
        self.assertEqual(nm.mask_relocations(0xe8410028), NOP)
        self.assertEqual(nm.mask_registers(add(9, 3, 4)), nm.mask_registers(add(11, 5, 6)))
        self.assertEqual(nm.mask_offsets(stb(9, 161)), nm.mask_offsets(stb(11, 177)))


class MatcherTests(unittest.TestCase):
    def setUp(self):
        old, new = images()
        self.matcher = nm.Matcher(nm.Image(old), nm.Image(new))

    def test_finds_moved_function_with_renamed_registers(self):
        record = self.matcher.match_function(0x10200)
        self.assertEqual(record['v212']['start'], '00010800')
        self.assertIn(record['confidence'], ('exact', 'high'))
        self.assertEqual(self.matcher.match_function(0x10100)['v212']['start'], '00010600')

    def test_maps_references_and_reports_changed_values(self):
        constant = self.matcher.reference({'name': 'c', 'v1_instruction': '00010214', 'kind': 'toc_f32'})
        self.assertEqual((constant['v1_value'], constant['v212_value'], constant['changed']), (2.5, 3.0, True))
        self.assertEqual(constant['v212_address'], f'{DATA + 0x8000 - 0x7ff0:08x}')
        self.assertEqual(constant['v212_instruction'], '00010814')
        code = self.matcher.reference({'name': 'i', 'v1_instruction': '0001022c', 'kind': 'simm',
                                       'role': {'stores_to': 161, 'store_opcode': 38, 'select': 'last'}})
        self.assertEqual((code['v1_value'], code['v212_value']), (5, 9))
        self.assertIn(code['confidence'], ('exact', 'high', 'medium'))

    def test_role_guard_reads_the_branch_sense(self):
        image = self.matcher.old
        self.assertFalse(nm.guard(image, 0x10214, {'compare': 'gt', 'reaches_displacement': 161, 'within': 4}))
        self.assertTrue(nm.guard(image, 0x10214, {'compare': 'gt', 'reaches_store': 161, 'within': 4}))
        self.assertFalse(nm.guard(image, 0x10214, {'compare': 'gt', 'reaches_store': 164, 'within': 4}))
        self.assertFalse(nm.guard(image, 0x10210, {'compare': 'gt', 'reaches_store': 161}))
        self.assertTrue(nm.guard(image, 0x10224, {'stores_to': 161, 'store_opcode': 38}))
        self.assertFalse(nm.guard(image, 0x10224, {'stores_to': 164, 'store_opcode': 38}))

    def test_struct_field_and_string_roles(self):
        old, new = (nm.Image(raw) for raw in frame_images())
        byte = {'struct_field': 9, 'store_opcode': 38, 'within': 4}
        word = {'struct_field': 0, 'store_opcode': 36, 'within': 4}
        self.assertTrue(nm.guard(old, 0x10110, byte))
        self.assertTrue(nm.guard(new, 0x1060c, byte))
        self.assertFalse(nm.guard(old, 0x10110, dict(byte, struct_field=10)))
        self.assertFalse(nm.guard(old, 0x10110, dict(byte, store_opcode=36)))
        self.assertFalse(nm.guard(old, 0x1010c, byte))  # li 9,1 is redefined before any store
        self.assertTrue(nm.guard(old, 0x10120, word))
        self.assertTrue(nm.guard(new, 0x1061c, word))
        self.assertFalse(nm.guard(new, 0x1061c, byte))
        key = {'loads_string': 'InventedKey', 'indirection': 2}
        self.assertTrue(nm.guard(old, 0x1020c, key))
        self.assertFalse(nm.guard(old, 0x10204, key))
        self.assertFalse(nm.guard(old, 0x1020c, dict(key, indirection=1)))
        follows = {'follows_string': 'InventedKey', 'indirection': 2, 'within': 2}
        self.assertTrue(nm.guard(old, 0x10210, follows))
        self.assertFalse(nm.guard(old, 0x10208, follows))
        near = {'near_string': 'InventedKey', 'indirection': 2, 'within': 1}
        self.assertTrue(nm.guard(old, 0x10210, near))
        self.assertTrue(nm.guard(old, 0x10208, near))  # the immediate may also come first
        self.assertFalse(nm.guard(old, 0x10204, near))  # not an immediate
        self.assertTrue(nm.guard(new, 0x10808, near))
        self.assertFalse(nm.guard(new, 0x10808, dict(near, near_string='InventedNone')))

    def test_roles_place_reordered_fields_and_keys(self):
        matcher = nm.Matcher(*(nm.Image(raw) for raw in frame_images()))
        anchor = matcher.reference({'name': 'anchor', 'kind': 'toc_f32', 'v1_instruction': '00010194'})
        self.assertEqual(anchor['v212_instruction'], '00010694')
        scoped = {'scope': 'anchor', 'scope_offset': -1}
        for spec, value, place in (
                ({'kind': 'simm', 'v1_instruction': '00010110', **scoped,
                  'role': {'struct_field': 9, 'store_opcode': 38, 'within': 4}}, 6, '0001060c'),
                ({'kind': 'uimm', 'v1_instruction': '00010120', **scoped,
                  'role': {'struct_field': 0, 'store_opcode': 36, 'within': 4}}, 22, '0001061c'),
                ({'kind': 'tocptr2_cstring', 'v1_instruction': '0001020c',
                  'role': {'loads_string': 'InventedKey', 'indirection': 2, 'search': 'image'}}, 'InventedKey',
                 '0001080c'),
                ({'kind': 'simm', 'v1_instruction': '00010210',
                  'role': {'follows_string': 'InventedKey', 'indirection': 2, 'within': 2, 'search': 'image'}},
                 28, '00010810'),
                ({'kind': 'simm', 'v1_instruction': '00010210',
                  'role': {'near_string': 'InventedKey', 'indirection': 2, 'within': 1, 'search': 'image'}},
                 28, '00010810')):
            with self.subTest(spec=spec):
                result = matcher.reference(dict(spec, name='x'))
                self.assertTrue(result['mapped'], result)
                self.assertEqual((result['v212_value'], result['v212_instruction']), (value, place))
        with self.assertRaisesRegex(ValueError, 'string identity'):
            matcher.role_search(None, 0x10110, {'struct_field': 9, 'store_opcode': 38, 'search': 'image'})

    def test_data_place_consensus(self):
        result = self.matcher.run({'data': [{'name': 'cell', 'v1_address': f'{DATA + 0x8000 - 0x7ff8:08x}',
                                             'kind': 'toc_f32'}]})
        entry = result['references'][0]
        self.assertTrue(entry['consensus'])
        self.assertEqual(entry['v1_users'] if 'v1_users' in entry else [u['v1_instruction'] for u in entry['users']],
                         ['00010214'])
        self.assertEqual(entry['v212_value'], 3.0)

    def test_unrelated_function_is_not_matched_confidently(self):
        record = self.matcher.match_function(0x10140)
        self.assertNotEqual(record.get('v212', {}).get('start'), '00010400')


class WitnessTests(unittest.TestCase):
    """project-retail-native-witnesses.py over invented engines, the 2.12 identity repinned locally."""

    def setUp(self):
        self.old, self.new = images()
        self.saved = copy.deepcopy(source_sets.SOURCE_SETS)
        source_sets.SOURCE_SETS['retail-v1.0']['roles']['engine']['sha256'] = sha(self.old)
        source_sets.SOURCE_SETS['retail-v2.12']['roles']['engine']['sha256'] = sha(self.new)
        import importlib.util
        spec = importlib.util.spec_from_file_location('synthetic_witnesses', TOOLS / 'project-retail-native-witnesses.py')
        self.tool = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.tool)

    def tearDown(self):
        source_sets.SOURCE_SETS.clear()
        source_sets.SOURCE_SETS.update(self.saved)

    def mapping(self):
        matcher = nm.Matcher(nm.Image(self.old), nm.Image(self.new))
        return matcher.run({'references': [
            {'name': 'blast.armor_prevention_reduction', 'v1_instruction': '00010214', 'kind': 'toc_f32'},
            {'name': 'blast.damage_type', 'v1_instruction': '0001022c', 'kind': 'simm',
             'role': {'stores_to': 161, 'store_opcode': 38, 'select': 'last'}}]})

    def test_sections_reread_values_and_report_gaps_and_changes(self):
        raw = json.dumps(self.mapping()).encode()
        result = self.tool.project(self.new, raw, 'retail-v2.12')
        blast = result['sections']['blast']
        self.assertEqual(blast['status'], 'incomplete')
        self.assertEqual(sorted(blast['unmapped']), ['armor_rating_reduction', 'hit_location'])
        self.assertEqual(blast['values'], {'armor_prevention_reduction': 3.0, 'damage_type': 9})
        self.assertEqual({row['field'] for row in blast['changed_from_v1']}, {'armor_prevention_reduction', 'damage_type'})
        self.assertEqual(result['sections']['frago']['unmapped'], ['default_radius'])
        with self.assertRaisesRegex(ValueError, 'No confident 2.12 counterpart for blast'):
            nm.witness_section(result, sha(self.new), 'blast')

    def test_declared_sections_carry_function_witnesses_and_pointer_values(self):
        toc = DATA + 0x8000
        old, new = string_images()
        source_sets.SOURCE_SETS['retail-v1.0']['roles']['engine']['sha256'] = sha(old)
        source_sets.SOURCE_SETS['retail-v2.12']['roles']['engine']['sha256'] = sha(new)
        targets = nm.merge_targets([
            {'format': 'mag_native_match_targets', 'schema_version': 1,
             'functions': [{'name': 'demo.consumer', 'v1_address': '00010200'}],
             'references': [{'name': 'demo.label', 'v1_instruction': '00010208', 'kind': 'tocptr_cstring'}],
             'sections': {'demo': {'consumer': 'demo.consumer', 'label': 'demo.label'}}},
            {'format': 'mag_native_match_targets', 'schema_version': 1,
             'data': [{'name': 'demo.table', 'v1_address': f'{toc - 0x7ff4:08x}', 'kind': 'tocptr_u32x2'}],
             'sections': {'demo_table': {'table': 'demo.table'}}}])
        mapping = nm.Matcher(nm.Image(old), nm.Image(new)).run(targets)
        self.assertEqual(sorted(mapping['sections']), ['demo', 'demo_table'])
        raw = json.dumps(mapping).encode()
        result = self.tool.project(new, raw, 'retail-v2.12')
        demo = result['sections']['demo']
        self.assertEqual(demo['status'], 'complete', demo)
        self.assertEqual(demo['values']['label'], 'seat_two')
        self.assertEqual(demo['changed_from_v1'], [{'field': 'label', 'v1_value': 'seat_one', 'v212_value': 'seat_two'}])
        self.assertEqual(demo['values']['consumer']['start'], '00010800')
        self.assertEqual(demo['places']['consumer']['v1_function'], '00010200')
        self.assertEqual(result['sections']['demo_table']['values']['table'], [7, 9])
        tampered = json.loads(raw)
        tampered['functions'][0]['v212']['masked_sha256'] = '0' * 64
        with self.assertRaisesRegex(ValueError, 'code differs from the map'):
            self.tool.project(new, json.dumps(tampered).encode(), 'retail-v2.12')
        clash = json.loads(raw)
        clash['sections']['blast'] = {'x': 'demo.label'}
        with self.assertRaisesRegex(ValueError, 'collide with built-in'):
            self.tool.project(new, json.dumps(clash).encode(), 'retail-v2.12')

    def test_refuses_other_engines_and_tampered_maps(self):
        mapping = self.mapping()
        with self.assertRaisesRegex(ValueError, 'it is the retail-v1.0 engine'):
            self.tool.project(self.old, json.dumps(mapping).encode(), 'retail-v2.12')
        with self.assertRaisesRegex(ValueError, '2.12 source set only'):
            self.tool.project(self.new, json.dumps(mapping).encode(), 'retail-v1.0')
        mapping['references'][1]['v212_value'] = 10
        with self.assertRaisesRegex(ValueError, 'engine value differs from the map'):
            self.tool.project(self.new, json.dumps(mapping).encode(), 'retail-v2.12')
        mapping = self.mapping()
        mapping['v1_elf_sha256'] = '0' * 64
        with self.assertRaisesRegex(ValueError, 'different engines'):
            self.tool.project(self.new, json.dumps(mapping).encode(), 'retail-v2.12')


class CliTests(unittest.TestCase):
    def test_cli_checks_engine_identities_and_writes_exclusively(self):
        old, new = images()
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'old.elf').write_bytes(old)
            (root / 'new.elf').write_bytes(new)
            (root / 'targets.json').write_text(json.dumps({'functions': [{'name': 'f', 'v1_address': '00010200'}]}))
            base = [sys.executable, '-B', str(TOOLS / 'native_matcher.py'), '--targets', str(root / 'targets.json'),
                    '--old-elf', str(root / 'old.elf'), '--new-elf', str(root / 'new.elf'),
                    '--output', str(root / 'map.json')]
            result = subprocess.run(base + ['--old-sha256', sha(old), '--new-sha256', '0' * 64],
                                    capture_output=True, text=True)
            self.assertEqual(result.returncode, 1)
            self.assertIn('identity mismatch', result.stderr)
            self.assertFalse((root / 'map.json').exists())
            result = subprocess.run(base + ['--old-sha256', sha(old), '--new-sha256', sha(new)],
                                    capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            produced = json.loads((root / 'map.json').read_text())
            self.assertEqual(produced['functions'][0]['v212']['start'], '00010800')
            self.assertNotIn('words', json.dumps(produced))
            result = subprocess.run(base + ['--old-sha256', sha(old), '--new-sha256', sha(new)],
                                    capture_output=True, text=True)
            self.assertNotEqual(result.returncode, 0)

    def test_published_targets_pin_both_engines(self):
        targets = json.loads((TOOLS / 'native-targets/retail-v1.0-to-v2.12.json').read_text())
        self.assertEqual(targets['old_elf_sha256'], source_sets.identity('retail-v1.0', 'engine'))
        self.assertEqual(targets['new_elf_sha256'], source_sets.identity('retail-v2.12', 'engine'))
        names = [row['name'] for key in ('functions', 'references', 'data') for row in targets[key]]
        self.assertEqual(len(names), len(set(names)))


if __name__ == '__main__':
    unittest.main()
