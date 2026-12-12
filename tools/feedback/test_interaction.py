import io
import unittest
from contextlib import redirect_stdout
from unittest.mock import patch

import interaction


class InteractionTests(unittest.TestCase):
    def test_preview_never_starts_a_process(self):
        with patch.object(interaction.subprocess, 'run') as run, redirect_stdout(io.StringIO()) as out:
            self.assertEqual(interaction.main(['command', 'question']), 0)
        run.assert_not_called()
        self.assertIn('Just the command', out.getvalue())
        self.assertIn('optional note', out.getvalue())

    def test_only_visible_completed_answers_count(self):
        report = dict(outcome='Completed', stop='settled', messages=[dict(text=' ')])
        self.assertEqual(interaction.delivery(report), 'empty')
        report['messages'] = [dict(text='npm run dev:local')]
        self.assertEqual(interaction.delivery(report), 'text')
        report['pages'] = [dict(placement='conversation')]
        self.assertEqual(interaction.delivery(report), 'conversation')
        report['pages'][0]['placement'] = 'composer'
        self.assertEqual(interaction.delivery(report), 'composer')
        report['stop'] = 'turn timeout'
        self.assertEqual(interaction.delivery(report), 'unknown')
        report['stop'] = 'settled'
        report['errors'] = ['show_artifact']
        self.assertEqual(interaction.delivery(report), 'tool error')
        report['outcome'] = None
        self.assertEqual(interaction.delivery(report), 'unknown')
        report['requests'] = ['Confirm']
        self.assertEqual(interaction.delivery(report), 'waiting')

    def test_stops_after_an_unsettled_turn(self):
        with patch.object(interaction, 'run_case', return_value={}) as run, redirect_stdout(io.StringIO()):
            self.assertNotEqual(interaction.main(['--live', 'command', 'visual']), 0)
        run.assert_called_once()

    def test_completed_turn_in_the_wrong_place_fails_the_check(self):
        report = dict(outcome='Completed', stop='settled', pages=[dict(placement='conversation')])
        with patch.object(interaction, 'run_case', return_value=report), redirect_stdout(io.StringIO()):
            self.assertEqual(interaction.main(['--live', 'report']), 0)
            self.assertEqual(interaction.main(['--live', 'question']), 1)


if __name__ == '__main__':
    unittest.main()
