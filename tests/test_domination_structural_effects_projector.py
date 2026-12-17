import runpy
import sys
import struct
import unittest
from pathlib import Path


PROJECTOR = runpy.run_path(str(Path(__file__).resolve().parents[1]
                              / 'tools/extraction/project-retail-domination-structural-effects.py'))


def text(value):
    raw = value.encode('ascii') + b'\0'
    return struct.pack('>I', len(raw)) + raw


def field(name, kind, data):
    return b'\1' + text(name) + text(kind) + struct.pack('>I', len(data) + 4) + data


def sequence(kind, fields=b''):
    body = (struct.pack('>II', 3, 0) + bytes.fromhex('deadbeef00000003')
            + text(kind) + fields + b'\0')
    return struct.pack('>II', 1, len(body) + 4) + body


class StructuralSequenceTests(unittest.TestCase):
    def test_acquisition_only_projects_structural_definitions_for_selected_level(self):
        classes = PROJECTOR['qualified_objective_classes']
        row = {'map': {'mode_enum': 'GameType128'}}
        self.assertEqual(classes({}, row, 'GameType128'),
                         {'ObjectiveDemolitionStructuralProperties'})
        with self.assertRaisesRegex(ValueError, 'Wrong authored mode'):
            classes({}, row, 'GameType256')
        with self.assertRaisesRegex(ValueError, 'Wrong authored mode'):
            classes({'mode_enum': 'GameType256'}, row, 'GameType128')

    def test_reads_bounded_animated_object_and_uses_explicit_defaults(self):
        data = b''.join(
            field(name, 'util::Token', struct.pack('>I', index))
            for index, name in enumerate(('objectName', 'geometry', 'collision'), 1)
        )
        data += field('start', 'float', struct.pack('>f', 0))
        data += field('dur', 'float', struct.pack('>f', -1))
        event, = PROJECTOR['sequence_events'](sequence('AnimObjectCreationEventDef', data))
        self.assertEqual(event['object_token'], '00000001')
        self.assertEqual(event['collision_token'], '00000003')
        self.assertEqual(event['position'], (0, 0, 0))
        self.assertEqual(event['duration_seconds'], -1)

    def test_rejects_unqualified_type_bad_boundary_and_extra_payload(self):
        parse = PROJECTOR['sequence_events']
        raw = sequence('PrintEventDef')
        for bad in (sequence('InventedEventDef'), raw[:-1], raw + b'\0' * 16, raw + b'\1'):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                parse(bad)

    def test_qualifies_visual_cycles_but_rejects_nested_collision(self):
        qualify = PROJECTOR['qualify_visual_sequence_controls']
        parse = PROJECTOR['sequence_events']
        token = '00000001'
        start = sequence('PlayDependentSequenceEventDef',
                         field('SequenceName', 'util::Token', bytes.fromhex(token)))
        stop = sequence('StopSequencesEventDef',
                        field('SequencesName', 'util::Token', bytes.fromhex('00000002')))
        record = {'resource_version': 3, 'unparsed_resource_header_hex': start.hex()}
        root = {'00000011': {'events': parse(start)}}
        self.assertEqual(qualify(root, {token: record}), set())
        self.assertEqual(root['00000011']['events'][0]['kind'], 'VisualSequenceControl')
        self.assertEqual(qualify({'00000011': {'events': parse(stop)}}, {}), {'00000002'})
        with self.assertRaisesRegex(ValueError, 'Missing original sequence start'):
            qualify({'00000011': {'events': parse(start)}}, {})
        animated_fields = b''.join(
            field(name, 'util::Token', bytes.fromhex(token))
            for name in ('objectName', 'geometry', 'collision'))
        animated_fields += field('start', 'float', struct.pack('>f', 0))
        animated_fields += field('dur', 'float', struct.pack('>f', -1))
        record['unparsed_resource_header_hex'] = sequence(
            'AnimObjectCreationEventDef', animated_fields).hex()
        with self.assertRaisesRegex(ValueError, 'Nested sequence touches collision'):
            qualify({'00000011': {'events': parse(start)}}, {token: record})

    def test_event_kinds_accept_any_named_class_but_keep_boundaries(self):
        kinds = PROJECTOR['sequence_event_kinds']
        raw = sequence('AnimEventDef', field('objectName', 'util::Token', bytes(4)))
        self.assertEqual(kinds(raw), ['AnimEventDef'])
        with self.assertRaises(ValueError):
            PROJECTOR['sequence_events'](raw)
        for bad in (raw[:-1], raw + b'\0' * 16, sequence('Bad-Name')):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                kinds(bad)


def definition(token, class_name, sequences, indices, owner='00000000'):
    fields = {
        'Sequences': {'raw_hex': (struct.pack('>2I', 1, len(sequences))
                                  + b''.join(bytes.fromhex(t) for t in sequences)).hex()},
        'SequenceOwnerObjective': {'raw_hex': owner},
    }
    for state in PROJECTOR['STATES']:
        fields[state + 'SequenceIndex'] = {'value': indices.get(state, -2)}
    return {'definition_token': token, 'class_name': class_name, 'fields': fields,
            'source_sha256': token[2:] * 8}


class PublishedSequenceTests(unittest.TestCase):
    def records(self):
        closed = sequence('PrintEventDef')
        opening = sequence('AnimEventDef')
        return {token: {'resource_version': 3, 'unparsed_resource_header_hex': raw.hex()}
                for token, raw in (('000000a1', closed), ('000000a2', opening))}

    def graph(self, *definitions):
        return {'definitions': list(definitions),
                'instances': [{'name_token': '0x0000001%d' % index,
                               'definition_token': row['definition_token']}
                              for index, row in enumerate(definitions)]}

    def test_publishes_authored_controller_sequences_and_skips_empty_or_structural(self):
        capture = definition('0x00000c01', 'ObjectiveSecureAndHoldProperties',
                             ['000000a1', '000000a2'], {'Deactivated': 0, 'Completed': 1})
        arrival = definition('0x00000c02', 'ObjectiveArrivalProperties',
                             ['000000a1'], {'Inactive': 0, 'CancelRetaken': -1})
        passive = definition('0x00000c03', 'ObjectiveSecureAndHoldProperties', [],
                             {state: -1 for state in PROJECTOR['STATES']})
        structural = definition('0x00000c04', 'ObjectiveDemolitionStructuralProperties',
                                ['000000a1'], {'Deactivated': 0})
        rows = PROJECTOR['published_sequences'](
            self.graph(capture, arrival, passive, structural), self.records())
        self.assertEqual([row['objective_token'] for row in rows], ['0x00000010', '0x00000011'])
        first, second = rows
        self.assertEqual(first['class'], 'ObjectiveSecureAndHoldProperties')
        self.assertEqual(first['definition_sha256'], '00000c01' * 8)
        self.assertEqual((first['state_sequence_indices']['Deactivated'],
                          first['state_sequence_indices']['Completed'],
                          first['state_sequence_indices']['Activating']), (0, 1, -2))
        self.assertEqual([s['events'] for s in first['sequences']],
                         [['PrintEventDef'], ['AnimEventDef']])
        self.assertEqual(len(first['sequences'][1]['source_sha256']), 64)
        self.assertEqual(second['state_sequence_indices']['CancelRetaken'], -1)

    def test_rejects_linked_owner_bad_index_and_missing_resource(self):
        publish = PROJECTOR['published_sequences']
        cases = (
            (definition('0x00000c01', 'ObjectiveArrivalProperties', ['000000a1'], {},
                        owner='00000001'), 'Linked sequence owner'),
            (definition('0x00000c01', 'ObjectiveArrivalProperties', ['000000a1'],
                        {'Completed': 1}), 'Invalid sequence index'),
            (definition('0x00000c01', 'ObjectiveArrivalProperties', ['000000ff'], {}),
             'Unresolved sequence resource'),
        )
        for row, message in cases:
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                publish(self.graph(row), self.records())


class SourceSetTests(unittest.TestCase):
    """SYNTHETIC: the 2.12 path takes only 2.12 identities (repinned locally to invented bytes)."""

    def setUp(self):
        import copy
        import sys
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'tools/extraction'))
        import source_sets
        self.sets = source_sets
        self.saved = copy.deepcopy(source_sets.SOURCE_SETS)
        self.saved_clvs = copy.deepcopy(source_sets.LEVEL_CLVS)

    def tearDown(self):
        self.sets.SOURCE_SETS.clear()
        self.sets.SOURCE_SETS.update(self.saved)
        self.sets.LEVEL_CLVS.clear()
        self.sets.LEVEL_CLVS.update(self.saved_clvs)

    def pin(self, role, raw):
        import hashlib
        digest = hashlib.sha256(raw).hexdigest()
        self.sets.SOURCE_SETS['retail-v2.12']['roles'][role]['sha256'] = digest
        return digest

    def test_2_12_row_comes_from_the_pinned_overlay_and_catalog(self):
        import json
        v212_row = PROJECTOR['v212_row']
        level = self.pin('level:mag_canal_final', b'invented level overlay')
        self.sets.LEVEL_CLVS['retail-v2.12']['mag_canal_final'] = 'c' * 64
        row = {'map': {'map': 'mag_canal_final', 'mode_enum': 'GameType256'},
               'source': {'archive_sha256': 'd' * 64, 'clv_sha256': 'c' * 64, 'clv_member': 'x'}}
        maps = {'schema_version': 1, 'maps': [row]}
        raw = json.dumps(maps).encode()
        with self.assertRaisesRegex(ValueError, 'retail_maps: input is not the retail-v2.12 source'):
            v212_row(raw, maps, level)
        self.pin('retail_maps', raw)
        selected = v212_row(raw, maps, level)
        self.assertEqual(selected['source']['archive_sha256'], level)
        self.assertEqual(row['source']['archive_sha256'], 'd' * 64)
        with self.assertRaisesRegex(ValueError, 'not a retail-v2.12 level overlay'):
            v212_row(raw, maps, 'e' * 64)
        self.sets.LEVEL_CLVS['retail-v2.12']['mag_canal_final'] = 'f' * 64
        with self.assertRaisesRegex(ValueError, 'no 2.12 row for mag_canal_final'):
            v212_row(raw, maps, level)
        domination = {'format': 'mag_retail_domination_map_metadata', 'schema_version': 1,
                      'source_set': 'retail-v2.12', 'source_archive_sha256': '0' * 64, 'maps': [row]}
        with self.assertRaisesRegex(ValueError, 'Domination metadata is not the 2.12 one'):
            v212_row(json.dumps(domination).encode(), domination, level)

    def test_2_12_shared_archives_are_the_set_overlays(self):
        import tempfile
        sys.path.insert(0, str(Path(__file__).resolve().parent))
        from test_combat_source_sets import archive_bytes
        builder = runpy.run_path(str(Path(__file__).resolve().parents[1]
                                     / 'tools/extraction/build-retail-spawn-catalog.py'))
        main = archive_bytes({'/run/mag/ps3/global_resources/invented.zrb': b'main'})
        game = archive_bytes({'/run/mag/ps3/scripts/invented.zpr': b'game'})
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'main').write_bytes(main)
            (root / 'game').write_bytes(game)
            shared = PROJECTOR['shared_archives']
            with self.assertRaisesRegex(ValueError, 'main_archive: input is not the retail-v2.12 source'):
                shared(root / 'main', root / 'game', 'retail-v2.12', builder)
            digests = [self.pin('main_archive', main), self.pin('game_archive', game)]
            pairs, archives = shared(root / 'main', root / 'game', 'retail-v2.12', builder)
            self.assertEqual([digest for _, digest in pairs], digests)
            self.assertEqual(len(archives), 2)
            with self.assertRaisesRegex(ValueError, 'Wrong original supplemental PSARC'):
                shared(root / 'main', root / 'game', 'retail-v1.0', builder)


if __name__ == '__main__':
    unittest.main()
