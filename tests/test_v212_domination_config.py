"""SYNTHETIC checks of the 2.12 Domination configuration projector.

Every map, token, pose and platoon is invented. Real identities appear only as the pinned source-set
strings the tool compares against.
"""
import copy
import json
from pathlib import Path
import runpy
import sys
import unittest
from unittest.mock import patch

TOOLS = Path(__file__).resolve().parents[1] / 'tools/extraction'
sys.path.insert(0, str(TOOLS))
import source_sets  # noqa: E402

CONFIG = runpy.run_path(str(TOOLS / 'project-retail-v212-domination-config.py'))
V212 = source_sets.V212
ENGINE = source_sets.identity(V212, 'engine')
MAP = 'invented_map'
sha, encode = CONFIG['sha'], CONFIG['encode']


def raw(value):
    return json.dumps(value).encode()


class FilterTests(unittest.TestCase):
    def document(self):
        rows = [0xffffffff] + [1] * 31
        for left, right in ((6, 9), (14, 14)):
            rows[left] |= 1 << right
            rows[right] |= 1 << left
        return {'format': 'mag_retail_collision_filter_rows', 'filter_rows': rows, 'enable_pairs': [[6, 9], [14, 14]],
                'provenance': {'source_set': V212, 'retail_elf_sha256': ENGINE}}

    def test_pairs_must_rebuild_the_engine_rows(self):
        document = self.document()
        result = CONFIG['filters'](raw(document))
        self.assertEqual((result['initial_filter_enable_pairs'], result['initial_filter6_allowed_layers']),
                         ([[6, 9], [14, 14]], [0, 9]))
        self.assertEqual(result['retail_sha256'], ENGINE)
        document['enable_pairs'].pop()
        with self.assertRaisesRegex(ValueError, 'do not rebuild'):
            CONFIG['filters'](raw(document))
        document = self.document()
        document['provenance']['source_set'] = source_sets.V1
        with self.assertRaisesRegex(ValueError, 'not the 2.12'):
            CONFIG['filters'](raw(document))


class Level:
    """Eight platoon definitions; the instance of definition 100 + n is token 0x1000 + n."""

    def __init__(self, addresses):
        self.addresses = addresses

    def tables(self, name):
        assert name == 'PlatoonProperties'
        return [{'name_token': 100 + n, 'fields': [{'name': 'Team', 'value': team}, {'name': 'ID', 'value': platoon}]}
                for n, (team, platoon) in enumerate(self.addresses)]


class PlatoonTests(unittest.TestCase):
    ADDRESSES = [(1, 3), (0, 0), (0, 1), (0, 2), (0, 3), (1, 0), (1, 1), (1, 2)]

    def rows(self, addresses=ADDRESSES, census=None):
        named = {0x1000 + n: [{'preceding_token': 100 + n}] for n in range(len(addresses))}
        named[0x9999] = [{'preceding_token': 7}]  # any other instance
        if census is None:
            census = [{'token': f'0x{0x1000 + n:08x}', 'slot': 4 * team + platoon}
                      for n, (team, platoon) in enumerate(addresses)]
        return CONFIG['platoons'](Level(addresses), named, census)

    def test_platoons_take_their_authored_address_and_match_the_census(self):
        rows = self.rows()
        self.assertEqual([row['slot'] for row in rows], list(range(8)))
        self.assertEqual(rows[7], {'source_token': 0x1000, 'team': 1, 'platoon': 3, 'slot': 7})

    def test_incomplete_or_other_slots_are_refused(self):
        with self.assertRaisesRegex(ValueError, 'eight authored platoons'):
            self.rows(self.ADDRESSES[:7])
        census = [{'token': f'0x{0x1000 + n:08x}', 'slot': n} for n in range(8)]
        with self.assertRaisesRegex(ValueError, 'census platoon slots differ'):
            self.rows(census=census)


class PoseTests(unittest.TestCase):
    def test_roots_are_authored_and_triggers_follow_the_census_order(self):
        def instance(name, definition, **values):
            return {'name_token': f'0x{name:08x}', 'definition_token': definition,
                    'fields': [{'name': key, 'value': value} for key, value in values.items()]}
        pose = dict(TranslateX=1., TranslateY=2., TranslateZ=3., RotateX=0., RotateY=90., RotateZ=0.)
        metadata = raw({'maps': [{'map': {'map': MAP}, 'source': {'archive_sha256': 'a' * 64, 'clv_sha256': 'b' * 64},
                                  'objectives': {'definitions': [{'definition_token': 'd', 'class_name': CONFIG['OBJECTIVES'][0]}],
                                                 'instances': [instance(0x11, 'd', **pose)]}}]})
        objectives = raw({'objects': [{'token': '0x00000011', 'object_index': 4}],
                          'source': {'source_image_sha256': ENGINE, 'authored_catalog_sha256': sha(metadata),
                                     'binding_capture_sha256': 'c' * 64}})
        ordered = {'triggers': [{'object_index': 4, 'trigger_index': index, 'authored_volume': {'box': {'centre': [index, 0., 0.]}}}
                                for index in range(2)]}
        with patch.dict(CONFIG['TRIGGERS'], project_v212=lambda *args: ordered):
            result = CONFIG['poses'](metadata, b'census', objectives, MAP)
        root, = result['objective_poses']
        self.assertEqual((root['token'], root['index'], root['pose']['translation']), (0x11, 4, [1., 2., 3.]))
        # A quarter turn about world Y: the rotation's rows are the transposed authored basis.
        self.assertEqual([[round(value) for value in row] for row in root['pose']['rotation']],
                         [[0, 0, 1], [0, 1, 0], [-1, 0, 0]])
        self.assertEqual([row['position'][0] for row in result['trigger_positions']], [0, 1])
        self.assertEqual(result['client_source_bindings_sha256'], 'c' * 64)


class ConfigurationTests(unittest.TestCase):
    PATHS = {'sequence-assets': 'sequence/m', 'terrain-index': 'terrain/index.json', 'terrain-materials': 'terrain/m.bin'}

    def inputs(self):
        spawn = raw({'match_profile': {'game_type': 2}, 'maps': [{'name': MAP}]})
        ground = raw({'source': {'spawn_catalog_sha256': sha(spawn)}})
        census = b'{"layer": 1}'
        objective = raw({'game_type': 2, 'map_name': MAP, 'source': {
            'capture_qualification': 'v212_pool_census', 'binding_capture_sha256': sha(census),
            'startup_proof_sha256': sha(census), 'authored_catalog_sha256': sha(b'{}')}})
        inputs = {'spawn-catalog': spawn, 'objective-catalog': objective, 'ground': ground, 'metadata': b'{}',
                  'level-archive': b'level', 'elf': b'elf', 'native-witnesses': b'witnesses', 'filter-rows': b'{}'}
        members = {name: raw({'member': name}) for name in CONFIG['MEMBERS']}
        members.update({
            'census-bindings': census, 'forward-spawns': raw({'spawn_catalog_sha256': sha(spawn)}),
            'hospital-turrets': raw({'profiles': [{'spawn_catalog_sha256': sha(spawn)}]}),
            'apc-turrets': raw({'profiles': [{'spawn_catalog_sha256': sha(spawn)}]}),
            'ground-lifecycle': raw({'profiles': [{'spawn_sha256': sha(spawn), 'ground_sha256': sha(ground)}]}),
            'sim-schedule': raw({'maps': [{'map': MAP}]}), 'structural-effects': raw({'map': MAP}),
            'projectile-contacts': raw({'map_name': MAP}), 'aircraft-links': raw({'map': MAP})})
        return inputs, members

    def helicopters(self, inputs, members):
        members = dict(members, **{name: raw({'member': name}) for name in (*CONFIG['HELO'], *CONFIG['HELO_AREAS'])})
        members['helo-fleet'] = raw({'spawn_catalog_sha256': sha(inputs['spawn-catalog']), 'map': MAP,
                                     'source_receipt_sha256': [sha(members[name]) for name in
                                                               ('aircraft-links', 'helo-paths', 'helo-models')]})
        return members

    def project(self, inputs, members, seed=None):
        space = CONFIG['project'].__globals__
        with patch.dict(space, poses=lambda *args: {'poses': 1}, assignments=lambda *args: {'assignments': 1},
                        filters=lambda *args: {'filters': 1}), \
                patch.dict(space['HOSPITAL'], native_values=lambda *args: {'values': {'initial_manual_tag': -1}}):
            return CONFIG['project'](inputs, b'{}', members, self.PATHS, seed)[0]

    def test_every_member_is_named_by_its_own_hash(self):
        inputs, members = self.inputs()
        config = self.project(inputs, members)
        self.assertEqual(config['mission_start'], f"resources/{sha(members['census-bindings'])}.json")
        core = config['core']
        self.assertEqual((core['scope'], core['ground_lifecycle_sha256'], core['qualified_poses']),
                         ('core_without_helo_insertion', sha(members['ground-lifecycle']),
                          f"resources/{sha(encode({'poses': 1}))}.json"))
        self.assertEqual(core['ground_turrets'], f"resources/{sha(members['apc-turrets'])}.json")
        self.assertNotIn('helo', core)
        self.assertNotIn('infantry_rockets', core)
        members['infantry-rockets'] = raw({'launchers': 1})
        self.assertEqual(self.project(inputs, members)['core']['infantry_rockets'],
                         f"resources/{sha(members['infantry-rockets'])}.json")

    def test_helicopters_need_the_whole_fleet_and_an_operator_seed(self):
        inputs, members = self.inputs()
        fleet = self.helicopters(inputs, members)
        core = self.project(inputs, fleet, 5)['core']
        self.assertEqual((core['scope'], core['helo']['random_seed'], core['helo']['paths']),
                         ('core_with_helo_insertion', 5, f"resources/{sha(fleet['helo-paths'])}.json"))
        for change, seed, message in (
                (lambda m: None, None, 'operator random seed'),
                (lambda m: m.pop('helo-damage'), 5, 'together'),
                (lambda m: m.update({'helo-paths': b'{"other": 1}'}), 5, 'belongs to other sources')):
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                changed = copy.deepcopy(fleet)
                change(changed)
                self.project(inputs, changed, seed)
        with self.assertRaisesRegex(ValueError, 'operator random seed'):
            self.project(inputs, members, 5)

    def test_members_of_another_row_or_build_are_refused(self):
        for name, value, message in (
                ('forward-spawns', {'spawn_catalog_sha256': '0' * 64}, 'another spawn catalog'),
                ('hospital-turrets', {'profiles': []}, 'lack this row'),
                ('ground-lifecycle', {'profiles': []}, 'lifecycle lacks this row'),
                ('aircraft-links', {'map': 'other_map'}, 'another map'),
                ('census-bindings', {'layer': 2}, 'do not belong together'),
                ('controller', {'game': source_sets.identity(source_sets.V1, 'engine')}, 'v1.0')):
            inputs, members = self.inputs()
            members[name] = raw(value)
            with self.subTest(name=name), self.assertRaisesRegex(ValueError, message):
                self.project(inputs, members)


if __name__ == '__main__':
    unittest.main()
