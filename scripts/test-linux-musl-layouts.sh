#!/bin/sh
# Ordinary fixtures built here; no production downloads are executed.
set -eu
[ "$(uname -m)" = x86_64 ]
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cat > "$tmp/main.c" <<'EOF'
#include <stdio.h>
#include <string.h>
int main(int argc,char **argv) {
  if (argc != 2 || strcmp(argv[1],"--version")) return 2;
  puts("layout-048"); return 0;
}
EOF
"${CC:-cc}" "$tmp/main.c" -o "$tmp/glibc"
"${MUSL_CC:-musl-gcc}" "$tmp/main.c" -o "$tmp/dynamic"
"${MUSL_CC:-musl-gcc}" -static "$tmp/main.c" -o "$tmp/static"
export YEZI_TEST_MUSL_SAMPLES="$tmp"
cargo test --locked --offline -p yezi-desktop --lib real_musl_dynamic_and_static_binaries_follow_the_local_loader -- --ignored
# An extracted private loader can be bound read-only for the second pass;
# the host stays unchanged. Only the already-built test binary is run.
if [ -n "${YEZI_MUSL_PRIVATE_LOADER:-}" ]; then
    binary=$(cargo test --locked --offline -p yezi-desktop --lib --no-run --message-format json | python3 -c 'import json,sys; print(next(r["executable"] for l in sys.stdin if (r:=json.loads(l)).get("executable") and r["target"]["name"]=="yezi_desktop"))')
    bwrap --ro-bind / / --dev /dev --proc /proc --tmpfs /usr/lib --ro-bind /usr/lib/x86_64-linux-gnu /usr/lib/x86_64-linux-gnu --ro-bind "$YEZI_MUSL_PRIVATE_LOADER" /usr/lib/ld-musl-x86_64.so.1 -- "$binary" real_musl_dynamic_and_static_binaries_follow_the_local_loader --ignored
fi
