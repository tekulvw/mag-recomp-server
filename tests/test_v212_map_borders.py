"""SYNTHETIC map border projection: every level, token and outline here is invented."""
import io
import json
from pathlib import Path
import runpy
import struct
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
TOOLS = ROOT / 'tools/extraction'
sys.path.insert(0, str(TOOLS))
import source_sets  # noqa: E402
from test_domination_helo_v212_projection import Level, field  # noqa: E402

BORDERS = runpy.run_path(str(TOOLS / 'project-retail-v212-map-borders.py'))
MAP = 'mag_canal_final'
SQUARE = [(100.0, 100.0), (300.0, 100.0), (300.0, 300.0), (100.0, 300.0)]


def level(names=(0x71, 0x72, 0), outlines=None, records=1, drop_field=None):
    """An invented level: the game info record, then a path table with the outlines."""
    clv = Level()
    clv.tokens['GameInfoObjectProperties'] = 0x51000003
    fields = [field('AttackerBoundary', 'util::Token', struct.pack('>I', names[0])),
              field('DefenderBoundary', 'util::Token', struct.pack('>I', names[1])),
              field('ThirdTeamBoundary', 'util::Token', struct.pack('>I', names[2]))]
    if drop_field is not None:
        del fields[drop_field]
    for _ in range(records):
        clv.record('GameInfoObjectProperties', 0x52000001, 0x5f000000, fields)
    outlines = {0x71: SQUARE, 0x72: SQUARE, 0x73: SQUARE} if outlines is None else outlines
    clv.raw += struct.pack('>I', len(outlines))
    for token, points in outlines.items():
        count = len(points)
        parameters = [index / (count - 1) for index in range(count)]
        clv.raw += struct.pack('>IIf', token, count, 1.0) + struct.pack(f'>{count}f', *parameters)
        for (x, z), parameter in zip(points, parameters):
            clv.raw += struct.pack('>8f', x, 40.0, z, parameter, 0.0, 0.0, 0.0, -9999.9)
        clv.raw += struct.pack('>I', 0)
    return bytes(clv.raw + b'\0' * 8)


class MapBorderTests(unittest.TestCase):
    def test_projects_one_closed_flat_outline_per_team(self):
        # The defenders' path repeats a knot and closes on its first one.
        closed = SQUARE[:2] + SQUARE[1:] + SQUARE[:1]
        two = BORDERS['project_level'](MAP, level(outlines={0x72: closed, 0x70: SQUARE[:2], 0x71: SQUARE[:3]}))
        self.assertEqual([(row['team'], row['path_token'], row['outline_xz']) for row in two],
                         [(0, 0x71, [list(p) for p in SQUARE[:3]]), (1, 0x72, [list(p) for p in SQUARE])])
        three = BORDERS['project_level'](MAP, level(names=(0x71, 0x72, 0x73)))
        self.assertEqual([row['team'] for row in three], [0, 1, 2])

    def test_a_level_without_the_third_field_has_two_teams(self):
        self.assertEqual(len(BORDERS['project_level'](MAP, level(drop_field=2))), 2)

    def test_refuses_levels_without_clear_borders(self):
        flat = [(100.0, 100.0), (200.0, 100.0), (300.0, 100.0)]
        for kwargs, message in (({'names': (0x71, 0, 0)}, 'no border for'),
                                ({'names': (0x71, 0x79, 0)}, 'missing path'),
                                ({'drop_field': 0}, 'no AttackerBoundary'),
                                ({'records': 2}, 'Expected one GameInfoObjectProperties record'),
                                ({'records': 0}, 'Expected one GameInfoObjectProperties class'),
                                ({'outlines': {0x71: SQUARE, 0x72: SQUARE[:2]}}, 'fewer than three'),
                                ({'outlines': {0x71: SQUARE, 0x72: flat}}, 'no area'),
                                ({'outlines': {0x71: SQUARE, 0x72: SQUARE[:3] + [(-1.0, 5.0)]}}, 'world square')):
            with self.subTest(kwargs=kwargs), self.assertRaisesRegex(ValueError, message):
                BORDERS['project_level'](MAP, level(**kwargs))

    def test_requires_the_2_12_source_set_and_its_pinned_level(self):
        with self.assertRaisesRegex(ValueError, 'retail-v2.12 only'):
            BORDERS['project'](source_sets.V1, MAP, b'')
        with self.assertRaisesRegex(ValueError, f'level:{MAP}'):
            BORDERS['project'](source_sets.V212, MAP, b'invented level')

    def test_writes_once_and_checks(self):
        main = BORDERS['main']
        fake = {'format': 'mag_map_borders', 'map_name': MAP}
        with tempfile.TemporaryDirectory() as directory, \
                patch.dict(main.__globals__, {'project': lambda source_set, name, raw: fake}):
            archive = Path(directory) / 'level.psarc'
            archive.write_bytes(b'invented')
            command = ['tool', '--source-set', source_sets.V212, '--level', f'{MAP}={archive}',
                       '--output-dir', directory]

            def run(*extra):
                with patch.object(sys, 'argv', command + list(extra)), redirect_stdout(io.StringIO()), \
                        redirect_stderr(io.StringIO()):
                    main()
            run()
            output = Path(directory) / f'{MAP}--borders.json'
            self.assertEqual(json.loads(output.read_text()), fake)
            run('--check')
            with self.assertRaises(SystemExit):
                run()  # never overwrites
            output.write_text('{}')
            with self.assertRaises(SystemExit):
                run('--check')


if __name__ == '__main__':
    unittest.main()
