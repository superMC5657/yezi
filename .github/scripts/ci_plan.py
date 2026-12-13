"""Select required checks from the complete pull request diff."""
import json
import os
import subprocess
import sys

ALL = {"quality", "demo", "architecture", "core", "gpui", "tauri", "workspace"}
DOCS = {"README.md", "README.zh-CN.md", "CONTRIBUTING.md", "AGENTS.md", "CONTEXT.md"}


def select(paths):
    jobs = set()
    for path in paths:
        if path in DOCS or path.startswith(".scratch/") or (
            path.startswith("docs/") and path.endswith(".md")
        ):
            continue
        jobs.add("architecture")
        if path.startswith("apps/gpui/"):
            jobs.add("gpui")
        elif path.startswith("apps/tauri/src-tauri/"):
            jobs.update(("quality", "tauri"))
        elif path.startswith("apps/tauri/") or path in {"pnpm-lock.yaml", "pnpm-workspace.yaml"}:
            jobs.update(("quality", "tauri", "demo"))
        else:
            return ALL
    return jobs


def plan():
    if os.environ.get("GITHUB_EVENT_NAME") != "pull_request":
        return ALL
    base, head = os.getenv("BASE_SHA"), os.getenv("HEAD_SHA")
    if not base or not head:
        return ALL
    try:
        # No rename detection makes both old and new paths visible.
        raw = subprocess.check_output(
            ["git", "diff", "--no-renames", "--name-only", "-z", f"{base}...{head}", "--"]
        )
        if not raw.endswith(b"\0"):
            return ALL
        return select(raw[:-1].decode().split("\0"))
    except (OSError, subprocess.CalledProcessError, UnicodeError):
        return ALL


def passed(needs):
    if needs["changes"]["result"] != "success":
        return False
    required = set(json.loads(needs["changes"]["outputs"]["jobs"]))
    if not required <= ALL or set(needs) != ALL | {"changes"}:
        return False
    return all(
        needs[job]["result"] == ("success" if job in required else "skipped")
        for job in ALL
    )


if __name__ == "__main__":
    if sys.argv[1:] == ["plan"]:
        print("jobs=" + json.dumps(sorted(plan())))
    elif sys.argv[1:] == ["verify"]:
        needs = json.loads(os.environ["RESULTS"])
        print("Selected:", needs["changes"]["outputs"].get("jobs", "unavailable"))
        for job, details in sorted(needs.items()):
            print(job, details["result"])
        sys.exit(0 if passed(needs) else 1)
    else:
        sys.exit("Expected plan or verify")
