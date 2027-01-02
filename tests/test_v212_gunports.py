"""Synthetic 2.12 port seats, independent of the private source set."""
import runpy
import unittest
from pathlib import Path


class Gunports(unittest.TestCase):
    def setUp(self):
        self.project = runpy.run_path(str(Path(__file__).resolve().parents[1] /
                                          'tools/extraction/project-retail-v212-gunports.py'))['port_seats']
        self.rows = [dict(Name=f'gunport_0{i}', SeatType='TurretOperatorSeat', TurretIndex=1,
                          occupantIsVisible=False, SeatPosOffset=[i, i+2, 3])
                     for i in (1, 2, 3)]
        self.props = dict(Seats=dict(MaxOccupancy=16, SeatPropertiesList=[{}, {}] +
                                    [dict(SeatProperties=r) for r in self.rows]))

    def test_shared_definition_separate_places(self):
        seats = self.project(self.props)
        self.assertEqual([s['turret_index'] for s in seats], [1, 1, 1])
        self.assertEqual([s['seat_index'] for s in seats], [2, 3, 4])
        self.assertEqual(seats[2]['local_position_xyz'], [3, 5, 3])

    def test_wrong_role_visibility_definition_or_pose(self):
        for key, value in [('SeatType', 'PassengerSeat'), ('occupantIsVisible', True),
                           ('Name', 'turret_01'), ('TurretIndex', 2), ('SeatPosOffset', [0, 0, 0]),
                           ('SeatPosOffset', [1, 2, float('inf')])]:
            with self.subTest(key=key):
                original = self.rows[1][key]
                self.rows[1][key] = value
                with self.assertRaises(ValueError):
                    self.project(self.props)
                self.rows[1][key] = original


if __name__ == '__main__':
    unittest.main()
