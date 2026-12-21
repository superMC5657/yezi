import os
import subprocess
import unittest
from pathlib import Path
from unittest.mock import patch

from ci_plan import passed, plan, select

ROOT = Path(__file__).resolve().parents[2]


class SelectionTests(unittest.TestCase):
    def test_paths(self):
        for path, expected in [
            ("apps/gpui/src/main.rs", "gpui"),
            ("apps/tauri/src-tauri/src/lib.rs", "tauri"),
            ("apps/tauri/src/main.tsx", "web"),
            ("pnpm-lock.yaml", "web"),
            ("README.en.md", "docs"),
            ("docs/guides/logging.md", "docs"),
            (".scratch/topic/spec.md", "docs"),
            ("apps/gpui/README.md", "gpui"),
            ("Cargo.lock", "workspace"),
            ("crates/yezi-core/src/lib.rs", "workspace"),
            (".github/workflows/ci.yml", "workspace"),
            ("unknown", "workspace"),
        ]:
            with self.subTest(path=path):
                self.assertEqual(select([path, "README.md"]), expected)

    def test_combined_scopes(self):
        rust = "apps/tauri/src-tauri/build.rs"
        for other in ("apps/tauri/src/main.tsx", "pnpm-workspace.yaml"):
            self.assertEqual(select([rust, other]), "web")
            self.assertEqual(select([other, rust]), "web")
            self.assertEqual(select([other, "apps/gpui/build.rs"]), "workspace")
        self.assertEqual(select([rust, "apps/gpui/build.rs"]), "workspace")

    @patch.dict(os.environ, GITHUB_EVENT_NAME="pull_request", BASE_SHA="abc", HEAD_SHA="def")
    @patch("subprocess.check_output")
    def test_deleted_and_renamed_paths(self, diff):
        diff.return_value = b"apps/gpui/deleted.rs\0apps/tauri/new.ts\0"
        self.assertEqual(plan(), "workspace")
        self.assertIn("--no-renames", diff.call_args.args[0])
        self.assertIn("abc...def", diff.call_args.args[0])
        diff.return_value = b"apps/gpui/deleted.rs\0"
        self.assertEqual(plan(), "gpui")
        for invalid in (b"", b"apps/gpui/file.rs", b"apps/gpui/\xff\0"):
            diff.return_value = invalid
            self.assertEqual(plan(), "workspace")
        diff.side_effect = subprocess.CalledProcessError(1, "git")
        self.assertEqual(plan(), "workspace")
        del os.environ["BASE_SHA"]
        self.assertEqual(plan(), "workspace")

    def test_full_ci_events(self):
        for event in ("push", "workflow_dispatch"):
            with patch.dict(os.environ, GITHUB_EVENT_NAME=event):
                self.assertEqual(plan(), "workspace")

    def test_gate(self):
        for scope, quality, rust in [
            ("docs", "skipped", "skipped"),
            ("gpui", "skipped", "success"),
            ("tauri", "success", "success"),
            ("web", "success", "success"),
            ("workspace", "success", "success"),
        ]:
            needs = {
                "changes": {"result": "success", "outputs": {"scope": scope}},
                "quality": {"result": quality},
                "rust": {"result": rust},
            }
            self.assertTrue(passed(needs, "pull_request"))
            for event in ("push", "workflow_dispatch"):
                self.assertEqual(passed(needs, event), scope == "workspace")
            for job, details in needs.items():
                for status in {"failure", "cancelled", "skipped", "success"} - {details["result"]}:
                    with self.subTest(scope=scope, job=job, status=status):
                        self.assertFalse(passed({**needs, job: {"result": status}}, "pull_request"))
                self.assertFalse(passed({k: v for k, v in needs.items() if k != job}, "pull_request"))
            for invalid in ("", "unknown", "core"):
                needs["changes"]["outputs"]["scope"] = invalid
                self.assertFalse(passed(needs, "pull_request"))


class RustChecks(unittest.TestCase):
    def test_daily_and_manual_workflows_are_separate(self):
        workflows = ROOT / ".github/workflows"
        daily = (workflows / "ci.yml").read_text(encoding="utf-8")
        isolated = (workflows / "independent-builds.yml").read_text(encoding="utf-8")
        for workflow in (daily, isolated):
            self.assertEqual(workflow.count("matrix:"), 1)
            self.assertIn("os: [windows-latest, ubuntu-22.04, macos-latest]", workflow)
            self.assertIn("run: bash .github/scripts/check-rust.sh", workflow)
        self.assertEqual(daily.count("pnpm install --frozen-lockfile"), 1)
        self.assertIn("pnpm build:demo", daily)
        self.assertIn("needs: [changes, quality, rust]", daily)
        self.assertIn("scope: [core, gpui, tauri]", isolated)
        self.assertRegex(isolated, r"\non:\s+workflow_dispatch:\s+permissions:\s+contents: read")
        self.assertIn("cargo xtask bundle --channel preview", isolated)
        self.assertIn('"createUpdaterArtifacts":false', isolated)
        for forbidden in ("secrets.", "--sign", "upload-artifact", "gh release", "git push"):
            self.assertNotIn(forbidden, isolated)

    def commands(self, scope, runner="Linux"):
        # Exercise the real shell branches without installing packages or compiling.
        bash = "bash"
        if os.name == "nt":
            git = subprocess.check_output(["git", "--exec-path"], text=True).strip()
            bash = str(Path(git).parents[2] / "bin/bash.exe")
        script = (ROOT / ".github/scripts/check-rust.sh").read_text(encoding="utf-8")
        return subprocess.check_output(
            [bash, "-s"],
            input='sudo() { echo "sudo $*"; }\ncargo() { echo "cargo $*"; }\n' + script,
            env={**os.environ, "SCOPE": scope, "RUNNER_OS": runner},
            text=True,
        ).splitlines()

    def test_rust_targets_and_linux_dependencies(self):
        for scope, target in [
            ("workspace", "--workspace"),
            ("gpui", "-p yezi-gpui"),
            ("tauri", "-p yezi-tauri"),
            ("web", "-p yezi-tauri"),
            ("core", "--workspace --exclude yezi-tauri --exclude yezi-gpui"),
        ]:
            with self.subTest(scope=scope):
                commands = self.commands(scope)
                deps = next(line for line in commands if line.startswith("sudo apt-get install"))
                self.assertEqual("libwebkit" in deps, scope in {"web", "tauri", "workspace"})
                self.assertEqual("libxkbcommon" in deps, scope in {"gpui", "workspace"})
                checks = [
                    f"cargo clippy --locked {target} --all-targets -- -D warnings",
                    f"cargo test --locked {target}",
                ]
                self.assertEqual(self.commands(scope, "Windows"), checks)
                self.assertEqual(self.commands(scope, "macOS"), checks)
                linux = ["cargo fmt --all -- --check", *checks]
                if scope in {"gpui", "tauri", "web"}:
                    linux.append("cargo test --locked -p yezi-core --test architecture_guards")
                if scope == "gpui":
                    linux.append("cargo test --locked -p xtask")
                self.assertEqual([line for line in commands if line.startswith("cargo ")], linux)


if __name__ == "__main__":
    unittest.main()
