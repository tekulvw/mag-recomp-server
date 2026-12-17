"""Synthetic checks for the optional guided launcher projection."""
from copy import deepcopy
import json
from pathlib import Path
import runpy
import struct
import unittest


PROJECTOR = runpy.run_path(
    str(Path(__file__).resolve().parents[1] / "tools/extraction/project-retail-guided-launchers.py")
)


class GuidedProjection(unittest.TestCase):
    def test_steering_keeps_guided_and_no_lock_strategy_parameters_distinct(self):
        ammo = {
            "rocketGuidedDecisionTimeRange": [.012, .08],
            "rocketGuidedMaxDirectionChange": .06,
            "rocketDumbDecisionTimeRange": [.014, .014],
            "rocketDumbDirectionChangeRange": [.004, .005],
            "rocketDumbCruiseStraightRange": 2.5,
            "rocketAutoExplodeDistance": 140,
        }
        result = PROJECTOR["project_steering"](ammo)
        self.assertEqual(result["guided_decision_min_seconds"], .012)
        self.assertEqual(result["dumb_decision_min_seconds"], .014)
        self.assertEqual(result["dumb_direction_change_max"], .005)
        self.assertEqual(result["dumb_cruise_range_m"], 2.5)
        self.assertEqual(result["dumb_max_range_m"], 140)
        for key, value in {
            "rocketGuidedDecisionTimeRange": [.08, .012],
            "rocketGuidedMaxDirectionChange": float("nan"),
            "rocketDumbDecisionTimeRange": [0, .014],
            "rocketDumbDirectionChangeRange": [-.001, .005],
            "rocketDumbCruiseStraightRange": 140,
        }.items():
            rejected = deepcopy(ammo)
            rejected[key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                PROJECTOR["project_steering"](rejected)

    def test_skill_grant_requires_launcher_and_exact_sight(self):
        skill = {
            "Tier": 2, "Cost": 5, "Category": "kSkillCategoryHeavy",
            "Green": {"Available": True, "Equipment": {
                "Element0": {"element": "launcher"}, "Element1": {"element": "launcher_sight"},
            }},
        }
        self.assertEqual(PROJECTOR["select_skill_pair"](skill, "Green"), ("launcher", "launcher_sight"))
        skill["Green"]["Equipment"]["Element2"] = {"element": "other_sight"}
        with self.assertRaises(ValueError):
            PROJECTOR["select_skill_pair"](skill, "Green")

    def test_native_proof_substitution_fails_before_address_reads(self):
        with self.assertRaisesRegex(ValueError, "unreviewed"):
            PROJECTOR["qualified_native"](b"{}", b"{}", b"{}", object())

    def test_all_faction_bindings_preserve_purchase_scope_and_required_sight(self):
        items, ids, original, qualifies = {}, {}, {}, []
        armory = {"items": [], "factions": []}
        availability = {"equipment_token_item_ids": {}}
        skill = {"Tier": 2, "Cost": 5, "Category": "kSkillCategoryHeavy"}
        for faction, color in enumerate(("Green", "Black", "Red")):
            group = f"FactionItemList{faction + 1}"
            weapon, sight, ammo = f"launcher_{faction}", f"sight_{faction}", f"ammo_{faction}"
            first_wire = 180 + 200 * faction
            original[group] = {"items": {}}
            armory["factions"].append({"faction": faction, "available_item_bits": []})
            skill[color] = {"Available": True, "Equipment": {
                "Element0": {"element": weapon}, "Element1": {"element": sight},
            }}
            qualifies.append({"faction": faction, "wire_item": first_wire, "authored_item": f"{group}:0",
                               "item": weapon, "ammo": ammo, "ammo_token": 20 + faction})
            for ordinal, (name, item_type, kind) in enumerate((
                (weapon, "kWeapon", "weapons"), (sight, "kAttachmentItem", "attachments"),
            )):
                ref = f"{group}:{ordinal}"
                items[ref] = {"name": name, "authored_ref": ref, "definition": {"group": kind, "name": name}}
                ids[ref] = first_wire + ordinal
                original[group]["items"][f"ItemListData{ordinal}"] = {"id": name, "item_type": item_type}
                armory["items"].append({"wire_id": first_wire + ordinal, "name": name, "authored_ref": ref,
                                       "factions": [faction], "available_bit": ordinal + 1,
                                       "primary_ammo": 1 if ordinal == 0 else None})
                availability["equipment_token_item_ids"][name] = [ordinal + 1]

        select = PROJECTOR["select_variants"]
        selected = select(items, ids, original, skill, availability, armory, qualifies)
        self.assertEqual([(row["item_id"], row["stock_sight_item_id"]) for row in selected],
                         [(180, 181), (380, 381), (580, 581)])
        wrong_role = deepcopy(original)
        wrong_role["FactionItemList3"]["items"]["ItemListData1"]["item_type"] = "kWeapon"
        with self.assertRaisesRegex(ValueError, "ItemList"):
            select(items, ids, wrong_role, skill, availability, armory, qualifies)
        wrong_default = deepcopy(armory)
        wrong_default["factions"][1]["available_item_bits"].append(2)
        with self.assertRaisesRegex(ValueError, "purchased Armory"):
            select(items, ids, original, skill, availability, wrong_default, qualifies)


# --- synthetic PPC64 words for the 2.12 anchor analysis (generated here; no engine bytes) ---------
CODE, TOC = 0x10000, 0x20000


def li(rd, value):
    return 0x38000000 | rd << 21 | value & 0xffff


def mr(ra, rs):
    return 0x7c000378 | rs << 21 | ra << 16 | rs << 11


def clrldi32(ra, rs):
    return 0x78000020 | rs << 21 | ra << 16


def dform(op, rt, ra, displacement):
    return op << 26 | rt << 21 | ra << 16 | displacement & 0xffff


def lfs(fd, ra, d):
    return dform(48, fd, ra, d)


def stfs(fs, ra, d):
    return dform(52, fs, ra, d)


def lwz(rd, ra, d):
    return dform(32, rd, ra, d)


BLR = 0x4e800020


class FakeImage:
    """A flat big-endian memory with code at CODE and a TOC-relative data area at TOC."""

    def __init__(self, words, cells=(), strings=()):
        self.memory = bytearray(0x20000)
        for index, word in enumerate(words):
            struct.pack_into('>I', self.memory, 4 * index, word)
        self.end = CODE + 4 * len(words)
        for offset, raw in cells:
            self.memory[TOC + offset - CODE:TOC + offset - CODE + len(raw)] = raw

    def read(self, address, size):
        start = address - CODE
        if start < 0 or start + size > len(self.memory):
            raise ValueError('outside')
        return bytes(self.memory[start:start + size])

    def word(self, address):
        return struct.unpack('>I', self.read(address, 4))[0]

    def scalar(self, address, kind):
        fmt = {'f32': '>f', 'u32': '>I'}[kind]
        return struct.unpack(fmt, self.read(address, 4))[0]

    def toc_reference(self, address):
        word = self.word(address)
        if (word >> 16) & 31 != 2 or word >> 26 not in (32, 48):
            return None
        displacement = word & 0xffff
        return TOC + (displacement - 0x10000 if displacement & 0x8000 else displacement)

    def resolve(self, target):
        return target

    def function(self, address):
        return CODE, self.end


def call(site, target):
    return 0x48000001 | (target - site) & 0x3fffffc


BASE_CTOR = 0x18000


def constructor(*, call_between=False, branch_in=False):
    """this in r31/r29, a sub-object at this+180 in r7 storing 0.8 at its +172, then -1.0 at this+172."""
    words = [mr(31, 3), clrldi32(29, 3), mr(3, 29), None, mr(7, 31), dform(37, 10, 7, 180),
             lfs(6, 2, 0), stfs(6, 7, 172), lfs(0, 2, 4), 0x60000000, None, stfs(0, 31, 172), BLR, None]
    words[3] = call(CODE + 12, BASE_CTOR)
    words[10] = call(CODE + 40, BASE_CTOR + 64) if call_between else 0x60000000
    # An out-of-line branch after the return: into the value span, or back before it.
    target = CODE + 40 if branch_in else CODE + 16
    words[13] = 0x48000000 | (target - (CODE + 52)) & 0x3fffffc
    return FakeImage(words, cells=[(0, struct.pack('>f', .8)), (4, struct.pack('>f', -1.))])


class GuidedV212Analysis(unittest.TestCase):
    def test_constructor_seed_is_the_final_store_to_the_object_given_to_the_base_constructor(self):
        image = constructor()
        seed = PROJECTOR['constructor_seed'](image, (CODE, image.end), BASE_CTOR, 172)
        self.assertEqual(seed['value'], -1.0)
        self.assertEqual(seed['anchor_stores'], ['0001002c'])
        self.assertEqual(seed['value_load'], '00010020')

    def test_constructor_seed_refuses_a_call_or_a_branch_into_the_value_span(self):
        for kwargs, message in (({'call_between': True}, 'call between'), ({'branch_in': True}, 'branch enters')):
            image = constructor(**kwargs)
            with self.subTest(**kwargs), self.assertRaisesRegex(ValueError, message):
                PROJECTOR['constructor_seed'](image, (CODE, image.end), BASE_CTOR, 172)

    def test_constructor_seed_needs_one_base_constructor_call(self):
        image = constructor()
        with self.assertRaisesRegex(ValueError, 'one definition base constructor call'):
            PROJECTOR['constructor_seed'](image, (CODE, image.end), BASE_CTOR + 4, 172)

    def test_base_constructor_clears_only_its_own_fields(self):
        words = [mr(27, 3), li(0, 0), stfs(1, 27, 156), dform(36, 0, 27, 172), dform(36, 0, 27, 152),
                 dform(36, 0, 9, 160), li(5, 1), dform(36, 5, 27, 168), BLR]
        image = FakeImage(words)
        cleared = PROJECTOR['zero_stores'](image, (CODE, image.end), {152, 160, 168, 172})
        self.assertEqual(sorted(cleared), [152, 172])

    def test_registered_fields_pair_offsets_with_their_names(self):
        # lwz r9, cell(r2) -> pointer -> pointer -> C string; li r6, offset; bl registration
        words = []
        cells = []
        for index, (name, offset) in enumerate((('Seats', 52), ('Placement_Y_Offset', 152))):
            cell = 16 * index
            pointer, string = TOC + 0x100 + 16 * index, TOC + 0x200 + 32 * index
            cells += [(cell, struct.pack('>I', pointer)), (pointer - TOC, struct.pack('>I', string)),
                      (string - TOC, name.encode() + b'\0')]
            site = CODE + 4 * (len(words) + 3)
            words += [lwz(9, 2, cell), mr(3, 31), li(6, offset), call(site, BASE_CTOR)]
        words.append(BLR)
        image = FakeImage(words, cells=[(c, raw) for c, raw in cells])
        fields = PROJECTOR['registered_fields'](image, (CODE, image.end))
        self.assertEqual([(row['offset'], row['name']) for row in fields], [(52, 'Seats'), (152, 'Placement_Y_Offset')])


def depot_fixture():
    """Three factions, each with a stock launcher, a lock-on launcher and its sight."""
    catalog = {'items': {}, 'definitions': {'weapons': {}}}
    ids, original = {}, {}
    armory = {'items': [], 'factions': []}
    depot = {}
    slots = ('Primary', 'Backup', 'Swipe', 'Heavy') + tuple(f'S{n}' for n in range(17)) + ('HeavySight',)
    for faction in range(3):
        group = f'FactionItemList{faction + 1}'
        original[group] = {'items': {}}
        rows = {}
        kit = [None] * 22
        for ordinal, (name, item_type, group_name, lock_on, price, bit) in enumerate((
                (f'stock_{faction}', 'kWeapon', 'weapons', False, 0, 10),
                (f'guided_{faction}', 'kWeapon', 'weapons', True, 9500, 11),
                (f'sight_{faction}', 'kAttachmentItem', 'attachments', None, 0, 12))):
            ref, wire = f'{group}:{ordinal}', 1000 * (faction + 1) + ordinal
            catalog['items'][ref] = {'name': name, 'definition': {'group': group_name, 'name': name}}
            ids[ref] = wire
            original[group]['items'][f'ItemListData{ordinal}'] = {'id': name, 'item_type': item_type}
            armory['items'].append({'wire_id': wire, 'name': name, 'authored_ref': ref, 'factions': [faction],
                                    'available_bit': bit, 'primary_ammo': 1 if item_type == 'kWeapon' else None})
            if group_name == 'weapons':
                catalog['definitions']['weapons'][name] = {'parameters': {
                    'is_lock_on_rocket_launcher': lock_on, 'category': 'kWepCategoryRocketLauncher',
                    'required_sight_attachment': f'sight_{faction}', 'ammo_name': f'ammo_{faction}',
                    'attachment_list': {'WeaponAttachment0': {'WeaponAttachment': {'name': f'sight_{faction}'}}}}}
            rows[name] = {'name': name, 'wire_id': wire, 'available_bit': bit, 'order': ordinal, 'level': 29 if lock_on else 0,
                          'price': price, 'loadout_cost': 8 if lock_on else 0, 'economy_type': 1}
        kit[3] = 1000 * (faction + 1)
        armory['factions'].append({'faction': faction, 'available_item_bits': [10], 'loadouts': [{'items': kit}]})
        depot[faction] = rows
    return catalog, ids, armory, depot, original, slots


class GuidedV212Selection(unittest.TestCase):
    def select(self, *args):
        return PROJECTOR['select_depot_v212'](*args)

    def test_selection_is_the_depot_lock_on_launcher_and_its_sight_in_the_heavy_slots(self):
        rows = self.select(*depot_fixture())
        self.assertEqual([(r['faction'], r['item_id'], r['stock_sight_item_id']) for r in rows],
                         [(0, 1001, 1002), (1, 2001, 2002), (2, 3001, 3002)])
        self.assertEqual(rows[1]['weapon_depot']['price'], 9500)
        self.assertEqual((rows[2]['kit_slots']['weapon'], rows[2]['kit_slots']['sight']), (3, 21))

    def test_selection_refuses_default_owned_unsold_or_ambiguous_launchers(self):
        catalog, ids, armory, depot, original, slots = depot_fixture()
        owned = deepcopy(armory)
        owned['factions'][1]['available_item_bits'].append(11)
        with self.assertRaisesRegex(ValueError, 'differs from its Depot purchase'):
            self.select(catalog, ids, owned, depot, original, slots)
        unsold = deepcopy(depot)
        del unsold[2]['sight_2']
        with self.assertRaisesRegex(ValueError, 'does not sell sight_2'):
            self.select(catalog, ids, armory, unsold, original, slots)
        twice = deepcopy(catalog)
        twice['definitions']['weapons']['stock_0']['parameters']['is_lock_on_rocket_launcher'] = True
        with self.assertRaisesRegex(ValueError, 'one 2.12 Depot lock-on launcher'):
            self.select(twice, ids, armory, depot, original, slots)
        extra = deepcopy(catalog)
        extra['definitions']['weapons']['guided_0']['parameters']['attachment_list']['WeaponAttachment1'] = {
            'WeaponAttachment': {'name': 'scope'}}
        with self.assertRaisesRegex(ValueError, 'only its required sight'):
            self.select(extra, ids, armory, depot, original, slots)

    def test_2_12_path_refuses_the_v1_game_archive(self):
        with self.assertRaisesRegex(ValueError, 'game_archive: input is not the retail-v2.12 source'):
            PROJECTOR['project_v212'](b'{}', b'{}', b'{}', b'v1 archive', b'', b'', native={})


if __name__ == '__main__':
    unittest.main()
