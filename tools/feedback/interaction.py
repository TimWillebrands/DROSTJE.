import argparse
import json
import os
import subprocess
import tempfile
from pathlib import Path

from scenario import fixture


NOTES = (
    'Local demo notes: `npm run dev:local` opens a test server at http://127.0.0.1:17834/test '
    'with simulated sign-in and Graph storage on the next port. Alice and Bob can edit the '
    'same diagram in two tabs without Microsoft credentials. Demo data resets on restart. '
    'The browser suite (`npm run test:browser`) uses the same two ports by default. Setting '
    'KLADJE_TEST_PORT changes the browser suite’s first port. Use only these facts. '
    'Do not run commands, visit websites or change files.'
)
CASES = {
    'command': ('text', 'Which command starts the local demo? Just the command, please.'),
    'short': ('text', 'Can I try the two-user demo without Microsoft credentials? '
              'Keep it to one short sentence.'),
    'simple': ('text', 'Before we go any further, ask whether I want to keep the manual '
               'demo running. Wait for my answer.'),
    'report': ('conversation', 'Make a compact, formatted handoff report for a teammate comparing '
               'the manual demo and the browser suite. Include commands, a port-conflict '
               'workaround using 17844, and the data-loss caveat.'),
    'visual': ('conversation', 'Make an interactive visual port planner for the demo and browser '
               'suite. Show the two pairs of ports together. Let me change the browser suite '
               'start port, highlight any overlaps, and give the exact command to run the suite. '
               'Start at 17844.'),
    'open': ('conversation', 'I keep colliding with my teammates’ demos. Can you give us something '
             'reusable here that helps a teammate pick a safe pair of suite ports and get the command '
             'right? It should still be useful if they pick a different start port tomorrow.'),
    'question': ('composer', 'Before preparing a QA checklist, ask me to choose the manual demo, '
                 'the automated suite or both, and let me add an optional note. Wait for my answer.'),
}


def delivery(report):
    if report.get('requests'):
        return 'waiting'
    if report.get('stop') == 'error':
        return 'error'
    if report.get('outcome') != 'Completed':
        return report.get('outcome') or 'unknown'
    if report.get('stop') != 'settled':
        return 'unknown'
    if report.get('errors'):
        return 'tool error'
    pages = report.get('pages')
    if pages:
        return pages[-1]['placement']
    if any(m.get('text', '').strip() for m in report.get('messages', [])):
        return 'text'
    return 'empty'


def run_case(case, prompt, args):
    root = Path(tempfile.mkdtemp(prefix=f'drostje-{case}-')).resolve()
    print(f'{case}  {root}', flush=True)
    fixture(root)
    request = dict(case=case, prompt=prompt, model=args.model, effort=args.effort, read_only=args.read_only)
    (root / 'request.json').write_text(json.dumps(request))
    env = {k: v for k, v in os.environ.items() if not k.startswith('GIT_')}
    env.update(DROSTJE_RUNTIME_FIXTURE=str(root), DROSTJE_DATA_DIR=str(root / 'data'),
               RUST_MIN_STACK='8388608')
    subprocess.run(['cargo', 'run', '--quiet', '--features', 'runtime-qa', '--example',
                    'interaction_probe', '--', '--live'], cwd=Path(__file__).resolve().parents[2],
                   env=env, check=True)
    return json.loads((root / 'report.json').read_text())


def main(argv=None):
    parser = argparse.ArgumentParser(allow_abbrev=False,
                                     description='Preview prompts or run live Codex turns in the macOS desktop.')
    parser.add_argument('cases', choices=CASES, nargs='+')
    parser.add_argument('--live', action='store_true', help='Send one provider turn per case. Usage may incur charges.')
    parser.add_argument('--model', help='Codex model ID, defaults to the harness selection')
    parser.add_argument('--effort', help='Reasoning effort supported by the selected model')
    parser.add_argument('--read-only', action='store_true', help='Use Codex read-only permissions')
    args = parser.parse_args(argv)
    if len(set(args.cases)) != len(args.cases):
        parser.error('Specify each case once')
    passed = True
    for case in args.cases:
        expected, task = CASES[case]
        prompt = f'{NOTES}\n\n{task}'
        if not args.live:
            print(f'{case}  expected {expected}\n{prompt}\n')
            continue
        report = run_case(case, prompt, args)
        actual = delivery(report)
        tokens = (report.get('spend') or {}).get('tokens', {}).get('output')
        print(f'{case}  {actual}  expected {expected}  {report.get("elapsed_ms")} ms  {tokens} output tokens')
        if actual not in ('text', 'conversation', 'composer'):
            return 1
        passed &= actual == expected
    return int(not passed)


if __name__ == '__main__':
    raise SystemExit(main())
