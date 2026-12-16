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
