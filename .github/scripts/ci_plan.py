"""Choose one Rust matrix for the complete pull request diff."""
import json
import os
import subprocess
import sys

DOCS = {"README.md", "README.zh-CN.md", "CONTRIBUTING.md", "AGENTS.md", "CONTEXT.md"}
WEB = {"tauri", "web", "workspace"}


def select(paths):
    clients = set()
    for path in paths:
        if path in DOCS or path.startswith(".scratch/") or (
            path.startswith("docs/") and path.endswith(".md")
        ):
            continue
        if path.startswith("apps/gpui/"):
            clients.add("gpui")
        elif path.startswith("apps/tauri/src-tauri/"):
            clients.add("tauri")
        elif path.startswith("apps/tauri/") or path in {"pnpm-lock.yaml", "pnpm-workspace.yaml"}:
            clients.add("web")
        else:
            return "workspace"
    if "gpui" in clients:
        return "gpui" if len(clients) == 1 else "workspace"
    if "web" in clients:
        return "web"
    return "tauri" if clients else "docs"


def plan():
    if os.environ.get("GITHUB_EVENT_NAME") != "pull_request":
        return "workspace"
    base, head = os.getenv("BASE_SHA"), os.getenv("HEAD_SHA")
    if not base or not head:
        return "workspace"
    try:
        # No rename detection makes both old and new paths visible.
        raw = subprocess.check_output(
            ["git", "diff", "--no-renames", "--name-only", "-z", f"{base}...{head}", "--"]
        )
        if not raw.endswith(b"\0"):
            return "workspace"
        return select(raw[:-1].decode().split("\0"))
    except (OSError, subprocess.CalledProcessError, UnicodeError):
        return "workspace"


def passed(needs, event):
    if set(needs) != {"changes", "quality", "rust"} or needs["changes"]["result"] != "success":
        return False
    scope = needs["changes"]["outputs"].get("scope")
    if scope not in WEB | {"gpui", "docs"}:
        return False
    if event != "pull_request" and scope != "workspace":
        return False
    return (
        needs["quality"]["result"] == ("success" if scope in WEB else "skipped")
        and needs["rust"]["result"] == ("skipped" if scope == "docs" else "success")
    )


if __name__ == "__main__":
    if sys.argv[1:] == ["plan"]:
        print("scope=" + plan())
    elif sys.argv[1:] == ["verify"]:
        needs = json.loads(os.environ["RESULTS"])
        print("Selected:", needs["changes"]["outputs"].get("scope", "unavailable"))
        for job, details in sorted(needs.items()):
            print(job, details["result"])
        sys.exit(0 if passed(needs, os.environ["GITHUB_EVENT_NAME"]) else 1)
    else:
        sys.exit("Expected plan or verify")
