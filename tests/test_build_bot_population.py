"""Synthetic bot population builder checks. Invented worlds and catalogs only."""
import importlib.util
import json
import math
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
TOOL = ROOT / 'tools/build-bot-population.py'
SPEC = importlib.util.spec_from_file_location('build_bot_population', TOOL)
API = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(API)


def floor(y=10.0, size=200.0):
    return {'id': 'floor', 'vertices_xyz': [[-size, y, -size], [size, y, -size], [size, y, size], [-size, y, size]],
            'triangles': [[0, 1, 2], [0, 2, 3]], 'material_index': 0}


def box(lo, hi, name='box'):
    (x0, y0, z0), (x1, y1, z1) = lo, hi
    v = [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1],
         [x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]]
    t = [[0, 1, 2], [0, 2, 3], [4, 6, 5], [4, 7, 6], [0, 4, 5], [0, 5, 1], [1, 5, 6], [1, 6, 2],
         [2, 6, 7], [2, 7, 3], [3, 7, 4], [3, 4, 0]]
    return {'id': name, 'vertices_xyz': v, 'triangles': t, 'material_index': 0}


def world(*instances):
    return {'format': 'mag_collision_world', 'schema_version': 1, 'coordinate_space': 'world',
            'metadata': {'map_name': 'invented_map'}, 'instances': list(instances)}


def catalog():
    def loc(i, x, z, kind='insertion', active=True):
        return {'index': i, 'token': 0x100 + i, 'kind': kind, 'active': active,
                'position': {'x': x, 'y': 10.5, 'z': z}}
    return {'format': 'mag_spawn_catalog', 'schema_version': 1,
            'match_profile': {'squad_capacity': 4},
            'maps': [{'name': 'invented_map', 'spawn_count': 5, 'locations': [
                loc(0, 0, 0), loc(1, 30, 0, 'alternate'), loc(2, 60, 0, 'unsupported'),
                loc(3, 100, 100), loc(4, 130, 100, 'alternate', active=False)],
                'squads': [{'index': 0, 'team': 0, 'available': [0, 1, 2], 'default_spawn': 0},
                           {'index': 16, 'team': 1, 'available': [3, 4], 'default_spawn': 3}]}]}


POLICY = {'firearms': {'enabled': True}, 'healing': {'enabled': True}}


class BuildBotPopulation(unittest.TestCase):
    def test_slots_bind_to_eligible_points_and_stand_on_ground(self):
        pop, report = API.build(world(floor()), catalog(), POLICY)
        self.assertEqual(pop['format'], 'mag_bot_population_v1')
        self.assertEqual(pop['map_name'], 'invented_map')
        self.assertTrue(pop['autonomous'])
        self.assertEqual(pop['firearms'], POLICY['firearms'])
        self.assertEqual(len(pop['slots']), 8)
        # Squad 0 shares its slots between its default and its active alternate;
        # the unsupported point is never used. Squad 16's alternate is inactive.
        self.assertEqual(report[0]['sources'], {'0': 2, '1': 2})
        self.assertEqual(report[1]['sources'], {'3': 4})
        locs = {l['index']: l['position'] for l in catalog()['maps'][0]['locations']}
        for s in pop['slots']:
            a = locs[s['source_spawn']]
            p = s['position']
            self.assertLess(math.hypot(p['x'] - a['x'], p['z'] - a['z']), API.BINDING_LIMIT_M)
            self.assertAlmostEqual(p['y'], 10.05, places=6)
            self.assertGreaterEqual(math.hypot(p['x'] - a['x'], p['z'] - a['z']), 1.0)
        for i, s in enumerate(pop['slots']):
            for t in pop['slots'][:i]:
                d = math.hypot(s['position']['x'] - t['position']['x'], s['position']['z'] - t['position']['z'])
                self.assertGreaterEqual(d, 1.4 - 1e-9)

    def test_obstacles_and_low_ceilings_are_avoided(self):
        wall = box((-1.2, 10.0, -6), (-0.8, 13.0, 6), 'wall')
        roof = box((0.5, 11.5, -6), (6, 11.7, 6), 'roof')
        crate = box((95, 10.0, 96), (105, 11.0, 99), 'crate')
        pop, _ = API.build(world(floor()), catalog(), POLICY, obstacles=[world(wall, roof, crate)])
        for s in pop['slots']:
            x, y, z = s['position']['x'], s['position']['y'], s['position']['z']
            self.assertAlmostEqual(y, 10.05, places=6, msg='slot is not on the floor (roof or crate top)')
            if s['source_spawn'] == 0:
                self.assertFalse(-1.7 < x < -0.3, 'slot overlaps the wall')
                self.assertFalse(0.0 < x < 6.5 and -6.5 < z < 6.5, 'slot under the low roof')

    def test_refuses_unknown_policy_keys_and_missing_room(self):
        with self.assertRaises(SystemExit):
            API.build(world(floor()), catalog(), {'slots': []})
        with self.assertRaises(SystemExit):
            # No ground at all: nothing fits.
            API.build(world(box((500, 0, 500), (501, 1, 501))), catalog(), POLICY)

    def test_command_line_writes_population_and_summary(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            for name, value in (('w.json', world(floor())), ('s.json', catalog()), ('p.json', POLICY)):
                (tmp / name).write_text(json.dumps(value))
            out = subprocess.run([sys.executable, str(TOOL), '--world', str(tmp / 'w.json'),
                                  '--spawns', str(tmp / 's.json'), '--policy', str(tmp / 'p.json'),
                                  '--output', str(tmp / 'pop.json')], check=True, capture_output=True, text=True)
            summary = json.loads(out.stdout)
            self.assertEqual(summary['slots'], 8)
            self.assertEqual(json.loads((tmp / 'pop.json').read_text())['map_name'], 'invented_map')


if __name__ == '__main__':
    unittest.main()
