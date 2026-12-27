"""SYNTHETIC vehicle route projection: every road, vehicle, structure and number here is invented."""
import hashlib
import io
import json
import math
from pathlib import Path
import runpy
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
TOOL = ROOT / 'tools/extraction/project-retail-v212-vehicle-routes.py'
sys.path.insert(0, str(TOOL.parent))
import source_sets  # noqa: E402

ROUTES = runpy.run_path(str(TOOL))
MAP = 'synthetic_valley'
HALF = [1.5, 3.0]
ESCORT, APC, TRUCK = 9, 3, 7
BODIES = {kind: HALF for kind in (ESCORT, APC, TRUCK)}


def road(name, z=100.0, start=100.0, length=60.0, step=3.0, y=10.0, needs_breach=False):
    count = round(length / step)
    return {'name': name, 'needs_breach': needs_breach,
            'points': [[round(start + step * n, 1), y, z] for n in range(count + 1)]}


def study(*routes):
    return {'map': MAP, 'source': 'synthetic', 'axes': 'x,y(up),z metres', 'routes': list(routes)}


def ground(rows):
    """Vehicles as (index, team, spawn type, x, z), all facing +x."""
    turn = 0.5 ** 0.5
    return {'format': 'mag_ground_vehicles', 'source': {'native_elf_sha256': source_sets.identity(source_sets.V212, 'engine')},
            'vehicles': [{'index': i, 'team': team, 'spawn_point_token': 500 + i, 'rotation': [0.0, turn, 0.0, turn],
                          'position': {'x': x, 'y': 11.0, 'z': z}} for i, team, _, x, z in rows],
            'vehicle_sources': [{'vehicle_index': i, 'spawn_type': kind} for i, _, kind, _, _ in rows]}


def control(*chains):
    """Chains as (platoon, stage, vehicle index, arrival token)."""
    return {'format': 'mag_acquisition_control', 'source': {'map_name': MAP},
            'chains': [{'platoon': platoon, 'stage': stage, 'vehicle_spawn_token': 500 + vehicle, 'arrival_token': token}
                       for platoon, stage, vehicle, token in chains]}


def goals(**named):
    return {'map': MAP, 'goals': {name.replace('__', '-'): index for name, index in named.items()}}


def wall(label, x, low=10.0, high=14.0, sides=(90.0, 110.0)):
    """An upright sheet across a road that runs along x."""
    a, b = sides
    return {'label': label, 'vertices_xyz': [[x, low, a], [x, low, b], [x, high, b], [x, high, a]],
            'triangles': [[0, 1, 2], [0, 2, 3]]}


def deck(label, x0, x1, y=10.0, sides=(95.0, 105.0)):
    a, b = sides
    return {'label': label, 'vertices_xyz': [[x0, y, a], [x1, y, a], [x1, y, b], [x0, y, b]],
            'triangles': [[0, 1, 2], [0, 2, 3]]}


def structures(*rows):
    return {'format': 'mag_placed_structures_v1', 'map_name': MAP, 'world_sha256': '0' * 64, 'structures': list(rows)}


def solid(label, x, z=100.0, half=(2.0, 2.0, 1.0), y=11.0, turn=0.0):
    """A box to keep clear of, turned about the vertical."""
    sin, cos = math.sin(math.radians(turn)), math.cos(math.radians(turn))
    return {'label': label, 'centre': [x, y, z], 'axes': [[cos, 0.0, -sin], [0.0, 1.0, 0.0], [sin, 0.0, cos]],
            'half_extents': list(half)}


def solids(*rows):
    return {'format': 'mag_solid_boxes_v1', 'map_name': MAP, 'boxes': list(rows)}


ONE_APC = ground([(4, 0, APC, 100.0, 100.0)])


def project(routes, catalog=ONE_APC, goal_source=None, placed=(), half=HALF, bodies=BODIES, boxes=None):
    goal_source = goals(O1=7) if goal_source is None else goal_source
    placed = None if placed is None else structures(*placed)
    return ROUTES['project'](study(*routes), catalog, goal_source, placed, half, bodies, boxes)


def needs(*placed, **kwargs):
    row, = project([road('T0V4-O1', **kwargs)], placed=placed)
    return row['needs']


class VehicleRouteTests(unittest.TestCase):
    def refuses(self, message, *args, **kwargs):
        with self.assertRaisesRegex(ValueError, message):
            project(*args, **kwargs)

    def test_names_become_fields(self):
        apcs = ground([(4, 0, APC, 100.0, 100.0), (5, 1, APC, 100.0, 130.0)])
        named = goals(O1=7, T0V4__outer=20, T0V4__mid=21, T0V4__inner=22)
        rows = project([road('T0V4-O1_alt'), road('T0V4-O1'), road('T1V5-O1', z=130.0), road('T0V4-O1_parked'),
                        road('T0V4-outer'), road('T0V4-mid'), road('T0V4-inner'), road('T0V4-bunker')], apcs, named)
        self.assertEqual([(r['name'], r['vehicle'], r['kind'], r['goal'], r['alternative']) for r in rows], [
            ('T0V4-O1', 4, 'apc', {'objective': 7}, 0), ('T0V4-O1_parked', 4, 'apc', {'objective': 7}, 1),
            ('T0V4-O1_alt', 4, 'apc', {'objective': 7}, 2),
            ('T0V4-bunker', 4, 'apc', 'bunker_line', 0), ('T0V4-inner', 4, 'apc', {'objective': 22}, 0),
            ('T0V4-mid', 4, 'apc', {'objective': 21}, 0), ('T0V4-outer', 4, 'apc', {'objective': 20}, 0),
            ('T1V5-O1', 5, 'apc', {'objective': 7}, 0)])
        self.assertEqual({tuple(r['half_extents']) for r in rows}, {tuple(HALF)})
        escorts = ground([(0, 0, ESCORT, 100.0, 100.0), (1, 0, ESCORT, 100.0, 130.0)])
        chains = control((0, 'a', 1, 9001), (1, 'b', 0, 9002))
        rows = project([road('P1a', z=130.0), road('P2bn'), road('P1a_alt', z=130.0), road('P2bn_alt')], escorts, chains)
        self.assertEqual([(r['name'], r['vehicle'], r['kind'], r['goal'], r['alternative']) for r in rows], [
            ('P2bn', 0, 'escort', {'delivery': 9002}, 0), ('P2bn_alt', 0, 'escort', {'delivery': 9002}, 1),
            ('P1a', 1, 'escort', {'delivery': 9001}, 0), ('P1a_alt', 1, 'escort', {'delivery': 9001}, 1)])

    def test_an_unknown_name_form_fails(self):
        for name in ('X9', 'T0V4', 'T0V4-O1_old', 'T0V4-roof', 'T2V4-O1', 'P1c', 'P1an_parked', 'T0V4-O1 '):
            with self.subTest(name=name):
                self.refuses('Unknown route name', [road(name)])

    def test_a_name_must_fit_the_vehicle_and_its_goal(self):
        good = road('T0V4-O1')
        self.refuses('no goal', [good], goal_source=goals(O2=7))
        self.refuses('no vehicle 4', [good], ground([(3, 0, APC, 100.0, 100.0)]))
        self.refuses('is not an apc of team 0', [good], ground([(4, 1, APC, 100.0, 100.0)]))
        self.refuses('is not an apc of team 0', [good], ground([(4, 0, TRUCK, 100.0, 100.0)]))
        self.refuses('starts 4.0 m from its vehicle', [good], ground([(4, 0, APC, 100.0, 104.0)]))
        self.refuses('no main road', [road('T0V4-O1_alt')])
        self.refuses('Two routes', [good, road('T0V4-O2')], goal_source=goals(O1=7, O2=7))
        self.refuses('Two routes', [good, good])
        escort = ground([(4, 0, ESCORT, 100.0, 100.0)])
        self.refuses('no chain', [road('P1b')], escort, control((0, 'a', 4, 9001)))
        self.refuses('needs the acquisition control', [road('P1a')], escort)
        self.refuses('needs the goals', [good], goal_source=control((0, 'a', 4, 9001)))

    def test_inputs_of_another_map_or_build_fail(self):
        other = study(road('T0V4-O1'))
        other['map'] = 'another'
        with self.assertRaisesRegex(ValueError, 'another map'):
            ROUTES['project'](other, ONE_APC, goals(O1=7), None, HALF, BODIES)
        old = json.loads(json.dumps(ONE_APC))
        old['source']['native_elf_sha256'] = source_sets.identity(source_sets.V1, 'engine')
        self.refuses('retail-v2.12', [road('T0V4-O1')], old)
        for half in ([0.0, 3.0], [1.5, -3.0], [1.5, float('nan')]):
            self.refuses('half extents', [road('T0V4-O1')], half=half)

    def test_what_blocks_the_body_must_be_destroyed(self):
        self.assertEqual(needs(), [])
        self.assertEqual(needs(wall('objective-31-1-0', 130.0)), [{'objective': 31, 'destroyed': True}])
        # Between two points, where only the outline halfway along reaches it.
        self.assertEqual(needs(wall('objective-31-1-0', 122.3), step=5.0), [{'objective': 31, 'destroyed': True}])
        # Beside the body, below it and above it.
        self.assertEqual(needs(wall('objective-31-1-0', 130.0, sides=(101.6, 110.0)),
                               wall('objective-32-1-0', 130.0, low=9.0, high=10.3),
                               wall('objective-33-1-0', 130.0, low=12.1, high=15.0)), [])
        self.assertEqual(needs(wall('objective-31-1-0', 130.0, sides=(101.4, 110.0))),
                         [{'objective': 31, 'destroyed': True}])

    def test_two_parts_of_one_objective_are_one_need(self):
        self.assertEqual(needs(wall('objective-31-1-1', 131.0), wall('objective-9-1-0', 140.0),
                               wall('objective-31-1-0', 130.0)),
                         [{'objective': 9, 'destroyed': True}, {'objective': 31, 'destroyed': True}])

    def test_a_deck_under_the_wheels_must_stand(self):
        self.assertEqual(needs(deck('objective-40-1-0', 120.0, 140.0)), [{'objective': 40, 'destroyed': False}])
        # One that spans less than two points, and one far under the road.
        self.assertEqual(needs(deck('objective-40-1-0', 120.8, 122.0)), [{'objective': 40, 'destroyed': False}])
        self.assertEqual(needs(deck('objective-40-1-0', 120.0, 140.0, y=6.0)), [])
        # The foot of a barricade lies on the road, and still blocks it.
        self.assertEqual(needs(deck('objective-40-1-0', 129.0, 131.0), wall('objective-40-1-1', 130.0)),
                         [{'objective': 40, 'destroyed': True}])
        with self.assertRaisesRegex(ValueError, 'both carries and blocks'):
            needs(deck('objective-40-1-0', 115.0, 145.0), wall('objective-40-1-1', 130.0))

    def test_the_outline_leans_with_the_road(self):
        # Up a 20 % slope over a deck: a level body would cut into it at both ends.
        slope = road('T0V4-O1', step=5.0)
        for n, point in enumerate(slope['points']):
            point[1] = 10.0 + n
        ramp = deck('objective-40-1-0', 110.0, 150.0)
        for vertex, y in zip(ramp['vertices_xyz'], (12.0, 20.0, 20.0, 12.0)):
            vertex[1] = y
        row, = project([slope], placed=[ramp])
        self.assertEqual(row['needs'], [{'objective': 40, 'destroyed': False}])

    def test_only_an_objective_may_be_in_the_way(self):
        for label in ('hulk-3', 'hospital-2', 'objective-', 'objective-x-1'):
            with self.subTest(label=label), self.assertRaisesRegex(ValueError, f'{label}.* no objective'):
                needs(wall(label, 130.0))
        with self.assertRaisesRegex(ValueError, 'no objective'):
            needs(deck('hulk-3', 120.0, 140.0))
        self.assertEqual(needs(wall('hulk-3', 130.0, sides=(110.0, 120.0))), [])

    def test_a_road_ends_short_of_the_place_it_only_touches(self):
        # The body's front reaches the bunker at x 161.6 from the last 1.5 m of the road only.
        bunker = wall('objective-50-1-0', 161.6)
        row, = project([road('T0V4-bunker')], placed=[bunker])
        self.assertEqual(row['needs'], [])
        self.assertEqual(row['points'][-2:], [[157.0, 10.0, 100.0], [158.5, 10.0, 100.0]])
        # No farther from it than that takes, wherever the points are.
        row, = project([road('T0V4-bunker')], placed=[wall('objective-50-1-0', 162.3)])
        self.assertEqual(row['points'][-1], [159.25, 10.0, 100.0])
        # A gate that closes more of the end is something to open.
        gate = wall('objective-31-1-0', 159.0)
        row, = project([road('T0V4-O1')], placed=[gate])
        self.assertEqual((row['needs'], row['points'][-1]), ([{'objective': 31, 'destroyed': True}], [160.0, 10.0, 100.0]))
        # An Escort goes all the way.
        row, = project([road('P1a')], ground([(0, 0, ESCORT, 100.0, 100.0)]), control((0, 'a', 0, 9001)), [bunker])
        self.assertEqual((row['needs'], row['points'][-1]), ([{'objective': 50, 'destroyed': True}], [160.0, 10.0, 100.0]))

    def test_points_keep_their_distance(self):
        # A last step of 0.3 m, then the same one on the way to a gap of 12 m.
        line = road('T0V4-O1', length=30.0)
        line['points'] += [[130.3, 10.0, 100.0]]
        row, = project([line])
        self.assertEqual(row['points'][-2:], [[127.0, 10.0, 100.0], [130.3, 10.0, 100.0]])
        line['points'] += [[142.3, 13.0, 100.0]]
        row, = project([line])
        self.assertEqual(row['points'][-4:], [[130.0, 10.0, 100.0], [134.1, 11.0, 100.0], [138.2, 12.0, 100.0],
                                              [142.3, 13.0, 100.0]])
        # A gap of 35 m that would make seven steps of 5 m, some longer by the rounding of their points.
        row, = project([{'name': 'T0V4-O1', 'points': [[100.0, 10.0, 100.0], [121.9, 10.0, 127.3]]}])
        steps = [math.dist(a, b) for a, b in zip(row['points'], row['points'][1:])]
        self.assertEqual(len(steps), 8)
        self.assertLessEqual(max(steps), 5.0)
        self.refuses('too short', [{'name': 'T0V4-O1', 'points': [[100.0, 10.0, 100.0], [100.2, 10.0, 100.0]]}])

    def test_another_road_names_the_parked_vehicles_it_goes_round(self):
        # 5 and 7 stand on the main road and 6 beside it; the others leave it for z 108, where 8 stands.
        apcs = ground([(4, 0, APC, 100.0, 100.0), (5, 0, APC, 125.0, 100.5), (6, 1, APC, 125.0, 95.0),
                       (7, 1, TRUCK, 150.0, 102.0), (8, 0, APC, 140.0, 108.0)])
        aside, back = road('T0V4-O1_parked'), road('T0V4-O1_alt')
        for line, lanes in ((aside, [102.0, 104.0, 106.0] + [109.0] * 6 + [112.0] * 20),
                            (back, [102.0, 104.0, 106.0] + [108.0] * 6 + [105.0, 102.0] + [100.0] * 20)):
            for point, z in zip(line['points'][1:], lanes):
                point[2] = z
        rows = project([road('T0V4-O1'), aside, back], apcs)
        self.assertEqual([r['parked'] for r in rows], [[], [5, 7], [5]])
        self.refuses('meets parked vehicle 5', [road('T0V4-O1'), road('T0V4-O1_parked')], apcs)

    def test_a_parked_vehicle_has_its_own_size(self):
        # The driven body passes 3.2 m beside 5: free of one as wide as itself, not of a wider or longer one.
        apcs = ground([(4, 0, APC, 100.0, 100.0), (5, 0, TRUCK, 125.0, 103.2)])
        away = road('T0V4-O1_alt')
        for n, point in enumerate(away['points'][1:], 1):
            point[2] = 100.0 - min(3 * n, 9)
        roads = [road('T0V4-O1'), away]
        for body, parked in (([1.5, 3.0], []), ([1.8, 3.0], [5])):
            rows = project(roads, apcs, bodies={APC: HALF, TRUCK: body})
            self.assertEqual([r['parked'] for r in rows], [[], parked])
        self.refuses('size of a parked vehicle of spawn type 7', roads, apcs, bodies={APC: HALF})
        self.refuses('half extents', roads, apcs, bodies={APC: HALF, TRUCK: [1.5, 0.0]})

    def test_a_line_moves_a_parked_apc_aside(self):
        # An Escort drives along z 100, where APC 4 stands at x 130; both are 3 m wide.
        parked = ground([(0, 0, ESCORT, 100.0, 100.0), (4, 0, APC, 130.0, 100.0), (5, 0, APC, 150.0, 94.0)])
        chains = control((0, 'a', 0, 9001))

        def aside(lane, length=18.0, name='T0V4-aside'):
            line = road(name, start=130.0, length=length)
            for n, point in enumerate(line['points']):
                point[2] = 100.0 + (1 if lane > 100 else -1) * min(2 * n, abs(lane - 100))
            return line

        def run(line, placed=()):
            return project([road('P1a'), line], parked, chains, placed)

        escort, moved = run(aside(104.1))
        self.assertEqual((escort['name'], escort['parked']), ('P1a', []))
        self.assertEqual({key: moved[key] for key in moved if key not in ('points', 'half_extents')},
                         {'name': 'T0V4-aside', 'vehicle': 4, 'kind': 'apc', 'goal': 'aside', 'alternative': 0,
                          'needs': [], 'parked': []})
        self.assertEqual(moved['points'][-1], [148.0, 10.0, 104.1])
        # A metre to each side of the road stays free, for an Escort of its own size.
        for refused in (lambda: run(aside(103.9)), lambda: project([road('P1a'), aside(104.1)], parked, chains,
                                                                   bodies={**BODIES, ESCORT: [1.7, 3.0]})):
            with self.assertRaisesRegex(ValueError, 'T0V4-aside ends within 1.0 m of P1a'):
                refused()
        # It is there to clear the way, so it must be open at any time.
        with self.assertRaisesRegex(ValueError, 'T0V4-aside meets parked vehicle 5'):
            run(aside(94.0))
        for placed in (wall('objective-31-1-0', 140.0), deck('objective-31-1-0', 131.0, 139.0)):
            with self.assertRaisesRegex(ValueError, 'T0V4-aside depends on objective 31'):
                run(aside(104.1), [placed])
        # The APC drives it, not the Escort the study's half extents are of: its row has the APC's body, which
        # must fit past the parked 5 (3.45 m from the line) and past a wall 1.6 m beside the line.
        wide = {**BODIES, APC: [1.8, 3.5]}
        apc = project([road('P1a'), aside(104.5)], parked, chains, bodies=wide)[1]
        self.assertEqual(apc['half_extents'], wide[APC])
        near = ground([(0, 0, ESCORT, 100.0, 100.0), (4, 0, APC, 130.0, 100.0), (5, 0, APC, 149.0, 107.95)])
        beside = [wall('objective-31-1-0', 146.0, sides=(106.1, 110.0))]
        for catalog, placed, message in ((near, (), 'meets parked vehicle 5'),
                                         (parked, beside, 'depends on objective 31')):
            project([road('P1a'), aside(104.5)], catalog, chains, placed)
            with self.assertRaisesRegex(ValueError, f'T0V4-aside {message}'):
                project([road('P1a'), aside(104.5)], catalog, chains, placed, bodies=wide)
        # It reads neither goals nor chains.
        apc, = project([aside(104.1)], parked, goals())
        self.assertEqual(apc['goal'], 'aside')

    def test_no_road_touches_a_solid_box(self):
        # The road runs along x at z 100, 1.5 m to each side, and ends with its front at 163.
        line, front = road('T0V4-O1'), 163.0
        open_road, = project([line])
        # A garage at the end: a wall to each side and one behind, open towards the road.
        for room in (0.25, 1.0):
            garage = [solid('left', 164.0, 100 - 1.5 - room - 0.5, (4.0, 2.0, 0.5)),
                      solid('right', 164.0, 100 + 1.5 + room + 0.5, (4.0, 2.0, 0.5)),
                      solid('rear', front + room + 0.5, 100.0, (0.5, 2.0, 4.0))]
            row, = project([line], boxes=solids(*garage))
            self.assertEqual(row, open_road)
        for name, box in {'beside': solid('beside', 130.0, 102.6), 'end': solid('end', front + 2.1),
                          'turned': solid('turned', 130.0, 103.4, (2.0, 2.0, 1.0), turn=45.0)}.items():
            with self.subTest(name=name):
                self.refuses(f'T0V4-O1 comes within 0.2 m of {name}', [line], boxes=solids(box))
        # What is above the body or under the road does not count.
        self.assertEqual(project([line], boxes=solids(solid('roof', 130.0, y=14.5), solid('slab', 130.0, y=8.2))),
                         [open_road])
        aside = road('T0V4-aside', length=20.0)
        self.refuses('T0V4-aside comes within 0.2 m of box', [aside], boxes=solids(solid('box', 125.0)))

    def test_solid_boxes_must_be_boxes_of_the_map(self):
        line, box = road('T0V4-O1'), solid('box', 130.0, 120.0)
        self.refuses('another map', [line], boxes={**solids(box), 'map_name': 'another'})
        self.refuses('Not a solid boxes file', [line], boxes=structures())
        for wrong in ({'half_extents': [1.0, 0.0, 1.0]}, {'half_extents': [1.0, 1.0]}, {'centre': [130.0, float('nan'), 100.0]},
                      {'centre': 130.0}, {'centre': None}, {'centre': ['a', 'b', 'c']}, {'axes': [1.0, 1.0, 1.0]}, {'half_extents': {}},
                      {'axes': [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.5, 0.5]]}):
            with self.subTest(wrong=wrong):
                self.refuses('box is no box', [line], boxes=solids({**box, **wrong}))

    def test_a_road_cut_short_keeps_its_step(self):
        # 4.8 m, then 1.5 m to the end: the cut takes the point between and leaves 5.05 m.
        line = road('T0V4-O1', length=48.0, step=4.8)
        line['points'] += [[149.5, 10.0, 100.0]]
        row, = project([line], placed=[wall('objective-50-1-0', 151.4)])
        steps = [b[0] - a[0] for a, b in zip(row['points'], row['points'][1:])]
        self.assertEqual((row['needs'], row['points'][-1]), ([], [148.25, 10.0, 100.0]))
        self.assertLessEqual(max(steps), 5.0)
        self.assertGreaterEqual(min(steps), 0.5)

    def test_writes_the_same_bytes_and_says_what_it_read(self):
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            files = {'study': study(road('T0V4-O1')), 'ground-catalog': ONE_APC, 'goals': goals(O1=7),
                     'placed-structures': structures(wall('objective-31-1-0', 130.0))}
            for name, value in files.items():
                (folder / name).write_text(json.dumps(value))

            def run(output, *absent, extra=()):
                command = ['tool', '--half-extents', '1.5', '3', '--parked-body', '3', '1.5', '3',
                           '--output', str(folder / output), *extra]
                for name in files:
                    if name not in absent:
                        command += [f'--{name}', str(folder / name)]
                with patch('sys.argv', command), redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()) as error:
                    try:
                        ROUTES['main']()
                    except SystemExit as stop:
                        return error.getvalue() or stop.code
                return (folder / output).read_bytes()

            first = run('a.json')
            self.assertEqual(first, run('b.json'))
            document = json.loads(first)
            digest = {name: hashlib.sha256((folder / name).read_bytes()).hexdigest() for name in files}
            self.assertEqual({key: value for key, value in document.items() if key != 'routes'}, {
                'format': 'mag_vehicle_routes', 'schema_version': 1, 'source_set': 'retail-v2.12', 'map_name': MAP,
                'source': {'study_sha256': digest['study'], 'ground_catalog_sha256': digest['ground-catalog'],
                           'goals_sha256': digest['goals'],
                           'placed_structures_sha256': digest['placed-structures']}})
            self.assertEqual([(r['name'], r['needs']) for r in document['routes']],
                             [('T0V4-O1', [{'objective': 31, 'destroyed': True}])])
            # A mode without placed structures is said to be one, never assumed.
            self.assertIn('--no-placed-structures', run('c.json', 'placed-structures'))
            bare = json.loads(run('c.json', 'placed-structures', extra=['--no-placed-structures']))
            self.assertIsNone(bare['source']['placed_structures_sha256'])
            self.assertEqual(bare['routes'][0]['needs'], [])
            # Solid boxes only refuse a road: the document is the same with them.
            (folder / 'solids').write_text(json.dumps(solids(solid('box', 130.0, 120.0))))
            self.assertEqual(run('e.json', extra=['--solid-boxes', str(folder / 'solids')]), first)
            (folder / 'solids').write_text(json.dumps(solids(solid('box', 130.0))))
            self.assertIn('within 0.2 m of box', run('f.json', extra=['--solid-boxes', str(folder / 'solids')]))
            for wrong, message in ((None, 'Not a solid boxes file'), ([], 'Not a solid boxes file'),
                                   ([solid('box', 130.0)], 'Not a solid boxes file'), (3, 'Not a solid boxes file'),
                                   ({**solids(), 'boxes': None}, 'No solid boxes'), (solids(), 'No solid boxes'),
                                   ({'format': 'mag_solid_boxes_v1'}, 'of another map'), (solids(3), 'Solid box 1 is no box with a label'),
                                   (solids({'label': 'box'}), 'box is no box')):
                with self.subTest(wrong=wrong):
                    (folder / 'solids').write_text(json.dumps(wrong))
                    said = run('g.json', extra=['--solid-boxes', str(folder / 'solids')])
                    self.assertIn('vehicle-routes: ', said)
                    self.assertIn(message, said)
                    self.assertFalse((folder / 'g.json').exists())
            (folder / 'study').write_text(json.dumps(study(road('T0V4-roof'))))
            self.assertIn('Unknown route name', run('d.json'))
            self.assertFalse((folder / 'd.json').exists())


if __name__ == '__main__':
    unittest.main()
