#!/usr/bin/env python3
"""Project a 2.12 bot kit catalog (mag_bot_kits_v1) from the 2.12 retail catalogs alone.

Inputs are the 2.12 item catalog, the 2.12 Armory, the 2.12 class default kits
(bootstrap loadouts) and one or more 2.12 retail combat metadata files. No
earlier kit catalog is read: every kit is composed from the Armory's per-faction
offers and the item definitions those offers resolve to.

What comes from the inputs:
- which items a faction may carry (Armory offers) and what each item is (its
  authored item type, weapon category, attachment type, sight camera type,
  armor type, menu slot and apparel bindings);
- each weapon's authored attachment list and required sight;
- the PDA, C4, satchel and parachute slots, which every non-empty class default
  kit of the faction must agree on;
- the armor weight tiers, from the authored armor type move-rate modifiers;
- which firearms, armors, grenades and healing items the worker can simulate
  (the combat metadata; an item missing from any given combat file is left out).

What is operator policy (declared below in OPERATOR; it has no retail
counterpart): role weights and per-squad caps, the role recipes (which weapon
category, sight class, armor tier and gear a role uses), the head and voice
pools and the apparel chances.

The output names its inputs by sha256. It contains derived item IDs and belongs
in a private data bundle, never in this repository.

usage: project-retail-v212-bot-kits.py --items ITEMS --armory ARMORY
           --bootstrap-loadouts BOOTSTRAP --combat COMBAT [--combat COMBAT ...]
           --output OUT [--check]
"""
import argparse
import hashlib
import itertools
import json
from pathlib import Path

FORMAT = 'mag_bot_kits_v1'
APPLICATION_ID = 20231
MAX_KITS_PER_FACTION = 512

# Inventory slots in the client's item slot order (docs/bot-kits.md).
PRIMARY, BACKUP, SWIPE, HEAVY, GEAR1, GEAR2 = 0, 1, 2, 3, 4, 5
PDA, C4, SATCHEL, PARACHUTE = 6, 7, 8, 9
APPAREL_HEAD, APPAREL_FACE, ARMOR, UNIFORM = 10, 11, 12, 13
PRIMARY_SIGHT, PRIMARY_MAGAZINE, PRIMARY_MUZZLE, PRIMARY_UNDERBARREL = 14, 15, 16, 17
BACKUP_SIGHT, BACKUP_MAGAZINE, BACKUP_MUZZLE, HEAVY_SIGHT = 18, 19, 20, 21
FIXED_SLOTS = (PDA, C4, SATCHEL, PARACHUTE)

AR = 'kWepCategoryAssaultRifle'
SMG = 'kWepCategorySubMachineGun'
MG = 'kWepCategoryMachineGun'
SIDEARM = 'kWepCategorySideArm'
KNIFE = 'kWepCategoryKnife'
LAUNCHER = 'kWepCategoryRocketLauncher'
GRENADE = 'kWepCategoryGrenade'
EQUIPMENT = 'kSelectionMenuSlotEquipment'

# Operator policy (open user decision Q3 of the 2.12 provenance audit: keep as
# version-independent operator configuration). Nothing here is retail data.
OPERATOR = {
    'heads': list(range(15)),
    'voices': list(range(9)),
    'apparel_head_per_mille': 650,
    'apparel_face_per_mille': 300,
    'roles': [
        {'role': 'rifleman', 'weight': 30},
        {'role': 'support', 'weight': 14, 'max_per_squad': 2},
        {'role': 'marksman', 'weight': 12, 'max_per_squad': 2},
        {'role': 'anti_armor', 'weight': 10, 'max_per_squad': 2},
        {'role': 'close_quarters', 'weight': 12, 'max_per_squad': 3},
    ],
    # Weapon categories the bot firearm can aim (docs/bot-kits.md, Limits).
    'bot_aim_categories': [AR, SMG, MG],
    # Sight classes by authored camera sight type.
    'close_sights': ['CST_IRONSIGHT', 'CST_REDDOT'],
    'magnified_sights': ['CST_ACOG', 'CST_LOWFIXED', 'CST_HIGHFIXED'],
    # Armor tiers by the authored move-rate modifier, fastest first.
    'tiers': ['light', 'medium', 'heavy'],
    # Gear: the first list is always carried; one 'second' item is added when a
    # slot is free. Thrown and placed items are carried for appearance only
    # (bots never throw or place them). 'frag' is the faction's combat grenade.
    'recipes': {
        'rifleman': {'primary': [AR], 'sights': 'close', 'muzzle': False,
                     'underbarrel': [None, 'kAttachTypeForwardGrip', 'kAttachTypeLauncher'],
                     'tier': 'medium', 'gear': ['first_aid'], 'second': ['frag', 'smoke']},
        'medic': {'primary': [AR, SMG], 'sights': 'close', 'muzzle': False,
                  'underbarrel': [None, 'kAttachTypeForwardGrip'],
                  'tier': 'medium', 'gear': ['medkit'], 'second': ['frag', 'smoke']},
        'engineer': {'primary': [AR, SMG], 'sights': 'close', 'muzzle': False,
                     'underbarrel': [None, 'kAttachTypeForwardGrip'],
                     'tier': 'medium', 'gear': ['repair', 'first_aid'], 'second': []},
        'support': {'primary': [MG], 'sights': 'close', 'muzzle': False,
                    'underbarrel': [None, 'kAttachTypeBipod', 'kAttachTypeForwardGrip'],
                    'tier': 'heavy', 'gear': ['first_aid'], 'second': ['frag', 'smoke']},
        'marksman': {'primary': [AR], 'sights': 'magnified', 'muzzle': None,
                     'underbarrel': [None, 'kAttachTypeBipod', 'kAttachTypeForwardGrip'],
                     'tier': 'light', 'gear': ['first_aid'], 'second': ['claymore', 'smoke']},
        'anti_armor': {'primary': [AR, SMG], 'sights': 'close', 'muzzle': False,
                       'underbarrel': [None], 'launcher': True,
                       'tier': 'heavy', 'gear': ['first_aid'], 'second': ['anti_tank', 'frag']},
        'close_quarters': {'primary': [SMG, AR], 'sights': 'close', 'muzzle': True,
                           'underbarrel': [None, 'kAttachTypeForwardGrip'],
                           'tier': 'light', 'gear': ['first_aid'], 'second': ['frag', 'smoke']},
    },
}
ROLE_ORDER = ['rifleman', 'medic', 'engineer', 'support', 'marksman', 'anti_armor', 'close_quarters']


def fail(message):
    raise SystemExit(message)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


class Catalogs:
    def __init__(self, items, armory, bootstrap, combats):
        self.items, self.armory, self.bootstrap, self.combats = items, armory, bootstrap, combats
        if items.get('application_id') != APPLICATION_ID or armory.get('application_id') != APPLICATION_ID:
            fail('Inputs are not retail application 20231 catalogs')
        self.rows = {}
        for row in armory['items']:
            wire = row['wire_id']
            if not isinstance(wire, int) or not 0 <= wire < 4096 or wire in self.rows:
                fail('Invalid Armory wire ID')
            self.rows[wire] = row

    def item(self, wire):
        """(item_type, group, name, parameters) of a resolved Armory item, else None."""
        row = self.rows.get(wire)
        if row is None:
            return None
        item = self.items['items'].get(row['authored_ref'])
        if not item or not item.get('item_type') or not item.get('definition'):
            return None
        group, name = item['definition'].get('group'), item['definition'].get('name')
        definition = self.items['definitions'].get(group, {}).get(name)
        if not definition or 'parameters' not in definition:
            return None
        return item['item_type'], group, name, definition['parameters']

    def offered(self, faction):
        """Every resolved item the Armory offers this faction, by wire ID."""
        result = {}
        for wire, row in sorted(self.rows.items()):
            if faction in row['factions']:
                resolved = self.item(wire)
                if resolved is not None:
                    result[wire] = resolved
        return result

    def combat_keys(self, section):
        keys = None
        for combat in self.combats:
            here = {int(k) for k in combat[section]}
            keys = here if keys is None else keys & here
        return keys or set()

    def qualified_firearms(self):
        """Firearms every combat file binds to the same authored item."""
        result = set()
        for wire in self.combat_keys('bullets'):
            row = self.rows.get(wire)
            if row and all(c['bullets'][str(wire)].get('authored_ref') == row['authored_ref']
                           for c in self.combats):
                result.add(wire)
        return result


def unique_wire(names, group, name):
    wires = names.get((group, name), [])
    return wires[0] if len(wires) == 1 else None


def faction_kits(cat, faction, operator):
    offers = cat.offered(faction)
    names = {}
    for wire, (_, group, name, _) in offers.items():
        names.setdefault((group, name), []).append(wire)
    firearms = cat.qualified_firearms()
    armors_ok = cat.combat_keys('armor')
    healing = cat.combat_keys('healing')
    grenades = cat.combat_keys('grenades')
    notes = []

    def weapons(category):
        return [w for w, (t, g, _, p) in offers.items()
                if t == 'kWeapon' and g == 'weapons' and p.get('category') == category]

    # Fixed PDA/C4/satchel/parachute slots: the faction's class default kits agree on them.
    defaults = [row['items'] for f in cat.bootstrap['factions'] if f['faction'] == faction
                for row in f['loadouts'] if any(v is not None for v in row['items'])]
    if not defaults:
        fail(f'Faction {faction} has no class default kit')
    fixed = {}
    for s in FIXED_SLOTS:
        values = {row[s] for row in defaults}
        if len(values) != 1:
            fail(f'Faction {faction} class default kits disagree on slot {s}')
        value = values.pop()
        if value is not None and value not in offers:
            fail(f'Faction {faction} default slot {s} item is not offered')
        fixed[s] = value

    # Sidearm and knife.
    sidearms = [w for w in weapons(SIDEARM) if w in firearms]
    knives = weapons(KNIFE)
    if not sidearms or not knives:
        fail(f'Faction {faction} lacks a qualified sidearm or a knife')
    sidearm, knife = sidearms[0], knives[0]
    sidearm_sight = unique_wire(names, 'attachments', offers[sidearm][3].get('required_sight_attachment'))
    if sidearm_sight is None:
        fail(f'Faction {faction} sidearm has no offered required sight')

    # Launchers with their authored required sight.
    launchers = []
    for w in weapons(LAUNCHER):
        sight = unique_wire(names, 'attachments', offers[w][3].get('required_sight_attachment'))
        if sight is not None:
            launchers.append((w, sight))

    # Armor tiers from the authored move-rate modifier of each armor type.
    types = {row['armor_type']: row['parameters']['move_rate_modifier']
             for row in cat.items['definitions']['armor_types'].values()}
    armors = [w for w, (t, g, _, p) in offers.items()
              if t == 'kArmorItem' and g == 'armor_items' and w in armors_ok and p.get('armor_type') in types]
    rates = sorted({types[offers[w][3]['armor_type']] for w in armors}, reverse=True)
    if len(rates) != len(operator['tiers']):
        fail(f'Faction {faction} armor move rates do not form {len(operator["tiers"])} tiers')
    tier_of = {w: operator['tiers'][rates.index(types[offers[w][3]['armor_type']])] for w in armors}

    # Apparel pools per armor.
    apparel = {}
    for armor in armors:
        armor_id = offers[armor][3]['id']
        uniforms = [w for w, (t, g, _, p) in offers.items()
                    if t == 'kUniformItem' and p.get('armor_dependency') == armor_id]
        pools = {}
        for kind, key in (('kCharAttachTypeApparelHead', 'head'), ('kCharAttachTypeApparelFace', 'face')):
            pools[key] = [w for w, (t, g, _, p) in offers.items()
                          if t == 'kSimpleItem' and p.get('simpleitem_type') == 'kSimpleItemApparel'
                          and p.get('character_attachment_type') == kind
                          and any(r.get('name') == armor_id for r in p.get('valid_armor_list', []))]
        if uniforms:
            apparel[armor] = {'armor': armor, 'uniforms': uniforms, 'head': pools['head'], 'face': pools['face']}
        else:
            notes.append(f'armor {armor} has no offered uniform; not used')

    # Gear items.
    def active(kind):
        found = [w for w, (t, g, _, p) in offers.items()
                 if t == 'kActiveItem' and p.get('activeitem_type') == kind
                 and p.get('menu_selection_slot') == EQUIPMENT]
        return found[0] if len(found) == 1 else None

    def placed(category):
        found = [w for w in weapons(category) if offers[w][3].get('menu_selection_slot') == EQUIPMENT]
        return found[0] if len(found) == 1 else None

    frags = [w for w in weapons(GRENADE) if w in grenades]
    smokes = [w for w in weapons(GRENADE) if w not in grenades and offers[w][2].startswith('grenade_smoke')]
    gear = {
        'first_aid': active('kActiveItemFirstAidPack'),
        'medkit': active('kActiveItemMedkit'),
        'repair': active('kActiveItemRepairkit'),
        'frag': frags[0] if len(frags) == 1 else None,
        'smoke': smokes[0] if len(smokes) == 1 else None,
        'claymore': placed('kWepCategoryClaymoreMine'),
        'anti_tank': placed('kWepCategoryAntiTankMine'),
    }
    for key in ('first_aid', 'medkit'):
        if gear[key] is None or gear[key] not in healing:
            fail(f'Faction {faction} lacks a combat healing item ({key})')
    if gear['repair'] is None:
        fail(f'Faction {faction} lacks the repair tool')
    for key, value in gear.items():
        if value is None:
            notes.append(f'gear {key}: none offered; recipes skip it')

    def attachments(host):
        """Offered attachments in the host weapon's authored attachment list."""
        result = []
        for entry in offers[host][3].get('attachment_list', {}).values():
            wire = unique_wire(names, 'attachments', entry.get('WeaponAttachment', {}).get('name'))
            if wire is not None:
                result.append((wire, offers[wire][3]))
        return result

    kits = []
    for role in ROLE_ORDER:
        recipe = operator['recipes'][role]
        hosts = [w for c in recipe['primary'] if c in operator['bot_aim_categories']
                 for w in weapons(c) if w in firearms]
        if not hosts:
            notes.append(f'role {role}: no qualified primary of {recipe["primary"]}')
            continue
        # The first listed category that has a qualified host.
        first = next(c for c in recipe['primary'] if any(offers[w][3]['category'] == c for w in hosts))
        hosts = [w for w in hosts if offers[w][3]['category'] == first]
        sight_types = operator['close_sights' if recipe['sights'] == 'close' else 'magnified_sights']
        role_armors = [a for a in armors if tier_of[a] == recipe['tier'] and a in apparel]
        base_gear = [gear[k] for k in recipe['gear']]
        seconds = [gear[k] for k in recipe['second'] if gear.get(k) is not None] or [None]
        if len(base_gear) >= 2:
            seconds = [None]
        role_kits = []
        for host in hosts:
            parts = attachments(host)
            sights = [w for w, p in parts if p.get('attachment_type') == 'kAttachTypeSight'
                      and p.get('camera_sight_type') in sight_types]
            muzzles = [w for w, p in parts if p.get('attachment_type') == 'kAttachTypeSuppressor']
            unders = {}
            for w, p in parts:
                unders.setdefault(p.get('attachment_type'), []).append(w)
            muzzle_options = {False: [None], True: muzzles, None: [None] + muzzles}[recipe['muzzle']]
            under_options = [w for u in recipe['underbarrel'] for w in ([None] if u is None else unders.get(u, []))]
            launcher_options = launchers if recipe.get('launcher') else [(None, None)]
            for sight, muzzle, under, (launcher, lsight), armor, second in itertools.product(
                    sights, muzzle_options, under_options, launcher_options, role_armors, seconds):
                g = [x for x in base_gear + [second] if x is not None]
                items = [None] * 22
                items[PRIMARY], items[BACKUP], items[SWIPE] = host, sidearm, knife
                items[HEAVY], items[HEAVY_SIGHT] = launcher, lsight
                items[GEAR1] = g[0] if g else None
                items[GEAR2] = g[1] if len(g) > 1 else None
                for s, v in fixed.items():
                    items[s] = v
                items[ARMOR] = armor
                items[PRIMARY_SIGHT], items[PRIMARY_MUZZLE], items[PRIMARY_UNDERBARREL] = sight, muzzle, under
                items[BACKUP_SIGHT] = sidearm_sight
                role_kits.append(items)
        if not role_kits:
            notes.append(f'role {role}: no kit could be composed')
        for n, items in enumerate(role_kits, 1):
            kits.append({'id': f'{faction}-{role}-{n:02d}', 'role': role, 'items': items})
    check_kits(faction, kits, gear, offers)
    if len(kits) > MAX_KITS_PER_FACTION:
        fail(f'Faction {faction} has {len(kits)} kits; the worker limit is {MAX_KITS_PER_FACTION}')
    used = sorted({k['items'][ARMOR] for k in kits})
    return {'faction': faction, 'kits': kits, 'apparel': [apparel[a] for a in used]}, notes


def check_kits(faction, kits, gear, offers):
    """The docs/bot-kits.md rules that need no worker state; the worker re-checks all of them."""
    roles = {k['role'] for k in kits}
    if 'medic' not in roles or 'engineer' not in roles or not roles - {'medic', 'engineer'}:
        fail(f'Faction {faction} lacks medic, engineer or drawn kits')
    for kit in kits:
        items = kit['items']
        if any(items[s] is not None for s in (APPAREL_HEAD, APPAREL_FACE, UNIFORM, PRIMARY_MAGAZINE, BACKUP_MAGAZINE)):
            fail('Reserved slot populated')
        if any(w is not None and w not in offers for w in items):
            fail('Kit item not offered')
        if not {items[GEAR1], items[GEAR2]} & {gear['first_aid'], gear['medkit']}:
            fail(f'Kit {kit["id"]} carries no healing item')
        if (gear['medkit'] in items) != (kit['role'] == 'medic'):
            fail(f'Kit {kit["id"]} medkit/role mismatch')
        if (gear['repair'] in items) != (kit['role'] == 'engineer'):
            fail(f'Kit {kit["id"]} repair tool/role mismatch')
        if (items[HEAVY] is None) != (items[HEAVY_SIGHT] is None):
            fail(f'Kit {kit["id"]} launcher without its sight')


def project(items_raw, armory_raw, bootstrap_raw, combat_raws):
    items, armory, bootstrap = (json.loads(r) for r in (items_raw, armory_raw, bootstrap_raw))
    combats = [json.loads(r) for r in combat_raws]
    for combat in combats:
        if combat.get('provenance', {}).get('catalog_sha256') != sha(items_raw):
            fail('Combat metadata is bound to a different item catalog')
    if bootstrap.get('provenance', {}).get('catalog_sha256') != sha(items_raw):
        fail('Class default kits are bound to a different item catalog')
    cat = Catalogs(items, armory, bootstrap, combats)
    factions, notes = [], {}
    for faction in sorted({f['faction'] for f in armory['factions']}):
        row, faction_notes = faction_kits(cat, faction, OPERATOR)
        factions.append(row)
        if faction_notes:
            notes[str(faction)] = faction_notes
    provenance = {
        'derivation': 'tools/extraction/project-retail-v212-bot-kits.py: kits composed from 2.12 Armory offers '
                      'and 2.12 item definitions; no earlier kit catalog is an input',
        'retail_items_sha256': sha(items_raw),
        'retail_items_source_archive_sha256': items.get('build', {}).get('source_archive_sha256'),
        'retail_armory_sha256': sha(armory_raw),
        'retail_armory_sources_sha256': armory.get('source_sha256'),
        'bootstrap_loadouts_sha256': sha(bootstrap_raw),
        'combat_metadata_sha256': sorted(sha(r) for r in combat_raws),
        'combat_metadata_use': 'filter only: firearms, armors, grenades and healing items the worker simulates',
        'operator_policy': 'role weights and caps, role recipes, heads, voices and apparel chances are '
                           'declared operator configuration in the projector',
        'notes': notes,
    }
    return {'format': FORMAT, 'application_id': APPLICATION_ID, 'provenance': provenance,
            'heads': OPERATOR['heads'], 'voices': OPERATOR['voices'],
            'apparel_head_per_mille': OPERATOR['apparel_head_per_mille'],
            'apparel_face_per_mille': OPERATOR['apparel_face_per_mille'],
            'roles': OPERATOR['roles'], 'factions': factions}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--items', type=Path, required=True)
    parser.add_argument('--armory', type=Path, required=True)
    parser.add_argument('--bootstrap-loadouts', type=Path, required=True)
    parser.add_argument('--combat', type=Path, action='append', required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--check', action='store_true', help='Fail unless OUTPUT already matches')
    args = parser.parse_args()
    result = project(args.items.read_bytes(), args.armory.read_bytes(), args.bootstrap_loadouts.read_bytes(),
                     [p.read_bytes() for p in args.combat])
    raw = (json.dumps(result, indent=1) + '\n').encode()
    if args.check:
        if args.output.read_bytes() != raw:
            fail('Bot kits differ from reproduction')
    else:
        args.output.write_bytes(raw)
    print(sha(raw), ' '.join(f'{f["faction"]}:{len(f["kits"])}' for f in result['factions']))


if __name__ == '__main__':
    main()
