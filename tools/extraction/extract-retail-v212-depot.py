#!/usr/bin/env python3
"""Build a private, source-bound 2.12 Supply Depot catalog.

Reads the same exact engine and three effective resources as the 2.12 lobby
extractor, and writes the whole lobby set with the depot catalog listed in its
profile manifest. Projects the depot's per-faction equipment lists (authored order,
price, level gate, loadout cost, category and item group) joined to the 2.12
ItemList wire IDs and ownership bits, the economy settings and the
UnlockTable product lists (item packs such as downloadable gear, by 0-based
index) that the client gates by entitlement. No original inputs or generated catalogs belong in public Git.
"""
import argparse
import importlib.util
import json
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
_spec = importlib.util.spec_from_file_location('v212_character', HERE / 'extract-retail-v212-character.py')
character = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(character)
bootstrap = character.bootstrap
require, sha, encode, one, rows, value, enumeration = (bootstrap.require, bootstrap.sha, bootstrap.encode,
    bootstrap.one, bootstrap.rows, bootstrap.value, bootstrap.enumeration)

FILE = 'retail-v212-lobby-depot.json'
MAGE_CLASS = 21  # CharacterClassTypeMAG, the only playable class.
# The UnlockTable's product lists in reflected order. The client reports owned products as 0-based
# indices into one list; the item-carrying gear packs are ConsoleProducts.
PRODUCT_LISTS = ('SubscriptionProducts', 'ConsumableProducts', 'AccountProducts', 'TitleProducts', 'ConsoleProducts')


def token(node, key):
    return value(node, key, 'util::Token') if key in node['fields'] else '0x00000000'


def enum_vector(node, key):
    """A ztl::vector of enums: version 1, a count, then that many 13-byte enum values."""
    if key not in node['fields']:
        return []
    raw = node['fields'][key]['value']
    if isinstance(raw, list):
        require(not raw, 'Unexpected enum vector element layout.')
        return []
    data = bytes.fromhex(raw)
    require(len(data) >= 8 and int.from_bytes(data[:4], 'big') == 1, 'Unsupported enum vector header.')
    count = int.from_bytes(data[4:8], 'big')
    prefix = bytes.fromhex('deadbeef0000000100000000')
    require(len(data) == 8 + 13 * count, 'Enum vector count/length mismatch.')
    values = []
    for index in range(count):
        cell = data[8 + 13 * index:21 + 13 * index]
        require(cell[:12] == prefix, 'Unexpected enum layout in vector.')
        values.append(cell[12])
    return values


def render(inputs, spec=character.SUPPORTED):
    """Pure projection; synthetic callers supply an explicit identity spec."""
    produced = bootstrap.render(inputs, spec)  # Checks every source identity and the item banks.
    armory = json.loads(produced['retail-v212-bootstrap-armory.json'])
    base = {key: armory[key] for key in ('application_id', 'profile', 'protocol_version', 'engine_sha256', 'source_sha256')}
    by_wire = {row['wire_id']: row for row in armory['items']}
    tokens = character.item_tokens(inputs['headers'])
    table = one(inputs['headers'], 'ArmoryDataTable')
    refund = value(table, 'cash_refund_factor', 'float')
    minimum = value(table, 'per_level_minimum_cash_on_respec', 'uint32')
    require(0 <= refund <= 1 and type(minimum) is int and minimum >= 0, 'Invalid depot economy settings.')
    categories = character.token_vector(table, 'economy_types')
    require(categories, 'Missing depot categories.')
    factions, unresolved = {}, {}
    for entry in rows(table, 'faction_class_list', 'ArmoryFactionClassData'):
        faction, klass = enumeration(entry, 'faction'), enumeration(entry, 'char_class')
        require(faction in (0, 1, 2) and faction not in factions and klass == MAGE_CLASS, 'Unexpected depot faction/class row.')
        items, seen = [], set()
        for order, row in enumerate(rows(entry, 'equipment_list', 'ArmoryEquipmentData')):
            item = token(row, 'id')
            require(item != '0x00000000' and item not in seen, 'Null or duplicate depot item.')
            seen.add(item)
            price, level, cost = (value(row, key, 'uint32') for key in ('price', 'level', 'loadout_cost'))
            require(price >= 0 and level >= 0 and cost >= 0, 'Negative depot price, level or loadout cost.')
            category = row['fields']['economy_type']['value'] if 'economy_type' in row['fields'] else 0
            require(type(category) is int and 0 <= category < len(categories), 'Depot category out of range.')
            wire = tokens.get(item)
            if wire is None:
                unresolved.setdefault(item, []).append(dict(faction=faction, order=order))
            else:
                require(faction in by_wire[wire]['factions'], 'Depot item belongs to another faction.')
            group = token(row, 'group_parent')
            skill = token(row, 'skill_id')
            items.append(dict(order=order, item_token=item, wire_id=wire,
                              available_bit=None if wire is None else wire & 1023,
                              name=None if wire is None else by_wire[wire]['name'],
                              price=price, level=level, loadout_cost=cost, economy_type=category,
                              group_parent=None if group == '0x00000000' else group,
                              skill_token=None if skill == '0x00000000' else skill))
        factions[faction] = dict(faction=faction, items=items)
    require(set(factions) == {0, 1, 2}, 'Missing depot faction.')
    for faction in factions.values():  # A group parent names another depot item of the same faction.
        names = {row['item_token'] for row in faction['items']}
        require(all(row['group_parent'] in names for row in faction['items'] if row['group_parent']), 'Unresolved depot item group.')
    unlocks = one(inputs['headers'], 'UnlockTable')
    products = {}
    for name in PRODUCT_LISTS:
        listed = []
        for index, row in enumerate(rows(unlocks, name, 'UProduct') if name in unlocks['fields'] else []):
            items = character.token_vector(row, 'ItemIds')
            wires = sorted({tokens[item] for item in items if item in tokens})
            for wire in wires:
                require(wire in by_wire, 'Unlock product item without an Armory row.')
            listed.append(dict(index=index, identifier=value(row, 'Identifier', 'ztl::string'),
                               game_types=enum_vector(row, 'GameTypeIds'), wire_ids=wires,
                               entitlement_gated='EntitlementIDs' in row['fields'], title_gated='TitleIDs' in row['fields'],
                               item_tokens_without_item_ids=sorted(set(items) - set(tokens))))
        products[name] = listed
    depot = dict(base, schema_version=1, economy=dict(cash_refund_factor=refund, per_level_minimum_cash_on_respec=minimum,
                 economy_type_tokens=categories), factions=[factions[index] for index in range(3)],
                 depot_tokens_without_item_ids=unresolved, unlock_products=products)
    payload = encode(depot)
    require(len(payload) <= 2 * 1024 * 1024, 'Normalized catalog exceeds runtime byte bound.')
    return {FILE: payload}


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('engine', 'headers', 'classes', 'equipment'):
        parser.add_argument('--' + name, type=Path, required=True)
    parser.add_argument('--output-dir', type=Path, required=True)
    args = parser.parse_args(argv)
    inputs = {}
    for name in ('engine', 'headers', 'classes', 'equipment'):
        path = getattr(args, name)
        require(path.is_file() and path.stat().st_size <= (128 if name == 'engine' else 32) * 1024 * 1024,
                'Source missing or exceeds byte budget: ' + name)
        inputs[name] = path.read_bytes()
    # The full lobby set, with the depot catalog listed in the lobby profile manifest.
    outputs = character.render(inputs, extra={'depot': (FILE, render(inputs)[FILE])})
    bootstrap.write_outputs(args.output_dir, outputs)
    print(json.dumps({'profile': character.SUPPORTED.name, 'outputs': {name: sha(data) for name, data in outputs.items()}}))


if __name__ == '__main__':
    main()
