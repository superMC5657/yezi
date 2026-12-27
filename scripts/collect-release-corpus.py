"""Collect public GitHub release metadata for offline yezi-assets tests."""
import argparse
import json
import re
import subprocess
import time
from datetime import datetime, timezone
from pathlib import Path


def github(query):
    for attempt in range(4):
        try:
            result = subprocess.run(
                ["gh", "api", "graphql", "--hostname", "github.com", "-f", "query=" + query],
                capture_output=True, timeout=90,
            )
        except subprocess.TimeoutExpired:
            if attempt == 3:
                raise
            continue
        if result.returncode == 0:
            return json.loads(result.stdout)["data"]
        if attempt < 3:
            time.sleep(2 ** attempt)
    raise RuntimeError(result.stderr.decode(errors="replace")[:250])


def field(repo, cursor=None, tag=None):
    if not re.fullmatch(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+", repo):
        raise ValueError(repo)
    owner, name = repo.split("/")
    release = "latestRelease" if not tag else f"release(tagName:{json.dumps(tag)})"
    return (
        f'repository(owner:"{owner}",name:"{name}"){{nameWithOwner isPrivate '
        f'release:{release}{{id tagName publishedAt isDraft isPrerelease '
        f'releaseAssets(first:100,after:{json.dumps(cursor)})'
        '{totalCount pageInfo{hasNextPage endCursor} nodes{name size}}}}'
    )


def collect(node):
    if not node or node["isPrivate"]:
        raise ValueError("Expected a public repository")
    repo, release = node["nameWithOwner"], node["release"]
    if release is None:
        return {"repo": repo, "status": "no_stable_release"}
    if release["isDraft"] or release["isPrerelease"]:
        raise ValueError(f"Not a stable release: {repo}")
    assets = {}
    seen = set()
    page = release["releaseAssets"]
    while True:
        for item in page["nodes"]:
            if item["name"] in assets:
                raise ValueError(f"Duplicate release asset: {repo}")
            assets[item["name"]] = item["size"]
        info = page["pageInfo"]
        if not info["hasNextPage"]:
            break
        if not info["endCursor"] or info["endCursor"] in seen:
            raise ValueError(f"Invalid cursor: {repo}")
        seen.add(info["endCursor"])
        following = github("query{r:" + field(repo, info["endCursor"], release["tagName"]) + "}")["r"]
        if (not following or following["isPrivate"] or not following["release"]
                or following["release"]["id"] != release["id"]
                or following["release"]["releaseAssets"]["totalCount"] != page["totalCount"]):
            raise ValueError(f"Release changed during pagination: {repo}")
        page = following["release"]["releaseAssets"]
    if len(assets) != release["releaseAssets"]["totalCount"]:
        raise ValueError(f"Incomplete assets: {repo}")
    return dict(repo=repo, tag=release["tagName"], published=release["publishedAt"],
                assets=sorted(assets.items()))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("catalog", type=Path, help="Path to a yezi-catalog Git checkout")
    parser.add_argument("--output", type=Path, default=Path("tests/fixtures/release-corpus.json"))
    parser.add_argument("--resume", action="store_true", help="Reuse complete batches for this catalog commit")
    args = parser.parse_args()
    git = ["git", "-C", str(args.catalog)]
    sha = subprocess.check_output(git + ["rev-parse", "HEAD"], text=True).strip()
    apps = json.loads(subprocess.check_output(git + ["show", sha + ":catalog.json"]))
    jobs = [(a["id"], a.get("release_repo") or a["owner"] + "/" + a["repo"], None) for a in apps]
    cache = Path("target/corpus") / sha
    cache.mkdir(parents=True, exist_ok=True)
    records = []

    def batch(group):
        query = "query{" + " ".join(f"r{i}:" + field(repo, tag=tag)
                                    for i, (_, repo, tag) in enumerate(group)) + "}"
        try:
            data = github(query)
        except (RuntimeError, subprocess.TimeoutExpired):
            if len(group) == 1:
                raise
            mid = len(group) // 2
            return batch(group[:mid]) + batch(group[mid:])
        return [dict(app=app, **collect(data[f"r{i}"])) for i, (app, _, _) in enumerate(group)]

    for start in range(0, len(jobs), 16):
        path = cache / f"{start}.json"
        if not args.resume or not path.exists():
            rows = batch(jobs[start:start + 16])
            temp = path.with_suffix(".tmp")
            temp.write_text(json.dumps(rows), encoding="utf-8")
            temp.replace(path)
        records.extend(json.loads(path.read_bytes()))
        print(f"{len(records)}/{len(jobs)}", flush=True)
    if [r["app"] for r in records] != [a["id"] for a in apps]:
        raise ValueError("Unexpected cached catalog")
    feedback = []
    if not any(r["app"] == "ray-lea/argus" and r.get("tag") == "v0.9.2" for r in records):
        feedback = batch([("ray-lea/argus", "Ray-lea/Argus", "v0.9.2")])

    def encode(obj):
        return json.dumps(obj, ensure_ascii=False, separators=(",", ":"))

    temp = args.output.with_suffix(".tmp")
    with temp.open("w", encoding="utf-8", newline="\n") as out:
        out.write('{"catalog":' + encode(sha) + ',"collected":' +
                  encode(datetime.now(timezone.utc).date().isoformat()) + ',"releases":[\n')
        out.write(",\n".join(map(encode, records)))
        out.write('\n],"feedback":' + encode(feedback) + '}\n')
    temp.replace(args.output)


if __name__ == "__main__":
    main()
