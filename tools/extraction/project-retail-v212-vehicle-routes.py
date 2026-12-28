#!/usr/bin/env python3
"""Project a map's prepared vehicle roads for the worker's `vehicle_routes` member.

2.12 only. The input is an offline study of the 2.12 level collision: one line of ground points
per road, whose vehicle, goal and variant are only in its name. This tool turns the name into
fields and works out what must hold for each road to be open. Everything it reads and writes is
private operator data.

Names. An Escort's road is `P<platoon><stage>`, with an `n` when it was computed for a narrower
body: it leads to the Arrival of that chain in `--acquisition-control`. An APC's road is
`T<team>V<vehicle>-<goal>`: `bunker` is the bunker line, `aside` a place beside the Escorts' roads,
any other goal (`outer`, `mid`, `inner`,
`O<n>`) is looked up in `--goals`, a `{"map": MAP, "goals": {NAME: OBJECT INDEX}}` file whose names
are whole roads (`T0V4-outer`) or goals alone (`O1`). `_parked` marks the way round parked
vehicles and `_alt` another road; they follow the main road in that order.

Needs. The vehicle's outline (`--half-extents`, 0.4 to 2.0 m above the road and leaning with it)
is laid on every point and halfway between two. A placed structure it crosses must be destroyed;
one that lies under the wheels without crossing it must stand. Only objectives may do either.
The structures are those standing at the start of a match, which a headless run writes with
`MAG_SIM_PLACED_STRUCTURES`; `--no-placed-structures` says that the mode has none.

Parked vehicles. A road that is not the main one names those whose outline, where the ground
catalog parks them, the main road crosses and it does not. A `_parked` road must cross none.
They have the size `--parked-body` gives for their spawn type, not that of the vehicle driven.

An `aside` line moves a parked APC off the Escorts' roads. It ends at least 1 m clear of all of them
in the study, meets no other parked vehicle and needs nothing destroyed or standing. Its body is the
APC's own of `--parked-body`, not that of `--half-extents`.

A road to a place, not to a delivery, whose last 2 m touch a structure ends short of it.

Solid boxes. `--solid-boxes` names what the players' game shows as solid and neither the level
collision nor the placed structures have. No vehicle may come within 0.2 m of one, so a road or line
that does is refused. The document is the same with and without them.
"""
import argparse
import hashlib
import itertools
import json
import math
from pathlib import Path
import re
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import source_sets  # noqa: E402

FORMAT = 'mag_vehicle_routes'
SCHEMA_VERSION = 1
SOURCE_SET = source_sets.V212
CONTROL_FORMAT = 'mag_acquisition_control'
STRUCTURES_FORMAT = 'mag_placed_structures_v1'
BOXES_FORMAT = 'mag_solid_boxes_v1'
AXES = 'x,y(up),z metres'
SPAWN_TYPES = {'escort': 9, 'apc': 3}
VARIANTS = ('', '_parked', '_alt')
ESCORT_NAME = re.compile(r'(P(\d)([ab]))n?(_alt)?')
APC_NAME = re.compile(r'(T([01])V(\d+)-(bunker|aside|outer|mid|inner|O\d))(_parked|_alt)?')
OBJECTIVE_LABEL = re.compile(r'objective-(\d+)(-.+)?')

STEP_MIN_M, STEP_MAX_M = 0.5, 4.99  # The worker takes 0.5 to 5 m (`vehicle_routes.rs`); points are rounded.
START_WITHIN_M = 3.0
BODY_LOW_M, BODY_HIGH_M = 0.4, 2.0
CARRY_M = 0.3  # How far a surface may be above or below the road and still be the road.
END_TOUCH_M, END_STEP_M = 2.0, 0.25
ASIDE_M = 1.0
SOLID_M = 0.2  # The room to each side the study keeps from the level.
CELL_M = 8.0
# The sides of a box whose corners are numbered 4x + 2y + z, each as two triangles.
BOX_FACES = [[0, 1, 3], [0, 2, 3], [4, 5, 7], [4, 6, 7], [0, 1, 5], [0, 4, 5],
             [2, 3, 7], [2, 6, 7], [0, 2, 6], [0, 4, 6], [1, 3, 7], [1, 5, 7]]


def require(condition, message):
    if not condition:
        raise ValueError(message)


# --- Geometry ---------------------------------------------------------------------------------

def sub(a, b):
    return a[0] - b[0], a[1] - b[1], a[2] - b[2]


def dot(a, b):
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]


def cross(a, b):
    return a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]


def crosses(triangle, centre, axes, half):
    """Whether a triangle and an oriented box overlap: no axis separates them."""
    corners = [[dot(sub(corner, centre), axis) for axis in axes] for corner in triangle]
    if any(min(c[i] for c in corners) > half[i] or max(c[i] for c in corners) < -half[i] for i in range(3)):
        return False
    edges = [sub(corners[1], corners[0]), sub(corners[2], corners[1]), sub(corners[0], corners[2])]
    candidates = [cross(edges[0], edges[1])]
    candidates += [cross(edge, unit) for edge in edges for unit in ((1, 0, 0), (0, 1, 0), (0, 0, 1))]
    for axis in candidates:
        along = [dot(axis, corner) for corner in corners]
        reach = sum(abs(axis[i]) * half[i] for i in range(3))
        if min(along) > reach or max(along) < -reach:
            return False
    return True


def height_at(triangle, x, z):
    """The height of a triangle over a ground position, or None beside it."""
    a, b, c = triangle
    area = (b[2] - c[2]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[2] - c[2])
    if abs(area) < 1e-9:
        return None
    u = ((b[2] - c[2]) * (x - c[0]) + (c[0] - b[0]) * (z - c[2])) / area
    v = ((c[2] - a[2]) * (x - c[0]) + (a[0] - c[0]) * (z - c[2])) / area
    if min(u, v, 1 - u - v) < -1e-6:
        return None
    return u * a[1] + v * b[1] + (1 - u - v) * c[1]


def outline(x, z, forward, half):
    """The corners of a body on the ground plane; `forward` is a unit X/Z direction."""
    (fx, fz), (width, length) = forward, half
    return [(x + a * width * fz + b * length * fx, z - a * width * fx + b * length * fz)
            for a, b in ((-1, -1), (1, -1), (1, 1), (-1, 1))]


def outlines_meet(first, second):
    for corners in (first, second):
        for i in range(2):
            normal = corners[i][1] - corners[i + 1][1], corners[i + 1][0] - corners[i][0]
            a, b = ([normal[0] * p[0] + normal[1] * p[1] for p in body] for body in (first, second))
            if max(a) < min(b) or max(b) < min(a):
                return False
    return True


class Line:
    """A road by the metres along it."""

    def __init__(self, points):
        self.points, self.at = points, [0.0]
        for a, b in zip(points, points[1:]):
            self.at.append(self.at[-1] + math.dist(a, b))
        self.length = self.at[-1]

    def point(self, along):
        along = min(max(along, 0.0), self.length)
        i = next((i for i in range(1, len(self.at)) if self.at[i] >= along), len(self.at) - 1)
        share = (along - self.at[i - 1]) / (self.at[i] - self.at[i - 1])
        return [a + (b - a) * share for a, b in zip(self.points[i - 1], self.points[i])]

    def forward(self, along, half_length):
        """The direction a body of this length has there."""
        ahead = sub(self.point(along + 0.6 * half_length), self.point(along - 0.6 * half_length))
        size = math.sqrt(dot(ahead, ahead))
        require(size > 0, 'A road turns back on itself')
        return tuple(value / size for value in ahead)

    def samples(self):
        """Every point and halfway between two."""
        return sorted(self.at + [(a + b) / 2 for a, b in zip(self.at, self.at[1:])])

    def up_to(self, along):
        kept = [point for point, at in zip(self.points, self.at) if at < along - STEP_MIN_M]
        return spaced(kept + [[round(value, 3) for value in self.point(along)]])


def spaced(points):
    """The points without steps the worker refuses; the first and last stay."""
    kept = [points[0]]
    for i, point in enumerate(points[1:], 2):
        step = math.dist(kept[-1], point)
        if step < STEP_MIN_M:
            if i < len(points) or len(kept) == 1:
                continue
            kept.pop()
            step = math.dist(kept[-1], point)
        parts = math.ceil(step / STEP_MAX_M)
        last = kept[-1]
        kept += [[round(a + (b - a) * n / parts, 3) for a, b in zip(last, point)] for n in range(1, parts)]
        kept.append(point)
    require(len(kept) >= 2, 'A road is too short to drive')
    return kept


# --- Placed structures ------------------------------------------------------------------------

class Structures:
    """The triangles of the placed structures by ground cell."""

    def __init__(self, document, map_name):
        self.cells = {}
        if document is None:
            return
        require(document.get('format') == STRUCTURES_FORMAT, 'Not a placed structures file')
        require(document['map_name'] == map_name, 'The placed structures are of another map')
        for row in document['structures']:
            corners = row['vertices_xyz']
            for indices in row['triangles']:
                triangle = [corners[i] for i in indices]
                x, z = ([corner[axis] for corner in triangle] for axis in (0, 2))
                for cell in self.around(min(x), max(x), min(z), max(z)):
                    self.cells.setdefault(cell, []).append((row['label'], triangle))

    @staticmethod
    def around(x0, x1, z0, z1):
        return [(x, z) for x in range(int(x0 // CELL_M), int(x1 // CELL_M) + 1)
                for z in range(int(z0 // CELL_M), int(z1 // CELL_M) + 1)]

    def met(self, line, half):
        """Labels to the first metre each blocks the body, and to the stretch each carries it."""
        width, length = half
        reach = math.hypot(width, length) + BODY_HIGH_M
        blocked, carried = {}, {}
        box = width, (BODY_HIGH_M - BODY_LOW_M) / 2, length
        for along in line.samples():
            x, y, z = point = line.point(along)
            forward = line.forward(along, length)
            level = math.hypot(forward[0], forward[2])
            require(level > 0, 'A road goes straight up')
            side = forward[2] / level, 0.0, -forward[0] / level
            up = cross(forward, side)
            centre = [p + u * (BODY_LOW_M + BODY_HIGH_M) / 2 for p, u in zip(point, up)]
            for cell in self.around(x - reach, x + reach, z - reach, z + reach):
                for label, triangle in self.cells.get(cell, ()):
                    if min(c[1] for c in triangle) > y + 2 * reach or max(c[1] for c in triangle) < y - 2 * reach:
                        continue
                    if label not in blocked and crosses(triangle, centre, (side, up, forward), box):
                        blocked[label] = along
                    height = height_at(triangle, x, z)
                    if height is not None and abs(height - y) <= CARRY_M:
                        carried[label] = carried.get(label, (along,))[0], along
        return blocked, carried


def objective(name, label):
    match = OBJECTIVE_LABEL.fullmatch(label)
    require(match, f'{name}: {label} is in the way and is no objective')
    return int(match[1])


def needs_of(name, line, half, structures):
    blocked, carried = structures.met(line, half)
    blocks = {objective(name, label) for label in blocked}
    stands = {}
    for label, (first, last) in carried.items():
        index = objective(name, label)
        first, last = min(first, stands.get(index, (first,))[0]), max(last, stands.get(index, (0, last))[1])
        stands[index] = first, last
    for index in blocks & stands.keys():
        # The foot of a barricade lies on the road too; a deck longer than the vehicle does not.
        first, last = stands[index]
        require(last - first <= 2 * half[1], f'{name}: objective {index} both carries and blocks the road')
    return [{'objective': index, 'destroyed': index in blocks} for index in sorted(blocks | stands.keys())]


def short_of_the_goal(line, half, structures):
    """The road without an end that only touches what stands at the goal."""
    blocked, _ = structures.met(line, half)
    touched = {label for label, along in blocked.items() if along > line.length - END_TOUCH_M}
    while touched & structures.met(line, half)[0].keys():
        line = Line(line.up_to(line.length - END_STEP_M))
    return line


# --- Solid boxes ------------------------------------------------------------------------------

def is_vector(value):
    return (isinstance(value, list) and len(value) == 3
            and all(type(part) in (int, float) and math.isfinite(part) for part in value))


def solid_boxes(document, map_name):
    """The faces of the boxes a vehicle must keep clear of, or None without any."""
    if document is None:
        return None
    require(isinstance(document, dict) and document.get('format') == BOXES_FORMAT, 'Not a solid boxes file')
    require(document.get('map_name') == map_name, 'The solid boxes are of another map')
    boxes = document.get('boxes')
    require(isinstance(boxes, list) and boxes, 'No solid boxes in the file')
    rows = []
    for number, box in enumerate(boxes, 1):
        label = box.get('label') if isinstance(box, dict) else None
        require(isinstance(label, str), f'Solid box {number} is no box with a label')
        centre, axes, half = (box.get(member) for member in ('centre', 'axes', 'half_extents'))
        rigid = (is_vector(centre) and is_vector(half) and min(half) > 0
                 and isinstance(axes, list) and len(axes) == 3 and all(is_vector(axis) for axis in axes)
                 and all(abs(dot(axes[i], axes[j]) - (i == j)) < 1e-3 for i in range(3) for j in range(i, 3)))
        require(rigid, f'{label} is no box')
        corners = [[centre[k] + sum(sign * axis[k] * size for sign, axis, size in zip(signs, axes, half))
                    for k in range(3)] for signs in itertools.product((-1, 1), repeat=3)]
        rows.append({'label': label, 'vertices_xyz': corners, 'triangles': BOX_FACES})
    return Structures({'format': STRUCTURES_FORMAT, 'map_name': map_name, 'structures': rows}, map_name)


# --- Vehicles and goals -----------------------------------------------------------------------

def parked_outline(vehicle, half):
    x, y, z, w = vehicle['rotation']
    forward = 2 * (x * z + w * y), 1 - 2 * (x * x + y * y)
    size = math.hypot(*forward)
    require(size > 0, f'Vehicle {vehicle["index"]} stands on its end')
    place = vehicle['position']
    return outline(place['x'], place['z'], (forward[0] / size, forward[1] / size), half)


def parked_met(line, own, vehicles, half):
    """The vehicles, parked as (vehicle, half extents) by index, that a body of `half` meets on its way."""
    met = set()
    bodies = {index: parked_outline(*vehicle) for index, vehicle in vehicles.items() if index != own}
    for along in line.samples():
        here = body_at(line, along, half)
        met |= {index for index, body in bodies.items() if index not in met and outlines_meet(here, body)}
    return met


def body_at(line, along, half):
    x, _, z = line.point(along)
    fx, _, fz = line.forward(along, half[1])
    size = math.hypot(fx, fz)
    return outline(x, z, (fx / size, fz / size), half)


def clear_of_the_roads(name, line, half, escorts, escort):
    """Where the line ends, an Escort passes on every road with room to each side."""
    end, passing = body_at(line, line.length, half), [value + ASIDE_M for value in escort]
    for road, escort_line in escorts:
        require(not any(outlines_meet(end, body_at(escort_line, along, passing)) for along in escort_line.samples()),
                f'{name} ends within {ASIDE_M} m of {road}')


class Goals:
    """What a route's name says, by the catalogs."""

    def __init__(self, ground, source, map_name):
        self.vehicles = {row['index']: row for row in ground['vehicles']}
        self.spawn_types = {row['vehicle_index']: row['spawn_type'] for row in ground['vehicle_sources']}
        self.chains = self.goals = None
        if source.get('format') == CONTROL_FORMAT:
            require(source['source']['map_name'] == map_name, 'The acquisition control is of another map')
            tokens = {row['spawn_point_token']: row['index'] for row in ground['vehicles']}
            self.chains = {(chain['platoon'], chain['stage']): (tokens.get(chain['vehicle_spawn_token']),
                                                                chain['arrival_token']) for chain in source['chains']}
        else:
            require(source.get('map') == map_name, 'The goals are of another map')
            self.goals = source['goals']

    def read(self, name):
        """(vehicle, kind, goal, place of the variant) of a route name."""
        if match := ESCORT_NAME.fullmatch(name):
            require(self.chains is not None, f'{name} needs the acquisition control')
            chain = self.chains.get((int(match[2]) - 1, match[3]))
            require(chain is not None, f'{name}: no chain of that platoon and stage')
            vehicle, token = chain
            kind, team, goal = 'escort', 0, {'delivery': token}
        elif match := APC_NAME.fullmatch(name):
            kind, team, vehicle, goal = 'apc', int(match[2]), int(match[3]), match[4]
            if goal != 'aside':
                require(self.goals is not None, f'{name} needs the goals')
            if goal == 'bunker':
                goal = 'bunker_line'
            elif goal != 'aside':
                index = self.goals.get(match[1], self.goals.get(match[4]))
                require(index is not None, f'{name}: no goal of that name')
                goal = {'objective': index}
        else:
            raise ValueError(f'Unknown route name {name!r}')
        require(vehicle in self.vehicles, f'{name}: no vehicle {vehicle} in the ground catalog')
        require(self.vehicles[vehicle]['team'] == team and self.spawn_types.get(vehicle) == SPAWN_TYPES[kind],
                f'{name}: vehicle {vehicle} is not an {kind} of team {team}')
        return vehicle, kind, goal, VARIANTS.index(match[match.lastindex] if name.endswith(VARIANTS[1:]) else '')


# --- Document ---------------------------------------------------------------------------------

def project(study, ground, goals, placed, half, parked_bodies, boxes=None):
    """The route rows of one map, by vehicle, main road and variant."""
    require(study['axes'] == AXES, 'The study has other axes')
    require(ground['source']['native_elf_sha256'] == source_sets.identity(SOURCE_SET, 'engine'),
            f'The ground catalog is not from {SOURCE_SET}')
    for body in (half, *parked_bodies.values()):
        require(len(body) == 2 and all(math.isfinite(value) and value > 0 for value in body),
                'The half extents must be two lengths above zero')
    named = Goals(ground, goals, study['map'])
    parked = {}
    for index, vehicle in named.vehicles.items():
        spawn_type = named.spawn_types.get(index)
        require(spawn_type in parked_bodies, f'Unknown size of a parked vehicle of spawn type {spawn_type}')
        parked[index] = vehicle, parked_bodies[spawn_type]
    structures, solid = Structures(placed, study['map']), solid_boxes(boxes, study['map'])
    roads = {}
    for route in study['routes']:
        name = route['name']
        vehicle, kind, goal, variant = named.read(name)
        line = Line(spaced([[float(value) for value in point] for point in route['points']]))
        place = named.vehicles[vehicle]['position']
        away = math.hypot(line.points[0][0] - place['x'], line.points[0][2] - place['z'])
        require(away <= START_WITHIN_M, f'{name} starts {away:.1f} m from its vehicle')
        if kind != 'escort' and goal != 'aside':
            line = short_of_the_goal(line, half, structures)
        variants = roads.setdefault((vehicle, json.dumps(goal)), {})
        require(variant not in variants, f'Two routes of vehicle {vehicle} to one goal: {name}')
        variants[variant] = name, kind, goal, line
    for variants in roads.values():
        require(0 in variants, f'{next(iter(variants.values()))[0]} has no main road')
    escorts = [(name, line) for variants in roads.values() for name, kind, _, line in variants.values()
               if kind == 'escort']
    rows = []
    for (vehicle, _), variants in sorted(roads.items(), key=lambda road: (road[0][0], road[1][0][0])):
        for alternative, (variant, (name, kind, goal, line)) in enumerate(sorted(variants.items())):
            # The study's body drives every road but the one aside, which is for the parked APC itself.
            body = parked_bodies[SPAWN_TYPES['apc']] if goal == 'aside' else half
            hit = parked_met(line, vehicle, parked, body)
            require(VARIANTS[variant] != '_parked' or not hit, f'{name} meets parked vehicle {min(hit, default=0)}')
            needs = needs_of(name, line, body, structures)
            touched = solid.met(line, [value + SOLID_M for value in body])[0] if solid else ()
            require(not touched, f'{name} comes within {SOLID_M} m of {", ".join(sorted(touched))}')
            if goal == 'aside':
                require(not hit, f'{name} meets parked vehicle {min(hit, default=0)}')
                require(not needs, f'{name} depends on objective {needs[0]["objective"] if needs else 0}')
                clear_of_the_roads(name, line, body, escorts, parked_bodies.get(SPAWN_TYPES['escort'], half))
            avoided = parked_met(variants[0][3], vehicle, parked, body) - hit
            rows.append({'name': name, 'vehicle': vehicle, 'kind': kind, 'goal': goal, 'alternative': alternative,
                         'needs': needs, 'parked': sorted(avoided),
                         'half_extents': list(body), 'points': line.points})
    return rows


def encode(document):
    """One route a line, so that two projections can be compared by eye."""
    head = {key: value for key, value in document.items() if key != 'routes'}
    rows = ',\n'.join(json.dumps(row, separators=(',', ':'), allow_nan=False) for row in document['routes'])
    return f'{json.dumps(head, allow_nan=False)[:-1]}, "routes": [\n{rows}\n]}}\n'.encode()


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--study', type=Path, required=True, help='the study\'s routes of one map')
    parser.add_argument('--ground-catalog', type=Path, required=True, help='a 2.12 ground vehicle catalog of the map')
    goals = parser.add_mutually_exclusive_group(required=True)
    goals.add_argument('--acquisition-control', type=Path, help='the map\'s Acquisition control catalog')
    goals.add_argument('--goals', type=Path, help='goal names to object indices')
    placed = parser.add_mutually_exclusive_group(required=True)
    placed.add_argument('--placed-structures', type=Path, help='the structures standing at the start of a match')
    placed.add_argument('--no-placed-structures', action='store_true', help='the mode places none')
    parser.add_argument('--solid-boxes', type=Path, help='boxes no vehicle may touch that neither input has')
    parser.add_argument('--half-extents', type=float, nargs=2, required=True, metavar=('WIDTH', 'LENGTH'),
                        help='half width and half length of the body the study used, in metres')
    parser.add_argument('--parked-body', type=float, nargs=3, action='append', required=True,
                        metavar=('SPAWN_TYPE', 'WIDTH', 'LENGTH'),
                        help='the same of the vehicles parked with that spawn type; one for each type of the catalog')
    parser.add_argument('--output', type=Path, required=True, help='a private file')
    args = parser.parse_args()
    try:
        digests = {}

        def read(member, path):
            raw = path.read_bytes() if path else None
            digests[member] = raw and hashlib.sha256(raw).hexdigest()
            return raw and json.loads(raw)

        study = read('study_sha256', args.study)
        boxes = json.loads(args.solid_boxes.read_bytes()) if args.solid_boxes else None
        require(boxes is not None or not args.solid_boxes, 'Not a solid boxes file')
        rows = project(study, read('ground_catalog_sha256', args.ground_catalog),
                       read('goals_sha256', args.acquisition_control or args.goals),
                       read('placed_structures_sha256', args.placed_structures), args.half_extents,
                       {spawn_type: body for spawn_type, *body in args.parked_body}, boxes)
        args.output.write_bytes(encode({
            'format': FORMAT, 'schema_version': SCHEMA_VERSION, 'source_set': SOURCE_SET, 'map_name': study['map'],
            'source': digests, 'routes': rows}))
    except (OSError, ValueError, KeyError) as error:
        print(f'vehicle-routes: {error}', file=sys.stderr)
        raise SystemExit(1) from error
    print(json.dumps({'map_name': study['map'], 'routes': len(rows), 'with_needs': sum(bool(r['needs']) for r in rows)}))


if __name__ == '__main__':
    main()
