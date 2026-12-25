#!/usr/bin/env python3
"""Project the 2.12 field-hospital placer sources: placer inputs, static exit clearance and passenger pose.

Offline and 2.12 only (`--source-set retail-v2.12`); every input is a pinned 2.12 role or is derived
from one, and nothing from v1.0 is read. Three documents are written:

Placer inputs (`mag_retail_domination_hospital_placer_inputs`, `source_set: retail-v2.12`):
  for every requested map, each field-hospital spawn point of the set's `retail_maps` catalog (spawn
  type 8, a mountable emplacement-class vehicle type) with its token, team, squad link, vehicle type
  token, authored translation and Euler rotation; and per owner faction the emplacement properties
  file of the 2.12 game archive (mount points, seats, dismount offsets, placement height offset) and
  the 2.12 model's render hierarchy member in the 2.12 global resources overlay (`main_archive`).
  Runtime indices are not part of it: spawn indices and emplacement slots come from the census.

Static clearance (`mag_retail_domination_hospital_static_clearance`):
  Placement: the emplacement origin is the authored translation raised along world Y by the
  properties' `Placement_Y_Offset`, and its orientation the authored Euler angles under the
  catalog's convention (Rz*Ry*Rx, degrees). This is the catalog's provisional rule; the 2.12 engine
  placer is not re-derived here and the document says so (`placement_rule.engine_verified: false`).
  With `--native-witnesses` (sections `w4placer_*` of `native-targets/v212-wave4-exit.json`) the
  height offset part is checked against the 2.12 engine: the placement offset property's field is the
  one read at initial creation and at respawn (`placement_rule.height_offset.engine_verified: true`);
  the rotation convention and terrain snap stay rules we chose, and each placement records how much
  they could matter on 2.12 data: the authored translation's height over the static floor (snap
  points) and how far its exits move between the catalog Euler order and the reverse order.
  Exits: each dismount offset is rotated into the world from the origin. The floor under it is the
  highest static collision surface (the map's 2.12 compiled static world) directly below that point,
  no further under it than the placement height offset plus one standing-character height. The feet stand the capsule keep distance above
  that floor. The exit is clear when the 2.12 standing capsule (`scripts/character.zpr`: radius,
  half height, centre height) placed on those feet touches no static triangle and no placed hospital
  body (each emplacement's model-local collision mesh from `main_archive`, posed like the hospital;
  bodies never count as floor). Rejected exits are
  listed with their reason; a hospital needs at least one clear exit.

Passenger pose (`mag_domination_hospital_passenger_pose_v1`, 2.12):
  the passenger seat names no model node, so passengers take node zero of the 2.12 model; its local
  reference translation, rotation and scale are recorded per faction, with the seat count and the
  authored `occupantIsVisible` (null when the properties leave it to the engine default).
"""
import argparse
import hashlib
import json
import math
from pathlib import Path
import runpy
import sys
import zlib

TOOLS = Path(__file__).resolve().parent
ROOT = TOOLS.parents[1]
sys.path.insert(0, str(TOOLS))
sys.path.insert(0, str(ROOT / 'tools/collision'))
import source_sets  # noqa: E402
import native_matcher  # noqa: E402

V212 = source_sets.V212
FACTIONS = {'Valor': 0, 'Raven': 1, 'SVER': 2}
EMPLACEMENT_CLASS = 'VehicleClass_DefensiveEmplacement'
PLACER = 'mag_retail_domination_hospital_placer_inputs'
CLEARANCE = 'mag_retail_domination_hospital_static_clearance'
POSE = 'mag_domination_hospital_passenger_pose_v1'
POSE_SCOPE = 'retail_unresolved_passenger_node_zero_local_pose'
BUILD = 'retail-bcus98110-02.12'
RENDER_HIERARCHY = 'a4f4d23c'
CHARACTER = 'scripts/character.zpr'
CAPSULE = {'radius': 'fCapsule_StandRadius', 'half_height': 'fCapsule_StandHalfheight',
           'centre_height': 'fCapsule_StandCenter', 'keep_distance': 'fCapsule_StandKeepDistance'}
CELL = 4.0
PLACEMENT_RULE = {
    'origin': 'authored translation + (0, Placement_Y_Offset, 0)',
    'rotation': 'authored Euler degrees, column-vector Rz*Ry*Rx',
    'terrain_snap': 'none',
    'engine_verified': False,
    'missing_engine_fact': ('the 2.12 level-load emplacement creation (placement height offset, Euler convention, '
                            'snap-to-terrain handling) has no confident 2.12 counterpart to the v1.0 functions; '
                            'see native-targets/v212-wave3-struct.json placer targets'),
}


def verified_placement_rule(witnesses_raw):
    """The placement rule with its height offset part checked against the 2.12 engine witnesses."""
    document = json.loads(witnesses_raw)
    engine = source_sets.identity(V212, 'engine')
    height = native_matcher.witness_section(document, engine, 'w4placer_height_offset')
    transform = native_matcher.witness_section(document, engine, 'w4placer_transform')
    values = height['values']
    require(values['placement_offset_field'] == values['initial_offset_read'] == values['respawn_offset_read'],
            'the 2.12 creation and respawn reads are not the Placement_Y_Offset field')
    rule = dict(PLACEMENT_RULE)
    rule['missing_engine_fact'] = ('the 2.12 instance transform composition (Euler convention) and any snap-to-terrain '
                                   'reader have no confident 2.12 counterpart; the height offset is engine-verified')
    rule['native_witnesses_sha256'] = sha(witnesses_raw)
    rule['height_offset'] = {
        'engine_verified': True,
        'rule': ('the Placement_Y_Offset property (its registered field) is added once to the authored translation at '
                 'initial creation and at respawn; respawn then sets the operational state'),
        'values': values, 'places': height['places']}
    rule['rotation'] = {
        'engine_verified': False, 'rule': PLACEMENT_RULE['rotation'],
        'missing_engine_fact': ('the 2.12 instance transform keeps the v1.0 set-up and degrees-to-radians windows '
                                '(instance_degrees_to_radians) but its rotation composition is restructured: no '
                                'confident 2.12 counterpart for the composition windows'),
        'values': transform['values'], 'places': transform['places']}
    rule['terrain_snap'] = {
        'engine_verified': False, 'rule': 'none: the authored translation is used as is',
        'missing_engine_fact': ('the snap property is registered (snap_to_terrain_field) but no 2.12 reader that moves '
                                'a vehicle placement was matched')}
    return rule


def floor_gap(world, point):
    """Height of `point` over the highest static surface under it (None without one)."""
    below = [row[0] for row in world.surfaces(point[0], point[2]) if point[1] - 50 <= row[0] <= point[1] + 0.5]
    return point[1] - max(below) if below else None


def reverse_order_displacement(degrees, offsets):
    """Largest move of a local offset between the catalog Euler order (Rz*Ry*Rx) and the reverse one."""
    reverse = [0.0, 0.0, 0.0, 1.0]
    for index in (0, 1, 2):
        half = math.radians(degrees[index]) / 2
        axis = [0.0, 0.0, 0.0, math.cos(half)]
        axis[index] = math.sin(half)
        ax, ay, az, aw = reverse
        bx, by, bz, bw = axis
        reverse = [aw * bx + ax * bw + ay * bz - az * by, aw * by - ax * bz + ay * bw + az * bx,
                   aw * bz + ax * by - ay * bx + az * bw, aw * bw - ax * bx - ay * by - az * bz]
    catalog = euler_quaternion(degrees)
    return max((math.dist(rotate(catalog, v), rotate(reverse, v)) for v in offsets), default=0.0)


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def encode(value):
    return (json.dumps(value, indent=2, allow_nan=False) + '\n').encode()


def name_token(name):
    return zlib.crc32(name.lower().replace('\\', '/').encode('ascii'))


def hexa(value):
    return f'0x{value:08x}'


# -- geometry -----------------------------------------------------------------------------------

def sub(a, b):
    return [a[0] - b[0], a[1] - b[1], a[2] - b[2]]


def add(a, b):
    return [a[0] + b[0], a[1] + b[1], a[2] + b[2]]


def mul(a, s):
    return [a[0] * s, a[1] * s, a[2] * s]


def dot(a, b):
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]


def cross(a, b):
    return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]


def rotate(q, v):
    x, y, z, w = q
    t = mul(cross([x, y, z], v), 2.0)
    return add(add(v, mul(t, w)), cross([x, y, z], t))


def inverse_rotate(q, v):
    return rotate([-q[0], -q[1], -q[2], q[3]], v)


def euler_quaternion(degrees):
    """Unit quaternion of the column-vector Rz*Ry*Rx rotation (degrees)."""
    x, y, z = (math.radians(v) / 2 for v in degrees)
    sx, cx, sy, cy, sz, cz = math.sin(x), math.cos(x), math.sin(y), math.cos(y), math.sin(z), math.cos(z)
    return [sx * cy * cz - cx * sy * sz, cx * sy * cz + sx * cy * sz,
            cx * cy * sz - sx * sy * cz, cx * cy * cz + sx * sy * sz]


def closest_on_triangle(p, a, b, c):
    """Closest point of triangle abc to p (barycentric region test)."""
    ab, ac, ap = sub(b, a), sub(c, a), sub(p, a)
    d1, d2 = dot(ab, ap), dot(ac, ap)
    if d1 <= 0 and d2 <= 0:
        return a
    bp = sub(p, b)
    d3, d4 = dot(ab, bp), dot(ac, bp)
    if d3 >= 0 and d4 <= d3:
        return b
    vc = d1 * d4 - d3 * d2
    if vc <= 0 and d1 >= 0 and d3 <= 0:
        return add(a, mul(ab, d1 / (d1 - d3)))
    cp = sub(p, c)
    d5, d6 = dot(ab, cp), dot(ac, cp)
    if d6 >= 0 and d5 <= d6:
        return c
    vb = d5 * d2 - d1 * d6
    if vb <= 0 and d2 >= 0 and d6 <= 0:
        return add(a, mul(ac, d2 / (d2 - d6)))
    va = d3 * d6 - d5 * d4
    if va <= 0 and d4 - d3 >= 0 and d5 - d6 >= 0:
        return add(b, mul(sub(c, b), (d4 - d3) / ((d4 - d3) + (d5 - d6))))
    denominator = 1.0 / (va + vb + vc)
    return add(a, add(mul(ab, vb * denominator), mul(ac, vc * denominator)))


def segment_segment(p1, q1, p2, q2):
    """Squared distance between segments p1q1 and p2q2."""
    d1, d2, r = sub(q1, p1), sub(q2, p2), sub(p1, p2)
    a, e, f = dot(d1, d1), dot(d2, d2), dot(d2, r)
    if a <= 1e-12 and e <= 1e-12:
        return dot(r, r)
    if a <= 1e-12:
        s, t = 0.0, min(max(f / e, 0.0), 1.0)
    else:
        c = dot(d1, r)
        if e <= 1e-12:
            s, t = min(max(-c / a, 0.0), 1.0), 0.0
        else:
            b = dot(d1, d2)
            denominator = a * e - b * b
            s = min(max((b * f - c * e) / denominator, 0.0), 1.0) if denominator > 1e-12 else 0.0
            t = (b * s + f) / e
            if t < 0:
                s, t = min(max(-c / a, 0.0), 1.0), 0.0
            elif t > 1:
                s, t = min(max((b - c) / a, 0.0), 1.0), 1.0
    delta = sub(add(p1, mul(d1, s)), add(p2, mul(d2, t)))
    return dot(delta, delta)


def segment_crosses(p, q, a, b, c):
    edge1, edge2, direction = sub(b, a), sub(c, a), sub(q, p)
    h = cross(direction, edge2)
    det = dot(edge1, h)
    if abs(det) < 1e-12:
        return False
    inverse = 1.0 / det
    s = sub(p, a)
    u = inverse * dot(s, h)
    if u < 0 or u > 1:
        return False
    qv = cross(s, edge1)
    v = inverse * dot(direction, qv)
    if v < 0 or u + v > 1:
        return False
    t = inverse * dot(edge2, qv)
    return 0 <= t <= 1


def segment_triangle(p, q, a, b, c):
    """Squared distance between segment pq and triangle abc."""
    if segment_crosses(p, q, a, b, c):
        return 0.0
    best = min(dot(d, d) for d in (sub(p, closest_on_triangle(p, a, b, c)),
                                   sub(q, closest_on_triangle(q, a, b, c))))
    for u, v in ((a, b), (b, c), (c, a)):
        best = min(best, segment_segment(p, q, u, v))
    return best


class StaticWorld:
    """A 2.12 compiled static collision world indexed on a horizontal grid."""

    def __init__(self, document):
        self.triangles, self.grid, self.obstacles = [], {}, set()
        for instance in document['instances']:
            self.add(instance['vertices_xyz'], instance['triangles'])

    def add(self, vertices, triangles, obstacle=False):
        """Index a mesh; an obstacle blocks the standing capsule but is never a floor."""
        for triangle in triangles:
            a, b, c = (vertices[i] for i in triangle)
            index = len(self.triangles)
            self.triangles.append((a, b, c))
            if obstacle:
                self.obstacles.add(index)
            for gx in range(math.floor(min(a[0], b[0], c[0]) / CELL), math.floor(max(a[0], b[0], c[0]) / CELL) + 1):
                for gz in range(math.floor(min(a[2], b[2], c[2]) / CELL),
                                math.floor(max(a[2], b[2], c[2]) / CELL) + 1):
                    self.grid.setdefault((gx, gz), []).append(index)

    def near(self, x0, x1, z0, z1):
        found = set()
        for gx in range(math.floor(x0 / CELL), math.floor(x1 / CELL) + 1):
            for gz in range(math.floor(z0 / CELL), math.floor(z1 / CELL) + 1):
                found.update(self.grid.get((gx, gz), ()))
        return sorted(found)

    def surfaces(self, x, z):
        """(height, triangle index, upward normal y) of every surface over the vertical line at x, z."""
        result = []
        for index in self.near(x, x, z, z):
            if index in self.obstacles:
                continue
            a, b, c = self.triangles[index]
            det = (b[2] - c[2]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[2] - c[2])
            if abs(det) < 1e-12:
                continue
            l1 = ((b[2] - c[2]) * (x - c[0]) + (c[0] - b[0]) * (z - c[2])) / det
            l2 = ((c[2] - a[2]) * (x - c[0]) + (a[0] - c[0]) * (z - c[2])) / det
            l3 = 1.0 - l1 - l2
            if min(l1, l2, l3) < -1e-9:
                continue
            normal = cross(sub(b, a), sub(c, a))
            length = math.sqrt(dot(normal, normal))
            result.append((l1 * a[1] + l2 * b[1] + l3 * c[1], index, abs(normal[1]) / length if length else 0.0))
        return result

    def capsule_clearance(self, bottom, top, radius):
        """Smallest distance from the capsule's axis segment to any static triangle (capped search)."""
        reach = radius + 0.5
        best = math.inf
        for index in self.near(min(bottom[0], top[0]) - reach, max(bottom[0], top[0]) + reach,
                               min(bottom[2], top[2]) - reach, max(bottom[2], top[2]) + reach):
            a, b, c = self.triangles[index]
            if (min(a[1], b[1], c[1]) > top[1] + reach or max(a[1], b[1], c[1]) < bottom[1] - reach):
                continue
            best = min(best, segment_triangle(bottom, top, a, b, c))
        return math.sqrt(best)


def standing_height(capsule):
    return capsule['centre_height'] + capsule['half_height'] + capsule['radius']


def settle(world, point, capsule, max_drop):
    """Feet and clearance for one dismount point, or the reason it is rejected."""
    below = [row for row in world.surfaces(point[0], point[2]) if row[0] <= point[1]]
    if not below:
        return None, 'no static floor below the dismount point'
    floor, triangle, normal_y = max(below)
    if point[1] - floor > max_drop:
        return None, 'no static floor within the drop limit below the dismount point'
    feet = [point[0], floor + capsule['keep_distance'], point[2]]
    centre = feet[1] + capsule['centre_height']
    bottom = [feet[0], centre - capsule['half_height'], feet[2]]
    top = [feet[0], centre + capsule['half_height'], feet[2]]
    margin = world.capsule_clearance(bottom, top, capsule['radius']) - capsule['radius']
    row = {'feet_xyz': feet, 'floor_y': floor, 'floor_triangle': triangle,
           'floor_slope_degrees': math.degrees(math.acos(min(1.0, normal_y))), 'drop': point[1] - floor,
           'capsule_margin': margin}
    if margin < 0:
        return row, 'standing capsule touches static collision'
    return row, None


# -- sources ------------------------------------------------------------------------------------

def parse_zpr(raw, name):
    parser = runpy.run_path(str(TOOLS / 'extract-item-catalog.py'))
    return parser['normalize'](parser['Parser'](raw.decode('utf-8-sig'), name).parse())


def member(archive, name):
    path = '/run/mag/ps3/' + name
    require(archive.names.count(path) == 1, f'missing or ambiguous 2.12 member {path}')
    return archive.extract(archive.names.index(path) + 1)


def capsule_from(character):
    table = character.get('CharacterProperties', character)
    found = []

    def walk(node):
        if isinstance(node, dict):
            if 'Capsule' in node and isinstance(node['Capsule'], dict):
                found.append(node['Capsule'])
            for value in node.values():
                walk(value)
    walk(table)
    require(len(found) == 1, 'expected one character Capsule table')
    values = {key: float(found[0][field]) for key, field in CAPSULE.items()}
    require(all(math.isfinite(v) and v >= 0 for v in values.values()) and values['radius'] > 0,
            'invalid standing capsule')
    return values


def hospital_points(row):
    """Field-hospital spawn points of one retail maps row, keyed by token."""
    bunkers = {bunker['spawn']['name_token']: bunker for bunker in row['bunkers']}
    points = {}
    for point in row['points']:
        if point.get('spawn_type') != 8:
            continue
        token = point['name_token']
        require(token in bunkers, f'field-hospital point {token} has no emplacement row')
        bunker = bunkers[token]
        require(point['vehicle_mountable'] is True and point['scale_xyz'] == [1, 1, 1]
                and bunker['vehicle_variant']['Class'] == EMPLACEMENT_CLASS
                and bunker['vehicle_variant']['faction'] == point['faction'],
                f'unsupported field-hospital point {token}')
        links = point['squad_links']
        require(len(links) == 1, f'field-hospital point {token} needs one squad link')
        points[token] = (point, bunker)
    require(points, 'map has no field hospitals')
    return points


def faction_source(game, read_main_body, read_body_collision, variant):
    properties_name = 'scripts/vehicle/' + variant['PropertiesFileName']
    raw = member(game, properties_name)
    props = parse_zpr(raw, properties_name)['DefensiveEmplacementProperties']
    dismount = []
    for key, entry in props['DisMountPoints']['DisMountPointPropertiesList'].items():
        require(key == f'DisMountPointProperties{len(dismount)}', 'non-contiguous dismount list')
        dismount.append({'index': len(dismount),
                         'local_xyz': [float(v) for v in entry['DisMountPointProperties']['PositionOffset']]})
    mounts = []
    for key, entry in props['MountPoints']['MountPointPropertiesList'].items():
        require(key == f'MountPointProperties{len(mounts)}', 'non-contiguous mount list')
        row = entry['MountPointProperties']
        mounts.append({'local_offset': [float(v) for v in row['PositionOffset']], 'radius': float(row['Radius'])})
    seats = props['Seats']
    model_token = name_token(variant['ModelFileName'])
    body_member, body = read_main_body(model_token)
    physics_member, physics = read_body_collision(variant['PhysicsFileName'])
    return {
        'faction_id': FACTIONS[variant['faction']], 'source_member': '/run/mag/ps3/' + properties_name,
        'properties_source': 'vehicle/' + variant['PropertiesFileName'], 'sha256': sha(raw),
        'vehicle_name': variant['Name'], 'model': variant['ModelFileName'], 'model_token': hexa(model_token),
        'neutral_body': {'member': body_member, 'member_sha256': sha(body)},
        'body_collision': {'physics_file': variant['PhysicsFileName'], 'member': physics_member,
                           'packfile_sha256': [mesh['packfile_sha256'] for mesh in physics]},
        'placement_y_offset': float(props['Placement_Y_Offset']),
        'mounts': mounts, 'seats': seats, 'dismount_offsets': dismount,
    }, (body, physics)


def collision_locator(main_archive):
    """Model-local collision meshes of a physics file, from the 2.12 global resources overlay."""
    from zrb_records import parse as parse_zrb
    from packfile import parse_packfile

    def locate(physics_file):
        token = f'{name_token(physics_file):08x}'
        found = []
        for number, name in enumerate(main_archive.names, 1):
            if not name.endswith('.zrb'):
                continue
            body = main_archive.extract(number)
            if bytes.fromhex('2a8bdf5a' + token) not in body:
                continue
            try:
                rows = parse_zrb(body, retail13_compat=True)['records']
            except ValueError:
                continue  # resource containers in other layouts hold no collision record
            for row in rows:
                if row['class_token'] == '2a8bdf5a' and row['name_token'] == token:
                    found.append((name, body, row))
        require(len(found) == 1, f'expected one 2.12 collision resource for {physics_file}')
        name, body, row = found[0]
        require(row['physics_resource_type'] == 0 and row['packfiles'], 'unsupported hospital body collision')
        meshes = []
        for pack in row['packfiles']:
            raw = body[pack['offset']:pack['offset'] + pack['bytes']]
            parsed = parse_packfile(raw)
            require(parsed['packfile_sha256'] == pack['sha256'] and pack['parent_token'] == '00000000'
                    and not parsed['unsupported'] and not parsed['primitives'] and parsed['meshes']
                    and all(mesh['coordinate_space'] == 'collision_shape_local' for mesh in parsed['meshes']),
                    'unsupported hospital body collision pack')
            for mesh in parsed['meshes']:
                meshes.append({'packfile_sha256': pack['sha256'], 'vertices_xyz': mesh['vertices_xyz'],
                               'triangles': mesh['triangles']})
        return name, meshes
    return locate


def project(retail_maps_raw, game_raw, main_raw, worlds, maps, read_main_body=None, decode_model=None,
            read_body_collision=None, witnesses_raw=None):
    """The three 2.12 placer documents for `maps` (names); `worlds` maps a map to its static world bytes."""
    placement_rule = PLACEMENT_RULE if witnesses_raw is None else verified_placement_rule(witnesses_raw)
    retail_maps = source_sets.check(V212, 'retail_maps', retail_maps_raw)
    game_sha = source_sets.check(V212, 'game_archive', game_raw)
    main_sha = source_sets.check(V212, 'main_archive', main_raw)
    from archive import Psarc
    game = Psarc(game_raw)
    turrets = runpy.run_path(str(TOOLS / 'project-retail-hospital-turrets.py'))
    if read_main_body is None or read_body_collision is None:
        main_archive = Psarc(main_raw)
        read_main_body = read_main_body or turrets['body_locator'](main_archive)
        read_body_collision = read_body_collision or collision_locator(main_archive)
    decode_model = decode_model or turrets['read_model']
    capsule_raw = member(game, CHARACTER)
    capsule = capsule_from(parse_zpr(capsule_raw, CHARACTER))
    catalog = json.loads(retail_maps_raw)
    rows = {row['map']['map']: row for row in catalog['maps']}
    placer_maps, faction_sources, bodies = [], {}, {}
    for name in maps:
        require(name in rows and rows[name]['source']['clv_sha256'] == source_sets.level_clv(V212, name),
                f'retail maps catalog has no 2.12 row for {name}')
        row = rows[name]
        owner = row['map']['owner_faction']
        hospitals = []
        for token, (point, bunker) in sorted(hospital_points(row).items()):
            variant = bunker['vehicle_variant']
            if variant['faction'] not in faction_sources:
                faction_sources[variant['faction']], bodies[variant['faction']] = faction_source(
                    game, read_main_body, read_body_collision, variant)
            source = faction_sources[variant['faction']]
            require(source['properties_source'] == 'vehicle/' + variant['PropertiesFileName'],
                    'one faction uses two emplacement variants')
            link = point['squad_links'][0]
            hospitals.append({'spawn_token': token, 'team': point['team'], 'category': point['category'],
                              'active': point['active'], 'faction': variant['faction'],
                              'vehicle_type': bunker['vehicle_type'], 'vehicle_type_token': point['vehicle_type_token'],
                              'squad_link': {key: link[key] for key in ('team', 'platoon_id', 'squad', 'slot')},
                              'authored_translation_xyz': point['position_xyz'],
                              'authored_rotation_degrees_xyz': point['rotation_xyz'],
                              'authored_snap_to_terrain': point['snap_to_terrain']})
        placer_maps.append({'map': name, 'mode_enum': row['map']['mode_enum'], 'owner_faction': owner,
                            'owner_faction_id': FACTIONS[owner],
                            'level_source': {'archive_sha256': source_sets.identity(V212, source_sets.level_role(name)),
                                             'clv_sha256': row['source']['clv_sha256']},
                            'hospitals': hospitals})
    placer = {'format': PLACER, 'schema_version': 2, 'source_set': V212,
              'retail_elf_sha256': source_sets.identity(V212, 'engine'),
              'retail_game_sha256': game_sha, 'main_archive_sha256': main_sha, 'retail_maps_sha256': retail_maps,
              'faction_sources': dict(sorted(faction_sources.items())), 'maps': placer_maps,
              'limitations': ['Authored 2.12 data only; runtime spawn indices and emplacement slots come from '
                              'the 2.12 pool census.']}
    placer_raw = encode(placer)
    clearance_maps = []
    for row in placer_maps:
        name = row['map']
        world_raw = worlds[name]
        world_doc = json.loads(world_raw)
        metadata = world_doc.get('metadata', {})
        require(world_doc.get('format') == 'mag_collision_world' and world_doc.get('coordinate_space') == 'world'
                and metadata.get('map_name') == name and metadata.get('build') == BUILD
                and f'Original CLV SHA256 {row["level_source"]["clv_sha256"]}' in metadata.get('provenance', []),
                f'static collision world is not the 2.12 {name} world')
        world = StaticWorld(world_doc)
        poses = []
        for hospital in row['hospitals']:
            source = faction_sources[hospital['faction']]
            origin = list(hospital['authored_translation_xyz'])
            origin[1] += source['placement_y_offset']
            rotation = euler_quaternion(hospital['authored_rotation_degrees_xyz'])
            poses.append((hospital, source, origin, rotation))
            # Every hospital body blocks exits (its own and its neighbours').
            for mesh in bodies[hospital['faction']][1]:
                world.add([add(origin, rotate(rotation, v)) for v in mesh['vertices_xyz']], mesh['triangles'],
                          obstacle=True)
        placements = []
        for hospital, source, origin, rotation in poses:
            exits, rejected = [], []
            max_drop = source['placement_y_offset'] + standing_height(capsule)
            for offset in source['dismount_offsets']:
                point = add(origin, rotate(rotation, offset['local_xyz']))
                settled, reason = settle(world, point, capsule, max_drop)
                entry = {'index': offset['index'], 'dismount_xyz': point}
                if settled:
                    entry.update(settled)
                if reason is None:
                    exits.append(entry)
                else:
                    rejected.append(dict(entry, reason=reason))
            require(exits, f'hospital {hospital["spawn_token"]} on {name} has no clear exit')
            placement = {'spawn_token': hospital['spawn_token'], 'placement_xyz': origin,
                         'rotation_xyzw': rotation, 'neutral_exits': exits, 'rejected_exits': rejected}
            if witnesses_raw is not None:
                placement['placement_checks'] = {
                    'authored_snap_to_terrain': hospital['authored_snap_to_terrain'],
                    'authored_floor_gap_m': floor_gap(world, hospital['authored_translation_xyz']),
                    'reverse_euler_order_exit_displacement_m': reverse_order_displacement(
                        hospital['authored_rotation_degrees_xyz'],
                        [row['local_xyz'] for row in source['dismount_offsets']])}
            placements.append(placement)
        clearance_maps.append({'map': name, 'collision_world_sha256': sha(world_raw), 'placements': placements})
    clearance = {'format': CLEARANCE, 'schema_version': 2, 'source_set': V212,
                 'retail_elf_sha256': placer['retail_elf_sha256'], 'placer_inputs_sha256': sha(placer_raw),
                 'character_properties_sha256': sha(capsule_raw), 'standing_capsule': capsule,
                 'placement_rule': placement_rule,
                 'exit_rule': ('floor = highest static surface directly below the rotated dismount point, at most '
                               'Placement_Y_Offset + one standing height under it; feet = floor + keep distance; '
                               'clear when the standing capsule on the feet touches no static triangle and no '
                               'placed hospital body collision mesh'),
                 'maps': clearance_maps}
    models = []
    for faction, source in sorted(faction_sources.items()):
        model = decode_model(bodies[faction][0], int(source['model_token'], 16))
        roots = [node for node in model['nodes'] if node.node_id == 0]
        require(len(roots) == 1 and roots[0].parent_node_id == 0xffff, 'model has no root node zero')
        local = model['reference_transforms'][roots[0].transform_index]
        passenger = source['seats']['SeatPropertiesList']['SeatProperties1']['SeatProperties']
        require(passenger['SeatType'] == 'PassengerSeat' and passenger['Name'] == ''
                and passenger.get('occupantIsVisible') is not True, 'unsupported passenger seat')
        models.append({'faction': faction, 'properties_sha256': source['sha256'],
                       'body_member_sha256': source['neutral_body']['member_sha256'],
                       'model_token': source['model_token'], 'model_record_sha256': model['source_sha256'],
                       'node_id': 0, 'local_position_xyz': list(local.translation_xyz),
                       'local_rotation_xyzw': list(local.quaternion_xyzw), 'uniform_scale': local.uniform_scale,
                       'seats': int(passenger['SeatCount']), 'occupant_visible': passenger.get('occupantIsVisible')})
    pose = {'format': POSE, 'schema_version': 2, 'source_set': V212, 'scope': POSE_SCOPE,
            'retail_elf_sha256': placer['retail_elf_sha256'], 'main_archive_sha256': main_sha,
            'placer_inputs_sha256': sha(placer_raw), 'models': models,
            'limitations': ['occupant_visible null: the properties leave occupantIsVisible to the engine default, '
                            'which is not re-derived here.']}
    return placer_raw, encode(clearance), encode(pose)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source_sets.add_argument(parser)
    for name in ('retail-maps', 'game-archive', 'main-archive', 'placer-output', 'clearance-output', 'pose-output'):
        parser.add_argument('--' + name, type=Path, required=True)
    parser.add_argument('--world', action='append', required=True, metavar='MAP=PATH',
                        help="a map's 2.12 compiled static collision world (repeatable)")
    parser.add_argument('--native-witnesses', type=Path,
                        help='2.12 native witnesses with the w4placer sections (checks the height offset part)')
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    if args.source_set != V212:
        parser.error('the field-hospital placer sources are projected for retail-v2.12 only')
    try:
        worlds = {}
        for entry in args.world:
            name, _, path = entry.partition('=')
            require(name and path and name not in worlds, f'invalid --world {entry}')
            worlds[name] = Path(path)
        inputs = [args.retail_maps, args.game_archive, args.main_archive, *worlds.values()]
        outputs = [args.placer_output, args.clearance_output, args.pose_output]
        require(len({p.resolve() for p in outputs}) == 3
                and not {p.resolve() for p in outputs} & {p.resolve() for p in inputs}
                and not any(p.resolve().is_relative_to(ROOT) for p in outputs),
                'outputs must be distinct, outside the checkout and not inputs')
        documents = project(args.retail_maps.read_bytes(), args.game_archive.read_bytes(),
                            args.main_archive.read_bytes(), {k: v.read_bytes() for k, v in worlds.items()},
                            list(worlds),
                            witnesses_raw=args.native_witnesses.read_bytes() if args.native_witnesses else None)
        for path, raw in zip(outputs, documents):
            if args.check:
                require(path.read_bytes() == raw, f'placer output differs at {path}')
            else:
                with path.open('xb') as stream:
                    stream.write(raw)
        print(json.dumps({'outputs': [str(p) for p in outputs], 'check': args.check}))
    except (KeyError, ValueError, OSError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')


if __name__ == '__main__':
    main()
