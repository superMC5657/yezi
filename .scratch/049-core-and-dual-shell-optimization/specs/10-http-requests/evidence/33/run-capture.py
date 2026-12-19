#!/usr/bin/env python3
"""Run fixed real product-port probes from one compiled test harness."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import time
from urllib.request import ProxyHandler, build_opener

TESTS = {
    "detail": "repositories::detail_service::tests::s33_detail_blackbox_five_force_callers_count_the_full_fanout",
    "daily": "trends::tests::s33_daily_blackbox_five_force_callers_at_the_real_transport",
    "negatives": "repositories::detail_service::tests::s33_detail_real_cancellation_and_scope_negatives",
}


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def exercise(here, binary, variant, test, trial, out):
    name = f"{variant}-{test}-{trial}"
    endpoints = out / (name + "-fixture") / "endpoints.json"
    result = 128
    with (out / (name + "-fixture.log")).open("wb") as fixture_log:
        oracle = subprocess.Popen(
            [sys.executable, str(here / "flight_fixture.py"), "--out", str(endpoints.parent)],
            stdout=fixture_log, stderr=subprocess.STDOUT,
        )
        try:
            deadline = time.monotonic() + 15
            while not endpoints.exists():
                if oracle.poll() is not None or time.monotonic() > deadline:
                    raise RuntimeError(f"local fixture failed; inspect {name}-fixture.log")
                time.sleep(.025)
            env = {**os.environ, "YEZI_S33_FIXTURE": str(endpoints), "YEZI_S33_EXPECT": variant}
            with (out / (name + ".log")).open("wb") as log:
                result = subprocess.run(
                    [str(binary), TESTS[test], "--exact", "--nocapture", "--test-threads=1"],
                    env=env, stdout=log, stderr=subprocess.STDOUT, timeout=70,
                ).returncode
            snapshot = json.loads(endpoints.read_text())
            reader = build_opener(ProxyHandler({}))
            with reader.open(snapshot["control"] + "/counts", timeout=5) as response:
                (out / (name + "-requests.json")).write_bytes(response.read())
        finally:
            oracle.terminate()
            oracle.wait(timeout=5)
            (out / (name + ".exit")).write_text(f"{result}\n")
    print(f"{name}: {result}", flush=True)
    return result


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("variant", choices=["baseline", "candidate"])
    parser.add_argument("out", type=Path)
    parser.add_argument("--tests", nargs="+", choices=list(TESTS))
    options = parser.parse_args()
    here = Path(__file__).resolve().parent
    binary = options.binary.resolve()
    options.out.mkdir(parents=True, exist_ok=True)
    (options.out / f"{options.variant}-elf.sha256").write_text(f"{digest(binary)}  {binary}\n")
    tests = options.tests or ["detail", "daily"] + (["negatives"] if options.variant == "candidate" else [])
    failures = 0
    for test in tests:
        for trial in range(1, 4 if test != "negatives" else 2):
            failures += exercise(here, binary, options.variant, test, trial, options.out)
    return bool(failures)


if __name__ == "__main__":
    raise SystemExit(main())
