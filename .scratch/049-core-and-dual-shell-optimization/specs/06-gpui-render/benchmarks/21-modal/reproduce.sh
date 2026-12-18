#!/usr/bin/env bash
set -euo pipefail
revision="${1:?revision containing the accepted 21 changes}"
out="${2:?new path for result files}"
mode="${3:-}"
[[ "$mode" == "" || "$mode" == "--prepare-only" ]]

here="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
repo="$(git -C "$here" rev-parse --show-toplevel)"
out="$(python3 -c 'from pathlib import Path; import sys; print(Path(sys.argv[1]).resolve())' "$out")"
[[ ! -e "$out" ]]
frozen="$(mktemp -d /tmp/yezi-21-diag-XXXXXXXX)"
git -C "$repo" archive "$revision" | tar -x -C "$frozen"
python3 "$here/prepare.py" "$frozen"
printf 'Frozen source: %s\n' "$frozen"
[[ "$mode" != "--prepare-only" ]] || exit 0

export CARGO_TARGET_DIR="${YEZI21_REPRO_TARGET:-"$frozen/target"}"
export CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-0}"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
export CARGO_PROFILE_TEST_DEBUG="${CARGO_PROFILE_TEST_DEBUG:-0}"
export CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-0}"
cd "$frozen"
cargo test --locked -p yezi-gpui --no-run --message-format=json >cargo-test-artifacts.jsonl
bin="$(python3 - <<'PY'
import json
rows = [json.loads(line) for line in open("cargo-test-artifacts.jsonl", encoding="utf-8")]
artifacts = [r["executable"] for r in rows if r.get("executable") and
             r["target"]["name"] == "yezi-gpui" and r["profile"]["test"]]
assert len(artifacts) == 1, artifacts
print(artifacts[0])
PY
)"
python3 "$here/run.py" "$bin" "$bin" "$out"
