#!/usr/bin/env python3
"""2.12 structure catalog sources shared by `extract-structure-catalog.py` and `extract-retail-catalogs.py`.

Behaviour (specified here, implemented below):
- Native health rules. The 2.12 engine marks a vehicle's damage stages as independent condition
  bits: light below one percentage of its maximum health, heavy below a second and critical below
  a third; health under a small floor counts as zero; a destroyed vehicle comes back once its
  health reaches the larger of its authored `RepairedHealthPct` and a fixed minimum percentage.
  These five numbers are engine constants. They come from the 2.12 native witnesses
  (`project-retail-native-witnesses.py`, section `struct_health`, targets in
  `native-targets/v212-wave3-struct.json`) and are re-read here from the 2.12 engine. The engine
  has two consumers of the floor and the three percentages (the health setter and the state
  refresh); both must agree, or the run stops.
- Emplacement rows. Every `vehicles.zpr` row whose faction variants are of class
  `VehicleClass_DefensiveEmplacement` is an emplacement. Each 2.12 row type must be a known one
  (`DefensiveEmplacement`, `IFV_Spawn`, `IFV_DefensiveEmplacement`) and every faction variant's
  properties file must exist in the archive; anything else stops the run instead of being skipped.
- Repair tool. The repair kit's wire item ID is the 2.12 Armory's wire ID for the one authored
  item reference whose definition is the repair kit.
"""
import json

import native_matcher
import source_sets

WITNESS_SECTION = 'struct_health'
EMPLACEMENT_CLASS = 'VehicleClass_DefensiveEmplacement'
V212_EMPLACEMENT_TYPES = ('DefensiveEmplacement', 'IFV_Spawn', 'IFV_DefensiveEmplacement')
FACTIONS = ('Faction_Green', 'Faction_Black', 'Faction_Red')
# The shared members a structure catalog reads besides the emplacement properties files.
SHARED_MEMBERS = ('scripts/vehicles.zpr', 'scripts/vehicle_damagemodel.lua', 'scripts/vehicle_collision_info.lua',
                  'scripts/active_items.lua', 'scripts/character_skills.zpr',
                  'settings/mag_game_settings.lua', 'settings/gameproperties.zpr')
ARMORY_PROFILES = ('retail-v2.12-bootstrap', 'retail-v2.12-character')
FLOAT_FIELDS = ('dead_below_health', 'light_condition_percent', 'heavy_condition_percent',
                'critical_condition_percent', 'minimum_rebuilt_health_percent',
                'refresh_dead_below_health', 'refresh_light_condition_percent',
                'refresh_heavy_condition_percent', 'refresh_critical_condition_percent')
CODE_FIELDS = ('set_health_code', 'state_refresh_code', 'damage_properties_code')


def require(condition, message):
    if not condition:
        raise ValueError(message)


def native_rules(engine_raw, witnesses_raw):
    """The 2.12 structure `native_rules` object, every value re-read from the 2.12 engine."""
    engine = source_sets.check(source_sets.V212, 'engine', engine_raw)
    witnesses = json.loads(witnesses_raw)
    require(witnesses.get('source_set') == source_sets.V212, 'native witnesses are not for ' + source_sets.V212)
    row = native_matcher.witness_section(witnesses, engine, WITNESS_SECTION)
    require(set(row['values']) == set(FLOAT_FIELDS + CODE_FIELDS), 'unexpected struct_health witness fields')
    image = native_matcher.Image(engine_raw)
    values, places = {}, {}
    for field in FLOAT_FIELDS:
        place = row['places'][field]
        value, target = native_matcher.Matcher.value(image, int(place['v212_instruction'], 16), 'toc_f32', {})
        require(native_matcher.hexa(target) == place['v212_address'],
                'native witness place differs in the 2.12 engine: ' + field)
        require(value == row['values'][field], 'native witness disagrees with the 2.12 engine: ' + field)
        values[field] = value
        places[field] = {'v212_instruction': place['v212_instruction'], 'v212_address': place['v212_address'],
                         'confidence': place['confidence']}
    for field in CODE_FIELDS:
        code = row['values'][field]
        start, end = int(code['start'], 16), int(code['end_exclusive'], 16)
        require(image.function(start) == (start, end)
                and native_matcher.sha(image.read(start, end - start)) == code['sha256'],
                'native witness code differs in the 2.12 engine: ' + field)
        places[field] = {'v212_function': code['start'], 'end_exclusive': code['end_exclusive'],
                         'sha256': code['sha256'], 'confidence': row['places'][field]['confidence']}
    for name in ('dead_below_health', 'light_condition_percent', 'heavy_condition_percent',
                 'critical_condition_percent'):
        require(values[name] == values['refresh_' + name], 'the two 2.12 consumers disagree on ' + name)
    thresholds = [values['light_condition_percent'], values['heavy_condition_percent'],
                  values['critical_condition_percent']]
    require(100 > thresholds[0] > thresholds[1] > thresholds[2] > 0
            and 0 < values['dead_below_health'] <= 1023.75
            and 0 < values['minimum_rebuilt_health_percent'] <= 100, 'invalid 2.12 structure native rules')
    return {'health_condition_threshold_percent': thresholds,
            'dead_below_health': values['dead_below_health'],
            'minimum_rebuilt_health_percent': values['minimum_rebuilt_health_percent'],
            'original_elf_sha256': engine, 'source_set': source_sets.V212,
            'native_witnesses_sha256': native_matcher.sha(witnesses_raw), 'witness_section': WITNESS_SECTION,
            'places': places,
            'semantics': {'conditions': 'bit0 health percent < light, bit1 < heavy, bit2 < critical',
                          'dead_below_health': 'health below this is set to zero',
                          'minimum_rebuilt_health_percent': 'a destroyed vehicle recovers at '
                                                            'max(RepairedHealthPct, this) percent'}}


def emplacement_rows(vehicles):
    """(row key, type, [(faction, vehicle data)]) of every emplacement-class row; unknown types stop the run."""
    rows = []
    for key, wrapper in vehicles['VehicleTable']['Vehicle_Types'].items():
        row = wrapper['VehicleTypeData']
        variants = [(faction, vehicle['VehicleData'])
                    for faction, faction_key in enumerate(FACTIONS) if faction_key in row
                    for vehicle in row[faction_key]['Vehicle_Data'].values()]
        classes = {vehicle.get('Class') for _, vehicle in variants}
        if EMPLACEMENT_CLASS not in classes and 'Emplacement' not in row['Type']:
            continue
        require(classes == {EMPLACEMENT_CLASS}, f'emplacement row {key} mixes vehicle classes')
        require(row['Type'] in V212_EMPLACEMENT_TYPES,
                f'unsupported 2.12 emplacement type {row["Type"]} ({key})')
        require(sorted({faction for faction, _ in variants}) == [0, 1, 2]
                and len(variants) == 3, f'emplacement row {key} lacks a faction variant')
        rows.append((key, row['Type'], variants))
    require(rows, 'no emplacement rows')
    return rows


def properties_members(vehicles):
    """Archive members (relative to the scripts root) of every emplacement properties file."""
    return sorted({'scripts/vehicle/' + vehicle['PropertiesFileName']
                   for _, _, variants in emplacement_rows(vehicles) for _, vehicle in variants})


def profiles(vehicles, resources, prefix):
    """Faction profiles of every emplacement row; `prefix` maps a scripts member to a catalog key."""
    result = []
    for key, kind, variants in emplacement_rows(vehicles):
        for faction, vehicle in variants:
            source = prefix('scripts/vehicle/' + vehicle['PropertiesFileName'])
            require(source in resources, 'unresolved authored emplacement properties ' + source)
            props = resources[source].get('DefensiveEmplacementProperties')
            require(isinstance(props, dict) and isinstance(props.get('DamageProperties'), dict),
                    'emplacement properties without DamageProperties ' + source)
            result.append({'faction': faction, 'vehicle_type': kind, 'vehicle_row': key,
                           'name': vehicle['Name'], 'model': vehicle['ModelFileName'],
                           'properties_source': source, 'damage_properties': props['DamageProperties']})
    return result


def repair_wire_id(items, armory_raw):
    """The repair kit's wire item ID from the 2.12 Armory."""
    armory = json.loads(armory_raw)
    require(armory.get('schema_version') == 1 and armory.get('application_id') == 20231
            and armory.get('profile') in ARMORY_PROFILES
            and armory.get('engine_sha256') == source_sets.identity(source_sets.V212, 'engine'),
            'armory is not the 2.12 Armory')
    refs = [ref for ref, row in items['items'].items()
            if row['definition'] == {'group': 'active_items', 'name': 'repairkit'}]
    require(len(refs) == 1, 'repairkit must have exactly one authored item reference')
    wires = [row['wire_id'] for row in armory['items'] if row['authored_ref'] == refs[0]]
    require(len(wires) == 1 and type(wires[0]) is int and 0 <= wires[0] < 1024,
            'the 2.12 Armory does not bind the repair kit')
    return wires[0], refs[0]
