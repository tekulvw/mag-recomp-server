#!/usr/bin/env python3
"""Read each 2.12 objective's trigger array from raw pool census snapshots, offline.

The lab census observer (mag-recomp `docs/v212-pool-census.md`) lists, for every live objective
(family 13), each word of the element, or of a buffer an element word points to, that points to a
trigger object, with the trigger's body. Most of those are not the objective's: its element is close
to other objects on the heap, and the scan reads past the buffers it follows. A reader that picks an
array by its number of hits can therefore take a trigger of the neighbouring objective.

The rule is the element's layout in the 2.12 engine (mag-recomp `docs/v212-pool-census.md`: constructor
0x4fde44, append 0x4fa658, counted at 0x4fdfe8 and 0x4fe3f0). The objective holds its triggers in a
vector of pointers: begin at element offset 404, end at 408, end of storage at 412, so there are
(end - begin) / 4 of them. Its entries are the recorded pointers with `offset` 404 and `depth` 1; every
index below the count must be there, and everything else is ignored. The bounds are read from the raw
element body; a newer observer also gives the count (`trigger_array`), which must agree. Each trigger is
named by the token at +20 of its body, and its body names its owner at +172 (the objective's object ID,
stored when it attaches). An entry whose owner is another objective stops the run, so an over-read
cannot pass here even without authored data.

Every snapshot given for a label must read the same arrays. The output (`mag_v212_census_trigger_order`,
schema 2) lists the snapshots by SHA-256, so the joiner (`--trigger-order`) can require that a row's
normalised files came from the same captures; the joiner compares the arrays with the authored triggers.
Runtime captures are private: this tool reads them and writes only identities.
"""
import argparse
import json
from pathlib import Path
import runpy
import sys

ROOT = Path(__file__).resolve().parents[2]
JOIN = runpy.run_path(str(ROOT / 'tools/extraction/join-v212-pool-census.py'))
require, sha, hex32, parse = JOIN['require'], JOIN['sha'], JOIN['hex32'], JOIN['parse']
ENGINE_SHA = JOIN['ENGINE_SHA']
SNAPSHOT_FORMAT = 'mag_v212_pool_census'
OBJECTIVE = 13
ARRAY_OFFSET, ARRAY_DEPTH = 404, 1  # the objective element's trigger vector: begin, end, end of storage
MAXIMUM_TRIGGERS = 64  # the observer records at most this many entries
TRIGGER_VTABLE = 0x01567ce8  # ClientObjectiveTrigger, the body's first word
TRIGGER_NAME, TRIGGER_OWNER = 20, 172  # body offsets: name token, owning objective's object ID
RULE = {'element_offset': ARRAY_OFFSET, 'depth': ARRAY_DEPTH, 'entries': 'index 0 to (end - begin) / 4, end at element offset 408',
        'trigger_name_offset': TRIGGER_NAME, 'trigger_owner_offset': TRIGGER_OWNER}


def word(body, offset):
    return int.from_bytes(body[offset:offset + 4], 'big')


def trigger_count(row, label):
    """The number of triggers the objective's own vector holds."""
    body, given = bytes.fromhex(row.get('prefix_hex') or ''), row.get('trigger_array')
    counts = []
    if len(body) >= ARRAY_OFFSET + 12:
        begin, end, storage = (word(body, ARRAY_OFFSET + 4 * i) for i in range(3))
        require(begin <= end <= storage and (end - begin) % 4 == 0 and (begin != 0 or end == 0),
                f'{label}: invalid trigger array bounds')
        counts.append((end - begin) // 4)
    if given is not None:
        require(given.get('error') is None and given.get('offset') == ARRAY_OFFSET and type(given.get('count')) is int,
                f'{label}: the observer could not read the trigger array')
        counts.append(given['count'])
    require(counts, f'{label}: no trigger array bounds (raw mode needed)')
    require(len(set(counts)) == 1, f'{label}: the observer count differs from the element body')
    require(0 <= counts[0] <= MAXIMUM_TRIGGERS, f'{label}: too many triggers to be recorded')
    return counts[0]


def objective_triggers(row, label):
    """The trigger name tokens of one raw objective row, in array order."""
    require(isinstance(row.get('triggers'), list),
            f'{label}: no recorded trigger pointers (a census build before mag-recomp #565)')
    entries = {}
    for hit in row['triggers']:
        if hit['offset'] == ARRAY_OFFSET and hit['depth'] == ARRAY_DEPTH:
            require(hit['index'] not in entries, f'{label}: two trigger pointers at one array index')
            entries[hit['index']] = hit
    names = []
    for index in range(trigger_count(row, label)):
        require(index in entries, f'{label}: array entry {index} was not recorded')
        body = bytes.fromhex(entries[index].get('object_hex') or '')
        require(len(body) >= TRIGGER_OWNER + 4, f'{label}: trigger body not captured (raw mode needed)')
        require(word(body, 0) == TRIGGER_VTABLE, f'{label}: array entry {index} is not a trigger')
        require(word(body, TRIGGER_OWNER) == int(row['object_id'], 16),
                f'{label}: array entry {index} belongs to objective ID 0x{word(body, TRIGGER_OWNER):08x}')
        names.append(f'0x{word(body, TRIGGER_NAME):08x}')
    require(len(set(names)) == len(names), f'{label}: a trigger repeats in the array')
    return names


def load_snapshot(raw, name):
    """(label, {objective token: [trigger tokens]}) of one raw snapshot; None without objectives."""
    snap = parse(raw, name)
    require(snap.get('format') == SNAPSHOT_FORMAT and snap.get('schema_version') == 1,
            f'{name}: not a {SNAPSHOT_FORMAT} schema 1 snapshot')
    require((snap.get('image') or {}).get('elf_sha256') == ENGINE_SHA, f'{name}: snapshot names another engine image')
    require(isinstance(snap.get('label'), str) and snap['label'], f'{name}: snapshot has no label')
    families = [family for family in snap['families'] if family['type'] == OBJECTIVE and family.get('configured')]
    if not families or not families[0].get('rows'):
        return None  # a front-end or loading snapshot
    require(len(families) == 1 and not families[0].get('errors'), f'{name}: unreadable objective family')
    result = {}
    for row in families[0]['rows']:
        token = hex32(row['token'], f'{name} token')
        require(token not in result, f'{name}: duplicate objective token {token}')
        result[token] = objective_triggers(row, f'{name} objective {token}')
    return snap['label'], result


def decode(snapshot_raws):
    orders, snapshots = {}, []
    for name, raw in snapshot_raws:
        loaded = load_snapshot(raw, name)
        if loaded is None:
            continue
        label, order = loaded
        first = orders.setdefault(label, order)
        different = sorted(token for token in set(first) | set(order) if first.get(token) != order.get(token))
        require(not different, f'{name}: trigger arrays differ from another snapshot of {label}: '
                               + ', '.join(different[:4]))
        snapshots.append({'file': name, 'sha256': sha(raw), 'label': label})
    require(snapshots, 'no snapshot holds objectives')
    require(len({row['sha256'] for row in snapshots}) == len(snapshots), 'the same snapshot twice')
    return {'format': 'mag_v212_census_trigger_order', 'schema_version': 2, 'engine_sha256': ENGINE_SHA,
            'rule': RULE, 'snapshots': sorted(snapshots, key=lambda row: row['sha256']), 'orders': orders}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--snapshot', type=Path, action='append', required=True,
                        help='raw pool-census-NNN.json recorded in raw mode for family 13 (repeatable)')
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    try:
        output = args.output.resolve()
        require(not output.is_relative_to(ROOT), 'output must be outside the public checkout')
        result = decode([(path.name, path.read_bytes()) for path in args.snapshot])
        with output.open('x') as stream:
            stream.write(json.dumps(result, indent=1, sort_keys=True) + '\n')
        print(json.dumps({'output': str(output), 'snapshots': len(result['snapshots']),
                          'labels': sorted(result['orders'])}))
    except (OSError, ValueError, KeyError, TypeError) as error:
        parser.exit(1, f'{parser.prog}: {type(error).__name__}: {error}\n')


if __name__ == '__main__':
    main()
