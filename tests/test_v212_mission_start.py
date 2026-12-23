"""SYNTHETIC checks of the 2.12 mission-start rule: invented instruction words, tokens and states."""
from pathlib import Path
import runpy
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'tools/extraction'))
import v212_mission_start as mission  # noqa: E402

JT = runpy.run_path(str(ROOT / 'tests/test_v212_pool_census_join.py'))
h, OBJ, MAP = JT['h'], JT['OBJ'], JT['MAP']


def word(op, target, base, value):
    return op << 26 | target << 21 | base << 16 | value & 0xffff


def branch(at, to, true, bit):
    return word(16, 12 if true else 4, bit, to - at)


class Image:
    """Instruction words by address."""

    def __init__(self, words):
        self.words = words

    def word(self, address):
        return self.words[address]


def program(default=2, saved=mission.SAVED_OFFSET):
    """The authored value 5 stores 8, 6 stores 9, everything else `default`."""
    at = mission.AUTHORED_LOAD
    code = [word(32, 3, 9, 900), word(11, 28, 3, 5), branch(at + 8, at + 0x40, True, 30),
            word(11, 28, 3, 6), branch(at + 16, at + 0x50, True, 30),
            word(14, 0, 0, default), word(36, 0, 25, saved)]
    words = {at + 4 * index: value for index, value in enumerate(code)}
    for offset, state in ((0x40, 8), (0x50, 9)):
        words.update({at + offset: word(14, 0, 0, state), at + offset + 4: word(36, 0, 25, saved)})
    return words


class SavedStateTests(unittest.TestCase):
    def test_every_authored_value_reaches_the_state_its_branch_stores(self):
        image = Image(program())
        self.assertEqual([mission.saved_state(image, value) for value in (0, 4, 5, 6, 7)], [2, 2, 8, 9, 2])

    def test_other_code_is_refused(self):
        with self.assertRaisesRegex(ValueError, 'does not lead to a saved state'):
            mission.saved_state(Image(program(saved=4)), 0)
        with self.assertRaisesRegex(ValueError, 'Unexpected saved objective state'):
            mission.saved_state(Image(program(default=30)), 0)
        words = program()
        words[mission.AUTHORED_LOAD] = word(14, 3, 0, 0)
        with self.assertRaisesRegex(ValueError, 'not loaded where expected'):
            mission.saved_state(Image(words), 0)

    def test_the_request_stands_behind_the_active_flag(self):
        load = mission.ACTIVE_LOAD
        words = {load: word(34, 0, 9, 64), load + 4: word(11, 28, 0, 0), load + 8: branch(load + 8, load + 0x20, True, 30),
                 mission.SAVED_LOAD: word(32, 4, 30, mission.MACHINE_OFFSET + mission.SAVED_OFFSET)}
        mission.check_request(Image(words))
        words[load + 8] = branch(load + 8, load + 0x20, False, 30)
        with self.assertRaisesRegex(ValueError, 'behind the Active flag'):
            mission.check_request(Image(words))


class JoinTests(unittest.TestCase):
    RULE = {'basis': mission.BASIS, 'inactive_state': 0, 'states': {0: 1, 1: 3, 2: 0}}

    def startup(self, states):
        phase = JT['loaded_phase'](states=states)
        phase['phase'] = 'mission_started'
        phase.pop('squads')
        census = JT['J']['load_census'](JT['raw'](JT['census'](phases=[JT['loaded_phase'](), phase])))
        model = JT['J']['load_authored']([('authored', JT['raw'](JT['neutral']()))], MAP)
        return JT['J']['join'](census, model, rule=self.RULE)['objective-slot-bindings']['startup']

    def test_the_engine_rule_fills_in_what_our_server_never_sent(self):
        startup = self.startup((3, 0, 0))  # a was published, b was not, c is authored inactive
        self.assertEqual(startup['basis'], mission.BASIS)
        self.assertEqual(startup['not_published_by_our_server'], [h(OBJ['b'])])
        rows = {row['token']: row for row in startup['observed']}
        self.assertEqual([(rows[h(OBJ[name])]['mission_started_state'], rows[h(OBJ[name])]['client_state'])
                          for name in 'abc'], [(3, 3), (3, 0), (0, 0)])
        self.assertEqual((startup['desired_mapping'], startup['conflicting_initial_states']), ({'1': 3}, {}))

    def test_a_client_state_the_rule_does_not_explain_is_refused(self):
        with self.assertRaisesRegex(ValueError, 'not in the 3 the 2.12 engine requests'):
            self.startup((3, 7, 0))
        with self.assertRaisesRegex(ValueError, 'Active flag'):
            mission.requested_state(self.RULE, None, True)


if __name__ == '__main__':
    unittest.main()
