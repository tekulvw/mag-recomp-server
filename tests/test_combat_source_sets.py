"""SYNTHETIC contracts for the retail 2.12 combat projection path.

Every catalog, Armory, witness document, script archive and vehicle file is invented here; the
2.12 source-set identities are repinned to these bytes locally. No original resources are used.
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
import source_sets  # noqa: E402

V1, V212 = source_sets.V1, source_sets.V212
ENGINE = 'e' * 64
SCRIPTS = '/run/mag/ps3/scripts/'
DAMAGE = {key: 13. for key in ('character', 'characterAPierce', 'characterARedux', 'vehicle', 'vehicleAPierce',
                               'vehicleARedux', 'objective', 'objectiveAPierce', 'objectiveARedux', 'mine')}
FACTIONS = (('Green', 'Valor'), ('Black', 'Raven'), ('Red', 'SVER'))


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def encode(value):
    return json.dumps(value, allow_nan=False).encode()


def load(name):
    spec = importlib.util.spec_from_file_location('synthetic_' + name.replace('-', '_'), TOOLS / (name + '.py'))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def archive_bytes(members):
    """An uncompressed PSARC 1.3 with a name table and one block per member."""
    payloads = [('\n'.join(members) + '\n').encode(), *members.values()]
    count, block = len(payloads), 65536
    toc = 32 + 30 * count + 2 * count
    raw = bytearray(struct.pack('>4sI4sIIIII', b'PSAR', 0x10003, b'zlib', toc, 30, count, block, 0))
    offset = toc
    for index, value in enumerate(payloads):
        assert 0 < len(value) < block
        raw.extend(bytes(16) + struct.pack('>I', index) + len(value).to_bytes(5, 'big') + offset.to_bytes(5, 'big'))
        offset += len(value)
    raw.extend(b''.join(len(value).to_bytes(2, 'big') for value in payloads))
    raw.extend(b''.join(payloads))
    return bytes(raw)


def weapon(category, ammo, **extra):
    return {'category': category, 'ammo_name': ammo, 'effective_range': 8., 'max_range': 16.,
            'magazine_capacity': 17, 'initial_magazine_count': 3, 'initial_fire_mode': 'kAuto',
            'infinite_ammo': False, 'fire_mode': {'refire_time': .25, 'reload_time': 2.}, **extra}


class Fixture:
    """One invented 2.12 source set: catalog, Armory, witnesses and script archive."""

    def __init__(self):
        self.items, self.weapons, self.armory_items = {}, {}, []
        self.kits = {}
        members = {}
        projectile = {'damage': DAMAGE, 'full_damage_radius': 9., 'half_damage_radius': 4., 'detonation_timer': 3.,
                      'm_fLifetimeMax': 6., 'detonation_strategy': 'kWepDetonationStrategyTimer',
                      'explosion_strategy': 'kWepExplosionStrategyDebris', 'MaterialPenetration': 2.75,
                      **{key: 2. for key in load('project-retail-combat').PHYSICS_FIELDS}}
        smoke = dict(projectile, damage=dict(DAMAGE, character=0.), explosion_strategy='kWepExplosionStrategyVolume')
        self.definitions = {
            'weapons': {}, 'hitscan_ammo': {'hitscan': self.definition({'damage': DAMAGE})},
            'projectile_ammo': {'frag_ammo': self.definition(projectile), 'smoke_ammo': self.definition(smoke)},
            'armor_items': {'invented_armor': self.definition({'armor_type': 1})},
            'armor_types': {'1': self.definition({'rating': 2., 'prevention': .5, 'm_coverage': [1., 1., .5, 0.]})},
            'active_items': {'invented_heal': self.definition({'cooldown_time': 3.}),
                             'invented_repair': self.definition({'cooldown_time': 3.})}}
        self.add(0, 0, 'invented_heal', 'kActiveItem', 'active_items')
        self.add(0, 1, 'invented_armor', 'kArmorItem', 'armor_items')
        self.add(0, 2, 'invented_repair', 'kActiveItem', 'active_items')
        self.add(0, 3, None, None, None)
        for faction, (colour, label) in enumerate(FACTIONS):
            bank = faction + 1
            suffix = colour.lower()
            rows = [('rifle', weapon('kWepCategoryAssaultRifle', 'hitscan')),
                    ('pistol', weapon('kWepCategorySideArm', 'hitscan', initial_fire_mode='kSemiAuto')),
                    ('knife', weapon('kWepCategoryKnife', 'hitscan', initial_fire_mode='kSwipe',
                                     effective_range=2., max_range=1.7, max_height=1.5)),
                    ('frag', weapon('kWepCategoryGrenade', 'frag_ammo')),
                    ('smoke', weapon('kWepCategoryGrenade', 'smoke_ammo')),
                    ('minigun', weapon('kWepCategoryTurretGun', 'hitscan'))]
            wires = []
            for ordinal, (kind, parameters) in enumerate(rows):
                name = f'{kind}_{suffix}'
                self.definitions['weapons'][name] = self.definition(parameters)
                wires.append(self.add(bank, ordinal, name, 'kWeapon', 'weapons'))
            kit = [None] * 22
            kit[0], kit[1], kit[2], kit[4], kit[5], kit[12] = wires[0], wires[1], wires[2], wires[3], wires[4], 1
            self.kits[faction] = [{'items': kit}, {'items': [None] * 22}]
            members[SCRIPTS + f'vehicle/{suffix}_emplacement.zpr'] = (
                f'DefensiveEmplacementProperties = {{ Turrets = {{ TurretProps = {{ TurretProperties0 = {{ '
                f'TurretProperties = {{ Weapon1 = "minigun_{suffix}", Weapon2 = "" }} }} }} }} }}').encode()
        variants = ', '.join(
            f'Faction_{colour} = {{ Vehicle_Data = {{ Vehicle_Data0 = {{ VehicleData = {{ ModifierLevel = "0", '
            f'PropertiesFileName = "{colour.lower()}_emplacement.zpr" }} }} }} }}' for colour, _ in FACTIONS)
        members[SCRIPTS + 'vehicles.zpr'] = (
            'VehicleTable = { Vehicle_Types = { Vehicle_Type0 = { VehicleTypeData = { '
            f'Type = "DefensiveEmplacement", {variants} }} }} }} }}').encode()
        self.resources = {
            'weapons.lua': {'parameters': {'WeaponDataTable': {
                'MeleeDamageScalarFront': 2., 'MeleeDamageScalarSide': 3., 'MeleeDamageScalarBack': 4.,
                'MeleeAngleRange': [.5, .75]}}},
            'collision_info.lua': {'parameters': {'CharacterCollisionData': {'CharacterStyles': {'CharacterStyle0': {
                'CharacterStyle': {'m_bodyData': {f'CollisionBodyInfo{i}': {'CollisionBodyInfo': {
                    'armorArea': i % 4, 'hitpointMult': 1. + i / 32, 'incapMult': .5}} for i in range(16)}}}}}}},
            'active_items.lua': {'parameters': {'ActiveItemDataTable': {
                'invented_heal_heal_percent': 25., 'invented_heal_heal_duration': 4.}}}}
        for name in load('project-retail-combat').RESOURCES:
            members[SCRIPTS + name] = f'-- invented {name}'.encode()
        self.archive = archive_bytes(members)
        self.sources = {name: {'path': name, 'sha256': sha(members[SCRIPTS + name])}
                        for name in load('project-retail-combat').RESOURCES}

    @staticmethod
    def definition(parameters):
        return {'parameters': parameters, 'source': {'invented': True}, 'native_token_u32': 123}

    def add(self, bank, ordinal, name, item_type, group):
        ref = f'FactionItemList{bank}:{ordinal}'
        wire = ((bank << 10) | ordinal) + (50 if bank else 0)
        self.items[ref] = {'name': name, 'item_type': item_type, 'source': {'invented': True},
                           'definition': {'group': group, 'name': name} if group else None}
        if item_type is not None:
            self.armory_items.append({'authored_ref': ref, 'wire_id': wire, 'factions': [0, 1, 2]})
        return wire

    def catalog(self):
        return encode({'schema_version': 2, 'application_id': 20231, 'items': self.items,
                       'build': {'source_archive_sha256': sha(self.archive)}, 'sources': self.sources,
                       'definitions': self.definitions, 'resources': self.resources})

    def armory(self, engine=ENGINE):
        return encode({'schema_version': 1, 'application_id': 20231, 'profile': 'retail-v2.12-bootstrap',
                       'engine_sha256': engine, 'source_sha256': {'headers': 'a' * 64},
                       'items': self.armory_items,
                       'factions': [{'faction': f, 'loadouts': self.kits[f]} for f in range(3)]})

    @staticmethod
    def witnesses(engine=ENGINE, bullet=None, melee_status='complete'):
        bullet = bullet or {'within_effective_scale': 1.0, 'beyond_max_scale': 0.0,
                            'falloff_slope': -0.5, 'falloff_intercept': 1.0}
        melee = {'front_dot_threshold': -.25, 'back_dot_threshold': .25}
        return encode({'format': 'mag_retail_native_witnesses', 'schema_version': 1, 'application_id': 20231,
                       'source_set': V212, 'retail_elf_sha256': engine, 'native_map_sha256': 'f' * 64,
                       'sections': {
                           'melee': {'status': melee_status, 'values': melee, 'changed_from_v1': [],
                                     'unmapped': [] if melee_status == 'complete' else ['back_dot_threshold'],
                                     'places': {'front_dot_threshold': {'v212_instruction': '00000100'}},
                                     'facing': dict(melee, front_comparison='dot <= front_dot_threshold',
                                                    back_comparison='dot > back_dot_threshold')},
                           'bullet': {'status': 'complete', 'values': bullet, 'unmapped': [],
                                      'changed_from_v1': [], 'places': {}}}})


POLICY = {'projectile_motion': 'authenticated_owner_reports', 'grenade_token_basis': 'expected_static_original_resources',
          'healing_tick_policy': 'guaranteed_ticks_with_bounded_catch_up', 'projectile_expiry_grace_ms': 17,
          'healing_tick_seconds': 1}


class CombatSourceSetTests(unittest.TestCase):
    def setUp(self):
        self.saved = copy.deepcopy(source_sets.SOURCE_SETS)
        self.tool = load('project-retail-combat')
        self.fixture = Fixture()
        roles = source_sets.SOURCE_SETS[V212]['roles']
        roles['engine']['sha256'] = ENGINE
        roles['items']['sha256'] = sha(self.fixture.catalog())
        roles['game_archive']['sha256'] = sha(self.fixture.archive)

    def tearDown(self):
        source_sets.SOURCE_SETS.clear()
        source_sets.SOURCE_SETS.update(self.saved)

    def project(self, **overrides):
        f = self.fixture
        args = dict(catalog_bytes=f.catalog(), armory_bytes=f.armory(), witness_bytes=f.witnesses(),
                    archive_bytes=f.archive, runtime_policy=POLICY, mounted_usages=['hospital_primary'])
        args.update(overrides)
        return self.tool.project_v212(**args)

    def test_selection_ids_and_engine_constants_come_from_the_2_12_inputs(self):
        result = self.project()
        names = {group: sorted(row['name'] for row in result[group].values())
                 for group in ('bullets', 'melee', 'grenades', 'healing')}
        self.assertEqual(names['melee'], ['knife_black', 'knife_green', 'knife_red'])
        self.assertEqual(names['grenades'], ['frag_black', 'frag_green', 'frag_red'])
        self.assertEqual(names['healing'], ['invented_heal'])
        self.assertEqual(len(names['bullets']), 9)
        self.assertEqual({row['usage'] for row in result['bullets'].values() if 'usage' in row}, {'hospital_primary'})
        self.assertEqual(result['bullets']['1074']['name'], 'rifle_green')
        self.assertEqual(result['bullets']['1079']['usage'], 'hospital_primary')
        self.assertEqual(result['melee_direction'], {'front_dot_threshold': -.25, 'back_dot_threshold': .25,
                                                     'front_multiplier': 2., 'side_multiplier': 3., 'back_multiplier': 4.})
        knife = result['melee']['1076']
        self.assertNotIn('max_angle', knife)
        self.assertEqual((knife['effective_range'], knife['max_range']), (2., 2.))
        policy = result['provenance']['melee_policy']
        self.assertEqual(policy['authored_melee_angle_range']['value'], [.5, .75])
        self.assertEqual(len(policy['max_range_raised_to_effective_range']), 3)
        self.assertEqual(sorted(row['name'] for row in result['unsupported'].values()),
                         ['smoke_black', 'smoke_green', 'smoke_red'])
        self.assertEqual(result['provenance']['source_archive_sha256'], sha(self.fixture.archive))
        self.assertEqual(result['provenance']['engine_sha256'], ENGINE)
        self.assertNotIn(source_sets.identity(V1, 'engine'), json.dumps(result))
        without = self.project(mounted_usages=[])
        self.assertFalse(any('usage' in row for row in without['bullets'].values()))

    def test_every_v1_input_is_refused_and_named(self):
        v1_archive = source_sets.SOURCE_SETS[V1]['roles']['game_archive']
        v1_archive['sha256'] = sha(self.fixture.archive)
        source_sets.SOURCE_SETS[V212]['roles']['game_archive']['sha256'] = 'b' * 64
        with self.assertRaisesRegex(ValueError, 'game_archive: input is not the retail-v2.12 source .it is the retail-v1.0'):
            self.project()
        source_sets.SOURCE_SETS[V212]['roles']['game_archive']['sha256'] = sha(self.fixture.archive)
        with self.assertRaisesRegex(ValueError, 'items: input is not the retail-v2.12 source'):
            self.project(catalog_bytes=self.fixture.catalog() + b' ')
        with self.assertRaisesRegex(ValueError, 'different engine'):
            self.project(witness_bytes=Fixture.witnesses(engine=source_sets.identity(V1, 'engine')))
        with self.assertRaisesRegex(ValueError, 'not the 2.12 Armory'):
            self.project(armory_bytes=self.fixture.armory(engine=source_sets.identity(V1, 'engine')))

    def test_missing_or_different_engine_facts_are_refused(self):
        with self.assertRaisesRegex(ValueError, 'No confident 2.12 counterpart for melee: back_dot_threshold'):
            self.project(witness_bytes=Fixture.witnesses(melee_status='incomplete'))
        changed = {'within_effective_scale': 1.0, 'beyond_max_scale': 0.0, 'falloff_slope': -0.25,
                   'falloff_intercept': 1.0}
        with self.assertRaisesRegex(ValueError, 'native_bullet_range_formula_differs_from_runtime'):
            self.project(witness_bytes=Fixture.witnesses(bullet=changed))

    def test_kits_and_vehicles_must_resolve(self):
        self.fixture.kits[1][0]['items'][0] = self.fixture.kits[1][0]['items'][2]
        with self.assertRaisesRegex(ValueError, 'default_kit_primary_not_character_firearm:knife_black'):
            self.project()
        self.fixture = Fixture()
        source_sets.SOURCE_SETS[V212]['roles']['items']['sha256'] = sha(self.fixture.catalog())
        with self.assertRaisesRegex(ValueError, 'invalid_mounted_usage'):
            self.project(mounted_usages=['hospital_primary', 'hospital_primary'])
        with self.assertRaisesRegex(ValueError, 'missing_vehicle_type:Escort'):
            self.project(mounted_usages=['ground_escort_primary'])

    def test_cli_takes_only_the_selected_sets_inputs(self):
        script = str(TOOLS / 'project-retail-combat.py')
        with tempfile.TemporaryDirectory() as directory:
            out = str(Path(directory) / 'out.json')
            missing = subprocess.run([sys.executable, '-B', script, '--source-set', V212, '--output', out],
                                     capture_output=True, text=True)
            self.assertEqual(missing.returncode, 2)
            self.assertIn('requires --catalog, --armory, --native-witnesses, --game-archive', missing.stderr)
            crossed = subprocess.run([sys.executable, '-B', script, '--source-set', V1, '--mounted-usage',
                                      'hospital_primary', '--output', out] + sum(
                [['--' + name, out] for name in self.tool.V1_INPUTS], []), capture_output=True, text=True)
            self.assertEqual(crossed.returncode, 2)
            self.assertIn('does not take --mounted-usage', crossed.stderr)
            unset = subprocess.run([sys.executable, '-B', script, '--output', out], capture_output=True, text=True)
            self.assertEqual(unset.returncode, 2)
            self.assertIn('--source-set', unset.stderr)


if __name__ == '__main__':
    unittest.main()
