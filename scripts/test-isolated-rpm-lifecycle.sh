#!/bin/sh
# Unprivileged, scriptless fixture using a private root and RPM database only.
# RPM and RPMBUILD may identify a separately extracted distro toolchain.
set -eu
[ "$(id -u)" != 0 ] || { echo "run as an ordinary user" >&2; exit 1; }
rpm=${RPM:-rpm}; build=${RPMBUILD:-rpmbuild}
t=$(mktemp -d)
trap 'rm -rf "$t"' EXIT
export HOME="$t/home"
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
rr -e -- "$package.noarch"
[ ! -e "$t/root/opt/$package/version" ]
if rr -q -- "$package.noarch"; then exit 1; fi
echo 'private root RPM identity, owner, two upgrades, single removal: passed'
