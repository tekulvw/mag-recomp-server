"""Synthetic checks of the 2.12 path of project-retail-apc-insertion.py (no game files)."""
import json
import runpy
import unittest
from pathlib import Path

from test_v212_ground_sources import envelope
from test_v212_vehicle_slots import numbering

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
            TOOL['render_v212'](b'v1 archive', b'{}', b'{}', b'{}', b'{}', b'{}')

    TYPES = (0x4dd03111, 0x4dd03111, 0x4dd03111, 0x4dd03111, 0x77f0dff4)

    def layers(self, points=((0, 3), (1, 3), (2, 3), (3, 3), (4, 9)), types=TYPES, **first_index):
        """Server numbering of points (i, spawn type) and the spawn layer: point i has family-39 slot 4 - i."""
        spawn = envelope('mag_v212_spawn_pool_bindings', client_entity_family=39, index_basis='slot',
                         pool_order_equals_index=None,
                         points=sorted(({'token': f'0x{0x900 + i:08x}', 'index': 4 - i, 'slot': 4 - i,
                                         'packed_id': f'0x{39 << 24 | 0x800000 | (4 - i):08x}', 'active': True}
                                        for i in range(5)), key=lambda row: row['index']))
        spawn['row'] = {'mode': 'acquisition', 'attacking_faction': 0, 'defending_faction': 1}
        slots = numbering(MAP, [(0x900 + i, kind, 4 - i, types[i]) for i, kind in points], **first_index)
        return json.dumps(slots).encode(), json.dumps(spawn).encode()

    def authored(self):
        # Points 0-2 are active player APC insertions, 3 an inactive APC, 4 an Escort source.
        kinds = [(3, True, 0), (3, True, 0), (3, True, 0), (3, False, 0), (9, False, 1)]
        return {'map': {'map': MAP}, 'points': [
            {'name_token': f'0x{0x900 + i:08x}', 'spawn_type': kind, 'active': active, 'user_class': user,
             'category': 0, 'vehicle_type_token': '0x4dd03111' if kind == 3 else '0x77f0dff4'}
            for i, (kind, active, user) in enumerate(kinds)]}

    def test_apc_vehicle_indices_are_the_server_numbers(self):
        layers = self.layers()
        indices, provenance = TOOL['v212_vehicle_indices'](*layers, self.authored())
        # The Escort (slot 0) and the inactive APC (slot 1) hold numbers 0 and 1; only active APCs are taken.
        self.assertEqual(indices, {0x900: 4, 0x901: 3, 0x902: 2})
        self.assertEqual(provenance['vehicle_network_index_policy'], TOOL['V212_INDEX_POLICY'])
        self.assertEqual(provenance['v212_vehicle_slots_sha256'], TOOL['sha'](layers[0]))
        indices, _ = TOOL['v212_vehicle_indices'](*self.layers(ground=16), self.authored())
        self.assertEqual(indices, {0x900: 20, 0x901: 19, 0x902: 18})

    def test_a_numbering_that_does_not_fit_is_refused(self):
        authored = self.authored()
        with self.assertRaisesRegex(ValueError, 'no ground number for spawn 0x00000900'):
            TOOL['v212_vehicle_indices'](*self.layers(((1, 3), (2, 3))), authored)
        with self.assertRaisesRegex(ValueError, 'another authored vehicle'):
            TOOL['v212_vehicle_indices'](*self.layers(types=(0x77f0dff4, *self.TYPES[1:])), authored)
        with self.assertRaisesRegex(ValueError, 'another authored vehicle'):  # numbered as a motor pool
            TOOL['v212_vehicle_indices'](*self.layers(((0, 7), (1, 3), (2, 3))), authored)
        slots, spawn = self.layers()
        moved = json.loads(spawn)
        for row, slot in zip(moved['points'], (0, 1, 2, 3, 9)):
            row.update(index=slot, slot=slot, packed_id=f'0x{39 << 24 | 0x800000 | slot:08x}')
        with self.assertRaisesRegex(ValueError, 'not the family-39 slot'):
            TOOL['v212_vehicle_indices'](slots, json.dumps(moved).encode(), authored)

    def test_project_takes_the_given_vehicle_indices(self):
        from test_apc_projection import invented
        data = invented()
        pool = data['spawn_catalog']['maps'][0]
        pool.update(runtime_indices_verified=True, runtime_indices_basis='v212_pool_census_slots')
        slots = {1000: 17, 1003: 2, 1006: 30, 1009: 9}
        provenance = {'vehicle_network_index_policy': 'server', 'v212_vehicle_slots_sha256': 'a' * 64}
        spawn, ground = TOOL['project'](**data, vehicle_indices=slots, index_provenance=provenance)
        self.assertEqual([(v['index'], v['spawn_point_token']) for v in ground['vehicles']],
                         [(9, 1009), (30, 1006), (2, 1003), (17, 1000)])  # spawn order, given indices
        self.assertEqual({p['spawn_point_token']: p['vehicle_index'] for p in ground['passenger_spawns']}, slots)
        source = json.loads(spawn['source'])
        # The census basis stays, so the drop-zone and hospital projectors can follow.
        self.assertEqual((spawn['maps'][0]['runtime_indices_basis'], source['note']),
                         ('v212_pool_census_slots', TOOL['V212_NOTE']))
        self.assertEqual((source['vehicle_network_index_policy'], source['v212_vehicle_slots_sha256']),
                         ('server', 'a' * 64))
        with self.assertRaisesRegex(ValueError, 'census-bound spawn indices'):
            TOOL['project'](**invented(), vehicle_indices=slots, index_provenance=provenance)
        with self.assertRaisesRegex(ValueError, 'differ from the APC points'):
            TOOL['project'](**data, vehicle_indices={**slots, 1001: 5}, index_provenance=provenance)
        # Without indices the v1.0 local sequence in spawn order is unchanged.
        _, ground = TOOL['project'](**invented())
        self.assertEqual([v['index'] for v in ground['vehicles']], [0, 1, 2, 3])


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

    def test_2_12_crew_counts_come_from_the_catalog_sources(self):
        # Three APCs and two Escorts at any indices: the worker's 2.12 crew needs every source driven.
        seats = {f: (list(range(5, 16)), 11) for f in range(3)}
        apcs, escorts = [20, 3, 11], [0, 7]
        ground = {'schema_version': 1,
                  'vehicle_sources': [{'vehicle_index': i, 'spawn_type': 3} for i in apcs]
                  + [{'vehicle_index': i, 'spawn_type': 9} for i in escorts],
                  'driver_seats': [{'vehicle_index': i, 'seat': 0} for i in escorts],
                  'vehicles': [{'index': i, 'faction': 1, 'passenger_seats': list(range(5, 16)), 'maximum_occupancy': 11,
                                'passenger_exit_candidates': [{}]} for i in apcs + escorts],
                  'seat_visibility': {'vehicles': [{'vehicle_index': i, 'seats': [
                      {'seat': s, 'occupant_visible': False} for s in range(5, 16)]} for i in apcs + escorts]}}
        upgraded = CREW['upgrade_ground'](ground, set(apcs), seats)
        self.assertEqual(sorted(d['vehicle_index'] for d in upgraded['driver_seats']), [0, 3, 7, 11, 20])
        with self.assertRaisesRegex(ValueError, 'APC roster'):  # an APC source left undriven
            CREW['upgrade_ground'](ground, {20, 3}, seats)
        with self.assertRaisesRegex(ValueError, 'Escort driver roster'):
            CREW['upgrade_ground'](dict(ground, driver_seats=ground['driver_seats'][:1]), set(apcs), seats)
        with self.assertRaisesRegex(ValueError, 'APC roster'):  # the v1.0 layout keeps four APCs
            CREW['upgrade_ground'](ground, set(apcs))
