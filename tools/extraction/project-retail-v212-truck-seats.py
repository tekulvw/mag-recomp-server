#!/usr/bin/env python3
"""Give the motor-pool trucks of finished 2.12 Domination and Acquisition rows their crews.

Only `--source-set retail-v2.12`. The ground projectors create the defenders' trucks (spawn type 7)
without seats. This tool adds them afterwards, so a set of rows without it stays what it was:

`ground` (per row) takes the row's finished ground catalog and gives every truck driver seat 0, the
passenger seats and the capacity its 2.12 properties author, the qualified 2.12 exits of its point and
the authored visibility of every occupant. A seat that authors no visibility takes the engine's own
default, read from the 2.12 engine (`seat_default`). The number the truck's properties author as its top
speed becomes the server's own limit on a driver's reported movement, which the server counts in m/s. The
unit of the authored number is unconfirmed. Mount distance and position age are the server's replacement
policy, as for APCs and Escorts. Nothing else of the catalog changes.

`turrets` binds the roof guns (seat 1, `turret_01`) to the six rows of one mode: the item each faction's
truck authors and the gun's place in its 2.12 render model.

`rebind` renews the ground catalog digests in rules that name them (APC and Escort gunners, the
Domination lifecycle). It accepts only a new catalog that equals the old one apart from its trucks.

Nothing is filled from v1.0: a v1.0 identity in any input stops the run.
"""
import argparse
import json
from pathlib import Path
import runpy
import sys

TOOLS = Path(__file__).resolve().parent
sys.path.insert(0, str(TOOLS))
import native_matcher  # noqa: E402
import source_sets  # noqa: E402

V212 = source_sets.V212
INSERTION = runpy.run_path(str(TOOLS / 'project-retail-apc-insertion.py'))
SOURCES = runpy.run_path(str(TOOLS / 'project-retail-v212-ground-sources.py'))
VISIBILITY = runpy.run_path(str(TOOLS / 'project-retail-ground-seat-visibility.py'))
APC = runpy.run_path(str(TOOLS / 'project-retail-apc-turrets.py'))
ESCORT = runpy.run_path(str(TOOLS / 'project-retail-escort-turrets.py'))
COMMON = APC['COMMON']
refuse_v1 = COMMON['refuse_v1']
require, sha, encode, token = (INSERTION[key] for key in ('require', 'sha', 'encode', 'token'))
FACTIONS = INSERTION['FACTIONS']
TRUCK, TRUCK_TYPE = 7, APC['name_token']('Truck')
MODES = {1: ('acquisition', 'native_vehicle_source_points', 2),
         2: ('domination', 'native_domination_vehicle_source_points', 1)}
# Replacement-server limits, not extracted retail constants.
MOUNT = dict(maximum_mount_distance_m=8., maximum_mount_position_age_ms=750)

# Where the 2.12 engine keeps a seat's properties. `REGISTRATION` is the function that registers them by
# name with their offset in the seat record; `DEFAULTS` the one that fills a new seat list with a record
# built on its stack before any authored property is read.
REGISTRATION = (0x43d2fc, 0x43d758)
DEFAULTS = (0xd6a6c8, 0xd6a810)
RECORD_ARGUMENT, OFFSET_ARGUMENT, STACK = 5, 6, 1


def displacement(word):
    return native_matcher.signed16(word & 0xffff)


def property_offset(image, name):
    """The offset the engine registers for the seat property `name`."""
    found = []
    for site in range(*REGISTRATION, 4):
        if native_matcher.string_at(image, site, 2) != name:
            continue
        for address in range(site, site + 32, 4):
            word = image.word(address)
            if word >> 26 == 14 and (word >> 21) & 31 == OFFSET_ARGUMENT and not (word >> 16) & 31:
                found.append(displacement(word))
                break
    require(len(found) == 1 and found[0] > 0, f'The 2.12 engine registers no single seat property {name}')
    return found[0]


def record_byte(image, offset):
    """The byte at `offset` of the default seat record passed to the list's resize call.

    Follows constants through the straight run before that call: `li` into registers, address
    arithmetic on the stack pointer, moves, and byte stores to the stack."""
    registers, stack, call = {STACK: ('stack', 0)}, {}, None
    for address in range(DEFAULTS[0], DEFAULTS[1], 4):
        word = image.word(address)
        operation, target, base = word >> 26, (word >> 21) & 31, (word >> 16) & 31
        if operation == 18 and word & 1:
            call = address
            break
        if operation == 14:  # li, or addi on a known register
            source = ('value', 0) if base == 0 else registers.get(base)
            registers.pop(target, None)
            if source is not None:
                registers[target] = (source[0], source[1] + displacement(word))
        elif operation == 38:  # stb
            if registers.get(base, (None,))[0] == 'stack':
                stack[registers[base][1] + displacement(word)] = registers.get(target)
        elif operation == 37 and base == STACK:  # stwu/stdu open the frame: count from the new one
            continue
        elif operation == 62 and base == STACK:
            continue
        elif operation == 30 and (word >> 2) & 7 == 0 and word & 0x3f == 0x20 and (word >> 11) & 31 == 0:
            # clrldi: the same address as a 32-bit pointer.
            registers[base] = registers.get(target)
        elif operation == 31 and (word >> 1) & 0x3ff == 444 and target == (word >> 11) & 31:  # mr
            registers[base] = registers.get(target)
        elif native_matcher._writes(word, target):
            registers.pop(target, None)
    record = registers.get(RECORD_ARGUMENT)
    require(call is not None and record is not None and record[0] == 'stack',
            'The 2.12 engine passes no stack record to the seat list')
    value = stack.get(record[1] + offset)
    require(value is not None and value[0] == 'value' and value[1] in (0, 1),
            'The 2.12 engine sets no constant default for the seat property')
    return bool(value[1]), call


def seat_default(engine_raw):
    """Whether an occupant is visible in a seat that authors no `occupantIsVisible`."""
    engine = source_sets.check(V212, 'engine', engine_raw)
    image = native_matcher.Image(engine_raw)
    offset = property_offset(image, 'occupantIsVisible')
    visible, call = record_byte(image, offset)
    return visible, {'property': 'occupantIsVisible', 'visible': visible, 'record_offset': offset,
                     'resize_call': f'{call:08x}', 'engine_sha256': engine,
                     'code_sha256': {name: sha(image.read(start, end - start)) for name, (start, end) in (
                         ('registration', REGISTRATION), ('defaults', DEFAULTS))}}


def check_row(spawn_raw, ground_raw):
    """The parsed spawn and ground catalogs of one finished 2.12 row, and its mode."""
    refuse_v1(spawn_raw, '2.12 spawn catalog')
    refuse_v1(ground_raw, '2.12 ground catalog')
    spawns, ground = json.loads(spawn_raw), json.loads(ground_raw)
    game_type = spawns['match_profile']['game_type']
    require(spawns['format'] == 'mag_spawn_catalog' and game_type in MODES and len(spawns['maps']) == 1,
            'Require a 2.12 Domination or Acquisition spawn catalog')
    mode, scope, schema = MODES[game_type]
    source = ground['source']
    require(ground['format'] == 'mag_ground_vehicles' and ground['schema_version'] == schema
            and source['creation_scope'] == scope and source['spawn_catalog_sha256'] == sha(spawn_raw)
            and source['native_elf_sha256'] == source_sets.identity(V212, 'engine')
            and ground.get('driver_seats') and ground.get('seat_visibility'),
            f'Require the finished 2.12 {mode} ground catalog of this spawn catalog, with its crews')
    return spawns, ground, mode


def truck_indices(ground):
    return sorted(row['vehicle_index'] for row in ground['vehicle_sources'] if row['spawn_type'] == TRUCK)


def truck_facts(read_member):
    """The authored facts of each faction's ordinary truck, from the 2.12 registry and properties."""
    registry = VISIBILITY['literal'](read_member(VISIBILITY['REGISTRY']), 'vehicles.zpr')
    row, = [wrapper['VehicleTypeData'] for wrapper in registry['VehicleTable']['Vehicle_Types'].values()
            if wrapper['VehicleTypeData']['Type'] == 'Truck']
    facts = {}
    for faction, label in enumerate(FACTIONS):
        listed = [data['VehicleData'] for data in row[VISIBILITY['GROUPS'][label]]['Vehicle_Data'].values()
                  if str(data['VehicleData']['ModifierLevel']) == '0']
        require(len(listed) == 1, f'Require one 2.12 truck of {label}')
        name = listed[0]['PropertiesFileName']
        require(Path(name).name == name and name.endswith('.zpr'), 'Invalid vehicle property member')
        member = '/run/mag/ps3/scripts/vehicle/' + name
        raw = read_member(member)
        props = VISIBILITY['literal'](raw, name)['GroundVehicleProperties']
        # Its unit is unconfirmed; `add_trucks` uses the number as the server's limit in m/s.
        speed = props['DynamicsProperties']['Transmission_TopSpeed']
        require(type(speed) in (int, float) and 0 < speed <= 100, f'Invalid top speed in {member}')
        facts[faction] = dict(SOURCES['variant_facts'](props, member, raw), authored_top_speed=float(speed))
    return facts


def add_trucks(spawn_raw, ground_raw, exits_raw, facts, default_visible, archive_sha256, read_member):
    """The row's ground catalog with its trucks crewed."""
    spawns, ground, _ = check_row(spawn_raw, ground_raw)
    refuse_v1(exits_raw, '2.12 ground exits')
    name = spawns['maps'][0]['name']
    exits = json.loads(exits_raw)
    require(exits.get('format') == 'mag_v212_ground_exits' and exits.get('source_set') == V212
            and exits['retail_elf_sha256'] == source_sets.identity(V212, 'engine'), 'Require the 2.12 ground exits')
    table = {}
    for row in exits['rows']:
        key = (row['map'], token(row['spawn_token']), row['faction'])
        require(key not in table, 'Duplicate qualified exit identity')
        table[key] = row
    trucks = truck_indices(ground)
    crewed = {row['vehicle_index'] for row in ground['driver_seats']}
    require(trucks and not crewed & set(trucks), 'The row has no trucks, or they already have crews')
    vehicles, drivers = [], list(ground['driver_seats'])
    for vehicle in ground['vehicles']:
        if vehicle['index'] not in trucks:
            vehicles.append(vehicle)
            continue
        faction, point = vehicle['faction'], vehicle['spawn_point_token']
        fact = facts[faction]
        seats = [seat['type'] for seat in fact['physical_seats']]
        require(not vehicle.get('passenger_seats') and vehicle['vehicle_type_token'] == TRUCK_TYPE
                and vehicle['modifier'] == 0 and vehicle['team'] == 1
                and vehicle['health_quarter_points'] == fact['health_quarter_points'],
                f"Vehicle {vehicle['index']} is not the defenders' uncrewed 2.12 truck")
        require(seats[:2] == ['VehicleOperatorSeat', 'TurretOperatorSeat']
                and fact['passenger_seats'] == list(range(2, len(seats))),
                'A 2.12 truck has the driver in seat 0, the gunner in seat 1 and passengers behind them')
        require((name, point, faction) in table, f'Truck 0x{point:08x} has no qualified exits')
        # The catalog rounds the authored rotation; the exits were qualified at the exact one.
        exit_row, place = table[(name, point, faction)], vehicle['position']
        rotation = INSERTION['quaternion'](exit_row['rotation_xyzw'])
        require([INSERTION['f32'](value) for value in rotation] == vehicle['rotation'],
                f'The exits of truck 0x{point:08x} were qualified at another rotation')
        vehicles.append(dict(
            vehicle, passenger_seats=fact['passenger_seats'], maximum_occupancy=fact['maximum_occupancy'], **MOUNT,
            passenger_exit_candidates=INSERTION['exit_policy'](
                exit_row, name, point, faction, [place[axis] for axis in 'xyz'], rotation)))
        drivers.append(dict(vehicle_index=vehicle['index'], seat=0, maximum_speed_mps=fact['authored_top_speed']))
    prior = ground['seat_visibility']
    bare = {key: value for key, value in ground.items() if key != 'seat_visibility'}
    drivers.sort(key=lambda row: row['vehicle_index'])
    seen = VISIBILITY['project_v212'](dict(bare, schema_version=1, vehicles=vehicles, driver_seats=drivers),
                                      archive_sha256, read_member, default_visible)
    kept = [row for row in seen['seat_visibility']['vehicles'] if row['vehicle_index'] not in trucks]
    require(dict(seen['seat_visibility'], vehicles=kept) == prior,
            'The seats the row already had would change their visibility')
    return dict(ground, vehicles=vehicles, driver_seats=drivers, seat_visibility=seen['seat_visibility'])


def without_trucks(ground):
    """`ground` with its trucks bare, to compare two versions of one row."""
    trucks = truck_indices(ground)
    crew = {'passenger_seats', 'maximum_occupancy', 'passenger_exit_candidates', *MOUNT}
    return dict(ground, vehicles=[{key: value for key, value in row.items()
                                   if row['index'] not in trucks or key not in crew} for row in ground['vehicles']],
                driver_seats=[row for row in ground['driver_seats'] if row['vehicle_index'] not in trucks],
                seat_visibility=dict(ground['seat_visibility'], vehicles=[
                    row for row in ground['seat_visibility']['vehicles'] if row['vehicle_index'] not in trucks]))


def placements(pairs):
    require(len(pairs) == 6 and len({sha(spawn) for spawn, _ in pairs}) == 6, 'Require six distinct rows of one mode')
    profiles, modes = [], set()
    for spawn_raw, ground_raw in pairs:
        spawns, ground, mode = check_row(spawn_raw, ground_raw)
        modes.add(mode)
        vehicles = {row['index']: row for row in ground['vehicles']}
        crewed = {row['vehicle_index'] for row in ground['driver_seats']}
        trucks = truck_indices(ground)
        require(trucks and set(trucks) <= crewed, 'Require a row with crewed trucks')
        owner = spawns['maps'][0]['owner_faction']
        rows = []
        for index in trucks:
            vehicle = vehicles[index]
            require(vehicle['faction'] == owner, "A truck is not the map owner's")
            rows.append(dict(faction=owner, spawn_point_index=vehicle['spawn_point_index'],
                             spawn_point_token=vehicle['spawn_point_token'], vehicle_index=index))
        profiles.append(dict(map_name=spawns['maps'][0]['name'], spawn_catalog_sha256=sha(spawn_raw),
                             ground_catalog_sha256=sha(ground_raw), vehicles=rows))
    require(len(modes) == 1, 'Require six rows of one mode')
    return modes.pop(), sorted(profiles, key=lambda row: (row['map_name'], row['spawn_catalog_sha256']))


def turret_rules(engine_raw, witnesses_raw, catalog_raw, armory_raw, read_game, load_models, pairs,
                 default=seat_default):
    """The roof-gun rules of the six rows of a mode, and their proof."""
    default_visible, default_proof = default(engine_raw)
    mode, profiles = placements(pairs)
    catalog, ids, item_members = COMMON['require_armory_binding'](catalog_raw, armory_raw, read_game)
    seat_lookup = COMMON['native_values'](witnesses_raw, engine_raw, 'apc_seat_pose', APC['SEAT_POSE_KINDS'])
    variants, models, equipment, facts, registry_hash = APC['v212_variants'](
        'Truck', read_game, load_models, catalog, ids, ESCORT['named_pose'], default_visible=default_visible)
    pose = {'scope': 'retail_named_truck_seat_reference', 'source_set': V212, 'models': models,
            'retail_main_sha256': APC['V212_MAIN'], 'seat_lookup': seat_lookup}
    wire = {'source_set': V212, 'client_entity_family': APC['V212_GROUND_FAMILY'],
            'encoding': 'worker wire layout (code configuration, converted at the 2.12 protocol boundary)',
            'code_witnesses': APC['informational_code'](witnesses_raw, engine_raw, 'apc_wire_code'),
            'mounted_primary': {'gear': 0, 'pool': 0, 'mode': 0, 'variants': equipment},
            'item_members_sha256': item_members, 'armory_sha256': sha(armory_raw)}
    rules = {'schema': f'mag_{mode}_truck_turrets_v1',
             'source': {'item_catalog_sha256': sha(catalog_raw), 'retail_elf_sha256': APC['V212_ENGINE'],
                        'retail_archive_sha256': APC['V212_GAME'], 'retail_main_sha256': APC['V212_MAIN'],
                        'pose_proof_sha256': sha(encode(pose)), 'wire_proof_sha256': sha(encode(wire)),
                        'vehicle_type_token': TRUCK_TYPE},
             'variants': variants, 'profiles': profiles}
    proof = {'format': f'mag_retail_{mode}_truck_turret_proof_v1', 'source_set': V212,
             'vehicle_registry_sha256': registry_hash, 'seat_visibility_default': default_proof, 'pose': pose,
             'wire': wire, 'variant_facts': facts, 'profiles': profiles}
    refuse_v1(encode(rules) + encode(proof), '2.12 truck turret output')
    return rules, proof


def rebind(rules_raw, pairs):
    """`rules_raw` with every old ground catalog digest replaced by the crewed catalog's."""
    refuse_v1(rules_raw, 'rules to rebind')
    renamed = {}
    for old_raw, new_raw in pairs:
        old, new = json.loads(old_raw), json.loads(new_raw)
        require(old == without_trucks(new) and old != new, 'The new catalog differs in more than its trucks')
        renamed[sha(old_raw)] = sha(new_raw)
    rules = json.loads(rules_raw)
    names = {row.get('ground_catalog_sha256', row.get('ground_sha256')) for row in rules['profiles']}
    require(names == set(renamed) and len(rules['profiles']) == len(renamed),
            'The rules name other ground catalogs than the given ones')
    for row in rules['profiles']:
        key = 'ground_catalog_sha256' if 'ground_catalog_sha256' in row else 'ground_sha256'
        row[key] = renamed[row[key]]
    return rules


def write(outputs, check):
    for path, value in outputs:
        raw = encode(value)
        if check:
            require(path.read_bytes() == raw, f'Output differs from reproduction: {path}')
        else:
            with path.open('xb') as stream:
                stream.write(raw)
        print(json.dumps({'output': path.name, 'sha256': sha(raw)}))


STEPS = {'ground': ('spawn-catalog', 'ground-catalog', 'exits', 'game-archive', 'elf', 'output'),
         'turrets': ('elf', 'game-archive', 'main-archive', 'item-catalog', 'armory', 'native-witnesses', 'output',
                     'proof-output'),
         'rebind': ('rules', 'output')}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source_sets.add_argument(parser)
    parser.add_argument('step', choices=STEPS)
    for name in dict.fromkeys(name for names in STEPS.values() for name in names):
        parser.add_argument('--' + name, type=Path,
                            help=', '.join(step for step, names in STEPS.items() if name in names))
    parser.add_argument('--pair', metavar=('FIRST', 'SECOND'), type=Path, nargs=2, action='append',
                        help='turrets: SPAWNS GROUND of each of the six rows; rebind: OLD NEW ground catalog of each')
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    wanted = STEPS[args.step]
    given = {name for names in STEPS.values() for name in names if getattr(args, name.replace('-', '_'))}
    if given != set(wanted) or bool(args.pair) != (args.step != 'ground'):
        parser.error(f'{args.step} takes exactly ' + ', '.join('--' + name for name in wanted)
                     + ('' if args.step == 'ground' else ' and --pair'))
    try:
        require(args.source_set == V212, 'this projector is for the retail-v2.12 source set only')
        paths = {name: getattr(args, name.replace('-', '_')).resolve() for name in wanted}
        outputs = [path for name, path in paths.items() if name.endswith('output')]
        inputs = {path for name, path in paths.items() if not name.endswith('output')} | {
            path.resolve() for pair in args.pair or [] for path in pair}
        require(len(set(outputs)) == len(outputs) and not inputs & set(outputs)
                and all(not path.is_relative_to(TOOLS.parents[1]) for path in outputs),
                'Outputs must be distinct, apart from every input and outside the source checkout')
        raw = {name: path.read_bytes() for name, path in paths.items() if path in inputs}
        pairs = [tuple(path.read_bytes() for path in pair) for pair in args.pair or []]
        if args.step == 'rebind':
            write([(args.output, rebind(raw['rules'], pairs))], args.check)
        elif args.step == 'turrets':
            read_game, _, archive = COMMON['open_v212_archives'](raw['game-archive'], raw['main-archive'])
            rules, proof = turret_rules(raw['elf'], raw['native-witnesses'], raw['item-catalog'], raw['armory'],
                                        read_game, lambda tokens: APC['v212_models'](archive, tokens), pairs)
            write([(args.output, rules), (args.proof_output, proof)], args.check)
        else:
            archive_sha256 = source_sets.check(V212, 'game_archive', raw['game-archive'])
            psarc = runpy.run_path(str(TOOLS / 'extract-retail-spawns.py'))['Psarc'](raw['game-archive'])

            def read_member(name):
                require(psarc.names.count(name) == 1, 'Missing or ambiguous 2.12 vehicle member ' + name)
                return psarc.extract(psarc.names.index(name) + 1)

            visible, _ = seat_default(raw['elf'])
            write([(args.output, add_trucks(raw['spawn-catalog'], raw['ground-catalog'], raw['exits'],
                                            truck_facts(read_member), visible, archive_sha256, read_member))],
                  args.check)
    except (KeyError, TypeError, ValueError, OSError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')


if __name__ == '__main__':
    main()
