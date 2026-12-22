#!/usr/bin/env python3
# Adapted project-owned projector; precursor source SHA256: d8f9f948f1878a8107cb99b0d1521834ce6bd9bb8e5dad10784f6f155a79da19
"""Project typed authored retail combat data for one retail source set.

Offline only. `--source-set retail-v1.0` keeps the retained attested path: item IDs use the
all-faction attestation and selected original retail bullet, armor and health-normalization
witnesses support ordinary hit resolution. `--source-set retail-v2.12` reads only 2.12 inputs:
the 2.12 item catalog, the 2.12 Armory (wire IDs and class default kits), the melee and bullet
sections of the 2.12 native witnesses, and the 2.12 script overlay for the vehicle weapons. It
derives the equipment selection from those files and refuses every v1.0 input.
Frag/healing authority uses original resources with explicit local runtime policies;
projectile motion remains owner-reported and live runtime token aliases unmeasured.
"""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import runpy
import sys

TOOLS = Path(__file__).resolve().parent
sys.path.insert(0, str(TOOLS))
sys.path.insert(0, str(TOOLS.parent / 'collision'))
import native_matcher  # noqa: E402
import source_sets  # noqa: E402

BINDING_REPORT_SHA256 = '232cbc052e6eb3f0ad84f6c2554336415c934b1ba5f41b758627fc999dd9788b'
BOOTSTRAP_SHA256 = '35380d1fcb0090f29020c8485de3004f6982f9809c181c928b2a2b89af54857e'
RETAIL_ELF_SHA256 = '0089f0d6d17e48533ce7ff8d943dddd03487b925e7b04a1a055bfb907568694c'
BULLET_WITNESS_SHA256 = 'a53b389df2eebe2356ca6d29882092e9e36d3e1ba0aacbec412031bf280d6f76'
PHYSICS_FIELDS = ('launch_velocity', 'radius', 'capsuleHeight', 'collisionType',
                  'mass', 'friction', 'restitution', 'linearDamping',
                  'linearDampingOnGround', 'angularDamping', 'angularDampingOnGround',
                  'fBounceDampingDefault', 'fBounceDampingCharacter',
                  'propulsion_strategy', 'm_fLoftAngle', 'random_rotation_range')
RESOURCES = ('weapons.lua', 'hitscanammo.lua', 'projectileammo.lua', 'armor_items.lua',
             'damagemodel.lua', 'collision_info.lua', 'active_items.lua', 'item_list.zpr')
MOUNTED_GROUPS = (('hospital_bullets', 'hospital_primary'),
                  ('ground_apc_bullets', 'ground_apc_primary'),
                  ('ground_escort_bullets', 'ground_escort_primary'))
# 2.12: the class default kits' inventory slots (extract-retail-v212-bootstrap.py order).
KIT_SLOTS = ('Primary', 'Backup', 'Swipe', 'Heavy', 'Gear1', 'Gear2', 'PDA', 'C4',
             'Satchel', 'Parachute', 'ApparelHead', 'ApparelFace', 'Armor', 'Uniform',
             'PrimarySight', 'PrimaryMagazine', 'PrimaryFirePoint', 'PrimaryUnderBarrel',
             'BackupSight', 'BackupMagazine', 'BackupFirePoint', 'HeavySight')
CHARACTER_FIREARM_CATEGORIES = ('kWepCategoryAssaultRifle', 'kWepCategoryMachineGun', 'kWepCategoryShotgun',
                                'kWepCategorySideArm', 'kWepCategorySniperRifle', 'kWepCategorySubMachineGun')
MOUNTED_WEAPON_CATEGORIES = ('kWepCategoryTurretGun', 'kWepCategoryVehicleWeapon')
# Mounted usage -> (vehicle registry type, root table of its properties file).
MOUNTED_VEHICLES = {'hospital_primary': ('DefensiveEmplacement', 'DefensiveEmplacementProperties'),
                    'ground_apc_primary': ('APC', 'GroundVehicleProperties'),
                    'ground_escort_primary': ('Escort', 'GroundVehicleProperties')}
FACTION_INDEX = {'Valor': 0, 'Raven': 1, 'SVER': 2}
# Armory documents of extract-retail-v212-bootstrap.py and extract-retail-v212-character.py; both carry
# the same items and class default kits.
ARMORY_PROFILES = ('retail-v2.12-bootstrap', 'retail-v2.12-character')
SCRIPTS = '/run/mag/ps3/scripts/'
# The runtime's ordinary ranged falloff; the 2.12 engine constants must match it exactly.
RANGED_FORMULA = {'within_effective_scale': 1.0, 'beyond_max_scale': 0.0,
                  'falloff_slope': -0.5, 'falloff_intercept': 1.0}


def check(condition, failure):
    if not condition:
        raise ValueError(failure)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def unique(pairs):
    result = {}
    for key, value in pairs:
        check(key not in result, 'duplicate_json_key:' + key)
        result[key] = value
    return result


def parse(raw):
    return json.loads(raw, object_pairs_hook=unique,
                      parse_constant=lambda value: (_ for _ in ()).throw(ValueError('nonfinite_json:' + value)))


def encode(value):
    return (json.dumps(value, indent=2, allow_nan=False) + '\n').encode()


def number(parameters, name, positive=False):
    value = parameters[name]
    check(type(value) in (int, float) and math.isfinite(value)
          and (value > 0 if positive else value >= 0), 'invalid_numeric_parameter:' + name)
    return value


def byte(parameters, name):
    value = parameters[name]
    check(type(value) is int and 0 < value <= 255, 'invalid_byte_parameter:' + name)
    return value


def duration_ms(parameters, name):
    value = number(parameters, name, positive=True) * 1000
    check(value % 1 == 0 and value < 2**64, 'invalid_millisecond_duration:' + name)
    return int(value)


def check_runtime_policy(runtime_policy):
    check(isinstance(runtime_policy, dict)
          and runtime_policy.get('projectile_motion') == 'authenticated_owner_reports'
          and runtime_policy.get('grenade_token_basis') == 'expected_static_original_resources'
          and runtime_policy.get('healing_tick_policy') == 'guaranteed_ticks_with_bounded_catch_up'
          and type(runtime_policy.get('projectile_expiry_grace_ms')) is int
          and 0 <= runtime_policy['projectile_expiry_grace_ms'] <= 10_000
          and type(runtime_policy.get('healing_tick_seconds')) is int
          and runtime_policy['healing_tick_seconds'] == 1, 'invalid_runtime_policy')


def authority():
    return {key: key in ('bullet_damage', 'armor_reduction', 'body_damage', 'grenade_damage', 'healing_schedule', 'melee_damage') for key in ('bullet_damage', 'melee_damage', 'grenade_damage', 'grenade_physics',
            'armor_reduction', 'body_damage', 'healing_schedule', 'ammo_tokens')}


class Tables:
    """Typed combat rows from one authored catalog and its item -> wire binding.

    `melee_policy` is None for v1.0 (authored max_range and max_angle are required). For 2.12 it
    is a list that records knives whose authored max_range is below their effective range (the
    row's max_range is raised to the effective range) and max_angle is written only if authored.
    """

    def __init__(self, catalog, by_ref, melee_policy=None):
        self.catalog, self.by_ref, self.melee_policy = catalog, by_ref, melee_policy
        self.by_name = {}
        for ref, item in catalog['items'].items():
            if item['name']:
                self.by_name.setdefault(item['name'], []).append((ref, item))

    def item(self, name, group):
        candidates = self.by_name[name]
        check(len(candidates) == 1, 'ambiguous_equipment_name:' + name)
        ref, row = candidates[0]
        check(row['definition'] == {'group': group, 'name': name}, 'unresolved_definition:' + name)
        definition = self.catalog['definitions'][group][name]
        return str(self.by_ref[ref]), definition, {
            'authored_ref': ref, 'name': name,
            'definition': {'group': group, 'name': name},
            'source': definition['source'], 'item_source': row['source']}

    def ammo(self, weapon, group):
        name = weapon['parameters']['ammo_name']
        definition = self.catalog['definitions'][group][name]
        token = definition['native_token_u32']
        check(type(token) is int and 0 < token < 2**32, 'invalid_candidate_ammo_token')
        return definition, {'group': group, 'name': name, 'source': definition['source'],
                            'ammo_token_candidate': token,
                            'ammo_token_verified_for_retail': False}

    @staticmethod
    def damage(parameters):
        values = parameters['damage']
        return {key: number(values, key) for key in (
            'character', 'characterAPierce', 'characterARedux', 'vehicle',
            'vehicleAPierce', 'vehicleARedux', 'objective', 'objectiveAPierce',
            'objectiveARedux', 'mine')}

    def bullets(self, names, mounted_bullets):
        bullets = {}
        for name in names + list(mounted_bullets):
            wire, weapon, out = self.item(name, 'weapons')
            ammunition, ammo_source = self.ammo(weapon, 'hitscan_ammo')
            p = weapon['parameters']
            effective, maximum = number(p, 'effective_range'), number(p, 'max_range', True)
            check(effective <= maximum, 'invalid_range_order')
            out.update({'ammo': ammo_source, 'damage': self.damage(ammunition['parameters']),
                        'effective_range': effective, 'max_range': maximum,
                        'magazine_capacity': byte(p, 'magazine_capacity'),
                        'initial_magazine_count': byte(p, 'initial_magazine_count')})
            # Missing or unsupported schedules remain usable for human-reported
            # damage, but cannot authorize autonomous fire. No timing fallback.
            mode = p.get('initial_fire_mode')
            schedule = p.get('fire_mode', {})
            if (mode in ('kAuto', 'kSemiAuto') and type(p.get('infinite_ammo')) is bool
                    and all(type(schedule.get(k)) in (int, float) and math.isfinite(schedule[k])
                            and 0 < schedule[k] <= 60 for k in ('refire_time', 'reload_time'))):
                out['firearm'] = {'initial_fire_mode': mode,
                                  'refire_seconds': schedule['refire_time'],
                                  'reload_seconds': schedule['reload_time'],
                                  'infinite_ammo': p['infinite_ammo']}
            if name in mounted_bullets:
                out['usage'] = mounted_bullets[name]
            bullets[wire] = out
        return bullets

    def melee(self, names):
        melee = {}
        for name in names:
            wire, weapon, out = self.item(name, 'weapons')
            ammunition, ammo_source = self.ammo(weapon, 'hitscan_ammo')
            w = weapon['parameters']
            check(w['category'] == 'kWepCategoryKnife' and w['initial_fire_mode'] == 'kSwipe', 'unsupported_melee_category')
            effective, maximum = number(w, 'effective_range'), number(w, 'max_range', True)
            if self.melee_policy is not None and effective > maximum:
                self.melee_policy.append({'name': name, 'authored_max_range': maximum,
                                          'projected_max_range': effective})
                maximum = effective
            out.update({'ammo': ammo_source, 'damage': self.damage(ammunition['parameters']),
                        'effective_range': effective, 'max_range': maximum,
                        'gear_slot': 2, 'fire_mode': 0, 'category': w['category'], 'damage_type': 3})
            if self.melee_policy is None or w.get('max_angle') is not None:
                out['max_angle'] = number(w, 'max_angle')
            out.update({'max_height': number(w, 'max_height'),
                        'refire_seconds': number(w['fire_mode'], 'refire_time')})
            melee[wire] = out
        return melee

    def melee_multipliers(self):
        weapon_globals = self.catalog['resources']['weapons.lua']['parameters']['WeaponDataTable']
        return {key + '_multiplier': number(weapon_globals, 'MeleeDamageScalar' + key.title())
                for key in ('front', 'side', 'back')}

    def grenades(self, names):
        grenades = {}
        for name in names:
            wire, weapon, frag = self.item(name, 'weapons')
            ammunition, ammo_source = self.ammo(weapon, 'projectile_ammo')
            p, w = ammunition['parameters'], weapon['parameters']
            full, half = number(p, 'full_damage_radius', True), number(p, 'half_damage_radius', True)
            check(full > half, 'invalid_frag_radius_order')
            fuse, lifetime = duration_ms(p, 'detonation_timer'), duration_ms(p, 'm_fLifetimeMax')
            check(fuse <= lifetime, 'fuse_exceeds_authored_lifetime')
            penetration = number(p, 'MaterialPenetration')
            check(penetration <= float.fromhex('0x1.fffffep+127'),
                  'invalid_numeric_parameter:MaterialPenetration')
            frag.update({'material_penetration': penetration, 'ammo': ammo_source, 'damage': self.damage(p), 'full_radius': full,
                         'half_radius': half, 'fuse_ms': fuse, 'authored_lifetime_ms': lifetime,
                         'initial_count': byte(w, 'initial_magazine_count'),
                         'effective_range': number(w, 'effective_range'),
                         'max_range': number(w, 'max_range', True),
                         'detonation_strategy': p['detonation_strategy'],
                         'explosion_strategy': p['explosion_strategy'],
                         'physics': {key: p[key] for key in PHYSICS_FIELDS}})
            grenades[wire] = frag
        return grenades

    def armor(self):
        armor = {}
        catalog = self.catalog
        for name in sorted(catalog['definitions']['armor_items']):
            wire, definition, out = self.item(name, 'armor_items')
            armor_type = definition['parameters']['armor_type']
            check(type(armor_type) is int and 1 <= armor_type <= 7, 'invalid_armor_type')
            row = catalog['definitions']['armor_types'][str(armor_type)]
            p = row['parameters']
            coverage = p['m_coverage']
            check(isinstance(coverage, list) and len(coverage) == 4
                  and all(type(v) in (int, float) and math.isfinite(v) and 0 <= v <= 1 for v in coverage),
                  'invalid_armor_coverage')
            out.update({'armor_type': armor_type, 'rating': number(p, 'rating'),
                        'prevention': number(p, 'prevention'), 'coverage': coverage,
                        'armor_type_source': row['source']})
            armor[wire] = out
        return armor

    def body(self):
        body_pointer = '/parameters/CharacterCollisionData/CharacterStyles/CharacterStyle0/CharacterStyle/m_bodyData'
        bodies = self.catalog['resources']['collision_info.lua']['parameters']['CharacterCollisionData']['CharacterStyles']['CharacterStyle0']['CharacterStyle']['m_bodyData']
        check(set(bodies) == {f'CollisionBodyInfo{i}' for i in range(16)}, 'unexpected_body_count')
        body = []
        for location in range(16):
            p = bodies[f'CollisionBodyInfo{location}']['CollisionBodyInfo']
            check(type(p['armorArea']) is int and 0 <= p['armorArea'] < 4, 'invalid_body_armor_area')
            body.append({'location': location, 'armor_area': p['armorArea'],
                         'multiplier': number(p, 'hitpointMult'),
                         'incapacitated_multiplier': number(p, 'incapMult'),
                         'source': {'file': 'collision_info.lua',
                                    'pointer': body_pointer + f'/CollisionBodyInfo{location}/CollisionBodyInfo'}})
        return body

    def healing(self, names):
        catalog = self.catalog
        globals_ = catalog['resources']['active_items.lua']['parameters']['ActiveItemDataTable']
        healing = {}
        for name in names:
            wire, definition, out = self.item(name, 'active_items')
            out.update({'cooldown_seconds': number(definition['parameters'], 'cooldown_time'),
                        'heal_percent': number(globals_, name + '_heal_percent'),
                        'duration_seconds': number(globals_, name + '_heal_duration', True),
                        'global_source': {'file': 'active_items.lua', 'pointer': '/parameters/ActiveItemDataTable',
                                          'fields': [name + '_heal_percent', name + '_heal_duration']}})
            if name == 'medkit':
                out['recipient_sphere'] = {
                    'forward_offset': number(globals_, 'medkit_heal_range'),
                    'radius': number(globals_, 'medkit_heal_radius', True),
                    'source': {'file': 'active_items.lua',
                               'pointer': '/parameters/ActiveItemDataTable',
                               'fields': ['medkit_heal_range', 'medkit_heal_radius'],
                               'sha256': catalog['sources']['active_items.lua']['sha256']}}
            healing[wire] = out
        return healing


def mounted_selection(selection):
    mounted_bullets = {}
    for group, usage in MOUNTED_GROUPS:
        names = selection.get(group, [])
        check(isinstance(names, list) and all(isinstance(name, str) and name for name in names)
              and len(names) == len(set(names)), 'invalid_selection:' + group)
        check(not set(names).intersection(selection['bullets'])
              and not set(names).intersection(mounted_bullets), 'overlapping_combat_selection')
        mounted_bullets.update((name, usage) for name in names)
    return mounted_bullets


def project(catalog_bytes, binding_bytes, bootstrap_bytes, bullet_witness_bytes, melee_witness_bytes, selection, runtime_policy):
    """The retail v1.0 path. Only the exact retained binding and bootstrap evidence is accepted.

    Equipment selection is explicit operator input; changing selection requires
    independent qualification against the supplied witnesses. It is not capture.

    The pinned comparison report is trusted evidence, not a remeasurement of its
    original process. Changed evidence needs explicit review and repinning here.
    """
    check(isinstance(selection, dict), 'invalid_selection')
    for group in ('bullets', 'melee', 'grenades', 'healing'):
        names = selection.get(group)
        check(isinstance(names, list) and names and all(isinstance(n, str) and n for n in names)
              and len(names) == len(set(names)), 'invalid_selection:' + group)
    mounted_bullets = mounted_selection(selection)
    check_runtime_policy(runtime_policy)
    check(sha(binding_bytes) == BINDING_REPORT_SHA256, 'unreviewed_binding_report')
    check(sha(bootstrap_bytes) == BOOTSTRAP_SHA256, 'unreviewed_bootstrap')
    check(sha(bullet_witness_bytes) == BULLET_WITNESS_SHA256, 'unreviewed_native_bullet_witness')
    try:
        catalog, report, bootstrap = map(parse, (catalog_bytes, binding_bytes, bootstrap_bytes))
        check(catalog['schema_version'] == 2 and catalog['application_id'] == 20231,
              'unsupported_catalog_schema_or_application')
        check(report['validated'] is True and report['positions_compared'] == 667
              and report['mismatch_count'] == 0 and report['mismatches'] == [], 'incomplete_catalog_comparison')
        check(report['catalog_sha256'] == sha(catalog_bytes), 'catalog_hash_mismatch')
        binding = report['binding_configuration']
        check(binding['application_id'] == 20231
              and binding['original_retail_elf_sha256'] == RETAIL_ELF_SHA256,
              'wrong_original_retail_identity')
        check(bootstrap['application_id'] == 20231
              and bootstrap['provenance']['catalog_sha256'] == sha(catalog_bytes)
              and bootstrap['provenance']['snapshot_sha256'] == report['snapshot_sha256'],
              'bootstrap_catalog_mismatch')
        by_ref = binding['by_authored_ref']
        check(set(by_ref) == set(catalog['items']) and len(by_ref) == 667,
              'incomplete_authored_mapping')
        check(all(type(wire) is int and 0 <= wire < 4096 for wire in by_ref.values())
              and len(set(by_ref.values())) == len(by_ref), 'invalid_wire_item_mapping')
        tables = Tables(catalog, by_ref)
        bullets = tables.bullets(selection['bullets'], mounted_bullets)
        melee = tables.melee(selection['melee'])
        check(sha(melee_witness_bytes) == selection['melee_witness_sha256'], 'unreviewed_native_melee_witness')
        melee_witness = parse(melee_witness_bytes)
        melee_direction = {key: melee_witness['facing'][key] for key in ('front_dot_threshold', 'back_dot_threshold')}
        melee_direction.update(tables.melee_multipliers())
        grenades = tables.grenades(selection['grenades'])
        armor = tables.armor()
        body = tables.body()
        healing = tables.healing(selection['healing'])

        used = {int(wire) for table in (bullets, melee, grenades, armor, healing) for wire in table}
        equipped = {v for faction in bootstrap['factions'] for row in faction['loadouts'] for v in row['items'] if v is not None}
        unsupported = {str(wire): {'name': catalog['items'][ref]['name'], 'authored_ref': ref,
                                  'reason': 'No projected combat profile; retain existing equipment replication only.'}
                       for ref, wire in by_ref.items() if wire in equipped - used}
        return {'schema_version': 4, 'application_id': 20231,
                'status': 'retail bullets, owner-reported frag blasts and guaranteed healing ticks; live acceptance separate',
                'runtime_policy': runtime_policy,
                'authority': authority(),
                'provenance': {'catalog_sha256': sha(catalog_bytes), 'binding_report_sha256': sha(binding_bytes),
                    'bootstrap_sha256': sha(bootstrap_bytes),
                    'selection_sha256': sha(encode(selection)), 'runtime_policy_sha256': sha(encode(runtime_policy)),
                    'native_bullet_witness_sha256': BULLET_WITNESS_SHA256,
                    'native_melee_witness_sha256': sha(melee_witness_bytes),
                    'source_archive_sha256': catalog['build']['source_archive_sha256'],
                    'original_retail_elf_sha256': RETAIL_ELF_SHA256,
                    'source_snapshot_sha256': report['snapshot_sha256'],
                    'binding_positions_compared': 667, 'binding_mismatches': 0,
                    'binding_scope': report['scope'],
                    'sources': {name: catalog['sources'][name] for name in RESOURCES},
                    'projector_sha256': sha(Path(__file__).read_bytes())},
                'bullets': bullets, 'melee': melee, 'melee_direction': melee_direction, 'grenades': grenades, 'armor': armor, 'body': body,
                'healing': healing, 'unsupported': unsupported,
                'limitations': [
                    'Item identities use the exact retained owner-attested comparison report; this tool does not repeat its process capture.',
                    'Canonical retail CRC is statically verified; runtime ammo aliases and initialized ammo-list tokens remain unmeasured. This bullet resolver does not consume or accept ammo tokens.',
                    'Ordinary firearm source/range, armor and health normalization use selected original retail witnesses. Complete native admission, indirect hooks and nonneutral state branches remain outside this scope.',
                    'Projectile physics values are authored inputs; no native collision, bounce, gravity or integration formula is supplied.',
                    'Healing cadence is explicit external server policy; no exact native frame-loss behavior is claimed.',
                    'Medkit recipient sphere offset/radius are authored metadata only; native anchor, forward basis, recipient collision query and visibility remain unverified. No autonomous teammate admission is enabled.',
                    'Only explicitly selected attested firearms have bullet profiles; unprojected equipment remains unsupported.',
                    'Frag creation uses the construction-derived token with the original selected resources/override map; no observed runtime row or arbitrary later overrides are claimed.']}
    except (KeyError, TypeError, AttributeError, IndexError, UnicodeError) as exc:
        raise ValueError('malformed_projection_input:' + str(exc)) from exc


def read_member(archive, member):
    check(member in archive.names, 'missing_archive_member:' + member)
    return archive.extract(archive.names.index(member) + 1)


def armory_binding(catalog, armory):
    """Authored reference -> wire ID from the 2.12 Armory, for every assigned catalog item."""
    by_ref = {}
    for row in armory['items']:
        ref, wire = row['authored_ref'], row['wire_id']
        check(isinstance(ref, str) and ref not in by_ref and ref in catalog['items']
              and catalog['items'][ref]['item_type'] is not None, 'armory_item_not_in_catalog:' + str(ref))
        check(type(wire) is int and 0 <= wire < 4096, 'invalid_wire_item_mapping')
        by_ref[ref] = wire
    assigned = {ref for ref, item in catalog['items'].items() if item['item_type'] is not None}
    check(set(by_ref) == assigned, 'armory_and_catalog_items_differ')
    check(len(set(by_ref.values())) == len(by_ref), 'invalid_wire_item_mapping')
    return by_ref


def default_kits(armory):
    """The class default kits per faction: Armory loadouts with any equipped slot."""
    kits = []
    for faction in armory['factions']:
        rows = [row['items'] for row in faction['loadouts'] if any(v is not None for v in row['items'])]
        check(rows, f"faction_without_default_kit:{faction['faction']}")
        for items in rows:
            check(isinstance(items, list) and len(items) == len(KIT_SLOTS), 'invalid_default_kit_slots')
            kits.append((faction['faction'], items))
    return kits


SELECTION_RULE = ('bullets: the class default kits\' Primary and Backup character firearms; melee: their Swipe '
                  'knives; grenades: the damaging timed debris grenades in their Gear slots; healing: every '
                  'Armory active item with an authored heal percent and duration; mounted groups: the first '
                  'turret primary of each faction variant of the requested vehicle registry types. '
                  'Each list is ordered by wire ID.')


def derive_selection(catalog, by_ref, kits):
    """Equipment the 2.12 combat rows cover, from the 2.12 Armory and class default kits."""
    ref_of = {wire: ref for ref, wire in by_ref.items()}
    definitions = catalog['definitions']
    globals_ = catalog['resources']['active_items.lua']['parameters']['ActiveItemDataTable']

    def resolved(wire):
        item = catalog['items'][ref_of[wire]]
        definition = item['definition'] or {}
        group, name = definition.get('group'), definition.get('name')
        return item, group, name, (definitions.get(group, {}).get(name) or {}).get('parameters')

    picked = {'bullets': set(), 'melee': set(), 'grenades': set(), 'healing': set()}
    for _, items in kits:
        for slot, wire in zip(KIT_SLOTS, items):
            if wire is None:
                continue
            check(wire in ref_of, f'default_kit_item_not_in_armory:{wire}')
            item, group, name, p = resolved(wire)
            if slot in ('Primary', 'Backup'):
                check(item['item_type'] == 'kWeapon' and group == 'weapons' and p
                      and p.get('category') in CHARACTER_FIREARM_CATEGORIES
                      and p.get('ammo_name') in definitions['hitscan_ammo'],
                      f'default_kit_{slot.lower()}_not_character_firearm:{name}')
                picked['bullets'].add(wire)
            elif slot == 'Swipe':
                check(item['item_type'] == 'kWeapon' and group == 'weapons' and p
                      and p.get('category') == 'kWepCategoryKnife' and p.get('initial_fire_mode') == 'kSwipe',
                      f'default_kit_swipe_not_knife:{name}')
                picked['melee'].add(wire)
            elif slot in ('Gear1', 'Gear2') and group == 'weapons' and p and p.get('category') == 'kWepCategoryGrenade':
                ammo = (definitions['projectile_ammo'].get(p.get('ammo_name')) or {}).get('parameters') or {}
                damage = (ammo.get('damage') or {}).get('character')
                if (ammo.get('detonation_strategy') == 'kWepDetonationStrategyTimer'
                        and ammo.get('explosion_strategy') == 'kWepExplosionStrategyDebris'
                        and type(damage) in (int, float) and damage > 0):
                    picked['grenades'].add(wire)
    for wire in sorted(ref_of):
        item, group, name, p = resolved(wire)
        if (item['item_type'] == 'kActiveItem' and group == 'active_items' and p is not None
                and name + '_heal_percent' in globals_ and name + '_heal_duration' in globals_):
            picked['healing'].add(wire)
    selection = {}
    for group, wires in picked.items():
        check(wires, 'empty_derived_selection:' + group)
        selection[group] = [catalog['items'][ref_of[wire]]['name'] for wire in sorted(wires)]
    return selection


def first_turret(raw, filename, root):
    """The first authored turret of a vehicle properties member. 2.12 APCs list some rows without a key,
    which the general ZPR reader refuses, so this reads the literal table."""
    parser = runpy.run_path(str(TOOLS / 'extract-item-catalog.py'))
    properties = parser['normalize'](parser['Parser'](raw.decode('utf-8-sig'), filename).parse())[root]
    turrets = properties['Turrets']['TurretProps']
    if isinstance(turrets, dict):
        check(list(turrets) == [f'TurretProperties{i}' for i in range(len(turrets))],
              f'invalid_vehicle_turret_order:{filename}')
        turrets = list(turrets.values())
    check(isinstance(turrets, list) and turrets, f'vehicle_without_turret:{filename}')
    return turrets[0]['TurretProperties']


def mounted_weapons(catalog, archive, usages):
    """Each requested mounted usage's primary weapon per faction, from the 2.12 vehicle registry
    (ModifierLevel 0 variant) and its properties file's first turret."""
    helpers = runpy.run_path(str(TOOLS / 'retail_map_helpers.py'))
    registry_raw = read_member(archive, helpers['VEHICLES_MEMBER'])
    registry = {row['type']: row for row in helpers['vehicle_registry'](helpers['parse_zpr'](registry_raw.decode()))
                .values()}
    selection, sources = {}, {}
    for usage in usages:
        vehicle_type, root = MOUNTED_VEHICLES[usage]
        check(vehicle_type in registry, 'missing_vehicle_type:' + vehicle_type)
        variants = [row for row in registry[vehicle_type]['variants'] if row.get('ModifierLevel') == '0']
        by_faction = {}
        for row in variants:
            check(row['faction'] not in by_faction, f'ambiguous_vehicle_variant:{vehicle_type}:{row["faction"]}')
            by_faction[row['faction']] = row
        check(set(by_faction) == set(FACTION_INDEX), 'incomplete_vehicle_variants:' + vehicle_type)
        names, rows = [], []
        for label, faction in sorted(FACTION_INDEX.items(), key=lambda pair: pair[1]):
            filename = by_faction[label]['PropertiesFileName']
            check(isinstance(filename, str) and Path(filename).name == filename and filename.endswith('.zpr'),
                  'invalid_vehicle_properties_name:' + str(filename))
            member = SCRIPTS + 'vehicle/' + filename
            raw = read_member(archive, member)
            weapon = first_turret(raw, filename, root)['Weapon1']
            check(isinstance(weapon, str) and weapon, f'vehicle_without_primary_weapon:{filename}')
            namespace = f'FactionItemList{faction + 1}:'
            matches = [ref for ref, item in catalog['items'].items()
                       if ref.startswith(namespace) and item['name'] == weapon]
            check(len(matches) == 1, f'unbound_mounted_weapon:{weapon}:{label}')
            p = catalog['definitions']['weapons'][weapon]['parameters']
            check(catalog['items'][matches[0]]['item_type'] == 'kWeapon'
                  and p['category'] in MOUNTED_WEAPON_CATEGORIES
                  and p['ammo_name'] in catalog['definitions']['hitscan_ammo'],
                  f'unsupported_mounted_weapon:{weapon}')
            check(weapon not in names, f'duplicate_mounted_weapon:{weapon}')
            names.append(weapon)
            rows.append({'faction': faction, 'properties_member': member, 'properties_sha256': sha(raw),
                         'turret': 'TurretProperties0', 'weapon': weapon, 'authored_ref': matches[0]})
        selection[usage] = names
        sources[usage] = {'registry_type': vehicle_type, 'variants': rows}
    return selection, {'vehicles_member': helpers['VEHICLES_MEMBER'], 'vehicles_member_sha256': sha(registry_raw),
                       'usages': sources}


def project_v212(catalog_bytes, armory_bytes, witness_bytes, archive_bytes, runtime_policy, mounted_usages=()):
    """The retail 2.12 path: every input must be the 2.12 source set's, and no v1.0 value is used."""
    V212 = source_sets.V212
    check_runtime_policy(runtime_policy)
    check(isinstance(mounted_usages, (list, tuple)) and len(set(mounted_usages)) == len(mounted_usages)
          and all(usage in MOUNTED_VEHICLES for usage in mounted_usages), 'invalid_mounted_usage')
    engine = source_sets.identity(V212, 'engine')
    archive_sha = source_sets.check(V212, 'game_archive', archive_bytes)
    catalog_sha = source_sets.check(V212, 'items', catalog_bytes)
    try:
        witnesses = parse(witness_bytes)
        check(witnesses.get('source_set') == V212, 'native witnesses are not for ' + V212)
        melee_section = native_matcher.witness_section(witnesses, engine, 'melee')
        bullet_section = native_matcher.witness_section(witnesses, engine, 'bullet')
        check(bullet_section['values'] == RANGED_FORMULA,
              'native_bullet_range_formula_differs_from_runtime')
        facing = melee_section['facing']
        check(facing['front_comparison'] == 'dot <= front_dot_threshold'
              and facing['back_comparison'] == 'dot > back_dot_threshold'
              and -1 <= facing['front_dot_threshold'] < facing['back_dot_threshold'] <= 1,
              'unsupported_native_melee_facing')
        catalog, armory = parse(catalog_bytes), parse(armory_bytes)
        check(catalog['schema_version'] == 2 and catalog['application_id'] == 20231,
              'unsupported_catalog_schema_or_application')
        check(catalog['build']['source_archive_sha256'] == archive_sha,
              'catalog is not extracted from the 2.12 game archive')
        from archive import Psarc
        archive = Psarc(archive_bytes)
        for name in RESOURCES:
            check(sha(read_member(archive, SCRIPTS + name)) == catalog['sources'][name]['sha256'],
                  'catalog_source_differs_from_archive:' + name)
        check(armory.get('schema_version') == 1 and armory.get('application_id') == 20231
              and armory.get('profile') in ARMORY_PROFILES and armory.get('engine_sha256') == engine,
              'armory is not the 2.12 Armory')
        by_ref = armory_binding(catalog, armory)
        kits = default_kits(armory)
        selection = derive_selection(catalog, by_ref, kits)
        mounted, mounted_sources = mounted_weapons(catalog, archive, list(mounted_usages))
        for group, usage in MOUNTED_GROUPS:
            if usage in mounted:
                selection[group] = mounted[usage]
        mounted_bullets = mounted_selection(selection)
        widened = []
        tables = Tables(catalog, by_ref, widened)
        bullets = tables.bullets(selection['bullets'], mounted_bullets)
        melee = tables.melee(selection['melee'])
        melee_direction = {key: facing[key] for key in ('front_dot_threshold', 'back_dot_threshold')}
        melee_direction.update(tables.melee_multipliers())
        grenades = tables.grenades(selection['grenades'])
        armor = tables.armor()
        body = tables.body()
        healing = tables.healing(selection['healing'])
        weapon_globals = catalog['resources']['weapons.lua']['parameters']['WeaponDataTable']
        angle_range = weapon_globals.get('MeleeAngleRange')

        used = {int(wire) for table in (bullets, melee, grenades, armor, healing) for wire in table}
        equipped = {v for _, items in kits for v in items if v is not None}
        unsupported = {str(wire): {'name': catalog['items'][ref]['name'], 'authored_ref': ref,
                                  'reason': 'No projected combat profile; retain existing equipment replication only.'}
                       for ref, wire in sorted(by_ref.items(), key=lambda pair: pair[1]) if wire in equipped - used}
        unangled = sorted(row['name'] for row in melee.values() if 'max_angle' not in row)
        return {'schema_version': 4, 'application_id': 20231,
                'status': 'retail bullets, owner-reported frag blasts and guaranteed healing ticks; live acceptance separate',
                'runtime_policy': runtime_policy,
                'authority': authority(),
                'provenance': {
                    'source_set': V212, 'catalog_sha256': catalog_sha, 'armory_sha256': sha(armory_bytes),
                    'armory_source_sha256': armory['source_sha256'],
                    'armory_profile': armory['profile'],
                    'binding_basis': '2.12 Armory wire IDs (ItemList bank order bound to the 2.12 engine); no native snapshot',
                    'engine_sha256': engine, 'source_archive_sha256': archive_sha,
                    'native_witnesses_sha256': sha(witness_bytes),
                    'native_map_sha256': witnesses.get('native_map_sha256'),
                    'native_places': {'melee': melee_section['places'], 'bullet': bullet_section['places']},
                    'runtime_policy_sha256': sha(encode(runtime_policy)),
                    'selection': {
                        'rule': SELECTION_RULE,
                        **{group: selection[group] for group in ('bullets', 'melee', 'grenades', 'healing')},
                        **{group: selection[group] for group, _ in MOUNTED_GROUPS if group in selection}},
                    'mounted_sources': mounted_sources,
                    'melee_policy': {'max_range_raised_to_effective_range': widened,
                                     'max_angle_not_authored': unangled,
                                     'authored_melee_angle_range': {
                                         'value': angle_range, 'file': 'weapons.lua',
                                         'pointer': '/parameters/WeaponDataTable/MeleeAngleRange'}},
                    'sources': {name: catalog['sources'][name] for name in RESOURCES},
                    'projector_sha256': sha(Path(__file__).read_bytes())},
                'bullets': bullets, 'melee': melee, 'melee_direction': melee_direction, 'grenades': grenades,
                'armor': armor, 'body': body, 'healing': healing, 'unsupported': unsupported,
                'limitations': [
                    'Item identities are the 2.12 Armory wire IDs (ItemList bank order bound to the 2.12 engine); no native snapshot or owner attestation.',
                    'The equipment selection is derived from the 2.12 Armory and class default kits (see provenance.selection); the server derives other character firearms from the item catalog.',
                    'Melee facing thresholds and the ordinary ranged falloff constants are re-read from the 2.12 engine through the native witnesses. Armor arithmetic, health normalization, complete native admission, indirect hooks and nonneutral state branches are not re-derived from the 2.12 engine.',
                    'The 2.12 engine reads no per-weapon melee max_angle (weapons.lua authors a global MeleeAngleRange instead); knives without an authored max_angle carry none.',
                    'Knives whose authored max_range is below their effective range are projected with max_range equal to the effective range (full damage inside it, none beyond).',
                    'Canonical retail CRC ammo tokens are candidates only; runtime ammo aliases and initialized ammo-list tokens remain unmeasured.',
                    'Projectile physics values are authored inputs; no native collision, bounce, gravity or integration formula is supplied.',
                    'Healing cadence is explicit external server policy; no exact native frame-loss behavior is claimed.',
                    'Medkit recipient sphere offset/radius are authored metadata only; no autonomous teammate admission is enabled.',
                    'Mounted primaries come from the first turret of each faction variant of the 2.12 vehicle registry type; seat poses and turret behaviour are separate.']}
    except (KeyError, TypeError, AttributeError, IndexError, UnicodeError) as exc:
        raise ValueError('malformed_projection_input:' + str(exc)) from exc


V1_INPUTS = ('catalog', 'bindings', 'bootstrap', 'bullet-witness', 'melee-witness', 'selection', 'runtime-policy')
V212_INPUTS = ('catalog', 'armory', 'native-witnesses', 'game-archive', 'runtime-policy')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source_sets.add_argument(parser)
    for name in sorted(set(V1_INPUTS + V212_INPUTS)):
        parser.add_argument('--' + name, type=Path)
    parser.add_argument('--mounted-usage', action='append', default=[], choices=sorted(MOUNTED_VEHICLES),
                        help='2.12: add the mounted primaries of this vehicle usage (repeatable)')
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    v212 = args.source_set == source_sets.V212
    wanted, other = (V212_INPUTS, V1_INPUTS) if v212 else (V1_INPUTS, V212_INPUTS)
    missing = [name for name in wanted if getattr(args, name.replace('-', '_')) is None]
    if missing:
        parser.error(f'{args.source_set} requires ' + ', '.join('--' + name for name in missing))
    extra = [name for name in other if name not in wanted and getattr(args, name.replace('-', '_')) is not None]
    if extra or (args.mounted_usage and not v212):
        parser.error(f'{args.source_set} does not take ' + ', '.join(
            ['--' + name for name in extra] + (['--mounted-usage'] if args.mounted_usage and not v212 else [])))
    try:
        inputs = [getattr(args, name.replace('-', '_')) for name in wanted]
        check(all(args.output.resolve() != path.resolve() for path in inputs), 'input_output_collision')
        raw = [path.read_bytes() for path in inputs]
        if v212:
            result = encode(project_v212(raw[0], raw[1], raw[2], raw[3], parse(raw[4]), args.mounted_usage))
        else:
            result = encode(project(*raw[:5], parse(raw[5]), parse(raw[6])))
        if args.check:
            check(args.output.read_bytes() == result, 'projection_differs')
        else:
            fd = os.open(args.output, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
            with os.fdopen(fd, 'wb') as stream:
                stream.write(result)
    except (ValueError, OSError) as exc:
        print(json.dumps({'projected': False, 'failure': str(exc)}), file=sys.stderr)
        return 1
    print(json.dumps({'projected': True, 'source_set': args.source_set, 'authority_enabled': ['melee_damage', 'bullet_damage', 'armor_reduction', 'body_damage', 'grenade_damage', 'healing_schedule'], 'check': args.check,
                      'output': str(args.output), 'output_sha256': sha(result)}))
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
