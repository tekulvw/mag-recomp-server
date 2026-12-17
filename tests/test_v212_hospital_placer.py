"""SYNTHETIC contracts for the 2.12 field-hospital placer sources (project-retail-v212-hospital-placer.py).

The maps catalog, script archive, model hierarchy, body collision and static world are invented here;
the 2.12 source-set identities are repinned to these bytes locally. No original resources are used.
"""
import copy
from collections import namedtuple
import hashlib
import importlib.util
import json
from pathlib import Path
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
TOOLS = ROOT / 'tools/extraction'
sys.path.insert(0, str(TOOLS))
sys.path.insert(0, str(ROOT / 'tests'))
import source_sets  # noqa: E402
from test_combat_source_sets import archive_bytes  # noqa: E402

SPEC = importlib.util.spec_from_file_location('v212_hospital_placer', TOOLS / 'project-retail-v212-hospital-placer.py')
PLACER = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(PLACER)
V212 = source_sets.V212
MAP = 'mag_canal_final'
Node = namedtuple('Node', 'node_id transform_index parent_node_id name_token')
Transform = namedtuple('Transform', 'translation_xyz quaternion_xyzw uniform_scale')
PROPERTIES = '''DefensiveEmplacementProperties = {
  Placement_Y_Offset = "2",
  Seats = { MaxOccupancy = "12", SeatPropertiesList = {
    SeatProperties0 = { SeatProperties = { Name = "gun", SeatType = "TurretOperatorSeat", TurretIndex = "0" } },
    SeatProperties1 = { SeatProperties = { Name = "", SeatType = "PassengerSeat", SeatCount = "12" } } } },
  MountPoints = { MountPointPropertiesList = {
    MountPointProperties0 = { MountPointProperties = { PositionOffset = "3 -1 0", Radius = "2" } } } },
  DisMountPoints = { DisMountPointPropertiesList = {
    DisMountPointProperties0 = { DisMountPointProperties = { PositionOffset = "4 -1 0" } },
    DisMountPointProperties1 = { DisMountPointProperties = { PositionOffset = "-4 -1 0" } },
    DisMountPointProperties2 = { DisMountPointProperties = { PositionOffset = "0 -1 30" } } } },
}'''
CHARACTER = '''CharacterProperties = { Capsule = { fCapsule_StandKeepDistance = "0.05",
  fCapsule_StandHalfheight = "0.5", fCapsule_StandRadius = "0.4", fCapsule_StandCenter = "0.9" } }'''


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def quad(x0, x1, z0, z1, y):
    base = len(quad.vertices)
    quad.vertices += [[x0, y, z0], [x1, y, z0], [x1, y, z1], [x0, y, z1]]
    return [[base, base + 1, base + 2], [base, base + 2, base + 3]]


def world(wall=True):
    """A floor at y = 0 around the origin, and optionally a wall at x = -4 blocking one exit."""
    quad.vertices = []
    triangles = quad(-20, 20, -20, 20, 0.0)
    if wall:
        base = len(quad.vertices)
        quad.vertices += [[-4.1, 0.0, -2], [-4.1, 3.0, -2], [-4.1, 3.0, 2], [-4.1, 0.0, 2]]
        triangles += [[base, base + 1, base + 2], [base, base + 2, base + 3]]
    return {'format': 'mag_collision_world', 'schema_version': 1, 'coordinate_space': 'world',
            'metadata': {'map_name': MAP, 'build': PLACER.BUILD, 'provenance': ['Original CLV SHA256 ' + 'c' * 64]},
            'instances': [{'id': 'floor', 'vertices_xyz': quad.vertices, 'triangles': triangles}]}


def maps():
    point = {'name_token': '0x00000501', 'spawn_type': 8, 'vehicle_mountable': True, 'scale_xyz': [1, 1, 1],
             'faction': 'Raven', 'team': 1, 'category': 2, 'active': True, 'vehicle_type_token': '0x78078fd3',
             'squad_links': [{'team': 1, 'platoon_id': 0, 'squad': 'Alpha', 'slot': 2}],
             'position_xyz': [0.0, 0.0, 0.0], 'rotation_xyz': [0.0, 0.0, 0.0], 'snap_to_terrain': True}
    variant = {'faction': 'Raven', 'Class': PLACER.EMPLACEMENT_CLASS, 'Name': 'BUNKER_RAVEN',
               'ModelFileName': 'invented/model.dae', 'PhysicsFileName': 'invented/model.hsx',
               'PropertiesFileName': 'invented_emplacement.zpr'}
    row = {'map': {'map': MAP, 'mode_enum': 'GameType256', 'owner_faction': 'Raven'},
           'source': {'clv_sha256': 'c' * 64},
           'points': [point, dict(point, name_token='0x00000600', spawn_type=0)],
           'bunkers': [{'spawn': point, 'vehicle_type': 'DefensiveEmplacement', 'vehicle_variant': variant}]}
    return json.dumps({'maps': [row]}).encode()


def decode_model(body, model_token):
    return {'source_sha256': 'd' * 64, 'nodes': [Node(0, 0, 0xffff, 1)],
            'reference_transforms': [Transform((0.0, 0.0, 0.0), (0.0, 0.0, 0.0, 1.0), 1.0)]}


class PlacerTests(unittest.TestCase):
    def setUp(self):
        self.saved = copy.deepcopy(source_sets.SOURCE_SETS)
        self.saved_clvs = copy.deepcopy(source_sets.LEVEL_CLVS)
        source_sets.LEVEL_CLVS[V212][MAP] = 'c' * 64

    def tearDown(self):
        source_sets.SOURCE_SETS.clear()
        source_sets.SOURCE_SETS.update(self.saved)
        source_sets.LEVEL_CLVS.clear()
        source_sets.LEVEL_CLVS.update(self.saved_clvs)

    def pin(self, role, raw):
        source_sets.SOURCE_SETS[V212]['roles'][role]['sha256'] = sha(raw)
        return raw

    def run_placer(self, wall=True, body=None):
        retail = self.pin('retail_maps', maps())
        game = self.pin('game_archive', archive_bytes({
            '/run/mag/ps3/scripts/vehicle/invented_emplacement.zpr': PROPERTIES.encode(),
            '/run/mag/ps3/scripts/character.zpr': CHARACTER.encode()}))
        main = self.pin('main_archive', b'invented main archive')
        body = body if body is not None else []
        return [json.loads(raw) for raw in PLACER.project(
            retail, game, main, {MAP: json.dumps(world(wall)).encode()}, [MAP],
            read_main_body=lambda token: ('body.zrb', b'body'), decode_model=decode_model,
            read_body_collision=lambda name: ('body.zrb', body))]

    def test_exits_settle_on_the_floor_and_blocked_ones_are_rejected(self):
        placer, clearance, pose = self.run_placer()
        self.assertEqual(placer['faction_sources']['Raven']['placement_y_offset'], 2.0)
        self.assertEqual(placer['maps'][0]['hospitals'][0]['spawn_token'], '0x00000501')
        placement = clearance['maps'][0]['placements'][0]
        self.assertEqual(placement['placement_xyz'], [0.0, 2.0, 0.0])
        self.assertEqual(placement['rotation_xyzw'], [0.0, 0.0, 0.0, 1.0])
        exit, = placement['neutral_exits']
        self.assertEqual(exit['index'], 0)
        self.assertEqual([round(v, 6) for v in exit['feet_xyz']], [4.0, 0.05, 0.0])
        self.assertEqual({row['index']: row['reason'] for row in placement['rejected_exits']},
                         {1: 'standing capsule touches static collision',
                          2: 'no static floor below the dismount point'})
        self.assertFalse(clearance['placement_rule']['engine_verified'])
        self.assertEqual(clearance['standing_capsule']['radius'], 0.4)
        model, = pose['models']
        self.assertEqual((model['local_position_xyz'], model['seats'], model['occupant_visible']),
                         ([0.0, 0.0, 0.0], 12, None))

    def test_hospital_bodies_block_exits_but_are_never_floors(self):
        # A body mesh: a box face at local x = 3.5 standing in front of exit 0.
        body = [{'packfile_sha256': 'e' * 64, 'vertices_xyz': [[3.7, -2, -1], [3.7, 2, -1], [3.7, 2, 1], [3.7, -2, 1]],
                 'triangles': [[0, 1, 2], [0, 2, 3]]}]
        with self.assertRaisesRegex(ValueError, 'has no clear exit'):
            self.run_placer(body=body)
        placer, clearance, _ = self.run_placer(wall=False, body=body)
        placement = clearance['maps'][0]['placements'][0]
        self.assertEqual([row['index'] for row in placement['neutral_exits']], [1])

    def test_inputs_must_be_the_2_12_sources(self):
        world_doc = world()
        world_doc['metadata']['build'] = 'retail-bcus98110-01.00'
        retail = self.pin('retail_maps', maps())
        game = self.pin('game_archive', archive_bytes({
            '/run/mag/ps3/scripts/vehicle/invented_emplacement.zpr': PROPERTIES.encode(),
            '/run/mag/ps3/scripts/character.zpr': CHARACTER.encode()}))
        main = self.pin('main_archive', b'invented main archive')
        with self.assertRaisesRegex(ValueError, 'not the 2.12 mag_canal_final world'):
            PLACER.project(retail, game, main, {MAP: json.dumps(world_doc).encode()}, [MAP],
                           read_main_body=lambda token: ('b', b''), decode_model=decode_model,
                           read_body_collision=lambda name: ('b', []))
        with self.assertRaisesRegex(ValueError, 'retail_maps: input is not the retail-v2.12 source'):
            PLACER.project(retail + b' ', game, main, {}, [MAP])


if __name__ == '__main__':
    unittest.main()
