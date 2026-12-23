"""The state each authored objective asks for when a mission starts, read from the 2.12 engine.

A client's objective states are published by its server, so a census of our own client shows our own
server's mission start back, and nothing for an objective that server does not know. The rule itself is
the engine's. Behaviour in our own words, from two functions of the base Sim objective class:

- Initialisation turns the authored `InitialActiveState` into a saved state. The value is compared with a
  few numbers and one branch stores the matching state; every other value takes the default branch.
- Mission start puts the state machine in state 0. Then, only if the authored `Active` flag is set, it
  requests the saved state.

`mission_start_rule(engine)` checks both functions by hash, follows the comparisons for every authored
value, and requires that the Sim SecureAndHold and Demolition Structural classes (found by their run-time
type names) keep the base mission start in their vtables and call the base initialisation from their own.
"""
import hashlib
from pathlib import Path
import runpy

import native_matcher
import source_sets

TOOLS = Path(__file__).resolve().parent
BASIS = 'v212_engine_mission_start_rule'
BASE_TYPE = 'N7zEntity12SimObjectiveE'
# 2.12 engine places: (start, end, SHA-256 of the function's bytes).
MISSION_START = (0x6a4d2c, 0x6a4dc8, '815850a197b25b0028e453772f5984fdc57302b9c17c22a5f0d6d5fb674b7394')
INITIALISE = (0x6ab348, 0x6ad5e0, '9b4412783be2dc446e4caa67b9c6e57d9c7a2cae6d973c701d82e6dda2080bbd')
AUTHORED_LOAD = 0x6ac02c   # reads the authored InitialActiveState
ACTIVE_LOAD = 0x6a4d7c     # reads the authored Active flag; the next two instructions skip the request at 0
SAVED_LOAD = 0x6a4d88      # reads the saved state for the request
ACTIVE_OFFSET, MACHINE_OFFSET, SAVED_OFFSET = 64, 68, 96  # saved state = state machine member + 96
AUTHORED_VALUES = range(8)  # 2.12 authors 0..4; higher values show the default
STATES = 14


def require(condition, message):
    if not condition:
        raise ValueError(message)


def check_function(image, place, label):
    start, end, digest = place
    require(image.function(start) == (start, end)
            and hashlib.sha256(image.read(start, end - start)).hexdigest() == digest,
            f'The 2.12 objective {label} is not the known function')


def saved_state(image, authored):
    """Follow the comparisons on one authored value to the state the taken branch stores."""
    word = image.word(AUTHORED_LOAD)
    require(word >> 26 == 32, 'The authored start is not loaded where expected')
    register = word >> 21 & 31
    at, order, constants = AUTHORED_LOAD + 4, None, {}
    for _ in range(32):
        word = image.word(at)
        op, target = word >> 26, word >> 21 & 31
        if op == 11 and word >> 16 & 31 == register:  # compare the authored value with a number
            number = native_matcher.signed16(word & 0xffff)
            order = (authored < number, authored > number, authored == number)
        elif op == 16:  # branch on that comparison (bit 28 less, 29 greater, 30 equal)
            wanted, bit = word >> 21 & 31, word >> 16 & 31
            require(order is not None and wanted & 0x14 == 4 and 28 <= bit <= 30, 'Unexpected branch on the authored start')
            if order[bit - 28] == bool(wanted & 8):
                displacement = word & 0xfffc
                at += displacement - 0x10000 if displacement & 0x8000 else displacement
                continue
        elif op == 14 and word >> 16 & 31 == 0:
            constants[target] = native_matcher.signed16(word & 0xffff)
        elif op == 36 and word & 0xffff == SAVED_OFFSET and target in constants:
            require(0 <= constants[target] < STATES, 'Unexpected saved objective state')
            return constants[target]
        else:
            break
        at += 4
    raise ValueError('The authored start does not lead to a saved state')


def check_request(image):
    """Mission start requests the saved state only behind the authored Active flag."""
    load, test, skip, saved = (image.word(address) for address in (ACTIVE_LOAD, ACTIVE_LOAD + 4, ACTIVE_LOAD + 8, SAVED_LOAD))
    require(load >> 26 == 34 and load & 0xffff == ACTIVE_OFFSET
            and test >> 26 == 11 and test & 0xffff == 0 and test >> 16 & 31 == load >> 21 & 31
            and skip >> 26 == 16 and skip >> 21 & 31 == 12 and skip >> 16 & 31 == 30
            and saved >> 26 == 32 and saved & 0xffff == MACHINE_OFFSET + SAVED_OFFSET,
            'Mission start does not request the saved state behind the Active flag')


def calls(image, start, target):
    begin, end = image.function(start)
    return any(word >> 26 == 18 and word & 1 and native_matcher.branch_target(word, begin + 4 * index) == target
               for index, word in enumerate(image.words(begin, end)))


def check_classes(image, schedule):
    """The two Sim classes Domination places keep both behaviours of the base objective."""
    vptr, = [vptr for vptr, top in schedule['type_vtables'](image, BASE_TYPE) if top == 0]
    slots = {image.word(descriptor): slot for slot, descriptor in schedule['vtable_slots'](image, vptr)}
    require({MISSION_START[0], INITIALISE[0]} <= set(slots), 'The base objective vtable lacks the two functions')
    classes = {}
    for name in schedule['SIM_TYPES'].values():
        table, = [vptr for vptr, top in schedule['type_vtables'](image, name) if top == 0]
        start, initialise = (image.word(image.word(table + slots[place[0]])) for place in (MISSION_START, INITIALISE))
        require(start == MISSION_START[0], f'The 2.12 {name} has its own mission start')
        require(initialise == INITIALISE[0] or calls(image, initialise, INITIALISE[0]),
                f'The 2.12 {name} does not use the base initialisation')
        classes[name] = f'{table:08x}'
    return classes


def mission_start_rule(engine_raw):
    """{'basis', 'states': {authored value: state}, 'inactive_state', evidence} of the 2.12 engine."""
    engine = source_sets.check(source_sets.V212, 'engine', engine_raw)
    image = native_matcher.Image(engine_raw)
    check_function(image, MISSION_START, 'mission start')
    check_function(image, INITIALISE, 'initialisation')
    check_request(image)
    classes = check_classes(image, runpy.run_path(str(TOOLS / 'project-retail-v212-domination-sim-schedule.py')))
    return {'basis': BASIS, 'engine_sha256': engine, 'inactive_state': 0,
            'states': {value: saved_state(image, value) for value in AUTHORED_VALUES},
            'functions': {'mission_start': f'{MISSION_START[0]:08x}', 'initialise': f'{INITIALISE[0]:08x}'},
            'class_vtables': classes}


def requested_state(rule, authored_initial, active):
    """The state one authored objective holds right after mission start."""
    require(active in (True, False) and type(authored_initial) is int and authored_initial in rule['states'],
            'Mission start needs the authored InitialActiveState and Active flag')
    return rule['states'][authored_initial] if active else rule['inactive_state']
