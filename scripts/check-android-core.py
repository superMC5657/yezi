"""Build the shared core and verify the final ARM64 Android executable."""

import json
import os
from pathlib import Path
import platform
import re
import subprocess

ROOT = Path(__file__).resolve().parents[1]
TARGET = "aarch64-linux-android"
NDK = "29.0.14206865"
API = "24"
EXAMPLE = "android_core_smoke"


def verify_elf(binary, tools):
    report = subprocess.check_output(
        [tools / "bin" / "llvm-readelf", "-h", "-l", "-d", binary], text=True
    )
    print(report)
    if not (re.search(r"Class:\s+ELF64", report)
            and re.search(r"Machine:\s+AArch64", report)
            and "interpreter: /system/bin/linker64]" in report):
        raise SystemExit(f"Expected an Android ARM64 executable: {binary}")
    needed = set(re.findall(r"\(NEEDED\)\s+Shared library: \[([^\]]+)\]", report))
    system = tools / "sysroot" / "usr" / "lib" / TARGET / API
    unexpected = needed - {path.name for path in system.glob("*.so")}
    if "libc.so" not in needed or unexpected:
        raise SystemExit(f"Unexpected dynamic dependencies for API {API}: {sorted(needed)}")
    # Check the linked image as well as the dependency graph. The debug build
    # retains symbols, including the opt-in full detail request.
    symbols = subprocess.check_output(
        [tools / "bin" / "llvm-nm", "-C", "--defined-only", binary], text=True, encoding="utf-8"
    ).replace(">", "")
    if "prune_terminal_history_tables" in symbols:
        raise SystemExit("Android must not run desktop installation history maintenance")
    for name in ("CoreRuntime::bootstrap", "CoreRuntime::startup_snapshot",
                 "catalog_search::search_apps", "catalog_detail::get_app_details",
                 "history::add_favorite", "CoreEventStream::new", "CoreRuntime::shutdown",
                 "sqlite3_open_v2"):
        if name not in symbols:
            raise SystemExit(f"Missing linked symbol: {name}")
    print(f"{binary}: AArch64 Android, NEEDED {sorted(needed)}")


def main():
    sdk = os.environ.get("ANDROID_HOME") or os.environ.get("ANDROID_SDK_ROOT")
    if not sdk:
        raise SystemExit("Set ANDROID_HOME to the Android SDK directory")
    host = platform.system().lower()
    tools = Path(sdk).resolve() / "ndk" / NDK / "toolchains" / "llvm" / "prebuilt" / f"{host}-x86_64"
    bin_dir = tools / "bin"
    if not bin_dir.is_dir():
        raise SystemExit(f"Install ndk;{NDK} (missing {bin_dir})")
    wrapper = ".cmd" if host == "windows" else ""
    exe = ".exe" if host == "windows" else ""
    env = os.environ.copy()
    env["CC_aarch64_linux_android"] = str(bin_dir / f"{TARGET}{API}-clang{wrapper}")
    env["CXX_aarch64_linux_android"] = str(bin_dir / f"{TARGET}{API}-clang++{wrapper}")
    env["AR_aarch64_linux_android"] = str(bin_dir / f"llvm-ar{exe}")
    # Call Clang directly to avoid cmd.exe's command length limit when linking.
    env["CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER"] = str(bin_dir / f"clang{exe}")
    env["CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS"] = f"-C link-arg=--target={TARGET}{API}"
    for key in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS"):
        env.pop(key, None)

    def cargo(command, *args, capture=False):
        cmd = ["cargo", command, "--locked", *args]
        print("+", *cmd, flush=True)
        return subprocess.run(cmd, cwd=ROOT, env=env, check=True,
                              stdout=subprocess.PIPE if capture else None).stdout

    core = ["-p", "yezi-core", "--target", TARGET]
    tree = cargo("tree", *core, "-e", "normal,build", "--prefix", "none",
                 "-f", "{p} {f}", capture=True).decode()
    if re.search(r"^(openssl-sys|native-tls) ", tree, re.MULTILINE):
        raise SystemExit("Android must not depend on native TLS or OpenSSL")
    for package, feature in [("reqwest", "rustls-tls-webpki-roots"), ("libsqlite3-sys", "bundled")]:
        lines = [line for line in tree.splitlines() if line.startswith(package + " ")]
        if not lines or feature not in lines[0].split(" ")[2].split(","):
            raise SystemExit(f"Expected {package} feature {feature}: {lines}")
        print(lines[0])

    cargo("check", "--tests", "-p", "yezi-model", "-p", "yezi-assets", "--target", TARGET)
    cargo("check", *core, "--lib")
    cargo("check", *core, "--lib", "--features", "test-isolated-config")
    cargo("check", *core, "--tests", "--features", "test-isolated-config")
    cargo("build", *core, "--lib")
    cargo("build", *core, "--example", EXAMPLE)
    metadata = json.loads(cargo("metadata", "--format-version", "1", "--no-deps", capture=True))
    binary = Path(metadata["target_directory"]) / TARGET / "debug" / "examples" / EXAMPLE
    verify_elf(binary, tools)


if __name__ == "__main__":
    main()
