"""Synthetic checks of the 2.12 path of project-retail-apc-insertion.py (no game files)."""
import json
import runpy
import unittest
from pathlib import Path

from test_v212_ground_sources import envelope

TOOLS = Path(__file__).resolve().parents[1] / 'tools/extraction'
TOOL = runpy.run_path(str(TOOLS / 'project-retail-apc-insertion.py'))
MAP = 'invented_domination_map'


def literal(text):
    parser = runpy.run_path(str(TOOLS / 'extract-item-catalog.py'))
    return parser['normalize'](parser['Parser'](text, 'x').parse())


class ApcInsertionV212Test(unittest.TestCase):
    def test_2_12_apc_properties_use_authored_passenger_seats(self):
        tree = literal('GroundVehicleProperties = {Placement_Y_Offset = "1.075", '
                       'WheelPhantomRadiusDimensions = "1 1 1", WheelPhantomOffset = "0 0 0", '
                       'DamageProperties = {MaxHitpoints = "200"}, Seats = {MaxOccupancy = "16", SeatPropertiesList = {'
                       '{SeatProperties = {Name = "driver_seat", SeatType = "VehicleOperatorSeat"}},'
                       '{SeatProperties = {Name = "turret_01", SeatType = "TurretOperatorSeat", TurretIndex = "0"}},'
                       '{SeatProperties = {Name = "gunport_01", SeatType = "TurretOperatorSeat", TurretIndex = "1", SeatCount = "3"}},'
                       '{SeatProperties = {Name = "", SeatType = "PassengerSeat", SeatCount = "11"}}}}}')
        props, offset = TOOL['v212_properties'](tree)
        self.assertEqual(props, {'passenger_seats': list(range(5, 16)), 'maximum_occupancy': 11,
                                 'health_quarter_points': 800})
        self.assertEqual(offset, 1.0750000476837158)

    def test_bindings_come_from_the_census_layer_and_authored_poses(self):
        authored = {'map': {'map': MAP}, 'source': {'archive_sha256': '1' * 64, 'clv_sha256': '2' * 64},
                    'points': [{'name_token': f'0x{0x500 + i:08x}', 'position_xyz': [i, 1., 2.],
                                'rotation_xyz': [0., 90. * i, 0.]} for i in range(2)]}
        layer = envelope('mag_v212_spawn_pool_bindings', client_entity_family=39, index_basis='slot',
                         pool_order_equals_index=None,
                         points=[{'token': f'0x{0x501 - i:08x}', 'index': i, 'slot': i,
                                  'packed_id': f'0x{39 << 24 | 0x800000 | i:08x}', 'active': True} for i in range(2)])
        raw = json.dumps(layer).encode()
        bindings = TOOL['v212_bindings'](raw, authored)
        self.assertEqual(bindings['qualification'], 'v212_pool_census')
        self.assertEqual([(p['token'], p['index'], p['position']) for p in bindings['points']],
                         [(0x501, 0, [1, 1., 2.]), (0x500, 1, [0, 1., 2.])])
        authored['points'].pop()
        with self.assertRaisesRegex(ValueError, 'differs'):
            TOOL['v212_bindings'](raw, authored)

    def test_v1_archive_is_refused(self):
        with self.assertRaisesRegex(ValueError, 'game_archive'):
            TOOL['render_v212'](b'v1 archive', b'{}', b'{}', b'{}', b'{}')


if __name__ == '__main__':
    unittest.main()


CREW = runpy.run_path(str(TOOLS / 'project-acquisition-apc-crew.py'))


class ApcCrewV212Test(unittest.TestCase):
    def test_2_12_seat_layout_comes_from_the_bound_turret_proof(self):
        wire = {'source_set': 'retail-v2.12'}
        proof = {'source_set': 'retail-v2.12', 'wire': wire, 'variant_facts': {
            str(f): {'passenger_seats': list(range(5, 16)), 'maximum_occupancy': 11} for f in range(3)}}
        engine = runpy.run_path(str(TOOLS / 'source_sets.py'))['identity']('retail-v2.12', 'engine')
        import hashlib
        apc = {'source': {'retail_elf_sha256': engine,
                          'wire_proof_sha256': hashlib.sha256(CREW['encode_proof'](wire)).hexdigest()}}
        seats = CREW['v212_seats'](json.dumps(proof).encode(), apc)
        self.assertEqual(seats[2], (list(range(5, 16)), 11))
        with self.assertRaises(ValueError):
            CREW['v212_seats'](json.dumps(proof).encode(), dict(apc, source=dict(apc['source'], wire_proof_sha256='0' * 64)))
        ground = {'schema_version': 1, 'vehicle_sources': [{'vehicle_index': i, 'spawn_type': 3} for i in range(4)]
                  + [{'vehicle_index': i, 'spawn_type': 9} for i in range(4, 8)],
                  'driver_seats': [{'vehicle_index': i, 'seat': 0} for i in range(4, 8)],
                  'vehicles': [{'index': i, 'faction': 1, 'passenger_seats': list(range(5, 16)), 'maximum_occupancy': 11,
                                'passenger_exit_candidates': [{}]} for i in range(8)],
                  'seat_visibility': {'vehicles': [{'vehicle_index': i, 'seats': [
                      {'seat': s, 'occupant_visible': False} for s in range(5, 16)]} for i in range(8)]}}
        upgraded = CREW['upgrade_ground'](ground, set(range(4)), seats)
        self.assertEqual(upgraded['schema_version'], 2)
        with self.assertRaises(ValueError):  # the v1.0 seats 2-9 do not fit 2.12 APCs
            CREW['upgrade_ground'](ground, set(range(4)))
