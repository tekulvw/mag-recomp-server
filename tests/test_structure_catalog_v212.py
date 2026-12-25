"""SYNTHETIC contracts for the 2.12 structure catalogs (extract-structure-catalog.py, extract-retail-catalogs.py).

The engine is an invented ELF image, the archive, item catalog, Armory and witness document are invented
here, and the 2.12 source-set identities are repinned to these bytes locally. No original bytes are used.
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

ROOT = Path(__file__).resolve().parents[1]
TOOLS = ROOT / 'tools/extraction'
sys.path.insert(0, str(TOOLS))
sys.path.insert(0, str(ROOT / 'tests'))
import source_sets  # noqa: E402
import structure_rules  # noqa: E402
import native_matcher as nm  # noqa: E402
import test_native_matcher as synthetic  # noqa: E402
from test_combat_source_sets import archive_bytes  # noqa: E402

V212 = source_sets.V212
SCRIPTS = '/run/mag/ps3/'
# Invented engine constants: floor, light, heavy, critical, rebuild minimum.
CELLS = {'floor': (-0x7ff8, 2.0), 'light': (-0x7ff4, 81.0), 'heavy': (-0x7ff0, 52.0),
         'critical': (-0x7fec, 23.0), 'rebuild': (-0x7fe8, 21.0)}
FUNCTION = 0x10200


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def load(name):
    spec = importlib.util.spec_from_file_location('synthetic_' + name.replace('-', '_'), TOOLS / (name + '.py'))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def engine(values=None):
    """One invented function loading every invented constant once, in CELLS order."""
    values = dict({name: value for name, (_, value) in CELLS.items()}, **(values or {}))
    toc = synthetic.DATA + 0x8000
    words = [synthetic.stdu(0x40), synthetic.MFLR]
    words += [synthetic.lfs(1, displacement) for displacement, _ in CELLS.values()]
    words += [synthetic.BLR]
    cells = {toc + displacement: struct.pack('>f', values[name]) for name, (displacement, _) in CELLS.items()}
    return synthetic.elf([(FUNCTION, words)], cells, toc)


def witnesses(raw, overrides=None):
    """A complete `struct_health` section naming the invented places."""
    image = nm.Image(raw)
    at = {name: FUNCTION + 8 + 4 * index for index, name in enumerate(CELLS)}
    source = {'dead_below_health': 'floor', 'light_condition_percent': 'light',
              'heavy_condition_percent': 'heavy', 'critical_condition_percent': 'critical',
              'minimum_rebuilt_health_percent': 'rebuild'}
    for name in ('dead_below_health', 'light_condition_percent', 'heavy_condition_percent',
                 'critical_condition_percent'):
        source['refresh_' + name] = source[name]
    values, places = {}, {}
    for field, cell in source.items():
        address = at[cell]
        values[field] = image.scalar(image.toc_reference(address), 'f32')
        places[field] = {'v212_instruction': f'{address:08x}', 'v212_address': f'{image.toc_reference(address):08x}',
                         'confidence': 'high', 'method': 'function_equal'}
    start, end = image.function(FUNCTION)
    code = {'start': f'{start:08x}', 'end_exclusive': f'{end:08x}', 'masked_sha256': 'f' * 64,
            'sha256': sha(image.read(start, end - start))}
    for field in structure_rules.CODE_FIELDS:
        values[field] = code
        places[field] = {'v212_function': code['start'], 'confidence': 'high'}
    values.update(overrides or {})
    return json.dumps({'format': 'mag_retail_native_witnesses', 'schema_version': 1, 'application_id': 20231,
                       'source_set': V212, 'retail_elf_sha256': sha(raw),
                       'sections': {'struct_health': {'status': 'complete', 'values': values, 'places': places,
                                                      'unmapped': [], 'changed_from_v1': []}}}).encode()


def zpr(text):
    return text.encode()


DAMAGE = ('DamageProperties = { ArmorType = "2", MaxHitpoints = "175", RepairedHealthPct = "100", '
          'TimeToRepairInSeconds = "40", CanBeRepairedFromDestroyed = "true", DamageCriticalHealthLossRate = "3" }')


def vehicles(types=('DefensiveEmplacement', 'IFV_Spawn')):
    rows = []
    for index, kind in enumerate(types):
        variants = []
        for faction in ('Green', 'Black', 'Red'):
            variants.append(f'Faction_{faction} = {{ Vehicle_Data = {{ VehicleData0 = {{ VehicleData = {{ '
                            f'Class = "VehicleClass_DefensiveEmplacement", Name = "{kind}_{faction}", '
                            f'ModelFileName = "invented/{faction}.dae", PropertiesFileName = "{kind}_{faction}.zpr" '
                            f'}} }} }} }}')
        rows.append(f'VehicleTypeData{index} = {{ VehicleTypeData = {{ Type = "{kind}", ' + ', '.join(variants) + ' } }')
    rows.append('VehicleTypeData9 = { VehicleTypeData = { Type = "Helo", Faction_Green = { Vehicle_Data = { '
                'VehicleData0 = { VehicleData = { Class = "VehicleClass_Helo", Name = "h", ModelFileName = "h", '
                'PropertiesFileName = "helo.zpr" } } } } } }')
    return 'VehicleTable = { Vehicle_Types = { ' + ', '.join(rows) + ' } }'


def archive(types=('DefensiveEmplacement', 'IFV_Spawn'), skip=None):
    members = {
        'scripts/vehicles.zpr': vehicles(types),
        'scripts/vehicle_damagemodel.lua': 'ArmorTypeInfoList = { ArmorTypes = {} }',
        'scripts/vehicle_collision_info.lua': 'VehicleCollisionData = { CollisionBodyMapping = {} }',
        'scripts/active_items.lua': 'ActiveItemDataTable = { repairkit_repair_amount = "3", other = "1" }',
        'scripts/character_skills.zpr': 'MagCharacterSkillTable = { Skills = { MagCharacterSkill7 = { MagCharacterSkill = '
                                        '{ Default = { Modifier = "kCharModRepairAmount", ModifierValue = "0.5" } } } } }',
        'settings/mag_game_settings.lua': 'MAGGameRules = { FriendlyFireDamageMultiplier = "0.5" }',
        'settings/gameproperties.zpr': 'GameCreationPropertiesTable = {}',
    }
    for kind in types:
        for faction in ('Green', 'Black', 'Red'):
            members[f'scripts/vehicle/{kind}_{faction}.zpr'] = 'DefensiveEmplacementProperties = { ' + DAMAGE + ' }'
    members.pop(skip, None)
    return archive_bytes({SCRIPTS + name: zpr(text) for name, text in members.items()})


def items(game):
    return json.dumps({'schema_version': 2, 'application_id': 20231, 'build': {'source_archive_sha256': sha(game)},
                       'items': {'List0:2': {'name': 'repairkit', 'definition': {'group': 'active_items',
                                                                                  'name': 'repairkit'}}},
                       'definitions': {'active_items': {'repairkit': {'parameters': {
                           'activeitem_type': 'kActiveItemRepairkit', 'cooldown_time': .5}}},
                           'hitscan_ammo': {'invented': {'native_token_u32': 7, 'parameters': {'damage': {'vehicle': 3}}}},
                           'projectile_ammo': {}}}).encode()


def armory(engine_sha, wire=5):
    return json.dumps({'schema_version': 1, 'application_id': 20231, 'profile': 'retail-v2.12-bootstrap',
                       'engine_sha256': engine_sha,
                       'items': [{'authored_ref': 'List0:2', 'wire_id': wire}]}).encode()


class StructureCatalogV212Tests(unittest.TestCase):
    def setUp(self):
        self.saved = copy.deepcopy(source_sets.SOURCE_SETS)
        self.directory = tempfile.TemporaryDirectory()
        self.root = Path(self.directory.name)

    def tearDown(self):
        source_sets.SOURCE_SETS.clear()
        source_sets.SOURCE_SETS.update(self.saved)
        self.directory.cleanup()

    def pin(self, role, raw):
        source_sets.SOURCE_SETS[V212]['roles'][role]['sha256'] = sha(raw)

    def inputs(self, game=None, raw=None, witness=None, armory_raw=None):
        raw = raw or engine()
        game = game or archive()
        item_raw = items(game)
        for role, value in (('engine', raw), ('game_archive', game), ('items', item_raw)):
            self.pin(role, value)
        paths = {}
        for name, value in (('elf', raw), ('game', game), ('items', item_raw),
                            ('witnesses', witness or witnesses(raw)), ('armory', armory_raw or armory(sha(raw)))):
            paths[name] = self.root / name
            paths[name].write_bytes(value)
        return paths

    def test_native_rules_are_reread_from_the_2_12_engine(self):
        raw = engine()
        self.pin('engine', raw)
        rules = structure_rules.native_rules(raw, witnesses(raw))
        self.assertEqual(rules['health_condition_threshold_percent'], [81.0, 52.0, 23.0])
        self.assertEqual((rules['dead_below_health'], rules['minimum_rebuilt_health_percent']), (2.0, 21.0))
        self.assertEqual((rules['original_elf_sha256'], rules['source_set']), (sha(raw), V212))
        with self.assertRaisesRegex(ValueError, 'disagrees with the 2.12 engine: light_condition_percent'):
            structure_rules.native_rules(raw, witnesses(raw, {'light_condition_percent': 80.0}))
        incomplete = json.loads(witnesses(raw))
        incomplete['sections']['struct_health'].update(status='incomplete', unmapped=['heavy_condition_percent'])
        with self.assertRaisesRegex(ValueError, 'No confident 2.12 counterpart for struct_health'):
            structure_rules.native_rules(raw, json.dumps(incomplete).encode())
        with self.assertRaisesRegex(ValueError, 'engine: input is not the retail-v2.12 source'):
            structure_rules.native_rules(engine({'floor': 3.0}), witnesses(raw))

    def test_the_two_consumers_must_agree_and_thresholds_must_descend(self):
        raw = engine()
        self.pin('engine', raw)
        document = json.loads(witnesses(raw))
        section = document['sections']['struct_health']
        section['places']['refresh_heavy_condition_percent'] = section['places']['light_condition_percent']
        section['values']['refresh_heavy_condition_percent'] = 81.0
        with self.assertRaisesRegex(ValueError, 'two 2.12 consumers disagree on heavy_condition_percent'):
            structure_rules.native_rules(raw, json.dumps(document).encode())
        swapped = engine({'light': 52.0, 'heavy': 81.0})
        self.pin('engine', swapped)
        with self.assertRaisesRegex(ValueError, 'invalid 2.12 structure native rules'):
            structure_rules.native_rules(swapped, witnesses(swapped))

    def test_worker_catalog_projects_every_emplacement_row_and_the_armory_repair_id(self):
        tool = load('extract-structure-catalog')
        paths = self.inputs()
        catalog = json.loads(tool.render_v212(paths['game'], paths['items'], paths['armory'], paths['elf'],
                                              paths['witnesses']))
        self.assertEqual((catalog['schema_version'], catalog['application_id'], catalog['source_set']),
                         (1, 20231, V212))
        self.assertEqual(catalog['native_rules']['health_condition_threshold_percent'], [81.0, 52.0, 23.0])
        self.assertEqual([(row['vehicle_type'], row['faction']) for row in catalog['profiles']],
                         [('DefensiveEmplacement', 0), ('DefensiveEmplacement', 1), ('DefensiveEmplacement', 2),
                          ('IFV_Spawn', 0), ('IFV_Spawn', 1), ('IFV_Spawn', 2)])
        self.assertEqual(catalog['profiles'][3]['properties_source'], 'vehicle/IFV_Spawn_Green.zpr')
        self.assertEqual((catalog['repair']['item_id'], catalog['repair']['authored_item_ref']), (5, 'List0:2'))
        self.assertEqual(list(catalog['repair']['skill_modifiers']), ['MagCharacterSkill7'])
        self.assertNotIn('skipped_emplacement_types', catalog)
        self.assertIn('settings/mag_game_settings.lua', catalog['resources'])
        self.assertNotIn('helo.zpr', json.dumps(catalog['source_sha256']))
        self.assertEqual(catalog['armory_sha256'], sha(paths['armory'].read_bytes()))

    def test_unknown_or_unresolved_emplacements_stop_the_run(self):
        tool = load('extract-structure-catalog')
        paths = self.inputs(game=archive(types=('DefensiveEmplacement', 'DefensiveEmplacementNoTurret')))
        with self.assertRaisesRegex(ValueError, 'unsupported 2.12 emplacement type DefensiveEmplacementNoTurret'):
            tool.render_v212(paths['game'], paths['items'], paths['armory'], paths['elf'], paths['witnesses'])
        paths = self.inputs(game=archive(skip='scripts/vehicle/IFV_Spawn_Red.zpr'))
        with self.assertRaisesRegex(ValueError, 'missing or ambiguous 2.12 member'):
            tool.render_v212(paths['game'], paths['items'], paths['armory'], paths['elf'], paths['witnesses'])

    def test_crossed_inputs_name_their_build(self):
        tool = load('extract-structure-catalog')
        paths = self.inputs()
        v1_armory = json.loads(armory('0' * 64))
        paths['armory'].write_bytes(json.dumps(v1_armory).encode())
        with self.assertRaisesRegex(ValueError, 'armory is not the 2.12 Armory'):
            tool.render_v212(paths['game'], paths['items'], paths['armory'], paths['elf'], paths['witnesses'])
        paths['armory'].write_bytes(armory(sha(paths['elf'].read_bytes())))
        source_sets.SOURCE_SETS[V212]['roles']['game_archive']['sha256'] = '1' * 64
        with self.assertRaisesRegex(ValueError, 'game_archive: input is not the retail-v2.12 source'):
            tool.render_v212(paths['game'], paths['items'], paths['armory'], paths['elf'], paths['witnesses'])

    def test_combined_catalog_writes_2_12_structures(self):
        tool = load('extract-retail-catalogs')
        paths = self.inputs()
        result = tool.render(paths['game'], paths['items'], self.root / 'skills', self.root / 'structures', None,
                             V212, paths['elf'], paths['witnesses'])
        structures = json.loads(result[self.root / 'structures'])
        self.assertEqual((structures['schema_version'], structures['source_set']), (2, V212))
        self.assertEqual(structures['native_rules']['minimum_rebuilt_health_percent'], 21.0)
        self.assertEqual(structures['profiles'][0]['properties_source'],
                         'scripts/vehicle/DefensiveEmplacement_Green.zpr')
        self.assertEqual(structures['repair']['authored_item_refs'], ['List0:2'])

    def test_cli_refuses_v1_inputs_for_2_12(self):
        def run(tool, arguments):
            return subprocess.run([sys.executable, '-B', str(TOOLS / tool), *arguments], capture_output=True, text=True)
        result = run('extract-structure-catalog.py', ['--source-set', V212, '--game-archive', 'A', '--items', 'I',
                                                      '--native-rules', 'R', '--output', 'O'])
        self.assertEqual(result.returncode, 2)
        self.assertIn('retail-v2.12 requires --game-archive, --armory, --elf and --native-witnesses', result.stderr)
        result = run('extract-structure-catalog.py', ['--source-set', V212, '--game-archive', 'A', '--items', 'I',
                                                      '--armory', 'Y', '--elf', 'E', '--native-witnesses', 'W',
                                                      '--native-rules', 'R', '--output', 'O'])
        self.assertIn('takes no --native-rules or --retail-item-bindings', result.stderr)
        result = run('extract-structure-catalog.py', ['--source-set', 'retail-v1.0', '--assets', 'A', '--items', 'I',
                                                      '--output', 'O'])
        self.assertIn('retail-v1.0 requires --native-rules', result.stderr)
        result = run('extract-retail-catalogs.py', ['--source-set', V212, '--game-archive', 'A', '--items', 'I',
                                                    '--skills-output', 'O', '--structures-output', 'P'])
        self.assertIn('need --structures-output, --elf and --native-witnesses together', result.stderr)


if __name__ == '__main__':
    unittest.main()
