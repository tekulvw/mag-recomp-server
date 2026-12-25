#!/usr/bin/env python3
"""Place existing retail neutral meshes using bound compiled collision records.

Static export by default. Parent attachments require an explicit, source-bound
reference-pose export; those outputs never certify a physics region. As an
explicit alternative, animated instances attached to parents can be excluded as
dynamic collision, and records whose collision resource no shipped archive
contains can be excluded as unshipped; each exclusion is recorded in the world
provenance.
"""
import argparse
import collections
import gzip
import json
import math
from pathlib import Path
import struct

from archive import Psarc
from world import decode_collision_record, bake_vertex, nondegenerate_triangles
from retail_terrain import BUILDS, ROOT, MAP, TERRAIN, V1_BUILD, module, require, sha, native_proof
from retail_placement import verify_placement


ANIMATED_CLASS = 'AnimatedObjectProperties'
DYNAMIC_REASON = ('animated instance attached to a parent; its collision moves with the parent and is '
                  'dynamic, outside initial compiled static geometry')


UNSHIPPED_REASON = ('compiled record references a collision resource whose token occurs in no shipped '
                    'archive outside the referencing level CLV; there is no geometry to place')


def has_parent(bound_packs):
    return any(pack['resource_binding']['parent_token'] != '00000000' for pack in bound_packs)


def dynamic_exclusions(records, packs, member_sha256):
    """Split animated parent-attached compiled records from static ones.

    Only instances whose authored definition class is animated are excluded;
    any other parented collision still needs a reference-pose export.
    """
    kept, excluded = [], []
    for record in records:
        token = record['placement']['token']
        bound = packs.get(token, [])
        if not has_parent(bound):
            kept.append(record)
            continue
        require(record.get('definition_class') == ANIMATED_CLASS,
                'parented collision on a non-animated instance cannot be excluded as dynamic')
        excluded.append(dict(
            instance_id=f"compiled:{record['collision_offset']:x}", instance_name=record['name'],
            instance_properties_offset=record['instance_properties_offset'],
            collision_offset=record['collision_offset'], record_sha256=record['placement']['sha256'],
            definition_class=ANIMATED_CLASS, resource_token=token,
            resource_member_sha256=sorted(member_sha256[token]),
            packfile_sha256=sorted({pack['source_sha256'] for pack in bound}),
            parent_tokens=sorted({pack['resource_binding']['parent_token'] for pack in bound
                                  if pack['resource_binding']['parent_token'] != '00000000'}),
            reason=DYNAMIC_REASON))
    return kept, excluded


def exclusion_provenance(excluded):
    """Provenance lines naming every excluded dynamic instance."""
    if not excluded:
        return []
    lines = [f'Dynamic exclusions: {len(excluded)} animated parent-attached compiled instances are omitted '
             'as moving collision; every other present compiled record resolves.']
    for row in excluded:
        lines.append(
            f"Dynamic exclusion {row['instance_id']}: instance {row['instance_name']}, "
            f"class {row['definition_class']}, resource {row['resource_token']}, "
            f"resource member SHA256 {','.join(row['resource_member_sha256'])}, "
            f"packfile SHA256 {','.join(row['packfile_sha256'])}, "
            f"parents {','.join(row['parent_tokens'])}, reason: {row['reason']}")
    return lines


def token_occurrences(archives, tokens):
    """Members of each archive whose bytes contain any candidate resource token.

    ``archives`` holds ``(label, sha256, Psarc, referencing_member)`` rows; a hit in
    the referencing member (the level CLV that names the resource) is expected
    and ignored. Every member is read, so an unreadable member is refused rather
    than treated as absent.
    """
    needles = {token: bytes.fromhex(token) for token in tokens}
    hits = collections.defaultdict(list)
    for label, digest, archive, referencing in archives:
        for index, name in enumerate(archive.names, 1):
            data = archive.extract(index)
            if name == referencing:
                continue
            for token, needle in needles.items():
                if needle in data:
                    hits[token].append(f'{label}:{name}')
    return hits


def unshipped_exclusions(records, packs, archives):
    """Split compiled records whose resource no shipped archive contains.

    A record is excluded only when its resource token is unbound in the level
    manifest and its bytes occur in no member of any searched archive except the
    referencing CLV. A token present anywhere else (for example an unconverted
    resource) stays unresolved, so the export still refuses it.
    """
    candidates = sorted({r['placement']['token'] for r in records if r['placement']['token'] not in packs})
    hits = token_occurrences(archives, candidates)
    searched = sorted({digest for _, digest, _, _ in archives})
    kept, excluded = [], []
    for record in records:
        token = record['placement']['token']
        if token in packs or hits.get(token):
            kept.append(record)
            continue
        excluded.append(dict(
            instance_id=f"compiled:{record['collision_offset']:x}", instance_name=record['name'],
            instance_properties_offset=record['instance_properties_offset'],
            collision_offset=record['collision_offset'], record_sha256=record['placement']['sha256'],
            definition_class=record.get('definition_class'), resource_token=token,
            searched_archive_sha256=searched, reason=UNSHIPPED_REASON))
    return kept, excluded


def unshipped_provenance(excluded):
    """Provenance lines naming every compiled instance excluded as unshipped."""
    if not excluded:
        return []
    tokens = sorted({row['resource_token'] for row in excluded})
    lines = [f'Unshipped exclusions: {len(excluded)} compiled instances reference collision resources '
             f'{",".join(tokens)} found in no searched archive '
             f'(SHA256 {",".join(excluded[0]["searched_archive_sha256"])}) outside the referencing CLV; '
             'they are omitted with no geometry.']
    for row in excluded:
        lines.append(
            f"Unshipped exclusion {row['instance_id']}: instance {row['instance_name']}, "
            f"class {row['definition_class']}, resource {row['resource_token']}, "
            f"record SHA256 {row['record_sha256']}, reason: {row['reason']}")
    return lines


def static_region(lower, upper, provenance):
    require(len(lower) == len(upper) == 3 and all(math.isfinite(x) for x in lower + upper), 'nonfinite/invalid region')
    require(all(0 < upper[i] - lower[i] <= 128 for i in range(3)), 'invalid/unbounded region')
    return dict(min=lower, max=upper, ground_verified=True, obstacles_verified=True,
                provenance=['scope=initial_compiled_static_geometry',
                            'All present compiled map collision records resolve; existing terrain and static meshes included.',
                            'Dynamic/entity-created/moving collision is outside this capability; terrain holes remain query failures.'] + provenance)


def manifest_terrain_token(manifest):
    """Return the map manifest's single bound type1 terrain resource token."""
    tokens = {pack['resource_binding']['resource_name_token']
              for member in manifest['resource_members'] for pack in member['packfiles']
              if pack.get('resource_binding', {}).get('physics_type_raw') == 1}
    require(len(tokens) == 1, 'map manifest must bind exactly one type1 terrain resource')
    return tokens.pop()


def compiled_records(join, clv):
    records = []
    counts = collections.Counter()
    seen = set()
    for row in join['instances']:
        offset = int(row['instance_offset'], 16)
        require(offset not in seen and 12 <= offset < len(clv) - 12, 'duplicate/invalid instance offset')
        seen.add(offset)
        end = struct.unpack_from('>I', clv, offset + 4)[0]
        require(offset < end < len(clv) - 17 and sha(clv[offset-4:end]) == row['instance_sha256'], 'instance property source mismatch')
        require(struct.unpack_from('>I', clv, offset - 4)[0] == 7, 'unsupported property version')
        require(clv[end+8] == 1, 'unsupported embedded WorldGeometry presence')
        start = end + 9
        version, collision = struct.unpack_from('>II', clv, start)
        require(version == 0x10001 and start+8 < collision < len(clv), 'invalid compiled WorldGeometry boundary')
        placement = decode_collision_record(clv, collision)
        if placement is None:
            counts['compiled_absent'] += 1
            if row['collision_mesh_token'] != '00000000':
                counts['compiled_absent_with_authored_reference'] += 1
            continue
        require(placement['token'] == row['collision_mesh_token'], 'compiled/native instance resource token mismatch')
        counts['compiled_present'] += 1
        records.append(dict(name=row['name'], instance_properties_offset=offset,
                            definition_class=row.get('definition_class'),
                            world_geometry_offset=start,
                            collision_offset=collision, placement=placement))
    return records, dict(counts)


def load_meshes(pack, catalog, cache):
    entry = pack['neutral_output']
    key = entry['file']
    identity = (entry['sha256'], entry['decoded_sha256'], pack['source_sha256'])
    if key in cache:
        require(cache[key][0] == identity, 'conflicting cached neutral binding')
        return cache[key][1]
    path = (catalog / key).resolve()
    require(path.is_relative_to(catalog.resolve()), 'neutral path escapes catalog')
    compressed = path.read_bytes()
    require(sha(compressed) == entry['sha256'], 'neutral compressed hash mismatch')
    decoded = gzip.decompress(compressed)
    require(sha(decoded) == entry['decoded_sha256'], 'neutral decoded hash mismatch')
    value = json.loads(decoded)
    require(value['format'] == 'mag_collision_geometry' and value['schema_version'] == 1
            and value['packfile_sha256'] == pack['source_sha256'] and value['primitives'] == [], 'wrong neutral geometry schema/binding')
    for mesh in value['meshes']:
        require(mesh['coordinate_space'] == 'collision_shape_local' and mesh['extrusion_xyz'] == [0, 0, 0]
                and mesh['collision_margin'] == 0, 'unproved shape transform/extrusion/margin')
    cache[key] = (identity, value['meshes'])
    return value['meshes']


def export(args):
    require(not args.output.exists(), 'refusing existing output')
    map_name = getattr(args, 'map_name', None) or MAP
    terrain_token = getattr(args, 'terrain_token', None)
    terrain_proof = native_proof(args.terrain_proof, args.retail_elf, map_name=map_name)
    placement_proof = verify_placement(args.placement_proof, args.retail_elf)
    manifest_bytes = args.map_manifest.read_bytes()
    manifest = json.loads(manifest_bytes)
    require(manifest['build'] in BUILDS and manifest['map'] == map_name, 'wrong retail map')
    require(terrain_proof['build'] == manifest['build'] == placement_proof.get('build', V1_BUILD),
            'proofs and map manifest name different builds')
    if terrain_token is None:
        # The existing target keeps its pinned token; other maps take the
        # manifest's single source-bound type1 terrain resource.
        terrain_token = TERRAIN if map_name == MAP else manifest_terrain_token(manifest)
    require(len(terrain_token) == 8 and all(c in '0123456789abcdef' for c in terrain_token),
            'terrain token must be eight lowercase hexadecimal digits')
    join_bytes = args.instance_join.read_bytes()
    join = json.loads(gzip.decompress(join_bytes))
    require(join['build'] == manifest['build'] and join['map'] == map_name, 'wrong instance join')
    archive_bytes = args.archive.read_bytes()
    require(sha(archive_bytes) == join['source']['archive_sha256'] == manifest['source']['archive_sha256'], 'original map archive mismatch')
    archive = Psarc(archive_bytes)
    clv = archive.extract(archive.names.index(join['source']['clv_member']) + 1)
    require(sha(clv) == join['source']['clv_sha256'], 'compiled source CLV mismatch')
    import instance_linkage
    regenerated = instance_linkage.inspect(archive_bytes, {}, {}, manifest['build'], map_name, None)
    require(join['instances'] == regenerated['instances'], 'external instance join differs from complete source regeneration')
    records, counts = compiled_records(join, clv)
    native = module('compiled_native_zrb', Path(__file__).with_name('zrb_records.py'))
    packs = collections.defaultdict(list)
    member_sha256 = collections.defaultdict(set)
    for member in manifest['resource_members']:
        bound = [p for p in member['packfiles'] if p.get('resource_binding') and p.get('neutral_output')]
        if not bound:
            continue
        raw = archive.extract(archive.names.index(member['member']) + 1)
        require(sha(raw) == member['sha256'] and len(raw) == member['bytes'], 'retained resource member mismatch')
        parsed = native.parse(raw, retail13_compat=True)
        actual = {p['offset']: (r, p) for r in parsed['records'] for p in r.get('packfiles', [])}
        for pack in bound:
            binding = pack['resource_binding']
            require(binding['source_offset'] in actual, 'unowned collision pack')
            resource, source = actual[binding['source_offset']]
            require(binding['resource_name_token'] == resource['name_token'] and binding['physics_type_raw'] == resource['physics_resource_type'], 'native resource token/type mismatch')
            require(binding['physics_type_raw'] in (0, 1), 'unsupported resource type')
            for key, source_key in [('source_offset', 'offset'), ('source_bytes', 'bytes'), ('parent_token', 'parent_token'),
                                    ('collision_tag_raw', 'collision_tag'), ('material_indices', 'material_indices'),
                                    ('declared_packfile_sha256', 'sha256')]:
                require(binding[key] == source[source_key], 'native pack binding mismatch:' + key)
            require(pack['source_sha256'] == source['sha256'] and pack['unsupported_collision_objects'] == 0
                    and sha(raw[source['offset']:source['offset']+source['bytes']]) == source['sha256'], 'partial/unverified source pack')
            packs[binding['resource_name_token']].append(pack)
            member_sha256[binding['resource_name_token']].add(member['sha256'])
    require(terrain_token in packs and all(p['resource_binding']['physics_type_raw'] == 1 for p in packs[terrain_token]), 'terrain binding absent')
    unshipped = []
    if getattr(args, 'exclude_unshipped_resources', False):
        shipped = getattr(args, 'shipped_archive', None) or []
        require(shipped, '--exclude-unshipped-resources requires at least one --shipped-archive')
        searched = [('level', sha(archive_bytes), archive, join['source']['clv_member'])]
        for path in shipped:
            data = path.read_bytes()
            searched.append((path.name, sha(data), Psarc(data), None))
        records, unshipped = unshipped_exclusions(records, packs, searched)
    excluded = []
    root_output = getattr(args, 'animated_root_packs', None)
    if root_output is not None:
        require(getattr(args, 'exclude_animated_parented', False),
                '--animated-root-packs requires --exclude-animated-parented')
        require(not root_output.exists(), 'refusing existing animated root pack output')
    if getattr(args, 'exclude_animated_parented', False):
        require(not getattr(args, 'reference_pose', False),
                'dynamic exclusion and reference-pose export are mutually exclusive')
        before = {record['collision_offset']: record for record in records}
        records, excluded = dynamic_exclusions(records, packs, member_sha256)
    parented = any(has_parent(packs.get(record['placement']['token'], [])) for record in records)
    resolver = None
    if parented:
        require(getattr(args, 'reference_pose', False) and getattr(args, 'parent_proof', None),
                'parented collision requires --reference-pose and --parent-proof; live animation is not reconstructed')
        require(args.physics_region_min is None and args.physics_region_max is None,
                'reference-pose attachments cannot certify a physics region')
        from retail_parents import ParentResolver, verify_native_proof
        resolver = ParentResolver(archive, clv, verify_native_proof(args.parent_proof, args.retail_elf))
    instances, bindings, missing, removed = [], [], [], []
    cache = {}
    def add(name, resource, placement, record=None):
        for ordinal, pack in enumerate(packs[resource]):
            parent_matrix = None
            if pack['resource_binding']['parent_token'] != '00000000':
                require(resolver is not None and record is not None,
                        'parented terrain or unbound parent is unsupported')
                parent_matrix = resolver.resolve(record, pack)
            for index, mesh in enumerate(load_meshes(pack, args.catalog, cache)):
                if parent_matrix is not None:
                    from retail_parents import bake_parent_vertex
                    vertices = [bake_parent_vertex(v, parent_matrix) for v in mesh['vertices_xyz']]
                else:
                    vertices = [bake_vertex(v, placement) for v in mesh['vertices_xyz']] if placement else mesh['vertices_xyz']
                identity = f'{name}:pack-{ordinal}:mesh-{index}'
                triangles, deleted = nondegenerate_triangles(vertices, mesh['triangles'])
                if deleted:
                    removed.append(dict(instance_id=identity, source_triangle_indices=deleted))
                if triangles:
                    instance = dict(id=identity, vertices_xyz=vertices, triangles=triangles)
                    material = mesh.get('subpart_index')
                    indices = pack['resource_binding']['material_indices']
                    if placement is None:
                        instance['terrain_material'] = True
                    elif material is not None and material < len(indices):
                        instance['material_index'] = indices[material]
                    instances.append(instance)
    for record in records:
        placement = record['placement']
        token = placement['token']
        require(token != terrain_token, 'terrain unexpectedly embedded as placed collision')
        if token not in packs:
            missing.append(dict(collision_offset=record['collision_offset'], token=token))
            continue
        require(all(p['resource_binding']['physics_type_raw'] == 0 for p in packs[token]), 'compiled resource is not ordinary type0')
        add(f"compiled:{record['collision_offset']:x}", token, placement, record)
        bindings.append(dict(collision_offset=record['collision_offset'], resource_token=token,
                             record_sha256=placement['sha256'], matrix=placement['matrix'], scale_already_in_matrix=placement['scale']))
    add('terrain:' + terrain_token, terrain_token, None)
    require(not missing, 'unresolved compiled resources; cannot silently omit initial static obstacles')
    terrain_bytes = (json.dumps(terrain_proof, indent=2)+'\n').encode()
    placement_bytes = (json.dumps(placement_proof, indent=2)+'\n').encode()
    unknowns = ['scope=initial_compiled_static_geometry; later destructible/moving/disabled state is not synchronized.',
                'Material/filter semantics remain unvalidated; development queries treat these triangles as opaque.',
                'Other entity-created collision and global dynamic resources are outside this adapter.',
                'Live bot physics and obstacle alignment remain unaccepted.']
    scope = 'initial_compiled_static_geometry'
    if excluded:
        unknowns.append('Excluded animated parent-attached collision is absent; its current pose and '
                        'blocking are not represented and need dynamic collision support.')
    if unshipped:
        unknowns.append('Excluded unshipped-resource instances are absent; the shipped game has no geometry '
                        'for them, and whether the original runtime creates any collision there is unknown.')
    if resolver is not None:
        scope = 'compiled_reference_pose'
        unknowns[0] = 'scope=compiled_reference_pose; parent attachments use frozen compiled poses, not current animation.'
        unknowns.append('Reference-pose output has no verified physics regions and cannot establish current collision authority.')
    provenance = [f'Original CLV SHA256 {sha(clv)}', f'Existing map catalog SHA256 {sha(manifest_bytes)}',
                  f'Existing instance join SHA256 {sha(join_bytes)}', f'Externally supplied terrain proof SHA256 {sha(terrain_bytes)}',
                  f'Externally supplied placement proof SHA256 {sha(placement_bytes)}',
                  'Final compiled collision matrices; no authored Euler/SnapToTerrain or second scale application.']
    provenance.extend(exclusion_provenance(excluded))
    provenance.extend(unshipped_provenance(unshipped))
    regions = []
    if args.physics_region_min is not None or args.physics_region_max is not None:
        require(args.physics_region_min is not None and args.physics_region_max is not None, 'require both region bounds')
        regions.append(static_region(args.physics_region_min, args.physics_region_max, provenance))
    if resolver is not None:
        provenance.append('Parent tokens resolved through typed retail hierarchy nodes; child-to-root transforms applied once; native collision quaternion extraction modeled before compiled shape scale.')
    world = dict(format='mag_collision_world', schema_version=1, coordinate_space='world',
                 metadata=dict(map_name=map_name, build=manifest['build'], coverage='provisional',
                               physics_regions=regions, provenance=provenance, unknowns=unknowns), instances=instances)
    world_bytes = (json.dumps(world, separators=(',', ':'), allow_nan=False)+'\n').encode()
    require(len(world_bytes) <= 64*1024*1024, 'world exceeds existing loader default bytes')
    report = dict(schema='mag_retail_compiled_reuse_v1', map=map_name, counts=counts,
                  scope=scope, physics_regions=regions,
                  compiled_joined=len(bindings), instances=len(instances), triangles=sum(len(i['triangles']) for i in instances),
                  world_bytes=len(world_bytes), world_sha256=sha(world_bytes), missing_resources=missing,
                  bindings=bindings, exact_zero_area_removals=removed,
                  geometry_files={k: list(v[0]) for k, v in cache.items()}, unknowns=unknowns)
    if excluded:
        report['dynamic_exclusions'] = excluded
    if unshipped:
        report['unshipped_exclusions'] = unshipped
    if resolver is not None:
        report['parent_resolution'] = resolver.report()
    args.output.mkdir(parents=True)
    (args.output/'world.json').write_bytes(world_bytes)
    if root_output is not None:
        export_animated_root_packs(root_output, excluded, before, packs, args.catalog, cache,
                                   map_name, manifest['build'], sha(world_bytes))
    (args.output/'terrain-native-proof.json').write_bytes(terrain_bytes)
    (args.output/'placement-native-proof.json').write_bytes(placement_bytes)
    (args.output/'assembly.json').write_text(json.dumps(report, separators=(',', ':'))+'\n')
    print(json.dumps({k: report[k] for k in ['counts', 'compiled_joined', 'instances', 'triangles', 'world_bytes', 'world_sha256']}))


def export_animated_root_packs(output, excluded, records, packs, catalog, cache, map_name, build,
                               world_sha256):
    """Write the root-attached packs of each excluded animated instance.

    An excluded instance's packs with no parent node stay at the instance's
    compiled placement while its animation moves only the attached nodes, so
    each is written as its own world-coordinate mesh, named by its content
    hash, for a runtime to place as standing collision. Attached packs stay
    omitted. The static world is unchanged.
    """
    output.mkdir(parents=True)
    rows = []
    for row in excluded:
        record = records[row['collision_offset']]
        for ordinal, pack in enumerate(packs[row['resource_token']]):
            binding = pack['resource_binding']
            if binding['parent_token'] != '00000000':
                continue
            instances = []
            for index, mesh in enumerate(load_meshes(pack, catalog, cache)):
                vertices = [bake_vertex(v, record['placement']) for v in mesh['vertices_xyz']]
                triangles, _ = nondegenerate_triangles(vertices, mesh['triangles'])
                if not triangles:
                    continue
                instance = dict(id=f"{row['instance_id']}:pack-{ordinal}:mesh-{index}",
                                vertices_xyz=vertices, triangles=triangles)
                material = mesh.get('subpart_index')
                if material is not None and material < len(binding['material_indices']):
                    instance['material_index'] = binding['material_indices'][material]
                instances.append(instance)
            require(instances, 'empty animated root pack')
            document = dict(format='mag_collision_world', schema_version=1, coordinate_space='world',
                            metadata=dict(map_name=map_name, build=build, coverage='provisional',
                                          provenance=['packfile_sha256=' + pack['source_sha256'],
                                                      f"root pack of {row['instance_id']} at its compiled placement"],
                                          unknowns=['Standing collision of an animated instance; attached '
                                                    'moving parts are omitted.']),
                            instances=instances)
            payload = (json.dumps(document, separators=(',', ':'), allow_nan=False) + '\n').encode()
            digest = sha(payload)
            (output / f'{digest}.json').write_bytes(payload)
            rows.append(dict(instance_id=row['instance_id'], instance_name=row['instance_name'],
                             resource_token=row['resource_token'], packfile_sha256=pack['source_sha256'],
                             neutral_sha256=digest, collision_tag=binding['collision_tag_raw'],
                             material_indices=binding['material_indices']))
    index = dict(schema='mag_animated_root_packs_v1', map=map_name, world_sha256=world_sha256, packs=rows)
    (output / 'index.json').write_text(json.dumps(index, indent=1) + '\n')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--archive', required=True, type=Path)
    parser.add_argument('--terrain-proof', required=True, type=Path)
    parser.add_argument('--placement-proof', required=True, type=Path)
    parser.add_argument('--retail-elf', required=True, type=Path)
    parser.add_argument('--map-manifest', required=True, type=Path)
    parser.add_argument('--instance-join', required=True, type=Path)
    parser.add_argument('--catalog', required=True, type=Path)
    parser.add_argument('--output', required=True, type=Path)
    parser.add_argument('--map-name', help='Retail map identity; defaults to the existing export target')
    parser.add_argument('--terrain-token', help='Source-bound type1 terrain token, eight lowercase hex digits; '
                        'defaults to the map manifest\'s single type1 terrain resource')
    parser.add_argument('--reference-pose', action='store_true', help='Allow frozen compiled parent poses without verified physics regions')
    parser.add_argument('--parent-proof', type=Path, help='Externally reviewed, ELF-bound retail parent witness')
    parser.add_argument('--exclude-animated-parented', action='store_true',
                        help='Omit animated parent-attached compiled instances as dynamic collision, '
                             'recording each exclusion; a physics region may then be declared')
    parser.add_argument('--exclude-unshipped-resources', action='store_true',
                        help='Omit compiled instances whose collision resource token occurs in no shipped '
                             'archive outside the referencing CLV, recording each exclusion')
    parser.add_argument('--shipped-archive', type=Path, action='append',
                        help='Further shipped archive searched for unshipped resources (repeatable; '
                             'the level archive is always searched)')
    parser.add_argument('--animated-root-packs', type=Path,
                        help='With --exclude-animated-parented: new directory for the excluded '
                             'instances\' root-attached packs as world-coordinate meshes')
    parser.add_argument('--physics-region-min', type=lambda s: [float(v) for v in s.split(',')])
    parser.add_argument('--physics-region-max', type=lambda s: [float(v) for v in s.split(',')])
    export(parser.parse_args())


if __name__ == '__main__':
    main()
