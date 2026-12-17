#!/bin/sh
# Two ordinary freestanding CLI binaries: print their architecture and exit.
set -eu
t=$(mktemp -d)
trap 'rm -rf "$t"' EXIT
cat > "$t/arm.s" <<'EOF'
.text
.global _start
_start:
    mov x0, #1
    adr x1, label
    mov x2, #8
    mov x8, #64
    svc #0
    mov x0, #0
    mov x8, #93
    svc #0
label: .ascii "aarch64\n"
EOF
"${LLVM_MC:-llvm-mc}" -triple=aarch64-linux-gnu -filetype=obj "$t/arm.s" -o "$t/arm.o"
linker=$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/^host: //p')/bin/rust-lld
"$linker" -flavor gnu -m aarch64linux -static -e _start "$t/arm.o" -o "$t/aarch64"
printf '#include <stdio.h>\nint main(void){puts("x86_64");return 0;}\n' > "$t/host.c"
cc -static "$t/host.c" -o "$t/x86_64"
[ "$("$t/x86_64")" = x86_64 ]
if [ -n "${QEMU_AARCH64:-}" ]; then [ "$("$QEMU_AARCH64" "$t/aarch64")" = aarch64 ]; fi
if [ "${1:-}" = "--generate-only" ]; then
    mkdir -p "$2"; cp "$t/aarch64" "$t/x86_64" "$2/"
else
    YEZI_TEST_LINUX_ARCH_RELEASES="$t" cargo test --locked --offline -p yezi-core --lib real_architecture_selects_the_local_release_and_preserves_the_old_elf_on_mislabel -- --ignored
fi
