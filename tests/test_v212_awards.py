"""Synthetic award script and indexed key table."""
import runpy
import unittest
from pathlib import Path

tool = runpy.run_path(str(Path(__file__).resolve().parents[1] / "tools/extraction/extract-v212-awards.py"))

ROW = '''CharacterAward0 = { CharacterAward = { -- empty
} },
CharacterAward1 = { CharacterAward = {
 Name = "RIBBONS_Synthetic", Desc = "D", Stat = "kCharStatEscalationTest",
 Value = 3, CashAward = 77,
} },'''
SCRIPT = ('CharacterAwardTable = { EscalationQuickVictoryTime = 5, EscalationEnemyFactionMinKills = 2, '
          'Medals = { Awards = {' + ROW.replace('RIBBONS', 'MEDALS').replace('77', '0') +
          '} }, Ribbons = { Awards = {' + ROW + '} }, }')


class Catalog(unittest.TestCase):
    def test_holes_scope_and_cash(self):
        medal, ribbon = tool['extract'](SCRIPT, {'kCharStatEscalationTest': 132}, {'match': 12, 'career': 0})
        self.assertEqual((medal['xp'], ribbon['xp']), (0, 12))
        self.assertEqual((medal['id'], medal['scope'], medal['cash']), (1, 'career', 0))
        self.assertEqual((ribbon['id'], ribbon['scope'], ribbon['mode'], ribbon['cash'],
                          ribbon['stat'], ribbon['threshold']), (1, 'match', 'escalation', 77, 132, 3))

    def test_bad_input(self):
        for change in ('Value = 0', 'Value = 3, Value = 2', 'Bonus = 1', 'Value = f()'):
            with self.subTest(change=change), self.assertRaises(ValueError):
                tool['extract'](SCRIPT.replace('Value = 3', change), {'kCharStatEscalationTest': 132}, {'match': 12, 'career': 0})
        with self.assertRaises(ValueError):
            tool['extract'](SCRIPT, {}, {'match': 12, 'career': 0})
        with self.assertRaises(ValueError):
            tool['extract'](SCRIPT.replace('Award1', 'Award0'), {'kCharStatEscalationTest': 132}, {'match': 12, 'career': 0})

    def test_wrong_build(self):
        with self.assertRaises(ValueError):
            tool['project'](SCRIPT.encode(), b'not an ELF', b'wrong XP table')


if __name__ == '__main__':
    unittest.main()
