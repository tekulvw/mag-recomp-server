#!/usr/bin/env python3
"""Find each 2.12 objective's trigger order in raw pool census snapshots, offline.

The lab census observer (mag-recomp `docs/v212-pool-census.md`) can record the first bytes of every
element of selected families (`prefix_hex`) and each element's own handle (`fields.handle`, the
big-endian u32 `index << 16 | salt` at +4). Objective triggers are their own entities; no trigger
handle array is known statically in the objective element. This tool looks for one in the data:

1. **Objective bodies.** In each objective (family 13) body, the aligned big-endian u32 words equal
   to the handle of a trigger element of the same snapshot. If every objective's hits sit at one
   common start offset with one common stride, in every snapshot given, and each objective's hits
   name exactly its authored 2.12 triggers, the hit order is the trigger order.
2. **Trigger bodies** (otherwise). In each trigger body, the word equal to an objective's handle.
   One common offset across all triggers gives the trigger -> objective link, which is reported
   as evidence; it gives no order.

The trigger family is the census family whose tokens are the authored 2.12 trigger tokens. The
result is emitted only when consistent; otherwise the order stays null and the evidence says why.
Runtime captures are private; this tool reads them and writes only identities and offsets.
"""
import argparse
import json
from pathlib import Path
import re
import runpy
import sys

ROOT = Path(__file__).resolve().parents[2]
JOIN = runpy.run_path(str(ROOT / 'tools/extraction/join-v212-pool-census.py'))
require, sha, hex32 = JOIN['require'], JOIN['sha'], JOIN['hex32']
ENGINE_SHA = JOIN['ENGINE_SHA']
SNAPSHOT_FORMAT = 'mag_v212_pool_census'
OBJECTIVE = 13
SNAPSHOT_LIMIT = 64 * 1024**2


def label_map(label):
    """The map named in a census label (`<mode>/<map>/<profile>[/...]`)."""
    names = [part for part in (label or '').split('/') if re.fullmatch(r'mag_[a-z0-9_]+_final', part)]
    require(len(names) == 1, f'census label {label!r} names no single map')
    return names[0]


def load_snapshot(raw, name):
    """{family: {slot: {token, handle, body}}} of one raw snapshot, plus its label."""
    require(len(raw) <= SNAPSHOT_LIMIT, f'{name}: snapshot exceeds the size cap')
    snap = json.loads(raw)
    require(snap.get('format') == SNAPSHOT_FORMAT and snap.get('schema_version') == 1,
            f'{name}: not a {SNAPSHOT_FORMAT} schema 1 snapshot')
    require((snap.get('image') or {}).get('elf_sha256') == ENGINE_SHA, f'{name}: snapshot names another engine image')
    families = {}
    for family in snap.get('families', []):
        if not family.get('configured') or family.get('errors'):
            continue
        number = family['type']
        rows = {}
        for row in family.get('rows', []):
            handle = (row.get('fields') or {}).get('handle')
            body = bytes.fromhex(row['prefix_hex']) if row.get('prefix_hex') else None
            rows[row['slot']] = {'token': hex32(row['token'], f'{name} token'), 'handle': handle or None,
                                 'body': body}
        families[number] = rows
    return {'label': snap.get('label'), 'families': families, 'sha256': sha(raw), 'file': name}


def words(body):
    return [(offset, int.from_bytes(body[offset:offset + 4], 'big')) for offset in range(0, len(body) - 3, 4)]


def trigger_family(snapshots, triggers):
    """The family whose tokens are the authored trigger tokens, with per-family match counts."""
    counts = {}
    for snapshot in snapshots:
        for number, rows in snapshot['families'].items():
            matched = sum(1 for row in rows.values() if row['token'] in triggers)
            counts[number] = max(counts.get(number, 0), matched)
    best = sorted((count, number) for number, count in counts.items() if count)
    chosen = best[-1][1] if best and (len(best) == 1 or best[-1][0] > best[-2][0]) else None
    return chosen, {str(number): count for number, count in sorted(counts.items()) if count}


def objective_body_order(snapshots, family, authored_triggers):
    """Method 1. Returns ({label: {objective token: [trigger tokens]}}, evidence)."""
    layouts, orders, problems = set(), {}, []
    for snapshot in snapshots:
        triggers = {row['handle']: row['token'] for row in snapshot['families'].get(family, {}).values()
                    if row['handle']}
        objectives = snapshot['families'].get(OBJECTIVE, {})
        if not triggers or not objectives:
            problems.append(f'{snapshot["file"]}: no trigger or objective rows')
            continue
        order = {}
        for row in objectives.values():
            if row['body'] is None:
                problems.append(f'{snapshot["file"]}: objective {row["token"]} has no raw body')
                continue
            hits = [(offset, triggers[value]) for offset, value in words(row['body']) if value in triggers]
            expected = authored_triggers.get(row['token'])
            if sorted(token for _, token in hits) != sorted(expected or []):
                problems.append(f'{snapshot["file"]}: objective {row["token"]} body names '
                                f'{len(hits)} trigger handles, authored {len(expected or [])}')
                continue
            if hits:
                offsets = [offset for offset, _ in hits]
                strides = {b - a for a, b in zip(offsets, offsets[1:])}
                stride = None if not strides else strides.pop() if len(strides) == 1 else 'mixed'
                layouts.add((offsets[0], stride))
            order[row['token']] = [token for _, token in hits]
        label = snapshot['label']
        if label in orders and orders[label] != order:
            problems.append(f'{snapshot["file"]}: trigger order differs from another join of {label}')
        orders.setdefault(label, order)
    starts = {start for start, _ in layouts}
    strides = {stride for _, stride in layouts}
    evidence = {'layouts': sorted(([start, stride] for start, stride in layouts), key=str), 'problems': problems}
    strides.discard(None)
    consistent = (not problems and len(starts) == 1 and len(strides) <= 1 and 'mixed' not in strides
                  and bool(layouts))
    if consistent:
        evidence['offset'] = starts.pop()
        evidence['stride'] = strides.pop() if strides else None
    return (orders if consistent else None), evidence


def trigger_body_links(snapshots, family, authored_triggers):
    """Method 2. Trigger -> objective links from trigger bodies (no order), with evidence."""
    owner = {trigger: objective for objective, triggers in authored_triggers.items() for trigger in triggers}
    offsets, links, problems = set(), {}, []
    for snapshot in snapshots:
        objectives = {row['handle']: row['token'] for row in snapshot['families'].get(OBJECTIVE, {}).values()
                      if row['handle']}
        for row in snapshot['families'].get(family, {}).values():
            if row['body'] is None:
                problems.append(f'{snapshot["file"]}: trigger {row["token"]} has no raw body')
                continue
            hits = [(offset, objectives[value]) for offset, value in words(row['body']) if value in objectives]
            if len(hits) != 1:
                problems.append(f'{snapshot["file"]}: trigger {row["token"]} body names {len(hits)} objective handles')
                continue
            offset, objective = hits[0]
            offsets.add(offset)
            if owner.get(row['token']) not in (None, objective):
                problems.append(f'{snapshot["file"]}: trigger {row["token"]} links {objective}, '
                                f'authored {owner[row["token"]]}')
            links[row['token']] = objective
    consistent = not problems and len(offsets) == 1
    return {'consistent': consistent, 'offsets': sorted(offsets), 'problems': problems,
            'links': dict(sorted(links.items())) if consistent else None}


def decode(snapshot_raws, authored_raws):
    snapshots = [load_snapshot(raw, name) for name, raw in snapshot_raws]
    maps = sorted({label_map(snapshot['label']) for snapshot in snapshots})
    authored_triggers, all_triggers = {}, set()
    for game_map in maps:
        model = JOIN['load_authored'](authored_raws, game_map)
        for token, entry in model['objectives'].items():
            authored_triggers[token] = entry['triggers'] or []
        all_triggers |= model['triggers']
    family, family_counts = trigger_family(snapshots, all_triggers)
    result = {'format': 'mag_v212_census_trigger_order', 'schema_version': 1, 'engine_sha256': ENGINE_SHA,
              'snapshots': sorted([snapshot['file'], snapshot['sha256']] for snapshot in snapshots),
              'maps': maps, 'trigger_family': family, 'trigger_token_matches': family_counts,
              'method': None, 'orders': None, 'evidence': {}}
    if family is None:
        result['evidence']['trigger_family'] = 'no single census family holds the authored trigger tokens'
        return result
    orders, evidence = objective_body_order(snapshots, family, authored_triggers)
    result['evidence']['objective_bodies'] = evidence
    if orders is not None:
        result.update(method='objective_body_handles', orders=orders)
        return result
    result['evidence']['trigger_bodies'] = trigger_body_links(snapshots, family, authored_triggers)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--snapshot', type=Path, action='append', required=True,
                        help='raw pool-census-NNN.json with prefix_hex for families 13 and the trigger family')
    parser.add_argument('--authored', type=Path, action='append', required=True, help='2.12 authored catalog')
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    try:
        output = args.output.resolve()
        require(not output.is_relative_to(ROOT), 'output must be outside the public checkout')
        result = decode([(path.name, path.read_bytes()) for path in args.snapshot],
                        [(str(path), path.read_bytes()) for path in args.authored])
        with output.open('x') as stream:
            stream.write(json.dumps(result, indent=1, sort_keys=True) + '\n')
        print(json.dumps({'output': str(output), 'method': result['method'],
                          'trigger_family': result['trigger_family']}))
    except (OSError, ValueError, KeyError, TypeError) as error:
        parser.exit(1, f'{parser.prog}: {type(error).__name__}: {error}\n')


if __name__ == '__main__':
    main()
