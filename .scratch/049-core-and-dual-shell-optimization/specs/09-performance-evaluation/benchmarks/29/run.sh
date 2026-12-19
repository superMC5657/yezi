#!/usr/bin/env bash
set -euo pipefail
here=$(cd -- "$(dirname -- "$0")" && pwd)
repo=$(git -C "$here" rev-parse --show-toplevel)
base=0e62299c0679ecffac2fb8acdafbaa2fdca41702
: "${1:?usage: run.sh NEW_OUTPUT_DIRECTORY (use a private writable target directory)}"
mkdir -p -- "$(dirname -- "$1")"
out=$(cd -- "$(dirname -- "$1")" && pwd)/$(basename -- "$1")
mkdir -m 700 -- "$out"
mkdir "$out/source"
git -C "$repo" archive "$base" | tar -x -C "$out/source"
mkdir -p "$out/source/crates/yezi-core/examples"
cp "$here/db_contention.rs" "$out/source/crates/yezi-core/examples/db_contention_049.rs"
cd "$out/source"
export CARGO_TARGET_DIR="${YEZI_DB_BENCH_TARGET:-$out/build}"
case "$CARGO_TARGET_DIR" in /*) ;; *) echo "YEZI_DB_BENCH_TARGET must be absolute" >&2; exit 1;; esac
export CARGO_BUILD_JOBS=1 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_TERM_COLOR=never
{
  git -C "$repo" rev-parse "$base" "${base}^{tree}"
  uname -a
  uname -m
  nproc
  rustc -vV
  cargo -V
  sha256sum Cargo.lock assets/data/catalog.json crates/yezi-core/examples/db_contention_049.rs "$here/measure.py"
} > "$out/environment.log"
# Running with a previously used build directory must not reuse stale workspace artifacts.
# No third-party or other package is cleaned; dependencies must already be available offline.
cargo clean --locked -p yezi-core -p yezi-assets -p yezi-model -p yezi-db -p yezi-net \
  -p yezi-catalog -p yezi-desktop -p yezi-recommend -p yezi-scanner >> "$out/build.log" 2>&1
cargo build --locked --offline -v -p yezi-core --example db_contention_049 >> "$out/build.log" 2>&1
exe="$CARGO_TARGET_DIR/debug/examples/db_contention_049"
sha256sum "$exe" > "$out/binary.sha256"
python3 "$here/measure.py" --binary "$exe" --seed assets/data/catalog.json --out "$out/results" | tee "$out/run.log"
