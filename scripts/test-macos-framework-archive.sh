#!/bin/sh
# Build and sign only this new, local test fixture. No installs or network.
set -eu
[ "$(uname -s)" = Darwin ] || { echo 'Requires native macOS with Command Line Tools' >&2; exit 1; }
d=$(mktemp -d)
trap 'rm -rf "$d"' EXIT
app="$d/Sample.app"
fw="$app/Contents/Frameworks/Kit.framework"
a="$fw/Versions/A"
mkdir -p "$app/Contents/MacOS" "$a/Resources"
ln -s A "$fw/Versions/Current"
ln -s Versions/Current/Kit "$fw/Kit"
ln -s Versions/Current/Resources "$fw/Resources"
make_plist() {
    cat > "$1" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>org.example.yezi048.$2</string>
<key>CFBundleName</key><string>$2</string>
<key>CFBundleExecutable</key><string>$2</string>
<key>CFBundlePackageType</key><string>$3</string>
<key>CFBundleVersion</key><string>1</string>
<key>CFBundleShortVersionString</key><string>1.0</string>
</dict></plist>
PLIST
}
make_plist "$a/Resources/Info.plist" Kit FMWK
make_plist "$app/Contents/Info.plist" Sample APPL
printf 'int kit_value(void){return 42;}\n' > "$d/kit.c"
printf '#include <stdio.h>\nextern int kit_value(void); int main(void){if(kit_value()!=42)return 1;puts("framework-42");return 0;}\n' > "$d/main.c"
xcrun clang -dynamiclib "$d/kit.c" -Wl,-install_name,@rpath/Kit.framework/Versions/A/Kit -o "$a/Kit"
xcrun clang "$d/main.c" -F"$app/Contents/Frameworks" -framework Kit -Wl,-rpath,@executable_path/../Frameworks -o "$app/Contents/MacOS/Sample"
/usr/bin/codesign --sign - --timestamp=none --force "$fw"
/usr/bin/codesign --sign - --timestamp=none --force "$app"
verify() {
    /usr/bin/codesign --verify --deep --strict "$1"
    [ "$("$1/Contents/MacOS/Sample")" = framework-42 ]
}
verify "$app"
(cd "$d" && /usr/bin/zip -qry Sample.app.zip Sample.app && COPYFILE_DISABLE=1 /usr/bin/tar -czf Sample.app.tar.gz Sample.app)
YEZI_TEST_FRAMEWORK_ROOT="$d" cargo test --locked -p yezi-desktop --lib publish_signed_framework_for_native_signature_and_loader_checks -- --ignored
verify "$d/published-zip/Sample.app"
verify "$d/published-tar/Sample.app"
