#!/usr/bin/env python3
"""Project source-bound guided (lock-on) launcher rules from owner-supplied retail files.

retail-v1.0: the three Skill 25 launcher grants, qualified by the pinned v1.0 receipts.

retail-v2.12 (design): 2.12 skills grant no equipment (Skill 25 is a marksman modifier), so a guided
launcher is a Supply Depot purchase. Per faction the projector selects the one Depot weapon whose 2.12
definition is a lock-on rocket launcher (`is_lock_on_rocket_launcher`), checks it against the 2.12 Armory
(same wire ID and ownership bit, owned by that faction only, not a default-owned item, finite primary
ammo) and takes its required sight, which must be the weapon's only attachment and a Depot row of the
same faction. The pair sits in the Heavy and HeavySight kit slots (the 2.12 Armory slot order; the
faction's stock launcher occupies the same Heavy slot in a 2.12 default kit). Ammo, ballistics, steering
and damage come from the 2.12 item catalog, the guided range from the 2.12 global weapon table, the age
grace from the `rocket_launch` witness section. The rules say `acquisition: supply_depot`: the worker
then needs no skill and trusts the equipped kit, whose items Horizon checked against the character's
Depot ownership bits when the kit was saved or selected. Depot level gate, price and loadout cost are
recorded in the proof (the lobby enforces them).

The aim anchors are re-derived from the 2.12 engine (`w4guided_*` witness sections): the aim point reads
a float field of the target's definition object and adds it to the target position's Y; the shared
definition base constructor clears that field next to the authored Placement_Y_Offset field, the base
field registration does not register it (it is not authored), and each class constructor seeds it. The
anchor is that constructor seed (`retail_constructor_seed`; later native overwrites are not claimed).
The v1.0 qualification receipts qualified v1.0 captures and are never 2.12 evidence; the 2.12 path takes
none.
"""
import argparse
import math
from pathlib import Path
import runpy
import struct

HERE = Path(__file__).resolve().parent
BASE = runpy.run_path(str(HERE / 'project-retail-infantry-rockets.py'))
SOURCE, ROCKETS, ITEMS = (BASE[key] for key in ('SOURCE', 'ROCKETS', 'ITEMS'))
require, sha, encode, parse = (BASE[key] for key in ('require', 'sha', 'encode', 'parse'))
number = BASE['number']
APPLICATION_ID = BASE['APPLICATION_ID']
SKILL_FILE = 'character_skills.zpr'
SKILL = 'MagCharacterSkill25'
COLORS = ('Green', 'Black', 'Red')
RECEIPT_PINS = {
    'motion': '4d594e8c61334e4845df0d3341e976eaaa466259842d851c01f9d0c1a0be052d',
    'ordered_motion': '9b4a70ecec0fc21a2f72f093aff719b3700d8c3714c3735e245d8c871b6123b5',
    'network': 'eb41505bb4b655b135030bbc9e496e109e19d89b577ac22b49a9eb6263e68612',
}


def qualified_native(motion_raw, ordered_raw, network_raw, elf):
    receipts = (motion_raw, ordered_raw, network_raw)
    require(dict(zip(RECEIPT_PINS, map(sha, receipts), strict=True)) == RECEIPT_PINS,
            'unreviewed original guided launcher qualification receipt')
    motion, ordered, network = map(parse, receipts)
    elf_sha = sha(elf.raw)
    require(elf_sha == SOURCE['RETAIL_ELF_SHA256']
            == motion['elf_sha256'] == ordered['retail_elf_sha256'] == network['retail_elf_sha256']
            and ordered['motion_v2_sha256'] == RECEIPT_PINS['motion'],
            'original guided launcher receipts have different source bindings')
    for address, expected in {
        0x7AC5C8: 0x409DFE90,  # Strict active lifetime comparison.
        0x7B40A0: 0x81690024,  # Set the launch target on the selected strategy.
        0x7B42FC: 0x808B0034,  # Select the alternate propulsion template.
        0x481B10: 0xC02900B8,  # Global guided range.
        0x7A92AC: 0xC01E009C,  # Actual vehicle aim offset.
        0x466F2C: 0x38C00098,  # Distinct authored placement field.
        0x1B3DB70: 0x3F4CCCCD, 0x1B3DD4C: 0xC0000000, 0x1B3DB48: 0x3F800000,
    }.items():
        require(elf.word(address) == expected, f'original guided launcher instruction differs at {address:#x}')
    return {
        'retail_elf_sha256': elf_sha,
        'qualification_sha256': RECEIPT_PINS,
        'item_catalog_sha256': motion['items_sha256'],
        'age_grace_seconds': BASE['native_witness'](elf)['age_grace_seconds'],
        'guided_max_range_m': motion['guided_auto_explode_distance_m'],
        'anchor_y_m': motion['aim_anchor_constructor_seed_y_m'],
        'qualified_variants': [
            {name: row[name] for name in ('faction', 'wire_item', 'authored_item', 'item', 'ammo', 'ammo_token')}
            for row in motion['variants']
        ],
    }


def select_skill_pair(skill, color):
    require(skill['Tier'] == 2 and skill['Cost'] == 5 and skill['Category'] == 'kSkillCategoryHeavy',
            'unsupported retail guided-launcher skill')
    grant = skill[color]
    require(grant['Available'] is True and list(grant['Equipment']) == ['Element0', 'Element1'],
            'guided launcher grant must contain the weapon and its required sight')
    return tuple(grant['Equipment'][key]['element'] for key in ('Element0', 'Element1'))


def select_variants(items, ids, original, skill, availability, armory, qualified):
    inventory = {row['wire_id']: row for row in armory['items']}
    default_bits = {row['faction']: row['available_item_bits'] for row in armory['factions']}
    require(len(inventory) == len(armory['items']) and len(default_bits) == len(armory['factions']) == 3
            and list(default_bits) == list(range(3)) and len(qualified) == 3,
            'invalid original guided launcher Armory')
    result = []
    for faction, color, proved in zip(range(3), COLORS, qualified, strict=True):
        weapon_name, sight_name = select_skill_pair(skill, color)
        require(proved['faction'] == faction and proved['item'] == weapon_name,
                'guided launcher skill differs from the qualified equipment')
        group = f'FactionItemList{faction + 1}'
        selected = dict(faction=faction, weapon_name=weapon_name, sight_name=sight_name,
                        ammo_name=proved['ammo'], ammo_token=proved['ammo_token'])
        for name, item_type, definition_group, field in (
            (weapon_name, 'kWeapon', 'weapons', 'item_id'),
            (sight_name, 'kAttachmentItem', 'attachments', 'stock_sight_item_id'),
        ):
            rows = [(ref, row) for ref, row in items.items()
                    if ref.startswith(group + ':') and row['name'] == name]
            require(len(rows) == 1, 'missing or ambiguous guided launcher ItemList member')
            ref, row = rows[0]
            ordinal = ref.split(':', maxsplit=1)[1]
            require(row['authored_ref'] == ref
                    and row['definition'] == {'group': definition_group, 'name': name}
                    and original[group]['items'].get(f'ItemListData{ordinal}') == {'id': name, 'item_type': item_type},
                    'guided launcher ItemList member differs from original')
            wire = ids[ref]
            owned = inventory[wire]
            require(owned['name'] == name and owned['authored_ref'] == ref and owned['factions'] == [faction]
                    and owned['available_bit'] in availability['equipment_token_item_ids'][name]
                    and owned['available_bit'] not in default_bits[faction],
                    'guided launcher gear differs from its purchased Armory binding')
            if field == 'item_id':
                require(wire == proved['wire_item'] and ref == proved['authored_item'] and owned['primary_ammo'] == 1,
                        'guided launcher wire item differs from native proof')
            selected[field] = wire
        result.append(selected)
    return result


def project_steering(ammo):
    def pair(field, minimum, maximum):
        values = ammo[field]
        require(isinstance(values, list) and len(values) == 2, f'invalid guided launcher {field}')
        first, last = (number(value, field, minimum, maximum) for value in values)
        require(first <= last, f'reversed guided launcher {field}')
        return first, last

    guided_min, guided_max = pair('rocketGuidedDecisionTimeRange', .001, 1.)
    dumb_min, dumb_max = pair('rocketDumbDecisionTimeRange', .001, 1.)
    turn_min, turn_max = pair('rocketDumbDirectionChangeRange', 0., 1.)
    maximum = number(ammo['rocketAutoExplodeDistance'], 'dumb range', .01, 1000.)
    cruise = number(ammo['rocketDumbCruiseStraightRange'], 'dumb cruise range', 0., maximum)
    require(cruise < maximum, 'guided launcher cruise range must be below terminal range')
    return dict(guided_decision_min_seconds=guided_min, guided_decision_max_seconds=guided_max,
                guided_max_direction_change=number(ammo['rocketGuidedMaxDirectionChange'],
                                                   'guided direction change', .001, .99),
                dumb_decision_min_seconds=dumb_min, dumb_decision_max_seconds=dumb_max,
                dumb_direction_change_min=turn_min, dumb_direction_change_max=turn_max,
                dumb_cruise_range_m=cruise, dumb_max_range_m=maximum)


def project_ballistics(weapon, ammo, age_grace):
    require(weapon['is_lock_on_rocket_launcher'] is True
            and ammo['propulsion_strategy'] == 'kWepPropulsionStrategyRocketGuided',
            'unsupported original guided launcher strategy')
    steering = project_steering(ammo)
    # The stock validator handles the common physical and damage representation.
    # Only its stock propulsion identity and zero-turn qualification differ.
    common = dict(ammo, propulsion_strategy='kWepPropulsionStrategyRocketDumb',
                  rocketDumbDirectionChangeRange=[0., 0.])
    inventory, flight, blast = BASE['project_ballistics'](weapon, common, age_grace)
    require(inventory['initial_magazine_count'] == 3, 'guided launcher inventory differs')
    return inventory, flight, blast, steering


def project(catalog_raw, binding_raw, bootstrap_raw, skills_raw, armory_raw, read_game, native):
    require(sha(bootstrap_raw) == SOURCE['COMBAT']['BOOTSTRAP_SHA256'],
            'unreviewed original retail bootstrap')
    catalog, ids, members = SOURCE['require_item_binding'](catalog_raw, binding_raw, read_game)
    bootstrap, skills, armory = map(parse, (bootstrap_raw, skills_raw, armory_raw))
    BASE['validate_bootstrap'](bootstrap, sha(catalog_raw), parse(binding_raw)['snapshot_sha256'])
    pins = {'items': sha(catalog_raw), 'item-bindings': sha(binding_raw),
            'all-factions-bootstrap-loadouts': sha(bootstrap_raw), 'skill-purchases': sha(skills_raw)}
    require(native['item_catalog_sha256'] == pins['items'], 'guided items differ from native proof')
    require(armory['schema_version'] == 1 and armory['application_id'] == APPLICATION_ID
            and all(armory['source_sha256'][f'gameplay/data/retail-{name}.json'] == digest
                    for name, digest in pins.items()), 'original guided launcher Armory source differs')
    skill_member = BASE['SCRIPT_ROOT'] + SKILL_FILE
    members[skill_member] = sha(read_game(skill_member))
    skill = BASE['authored_table'](read_game, SKILL_FILE, 'MagCharacterSkillTable')['Skills'][SKILL]['MagCharacterSkill']
    require(skills['schema_version'] == 2 and skills['application_id'] == APPLICATION_ID
            and skills['source_sha256']['game.psarc'] == SOURCE['GAME_ARCHIVE_SHA256']
            and skills['source_sha256'][SKILL_FILE] == members[skill_member]
            and all(skills['source_sha256'][f'gameplay/data/retail-{name}.json'] == pins[name]
                    for name in ('items', 'item-bindings'))
            and skills['table']['Skills'][SKILL]['MagCharacterSkill'] == skill,
            'original guided launcher Skill 25 source differs')
    original = BASE['authored_table'](read_game, 'item_list.zpr', 'ItemList')['factionItemLists']
    selected = select_variants(catalog['items'], ids, original, skill, skills, armory, native['qualified_variants'])
    tables = {}
    for file, (group, kind) in ITEMS['GROUPS'].items():
        if group not in ('weapons', 'projectile_ammo', 'attachments'):
            continue
        member = BASE['SCRIPT_ROOT'] + file
        members[member] = sha(read_game(member))
        require(members[member] == catalog['sources'][file]['sha256'],
                f'original guided launcher source differs for {file}')
        authored = BASE['authored_table'](read_game, file, kind + 'Table')
        if group == 'weapons':
            require(authored['RocketLockOnRange'] == native['guided_max_range_m'],
                    'original global guided launcher range differs')
        tables[group] = BASE['indexed_definitions'](authored, kind)

    def definition(group, name):
        row = tables[group][name]
        require(row == catalog['definitions'][group][name]['parameters'],
                f'original guided launcher definition differs for {group}/{name}')
        return row

    token_member = ROCKETS['TOKEN_OVERRIDE']
    token_data = read_game(token_member)
    tokens, aliases = ROCKETS['project_tokens'](token_data, [row['ammo_name'] for row in selected])
    members[token_member] = sha(token_data)
    require(len(set(tokens.values())) == 3, 'guided launcher ammunition tokens must be distinct')
    variants, witnesses = [], []
    for row in selected:
        ammo_name, sight = row['ammo_name'], row['sight_name']
        weapon, ammo = definition('weapons', row['weapon_name']), definition('projectile_ammo', ammo_name)
        attached = definition('attachments', sight)
        require(weapon['ammo_name'] == ammo_name and weapon['required_sight_attachment'] == sight
                and [entry['WeaponAttachment']['name'] for entry in weapon['attachment_list'].values()] == [sight],
                'guided launcher weapon does not select the original ammo and sight')
        require(tokens[ammo_name] == row['ammo_token']
                == catalog['definitions']['projectile_ammo'][ammo_name]['native_token_u32'],
                'original guided launcher ammo token differs')
        inventory, flight, blast, steering = project_ballistics(weapon, ammo, native['age_grace_seconds'])
        variants.append({key: row[key] for key in ('faction', 'item_id', 'stock_sight_item_id', 'ammo_token')}
                        | dict(weapon=inventory, flight=flight, blast=blast, steering=steering))
        witnesses.append(row | {'weapon_definition_sha256': sha(encode(weapon)),
                                'ammo_definition_sha256': sha(encode(ammo)),
                                'sight_definition_sha256': sha(encode(attached))})
    anchors = native['anchor_y_m']
    rules = {
        'schema': 'mag_retail_guided_launchers_v1', 'application_id': APPLICATION_ID,
        'source': {
            'retail_elf_sha256': native['retail_elf_sha256'],
            'retail_archive_sha256': SOURCE['GAME_ARCHIVE_SHA256'],
            'item_catalog_sha256': pins['items'], 'item_bindings_sha256': pins['item-bindings'],
            'bootstrap_sha256': pins['all-factions-bootstrap-loadouts'],
            'skill_catalog_sha256': pins['skill-purchases'], 'native_proof_sha256': sha(encode(native)),
        },
        'guidance': {'guided_max_range_m': native['guided_max_range_m'],
                     'anchor_policy': 'retail_constructor_seed',
                     'anchor_y_m': dict(ground=anchors['ground'], helo=anchors['helo'],
                                        hospital=anchors['defensive_emplacement'])},
        'variants': variants,
    }
    proof = {
        'format': 'mag_retail_guided_launcher_proof_v1', 'rules_sha256': sha(encode(rules)),
        'native': native, 'source_members_sha256': members, 'token_override': aliases,
        'armory_sha256': sha(armory_raw), 'skill_grant': SKILL, 'variants': witnesses,
    }
    return rules, proof


# --- retail 2.12 --------------------------------------------------------------------------------
NM = SOURCE['native_matcher']
UNDERBARREL = runpy.run_path(str(HERE / 'project-retail-underbarrel-launchers.py'))
ANCHOR_KINDS = {'aim_point_field': 'simm', 'base_placement_field': 'simm', 'registered_placement_field': 'simm',
                'base_constructor': 'code'}
# Target -> witness section of its definition class constructor. The hospital in-place constructor has
# no confident 2.12 counterpart; it is reported, never required.
SEED_SECTIONS = {'ground': 'w4guided_ground', 'helo': 'w4guided_helo', 'hospital': 'w4guided_hospital'}
OPTIONAL_SEED_SECTIONS = {'hospital_in_place': 'w4guided_hospital_in_place'}
PLACEMENT_NAME = 'Placement_Y_Offset'
VOLATILE_GPRS = (0, *range(3, 13))
# X-form (opcode 31) extended opcodes that write no general register, and those that write only the
# base register (indexed stores and FP/vector loads with update).
X_NO_GPR = {0, 32, 4, 68, 86, 54, 278, 246, 470, 982, 854, 598, 144, 467, 151, 215, 407, 149, 663, 727, 231,
            487, 135, 167, 199, 662, 918, 150, 214, 983, 535, 599, 103, 359, 7, 39, 71, 6, 38}
X_UPDATE_BASE = {183, 247, 439, 181, 695, 759, 567, 631}
NOT_V212 = ('motion-qualification', 'ordered-motion-qualification', 'network-qualification', 'item-bindings',
            'bootstrap-loadouts', 'skill-purchases')


def gpr_writes(word):
    """The general registers an instruction may write (conservatively: unknown forms write both fields)."""
    op, rt, ra = word >> 26, (word >> 21) & 31, (word >> 16) & 31
    if op in (7, 8, 12, 13, 14, 15, 32, 34, 40, 42):
        return {rt}
    if op in (33, 35, 41, 43):
        return {rt, ra}
    if op == 46:
        return set(range(rt, 32))
    if op == 58:
        return {rt, ra} if word & 3 == 1 else {rt}
    if op in (37, 39, 45, 49, 51, 53, 55):
        return {ra}
    if op == 62:
        return {ra} if word & 3 == 1 else set()
    if op in (20, 21, 23, 24, 25, 26, 27, 28, 29, 30):
        return {ra}
    if op == 31:
        xo = (word >> 1) & 0x3ff
        if xo in X_NO_GPR:
            return set()
        if xo in X_UPDATE_BASE:
            return {ra}
        return {rt, ra}
    return set()


def is_call(word):
    op = word >> 26
    return word & 1 == 1 and (op in (16, 18) or (op == 19 and (word >> 1) & 0x3ff in (16, 528)))


def copy_source(word):
    """The source register of a register copy (`mr`, or the 32-bit address zero extension `clrldi ..,32`)."""
    if word >> 26 == 31 and (word >> 1) & 0x3ff == 444 and (word >> 21) & 31 == (word >> 11) & 31 and not word & 1:
        return (word >> 21) & 31
    if word & 0xfc00ffff == 0x78000020:
        return (word >> 21) & 31
    return None


def register_tokens(image, bounds, sites):
    """A linear pass naming each general register's value; returns the tokens just before each site.

    Copies keep their source's token, any other write (and a call, for the volatile registers) makes a
    new one. Branches are ignored: a copy skipped by a branch is excluded by `constructor_seed`'s callers
    requiring the same value at the base constructor call and at the store.
    """
    tokens = {register: ('entry', register) for register in range(32)}
    seen = {}
    for address in range(bounds[0], bounds[1], 4):
        if address in sites:
            seen[address] = dict(tokens)
        word = image.word(address)
        source = copy_source(word)
        if source is not None:
            tokens[(word >> 16) & 31] = tokens[source]
            continue
        for register in gpr_writes(word):
            tokens[register] = ('def', address, register)
        if is_call(word):
            for register in VOLATILE_GPRS:
                tokens[register] = ('call', address, register)
    return seen


def branch_targets(image, bounds):
    """(site, target) of every relative branch in `bounds`."""
    found = []
    for address in range(bounds[0], bounds[1], 4):
        word = image.word(address)
        if word >> 26 == 18 and not word & 2:
            found.append((address, NM.branch_target(word, address)))
        elif word >> 26 == 16 and not word & 2:
            found.append((address, NM.branch_target_conditional(word, address)))
    return found


def writes_fpr(word, register):
    op = word >> 26
    if op in (48, 49, 50, 51, 59):
        return (word >> 21) & 31 == register
    if op == 63:
        return (word >> 1) & 0x3ff not in (0, 32, 64, 38, 70, 134, 711) and (word >> 21) & 31 == register
    if op == 31:
        return (word >> 1) & 0x3ff in (535, 567, 599, 631) and (word >> 21) & 31 == register
    return False


def stored_constant(image, bounds, store):
    """The TOC float constant a float store writes: the source register's only definition reaching the
    store must be a TOC-relative single-precision load, with no call, no other write of that register and
    no branch from outside the span into it."""
    register = (image.word(store) >> 21) & 31
    load = None
    for address in range(store - 4, bounds[0] - 4, -4):
        word = image.word(address)
        require(not is_call(word), f'call between the anchor value and its store at {NM.hexa(store)}')
        if writes_fpr(word, register):
            load = address
            break
    require(load is not None, f'no definition of the anchor value stored at {NM.hexa(store)}')
    word = image.word(load)
    require(word >> 26 == 48 and (word >> 16) & 31 == 2,
            f'the anchor value stored at {NM.hexa(store)} is not a TOC float constant')
    require(not any(load < target <= store and not load <= site <= store
                    for site, target in branch_targets(image, bounds)),
            f'a branch enters the anchor value span at {NM.hexa(store)}')
    cell = image.toc_reference(load)
    return {'store': NM.hexa(store), 'value_load': NM.hexa(load), 'value_cell': NM.hexa(cell),
            'value': float(image.scalar(cell, 'f32'))}


def object_stores(image, bounds, base_constructor, displacement):
    """Stores at `displacement` off the object the function passes to the definition base constructor."""
    calls = [address for address in range(bounds[0], bounds[1], 4)
             if image.word(address) >> 26 == 18 and image.word(address) & 3 == 1
             and image.resolve(NM.branch_target(image.word(address), address)) == base_constructor]
    require(len(calls) == 1, f'expected one definition base constructor call in {NM.hexa(bounds[0])}')
    stores = [address for address in range(bounds[0], bounds[1], 4)
              if image.word(address) >> 26 in (36, 37, 38, 39, 44, 45, 52, 53, 54, 55, 62)
              and NM.signed16(image.word(address) & 0xfffc if image.word(address) >> 26 == 62
                              else image.word(address) & 0xffff) == displacement
              and (image.word(address) >> 16) & 31 not in (1, 2)]
    seen = register_tokens(image, bounds, {calls[0], *stores})
    this = seen[calls[0]][3]
    return calls[0], [address for address in stores if seen[address][(image.word(address) >> 16) & 31] == this]


def constructor_seed(image, bounds, base_constructor, displacement):
    """The value a definition class constructor finally stores to the anchor field of its own object."""
    call, stores = object_stores(image, bounds, base_constructor, displacement)
    require(stores, f'constructor {NM.hexa(bounds[0])} stores no anchor')
    final = stores[-1]
    require(image.word(final) >> 26 == 52 and final > call,
            f'the final anchor store of {NM.hexa(bounds[0])} is not a float store after the base constructor')
    return {'base_constructor_call': NM.hexa(call), 'anchor_stores': [NM.hexa(a) for a in stores],
            **stored_constant(image, bounds, final)}


def zero_stores(image, bounds, displacements):
    """The displacements the base constructor clears off its own object (a word store of `li r, 0`)."""
    stores = {}
    seen = register_tokens(image, bounds, set(range(bounds[0], bounds[1], 4)))
    for address in range(bounds[0], bounds[1], 4):
        word = image.word(address)
        displacement = NM.signed16(word & 0xffff)
        if word >> 26 != 36 or displacement not in displacements or seen[address][(word >> 16) & 31] != ('entry', 3):
            continue
        source = (word >> 21) & 31
        for back in range(address - 4, bounds[0] - 4, -4):
            prior = image.word(back)
            if source in gpr_writes(prior) or copy_source(prior) is not None and (prior >> 16) & 31 == source:
                if prior == 0x38000000 | source << 21:
                    stores[displacement] = NM.hexa(address)
                break
    return stores


def registered_fields(image, bounds):
    """(offset, name) of each field a reflection registration function registers: an `li r6, offset`
    whose call follows within eight instructions, named by the C string loaded just before it."""
    fields = []
    for address in range(bounds[0], bounds[1], 4):
        word = image.word(address)
        if word >> 16 != 0x38c0 or not any(is_call(image.word(address + 4 * step)) for step in range(1, 9)):
            continue
        names = [NM.string_at(image, address - 4 * step, 2) for step in range(1, 9)]
        fields.append({'offset': NM.signed16(word & 0xffff), 'instruction': NM.hexa(address),
                       'name': next((name for name in names if name), None)})
    return fields


def native_anchor_v212(witnesses_raw, engine_raw, image):
    """The 2.12 aim anchors: the aim point's field, its base constructor and registration, the seeds."""
    anchor = SOURCE['native_values'](witnesses_raw, engine_raw, 'w4guided_anchor', ANCHOR_KINDS, image)
    values, places = anchor['values'], anchor['places']
    field = values['aim_point_field']
    read = int(places['aim_point_field']['v212_instruction'], 16)
    word = image.word(read)
    require(word >> 26 == 48 and (word >> 16) & 31 not in (1, 2) and NM.signed16(word & 0xffff) == field
            and any(image.word(read + 4 * step) >> 26 == 4 and image.word(read + 4 * step) & 0x7ff == 10
                    for step in range(1, 24)),
            'the 2.12 aim point does not add a field read to the target position')
    reader = image.function(read)
    base = values['base_constructor']
    base_bounds = (int(base['start'], 16), int(base['end_exclusive'], 16))
    placement = values['base_placement_field']
    cleared = zero_stores(image, base_bounds, {field, placement})
    require(set(cleared) == {field, placement},
            'the 2.12 definition base constructor does not clear the anchor and placement fields')
    registration = image.function(int(places['registered_placement_field']['v212_instruction'], 16))
    fields = registered_fields(image, registration)
    offsets = [row['offset'] for row in fields]
    require({'offset': placement, 'name': PLACEMENT_NAME} in [{k: r[k] for k in ('offset', 'name')} for r in fields]
            and values['registered_placement_field'] == placement and len(set(offsets)) == len(offsets),
            'the 2.12 base registration does not register the placement field once')
    require(field not in offsets, 'the 2.12 anchor field is an authored (registered) field')
    seeds, unmapped = {}, []
    for target, section in {**SEED_SECTIONS, **OPTIONAL_SEED_SECTIONS}.items():
        try:
            row = SOURCE['native_values'](witnesses_raw, engine_raw, section, {'constructor': 'code'}, image)
        except ValueError:
            require(target in OPTIONAL_SEED_SECTIONS, f'no confident 2.12 constructor for the {target} anchor')
            unmapped.append(target)
            continue
        code = row['values']['constructor']
        bounds = (int(code['start'], 16), int(code['end_exclusive'], 16))
        seed = constructor_seed(image, bounds, base_bounds[0], field)
        require(math.isfinite(seed['value']) and abs(seed['value']) <= 10, f'implausible 2.12 {target} anchor')
        seeds[target] = {'section': section, 'constructor': code, 'confidence': row['places']['constructor']['confidence'],
                         **seed}
    return {
        'policy': 'retail_constructor_seed',
        'field_displacement': field,
        'aim_point': {'instruction': NM.hexa(read), 'function': NM.hexa(reader[0]),
                      'function_end_exclusive': NM.hexa(reader[1]),
                      'function_sha256': sha(image.read(reader[0], reader[1] - reader[0])),
                      'confidence': places['aim_point_field']['confidence']},
        'base_constructor': {'code': base, 'cleared': {str(k): v for k, v in sorted(cleared.items())}},
        'placement_field': placement,
        'base_registration': {'function': NM.hexa(registration[0]), 'fields': fields},
        'seeds': seeds, 'unmapped': unmapped,
        'not_claimed': 'native writes of the anchor field after construction',
    }


def native_v212(witnesses_raw, engine_raw):
    image = NM.Image(engine_raw)
    rockets = BASE['native_v212'](witnesses_raw, engine_raw)
    lock_on = SOURCE['native_values'](witnesses_raw, engine_raw, 'w4guided_range', {'lock_on_range_reader': 'code'},
                                      image)
    return {
        'retail_elf_sha256': rockets['retail_elf_sha256'],
        'native_witnesses_sha256': rockets['native_witnesses_sha256'],
        'age_grace_seconds': rockets['age_grace_seconds'],
        'rockets': {key: rockets[key] for key in ('launch', 'infantry')},
        'lock_on_range_reader': {'code': lock_on['values']['lock_on_range_reader'],
                                 'confidence': lock_on['places']['lock_on_range_reader']['confidence']},
        'anchor': native_anchor_v212(witnesses_raw, engine_raw, image),
        'not_rederived': ['guided steering, target acquisition and network behaviour of the 2.12 client '
                          '(the v1.0 motion, ordered-motion and network receipts qualified v1.0 captures only)'],
    }


def select_depot_v212(catalog, ids, armory, depot, original, kit_slots):
    """Per faction, the Depot's one lock-on launcher and its required sight, checked against the Armory."""
    refs = {wire: ref for ref, wire in ids.items()}
    owned = {row['wire_id']: row for row in armory['items']}
    defaults = {row['faction']: set(row['available_item_bits']) for row in armory['factions']}
    weapons = catalog['definitions']['weapons']
    heavy, sight_slot = kit_slots.index('Heavy'), kit_slots.index('HeavySight')
    stock = {row['faction']: BASE['heavy_kit'](row)['items'][heavy] for row in armory['factions']}
    result = []
    for faction in range(3):
        group = f'FactionItemList{faction + 1}'
        rows = depot[faction]
        by_wire = {row['wire_id']: row for row in rows.values()}
        launchers = [row for row in rows.values()
                     if weapons.get(catalog['items'][refs[row['wire_id']]]['name'], {})
                     .get('parameters', {}).get('is_lock_on_rocket_launcher') is True]
        require(len(launchers) == 1, f'expected one 2.12 Depot lock-on launcher for faction {faction}')
        launcher = launchers[0]
        weapon_ref = refs[launcher['wire_id']]
        weapon_name = catalog['items'][weapon_ref]['name']
        weapon = weapons[weapon_name]['parameters']
        sight_name = weapon['required_sight_attachment']
        require([entry['WeaponAttachment']['name'] for entry in weapon['attachment_list'].values()] == [sight_name],
                'the 2.12 guided launcher must carry only its required sight')
        selected = {'faction': faction, 'weapon_name': weapon_name, 'sight_name': sight_name,
                    'ammo_name': weapon['ammo_name']}
        for name, item_type, definition_group, field, gate in (
                (weapon_name, 'kWeapon', 'weapons', 'item_id', 'weapon_depot'),
                (sight_name, 'kAttachmentItem', 'attachments', 'stock_sight_item_id', 'sight_depot')):
            matches = [ref for ref, row in catalog['items'].items() if ref.startswith(group + ':') and row['name'] == name]
            require(len(matches) == 1, f'missing or ambiguous 2.12 guided launcher ItemList member {name}')
            ref = matches[0]
            ordinal = ref.split(':', maxsplit=1)[1]
            require(catalog['items'][ref]['definition'] == {'group': definition_group, 'name': name}
                    and original[group]['items'].get(f'ItemListData{ordinal}') == {'id': name, 'item_type': item_type},
                    f'2.12 guided launcher ItemList member differs for {name}')
            wire = ids[ref]
            row, sale = owned[wire], by_wire.get(wire)
            require(sale is not None, f'the 2.12 Depot does not sell {name} to faction {faction}')
            require(row['name'] in (name, sale['name']) and row['authored_ref'] == ref and row['factions'] == [faction]
                    and row['available_bit'] == sale['available_bit'] and row['available_bit'] not in defaults[faction],
                    f'2.12 guided launcher gear differs from its Depot purchase: {name}')
            if field == 'item_id':
                require(row['primary_ammo'] == 1 and sale['price'] > 0, '2.12 guided launcher is not a priced weapon')
            selected[field] = wire
            selected[gate] = {
                key: sale[key] for key in ('order', 'level', 'price', 'loadout_cost', 'economy_type', 'available_bit')}
        # The stock launcher of the same faction fills the Heavy slot of a 2.12 default kit.
        stock_name = catalog['items'][refs[stock[faction]]]['name']
        require(weapons[stock_name]['parameters']['category'] == weapon['category'] == 'kWepCategoryRocketLauncher',
                '2.12 guided launcher is not a Heavy-slot launcher')
        selected['kit_slots'] = {'weapon': heavy, 'sight': sight_slot, 'basis': '2.12 Armory default kit slot order; '
                                 f'the stock launcher {stock_name} fills the Heavy slot'}
        result.append(selected)
    return result


def project_v212(catalog_raw, armory_raw, depot_raw, game_raw, engine_raw, witnesses_raw, native=None):
    V212 = SOURCE['V212']
    SOURCE['source_sets'].check(V212, 'game_archive', game_raw)
    game = SOURCE['NATIVE']['Psarc'](game_raw)

    def read_game(name):
        return SOURCE['archive_member'](game, name)

    catalog, ids, members = SOURCE['require_armory_binding'](catalog_raw, armory_raw, read_game)
    armory = parse(armory_raw)
    depot = UNDERBARREL['depot_rows'](depot_raw, armory)
    native = native or native_v212(witnesses_raw, engine_raw)
    require(native['retail_elf_sha256'] == SOURCE['V212_ENGINE_SHA256'], 'different 2.12 engine')
    original = BASE['authored_table'](read_game, 'item_list.zpr', 'ItemList')['factionItemLists']
    selected = select_depot_v212(catalog, ids, armory, depot, original, SOURCE['COMBAT']['KIT_SLOTS'])
    tables = {}
    for file, (group, kind) in ITEMS['GROUPS'].items():
        if group not in ('weapons', 'projectile_ammo', 'attachments'):
            continue
        member = BASE['SCRIPT_ROOT'] + file
        members[member] = sha(read_game(member))
        require(members[member] == catalog['sources'][file]['sha256'], f'2.12 guided launcher source differs for {file}')
        authored = BASE['authored_table'](read_game, file, kind + 'Table')
        if group == 'weapons':
            guided_range = number(authored['RocketLockOnRange'], 'guided range', 1., 1000.)
        tables[group] = BASE['indexed_definitions'](authored, kind)

    def definition(group, name):
        row = tables[group][name]
        require(row == catalog['definitions'][group][name]['parameters'], f'2.12 definition differs for {group}/{name}')
        return row

    token_member = ROCKETS['TOKEN_OVERRIDE']
    token_data = read_game(token_member)
    tokens, aliases = ROCKETS['project_tokens'](token_data, [row['ammo_name'] for row in selected])
    members[token_member] = sha(token_data)
    require(len(set(tokens.values())) == 3, '2.12 guided launcher ammunition tokens must be distinct')
    variants, witnesses = [], []
    for row in selected:
        weapon, ammo = definition('weapons', row['weapon_name']), definition('projectile_ammo', row['ammo_name'])
        attached = definition('attachments', row['sight_name'])
        require(weapon['ammo_name'] == row['ammo_name'] and weapon['required_sight_attachment'] == row['sight_name'],
                '2.12 guided launcher weapon does not select its ammo and sight')
        token = tokens[row['ammo_name']]
        require(token == catalog['definitions']['projectile_ammo'][row['ammo_name']]['native_token_u32'],
                '2.12 guided launcher ammo token differs')
        inventory, flight, blast, steering = project_ballistics(weapon, ammo, native['age_grace_seconds'])
        variants.append({'faction': row['faction'], 'item_id': row['item_id'],
                         'stock_sight_item_id': row['stock_sight_item_id'], 'ammo_token': token,
                         'weapon': inventory, 'flight': flight, 'blast': blast, 'steering': steering})
        witnesses.append(row | {'ammo_token': token, 'weapon_definition_sha256': sha(encode(weapon)),
                                'ammo_definition_sha256': sha(encode(ammo)),
                                'sight_definition_sha256': sha(encode(attached))})
    seeds = native['anchor']['seeds']
    armory_sha, depot_sha = sha(armory_raw), sha(depot_raw)
    rules = {
        'schema': 'mag_retail_guided_launchers_v1', 'application_id': APPLICATION_ID,
        'acquisition': 'supply_depot',
        'source': {
            'retail_elf_sha256': native['retail_elf_sha256'],
            'retail_archive_sha256': SOURCE['V212_GAME_ARCHIVE_SHA256'],
            'item_catalog_sha256': sha(catalog_raw),
            # 2.12: the Armory binds the wire IDs (and stands for the bootstrap); the Supply Depot, which
            # sells the launchers, takes the skill purchase catalog's place.
            'item_bindings_sha256': armory_sha, 'bootstrap_sha256': armory_sha,
            'skill_catalog_sha256': depot_sha, 'native_proof_sha256': sha(encode(native)),
        },
        'guidance': {'guided_max_range_m': guided_range, 'anchor_policy': native['anchor']['policy'],
                     'anchor_y_m': {target: seeds[target]['value'] for target in ('ground', 'helo', 'hospital')}},
        'variants': variants,
    }
    proof = {
        'format': 'mag_retail_v212_guided_launcher_proof_v1', 'source_set': V212,
        'rules_sha256': sha(encode(rules)), 'native': native, 'source_members_sha256': members,
        'token_override': aliases, 'armory_sha256': armory_sha, 'depot_sha256': depot_sha,
        'acquisition': 'supply_depot',
        'selection': 'per faction, the one 2.12 Supply Depot weapon whose definition is a lock-on rocket launcher, '
                     'and its required sight (its only attachment, also a Depot row); both owned by that faction only '
                     'and not default-owned; Heavy and HeavySight kit slots',
        'guided_range_source': 'weapons.lua WeaponDataTable RocketLockOnRange',
        'variants': witnesses,
    }
    SOURCE['refuse_v1'](encode(proof), '2.12 guided launcher proof')
    return rules, proof


V212_INPUTS = ('item-catalog', 'armory', 'depot', 'game-archive', 'elf', 'native-witnesses')


def main_v212(parser, args):
    inputs = [getattr(args, name.replace('-', '_')) for name in V212_INPUTS]
    if None in inputs or any(getattr(args, name.replace('-', '_')) is not None for name in NOT_V212):
        parser.error('retail-v2.12 takes ' + ', '.join('--' + name for name in V212_INPUTS))
    SOURCE['output_paths'](inputs, [args.output, args.proof_output])
    rules, proof = project_v212(*(path.read_bytes() for path in inputs))
    SOURCE['write_outputs'](inputs, [(args.output, encode(rules)), (args.proof_output, encode(proof))],
                            check=args.check)
    print('Verified three retail 2.12 Supply Depot guided launcher variants')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    SOURCE['source_sets'].add_argument(parser)
    names = ('elf', 'game-archive', 'item-catalog', 'item-bindings', 'bootstrap-loadouts',
             'skill-purchases', 'armory', 'motion-qualification', 'ordered-motion-qualification',
             'network-qualification')
    for name in (*names, 'output', 'proof-output', 'depot', 'native-witnesses'):
        parser.add_argument('--' + name, type=Path)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    if args.output is None or args.proof_output is None:
        parser.error('--output and --proof-output are required')
    if args.source_set == SOURCE['V212']:
        try:
            return main_v212(parser, args)
        except (KeyError, ValueError, TypeError, OSError) as exc:
            parser.exit(1, f'{parser.prog}: {exc}\n')
    if args.depot is not None or args.native_witnesses is not None or None in (
            getattr(args, name.replace('-', '_')) for name in names):
        parser.error('retail-v1.0 takes --' + ', --'.join(names))
    inputs = [getattr(args, name.replace('-', '_')) for name in names]
    try:
        SOURCE['output_paths'](inputs, [args.output, args.proof_output])
        elf = SOURCE['NATIVE']['Elf'](args.elf, 'retail')
        game_raw = args.game_archive.read_bytes()
        require(sha(game_raw) == SOURCE['GAME_ARCHIVE_SHA256'], 'wrong original retail game archive')
        game = SOURCE['NATIVE']['Psarc'](game_raw)

        def read_game(name):
            return SOURCE['archive_member'](game, name)

        native = qualified_native(*(path.read_bytes() for path in inputs[7:]), elf)
        rules, proof = project(*(path.read_bytes() for path in inputs[2:7]), read_game, native)
        SOURCE['write_outputs'](inputs, [(args.output, encode(rules)), (args.proof_output, encode(proof))],
                                check=args.check)
    except (KeyError, ValueError, TypeError, OSError) as exc:
        parser.error(str(exc))
    print('Verified three original Skill 25 guided launcher variants')


if __name__ == '__main__':
    main()
