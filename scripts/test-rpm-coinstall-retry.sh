#!/bin/sh
# Actual multilib ownership and recoverable dependency failure. Isolated text
# resources and one fixture callback that only returns 42; no host database or services.
set -eu
[ "$(id -u)" != 0 ] && [ "$(uname -m)" = x86_64 ]
rpm=${RPM:-rpm}; build=${RPMBUILD:-rpmbuild}
t=$(mktemp -d)
trap 'rm -rf "$t"' EXIT
export HOME="$t/home"
mkdir -p "$HOME" "$t/root/db" "$t/build"
rr() {
    bwrap --unshare-user --unshare-pid --unshare-ipc --unshare-uts --uid 0 --gid 0 --cap-add CAP_SYS_CHROOT --ro-bind / / --bind "$t" "$t" --proc /proc --dev /dev -- "$rpm" --root "$t/root" --dbpath /db "$@"
}
pkg=yezi-048-multi
dep=yezi-048-runtime-data
make_package() {
    name=$1 arch=$2 version=$3 require=$4
    cat > "$t/spec" <<SPEC
Name: $name
Version: $version
Release: 1
Summary: ordinary isolated multilib data
License: MIT
$require
%description
A versioned text resource. No package scripts.
%install
mkdir -p %{buildroot}/opt/$name/$arch
echo $arch-$version > %{buildroot}/opt/$name/$arch/version
%files
/opt/$name/$arch/version
SPEC
    "$build" -bb --target "$arch-linux" --define "_topdir $t/build" --define "_tmppath $t" --define '__os_install_post %{nil}' "$t/spec" > "$t/build.log" 2>&1 || { cat "$t/build.log" >&2; exit 1; }
}
archive(){ printf '%s/build/RPMS/%s/%s-%s-1.%s.rpm\n' "$t" "$2" "$1" "$3" "$2"; }
make_package "$pkg" x86_64 1 ""
make_package "$pkg" i686 1 ""
make_package "$pkg" x86_64 2 "Requires: $dep = 1"
make_package "$dep" x86_64 1 ""
make_package yezi-048-replaces x86_64 1 "Obsoletes: $pkg"
rr -i -- "$(archive "$pkg" x86_64 1)" "$(archive "$pkg" i686 1)"
stamp='%{NEVRA}|%{DBINSTANCE}|%{INSTALLTID}'
before=$(rr -q --qf "$stamp" -- "$pkg.x86_64")
neighbor=$(rr -q --qf "$stamp" -- "$pkg.i686")
[ "$before" != "$neighbor" ]
for arch in x86_64 i686; do
    [ "$(rr -qf --qf '%{ARCH}' -- "/opt/$pkg/$arch/version")" = "$arch" ]
    [ "$(cat "$t/root/opt/$pkg/$arch/version")" = "$arch-1" ]
done
export YEZI_MULTI_ROOT="$t" YEZI_RPM_BIN="$rpm"
cat > "$t/query" <<'QUERY'
#!/bin/sh
set -eu
: "${YEZI_MULTI_ROOT:?}"
exec bwrap --unshare-user --unshare-pid --unshare-ipc --unshare-uts --uid 0 --gid 0 --cap-add CAP_SYS_CHROOT --ro-bind / / --bind "$YEZI_MULTI_ROOT" "$YEZI_MULTI_ROOT" --proc /proc --dev /dev -- "$YEZI_RPM_BIN" --root "$YEZI_MULTI_ROOT/root" --dbpath /db "$@"
QUERY
chmod 700 "$t/query"
if [ -n "${YEZI_MULTI_TEST_BINARY:-}" ]; then
    "$YEZI_MULTI_TEST_BINARY" real_rpm_multilib_guard_and_missing_dependency_retry --ignored
else
    cargo test --locked --offline -p yezi-core --lib real_rpm_multilib_guard_and_missing_dependency_retry -- --ignored
fi
[ "$(rr -q --qf '%{VERSION}' -- "$pkg.x86_64")" = 2 ]
[ "$(cat "$t/root/opt/$pkg/x86_64/version")" = 'x86_64-2' ]
# Native %pre failure before any v3 payload is changed. The callback is our
# own static program with no filesystem or subprocess calls, not a shell script.
mkdir -p "$t/root/var/tmp"
printf 'int main(void){return 42;}\n' > "$t/status.c"
cc -static -o "$t/status-only" "$t/status.c"
cat > "$t/callback.spec" <<SPEC
Name: yezi-048-precheck-fixture
Version: 1
Release: 1
Summary: inert status fixture
License: MIT
%description
A program returning a fixed nonzero status.
%install
mkdir -p %{buildroot}/opt/yezi-048-precheck-fixture
cp "$t/status-only" %{buildroot}/opt/yezi-048-precheck-fixture/status-only
%files
/opt/yezi-048-precheck-fixture/status-only
SPEC
"$build" -bb --define "_topdir $t/build" --define "_tmppath $t" --define '__os_install_post %{nil}' "$t/callback.spec" > "$t/build.log" 2>&1 || { cat "$t/build.log" >&2; exit 1; }
rr -i -- "$(archive yezi-048-precheck-fixture x86_64 1)"
make_package "$pkg" x86_64 3 ""
good="$t/v3-ordinary.rpm"
cp "$(archive "$pkg" x86_64 3)" "$good"
printf '\n%%pre -p /opt/yezi-048-precheck-fixture/status-only\n# fixture only\n' >> "$t/spec"
"$build" -bb --target x86_64-linux --define "_topdir $t/build" --define "_tmppath $t" --define '__os_install_post %{nil}' "$t/spec" > "$t/build.log" 2>&1 || { cat "$t/build.log" >&2; exit 1; }
original=$(rr -q --qf "$stamp" -- "$pkg.x86_64")
if rr -U -- "$(archive "$pkg" x86_64 3)" >"$t/pre.out" 2>&1; then echo "RPM unexpectedly ignored failing pre-check" >&2; exit 1; fi
grep -E 'exit status 42|status 42' "$t/pre.out" || { cat "$t/pre.out" >&2; exit 1; }
[ "$(rr -q --qf "$stamp" -- "$pkg.x86_64")" = "$original" ]
[ "$(cat "$t/root/opt/$pkg/x86_64/version")" = "x86_64-2" ]
rr -U -- "$good"
[ "$(rr -q --qf '%{VERSION}' -- "$pkg.x86_64")" = 3 ]
[ "$(cat "$t/root/opt/$pkg/x86_64/version")" = "x86_64-3" ]
updated=$(rr -q --qf "$stamp" -- "$pkg.x86_64")
if rr -U -- "$(archive "$pkg" x86_64 1)" > "$t/downgrade.out" 2>&1; then echo "RPM unexpectedly accepted a downgrade" >&2; exit 1; fi
[ "$(rr -q --qf "$stamp" -- "$pkg.x86_64")" = "$updated" ]
[ "$(cat "$t/root/opt/$pkg/x86_64/version")" = "x86_64-3" ]
echo 'RPM multilib denial, unchanged instances, missing dependency, failed pre-check, successful retry and downgrade refusal: passed'
