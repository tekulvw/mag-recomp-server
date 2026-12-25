#!/usr/bin/env python3
"""Read ground-vehicle impact rules from the hash-qualified retail ELF and archive.

The two authored values come from the server properties member of the game
archive. The remaining values are scalar operands of the retail server's
vehicle-character collision handling, read at fixed supported-build addresses
whose instruction encodings are checked first. No disassembly, game execution
or runtime capture is performed, and no code is copied.

`--source-set retail-v2.12` reads the 2.12 game archive and takes the engine operands from the
2.12 native witnesses (`project-retail-native-witnesses.py`, section `vehicle_collision`), re-read
here from the 2.12 engine; a section without a confident 2.12 counterpart stops the run.
"""
import argparse
import hashlib
import json
import math
from pathlib import Path
import runpy
import struct
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'collision'))
sys.path.insert(0, str(Path(__file__).resolve().parent))
from archive import Psarc  # noqa: E402
import native_matcher  # noqa: E402
import source_sets  # noqa: E402

SOURCES = {
    'retail': source_sets.identity(source_sets.V1, 'engine'),
    'archive': source_sets.identity(source_sets.V1, 'game_archive'),
}
WITNESS_KINDS = {'recent_exit_grace_ms': 'simm', 'motion_freshness_ms': 'simm', 'damage_type': 'simm',
                 'damage_source_type': 'simm', 'catastrophic_damage_hp': 'toc_f32',
                 'minimum_motion_interval_ms': 'toc_f32'}
MEMBER = '/run/mag/ps3/settings/server.zpr'

# Supported-build layout: (address, expected high halfword) of each 16-bit
# immediate operand, and the address of each float constant.
IMMEDIATES = {
    # How long after leaving a vehicle a character is immune to it (ms).
    'recent_exit_grace_ms': (0x7C68D0, 0x3BBD),
    # Age after which a sampled position no longer gives a velocity (ms).
    'motion_freshness_ms': (0x7ED610, 0x3BBD),
    # Damage kind written into the collision's damage data.
    'damage_type': (0x7EE2CC, 0x3920),
    # Damage source type written into the collision's damage data.
    'damage_source_type': (0x7EE2F4, 0x3800),
}
FLOATS = {
    # Flat raw damage of a catastrophic collision.
    'catastrophic_damage_hp': 0x1B4E48C,
    # Shortest interval a sampled velocity divides by (ms).
    'minimum_motion_interval_ms': 0x1B4CCA4,
}


def sha(data):
    return hashlib.sha256(data).hexdigest()


class Elf:
    def __init__(self, path, build):
        self.raw = path.read_bytes()
        if sha(self.raw) != SOURCES[build]:
            raise ValueError(f'{build} original ELF SHA-256 mismatch')
        if self.raw[:6] != b'\x7fELF\x02\x02':
            raise ValueError('Expected ELF64 big-endian')
        if len(self.raw) < 64 or struct.unpack_from('>H', self.raw, 18)[0] != 21:
            raise ValueError('Expected complete PPC64 ELF header')
        start = struct.unpack_from('>Q', self.raw, 32)[0]
        size, count = struct.unpack_from('>HH', self.raw, 54)
        if size < 56 or count == 0 or start + size * count > len(self.raw):
            raise ValueError('Invalid program header bounds')
        self.segments = []
        for i in range(count):
            kind, flags, offset, address, _, length, memory_length, _ = struct.unpack_from(
                '>IIQQQQQQ', self.raw, start + size * i)
            if kind == 1:
                if length > memory_length or offset + length > len(self.raw):
                    raise ValueError('Invalid file-backed segment bounds')
                self.segments.append((offset, address, length, flags))

    def read(self, address, size):
        candidates = [(offset + address - start, flags)
                      for offset, start, length, flags in self.segments
                      if start <= address and address + size <= start + length]
        if len(candidates) != 1 or not 0 < size <= 16384:
            raise ValueError('Require bounded unique file-backed ELF range')
        offset, flags = candidates[0]
        return self.raw[offset:offset + size], offset, flags

    def word(self, address):
        return int.from_bytes(self.read(address, 4)[0], 'big')


def project(retail, zpr, engine_fields=None, provenance=None):
    parser = runpy.run_path(str(Path(__file__).with_name('extract-item-catalog.py')))
    resource = parser['normalize'](parser['Parser'](zpr.decode('utf-8-sig'), 'server.zpr').parse())

    def authored(name):
        matches = []
        def walk(value):
            if isinstance(value, dict):
                for key, child in value.items():
                    if key == name:
                        matches.append(child)
                    walk(child)
        walk(resource)
        if (len(matches) != 1 or type(matches[0]) not in (int, float)
                or not math.isfinite(matches[0])):
            raise ValueError('Require one finite authored scalar ' + name)
        return matches[0]

    config = {
        'schema_version': 1, 'source_build': 'retail', 'application_id': 20231,
        'minimum_velocity_mps': authored('VehicleCollisionDamageMinVelocity'),
        'damage_per_mps': authored('VehicleCollisionDamageFactor'),
    }
    if engine_fields is None:
        engine_fields = {}
        for name, address in FLOATS.items():
            engine_fields[name] = struct.unpack('>f', retail.read(address, 4)[0])[0]
        for name, (address, high) in IMMEDIATES.items():
            word = retail.word(address)
            if word >> 16 != high:
                raise ValueError('Unexpected native operand encoding for ' + name)
            engine_fields[name] = word & 0xFFFF
    for name in FLOATS:
        value = engine_fields[name]
        if not math.isfinite(value) or value <= 0:
            raise ValueError('Invalid native scalar ' + name)
        config[name] = value
    for name in IMMEDIATES:
        config[name] = engine_fields[name]
    order = ['schema_version', 'source_build', 'application_id', 'minimum_velocity_mps',
             'damage_per_mps', 'catastrophic_damage_hp', 'recent_exit_grace_ms',
             'motion_freshness_ms', 'minimum_motion_interval_ms', 'damage_type',
             'damage_source_type']
    config = {key: config[key] for key in order}
    if (config['minimum_velocity_mps'] < 0 or config['damage_per_mps'] <= 0
            or config['damage_type'] != 5 or config['damage_source_type'] != 3
            or not 0 < config['motion_freshness_ms'] <= 60000
            or config['recent_exit_grace_ms'] > 60000):
        raise ValueError('Invalid vehicle collision rules')
    config['provenance'] = provenance or {
        'retail_elf_sha256': SOURCES['retail'],
        'game_archive_sha256': SOURCES['archive'],
    }
    config['provenance'].update(server_properties_member=MEMBER, server_properties_sha256=sha(zpr))
    return config


def produce_v212(elf_path, archive_path, witnesses_path):
    """2.12: engine operands from the native witnesses (re-read here), authored scalars from the archive."""
    raw = elf_path.read_bytes()
    engine = source_sets.check(source_sets.V212, 'engine', raw)
    witnesses_raw = witnesses_path.read_bytes()
    row = native_matcher.witness_section(json.loads(witnesses_raw), engine, 'vehicle_collision')
    image = native_matcher.Image(raw)
    fields = {}
    for field, kind in WITNESS_KINDS.items():
        place = row['places'][field]
        if 'v212_instruction' in place:
            value, target = native_matcher.Matcher.value(image, int(place['v212_instruction'], 16), kind, {})
            if target is not None and native_matcher.hexa(target) != place.get('v212_address'):
                raise ValueError('native witness place differs in the 2.12 engine: ' + field)
        else:  # a data place agreed by several users
            value = float(image.scalar(int(place['v212_address'], 16), kind[4:]))
        if value != row['values'][field]:
            raise ValueError('native witness disagrees with the 2.12 engine: ' + field)
        fields[field] = value
    game = archive_path.read_bytes()
    archive_sha = source_sets.check(source_sets.V212, 'game_archive', game)
    archive = Psarc(game)
    if MEMBER not in archive.names:
        raise ValueError('Missing server properties member')
    config = project(None, archive.extract(archive.names.index(MEMBER) + 1), fields, {
        'source_set': source_sets.V212, 'retail_elf_sha256': engine, 'game_archive_sha256': archive_sha,
        'native_witnesses_sha256': sha(witnesses_raw)})
    return config


def produce(elf_path, archive_path):
    retail = Elf(elf_path, 'retail')
    raw = archive_path.read_bytes()
    if sha(raw) != SOURCES['archive']:
        raise ValueError('Original retail archive SHA256 mismatch')
    archive = Psarc(raw)
    if MEMBER not in archive.names:
        raise ValueError('Missing server properties member')
    return project(retail, archive.extract(archive.names.index(MEMBER) + 1))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source_sets.add_argument(parser)
    parser.add_argument('--native-witnesses', type=Path, help='2.12 only: project-retail-native-witnesses.py output')
    parser.add_argument('--elf', type=Path, required=True)
    parser.add_argument('--game-archive', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    if args.output.resolve() in {args.elf.resolve(), args.game_archive.resolve()}:
        raise ValueError('input_output_collision')
    try:
        if args.source_set == source_sets.V212:
            if args.native_witnesses is None:
                parser.error('retail-v2.12 requires --native-witnesses')
            config = produce_v212(args.elf, args.game_archive, args.native_witnesses)
        else:
            if args.native_witnesses is not None:
                parser.error('--native-witnesses is for the retail-v2.12 source set')
            config = produce(args.elf, args.game_archive)
    except ValueError as error:
        parser.exit(1, f'{parser.prog}: {error}\n')
    payload = (json.dumps(config, indent=2, allow_nan=False) + '\n').encode()
    if args.check:
        if args.output.read_bytes() != payload:
            raise ValueError('vehicle_collision_rules_differ')
    else:
        with args.output.open('xb') as stream:
            stream.write(payload)
    print(json.dumps({'projected': True, 'check': args.check}))


if __name__ == '__main__':
    main()
