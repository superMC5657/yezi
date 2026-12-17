"""Read-only DNF 4 solver for the disposable, scriptless RPM acceptance fixture."""
import sys
from pathlib import Path

import dnf
import rpm

def allowed(root, protected):
    if root != Path("/tmp/yezi-048-rpm-private") or not (root/"db/yezi-048-fixture-marker").is_file():
        raise RuntimeError("requires the private fixture mount")
    for directory in ["dnf-cache", "dnf-state", "dnf-log"]:
        (root/directory).mkdir(exist_ok=True)
    # libsolv probes the distribution database layout; expose the same
    # private SQLite store there, not a fresh second package inventory.
    for location in ["var/lib/rpm", "usr/lib/sysimage/rpm"]:
        alias = root / location
        alias.parent.mkdir(parents=True,exist_ok=True)
        if not alias.exists():
            alias.symlink_to(root/"db",target_is_directory=True)
    rpm.addMacro("_dbpath","/db")
    with dnf.Base() as base:
        base.conf.installroot = str(root)
        base.conf.cachedir = str(root/"dnf-cache")
        base.conf.persistdir = str(root/"dnf-state")
        base.conf.logdir = str(root/"dnf-log")
        base.conf.substitutions["releasever"] = "1"
        config = root/"dnf-fixture.conf"
        config.write_text("[main]\nprotected_packages="+protected+"\nclean_requirements_on_remove=False\n")
        base.conf.read(str(config))
        base.fill_sack(load_available_repos=False)
        rows = list(base.sack.query().installed().filter(name="yezi-048-sample",arch="noarch"))
        if len(rows) != 1:
            raise RuntimeError("target not in fixture DNF system sack")
        target = rows[0]
        base.package_remove(target)
        try:
            base.resolve(allow_erasing=False)
        except dnf.exceptions.DepsolveError:
            return False
        return list(base.transaction.remove_set) == [target] and not list(base.transaction.install_set)

if __name__ == "__main__":
    verdict = sys.argv[1] == "verdict"
    scenario = sys.argv[2] if verdict else sys.argv[1]
    expected = {"ordinary": True, "protected":False,"dependency":False}[scenario]
    actual = allowed(Path("/tmp/yezi-048-rpm-private"), "yezi-048-sample" if scenario=="protected" else "dnf")
    if verdict:
        sys.exit(0 if actual else 1)
    assert actual == expected
