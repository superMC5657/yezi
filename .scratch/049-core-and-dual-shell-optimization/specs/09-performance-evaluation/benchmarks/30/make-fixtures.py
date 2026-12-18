#!/usr/bin/env python3
"""Create deterministic offline input and scenario envelopes. Does not time anything."""
import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path

BASE_QUERIES = [
    "", "   ", "rustdesk", "Rust", "rustdesk/rustdesk", "远程桌面", "安全",
    "MEDIA", "Dev", "影音", "video", "teamviewer", "toDesk", "腾讯会议",
    "scrcpy", "reader", "批量", "edit", " code ", "a", "网", "zzz-no-match",
    "LOCAL-COLLECTED-EVALUATION", "mixedCollision",
]
SIMILAR_IDS = [
    "rustdesk/rustdesk", "localsend/localsend", "zed-industries/zed", "jgraph/drawio-desktop",
    "obsproject/obs-studio", "videolan/vlc", "genymobile/scrcpy", "microsoft/powertoys",
]


def emit(path, value):
    data = (json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":")) + "\n").encode()
    path.write_bytes(data)
    return hashlib.sha256(data).hexdigest()


def catalog(seed):
    ids = {item["id"] for item in seed}
    assert len(seed) == len(ids) == 366 and all(i in ids for i in SIMILAR_IDS)
    paths = []
    for size, sources, local_count in [("small", 1, 12), ("large", 4, 96)]:
        remote = []
        for i in range(sources):
            batch = [dict(item) for item in seed]
            if i:
                # Keep real multilingual field sizes, change the ID to model a distinct catalog.
                for item in batch:
                    item["owner"] = f"fixture{i}-{item['owner']}"
                    item["id"] = f"{item['owner']}/{item['repo']}".lower()
            remote.append(batch)
        local = []
        for j in range(local_count):
            side = 1 if size == "large" and j % 8 == 4 else 0
            item = dict(remote[side][(j * 29) % len(seed)])
            if j % 4:
                item["owner"] = "fixture-local"
                item["repo"] = f"evaluation-{j:03d}"
                item["id"] = f"{item['owner']}/{item['repo']}".lower()
                item["name"] = "LOCAL-COLLECTED-EVALUATION" if j % 2 else "mixedCollision"
            # Every 4th row overlaps a trusted or additional-source remote ID.
            local.append(item)

        lookup = [
            {
                "id": i,
                "hidden_ids": [SIMILAR_IDS[(j + 3) % len(SIMILAR_IDS)]],
                "limit": [None, 0, 1, 4, 8, 99][j % 6],
            }
            for j, i in enumerate(SIMILAR_IDS)
        ]
        lookup.extend([
            {"id": "fixture-external/draw", "name": "Drawing Tool", "category": "graphics",
             "description_en": "vector diagram drawing", "limit": 4, "hidden_ids": []},
            {"id": "fixture-external/no-match", "name": "unkwnqk", "limit": 8, "hidden_ids": []},
        ])
        paths.append({
            "size": size, "remote": remote, "local_collected": local,
            "search_inputs": BASE_QUERIES, "similar_inputs": lookup, "queries_per_class": 144,
            "reader_threads": 1 if size == "small" else 4,
            "sync_every_queries": 24 if size == "small" else 12,
        })
    return paths


def release_notes(n, id):
    # Controlled body lengths, not a claim about sampled live GitHub notes.
    text = f"## Release for {id}\n\n"
    for j in range(1, (n // 64) + 20):
        if len(text) >= n:
            break
        text += f"- Fix issue #{j}: preserve state across restart; verify durable metadata.\n"
    assert len(text) >= n
    return text[:n]


def events(seed, busy):
    records = []

    def event(at_ms, lane, kind, **payload):
        records.append({"at_ms": at_ms, "lane": lane, "type": kind, "payload": payload})

    for i in range(3 if busy else 1):
        item = seed[i]
        file = f"{item['repo']}-1.2.3-x86_64.tar.gz"
        for seq in range(7):
            p = min(seq + 1, 5)
            event(p * 200 + (seq - 4 if seq >= 5 else 0), f"download-{i}", "DownloadProgress",
                  attempt_id=i + 27, task_id=item["id"], downloaded_bytes=(65 if seq >= 5 else p * 12) * 1024**2,
                  total_bytes=65 * 1024**2, speed_bytes_per_sec=65 * 1024**2,
                  state={5:"verifying", 6:"verified"}.get(seq, "downloading"), message=None,
                  file_name=file)

    for page in range(2 if busy else 1):
        for j in range(20):
            item = seed[20 * page + j]
            event(40 + 32 * j + page * 61, f"icon-{page}", "IconReady",
                  id=item["id"], path=f"/home/fixture/.cache/yezi/icons/{j:05}.png",
                  url=item.get("icon") or f"https://fixture.invalid/icons/{item['repo']}.png",
                  level=2 + j % 3, via="m2" if j % 5 else "live",
                  context={"kind":"search", "search_id":f"s09-{page}", "gen": 9 + page})

    count = 40 if busy else 12
    event(20, "updates", "UpdateCheckProgress", checked=0, total=count, app_id="", app_name="")
    for n, item in enumerate(seed[:count], 1):
        event(20 + n * 16, "updates", "UpdateCheckProgress", checked=n, total=count,
              app_id=item["id"], app_name=item["name"])
    rows = ((3, 8192), (17, 16384), (31, 32768)) if busy else ((4,800),)
    for j, length in rows:
        item = seed[j]
        event(32 + j * 16, "updates", "UpdateItemFound",
              app_id=item["id"], app_name=item["name"], current_version=item["default_version"],
              latest_version="99.0.0", changelog=release_notes(length, item["id"]),
              icon=item["icon"], icon_bg=item["icon_bg"])
    event(21 + count * 16, "updates", "UpdateCheckFinished", total_checked=count, total_found=len(rows))
    event(305, "quota", "QuotaUpdated", host="github.com", rate_limit_remaining=4999,
          rate_limit_limit=5000, rate_limit_reset=1700000000)
    if busy:
        for stamp, kind in [(300, "AffinityUpdated"), (401, "CatalogSynced"), (690, "OAuthExpired")]:
            event(stamp, "signals", kind)
        for i, item in enumerate(seed[:2]):
            event(318 + 27 * i, "watch", "WatchUpdated", app_id=item["id"], version="99.0.0")
    records.sort(key=lambda event: event["at_ms"])
    assert len(records) == (112 if busy else 43)
    return {
        "scenario": "busy" if busy else "ordinary",
        "subscriber_counts": [1, 4], "events": records,
        "producer_lanes": sorted({r["lane"] for r in records}),
        "burst_duration_nominal_ms": max(r["at_ms"] for r in records),
        "event_counts": dict(Counter(r["type"] for r in records)),
    }


def main():
    p = argparse.ArgumentParser()
    p.add_argument("seed", type=Path)
    p.add_argument("out", type=Path)
    opt = p.parse_args()
    opt.out.mkdir(parents=True, exist_ok=False)
    seed_bytes = opt.seed.read_bytes()
    sha = hashlib.sha256(seed_bytes).hexdigest()
    assert sha == "62587c3932a8d894d801629e8e4a7a093db2053f1e9a0fcc1cbb4a0fd3d22c2a"
    seed = json.loads(seed_bytes)
    names = {
        "catalog-small.json": catalog(seed)[0],
        "catalog-large.json": catalog(seed)[1],
        "events-ordinary.json": events(seed, False),
        "events-busy.json": events(seed, True),
    }
    for name, value in names.items():
        print(f"{emit(opt.out / name, value)}  {name}")
        if "events" in value:
            sizes = {}
            for rec in value["events"]:
                sizes.setdefault(rec["type"], []).append(len(
                    json.dumps(rec["payload"], ensure_ascii=False,separators=(",",":")).encode()
                ))
            print("sizes (JSON bytes, not IPC):", {
                t: [min(items), max(items)] for t, items in sorted(sizes.items())
            })


if __name__ == "__main__":
    main()
