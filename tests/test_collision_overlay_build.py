"""Invented archives and proofs: 2.12 level overlays and the collision build profile."""
import hashlib
import json
from pathlib import Path
import struct
import sys
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'tools/collision'))

PREFIX = '/run/mag/ps3/levels/invented_map/'


def archive(members, block=1024):
    """A stored (uncompressed) PSARC 1.3 with one block per member."""
    names = list(members)
    payloads = [('\n'.join(names)).encode()] + [members[name] for name in names]
    assert all(len(raw) <= block for raw in payloads)
    count = len(payloads)
    width = ((block - 1).bit_length() + 7) // 8
    toc = 32 + 30 * count + width * count
    data = bytearray(struct.pack('>4sI4sIIIII', b'PSAR', 0x10003, b'zlib', toc, 30, count, block, 0))
    offset = toc
    for index, raw in enumerate(payloads):
        data.extend(bytes(16) + struct.pack('>I', index) + len(raw).to_bytes(5, 'big') + offset.to_bytes(5, 'big'))
        offset += len(raw)
    data.extend(b''.join(len(raw).to_bytes(width, 'big') for raw in payloads))
    data.extend(b''.join(payloads))
    return bytes(data)


class LevelOverlay(unittest.TestCase):
    def setUp(self):
        import overlay_levels
        from archive import Psarc
        self.api, self.Psarc = overlay_levels, Psarc
        headers_v1 = b'resource_blocks/a.zrb resource_blocks/b.zrb'
        headers_v2 = b'..resource_blocks/a.zrb..resource_blocks/c.zrb..resource_blocks/never.zrb'
        self.disc = archive({PREFIX + 'invented_map.clv': b'clv-v1', PREFIX + 'resource_blocks/headers.zrb': headers_v1,
                             PREFIX + 'resource_blocks/a.zrb': b'a-v1', PREFIX + 'resource_blocks/b.zrb': b'b-stale',
                             PREFIX + 'resource_blocks/globaldata.zrb': b'global', '/run/mag/ps3/levels/other/x.zrb': b'x'})
        self.patch = archive({PREFIX + 'invented_map.clv': b'clv-v2', PREFIX + 'resource_blocks/headers.zrb': headers_v2,
                              PREFIX + 'resource_blocks/c.zrb': b'c-new', '/run/mag/ps3/global_resources/g.zrb': b'g'})

    def resolve(self, **options):
        return self.api.resolve([('disc', self.Psarc(self.disc)), ('patch', self.Psarc(self.patch))], 'invented_map', **options)

    def test_newest_wins_and_unreferenced_blocks_are_dropped(self):
        members, report = self.resolve()
        self.assertEqual(sorted(name.rsplit('/', 1)[-1] for name in members),
                         ['a.zrb', 'c.zrb', 'globaldata.zrb', 'headers.zrb', 'invented_map.clv'])
        self.assertEqual(report['dropped_unreferenced'], 1)
        self.assertEqual(report['unresolved_references'], ['never.zrb'])
        self.assertEqual(report['members_by_source'], {'disc': 2, 'patch': 3})
        everything, full = self.resolve(referenced_only=False)
        self.assertIn(PREFIX + 'resource_blocks/b.zrb', everything)
        self.assertEqual(full['dropped_unreferenced'], 0)
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'overlay.psarc'
            self.api.write(path, members)
            written = self.Psarc(path.read_bytes())
            self.assertEqual(written.names, list(members))
            content = {name: written.extract(index + 1) for index, name in enumerate(written.names)}
            self.assertEqual(content[PREFIX + 'invented_map.clv'], b'clv-v2')
            self.assertEqual(content[PREFIX + 'resource_blocks/a.zrb'], b'a-v1')
            again = Path(directory) / 'again.psarc'
            self.api.write(again, members)
            self.assertEqual(path.read_bytes(), again.read_bytes())
            with self.assertRaises(FileExistsError):
                self.api.write(path, members)

    def test_cli_writes_archive_and_manifest_and_refuses_reuse(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'disc.psarc').write_bytes(self.disc)
            (root / 'patch.psarc').write_bytes(self.patch)
            arguments = ['--map', 'invented_map', '--base', str(root / 'disc.psarc'), '--patch', str(root / 'patch.psarc'),
                         '--output', str(root / 'out' / 'invented_map.psarc'), '--manifest-output', str(root / 'maps.json')]
            self.api.main(arguments)
            manifest = json.loads((root / 'maps.json').read_text())
            digest = hashlib.sha256((root / 'out' / 'invented_map.psarc').read_bytes()).hexdigest()
            self.assertEqual(manifest['application_id'], 20231)
            self.assertEqual(manifest['maps'][0]['source']['archive'], 'invented_map.psarc')
            self.assertEqual(manifest['maps'][0]['source']['archive_sha256'], digest)
            self.assertEqual([row['archive'] for row in manifest['maps'][0]['source']['overlay_sources']], ['disc.psarc', 'patch.psarc'])
            with self.assertRaises(Exception):
                self.api.main(arguments)
            with self.assertRaises(Exception):
                self.api.main(['--map', 'missing_map', '--patch', str(root / 'patch.psarc'), '--output', str(root / 'other.psarc')])


    def test_global_resources_overlay_keeps_every_newest_member(self):
        main = archive({'/run/mag/ps3/global_resources/g.zrb': b'g-disc', '/run/mag/ps3/global_resources/h.zrb': b'h'})
        members, report = self.api.resolve_global([('main', self.Psarc(main)), ('patch', self.Psarc(self.patch))])
        self.assertEqual(sorted(members), ['/run/mag/ps3/global_resources/g.zrb', '/run/mag/ps3/global_resources/h.zrb'])
        self.assertEqual(report['members_by_source'], {'main': 1, 'patch': 1})
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'main.psarc').write_bytes(main)
            (root / 'patch.psarc').write_bytes(self.patch)
            self.api.main(['--global-resources', '--base', str(root / 'main.psarc'), '--patch', str(root / 'patch.psarc'),
                           '--output', str(root / 'main-overlay.psarc')])
            written = self.Psarc((root / 'main-overlay.psarc').read_bytes())
            content = {name: written.extract(index + 1) for index, name in enumerate(written.names)}
            self.assertEqual(content['/run/mag/ps3/global_resources/g.zrb'], b'g')
            with self.assertRaises(Exception):
                self.api.main(['--global-resources', '--patch', str(root / 'patch.psarc'),
                               '--output', str(root / 'again.psarc'), '--manifest-output', str(root / 'maps.json')])


class BuildProfile(unittest.TestCase):
    def test_proofs_bind_to_their_build_engine(self):
        import retail_terrain
        import retail_placement
        identity = dict(translation_xyz=[0, 0, 0], rotation_xyzw=[0, 0, 0, 1], scale_xyz=[1, 1, 1])
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            old, new = root / 'old.elf', root / 'new.elf'
            old.write_bytes(b'invented v1 engine'); new.write_bytes(b'invented 2.12 engine')
            builds = {'retail-bcus98110-01.00': hashlib.sha256(old.read_bytes()).hexdigest(),
                      'retail-bcus98110-02.12': hashlib.sha256(new.read_bytes()).hexdigest()}
            def proof(name, document):
                path = root / name
                path.write_text(json.dumps(document))
                return path
            with patch.dict(retail_terrain.BUILDS, builds, clear=True):
                for build, elf in (('retail-bcus98110-01.00', old), ('retail-bcus98110-02.12', new)):
                    terrain = proof('terrain.json', dict(schema='mag_retail_terrain_identity_v1', map='invented_map', build=build,
                                                        source_elf_sha256=builds[build], world_transform=identity))
                    self.assertEqual(retail_terrain.native_proof(terrain, elf, map_name='invented_map')['build'], build)
                    other = new if elf == old else old
                    with self.assertRaises(ValueError):
                        retail_terrain.native_proof(terrain, other, map_name='invented_map')
                placement = dict(schema='mag_retail_compiled_placement_v1', source_elf_sha256=builds['retail-bcus98110-01.00'],
                                 functions=[{}], call_chain=[{}])
                self.assertTrue(retail_placement.verify_placement(proof('placement.json', placement), old))  # v1 proofs carry no build
                with self.assertRaises(ValueError):
                    retail_placement.verify_placement(proof('placement.json', placement), new)
                placement.update(build='retail-bcus98110-02.12', source_elf_sha256=builds['retail-bcus98110-02.12'])
                self.assertTrue(retail_placement.verify_placement(proof('placement.json', placement), new))
                placement['build'] = 'retail-bcus98110-09.99'
                with self.assertRaises(ValueError):
                    retail_placement.verify_placement(proof('placement.json', placement), new)


if __name__ == '__main__':
    unittest.main()
