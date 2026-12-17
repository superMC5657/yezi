"""Generate locally linked PE fixtures and run the Linux handoff acceptance test.

NSIS, Inno and MSI build inputs are lab-owned fixtures. An optional published
Inno Setup 6.5.4 can separately exercise genuine upstream installer bytes.
The harness treats binaries as data and does not run them or query Windows.
"""
import argparse
import hashlib
import os
from pathlib import Path
import runpy
import shutil
import struct
import subprocess
import tempfile
from contextlib import nullcontext

# JRSoftware's immutable release and Microsoft's winget manifest agree:
# https://github.com/jrsoftware/issrc/releases/expanded_assets/is-6_5_4
# https://github.com/microsoft/winget-pkgs/blob/master/manifests/j/JRSoftware/InnoSetup/6.5.4/JRSoftware.InnoSetup.installer.yaml
INNO_6_5_4_SIZE = 7770392
INNO_6_5_4_SHA256 = "fa73bf47a4da250d185d07561c2bfda387e5e20db77e4570004cf6a133cc10b1"

def _private_open(path, flags):
    return os.open(path, flags, 0o600)

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--generate-only", type=Path)
    parser.add_argument("--nsis", type=Path)
    parser.add_argument("--inno", type=Path)
    parser.add_argument("--published-inno", type=Path,
                        help="official Inno Setup 6.5.4, verified by pinned size and SHA-256")
    test = parser.add_mutually_exclusive_group()
    test.add_argument("--handoff-only", action="store_true")
    test.add_argument("--versionless-recheck", action="store_true")
    parser.add_argument("--msi", type=Path)
    args = parser.parse_args()
    published = None
    if args.published_inno:
        with args.published_inno.open("rb") as sample:
            published = sample.read(INNO_6_5_4_SIZE + 1)
        if len(published) != INNO_6_5_4_SIZE or hashlib.sha256(published).hexdigest() != INNO_6_5_4_SHA256:
            parser.error("published Inno Setup 6.5.4 does not match its immutable Release and winget digest")
    build = runpy.run_path(str(Path(__file__).with_name("test-windows-portable-linker.py")))["build"]
    if args.generate_only is not None:
        args.generate_only.mkdir()
    with (nullcontext(args.generate_only.resolve()) if args.generate_only else tempfile.TemporaryDirectory()) as work:
        root = Path(work)
        build(root / "v1", 1)
        build(root / "v2", 2)
        build(root / "v3", 3)
        if args.versionless_recheck:
            entry = (root / "v2/x64/windows.exe").read_bytes()
            pe, = struct.unpack_from("<I", entry, 0x3c)
            optional = pe + 24
            if (entry[pe:pe+4] != b"PE\0\0"
                    or struct.unpack_from("<H", entry, optional) != (0x20b,)
                    or struct.unpack_from("<II", entry, optional + 112 + 2 * 8) != (0, 0)):
                parser.error("versionless fixture must be PE32+ with no resource directory")
        for supplied, name in [(args.nsis, "nsis.exe"), (args.inno, "inno.exe"), (args.msi, "fixture.msi")]:
            if supplied is not None:
                shutil.copyfile(supplied, root / name)
        if published is not None:
            # Preserve verified bytes as a non-executable file in the private fixture directory.
            with open(root / "innosetup-6.5.4.exe", "xb", opener=_private_open) as sample:
                sample.write(published)
        if not args.generate_only:
            selected = ("real_linked_windows_wizards_reach_only_the_expected_product_handoff"
                        if args.handoff_only else "real_linked_windows_")
            extra = ["--ignored"]
            if args.versionless_recheck:
                selected = "win32_msi_pending_reopens_only_the_original_product_in_its_view"
                extra = []
            subprocess.run(
                ["cargo", "test", "--locked", "--offline", "-p", "yezi-core", "--lib",
                 selected, "--", *extra, "--test-threads=1"],
                env={**os.environ, "YEZI_TEST_WINDOWS_SETUP": str(root)},
                check=True,
            )

if __name__ == "__main__":
    main()
