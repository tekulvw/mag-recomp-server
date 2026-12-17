#!/usr/bin/env python3
"""Project native engine constants for a retail source set from a v1.0 -> 2.12 function map.

Offline only. Input is the 2.12 engine and a `native_matcher.py` map built against the same
engine. Every value is re-read from the engine at the mapped 2.12 place (TOC-relative loads are
re-resolved, semantic role guards re-checked) and must equal the map, so the map only supplies
locations. The output is a private witness document the projectors read for 2.12:
blast callback inputs, leadership consumer timings, melee facing thresholds, the ordinary bullet
falloff constants, the FRAGO default radius, the falling-damage consumer constants and the
vehicle-character collision operands, plus any section a target file declares (`sections`), whose
fields may also name matched functions (code witnesses: 2.12 bounds and code hashes).
A value without a confident 2.12 counterpart is reported as unmapped, never filled from v1.0.
"""
import argparse
import hashlib
import json
from pathlib import Path
import sys

TOOLS = Path(__file__).resolve().parent
sys.path.insert(0, str(TOOLS))
import native_matcher  # noqa: E402
import source_sets  # noqa: E402

MAP_LIMIT = 16 * 1024**2
ACCEPTED = ('exact', 'high', 'medium')
SECTIONS = {
    'blast': {'armor_rating_reduction': 'blast.armor_rating_reduction',
              'armor_prevention_reduction': 'blast.armor_prevention_reduction',
              'hit_location': 'blast.hit_location', 'damage_type': 'blast.damage_type'},
    'leadership': {'refresh_hold_ms': 'leadership.refresh_hold_ms',
                   'removal_grace_ms': 'leadership.removal_grace_ms'},
    'melee': {'front_dot_threshold': 'melee.front_dot_threshold',
              'back_dot_threshold': 'melee.back_dot_threshold'},
    'bullet': {'within_effective_scale': 'bullet.within_effective_scale',
               'beyond_max_scale': 'bullet.beyond_max_scale',
               'falloff_slope': 'bullet.falloff_slope', 'falloff_intercept': 'bullet.falloff_intercept'},
    'frago': {'default_radius': 'frago.default_radius'},
    'vehicle_collision': {'recent_exit_grace_ms': 'vehicle_collision.recent_exit_grace_ms',
                          'motion_freshness_ms': 'vehicle_collision.motion_freshness_ms',
                          'damage_type': 'vehicle_collision.damage_type',
                          'damage_source_type': 'vehicle_collision.damage_source_type',
                          'catastrophic_damage_hp': 'vehicle_collision.catastrophic_damage_hp',
                          'minimum_motion_interval_ms': 'vehicle_collision.minimum_motion_interval_ms'},
    'falling': {'minimum_damage_exclusive': 'falling.minimum_damage_exclusive',
                'jump_fall_state': 'falling.jump_fall_state', 'damage_type': 'falling.damage_type',
                'damage_source_type': 'falling.damage_source_type'},
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def reread(image, entry):
    """Re-read one mapped reference from the engine and check it against the map."""
    kind = entry['kind']
    if entry.get('v212_only') and kind == 'virtual_const':  # a class's vtable slot constant
        value, vtable, slot = native_matcher.virtual_const(image, entry['rtti_class'], entry['displacement'])
        require(native_matcher.hexa(vtable) == entry['v212_vtable'] and native_matcher.hexa(slot) == entry[
            'v212_slot_function'], f"{entry['name']}: vtable place differs")
        return value, {'rtti_class': entry['rtti_class'], 'displacement': entry['displacement'],
                       'v212_vtable': entry['v212_vtable'], 'v212_slot_function': entry['v212_slot_function']}
    if 'users' in entry:  # a data place reached through several instructions
        require(entry.get('consensus') is True and len(entry['v212_addresses']) == 1,
                f"{entry['name']}: no single 2.12 place")
        address = int(entry['v212_addresses'][0], 16)
        for user in entry['users']:
            if user.get('mapped'):
                require(image.toc_reference(int(user['v212_instruction'], 16)) == address,
                        f"{user['name']}: instruction does not reach the agreed place")
        value = native_matcher.data_value(image, address, kind)
        return value, {'v212_address': entry['v212_addresses'][0],
                       'v212_users': [u['v212_instruction'] for u in entry['users'] if u.get('mapped')]}
    instruction = int(entry['v212_instruction'], 16)
    value, target = native_matcher.Matcher.value(image, instruction, kind, entry)
    where = {'v212_instruction': entry['v212_instruction']}
    if target is not None:
        require(native_matcher.hexa(target) == entry['v212_address'], f"{entry['name']}: TOC place differs")
        where['v212_address'] = entry['v212_address']
    if entry.get('role'):
        require(native_matcher.guard(image, instruction, entry['role']), f"{entry['name']}: role does not hold")
    if entry.get('v212_only'):  # a 2.12-side role inside its scope, still the scope's only match
        scope = image.function(instruction)
        require(native_matcher.hexa(scope[0]) == entry['v212_scope_function']
                and [a for a in range(*scope, 4) if native_matcher.v212_role_holds(image, a, entry['v212_role'], scope)]
                == [instruction], f"{entry['name']}: 2.12 role does not hold")
        where.update(v212_scope_function=entry['v212_scope_function'], v212_role=entry['v212_role'])
    return value, where


def reread_function(image, entry):
    """Re-check a mapped function: its 2.12 bounds must still hold the recorded masked code."""
    bounds = entry['v212']
    start, end = int(bounds['start'], 16), int(bounds['end_exclusive'], 16)
    require(image.function(start) == (start, end), f"{entry['name']}: 2.12 function bounds differ")
    masked = native_matcher.sha(b''.join(native_matcher.struct.pack('>I', native_matcher.mask_relocations(w))
                                         for w in image.words(start, end)))
    require(masked == bounds['masked_sha256'], f"{entry['name']}: 2.12 function code differs from the map")
    value = {'start': bounds['start'], 'end_exclusive': bounds['end_exclusive'], 'masked_sha256': masked,
             'sha256': native_matcher.sha(image.read(start, end - start))}
    return value, {'v212_function': bounds['start'], 'v1_function': entry['v1']['start'],
                   'scores': entry.get('scores'), 'identical_bytes': entry.get('identical_bytes'),
                   'relocation_masked_equal': entry.get('relocation_masked_equal')}


def project(engine_raw, map_raw, set_name):
    require(set_name == source_sets.V212, 'Native witnesses are projected for the 2.12 source set only')
    engine_sha = source_sets.check(set_name, 'engine', engine_raw)
    mapping = json.loads(map_raw)
    require(mapping.get('format') == 'mag_native_function_map' and mapping.get('schema_version') == 1,
            'Expected a native function map')
    require(mapping['v212_elf_sha256'] == engine_sha
            and mapping['v1_elf_sha256'] == source_sets.identity(source_sets.V1, 'engine'),
            'Function map was built for different engines')
    image = native_matcher.Image(engine_raw)
    entries = {row['name']: row for row in mapping['references']}
    functions = {row['name']: row for row in mapping['functions']}
    extra = mapping.get('sections', {})
    require(isinstance(extra, dict) and not set(extra) & set(SECTIONS), 'Map sections collide with built-in ones')
    sections = {}
    for section, fields in {**SECTIONS, **extra}.items():
        values, places, unmapped, changed = {}, {}, [], []
        for field, name in fields.items():
            if name in functions:  # a code witness: the matched 2.12 function itself
                entry = functions[name]
                if entry.get('confidence') not in ACCEPTED or not entry.get('v212'):
                    unmapped.append(field)
                    continue
                values[field], where = reread_function(image, entry)
                places[field] = dict(where, method=entry.get('method'), confidence=entry['confidence'])
                continue
            entry = entries.get(name)
            if entry is None or not entry.get('mapped') or entry.get('confidence') not in ACCEPTED:
                unmapped.append(field)
                continue
            value, where = reread(image, entry)
            require(value == entry['v212_value'], f'{name}: engine value differs from the map')
            values[field] = value
            places[field] = dict(where, method=entry.get('method', 'data_consensus'),
                                 confidence=entry['confidence'])
            if value != entry['v1_value']:  # a 2.12-only place has no v1.0 value (None)
                changed.append({'field': field, 'v1_value': entry['v1_value'], 'v212_value': value})
        sections[section] = {'status': 'complete' if not unmapped else 'incomplete', 'values': values,
                             'unmapped': unmapped, 'changed_from_v1': changed, 'places': places}
    melee = sections['melee']
    if melee['status'] == 'complete':
        require(melee['values']['front_dot_threshold'] < melee['values']['back_dot_threshold'],
                'Melee facing thresholds out of order')
        # The role guards fix the meaning: dot <= front selects the front scalar (offset 208),
        # dot > back selects the back scalar (offset 216); everything else is the side scalar.
        melee['facing'] = dict(melee['values'], front_comparison='dot <= front_dot_threshold',
                               back_comparison='dot > back_dot_threshold',
                               side_comparison='all remaining finite dot values',
                               scalar_table_offsets={'front': 208, 'side': 212, 'back': 216})
    bullet = sections['bullet']
    if bullet['status'] == 'complete' and bullet['values'] == {
            'within_effective_scale': 1.0, 'beyond_max_scale': 0.0, 'falloff_slope': -0.5, 'falloff_intercept': 1.0}:
        bullet['ordinary_ranged_formula'] = (
            'base_character_damage * penetration * range_scale; scale=1 below effective; '
            'fma((distance-effective)/(max-effective),-0.5,1) below max; 0 otherwise')
    return {'schema_version': 1, 'format': 'mag_retail_native_witnesses', 'application_id': 20231,
            'source_set': set_name, 'retail_elf_sha256': engine_sha,
            'v1_elf_sha256': mapping['v1_elf_sha256'], 'native_map_sha256': sha(map_raw),
            'targets_sha256': mapping.get('targets_sha256'),
            'tools': {'matcher_sha256': sha((TOOLS / 'native_matcher.py').read_bytes()),
                      'projector_sha256': sha(Path(__file__).read_bytes())},
            'sections': sections,
            'limitations': [
                'Static file evidence: matched code, re-read constants and local control-flow roles; no execution.',
                'A section marked incomplete has no confident 2.12 counterpart for the listed fields.',
                'Function equivalence beyond the mapped places and their roles is not claimed.']}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source_sets.add_argument(parser)
    parser.add_argument('--retail-elf', type=Path, required=True)
    parser.add_argument('--native-map', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    try:
        require(args.output.resolve() not in {args.retail_elf.resolve(), args.native_map.resolve()},
                'Output must not replace an input')
        raw = native_matcher.read_bounded(args.retail_elf)
        result = project(raw, native_matcher.read_bounded(args.native_map, MAP_LIMIT), args.source_set)
        encoded = (json.dumps(result, indent=1, allow_nan=False) + '\n').encode()
        if args.check:
            require(args.output.read_bytes() == encoded, 'Native witnesses differ from reproduction')
        else:
            with args.output.open('xb') as stream:
                stream.write(encoded)
        print(json.dumps({'output': str(args.output), 'sha256': sha(encoded), 'check': args.check,
                          'incomplete': sorted(k for k, v in result['sections'].items()
                                               if v['status'] != 'complete')}))
    except (OSError, KeyError, ValueError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')


if __name__ == '__main__':
    main()
