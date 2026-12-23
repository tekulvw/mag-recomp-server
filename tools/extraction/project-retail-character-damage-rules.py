#!/usr/bin/env python3
"""Project original selected-mode friendly fire into a source-bound worker profile."""
import argparse
import hashlib
import json
import math
from pathlib import Path
import runpy
import sys

TOOLS = Path(__file__).resolve().parent
sys.path.insert(0, str(TOOLS))
import source_sets  # noqa: E402
# Game-property pins of build-retail-spawn-catalog.py, by source set.
BUILDER_SETS = {source_sets.V1: 'v1', source_sets.V212: 'v212'}
# The worker's numbers for the 2.12 add-on modes, which the shared spawn builder does not project.
ADDON_MODES = {4: 'GameType_96_Sabotage', 5: 'GameTypeInterdiction'}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def project_rules(rules, source, spawn, spawn_sha256, game_sha256, level_name=None):
    """`level_name` (2.12): `rules` is that level's own table. The spawn catalog is then bound by
    hash, map, mode and starting score; the rules source it recorded is not trusted, since 2.12
    catalogs may name the first level's copy or another build's settings."""
    require(len(spawn['maps']) == 1 and type(spawn['match_profile']['game_type']) is int
            and spawn['match_profile']['game_type'] in (0, 1, 2, 3, *ADDON_MODES), 'Invalid selected mode')
    if level_name is None:
        provenance = json.loads(spawn['source'])['game_rules_source']
        require(all(provenance[key] == source[key] for key in ('sha256', 'rules_json_pointer')),
                'Rules source mismatch')
    else:
        require(spawn['maps'][0]['name'] == level_name, 'Rules level differs from the spawn map')
        teams = 3 if spawn['match_profile']['game_type'] == 4 else 2
        require(spawn['match_profile'].get('maximum_points')
                == [rules.get(f'StartingPointsTeam{team}') for team in range(teams)],
                'Spawn starting score differs from the level rules')
    value = rules['FriendlyFireDamageMultiplier']
    require(type(value) in (int, float) and math.isfinite(value) and 0 <= value <= 100,
            'Unsupported friendly fire multiplier')
    provenance = dict(spawn_catalog_sha256=spawn_sha256,
                      game_archive_sha256=game_sha256, rules_member_sha256=source['sha256'],
                      json_pointer=source['rules_json_pointer'] + '/FriendlyFireDamageMultiplier')
    if level_name is not None:
        provenance['level_name'] = level_name
    return dict(schema_version=1, application_id=20231, map_name=spawn['maps'][0]['name'],
                game_type=spawn['match_profile']['game_type'], friendly_fire_multiplier=value,
                provenance=provenance)


def settings_sha256(builder, source_set):
    """The pinned gameproperties.zpr member of the set's game archive (the spawn builder's pins)."""
    return builder['V212_SETTINGS_SHA256' if source_set == source_sets.V212 else 'SETTINGS_SHA256']


def project(game_path, spawn_raw, source_set):
    """v1.0 reads the mode's table; 2.12 reads the spawn map's own level table (2.12 keeps one
    copy per level, and each row must name its own). The game archive must be the set's own."""
    builder = runpy.run_path(str(TOOLS / 'build-retail-spawn-catalog.py'))
    build = BUILDER_SETS[source_set]
    original = game_path.read_bytes()
    source_sets.check(source_set, 'game_archive', original)
    archive = builder['extractor']().Psarc(original)
    member = '/run/mag/ps3/settings/gameproperties.zpr'
    raw = archive.extract(archive.names.index(member) + 1)
    spawn = json.loads(spawn_raw)
    mode = spawn['match_profile']['game_type']
    modes = {value: key for key, value in builder['MODES'].items()}
    if build == 'v212':
        modes.update(ADDON_MODES)
    require(type(mode) is int and mode in modes, 'Unsupported selected mode')
    level = spawn['maps'][0]['name'] if build == 'v212' else None
    _, source = builder['original_rules'](raw, modes[mode], level, settings_sha256(builder, source_set))
    literal = runpy.run_path(str(TOOLS / 'extract-item-catalog.py'))
    rules = literal['normalize'](literal['Parser'](raw.decode(), member).parse())
    for key in source['rules_json_pointer'].split('/')[1:]:
        rules = rules[key]
    return project_rules(rules, source, spawn, sha(spawn_raw), sha(original), level)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('game-archive', 'spawn-catalog', 'output'):
        parser.add_argument('--' + name, type=Path, required=True)
    source_sets.add_argument(parser)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    try:
        output = args.output.resolve()
        require(not output.is_relative_to(TOOLS.parents[1]) and output not in {
            path.resolve() for path in (args.game_archive, args.spawn_catalog)
        }, 'Output must be outside the source checkout and inputs')
        raw = args.spawn_catalog.read_bytes()
        require(len(raw) <= 1_048_576, 'Spawn input exceeds bound')
        encoded = (json.dumps(project(args.game_archive, raw, args.source_set), indent=2, allow_nan=False) + '\n').encode()
        if args.check:
            require(output.read_bytes() == encoded, 'Character damage rules differ')
        else:
            with output.open('xb') as stream:
                stream.write(encoded)
        print(json.dumps({'output_sha256': sha(encoded)}))
    except (KeyError, TypeError, ValueError, OSError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')


if __name__ == '__main__':
    main()
