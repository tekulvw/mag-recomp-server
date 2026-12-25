#!/usr/bin/env python3
"""Project original retail terrain mask textures to private material bytes."""

import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import re
import struct
import sys
import zlib

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'collision'))
from archive import Psarc
from zrb_records import parse

ELF_SHA256 = '0089f0d6d17e48533ce7ff8d943dddd03487b925e7b04a1a055bfb907568694c'
METADATA_SHA256 = 'adcc5bb4a4121b6ce611c5d1e84c840692235172c893e84548482c19be38f465'
GAME_SHA256 = 'b49c9435be729832029ad7019874d478080dc9764ebde1809b2851d353bc769f'

# Pinned inputs per retail build. v1.0 reads the disc level archives. 2.12
# reads clean level overlays (tools/collision/overlay_levels.py: the 2.12 disc
# archive with the HDD patches on top, referenced blocks only), each checked
# against the maps.json beside it, and the 2.12 retail-maps catalog, whose CLV
# identities are the patched 2.12 ones. 2.12 CLVs are version 33, and 2.12 load
# blocks (the `_overflow` ones and a few regular ones) repeat some mask records:
# a repeat is skipped only when its header and texture bytes equal the first's.
BUILDS = {
    'v1': {
        'elf': ELF_SHA256,
        'metadata': {
            'GameType128': '38703201deb85a4bf836164492658344b109eebb68274b5179b71b53bb93a9ab',
            'GameType256': METADATA_SHA256,
        },
        'games': {GAME_SHA256},
        'clv_versions': (31,),
        'overlay': False,
    },
    'v212': {
        'elf': '705a6ec6a25458b2401b869e75e2904597304e2c06d9534a171a1dcd54aca2b3',
        'metadata': {
            'GameType128': 'b884da3bde595bf989999e67425a79dc969abffb7e18322d24fa86f7fb1acb90',
            'GameType256': 'b884da3bde595bf989999e67425a79dc969abffb7e18322d24fa86f7fb1acb90',
        },
        # The 2.12 script overlay (disc game.psarc with tpps on top) or tpps alone:
        # both carry the same 2.12 materialproperties.zpr.
        'games': {'be9db71b4aef758f9838c7bc3d025e3d8ee72bfe4ce2e40ab8d49a4affd3ba40',
                  'f139102f4c51fdf9ea8ce85b8211c30c013dd8cde164fccaccd1b6f17e4f1a40'},
        'clv_versions': (33,),
        'overlay': True,
    },
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def colors_565(packed):
    red, green, blue = (packed >> 11), (packed >> 5) & 63, packed & 31
    return ((red << 3) | (red >> 2), (green << 2) | (green >> 4), (blue << 3) | (blue >> 2))


def selected_channels(block):
    alpha0, alpha1 = block[:2]
    if alpha0 > alpha1:
        alphas = [alpha0, alpha1] + [(alpha0*(7-i) + alpha1*i)//7 for i in range(1, 7)]
    else:
        alphas = [alpha0, alpha1] + [(alpha0*(5-i) + alpha1*i)//5 for i in range(1, 5)] + [0, 255]

    color0, color1 = map(colors_565, struct.unpack_from('<HH', block, 8))
    palette = [color0, color1]
    palette += [
        tuple((a * (3 - i) + b * i) // 3 for a, b in zip(color0, color1))
        for i in range(1, 3)
    ]
    dominant = [max(range(3), key=lambda channel: (rgb[channel], channel)) for rgb in palette]
    rgb_bits = int.from_bytes(block[12:16], 'little')
    alpha_bits = int.from_bytes(block[2:8], 'little')
    output = []
    for _ in range(16):
        color_slot = rgb_bits & 3
        rgb_index = dominant[color_slot]
        alpha = alphas[alpha_bits & 7]
        output.append(3 if alpha >= palette[color_slot][rgb_index] else rgb_index)
        rgb_bits >>= 2
        alpha_bits >>= 3
    return output


def project_texture(raw, dimension, indices):
    if (dimension < 4 or dimension % 4 or len(raw) != dimension**2
            or len(indices) != 4 or any(not 0 <= value <= 255 for value in indices)):
        raise ValueError('Invalid BC3 terrain mask dimensions, length or material slots')
    stride = dimension // 4
    decoded = bytearray(dimension * dimension)
    for block_index, block in enumerate(struct.iter_unpack('16s', raw)):
        block_x, block_y = block_index % stride, block_index // stride
        offset = (block_y * dimension + block_x) * 4
        channels = selected_channels(block[0])
        for row in range(4):
            start = offset + row*dimension
            decoded[start:start+4] = bytes(indices[i] for i in channels[4*row:4*row+4])
    return bytes(decoded)


def material_tokens(game):
    name = '/run/mag/ps3/scripts/materialproperties.zpr'
    body = game.extract(game.names.index(name) + 1)
    identities = re.findall(rb'MaterialProperties([0-9]+)\s*=\s*\{\s*MaterialName\s*=\s*"([^"]+)"', body)
    result = {zlib.crc32(name.lower()): int(index) for index, name in identities}
    require(len(result) == 28 and set(result.values()) == set(range(27)) | {255}, 'Wrong material names')
    return result


def overlay_archive_sha256(archive, name):
    """The clean overlay identity recorded for `name` in the maps.json beside it."""
    manifest = json.loads((archive.parent / 'maps.json').read_text())
    rows = [row['source'] for row in manifest['maps'] if row['map']['map'] == name]
    require(len(rows) == 1 and rows[0].get('referenced_only') is True
            and rows[0]['archive'] == archive.name, 'Missing or unqualified clean level overlay')
    return rows[0]['archive_sha256']


def projection(meta, archive, materials, *, mode='GameType256', build='v1'):
    sources = BUILDS[build]
    source = meta['source']
    name = meta['map']['map']
    require(meta['map']['mode_enum'] == mode, 'Wrong original terrain mode')
    archive_raw = archive.read_bytes()
    archive_sha256 = sha(archive_raw)
    expected_archive = (overlay_archive_sha256(archive, name) if sources['overlay']
                        else source['archive_sha256'])
    require(archive_sha256 == expected_archive, 'Changed original terrain map archive')
    arc = Psarc(archive_raw)
    clv = arc.extract(arc.names.index(source['clv_member']) + 1)
    require(sha(clv) == source['clv_sha256'], 'Changed original terrain CLV')
    version, _, cols, cell_size, count = struct.unpack_from('>IIIfI', clv)
    require(version in sources['clv_versions'] and cols in (8, 16) and cols*cols == count
            and cols*cell_size == 1024, 'Unqualified original terrain grid dimensions')
    end = 20 + 20*count
    rows = list(struct.iter_unpack('>5I', clv[20:end]))
    require(struct.unpack_from('>H', clv, end)[0] == 128, 'Unqualified compiled visibility stride')
    centre_x, _, centre_z, extent_x, _, extent_z = struct.unpack_from('>6f', clv, end + 130)
    require((centre_x, centre_z, extent_x, extent_z) == (512.0,)*4, 'Unqualified original terrain bounds')
    require(len({row[0] for row in rows}) == count, 'Nonunique original terrain mask assets')
    by_token = {f'{r[0]:08x}': [materials[t] for t in r[1:]] for r in rows}
    mask_width = 4096 // cols
    found = {}
    for index, member in enumerate(arc.names, 1):
        if '/loadblock_' not in member or not member.endswith('.zrb'):
            continue
        block = arc.extract(index)
        sections = struct.unpack_from('>12I', block)
        for record in parse(block, retail13_compat=True)['records']:
            token = record['name_token']
            if token not in by_token or record['class_token'] != '85ce0660':
                continue
            header = bytes.fromhex(record['unparsed_resource_header_hex'])
            if token in found and sources['overlay']:
                # 2.12 load blocks (`_overflow` ones and some regular ones)
                # repeat a mask record: skip a repeat only when its resource
                # header and texture bytes equal the record already projected.
                gpu = struct.unpack_from('>I', block, record['header_offset']+24)[0]
                length = mask_width**2 if header[14] == 8 else mask_width**2 // 2
                require(header == found[token][2] and gpu + length <= sections[8]
                        and sha(block[sections[7]+gpu:sections[7]+gpu+length]) == found[token][1],
                        'Repeated original mask differs')
                continue
            require(token not in found and record['resource_version'] == 5 and len(header) == 36
                    and header[:2] == bytes((1, 1))
                    and struct.unpack_from('>II', header, 6) == (mask_width, mask_width)
                    and header[14] in ((6, 8) if name == 'mag_voz_final' else (8,))
                    and header[15:18] == bytes.fromhex('00aae4'), 'Unsupported original mask format')
            gpu = struct.unpack_from('>I', block, record['header_offset']+24)[0]
            length = mask_width**2 if header[14] == 8 else mask_width**2 // 2
            require(gpu + length <= sections[8], 'Truncated original mask GPU bytes')
            raw = block[sections[7]+gpu:sections[7]+gpu+length]
            indices = by_token[token]
            if header[14] == 6:
                # Aralkum's constant DXT1 masks select black RGB with opaque alpha.
                # The first and fourth authored slots also resolve to the same material.
                require(raw == bytes.fromhex('0100000055555555') * (length // 8)
                        and indices[0] == indices[3], 'Unsupported original constant mask')
                projected = bytes([indices[3]]) * mask_width**2
            else:
                projected = project_texture(raw, mask_width, indices)
            found[token] = (projected, sha(raw), header)
    require(found.keys() == by_token.keys(), 'Unresolved original terrain mask')
    result = b''.join(found[f'{row[0]:08x}'][0] for row in rows)
    receipt = {
        'map': name, 'schema': 'mag_domination_terrain_material_grid_v1',
        'level_archive_sha256': archive_sha256, 'level_clv_sha256': source['clv_sha256'],
        'retail_elf_sha256': sources['elf'], 'columns': cols, 'cell_size': cell_size,
        'tile_width': mask_width, 'materials_sha256': sha(result), 'byte_count': len(result),
        'pixel_material_counts': dict(Counter(result)),
        'source_tile_sha256': [found[f'{row[0]:08x}'][1] for row in rows],
    }
    return name, receipt, result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--build', choices=tuple(BUILDS), default='v1',
                        help='Retail build whose pinned inputs are required (default v1)')
    parser.add_argument('--elf', type=Path, required=True, help='Original retail gameplay ELF')
    parser.add_argument('--metadata', type=Path, required=True,
                        help='Qualified map metadata (v1: Domination metadata or retail maps; v212: retail maps)')
    parser.add_argument('--levels', type=Path, required=True,
                        help='Directory of original map PSARCs (v212: clean level overlays with maps.json)')
    parser.add_argument('--game', type=Path, required=True, help='Original shared game PSARC')
    parser.add_argument('--mode', choices=('GameType128', 'GameType256'), default='GameType256')
    parser.add_argument('--output', type=Path, required=True,
                        help='New private directory for per-map JSON and binary material grids')
    args = parser.parse_args()
    sources = BUILDS[args.build]
    native = args.elf.read_bytes()
    require(sha(native) == sources['elf'], 'Wrong native material authority')
    authored = args.metadata.read_bytes()
    require(sha(authored) == sources['metadata'][args.mode], 'Wrong original terrain metadata')
    game = args.game.read_bytes()
    require(sha(game) in sources['games'], 'Wrong retail game archive')
    tokens = material_tokens(Psarc(game))
    args.output.mkdir(parents=True, exist_ok=False)
    for row in json.loads(authored)['maps']:
        if row['map']['mode_enum'] != args.mode:
            continue
        path = args.levels / (row['map']['map'] + '.psarc')
        name, receipt, payload = projection(row, path, tokens, mode=args.mode, build=args.build)
        with (args.output / (name + '.bin')).open('xb') as stream:
            stream.write(payload)
        with (args.output / (name + '.json')).open('x') as stream:
            json.dump(receipt, stream, indent=2, allow_nan=False)
            stream.write('\n')
        print(name, receipt['columns'], receipt['tile_width'], receipt['pixel_material_counts'], flush=True)


if __name__ == '__main__':
    main()
