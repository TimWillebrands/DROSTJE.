import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path


TOOLS = Path(__file__).resolve().parent


class HandoffTest(unittest.TestCase):
    def test_read_failure_after_exit_and_run_only_that_test(self):
        with tempfile.TemporaryDirectory() as worktree:
            root = Path(worktree)
            def invoke(argv, **kwargs):
                return subprocess.run(argv, cwd=root, capture_output=True, text=True, **kwargs)
            invoke(['git', 'init', '-q'], check=True)
            invoke(['git', '-c', 'user.name=Test', '-c', 'user.email=test@localhost', '-c', 'commit.gpgSign=false', 'commit', '--allow-empty', '-qm', 'init'], check=True)
            (root/'Cargo.toml').write_text('[package]\nname="sample"\nversion="0.1.0"\nedition="2024"\n[lib]\npath="lib.rs"')
            (root/'lib.rs').write_text('#[test] fn sample() { assert!(false, "PRIVATE_VALUE"); }\n#[test] fn other() {}')
            result = invoke([sys.executable, '-B', TOOLS/'suite.py'])
            self.assertEqual(result.returncode, 101, result.stderr)
            run = json.loads(result.stdout)['run_id']
            requests = [('initialize', {}), ('notifications/initialized', {}), ('tools/call', {'name': 'run_summary', 'arguments': {'run_id': run}})]
            wire = ''.join(json.dumps(dict(jsonrpc='2.0', method=m, params=p, **({} if i == 1 else {'id': i})))+'\n' for i,(m,p) in enumerate(requests))
            response = invoke([sys.executable, '-B', TOOLS/'mcp_server.py'], input=wire, check=True).stdout
            self.assertNotIn('PRIVATE_VALUE', response)
            summary = json.loads(json.loads(response.splitlines()[-1])['result']['content'][0]['text'])
            self.assertEqual(summary['counts'], dict(passed=1, failed=1, ignored=0))
            failure = summary['first_panic']
            self.assertTrue(failure['location'].startswith('lib.rs:1:'))
            (root/'lib.rs').write_text('#[test] fn sample() {}\n#[test] fn other() { panic!(); }')
            self.assertIn('1 passed; 0 failed', invoke(failure['rerun_argv'], check=True).stdout)
