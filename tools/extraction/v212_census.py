#!/usr/bin/env python3
"""Read the 2.12 pool-census binding layers the objective and spawn projectors consume.

The F3 census records, per map and row, which 2.12 client slot each authored objective and
spawn point received. tools/extraction/join-v212-pool-census.py joins census documents with
2.12 authored catalogs and writes the binding layers read here:

- `mag_v212_objective_slot_bindings`: objective token -> 2.12 slot (family 13), trigger index
  order, Sim order (`ordered_tokens`) and, with a mission-start phase, the startup mapping;
- `mag_v212_spawn_pool_bindings`: spawn token -> 2.12 slot (family 39) and pool position,
  squads, and the authored forward-spawn links joined to both slots. A spawn `index` is the
  client's SpawnPoint index when the census reports one (`index_basis: point_index`), else
  the family-39 slot;
- vehicle links (`aircraft` of `mag_v212_domination_core_bindings`, `vehicles` of
  `mag_v212_acquisition_vehicle_bindings`): spawn token -> the census ground (family 1) slot of the
  vehicle it created. That slot is the worker's vehicle index (below 32).

Every layer must name the 2.12 engine and the census qualification. A v1.0 capture or proof is
never a layer, and nothing missing is filled from v1.0 or from authored order: a projector
refuses instead. Indices are the 2.12 client slots; projectors keep them as the server's own
object and spawn indices (the family byte is the protocol boundary's business).
"""

import hashlib
import json
from pathlib import Path
import re
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import source_sets  # noqa: E402

OBJECTIVE_LAYER = 'mag_v212_objective_slot_bindings'
SPAWN_LAYER = 'mag_v212_spawn_pool_bindings'
CORE_LAYER = 'mag_v212_domination_core_bindings'
ACQUISITION_VEHICLE_LAYER = 'mag_v212_acquisition_vehicle_bindings'
JOINER = 'tools/extraction/join-v212-pool-census.py'
QUALIFICATION = source_sets.V212_POOL_CENSUS
SPAWN_INDEX_BASIS = source_sets.V212_SPAWN_INDEX_BASIS
# A census without SpawnPoint indices keys points by family-39 slot.
INDEX_BASES = {'slot': SPAWN_INDEX_BASIS, 'point_index': 'v212_pool_census_point_index'}
OBJECTIVE_FAMILY = 13
SPAWN_FAMILY = 39
GROUND_FAMILY = 1
HELO_FAMILY = 2
# A ground vehicle index is its census ground slot; the worker keeps 32 ground indices
# (`Creation::validate_common`), so a slot past them is refused, never renumbered.
GROUND_SLOT_LIMIT = 32
POOL_CAPACITY = 128
LAYER_LIMIT = 8 * 1024**2
TOKEN = re.compile('0x[0-9a-f]{8}')
DIGEST = re.compile('[0-9a-f]{64}')


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def parse(raw, label):
    require(len(raw) <= LAYER_LIMIT, f'{label} exceeds input bound')

    def unique_keys(pairs):
        result = {}
        for key, value in pairs:
            require(key not in result, f'Duplicate JSON key {key} in {label}')
            result[key] = value
        return result

    return json.loads(raw, object_pairs_hook=unique_keys)


def token(value, label):
    """A census hex token ("0x" and eight lower-case digits, never null) as an integer."""
    require(isinstance(value, str) and TOKEN.fullmatch(value) is not None, f'Invalid {label} token')
    parsed = int(value, 16)
    require(parsed != 0, f'Null {label} token')
    return parsed


def index(value, label, limit=POOL_CAPACITY):
    require(type(value) is int and 0 <= value < limit, f'Invalid {label}')
    return value


def packed(value, family, slot, label):
    expected = family << 24 | 0x800000 | slot
    require(isinstance(value, str) and TOKEN.fullmatch(value) is not None and int(value, 16) == expected,
            f'{label} packed ID does not match family {family} slot {slot}')
    return expected


def v1_identities():
    return {row['sha256'] for row in source_sets.get(source_sets.V1)['roles'].values()}


def check_source(layer, expected_format, map_name):
    """Validate the common layer envelope; return the source block."""
    require(isinstance(layer, dict) and layer.get('format') == expected_format
            and type(layer.get('schema_version')) is int and layer['schema_version'] == 1,
            f'Expected a {expected_format} layer')
    require(layer.get('map_name') == map_name, f'Binding layer is for {layer.get("map_name")!r}, not {map_name!r}')
    row = layer.get('row')
    require(isinstance(row, dict) and isinstance(row.get('mode'), str), 'Binding layer has no census row')
    source = layer.get('source')
    require(isinstance(source, dict), 'Binding layer has no source block')
    require(source.get('engine_sha256') == source_sets.identity(source_sets.V212, 'engine'),
            'Binding layer is not from the 2.12 engine')
    require(source.get('qualification') == QUALIFICATION and source.get('joiner') == JOINER,
            'Binding layer is not a 2.12 pool census join')
    census = source.get('census_sha256')
    require(isinstance(census, list) and census
            and all(isinstance(d, str) and DIGEST.fullmatch(d) for d in census)
            and len(set(census)) == len(census), 'Binding layer names no census documents')
    authored = source.get('authored_sha256')
    require(isinstance(authored, dict) and authored
            and all(isinstance(values, list) and values
                    and all(isinstance(d, str) and DIGEST.fullmatch(d) for d in values)
                    for values in authored.values()),
            'Binding layer names no authored inputs')
    foreign = v1_identities() & {*census, *(d for values in authored.values() for d in values)}
    require(not foreign, 'Binding layer names a v1.0 input')
    return source


def sorted_by(rows, key, label):
    require(isinstance(rows, list), f'Expected a {label} list')
    keys = [row[key] for row in rows]
    require(keys == sorted(keys), f'{label} list is not sorted by {key}')
    return rows


def unauthored(rows, family, taken, label):
    """Script-created or dynamic pool entries: they hold slots but no authored identity."""
    require(isinstance(rows, list), f'Expected a {label} list')
    key = lambda row: row['object_index'] if 'object_index' in row else row['index']  # noqa: E731
    slots = [key(row) for row in rows]
    require(slots == sorted(slots), f'{label} list is not sorted by slot')
    result = []
    for row in rows:
        slot = index(key(row), f'{label} slot')
        require(slot not in taken, f'Duplicate {label} slot {slot}')
        taken.add(slot)
        packed(row['packed_id'], family, slot, label)
        # `unknown`: the census could not tell script from dynamic creation; such a row may keep a token.
        require(row.get('created_by') in ('script', 'dynamic', 'unknown'), f'Invalid {label} creator')
        result.append(slot)
    return result


def objective_slots(raw, map_name):
    """Read a `mag_v212_objective_slot_bindings` layer for one map."""
    layer = parse(raw, 'objective binding layer')
    source = check_source(layer, OBJECTIVE_LAYER, map_name)
    require(layer.get('client_entity_family') == OBJECTIVE_FAMILY, 'Objective layer is not family 13')
    objects, slots, triggers, holders = {}, set(), set(), {}
    for row in sorted_by(layer['objects'], 'object_index', 'objective'):
        name = token(row['token'], 'objective')
        slot = index(row['object_index'], 'objective slot')
        require(name not in objects and slot not in slots, 'Duplicate objective token or slot')
        packed(row['packed_id'], OBJECTIVE_FAMILY, slot, 'Objective')
        require(isinstance(row.get('class'), str) and row['class'], 'Objective class missing')
        ordered = []
        # A trigger 2.12 links to more than one objective is listed under each, and named in
        # `shared_triggers` by every objective but the one it is authored under.
        shared = {token(item['token'], 'shared trigger'): token(item['authored_owner'], 'trigger owner')
                  for item in row.get('shared_triggers') or []}
        for position, trigger in enumerate(row.get('triggers', [])):
            trigger_token = token(trigger['token'], 'trigger')
            require(index(trigger['trigger_index'], 'trigger index', 255) == position
                    and trigger_token not in ordered, 'Trigger indices must be unique and contiguous per objective')
            triggers.add(trigger_token)
            holders.setdefault(trigger_token, []).append((name, shared.get(trigger_token)))
            ordered.append(trigger_token)
        require(set(shared) <= set(ordered), 'A shared trigger is not in its objective\'s trigger list')
        objects[name] = {'token': name, 'object_index': slot, 'class': row['class'], 'triggers': ordered,
                         'shared_triggers': shared}
        slots.add(slot)
    require(objects, 'Objective layer binds no objectives')
    for trigger_token, rows in holders.items():
        owners = [holder for holder, owner in rows if owner is None]
        require(len(owners) == 1 and all(owner in (None, owners[0]) for _, owner in rows),
                f'Trigger 0x{trigger_token:08x} is listed by several objectives without a single authored owner')
    require(not (triggers & set(objects)), 'A trigger token is bound as an objective')
    unbound = {token(value, 'unbound objective') for value in layer.get('unbound_authored_tokens', [])}
    require(not (unbound & set(objects)), 'An objective is both bound and unbound')
    extra = unauthored(layer.get('unauthored_entries', []), OBJECTIVE_FAMILY, slots, 'unauthored objective')
    ordered = layer.get('ordered_tokens')
    if ordered is not None:
        ordered = [token(value, 'ordered objective') for value in ordered]
        require(sorted(ordered) == sorted(objects), 'ordered_tokens is not a permutation of the bound objectives')
    return {'layer': layer, 'sha256': sha(raw), 'source': source, 'objects': objects, 'unbound': unbound,
            'unauthored_slots': extra, 'ordered_tokens': ordered, 'startup': startup(layer.get('startup'), objects)}


def state(value, label):
    # 2.12 objective state index: 0..13 (decoded from the 2.12 client).
    require(type(value) is int and 0 <= value <= 13, f'Invalid {label} network state')
    return value


def startup(block, objects):
    """The observed startup mapping, or None when the census had no mission-start phase."""
    if block is None:
        return None
    mapping = block['desired_mapping']
    # Authored starts the mode's scripts moved to more than one state are listed, not mapped; an
    # objective with such a start has no expected state here, and a consumer that needs one refuses.
    conflicts = block.get('conflicting_initial_states') or {}
    require(isinstance(conflicts, dict) and all(re.fullmatch('[0-9]+|inactive', key) for key in conflicts),
            'Invalid conflicting startup states')
    require(isinstance(mapping, dict) and (mapping or conflicts)
            and all(re.fullmatch('[0-9]+', key) for key in mapping), 'Invalid startup desired mapping')
    desired = {int(key): state(value, 'desired') for key, value in mapping.items()}
    inactive = block['initializer_network_state_request']
    inactive = None if inactive is None else state(inactive, 'initializer')
    observed = {}
    for row in block['observed']:
        name = token(row['token'], 'startup objective')
        require(name in objects and name not in observed, 'Startup row names an unbound or repeated objective')
        authored = row['authored_initial_state']
        require((authored is None or (type(authored) is int and authored >= 0))
                and row['authored_active'] in (True, False, None), 'Invalid authored startup state')
        after = state(row['mission_started_state'], 'mission-start')
        state(row['level_loaded_state'], 'level-loaded')
        # The layer's mapping must be what was observed; contradictions are refused, not resolved.
        expected = (desired.get(authored) if row['authored_active'] is True
                    else inactive if row['authored_active'] is False else None)
        require(expected is None or expected == after,
                f'Startup mapping contradicts the observed state of {row["token"]}')
        observed[name] = row
    require(set(observed) == set(objects), 'Startup rows do not cover every bound objective')
    return {'desired': desired, 'inactive': inactive, 'observed': observed,
            'conflicts': {key: list(value) for key, value in conflicts.items()}}


def spawn_pool(raw, map_name):
    """Read a `mag_v212_spawn_pool_bindings` layer for one map.

    `index` is the spawn catalog index: the SpawnPoint index the client reported
    (`index_basis: point_index`) or, without one, the family-39 slot (`index_basis: slot`).
    """
    layer = parse(raw, 'spawn binding layer')
    source = check_source(layer, SPAWN_LAYER, map_name)
    basis = layer.get('index_basis')
    require(layer.get('client_entity_family') == SPAWN_FAMILY and basis in INDEX_BASES
            and layer.get('pool_order_equals_index') in (True, False, None)
            and layer.get('squad_basis') in (None, 'census', 'authored_formula'),
            'Spawn layer is not a family-39 index layer')
    extra = unauthored(layer.get('unauthored_entries', []), SPAWN_FAMILY, set(), 'unauthored spawn')
    points, indices, slots, positions = {}, set(), set(extra), set()
    for row in sorted_by(layer['points'], 'index', 'spawn point'):
        name = token(row['token'], 'spawn')
        point_index = index(row['index'], 'spawn index')
        slot = index(row['slot'], 'spawn slot', 0x800000)
        position = row.get('pool_position')
        position = None if position is None else index(position, 'spawn pool position', 0x800000)
        require(name not in points and point_index not in indices and slot not in slots
                and (position is None or position not in positions),
                'Duplicate spawn token, index, slot or pool position')
        require(basis == 'point_index' or point_index == slot, 'Slot-basis spawn index differs from its slot')
        packed(row['packed_id'], SPAWN_FAMILY, slot, 'Spawn')
        require(row.get('active') in (True, False, None), 'Invalid spawn active flag')
        points[name] = {'token': name, 'index': point_index, 'slot': slot, 'pool_position': position,
                        'active': row.get('active')}
        indices.add(point_index)
        slots.add(slot)
        if position is not None:
            positions.add(position)
    require(points, 'Spawn layer binds no points')
    # The census may not record the spawn manager's pool order; then every position is unknown.
    known = [p['pool_position'] is not None for p in points.values()]
    require(all(known) or not any(known), 'Spawn pool positions must be given for every point or none')
    require(all(position < len(points) + len(extra) for position in positions),
            'Spawn pool positions exceed the pool entries')
    require(layer['pool_order_equals_index'] == (None if not any(known) else not extra and all(
        p['index'] == p['pool_position'] for p in points.values())),
            'pool_order_equals_index contradicts the recorded pool positions')
    unbound = {token(value, 'unbound spawn') for value in layer.get('unbound_authored_tokens', [])}
    require(not (unbound & set(points)), 'A spawn point is both bound and unbound')
    squads, addresses = {}, set()
    for row in layer.get('squads', []):
        team, platoon, squad = (index(row[key], key, limit) for key, limit in
                                (('team', 2), ('platoon', 4), ('squad', 4)))
        client = index(row['squad_index'], 'squad slot', 0x800000)
        require(client not in squads and (team, platoon, squad) not in addresses, 'Duplicate census squad')
        addresses.add((team, platoon, squad))
        members = [None if value is None else token(value, 'squad spawn') for value in row['points']]
        listed = [index(value, 'squad member index') for value in row['available']]
        require(len(listed) == len(members) and all(
            name is None or (name in points and points[name]['index'] == value)
            for name, value in zip(members, listed)), 'Census squad members disagree with the spawn indices')
        zero = row.get('category_zero')
        require(zero is None or index(zero, 'category-zero spawn') in listed,
                'Census squad category-zero point is outside the squad')
        squads[client] = {'address': 16 * team + 4 * platoon + squad, 'team': team, 'platoon': platoon,
                          'squad': squad, 'points': [name for name in members if name is not None],
                          'members': listed, 'category_zero': zero,
                          'initial_objective_index': row.get('initial_objective_index')}
    forward = []
    for row in layer.get('forward_spawns', []):
        spawn = token(row['spawn_token'], 'forward spawn')
        require(spawn in points and points[spawn]['index'] == index(row['spawn_point_index'], 'forward spawn index'),
                'Forward spawn link disagrees with the spawn indices')
        members = [index(value, 'forward squad slot', 0x800000) for value in row['squad_indices']]
        require(all(value in squads and spawn in squads[value]['points'] for value in members),
                'Forward spawn squads do not list the spawn point')
        fsp_type = row.get('fsp_type')
        require(fsp_type is None or (type(fsp_type) is int and 0 <= fsp_type <= 255), 'Invalid FSP type')
        forward.append({'objective_token': token(row['objective_token'], 'forward objective'),
                        'objective_index': index(row['objective_index'], 'forward objective slot'),
                        'spawn_token': spawn, 'spawn_point_index': row['spawn_point_index'],
                        'squads': [squads[value]['address'] for value in members], 'fsp_type': fsp_type})
    return {'layer': layer, 'sha256': sha(raw), 'source': source, 'basis': basis,
            'squad_basis': layer.get('squad_basis'), 'points': points,
            'unbound': unbound, 'unauthored_slots': extra,
            'squads': {row['address']: row for row in squads.values()}, 'forward_spawns': forward}


def ground_links(rows, label='vehicle link'):
    """The ground (family 1) entries of a census vehicle link list, by spawn point token.

    `rows` is a core layer's `aircraft` or an Acquisition vehicle layer's `vehicles`: one row per
    vehicle the census linked to the spawn point that created it. Helo (family 2) rows are skipped.
    Returns {spawn token: {'slot', 'spawn_point_index', 'packed_id', 'vehicle_type_token'}} where
    the slot is the vehicle's census ground slot (its vehicle index) and the type is None when the
    census did not record one. A census that names a slot or a spawn point twice, gives a slot past
    the worker's ground index range, or a packed ID that is not family 1 at that slot is refused.
    """
    require(isinstance(rows, list), f'Expected a {label} list')
    result, slots = {}, set()
    for row in rows:
        require(isinstance(row, dict) and row.get('family') in (GROUND_FAMILY, HELO_FAMILY),
                f'Unexpected {label} family')
        if row['family'] != GROUND_FAMILY:
            continue
        slot = index(row['slot'], 'census ground slot', GROUND_SLOT_LIMIT)
        packed(row['packed_id'], GROUND_FAMILY, slot, 'Ground')
        point = token(row['point_token'], 'ground spawn')
        require(point not in result, f'Two census ground vehicles name the spawn point {row["point_token"]}')
        require(slot not in slots, f'Two census ground vehicles hold the ground slot {slot}')
        vehicle_type = row.get('vehicle_type_token')
        result[point] = {'slot': slot, 'spawn_point_index': index(row['spawn_point_index'], 'ground spawn index'),
                         'packed_id': row['packed_id'],
                         'vehicle_type_token': None if vehicle_type is None else token(vehicle_type, 'vehicle type')}
        slots.add(slot)
    return result


def vehicle_links(raw, map_name, layer_format):
    """Read the vehicle links of a Domination core layer or an Acquisition vehicle layer."""
    require(layer_format in (CORE_LAYER, ACQUISITION_VEHICLE_LAYER), 'Not a vehicle link layer')
    layer = parse(raw, 'vehicle binding layer')
    source = check_source(layer, layer_format, map_name)
    mode = 'domination' if layer_format == CORE_LAYER else 'acquisition'
    require(layer['row'].get('mode') == mode, f'Vehicle layer row is not {mode.capitalize()}')
    rows = layer.get('aircraft' if layer_format == CORE_LAYER else 'vehicles')
    return {'layer': layer, 'sha256': sha(raw), 'source': source, 'ground': ground_links(rows)}


def same_census(left, right):
    """Two layers joined from the same census documents of the same row."""
    require(sorted(left['source']['census_sha256']) == sorted(right['source']['census_sha256'])
            and left['layer']['row'] == right['layer']['row'],
            'Vehicle and spawn layers come from different censuses')


def spawn_index_basis(binding):
    """The spawn catalog `runtime_indices_basis` string for a layer's index basis."""
    return INDEX_BASES[binding['basis']]


def provenance(binding):
    """The compact record a projected catalog keeps of the layer it was bound with."""
    source = binding['source']
    return {'layer_sha256': binding['sha256'], 'format': binding['layer']['format'],
            'engine_sha256': source['engine_sha256'], 'census_sha256': list(source['census_sha256']),
            'qualification': QUALIFICATION, 'joiner': JOINER}
