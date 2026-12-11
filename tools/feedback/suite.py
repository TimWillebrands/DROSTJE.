import argparse
import json
import re
import subprocess
import sys
import time

from evidence import Run


class Results:
    def __init__(self):
        self.counts = dict(passed=0, failed=0, ignored=0)
        self.failure = {}
        self.await_reason = False
        self.compiler_error = None

    def observe(self, line):
        result = re.fullmatch(r'test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored; .*', line)
        if result:
            for key, value in zip(self.counts, result.groups()):
                self.counts[key] += int(value)
        if self.await_reason:
            self.await_reason = False
            if 'path must be shorter than SUN_LEN' in line:
                self.failure['reason'] = 'Unix socket path must be shorter than SUN_LEN'
            elif 'assertion' in line:
                self.failure['reason'] = 'assertion failed'
            else:
                error = re.search(r'kind: ([A-Za-z]{1,48})\b', line)
                self.failure['reason'] = 'panic' if not error else 'I/O error: ' + error[1]
        if not self.failure:
            match = re.fullmatch(r"thread '([\w:]{1,300})'(?: \(\d+\))? panicked at ([\w./-]{1,256}\.rs):(\d+):(\d+):", line)
            if match:
                self.failure['test'] = match[1]
                if not match[2].startswith('/') and '..' not in match[2].split('/'):
                    self.failure['location'] = ':'.join(match.groups()[1:])
                self.await_reason = True
        rerun = re.fullmatch(r'error: test failed, to rerun pass `(?:-p ([\w-]+) )?(--lib|--(?:test|bin) [\w-]+)`', line)
        if rerun and 'test' in self.failure:
            package = ['-p', rerun[1]] if rerun[1] else []
            self.failure['rerun_argv'] = ['cargo', 'test', *package, *rerun[2].split(), self.failure['test'], '--', '--exact']
        compiler = re.match(r'^error\[(E\d{4})\]:', line)
        if compiler and self.compiler_error is None:
            self.compiler_error = compiler[1]

    def verdict(self, code):
        if code and self.counts['failed']:
            return 'failed'
        if code and self.compiler_error:
            return 'setup_failed'
        if code == 0 and self.counts['passed'] and not self.counts['failed']:
            return 'passed'
        return 'unknown'


def main():
    parser = argparse.ArgumentParser(description='Run Cargo tests and retain diagnostic evidence for handoff')
    parser.add_argument('-p', '--package')
    parser.add_argument('--lib', action='store_true')
    parser.add_argument('--exact', metavar='TEST')
    args = parser.parse_args()
    cmd = ['cargo', 'test', '--color', 'never']
    if args.package:
        cmd += ['-p', args.package]
    if args.lib:
        cmd.append('--lib')
    if args.exact:
        cmd += [args.exact, '--', '--exact']
    revision = subprocess.check_output(['git', 'rev-parse', 'HEAD'], text=True).strip()
    run = Run(' '.join(cmd), revision)
    start = time.monotonic()
    print('Feedback run:', run.id, file=sys.stderr, flush=True)
    run.event('cargo_started', 0)
    results = Results()
    with subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors='replace') as cargo:
        for line in cargo.stdout:
            sys.stderr.write(line)
            results.observe(line.rstrip('\r\n'))
        code = cargo.wait()
    verdict = results.verdict(code)
    report = dict(counts=results.counts, first_panic=results.failure or None, compiler_error=results.compiler_error, exit_code=code)
    run.finish(verdict, round((time.monotonic()-start)*1000), report)
    print(json.dumps(dict(run_id=run.id, verdict=verdict, **report)))
    return code if code > 0 else int(verdict != 'passed')


if __name__ == '__main__':
    sys.exit(main())
