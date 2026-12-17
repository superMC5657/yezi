#!/bin/sh
# Build two normal CLI programs and their Universal distribution; do not install either.
set -eu
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
printf '%s\n' 'int main(void) { return 0; }' > "$dir/tool.c"
for arch in x86_64 arm64; do
    xcrun clang -arch "$arch" "$dir/tool.c" -o "$dir/tool-$arch"
    mkdir "$dir/lib-$arch"
    printf '%s\n' 'int z048(void){return 42;}' > "$dir/z048.c"
    printf '%s\n' 'extern int z048(void); int main(void){return z048()!=42;}' > "$dir/private.c"
    xcrun clang -arch "$arch" -dynamiclib "$dir/z048.c" -Wl,-install_name,@rpath/libz048.dylib -o "$dir/lib-$arch/libz048.dylib"
    xcrun clang -arch "$arch" "$dir/private.c" -L"$dir/lib-$arch" -lz048 -Wl,-rpath,@executable_path/lib-"$arch" -o "$dir/private-$arch"
done
xcrun lipo -create "$dir/tool-x86_64" "$dir/tool-arm64" -output "$dir/tool-universal"
# Run the same known benign fixture where a native/translated shell exists.
"$dir/tool-universal"
case $(uname -m) in
  arm64) "$dir/tool-arm64"; "$dir/private-arm64"; if /usr/bin/arch -x86_64 /usr/bin/true 2>/dev/null; then /usr/bin/arch -x86_64 "$dir/tool-x86_64"; fi;;
  x86_64) "$dir/tool-x86_64"; "$dir/private-x86_64";;
esac
YEZI_TEST_MACHO_SAMPLES="$dir" cargo test --locked -p yezi-desktop native_and_universal_linker_products_are_inspected_without_launching -- --ignored
