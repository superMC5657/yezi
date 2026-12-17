#!/bin/sh
# Private, cross-linked ordinary CLI fixtures. No system loader or host library is changed.
set -eu
[ "$(uname -m)" = x86_64 ]
: "${ARM_GLIBC:?path to an extracted ARM64 libc.so.6}"
: "${ARM_GLIBC_LOADER:?path to the matching ARM64 ld-linux-aarch64.so.1}"
: "${ARM_MUSL:?path to an extracted ARM64 musl libc.so}"
: "${QEMU_AARCH64:?path to the ordinary user-space AArch64 emulator}"
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
printf '#include <stdio.h>\nint main(void){puts("release-runtime");return 0;}\n' > "$dir/main.c"
"${CC:-cc}" "$dir/main.c" -o "$dir/x86_64-gnu"
"${CC:-cc}" -static "$dir/main.c" -o "$dir/x86_64-static"
"${MUSL_CC:-musl-gcc}" "$dir/main.c" -o "$dir/x86_64-musl"
[ "$("$dir/x86_64-gnu")" = release-runtime ]
[ "$("$dir/x86_64-static")" = release-runtime ]
if [ -n "${X64_MUSL_LOADER:-}" ]; then [ "$("$X64_MUSL_LOADER" "$dir/x86_64-musl")" = release-runtime ]; fi
mkdir -p "$dir/gnu/lib" "$dir/musl/lib"
cp "$ARM_GLIBC" "$dir/gnu/lib/libc.so.6"
cp "$ARM_GLIBC_LOADER" "$dir/gnu/lib/ld-linux-aarch64.so.1"
cp "$ARM_MUSL" "$dir/musl/lib/libc.so"
ln -s libc.so "$dir/musl/lib/ld-musl-aarch64.so.1"
cat > "$dir/main.s" <<'S'
.text
.global _start
_start:
    mov x0, #1
    adr x1, label
    mov x2, #16
    bl write
    mov x0, #0
    bl _exit
label: .ascii "release-runtime\n"
S
"${LLVM_MC:-llvm-mc}" -triple=aarch64-linux-gnu -filetype=obj "$dir/main.s" -o "$dir/main.o"
linker=$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/^host: //p')/bin/rust-lld
"$linker" -flavor gnu -m aarch64linux -e _start --dynamic-linker /lib/ld-linux-aarch64.so.1 "$dir/main.o" -L"$dir/gnu/lib" -l:libc.so.6 -o "$dir/aarch64-gnu"
"$linker" -flavor gnu -m aarch64linux -e _start --dynamic-linker /lib/ld-musl-aarch64.so.1 "$dir/main.o" -L"$dir/musl/lib" -l:libc.so -o "$dir/aarch64-musl"
[ "$("$QEMU_AARCH64" -L "$dir/gnu" "$dir/aarch64-gnu")" = release-runtime ]
[ "$("$QEMU_AARCH64" -L "$dir/musl" "$dir/aarch64-musl")" = release-runtime ]
mkdir "$dir/static-fixtures"
sh scripts/test-linux-arch-releases.sh --generate-only "$dir/static-fixtures"
cp "$dir/static-fixtures/aarch64" "$dir/aarch64-static"
if [ "${1:-}" = "--generate-only" ]; then
  mkdir "$2"; cp "$dir"/x86_64-* "$dir"/aarch64-* "$2/"
else
  YEZI_TEST_RUNTIME_RELEASES="$dir" cargo test --locked --offline -p yezi-core --lib six_real_elf_runtime_and_architecture_assets_follow_release_selection -- --ignored
fi
