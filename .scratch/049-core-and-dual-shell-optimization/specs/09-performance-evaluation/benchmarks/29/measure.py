#!/usr/bin/env python3
"""Run and summarize the preregistered SQLite DAO experiment without system dependencies."""
import argparse
import collections
import hashlib
import json
import math
import os
from pathlib import Path
import statistics
import subprocess
import tempfile

VARIANTS = ("lock", "serial", "pool")
SIZES = ("small", "busy")
PERIOD_US = 12_000
WAVES = 128
SEED_HASH = "62587c3932a8d894d801629e8e4a7a093db2053f1e9a0fcc1cbb4a0fd3d22c2a"


def nearest(values, quantile):
    values = sorted(values)
    return values[math.ceil(len(values) * quantile) - 1]


def metrics(run):
    samples = run["samples"]
    assert len(samples) == WAVES * 4
    per_class = collections.Counter(s[0] for s in samples)
    assert per_class["install_commit"] == per_class["cache_read"] == per_class["inventory_read"] == WAVES
    assert per_class["catalog_commit"] == (16 if run["size"] == "busy" else 8)
    assert per_class["scan_commit"] == WAVES - per_class["catalog_commit"]
    admitted = [s for s in samples if s[1] is not None]
    groups = {
        "read": [s for s in admitted if s[0].endswith("_read")],
        "independent": [s for s in admitted if s[0] == "cache_read"],
        "inventory": [s for s in admitted if s[0] == "inventory_read"],
        "write": [s for s in admitted if s[0].endswith("_commit")],
        "install": [s for s in admitted if s[0] == "install_commit"],
        "catalog": [s for s in admitted if s[0] == "catalog_commit"],
    }
    result = {}
    result["rejected"] = len(samples) - len(admitted)
    result["min_main_class_n"] = min(len(groups[k]) for k in ("independent", "inventory", "install", "write"))
    for name, values in groups.items():
        if not values:
            raise RuntimeError(f"no completed {name} operations: {run['variant']} {run['size']} round {run['round']}")
        for label, ms in [
            ("queue", [s[1] / 1_000 for s in values]),
            ("service", [s[2] / 1_000 for s in values]),
            ("total", [(s[1] + s[2]) / 1_000 for s in values]),
        ]:
            for p in (50, 95):
                result[f"{name}_{label}_p{p}_ms"] = nearest(ms, p / 100)
    result["throughput_ops_s"] = len(admitted) * 1_000_000 / run["steady_us"]
    result["rss_mib"] = run["rss_bytes"] / (1024 * 1024)
    result["exit_ms"] = run["exit_after_drain_us"] / 1_000
    result["drain_and_exit_ms"] = run["close_total_us"] / 1_000
    result["startup_ms"] = run["startup"][3] / 1_000
    result["max_dispatch_drift_ms"] = max(s[3] - (i // 4) * PERIOD_US for i, s in enumerate(samples)) / 1_000
    return result


def describe(rows):
    return {
        key: [round(f([r[key] for r in rows]), 4) for f in (statistics.median, min, max)]
        for key in rows[0]
    }


def summarize(measured):
    by_size = {}
    for size in SIZES:
        rows = {
            v: [metrics(r) for r in sorted(measured, key=lambda r: r["round"]) if r["size"] == size and r["variant"] == v]
            for v in VARIANTS
        }
        assert all(len(x) == 7 for x in rows.values())
        by_size[size] = {v: describe(records) for v, records in rows.items()}
        by_size[size]["paired"] = {
            v: [round(base["read_queue_p95_ms"] - new["read_queue_p95_ms"], 4)
                for base, new in zip(rows["lock"], rows[v])]
            for v in ("serial", "pool")
        }
        by_size[size]["read_over_budget"] = {
            v: sum(row["read_queue_p95_ms"] >= 16.7 for row in entries)
            for v, entries in rows.items()
        }
    baseline, serial, pool = (by_size["busy"][key] for key in VARIANTS)
    base_read, pool_read = (table["read_queue_p95_ms"][0] for table in (baseline, pool))
    base_write, pool_write = (table["write_total_p95_ms"][0] for table in (baseline, pool))
    base_rss, pool_rss = (table["rss_mib"][0] for table in (baseline, pool))
    gate = {
        "baseline_repeatedly_over_one_frame": by_size["busy"]["read_over_budget"]["lock"] >= 6,
        "pool_read_gain_minimum": base_read - pool_read >= 3 and pool_read <= base_read * 0.75,
        "pool_read_wins_six": sum(gain > 0 for gain in by_size["busy"]["paired"]["pool"]) >= 6,
        "pool_write_regression_within_limit": pool_write <= base_write + max(2, base_write * .1),
        "pool_throughput_within_limit": pool["throughput_ops_s"][0] >= baseline["throughput_ops_s"][0] * .95,
        "pool_rss_within_limit": pool_rss <= base_rss + max(16, base_rss * .1),
        "every_round_observed_minimum_and_no_pool_rejection": all(
            by_size[size][v]["min_main_class_n"][1] >= 100 for size in SIZES for v in VARIANTS
        ) and all(by_size[size]["pool"]["rejected"][2] == 0 for size in SIZES),
        "pool_exit_within_limit": pool["exit_ms"][2] <= 250,
        "simple_serial_within_read_budget": serial["read_queue_p95_ms"][2] < 16.7,
    }
    # Safety/correctness is independently reviewed. A benchmark script must not authorize migration.
    return {"summary_columns": ["median", "min", "max"], "runs": by_size, "performance_gate": gate}


def run(exe, seed, out):
    out.mkdir(parents=True, exist_ok=False)
    assert hashlib.sha256(seed.read_bytes()).hexdigest() == SEED_HASH
    with (out / "stderr.log").open("w", encoding="utf-8", buffering=1) as stderr:
        def invoke(args):
            print("exec", *args, file=stderr)
            result = subprocess.run([exe, *args], capture_output=True, text=True, timeout=30, check=False)
            print(result.stderr, end="", file=stderr)
            if result.returncode:
                raise RuntimeError(f"benchmark failed: {args}, exit {result.returncode}; see stderr.log")
            return json.loads(result.stdout)

        with (out / "correctness.jsonl").open("w", encoding="utf-8", buffering=1) as correctness:
            for v in VARIANTS:
                with tempfile.TemporaryDirectory(dir=out) as tmp:
                    for path_arg in ([], [str(Path(tmp) / "correctness.sqlite3")]):
                        record = invoke(["correct", v, *path_arg])
                        print(json.dumps(record, sort_keys=True), file=correctness)
        measured = []
        with (out / "runs.jsonl").open("w", encoding="utf-8", buffering=1) as runs:
            for trial in range(-1, 7):
                sizes = SIZES if trial % 2 else SIZES[::-1]
                order = VARIANTS[trial % 3:] + VARIANTS[:trial % 3]
                for size in sizes:
                    for variant in order:
                        with tempfile.TemporaryDirectory(dir=out) as tmp:
                            record = invoke(["perf", variant, size, str(Path(tmp) / "workload.sqlite3"), str(seed)])
                            assert record["journal"] == "wal"
                        record["round"] = trial
                        record["warmup"] = trial == -1
                        print(json.dumps(record, sort_keys=True, separators=(",", ":")), file=runs)
                        if trial != -1:
                            measured.append(record)
                            print(size, trial + 1, variant, "rejected", sum(s[1] is None for s in record["samples"]), flush=True)
        summary = summarize(measured)
        (out / "summary.json").write_text(json.dumps(summary, sort_keys=True, indent=2) + "\n")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--seed", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    print(f"pids_cpu={os.cpu_count()}, tool_cwd={Path.cwd()}")
    run(args.binary.resolve(), args.seed.resolve(), args.out.resolve())


if __name__ == "__main__":
    main()
