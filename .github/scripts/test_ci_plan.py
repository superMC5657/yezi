import json
import subprocess
import unittest
from pathlib import Path
from unittest.mock import patch

from ci_plan import ALL, passed, plan, select


class SelectionTests(unittest.TestCase):
    def test_gpui_only_pr_runs_packaging_contracts(self):
        jobs = select(["apps/gpui/src/main.rs"])
        self.assertEqual(jobs, {"architecture", "gpui"})
        workflows = Path(__file__).resolve().parents[1] / "workflows"
        checks = (workflows / "rust-checks.yml").read_text(encoding="utf-8")
        self.assertRegex(
            checks,
            r"(?m)^\s*if: inputs\.scope == 'gpui' && runner\.os == 'Linux'\s+"
            r"run: cargo test --locked -p xtask[ \t]*$",
        )

    def test_paths(self):
        gpui = {"architecture", "gpui"}
        tauri = {"architecture", "tauri", "quality"}
        web = tauri | {"demo"}
        for path, expected in [
            ("apps/gpui/src/main.rs", gpui),
            ("apps/tauri/src-tauri/src/lib.rs", tauri),
            ("apps/tauri/src/main.tsx", web),
            ("pnpm-lock.yaml", web),
            ("docs/logging.md", set()),
            (".scratch/topic/spec.md", set()),
            ("apps/gpui/README.md", gpui),
            ("Cargo.lock", ALL),
            ("crates/yezi-core/src/lib.rs", ALL),
            (".github/workflows/ci.yml", ALL),
            ("unknown", ALL),
        ]:
            with self.subTest(path=path):
                self.assertEqual(select([path]), expected)

    @patch.dict("os.environ", GITHUB_EVENT_NAME="pull_request", BASE_SHA="abc", HEAD_SHA="def")
    @patch("subprocess.check_output")
    def test_deleted_and_renamed_paths(self, diff):
        diff.return_value = b"apps/gpui/deleted.rs\0apps/tauri/new.ts\0"
        self.assertEqual(plan(), ALL - {"workspace", "core"})
        self.assertIn("--no-renames", diff.call_args.args[0])
        self.assertIn("abc...def", diff.call_args.args[0])
        diff.return_value = b"apps/gpui/file.rs"
        self.assertEqual(plan(), ALL)
        diff.side_effect = subprocess.CalledProcessError(1, "git")
        self.assertEqual(plan(), ALL)

    @patch.dict("os.environ", GITHUB_EVENT_NAME="push")
    def test_main(self):
        self.assertEqual(plan(), ALL)

    def test_gate(self):
        for jobs in [set(), ALL, select(["apps/gpui/a", "apps/tauri/b"])]:
            needs = {key: {"result": "success" if key in jobs else "skipped"} for key in ALL}
            needs["changes"] = {"result": "success", "outputs": {"jobs": json.dumps(sorted(jobs))}}
            self.assertTrue(passed(needs))
            for key in jobs | {"changes"}:
                for status in ["failure", "cancelled", "skipped"]:
                    with self.subTest(key=key, status=status):
                        self.assertFalse(passed({**needs, key: {"result": status}}))
            del needs["gpui"]
            self.assertFalse(passed(needs))


if __name__ == "__main__":
    unittest.main()
