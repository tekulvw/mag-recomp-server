#!/usr/bin/env python3
"""Project the 2.12 Domination Sim schedule the worker reads (`sim_schedule`).

`--source-set` is required. Only retail-v2.12 has a producer: the v1.0 schedule was made outside
this repository from v1.0 client bindings and is not reproduced here.

The schedule says, for one Domination map and census row, in which order the Sim updates the
map's objectives each tick, and which objective states count as completed. Both are 2.12 facts:

- Order. The 2.12 pool-census objective layer (`mag_v212_objective_slot_bindings`, written by
  `join-v212-pool-census.py`) lists the bound objectives in ascending family-13 slot order with
  the basis `v212_tick_walk_ascending_slot`: every authored ObjectID is automatic and the census
  saw family 13 filled from slot 0 without gaps. The engine side of that basis is witnessed here:
  the per-frame object-manager update and the pool walk it calls (ascending slot by allocation
  bitmap), and the pool's first-free allocator (full-word test, slot bound, handle flag). The
  layer's own proof note must name the 2.12 functions the witnesses matched. The Domination core
  layer (`mag_v212_domination_core_bindings`) of the same census must carry the same order.
- Completed states. The base objective completion predicate (matched from the v1.0 reference
  into the 2.12 engine) accepts two state numbers; both are re-read from the 2.12 engine. The 2.12
  Sim SecureAndHold and Structural classes must inherit that predicate: their vtables are found
  by their run-time type names and must hold it at the slot the base objective vtable uses.

Every value is 2.12: the engine (705a6ec6), the 2.12 Domination metadata (over game archive
be9db71b), and the census layers. A different census basis, a gap or script-created objective
in the walked slots, an order that is not the authored objective inventory, or an engine fact
without a confident 2.12 counterpart stops the run.
"""
import argparse
import hashlib
import json
from pathlib import Path
import runpy
import struct
import sys

TOOLS = Path(__file__).resolve().parent
sys.path.insert(0, str(TOOLS))
import native_matcher  # noqa: E402
import source_sets  # noqa: E402
import v212_census  # noqa: E402

JOINER = runpy.run_path(str(TOOLS / 'join-v212-pool-census.py'))
SCHEMA = 'mag_domination_structural_sim_schedule_v1'
STATUS = 'RETAIL_SIM_SOURCE_ORDER_AND_COMPLETION_PREDICATE_BOUND'
MAPS = ('mag_baku_final', 'mag_canal_final', 'mag_unalaska_final')
BASIS = 'v212_tick_walk_ascending_slot'
CORE_LAYER = 'mag_v212_domination_core_bindings'
METADATA = 'mag_retail_domination_map_metadata'
OBJECTIVE_CLASSES = ('ObjectiveSecureAndHoldProperties', 'ObjectiveDemolitionStructuralProperties')
# Run-time type names (identities only) of the base objective and of the Sim class each authored
# objective class creates.
OBJECTIVE_TYPE = 'N14zGameObjective9ObjectiveE'
SIM_TYPES = {'ObjectiveSecureAndHoldProperties': 'N7zEntity25SimObjectiveSecureAndHoldE',
             'ObjectiveDemolitionStructuralProperties': 'N7zEntity32SimObjectiveDemolitionStructuralE'}
VTABLE_SPAN = 1024  # bytes of a vtable searched for the predicate slot
STATES = 14  # 2.12 objective states 0..13
# Witness sections (`native-targets/v212-wave4-simsched.json`): field -> kind (None: code witness).
KINDS = {
    'w4simsched_completed_predicate': {'predicate': None, 'state_field_offset': 'simm',
                                       'completed_state_a': 'uimm', 'completed_state_b': 'simm'},
    'w4simsched_update_walk': {'object_manager_update': None, 'object_pool_tick_walk': None},
    'w4simsched_registration': {'net_object_lookup': None, 'pool_full_word': 'simm', 'pool_slot_limit': 'uimm',
                                'pool_handle_flag_high': 'uimm'},
}
ALLOCATOR_FIELDS = ('pool_full_word', 'pool_slot_limit', 'pool_handle_flag_high')
LIMIT = 64 * 1024
SCOPE = ('One 2.12 Domination map and census row. Order: the Sim update walks the object pools '
         'slot by slot in ascending order, so with automatic ObjectIDs and family 13 filled from '
         'slot 0 without gaps the objectives update in ascending slot order, as the census bound '
         'them. Completed: the inherited objective completion predicate, true for the two listed '
         'states. Script-created or dynamic objectives in the walked slots are refused.')


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def encode(value):
    return (json.dumps(value, indent=1, sort_keys=True) + '\n').encode()


def parse(raw, label):
    return v212_census.parse(raw, label)


# Engine facts --------------------------------------------------------------------------------

def reread(image, section, row):
    """Re-read every field of one witness section from the 2.12 engine; return its values."""
    values = {}
    for field, kind in KINDS[section].items():
        place = row['places'][field]
        if kind is None:  # a code witness: the 2.12 function still holds the recorded code
            start, end = (int(row['values'][field][key], 16) for key in ('start', 'end_exclusive'))
            require(image.function(start) == (start, end)
                    and sha(image.read(start, end - start)) == row['values'][field]['sha256'],
                    f'native witness code differs in the 2.12 engine: {section}.{field}')
            values[field] = row['values'][field]
            continue
        value, _ = native_matcher.Matcher.value(image, int(place['v212_instruction'], 16), kind, {})
        require(value == row['values'][field], f'native witness disagrees with the 2.12 engine: {section}.{field}')
        values[field] = value
    return values


def engine_facts(elf_raw, witnesses_raw):
    engine = source_sets.check(source_sets.V212, 'engine', elf_raw)
    document = json.loads(witnesses_raw)
    image = native_matcher.Image(elf_raw)
    facts, places = {}, {}
    for section in KINDS:
        row = native_matcher.witness_section(document, engine, section)
        facts[section] = reread(image, section, row)
        places[section] = {field: {key: value for key, value in place.items()
                                   if key in ('v212_instruction', 'v212_function', 'confidence', 'method')}
                           for field, place in row['places'].items() if field in KINDS[section]}
    return engine, image, facts, places


def allocator(image, facts, places):
    """The first-free allocator's constants, read in one 2.12 function."""
    row = facts['w4simsched_registration']
    functions = {image.function(int(places['w4simsched_registration'][field]['v212_instruction'], 16))[0]
                 for field in ALLOCATOR_FIELDS}
    require(len(functions) == 1, 'The 2.12 allocator constants are not in one function')
    require(row['pool_full_word'] == -1, 'The 2.12 allocator does not skip full bitmap words')
    require(row['pool_handle_flag_high'] << 16 == JOINER['HANDLE_FLAG'],
            'The 2.12 allocator handle flag differs from the census packed-ID form')
    return {'function': f'{functions.pop():08x}', 'slot_capacity': row['pool_slot_limit'] + 1,
            'handle_flag': f'{row["pool_handle_flag_high"] << 16:#08x}'}


def completed_predicate(facts):
    row = facts['w4simsched_completed_predicate']
    states = sorted({row['completed_state_a'], row['completed_state_b']})
    require(len(states) == 2 and all(0 <= value < STATES for value in states),
            'The 2.12 completion predicate does not name two objective states')
    return states


def data_words(image, value):
    """Data addresses of the aligned big-endian words equal to `value`."""
    pattern, found = struct.pack('>I', value), []
    for offset, address, size, flags in image.segments:
        if flags & 1:
            continue
        block = image.raw[offset:offset + size]
        position = block.find(pattern)
        while position != -1:
            if position % 4 == 0:
                found.append(address + position)
            position = block.find(pattern, position + 1)
    return found


def type_vtables(image, name):
    """The (vptr, offset_to_top) of every vtable whose type info names `name`."""
    encoded = name.encode() + b'\0'
    strings = []
    for offset, address, size, flags in image.segments:
        block = image.raw[offset:offset + size]
        position = block.find(encoded)
        while position != -1:
            if position == 0 or block[position - 1] == 0:
                strings.append(address + position)
            position = block.find(encoded, position + 1)
    require(len(strings) == 1, f'Expected one run-time type name {name}')
    infos = [word - 4 for word in data_words(image, strings[0])]
    require(len(infos) == 1, f'Expected one type info for {name}')
    tables = []
    for word in data_words(image, infos[0]):
        top = image.word(word - 4)
        tables.append((word + 4, top - (1 << 32) if top & 0x80000000 else top))
    require(tables, f'No vtable for {name}')
    return tables


def is_descriptor(image, address):
    """A function descriptor: a data place holding a described function's entry and its TOC."""
    if address % 4 or not image.is_data(address) or not image.is_data(address + 4):
        return False
    entry = image.word(address)
    return entry in image.descriptors and image.descriptors[entry] == image.word(address + 4)


def vtable_slots(image, vptr):
    """Byte offsets and descriptors of a vtable's consecutive function slots."""
    slots = []
    for slot in range(0, VTABLE_SPAN, 4):
        if not image.is_data(vptr + slot) or not is_descriptor(image, image.word(vptr + slot)):
            break
        slots.append((slot, image.word(vptr + slot)))
    return slots


def sim_inheritance(image, predicate_start):
    """The predicate's slot in the base objective vtable and each Sim class's vtable holding it."""
    descriptors = {address for address in data_words(image, predicate_start) if is_descriptor(image, address)}
    require(len(descriptors) == 1, 'Expected one descriptor of the 2.12 completion predicate')
    descriptor = descriptors.pop()
    primary = [vptr for vptr, top in type_vtables(image, OBJECTIVE_TYPE) if top == 0]
    slots = [(vptr, slot) for vptr in primary for slot, value in vtable_slots(image, vptr) if value == descriptor]
    require(len(slots) == 1, 'The base objective vtable does not hold the completion predicate once')
    _, slot = slots[0]
    classes = {}
    for authored, name in SIM_TYPES.items():
        holding = [(vptr, top) for vptr, top in type_vtables(image, name) if image.word(vptr + slot) == descriptor]
        require(len(holding) == 1, f'The 2.12 {name} vtable does not inherit the completion predicate')
        vptr, top = holding[0]
        classes[authored] = {'type_name': name, 'vtable': f'{vptr:08x}', 'offset_to_top': top}
    return {'descriptor': f'{descriptor:08x}', 'vtable_offset': slot, 'classes': classes}


# Census and authored inventory ---------------------------------------------------------------

def authored_inventory(metadata_raw, map_name):
    """Authored 2.12 objective tokens of the map with their class and ObjectID."""
    doc = parse(metadata_raw, 'Domination metadata')
    require(doc.get('format') == METADATA and doc.get('source_set') == source_sets.V212,
            'Expected the 2.12 Domination map metadata')
    model = JOINER['load_authored']([('Domination metadata', metadata_raw)], map_name)
    return model['objectives']


def census_order(objective_raw, core_raw, map_name, metadata_sha, objectives):
    layer = v212_census.objective_slots(objective_raw, map_name)
    raw_layer = layer['layer']
    require(raw_layer['row'].get('mode') == 'domination', 'Census row is not a Domination row')
    require(metadata_sha in layer['source']['authored_sha256'].get('domination_metadata', []),
            'Census layer was not joined over this 2.12 Domination metadata')
    basis = raw_layer.get('ordered_tokens_basis')
    require(basis == BASIS and layer['ordered_tokens'] is not None,
            f'Census objective order basis is {basis!r} ({raw_layer.get("ordered_tokens_note")}); '
            f'the Sim schedule needs {BASIS}')
    require(not layer['unauthored_slots'], 'Script-created or dynamic objectives hold walked slots')
    rows = {v212_census.token(row['token'], 'objective'): row for row in raw_layer['objects']}
    for position, name in enumerate(layer['ordered_tokens']):
        row = rows[name]
        require(row['object_index'] == position and row.get('slot', position) == position,
                'Census objectives do not fill slots 0..n-1 in the walk order')
    core = parse(core_raw, 'Domination core layer')
    v212_census.check_source(core, CORE_LAYER, map_name)
    require(core.get('schema_version') == 1 and core['row'] == raw_layer['row']
            and core['source'] == raw_layer['source'], 'Core layer is not from the same census join')
    schedule = core.get('sim_schedule')
    require(isinstance(schedule, dict) and schedule.get('ordered_tokens') == raw_layer['ordered_tokens'],
            'Core layer Sim order differs from the objective layer')
    ordered = set(layer['ordered_tokens'])
    authored = {int(name, 16): row for name, row in objectives.items() if row['class'] in OBJECTIVE_CLASSES}
    require(ordered <= set(authored), 'Sim order names a token that is not an authored 2.12 objective')
    missing = set(authored) - ordered
    require(missing <= layer['unbound'], 'Authored 2.12 objectives are neither ordered nor reported unbound')
    automatic = all(authored[name]['object_id'] is None or authored[name]['object_id'] > 0xffff for name in ordered)
    require(automatic, 'An ordered objective has an authored ObjectID; the slot walk is not its order')
    classes = sorted({authored[name]['class'] for name in ordered})
    return layer, raw_layer, sorted(missing), classes


def project(source_set, elf_raw, witnesses_raw, metadata_raw, objective_raw, core_raw):
    require(source_set == source_sets.V212,
            f'{source_set} has no Sim schedule producer here; only {source_sets.V212} is projected')
    require(all(len(raw) <= v212_census.LAYER_LIMIT for raw in (objective_raw, core_raw)), 'Input exceeds bound')
    refused = set(JOINER['v1_identities']()) | v212_census.v1_identities()
    for label, raw in (('census objective layer', objective_raw), ('census core layer', core_raw)):
        text = raw.decode('utf-8', 'replace')
        require(not any(identity in text for identity in refused), f'{label} carries a v1.0 identity')
    engine, image, facts, places = engine_facts(elf_raw, witnesses_raw)
    states = completed_predicate(facts)
    predicate = facts['w4simsched_completed_predicate']['predicate']
    inheritance = sim_inheritance(image, int(predicate['start'], 16))
    pool = allocator(image, facts, places)
    walk = facts['w4simsched_update_walk']
    map_name = parse(objective_raw, 'census objective layer').get('map_name')
    require(map_name in MAPS, f'{map_name!r} is not a Domination map')
    metadata_sha = sha(metadata_raw)
    layer, raw_layer, unbound, classes = census_order(objective_raw, core_raw, map_name, metadata_sha,
                                                      authored_inventory(metadata_raw, map_name))
    note = raw_layer.get('ordered_tokens_note') or ''
    for label, start in (('update', walk['object_manager_update']['start']),
                         ('pool walk', walk['object_pool_tick_walk']['start']), ('allocator', pool['function'])):
        require(f'0x{int(start, 16):x}' in note, f'Census order proof does not name the witnessed 2.12 {label} code')
    require(set(classes) <= set(inheritance['classes']), 'An ordered objective class has no witnessed Sim class')
    return {
        'schema': SCHEMA, 'status': STATUS, 'source_set': source_set,
        'retail_elf_sha256': engine, 'metadata_sha256': metadata_sha,
        'client_source_bindings_sha256': layer['sha256'],
        'completed_predicate': states,
        'maps': [{'map': map_name, 'ordered_tokens': raw_layer['ordered_tokens']}],
        'scope': SCOPE,
        'source': {'census_objective_layer_sha256': layer['sha256'], 'census_core_layer_sha256': sha(core_raw),
                   'census_sha256': layer['source']['census_sha256'], 'census_row': raw_layer['row'],
                   'joiner': layer['source']['joiner'], 'qualification': layer['source']['qualification'],
                   'native_witnesses_sha256': sha(witnesses_raw)},
        'order': {'basis': BASIS, 'census_note': note, 'objective_count': len(raw_layer['ordered_tokens']),
                  'classes': classes, 'unbound_authored_tokens': [f'0x{name:08x}' for name in unbound]},
        'engine': {
            'completed_predicate': {'states': states,
                                    'state_field_offset': facts['w4simsched_completed_predicate']['state_field_offset'],
                                    'function': predicate, 'objective_vtable_offset': inheritance['vtable_offset'],
                                    'descriptor': inheritance['descriptor'], 'sim_classes': inheritance['classes']},
            'update_walk': walk,
            'allocator': pool,
            'net_object_lookup': facts['w4simsched_registration']['net_object_lookup'],
            'places': places,
        },
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source_sets.add_argument(parser)
    for name, text in (('retail-elf', 'the 2.12 engine'),
                       ('native-witnesses', 'project-retail-native-witnesses.py output with the w4simsched sections'),
                       ('metadata', 'the 2.12 Domination map metadata'),
                       ('census-objectives', 'mag_v212_objective_slot_bindings layer of one Domination row'),
                       ('census-core', 'mag_v212_domination_core_bindings layer of the same row'),
                       ('output', 'the Sim schedule')):
        parser.add_argument('--' + name, type=Path, required=True, help=text)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    try:
        require(args.source_set == source_sets.V212,
                f'{args.source_set} has no Sim schedule producer here; only {source_sets.V212} is projected')
        inputs = [args.retail_elf, args.native_witnesses, args.metadata, args.census_objectives, args.census_core]
        output = args.output.resolve()
        require(not output.is_relative_to(TOOLS.parents[1]) and output not in {p.resolve() for p in inputs},
                'Output must be outside the source checkout and inputs')
        result = encode(project(args.source_set, native_matcher.read_bounded(args.retail_elf),
                                native_matcher.read_bounded(args.native_witnesses, 16 * 1024**2),
                                native_matcher.read_bounded(args.metadata, 32 * 1024**2),
                                *(native_matcher.read_bounded(path, v212_census.LAYER_LIMIT)
                                  for path in (args.census_objectives, args.census_core))))
        require(len(result) <= LIMIT, 'Sim schedule exceeds the worker bound')
        if args.check:
            require(args.output.read_bytes() == result, 'Sim schedule differs from reproduction')
        else:
            with args.output.open('xb') as stream:
                stream.write(result)
        print(json.dumps({'output_sha256': sha(result), 'check': args.check}))
    except (KeyError, OSError, TypeError, ValueError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')


if __name__ == '__main__':
    main()
