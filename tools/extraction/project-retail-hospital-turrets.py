#!/usr/bin/env python3
"""Project source-qualified retail hospital turret rules offline.

The default mode binds Domination's six profiles to the three faction
emplacement variants. ``--mode acquisition`` binds the same three variants,
read directly from the original archives, to the six Acquisition profiles
whose field hospitals were projected by
``project-retail-domination-hospitals.py --mode acquisition``.
"""
import argparse
from pathlib import Path
import re
import runpy
import sys
import zlib


HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE))
import native_matcher  # noqa: E402
import source_sets  # noqa: E402
COMBAT = runpy.run_path(str(HERE / 'project-retail-combat.py'))
MAP = runpy.run_path(str(HERE / 'retail_map_helpers.py'))
NATIVE = runpy.run_path(str(HERE / 'extract-retail-falling-damage.py'))
sha, encode, parse, require = (COMBAT[name] for name in ('sha', 'encode', 'parse', 'check'))
RETAIL_ELF_SHA256 = NATIVE['SOURCES']['retail']
GAME_ARCHIVE_SHA256 = NATIVE['SOURCES']['archive']
MAIN_ARCHIVE_SHA256 = 'a2e8345cd9f5c650ac22544096ba83e8c9e6f0fffd0ef69eb8791fb265f9baad'
BINDING_REPORT_SHA256 = COMBAT['BINDING_REPORT_SHA256']
BINDING_POSITIONS = 667
FACTIONS = ('Valor', 'Raven', 'SVER')
SQUADS = ('Alpha', 'Bravo', 'Charlie', 'Delta')
SCRIPT_ROOT = '/run/mag/ps3/scripts/'
POSE_SCOPE = 'retail_root0_identity_fallback'
PASSENGER_SCOPE = 'retail_unresolved_passenger_node_zero_local_pose'
ALLOCATION_SCOPE = 'successful_production_fresh_level_load'

# 2.12 identities. Every 2.12 input is checked against the retail-v2.12 source set; the 2.12
# hospital, hulk and vehicle models are content-patch members, so they come from `main_archive`
# (the disc main archive with the patches over it), never from the disc main archive alone.
V212 = source_sets.V212
V212_ENGINE_SHA256 = source_sets.identity(V212, 'engine')
V212_GAME_ARCHIVE_SHA256 = source_sets.identity(V212, 'game_archive')
V212_MAIN_ARCHIVE_SHA256 = source_sets.identity(V212, 'main_archive')
V212_ITEMS_SHA256 = source_sets.identity(V212, 'items')
V212_EMPLACEMENT_FAMILY = 14  # the 2.12 client's emplacement/hospital entity family (v1.0: 13)
ARMORY_PROFILES = COMBAT['ARMORY_PROFILES']
# Leading digits of v1.0 native capture and binding evidence a 2.12 document may never name, besides
# every v1.0 source-set role (the v1.0 engine is allowed only as a matcher reference inside native maps
# and witness documents, which these projectors never copy into their outputs).
V1_EVIDENCE_PREFIXES = ('b49c9435', '41c2a44a', '38703201', 'f6d0c674', '966d7baa', 'b6c620d5', '7ef4dd3e',
                        'feb5f988', '81795b79', 'fe65e513', 'b357122a', 'a079de3c', 'bec8db0f', '4deaeb25',
                        '0089f0d6', '232cbc05', '35380d1f', 'bad8cab1')


def name_token(name):
    return zlib.crc32(name.lower().replace('\\', '/').encode('ascii'))


def token(value):
    result = int(value, 16) if isinstance(value, str) and value.startswith('0x') else value
    require(type(result) is int and 0 < result <= 0xffffffff, 'invalid hospital source token')
    return result


def digest(value):
    return isinstance(value, str) and re.fullmatch('[0-9a-f]{64}', value) is not None


def indexed(rows, field):
    result = {row[field]: row for row in rows}
    require(len(result) == len(rows), f'duplicate hospital source {field}')
    return result


def archive_member(archive, name):
    require(archive.names.count(name) == 1, f'missing or ambiguous original member {name}')
    return archive.extract(archive.names.index(name) + 1)


def read_model(body, model_token):
    sys.path.insert(0, str(ROOT / 'tools/collision'))
    from rigid_hierarchy import parse_rigid_resource
    from zrb_records import parse as parse_zrb

    records = [row for row in parse_zrb(body, retail13_compat=True)['records']
               if row['class_token'] == 'a4f4d23c' and row['name_token'] == f'{model_token:08x}']
    require(len(records) == 1, 'expected a unique original hospital render hierarchy')
    return parse_rigid_resource(body, records[0])


def native_witness(elf):
    # The caller's Elf loader already verifies the complete supported PPC64 image.
    def spans(ranges):
        return {name: {'start': hex(a), 'end_exclusive': hex(b),
                       'sha256': sha(elf.read(a, b - a)[0])}
                for name, (a, b) in ranges.items()}

    fallback = elf.word(0x1b45b04 + 0x4e1c)
    require(elf.read(fallback, 12)[0] == b'gunner_seat\0', 'original seat fallback literal differs')
    return {
        'retail_elf_sha256': sha(elf.raw),
        'pose': {'fallback_name': 'gunner_seat', 'fallback_address': hex(fallback),
                 'spans': spans({
                     'seat_lookup_dispatch': (0x701a98, 0x701ad8),
                     'seat_fallback_construction': (0x701300, 0x70137c),
                     'seat_world_transform': (0x6c9f5c, 0x6ca0bc),
                     'hulk_activate_heading': (0x88d3ac, 0x88d4b4),
                     'hulk_refresh_heading': (0x88d7a0, 0x88d828),
                 })},
        'wire': {'spans': spans({
            'family13_client_registration': (0x71e08, 0x71e38),
            'vehicle_field_registration': (0x445e9c, 0x446478),
            'overheat_field_registration': (0x446a38, 0x446b00),
            'angle_markup_widths': (0x43fc18, 0x43fd88),
            'three_slot_inventory_initialization': (0x87c2a0, 0x87c300),
            'inventory_item_width': (0x4574c4, 0x457604),
            'primary_and_secondary_version_gates': (0x6dbeb8, 0x6dc088),
            'hit_gear_and_mode': (0x76acc0, 0x76ad34),
            'mounted_hit_kit': (0x7c7c14, 0x7c7ef0),
        })},
    }


def require_item_binding(catalog_raw, binding_raw, read_game):
    require(sha(binding_raw) == BINDING_REPORT_SHA256, 'unreviewed retail item binding')
    catalog, report = map(parse, (catalog_raw, binding_raw))
    binding = report['binding_configuration']
    catalog_hash = sha(catalog_raw)
    require(catalog['schema_version'] == 2 and catalog['application_id'] == 20231
            and catalog['build']['source_archive_sha256'] == GAME_ARCHIVE_SHA256
            and report.get('catalog_sha256') == catalog_hash
            and binding.get('source_catalog_sha256') == catalog_hash,
            'different retail item catalog')
    ids = binding['by_authored_ref']
    require(report['validated'] is True and report['positions_compared'] == BINDING_POSITIONS
            and report['mismatch_count'] == 0 and report['mismatches'] == []
            and binding['application_id'] == 20231
            and binding['original_retail_elf_sha256'] == RETAIL_ELF_SHA256
            and len(ids) == BINDING_POSITIONS and ids.keys() == catalog['items'].keys()
            and all(type(wire_id) is int and 0 <= wire_id < 4096 for wire_id in ids.values())
            and len(set(ids.values())) == len(ids), 'invalid retail item binding')
    members = {}
    for filename in ('item_list.zpr', 'weapons.lua', 'hitscanammo.lua', 'projectileammo.lua'):
        member = SCRIPT_ROOT + filename
        members[member] = sha(read_game(member))
        require(members[member] == catalog['sources'][filename]['sha256'],
                f'original item catalog source member differs for {filename}')
    return catalog, ids, members


def refuse_v1(raw, what):
    """Refuse a 2.12 input that names a v1.0 source-set identity or v1.0 capture evidence."""
    text = raw.decode('utf-8', 'replace') if isinstance(raw, (bytes, bytearray)) else str(raw)
    v1 = {row['sha256'] for row in source_sets.get(source_sets.V1)['roles'].values()}
    found = sorted({value for value in re.findall('[0-9a-f]{64}', text)
                    if value in v1 or value.startswith(V1_EVIDENCE_PREFIXES)})
    require(not found, f'{what} names v1.0 evidence {found[0][:8] if found else ""}')


def open_v212_archives(game_raw, main_raw):
    """The 2.12 script overlay and global-resources overlay, each checked against the source set."""
    source_sets.check(V212, 'game_archive', game_raw)
    source_sets.check(V212, 'main_archive', main_raw)
    game, main_archive = map(NATIVE['Psarc'], (game_raw, main_raw))
    return (lambda name: archive_member(game, name), lambda name: archive_member(main_archive, name),
            main_archive)


def require_armory_binding(catalog_raw, armory_raw, read_game):
    """2.12 counterpart of `require_item_binding`: wire IDs from the 2.12 Armory.

    The catalog must be the 2.12 source set's `items`, extracted from its `game_archive`; the
    Armory must be bound to the 2.12 engine. Returns (catalog, authored ref -> wire ID, members).
    """
    source_sets.check(V212, 'items', catalog_raw)
    catalog, armory = map(parse, (catalog_raw, armory_raw))
    require(catalog['schema_version'] == 2 and catalog['application_id'] == 20231
            and catalog['build']['source_archive_sha256'] == V212_GAME_ARCHIVE_SHA256,
            'item catalog is not extracted from the 2.12 game archive')
    require(armory.get('schema_version') == 1 and armory.get('application_id') == 20231
            and armory.get('profile') in ARMORY_PROFILES and armory.get('engine_sha256') == V212_ENGINE_SHA256,
            'Armory is not the 2.12 Armory')
    refuse_v1(armory_raw, '2.12 Armory')
    ids = COMBAT['armory_binding'](catalog, armory)
    members = {}
    for filename in ('item_list.zpr', 'weapons.lua', 'hitscanammo.lua', 'projectileammo.lua'):
        member = SCRIPT_ROOT + filename
        members[member] = sha(read_game(member))
        require(members[member] == catalog['sources'][filename]['sha256'],
                f'2.12 item catalog source member differs for {filename}')
    return catalog, ids, members


def native_values(witnesses_raw, engine_raw, section, kinds, image=None):
    """One complete section of the 2.12 native witnesses, every value re-read from the 2.12 engine.

    `kinds` maps each field to its matcher kind (`simm`, `uimm`, `toc_f32`, `tocptr_cstring`, ...) or
    to `code` for a code witness (a matched function: its 2.12 bounds and code hashes). A section
    without a confident 2.12 counterpart for every field is refused; nothing is filled from v1.0.
    """
    engine = source_sets.check(V212, 'engine', engine_raw)
    document = parse(witnesses_raw)
    require(document.get('source_set') == V212, 'native witnesses are not for ' + V212)
    row = native_matcher.witness_section(document, engine, section)
    require(set(row['values']) == set(kinds), f'native witness section {section} has different fields')
    image = image or native_matcher.Image(engine_raw)
    for field, kind in kinds.items():
        place, value = row['places'][field], row['values'][field]
        if kind == 'code':
            start, end = int(value['start'], 16), int(value['end_exclusive'], 16)
            masked = sha(b''.join(native_matcher.struct.pack('>I', native_matcher.mask_relocations(word))
                                  for word in image.words(start, end)))
            require(image.function(start) == (start, end) and masked == value['masked_sha256']
                    and sha(image.read(start, end - start)) == value['sha256'],
                    f'native code witness differs in the 2.12 engine: {section}.{field}')
            continue
        if kind == 'virtual_const':  # a class's vtable slot constant (run-time type name)
            actual, vtable, slot = native_matcher.virtual_const(image, place['rtti_class'], place['displacement'])
            require(native_matcher.hexa(vtable) == place['v212_vtable']
                    and native_matcher.hexa(slot) == place['v212_slot_function'],
                    f'native witness place differs in the 2.12 engine: {section}.{field}')
        elif 'v212_instruction' in place:
            actual, target = native_matcher.Matcher.value(image, int(place['v212_instruction'], 16), kind, {})
            require(target is None or native_matcher.hexa(target) == place.get('v212_address'),
                    f'native witness place differs in the 2.12 engine: {section}.{field}')
        else:  # a data place several instructions agree on
            actual = native_matcher.data_value(image, int(place['v212_address'], 16), kind)
        require(actual == value, f'native witness disagrees with the 2.12 engine: {section}.{field}')
    return {'section': section, 'retail_elf_sha256': engine, 'native_witnesses_sha256': sha(witnesses_raw),
            'native_map_sha256': document.get('native_map_sha256'), 'values': row['values'],
            'places': row['places']}


# 2.12 native witness sections (tools/extraction/native-targets/v212-wave3-hosp.json).
POSE_KINDS = {'gunner_seat_name': 'tocptr_cstring', 'seat_lookup_and_fallback': 'code',
              'seat_world_transform': 'code', 'hulk_refresh_heading': 'code'}
WIRE_KINDS = {name: 'code' for name in ('client_pool_registration', 'inventory_item_width',
                                        'primary_and_secondary_version_gates', 'hit_gear_and_mode', 'mounted_hit_kit')}
# v1.0 places whose 2.12 counterpart the matcher found only with low confidence (or not at all):
# their code is not witnessed for 2.12 and nothing they established is claimed for 2.12.
POSE_UNMAPPED = ('hulk_activate_heading',)
WIRE_UNMAPPED = ('vehicle_field_registration', 'angle_markup_widths', 'three_slot_inventory_initialization')
# The runtime's hospital turret replication layout (gameplay/src/hospital_turret_wire.rs). The 2.12
# engine values re-read here must agree with it; the remaining layout facts were not re-derived
# from the 2.12 engine and are listed as such in the 2.12 wire proof.
RUNTIME_ANGLES = {'yaw': {'integer_bits': 3, 'fraction_bits': 7}, 'pitch': {'integer_bits': 1, 'fraction_bits': 8}}
ANGLE_MARKUPS = {'yaw': 'NetVehicle6to6', 'pitch': 'NetVehicle1to1'}
EMPLACEMENT_POOL = 'DefensiveEmplacement'
WIRE_NOT_REDERIVED = (
    'vehicle field count and field numbers (yaw 8, pitch 9, definition 10, equipment 11/12, overheat 21), '
    'including which angle markup each turret field uses',
    'owner field widths, angle sign bits, definition/equipment version, id, gear, pool, count and reload widths',
    'initial populated definition version and the primary gear/pool/hit mode')
V212_VARIANTS_FORMAT = 'mag_v212_hospital_turret_variants'


def named_loads(image, name, bounds=None):
    """2.12 instructions loading a TOC cell that names `name` (the cell points at the C string, or at a
    pointer to it), inside `bounds` (a matched function) or anywhere in the engine's text."""
    ranges = [bounds] if bounds else [(start, start + 4 * len(words)) for start, words in image.text_words()]
    found = []
    for start, end in ranges:
        for index, word in enumerate(image.words(start, end)):
            if word >> 26 != 32 or (word >> 16) & 31 != 2:
                continue
            address = start + 4 * index
            cell = image.toc_reference(address)
            if cell is None:
                continue
            for kind in ('tocptr_cstring', 'tocptr2_cstring'):
                try:
                    value = native_matcher.data_value(image, cell, kind)
                except (ValueError, IndexError, native_matcher.struct.error):
                    continue
                if value == name:
                    found.append((address, kind))
                    break
    return found


def load_immediate(word):
    """(register, value) of `li rD, value` (addi rD, 0, value), else None."""
    if word >> 26 == 14 and (word >> 16) & 31 == 0:
        return (word >> 21) & 31, native_matcher.signed16(word & 0xffff)
    return None


def call_arguments(image, address, limit=32):
    """The `li` argument registers set for the second call after a name load (the first call turns
    the name into its key; the second registers it)."""
    values, calls = {}, 0
    for step in range(1, limit):
        word = image.word(address + 4 * step)
        if word & 0xfc000003 == 0x48000001:
            calls += 1
            if calls == 2:
                return values, address + 4 * step
            values = {}
            continue
        loaded = load_immediate(word)
        if loaded:
            values[loaded[0]] = loaded[1]
    raise ValueError('no registration call after the named load')


def markup_widths(image, address, limit=48):
    """The words a named markup stores at offsets 20 and 24 of the markup it builds."""
    known, stored = {}, {}
    for step in range(1, limit):
        word = image.word(address + 4 * step)
        loaded = load_immediate(word)
        if loaded:
            known[loaded[0]] = loaded[1]
        elif word >> 26 == 36 and native_matcher.signed16(word & 0xffff) in (20, 24) \
                and (word >> 21) & 31 in known and (word >> 16) & 31 != 1:
            stored.setdefault(native_matcher.signed16(word & 0xffff), known[(word >> 21) & 31])
        if len(stored) == 2:
            return stored[20], stored[24]
    raise ValueError('named markup stores no widths')


def native_pose_v212(witnesses_raw, engine_raw, image=None):
    """The 2.12 seat fallback: the engine's fallback seat name and its code witnesses."""
    pose = native_values(witnesses_raw, engine_raw, 'hosp_turret_pose', POSE_KINDS, image)
    name = pose['values']['gunner_seat_name']
    require(isinstance(name, str) and name.isascii() and name, 'invalid 2.12 seat fallback name')
    return dict(pose, unmapped=list(POSE_UNMAPPED))


def native_wire_v212(witnesses_raw, engine_raw, image=None):
    """The 2.12 emplacement pool (family and capacity) and turret angle widths, read from the engine.

    The pool is the registration named `DefensiveEmplacement` inside the matched 2.12 client pool
    registration (its capacity and family arguments); the angle widths are the stores of the two
    uniquely named angle markups. The v1.0 engine only says which names to look for.
    """
    image = image or native_matcher.Image(engine_raw)
    wire = native_values(witnesses_raw, engine_raw, 'hosp_turret_wire', WIRE_KINDS, image)
    code = wire['values']['client_pool_registration']
    bounds = (int(code['start'], 16), int(code['end_exclusive'], 16))
    sites = named_loads(image, EMPLACEMENT_POOL, bounds)
    require(len(sites) == 1, f'expected one {EMPLACEMENT_POOL} pool registration in the 2.12 engine')
    arguments, call = call_arguments(image, sites[0][0])
    require(5 in arguments and 6 in arguments, '2.12 emplacement pool registration has no capacity/family')
    pool = {'name': EMPLACEMENT_POOL, 'capacity': arguments[5], 'family': arguments[6],
            'name_load': native_matcher.hexa(sites[0][0]), 'call': native_matcher.hexa(call),
            'method': 'named registration inside the matched 2.12 client pool registration'}
    require(pool['family'] == V212_EMPLACEMENT_FAMILY,
            f"2.12 emplacement pool family is {pool['family']}, not {V212_EMPLACEMENT_FAMILY}")
    require(pool['capacity'] == 16, '2.12 emplacement pool capacity differs from 16')
    angles, markups = {}, {}
    for axis, name in ANGLE_MARKUPS.items():
        built = {}
        for address, _ in named_loads(image, name):
            try:
                built[native_matcher.hexa(address)] = markup_widths(image, address)
            except ValueError:
                continue  # a lookup of the markup by name, not its construction
        require(built and len(set(built.values())) == 1,
                f'expected every 2.12 construction of the {name} markup to store the same widths')
        integer, fraction = next(iter(built.values()))
        angles[axis] = {'integer_bits': integer, 'fraction_bits': fraction}
        markups[name] = {'constructions': sorted(built), 'integer_bits': integer, 'fraction_bits': fraction,
                         'method': 'every construction of the named markup in the 2.12 engine'}
    require(angles == RUNTIME_ANGLES, '2.12 turret angle widths differ from the runtime layout')
    return dict(wire, pool=pool, markups=markups, unmapped=list(WIRE_UNMAPPED)), angles


def project_v212_variants(read_game, read_main, decode_model, locate_body, catalog, ids, pose_native):
    """The three 2.12 faction emplacement variants: registry, properties, models and turret weapons.

    Domination hospitals and Acquisition field hospitals are the `DefensiveEmplacement` registry type
    in the 2.12 levels; the IFV emplacement types registered beside it are reported, not projected.
    """
    fallback_name = pose_native['values']['gunner_seat_name']
    parse_zpr = MAP['parse_zpr']
    registry_raw = read_game(MAP['VEHICLES_MEMBER'])
    registry = MAP['vehicle_registry'](parse_zpr(registry_raw.decode()))
    vehicle_type = name_token('DefensiveEmplacement')
    definitions = registry[f'0x{vehicle_type:08x}']['variants']
    others = sorted({row['type'] for row in registry.values() if row['type'] != 'DefensiveEmplacement'
                     and any(v.get('Class') == 'VehicleClass_DefensiveEmplacement' for v in row['variants'])})
    variants, models, equipment, properties_sha = [], [], [], {}
    for faction, name in enumerate(FACTIONS):
        matching = [row for row in definitions if row['faction'] == name and row['ModifierLevel'] == '0']
        require(len(matching) == 1, f'expected one 2.12 hospital registry variant for {name}')
        variant = matching[0]
        filename = variant['PropertiesFileName']
        require(variant['Class'] == 'VehicleClass_DefensiveEmplacement'
                and Path(filename).name == filename and filename.endswith('.zpr'),
                f'invalid 2.12 hospital vehicle properties selector for {name}')
        script = f'vehicle/{filename}'
        member = SCRIPT_ROOT + script
        raw = read_game(member)
        properties_sha[script] = sha(raw)
        properties = parse_zpr(raw.decode())['DefensiveEmplacementProperties']
        seat = properties['Seats']['SeatPropertiesList']['SeatProperties0']['SeatProperties']
        require(seat['SeatType'] == 'TurretOperatorSeat' and seat['TurretIndex'] == '0'
                and seat['occupantIsVisible'] == 'false', f'unqualified 2.12 hospital seat 0 for {name}')
        body_member, body = locate_body(name_token(variant['ModelFileName']))
        pose = model_pose(body, variant, seat, decode_model, fallback_name)
        models.append(dict(pose, faction=faction, model_file=variant['ModelFileName'], property_member=member,
                           property_sha256=sha(raw), body_member=body_member, body_member_sha256=sha(body)))
        turret = properties['Turrets']['TurretProps']['TurretProperties0']['TurretProperties']
        primary = weapon_binding(catalog, ids, faction, turret['Weapon1'], 0)
        secondary = weapon_binding(catalog, ids, faction, turret['Weapon2'], 1)
        require(primary['wire_id'] != secondary['wire_id'], f'duplicate 2.12 hospital equipment for {name}')
        equipment.append({'faction': faction, 'primary': primary, 'secondary': secondary,
                          'definition_slots': [primary['wire_id'], secondary['wire_id'], None]})
        variants.append({'faction': faction, 'primary_item_id': primary['wire_id'],
                         'secondary_item_id': secondary['wire_id'], 'properties_source': script,
                         'seat_node': fallback_name, 'seat_index': 0, 'turret_index': 0,
                         'seat_pose_scope': POSE_SCOPE, 'occupant_visible': False})
    registry_info = {'member': MAP['VEHICLES_MEMBER'], 'sha256': sha(registry_raw), 'vehicle_type': 'DefensiveEmplacement',
                     'vehicle_type_token': vehicle_type, 'properties_sha256': properties_sha,
                     'other_emplacement_types_not_projected': others}
    return variants, models, equipment, registry_info


def project_v212_stage(engine_raw, game_raw, main_raw, catalog_raw, armory_raw, witnesses_raw,
                       decode_model=None, locate=None):
    """Stage 1 (2.12): the per-faction variant rules and their proof, without any census input."""
    engine = source_sets.check(V212, 'engine', engine_raw)
    read_game, read_main, main_archive = open_v212_archives(game_raw, main_raw)
    catalog, ids, item_members = require_armory_binding(catalog_raw, armory_raw, read_game)
    image = native_matcher.Image(engine_raw)
    pose_native = native_pose_v212(witnesses_raw, engine_raw, image)
    wire_native, angles = native_wire_v212(witnesses_raw, engine_raw, image)
    locate_body = (locate or body_locator)(main_archive)
    variants, models, equipment, registry = project_v212_variants(
        read_game, read_main, decode_model or read_model, locate_body, catalog, ids, pose_native)
    identities = {'retail_elf_sha256': engine, 'retail_game_sha256': V212_GAME_ARCHIVE_SHA256,
                  'retail_main_sha256': V212_MAIN_ARCHIVE_SHA256}
    pose = {'scope': POSE_SCOPE, **identities, 'vehicle_registry_sha256': registry['sha256'], 'models': models,
            'native': {key: pose_native[key] for key in ('native_witnesses_sha256', 'values', 'places', 'unmapped')}}
    wire = {**identities, 'client_entity_family': wire_native['pool']['family'],
            'allocations': wire_native['pool']['capacity'], **angles,
            'not_rederived_from_2_12_engine': list(WIRE_NOT_REDERIVED),
            'item_members_sha256': item_members, 'item_catalog_sha256': sha(catalog_raw),
            'armory_sha256': sha(armory_raw), 'equipment_by_faction': equipment,
            'native': {key: wire_native[key] for key in ('native_witnesses_sha256', 'values', 'places', 'pool',
                                                         'markups', 'unmapped')}}
    document = {'format': V212_VARIANTS_FORMAT, 'schema_version': 1, 'source_set': V212,
                'sources': {**identities, 'items_sha256': sha(catalog_raw), 'armory_sha256': sha(armory_raw),
                            'native_witnesses_sha256': sha(witnesses_raw),
                            'native_map_sha256': wire_native['native_map_sha256']},
                'registry': registry, 'variants': variants, 'pose': pose, 'wire': wire,
                'seat_pose_sha256': sha(encode(pose)), 'wire_proof_sha256': sha(encode(wire)),
                'limitations': [
                    'Profile placements (which emplacement slot each hospital spawn point takes) are bound in a '
                    'second step from census-bound 2.12 spawn catalogs and hospital placements.',
                    'The emplacement pool family/capacity and turret angle widths are re-read from the 2.12 engine; '
                    'the other replication layout facts are listed under wire.not_rederived_from_2_12_engine.']}
    refuse_v1(encode(document), '2.12 hospital turret variants')
    return document


V212_SCHEMAS = {
    'domination': ('mag_domination_hospital_turrets_v1', 'mag_retail_v212_domination_hospital_turret_proof_v1', 2),
    'acquisition': ('mag_acquisition_hospital_turrets_v1', 'mag_retail_v212_acquisition_hospital_turret_proof_v1', 1),
}


def require_v212_variants(raw):
    document = parse(raw)
    require(document.get('format') == V212_VARIANTS_FORMAT and document.get('schema_version') == 1
            and document.get('source_set') == V212
            and document['sources']['retail_elf_sha256'] == V212_ENGINE_SHA256
            and document['sources']['retail_game_sha256'] == V212_GAME_ARCHIVE_SHA256
            and document['sources']['retail_main_sha256'] == V212_MAIN_ARCHIVE_SHA256
            and document['seat_pose_sha256'] == sha(encode(document['pose']))
            and document['wire_proof_sha256'] == sha(encode(document['wire'])),
            'expected 2.12 hospital turret variants')
    refuse_v1(raw, '2.12 hospital turret variants')
    return document


def require_v212_structures(structures, structure_raw, variants):
    """A 2.12 structure catalog whose emplacement members are the variants' own."""
    refuse_v1(structure_raw, '2.12 structure catalog')
    native = structures.get('native_rules', {})
    engine = native.get('original_elf_sha256', native.get('retail_elf_sha256'))
    registry = variants['registry']
    require(structures['schema_version'] == 1 and structures['application_id'] == 20231
            and structures['source_archive_sha256'] == V212_GAME_ARCHIVE_SHA256 and engine == V212_ENGINE_SHA256
            and structures['item_catalog_sha256'] == variants['sources']['items_sha256']
            and structures['source_sha256']['vehicles.zpr'] == registry['sha256']
            and all(structures['source_sha256'][script] == digest
                    for script, digest in registry['properties_sha256'].items()),
            'structure catalog is not the 2.12 one these variants come from')
    for model in variants['pose']['models']:
        script = model['property_member'].removeprefix(SCRIPT_ROOT)
        rows = [row for row in structures['profiles'] if row['properties_source'] == script
                and row['vehicle_type'] == 'DefensiveEmplacement' and row['faction'] == model['faction']]
        require(len(rows) == 1 and rows[0]['model'] == model['model_file'],
                f"2.12 defensive emplacement structure row differs for faction {model['faction']}")


def require_v212_profile(spawn_raw, hospital_raw, structure_hash, vehicle_type, game_type):
    """One census-bound 2.12 profile: its spawn catalog and hospital placements."""
    spawns, hospitals = map(parse, (spawn_raw, hospital_raw))
    refuse_v1(spawn_raw, '2.12 spawn catalog')
    refuse_v1(hospital_raw, '2.12 hospital placements')
    name = spawns['active']['map_name']
    pool, = spawns['maps']
    policy = spawns['match_profile']
    provenance = parse(spawns['source'])
    census = provenance.get('pool_census', {})
    require(spawns['format'] == 'mag_spawn_catalog' and spawns['schema_version'] == 1
            and policy['game_type'] == game_type and policy['auto_assign_teams'] is True
            and policy['has_bunkers'] is True and pool['name'] == name and provenance['map'] == name
            and pool['runtime_indices_verified'] is True
            and str(pool.get('runtime_indices_basis', '')).startswith('v212_pool_census')
            and census.get('qualification') == source_sets.V212_POOL_CENSUS
            and census.get('engine_sha256') == V212_ENGINE_SHA256
            and provenance['game_archive_sha256'] == V212_GAME_ARCHIVE_SHA256
            and provenance['level_archive_sha256'] == source_sets.identity(V212, source_sets.level_role(name))
            and provenance['level_clv_sha256'] == source_sets.level_clv(V212, name),
            f'spawn catalog for {name} is not a census-bound 2.12 catalog')
    require(hospitals['format'] == 'mag_domination_hospital_placements_v1'
            and hospitals['map_name'] == name and hospitals['allocation_scope'] == ALLOCATION_SCOPE
            and hospitals['passenger_pose_scope'] == PASSENGER_SCOPE
            and digest(hospitals['passenger_pose_sha256'])
            and hospitals['spawn_catalog_sha256'] == sha(spawn_raw)
            and hospitals['structure_catalog_sha256'] == structure_hash
            and digest(hospitals['source_proof_sha256'])
            and hospitals['source_proof_sha256'] == provenance['hospital_allocation_sha256']
            and token(hospitals['vehicle_type_token']) == vehicle_type,
            f'unbound 2.12 hospital placement catalog for {name}')
    return spawns, hospitals, pool, name


def bind_v212(variants_raw, structure_raw, profiles, mode):
    """Stage 2 (2.12): bind the variants to six census-bound profiles of one mode."""
    schema, proof_format, game_type = V212_SCHEMAS[mode]
    variants = require_v212_variants(variants_raw)
    structures = parse(structure_raw)
    require_v212_structures(structures, structure_raw, variants)
    structure_hash = sha(structure_raw)
    vehicle_type = variants['registry']['vehicle_type_token']
    by_faction = indexed(variants['variants'], 'faction')
    require(len(profiles) == 6, f'expected six {mode.capitalize()} profile pairs')
    maps, seen, hashes, rules, evidence = {}, set(), set(), [], []
    for spawn_raw, hospital_raw in profiles:
        spawns, hospitals, pool, name = require_v212_profile(
            spawn_raw, hospital_raw, structure_hash, vehicle_type, game_type)
        spawn_hash = sha(spawn_raw)
        attacker, owner = spawns['match_profile']['attacking_faction'], pool['owner_faction']
        require(type(attacker) is int and type(owner) is int and attacker in range(3) and owner in range(3)
                and attacker != owner and (name, attacker) not in seen and spawn_hash not in hashes
                and maps.setdefault(name, owner) == owner,
                f'incomplete or duplicate {mode.capitalize()} profile coverage')
        placements = project_acquisition_placements(pool, hospitals, by_faction[owner], owner)
        if mode == 'domination':
            require(len(placements) == 16 and {row['object_index'] for row in placements} == set(range(16)),
                    f'expected 16 Domination hospitals for {name}')
        rules.append({'map_name': name, 'spawn_catalog_sha256': spawn_hash, 'placements': placements})
        evidence.append({'map_name': name, 'attacking_faction': attacker, 'defending_faction': owner,
                         'spawn_catalog_sha256': spawn_hash, 'hospital_placements_sha256': sha(hospital_raw),
                         'allocation_sha256': hospitals['source_proof_sha256'],
                         'pool_census': parse(spawns['source'])['pool_census']})
        seen.add((name, attacker))
        hashes.add(spawn_hash)
    expected = {(name, attacker) for name, owner in maps.items() for attacker in range(3) if attacker != owner}
    require(len(maps) == 3 and set(maps.values()) == {0, 1, 2} and seen == expected,
            f'incomplete {mode.capitalize()} profile coverage')
    sources = variants['sources']
    result = {'schema': schema,
              'source': {'structure_sha256': structure_hash, 'item_catalog_sha256': sources['items_sha256'],
                         'retail_elf_sha256': sources['retail_elf_sha256'],
                         'retail_archive_sha256': sources['retail_game_sha256'],
                         'seat_pose_sha256': variants['seat_pose_sha256'],
                         'wire_proof_sha256': variants['wire_proof_sha256'], 'vehicle_type_token': vehicle_type},
              'variants': variants['variants'],
              'profiles': sorted(rules, key=lambda row: (row['map_name'], row['spawn_catalog_sha256']))}
    proof = {'format': proof_format, 'source_set': V212, 'variants_sha256': sha(variants_raw),
             'structure_sha256': structure_hash, 'pose': variants['pose'], 'wire': variants['wire'],
             'profiles': sorted(evidence, key=lambda row: (row['map_name'], row['attacking_faction']))}
    return result, proof


def weapon_binding(catalog, ids, faction, name, slot):
    namespace = f'FactionItemList{faction + 1}:'
    matches = [ref for ref, row in catalog['items'].items()
               if ref.startswith(namespace) and row['name'] == name]
    require(len(matches) == 1, f'expected one faction item binding for turret slot {slot}')
    ref = matches[0]
    item = catalog['items'][ref]
    require(item['authored_ref'] == ref and item['item_type'] == 'kWeapon'
            and item['definition'] == {'group': 'weapons', 'name': name}
            and 0 < ids[ref] < 4096, f'wrong original turret item binding for slot {slot}')
    definitions = catalog['definitions']
    weapon = definitions['weapons'][name]['parameters']
    ammo_group = ('hitscan_ammo', 'projectile_ammo')[slot]
    category = ('kWepCategoryTurretGun', 'kWepCategoryTurretRocket')[slot]
    ammo_name = weapon['ammo_name']
    require(weapon['category'] == category and ammo_name in definitions[ammo_group],
            f'wrong original turret weapon definition for slot {slot}')
    if slot == 0:
        require(weapon['initial_fire_mode'] == 'kAuto'
                and list(weapon['fire_mode']['fire_modes']) == ['FireModeTypeClass0']
                and weapon['fire_mode']['fire_modes']['FireModeTypeClass0']['FireModeTypeClass']
                ['fire_mode_value'] == 'kAuto', 'unsupported primary turret fire-mode definition')
    return {'slot': slot, 'name': name, 'authored_ref': ref, 'wire_id': ids[ref],
            'ammo_group': ammo_group, 'ammo_name': ammo_name}


def model_pose(body, variant, seat, decode_model, fallback_name='gunner_seat'):
    model_token = name_token(variant['ModelFileName'])
    model = decode_model(body, model_token)
    nodes = model['nodes']
    authored_name = seat['Name']
    authored_token = name_token(authored_name)
    fallback_token = name_token(fallback_name)
    require(authored_name and all(node.name_token != authored_token for node in nodes),
            'authored seat already resolves in the original hospital model')
    fallback = [node for node in nodes if node.name_token == fallback_token]
    require(len(fallback) == 1, f'original {fallback_name} fallback is missing or ambiguous')
    root = fallback[0]
    require((root.node_id, root.transform_index, root.parent_node_id) == (0, 0, 0xffff),
            'original gunner_seat fallback must use identity root 0')
    local = model['reference_transforms'][root.transform_index]
    require(local.translation_xyz == (0., 0., 0.)
            and local.quaternion_xyzw == (0., 0., 0., 1.) and local.uniform_scale == 1.,
            'original gunner_seat fallback must use identity root 0')
    pivots = [(node.node_id, node.transform_index, node.parent_node_id, node.name_token)
              for node in nodes[1:3]]
    require(pivots == [(1, 1, 0, name_token('turret_yaw')), (2, 2, 1, name_token('turret_pitch'))],
            'original attached turret pivot chain differs')
    return {
        'model_token': model_token, 'model_record_sha256': model['source_sha256'],
        'authored_seat_name': authored_name, 'authored_seat_token': authored_token,
        'fallback_node': {'name': fallback_name, 'name_token': root.name_token,
                          'node_id': root.node_id, 'transform_index': root.transform_index,
                          'parent_node_id': root.parent_node_id, 'translation_xyz': local.translation_xyz,
                          'rotation_xyzw': local.quaternion_xyzw, 'uniform_scale': local.uniform_scale},
        'attached_pivots': pivots,
    }


def project_variants(sources, structures, catalog, ids, read_game, read_main, decode_model):
    require(set(sources['faction_sources']) == set(FACTIONS), 'incomplete original hospital factions')
    vehicle_name = 'DefensiveEmplacement'
    vehicle_type = name_token(vehicle_name)
    registry_raw = read_game(MAP['VEHICLES_MEMBER'])
    registry_hash = sha(registry_raw)
    require(registry_hash == sources['vehicle_registry_sha256'] == structures['source_sha256']['vehicles.zpr'],
            'original hospital vehicle registry differs')
    parse_zpr = MAP['parse_zpr']
    registry = MAP['vehicle_registry'](parse_zpr(registry_raw.decode()))
    definitions = registry[f'0x{vehicle_type:08x}']['variants']
    variants, poses, equipment = [], [], []
    for faction, name in enumerate(FACTIONS):
        source = sources['faction_sources'][name]
        matching = [row for row in definitions if row['faction'] == name and row['ModifierLevel'] == '0']
        require(matching == [source['variant']], f'original hospital registry variant differs for {name}')
        variant = matching[0]
        filename = variant['PropertiesFileName']
        require(variant['Class'] == 'VehicleClass_DefensiveEmplacement'
                and Path(filename).name == filename and filename.endswith('.zpr'),
                f'invalid hospital vehicle properties selector for {name}')
        script = f'vehicle/{filename}'
        member = SCRIPT_ROOT + script
        require(member == source['source_member'], f'original hospital property member differs for {name}')
        properties_raw = read_game(member)
        properties_hash = sha(properties_raw)
        require(properties_hash == source['sha256'] == structures['source_sha256'][script],
                f'original hospital property member differs for {name}')
        profiled = [row for row in structures['profiles'] if row['properties_source'] == script
                    and row['vehicle_type'] == vehicle_name and row['faction'] == faction]
        require(len(profiled) == 1
                and profiled[0]['model'] == variant['ModelFileName'],
                f'original defensive emplacement structure row differs for {name}')
        properties = parse_zpr(properties_raw.decode())['DefensiveEmplacementProperties']
        require(properties['Seats'] == source['seats'], f'original hospital seat properties differ for {name}')
        seat = properties['Seats']['SeatPropertiesList']['SeatProperties0']['SeatProperties']
        require(seat['SeatType'] == 'TurretOperatorSeat' and seat['TurretIndex'] == '0'
                and seat['occupantIsVisible'] == 'false', f'unqualified hospital seat 0 for {name}')
        neutral = source['neutral_body']
        body = read_main(neutral['member'])
        body_hash = sha(body)
        require(body_hash == neutral['member_sha256'], f'original hospital body member differs for {name}')
        pose = model_pose(body, variant, seat, decode_model)
        poses.append(dict(pose, faction=faction, property_member=member, property_sha256=properties_hash,
                          body_member=neutral['member'], body_member_sha256=body_hash))
        turret = properties['Turrets']['TurretProps']['TurretProperties0']['TurretProperties']
        primary = weapon_binding(catalog, ids, faction, turret['Weapon1'], 0)
        secondary = weapon_binding(catalog, ids, faction, turret['Weapon2'], 1)
        require(primary['wire_id'] != secondary['wire_id'], f'duplicate hospital equipment for {name}')
        equipment.append({'faction': faction, 'primary': primary, 'secondary': secondary,
                          'definition_slots': [primary['wire_id'], secondary['wire_id'], None]})
        variants.append({'faction': faction, 'primary_item_id': primary['wire_id'],
                         'secondary_item_id': secondary['wire_id'], 'properties_source': script,
                         'seat_node': 'gunner_seat', 'seat_index': 0, 'turret_index': 0,
                         'seat_pose_scope': POSE_SCOPE, 'occupant_visible': False})
    return variants, poses, equipment, registry_hash, vehicle_type


def project_placements(pool, hospitals, level, variant, vehicle_type):
    placements = indexed(hospitals['placements'], 'object_index')
    source = indexed(level['hospitals'], 'candidate_type13_index_if_all_initial_creations_succeed')
    points = indexed([row for row in pool['locations'] if row['kind'] == 'bunker_passenger'], 'index')
    squads = indexed(pool['squads'], 'index')
    require(set(placements) == set(source) == set(range(16)) and len(points) == 16
            and all(type(index) is int for index in placements)
            and len({row['spawn_index'] for row in placements.values()}) == 16,
            'incomplete indexed hospital placement identity')
    result = []
    for index in range(16):
        row, authored = placements[index], source[index]
        spawn_index = row['spawn_index']
        point = points.get(spawn_index)
        link = authored['squad_link']
        platoon = link['platoon_id']
        require(type(platoon) is int and 0 <= platoon < 4 and link['squad'] in SQUADS,
                'invalid original hospital squad placement identity')
        squad_num = SQUADS.index(link['squad'])
        squad = squads.get(16 + platoon * 4 + squad_num)
        spawn_token = token(authored['spawn_token'])
        require(type(spawn_index) is int and 0 <= spawn_index < 128
                and spawn_index == authored['spawn_index']
                and type(row['spawn_token']) is int and row['spawn_token'] == spawn_token
                and row['properties_source'] == variant['properties_source']
                and token(authored['vehicle_type_token']) == vehicle_type
                and authored['team'] == link['team'] == 1 and link['slot'] == 2
                and point is not None and point['active'] is True and point['token'] == spawn_token
                and squad is not None and squad['team'] == 1 and squad['faction'] == variant['faction']
                and squad['platoon'] == platoon and squad['squad'] == squad_num
                and len(squad['available']) > 2 and squad['available'][2] == spawn_index,
                f'hospital placement identity differs at allocation {index}')
        result.append({'object_index': index, 'spawn_index': spawn_index, 'spawn_token': spawn_token,
                       'faction': variant['faction']})
    return result


def project_profiles(profiles, levels, variants, structure_hash, source, vehicle_type):
    require(len(profiles) == 6, 'expected six Domination profile pairs')
    expected = {(name, attacker) for name, level in levels.items()
                for attacker in range(3) if attacker != level['owner_faction_id']}
    seen, hashes = set(), set()
    rules, evidence = [], []
    for spawn_raw, hospital_raw in profiles:
        spawns, hospitals = map(parse, (spawn_raw, hospital_raw))
        spawn_hash = sha(spawn_raw)
        name = spawns['active']['map_name']
        pool, = spawns['maps']
        policy = spawns['match_profile']
        attacker, owner = policy['attacking_faction'], pool['owner_faction']
        key = (name, attacker)
        require(type(attacker) is int and type(owner) is int
                and key in expected and key not in seen and spawn_hash not in hashes,
                'incomplete or duplicate Domination profile coverage')
        level = levels[name]
        provenance = parse(spawns['source'])
        require(spawns['format'] == 'mag_spawn_catalog' and spawns['schema_version'] == 1
                and policy['game_type'] == 2 and policy['auto_assign_teams'] is True
                and policy['has_bunkers'] is True
                and owner == level['owner_faction_id'] and pool['name'] == name
                and pool['runtime_indices_verified'] is True and provenance['map'] == name
                and provenance['game_archive_sha256'] == GAME_ARCHIVE_SHA256
                and provenance['native_spawn_bindings_sha256'] == source['spawn_binding_sha256']
                and provenance['level_archive_sha256'] == level['level_source']['archive_sha256']
                and provenance['level_clv_sha256'] == level['level_source']['clv_sha256'],
                f'Domination spawn source differs for {name}')
        require(hospitals['format'] == 'mag_domination_hospital_placements_v1'
                and hospitals['map_name'] == name and hospitals['allocation_scope'] == ALLOCATION_SCOPE
                and hospitals['passenger_pose_scope'] == PASSENGER_SCOPE
                and digest(hospitals['passenger_pose_sha256'])
                and hospitals['spawn_catalog_sha256'] == spawn_hash
                and hospitals['structure_catalog_sha256'] == structure_hash
                and digest(hospitals['source_proof_sha256'])
                and hospitals['source_proof_sha256'] == provenance['hospital_allocation_sha256']
                and token(hospitals['vehicle_type_token']) == vehicle_type,
                f'unbound hospital placement catalog for {name}')
        placements = project_placements(pool, hospitals, level, variants[owner], vehicle_type)
        rules.append({'map_name': name, 'spawn_catalog_sha256': spawn_hash, 'placements': placements})
        evidence.append({'map_name': name, 'attacking_faction': attacker, 'defending_faction': owner,
                         'spawn_catalog_sha256': spawn_hash, 'hospital_placements_sha256': sha(hospital_raw),
                         'allocation_sha256': hospitals['source_proof_sha256']})
        seen.add(key)
        hashes.add(spawn_hash)
    require(seen == expected, 'incomplete Domination profile coverage')
    return (sorted(rules, key=lambda row: (row['map_name'], row['spawn_catalog_sha256'])),
            sorted(evidence, key=lambda row: (row['map_name'], row['attacking_faction'])))


def require_structures(structures, catalog_raw, binding_raw):
    require(structures['schema_version'] == 1 and structures['application_id'] == 20231
            and structures['source_archive_sha256'] == GAME_ARCHIVE_SHA256
            and structures['native_rules']['original_elf_sha256'] == RETAIL_ELF_SHA256
            and structures['item_catalog_sha256'] == sha(catalog_raw)
            and structures['retail_item_binding_sha256'] == sha(binding_raw),
            'wrong original retail structure source')


def project(sources_raw, catalog_raw, binding_raw, structure_raw, profiles,
            read_game, read_main, decode_model, native):
    source, structures = map(parse, (sources_raw, structure_raw))
    require(source['format'] == 'mag_retail_domination_hospital_placer_inputs' and source['schema_version'] == 1
            and source['retail_elf_sha256'] == native['retail_elf_sha256'] == RETAIL_ELF_SHA256
            and source['retail_game_sha256'] == GAME_ARCHIVE_SHA256
            and source['retail_main_sha256'] == MAIN_ARCHIVE_SHA256 and digest(source['spawn_binding_sha256']),
            'wrong original retail hospital source identity')
    require_structures(structures, catalog_raw, binding_raw)
    levels = indexed(source['maps'], 'map')
    require(len(levels) == 3 and {row['owner_faction_id'] for row in levels.values()} == {0, 1, 2}
            and all(type(row['owner_faction_id']) is int
                    and row['owner_faction'] == FACTIONS[row['owner_faction_id']]
                    and digest(row['level_source']['archive_sha256'])
                    and digest(row['level_source']['clv_sha256']) for row in levels.values()),
            'incomplete original hospital maps')
    catalog, ids, item_members = require_item_binding(catalog_raw, binding_raw, read_game)
    variants, models, equipment, registry_hash, vehicle_type = project_variants(
        source, structures, catalog, ids, read_game, read_main, decode_model)
    structure_hash = sha(structure_raw)
    profiles, profile_proof = project_profiles(profiles, levels, variants, structure_hash, source, vehicle_type)
    rules, proof = seal('mag_domination_hospital_turrets_v1', catalog_raw, binding_raw, structure_hash,
                        variants, models, equipment, registry_hash, vehicle_type, item_members, native,
                        profiles, profile_proof)
    proof = {'format': 'mag_retail_domination_hospital_turret_proof_v1',
             'hospital_sources_sha256': sha(sources_raw), **proof}
    return rules, proof


def seal(schema, catalog_raw, binding_raw, structure_hash, variants, models, equipment, registry_hash,
         vehicle_type, item_members, native, profiles, profile_proof):
    """Bind the qualified variants and profiles to their pose and wire evidence."""
    pose = {'scope': POSE_SCOPE, 'retail_elf_sha256': RETAIL_ELF_SHA256,
            'retail_main_sha256': MAIN_ARCHIVE_SHA256, 'retail_game_sha256': GAME_ARCHIVE_SHA256,
            'vehicle_registry_sha256': registry_hash, 'models': models, 'native': native['pose']}
    wire = {'retail_elf_sha256': RETAIL_ELF_SHA256, 'retail_game_sha256': GAME_ARCHIVE_SHA256,
            'family': 13, 'allocations': 16, 'vehicle_fields': 25,
            'owners': {'vehicle': 1, 'turret0': 6, 'bits': 16},
            'yaw': {'field': 8, 'sign_bits': 1, 'integer_bits': 3, 'fraction_bits': 7},
            'pitch': {'field': 9, 'sign_bits': 1, 'integer_bits': 1, 'fraction_bits': 8},
            'definition': {'field': 10, 'version_bits': 8, 'id_bits': 12, 'slots': 3,
                           'initial_populated_version': 2},
            'equipment': {'primary_field': 11, 'secondary_field': 12,
                          'version_bits': 8, 'gear_bits': 5, 'pool_bits': 2,
                          'count_bits': 8, 'reloading_bits': 1},
            'overheat': {'field': 21, 'bits': 8},
            'primary': {'gear': 0, 'pool': 0, 'hit_mode': 0},
            'item_members_sha256': item_members, 'item_catalog_sha256': sha(catalog_raw),
            'item_bindings_sha256': sha(binding_raw), 'equipment_by_faction': equipment,
            'native': native['wire']}
    rules = {'schema': schema,
             'source': {'structure_sha256': structure_hash, 'item_catalog_sha256': sha(catalog_raw),
                        'retail_elf_sha256': RETAIL_ELF_SHA256, 'retail_archive_sha256': GAME_ARCHIVE_SHA256,
                        'seat_pose_sha256': sha(encode(pose)), 'wire_proof_sha256': sha(encode(wire)),
                        'vehicle_type_token': vehicle_type},
             'variants': variants, 'profiles': profiles}
    proof = {'structure_sha256': structure_hash, 'pose': pose, 'wire': wire, 'profiles': profile_proof}
    return rules, proof


def acquisition_sources(read_game, locate_body):
    """Read the three faction emplacement variants straight from the original
    registry, property members and main-archive bodies.

    Acquisition field hospitals use the same registry variants as Domination
    hospitals, so the same qualification applies to each faction's model.
    """
    registry_raw = read_game(MAP['VEHICLES_MEMBER'])
    registry = MAP['vehicle_registry'](MAP['parse_zpr'](registry_raw.decode()))
    definitions = registry[f'0x{name_token("DefensiveEmplacement"):08x}']['variants']
    sources = {}
    for name in FACTIONS:
        rows = [row for row in definitions if row['faction'] == name and row['ModifierLevel'] == '0']
        require(len(rows) == 1, f'expected one original hospital registry variant for {name}')
        variant = rows[0]
        member = SCRIPT_ROOT + 'vehicle/' + variant['PropertiesFileName']
        raw = read_game(member)
        properties = MAP['parse_zpr'](raw.decode())['DefensiveEmplacementProperties']
        body_member, body = locate_body(name_token(variant['ModelFileName']))
        sources[name] = {'variant': variant, 'source_member': member, 'sha256': sha(raw),
                         'seats': properties['Seats'],
                         'neutral_body': {'member': body_member, 'member_sha256': sha(body)}}
    return {'faction_sources': sources, 'vehicle_registry_sha256': sha(registry_raw)}


def project_acquisition_placements(pool, hospitals, variant, owner):
    points = indexed([row for row in pool['locations'] if row['kind'] == 'bunker_passenger'], 'index')
    rows = hospitals['placements']
    by_object = indexed(rows, 'object_index')
    by_spawn = indexed(rows, 'spawn_index')
    require(0 < len(rows) <= 16 and set(by_spawn) == set(points),
            'incomplete Acquisition field-hospital coverage')
    result = []
    for index in sorted(by_object):
        row = by_object[index]
        point = points[row['spawn_index']]
        require(type(index) is int and 0 <= index < 16
                and type(row['spawn_index']) is int and 0 <= row['spawn_index'] < 128
                and type(row['spawn_token']) is int and row['spawn_token'] == point['token']
                and point['active'] is True
                and row['properties_source'] == variant['properties_source'],
                f'Acquisition field-hospital identity differs at allocation {index}')
        result.append({'object_index': index, 'spawn_index': row['spawn_index'],
                       'spawn_token': row['spawn_token'], 'faction': owner})
    return result


def project_acquisition_profiles(profiles, variants, structure_hash, vehicle_type):
    require(len(profiles) == 6, 'expected six Acquisition profile pairs')
    maps, seen, hashes = {}, set(), set()
    rules, evidence = [], []
    for spawn_raw, hospital_raw in profiles:
        spawns, hospitals = map(parse, (spawn_raw, hospital_raw))
        spawn_hash = sha(spawn_raw)
        name = spawns['active']['map_name']
        pool, = spawns['maps']
        policy = spawns['match_profile']
        attacker, owner = policy['attacking_faction'], pool['owner_faction']
        provenance = parse(spawns['source'])
        level = (provenance['level_archive_sha256'], provenance['level_clv_sha256'])
        require(spawns['format'] == 'mag_spawn_catalog' and spawns['schema_version'] == 1
                and policy['game_type'] == 1 and policy['auto_assign_teams'] is True
                and policy['has_bunkers'] is True
                and type(attacker) is int and type(owner) is int and attacker in range(3)
                and owner in range(3) and attacker != owner
                and pool['name'] == name and pool['runtime_indices_verified'] is True
                and provenance['map'] == name
                and provenance['game_archive_sha256'] == GAME_ARCHIVE_SHA256
                and provenance['native_elf_sha256'] == RETAIL_ELF_SHA256
                and all(map(digest, level)),
                f'Acquisition spawn source differs for {name}')
        require(maps.setdefault(name, (owner, level)) == (owner, level),
                f'Acquisition map identity differs across profiles for {name}')
        require((name, attacker) not in seen and spawn_hash not in hashes,
                'incomplete or duplicate Acquisition profile coverage')
        require(hospitals['format'] == 'mag_domination_hospital_placements_v1'
                and hospitals['map_name'] == name and hospitals['allocation_scope'] == ALLOCATION_SCOPE
                and hospitals['passenger_pose_scope'] == PASSENGER_SCOPE
                and digest(hospitals['passenger_pose_sha256'])
                and hospitals['spawn_catalog_sha256'] == spawn_hash
                and hospitals['structure_catalog_sha256'] == structure_hash
                and digest(hospitals['source_proof_sha256'])
                and hospitals['source_proof_sha256'] == provenance['hospital_allocation_sha256']
                and token(hospitals['vehicle_type_token']) == vehicle_type,
                f'unbound Acquisition field-hospital catalog for {name}')
        placements = project_acquisition_placements(pool, hospitals, variants[owner], owner)
        rules.append({'map_name': name, 'spawn_catalog_sha256': spawn_hash, 'placements': placements})
        evidence.append({'map_name': name, 'attacking_faction': attacker, 'defending_faction': owner,
                         'spawn_catalog_sha256': spawn_hash, 'hospital_placements_sha256': sha(hospital_raw),
                         'allocation_sha256': hospitals['source_proof_sha256']})
        seen.add((name, attacker))
        hashes.add(spawn_hash)
    expected = {(name, attacker) for name, (owner, _) in maps.items()
                for attacker in range(3) if attacker != owner}
    require(len(maps) == 3 and {owner for owner, _ in maps.values()} == {0, 1, 2} and seen == expected,
            'incomplete Acquisition profile coverage')
    return (sorted(rules, key=lambda row: (row['map_name'], row['spawn_catalog_sha256'])),
            sorted(evidence, key=lambda row: (row['map_name'], row['attacking_faction'])))


def project_acquisition(catalog_raw, binding_raw, structure_raw, profiles,
                        read_game, read_main, decode_model, locate_body, native):
    structures = parse(structure_raw)
    require(native['retail_elf_sha256'] == RETAIL_ELF_SHA256, 'wrong original retail executable')
    require_structures(structures, catalog_raw, binding_raw)
    catalog, ids, item_members = require_item_binding(catalog_raw, binding_raw, read_game)
    source = acquisition_sources(read_game, locate_body)
    variants, models, equipment, registry_hash, vehicle_type = project_variants(
        source, structures, catalog, ids, read_game, read_main, decode_model)
    structure_hash = sha(structure_raw)
    profiles, profile_proof = project_acquisition_profiles(profiles, variants, structure_hash, vehicle_type)
    rules, proof = seal('mag_acquisition_hospital_turrets_v1', catalog_raw, binding_raw, structure_hash,
                        variants, models, equipment, registry_hash, vehicle_type, item_members, native,
                        profiles, profile_proof)
    return rules, {'format': 'mag_retail_acquisition_hospital_turret_proof_v1', **proof}


def body_locator(main_archive):
    """Find the one main-archive resource holding a model's render hierarchy."""
    sys.path.insert(0, str(ROOT / 'tools/collision'))
    from zrb_records import parse as parse_zrb

    records = {}
    for number, name in enumerate(main_archive.names, 1):
        if not name.endswith('.zrb'):
            continue
        body = main_archive.extract(number)
        try:
            rows = parse_zrb(body, retail13_compat=True)['records']
        except ValueError:
            continue  # Resource containers in other layouts hold no render hierarchy.
        for row in rows:
            if row['class_token'] == 'a4f4d23c':
                records.setdefault(int(row['name_token'], 16), []).append((name, body))

    def locate(model_token):
        found = records.get(model_token, [])
        require(len(found) == 1, 'expected one original hospital body member')
        return found[0]
    return locate


def output_paths(inputs, paths):
    sources = {path.resolve() for path in inputs}
    targets = {path.resolve() for path in paths}
    require(len(sources) == len(inputs) and len(targets) == len(paths) and not targets.intersection(sources),
            'hospital turret output and input paths must be distinct')
    require(all(not target.is_relative_to(ROOT) for target in targets),
            'hospital turret outputs must be outside the public checkout')


def write_outputs(inputs, outputs, *, check):
    output_paths(inputs, [path for path, _ in outputs])
    if check:
        for path, data in outputs:
            require(path.read_bytes() == data, f'hospital turret output differs at {path}')
        return
    require(all(not path.exists() and not path.is_symlink() for path, _ in outputs),
            'hospital turret output already exists')
    for path, data in outputs:
        with path.open('xb') as stream:
            stream.write(data)


V212_VARIANT_INPUTS = ('elf', 'game-archive', 'main-archive', 'item-catalog', 'armory', 'native-witnesses')


def main_v212(parser, args):
    """2.12: `--stage variants` (now, from 2.12 files) or `--stage bind` (census-bound profiles)."""
    if args.stage == 'variants':
        names = V212_VARIANT_INPUTS
        refused = ('item-bindings', 'structures', 'hospital-sources', 'variants')
    else:
        names = ('variants', 'structures')
        refused = ('elf', 'game-archive', 'main-archive', 'item-catalog', 'armory', 'native-witnesses',
                   'item-bindings', 'hospital-sources')
    missing = [name for name in names if getattr(args, name.replace('-', '_')) is None]
    extra = [name for name in refused if getattr(args, name.replace('-', '_')) is not None]
    if missing or extra or args.stage is None:
        parser.error(f'retail-v2.12 --stage {args.stage}: needs ' + ', '.join('--' + n for n in names)
                     + (('; does not take ' + ', '.join('--' + n for n in extra)) if extra else ''))
    if args.stage == 'variants' and (args.profile or args.proof_output):
        parser.error('the variants stage takes no profiles and writes one document')
    if args.stage == 'bind' and (not args.profile or args.proof_output is None):
        parser.error('the bind stage needs six --profile pairs and --proof-output')
    inputs = [getattr(args, name.replace('-', '_')) for name in names] + \
        [path for pair in (args.profile or []) for path in pair]
    outputs = [args.output] + ([args.proof_output] if args.proof_output else [])
    output_paths(inputs, outputs)
    if args.stage == 'variants':
        document = project_v212_stage(*(path.read_bytes() for path in inputs))
        write_outputs(inputs, [(args.output, encode(document))], check=args.check)
        print('Verified 3 retail 2.12 hospital turret variants from 2.12 sources')
        return
    rules, proof = bind_v212(args.variants.read_bytes(), args.structures.read_bytes(),
                             [(a.read_bytes(), b.read_bytes()) for a, b in args.profile], args.mode)
    write_outputs(inputs, [(args.output, encode(rules)), (args.proof_output, encode(proof))], check=args.check)
    placements = sum(len(row['placements']) for row in rules['profiles'])
    print(f'Bound 6 retail 2.12 {args.mode.capitalize()} profiles and {placements} hospital placements')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source_sets.add_argument(parser)
    parser.add_argument('--mode', choices=('domination', 'acquisition'), default='domination')
    parser.add_argument('--stage', choices=('variants', 'bind'),
                        help='retail-v2.12 only: project the faction variants, or bind them to census-bound profiles')
    for name in ('elf', 'game-archive', 'main-archive', 'item-catalog', 'item-bindings', 'structures', 'output',
                 'armory', 'native-witnesses', 'variants'):
        parser.add_argument('--' + name, type=Path)
    parser.add_argument('--hospital-sources', type=Path, help='Domination hospital placer inputs')
    parser.add_argument('--profile', metavar=('SPAWNS', 'HOSPITALS'), type=Path, nargs=2, action='append',
                        help='repeat once per profile: its spawn catalog and hospital placements')
    parser.add_argument('--proof-output', type=Path)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    if args.output is None:
        parser.error('--output is required')
    if args.source_set == V212:
        try:
            return main_v212(parser, args)
        except (KeyError, TypeError, ValueError, OSError) as error:
            parser.exit(1, f'{parser.prog}: {error}\n')
    v1_only = [name for name in ('stage', 'armory', 'native_witnesses', 'variants') if getattr(args, name) is not None]
    if v1_only:
        parser.error('retail-v1.0 does not take --' + ', --'.join(name.replace('_', '-') for name in v1_only))
    missing = [name for name in ('elf', 'game_archive', 'main_archive', 'item_catalog', 'item_bindings', 'structures')
               if getattr(args, name) is None]
    if missing or not args.profile:
        parser.error('retail-v1.0 needs --' + ', --'.join(name.replace('_', '-') for name in missing or ['profile']))
    domination = args.mode == 'domination'
    if domination and args.hospital_sources is None:
        parser.error('domination mode requires --hospital-sources')
    if not domination and args.hospital_sources is not None:
        parser.error('acquisition mode reads the hospital variants from the original archives')
    inputs = [args.elf, args.game_archive, args.main_archive, args.item_catalog, args.item_bindings,
              args.structures, *([args.hospital_sources] if domination else []),
              *(path for pair in args.profile for path in pair)]
    outputs = [args.output] + ([args.proof_output] if args.proof_output else [])
    output_paths(inputs, outputs)
    require(len(args.profile) == 6, f'expected six {args.mode.capitalize()} profile pairs')
    elf = NATIVE['Elf'](args.elf, 'retail')
    game_raw, main_raw = args.game_archive.read_bytes(), args.main_archive.read_bytes()
    require(sha(game_raw) == GAME_ARCHIVE_SHA256 and sha(main_raw) == MAIN_ARCHIVE_SHA256,
            'wrong original retail game or main archive')
    game, main_archive = map(NATIVE['Psarc'], (game_raw, main_raw))
    read_game = lambda name: archive_member(game, name)  # noqa: E731
    read_main = lambda name: archive_member(main_archive, name)  # noqa: E731
    common = (args.item_catalog.read_bytes(), args.item_bindings.read_bytes(), args.structures.read_bytes(),
              [(a.read_bytes(), b.read_bytes()) for a, b in args.profile])
    if domination:
        rules, proof = project(args.hospital_sources.read_bytes(), *common, read_game, read_main,
                               read_model, native_witness(elf))
    else:
        rules, proof = project_acquisition(*common, read_game, read_main, read_model,
                                           body_locator(main_archive), native_witness(elf))
    rendered = [(args.output, encode(rules))]
    if args.proof_output:
        rendered.append((args.proof_output, encode(proof)))
    write_outputs(inputs, rendered, check=args.check)
    placements = sum(len(row['placements']) for row in rules['profiles'])
    print(f'Verified 6 retail {args.mode.capitalize()} profiles, {placements} hospital placements '
          'and 3 turret variants')


if __name__ == '__main__':
    main()
