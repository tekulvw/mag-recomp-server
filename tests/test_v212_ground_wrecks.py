"""Synthetic ground lifecycle documents, independent of private catalogs."""
from copy import deepcopy
from pathlib import Path
import runpy
import unittest

tool = runpy.run_path(str(Path(__file__).resolve().parents[1] /
                          'tools/extraction/project-retail-v212-ground-wrecks.py'))


class GroundWrecks(unittest.TestCase):
    def setUp(self):
        self.blast = dict(damage=110, half_radius=2, full_radius=5)
        self.row = dict(vehicle_type_token=10, faction=2,
                        capabilities=dict(hulk_template='test', destruction=self.blast))
        self.variants = {(10, 2): dict(kind=7, hulk='test', blast=self.blast.copy(),
                                      fades=dict(hulk_seconds=4, fx_seconds=2))}
        self.lifecycle = dict(schema='mag_domination_ground_lifecycle_v1',
                              native_elf_sha256=tool['ENGINE'], vehicles=[self.row])

    def test_bind_both_variant_documents_and_preserve_blast(self):
        for schema in ('mag_domination_ground_lifecycle_v1', 'mag_interdiction_ground_v1'):
            original = dict(self.lifecycle, schema=schema)
            result = tool['project'](original, self.variants)
            caps = result['vehicles'][0]['capabilities']
            self.assertEqual(caps.pop('wreck_fades'), self.variants[10, 2]['fades'])
            self.assertEqual(result, original)

    def test_reject_wrong_build_variant_body_or_blast(self):
        for path, value in [('native_elf_sha256', '0' * 64), ('faction', 1),
                            ('hulk_template', 'wrong'), ('damage', 18)]:
            doc = deepcopy(self.lifecycle)
            row = doc['vehicles'][0]
            for data in (doc, row, row['capabilities'], row['capabilities']['destruction']):
                if path in data:
                    data[path] = value
            with self.assertRaises(ValueError):
                tool['project'](doc, self.variants)

    def test_acquisition_uses_indices_and_excludes_escorts(self):
        ground = dict(source=dict(native_elf_sha256=tool['ENGINE'], spawn_catalog_sha256='a'),
                      vehicles=[dict(index=8, vehicle_type_token=10, faction=2),
                                dict(index=4, vehicle_type_token=11, faction=2)],
                      vehicle_sources=[dict(vehicle_index=4, spawn_type=9), dict(vehicle_index=8, spawn_type=7)])
        doc = dict(format='mag_acquisition_gameplay', source=dict(spawn_catalog_sha256='a'),
                   ground_capabilities=[dict(vehicle_index=i, capabilities=deepcopy(self.row['capabilities']))
                                        for i in [4, 8]])
        self.variants[11, 2] = dict(kind=9)
        with self.assertRaises(ValueError):
            tool['project'](doc, self.variants)
        result = tool['project'](doc, self.variants, ground)
        escort, truck = result['ground_capabilities']
        self.assertNotIn('wreck_fades', escort['capabilities'])
        self.assertIn('wreck_fades', truck['capabilities'])
        ground['vehicle_sources'][1]['spawn_type'] = 9
        with self.assertRaises(ValueError):
            tool['project'](doc, self.variants, ground)

    def test_fades_are_independent_of_effect_duration(self):
        props = dict(DestroyFXTime=45, DestroyFXFadeOutTime='1.5', DestroyedHulkFadeOutTime=3)
        self.assertEqual(tool['fades'](props), dict(fx_seconds=1.5, hulk_seconds=3))
        for bad in [-1, 'nan', 'inf', None]:
            with self.assertRaises(ValueError):
                tool['fades'](dict(props, DestroyFXFadeOutTime=bad))
