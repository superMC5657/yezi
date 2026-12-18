#!/usr/bin/env bash
set -euo pipefail
here=$(cd -- "$(dirname -- "$0")" && pwd)
repo=$(git -C "$here" rev-parse --show-toplevel)
original=e9a6f5f2f81ff34b9174857f52983b1ef4b73fb2
expected_tree=fbaaad75afa46aa044962e1cd5c0044b3e833cf5
base="${YEZI_S09_BASE:-$expected_tree}"
tree=$(git -C "$repo" rev-parse "$base^{tree}")
test "$tree" = "$expected_tree" || { echo "S09 frozen tree mismatch" >&2; exit 1; }
: "${1:?usage: bash reproduce.sh NEW_OUTPUT_DIRECTORY}"
mkdir -p -- "$(dirname -- "$1")"
out=$(cd -- "$(dirname -- "$1")" && pwd)/$(basename -- "$1")
mkdir -m 700 -- "$out"
mkdir -p "$out/source" "$out/executables"
git -C "$repo" archive "$tree" | tar -x -C "$out/source"
export CARGO_TARGET_DIR="${YEZI_S09_PRIVATE_TARGET:-$out/build}"
case "$CARGO_TARGET_DIR" in /*) ;; *) echo "YEZI_S09_PRIVATE_TARGET must be absolute" >&2; exit 1;; esac
export CARGO_BUILD_JOBS=1 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_TERM_COLOR=never
cd "$out/source"
{
   printf "original_commit=%s\nfrozen_tree=%s\n" "$original" "$tree"
   uname -a
   nproc
   rustc -vV
   cargo -V
   sha256sum Cargo.lock assets/data/catalog.json
} > "$out/source.log"
python3 "$here/make-fixtures.py" assets/data/catalog.json "$out/fixtures" > "$out/fixtures.log"
# First validate uninstrumented Core against the only changed dependencies' production contracts.
cargo clean --locked -p yezi-core -p yezi-catalog -p yezi-net -p yezi-model -p yezi-db -p yezi-assets -p yezi-recommend -p yezi-desktop -p yezi-scanner
cargo test --locked --offline -p yezi-core --lib event_stream::tests -- --test-threads=1 > "$out/core.log" 2>&1
python3 "$here/catalog-overlay.py" "$out/source" "$here"
cat "$here/profiles.toml" >> Cargo.toml
cp "$here/event_bench.rs" crates/yezi-net/src/s09_event_bench.rs
python3 - <<'PY'
from pathlib import Path
p=Path("crates/yezi-net/src/events.rs")
s=p.read_text()
before="""    pub fn emit(&self, event: CoreEvent) {
        let mut marks = self.lock_marks();
"""
assert before in s
s=s.replace(before,"""    pub fn emit(&self, event: CoreEvent) {
        #[cfg(test)]
        let s09_mark = s09_event_bench::mark_start();
        let mut marks = self.lock_marks();
        #[cfg(test)]
        s09_event_bench::mark_wait(s09_mark);
""")
s+='\n#[cfg(test)]\n#[path = "s09_event_bench.rs"]\nmod s09_event_bench;\n'
p.write_text(s)
PY
cargo test --locked --offline -p yezi-catalog -p yezi-net --lib --no-run --message-format=json > "$out/build.jsonl" 2> "$out/build.log"
python3 - "$out" <<'PY'
import errno, json, os, shutil, sys
from pathlib import Path
out=Path(sys.argv[1])
for line in (out/"build.jsonl").open():
    record=json.loads(line)
    target=record.get("target",{}).get("name")
    exe=record.get("executable")
    if exe and target in {"yezi_catalog","yezi_net"}:
        dest=out/"executables"/target
        try:
            os.link(exe,dest)
        except OSError as error:
            if error.errno != errno.EXDEV:
                raise
            shutil.copy2(exe,dest)
PY
sha256sum "$out/executables/"* > "$out/binaries.sha256"
python3 "$here/run_pairs.py" event --pace --fixtures "$out/fixtures" --out "$out/event" --binary "$out/executables/yezi_net" | tee "$out/event.log"
for size in small large; do
  python3 "$here/run_pairs.py" catalog --case-only "$size" --fixtures "$out/fixtures" --out "$out/catalog-$size" --binary "$out/executables/yezi_catalog" | tee "$out/catalog-$size.log"
done
PYTHONDONTWRITEBYTECODE=1 python3 - "$here" "$out" <<'PYOUT'
import importlib.util, json, sys
from pathlib import Path
source,out=map(Path,sys.argv[1:])
sp=importlib.util.spec_from_file_location("runner",source/"run_pairs.py")
m=importlib.util.module_from_spec(sp)
sp.loader.exec_module(m)
raw=[]
for size in ("small","large"):
    raw+=list(map(json.loads,(out/f"catalog-{size}"/"timed.jsonl").read_text().splitlines()))
combined=out/"catalog"
combined.mkdir()
m.export([row for row in raw if not row["warmup"]],"catalog",combined)
PYOUT
