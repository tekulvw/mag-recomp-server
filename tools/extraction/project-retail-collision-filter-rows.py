#!/usr/bin/env python3
"""Project the 32 initial retail collision filter rows from a source set's engine.

Offline only. The engine's filter setup function enables layer pairs one call at a time
(two immediate layer arguments, then a call to one shared enable function). This tool reads
those pairs from the selected engine, requires every call to reach the same enable function,
and builds the rows: layer 0 collides with every layer, and each enabled pair sets both
directions. v1.0 uses its known setup place; 2.12 takes the setup and enable functions from a
v1.0 -> 2.12 native function map (tools/extraction/native-targets) and refuses a map whose
confidence for them is below medium. Only the rows, pairs and places are written.
"""
import argparse
import hashlib
import json
from pathlib import Path
import sys

TOOLS = Path(__file__).resolve().parent
sys.path.insert(0, str(TOOLS))
import native_matcher  # noqa: E402
import source_sets  # noqa: E402

V1_SETUP = 0x2fd558
LAYERS = 32
ACCEPTED = ('exact', 'high', 'medium')


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def enable_pairs(image, start, end):
    """(layer, layer, enable function) for every `li r4,A; li r5,B; bl F` in [start, end)."""
    words = image.words(start, end)
    pairs = []
    for index in range(len(words) - 2):
        first, second, call = words[index:index + 3]
        if first >> 16 == 0x3880 and second >> 16 == 0x38a0 and call & 0xfc000003 == 0x48000001:
            target = image.resolve(native_matcher.branch_target(call, start + 4 * (index + 2)))
            pairs.append((first & 0xffff, second & 0xffff, target))
    return pairs


def rows_from_pairs(pairs):
    require(pairs, 'No filter enable pairs')
    require(all(0 <= a < LAYERS and 0 <= b < LAYERS for a, b in pairs), 'Filter layer out of range')
    rows = [1] * LAYERS
    rows[0] = (1 << LAYERS) - 1
    for a, b in pairs:
        rows[a] |= 1 << b
        rows[b] |= 1 << a
    return rows


def function_place(mapping, name):
    rows = [row for row in mapping['functions'] if row['name'] == name]
    require(len(rows) == 1 and rows[0].get('v212'), f'Function map has no 2.12 place for {name}')
    require(rows[0]['confidence'] in ACCEPTED, f'Function map confidence for {name} is {rows[0]["confidence"]}')
    return rows[0]


def project(engine_raw, source_set, map_raw=None):
    engine = source_sets.check(source_set, 'engine', engine_raw)
    image = native_matcher.Image(engine_raw)
    provenance = {'source_set': source_set, 'retail_elf_sha256': engine}
    if source_set == source_sets.V212:
        require(map_raw is not None, '2.12 needs --native-map')
        mapping = json.loads(map_raw)
        require(mapping.get('format') == 'mag_native_function_map' and mapping['v212_elf_sha256'] == engine
                and mapping['v1_elf_sha256'] == source_sets.identity(source_sets.V1, 'engine'),
                'Function map was built for different engines')
        setup = function_place(mapping, 'collision.filter_setup')
        enable = function_place(mapping, 'collision.filter_enable')
        start = int(setup['v212']['start'], 16)
        require(image.function(start)[0] == start, 'Mapped setup is not a function start')
        expected_enable = int(enable['v212']['start'], 16)
        provenance.update(native_map_sha256=sha(map_raw), setup_confidence=setup['confidence'],
                          enable_confidence=enable['confidence'])
    else:
        require(map_raw is None, '--native-map is for the 2.12 source set')
        start, expected_enable = V1_SETUP, None
    bounds = image.function(start)
    found = enable_pairs(image, *bounds)
    targets = {target for _, _, target in found}
    require(len(targets) == 1, 'Filter pairs call more than one function')
    target = targets.pop()
    require(expected_enable is None or target == expected_enable,
            'Filter pairs do not call the mapped enable function')
    pairs = [[a, b] for a, b, _ in found]
    rows = rows_from_pairs([tuple(pair) for pair in pairs])
    provenance.update(setup_function=f'{bounds[0]:08x}', setup_bytes=bounds[1] - bounds[0],
                      enable_function=f'{target:08x}', projector_sha256=sha(Path(__file__).read_bytes()))
    return {'schema_version': 1, 'format': 'mag_retail_collision_filter_rows', 'application_id': 20231,
            'filter_rows': rows, 'enable_pairs': pairs, 'provenance': provenance,
            'limitations': ['Initial filter table only; later runtime filter changes are not modelled.',
                            'Rows assume the engine starts from layer 0 colliding with every layer.']}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source_sets.add_argument(parser)
    parser.add_argument('--retail-elf', type=Path, required=True)
    parser.add_argument('--native-map', type=Path, help='2.12 only: native_matcher.py output')
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    try:
        inputs = {args.retail_elf.resolve()} | ({args.native_map.resolve()} if args.native_map else set())
        require(args.output.resolve() not in inputs, 'Output must not replace an input')
        result = project(native_matcher.read_bounded(args.retail_elf), args.source_set,
                         args.native_map.read_bytes() if args.native_map else None)
        encoded = (json.dumps(result, indent=1) + '\n').encode()
        if args.check:
            require(args.output.read_bytes() == encoded, 'Filter rows differ from reproduction')
        else:
            with args.output.open('xb') as stream:
                stream.write(encoded)
        print(json.dumps({'output': str(args.output), 'sha256': sha(encoded), 'check': args.check}))
    except (OSError, KeyError, ValueError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')


if __name__ == '__main__':
    main()
