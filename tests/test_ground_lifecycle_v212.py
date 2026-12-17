"""Synthetic checks of the 2.12 path of project-retail-domination-ground-lifecycle.py (no game files)."""
import hashlib
import runpy
import unittest
import zlib
from pathlib import Path

TOOLS = Path(__file__).resolve().parents[1] / 'tools/extraction'
TOOL = runpy.run_path(str(TOOLS / 'project-retail-domination-ground-lifecycle.py'))


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def props(hp=200, hulk='ART/x/invented_hulk/invented_hulk.dae', extra=''):
    return ('GroundVehicleProperties = {DamageProperties = {MaxHitpoints = "%s", DestroyDamageValue = "300", '
            'DestroyDamageFullRadius = "8", DestroyDamageHalfRadius = "7", DestroyFXTime = "10", '
            'DestroyFXFadeOutTime = "8", DestroyedHulkFadeOutTime = "1.5", DestroyedHulk = "%s", '
            'DestroyedHulkPhysicsModel = "x.hsx"%s}}' % (hp, hulk, extra)).encode()


def literal(raw, name):
    parser = runpy.run_path(str(TOOLS / 'extract-item-catalog.py'))
    return parser['normalize'](parser['Parser'](raw.decode(), name).parse())


class LifecycleBodiesTest(unittest.TestCase):
    def setUp(self):
        self.game = {'/v/apc.zpr': props(), '/v/truck.zpr': props(150, 'ART/y/truck_hulk.dae'),
                     '/v/escort.zpr': props()}
        self.authored = {'variants': {
            '3:Valor': {'type': 3, 'faction': 0, 'vehicle_type_token': '0x4dd03111', 'properties_member': '/v/apc.zpr',
                        'properties_sha256': sha(self.game['/v/apc.zpr']), 'placement_y_offset': 1.0},
            '7:SVER': {'type': 7, 'faction': 2, 'vehicle_type_token': '0xcdccf30a', 'properties_member': '/v/truck.zpr',
                       'properties_sha256': sha(self.game['/v/truck.zpr']), 'placement_y_offset': 1.0},
            '9:Valor': {'type': 9, 'faction': 0, 'vehicle_type_token': '0x77f0dff4', 'properties_member': '/v/escort.zpr',
                        'properties_sha256': sha(self.game['/v/escort.zpr']), 'placement_y_offset': 1.0}}}

    def hulks(self, tokens):
        return {token: (f'/m/{token:08x}.zrb', 'a' * 64) for token in tokens}

    def test_bodies_come_from_the_property_members_and_hulk_models(self):
        rows = TOOL['bodies_from'](self.authored, self.game.__getitem__, self.hulks, literal)
        self.assertEqual([(r['vehicle_type_token'], r['faction']) for r in rows], [(0x4dd03111, 0), (0xcdccf30a, 2)])
        apc = rows[0]
        self.assertEqual(apc['maximum_health_quarter_points'], 800)
        self.assertEqual(apc['operational_template'], 'apc')
        self.assertEqual(apc['capabilities'], {'destruction': {'damage': 300.0, 'full_radius': 8.0, 'half_radius': 7.0},
                                               'hulk_template': 'invented_hulk', 'delivered_inert_seconds': None})
        token = zlib.crc32(b'art/x/invented_hulk/invented_hulk.dae')
        self.assertEqual(apc['hulk_resource_member'], f'/m/{token:08x}.zrb')
        self.assertEqual(rows[1]['maximum_health_quarter_points'], 600)

    def test_changed_member_missing_hulk_or_penetration_override_is_refused(self):
        changed = dict(self.game, **{'/v/apc.zpr': props(201)})
        with self.assertRaisesRegex(ValueError, 'changed'):
            TOOL['bodies_from'](self.authored, changed.__getitem__, self.hulks, literal)
        with self.assertRaisesRegex(ValueError, 'hulk model'):
            TOOL['bodies_from'](self.authored, self.game.__getitem__, lambda tokens: {}, literal)
        overriding = dict(self.game, **{'/v/apc.zpr': props(extra=', DestroyMaterialPenetration = "2"')})
        self.authored['variants']['3:Valor']['properties_sha256'] = sha(overriding['/v/apc.zpr'])
        with self.assertRaisesRegex(ValueError, 'penetration'):
            TOOL['bodies_from'](self.authored, overriding.__getitem__, self.hulks, literal)

    def test_crossed_inputs_name_their_build(self):
        with self.assertRaisesRegex(ValueError, 'engine'):
            TOOL['project_v212'](b'not the 2.12 engine', b'{}', b'', b'', b'{}', [])
        with self.assertRaisesRegex(ValueError, 'game_archive'):
            TOOL['v212_bodies'](b'v1 archive', b'', b'{}')


if __name__ == '__main__':
    unittest.main()
