#!/bin/sh
# Unprivileged, scriptless fixture using a private root and RPM database only.
# RPM and RPMBUILD may identify a separately extracted distro toolchain.
set -eu
[ "$(id -u)" != 0 ] || { echo "run as an ordinary user" >&2; exit 1; }
rpm=${RPM:-rpm}; build=${RPMBUILD:-rpmbuild}
if [ -n "${YEZI_RPM_TRANSACTION_FIXTURE:-}" ]; then
    version=$("$YEZI_RPM_TRANSACTION_FIXTURE" --fixture-version 2>/dev/null) || version=unknown
    [ "$version" = yezi-rpm-txn-v2 ] || {
        echo "Stale RPM fixture helper; rebuild scripts/test-rpm-private-transaction.c from this checkout." >&2
        exit 2
    }
fi
t=$(mktemp -d)
trap 'rm -rf "$t"' EXIT
export HOME="$t/home" LC_ALL=C
mkdir -p "$HOME" "$t/root/db" "$t/build"
# User namespace privileges apply only inside this namespace; host is read-only.
rr() {
 bwrap --unshare-user --unshare-pid --unshare-ipc --unshare-uts --uid 0 --gid 0 --cap-add CAP_SYS_CHROOT --ro-bind / / --bind "$t" "$t" --proc /proc --dev /dev -- "$rpm" --root "$t/root" --dbpath /db "$@"
}
package=yezi-048-sample
for v in 1 2 3; do
cat > "$t/spec" <<SPEC
Name: $package
Version: $v
Epoch: 1
Release: 2
Summary: YeZi ordinary isolated package
License: MIT
BuildArch: noarch
%description
Fixture containing one text file and no scripts.
%install
mkdir -p %{buildroot}/opt/$package
echo $v > %{buildroot}/opt/$package/version
%files
/opt/$package/version
SPEC
"$build" -bb --define "_topdir $t/build" --define "_tmppath $t" --define '__os_install_post %{nil}' "$t/spec" >"$t/buildlog" 2>&1 || { cat "$t/buildlog" >&2; exit 1; }
archive="$t/build/RPMS/noarch/$package-$v-2.noarch.rpm"
fmt='%{NAME}|%{EPOCHNUM}|%{VERSION}|%{RELEASE}|%{ARCH}'
desired="$package|1|$v|2|noarch"
[ "$(rr -qp --qf "$fmt" -- "$archive")" = "$desired" ]
rr -U -- "$archive"
[ "$(rr -q --qf "$fmt" -- "$package.noarch")" = "$desired" ]
[ "$(cat "$t/root/opt/$package/version")" = "$v" ]
[ "$(rr -qf /opt/$package/version --qf '%{NAME}')" = "$package" ]
done
# Same archive and NEVRA need not identify the same installed instance.
stampfmt='%{NEVRA}|%{DBINSTANCE}|%{INSTALLTID}'
old_stamp=$(rr -q --qf "$stampfmt" -- "$package.noarch")
private_tx() {
    bwrap --unshare-user --unshare-pid --unshare-ipc --unshare-uts --uid 0 --gid 0 --cap-add CAP_SYS_CHROOT --ro-bind / / --tmpfs /tmp --dir /tmp/yezi-048-rpm-private --bind "$t/root" /tmp/yezi-048-rpm-private --dev /dev --proc /proc -- "$YEZI_RPM_TRANSACTION_FIXTURE" "$@"
}
dnf_policy() {
    bwrap --unshare-user --unshare-pid --unshare-ipc --unshare-uts --ro-bind / / --tmpfs /tmp --dir /tmp/yezi-048-rpm-private --bind "$t/root" /tmp/yezi-048-rpm-private --dev /dev --proc /proc -- /usr/bin/python3 -B scripts/test-dnf4-private-policy.py "$1"
}
if [ "${YEZI_RUN_DNF4_POLICY:-0}" = 1 ]; then
    : > "$t/root/db/yezi-048-fixture-marker"
    dnf_policy ordinary
    dnf_policy protected
fi
if [ -n "${YEZI_RPM_TRANSACTION_FIXTURE:-}" ]; then
    : > "$t/root/db/yezi-048-fixture-marker"
    if [ "${YEZI_RUN_DNF4_POLICY:-0}" = 1 ]; then
        if YEZI_RPM_FIXTURE_POLICY=protected private_tx erase "$old_stamp"; then exit 1; else [ "$?" = 11 ]; fi
        [ "$(rr -q --qf "$stampfmt" -- "$package.noarch")" = "$old_stamp" ]
        export YEZI_RPM_FIXTURE_POLICY=ordinary
    fi
    private_tx lock-check "$old_stamp"
    [ "$(rr -q --qf "$stampfmt" -- "$package.noarch")" = "$old_stamp" ]
    private_tx preview "$old_stamp"
fi
instance=$(rr -q --qf '%{DBINSTANCE}' -- "$package.noarch")
rr -U --replacepkgs -- "$archive"
replacement=$(rr -q --qf '%{DBINSTANCE}' -- "$package.noarch")
case "$instance:$replacement" in *[!0-9:]*|:*|*:) exit 1;; esac
[ "$instance" != "$replacement" ]
[ "$(rr -q --qf "$fmt" -- "$package.noarch")" = "$desired" ]
stamp=$(rr -q --qf "$stampfmt" -- "$package.noarch")
if [ -n "${YEZI_RPM_TRANSACTION_FIXTURE:-}" ]; then
    if private_tx erase "$old_stamp"; then exit 1; else [ "$?" = 6 ]; fi
    private_tx preview "$stamp"
fi
# A benign neighbour needs this package. The native dry run refuses and
# both survive. Never use dependency overrides or an automatic cascade.
neighbor=yezi-048-neighbor
cat > "$t/neighbor.spec" <<SPEC
Name: $neighbor
Version: 1
Release: 1
Summary: ordinary reverse dependency
License: MIT
BuildArch: noarch
Requires: $package
%description
Scriptless fixture for a native read-only removal preview.
%install
mkdir -p %{buildroot}/opt/$neighbor
echo neighbor > %{buildroot}/opt/$neighbor/version
%files
/opt/$neighbor/version
SPEC
"$build" -bb --define "_topdir $t/build" --define "_tmppath $t" --define '__os_install_post %{nil}' "$t/neighbor.spec" >"$t/buildlog" 2>&1 || { cat "$t/buildlog" >&2; exit 1; }
rr -U -- "$t/build/RPMS/noarch/$neighbor-1-1.noarch.rpm"
if [ "${YEZI_RUN_DNF4_POLICY:-0}" = 1 ]; then dnf_policy dependency; fi
if rr -e --test -- "$package.noarch"; then echo 'inconsistent dependency preview' >&2; exit 1; fi
[ "$(rr -q --qf '%{DBINSTANCE}' -- "$package.noarch")" = "$replacement" ]
[ "$(cat "$t/root/opt/$neighbor/version")" = neighbor ]
if [ -n "${YEZI_RPM_TRANSACTION_FIXTURE:-}" ]; then
    if private_tx erase "$stamp"; then exit 1; else [ "$?" = 8 ]; fi
    [ "$(rr -q --qf "$stampfmt" -- "$package.noarch")" = "$stamp" ]
fi
rr -e -- "$neighbor.noarch"
if [ -n "${YEZI_RPM_TRANSACTION_FIXTURE:-}" ]; then
    private_tx erase "$stamp"
else
    rr -e -- "$package.noarch"
fi
[ ! -e "$t/root/opt/$package/version" ]
if rr -q -- "$package.noarch"; then exit 1; fi
echo 'private root RPM identity, owner, two upgrades, single removal: passed'
if [ "${YEZI_RUN_RPM_CORE:-0}" = 1 ]; then
  mkdir -p "$t/core-root/db"
  export YEZI_RPM_TEST_SCRATCH="$t" YEZI_RPM_QUERY_TOOL="$rpm"
  cat > "$t/query" <<'ENDQUERY'
#!/bin/sh
set -eu
test -n "$YEZI_RPM_TEST_SCRATCH"
# Some rpm versions stat the query path before entering --root. Expose only
# the fixture's /opt inside this namespace so an unowned file is still visible.
exec bwrap --unshare-user --unshare-pid --unshare-ipc --unshare-uts --uid 0 --gid 0 --cap-add CAP_SYS_CHROOT --ro-bind / / --bind "$YEZI_RPM_TEST_SCRATCH" "$YEZI_RPM_TEST_SCRATCH" --ro-bind-try "$YEZI_RPM_TEST_SCRATCH/core-root/opt" /opt --dev /dev --proc /proc -- "$YEZI_RPM_QUERY_TOOL" --root "$YEZI_RPM_TEST_SCRATCH/core-root" --dbpath /db "$@"
ENDQUERY
  chmod 700 "$t/query"
  if command -v dpkg-deb >/dev/null && [ -x /usr/bin/dpkg ] && [ -x /usr/bin/dpkg-query ]; then
    mkdir -p "$t/deb/DEBIAN" "$t/deb/opt/yezi-048-deb/bin" "$t/core-root/var/lib/dpkg" "$t/core-root/var/log"
    touch "$t/core-root/var/lib/dpkg/status"
    cat > "$t/deb/DEBIAN/control" <<CONTROL
Package: yezi-048-deb
Version: 1.0
Architecture: all
Maintainer: YeZi Test <test@example.invalid>
Description: private coexistence fixture
CONTROL
    printf '%s\n' '#!/bin/sh' 'exit 0' > "$t/deb/opt/yezi-048-deb/bin/yezi-048-deb"
    chmod 700 "$t/deb/opt/yezi-048-deb/bin/yezi-048-deb"
    dpkg-deb --root-owner-group --build "$t/deb" "$t/coexist.deb"
    bwrap --unshare-user --unshare-pid --unshare-ipc --unshare-uts --uid 0 --gid 0 \
      --ro-bind / / --bind "$t" "$t" --dev /dev --proc /proc -- /usr/bin/dpkg \
      --root="$t/core-root" --admindir="$t/core-root/var/lib/dpkg" --log="$t/core-root/var/log/dpkg.log" --install "$t/coexist.deb"
    export YEZI_RPM_COEXIST_DEB=1
  else
    echo 'dpkg tools unavailable: coexistence assertions skipped' >&2
  fi
  # Include an ordinary bundled resource so the real RPM meets the release cache's minimum file size.
  head -c 5242880 /dev/urandom > "$t/resource.dat"
  for v in 1.0.0 2.0.0 3.0.0; do
    native=$v
    rel=2
    if [ "$v" = 3.0.0 ]; then native=2.0.0; rel=3; fi
    printf '#include <stdio.h>\nint main(void){puts("%s");return 0;}\n' "$native" > "$t/fixture.c"
    cc -static -o "$t/cli" "$t/fixture.c"
    cat > "$t/cli.spec" <<SPEC
Name: yezi-048-cli
Epoch: 1
Version: $native
Release: $rel
Summary: private CLI fixture
License: MIT
%description
Ordinary offline CLI.
%install
mkdir -p %{buildroot}/opt/yezi-048-cli/bin
cp "$t/cli" %{buildroot}/opt/yezi-048-cli/bin/yezi-048-cli
cp "$t/resource.dat" %{buildroot}/opt/yezi-048-cli/resource.dat
%files
/opt/yezi-048-cli/resource.dat
/opt/yezi-048-cli/bin/yezi-048-cli
SPEC
    "$build" -bb --define "_topdir $t/build" --define "_tmppath $t" --define '__os_install_post %{nil}' "$t/cli.spec" >"$t/buildlog" 2>&1 || { cat "$t/buildlog" >&2; exit 1; }
    cp "$t/build/RPMS/x86_64/yezi-048-cli-$native-$rel.x86_64.rpm" "$t/yezi-048-cli-$v-linux-x86_64.rpm"
  done
  # A real successor is registered but moves its executable outside the scoped
  # launcher directories; it must remain installed without a trusted entry.
  sed -e 's/^Version: 2.0.0$/Version: 4.0.0/' -e 's|/opt/yezi-048-cli/bin|/opt/yezi-048-cli/private|g' "$t/cli.spec" > "$t/no-entry.spec"
  "$build" -bb --define "_topdir $t/build" --define "_tmppath $t" --define '__os_install_post %{nil}' "$t/no-entry.spec" >"$t/buildlog" 2>&1 || { cat "$t/buildlog" >&2; exit 1; }
  cp "$t/build/RPMS/x86_64/yezi-048-cli-4.0.0-3.x86_64.rpm" "$t/no-entry.rpm"
  # A coherent but different package is erroneously attached to the same release.
  sed 's/^Name: yezi-048-cli$/Name: yezi-048-other/' "$t/cli.spec" > "$t/other.spec"
  "$build" -bb --define "_topdir $t/build" --define "_tmppath $t" --define '__os_install_post %{nil}' "$t/other.spec" > "$t/buildlog" 2>&1 || { cat "$t/buildlog" >&2; exit 1; }
  cp "$t/build/RPMS/x86_64/yezi-048-other-2.0.0-3.x86_64.rpm" "$t/wrong.rpm"
  if [ -n "${YEZI_RPM_TEST_BINARY:-}" ]; then
    "$YEZI_RPM_TEST_BINARY" isolated_rpm_engine_records_owned_cli --ignored
  else
    cargo test --locked --offline -p yezi-core --lib isolated_rpm_engine_records_owned_cli -- --ignored
  fi
fi
