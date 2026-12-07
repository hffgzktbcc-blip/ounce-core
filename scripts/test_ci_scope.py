import unittest
import json
import os
from pathlib import Path
import subprocess
import sys
import textwrap
from ci_scope import classify


class ScopeTest(unittest.TestCase):
    def test_metadata_does_not_need_rust(self):
        self.assertFalse(classify(['docs/PLAN.md', 'AGENTS.md', 'README.md', 'docs/guide.md'])['runtime'])

    def test_runtime_and_policy_changes_keep_full_regression(self):
        for path in ['src/cpu/decoder.rs', 'crates/ounce-nce/src/exec.rs', 'Cargo.lock',
                     '.github/workflows/ci.yml', 'scripts/ci_scope.py', 'clippy.toml',
                     'scripts/check_packaged_features.py']:
            with self.subTest(path=path):
                self.assertTrue(classify([path])['runtime'])

    def test_instruction_budget_and_linux_elf_changes_run_the_runtime_job(self):
        for path in ['tests/insn-budgets.json', 'scripts/insn_budgets.py', 'tests/linux-elf/bin/memory.elf']:
            with self.subTest(path=path):
                self.assertEqual(classify([path]), {'runtime': True})

    def test_workflow_tools_and_demo_changes_run_relevant_checks(self):
        self.assertFalse(classify(['scripts/agent_workflow.py'])['runtime'])

    def test_required_ci_summaries_accept_only_applicable_successes(self):
        workflow = (Path(__file__).resolve().parents[1] / '.github/workflows/ci.yml').read_text()
        script = textwrap.dedent(workflow.split("python3 - <<'PYTHON'\n", 1)[1].split('          PYTHON', 1)[0])
        results = {name: {'result': 'skipped'} for name in
                   ('changes', 'legal-guardrails', 'tooling', 'release-notice-packaging', 'lint', 'msrv', 'test',
                    'native-jit', 'nce', 'packaged-crate')}
        for name in ('changes', 'legal-guardrails', 'tooling', 'release-notice-packaging'):
            results[name]['result'] = 'success'
        results['changes']['outputs'] = {'runtime': 'false'}

        def run():
            return subprocess.run([sys.executable, '-c', script], capture_output=True, text=True,
                                  env=dict(os.environ, RESULTS=json.dumps(results), GITHUB_EVENT_NAME='push')).returncode

        self.assertEqual(run(), 0)  # docs: heavy jobs intentionally skipped
        results['release-notice-packaging']['result'] = 'failure'
        self.assertNotEqual(run(), 0)
        results['release-notice-packaging']['result'] = 'success'
        results['tooling']['result'] = 'failure'
        self.assertNotEqual(run(), 0)
        results['tooling']['result'] = 'success'
        results['changes']['outputs'] = {'runtime': 'true'}
        self.assertNotEqual(run(), 0)  # a skipped runtime job is not a pass
        for job in results:
            results[job]['result'] = 'success'
        self.assertEqual(run(), 0)
        # warnings, the stated minimum Rust and the packaged crate are enforced, not advisory
        for job in ('lint', 'msrv', 'packaged-crate'):
            results[job]['result'] = 'failure'
            self.assertNotEqual(run(), 0)
            results[job]['result'] = 'success'
        results['nce']['result'] = 'cancelled'
        self.assertNotEqual(run(), 0)


if __name__ == '__main__':
    unittest.main()
