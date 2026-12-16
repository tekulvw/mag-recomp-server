#!/usr/bin/env python3
"""Derive a whole-world collision coverage sidecar from a completeness receipt.

`make-coverage-sidecar.py` records an operator's claim that a world represents
the ground and static obstacles in a region. This tool replaces that claim with
a check, and writes basis `source_verified`:

- The region is the f32 extent of every world vertex, padded like
  `make-coverage-sidecar.py --whole-world` (the same box a reference bake uses).
  `--bounds` narrows it to a box inside that extent (for a world too dense to
  bake whole); the reason is required and recorded.
- A receipt must show that the world holds the level's complete initial static
  geometry. Two receipt kinds are accepted:
  * a static root inventory (`--root-inventory`): one row for the world's map,
    whose mesh instances and source roots are exactly the world's instances and
    instance roots. Source meshes the inventory omits are listed in the
    provenance, so a reader sees what the box does not contain;
  * a compiled assembly report (`--assembly`) bound to the world's SHA-256, with
    initial static scope, no missing resources and the world's instance count.

Moving or later-state collision is outside both receipts, as it is outside the
world: the provenance says so. The tool reads no game files.
"""
import argparse
import hashlib
import json
from pathlib import Path
import runpy

HERE = Path(__file__).resolve().parent
PREPARE = runpy.run_path(str(HERE / 'prepare.py'))
MAKE = runpy.run_path(str(HERE / 'make-coverage-sidecar.py'))
require = PREPARE['require']
INVENTORY_SCHEMAS = {'mag_private_domination_source_root_inventory_v212'}
ASSEMBLY_SCHEMA = 'mag_retail_compiled_reuse_v1'
STATIC_SCOPE = 'initial_compiled_static_geometry'


def root_of(instance_id):
    """The source root an instance belongs to (`<root>:mesh-<n>`)."""
    return instance_id.rsplit(':mesh-', 1)[0]


def check_inventory(world, inventory, inventory_sha256):
    """Facts from a root inventory that covers exactly the world's instances."""
    require(isinstance(inventory, dict) and inventory.get('schema') in INVENTORY_SCHEMAS
            and isinstance(inventory.get('maps'), list), 'unsupported root inventory')
    map_name = world['metadata']['map_name']
    rows = [row for row in inventory['maps'] if isinstance(row, dict) and row.get('map') == map_name]
    require(len(rows) == 1, 'missing or ambiguous root inventory map row')
    row, = rows
    membership = row.get('source_membership')
    roots = row.get('root_inventory')
    require(isinstance(membership, dict) and isinstance(roots, list), 'invalid root inventory row')
    instances = world['instances']
    world_roots = {root_of(instance['id']) for instance in instances}
    inventory_roots = {root.get('root_id') for root in roots if isinstance(root, dict)}
    require(membership.get('mesh_instances') == len(instances), 'root inventory mesh count differs from the world')
    require(membership.get('source_roots') == len(roots) == len(inventory_roots), 'invalid root inventory roots')
    require(inventory_roots == world_roots, 'root inventory roots differ from the world instances')
    omitted = membership.get('source_meshes_omitted')
    require(isinstance(omitted, list) and len(omitted) <= 64
            and all(isinstance(o, dict) and isinstance(o.get('id'), str) for o in omitted),
            'invalid omitted source mesh list')
    facts = [f'root inventory {inventory_sha256} ({inventory["schema"]}): {len(roots)} source roots and '
             f'{len(instances)} mesh instances, exactly the world instances']
    clv = row.get('original_clv_sha256')
    if isinstance(clv, str):
        facts.append(f'level CLV {clv}')
    if omitted:
        listed = ', '.join(f'{o["id"]} ({o.get("source_triangles", "?")} source triangles)' for o in omitted)
        facts.append(f'source meshes the inventory omits (not in the world): {listed}')
    else:
        facts.append('no source mesh omitted')
    return facts


def check_assembly(world, world_sha256, assembly, assembly_sha256):
    """Facts from a compiled assembly report bound to the world bytes."""
    require(isinstance(assembly, dict) and assembly.get('schema') == ASSEMBLY_SCHEMA
            and assembly.get('scope') == STATIC_SCOPE, 'unsupported assembly report')
    require(assembly.get('world_sha256') == world_sha256, 'assembly report names another world')
    require(assembly.get('map') == world['metadata']['map_name'], 'assembly report names another map')
    require(assembly.get('missing_resources') == [], 'assembly report has missing resources')
    require(assembly.get('instances') == len(world['instances']), 'assembly instance count differs from the world')
    dynamic = assembly.get('dynamic_exclusions', [])
    require(isinstance(dynamic, list), 'invalid dynamic exclusions')
    return [f'compiled assembly {assembly_sha256} ({ASSEMBLY_SCHEMA}, {STATIC_SCOPE}): '
            f'{assembly["instances"]} instances, no missing resources, '
            f'{len(dynamic)} moving parent-attached instances excluded as dynamic']


def derive(world, world_sha256, *, inventory=None, inventory_sha256=None, assembly=None,
           assembly_sha256=None, margin_xz=0.0, margin_y=3.0, bounds=None, bounds_reason=None):
    require((inventory is None) != (assembly is None), 'supply exactly one completeness receipt')
    require(isinstance(world.get('metadata'), dict) and isinstance(world.get('instances'), list),
            'invalid collision world')
    if inventory is not None:
        facts = check_inventory(world, inventory, inventory_sha256)
    else:
        facts = check_assembly(world, world_sha256, assembly, assembly_sha256)
    box = MAKE['whole_world_region'](world, world_sha256, margin_xz, margin_y)
    metadata = world['metadata']
    statement = (f'derived: whole-world extent of collision world {world_sha256} ({metadata["map_name"]}, '
                 f'build {metadata.get("build")}), padded {margin_xz} m horizontally and {margin_y} m vertically; '
                 'scope is the initial compiled static geometry, so moving and later-state collision is outside it')
    provenance = [statement] + [f'derived: {fact}' for fact in facts]
    if bounds is not None:
        require(isinstance(bounds_reason, str) and bounds_reason.strip(), 'narrowed bounds need a reason')
        low, high = [float(v) for v in bounds[:3]], [float(v) for v in bounds[3:]]
        require(all(box['min'][i] <= low[i] < high[i] <= box['max'][i] for i in range(3)),
                'narrowed bounds must lie inside the whole-world extent')
        provenance.append(f'derived: region narrowed to {low}..{high} inside that extent: {bounds_reason.strip()}')
        box = dict(min=low, max=high)
    sidecar = dict(
        format=PREPARE['COVERAGE_FORMAT'], map_name=metadata['map_name'], world_sha256=world_sha256,
        basis='source_verified',
        provenance=provenance + ['written by tools/navmesh/derive-coverage-sidecar.py'],
        physics_regions=[dict(min=box['min'], max=box['max'], ground_verified=True,
                              obstacles_verified=True, provenance=provenance)])
    PREPARE['validate_coverage_sidecar'](sidecar, world_sha256, metadata['map_name'])
    return sidecar


def read_json(path, limit):
    require(path.is_file() and path.stat().st_size <= limit, f'{path.name}: missing or too large')
    raw = path.read_bytes()
    return json.loads(raw), hashlib.sha256(raw).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--world', required=True, type=Path)
    parser.add_argument('--expected-world-sha256', required=True)
    receipt = parser.add_mutually_exclusive_group(required=True)
    receipt.add_argument('--root-inventory', type=Path)
    receipt.add_argument('--assembly', type=Path)
    parser.add_argument('--margin-xz', type=float, default=0.0)
    parser.add_argument('--margin-y', type=float, default=3.0)
    parser.add_argument('--bounds', nargs=6, type=float, metavar=('MIN_X', 'MIN_Y', 'MIN_Z', 'MAX_X', 'MAX_Y', 'MAX_Z'),
                        help='Narrow the region to this box inside the whole-world extent')
    parser.add_argument('--bounds-reason', help='Why the region is narrowed (required with --bounds)')
    parser.add_argument('--output', required=True, type=Path, help='New sidecar file')
    args = parser.parse_args()
    require(not args.output.exists(), 'refusing existing output file')
    require(args.margin_xz >= 0 and args.margin_y >= 0, 'margins must be nonnegative')
    world, digest = read_json(args.world, 64 * 1024 * 1024)
    require(digest == args.expected_world_sha256, 'world source hash mismatch')
    if args.root_inventory:
        inventory, inventory_sha256 = read_json(args.root_inventory, 256 * 1024 * 1024)
        sidecar = derive(world, digest, inventory=inventory, inventory_sha256=inventory_sha256,
                         margin_xz=args.margin_xz, margin_y=args.margin_y, bounds=args.bounds,
                         bounds_reason=args.bounds_reason)
    else:
        assembly, assembly_sha256 = read_json(args.assembly, 256 * 1024 * 1024)
        sidecar = derive(world, digest, assembly=assembly, assembly_sha256=assembly_sha256,
                         margin_xz=args.margin_xz, margin_y=args.margin_y, bounds=args.bounds,
                         bounds_reason=args.bounds_reason)
    encoded = (json.dumps(sidecar, indent=2, allow_nan=False) + '\n').encode()
    require(len(encoded) <= PREPARE['MAX_COVERAGE_BYTES'], 'sidecar exceeds the 64 KiB limit')
    with args.output.open('xb') as output:
        output.write(encoded)
    print(json.dumps(dict(output=str(args.output), sidecar_sha256=hashlib.sha256(encoded).hexdigest(),
                          world_sha256=digest, basis=sidecar['basis'], regions=sidecar['physics_regions'])))


if __name__ == '__main__':
    main()
