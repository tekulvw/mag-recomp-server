#!/usr/bin/env python3
"""Project original rifle underbarrel launcher equipment and authored ammo."""
import argparse
from pathlib import Path
import runpy

HERE = Path(__file__).resolve().parent
BASE = runpy.run_path(str(HERE / 'project-retail-infantry-rockets.py'))
SOURCE, ITEMS, ROCKETS = (BASE[name] for name in ('SOURCE', 'ITEMS', 'ROCKETS'))
require, sha, encode, parse, number = (BASE[name] for name in ('require', 'sha', 'encode', 'parse', 'number'))
DAMAGE_CHANNELS = ('character', 'characterAPierce', 'characterARedux',
                   'vehicle', 'vehicleAPierce', 'vehicleARedux',
                   'objective', 'objectiveAPierce', 'objectiveARedux', 'mine')
AMMO_STRATEGIES = {
    'propulsion_strategy': 'kWepPropulsionStrategyThrown',
    'detonation_strategy': 'kWepDetonationStrategyImpact',
    'explosion_strategy': 'kWepExplosionStrategyDebris',
    'collisionType': 'kWepProjCollisionShapeCapsule',
}
AUTHORED_SCALARS = (
    'launch_velocity', 'm_fArmedTime', 'm_fLifetimeMax', 'detonation_timer', 'radius',
    'mass', 'friction', 'restitution', 'linearDamping', 'linearDampingOnGround',
    'angularDamping', 'angularDampingOnGround', 'fBounceDampingDefault',
    'fBounceDampingCharacter', 'm_fBounceToExplode', 'm_fImpactDamage',
    'full_damage_radius', 'half_damage_radius', 'MaterialPenetration',
)


def project_weapon(host, attachment, weapon):
    require(host['category'] == 'kWepCategoryAssaultRifle'
            and attachment['attachment_type'] == 'kAttachTypeLauncher'
            and attachment['character_attachment_type'] == 'kCharAttachTypePrimary'
            and attachment['id'] in {row['WeaponAttachment']['name']
                                     for row in host['attachment_list'].values()}
            and weapon['id'] == attachment['weapon_name'] != host['id']
            and weapon['category'] == 'kWepCategoryGrenadeLauncher'
            and weapon['ammo_name'] != host['ammo_name'],
            'expected compatible launcher attachment with separate WeaponData')
    size, count = weapon['magazine_capacity'], weapon['initial_magazine_count']
    require(weapon['infinite_ammo'] is False and type(size) is int and type(count) is int
            and size > 0 and count > 0 and size * count <= 255,
            'expected finite launcher ammunition')
    mode = weapon['fire_mode']
    return {'magazine_capacity': size, 'initial_magazine_count': count,
            'refire_seconds': number(mode['refire_time'], 'refire_time', 0.001, 60),
            'reload_seconds': number(mode['reload_time'], 'reload_time', 0.001, 120)}


def project_damage(damage):
    require(set(damage) == set(DAMAGE_CHANNELS), 'unexpected launcher damage channels')
    return {channel: number(damage[channel], channel, 0, 100_000) for channel in DAMAGE_CHANNELS}


def project_ammo(ammo, token):
    require(all(ammo[field] == expected for field, expected in AMMO_STRATEGIES.items()),
            'unsupported original launcher strategy')
    spine = ammo['capsuleHeight']
    require(isinstance(spine, list) and len(spine) == 3, 'invalid capsule vector')
    fields = {key: number(ammo[key], key, 0, 100_000) for key in AUTHORED_SCALARS}
    require(fields['launch_velocity'] > 0 and fields['radius'] > 0 and fields['mass'] > 0
            and fields['m_fLifetimeMax'] > fields['m_fArmedTime']
            and fields['full_damage_radius'] >= fields['half_damage_radius'] > 0,
            'invalid authored projectile bounds')
    require(type(ammo['destroy_objective']) is bool, 'invalid objective option')
    return {'name': ammo['id'], 'token': token, 'authored': {
        **AMMO_STRATEGIES, **fields,
        'capsuleHeight': [number(value, 'capsuleHeight', -10, 10) for value in spine],
        'damage': project_damage(ammo['damage']),
        'destroy_objective': ammo['destroy_objective'],
    }}


def native_witness(elf):
    require(sha(elf.raw) == SOURCE['RETAIL_ELF_SHA256'], 'wrong original retail ELF')
    for site, value in {
        0x49C4CC: 0x93C10074, 0x1B3FAD8: 0x016296E0,
        0x62EC34: 0x38800011, 0x62EC48: 0x38C00011,
        0x7678AC: 0x38800011, 0x7678D0: 0x7F36CB78,
        0x7676F4: 0x9AC10160, 0x453FCC: 0x38800210,
    }.items():
        require(elf.word(site) == value, f'original launcher producer differs at {site:#x}')
    for site, name in ((0x16296E0, b'kAttachTypeLauncher'), (0x1637EF8, b'kItemSlotPrimaryUnderbarrel')):
        require(elf.read(site, len(name) + 1)[0] == name + b'\0', 'original launcher role differs')
    spans = {
        'launcher_role': (0x49C488, 0x49C4D4),
        'bind_slot_17': (0x62EC18, 0x62EC50),
        'select_slot_17': (0x76787C, 0x7678D8),
        'request_producer': (0x7676D8, 0x7677BC),
        'request_constructor': (0x453FCC, 0x45401C),
    }
    return {name: {'start': start, 'end_exclusive': end,
                   'sha256': sha(elf.read(start, end - start)[0])}
            for name, (start, end) in spans.items()}


def upgraded_host(namespace, original, grant, weapons):
    require(grant['Available'] is True, 'original rifle unlock unavailable')
    names = {entry['element'] for entry in grant['Equipment'].values()}
    matches = [(ordinal, row['id']) for ordinal, row in original.items()
               if row.get('item_type') == 'kWeapon' and row.get('id') in names
               and weapons.get(row['id'], {}).get('category') == 'kWepCategoryAssaultRifle']
    require(len(matches) == 1, 'expected one original rifle grant per faction')
    ordinal, name = matches[0]
    return namespace + ':' + ordinal.removeprefix('ItemListData'), name


def inventory_bit(inventory, purchases, faction, item, ref, name):
    row = inventory[item]
    bit = purchases['network_item_id_to_available_item_bit'][str(item)]
    require(row['name'] == name and row['authored_ref'] == ref
            and row['factions'] == [faction] and row['available_bit'] == bit
            and bit == (item & 1023) and bit < 768
            and purchases['equipment_token_item_ids'][name] == [bit],
            'original equipment unlock binding differs')
    return bit


def project(catalog_raw, bindings_raw, bootstrap_raw, purchases_raw, armory_raw, member, native,
            *, include_tier2_hosts=False, include_all_unlocked_hosts=False):
    require(not (include_tier2_hosts and include_all_unlocked_hosts), 'choose one host selection')
    host_skill_keys = ('MagCharacterSkill1',) if include_tier2_hosts else ()
    if include_all_unlocked_hosts:
        host_skill_keys = ('MagCharacterSkill1', 'MagCharacterSkill26')
    require(sha(bootstrap_raw) == SOURCE['COMBAT']['BOOTSTRAP_SHA256'], 'unreviewed retail bootstrap')
    catalog, ids, members = SOURCE['require_item_binding'](catalog_raw, bindings_raw, member)
    bootstrap, purchases, armory = map(parse, (bootstrap_raw, purchases_raw, armory_raw))
    BASE['validate_bootstrap'](bootstrap, sha(catalog_raw), parse(bindings_raw)['snapshot_sha256'])
    pins = {'items': sha(catalog_raw), 'item-bindings': sha(bindings_raw),
            'all-factions-bootstrap-loadouts': sha(bootstrap_raw), 'skill-purchases': sha(purchases_raw)}
    require(all(armory['source_sha256'][f'gameplay/data/retail-{name}.json'] == value
                for name, value in pins.items()), 'retail Armory source differs')
    stock = {row['faction']: row['loadouts'][0] for row in bootstrap['factions']}
    require(len(bootstrap['factions']) == 3 and set(stock) == {0, 1, 2}, 'expected three stock factions')
    source_lists = BASE['authored_table'](member, 'item_list.zpr', 'ItemList')['factionItemLists']
    skills_file, skill_key = 'character_skills.zpr', 'MagCharacterSkill42'
    skills = BASE['authored_table'](member, skills_file, 'MagCharacterSkillTable')
    skill = skills['Skills'][skill_key]['MagCharacterSkill']
    require(purchases['schema_version'] == 2 and purchases['application_id'] == 20231
            and skill == purchases['table']['Skills'][skill_key]['MagCharacterSkill'],
            'original launcher skill differs')
    host_skills = {}
    for host_skill_key in host_skill_keys:
        host_skill = skills['Skills'][host_skill_key]['MagCharacterSkill']
        require(host_skill == purchases['table']['Skills'][host_skill_key]['MagCharacterSkill'],
                f'original rifle skill differs for {host_skill_key}')
        host_skills[host_skill_key] = host_skill
    members[BASE['SCRIPT_ROOT'] + skills_file] = sha(member(BASE['SCRIPT_ROOT'] + skills_file))
    tables = {
        group: BASE['indexed_definitions'](BASE['authored_table'](member, file, kind + 'Table'), kind)
        for file, (group, kind) in ITEMS['GROUPS'].items()
        if group in ('weapons', 'attachments', 'projectile_ammo', 'hitscan_ammo')
    }
    def definition(group, name):
        original = tables[group][name]
        require(original == catalog['definitions'][group][name]['parameters'],
                f'original definition differs for {group}/{name}')
        return original

    refs = {wire: ref for ref, wire in ids.items()}
    inventory = {row['wire_id']: row for row in armory['items']}
    variants, witnesses, ammo_names = [], [], set()
    factions = ('Green', 'Black', 'Red')
    roles = [(host_skill_key, faction, color) for host_skill_key in (None, *host_skill_keys)
             for faction, color in enumerate(factions)]
    for host_skill_key, faction, color in roles:
        namespace = f'FactionItemList{faction + 1}'
        original = source_lists[namespace]['items']
        if host_skill_key is not None:
            grant = host_skills[host_skill_key][color]
            host_ref, host_name = upgraded_host(namespace, original, grant, tables['weapons'])
            host_id = ids[host_ref]
            host_bit = inventory_bit(inventory, purchases, faction, host_id, host_ref, host_name)
        else:
            host_id = stock[faction]['items'][0]
            host_ref = refs[host_id]
            require(host_ref.startswith(namespace + ':') and stock[faction]['items'][17] is None,
                    'unexpected stock host binding')
            host_row = original['ItemListData' + host_ref.split(':')[1]]
            require(host_row['item_type'] == 'kWeapon', 'wrong stock item role')
            host_name = host_row['id']
        host = definition('weapons', host_name)
        require(host['ammo_name'] in tables['hitscan_ammo'], 'rifle must retain hitscan')
        candidates = [entry for entry in host['attachment_list'].values()
                      if tables['attachments'][entry['WeaponAttachment']['name']]['attachment_type']
                      == 'kAttachTypeLauncher']
        require(len(candidates) == 1, 'expected one compatible launcher')
        name = candidates[0]['WeaponAttachment']['name']
        attachment = definition('attachments', name)
        weapon = definition('weapons', attachment['weapon_name'])
        matches = [ordinal for ordinal, row in original.items()
                   if row == {'id': name, 'item_type': 'kAttachmentItem'}]
        require(len(matches) == 1, 'missing or ambiguous original launcher inventory row')
        ref = namespace + ':' + matches[0].removeprefix('ItemListData')
        item = ids[ref]
        bit = inventory_bit(inventory, purchases, faction, item, ref, name)
        require(skill[color]['Available'] is True
                and name in {entry['element'] for entry in skill[color]['Equipment'].values()},
                'original launcher unlock binding differs')
        require(all(host_id != prior['host_item_id'] and item != prior['attachment_item_id']
                    for prior in variants[faction::len(factions)]),
                'rifle and launcher must each be distinct within the faction')
        variants.append({'faction': faction, 'host_item_id': host_id, 'attachment_item_id': item,
                         **project_weapon(host, attachment, weapon)})
        witness = {'host_ref': host_ref, 'attachment_ref': ref, 'available_bit': bit,
                   'host_definition_sha256': sha(encode(host)),
                   'attachment_definition_sha256': sha(encode(attachment)),
                   'launcher_definition_sha256': sha(encode(weapon))}
        if host_skill_key is not None:
            witness.update(host_skill=host_skill_key, host_available_bit=host_bit)
        witnesses.append(witness)
        ammo_names.add(weapon['ammo_name'])

    require(len(ammo_names) == 1, 'expected all launchers to share original ammo')
    name = next(iter(ammo_names))
    ammo = definition('projectile_ammo', name)
    tokens, aliases = ROCKETS['project_tokens'](member(ROCKETS['TOKEN_OVERRIDE']), [name])
    require(tokens[name] == catalog['definitions']['projectile_ammo'][name]['native_token_u32'],
            'original launcher ammo token differs')
    version = 1 + len(host_skill_keys)
    rules = {
        'schema': f'mag_retail_underbarrel_launchers_v{version}', 'application_id': 20231, 'attachment_slot': 17,
        'source': {'retail_elf_sha256': SOURCE['RETAIL_ELF_SHA256'],
                   'retail_archive_sha256': SOURCE['GAME_ARCHIVE_SHA256'],
                   'input_sha256': {**pins, 'armory': sha(armory_raw)},
                   'native_proof_sha256': sha(encode(native))},
        'variants': variants, 'ammo': project_ammo(ammo, tokens[name]),
    }
    proof = {'format': f'mag_retail_underbarrel_launcher_proof_v{version}', 'rules_sha256': sha(encode(rules)),
             'native_spans': native, 'source_members_sha256': members, 'token_override': aliases,
             'skill': skill_key, 'variants': witnesses, 'ammo_definition_sha256': sha(encode(ammo))}
    return rules, proof


# --- retail 2.12 --------------------------------------------------------------------------------
# 2.12 reorganised the skill table (skills are modifiers now); launcher attachments and their rifles
# are bought from the 2.12 Supply Depot. Stock hosts are the class default kits' Primary rifles;
# `--hosts depot` adds every Depot assault rifle whose only launcher attachment is in the same Depot.
UNDERBARREL_KINDS = {'bind_slot': 'simm', 'bind_slot_b': 'simm', 'select_slot': 'simm', 'request_size': 'simm',
                     **{name: 'code' for name in ('role_reflection', 'bind_function', 'request_constructor',
                                                  'client_launch')}}
LAUNCHER_ROLE, LAUNCHER_SLOT = 'kAttachTypeLauncher', 'kItemSlotPrimaryUnderbarrel'
MAX_VARIANTS_PER_FACTION = 4  # gameplay/src/underbarrel_launchers.rs (schemas _v1.._v4)


def native_v212(witnesses_raw, engine_raw):
    nm = SOURCE['native_matcher']
    image = nm.Image(engine_raw)
    section = SOURCE['native_values'](witnesses_raw, engine_raw, 'rocket_underbarrel', UNDERBARREL_KINDS, image)
    values = section['values']
    slots = {values[name] for name in ('bind_slot', 'bind_slot_b', 'select_slot')}
    require(len(slots) == 1, '2.12 underbarrel slot places disagree')
    role = values['role_reflection']
    bounds = (int(role['start'], 16), int(role['end_exclusive'], 16))
    roles = SOURCE['named_loads'](image, LAUNCHER_ROLE, bounds)
    require(len(roles) == 1, f'expected one {LAUNCHER_ROLE} role in the matched 2.12 attachment reflection')
    names = SOURCE['named_loads'](image, LAUNCHER_SLOT)
    require(names, f'the 2.12 engine names no {LAUNCHER_SLOT} slot')
    return {'retail_elf_sha256': section['retail_elf_sha256'],
            'native_witnesses_sha256': section['native_witnesses_sha256'],
            'attachment_slot': next(iter(slots)), 'request_size': values['request_size'],
            'launcher_role': {'name': LAUNCHER_ROLE, 'name_load': nm.hexa(roles[0][0])},
            'slot_name': {'name': LAUNCHER_SLOT, 'name_loads': [nm.hexa(a) for a, _ in names]},
            'values': values, 'places': section['places']}


def depot_rows(depot_raw, armory):
    """faction -> name -> Depot row, each Depot wire ID and ownership bit checked against the Armory."""
    depot = parse(depot_raw)
    SOURCE['refuse_v1'](depot_raw, '2.12 Supply Depot')
    require(depot.get('schema_version') == 1 and depot.get('application_id') == 20231
            and depot.get('engine_sha256') == SOURCE['V212_ENGINE_SHA256']
            and depot.get('source_sha256') == armory.get('source_sha256'),
            'Depot is not the 2.12 Supply Depot of this Armory')
    owned = {row['wire_id']: row for row in armory['items']}
    result = {}
    for faction in depot['factions']:
        rows = result.setdefault(faction['faction'], {})
        for row in faction['items']:
            if row.get('wire_id') is None:
                continue
            require(row['wire_id'] in owned and owned[row['wire_id']]['available_bit'] == row['available_bit']
                    and row['name'] not in rows, f"Depot row differs from the Armory: {row['name']}")
            rows[row['name']] = row
    require(set(result) == {0, 1, 2}, 'Depot has no three factions')
    return result


def project_v212(catalog_raw, armory_raw, depot_raw, game_raw, engine_raw, witnesses_raw, hosts='stock', native=None):
    V212 = SOURCE['V212']
    SOURCE['source_sets'].check(V212, 'game_archive', game_raw)
    game = SOURCE['NATIVE']['Psarc'](game_raw)

    def member(name):
        return SOURCE['archive_member'](game, name)

    catalog, ids, members = SOURCE['require_armory_binding'](catalog_raw, armory_raw, member)
    armory = parse(armory_raw)
    depot = depot_rows(depot_raw, armory)
    native = native or native_v212(witnesses_raw, engine_raw)
    require(native['retail_elf_sha256'] == SOURCE['V212_ENGINE_SHA256'], 'different 2.12 engine')
    tables = {
        group: BASE['indexed_definitions'](BASE['authored_table'](member, file, kind + 'Table'), kind)
        for file, (group, kind) in ITEMS['GROUPS'].items()
        if group in ('weapons', 'attachments', 'projectile_ammo', 'hitscan_ammo')
    }
    attachment_member = BASE['SCRIPT_ROOT'] + 'attachments.lua'
    members[attachment_member] = sha(member(attachment_member))

    def definition(group, name):
        original = tables[group][name]
        require(original == catalog['definitions'][group][name]['parameters'],
                f'2.12 definition differs for {group}/{name}')
        return original

    def launcher_of(host_name):
        host = definition('weapons', host_name)
        found = [entry['WeaponAttachment']['name'] for entry in host['attachment_list'].values()
                 if tables['attachments'][entry['WeaponAttachment']['name']]['attachment_type'] == 'kAttachTypeLauncher']
        return host, found

    source_lists = BASE['authored_table'](member, 'item_list.zpr', 'ItemList')['factionItemLists']
    refs = {wire: ref for ref, wire in ids.items()}
    kits = SOURCE['COMBAT']['default_kits'](armory)
    selected = {faction: [] for faction in range(3)}
    for faction, items in kits:
        if items[0] is None or items[SOURCE['COMBAT']['KIT_SLOTS'].index('PrimaryUnderBarrel')] is not None:
            continue
        name = catalog['items'][refs[items[0]]]['name']
        if tables['weapons'].get(name, {}).get('category') == 'kWepCategoryAssaultRifle' and len(launcher_of(name)[1]) == 1:
            selected[faction].append(('stock', items[0], name))
    require(all(len(rows) == 1 for rows in selected.values()), 'expected one 2.12 stock launcher rifle per faction')
    if hosts == 'depot':
        for faction, rows in depot.items():
            for name, row in sorted(rows.items(), key=lambda pair: (pair[1]['order'], pair[0])):
                weapon = tables['weapons'].get(name)
                if (weapon is None or weapon.get('category') != 'kWepCategoryAssaultRifle'
                        or row['wire_id'] == selected[faction][0][1]):
                    continue
                launchers = launcher_of(name)[1]
                if len(launchers) == 1 and launchers[0] in rows:
                    selected[faction].append(('depot', row['wire_id'], name))
        counts = {len(rows) for rows in selected.values()}
        require(len(counts) == 1 and next(iter(counts)) <= MAX_VARIANTS_PER_FACTION,
                f'2.12 Depot launcher hosts per faction {sorted(len(r) for r in selected.values())} exceed the '
                f'runtime limit of {MAX_VARIANTS_PER_FACTION}')
    factions = ('Green', 'Black', 'Red')
    variants, witnesses, ammo_names = [], [], set()
    for rank in range(len(selected[0])):
        for faction in range(3):
            role, host_id, host_name = selected[faction][rank]
            namespace = f'FactionItemList{faction + 1}'
            host_ref = refs[host_id]
            require(host_ref.startswith(namespace + ':'), 'host rifle is not the faction\'s')
            host, launchers = launcher_of(host_name)
            require(host['ammo_name'] in tables['hitscan_ammo'] and len(launchers) == 1,
                    'expected one launcher attachment on a hitscan rifle')
            name = launchers[0]
            attachment = definition('attachments', name)
            weapon = definition('weapons', attachment['weapon_name'])
            matches = [ordinal for ordinal, row in source_lists[namespace]['items'].items()
                       if row == {'id': name, 'item_type': 'kAttachmentItem'}]
            require(len(matches) == 1, 'missing or ambiguous 2.12 launcher inventory row')
            ref = namespace + ':' + matches[0].removeprefix('ItemListData')
            item = ids[ref]
            purchase = depot[faction].get(name)
            require(purchase is not None and purchase['wire_id'] == item, f'2.12 Depot does not sell {name}')
            require(all(host_id != prior['host_item_id'] and item != prior['attachment_item_id']
                        for prior in variants[faction::3]), 'rifle and launcher must each be distinct within the faction')
            variants.append({'faction': faction, 'host_item_id': host_id, 'attachment_item_id': item,
                             **project_weapon(host, attachment, weapon)})
            gate = {key: purchase[key] for key in ('level', 'price', 'available_bit')}
            witnesses.append({'role': role, 'color': factions[faction], 'host_ref': host_ref, 'attachment_ref': ref,
                              'attachment_depot': gate,
                              'host_depot': {key: depot[faction][host_name][key] for key in ('level', 'price', 'available_bit')}
                              if host_name in depot[faction] else None,
                              'host_definition_sha256': sha(encode(host)),
                              'attachment_definition_sha256': sha(encode(attachment)),
                              'launcher_definition_sha256': sha(encode(weapon))})
            ammo_names.add(weapon['ammo_name'])
    require(len(ammo_names) == 1, 'expected all 2.12 launchers to share one ammo')
    name = next(iter(ammo_names))
    ammo = definition('projectile_ammo', name)
    token_raw = member(ROCKETS['TOKEN_OVERRIDE'])
    tokens, aliases = ROCKETS['project_tokens'](token_raw, [name])
    members[ROCKETS['TOKEN_OVERRIDE']] = sha(token_raw)
    require(tokens[name] == catalog['definitions']['projectile_ammo'][name]['native_token_u32'],
            '2.12 launcher ammo token differs')
    armory_sha = sha(armory_raw)
    version = len(selected[0])
    rules = {
        'schema': f'mag_retail_underbarrel_launchers_v{version}', 'application_id': 20231,
        'attachment_slot': native['attachment_slot'],
        'source': {'retail_elf_sha256': native['retail_elf_sha256'],
                   'retail_archive_sha256': SOURCE['V212_GAME_ARCHIVE_SHA256'],
                   # 2.12: the Armory binds wire IDs and holds the default kits; the Depot sells the launchers.
                   'input_sha256': {'items': sha(catalog_raw), 'item-bindings': armory_sha,
                                    'all-factions-bootstrap-loadouts': armory_sha,
                                    'skill-purchases': sha(depot_raw), 'armory': armory_sha},
                   'native_proof_sha256': sha(encode(native))},
        'variants': variants, 'ammo': project_ammo(ammo, tokens[name]),
    }
    proof = {'format': f'mag_retail_v212_underbarrel_launcher_proof_v{version}', 'source_set': V212,
             'rules_sha256': sha(encode(rules)), 'hosts': hosts, 'native': native,
             'source_members_sha256': members, 'token_override': aliases, 'depot_sha256': sha(depot_raw),
             'selection': 'stock: each faction\'s class default kit Primary assault rifle with one launcher '
                          'attachment and an empty underbarrel; depot: also every 2.12 Depot assault rifle whose '
                          'only launcher attachment the same Depot sells',
             'variants': witnesses, 'ammo_definition_sha256': sha(encode(ammo))}
    SOURCE['refuse_v1'](encode(proof), '2.12 underbarrel launcher proof')
    return rules, proof


V212_INPUTS = ('item-catalog', 'armory', 'depot', 'game-archive', 'elf', 'native-witnesses')


def main_v212(parser, args):
    inputs = [getattr(args, name.replace('-', '_')) for name in V212_INPUTS]
    if None in inputs or args.item_bindings or args.bootstrap_loadouts or args.skill_purchases \
            or args.include_tier2_hosts or args.include_all_unlocked_hosts:
        parser.error('retail-v2.12 takes ' + ', '.join('--' + n for n in V212_INPUTS) + ' and --hosts')
    SOURCE['output_paths'](inputs, [args.output, args.proof_output])
    rules, proof = project_v212(*(path.read_bytes() for path in inputs), hosts=args.hosts)
    SOURCE['write_outputs'](inputs, [(args.output, encode(rules)), (args.proof_output, encode(proof))],
                            check=args.check)
    print(f"Verified {len(rules['variants'])} retail 2.12 rifle underbarrel launchers ({args.hosts} hosts)")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    SOURCE['source_sets'].add_argument(parser)
    input_names = ('elf', 'game-archive', 'item-catalog', 'item-bindings',
                   'bootstrap-loadouts', 'skill-purchases', 'armory')
    for name in (*input_names, 'output', 'proof-output', 'depot', 'native-witnesses'):
        parser.add_argument('--' + name, type=Path)
    parser.add_argument('--check', action='store_true')
    parser.add_argument('--hosts', choices=('stock', 'depot'), default='stock', help='retail-v2.12 host selection')
    hosts = parser.add_mutually_exclusive_group()
    hosts.add_argument('--include-tier2-hosts', action='store_true')
    hosts.add_argument('--include-all-unlocked-hosts', action='store_true')
    args = parser.parse_args()
    if args.output is None or args.proof_output is None:
        parser.error('--output and --proof-output are required')
    if args.source_set == SOURCE['V212']:
        try:
            return main_v212(parser, args)
        except (KeyError, ValueError, TypeError, OSError) as exc:
            parser.exit(1, f'{parser.prog}: {exc}\n')
    if args.depot or args.native_witnesses or args.hosts != 'stock' or None in (
            getattr(args, name.replace('-', '_')) for name in input_names):
        parser.error('retail-v1.0 takes --' + ', --'.join(input_names))
    inputs = [getattr(args, name.replace('-', '_')) for name in input_names]
    try:
        SOURCE['output_paths'](inputs, [args.output, args.proof_output])
        elf = SOURCE['NATIVE']['Elf'](args.elf, 'retail')
        raw = args.game_archive.read_bytes()
        require(sha(raw) == SOURCE['GAME_ARCHIVE_SHA256'], 'wrong original retail game archive')
        game = SOURCE['NATIVE']['Psarc'](raw)
        rules, proof = project(*(path.read_bytes() for path in inputs[2:]),
                               lambda name: SOURCE['archive_member'](game, name), native_witness(elf),
                               include_tier2_hosts=args.include_tier2_hosts,
                               include_all_unlocked_hosts=args.include_all_unlocked_hosts)
        SOURCE['write_outputs'](inputs, [(args.output, encode(rules)), (args.proof_output, encode(proof))],
                                check=args.check)
    except (KeyError, ValueError, TypeError, OSError) as exc:
        parser.error(str(exc))
    if args.include_all_unlocked_hosts:
        print('Verified nine original stock and unlocked rifle underbarrel launchers')
    elif args.include_tier2_hosts:
        print('Verified six original stock and tier-two rifle underbarrel launchers')
    else:
        print('Verified three original stock rifle underbarrel launchers')


if __name__ == '__main__':
    main()
