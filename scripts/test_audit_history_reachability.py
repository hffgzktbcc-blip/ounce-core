import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import audit_history_reachability


def git_output(*args, cwd):
    return subprocess.run(
        ['git', *args], cwd=cwd, capture_output=True, text=True, check=True
    ).stdout.strip()


class AuditHistoryReachabilityTest(unittest.TestCase):
    def make_repo(self, branch, commit=False):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        subprocess.run(
            ['git', 'init', '-q', '-b', branch], cwd=root, check=True
        )
        if commit:
            subprocess.run(
                ['git', '-c', 'user.name=t', '-c', 'user.email=t@example.com',
                 'commit', '--allow-empty', '-q', '-m', 'x'],
                cwd=root, check=True,
            )
        return root

    def enter(self, root):
        old = os.getcwd()
        self.addCleanup(os.chdir, old)
        os.chdir(root)

    def test_main_branch_snapshot(self):
        root = self.make_repo('main', commit=True)
        self.enter(root)
        commit = git_output('rev-parse', 'HEAD', cwd=root)
        tree = git_output('rev-parse', 'HEAD^{tree}', cwd=root)
        self.assertEqual(
            audit_history_reachability.resolve_main_snapshot(),
            ('refs/heads/main', commit, tree),
        )

    def test_no_main_branch_returns_nones(self):
        root = self.make_repo('dev')
        self.enter(root)
        self.assertEqual(
            audit_history_reachability.resolve_main_snapshot(),
            (None, None, None),
        )

    def test_git_failure_raises_unless_check_is_false(self):
        root = self.make_repo('main', commit=True)
        self.enter(root)
        with self.assertRaises(RuntimeError):
            audit_history_reachability.git('rev-parse', '--verify', 'no-such-ref')
        result = audit_history_reachability.git(
            'rev-parse', '--verify', 'no-such-ref', check=False
        )
        self.assertNotEqual(result.returncode, 0)


if __name__ == '__main__':
    unittest.main()
