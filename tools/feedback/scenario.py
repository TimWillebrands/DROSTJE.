import argparse
import hashlib
import json
import os
import re
import subprocess
import tempfile
import time
from contextlib import ExitStack
from pathlib import Path


def command(args, **kwargs):
    return subprocess.run(args, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                          text=True, errors='replace', **kwargs)


def fixture(root):
    repo = Path(root, 'target-repo')
    repo.mkdir()
    env = {k: v for k, v in os.environ.items() if not k.startswith('GIT_')}
    (repo / 'notes.txt').write_text('before\n')
    for args in (['init', '-q'], ['add', 'notes.txt'],
                 ['-c', 'user.name=Fixture', '-c', 'user.email=fixture@localhost',
                  '-c', 'commit.gpgSign=false', '-c', 'core.hooksPath=/dev/null', 'commit', '-qm', 'init']):
        command(['git', *args], cwd=repo, env=env, check=True)


def source(root, site):
    if not site:
        return None
    filename, number = site.rsplit(':', 1)
    path = (root / filename).resolve()
    if not path.is_relative_to(root) or path.suffix != '.rs':
        return None
    try:
        data = path.read_bytes()
        line = data.splitlines()[int(number) - 1]
    except (OSError, IndexError):
        return None
    if re.match(rb'\s*(?:std::)?assert(?:_eq|_ne)?!\s*\(', line):
        return hashlib.sha256(data).hexdigest()


def classify(root, test, site, result):
    lines = result.stdout.splitlines()
    terminal = [line for line in lines if line.startswith(f'test {test} ... ')]
    if terminal == [f'test {test} ... ok'] and result.returncode == 0:
        return 'passed'
    if terminal != [f'test {test} ... FAILED'] or result.returncode != 101:
        if not terminal and result.returncode == 101 and 'running 1 test' not in lines and re.search(r'^error(?:\[|:)', result.stderr, re.M):
            return 'setup_failed'
        return 'unknown'
    panics = re.findall(r"^thread '([^']+)'(?: \(\d+\))? panicked at (.+\.rs):(\d+):(\d+):$", result.stdout, re.M)
    if len(panics) != 1 or panics[0][0] != test:
        return 'unknown'
    _, file, number, column = panics[0]
    path = (root / file).resolve()
    if not path.is_relative_to(root):
        return 'setup_failed'
    actual = f'{path.relative_to(root)}:{number}'
    if site and site != actual:
        return 'setup_failed'
    if source(root, actual):
        line = path.read_bytes().splitlines()[int(number) - 1]
        if re.match(rb'(?:std::)?assert(?:_eq|_ne)?!', line[int(column) - 1:]):
            return 'failed'
    return 'setup_failed'


def record(root, args):
    from evidence import Run

    revision = command(['git', 'rev-parse', '--verify', 'HEAD'], cwd=root, check=True).stdout.strip()
    previous = Path.cwd()
    os.chdir(root)
    try:
        run = Run(args.test, revision)
        start = time.monotonic_ns()
        digest = source(root, args.assertion)
        try:
            with ExitStack() as stack:
                env = os.environ.copy()
                cargo = ['cargo', 'test', '--color', 'never', '-p', args.package, '--lib']
                flags = ['--exact', '--test-threads=1', '--format=pretty']
                if args.runtime_qa:
                    directory = stack.enter_context(tempfile.TemporaryDirectory())
                    fixture(directory)
                    env.update(DROSTJE_RUNTIME_FIXTURE=directory, RUST_MIN_STACK='8388608')
                    cargo += ['--features', 'runtime-qa']
                    flags.append('--ignored')
                env.pop('RUST_TEST_NOCAPTURE', None)
                run.event('test_started', (time.monotonic_ns() - start) // 1000000)
                result = command([*cargo, '--', *flags, args.test], env=env)
                verdict = classify(root, args.test, args.assertion, result)
        except (OSError, subprocess.CalledProcessError):
            verdict = 'setup_failed'
        run.finish(verdict, (time.monotonic_ns() - start) // 1000000)
        return {'run_id': run.id, 'verdict': verdict}, digest
    finally:
        os.chdir(previous)


def main(argv=None):
    parser = argparse.ArgumentParser()
    modes = parser.add_subparsers(dest='mode', required=True)
    for mode in ('record', 'compare'):
        sub = modes.add_parser(mode)
        sub.add_argument('test')
        sub.add_argument('--package', default='drostje')
        sub.add_argument('--runtime-qa', action='store_true')
        sub.add_argument('--assertion', metavar='FILE:LINE', required=mode == 'compare')
        if mode == 'compare':
            sub.add_argument('before', type=Path)
            sub.add_argument('after', type=Path)
    args = parser.parse_args(argv)
    if not re.fullmatch(r'\w+(?:::\w+)*', args.test):
        parser.error('expected an exact libtest name')
    if args.assertion and not re.fullmatch(r'[^:\n]+\.rs:[1-9]\d*', args.assertion):
        parser.error('expected a relative Rust source path and positive line number')
    if args.mode == 'record':
        result, _ = record(Path.cwd(), args)
        print(json.dumps(result))
        return int(result['verdict'] != 'passed')
    roots = [p.resolve() for p in (args.before, args.after)]
    if roots[0] == roots[1] or not all((p / '.git').exists() for p in roots):
        parser.error('expected two distinct existing worktree roots')
    before, first = record(roots[0], args)
    after, second = record(roots[1], args)
    checks = {'same_assertion_source': first is not None and first == second,
              'before_failed_assertion': before['verdict'] == 'failed',
              'after_passed': after['verdict'] == 'passed'}
    proved = all(checks.values())
    print(json.dumps(dict(before=before, after=after, checks=checks,
                          proof='proved' if proved else 'not_proved')))
    return int(not proved)


if __name__ == '__main__':
    raise SystemExit(main())
