"""SYNTHETIC contracts for the 2.12 dynamic body projector (project-retail-dynamic-bodies.py).

Every input is invented here: a tiny engine image (test_native_matcher's builder), its witness
document, script and main archives with invented vehicles, ammo, Havok packfiles and resource
blocks. The 2.12 identities are repinned to them locally. No original bytes are used.
"""
import copy
import hashlib
import importlib.util
import json
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest
import zlib

ROOT = Path(__file__).resolve().parents[1]
TOOLS = ROOT / 'tools/extraction'
sys.path.insert(0, str(TOOLS))
sys.path.insert(0, str(ROOT / 'tests'))
import native_matcher as nm  # noqa: E402
import source_sets  # noqa: E402
import test_native_matcher as synthetic  # noqa: E402
from test_combat_source_sets import archive_bytes  # noqa: E402

TOOL = TOOLS / 'project-retail-dynamic-bodies.py'
spec = importlib.util.spec_from_file_location('synthetic_dynamic_bodies', TOOL)
bodies = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bodies)

MAGIC = bytes.fromhex('57e0e05710c0c010')
STORAGE, SHAPE = 'hkpStorageExtendedMeshShapeMeshSubpartStorage', 'hkpStorageExtendedMeshShape'


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def f32(value):
    return struct.unpack('>f', struct.pack('>f', value))[0]


def packfile(points):
    """An invented Havok 6.5 BE32 packfile: one stored mesh (a triangle fan) in one shape."""
    names = bytearray()
    offsets = {}
    for name in (STORAGE, SHAPE):
        offsets[name] = len(names)
        names += name.encode() + b'\0'
    data = bytearray(0x400 + 16 * len(points) + 8 * len(points))
    storage, shape, subpart, pointers, vertices = 0x0, 0x40, 0x140, 0x1a0, 0x200
    indices = vertices + 16 * len(points)
    triangles = [(0, i, i + 1) for i in range(1, len(points) - 1)]
    struct.pack_into('>I', data, storage + 12, len(points))
    struct.pack_into('>I', data, storage + 36, 4 * len(triangles))
    for i, point in enumerate(points):
        struct.pack_into('>4f', data, vertices + 16 * i, *point, 0.0)
    for i, row in enumerate(triangles):
        struct.pack_into('>4H', data, indices + 8 * i, *row, 0)
    struct.pack_into('>4f', data, shape + 0x80, 1, 1, 1, 1)
    struct.pack_into('>I', data, shape + 0xb8, 1)
    struct.pack_into('>I', data, shape + 0xe4, 1)
    struct.pack_into('>I', data, subpart + 0x14, len(triangles))
    struct.pack_into('>I', data, subpart + 0x1c, 16)
    struct.pack_into('>I', data, subpart + 0x20, len(points))
    struct.pack_into('>I', data, subpart + 0x44, 8)
    local = [(storage + 8, vertices), (storage + 32, indices), (shape + 0xb4, subpart), (shape + 0xe0, pointers)]
    glob = [(pointers, 2, storage)]
    virtual = [(storage, 0, offsets[STORAGE]), (shape, 0, offsets[SHAPE])]
    fixups = b''.join(struct.pack('>2I', *row) for row in local)
    fixups += b''.join(struct.pack('>3I', *row) for row in glob)
    fixups += b''.join(struct.pack('>3I', *row) for row in virtual)
    header = bytearray(64 + 48 * 3)
    header[:8] = MAGIC
    struct.pack_into('>I', header, 12, 6)
    header[16:20] = bytes([4, 0, 1, 1])
    struct.pack_into('>I', header, 20, 3)
    header[40:55] = b'Havok-6.5.0-r1\0'
    at = len(header)
    sections = [('__classnames__', bytes(names), 0, 0, 0), ('__types__', b'', 0, 0, 0),
                ('__data__', bytes(data), 8 * len(local), 12 * len(glob), 12 * len(virtual))]
    body = bytearray()
    for i, (tag, blob, n_local, n_glob, n_virtual) in enumerate(sections):
        local_end = len(blob)
        glob_start = local_end + n_local
        virtual_start = glob_start + n_glob
        end = virtual_start + n_virtual
        row = 64 + 48 * i
        header[row:row + len(tag)] = tag.encode()
        struct.pack_into('>7I', header, row + 20, at + len(body), local_end, glob_start, virtual_start, end, end, end)
        body += blob + (fixups if i == 2 else b'')
    return bytes(header + body)


def zrb(records):
    """An invented version-6 resource block of physics records: [(name_token, [(tag, pack)])]."""
    count = len(records)
    base = 50 + 8
    heads, main, cursor = [], bytearray(), base
    for name, packs in records:
        n = len(packs)
        end = cursor + 52 + 16 * n
        words = [6, 0x600df00d, end - base, 12, len(main), 0, 0, 0, 0x2a8bdf5a, name, 0, 0, n]
        words += [len(pack) for _, pack in packs] + [0] * n + [0] * n + [tag for tag, _ in packs]
        heads.append(struct.pack(f'>{len(words)}I', *words))
        for _, pack in packs:
            main += pack
        cursor = end
    main_offset = cursor
    total = main_offset + len(main)
    header = struct.pack('>12I', 6, 50, 0, main_offset, len(main), total, 0, total, 0, total, 0, 1)
    return header + b'\0\0' + struct.pack('>II', 0x2a8bdf5a, count) + b''.join(heads) + bytes(main)


def token(path):
    return zlib.crc32(path.lower().encode())


SHAPES = {'apc': [(0, 0, 0), (1, 0, 0), (0, 1, 0), (0, 0, 1), (1.1, 1.3, .7)],
          'escort': [(0, 0, 0), (2, 0, 0), (0, 2, 0), (0, 0, 2)],
          'truck': [(0, 0, 0), (1.5, 0, 0), (0, 1.5, 0), (0, 0, 1.5), (.3, .3, .3)]}
FACTION_KEYS = ('Faction_Green', 'Faction_Red', 'Faction_Black')


class Fixture:
    def __init__(self):
        lines, members, physics = [], {}, []
        index = 0
        for type_name in ('APC', 'Truck', 'Helo', 'Escort', 'Scout'):
            factions = []
            for key in FACTION_KEYS:
                stem = f'{type_name.lower()}_{key[8:].lower()}'
                klass = 'VehicleClass_Helo' if type_name == 'Helo' else 'VehicleClass_Wheeled'
                factions.append(f'{key} = {{ Vehicle_Data = {{ VehicleData0 = {{ VehicleData = {{ '
                                f'Class = "{klass}", PropertiesFileName = "{stem}.zpr", '
                                f'PhysicsFileName = "ART/{stem}/{stem}.hsx", ModifierLevel = "0" }} }} }} }}')
                if type_name in ('Helo', 'Scout'):
                    continue
                hulk = f'{type_name.lower()}_hulk' if key == 'Faction_Red' else f'{stem}_wreck'
                members[f'/run/mag/ps3/scripts/vehicle/{stem}.zpr'] = (
                    f'GroundVehicleProperties = {{ WheelPhantomRadiusDimensions = "1.25 0.5 3.1", '
                    f'WheelPhantomOffset = "0 -0.9 0.15", DamageProperties = {{ '
                    f'DestroyedHulk = "ART/hulks/{hulk}/{hulk}.dae", '
                    f'DestroyedHulkPhysicsModel = "ART/hulks/{hulk}/{hulk}.hsx" }} }}').encode()
                points = SHAPES[type_name.lower()]
                physics.append((f'ART/{stem}/{stem}.hsx', [(31, packfile([(9, 9, 9)] * 4)), (9, packfile(points))]
                                if type_name == 'Escort' else [(9, packfile(points))]))
                physics.append((f'ART/hulks/{hulk}/{hulk}.hsx', [(0, packfile([(p[0], p[1], -p[2]) for p in points]))]))
            lines.append(f'VehicleTypeData{index} = {{ VehicleTypeData = {{ Type = "{type_name}", {", ".join(factions)} }} }}')
            index += 1
        members[bodies.REGISTRY] = ('VehicleTable = { Vehicle_Types = { ' + ', '.join(lines) + ' } }').encode()
        ammo = [('mine_box', 'kWepPersistanceMines', 'kWepProjCollisionShapeBox', '0.01', '0.15 0.05 0.04'),
                ('mine_ball', 'kWepPersistanceMinesRemote', 'kWepProjCollisionShapeSphere', '0.02', '0 0 0'),
                ('grenade', 'kWepPersistanceGrenadeSmoke', 'kWepProjCollisionShapeCapsule', '0.1', '0 0 0'),
                ('mine_shock', 'kWepPersistanceMines', 'kWepProjCollisionShapeBox', '0.01', '0.15 0.05 0.04')]
        entries = [f'ProjectileAmmoData{i} = {{ ProjectileAmmoData = {{ id = "{name}", m_eAmmoPersistance = "{kind}", '
                   f'collisionType = "{shape}", radius = {radius}, boxExtents = "{box}", explosion_strategy = '
                   f'"{"kWepExplosionStrategyShock" if name == "mine_shock" else "kWepExplosionStrategyDebris"}" }} }}'
                   for i, (name, kind, shape, radius, box) in enumerate(ammo)]
        members[bodies.AMMO] = ('ProjectileAmmoDataTable = { ProjectileAmmoDataList = { ' + ', '.join(entries)
                                + ' } }').encode()
        self.members = members
        self.physics = physics
        self.game = archive_bytes(members)
        self.main = self.main_archive(physics)
        self.engine, self.witnesses = engine()

    @staticmethod
    def main_archive(physics, extra=None):
        half = len(physics) // 2
        blocks = {'/run/mag/ps3/global_resources/vehicles_a.zrb': zrb([(token(p), packs) for p, packs in physics[:half]]),
                  '/run/mag/ps3/global_resources/vehicles_b.zrb': zrb([(token(p), packs) for p, packs in physics[half:]]),
                  '/run/mag/ps3/global_resources/readme.txt': b'not a block'}
        blocks.update(extra or {})
        return archive_bytes(blocks)

    def write(self, root, witnesses=None, main=None):
        for name, raw in (('engine', self.engine), ('game', self.game), ('main', main or self.main),
                          ('witnesses.json', json.dumps(witnesses or self.witnesses).encode())):
            (root / name).write_bytes(raw)
        return [root / name for name in ('engine', 'witnesses.json', 'game', 'main')]


def ori(register, value):
    return (24 << 26) | register << 21 | register << 16 | (value & 0xffff)


def engine(**overrides):
    """An invented engine whose witness places hold the body constants, and its witnesses."""
    toc = synthetic.DATA + 0x8000
    values = {'top': 1.5, 'bottom': 0.5, 'radius': 0.375, 'margin': 0.0625, 'layer': 21, 'respawn': 21,
              'dead': 6, 'chassis': 22, 'wheel': 22, 'args': (0, 1, 1), 'hulk': 27, 'mine': 23,
              'truck': 0xcdccf30a, 'alias': 0xed07900a, **overrides}
    pointer = synthetic.DATA + 0x200
    cells = {toc - 0x7ff0: struct.pack('>f', values['top']), toc - 0x7fec: struct.pack('>f', values['bottom']),
             toc - 0x7fe8: struct.pack('>I', pointer), pointer: struct.pack('>f', values['radius']),
             toc - 0x7fe4: struct.pack('>f', values['margin'])}
    words = [synthetic.stdu(0x80), synthetic.lfs(0, -0x7ff0), synthetic.lfs(13, -0x7fec),
             synthetic.lwz(11, -0x7fe8), synthetic.li(0, 64), synthetic.lfs(1, 0, base=11),
             ori(0, values['layer']), ori(9, values['respawn']), ori(0, values['dead']), ori(0, values['chassis']),
             synthetic.li(5, values['wheel']), *[synthetic.li(6 + i, v) for i, v in enumerate(values['args'])],
             synthetic.lfs(1, -0x7fe4), ori(11, values['hulk']), synthetic.li(0, values['mine']),
             ori(0, values['truck'] >> 16), ori(0, values['truck'] & 0xffff),
             ori(4, values['alias'] >> 16), ori(4, values['alias'] & 0xffff), synthetic.BLR]
    raw = synthetic.elf([(0x10100, words), (0x10200, [synthetic.stdu(0x20), synthetic.li(3, 1), synthetic.BLR])],
                        cells, toc)
    image = nm.Image(raw)
    at = {index: 0x10100 + 4 * index for index in range(len(words))}

    def place(index, target=None):
        row = {'v212_instruction': f'{at[index]:08x}'}
        if target is not None:
            row['v212_address'] = f'{target:08x}'
        return row

    def code(start):
        bounds = image.function(start)
        words_ = image.words(*bounds)
        return {'start': f'{bounds[0]:08x}', 'end_exclusive': f'{bounds[1]:08x}', 'sha256': sha(image.read(
            bounds[0], bounds[1] - bounds[0])), 'masked_sha256': sha(b''.join(
                struct.pack('>I', nm.mask_relocations(w)) for w in words_))}

    rows = {
        'bodies_character': {'capsule_top_y': (f32(values['top']), place(1, toc - 0x7ff0)),
                             'capsule_bottom_y': (f32(values['bottom']), place(2, toc - 0x7fec)),
                             'capsule_radius': (f32(values['radius']), place(5, pointer)),
                             'layer': (values['layer'], place(6)), 'respawn_layer': (values['respawn'], place(7)),
                             'dead_layer': (values['dead'], place(8)), 'initialize_code': (code(0x10100), {})},
        'bodies_ground': {'chassis_layer': (values['chassis'], place(9)), 'wheel_layer': (values['wheel'], place(10)),
                          'chassis_convex_arg0': (values['args'][0], place(11)),
                          'chassis_convex_arg1': (values['args'][1], place(12)),
                          'chassis_convex_arg2': (values['args'][2], place(13)),
                          'wheel_radius': (f32(values['margin']), place(14, toc - 0x7fe4)),
                          'hull_radius': (f32(values['margin']), place(14, toc - 0x7fe4)),
                          'wheel_box_code': (code(0x10200), {})},
        'bodies_hulk': {'layer': (values['hulk'], place(15))},
        'bodies_mine': {'layer_character': (values['mine'], place(16)), 'layer_vehicle': (values['mine'], place(16)),
                        'spawn_character_code': (code(0x10100), {}), 'spawn_vehicle_code': (code(0x10200), {})},
        'bodies_vehicle_alias': {'truck_token_high': (values['truck'] >> 16, place(17)),
                                 'truck_token_low': (values['truck'] & 0xffff, place(18)),
                                 'alias_token_high': (values['alias'] >> 16, place(19)),
                                 'alias_token_low': (values['alias'] & 0xffff, place(20)),
                                 'resolve_code': (code(0x10200), {})},
    }
    sections = {name: {'status': 'complete', 'unmapped': [], 'changed_from_v1': [],
                       'values': {field: value for field, (value, _) in fields.items()},
                       'places': {field: where for field, (_, where) in fields.items()}}
                for name, fields in rows.items()}
    return raw, {'format': 'mag_retail_native_witnesses', 'schema_version': 1, 'application_id': 20231,
                 'retail_elf_sha256': sha(raw), 'sections': sections}


class DynamicBodiesTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.fixture = Fixture()

    def setUp(self):
        self.saved = copy.deepcopy(source_sets.SOURCE_SETS)
        roles = source_sets.SOURCE_SETS[source_sets.V212]['roles']
        for role, raw in (('engine', self.fixture.engine), ('game_archive', self.fixture.game),
                          ('main_archive', self.fixture.main)):
            roles[role]['sha256'] = sha(raw)
        self.directory = tempfile.TemporaryDirectory()
        self.root = Path(self.directory.name)

    def tearDown(self):
        source_sets.SOURCE_SETS.clear()
        source_sets.SOURCE_SETS.update(self.saved)
        self.directory.cleanup()

    def produce(self, **kwargs):
        raw, sources = bodies.produce(*self.fixture.write(self.root, **kwargs))
        return json.loads(raw), json.loads(sources), raw, sources

    def test_projects_every_body_template_binding_and_source(self):
        document, sources, raw, sources_raw = self.produce()
        self.assertEqual((document['format'], document['schema_version']), ('mag_dynamic_bodies', 1))
        self.assertEqual(document['source'], {'native_binding_sha256': sha(json.dumps(self.fixture.witnesses).encode()),
                                              'shape_data_sha256': sha(sources_raw)})
        ids = [t['id'] for t in document['templates']]
        operational = [f'{kind}_{faction}' for kind in ('apc', 'escort', 'truck') for faction in ('green', 'red', 'black')]
        hulks = []
        for kind in ('apc', 'escort', 'truck'):
            hulks += [f'{kind}_green_wreck', f'{kind}_hulk', f'{kind}_black_wreck']
        self.assertEqual(ids, ['character', *operational, 'mine_box', 'mine_ball', *hulks])
        templates = {t['id']: t for t in document['templates']}
        capsule = templates['character']['roots'][0]
        self.assertEqual((capsule['layer'], capsule['dead_layer'], capsule['rotation']), (21, 6, 'identity'))
        self.assertEqual(capsule['shape'], {'kind': 'capsule', 'a': [0, 1.5, 0], 'b': [0, 0.5, 0], 'radius': 0.375})
        chassis, wheel = templates['escort_red']['roots']
        self.assertEqual(chassis['shape']['vertices'], [[f32(v) for v in p] for p in SHAPES['escort']])
        self.assertEqual((chassis['layer'], chassis['shape']['radius'], chassis['rotation']), (22, 0.0625, 'entity'))
        self.assertEqual(wheel['shape'], {'kind': 'box', 'half_extents': [1.25, 0.5, f32(3.1)], 'radius': 0.0625})
        self.assertEqual(wheel['translation'], [0, f32(-0.9), f32(0.15)])
        self.assertEqual(templates['truck_hulk']['roots'][0]['layer'], 27)
        self.assertEqual(templates['truck_hulk']['roots'][0]['shape']['vertices'][1], [1.5, 0, 0])
        self.assertEqual(templates['mine_box']['roots'][0]['shape'],
                         {'kind': 'box', 'half_extents': [f32(.15), f32(.05), f32(.04)], 'radius': f32(.01)})
        self.assertEqual(templates['mine_ball']['roots'][0]['shape'], {'kind': 'sphere', 'radius': f32(.02)})
        self.assertEqual({t['roots'][0]['layer'] for t in document['templates'] if t['kind'] == 'mine'}, {23})
        bindings = document['runtime_bindings']
        self.assertEqual(bindings['character_template'], 'character')
        pairs = [(b['vehicle_type_token'], b['faction'], b['template']) for b in bindings['vehicles']]
        hulks_by_template = {row['template']: row['hulk_template'] for row in sources['vehicles']}
        self.assertTrue(all(b['hulk_template'] == hulks_by_template[b['template']] for b in bindings['vehicles']))
        self.assertEqual([b['hulk_template'] for b in bindings['vehicles']][6:8], ['truck_green_wreck'] * 2)
        # EMP mines (EMP shock explosion) are out of scope: no body, listed as excluded.
        self.assertNotIn('mine_shock', ids)
        self.assertEqual(sources['excluded_mines'],
                         [{'entry': 'ProjectileAmmoData3', 'id': 'mine_shock', 'reason': 'EMP (out of scope)'}])
        self.assertEqual(pairs[:3], [(token('apc'), 0, 'apc_green'), (token('apc'), 2, 'apc_red'),
                                     (token('apc'), 1, 'apc_black')])
        self.assertEqual(pairs[6:8], [(token('truck'), 0, 'truck_green'), (0xed07900a, 0, 'truck_green')])
        self.assertEqual(len(pairs), 12)
        self.assertEqual(sources['vehicle_type_alias'], {'input': 'ed07900a', 'output': 'cdccf30a'})
        self.assertEqual(sources['unprojected_wheeled_types'], ['Scout'])
        self.assertEqual(sources['unreadable_main_archive_members'], [])
        escort = next(row for row in sources['vehicles'] if row['template'] == 'escort_red')
        self.assertEqual((escort['vehicle_type'], escort['faction'], escort['faction_index']), ('escort', 'SVER', 2))
        self.assertEqual((escort['physics']['chassis']['collision_tag'], escort['physics']['chassis']['pack_count']), (9, 2))
        self.assertEqual(sources['sources']['main_archive']['sha256'], sha(self.fixture.main))
        self.assertNotIn('v1', json.dumps(sources['sources']))
        again = bodies.produce(*self.fixture.write(self.root))
        self.assertEqual(again, (raw, sources_raw))

    def test_cli_writes_once_checks_and_refuses_other_builds(self):
        paths = self.fixture.write(self.root)
        # The CLI process has the real pins; check the v1.0 refusal and argument errors there.
        result = subprocess.run([sys.executable, '-B', str(TOOL), '--source-set', 'retail-v1.0', '--elf', str(paths[0]),
                                 '--native-witnesses', str(paths[1]), '--game-archive', str(paths[2]),
                                 '--main-archive', str(paths[3]), '--output', str(self.root / 'out.json'),
                                 '--sources-output', str(self.root / 'sources.json')], capture_output=True, text=True)
        self.assertEqual(result.returncode, 1)
        self.assertIn('there is no retail-v1.0 projector', result.stderr)
        result = subprocess.run([sys.executable, '-B', str(TOOL), '--source-set', 'retail-v2.12', '--elf', str(paths[0]),
                                 '--native-witnesses', str(paths[1]), '--game-archive', str(paths[2]),
                                 '--main-archive', str(paths[3]), '--output', str(self.root / 'out.json'),
                                 '--sources-output', str(self.root / 'sources.json')], capture_output=True, text=True)
        self.assertEqual(result.returncode, 1)
        self.assertIn('engine: input is not the retail-v2.12 source', result.stderr)

    def test_refuses_crossed_inputs_and_names_their_build(self):
        roles = source_sets.SOURCE_SETS[source_sets.V212]['roles']
        roles['main_archive']['sha256'] = 'a' * 64
        roles['disc_main_archive']['sha256'] = sha(self.fixture.main)
        with self.assertRaisesRegex(ValueError, 'disc main archive'):
            self.produce()
        roles['main_archive']['sha256'] = sha(self.fixture.main)
        source_sets.SOURCE_SETS[source_sets.V1]['roles']['game_archive']['sha256'] = sha(self.fixture.game)
        roles['game_archive']['sha256'] = 'b' * 64
        with self.assertRaisesRegex(ValueError, r'game_archive: input is not the retail-v2.12 source \(it is the retail-v1.0'):
            self.produce()

    def test_engine_values_are_reread_and_gaps_or_changes_refused(self):
        witnesses = copy.deepcopy(self.fixture.witnesses)
        witnesses['sections']['bodies_hulk']['values']['layer'] = 26
        with self.assertRaisesRegex(ValueError, 'disagrees with the 2.12 engine: bodies_hulk.layer'):
            self.produce(witnesses=witnesses)
        witnesses = copy.deepcopy(self.fixture.witnesses)
        witnesses['sections']['bodies_mine'].update(status='incomplete', unmapped=['layer_vehicle'])
        with self.assertRaisesRegex(ValueError, 'No confident 2.12 counterpart for bodies_mine: layer_vehicle'):
            self.produce(witnesses=witnesses)
        witnesses = copy.deepcopy(self.fixture.witnesses)
        witnesses['sections']['bodies_character']['values']['initialize_code']['masked_sha256'] = '0' * 64
        with self.assertRaisesRegex(ValueError, 'function code differs'):
            self.produce(witnesses=witnesses)
        for override, message in ((dict(args=(0, 0, 1)), 'no longer selects convex-hull'),
                                  (dict(respawn=20), 'does not restore the live layer'),
                                  (dict(wheel=24), 'wheel and chassis layers differ'),
                                  (dict(truck=0x12345678), 'not the registry Truck'),
                                  (dict(alias=token('apc')), 'alias is a registry token'),
                                  (dict(hulk=40), 'layer out of range')):
            raw, witnesses = engine(**override)
            source_sets.SOURCE_SETS[source_sets.V212]['roles']['engine']['sha256'] = sha(raw)
            self.fixture.engine, saved = raw, self.fixture.engine
            try:
                with self.subTest(override=override), self.assertRaisesRegex(ValueError, message):
                    self.produce(witnesses=witnesses)
            finally:
                self.fixture.engine = saved
                source_sets.SOURCE_SETS[source_sets.V212]['roles']['engine']['sha256'] = sha(saved)

    def test_physics_packs_are_selected_strictly(self):
        physics = list(self.fixture.physics)
        cases = []
        moved = [(p, [(31, packs[-1][1])]) if i == 0 else (p, packs) for i, (p, packs) in enumerate(physics)]
        cases.append((moved, 'expected one collision tag 0/9 pack'))
        doubled = [(p, packs + [(0, packs[-1][1])]) if i == 0 else (p, packs) for i, (p, packs) in enumerate(physics)]
        cases.append((doubled, 'expected one collision tag 0/9 pack'))
        cases.append((physics[1:], 'is not in the main archive'))
        small = [(p, [(9, packfile([(0, 0, 0), (1, 0, 0), (0, 1, 0)]))]) if i == 0 else (p, packs)
                 for i, (p, packs) in enumerate(physics)]
        cases.append((small, 'hull point count out of range'))
        for rows, message in cases:
            main = Fixture.main_archive(rows)
            source_sets.SOURCE_SETS[source_sets.V212]['roles']['main_archive']['sha256'] = sha(main)
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                self.produce(main=main)
        copy_block = zrb([(token(physics[0][0]), [(9, packfile(SHAPES['escort']))])])
        main = Fixture.main_archive(physics, {'/run/mag/ps3/global_resources/vehicles_c.zrb': copy_block})
        source_sets.SOURCE_SETS[source_sets.V212]['roles']['main_archive']['sha256'] = sha(main)
        with self.assertRaisesRegex(ValueError, 'copies of .* differ'):
            self.produce(main=main)
        same_block = zrb([(token(physics[0][0]), physics[0][1])])
        main = Fixture.main_archive(physics, {'/run/mag/ps3/global_resources/vehicles_c.zrb': same_block})
        source_sets.SOURCE_SETS[source_sets.V212]['roles']['main_archive']['sha256'] = sha(main)
        _, sources, _, _ = self.produce(main=main)
        self.assertEqual([row['archive_member'] for row in sources['vehicles'][0]['physics']['chassis']['copies']],
                         ['/run/mag/ps3/global_resources/vehicles_a.zrb', '/run/mag/ps3/global_resources/vehicles_c.zrb'])


if __name__ == '__main__':
    unittest.main()
