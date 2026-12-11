import io
import json
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, patch

import scenario


class ScenarioTests(unittest.TestCase):
    def test_compare_real_libtests(self):
        with tempfile.TemporaryDirectory() as directory:
            roots = []
            for name, value in [('before', 'false'), ('after', 'true')]:
                parent = Path(directory, name)
                parent.mkdir()
                scenario.fixture(parent)
                root = parent / 'target-repo'
                roots.append(str(root))
                (root / 'Cargo.toml').write_text('[package]\nname="drostje"\nversion="0.1.0"\nedition="2021"\n[features]\nruntime-qa=[]\n[lib]\npath="lib.rs"\n')
                (root / 'value.rs').write_text(value)
                (root / 'lib.rs').write_text('#[test]\n#[ignore]\nfn probe() {\n    let fx = std::env::var("DROSTJE_RUNTIME_FIXTURE").unwrap();\n    assert!(std::path::Path::new(&fx).join("target-repo/notes.txt").exists());\n    assert!(include!("value.rs"));\n}\n')
            runs = []

            def new_run(test, revision):
                runs.append(str(Path.cwd()))
                return Mock(id=f'id-{len(runs)}')

            def compare(site):
                with redirect_stdout(io.StringIO()) as output:
                    status = scenario.main(['compare', 'probe', *roots, '--runtime-qa', '--assertion', site])
                return status, json.loads(output.getvalue())

            with patch.dict(sys.modules, evidence=SimpleNamespace(Run=new_run)):
                status, result = compare('lib.rs:6')
                self.assertEqual((status, result['proof']), (0, 'proved'), result)
                self.assertEqual(runs, [str(Path(r).resolve()) for r in roots])
                self.assertEqual(result['after']['run_id'], 'id-2')
                status, result = compare('lib.rs:5')
                self.assertEqual((status, result['before']['verdict']), (1, 'setup_failed'))
                path = Path(roots[1], 'lib.rs')
                path.write_text(path.read_text().replace('include!("value.rs")', 'true'))
                status, result = compare('lib.rs:6')
                self.assertEqual((status, result['checks']['same_assertion_source']), (1, False))

    def test_no_exact_terminal_is_unknown(self):
        for output in ['', 'test probe_extra ... ok', 'test probe ... ignored']:
            result = SimpleNamespace(stdout=output, stderr='', returncode=0)
            self.assertEqual(scenario.classify(Path.cwd(), 'probe', None, result), 'unknown')


if __name__ == '__main__':
    unittest.main()
