"""Print reviewable changes between offline yezi-assets replay snapshots."""
import argparse
import json
from collections import Counter
from pathlib import Path


def read(path):
    rows = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        app, tag, files, picks = json.loads(line)
        key = (app, tag)
        if key in rows:
            raise ValueError(f"Duplicate snapshot entry: {key}")
        rows[key] = files, picks
    return rows


def compare(before, after):
    for app, tag in sorted(before.keys() | after.keys(), key=lambda k: (k[0], k[1] or "")):
        key = (app, tag)
        if key not in before or key not in after:
            yield "sample", app, tag, "", key in before, key in after
            continue
        for category, old, new in zip(("file", "pick"), before[key], after[key]):
            for name in sorted(old.keys() | new.keys()):
                if old.get(name) != new.get(name):
                    yield category, app, tag, name, old.get(name), new.get(name)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", nargs="?", type=Path, default=Path("tests/fixtures/release-decisions.jsonl"))
    parser.add_argument("after", nargs="?", type=Path, default=Path("target/release-decisions.jsonl"))
    args = parser.parse_args()
    counts = Counter()
    for change in compare(read(args.before), read(args.after)):
        category, app, tag, name, old, new = change
        counts[category] += 1
        print(json.dumps([category, app, tag, name, old, new], ensure_ascii=False))
    print(json.dumps({"changed": dict(counts)}))


if __name__ == "__main__":
    main()
