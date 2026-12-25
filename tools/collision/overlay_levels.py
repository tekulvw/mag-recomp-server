#!/usr/bin/env python3
"""Resolve one retail level's effective members from overlaid archives into a new PSARC.

2.12 does not ship new per-level archives: content patches carry level members at
the same /run/mag/ps3/levels/<map>/ paths as the disc's level archive, and the
newest archive wins per member. The overlay keeps disc resource blocks the patched
headers.zrb no longer references, and those stale blocks duplicate records, so by
default only the CLV, headers.zrb, globaldata blocks and the resource blocks that
headers.zrb references are kept; references no source ships are reported. Compressed blocks
are copied verbatim (no recompression), so the output is deterministic for the
same inputs. Writes PSARC 1.3, and optionally a maps manifest in the shape
extract-retail.py reads. Nothing is executed.

With --global-resources the same overlay is built for the main archive (the disc main archive and
the patches' /run/mag/ps3/global_resources/ members, newest winning): 2.12 hospital, hulk and
vehicle models live there.
"""
import argparse
import hashlib
import json
import mmap
import os
from pathlib import Path
import re
import struct
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
from archive import Psarc  # noqa: E402
from packfile import CollisionFormatError  # noqa: E402

LEVELS = '/run/mag/ps3/levels/'
GLOBAL_RESOURCES = '/run/mag/ps3/global_resources/'
REFERENCE = re.compile(rb'resource_blocks/([A-Za-z0-9_\-]+\.zrb)')


def require(condition, message):
    if not condition:
        raise CollisionFormatError(message)


def resolve(sources, map_name, referenced_only=True):
    """``sources`` are (label, Psarc) pairs, oldest first. Returns ordered {name: (Psarc, index)} and a report."""
    require(re.fullmatch(r'[a-z0-9_]+', map_name) is not None, 'invalid map name')
    prefix = LEVELS + map_name + '/'
    members, origin = {}, {}
    for label, archive in sources:
        for index, name in enumerate(archive.names):
            if name.startswith(prefix):
                members[name] = (archive, index + 1)
                origin[name] = label
    require(members, 'no members for this map in any source')
    headers = prefix + 'resource_blocks/headers.zrb'
    require(headers in members, 'map has no resource_blocks/headers.zrb')
    dropped, missing = [], []
    if referenced_only:
        archive, index = members[headers]
        refs = {prefix + 'resource_blocks/' + match.decode('ascii') for match in REFERENCE.findall(archive.extract(index))}
        # A reference no source ships stays unresolved, as it is for the client; it is reported, not invented.
        missing = sorted(ref.rsplit('/', 1)[-1] for ref in refs - set(members))
        kept = {}
        for name, value in members.items():
            block = '/resource_blocks/' in name
            leaf = name.rsplit('/', 1)[-1]
            if not block or name == headers or name in refs or leaf.startswith('globaldata'):
                kept[name] = value
            else:
                dropped.append(name)
        members = kept
    counts = {}
    for name in members:
        counts[origin[name]] = counts.get(origin[name], 0) + 1
    return members, dict(members=len(members), dropped_unreferenced=len(dropped), members_by_source=counts,
                         unresolved_references=missing)


def resolve_global(sources):
    """The effective global resources (the main archive): every member under
    /run/mag/ps3/global_resources/, newest source winning. Returns ordered {name: (Psarc, index)}
    and a report; nothing is dropped (global resources have no reference index)."""
    members, origin = {}, {}
    for label, archive in sources:
        for index, name in enumerate(archive.names):
            if name.startswith(GLOBAL_RESOURCES):
                members[name] = (archive, index + 1)
                origin[name] = label
    require(members, 'no global resources in any source')
    counts = {}
    for name in members:
        counts[origin[name]] = counts.get(origin[name], 0) + 1
    return members, dict(members=len(members), dropped_unreferenced=0, members_by_source=counts,
                         unresolved_references=[])


def write(path, members):
    """A PSARC 1.3 zlib archive whose member blocks are the sources' blocks, byte for byte."""
    names = list(members)
    blocks = {archive.block for archive, _ in members.values()}
    require(len(blocks) == 1, 'sources use different block sizes')
    block = blocks.pop()
    width = ((block - 1).bit_length() + 7) // 8
    listing = '\n'.join(names).encode('utf-8')
    listing_blocks = [listing[i:i + block] for i in range(0, len(listing), block)] or [b'']
    plan = [(None, None, len(listing), [len(chunk) for chunk in listing_blocks])]
    for name in names:
        archive, index = members[name]
        first, length, offset, count = archive.entries[index]
        plan.append((archive, index, length, archive.sizes[first:first + count]))
    total_blocks = sum(len(sizes) for *_, sizes in plan)
    toc = 32 + 30 * len(plan) + width * total_blocks
    entries, size_table, cursor, block_index = [], [], toc, 0
    for ordinal, (_, _, length, sizes) in enumerate(plan):
        digest = bytes(16) if ordinal == 0 else hashlib.md5(names[ordinal - 1].encode('utf-8')).digest()
        entries.append(digest + struct.pack('>I', block_index) + length.to_bytes(5, 'big') + cursor.to_bytes(5, 'big'))
        for size in sizes:
            size_table.append((0 if size == block else size).to_bytes(width, 'big'))
            cursor += size
            block_index += 1
    with open(path, 'xb') as output:
        output.write(struct.pack('>4sI4sIIIII', b'PSAR', 0x10003, b'zlib', toc, 30, len(plan), block, 2))
        output.write(b''.join(entries) + b''.join(size_table))
        require(output.tell() == toc, 'table size mismatch')
        for chunk in listing_blocks:
            output.write(chunk)
        for archive, index, _, sizes in plan[1:]:
            first, length, offset, count = archive.entries[index]
            output.write(archive.data[offset:offset + sum(sizes)])


def file_sha(path):
    digest = hashlib.sha256()
    with open(path, 'rb') as handle:
        while chunk := handle.read(8 * 1024 * 1024):
            digest.update(chunk)
    return digest.hexdigest()


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    target = parser.add_mutually_exclusive_group(required=True)
    target.add_argument('--map', help='Retail map identity, e.g. mag_cosmodrome_final')
    target.add_argument('--global-resources', action='store_true',
                        help="the main archive's global resources instead of a level (--base: the disc main archive)")
    parser.add_argument('--base', type=Path, help="The disc's level (or main) archive (optional)")
    parser.add_argument('--patch', type=Path, action='append', required=True,
                        help='Content patch archive, oldest first (repeatable); later archives win')
    parser.add_argument('--output', type=Path, required=True, help='New overlay archive path')
    parser.add_argument('--manifest-output', type=Path, help='New maps manifest naming the overlay archive')
    parser.add_argument('--all-blocks', action='store_true', help='Keep unreferenced resource blocks too')
    args = parser.parse_args(argv)
    for path in (args.output, args.manifest_output):
        require(path is None or not path.exists(), 'refusing existing output: ' + str(path))
    paths = ([args.base] if args.base else []) + args.patch
    handles, sources, identities = [], [], []
    try:
        for path in paths:
            handle = open(path, 'rb')
            handles.append(handle)
            data = mmap.mmap(handle.fileno(), 0, access=mmap.ACCESS_READ)
            sources.append((path.name, Psarc(data)))
            identities.append(dict(archive=path.name, sha256=file_sha(path), bytes=os.path.getsize(path)))
        if args.global_resources:
            require(args.manifest_output is None, 'a maps manifest names a level overlay')
            members, report = resolve_global(sources)
        else:
            members, report = resolve(sources, args.map, referenced_only=not args.all_blocks)
        args.output.parent.mkdir(parents=True, exist_ok=True)
        temporary = Path(tempfile.mkdtemp(dir=args.output.parent)) / args.output.name
        try:
            write(temporary, members)
            check = Psarc(temporary.read_bytes())
            require(check.names == list(members), 'overlay listing mismatch')
            os.rename(temporary, args.output)
        finally:
            if temporary.exists():
                temporary.unlink()
            temporary.parent.rmdir()
    finally:
        for handle in handles:
            handle.close()
    digest = file_sha(args.output)
    result = dict(map=args.map or 'global_resources', output=str(args.output), sha256=digest, sources=identities,
                  referenced_only=not args.all_blocks and not args.global_resources, **report)
    if args.manifest_output:
        manifest = dict(schema_version=1, application_id=20231, maps=[dict(map=dict(map=args.map), source=dict(
            archive=args.output.name, archive_sha256=digest, overlay_sources=identities,
            referenced_only=not args.all_blocks))])
        with open(args.manifest_output, 'x') as output:
            output.write(json.dumps(manifest, indent=2) + '\n')
    print(json.dumps(result, indent=1))


if __name__ == '__main__':
    main()
