"""Invented resources exercise the 2.12 Supply Depot extractor without original data or executable bytes."""
import importlib.util
import json
from pathlib import Path
import struct
import sys
import unittest

from test_reflective_zrb import field, nested, obj, text
from test_v212_bootstrap_extraction import enum, integer, vector
import test_v212_character_extraction as lobby_tests
from test_v212_character_extraction import tokens

ROOT = Path(__file__).resolve().parents[1]


def uint(name, value):
    return field(name, 'uint32', struct.pack('>I', value))


def token(name, value):
    return field(name, 'util::Token', struct.pack('>I', value))


def depot_row(item, price=0, level=0, group=0, category=1):
    fields = [token('id', item), token('skill_id', 0), uint('level', level), uint('price', price), uint('loadout_cost', 1)]
    if group:
        fields.append(token('group_parent', group))
    if category is not None:
        fields.append(integer('economy_type', category))
    return obj('ArmoryEquipmentData', *fields)


def faction_rows(faction, *rows):
    return obj('ArmoryFactionClassData', enum('faction', faction), enum('char_class', 21),
               field('equipment_list', 'ztl::vector', vector(*rows)))


def product(identifier, items=(), game_types=(), entitlements=False):
    fields = [field('Identifier', 'ztl::string', text(identifier)), tokens('ItemIds', *items)]
    if game_types:
        fields.append(field('GameTypeIds', 'ztl::vector', struct.pack('>II', 1, len(game_types)) +
                            b''.join(bytes.fromhex('deadbeef0000000100000000') + bytes([kind]) for kind in game_types)))
    if entitlements:
        fields.append(field('EntitlementIDs', 'ztl::vector', struct.pack('>II', 1, 0)))
    return obj('UProduct', *fields)


class DepotExtractionTests(unittest.TestCase):
    def setUp(self):
        spec = importlib.util.spec_from_file_location('v212_depot', ROOT / 'tools/extraction/extract-retail-v212-depot.py')
        self.api = importlib.util.module_from_spec(spec)
        sys.modules[spec.name] = self.api
        spec.loader.exec_module(self.api)
        self.lobby = lobby_tests.CharacterExtractionTests('setUp')
        self.lobby.setUp()
        # Bootstrap fixture tokens: 123 is the shared bank (wire 0); crc32 of synthetic-a/b/c are faction banks.
        import zlib
        self.faction_items = [zlib.crc32(name.encode()) for name in ('synthetic-a', 'synthetic-b', 'synthetic-c')]

    def headers(self, factions=None, extra=b''):
        factions = factions or [faction_rows(f, depot_row(123), depot_row(self.faction_items[f], 2000, 5, group=123, category=None))
                                for f in range(3)]
        table = obj('ArmoryDataTable', field('cash_refund_factor', 'float', struct.pack('>f', 0.5)),
                    uint('per_level_minimum_cash_on_respec', 250),
                    field('faction_class_list', 'ztl::vector', vector(*factions)),
                    tokens('economy_types', 11, 12))
        unlocks = obj('UnlockTable', field('SubscriptionProducts', 'ztl::vector', vector(product('slot', entitlements=True))),
                      field('ConsoleProducts', 'ztl::vector', vector(product('pack', (self.faction_items[0], 0xdead), (3,)),
                                                                    product('unlock'))))
        return self.lobby.with_skills(self.lobby.rows)['headers'] + table + unlocks + extra

    def render(self, headers):
        inputs = dict(self.lobby.inputs, headers=headers)
        return self.api.render(inputs, self.lobby.spec(inputs))

    def test_projects_depot_rows_economy_and_unlock_products(self):
        outputs = self.render(self.headers())
        depot = json.loads(outputs['retail-v212-lobby-depot.json'])
        self.assertEqual(depot['economy'], {'cash_refund_factor': 0.5, 'per_level_minimum_cash_on_respec': 250,
                                            'economy_type_tokens': ['0x0000000b', '0x0000000c']})
        self.assertEqual([f['faction'] for f in depot['factions']], [0, 1, 2])
        rows = depot['factions'][0]['items']
        self.assertEqual([(r['wire_id'], r['available_bit'], r['price'], r['level'], r['economy_type'], r['group_parent'])
                          for r in rows], [(0, 0, 0, 0, 1, None), (1074, 50, 2000, 5, 0, '0x0000007b')])
        self.assertEqual(depot['depot_tokens_without_item_ids'], {})
        products = depot['unlock_products']
        self.assertEqual(products['AccountProducts'], [])
        pack = products['ConsoleProducts'][0]
        self.assertEqual((pack['index'], pack['identifier'], pack['game_types'], pack['wire_ids'],
                          pack['item_tokens_without_item_ids']), (0, 'pack', [3], [1074], ['0x0000dead']))
        self.assertEqual(products['ConsoleProducts'][1]['index'], 1)
        self.assertTrue(products['SubscriptionProducts'][0]['entitlement_gated'])
        self.assertEqual(outputs, self.render(self.headers()))

    def test_lobby_manifest_lists_the_depot(self):
        inputs = dict(self.lobby.inputs, headers=self.headers())
        spec = self.lobby.spec(inputs)
        depot = self.api.render(inputs, spec)['retail-v212-lobby-depot.json']
        outputs = self.api.character.render(inputs, spec, skill_count=5, extra={'depot': ('retail-v212-lobby-depot.json', depot)})
        manifest = json.loads(outputs['retail-v212-lobby-profile.json'])
        self.assertEqual(sorted(manifest['catalogs']), ['armory', 'depot', 'progression', 'skills'])
        self.assertEqual(outputs['retail-v212-lobby-depot.json'], depot)
        plain = self.api.character.render(inputs, spec, skill_count=5)
        self.assertEqual({k: v for k, v in outputs.items() if k not in ('retail-v212-lobby-depot.json', 'retail-v212-lobby-profile.json')},
                         {k: v for k, v in plain.items() if k != 'retail-v212-lobby-profile.json'})
        with self.assertRaises(ValueError):
            self.api.character.render(inputs, spec, skill_count=5, extra={'skills': ('retail-v212-lobby-x.json', b'{}')})

    def test_bad_depots_fail_closed(self):
        good = [faction_rows(f, depot_row(123)) for f in range(3)]
        cases = {
            'foreign faction item': [faction_rows(0, depot_row(self.faction_items[1]))] + good[1:],
            'duplicate item': [faction_rows(0, depot_row(123), depot_row(123))] + good[1:],
            'missing faction': good[:2],
            'duplicate faction': good[:2] + [faction_rows(1, depot_row(123))],
            'unknown group': [faction_rows(0, depot_row(123, group=999))] + good[1:],
            'category out of range': [faction_rows(0, depot_row(123, category=2))] + good[1:],
        }
        for name, factions in cases.items():
            with self.subTest(name), self.assertRaises(ValueError):
                self.render(self.headers(factions))


if __name__ == '__main__':
    unittest.main()
