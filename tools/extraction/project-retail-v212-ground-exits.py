#!/usr/bin/env python3
"""Project the 2.12 ground-vehicle passenger exits: the engine's exit rule and the qualified exits.

2.12 only (`--source-set retail-v2.12`); every input is a pinned 2.12 role or derived from one.

`project` writes two documents.

The exit rule (`mag_v212_ground_exit_rule`), per 2.12 ground vehicle model (APC, Truck, Escort of
each faction). Behaviour of the 2.12 engine, in our own words; every constant is read from the 2.12
engine through the native witnesses (`native-targets/v212-wave4-exit.json`, sections `w4exit_*`):
- The vehicle's collision bounds are its physics shape's cached box, widened on every side by the
  bounds tolerance. Exit candidates lie in the vehicle's horizontal model plane: a side distance
  (the larger of the box's two side extents plus the lateral margin) to the right and to the left,
  at longitudinal offsets that are whole multiples of a step. The step is half of the larger of the
  two box ends, each pushed out by the longitudinal margin plus the extra margin, and is at least
  one metre. A vehicle that is not moving forward searches backwards first.
- For each multiple 0..last index: the right candidate, then the left one, then (only when that
  offset lies beyond the box end pushed out by the centre margin) the centre one. The first
  candidate that passes the exit test is used. When the backward search finds none, the same search
  runs forwards. (A moving vehicle first tries only the offsets beyond its box; stationary vehicles,
  the only ones exits are projected for, never take that pass.) When no candidate passes, the
  engine lifts the occupant above the vehicle by the fallback lift; projected exits never use it.
- The exit test (ground classes): a sweep of the sight radius from the vehicle origin to the
  candidate must be free; a vertical ray from the ray start above the candidate down the ray length
  finds the floor; a floor further than the vertical threshold from the candidate rejects it; the
  feet go the feet offset above the floor; the character must fit at the clearance query point
  (the query offset above the floor); when the distance it measures from the floor to the feet
  exceeds the sight retest height, the sight sweep is repeated to that query point (the measured
  distance is the feet offset, below the retest height, so with the 2.12 constants it never is).
The 2.12 ground models are all of the wheeled class, which the dispatcher sends to this generator.

The qualified exits (`mag_v212_ground_exits`), per authored 2.12 ground point (spawn types 3, 7,
9) and faction: the stationary vehicle at its source placement (authored translation raised by the
model's placement height offset, authored rotation) runs the candidates through the exit test
against the map's 2.12 compiled static world. **Rules we chose, not engine facts**
(`engine_verified: false` in the document): the character's collision shape in the clearance query
is the 2.12 standing capsule (`scripts/character.zpr`) standing on the feet; the sight sweeps and
the clearance query see the static world only (no other vehicle, body or character); a candidate
must also survive the worker's transform and 1/32 m wire truncation with its feet at most 0.2 m
above the floor. Rows (`rows`) list every passing candidate in engine order, the input
`project-retail-apc-insertion.py --exits` reads; Domination's `bind-domination` wraps the rows of
one map for a census-bound ground source (`mag_domination_ground_exits_v1`).
"""
import argparse
import hashlib
import importlib.util
import json
import math
from pathlib import Path
import struct
import sys

TOOLS = Path(__file__).resolve().parent
ROOT = TOOLS.parents[1]
sys.path.insert(0, str(TOOLS))
import source_sets  # noqa: E402
import native_matcher  # noqa: E402

V212 = source_sets.V212
FACTIONS = ('Valor', 'Raven', 'SVER')
GROUND_TYPES = (3, 7, 9)
RULE = 'mag_v212_ground_exit_rule'
EXITS = 'mag_v212_ground_exits'
DOMINATION_EXITS = 'mag_domination_ground_exits_v1'
QUALIFICATION = 'neutral_static_ground_and_clearance'
WIRE_FLOOR_LIMIT = 0.2
SECTIONS = ('w4exit_ground_candidates', 'w4exit_exit_test', 'w4exit_dismount_dispatch', 'w4exit_vehicle_classes')


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def encode(value):
    return (json.dumps(value, indent=2, allow_nan=False) + '\n').encode()


def f32(value):
    return struct.unpack('<f', struct.pack('<f', value))[0]


def placer_module():
    spec = importlib.util.spec_from_file_location('v212_hospital_placer', TOOLS / 'project-retail-v212-hospital-placer.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


PLACER = placer_module()
add, sub, rotate, inverse_rotate = PLACER.add, PLACER.sub, PLACER.rotate, PLACER.inverse_rotate


# -- engine constants ---------------------------------------------------------------------------

def engine_constants(witnesses_raw):
    """The exit constants of the 2.12 engine from the native witnesses (complete sections only)."""
    document = json.loads(witnesses_raw)
    engine = source_sets.identity(V212, 'engine')
    sections = {name: native_matcher.witness_section(document, engine, name) for name in SECTIONS}
    candidates, test = sections['w4exit_ground_candidates']['values'], sections['w4exit_exit_test']['values']
    dispatch, classes = sections['w4exit_dismount_dispatch']['values'], sections['w4exit_vehicle_classes']['values']
    first, span = dispatch['ground_class_first'], dispatch['ground_class_span']
    # Both places test `class - 1 <= span` (unsigned): the ground classes are 1 .. 1 + span.
    require(first == test['ground_class_first'] == -1 and span == test['ground_class_span'] >= 0,
            'unexpected ground class range in the 2.12 exit code')
    ground = range(-first, -first + span + 1)
    require(classes['wheeled'] in ground and classes['tracked'] in ground,
            'the 2.12 wheeled class is not routed to the ground exit generator')
    for name in ('longitudinal_margin_vector', 'longitudinal_extra_vector', 'centre_margin_vector'):
        require(len(candidates[name]) == 4, f'{name} is not a vector')
    require(test['ray_length_vector'][1:] == [0.0, 0.0, 0.0], 'unexpected ray length vector')
    constants = {
        'bounds_tolerance': candidates['bounds_tolerance'],
        'lateral_margin': candidates['lateral_margin'],
        'longitudinal_margin': candidates['longitudinal_margin_vector'][0],
        'longitudinal_extra': candidates['longitudinal_extra_vector'][0],
        'longitudinal_half': candidates['longitudinal_half'],
        'longitudinal_minimum_step': candidates['longitudinal_minimum_step'],
        'longitudinal_minimum_rear_step': candidates['longitudinal_minimum_rear_step'],
        'longitudinal_last_index': candidates['longitudinal_last_index'],
        'centre_margin': candidates['centre_margin_vector'][0],
        'moving_threshold': candidates['moving_threshold'],
        'ray_start': test['ray_start'], 'ray_length': test['ray_length_vector'][0],
        'vertical_threshold': test['vertical_threshold'], 'feet_offset': test['feet_offset'],
        'clearance_query_offset': test['clearance_query_offset'],
        'sight_radius': test['sight_radius'], 'sight_retest_height': test['sight_retest_height'],
        'fallback_lift': dispatch['fallback_lift_vector'][0],
        'ground_classes': list(ground), 'wheeled_class': classes['wheeled'], 'tracked_class': classes['tracked'],
        'emplacement_class': classes['defensive_emplacement'], 'helo_class': dispatch['helo_class'],
    }
    require(constants['longitudinal_minimum_step'] > 0 > constants['longitudinal_minimum_rear_step']
            and constants['longitudinal_last_index'] >= 0 and constants['ray_length'] > 0,
            'unexpected 2.12 exit constants')
    evidence = {name: {'places': sections[name]['places'], 'changed_from_v1': sections[name]['changed_from_v1']}
                for name in SECTIONS}
    return constants, evidence, document


# -- candidate generation -----------------------------------------------------------------------

def inflated_box(center, half, tolerance):
    low = [f32(f32(c - h) - tolerance) for c, h in zip(center, half)]
    high = [f32(f32(c + h) + tolerance) for c, h in zip(center, half)]
    return low, high


def model_candidates(center, half, k, forward_speed=0.0):
    """Model-local exit candidates of one physics box in engine search order (f32 arithmetic)."""
    low, high = inflated_box(center, half, k['bounds_tolerance'])
    lateral = f32(max(abs(low[0]), abs(high[0])) + k['lateral_margin'])
    rear = abs(f32(f32(low[2] - k['longitudinal_margin']) - k['longitudinal_extra']))
    front = f32(f32(high[2] + k['longitudinal_margin']) + k['longitudinal_extra'])
    reach = max(rear, front)
    step = f32((reach if forward_speed < 0 else -reach) * k['longitudinal_half'])
    if step > 0:
        step = max(step, k['longitudinal_minimum_step'])
    elif step < 0:
        step = min(step, k['longitudinal_minimum_rear_step'])
    centre_low = f32(low[2] - k['centre_margin'])
    centre_high = f32(high[2] + k['centre_margin'])
    rows, seen = [], set()
    for search, direction in enumerate((step, -step)):
        for index in range(k['longitudinal_last_index'] + 1):
            offset = f32(direction * index)
            beyond = centre_low > offset if offset < 0 else centre_high < offset
            for side, x in (('right', lateral), ('left', -lateral), ('centre', 0.0)):
                if side == 'centre' and not beyond:
                    continue
                local = [x, 0.0, offset + 0.0]
                key = tuple(local)
                rows.append({'search': 'first' if search == 0 else 'reversed', 'multiple': index, 'side': side,
                             'local_xyz': local, 'repeat_of_earlier': key in seen})
                seen.add(key)
    return {'box_min_xyz': low, 'box_max_xyz': high, 'lateral': lateral, 'step': step,
            'centre_beyond_rear': centre_low, 'centre_beyond_front': centre_high, 'candidates': rows}


# -- exit test against the static world ---------------------------------------------------------

def sweep_clear(world, start, end, radius):
    low, high = sorted((start, end), key=lambda point: point[1])
    return world.capsule_clearance(low, high, radius) >= radius


def floor_below(world, x, z, top, bottom):
    rows = [row for row in world.surfaces(x, z) if bottom <= row[0] <= top]
    return max(rows) if rows else None


def capsule_margin(world, feet, capsule):
    centre = feet[1] + capsule['centre_height']
    low = [feet[0], centre - capsule['half_height'], feet[2]]
    high = [feet[0], centre + capsule['half_height'], feet[2]]
    return world.capsule_clearance(low, high, capsule['radius']) - capsule['radius']


def f32_rotate(q, v):
    """The worker's f32 quaternion rotation (vehicle_exit.rs BunkerTransform::rotate)."""
    qx, qy, qz, qw = (f32(c) for c in q)
    x, y, z = (f32(c) for c in v)
    t = [f32(2.0 * f32(f32(qy * z) - f32(qz * y))), f32(2.0 * f32(f32(qz * x) - f32(qx * z))),
         f32(2.0 * f32(f32(qx * y) - f32(qy * x)))]
    return [f32(f32(f32(x + f32(qw * t[0])) + f32(qy * t[2])) - f32(qz * t[1])),
            f32(f32(f32(y + f32(qw * t[1])) + f32(qz * t[0])) - f32(qx * t[2])),
            f32(f32(f32(z + f32(qw * t[2])) + f32(qx * t[1])) - f32(qy * t[0]))]


def wire(value):
    """The worker's 1/32 m truncation toward zero (correction_ack::quantized)."""
    magnitude = abs(f32(value))
    whole = int(magnitude)
    out = f32((whole * 32 + int(f32(f32(magnitude - whole) * 32.0))) / 32.0)
    return -out if value < 0 else out


def worker_feet(origin, rotation, feet):
    """Feet as the worker publishes them from the stored model offset."""
    offset = [f32(v) for v in inverse_rotate(rotation, sub(feet, origin))]
    turned = f32_rotate(rotation, offset)
    return [wire(f32(o + t)) for o, t in zip(origin, turned)]


def test_candidate(world, origin, rotation, local, capsule, k):
    """Run one candidate through the engine's exit test and the worker checks; (row, reason)."""
    point = add(origin, rotate(rotation, local))
    row = {'candidate_xyz': point}
    if not sweep_clear(world, origin, point, k['sight_radius']):
        return row, 'sight sweep from the vehicle origin is blocked'
    hit = floor_below(world, point[0], point[2], point[1] + k['ray_start'], point[1] - k['ray_length'])
    if hit is None:
        return row, 'no static floor under the candidate'
    floor = hit[0]
    row['floor_y'] = floor
    if abs(floor - point[1]) > k['vertical_threshold']:
        return row, 'floor beyond the vertical threshold'
    feet = [point[0], floor + k['feet_offset'], point[2]]
    row['feet_xyz'] = feet
    margin = capsule_margin(world, feet, capsule)
    row['capsule_margin'] = margin
    if margin < 0:
        return row, 'standing capsule touches static collision'
    # The engine measures the retest distance from the floor to the feet (always the feet offset),
    # and sweeps to the clearance query point when it is exceeded.
    if abs(feet[1] - floor) > k['sight_retest_height'] and not sweep_clear(
            world, origin, [point[0], floor + k['clearance_query_offset'], point[2]], k['sight_radius']):
        return row, 'second sight sweep is blocked'
    published = worker_feet(origin, rotation, feet)
    row['worker_feet_xyz'] = published
    if not (0 <= published[0] < 2048 and 0 <= published[2] < 2048 and abs(published[1]) < 2048):
        return row, 'worker feet outside the wire bounds'
    wire_hit = floor_below(world, published[0], published[2], published[1] + k['ray_start'],
                           published[1] - k['ray_length'])
    if wire_hit is None or not 0 < published[1] - wire_hit[0] <= WIRE_FLOOR_LIMIT:
        return row, 'worker feet leave the floor band after wire truncation'
    if capsule_margin(world, published, capsule) < 0:
        return row, 'standing capsule touches static collision after wire truncation'
    return row, None


# -- documents ----------------------------------------------------------------------------------

def euler_quaternion(degrees, order):
    """Quaternion of the column-vector product of axis rotations in `order` (axis indices, degrees)."""
    q = [0.0, 0.0, 0.0, 1.0]
    for index in order:
        half = math.radians(degrees[index]) / 2
        axis = [0.0, 0.0, 0.0, math.cos(half)]
        axis[index] = math.sin(half)
        ax, ay, az, aw = q
        bx, by, bz, bw = axis
        q = [aw * bx + ax * bw + ay * bz - az * by, aw * by - ax * bz + ay * bw + az * bx,
             aw * bz + ax * by - ay * bx + az * bw, aw * bw - ax * bx - ay * by - az * bz]
    return q


def order_sensitivity(degrees, locals_):
    """Largest displacement of a local point between the catalog order (Rz*Ry*Rx) and the reverse one."""
    catalog, reverse = euler_quaternion(degrees, (2, 1, 0)), euler_quaternion(degrees, (0, 1, 2))
    return max((math.dist(rotate(catalog, v), rotate(reverse, v)) for v in locals_), default=0.0)


def check_inputs(sources, bounds, witnesses_doc, world_docs):
    require(sources.get('format') == 'mag_v212_ground_vehicle_sources' and sources.get('source_set') == V212
            and sources['game_archive_sha256'] == source_sets.identity(V212, 'game_archive')
            and sources['main_archive_sha256'] == source_sets.identity(V212, 'main_archive'),
            'ground sources are not the 2.12 authored ground vehicle sources')
    require(bounds.get('format') == 'mag_v212_vehicle_chassis_bounds' and bounds.get('source_set') == V212
            and bounds['sources']['retail_main_sha256'] == source_sets.identity(V212, 'main_archive')
            and bounds['sources']['retail_elf_sha256'] == source_sets.identity(V212, 'engine'),
            'chassis bounds are not the 2.12 vehicle chassis bounds')
    require(witnesses_doc.get('source_set') == V212, 'native witnesses are not 2.12')
    for name, document in world_docs.items():
        metadata = document.get('metadata', {})
        require(document.get('format') == 'mag_collision_world' and document.get('coordinate_space') == 'world'
                and metadata.get('map_name') == name and metadata.get('build') == PLACER.BUILD
                and f'Original CLV SHA256 {source_sets.level_clv(V212, name)}' in metadata.get('provenance', []),
                f'static collision world is not the 2.12 {name} world')


def project(witnesses_raw, sources_raw, bounds_raw, game_raw, worlds):
    """(rule bytes, exits bytes) for the maps in `worlds` (map -> static world bytes)."""
    k, evidence, witnesses_doc = engine_constants(witnesses_raw)
    sources, bounds = json.loads(sources_raw), json.loads(bounds_raw)
    world_docs = {name: json.loads(raw) for name, raw in worlds.items()}
    check_inputs(sources, bounds, witnesses_doc, world_docs)
    require(bounds['sources']['ground_sources_sha256'] == sha(sources_raw),
            'chassis bounds were measured for different ground sources')
    game_sha = source_sets.check(V212, 'game_archive', game_raw)
    from archive import Psarc
    capsule_raw = PLACER.member(Psarc(game_raw), PLACER.CHARACTER)
    capsule = PLACER.capsule_from(PLACER.parse_zpr(capsule_raw, PLACER.CHARACTER))
    boxes = {}
    for row in bounds['variants']:
        if row['kind'] == 'ground':
            key = f"{row['spawn_type']}:{FACTIONS[row['faction']]}"
            require(key not in boxes, f'duplicate chassis bounds for {key}')
            boxes[key] = row
    models = {}
    for key, variant in sorted(sources['variants'].items()):
        box = boxes.get(key)
        require(box is not None and box['physics_file'] == variant['physics_file']
                and box['vehicle_type_token'] == variant['vehicle_type_token'],
                f'no 2.12 chassis bounds for ground variant {key}')
        generated = model_candidates(box['cached_shape_center_xyz'], box['cached_shape_half_extents_xyz'], k)
        models[key] = dict({'type': variant['type'], 'registered_type': variant['registered_type'],
                            'faction': variant['faction'], 'properties_member': variant['properties_member'],
                            'properties_sha256': variant['properties_sha256'],
                            'physics_file': variant['physics_file'], 'physics_member': box['member'],
                            'physics_packfile_sha256': box['packfile_sha256'],
                            'placement_y_offset': variant['placement_y_offset']}, **generated)
    rule = {
        'format': RULE, 'schema_version': 1, 'source_set': V212,
        'retail_elf_sha256': source_sets.identity(V212, 'engine'),
        'native_witnesses_sha256': sha(witnesses_raw), 'ground_sources_sha256': sha(sources_raw),
        'chassis_bounds_sha256': sha(bounds_raw), 'game_archive_sha256': game_sha,
        'character_properties_sha256': sha(capsule_raw),
        'engine_verified': True,
        'engine': {'constants': k, 'evidence': evidence,
                   'candidate_rule': ('box = cached physics box widened by bounds_tolerance; lateral = '
                                      'max(|box.min.x|, |box.max.x|) + lateral_margin; step = -max(|box.min.z - '
                                      'longitudinal_margin - longitudinal_extra|, box.max.z + longitudinal_margin + '
                                      'longitudinal_extra) * longitudinal_half, at most longitudinal_minimum_rear_step '
                                      '(stationary vehicle); for multiples 0..longitudinal_last_index: right (+lateral), '
                                      'left (-lateral), centre when the offset is beyond the box end widened by '
                                      'centre_margin; then the same search with the step reversed; model-local '
                                      '(x, 0, offset) about the vehicle origin'),
                   'test_rule': ('sight sweep (sight_radius) origin -> candidate; floor = first hit of the vertical '
                                 'ray from candidate + ray_start down ray_length; reject |floor - candidate| > '
                                 'vertical_threshold; feet = floor + feet_offset; character clearance query at floor + '
                                 'clearance_query_offset; when |feet - floor| > sight_retest_height (never: it is the '
                                 'feet offset) repeat the sight sweep to the clearance query point'),
                   'fallback': 'no candidate passes: occupant placed fallback_lift above the vehicle origin'},
        'rules_we_chose': {
            'engine_verified': False,
            'character_shape': dict(capsule, rule=('the clearance query uses the 2.12 standing capsule '
                                                   '(scripts/character.zpr) standing on the feet; the engine passes '
                                                   'the character physics shape, which is not decoded here')),
            'world': 'sight sweeps and clearance see the 2.12 compiled static world only',
            'vehicle_state': 'stationary at its source placement (forward speed 0, below the moving threshold)',
            'wire': f'worker transform + 1/32 m truncation keeps the feet within {WIRE_FLOOR_LIMIT} m above the floor '
                    'and the capsule clear',
        },
        'placement': PLACER.verified_placement_rule(witnesses_raw),
        'models': models,
    }
    rule_raw = encode(rule)
    rows, unqualified, sensitivities, gaps = [], [], [], []
    for row in sorted(sources['maps'], key=lambda row: row['map']):
        name = row['map']
        if name not in world_docs:
            continue
        require(row['level_clv_sha256'] == source_sets.level_clv(V212, name), f'{name}: ground sources level differs')
        world = PLACER.StaticWorld(world_docs[name])
        for point in row['points']:
            if point['spawn_type'] not in GROUND_TYPES or point['registered_type'] is None:
                continue
            transform = point['source_transform']
            for faction in FACTIONS:
                key = f"{point['spawn_type']}:{faction}"
                model = models.get(key)
                if model is None:
                    continue
                base = [f32(v) for v in transform['position_xyz']]
                origin = [base[0], f32(base[1] + model['placement_y_offset']), base[2]]
                rotation = list(transform['rotation_xyzw'])
                passing, rejected = [], []
                for index, candidate in enumerate(model['candidates']):
                    if candidate['repeat_of_earlier']:
                        continue
                    tested, reason = test_candidate(world, origin, rotation, candidate['local_xyz'], capsule, k)
                    entry = {'native_index': index, 'search': candidate['search'], 'multiple': candidate['multiple'],
                             'side': candidate['side'], **tested}
                    if reason is None:
                        passing.append(dict(entry, position_world=tested['feet_xyz'],
                                            ranking_offset_model=candidate['local_xyz']))
                    else:
                        rejected.append(dict(entry, reason=reason))
                sensitivity = order_sensitivity(transform['rotation_euler_degrees'],
                                                [c['local_xyz'] for c in model['candidates']])
                sensitivities.append(sensitivity)
                gap = PLACER.floor_gap(world, transform['position_xyz'])
                if point['snap_to_terrain']:
                    gaps.append(abs(gap) if gap is not None else math.inf)
                record = {'map': name, 'spawn_token': point['token'], 'faction': FACTIONS.index(faction),
                          'spawn_type': point['spawn_type'], 'team': point['team'],
                          'authored_active': point['authored_active'], 'model': key,
                          'vehicle_world_position': origin, 'rotation_xyzw': rotation,
                          'placement_checks': {'authored_snap_to_terrain': point['snap_to_terrain'],
                                               'authored_floor_gap_m': gap,
                                               'reverse_euler_order_displacement_m': sensitivity}}
                if passing:
                    rows.append(dict(record, qualification=QUALIFICATION,
                                     provenance={'rule_sha256': sha(rule_raw),
                                                 'collision_world_sha256': sha(worlds[name]),
                                                 'engine_verified_rule': True,
                                                 'rules_we_chose_engine_verified': False},
                                     candidates=passing, rejected=rejected))
                else:
                    unqualified.append(dict(record, rejected=rejected))
    exits = {'format': EXITS, 'schema_version': 1, 'source_set': V212, 'rule_sha256': sha(rule_raw),
             'retail_elf_sha256': rule['retail_elf_sha256'], 'ground_sources_sha256': sha(sources_raw),
             'collision_worlds_sha256': {name: sha(raw) for name, raw in sorted(worlds.items())},
             'engine_verified': False,
             'note': ('Candidate order and the exit-test constants are 2.12 engine facts; the clearance shape, '
                      'the static-only world and the wire check are rules we chose (see the rule document).'),
             'placement_checks': {'snap_points_max_abs_floor_gap_m': max(gaps, default=0.0),
                                  'reverse_euler_order_displacement_max_m': max(sensitivities, default=0.0)},
             'rows': rows, 'unqualified': unqualified}
    return rule_raw, encode(exits)


def bind_domination(exits_raw, ground_raw, map_name):
    """`mag_domination_ground_exits_v1` for one map: the qualified APC rows of a census-bound ground source."""
    exits, ground = json.loads(exits_raw), json.loads(ground_raw)
    require(exits.get('format') == EXITS and exits.get('source_set') == V212, 'expected 2.12 ground exits')
    require(ground.get('format') == 'mag_domination_ground_sources_v1' and ground.get('source_set') == V212
            and ground['native_elf_sha256'] == source_sets.identity(V212, 'engine'),
            'expected a census-bound 2.12 Domination ground source')
    maps = [row for row in ground['maps'] if row['map'] == map_name]
    require(len(maps) == 1, f'ground source has no {map_name} row')
    apcs = {row['spawn_point_token'] for row in maps[0]['rows'] if row['spawn_type'] == 3}
    require(apcs, f'{map_name} has no APC rows')
    rows = [row for row in exits['rows'] if row['map'] == map_name and row['spawn_token'] in apcs]
    for token in sorted(apcs):
        transform = next(row['source_transform'] for row in maps[0]['rows'] if row['spawn_point_token'] == token)
        found = [row for row in rows if row['spawn_token'] == token]
        require(found, f'{map_name} APC {token} has no qualified exits')
        for row in found:
            base = [f32(v) for v in transform['position_xyz']]
            require(row['vehicle_world_position'][0] == base[0] and row['vehicle_world_position'][2] == base[2]
                    and row['rotation_xyzw'] == transform['rotation_xyzw'],
                    f'{map_name} APC {token} exits were qualified at another placement')
    return encode({'format': DOMINATION_EXITS, 'ground_source_sha256': sha(ground_raw),
                   'exits_sha256': sha(exits_raw), 'source_set': V212, 'map': map_name, 'rows': rows})


def write(path, raw, check):
    if check:
        require(path.read_bytes() == raw, f'output differs at {path}')
    else:
        with path.open('xb') as stream:
            stream.write(raw)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source_sets.add_argument(parser)
    commands = parser.add_subparsers(dest='command', required=True)
    run = commands.add_parser('project')
    for name in ('native-witnesses', 'ground-sources', 'chassis-bounds', 'game-archive', 'rule-output', 'exits-output'):
        run.add_argument('--' + name, type=Path, required=True)
    run.add_argument('--world', action='append', required=True, metavar='MAP=PATH')
    run.add_argument('--check', action='store_true')
    bind = commands.add_parser('bind-domination')
    for name in ('exits', 'ground-sources', 'output'):
        bind.add_argument('--' + name, type=Path, required=True)
    bind.add_argument('--map', required=True)
    bind.add_argument('--check', action='store_true')
    args = parser.parse_args()
    if args.source_set != V212:
        parser.error('ground exits are projected for retail-v2.12 only')
    try:
        if args.command == 'bind-domination':
            write(args.output, bind_domination(args.exits.read_bytes(), args.ground_sources.read_bytes(), args.map),
                  args.check)
            return
        worlds = {}
        for entry in args.world:
            name, _, path = entry.partition('=')
            require(name and path and name not in worlds, f'invalid --world {entry}')
            worlds[name] = Path(path).read_bytes()
        outputs = [args.rule_output, args.exits_output]
        require(len({p.resolve() for p in outputs}) == 2
                and not any(p.resolve().is_relative_to(ROOT) for p in outputs), 'outputs must be distinct and outside the checkout')
        rule, exits = project(args.native_witnesses.read_bytes(), args.ground_sources.read_bytes(),
                              args.chassis_bounds.read_bytes(), args.game_archive.read_bytes(), worlds)
        write(args.rule_output, rule, args.check)
        write(args.exits_output, exits, args.check)
    except (KeyError, ValueError, OSError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')


if __name__ == '__main__':
    main()
