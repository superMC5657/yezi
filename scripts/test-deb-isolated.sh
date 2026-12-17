#!/usr/bin/env bash
# Run the whole process tree together, including the original owner of sealed
# memfds. No package manager sees the host config, status database, or polkit.
set -euo pipefail
for tool in cargo python3 bwrap dpkg dpkg-query dpkg-deb apt-get; do
  command -v "$tool" >/dev/null || { echo "Incomplete Debian test environment: missing $tool" >&2; exit 1; }
done
run_suite(){
  local crate=$1 filter=$2 binary
  binary=$(cargo test --locked -p "$crate" --lib --no-run --message-format=json | python3 -c '
import json,sys
bins=[item["executable"] for line in sys.stdin if (item:=json.loads(line)).get("reason")=="compiler-artifact" and item.get("executable") and "lib" in item["target"]["kind"]]
if len(bins)!=1: sys.exit("missing or ambiguous test executable")
print(bins[0])')
  bwrap --ro-bind / / --dev /dev --tmpfs /etc --tmpfs /var --tmpfs /run --tmpfs /tmp \
    --dir /tmp/home --dir /tmp/xdg --dir /tmp/work --chdir /tmp/work \
    --clearenv --setenv PATH /usr/sbin:/usr/bin:/sbin:/bin --setenv LC_ALL C \
    --setenv HOME /tmp/home --setenv XDG_CONFIG_HOME /tmp/xdg --setenv TMPDIR /tmp \
    -- /bin/sh -ec 'test ! -e /etc/dpkg/dpkg.cfg && test ! -e /var/lib/dpkg/status && test ! -e /run/dbus/system_bus_socket
      exec "$1" "$2"' sh "$binary" "$filter"
}
run_suite yezi-core isolated_deb_facade
run_suite yezi-desktop installer::deb
