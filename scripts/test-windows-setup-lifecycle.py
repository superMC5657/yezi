"""Generate locally linked PE fixtures and run the Linux handoff acceptance test.

Optional NSIS, Inno and MSI inputs must be artifacts built by the lab from its
own inert sample. The harness does not run them, install, or query Windows.
"""
import argparse
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import tempfile
from contextlib import nullcontext

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--generate-only", type=Path)
    parser.add_argument("--nsis", type=Path)
    parser.add_argument("--inno", type=Path)
    parser.add_argument("--msi", type=Path)
    args = parser.parse_args()
    build = runpy.run_path(str(Path(__file__).with_name("test-windows-portable-linker.py")))["build"]
    if args.generate_only is not None:
        args.generate_only.mkdir()
    with (nullcontext(args.generate_only.resolve()) if args.generate_only else tempfile.TemporaryDirectory()) as work:
        root = Path(work)
        build(root / "v1", 1)
        build(root / "v2", 2)
        build(root / "v3", 3)
        for supplied, name in [(args.nsis, "nsis.exe"), (args.inno, "inno.exe"), (args.msi, "fixture.msi")]:
            if supplied is not None:
                shutil.copyfile(supplied, root / name)
        if not args.generate_only:
            subprocess.run(
                ["cargo", "test", "--locked", "--offline", "-p", "yezi-core", "--lib",
                 "real_linked_windows_", "--", "--ignored", "--test-threads=1"],
                env={**os.environ, "YEZI_TEST_WINDOWS_SETUP": str(root)},
                check=True,
            )

if __name__ == "__main__":
    main()
