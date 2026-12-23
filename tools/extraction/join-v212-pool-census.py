#!/usr/bin/env python3
"""Join a 2.12 client pool census with 2.12 authored catalogs into worker binding layers.

A pool census (`mag_v212_pool_census_bindings`) records, for one map and one row of the 2.12
client, the live entries of each entity family: slot, packed ID and authored instance token (the
name token the engine copies from the creating ObjectCreationInfo). The client's normaliser
(mag-recomp `tools/v212_pool_census.py`) writes one file per row label and trigger: a `settled`
file (after the map load) and optionally a `request` file (mid-match vehicles); the joiner groups
a row's files. Its richer draft form (phases, network states, squads, pool order) is also read. The authored catalogs say which tokens exist and how they are linked (objective
triggers, forward-spawn links, squad spawn lists, supply placements, field hospitals). The joiner
checks the two against each other and writes the binding layers the 2.12 projectors read in place
of the v1.0 native binding captures:

- `mag_v212_objective_slot_bindings`: objective token -> slot, trigger order, Sim order and the
  startup state mapping observed across mission start;
- `mag_v212_spawn_pool_bindings`: spawn token -> slot and pool position, squad point lists and the
  forward-spawn contract;
- `mag_v212_supply_bindings`: static supply slots with their allocation order;
- `mag_v212_domination_core_bindings`: mission start, Sim schedule, platoon slots and pose indexes
  (Domination rows only).

Ground vehicles (1), helos (2), emplacements and hospitals (14) and turrets (21) never become a
binding: our own server creates the first three and names their index, and the client creates the
turrets for them, so a census of those families only reads our own numbering back. Every layer
lists what was seen under `server_created`, with a check that each entry carries the name the
client gives a server-created object (`Vehicle<object ID>`), and the spawn layer lists which spawn
point each one is linked to (`server_links`). Their numbers come from `v212_vehicle_slots.py`.

Every input must come from the 2.12 source set: the census names the 2.12 engine, and an authored
input that carries a v1.0 identity is refused. Nothing is inferred: a missing census field leaves
the derived field out or fails, it is never filled from another build.

Only identities, slots, tokens and states are handled; no game file is read.
"""
import argparse
import hashlib
import json
import math
from pathlib import Path
import re
import sys
import zlib

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'tools/extraction'))
import source_sets  # noqa: E402
import v212_mission_start  # noqa: E402

CENSUS_FORMAT = 'mag_v212_pool_census_bindings'
QUALIFICATION = 'v212_pool_census'
CONTENT_LEVEL = 489979
ENGINE_SHA = source_sets.identity(source_sets.V212, 'engine')
GAME_ARCHIVE_SHA = source_sets.identity(source_sets.V212, 'game_archive')
HANDLE_FLAG = 0x800000
INPUT_LIMIT = 64 * 1024**2
# `mission_late`: a later timed snapshot (the client takes them at +15 s and +60 s after settle).
PHASES = ('level_loaded', 'mission_started', 'mission_late', 'first_spawn_wave')
MODES = ('sabotage', 'acquisition', 'domination', 'escalation', 'interdiction')
# `unknown`: the client normaliser does not say how an entity was created (every row has a token).
CREATORS = ('level_load', 'script', 'dynamic', 'unknown')
FAMILY = {'ground': 1, 'helo': 2, 'squad': 9, 'platoon': 11, 'objective': 13, 'emplacement': 14,
          'turret': 21, 'spawn': 39, 'supply': 45}
FAMILY_NAME = {number: name for name, number in FAMILY.items()}
REQUIRED_FAMILIES = ('objective', 'spawn')
# The client normaliser (mag-recomp tools/v212_pool_census.py) names families by kind and modes short.
CLIENT_KINDS = {1: 'ground_vehicle', 2: 'helo_vehicle', 3: 'character', 13: 'objective',
                14: 'defensive_emplacement', 21: 'turret', 39: 'spawn_point', 45: 'supply_point'}
CLIENT_MODES = {'sab': 'sabotage', 'acq': 'acquisition', 'dom': 'domination', 'esc': 'escalation', 'int': 'interdiction'}
CLIENT_PHASES = {'settled': 'level_loaded', 'request': 'first_spawn_wave'}
# v1.0 identities an authored 2.12 input must never carry: the v1.0 source set plus the v1.0
# native binding captures and startup proofs these layers replace.
V1_CAPTURES = (
    'f6d0c67407d69f14cf5a6c4c1a8e7ddbb7c84ba3aca3bc2f0c7280af38b15be8',
    '966d7baaf29bc6dfc9498919be210819e893180542ecc6546b0c8c2f7f374700',
    'b6c620d56f06cecd695124142f928b54efdd3045de91462c7312dcabe0db3307',
    'fe65e513a11565c4e185552d9cd96f53fd67f35f11193212852cf58c38ea053a',
    '7ef4dd3e613b001dd27bdbfae4140e9b320ca9e6f2eab6ef1c68e64c7f989918',
)
OBJECTIVE_CLASSES = ('ObjectiveSecureAndHoldProperties', 'ObjectiveDemolitionStructuralProperties')
TRIGGER_CLASS = 'ObjectiveTriggerProperties'
# Families whose slots say nothing about the client's own data. 2.12 engine 705a6ec6: the creator of a
# ground vehicle, helo or emplacement names its slot, and here the creator is our server, so these
# pools echo our numbering (partly taken from v1.0 so far). Never joined, whatever their source tag.
SERVER_NUMBERED = {
    1: 'ground vehicles: our server creates them and names their slot',
    2: 'helos: our server creates them and names their slot',
    14: 'emplacements and hospitals: our server creates them and names their slot',
}
# The client creates a turret for each vehicle and emplacement our server replicates (none on the
# Sabotage maps), so their count and slots follow ours although the client tags them `level`.
SERVER_DERIVED = {
    **SERVER_NUMBERED,
    21: 'turrets: the client creates them for the vehicles and emplacements our server replicates; '
        'their `level` tag does not make them level data',
}
# A spawn point gets its vehicle link when the client processes our creation, some time after the
# settled snapshot: the settled one can hold none or only some. Links are read from the snapshots
# below, latest first, and never from `level_loaded`.
LINK_PHASES = ('mission_late', 'mission_started', 'first_spawn_wave')
LINK_MINIMUM_OFFSET_MS = 15_000


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def v1_identities():
    roles = source_sets.get(source_sets.V1)['roles']
    return tuple(row['sha256'] for row in roles.values()) + V1_CAPTURES


def uint(value, maximum, label):
    require(type(value) is int and 0 <= value <= maximum, f'invalid {label}')
    return value


def hex32(value, label):
    if type(value) is int:
        require(0 <= value <= 0xffffffff, f'invalid {label}')
        return f'0x{value:08x}'
    require(isinstance(value, str) and re.fullmatch(r'0x[0-9a-fA-F]{8}', value), f'invalid {label}')
    return value.lower()


def packed(family, slot):
    return f'0x{family << 24 | HANDLE_FLAG | slot:08x}'


def server_name_token(object_id):
    """The name token the client gives a server-created vehicle: `Vehicle` and its object ID in hex."""
    return f'0x{zlib.crc32(f"vehicle{object_id:x}".encode("ascii")):08x}'


def unique(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, f'duplicate JSON key {key!r}')
        result[key] = value
    return result


def parse(raw, label):
    require(len(raw) <= INPUT_LIMIT, f'{label} exceeds the input limit')
    try:
        return json.loads(raw, object_pairs_hook=unique,
                          parse_constant=lambda value: (_ for _ in ()).throw(ValueError(value)))
    except ValueError as error:
        raise ValueError(f'{label}: invalid JSON ({error})') from None


# Census ----------------------------------------------------------------------------------------

def census_family(number, body, label):
    require(isinstance(body, dict), f'{label}: family {number} must be an object')
    allowed = {'name', 'pool_capacity', 'count', 'registration_order', 'entries', 'allocation_order',
               'contiguous_from_zero'}
    require(set(body) <= allowed and 'entries' in body and 'count' in body,
            f'{label}: family {number} has unknown or missing members')
    if 'name' in body and number in FAMILY_NAME:
        require(body['name'] == FAMILY_NAME[number], f'{label}: family {number} is not {body["name"]!r}')
    entries = body['entries']
    require(isinstance(entries, list) and uint(body['count'], 0x7fffff, f'{label} count') == len(entries),
            f'{label}: family {number} count differs from its entries')
    if body.get('pool_capacity') is not None:
        require(uint(body['pool_capacity'], 0x800000, f'{label} capacity') >= len(entries),
                f'{label}: family {number} exceeds its pool capacity')
    by_slot, by_token, by_packed = {}, {}, {}
    for row in entries:
        require(isinstance(row, dict), f'{label}: family {number} entry must be an object')
        slot = uint(row.get('slot'), 0x7fffff, f'{label} slot')
        packed_id = hex32(row.get('packed_id'), f'{label} packed ID')
        level_id, replicated_id = packed(number, slot), f'0x{number << 24 | slot:08x}'
        require(packed_id in (level_id, replicated_id),
                f'{label}: packed ID {packed_id} is not family {number} slot {slot}')
        source = row.get('source') or ('level' if packed_id == level_id else 'replicated')
        require(source in ('level', 'replicated'), f'{label}: family {number} slot {slot} has an unknown source')
        require(slot not in by_slot, f'{label}: duplicate slot {slot} in family {number}')
        creator = row.get('created_by')
        require(creator in CREATORS, f'{label}: invalid created_by in family {number} slot {slot}')
        token = row.get('token')
        if token is not None:
            token = hex32(token, f'{label} token')
            require(token not in by_token, f'{label}: duplicate token {token} in family {number}')
        require(creator != 'level_load' or token is not None,
                f'{label}: placed entity in family {number} slot {slot} has no token')
        require(isinstance(row.get('class'), str) and row['class'], f'{label}: missing class in family {number}')
        entry = {'slot': slot, 'packed_id': packed_id, 'token': token, 'class': row['class'],
                 'created_by': creator}
        for key, kind in (('allocation_ordinal', int), ('network_state', int), ('team', int), ('active', bool),
                          ('enabled', bool),
                          ('point_index', int), ('owner_team', int), ('fsp_type', int), ('spawn_type', int),
                          ('net_index', int), ('census_active', bool), ('census_team', int), ('user_class', int),
                          ('category', int)):
            if row.get(key) is not None:
                require(type(row[key]) is kind, f'{label}: invalid {key} in family {number} slot {slot}')
                entry[key] = row[key]
        if row.get('triggers') is not None:
            triggers = []
            for trigger in row['triggers']:
                triggers.append((uint(trigger['index'], 255, f'{label} trigger index'),
                                 hex32(trigger['token'], f'{label} trigger token')))
            require(len({t for _, t in triggers}) == len(triggers) == len({i for i, _ in triggers}),
                    f'{label}: duplicate trigger in family {number} slot {slot}')
            entry['triggers'] = [token for _, token in sorted(triggers)]
            entry['triggers_basis'] = row.get('triggers_basis') or 'census'
        links = row.get('links') or {}
        require(isinstance(links, dict), f'{label}: invalid links')
        for key in ('spawn_packed_id', 'vehicle_type_token', 'parent_packed_id', 'forward_spawn_packed_id',
                    'forward_spawn_token', 'linked_packed_id', 'linked_token'):
            if links.get(key) is not None:
                entry.setdefault('links', {})[key] = hex32(links[key], f'{label} {key}')
        for key in ('forward_spawn_unresolved', 'linked_unresolved'):
            if links.get(key):
                entry.setdefault('links', {})[key] = True
        other = links.get('linked_other')
        if other is not None:
            require(isinstance(other, dict) and type(other.get('family')) is int, f'{label}: invalid linked_other')
            entry.setdefault('links', {})['linked_other'] = {
                'family': other['family'], 'packed_id': hex32(other['packed_id'], f'{label} linked_other'),
                'token': hex32(other['token'], f'{label} linked_other')}
        entry['source'] = source
        if row.get('parent') is not None:
            entry['parent'] = row['parent']
        if row.get('generic_token') is not None:
            entry['generic_token'] = hex32(row['generic_token'], f'{label} generic token')
        if row.get('decoded_fields'):
            entry['decoded_fields'] = True
        if row.get('position') is not None:
            position = row['position']
            require(isinstance(position, list) and len(position) == 3
                    and all(type(v) in (int, float) and math.isfinite(v) for v in position),
                    f'{label}: invalid position in family {number} slot {slot}')
            entry['position'] = [float(v) for v in position]
        by_slot[slot] = entry
        by_packed[packed_id] = entry
        if token is not None:
            by_token[token] = entry
    order = body.get('registration_order')
    if order is not None:
        order = [hex32(value, f'{label} registration order') for value in order]
        require(sorted(order) == sorted(by_packed), f'{label}: family {number} registration order is not a permutation')
    return {'number': number, 'by_slot': by_slot, 'by_token': by_token, 'by_packed': by_packed,
            'registration_order': order, 'allocation_order': body.get('allocation_order'),
            'contiguous_from_zero': body.get('contiguous_from_zero')}


def census_phase(body, label):
    require(isinstance(body, dict) and body.get('phase') in PHASES, f'{label}: unknown phase')
    label = f'{label} {body["phase"]}'
    families = {}
    for key, family in body.get('families', {}).items():
        require(re.fullmatch(r'[0-9]{1,2}', key), f'{label}: invalid family key {key!r}')
        families[int(key)] = census_family(int(key), family, label)
    phase = {'phase': body['phase'], 'families': families, 'spawn_pool_order': None, 'squads': None,
             'offset_ms': body.get('offset_ms')}
    spawn = families.get(FAMILY['spawn'])
    if spawn is not None and body.get('spawn_pool_order') is not None:
        order = [hex32(value, f'{label} spawn pool order') for value in body['spawn_pool_order']]
        require(sorted(order) == sorted(spawn['by_packed']),
                f'{label}: spawn_pool_order must list every spawn entry once')
        phase['spawn_pool_order'] = order
    if body.get('squads') is not None:
        squads = {}
        for row in body['squads']:
            index = uint(row['squad_index'], 0xffff, f'{label} squad index')
            require(index not in squads, f'{label}: duplicate squad {index}')
            squad = {'squad_index': index, 'team': uint(row['team'], 2, f'{label} squad team'),
                     'platoon': uint(row['platoon'], 15, f'{label} platoon'),
                     'squad': uint(row['squad'], 15, f'{label} squad'),
                     'spawn_points': [hex32(value, f'{label} squad point') for value in row.get('spawn_points', [])],
                     'category_zero': None, 'initial_objective': None}
            for key in ('category_zero', 'initial_objective'):
                if row.get(key) is not None:
                    squad[key] = hex32(row[key], f'{label} squad {key}')
            squads[index] = squad
        phase['squads'] = squads
    return phase


def client_phase(doc, label):
    """settled -> level_loaded, request -> first_spawn_wave, a timed snapshot -> `timed:<ms>`
    (load_census_group names the earliest one mission_started and the latest mission_late)."""
    trigger = doc.get('trigger')
    if trigger in CLIENT_PHASES:
        return CLIENT_PHASES[trigger]
    offset = doc.get('offset_ms')
    if offset is None:
        # The normaliser may keep the offset per snapshot only; all of a file's must agree.
        offsets = {item.get('offset_ms') for item in doc.get('snapshots') or []} - {None}
        require(len(offsets) <= 1, f'{label}: timed snapshots of different offsets in one file')
        offset = next(iter(offsets), None)
    require(trigger != 'timed' or offset is not None,
            f'{label}: timed census file has no offset_ms (at file or snapshot level)')
    match = re.fullmatch(r'(?:timed|settled\+([0-9]{1,4})s)', trigger or '')
    require(match is not None, f'{label}: census trigger must be settled, request or timed')
    if match.group(1) is not None:
        offset = int(match.group(1)) * 1000
    return f'timed:{uint(offset, 3_600_000, f"{label} timed offset")}'


# Why ascending slot is the 2.12 Sim order (static reading of the 2.12 engine 705a6ec6): the per-frame
# update (GameObjectManager vslot 5, 0x2a37f8 -> loop 0x2a3364) walks the pools by type, then slots
# 0..capacity-1 by the allocation bitmap (0x2a34b0-0x2a3544, element vslot 12 called at 0x2a352c), with
# no separate objective list or sort; the objective net bind (0x501a88) uses ObjectID +0x18 = slot; and
# creation with an automatic ID (0x25ed84) takes the lowest clear bit (0x25ef64-0x25efc0).
TICK_WALK_PROOF = ('2.12 engine 705a6ec6: per-frame update GameObjectManager vslot 5 0x2a37f8 -> loop 0x2a3364 '
                   'walks pools by type then slots 0..capacity-1 by bitmap (0x2a34b0-0x2a3544, element vslot 12 '
                   'at 0x2a352c), no objective list or sort; net bind 0x501a88 uses ObjectID +0x18 = slot; '
                   'automatic-ID create 0x25ed84 takes the lowest clear bit (0x25ef64-0x25efc0)')
# Supply points carry no name token on 2.12 (0x00000000), so they join their authored placement by
# position. The engine places them at their authored transform, so a match is float32 rounding of
# world coordinates (well under a millimetre at map scale); 5 cm leaves room for that and for
# authored-layer rounding while staying far below the metres between supply placements. The nearest
# placement must also be unique: the next one must be at least SUPPLY_AMBIGUITY_M further away.
SUPPLY_POSITION_TOLERANCE_M = 0.05
SUPPLY_AMBIGUITY_M = 1.0
# Secondary check on token joins (spawn points may be snapped to terrain at load): reported only.
POSITION_CHECK_TOLERANCE_M = 0.05
# Why a decoded trigger array can be wrong, for the refusals that meet one.
OVER_READ = ('the census normaliser of mag-recomp up to 109ad4e can over-read an objective and return a '
             'neighbouring objective\'s trigger. Read the arrays from the raw snapshots '
             '(decode-v212-census-triggers.py, --trigger-order) and normalise without --expected, or use a '
             'normaliser with the fixed array rule (element offset 404)')
# A decoded reference the normaliser could not resolve: reported, never used as a link.
UNRESOLVED = 'unresolved'


def reference(value, family, label):
    """A decoded handle the normaliser resolved to {family, slot, token}: (packed ID, token) or None."""
    if value is None:
        return None
    require(isinstance(value, dict) and value.get('family') == family,
            f'{label}: decoded reference is not to family {family}')
    slot = uint(value.get('slot'), 0x7fffff, f'{label} reference slot')
    require(value.get('allocated') is not False, f'{label}: decoded reference names an unallocated slot')
    target = f'0x{family << 24 | slot:08x}' if value.get('source') == 'replicated' else packed(family, slot)
    return target, hex32(value.get('token'), f'{label} reference token')


def decoded(number, item, label):
    """Decoded element fields of a client row (in `decoded` or on the row), as census entry keys."""
    fields = dict(item.get('decoded') or {})
    for key in ('state', 'owner_team', 'fsp_type', 'forward_spawn', 'enabled', 'spawn_type', 'linked', 'team',
                'net_index', 'handle', 'triggers', 'position', 'active', 'fsp_enabled', 'user_class', 'category',
                'parent'):
        if key in item and key not in fields:
            fields[key] = item[key]
    if not fields:
        return {}
    label = f'{label} family {number} slot {item.get("slot")}'
    entry, links = {'decoded_fields': True}, {}
    if fields.get('position') is not None:
        entry['position'] = fields['position']
    # Identity is slot + token. `handle` indexes the engine handle table, varies per process and
    # only lets the normaliser resolve references; it is checked for shape, never used.
    if fields.get('handle') is not None:
        handle = fields['handle']
        require(isinstance(handle, dict), f'{label}: invalid handle')
        uint(handle.get('index'), 0xffffffff, f'{label} handle index')
        uint(handle.get('salt'), 0xffffffff, f'{label} handle salt')
    if number == FAMILY['objective']:
        if fields.get('net_index') is not None:
            # The objective net bind uses the element's own object ID, the pool slot by construction.
            entry['net_index'] = uint(fields['net_index'], 0xffff, f'{label} net_index')
            require(entry['net_index'] == item.get('slot'), f'{label}: objective net_index is not its slot')
        if fields.get('state') is not None:
            entry['network_state'] = uint(fields['state'], 13, f'{label} state')
        for key in ('owner_team', 'fsp_type'):
            if fields.get(key) is not None:
                entry[key] = uint(fields[key], 255, f'{label} {key}')
        if fields.get('triggers_error'):
            entry['triggers_error'] = str(fields['triggers_error'])
        if fields.get('triggers') is not None:
            # The objective's own trigger array, in array order, as the triggers' name tokens.
            require(isinstance(fields['triggers'], list), f'{label}: invalid decoded triggers')
            entry['triggers'] = [{'token': hex32(value, f'{label} trigger'), 'index': index}
                                 for index, value in enumerate(fields['triggers'])]
            entry['triggers_basis'] = 'census_decoded_array'
        if fields.get('forward_spawn') == UNRESOLVED:
            links['forward_spawn_unresolved'] = True
        else:
            target = reference(fields.get('forward_spawn'), FAMILY['spawn'], label)
            if target is not None:
                links['forward_spawn_packed_id'], links['forward_spawn_token'] = target
    elif number == FAMILY['spawn']:
        if fields.get('enabled') is not None:
            # The client decodes the spawn point's enabled byte (+125) as a number (0/1). It is not the
            # authored Active flag: on the 2.12 Sabotage maps it is 0 on every point, the authored
            # insertion points included, at load and 15 s and 60 s into the match. Kept as `enabled`.
            enabled = fields['enabled']
            require(type(enabled) is bool or (type(enabled) is int and enabled in (0, 1)),
                    f'{label}: invalid enabled')
            entry['enabled'] = bool(enabled)
        if fields.get('spawn_type') is not None:
            entry['spawn_type'] = uint(fields['spawn_type'], 255, f'{label} spawn_type')
        if fields.get('fsp_enabled') is not None and fields.get('enabled') is None:
            entry['enabled'] = bool(uint(int(fields['fsp_enabled']), 1, f'{label} fsp_enabled'))
        # Decoded from the element (+124 active, +128 team, +136 user class, +140 category): kept as
        # census values and compared with the authored ones, never used in their place.
        if fields.get('active') is not None:
            entry['census_active'] = bool(uint(int(fields['active']), 1, f'{label} active'))
        if fields.get('team') is not None:
            entry['census_team'] = uint(fields['team'], 0xffffffff, f'{label} team')
        for key in ('user_class', 'category'):
            if fields.get(key) is not None:
                entry[key] = uint(fields[key], 0xffffffff, f'{label} {key}')
        linked = fields.get('linked')
        if linked == UNRESOLVED:
            links['linked_unresolved'] = True
        elif linked is not None:
            require(isinstance(linked, dict) and type(linked.get('family')) is int and 0 <= linked['family'] <= 0x7f,
                    f'{label}: invalid linked entity')
            target = reference(linked, linked['family'], label)
            if linked['family'] in SERVER_DERIVED:
                links['linked_packed_id'], links['linked_token'] = target
            else:
                # Another kind of entity (the Sabotage maps link one spawn point to a family-37 entity):
                # reported apart (`other_links`), never as a server-created vehicle.
                links['linked_other'] = {'family': linked['family'], 'packed_id': target[0], 'token': target[1]}
    if number == FAMILY['turret'] and 'parent' in fields:
        # The vehicle or emplacement (or family-37 entity) the turret is mounted on, found in its body.
        parent = fields['parent']
        if parent is None:
            entry['parent'] = None
        else:
            require(isinstance(parent, dict) and type(parent.get('family')) is int, f'{label}: invalid turret parent')
            entry['parent'] = {'family': parent['family'],
                               'slot': uint(parent.get('slot'), 0x7fffff, f'{label} parent slot'),
                               'token': hex32(parent['token'], f'{label} parent token') if parent.get('token') else None,
                               'source': parent.get('source'), 'allocated': parent.get('allocated', True)}
    if links:
        entry['links'] = links
    return entry


def census_source(item, number, label):
    """`level` (object ID carries 0x800000) or `replicated` (bit clear); the client's own tag wins
    only when it agrees with the ID."""
    tag = item.get('source')
    require(tag in (None, 'level', 'replicated'), f'{label}: family {number} slot {item.get("slot")} '
            f'has an unknown source tag {tag!r}')
    if tag is not None:
        return tag  # the normaliser's own classification (mag-recomp #567) wins over the ID bit
    try:
        bit = int(str(item.get('packed_id')), 16) & HANDLE_FLAG
    except ValueError:
        return None
    return 'level' if bit else 'replicated'


def client_document(doc, label):
    """Convert one client normaliser file (one label, one trigger) to the joiner's census form."""
    v1 = source_sets.identity(source_sets.V1, 'engine')
    require(doc.get('source_image_sha256') == ENGINE_SHA,
            f'{label}: census engine is not the {source_sets.V212} engine'
            + (' (it is the v1.0 engine)' if doc.get('source_image_sha256') == v1 else ''))
    phase = client_phase(doc, label)
    row = doc.get('row')
    require(isinstance(row, dict), f'{label}: census label did not parse: {doc.get("row_error")}')
    require(row.get('mode') in CLIENT_MODES, f'{label}: invalid row mode')
    families, notes_decoded, notes_skipped, generic_tokens = {}, [], [], []
    unread = [{'family': item['type'], 'reason': f'excluded by the normaliser: {item.get("reason")}'}
              for item in doc.get('excluded') or [] if item.get('type') in SERVER_DERIVED]
    for key, body in (doc.get('families') or {}).items():
        require(re.fullmatch(r'[0-9]{1,2}', key) and body.get('family') == int(key),
                f'{label}: invalid family {key!r}')
        number = int(key)
        if number in SERVER_DERIVED and body.get('consistent') is not True:
            # Our own objects may be destroyed or respawned between joins; that must not refuse the rest.
            unread.append({'family': number, 'reason': 'differs between joins'})
            continue
        if number not in FAMILY_NAME:
            # A family no layer reads (characters, effects, ...; `--families all`) is not checked or
            # kept: its entries may differ between joins or repeat a creator's name token.
            notes_skipped.append(number)
            continue
        require(body.get('consistent') is True and isinstance(body.get('rows'), list),
                f'{label}: family {number} differs between joins')
        if body.get('kind') is not None and number in CLIENT_KINDS:
            require(body['kind'] == CLIENT_KINDS[number], f'{label}: family {number} is not {body["kind"]!r}')
        entries = []
        tally = {}
        for item in body['rows']:
            if item.get('token') is not None:
                key_token = hex32(item['token'], label)
                tally[key_token] = tally.get(key_token, 0) + 1
        generic = {token for token, count in tally.items() if count > 1 and token != '0x00000000'}
        for token in sorted(generic):
            slots = sorted(item['slot'] for item in body['rows'] if item.get('token')
                           and hex32(item['token'], label) == token)
            generic_tokens.append({'family': number, 'token': token, 'count': len(slots), 'slots': slots})
        for item in body['rows']:
            require(item.get('family') == number, f'{label}: row of family {item.get("family")} under {number}')
            token = item.get('token')
            generic_token = None
            if token is not None and hex32(token, label) == '0x00000000':
                token = None  # no name token (2.12 supply points): joined by position instead
            elif token is not None and hex32(token, label) in generic:
                # One name token on many entries (2.12 mounted turrets: sub-objects their parent
                # creates under a generic name): counted, never joined by token.
                token, generic_token = None, hex32(token, label)
            entry = {'slot': item.get('slot'), 'packed_id': item.get('packed_id'), 'token': token,
                     'class': body.get('kind') or f'family_{number}', 'created_by': 'unknown',
                     'source': census_source(item, number, label)}
            if generic_token is not None:
                entry['generic_token'] = generic_token
            if item.get('decoded') is None and item.get('decoded_observations'):
                notes_decoded.append(f'family {number} slot {item.get("slot")}: decoded fields differ between '
                                     'joins; not used')
            if item.get('raw_mismatch'):
                notes_decoded.append(f'family {number} slot {item.get("slot")}: raw body and observer decode differ '
                                     f'({len(item["raw_mismatch"])}); the observer value is used')
            if item.get('allocation_ordinal') is not None:
                entry['allocation_ordinal'] = item['allocation_ordinal']
            entry.update(decoded(number, item, label))
            entries.append(entry)
        allocation = body.get('allocation') or {}
        families[key] = {'count': len(entries), 'entries': entries, 'allocation_order': allocation.get('order'),
                         'contiguous_from_zero': allocation.get('contiguous_from_zero')}
    notes = [f'excluded snapshot {item.get("file")} family {item.get("type")}: {item.get("reason")}'
             for item in doc.get('excluded') or []] + notes_decoded
    notes += [f'superseded snapshot {item.get("file")} (a paused map load) by {item.get("superseded_by")}'
              for item in doc.get('superseded') or []]
    if notes_skipped:
        notes.append('families not read by any layer, skipped: ' + ', '.join(map(str, sorted(notes_skipped))))
    for item in generic_tokens:
        notes.append(f'family {item["family"]}: {item["count"]} entries share the generic token {item["token"]} '
                     '(sub-objects of a parent); not joined by token')
    if doc.get('token_semantics'):
        notes.append('token_semantics: ' + str(doc['token_semantics']))
    return {
        'format': CENSUS_FORMAT, 'schema_version': 1,
        'client': {'engine_sha256': ENGINE_SHA, 'content_level': CONTENT_LEVEL, 'lab_only': True},
        'captured_at': max((item.get('utc') or '' for item in doc.get('snapshots') or []), default=None) or None,
        'map': {'name': row.get('map')},
        'row': {'mode': CLIENT_MODES[row['mode']],
                **({'factions': row.get('factions')} if row['mode'] == 'esc' else
                   {'attacking_faction': row.get('attack_faction'), 'defending_faction': row.get('defend_faction')}),
                'profile_id': row.get('profile_id'),
                'label': row.get('canonical_label') or doc.get('label'), 'raw_label': doc.get('label')},
        'phases': [{'phase': phase, 'families': families, 'spawn_pool_order': None}],
        'unresolved': notes,
        'server_families_unread': unread,
        'snapshot_sha256': [item['sha256'] for item in doc.get('snapshots') or [] if item.get('sha256')],
    }


def load_census_group(raws, label='census'):
    """One census from one or more files of the same map and row (client files: settled + request)."""
    docs = []
    for name, raw in raws:
        doc = parse(raw, name)
        require(doc.get('format') == CENSUS_FORMAT and doc.get('schema_version') == 1,
                f'{name}: not a {CENSUS_FORMAT} schema 1 document')
        docs.append(client_document(doc, name) if 'source_image_sha256' in doc else doc)
    timed = sorted(int(phase['phase'][6:]) for doc in docs for phase in doc['phases']
                   if phase['phase'].startswith('timed:'))
    names = {}
    if timed:
        names[f'timed:{timed[0]}'] = 'mission_started'
    if len(timed) > 1:
        names[f'timed:{timed[-1]}'] = 'mission_late'
    for doc in docs:
        kept = []
        for phase in doc['phases']:
            if phase['phase'].startswith('timed:'):
                if phase['phase'] not in names:
                    continue
                phase = dict(phase, phase=names[phase['phase']], offset_ms=int(phase['phase'][6:]))
            kept.append(phase)
        doc['phases'] = kept
    merged = docs[0]
    for doc in docs[1:]:
        require(doc['map'] == merged['map'] and doc['row'] == merged['row'], f'{label}: files of different rows')
        merged = dict(merged, phases=merged['phases'] + doc['phases'],
                      snapshot_sha256=merged.get('snapshot_sha256', []) + doc.get('snapshot_sha256', []),
                      server_families_unread=merged.get('server_families_unread', [])
                      + [item for item in doc.get('server_families_unread', [])
                         if item not in merged.get('server_families_unread', [])],
                      unresolved=merged.get('unresolved', []) + [note for note in doc.get('unresolved', [])
                                                                 if note not in merged.get('unresolved', [])])
    census = validate_census(merged, label)
    census['sha256'] = sorted(sha(raw) for _, raw in raws)
    return census


def load_census(raw, label='census'):
    return load_census_group([(label, raw)], label)


def census_key(raw, label):
    """(map, row id) of one census file, to group the files of a row."""
    doc = parse(raw, label)
    if 'source_image_sha256' in doc:
        row = doc.get('row') or {}
        return row.get('map'), row.get('profile_id') or doc.get('label')
    return (doc.get('map') or {}).get('name'), row_id(doc.get('row') or {})


def validate_census(doc, label):
    client = doc.get('client') or {}
    require(client.get('engine_sha256') == ENGINE_SHA,
            f'{label}: census engine is not the {source_sets.V212} engine'
            + (' (it is the v1.0 engine)' if client.get('engine_sha256') == source_sets.identity(source_sets.V1, 'engine') else ''))
    require(client.get('content_level') == CONTENT_LEVEL, f'{label}: census content level is not {CONTENT_LEVEL}')
    require(client.get('lab_only') is True, f'{label}: census must be a lab capture')
    game_map = doc.get('map') or {}
    require(isinstance(game_map.get('name'), str) and re.fullmatch(r'[a-z0-9_]{1,128}', game_map['name']),
            f'{label}: invalid map name')
    row = doc.get('row') or {}
    require(row.get('mode') in MODES, f'{label}: invalid row mode')
    if row['mode'] == 'escalation':
        factions = row.get('factions')
        require(isinstance(factions, list) and sorted(factions) == [0, 1, 2], f'{label}: invalid Escalation factions')
    else:
        attack, defend = row.get('attacking_faction'), row.get('defending_faction')
        require(attack in (0, 1, 2) and defend in (0, 1, 2) and attack != defend, f'{label}: invalid row factions')
    phases = {}
    for body in doc.get('phases') or []:
        phase = census_phase(body, label)
        require(phase['phase'] not in phases, f'{label}: duplicate phase {phase["phase"]}')
        phases[phase['phase']] = phase
    require('level_loaded' in phases, f'{label}: the level_loaded phase is required')
    loaded = phases['level_loaded']['families']
    for name in REQUIRED_FAMILIES:
        require(FAMILY[name] in loaded, f'{label}: level_loaded has no {name} family ({FAMILY[name]})')
    # A placed entity keeps its slot for the whole run.
    for later in phases.values():
        for number, family in later['families'].items():
            first = loaded.get(number)
            if first is None:
                continue
            for token, entry in family['by_token'].items():
                if token in first['by_token']:
                    require(first['by_token'][token]['slot'] == entry['slot'],
                            f'{label}: token {token} moved slot in family {number} at {later["phase"]}')
                    before = first['by_token'][token].get('triggers')
                    require(before is None or entry.get('triggers') is None or before == entry['triggers'],
                            f'{label}: objective {token} trigger list changed at {later["phase"]}')
    unresolved = doc.get('unresolved') or []
    require(isinstance(unresolved, list) and all(isinstance(note, str) for note in unresolved),
            f'{label}: unresolved must be a list of strings')
    return {'map': game_map['name'], 'row': row, 'phases': phases,
            'unresolved': unresolved, 'captured_at': doc.get('captured_at'),
            'server_families_unread': list(doc.get('server_families_unread') or []),
            'snapshot_sha256': list(doc.get('snapshot_sha256') or [])}


def row_id(row):
    if row.get('profile_id'):
        require(re.fullmatch(r'[A-Za-z0-9_.-]{1,96}', row['profile_id']), 'invalid profile id')
        return row['profile_id']
    if row['mode'] == 'escalation':
        return 'escalation-' + ''.join(str(f) for f in row['factions'])
    return f'{row["mode"]}-attack{row["attacking_faction"]}-defend{row["defending_faction"]}'


# Authored catalogs -----------------------------------------------------------------------------

def empty_authored():
    return {'objectives': {}, 'triggers': set(), 'spawns': {}, 'squads': {}, 'forward_spawns': {},
            'supply': {}, 'platoons': set(), 'roles': {}}


def put(table, key, value, label):
    """Add authored data; a second input may only fill what the first left unknown (None)."""
    if key not in table:
        table[key] = value
        return
    old = table[key]
    if isinstance(old, dict) and isinstance(value, dict):
        require(set(old) == set(value), f'{label}: conflicting authored data for {key}')
        for field, new in value.items():
            if old[field] is None:
                old[field] = new
            elif field in ('position', 'active'):
                pass  # cross-checks only; the first authored source is kept
            else:
                require(new is None or new == old[field], f'{label}: conflicting authored {field} for {key}')
        return
    if old is None:
        table[key] = value
        return
    require(value is None or old == value, f'{label}: conflicting authored data for {key}')


def enum_value(field, label):
    raw = bytes.fromhex(field['raw_hex'])
    require(len(raw) == 13 and raw[:8] == bytes.fromhex('deadbeef00000001') and raw[8:12] == bytes(4),
            f'{label}: invalid authored enum')
    return raw[12]


def definition_fields(definition):
    fields = definition['fields']
    if isinstance(fields, list):
        return {row['name']: row for row in fields}
    return fields


def add_objective_graph(model, definitions, instances, label):
    """Objective and trigger instances of an authored objective graph (Sabotage or Domination)."""
    by_token = {hex32(row['definition_token'], label): row for row in definitions}
    for row in instances:
        name = hex32(row['name_token'], label)
        definition = by_token.get(hex32(row['definition_token'], label))
        require(definition is not None, f'{label}: instance {name} has no definition')
        if definition['class_name'] == TRIGGER_CLASS:
            model['triggers'].add(name)
            continue
        require(definition['class_name'] in OBJECTIVE_CLASSES, f'{label}: unknown objective class {definition["class_name"]}')
        fields = definition_fields(definition)
        entry = {'class': definition['class_name'], 'initial_state': None, 'active': None, 'fsp_type': None,
                 'triggers': None, 'object_id': None}
        object_id = {field['name']: field for field in row.get('fields', [])}.get('ObjectID')
        if object_id is not None:
            require(type(object_id.get('value')) is int, f'{label}: invalid authored ObjectID')
            entry['object_id'] = object_id['value']
        if 'InitialActiveState' in fields:
            entry['initial_state'] = enum_value(fields['InitialActiveState'], label)
        if 'Active' in fields:
            require(type(fields['Active']['value']) is bool, f'{label}: invalid Active')
            entry['active'] = fields['Active']['value']
        if 'FSPType' in fields:
            entry['fsp_type'] = enum_value(fields['FSPType'], label)
        put(model['objectives'], name, entry, label)


def add_triggers(model, objective, triggers, label):
    entry = model['objectives'].get(objective)
    require(entry is not None, f'{label}: trigger link to unknown objective {objective}')
    for trigger in triggers:
        require(trigger in model['triggers'], f'{label}: unknown trigger {trigger}')
    if entry['triggers'] is None:
        entry['triggers'] = []
    entry['triggers'].extend(t for t in triggers if t not in entry['triggers'])


def authored_position(value):
    """[x, y, z] from an authored `position_xyz` list or `position` {x, y, z}; None when absent."""
    if isinstance(value, dict):
        value = [value.get(axis) for axis in 'xyz']
    if isinstance(value, list) and len(value) == 3 and all(type(v) in (int, float) for v in value):
        return [float(v) for v in value]
    return None


def distance(left, right):
    return math.dist(left, right)


def position_check(pairs):
    """Secondary check of token joins: {checked, max_distance_m, over_tolerance} (reported only)."""
    rows = [(token, distance(census, authored)) for token, census, authored in pairs
            if census is not None and authored is not None]
    return {'checked': len(rows), 'tolerance_m': POSITION_CHECK_TOLERANCE_M,
            'max_distance_m': round(max((d for _, d in rows), default=0.0), 4),
            'over_tolerance': [{'token': token, 'distance_m': round(d, 4)}
                               for token, d in rows if d > POSITION_CHECK_TOLERANCE_M]}


def add_spawn(model, row, label):
    name = hex32(row['name_token'] if 'name_token' in row else row['token'], label)
    entry = {'kind': row.get('kind'), 'spawn_type_name': row.get('spawn_type_name'),
             'spawn_type': row.get('spawn_type'), 'team': row.get('team'), 'vehicle_type_token': None}
    if row.get('vehicle_type_token') not in (None, ''):
        entry['vehicle_type_token'] = hex32(row['vehicle_type_token'], label)
    entry['position'] = authored_position(row.get('position_xyz', row.get('position')))
    entry['active'] = row.get('active') if type(row.get('active')) is bool else None
    put(model['spawns'], name, entry, label)
    return name


def add_squad(model, row, label):
    key = (uint(row['team'], 2, label), uint(row['platoon'], 15, label), uint(row['squad'], 15, label))
    put(model['squads'], key, tuple(hex32(t, label) for t in row['spawns']), label)


def add_forward(model, objective, spawn, fsp_type, label):
    put(model['forward_spawns'], (objective, spawn), fsp_type, label)


def adapt_sabotage(model, doc, game_map, label):
    require(doc['map']['map'] == game_map, f'{label}: authored map is {doc["map"]["map"]}')
    require(doc['source'].get('game_archive_sha256') == GAME_ARCHIVE_SHA, f'{label}: not over the 2.12 game archive')
    add_objective_graph(model, doc['objectives']['definitions'], doc['objectives']['instances'], label)
    links = {}
    for row in doc.get('trigger_links', []):
        links.setdefault(hex32(row['objective_instance_token'], label), []).append(
            hex32(row['trigger_instance_token'], label))
    for objective, triggers in links.items():
        add_triggers(model, objective, triggers, label)
    for row in doc.get('forward_spawn_links', []):
        objective = hex32(row['objective_instance_token'], label)
        spawn = add_spawn(model, row['spawn'], label)
        add_forward(model, objective, spawn, model['objectives'].get(objective, {}).get('fsp_type'), label)


def adapt_domination(model, doc, game_map, label):
    require(doc.get('source_archive_sha256') == GAME_ARCHIVE_SHA, f'{label}: not over the 2.12 game archive')
    rows = [row for row in doc['maps'] if row['map']['map'] == game_map]
    require(len(rows) == 1, f'{label}: no single authored map {game_map}')
    row = rows[0]
    add_objective_graph(model, row['objectives']['definitions'], row['objectives']['instances'], label)
    for volume in row.get('objective_trigger_volumes', []):
        add_triggers(model, hex32(volume['objective_token'], label),
                     [hex32(t['trigger_token'], label) for t in volume['triggers']], label)
    for spawn in row.get('spawns', []):
        add_spawn(model, spawn, label)
    for squad in row.get('squads', []):
        add_squad(model, squad, label)
    for link in row.get('forward_spawns', []):
        objective = hex32(link['objective_token'], label)
        require(objective in model['objectives'], f'{label}: forward spawn from unknown objective {objective}')
        add_forward(model, objective, hex32(link['spawn_token'], label),
                    model['objectives'][objective]['fsp_type'], label)
    for bunker in row.get('bunker_candidates', []):
        add_spawn(model, bunker['spawn'], label)


def adapt_spawn_catalog(model, doc, game_map, label):
    source = doc.get('source')
    if isinstance(source, str):
        source = parse(source.encode(), label + ' source')
    require(isinstance(source, dict) and source.get('game_archive_sha256') == GAME_ARCHIVE_SHA,
            f'{label}: spawn catalog is not over the 2.12 game archive')
    maps = [row for row in doc['maps'] if row['name'] == game_map]
    require(len(maps) == 1, f'{label}: no single spawn map {game_map}')
    for location in maps[0]['locations']:
        add_spawn(model, location, label)


SQUAD_NAMES = {'Alpha': 0, 'Bravo': 1, 'Charlie': 2, 'Delta': 3}


def adapt_spawn_extraction(model, doc, game_map, label):
    """One map of extract-retail-spawns.py: authored points and their structured squad links
    (PlatoonProperties.SquadProps_*.SpawnPoints, each with its list slot). Gives the squads'
    authored point lists, drop zones included, which a built spawn catalog leaves out."""
    require((doc.get('map') or {}).get('map') == game_map, f'{label}: authored map is {(doc.get("map") or {}).get("map")}')
    source = doc.get('source') or {}
    require(source.get('archive_sha256') == source_sets.identity(source_sets.V212, source_sets.level_role(game_map))
            and source.get('clv_sha256') == source_sets.level_clv(source_sets.V212, game_map),
            f'{label}: spawn extraction is not the 2.12 level of {game_map}')
    require(not doc.get('unresolved_squad_references'), f'{label}: unresolved authored squad references')
    lists = {}
    for row in doc['points']:
        name = add_spawn(model, row, label)
        for link in row.get('squad_links') or []:
            require(link.get('squad') in SQUAD_NAMES, f'{label}: unknown squad {link.get("squad")!r}')
            key = (uint(link['team'], 2, label), uint(link['platoon_id'], 15, label), SQUAD_NAMES[link['squad']])
            lists.setdefault(key, []).append((uint(link['slot'], 255, label), name))
    for (team, platoon, squad), members in lists.items():
        require(len({slot for slot, _ in members}) == len(members), f'{label}: duplicate squad list slot')
        add_squad(model, {'team': team, 'platoon': platoon, 'squad': squad,
                          'spawns': [name for _, name in sorted(members)]}, label)


def is_spawn_extraction(doc):
    return (isinstance(doc, dict) and 'format' not in doc
            and {'map', 'source', 'points', 'parser_audit'} <= set(doc))


def adapt_supply(model, doc, game_map, label):
    require(doc['map'] == game_map, f'{label}: authored map is {doc["map"]}')
    level = doc['source']['level_archive_sha256']
    require(source_sets.set_of(f'level:{game_map}', level) == source_sets.V212,
            f'{label}: supply placements are not from the 2.12 level overlay')
    for row in doc['placements']:
        put(model['supply'], hex32(row['instance_name_token'], label),
            {'authored_order': uint(row['authored_order'], 0xffff, label),
             'position': authored_position((row.get('box') or {}).get('center'))}, label)


def adapt_neutral(model, doc, game_map, label):
    require(doc.get('schema_version') == 1 and doc.get('map_name') == game_map, f'{label}: wrong neutral map/schema')
    require((doc.get('source') or {}).get('source_set') == source_sets.V212, f'{label}: neutral input is not from the 2.12 set')
    for row in doc.get('objectives', []):
        put(model['objectives'], hex32(row['token'], label),
            {'class': row['class'], 'initial_state': row.get('initial_state'), 'active': row.get('active'),
             'fsp_type': row.get('fsp_type'), 'triggers': None, 'object_id': row.get('object_id')}, label)
        if row.get('triggers') is not None:
            triggers = [hex32(t, label) for t in row['triggers']]
            model['triggers'].update(triggers)
            add_triggers(model, hex32(row['token'], label), triggers, label)
    for row in doc.get('spawns', []):
        add_spawn(model, row, label)
    for row in doc.get('squads', []):
        add_squad(model, row, label)
    for row in doc.get('forward_spawns', []):
        add_forward(model, hex32(row['objective_token'], label), hex32(row['spawn_token'], label),
                    row.get('fsp_type'), label)
    for row in doc.get('supply', []):
        put(model['supply'], hex32(row['token'], label),
            {'authored_order': row.get('authored_order'), 'position': authored_position(row.get('position'))}, label)
    for row in doc.get('platoons', []):
        model['platoons'].add(hex32(row['token'], label))


ADAPTERS = {
    'mag_retail_sabotage_objective_metadata': ('sabotage_objectives', adapt_sabotage),
    'mag_retail_domination_map_metadata': ('domination_metadata', adapt_domination),
    'mag_spawn_catalog': ('spawn_catalog', adapt_spawn_catalog),
    'mag_v212_static_supply_authored': ('static_supply', adapt_supply),
    'mag_v212_authored_entities': ('authored_entities', adapt_neutral),
}


def load_authored(inputs, game_map):
    """inputs: [(label, raw)]. Every input must be 2.12 and carry no v1.0 identity."""
    model = empty_authored()
    refused = v1_identities()
    for label, raw in inputs:
        text = raw.decode('utf-8', 'replace')
        for identity in refused:
            require(identity not in text, f'{label}: authored input carries the v1.0 identity {identity[:8]}')
        doc = parse(raw, label)
        if is_spawn_extraction(doc):
            role, adapt = 'spawn_extraction', adapt_spawn_extraction
        else:
            require(isinstance(doc, dict) and doc.get('format') in ADAPTERS, f'{label}: unsupported authored format')
            role, adapt = ADAPTERS[doc['format']]
        adapt(model, doc, game_map, label)
        model['roles'].setdefault(role, []).append(sha(raw))
    for key, entry in model['objectives'].items():
        if entry['triggers'] is not None:
            require(key not in model['triggers'], f'authored objective {key} is also a trigger')
    return model


# Joins -----------------------------------------------------------------------------------------

def placed(family, authored, label, excluded=()):
    """Split census entries into authored-bound, unauthored, and refuse unknown placed tokens."""
    bound, extra = {}, []
    for entry in sorted(family['by_slot'].values(), key=lambda e: e['slot']):
        token = entry['token']
        if entry.get('source') == 'replicated':
            continue  # a creator-named slot (server-replicated): not 2.12 client data; see replicated_entries
        if token is None:
            extra.append({'index': entry['slot'], 'packed_id': entry['packed_id'], 'class': entry['class'],
                          'created_by': entry['created_by']})
            continue
        require(token not in excluded, f'{label}: census entry {token} is an authored trigger, not an objective')
        if token not in authored and entry['created_by'] == 'unknown':
            # Script-created and dynamic entities carry their creator's name; without a creation
            # kind they are reported, not bound.
            extra.append({'index': entry['slot'], 'packed_id': entry['packed_id'], 'class': entry['class'],
                          'created_by': entry['created_by'], 'token': token})
            continue
        require(token in authored, f'{label}: census token {token} is not authored')
        bound[token] = entry
    return bound, extra


def source_block(census, authored):
    return {'engine_sha256': ENGINE_SHA, 'census_sha256': list(census['sha256']),
            'authored_sha256': {role: sorted(values) for role, values in sorted(authored['roles'].items())},
            'joiner': 'tools/extraction/join-v212-pool-census.py', 'qualification': QUALIFICATION,
            'unresolved': list(census['unresolved'])}


def replicated_entries(census):
    """Level-loaded entries of the joined families with a creator-named slot (`source: replicated`):
    counted, never joined."""
    rows = []
    for number, family in sorted(census['phases']['level_loaded']['families'].items()):
        for entry in sorted(family['by_slot'].values(), key=lambda e: e['slot']):
            if entry.get('source') == 'replicated' and number not in SERVER_DERIVED:
                rows.append({'family': number, 'slot': entry['slot'], 'packed_id': entry['packed_id'],
                             'token': entry['token']})
    return rows


def server_created(census):
    """What the census saw of the families our server creates (or causes), over every phase.

    `not_server_named` lists the entries of families 1, 2 and 14 without the `Vehicle<object ID>`
    name of a server-created object. Any such entry would be one the client created itself, whose
    slot our server must not name: `v212_vehicle_slots.py` refuses a census that has one.
    """
    report = []
    for number, reason in sorted(SERVER_DERIVED.items()):
        seen = {}
        for name in PHASES:
            family = (census['phases'].get(name) or {'families': {}})['families'].get(number)
            for slot, entry in (family['by_slot'] if family else {}).items():
                seen.setdefault((slot, entry['token'] or ''), entry)
        row = {'family': number, 'name': FAMILY_NAME[number], 'reason': reason,
               'slots': sorted({slot for slot, _ in seen}),
               'unread': [item['reason'] for item in census['server_families_unread'] if item['family'] == number]}
        if number in SERVER_NUMBERED:
            other = [entry for _, entry in sorted(seen.items())
                     if entry['source'] != 'replicated'
                     or entry['token'] != server_name_token(number << 24 | entry['slot'])]
            row['server_named'] = len(seen) - len(other)
            row['not_server_named'] = [{key: entry[key] for key in ('slot', 'packed_id', 'token', 'source', 'class')}
                                       for entry in other]
        report.append(row)
    return report


def spawn_links(census):
    """The entity each spawn point is linked to, from the timed snapshots.

    Per point, the latest snapshot at +15 s or later that has a link gives it, and is recorded. A
    point without a link at settle is simply not linked yet; a settled link is never used or
    compared. `changed` names an earlier timed link that differs from the one kept.
    """
    snapshots, links, unresolved = [], {}, set()
    for name in LINK_PHASES:
        phase = census['phases'].get(name)
        if phase is None or FAMILY['spawn'] not in phase['families']:
            continue
        offset = phase['offset_ms']
        if offset is not None and offset < LINK_MINIMUM_OFFSET_MS:
            continue
        snapshot = {'phase': name, 'offset_ms': offset}
        snapshots.append(snapshot)
        for entry in phase['families'][FAMILY['spawn']]['by_slot'].values():
            value = entry.get('links', {})
            if entry['token'] is None:
                continue
            if value.get('linked_unresolved'):
                unresolved.add(entry['token'])
            other = value.get('linked_other')
            target = ((other['packed_id'], other['token']) if other else
                      (value['linked_packed_id'], value['linked_token']) if 'linked_packed_id' in value else None)
            if target is None:
                continue
            kept = links.setdefault(entry['token'], {'slot': entry['slot'], 'target': target,
                                                     'snapshot': snapshot, 'changed': []})
            if kept['target'] != target:
                kept['changed'].append({'packed_id': target[0], 'snapshot': snapshot})
    return snapshots, links, sorted(unresolved - set(links))


def link_rows(links, server):
    """`spawn_links` rows whose target is in a family our server creates (`server`), or the others."""
    rows = []
    for spawn, link in sorted(links.items(), key=lambda item: item[1]['slot']):
        value, name = int(link['target'][0], 16), link['target'][1]
        family = value >> 24
        if (family in SERVER_DERIVED) is not server:
            continue
        row = {'spawn_token': spawn, 'spawn_slot': link['slot'], 'family': family, 'slot': value & 0x7fffff,
               'packed_id': link['target'][0], 'token': name, 'snapshot': link['snapshot'],
               'changed': link['changed']}
        if server:
            row['server_named'] = not value & HANDLE_FLAG and name == server_name_token(value)
        rows.append(row)
    return rows


def header(layer, census, authored):
    return {'format': layer, 'schema_version': 1, 'map_name': census['map'], 'row': census['row'],
            'source': source_block(census, authored),
            'server_created': server_created(census),
            'replicated_entries': replicated_entries(census)}


def raw_trigger_order(census, trigger_orders, label):
    """{objective token: [trigger tokens]} the raw snapshots of this row hold, or None without any.

    The arrays must come from the very captures the row was normalised from.
    """
    if not trigger_orders:
        return None
    names = [census['row'].get('raw_label'), census['row'].get('label')]
    order = next((trigger_orders['orders'][name] for name in names if name in trigger_orders['orders']), None)
    if order is not None:
        unread = sorted(set(census['snapshot_sha256']) - trigger_orders['snapshots'])
        require(not unread, f'{label}: the raw trigger arrays were not read from the snapshot '
                            f'{unread[0][:16] if unread else ""} this census was normalised from')
    return order


def join_objectives(census, authored, trigger_orders=None, rule=None):
    label = f'{census["map"]} objectives'
    loaded = census['phases']['level_loaded']['families'][FAMILY['objective']]
    require(authored['objectives'], f'{label}: no authored objectives')
    bound, extra = placed(loaded, authored['objectives'], label, authored['triggers'])
    # The objective index is the net index (the 2.12 client binds level objectives at
    # 0x0d800000 | net index) when the census gives one for every placed objective, else the slot.
    with_net = [entry for entry in bound.values() if entry.get('net_index') is not None]
    require(not with_net or len(with_net) == len(bound), f'{label}: net_index on some objectives only')
    index_basis = 'net_index' if with_net else 'slot'
    index_of = (lambda entry: entry['net_index']) if with_net else (lambda entry: entry['slot'])
    require(len({index_of(entry) for entry in bound.values()}) == len(bound), f'{label}: duplicate objective index')
    raw_order = raw_trigger_order(census, trigger_orders, label)
    objects = []
    basis = None
    for token, entry in bound.items():
        authored_triggers = authored['objectives'][token]['triggers']
        if raw_order is not None:
            # The raw snapshots' own arrays (decode-v212-census-triggers.py). A normalised array of the
            # same captures must agree; one that does not came from an over-read.
            require(token in raw_order, f'{label}: the raw trigger arrays lack objective {token}')
            require('triggers' not in entry or entry['triggers'] == raw_order[token],
                    f'{label}: the normalised triggers of {token} differ from its array in the raw snapshots '
                    f'({entry.get("triggers")} instead of {raw_order[token]}); {OVER_READ}')
            entry = dict(entry, triggers=raw_order[token], triggers_basis='census_raw_array')
        if 'triggers' in entry:
            foreign = {name: owner for owner, row in authored['objectives'].items() if owner != token
                       for name in row['triggers'] or [] if name in entry['triggers']}
            require(sorted(entry['triggers']) == sorted(authored_triggers or []),
                    f'{label}: census triggers of {token} differ from the authored ones: {entry["triggers"]} '
                    f'instead of {authored_triggers or []}'
                    + ''.join(f'; {name} is authored under {owner}' for name, owner in sorted(foreign.items()))
                    + f'; {OVER_READ}')
            triggers, kind = entry['triggers'], entry.get('triggers_basis', 'census')
        elif authored_triggers:
            triggers, kind = authored_triggers, 'authored_order'
        else:
            triggers, kind = [], None
        if kind is not None:
            require(basis in (None, kind), f'{label}: mixed trigger order sources')
            basis = kind
        links = entry.get('links', {})
        # packed_id is the handle the client addresses the objective by: family 13 at the index.
        objects.append({'token': token, 'object_index': index_of(entry), 'slot': entry['slot'],
                        'packed_id': packed(FAMILY['objective'], index_of(entry)),
                        'slot_packed_id': entry['packed_id'], 'class': entry['class'],
                        'owner_team': entry.get('owner_team'), 'fsp_type': entry.get('fsp_type'),
                        'forward_spawn_token': links.get('forward_spawn_token'),
                        'triggers': [{'token': t, 'trigger_index': i} for i, t in enumerate(triggers)]})
    objects.sort(key=lambda row: row['object_index'])
    if with_net:
        for row in extra:
            net = loaded['by_slot'][row['index']].get('net_index')
            if net is not None:
                row.update(index=net, packed_id=packed(FAMILY['objective'], net))
        extra.sort(key=lambda row: row['index'])
    order = loaded['registration_order']
    ordered, ordered_basis, ordered_note = None, None, None
    if order is not None:
        ordered = [loaded['by_packed'][value]['token'] for value in order
                   if loaded['by_packed'][value]['token'] in bound]
        ordered_basis = 'registration_order'
    else:
        # Level objectives bind their net objects by object ID, so the wire order is ascending
        # authored ID, but only where every objective's authored u16 ObjectID (matched by token)
        # equals its net index / slot. An automatic ID (0xffffffff) or any difference leaves it missing.
        authored_ids = {token: authored['objectives'][token].get('object_id') for token in bound}
        if bound and all(value is not None and value <= 0xffff and value == index_of(bound[token])
                         for token, value in authored_ids.items()):
            ordered = [token for token, _ in sorted(bound.items(), key=lambda item: index_of(item[1]))]
            ordered_basis = 'ascending_authored_id'
        elif (bound and all(value is None or value > 0xffff for value in authored_ids.values())
              and loaded.get('contiguous_from_zero') is True):
            # Automatic IDs in a pool filled 0..n-1: the 2.12 engine ticks and binds objectives in
            # ascending family-13 slot order.
            ordered = [token for token, _ in sorted(bound.items(), key=lambda item: item[1]['slot'])]
            ordered_basis = 'v212_tick_walk_ascending_slot'
            ordered_note = TICK_WALK_PROOF
        else:
            automatic = sum(1 for value in authored_ids.values() if value is None or value > 0xffff)
            ordered_note = ('authored ObjectIDs differ from the net index' if not automatic
                            else 'family 13 slots are not contiguous from zero' if automatic == len(bound)
                            else f'{automatic} of {len(bound)} objectives have no authored u16 ObjectID')
    layer = header('mag_v212_objective_slot_bindings', census, authored)
    layer.update({'client_entity_family': FAMILY['objective'], 'objects': objects, 'index_basis': index_basis,
                  'ordered_tokens_basis': ordered_basis, 'ordered_tokens_note': ordered_note,
                  'trigger_index_basis': basis,
                  'unresolved_forward_spawns': sorted(token for token, entry in bound.items()
                                                      if entry.get('links', {}).get('forward_spawn_unresolved')),
                  'unbound_authored_tokens': sorted(set(authored['objectives']) - set(bound)),
                  'unauthored_entries': extra, 'ordered_tokens': ordered,
                  'startup': startup(census, authored, bound, label, index_of, rule)})
    return layer


def startup(census, authored, bound, label, index_of=lambda entry: entry['slot'], rule=None):
    started = census['phases'].get('mission_started')
    if started is None:
        return None
    family = started['families'].get(FAMILY['objective'])
    require(family is not None, f'{label}: mission_started has no objective family')
    observed, mapping, inactive = [], {}, set()
    for token, entry in sorted(bound.items(), key=lambda item: item[1]['slot']):
        after = family['by_token'].get(token)
        require(after is not None, f'{label}: objective {token} is gone at mission start')
        require('network_state' in entry and 'network_state' in after,
                f'{label}: objective {token} has no network state')
        source = authored['objectives'][token]
        row = {'token': token, 'object_index': index_of(entry),
               'authored_initial_state': source['initial_state'], 'authored_active': source['active'],
               'level_loaded_state': entry['network_state'], 'mission_started_state': after['network_state']}
        if rule is not None:
            # The client's state is what our own server published. The engine's rule over the authored
            # start decides; the client may only lack a state our server never sent it.
            state = v212_mission_start.requested_state(rule, source['initial_state'], source['active'])
            require(after['network_state'] in (state, entry['network_state']),
                    f'{label}: objective {token} started in state {after["network_state"]}, not in the '
                    f'{state} the 2.12 engine requests')
            row.update(mission_started_state=state, client_state=after['network_state'])
        observed.append(row)
        if source['active'] is True and source['initial_state'] is not None:
            mapping.setdefault(str(source['initial_state']), set()).add(row['mission_started_state'])
        elif source['active'] is False:
            inactive.add(row['mission_started_state'])
    # An authored start that ends in more than one state is not a startup mapping: the mode's scripts
    # moved some objectives (Acquisition activates its first targets). Such starts are listed, never
    # mapped; a consumer that needs them refuses.
    conflicts = {key: sorted(states) for key, states in mapping.items() if len(states) > 1}
    if len(inactive) > 1:
        conflicts['inactive'] = sorted(inactive)
    late = census['phases'].get('mission_late')
    late_changes = None
    if late is not None and FAMILY['objective'] in late['families']:
        # Objectives whose state moved again by the later snapshot (timers or play); the mapping is
        # taken from the first snapshot after mission start.
        later = late['families'][FAMILY['objective']]['by_token']
        first = {row['token']: row.get('client_state', row['mission_started_state']) for row in observed}
        late_changes = [{'token': row['token'], 'mission_started_state': row['mission_started_state'],
                         'late_state': later[row['token']].get('network_state')}
                        for row in observed if row['token'] in later
                        and later[row['token']].get('network_state') != first[row['token']]]
    evidence = {} if rule is None else {
        'basis': rule['basis'], 'engine_rule': {**rule, 'states': {str(k): v for k, v in rule['states'].items()}},
        'not_published_by_our_server': [row['token'] for row in observed
                                        if row['client_state'] != row['mission_started_state']]}
    return {**evidence, 'desired_mapping': {key: next(iter(states)) for key, states in sorted(mapping.items())
                                if len(states) == 1},
            'initializer_network_state_request': next(iter(inactive)) if len(inactive) == 1 else None,
            'conflicting_initial_states': dict(sorted(conflicts.items())), 'observed': observed,
            'late_changes': late_changes}


def spawn_slots(census, authored, label):
    loaded = census['phases']['level_loaded']
    family = loaded['families'][FAMILY['spawn']]
    bound, extra = placed(family, authored['spawns'], label)
    position = {value: index for index, value in enumerate(loaded['spawn_pool_order'] or [])}
    return family, bound, extra, position


def join_spawns(census, authored, objectives):
    label = f'{census["map"]} spawns'
    require(authored['spawns'], f'{label}: no authored spawn points')
    family, bound, extra, position = spawn_slots(census, authored, label)
    # The spawn catalog index is the SpawnPoint's own index when the client reports it for every
    # point (2.12 keeps it apart from the pool slot); otherwise the slot, and the layer says which.
    with_index = [entry for entry in family['by_slot'].values() if 'point_index' in entry]
    require(not with_index or len(with_index) == len(family['by_slot']),
            f'{label}: point_index must be given for every spawn entry or none')
    basis = 'point_index' if with_index else 'slot'
    index_of = (lambda entry: entry['point_index']) if with_index else (lambda entry: entry['slot'])
    require(len({index_of(entry) for entry in family['by_slot'].values()}) == len(family['by_slot']),
            f'{label}: duplicate spawn point index')
    points = [{'token': token, 'index': index_of(entry), 'slot': entry['slot'],
               'pool_position': position.get(entry['packed_id']), 'packed_id': entry['packed_id'],
               'class': entry['class'], 'active': entry.get('active'), 'enabled': entry.get('enabled'),
               'spawn_type': entry.get('spawn_type'),
               'team': entry.get('team'), 'census_active': entry.get('census_active'),
               'census_team': entry.get('census_team'), 'user_class': entry.get('user_class'),
               'category': entry.get('category')}
              for token, entry in bound.items()]
    points.sort(key=lambda row: row['index'])
    objective_index = {row['token']: row['object_index'] for row in objectives['objects']}
    squads = []
    census_squads = census['phases']['level_loaded']['squads']
    for index, squad in sorted((census_squads or {}).items()):
        members = []
        for value in squad['spawn_points']:
            entry = family['by_packed'].get(value)
            require(entry is not None, f'{label}: squad {index} lists unknown point {value}')
            members.append(entry)
        tokens = [entry['token'] for entry in members]
        key = (squad['team'], squad['platoon'], squad['squad'])
        if key in authored['squads']:
            require(sorted(t for t in tokens if t) == sorted(authored['squads'][key]),
                    f'{label}: squad {index} points differ from the authored squad {key}')
        row = {'squad_index': index, 'team': squad['team'], 'platoon': squad['platoon'], 'squad': squad['squad'],
               'available': [index_of(entry) for entry in members], 'points': tokens,
               'index_matches_authored_formula': index == 16 * squad['team'] + 4 * squad['platoon'] + squad['squad'],
               'category_zero': None, 'initial_objective_index': None}
        if squad['category_zero'] is not None:
            require(squad['category_zero'] in squad['spawn_points'],
                    f'{label}: squad {index} category-zero point is not in its list')
            row['category_zero'] = index_of(family['by_packed'][squad['category_zero']])
        if squad['initial_objective'] is not None:
            target = census['phases']['level_loaded']['families'][FAMILY['objective']]['by_packed'].get(
                squad['initial_objective'])
            require(target is not None, f'{label}: squad {index} initial objective is not an objective')
            row['initial_objective_index'] = target['slot']
        squads.append(row)
    squad_basis = 'census' if census_squads is not None else None
    if census_squads is None and authored['squads']:
        # No squad lists in the census: the authored 2.12 squads, at the authored slot formula.
        squad_basis = 'authored_formula'
        for (team, platoon, number), tokens in sorted(authored['squads'].items()):
            for token in tokens:
                require(token in bound, f'{label}: authored squad point {token} is not in the census')
            squads.append({'squad_index': 16 * team + 4 * platoon + number, 'team': team, 'platoon': platoon,
                           'squad': number, 'available': [index_of(bound[token]) for token in tokens],
                           'points': list(tokens), 'index_matches_authored_formula': True,
                           'category_zero': None, 'initial_objective_index': None})
    links, forward_basis, compare = authored['forward_spawns'], 'authored_links', None
    objective_family = census['phases']['level_loaded']['families'][FAMILY['objective']]
    decoded_objectives = [entry for entry in objective_family['by_token'].values()
                          if entry['token'] in objective_index and entry.get('decoded_fields')]
    if decoded_objectives:
        # The census decodes each objective's ForwardSpawnPoint: the contract comes from it, and the
        # authored links are compared, not used.
        census_links = {}
        for entry in decoded_objectives:
            target = entry.get('links', {}).get('forward_spawn_packed_id')
            if target is None:
                continue
            spawn_entry = family['by_packed'].get(target)
            require(spawn_entry is not None and spawn_entry['token'] == entry['links']['forward_spawn_token'],
                    f'{label}: objective {entry["token"]} forward spawn {target} is not that census point')
            census_links[(entry['token'], spawn_entry['token'])] = entry.get('fsp_type')
        compare = {'unresolved_objectives': objectives['unresolved_forward_spawns'],
                   'authored_only': [list(key) for key in sorted(set(links) - set(census_links))],
                   'census_only': [list(key) for key in sorted(set(census_links) - set(links))],
                   'fsp_type_differences': [
                       {'objective_token': key[0], 'spawn_token': key[1], 'authored': links[key],
                        'census': census_links[key]}
                       for key in sorted(set(links) & set(census_links))
                       if None not in (links[key], census_links[key]) and links[key] != census_links[key]]}
        links, forward_basis = census_links, 'census_decoded'
    forward = []
    for (objective, spawn), fsp_type in sorted(links.items()):
        require(objective in objective_index, f'{label}: forward spawn from unbound objective {objective}')
        require(spawn in bound, f'{label}: forward spawn to unbound point {spawn}')
        index = index_of(bound[spawn])
        forward.append({'objective_token': objective, 'objective_index': objective_index[objective],
                        'spawn_token': spawn, 'spawn_point_index': index,
                        'squad_indices': [row['squad_index'] for row in squads if index in row['available']],
                        'fsp_type': fsp_type})
    forward.sort(key=lambda row: (row['objective_index'], row['spawn_point_index']))
    link_snapshots, linked, unresolved_links = spawn_links(census)
    layer = header('mag_v212_spawn_pool_bindings', census, authored)
    layer.update({'client_entity_family': FAMILY['spawn'], 'index_basis': basis, 'squad_basis': squad_basis,
                  'forward_spawn_basis': forward_basis, 'forward_spawn_comparison': compare,
                  'position_check': position_check([(token, entry.get('position'),
                                                     authored['spawns'][token]['position'])
                                                    for token, entry in bound.items()]),
                  'field_check': spawn_field_check(bound, authored),
                  'link_snapshots': link_snapshots,
                  'server_links': link_rows(linked, True),
                  'other_links': link_rows(linked, False),
                  'unresolved_links': unresolved_links,
                  'pool_order_equals_index': None if not position else
                  all(row['index'] == row['pool_position'] for row in points) and not extra,
                  'points': points, 'unbound_authored_tokens': sorted(set(authored['spawns']) - set(bound)),
                  'unauthored_entries': extra, 'squads': squads, 'forward_spawns': forward})
    return layer


def spawn_field_check(bound, authored):
    """Census active/team against the authored values, per point; reported only."""
    report = {'checked_active': 0, 'checked_team': 0, 'active_mismatches': [], 'team_mismatches': []}
    for token, entry in sorted(bound.items()):
        source = authored['spawns'][token]
        if entry.get('census_active') is not None and source.get('active') is not None:
            report['checked_active'] += 1
            if entry['census_active'] != source['active']:
                report['active_mismatches'].append({'token': token, 'census': entry['census_active'],
                                                    'authored': source['active']})
        if entry.get('census_team') is not None and source.get('team') is not None:
            report['checked_team'] += 1
            if entry['census_team'] != source['team']:
                report['team_mismatches'].append({'token': token, 'census': entry['census_team'],
                                                  'authored': source['team']})
    return report


def join_supply(census, authored):
    label = f'{census["map"]} supply'
    loaded = census['phases']['level_loaded']['families']
    supply = loaded.get(FAMILY['supply'], {'by_slot': {}, 'allocation_order': None})
    providers, unjoined = [], []
    by_position = {token: row['position'] for token, row in authored['supply'].items() if row['position']}
    for entry in sorted(supply['by_slot'].values(), key=lambda e: e['slot']):
        if entry.get('source') == 'replicated':
            continue
        token, join_kind, gap = entry['token'], 'token', None
        if token is None:
            # No name token: the authored placement at this position, within the tolerance, and
            # unambiguously nearer than any other.
            if entry.get('position') is None or not by_position:
                unjoined.append(entry['slot'])
                continue
            ranked = sorted((distance(entry['position'], position), name) for name, position in by_position.items())
            gap, token = ranked[0]
            require(gap <= SUPPLY_POSITION_TOLERANCE_M,
                    f'{label}: supply slot {entry["slot"]} is {gap:.3f} m from the nearest authored placement')
            require(len(ranked) == 1 or ranked[1][0] - gap >= SUPPLY_AMBIGUITY_M,
                    f'{label}: supply slot {entry["slot"]} matches more than one authored placement')
            join_kind, gap = 'position', round(gap, 4)
        elif token not in authored['supply'] and entry['created_by'] == 'unknown':
            continue
        require(token in authored['supply'], f'{label}: census supply token {token} is not authored')
        require(token not in {row['token'] for row in providers},
                f'{label}: two census supply points join the authored placement {token}')
        require('allocation_ordinal' in entry or entry['created_by'] == 'unknown',
                f'{label}: supply {token} has no allocation ordinal')
        providers.append({'token': token, 'slot': entry['slot'], 'packed_id': entry['packed_id'],
                          'allocation_ordinal': entry.get('allocation_ordinal'),
                          'authored_order': authored['supply'][token]['authored_order'],
                          'join': join_kind, 'position_distance_m': gap})
    ordinals = [row['allocation_ordinal'] for row in providers if row['allocation_ordinal'] is not None]
    require(len(set(ordinals)) == len(ordinals), f'{label}: duplicate supply allocation ordinal')
    layer = header('mag_v212_supply_bindings', census, authored)
    layer.update({'supply': {'client_entity_family': FAMILY['supply'], 'providers': providers,
                             'unjoined_slots': unjoined,
                             'authored_order_equals_slot': bool(providers) and all(
                                 row['authored_order'] == row['slot'] for row in providers),
                             'position_tolerance_m': SUPPLY_POSITION_TOLERANCE_M,
                             'position_check': position_check(
                                 [(row['token'], supply['by_slot'][row['slot']].get('position'),
                                   authored['supply'][row['token']]['position'])
                                  for row in providers if row['join'] == 'token']),
                             'allocation_order': supply['allocation_order'],
                             'unbound_authored_tokens': sorted(set(authored['supply'])
                                                               - {row['token'] for row in providers})}})
    return layer


def join_domination(census, authored, objectives, spawns):
    label = f'{census["map"]} domination core'
    loaded = census['phases']['level_loaded']['families']
    missing = []
    if objectives['startup'] is None:
        missing.append('mission_start: no mission_started phase with objective network states')
    if objectives['ordered_tokens'] is None:
        missing.append('sim_schedule: no objective registration order; '
                       + (objectives['ordered_tokens_note'] or 'no confirmed authored ObjectID = net index'))
    decoded_owners = all(row['owner_team'] is not None for row in objectives['objects'])
    if not decoded_owners:
        missing.append('owners: no decoded objective owner team')
    if spawns['forward_spawn_basis'] != 'census_decoded':
        missing.append('fsp_contracts: no decoded objective ForwardSpawnPoint (authored links only)')
    if objectives['trigger_index_basis'] in (None, 'authored_order'):
        missing.append('triggers: no census trigger order (authored order only)')
    if FAMILY['squad'] not in loaded:
        missing.append('squads: no squad family (9) in the census')
    missing.append('squad contents: not decoded by the census')
    squads = [{'token': entry['token'], 'slot': entry['slot']}
              for entry in sorted(loaded.get(FAMILY['squad'], {'by_slot': {}})['by_slot'].values(),
                                  key=lambda e: e['slot'])]
    platoons = []
    if FAMILY['platoon'] not in loaded:
        missing.append('platoons: no platoon family (11) in the census')
    else:
        for entry in sorted(loaded[FAMILY['platoon']]['by_slot'].values(), key=lambda e: e['slot']):
            if entry['token'] is None:
                continue
            if authored['platoons']:
                require(entry['token'] in authored['platoons'], f'{label}: platoon {entry["token"]} is not authored')
            platoons.append({'token': entry['token'], 'slot': entry['slot']})
    layer = header('mag_v212_domination_core_bindings', census, authored)
    layer.update({
        'mission_start': None if objectives['startup'] is None else [
            {'token': row['token'], 'client_network_index': row['object_index'],
             'active': row['authored_active'], 'level_loaded_state': row['level_loaded_state'],
             'mission_started_state': row['mission_started_state']}
            for row in objectives['startup']['observed']],
        'sim_schedule': None if objectives['ordered_tokens'] is None else
        {'ordered_tokens': objectives['ordered_tokens']},
        'missing': missing,
        'owners': [{'token': row['token'], 'object_index': row['object_index'], 'owner_team': row['owner_team']}
                   for row in objectives['objects']] if decoded_owners else None,
        'fsp_contracts': spawns['forward_spawns'] if spawns['forward_spawn_basis'] == 'census_decoded' else None,
        'squads': squads,
        'platoons': platoons,
        'poses': [{'token': row['token'], 'object_index': row['object_index'], 'triggers': row['triggers']}
                  for row in objectives['objects']],
    })
    return layer


def load_trigger_orders(raws):
    """{orders: {label: {objective token: [trigger tokens]}}, snapshots: {sha256}} of
    decode-v212-census-triggers.py outputs."""
    orders, snapshots = {}, set()
    for name, raw in raws:
        doc = parse(raw, name)
        require(doc.get('format') == 'mag_v212_census_trigger_order' and doc.get('schema_version') == 2
                and doc.get('engine_sha256') == ENGINE_SHA, f'{name}: not a 2.12 census trigger order (schema 2)')
        snapshots |= {row['sha256'] for row in doc['snapshots']}
        for label, objectives in doc['orders'].items():
            table = {hex32(token, name): [hex32(t, name) for t in triggers] for token, triggers in objectives.items()}
            require(orders.setdefault(label, table) == table, f'{name}: conflicting trigger order for {label}')
    return {'orders': orders, 'snapshots': snapshots}


def join(census, authored, trigger_orders=None, rule=None):
    """All layers for one census. Domination rows also get the core layer."""
    objectives = join_objectives(census, authored, trigger_orders, rule)
    spawns = join_spawns(census, authored, objectives)
    layers = {'objective-slot-bindings': objectives, 'spawn-pool-bindings': spawns,
              'supply-bindings': join_supply(census, authored)}
    if census['row']['mode'] == 'domination':
        layers['domination-core-bindings'] = join_domination(census, authored, objectives, spawns)
    return layers


def compare_rows(joined):
    """Slot differences between rows of the same map: {map: [differences]}."""
    report = {}
    by_map = {}
    for (game_map, row), layers in joined.items():
        by_map.setdefault(game_map, []).append((row, layers))
    for game_map, rows in sorted(by_map.items()):
        differences = []
        first_row, first = rows[0]
        for row, layers in rows[1:]:
            for layer, key, index in (('objective-slot-bindings', 'objects', 'object_index'),
                                      ('spawn-pool-bindings', 'points', 'index')):
                left = {r['token']: r[index] for r in first[layer][key]}
                right = {r['token']: r[index] for r in layers[layer][key]}
                for token in sorted(set(left) | set(right)):
                    if left.get(token) != right.get(token):
                        differences.append({'layer': layer, 'token': token, first_row: left.get(token),
                                            row: right.get(token)})
        report[game_map] = {'rows': [row for row, _ in rows], 'differences': differences}
    return report


def encode(value):
    return (json.dumps(value, indent=1, sort_keys=True) + '\n').encode()


def write_new(path, raw):
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open('xb') as stream:
        stream.write(raw)
    return sha(raw)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source_sets.add_argument(parser)
    parser.add_argument('--census', type=Path, action='append', required=True, help='pool census JSON (repeatable)')
    parser.add_argument('--authored', type=Path, action='append', required=True,
                        help='2.12 authored catalog JSON (repeatable; every one must name the census map)')
    parser.add_argument('--trigger-order', type=Path, action='append', default=[],
                        help='decode-v212-census-triggers.py output (repeatable): the raw snapshots\' own trigger arrays')
    parser.add_argument('--engine', type=Path,
                        help='the 2.12 engine: Domination mission-start states come from its rule over the authored starts '
                             '(needed by the Domination gameplay objectives)')
    parser.add_argument('--output-dir', type=Path, required=True,
                        help='new directory outside the checkout; one <map>/<row>/ folder per census')
    args = parser.parse_args()
    try:
        require(args.source_set == source_sets.V212, 'the pool census join exists only for the 2.12 source set')
        output = args.output_dir.resolve()
        require(not output.is_relative_to(ROOT), 'output must be outside the public checkout')
        require(not output.exists(), 'refusing an existing output directory')
        authored_raw = [(str(path), path.read_bytes()) for path in args.authored]
        trigger_orders = load_trigger_orders([(str(path), path.read_bytes()) for path in args.trigger_order])
        rule = v212_mission_start.mission_start_rule(args.engine.read_bytes()) if args.engine else None
        joined, provenance = {}, {'format': 'mag_v212_pool_census_join_provenance', 'schema_version': 1,
                                  'source_set': source_sets.V212, 'engine_sha256': ENGINE_SHA, 'outputs': {}}
        groups = {}
        for path in args.census:
            raw = path.read_bytes()
            groups.setdefault(census_key(raw, str(path)), []).append((str(path), raw))
        for files in groups.values():
            census = load_census_group(files, files[0][0])
            authored = load_authored(authored_raw, census['map'])
            key = (census['map'], row_id(census['row']))
            require(key not in joined, f'two censuses for {key}')
            # Acquisition and Sabotage scripts move objectives at mission start; only Domination leaves
            # the authored starts as they are, so only its rows take the engine rule.
            joined[key] = join(census, authored, trigger_orders, rule if census['row']['mode'] == 'domination' else None)
            for name, layer in joined[key].items():
                relative = f'{key[0]}/{key[1]}/{name}.json'
                provenance['outputs'][relative] = {
                    'sha256': write_new(output / relative, encode(layer)),
                    'census_sha256': census['sha256'], 'captured_at': census['captured_at'],
                    'authored_sha256': layer['source']['authored_sha256']}
        provenance['row_comparison'] = compare_rows(joined)
        write_new(output / 'PROVENANCE.json', encode(provenance))
        print(json.dumps({'output_dir': str(output), 'layers': len(provenance['outputs'])}))
    except (OSError, ValueError, KeyError, TypeError) as error:
        parser.exit(1, f'{parser.prog}: {type(error).__name__}: {error}\n')


if __name__ == '__main__':
    main()
