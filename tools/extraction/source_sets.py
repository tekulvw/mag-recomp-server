#!/usr/bin/env python3
"""Named, SHA-256-pinned retail source sets for the extraction and projection tools.

A source set names every input a build's data is derived from, by role. A tool that
supports more than one build takes `--source-set NAME` (required, no default) and then
accepts only that set's identities for each role it reads: a 2.12 run can never pick up a
v1.0 input, and the reverse. Only identities are recorded here (hashes and sizes), never
content or locations; locations come from the command line or a private manifest.

`original` roles are files shipped by the game (or decrypted from them); `derived` roles
are deterministic outputs of this repository's tools over the same set's originals.

CLI: `source_sets.py --source-set NAME --manifest PRIVATE.json [--output RESOLVED.json]`
verifies a private role -> path manifest against the set and writes the resolved identity.
"""

import argparse
import hashlib
import json
from pathlib import Path
import sys

V1 = 'retail-v1.0'
V212 = 'retail-v2.12'


def role(sha256, kind, what, size=None):
    row = {'sha256': sha256, 'kind': kind, 'what': what}
    if size is not None:
        row['bytes'] = size
    return row


SOURCE_SETS = {
    V1: {
        'title': 'MAG retail BCUS98110 version 01.00',
        'roles': {
            'engine': role('0089f0d6d17e48533ce7ff8d943dddd03487b925e7b04a1a055bfb907568694c', 'original',
                           'retail engine bin/mage_g.elf', 30251576),
            'game_archive': role('b49c9435be729832029ad7019874d478080dc9764ebde1809b2851d353bc769f', 'original',
                                 'scripts and settings archive (decrypted game.psarc.sdat)'),
            'rules': role('41c2a44a04bf91f59b6f2719475a20234178d73d74610a9c601fac4c709e7077', 'derived',
                          'extract-retail-rules.py over game_archive'),
            'retail_maps': role('38703201deb85a4bf836164492658344b109eebb68274b5179b71b53bb93a9ab', 'derived',
                                'extract-retail-maps.py over game_archive and the level archives'),
        },
    },
    V212: {
        'title': 'MAG retail BCUS98110 version 02.12 (content level 489979)',
        'roles': {
            'engine': role('705a6ec6a25458b2401b869e75e2904597304e2c06d9534a171a1dcd54aca2b3', 'original',
                           'retail engine bin/mage_g.elf (decrypted from mage_g.self)', 23202968),
            'launcher': role('feb5ed5a3e8f3aab74601ae3edc737e3c010208523d3eb322be997cbe3d79318', 'original',
                             'EBOOT.elf (decrypted EBOOT.BIN)', 4249656),
            'disc_main_archive': role('a2e8345cd9f5c650ac22544096ba83e8c9e6f0fffd0ef69eb8791fb265f9baad', 'original',
                                      'disc run/mag/ps3/main.psarc', 170185557),
            'hdd_scripts': role('f139102f4c51fdf9ea8ce85b8211c30c013dd8cde164fccaccd1b6f17e4f1a40', 'original',
                                'HDD script archive (decrypted tpps.psarc.sdat)', 3121001),
            'patch_r000000_445230': role('9039e71359bb253cc64ebcb0350e7ab511b62c3fcb48164d08328cf3be65f61e', 'original',
                                         'patches/patch_r000000_445230.psarc', 1397283797),
            'patch_r445230_465304': role('e257098c92b144c20fa8cb216ba48dbfd6d4ba749bb4ce6d28ed2312cbb8a7bc', 'original',
                                         'patches/patch_r445230_465304.psarc', 163343555),
            'patch_r465304_467225': role('2ab2276a7c0376d908f1233b5a867dabcfc6a2b18621970fc1b9a659582216eb', 'original',
                                         'patches/patch_r465304_467225.psarc', 684130),
            'patch_r467225_489979': role('b5aa3361c57ba1c021b4caf705ba549b223a9503d77b282c7562c85237964b4d', 'original',
                                         'patches/patch_r467225_489979.psarc', 40166221),
            'dlc_interdiction_raven': role('4a9e7e2d13e29fd95030ecb1cba75e81262ef563064b5bd41b1f1ac20cca587e', 'original',
                                           'MAGPOWERPACK0001 levels/mag_interdiction_raven_final.psarc', 138507960),
            'dlc_interdiction_sver': role('f8e0282501238dbe5ddc63e5f6605256c065a3642db5b94358f341dc50d4339e', 'original',
                                          'MAGPOWERPACK0001 levels/mag_interdiction_sver_final.psarc', 141569014),
            'dlc_interdiction_valor': role('c272f4dcf6c5008cc655f242219eee8f0d70d4c7f83b51318a22f27009b35382', 'original',
                                           'MAGPOWERPACK0001 levels/mag_interdiction_valor_final.psarc', 149335557),
            'dlc_escalation_sver': role('9cf1d717dadb8f8162f0d4ff43c30ec7265fc165801507a2ee5a14fea8e96dda', 'original',
                                        'MAGPOWERPACK0002 levels/mag_3f_sabotage_sver_final.psarc', 136659124),
            'dlc_escalation_raven': role('37cc7bb20b834fe771788ebcd42bc9f90f34272a2e820d5a895b9e732405408c', 'original',
                                         'MAGPOWERPACK0002 levels/mag_3fsabotage_raven_final.psarc', 107809699),
            'dlc_escalation_valor': role('f7bb8ebfd1e31e3a94f37c1de71e0a00f706347fb966c53c923619c540da2390', 'original',
                                         'MAGPOWERPACK0002 levels/mag_3fsabotage_valor_final.psarc', 151473361),
            # The 2.12 engine mounts the disc game archive under the HDD scripts; the overlay is
            # that effective view (HDD members win). The HDD-only view lacks a few disc members.
            'game_archive': role('be9db71b4aef758f9838c7bc3d025e3d8ee72bfe4ce2e40ab8d49a4affd3ba40', 'derived',
                                 'script overlay: disc game archive with hdd_scripts over it', 5501250),
            # The 2.12 engine mounts the disc main archive under the content patches; the overlay is
            # its effective global resources (tools/collision/overlay_levels.py --global-resources).
            # 2.12 hospital, hulk and vehicle models are patch members there.
            'main_archive': role('89941203a8fbe8ac1f36631314b0a7ea9126a86ead3abbaf42de4e9b842019a2', 'derived',
                                 'main archive overlay: disc_main_archive with the patches over it', 198753248),
            'hdd_scripts_only': role('b8899bd154e8aae91956265861eec4c1bf70b9bab6b95fcbb7c21a647db5311c', 'derived',
                                     'hdd_scripts repacked alone (no disc fallback)', 3155363),
            'rules': role('a7e9c99b50e9fe920ce5ef2d89bfa035250632b004af70b64577a79441e0edee', 'derived',
                          'extract-retail-rules.py over game_archive', 2364242),
            'retail_maps': role('b884da3bde595bf989999e67425a79dc969abffb7e18322d24fa86f7fb1acb90', 'derived',
                                'extract-retail-maps.py over game_archive and the 2.12 levels', 43580247),
            'items': role('2ab9706c8a74ade3af109cec40f40fc27ee08d366f92478952ba6e99de8529d5', 'derived',
                          'extract-item-catalog.py over game_archive', 10610759),
            # Clean level overlays (tools/collision/overlay_levels.py): disc level archive plus
            # patch members, keeping only the blocks the 2.12 headers reference.
            'level:mag_cosmodrome_final': role('d49e5bd13f4d92735bb559711850a4600a43f4b97ea4df7447cd021f36d08b72',
                                               'derived', 'clean level overlay', 106711469),
            'level:mag_kennicott_final': role('a2840b85384298d916b8011cc0f16ee501e5a936fd8dbd1a8047e8ec5ef70db7',
                                              'derived', 'clean level overlay', 114808104),
            'level:mag_remote_comms_final': role('4581c2c874a62f96933489895d7d20b1dc404e7d4caad33e6b405e1ab04e83da',
                                                 'derived', 'clean level overlay', 116725773),
            'level:mag_voz_final': role('4fb4c866e0597849baa086aa34edcfb864d5072630d82237f6bfc537fadac72e',
                                        'derived', 'clean level overlay', 323574725),
            'level:mag_panama_military_base_final': role(
                'a1309fe4460d24ce93ed58f7015b71ae6658364e4c6f205e3d7f7b7c69b80d0c', 'derived', 'clean level overlay',
                215392206),
            'level:mag_alaska_subpen_final': role('266b774e9ac23a23b3aa80b75ea01a316851a33d5f1b1078d89310f416657ed6',
                                                  'derived', 'clean level overlay', 210990099),
            'level:mag_baku_final': role('d65df6f53bc824f574de5cd6be8abebe4bd552547ab2b3b8d0206fcaeead55d8',
                                         'derived', 'clean level overlay', 251377841),
            'level:mag_canal_final': role('29e2dce6365b51db54d12bc20a9de125faabf15b62f59f76bdb6853459ff0e8f',
                                          'derived', 'clean level overlay', 253319447),
            'level:mag_unalaska_final': role('dcac9bfe7bf8039876ecf8c961c136a0d6bebf57550f010ada00c11159e1c74c',
                                             'derived', 'clean level overlay', 279354352),
            'level:mag_3fsabotage_valor_final': role(
                'bb343069c200da1e6a53315f6291d92ac62942f740ddf9b50a2c379faec17c81', 'derived',
                'clean level overlay (DLC archive only)', 151561757),
            # No content patch touches these add-on levels: the level role is the original archive.
            'level:mag_3fsabotage_raven_final': role(
                '37cc7bb20b834fe771788ebcd42bc9f90f34272a2e820d5a895b9e732405408c', 'original', 'MAGPOWERPACK0002 level', 107809699),
            'level:mag_3f_sabotage_sver_final': role(
                '9cf1d717dadb8f8162f0d4ff43c30ec7265fc165801507a2ee5a14fea8e96dda', 'original', 'MAGPOWERPACK0002 level', 136659124),
            'level:mag_interdiction_raven_final': role(
                '4a9e7e2d13e29fd95030ecb1cba75e81262ef563064b5bd41b1f1ac20cca587e', 'original', 'MAGPOWERPACK0001 level', 138507960),
            'level:mag_interdiction_sver_final': role(
                'f8e0282501238dbe5ddc63e5f6605256c065a3642db5b94358f341dc50d4339e', 'original', 'MAGPOWERPACK0001 level', 141569014),
            'level:mag_interdiction_valor_final': role(
                'c272f4dcf6c5008cc655f242219eee8f0d70d4c7f83b51318a22f27009b35382', 'original', 'MAGPOWERPACK0001 level', 149335557),
        },
    },
}


# The CLV member each pinned level archive of a set contains (2.12: the clean overlays above;
# the same CLVs the 2.12 retail_maps catalog records). v1.0 level archives are pinned by the
# tools that read them, not here.
LEVEL_CLVS = {
    V212: {
        'mag_cosmodrome_final': '43be2c62bb3e6669a7c06bb3e2117b26d99f374ff6571fd6f0ceda4371d9ae4d',
        'mag_kennicott_final': 'd841c2705acce2d8da27e90ccb0c7097b4e03f88521579e734c8ab0a91eaf957',
        'mag_remote_comms_final': '85b2bd689fc7cc33ccc43fa646c677f2b6633506fb924e04bfc6eeb3919736fa',
        'mag_voz_final': '7c881beb633167fff39caef4a5dc968e4f9f822313f73ec35838c5b22a347b88',
        'mag_panama_military_base_final': '13cc5cfa6bd2eb335e44421125c00b7d05a7e43bdc60490b5d539f8f9260fb7f',
        'mag_alaska_subpen_final': '38d67b1fcc27e96fcdf051dd727d8e05b53d0c7b2e99036674e2cf5c8a2fc310',
        'mag_baku_final': 'be77631333ceb10beb67c8a8145b8cc902cbece3a75a35ef1ce68b502dd3247a',
        'mag_canal_final': '68bfd55f0c0bb51bc1d48f81422c7f546a9f4869e976be74b4cdc59cb93abec4',
        'mag_unalaska_final': '0744e8d0f7ae3eb2234ab907e6ae77e09ea06da65f2cd72924d41d9197b4ccbd',
        'mag_3fsabotage_valor_final': '64858e3f430c2703253da3ec297f98f4ab018439f7ae72c75291c1be61064a84',
        'mag_3fsabotage_raven_final': 'bc4987efcc9d66caecd59fc23ad2cc58b0b11672a7add891c7f2fcbef615a298',
        'mag_3f_sabotage_sver_final': '32a5f06ee17ac137c3d64a48ad2714d784e305899920eec2b43342e4a46da350',
        'mag_interdiction_raven_final': 'bbb8149c4aa946f064c7f0c87adf6c5bfd8e3e72a647b53e41780e50e4b8f274',
        'mag_interdiction_sver_final': 'e3ff2fc6b205b0b2aeb884976ad84cf55fc0645439c7b945b357656884233449',
        'mag_interdiction_valor_final': '31027677e990469beed28cd0e2d979aeb3cc2473cf30dcaf5968210df9b3b6d9',
    },
}

# Runtime binding evidence a 2.12 catalog may name: the F3 pool census of our own 2.12 client,
# joined by tools/extraction/join-v212-pool-census.py. v1.0 native captures are never 2.12 evidence.
V212_POOL_CENSUS = 'v212_pool_census'
V212_SPAWN_INDEX_BASIS = 'v212_pool_census_slots'


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def get(name):
    require(name in SOURCE_SETS, f'Unknown source set {name!r}; expected one of {sorted(SOURCE_SETS)}')
    return SOURCE_SETS[name]


def identity(name, role_name):
    """The pinned SHA-256 of a role in a set; a missing role is an error, never a fallback."""
    roles = get(name)['roles']
    require(role_name in roles, f'Source set {name} has no {role_name} role')
    return roles[role_name]['sha256']


def check(name, role_name, raw):
    """Refuse bytes that are not the set's pinned input for the role; return their SHA-256."""
    digest = sha(raw)
    expected = identity(name, role_name)
    if digest != expected:
        others = [other for other in SOURCE_SETS if other != name
                  and SOURCE_SETS[other]['roles'].get(role_name, {}).get('sha256') == digest]
        hint = f' (it is the {others[0]} {role_name})' if others else ''
        raise ValueError(f'{role_name}: input is not the {name} source{hint}')
    return digest


def set_of(role_name, digest):
    """Name of the source set whose role has this identity, or None."""
    for name, row in SOURCE_SETS.items():
        if row['roles'].get(role_name, {}).get('sha256') == digest:
            return name
    return None


def level_role(map_name):
    return 'level:' + map_name


def has_level(name, map_name):
    return level_role(map_name) in get(name)['roles']


def check_level(name, map_name, archive_raw):
    """Refuse a level archive that is not the set's pinned `level:<map>`; return its SHA-256."""
    return check(name, level_role(map_name), archive_raw)


def level_clv(name, map_name):
    """The pinned CLV SHA-256 inside the set's level archive for `map_name`; never a fallback."""
    clvs = LEVEL_CLVS.get(name, {})
    require(map_name in clvs, f'Source set {name} pins no CLV for {map_name}')
    return clvs[map_name]


def add_argument(parser):
    """Add the required --source-set option to an argparse parser."""
    parser.add_argument('--source-set', required=True, choices=sorted(SOURCE_SETS),
                        help='retail build whose pinned inputs this run must use')


def verify_manifest(name, manifest, read=lambda path: Path(path).read_bytes()):
    """Check a private {role: path} manifest against the set and return the resolved record."""
    roles = get(name)['roles']
    require(isinstance(manifest, dict) and manifest, 'Expected a non-empty role -> path manifest')
    resolved = {}
    for role_name in sorted(manifest):
        require(role_name in roles, f'Source set {name} has no {role_name} role')
        digest = check(name, role_name, read(manifest[role_name]))
        resolved[role_name] = {'sha256': digest, 'kind': roles[role_name]['kind']}
    return {'schema_version': 1, 'format': 'mag_resolved_source_set', 'source_set': name,
            'roles': resolved, 'missing_roles': sorted(set(roles) - set(manifest))}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    add_argument(parser)
    parser.add_argument('--manifest', type=Path, required=True, help='private JSON {role: path}')
    parser.add_argument('--output', type=Path)
    args = parser.parse_args()
    try:
        manifest = json.loads(args.manifest.read_text())
        base = args.manifest.resolve().parent
        record = verify_manifest(args.source_set, {key: base / value for key, value in manifest.items()})
        encoded = json.dumps(record, indent=1) + '\n'
        if args.output:
            with args.output.open('x') as stream:
                stream.write(encoded)
        else:
            sys.stdout.write(encoded)
    except (OSError, ValueError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')


if __name__ == '__main__':
    main()
