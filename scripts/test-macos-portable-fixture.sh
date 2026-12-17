#!/bin/sh
# Build two normal CLI programs and their Universal distribution; do not install either.
set -eu
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
printf '%s\n' 'int main(void) { return 0; }' > "$dir/tool.c"
for arch in x86_64 arm64; do
    xcrun clang -arch "$arch" "$dir/tool.c" -o "$dir/tool-$arch"
done
xcrun lipo -create "$dir/tool-x86_64" "$dir/tool-arm64" -output "$dir/tool-universal"
# Run the same known benign fixture where a native/translated shell exists.
"$dir/tool-universal"
case $(uname -m) in
  arm64) "$dir/tool-arm64"; if /usr/bin/arch -x86_64 /usr/bin/true 2>/dev/null; then /usr/bin/arch -x86_64 "$dir/tool-x86_64"; fi;;
  x86_64) "$dir/tool-x86_64";;
esac
YEZI_TEST_MACHO_SAMPLES="$dir" cargo test --locked -p yezi-desktop native_and_universal_linker_products_are_inspected_without_launching -- --ignored
