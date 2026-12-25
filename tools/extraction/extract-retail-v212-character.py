#!/usr/bin/env python3
"""Build private, source-bound 2.12 character catalogs: skills, progression and armory.

Reads the same exact engine and three effective resources as the bootstrap
extractor. It adds the 2.12 skill table (a tree of 160 skills linked by parent
skill, not the v1.0 Tiers), the Training-completion rule and an Armory that
grants the zero-cost starter skill and the equipment it awards, as v1.0 does.
No original inputs or generated catalogs belong in public Git.
"""
import argparse
import hashlib
import importlib.util
import json
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
_spec = importlib.util.spec_from_file_location('v212_bootstrap', HERE / 'extract-retail-v212-bootstrap.py')
bootstrap = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(bootstrap)

require, sha, encode, one, rows, value, enumeration = (bootstrap.require, bootstrap.sha, bootstrap.encode,
    bootstrap.one, bootstrap.rows, bootstrap.value, bootstrap.enumeration)

PROFILE = 'retail-v2.12-character'
FORMAT = 'mag-retail-v212-lobby-v1'
FACTIONS = ('Green', 'Black', 'Red')
MAX_SKILLS = 160  # Five 32-bit ownership words in the character record.
# The 2.12 Training-completion handler sets record flags |= 1 through the same flag setter as v1.0
# (statically matched in the selected engine); the completion mask is unchanged.
TRAINING_FLAG_MASK = 1
SUPPORTED = bootstrap.SourceSpec(PROFILE, bootstrap.SUPPORTED.engine, bootstrap.SUPPORTED.sources,
                                 bootstrap.SUPPORTED.bank_counts, bootstrap.SUPPORTED.item_count,
                                 bootstrap.SUPPORTED.weapon_count, bootstrap.SUPPORTED.level_count)
SKILL_COUNT = 160
POLICY = dict(initial_level=1, additional_skill_points=0, additional_leadership_points=0,
              authored_kits=3, wire_loadouts=5, update_id=1, starter_skills=[0],
              training_flag_mask=TRAINING_FLAG_MASK, training_rewards=True, gameplay_worlds=False)
QUALIFICATION = dict(kind='static-diagnostic', native_acceptance=False, residuals=[
    'Skill ordinals are authored vector positions; the client sends them as signed 16-bit values.',
    'Purchase rules (owned parent and prerequisite, level prerequisite, cost, faction availability, not owned) '
    'mirror the client purchase predicate plus points; original server-side policy was not recovered.',
    'Granting the zero-cost starter skill and its equipment at creation follows v1.0; native 2.12 creation is unobserved.',
    'Training completion mask and authored bonus are statically matched to v1.0; the 2.12 command-point bonus is not awarded.',
    'Level 1, additional points 0, three authored kits plus two cleared inventories and update IDs 1 are explicit local policies.'])


def token_vector(node, key):
    """A ztl::vector of util::Token: version 1, a count, then that many big-endian words."""
    if key not in node['fields']:
        return []
    field = node['fields'][key]
    require(field['type'] == 'ztl::vector', 'Unexpected equipment vector type.')
    raw = field['value']
    if isinstance(raw, list):
        require(not raw, 'Unexpected equipment vector element layout.')
        return []
    data = bytes.fromhex(raw)
    require(len(data) >= 8 and int.from_bytes(data[:4], 'big') == 1, 'Unsupported equipment vector header.')
    count = int.from_bytes(data[4:8], 'big')
    require(len(data) == 8 + 4 * count, 'Equipment vector count/length mismatch.')
    return [f'0x{int.from_bytes(data[8 + 4 * i:12 + 4 * i], "big"):08x}' for i in range(count)]


def item_tokens(headers):
    """Token -> wire ID for every assigned ItemList position (same identity rule as the bootstrap armory)."""
    result = {}
    for bank, entry in enumerate(rows(one(headers, 'ItemList'), 'factionItemLists', 'FactionItemList')):
        for ordinal, item in enumerate(rows(entry, 'items', 'ItemListData')):
            if 'id' in item['fields']:
                token = value(item, 'id', 'util::Token')
                require(token not in result, 'Duplicate assigned item token.')
                result[token] = ((bank << 10) | ordinal) + (50 if bank else 0)
    return result


def skills_catalog(headers, items_by_wire, base, level_count, skill_count=SKILL_COUNT):
    table = one(headers, 'MagCharacterSkillTable')
    source = rows(table, 'Skills', 'MagCharacterSkill')
    require(len(source) == skill_count and len(source) <= MAX_SKILLS, 'Unexpected skill table size.')
    fees = [value(row, 'Points') for row in rows(table, 'ReSpec', 'MagCharacterSkillReSpec')]
    require(fees and all(type(fee) is int and 0 <= fee <= 0xFFFFFFFF for fee in fees), 'Invalid authored respec fees.')
    ordinals = {}
    for ordinal, row in enumerate(source):
        token = value(row, 'SkillID', 'util::Token')
        require(token != '0x00000000' and token not in ordinals, 'Null or duplicate skill identity.')
        ordinals[token] = ordinal
    tokens = item_tokens(headers)
    skills, missing = [], {}
    for ordinal, row in enumerate(source):
        def link(key):
            linked = value(row, key, 'util::Token') if key in row['fields'] else '0x00000000'
            if linked == '0x00000000':
                return None
            require(linked in ordinals and ordinals[linked] != ordinal, 'Unresolved or self skill link: ' + key)
            return ordinals[linked]
        cost, level = value(row, 'Cost', 'int32'), value(row, 'LevelPrerequisite', 'int32')
        require(0 <= cost <= 255 and 0 <= level < level_count, 'Skill cost/level prerequisite out of range.')
        factions = []
        for faction, name in enumerate(FACTIONS):
            data = value(row, name, 'object')
            require(data['class'] == 'MagCharacterSkillData', 'Unexpected faction skill data.')
            available = value(data, 'Available', 'bool')
            bits = set()
            for equipment in token_vector(data, 'Equipment'):
                wire = tokens.get(equipment)
                if wire is None:  # Native award skips a token that names no item.
                    missing.setdefault(equipment, []).append(dict(skill=ordinal, faction=faction))
                    continue
                require(faction in items_by_wire[wire]['factions'], 'Skill equipment belongs to another faction.')
                bits.add(wire & 1023)
            factions.append(dict(available=available, equipment_bits=sorted(bits)))
        mainline = row['fields'].get('Mainline')
        skills.append(dict(ordinal=ordinal, skill_token=value(row, 'SkillID', 'util::Token'),
                           parent=link('ParentSkill'), prerequisite=link('SkillPrerequisite'),
                           level_prerequisite=level, cost=cost, category=enumeration(row, 'Category'),
                           skill_level=value(row, 'SkillLevel', 'uint32'),
                           mainline=bool(mainline['value']) if mainline else False, factions=factions))
    for skill in skills:  # Parent/prerequisite links must not form a cycle.
        seen, cursor = set(), skill['ordinal']
        while cursor is not None:
            require(cursor not in seen, 'Skill parent links form a cycle.')
            seen.add(cursor)
            cursor = skills[cursor]['parent']
    starter = skills[0]
    require(starter['cost'] == 0 and starter['parent'] is None and starter['prerequisite'] is None
            and all(row['available'] for row in starter['factions']), 'Unexpected starter skill row.')
    require(all(skill['cost'] > 0 for skill in skills[1:]), 'Only the starter skill may be free.')
    return dict(base, schema_version=3, rules='parent-tree', respec_fees=fees, skills=skills,
                equipment_tokens_without_item_ids=missing)


def render(inputs, spec=SUPPORTED, skill_count=SKILL_COUNT, extra=None):
    """Pure projection over the bootstrap projection; synthetic callers supply an explicit identity spec.
    ``extra`` maps further manifest roles to (file name, payload), such as the Supply Depot catalog."""
    produced = bootstrap.render(inputs, spec)
    armory = json.loads(produced['retail-v212-bootstrap-armory.json'])
    progression = json.loads(produced['retail-v212-bootstrap-progression.json'])
    base = {key: armory[key] for key in ('schema_version', 'application_id', 'profile', 'protocol_version',
                                         'engine_sha256', 'source_sha256')}
    by_wire = {row['wire_id']: row for row in armory['items']}
    skills = skills_catalog(inputs['headers'], by_wire, base, spec.level_count, skill_count)
    starter = skills['skills'][0]
    for faction in armory['factions']:
        kit_bits = set(faction['available_item_bits'])
        faction['available_item_bits'] = sorted(set(starter['factions'][faction['faction']]['equipment_bits']) | kit_bits)
        faction['skill_ids'] = [0]
    progression['training_completion'] = dict(completed_flag_mask=TRAINING_FLAG_MASK,
        evidence='2.12 engine Training-completion handler sets record flags |= 1 (static match to v1.0)')
    outputs, members = {}, {}
    for role, document in [('armory', armory), ('progression', progression), ('skills', skills)]:
        name = f'retail-v212-lobby-{role}.json'
        payload = encode(document)
        require(len(payload) <= 2 * 1024 * 1024, 'Normalized catalog exceeds runtime byte bound.')
        outputs[name] = payload; members[role] = dict(file=name, sha256=sha(payload))
    for role, (name, payload) in sorted((extra or {}).items()):
        require(role not in members and name not in outputs and name.startswith('retail-v212-lobby-'), 'Conflicting extra catalog.')
        outputs[name] = payload; members[role] = dict(file=name, sha256=sha(payload))
    manifest = dict(base, format=FORMAT, catalogs=members, policy=POLICY, qualification=QUALIFICATION)
    del manifest['schema_version']
    outputs['retail-v212-lobby-profile.json'] = encode(manifest)
    return outputs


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
    outputs = render(inputs)  # No filesystem mutation until all checks succeed.
    bootstrap.write_outputs(args.output_dir, outputs)
    print(json.dumps({'profile': SUPPORTED.name, 'outputs': {name: sha(data) for name, data in outputs.items()}}))


if __name__ == '__main__':
    main()
